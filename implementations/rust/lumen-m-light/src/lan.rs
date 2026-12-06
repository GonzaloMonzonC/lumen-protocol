//! Descubrimiento de nodos en la LAN — UDP broadcast, sin dependencias.
//!
//! **Qué resuelve.** Hasta ahora un nodo solo conocía a los demás por una lista
//! escrita a mano (o porque un hub se la contaba). Aquí cada nodo GRITA quién es
//! en la red local y ESCUCHA los gritos de los otros: dos nodos en el mismo
//! cable se ven sin configurar nada y sin hub de por medio.
//!
//! **Por qué UDP broadcast y no mDNS.** El binario tiene que compilar para i686
//! musl, ARMv7 y Windows 32 bits; mDNS arrastra un stack DNS entero. `std::net`
//! está en todas partes y un `send_to("255.255.255.255")` no pide permiso a
//! ninguna crate. Si algún día hace falta mDNS de verdad, se añade al lado: el
//! formato del anuncio ya es autodescriptivo (`clave=valor`).
//!
//! **Qué NO hace.** No cruza routers (el broadcast se queda en el segmento), no
//! lleva claves ni datos privados, y no autentica: cualquiera en la LAN puede
//! anunciarse. Por eso el anuncio es SOLO identidad y capacidad — quien quiera
//! hablar con ese nodo todavía tiene que pasar por su token (`llm_tokens`).
//!
//! Formato del paquete (una línea, `|` como separador, `clave=valor`):
//!
//! ```text
//! LUMEN1|id=L13|port=8140|ip=192.168.1.17|ver=0.3.2|ram=16484|cpu=4|host=LAPTOP
//! ```
//!
//! `ip` va informativa; el receptor usa SIEMPRE la IP de origen del datagrama,
//! que no se puede falsear sin falsear el encaminamiento.

use std::collections::BTreeMap;
use std::net::{SocketAddr, UdpSocket};
use std::time::{Duration, Instant};

/// Puerto fijo de descubrimiento. No es el del servicio (8140): este solo
/// transporta anuncios. Cambiarlo obliga a actualizar TODOS los nodos a la vez,
/// así que se queda quieto.
pub const PUERTO: u16 = 47113;

/// Puerto efectivo: `LUMEN_LAN_PORT` si está puesto, si no [`PUERTO`].
///
/// Sirve para dos cosas reales: levantar dos nodos en la misma máquina (que si
/// no se pelean por el bind) y diagnosticar un puerto cerrado por la red.
pub fn puerto() -> u16 {
    std::env::var("LUMEN_LAN_PORT")
        .ok()
        .and_then(|s| s.trim().parse::<u16>().ok())
        .filter(|p| *p > 1024)
        .unwrap_or(PUERTO)
}

/// Marca de la primera palabra. Permite ignorar sin ambigüedad cualquier otro
/// tráfico UDP que caiga en el mismo puerto.
pub const MARCA: &str = "LUMEN1";

/// Anuncia este nodo al segmento. Devuelve el número de bytes enviados.
///
/// `campos` es la cola `clave=valor` ya montada por quien llama (`id`, `port`,
/// `ver`, `ram`, `cpu`, `host`), sin la marca: aquí se antepone `LUMEN1|`.
/// Se usa un socket efímero de salida a propósito — el puerto de escucha queda
/// para quien descubra, de modo que anunciar y escuchar pueden convivir en la
/// misma máquina sin pelearse por el bind.
pub fn anunciar(campos: &str) -> Result<String, String> {
    anunciar_a(campos, None)
}

/// Igual que [`anunciar`], pero permite fijar el destino.
///
/// `destino` vacío/Ninguno = difusión: se manda a `255.255.255.255` **y** a la
/// difusión dirigida del segmento (`a.b.c.255`, deducida de la IP local). Las
/// dos hacen falta: hay pilas y switches que descartan una y dejan pasar la
/// otra, y en Windows la dirigida es la que de verdad vuelve al mismo equipo.
/// Un destino explícito (`192.168.1.20`) sirve para hablar con un nodo ya
/// conocido sin molestar al resto del segmento.
pub fn anunciar_a(campos: &str, destino: Option<&str>) -> Result<String, String> {
    let limpio = campos.trim().trim_start_matches('|');
    let msg = format!("{MARCA}|{limpio}");
    let sock = UdpSocket::bind("0.0.0.0:0")
        .map_err(|e| format!("lan: no puedo abrir socket de anuncio: {e}"))?;
    sock.set_broadcast(true)
        .map_err(|e| format!("lan: el sistema no deja hacer broadcast: {e}"))?;

    let mut destinos: Vec<String> = Vec::new();
    match destino.map(str::trim).filter(|d| !d.is_empty()) {
        Some(d) => destinos.push(d.to_string()),
        None => {
            destinos.push("255.255.255.255".to_string());
            if let Some(dir) = difusion_dirigida() {
                destinos.push(dir);
            }
        }
    }

    let mut enviados = 0usize;
    let mut errores: Vec<String> = Vec::new();
    let pu = puerto();
    for d in &destinos {
        match sock.send_to(msg.as_bytes(), (d.as_str(), pu)) {
            Ok(n) => enviados += n,
            Err(e) => errores.push(format!("{d}: {e}")),
        }
    }
    if enviados == 0 {
        return Err(format!(
            "lan: no salió ningún anuncio ({})",
            errores.join("; ")
        ));
    }
    Ok(enviados.to_string())
}

