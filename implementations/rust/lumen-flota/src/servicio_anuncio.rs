//! Servicio de descubrimiento **vivo** (ADR-004, fase 2).
//!
//! Dos piezas separadas a propósito:
//!
//! - [`Estado`] + [`procesar`]: el **filtro**. Puro, sin sockets, sin reloj de
//!   pared inyectado desde fuera, sin hilos. Es donde vive la seguridad (firma,
//!   frescura, anti-replay) y por eso es lo que más tests tiene.
//! - [`Servicio`]: el **transporte**. Un socket multicast abierto **una vez** y
//!   un hilo lector permanente; un temporizador propio para anunciarse.
//!
//! Antes del ADR-004 el nodo abría el socket 6 s de cada 20 y perdía anuncios:
//! el descubrimiento dependía de la suerte. Aquí el socket no se cierra nunca.
//!
//! La **confianza no se decide aquí**: el servicio dice «este anuncio está
//! firmado por esta clave»; si esa clave es de la flota lo resuelve `^FLOTA`
//! (ADR-003) en quien consume. Un módulo de protocolo no debe saber de PDB.

use std::collections::{HashMap, VecDeque};
use std::net::SocketAddr;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use crate::anuncio::{self, Anuncio};
use crate::descubrir::Descubrimiento;
use crate::identidad::Identidad;

/// Ventana de frescura por defecto: un anuncio de hace más de 5 min es viejo.
pub const VENTANA_TS_S: u64 = 300;

/// Resultado de procesar un payload recibido.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Resultado {
    /// Anuncio v2 bien formado, firmado, fresco y no repetido.
    Valido(Anuncio),
    /// Nodo v1 (texto): entra como **no verificado** (migración, ADR-004).
    Legacy,
    /// No es ni v1 ni un v2 bien formado.
    Malformado,
    /// Bien formado pero la firma no verifica: suplantación o corrupción.
    FirmaMala,
    /// Fuera de la ventana de frescura.
    Viejo,
    /// `seq` no avanza: replay.
    Replay,
}

impl Resultado {
    pub fn es_valido(&self) -> bool {
        matches!(self, Resultado::Valido(_))
    }
    pub fn nombre(&self) -> &'static str {
        match self {
            Resultado::Valido(_) => "valido",
            Resultado::Legacy => "legacy_v1",
            Resultado::Malformado => "malformado",
            Resultado::FirmaMala => "firma_mala",
            Resultado::Viejo => "viejo",
            Resultado::Replay => "replay",
        }
    }
}

/// Estado del filtro: última `seq`/`ts` vista por clave pública.
///
/// En memoria a propósito: es el estado de una sesión de escucha. Tras
/// reiniciar, un replay dentro de la ventana de frescura podría colarse una vez;
/// el ADR-004 lo asume porque la alternativa es escribir en disco por cada
/// datagrama recibido.
#[derive(Debug, Default)]
pub struct Estado {
    ultimos: HashMap<[u8; 32], (u64, u64)>,
    ventana_s: u64,
    pub validos: u64,
    pub legacy: u64,
    pub malformados: u64,
    pub firmas_malas: u64,
    pub viejos: u64,
    pub replays: u64,
}

impl Estado {
    pub fn nuevo() -> Self {
        Self::con_ventana(VENTANA_TS_S)
    }

    pub fn con_ventana(ventana_s: u64) -> Self {
        Self {
            ultimos: HashMap::new(),
            ventana_s: ventana_s.max(1),
            ..Default::default()
        }
    }

    /// Aplica el filtro a un payload recibido.
    ///
    /// Orden deliberado: barato antes que caro, y **la firma antes de mirar el
    /// contenido** (un `cap` sin firma válida no significa nada).
    pub fn procesar(&mut self, payload: &[u8], ahora: u64) -> Resultado {
        // 1. ¿v1 de texto? (primer byte 'L' de "LUMEN1|…")
        if Anuncio::es_legacy_v1(payload) {
            self.legacy += 1;
            return Resultado::Legacy;
        }
        // 2. ¿v2 bien formado?
        let Some(a) = Anuncio::desde_bytes(payload) else {
            self.malformados += 1;
            return Resultado::Malformado;
        };
        // 3. Firma: sobre los bytes exactos, sin reinterpretar.
        if a.verificar().is_err() {
            self.firmas_malas += 1;
            return Resultado::FirmaMala;
        }
        // 4. Frescura (reloj del receptor, no del emisor).
        let edad = ahora.saturating_sub(a.ts);
        if edad > self.ventana_s {
            self.viejos += 1;
            return Resultado::Viejo;
        }
        // 5. Anti-replay: la seq debe avanzar para esa clave.
        if let Some((seq, _)) = self.ultimos.get(&a.clave) {
            if a.seq <= *seq {
                self.replays += 1;
                return Resultado::Replay;
            }
        }
        self.ultimos.insert(a.clave, (a.seq, a.ts));
        self.validos += 1;
        Resultado::Valido(a)
    }