/// Difusión dirigida del segmento local: `192.168.1.17` → `192.168.1.255`.
///
/// Se calcula con /24, que es lo que hay en las LAN domésticas y en el 100 % de
/// los casos que nos importan (la red de PCs viejos). Si algún día hay /16, el
/// broadcast global sigue estando ahí como respaldo.
fn difusion_dirigida() -> Option<String> {
    let ip = ip_local();
    let octetos: Vec<&str> = ip.split('.').collect();
    if octetos.len() == 4 {
        Some(format!("{}.{}.{}.255", octetos[0], octetos[1], octetos[2]))
    } else {
        None
    }
}

/// Escucha anuncios durante `segundos` y devuelve los nodos vistos.
///
/// Salida: un registro por nodo, separados por `~`; dentro, `clave=valor`
/// separados por `|`. Se añade `ip=` con la IP REAL de origen y `visto=` con el
/// epoch de recepción, porque son datos que el emisor no puede falsificar.
///
/// Un mismo nodo puede anunciarse varias veces durante la escucha: se queda la
/// última (la más fresca).
pub fn descubrir(segundos: u64) -> Result<String, String> {
    let puerto = puerto();
    // `LUMEN_LAN_BIND` permite escuchar en UNA interfaz concreta (p. ej.
    // 192.168.1.17) en vez de en todas. Hace falta cuando la máquina tiene
    // adaptadores virtuales (VPN, Hyper-V) y el broadcast entra por el que no
    // toca.
    let bind = std::env::var("LUMEN_LAN_BIND")
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "0.0.0.0".to_string());
    let sock = UdpSocket::bind((bind.as_str(), puerto)).map_err(|e| {
        format!("lan: no puedo escuchar en el puerto {puerto}: {e} (¿otro nodo ya escucha aquí?)")
    })?;
    if std::env::var("LUMEN_LAN_DEBUG").is_ok() {
        eprintln!("[lan] bind {bind}:{puerto} OK");
    }
    sock.set_read_timeout(Some(Duration::from_millis(400)))
        .map_err(|e| format!("lan: no puedo fijar timeout: {e}"))?;

    let limite = Instant::now() + Duration::from_secs(segundos.max(1));
    let mut vistos: BTreeMap<String, String> = BTreeMap::new();
    let mut buf = [0u8; 1024];
    let mut ciclos = 0u32;
    let mut descartes = 0u32;

    while Instant::now() < limite {
        match sock.recv_from(&mut buf) {
            Ok((n, origen)) => {
                let txt = String::from_utf8_lossy(&buf[..n]).to_string();
                if std::env::var("LUMEN_LAN_DEBUG").is_ok() {
                    eprintln!("[lan] recv {n} B de {origen}: {txt}");
                }
                let Some(campos) = analizar(&txt) else {
                    descartes += 1;
                    if std::env::var("LUMEN_LAN_DEBUG").is_ok() {
                        eprintln!("[lan] descartado (no es anuncio LUMEN1)");
                    }
                    continue;
                };
                // La clave para deduplicar es el id si lo hay; si no, la IP.
                let clave = campos
                    .get("id")
                    .cloned()
                    .unwrap_or_else(|| ip_de(&origen));
                vistos.insert(clave, componer(&campos, &origen));
            }
            // Timeout normal: el bucle comprueba el reloj y sigue.
            Err(ref e)
                if e.kind() == std::io::ErrorKind::WouldBlock
                    || e.kind() == std::io::ErrorKind::TimedOut =>
            {
                ciclos += 1;
                continue
            }
            Err(e) => return Err(format!("lan: error escuchando: {e}")),
        }
    }

    if std::env::var("LUMEN_LAN_DEBUG").is_ok() {
        eprintln!(
            "[lan] fin: {} nodo(s), {ciclos} timeout(s), {descartes} descarte(s)",
            vistos.len()
        );
    }
    Ok(vistos.into_values().collect::<Vec<_>>().join("~"))
}