    /// Última secuencia conocida de una clave (diagnóstico).
    pub fn ultima_seq(&self, clave: &[u8; 32]) -> Option<u64> {
        self.ultimos.get(clave).map(|(s, _)| *s)
    }
}

/// Un avistamiento ya filtrado, listo para el consumidor.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Recibido {
    pub anuncio: Anuncio,
    pub origen: SocketAddr,
}

/// Configuración del servicio.
#[derive(Debug, Clone)]
pub struct Config {
    pub grupo: String,
    pub interfaz: String,
    pub cada_s: u64,
}

impl Config {
    pub fn nueva(interfaz: &str) -> Self {
        Self {
            grupo: crate::descubrir::GRUPO_POR_DEFECTO.to_string(),
            interfaz: interfaz.to_string(),
            cada_s: 20,
        }
    }
}

/// Contadores en vivo (para logs y para el panel del nodo).
#[derive(Debug, Default)]
pub struct Contadores {
    pub enviados: AtomicU64,
    pub recibidos_validos: AtomicU64,
    /// Anuncios **propios** que vuelven por el multicast (se descartan).
    pub propios: AtomicU64,
    pub firmas_malas: AtomicU64,
    pub replays: AtomicU64,
    pub viejos: AtomicU64,
    pub malformados: AtomicU64,
    pub legacy: AtomicU64,
}

/// Servicio con hilo lector permanente.
pub struct Servicio {
    buzon: Arc<Mutex<VecDeque<Recibido>>>,
    parar: Arc<AtomicBool>,
    hilo: Option<JoinHandle<()>>,
    contadores: Arc<Contadores>,
    clave: [u8; 32],
    puerto: u16,
    cap: u32,
    cada_s: u64,
}

impl Servicio {
    /// Arranca el servicio: socket abierto **una vez**, hilo lector, anuncio
    /// periódico. Nunca se cierra el socket entre anuncios.
    pub fn arrancar(
        yo: Identidad,
        id: &str,
        puerto: u16,
        cap: u32,
        cfg: Config,
    ) -> std::io::Result<Self> {
        let mut desc = Descubrimiento::unirse(&cfg.grupo, &cfg.interfaz)?;
        let buzon: Arc<Mutex<VecDeque<Recibido>>> = Arc::new(Mutex::new(VecDeque::new()));
        let parar = Arc::new(AtomicBool::new(false));
        let contadores = Arc::new(Contadores::default());
        let clave = yo.clave_publica();
        let cada_s = cfg.cada_s.max(1);
        let id = id.to_string();

        let b2 = buzon.clone();
        let p2 = parar.clone();
        let c2 = contadores.clone();
        let hilo = thread::Builder::new()
            .name("descubrimiento".to_string())
            .spawn(move || {
                let mut estado = Estado::nuevo();
                // `seq` NO puede empezar en 0 en cada arranque. Los pares guardan
                // la última `seq` vista por clave (anti-replay, `Estado::ultimos`)
                // y un reinicio dejaría al nodo INVISIBLE hasta recuperar el
                // contador: a un anuncio cada TTL/3 eso son horas. Medido el
                // 9-dic-2026 al desplegar en asus (seq 6622 → 2: los pares lo
                // rechazaron y el registro se podó sin que volviera a entrar).
                //
                // Arrancar desde el reloj mantiene la monotonía sin fichero de
                // estado: un arranque posterior siempre da una `seq` mayor, porque
                // la epoch crece más rápido que el contador (1/s frente a 1/6,7 s).
                // No añade dependencia nueva: el `ts` del anuncio ya exige relojes
                // sanos (frescura ±300 s), así que un reloj roto ya rompía esto.
                let mut seq: u64 = epoch_s();
                let mut ultimo_envio: u64 = 0;
                while !p2.load(Ordering::Relaxed) {
                    let ahora = epoch_s();
                    // 1. Anunciarse si toca.
                    if ultimo_envio == 0 || ahora.saturating_sub(ultimo_envio) >= cada_s {
                        seq += 1;
                        match Anuncio::firmado(&id, &yo, puerto, cap, seq, ahora, ip_local()) {
                            Ok(a) => {
                                if desc.anunciar_payload(&a.a_bytes()).is_ok() {
                                    c2.enviados.fetch_add(1, Ordering::Relaxed);
                                }
                            }
                            Err(_) => {}
                        }
                        ultimo_envio = ahora;
                    }
                    // 2. Vaciar lo que haya llegado (sin bloquear).
                    loop {
                        match desc.recibir_crudo() {
                            Ok(Some((payload, origen))) => {
                                match estado.procesar(&payload, ahora) {
                                    Resultado::Valido(a) => {
                                        // Un nodo no se apunta a sí mismo: el
                                        // multicast devuelve el propio anuncio
                                        // (mismo interface, SO_REUSEADDR). La
                                        // identidad es la CLAVE, no la IP: dos
                                        // nodos en la misma máquina son pares
                                        // distintos y sí deben verse.
                                        if a.clave == clave {
                                            c2.propios.fetch_add(1, Ordering::Relaxed);
                                            continue;
                                        }
                                        c2.recibidos_validos.fetch_add(1, Ordering::Relaxed);
                                        if let Ok(mut g) = b2.lock() {
                                            // Tope duro: si nadie drena, no crece sin fin.
                                            if g.len() >= 500 {
                                                g.pop_front();
                                            }
                                            g.push_back(Recibido { anuncio: a, origen });
                                        }
                                    }
                                    Resultado::FirmaMala => {
                                        c2.firmas_malas.fetch_add(1, Ordering::Relaxed);
                                    }
                                    Resultado::Replay => {
                                        c2.replays.fetch_add(1, Ordering::Relaxed);
                                    }
                                    Resultado::Viejo => {
                                        c2.viejos.fetch_add(1, Ordering::Relaxed);
                                    }
                                    Resultado::Malformado => {
                                        c2.malformados.fetch_add(1, Ordering::Relaxed);
                                    }
                                    Resultado::Legacy => {
                                        c2.legacy.fetch_add(1, Ordering::Relaxed);
                                    }
                                }
                            }
                            Ok(None) => break,
                            Err(_) => break,
                        }
                    }
                    thread::sleep(Duration::from_millis(100));
                }
            })?;

        Ok(Self {
            buzon,
            parar,
            hilo: Some(hilo),
            contadores,
            clave,
            puerto,
            cap,
            cada_s,
        })
    }

    pub fn clave_publica(&self) -> [u8; 32] {
        self.clave
    }
    pub fn puerto(&self) -> u16 {
        self.puerto
    }
    pub fn cap(&self) -> u32 {
        self.cap
    }
    pub fn cada_s(&self) -> u64 {
        self.cada_s
    }

    /// Retira los avistamientos pendientes.
    pub fn drenar(&self) -> Vec<Recibido> {
        match self.buzon.lock() {
            Ok(mut g) => g.drain(..).collect(),
            Err(p) => p.into_inner().drain(..).collect(),
        }
    }

    pub fn contadores(&self) -> &Contadores {
        &self.contadores
    }

    /// Resumen legible para el log de arranque.
    pub fn resumen(&self) -> String {
        format!(
            "descubrimiento vivo · UDP {} · cada {}s · cap [{}]",
            crate::descubrir::GRUPO_POR_DEFECTO,
            self.cada_s,
            anuncio::cap::lista(self.cap)
        )
    }

    /// Para el hilo. Idempotente.
    pub fn parar(&mut self) {
        self.parar.store(true, Ordering::Relaxed);
        if let Some(h) = self.hilo.take() {
            let _ = h.join();
        }
    }
}

impl Drop for Servicio {
    fn drop(&mut self) {
        self.parar.store(true, Ordering::Relaxed);
        if let Some(h) = self.hilo.take() {
            let _ = h.join();
        }
    }
}