/// IP local de salida (la que usa el sistema para ir hacia fuera).
///
/// No se lee de `/proc` ni de la configuración: se abre un socket UDP y se
/// pregunta al sistema a qué dirección quedaría enlazado. Funciona igual en
/// Windows y en Linux, no genera tráfico (UDP connect no envía nada) y no
/// necesita permisos. Si no hay ruta, devuelve vacío — nunca una IP inventada.
pub fn ip_local() -> String {
    UdpSocket::bind("0.0.0.0:0")
        .and_then(|s| {
            s.connect("8.8.8.8:80")?;
            s.local_addr()
        })
        .map(|a| a.ip().to_string())
        .unwrap_or_default()
}

/// ¿El paquete es un anuncio nuestro? Devuelve el mapa de campos, o None.
fn analizar(txt: &str) -> Option<BTreeMap<String, String>> {
    let linea = txt.lines().next()?.trim();
    let mut partes = linea.split('|');
    if partes.next()? != MARCA {
        return None;
    }
    let mut campos = BTreeMap::new();
    for p in partes {
        if let Some((k, v)) = p.split_once('=') {
            let k = k.trim().to_ascii_lowercase();
            if !k.is_empty() {
                campos.insert(k, v.trim().to_string());
            }
        }
    }
    if campos.is_empty() {
        return None;
    }
    Some(campos)
}

fn ip_de(addr: &SocketAddr) -> String {
    addr.ip().to_string()
}

/// Reconstruye el registro de un nodo, con los campos que el emisor no controla.
fn componer(campos: &BTreeMap<String, String>, origen: &SocketAddr) -> String {
    let mut salida = campos.clone();
    salida.insert("ip".to_string(), ip_de(origen));
    salida.insert(
        "visto".to_string(),
        format!("{}", epoch_seg()),
    );
    salida
        .iter()
        .map(|(k, v)| format!("{k}={v}"))
        .collect::<Vec<_>>()
        .join("|")
}

fn epoch_seg() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn analiza_un_anuncio_bien_formado() {
        let c = analizar("LUMEN1|id=L13|port=8140|ver=0.3.2").expect("debe analizar");
        assert_eq!(c.get("id").map(String::as_str), Some("L13"));
        assert_eq!(c.get("port").map(String::as_str), Some("8140"));
    }

    #[test]
    fn ignora_trafico_ajeno() {
        assert!(analizar("hola que tal").is_none());
        assert!(analizar("{\"json\":1}").is_none());
        assert!(analizar("").is_none());
        // Marca correcta pero sin campos: tampoco es un anuncio válido.
        assert!(analizar("LUMEN1").is_none());
    }

    #[test]
    fn el_analisis_no_se_come_valores_con_igual() {
        let c = analizar("LUMEN1|id=X|nota=a=b").expect("debe analizar");
        assert_eq!(c.get("id").map(String::as_str), Some("X"));
        assert_eq!(c.get("nota").map(String::as_str), Some("a=b"));
    }

    #[test]
    fn compone_con_la_ip_de_origen_no_con_la_dicha() {
        let mut c = BTreeMap::new();
        c.insert("id".to_string(), "L13".to_string());
        c.insert("ip".to_string(), "10.0.0.9".to_string()); // mentira del emisor
        let addr: SocketAddr = "192.168.1.17:1234".parse().unwrap();
        let s = componer(&c, &addr);
        assert!(s.contains("ip=192.168.1.17"), "debe mandar la real: {s}");
        assert!(!s.contains("10.0.0.9"), "no debe colar la del emisor: {s}");
    }

    /// Integración real: alguien escucha en este equipo, otro anuncia, y el
    /// anuncio llega. Usa los sockets de verdad (no hay mock): si esto pasa,
    /// el descubrimiento funciona en este sistema operativo.
    #[test]
    fn anuncio_y_escucha_en_el_mismo_equipo() {
        let escucha = std::thread::spawn(|| descubrir(4));
        std::thread::sleep(Duration::from_millis(400));
        let enviados = anunciar("id=TEST-LAN|port=8140|ver=0.0.0|host=probe")
            .expect("el anuncio debe salir");
        assert!(enviados.parse::<usize>().unwrap_or(0) > 0);
        let vistos = escucha.join().expect("hilo de escucha").expect("descubrir");
        assert!(
            vistos.contains("id=TEST-LAN"),
            "el anuncio no volvió al mismo equipo; vistos={vistos:?}"
        );
        assert!(vistos.contains("port=8140"), "vistos={vistos:?}");
    }
}