/// Segundos desde la época (mismo reloj que usa `ts` en el anuncio).
pub fn epoch_s() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// IP local de salida (la que el sistema usaría para ir fuera).
///
/// Se pregunta al sistema con un `UDP connect` (no envía nada y no necesita
/// permisos), igual que hace el nodo grande. Si no hay ruta devuelve 0.0.0.0.
fn ip_local() -> std::net::Ipv4Addr {
    use std::net::UdpSocket;
    UdpSocket::bind("0.0.0.0:0")
        .and_then(|s| {
            s.connect("8.8.8.8:80")?;
            s.local_addr()
        })
        .ok()
        .and_then(|a| match a.ip() {
            std::net::IpAddr::V4(v4) => Some(v4),
            _ => None,
        })
        .unwrap_or(std::net::Ipv4Addr::UNSPECIFIED)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::anuncio::cap;
    use std::net::Ipv4Addr;

    const AHORA: u64 = 1_796_654_400;

    fn ident(byte: u8) -> Identidad {
        Identidad::desde_semilla(&[byte; 32])
    }

    fn payload(yo: &Identidad, seq: u64, ts: u64, cap_mask: u32) -> Vec<u8> {
        Anuncio::firmado("nodo-a", yo, 8142, cap_mask, seq, ts, Ipv4Addr::new(192, 168, 1, 20))
            .unwrap()
            .a_bytes()
    }

    #[test]
    fn un_anuncio_bueno_pasa_y_se_recuerda() {
        let yo = ident(1);
        let mut e = Estado::nuevo();
        let r = e.procesar(&payload(&yo, 1, AHORA, cap::MVM), AHORA);
        assert!(r.es_valido());
        assert_eq!(e.validos, 1);
        assert_eq!(e.ultima_seq(&yo.clave_publica()), Some(1));
    }

    #[test]
    fn la_firma_mala_no_entra() {
        let yo = ident(1);
        let otro = ident(2);
        let mut b = Anuncio::desde_bytes(&payload(&yo, 1, AHORA, cap::MVM)).unwrap();
        b.clave = otro.clave_publica(); // suplantación
        let mut e = Estado::nuevo();
        assert_eq!(e.procesar(&b.a_bytes(), AHORA), Resultado::FirmaMala);
        assert_eq!(e.firmas_malas, 1);
        assert_eq!(e.validos, 0);
    }

    #[test]
    fn escalar_capacidades_sin_clave_no_cuela() {
        let yo = ident(1);
        let mut b = Anuncio::desde_bytes(&payload(&yo, 1, AHORA, cap::MVM)).unwrap();
        b.cap |= cap::LLM_SERVE; // me invento que sirvo LLM
        let mut e = Estado::nuevo();
        assert_eq!(e.procesar(&b.a_bytes(), AHORA), Resultado::FirmaMala);
        assert!(!e.procesar(&b.a_bytes(), AHORA).es_valido());
    }

    #[test]
    fn un_anuncio_viejo_se_descarta() {
        let yo = ident(1);
        let mut e = Estado::nuevo();
        let viejo = AHORA - VENTANA_TS_S - 1;
        assert_eq!(e.procesar(&payload(&yo, 1, viejo, cap::MVM), AHORA), Resultado::Viejo);
        // Justo dentro de la ventana: pasa.
        let dentro = AHORA - VENTANA_TS_S;
        assert!(e.procesar(&payload(&yo, 2, dentro, cap::MVM), AHORA).es_valido());
    }

    #[test]
    fn el_mismo_seq_dos_veces_es_replay() {
        let yo = ident(1);
        let mut e = Estado::nuevo();
        let p = payload(&yo, 5, AHORA, cap::MVM);
        assert!(e.procesar(&p, AHORA).es_valido());
        assert_eq!(e.procesar(&p, AHORA), Resultado::Replay);
        // Un seq anterior también es replay (no puede "retroceder").
        assert_eq!(
            e.procesar(&payload(&yo, 4, AHORA, cap::MVM), AHORA),
            Resultado::Replay
        );
        // El siguiente sí avanza.
        assert!(e.procesar(&payload(&yo, 6, AHORA, cap::MVM), AHORA).es_valido());
        assert_eq!(e.replays, 2);
    }

    #[test]
    fn el_replay_se_controla_por_clave_no_por_id() {
        // Dos nodos con el mismo id pero claves distintas son pares distintos:
        // el contador de seq no puede compartirse.
        let a = ident(1);
        let b = ident(2);
        let mut e = Estado::nuevo();
        assert!(e.procesar(&payload(&a, 9, AHORA, cap::MVM), AHORA).es_valido());
        assert!(e.procesar(&payload(&b, 1, AHORA, cap::MVM), AHORA).es_valido());
        assert_eq!(e.validos, 2);
    }

    #[test]
    fn basura_y_v1_se_distinguen() {
        let mut e = Estado::nuevo();
        assert_eq!(e.procesar(b"basura", AHORA), Resultado::Malformado);
        assert_eq!(e.procesar(b"", AHORA), Resultado::Malformado);
        assert_eq!(
            e.procesar(b"LUMEN1|id=nodo|port=8140", AHORA),
            Resultado::Legacy
        );
        assert_eq!((e.malformados, e.legacy), (2, 1));
    }

    #[test]
    fn el_contador_de_validos_no_cuenta_los_rechazados() {
        let yo = ident(1);
        let otro = ident(2);
        let mut e = Estado::nuevo();
        e.procesar(&payload(&yo, 1, AHORA, cap::MVM), AHORA);
        e.procesar(b"basura", AHORA);
        e.procesar(b"LUMEN1|x", AHORA);
        e.procesar(&payload(&otro, 1, AHORA - 10_000, cap::MVM), AHORA);
        assert_eq!(e.validos, 1);
        assert_eq!(e.malformados, 1);
        assert_eq!(e.legacy, 1);
        assert_eq!(e.viejos, 1);
    }
}
