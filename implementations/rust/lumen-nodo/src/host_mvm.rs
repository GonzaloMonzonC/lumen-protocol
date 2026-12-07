//! Destino sobre el host de la MVM: los SETs aterrizan en la PDB.
//!
//! `MemoryHost::from_sqlite` (feature `sqlite`, activa por defecto) abre la
//! base, carga lo que hay y **persiste cada `set()`** en `_globals`. Es el
//! mismo host que usa Poli, así que un nodo y un agente escriben con la misma
//! semántica y el mismo formato de subkey.
//!
//! Se declara en un módulo aparte y detrás de feature para que el binario
//! pueda compilarse sin sqlite (nodo mínimo embebido).

use lumen_mlight::{Host, MemoryHost, Subscript};
use lumen_mlight::Value;

use crate::destino::Destino;

/// Convierte un subíndice de texto al tipo M: entero si lo parece, cadena si no.
///
/// La regla importa: `^A(1)` y `^A("1")` son claves DISTINTAS en MUMPS, y el
/// decode del host preserva el tipo desde el fix de `3528f30`. Si aquí
/// metiéramos todo como cadena, un nodo escribiría en una clave que el agente
/// no lee. Por eso el número se reconoce como número.
fn sub_de_texto(s: &str) -> Subscript {
    if let Ok(n) = s.parse::<f64>() {
        // Solo si el texto ES el número (evita "1.0"->1 y "+1"->1 sorpresas).
        if formato_canonico(n) == s {
            return Subscript::Number(n);
        }
    }
    Subscript::String(s.to_string())
}

/// Representación de un número que `parse::<f64>()` aceptaría sin cambios.
fn formato_canonico(n: f64) -> String {
    if n.fract() == 0.0 && n.abs() < 1e15 {
        format!("{}", n as i64)
    } else {
        format!("{n}")
    }
}

/// Host de la MVM como destino de las escrituras de red.
pub struct DestinoMvm {
    host: MemoryHost,
    /// Si el nodo es de solo lectura, se niega a escribir (rol/perfil).
    solo_lectura: bool,
    /// Qué motor está sirviendo de verdad (para poder decirlo en voz alta).
    motor: crate::profile::Storage,
}

impl DestinoMvm {
    /// Abre la PDB con SQLite (carga en RAM, persistencia por fila).
    ///
    /// Falla si la base no se puede abrir: preferimos no arrancar antes que
    /// arrancar escribiendo en el vacío.
    pub fn abrir_sqlite(ruta_pdb: &str, solo_lectura: bool) -> Result<Self, String> {
        let host = MemoryHost::from_sqlite(ruta_pdb)
            .map_err(|e| format!("no se pudo abrir la PDB {ruta_pdb}: {e}"))?;
        Ok(Self {
            host,
            solo_lectura,
            motor: crate::profile::Storage::Sqlite,
        })
    }

    /// Abre la PDB con LMDB (mmap directo, sin precarga a RAM).
    ///
    /// ⚠️ Recibe un **directorio**, no un fichero: LMDB trabaja sobre un
    /// entorno (`data.mdb` + `lock.mdb` dentro).
    #[cfg(feature = "motor-lmdb")]
    pub fn abrir_lmdb(dir: &str, solo_lectura: bool) -> Result<Self, String> {
        let host = MemoryHost::from_lmdb(dir)
            .map_err(|e| format!("no se pudo abrir el entorno LMDB {dir}: {e}"))?;
        Ok(Self {
            host,
            solo_lectura,
            motor: crate::profile::Storage::Lmdb,
        })
    }

    /// Abre según lo que diga el perfil. Es la única puerta que debe usarse.
    pub fn abrir(ruta: &str, motor: crate::profile::Storage, solo_lectura: bool) -> Result<Self, String> {
        match motor {
            crate::profile::Storage::Sqlite => Self::abrir_sqlite(ruta, solo_lectura),
            #[cfg(feature = "motor-lmdb")]
            crate::profile::Storage::Lmdb => Self::abrir_lmdb(ruta, solo_lectura),
            #[cfg(not(feature = "motor-lmdb"))]
            crate::profile::Storage::Lmdb => {
                Err("storage=lmdb pero el binario se compilo sin 'motor-lmdb'".to_string())
            }
        }
    }

    /// Abre el destino con opciones de durabilidad.
    ///
    /// `lmdb_nosync` solo afecta a LMDB: desactiva el fsync por escritura.
    /// Es para benchmarks/tests (mucho más rápido), **no** para producción:
    /// una caída del sistema puede perder las últimas transacciones.
    pub fn abrir_con_opciones(
        ruta: &str,
        motor: crate::profile::Storage,
        solo_lectura: bool,
        lmdb_nosync: bool,
    ) -> Result<Self, String> {
        match motor {
            crate::profile::Storage::Sqlite => Self::abrir_sqlite(ruta, solo_lectura),
            #[cfg(feature = "motor-lmdb")]
            crate::profile::Storage::Lmdb => {
                let host = MemoryHost::from_lmdb_con_durabilidad(ruta, lmdb_nosync)
                    .map_err(|e| format!("no se pudo abrir el entorno LMDB {ruta}: {e}"))?;
                Ok(Self {
                    host,
                    solo_lectura,
                    motor: crate::profile::Storage::Lmdb,
                })
            }
            #[cfg(not(feature = "motor-lmdb"))]
            crate::profile::Storage::Lmdb => {
                Err("storage=lmdb pero el binario se compilo sin 'motor-lmdb'".to_string())
            }
        }
    }

    /// Qué motor está sirviendo de verdad.
    pub fn motor(&self) -> crate::profile::Storage {
        self.motor
    }

    /// Lectura, para verificar tras escribir.
    pub fn leer(&self, ns: &str, subs: &[String]) -> Option<String> {
        let subs_m: Vec<Subscript> = subs.iter().map(|s| sub_de_texto(s)).collect();
        self.host
            .get(ns, &subs_m)
            .ok()
            .flatten()
            .map(|v| v.as_string())
    }

    /// `$D` del nodo, para comprobar que existe lo que acabamos de escribir.
    pub fn existe(&self, ns: &str, subs: &[String]) -> u8 {
        let subs_m: Vec<Subscript> = subs.iter().map(|s| sub_de_texto(s)).collect();
        self.host.data(ns, &subs_m).unwrap_or(0)
    }

    /// El host de la MVM (para leer el registro de flota con `$O`).
    pub fn host(&self) -> &MemoryHost {
        &self.host
    }
}

impl Destino for DestinoMvm {
    fn set(&mut self, ns: &str, subs: &[String], valor: &str) -> Result<usize, String> {
        let subs_m: Vec<Subscript> = subs.iter().map(|s| sub_de_texto(s)).collect();
        self.host
            .set(ns, &subs_m, Value::String(valor.to_string()))?;
        Ok(subs_m.len())
    }

    fn acepta_escrituras(&self) -> bool {
        !self.solo_lectura
    }
}

impl crate::cadena::EstadoCadena for DestinoMvm {
    fn ultima(&self, serie: &crate::cadena::Serie) -> Option<u64> {
        let subs = vec![
            serie.ns.clone(),
            serie.clave.join("/"),
            "ultima".to_string(),
        ];
        self.leer(crate::cadena::NS_CADENA, &subs)?
            .parse::<u64>()
            .ok()
    }

    fn hash_ultimo(&self, serie: &crate::cadena::Serie) -> Option<String> {
        let subs = vec![serie.ns.clone(), serie.clave.join("/"), "hash".to_string()];
        self.leer(crate::cadena::NS_CADENA, &subs)
    }

    fn guardar(
        &mut self,
        serie: &crate::cadena::Serie,
        numero: u64,
        hash: &str,
    ) -> Result<(), String> {
        let base = vec![serie.ns.clone(), serie.clave.join("/")];
        let mut s_ultima = base.clone();
        s_ultima.push("ultima".to_string());
        let mut s_hash = base;
        s_hash.push("hash".to_string());
        self.set(crate::cadena::NS_CADENA, &s_ultima, &numero.to_string())?;
        self.set(crate::cadena::NS_CADENA, &s_hash, hash)?;
        Ok(())
    }

    fn hashes_del_bloque(
        &self,
        serie: &crate::cadena::Serie,
        bloque: u64,
    ) -> Option<Vec<String>> {
        let primero = bloque
            .checked_sub(1)?
            .checked_mul(crate::cadena::MUESTRAS_POR_BLOQUE)?
            .checked_add(1)?;
        let mut hashes = Vec::with_capacity(crate::cadena::MUESTRAS_POR_BLOQUE as usize);
        for n in primero..primero + crate::cadena::MUESTRAS_POR_BLOQUE {
            let mut subs = serie.clave.clone();
            subs.push(n.to_string());
            let texto = self.leer(&serie.ns, &subs)?;
            let hash = match crate::cadena::MuestraFirmada::desde_texto(&texto) {
                Some(mf) => mf.cadena.hash,
                None => crate::cadena::MuestraEncadenada::desde_texto(&texto)?.hash,
            };
            hashes.push(hash);
        }
        Some(hashes)
    }

    fn guardar_sello(
        &mut self,
        serie: &crate::cadena::Serie,
        sello: &crate::cadena::SelloFirmado,
    ) -> Result<(), String> {
        let subs = vec![
            serie.ns.clone(),
            serie.clave.join("/"),
            "sello".to_string(),
            sello.bloque.to_string(),
        ];
        self.set(
            crate::cadena::NS_CADENA,
            &subs,
            &sello.a_texto(),
        )?;
        Ok(())
    }

    fn aplicar_frame(
        &mut self,
        w: &crate::aplicar::Escritura,
        firmante: Option<&crate::identidad::Identidad>,
        log: &mut dyn FnMut(&str),
    ) -> Result<crate::destino::Aplicado, crate::aplicar::ErrorAplicar> {
        crate::cadena::aplicar_encadenado_destino(self, w, firmante, log)
    }
}

/// Destino compartido entre hilos de conexión.
///
/// Serializa **cada acceso** al `DestinoMvm` con un mutex. Eso permite que el
/// handshake, la lectura y la verificación de firma de varias conexiones corran
/// en paralelo, aunque las escrituras al almacén sigan serializadas por el
/// motor (SQLite/LMDB tienen un solo escritor).
///
/// Para series distintas no hay contención de cadena: cada `^CADENA(ns,serie)`
/// es independiente. Dos conexiones escribiendo **la misma serie** deben
/// ordenarse fuera de este wrapper (sharding/afinidad por serie); hoy el nodo
/// no lo hace y el llamador debe asumirlo.
#[derive(Clone)]
pub struct DestinoCompartido(std::sync::Arc<std::sync::Mutex<DestinoMvm>>);

impl DestinoCompartido {
    pub fn nuevo(destino: DestinoMvm) -> Self {
        Self(std::sync::Arc::new(std::sync::Mutex::new(destino)))
    }

    fn candado(&self) -> std::sync::MutexGuard<'_, DestinoMvm> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }
}

impl Destino for DestinoCompartido {
    fn set(&mut self, ns: &str, subs: &[String], valor: &str) -> Result<usize, String> {
        self.candado().set(ns, subs, valor)
    }

    fn acepta_escrituras(&self) -> bool {
        self.candado().acepta_escrituras()
    }
}

impl crate::cadena::EstadoCadena for DestinoCompartido {
    fn ultima(&self, serie: &crate::cadena::Serie) -> Option<u64> {
        self.candado().ultima(serie)
    }

    fn hash_ultimo(&self, serie: &crate::cadena::Serie) -> Option<String> {
        self.candado().hash_ultimo(serie)
    }

    fn guardar(
        &mut self,
        serie: &crate::cadena::Serie,
        numero: u64,
        hash: &str,
    ) -> Result<(), String> {
        self.candado().guardar(serie, numero, hash)
    }
}

/// Destino **shardeado** por serie: N almacenes independientes.
///
/// La muestra y su estado `^CADENA` se enrutan con la misma clave estable
/// (`ns` + `Serie::etiqueta`), así que caen en el mismo shard y conservan el
/// orden de esa cadena. Series distintas pueden escribir en paralelo porque
/// cada shard tiene su propio `Mutex` y su propio motor SQLite/LMDB.
///
/// El shard 0 conserva además el registro `^FLOTA` que se leyó al arrancar.
#[derive(Clone)]
pub struct DestinoShard {
    shards: std::sync::Arc<Vec<std::sync::Arc<std::sync::Mutex<DestinoMvm>>>>,
    /// Un lock por serie: dos conexiones de la MISMA serie no intercalan
    /// `ultima/hash/set/guardar`. Series distintas no se bloquean entre sí
    /// (solo comparten el mutex de su shard al tocar el almacén).
    series_locks: std::sync::Arc<
        std::sync::Mutex<
            std::collections::HashMap<String, std::sync::Arc<std::sync::Mutex<()>>>,
        >,
    >,
}

impl DestinoShard {
    pub fn de_unico(destino: DestinoMvm) -> Self {
        Self {
            shards: std::sync::Arc::new(vec![std::sync::Arc::new(std::sync::Mutex::new(destino))]),
            series_locks: std::sync::Arc::new(std::sync::Mutex::new(
                std::collections::HashMap::new(),
            )),
        }
    }

    /// Abre `n` shards: el 0 recibe el `DestinoMvm` ya abierto (con `^FLOTA`);
    /// los demás se crean como `<ruta>.shard1..<n-1>`.
    pub fn abrir(
        primero: DestinoMvm,
        ruta: &str,
        storage: crate::profile::Storage,
        n: usize,
        solo_lectura: bool,
        lmdb_nosync: bool,
    ) -> Result<Self, String> {
        if n == 0 {
            return Err("shards debe ser >= 1".into());
        }
        let mut v = Vec::with_capacity(n);
        v.push(std::sync::Arc::new(std::sync::Mutex::new(primero)));
        for i in 1..n {
            let ruta_i = format!("{ruta}.shard{i}");
            let d = DestinoMvm::abrir_con_opciones(&ruta_i, storage, solo_lectura, lmdb_nosync)
                .map_err(|e| format!("shard {i} ({ruta_i}): {e}"))?;
            v.push(std::sync::Arc::new(std::sync::Mutex::new(d)));
        }
        Ok(Self {
            shards: std::sync::Arc::new(v),
            series_locks: std::sync::Arc::new(std::sync::Mutex::new(
                std::collections::HashMap::new(),
            )),
        })
    }

    /// Shard 0, donde vive `^FLOTA`; se usa al arrancar para leer el registro.
    pub fn host0(&self) -> std::sync::MutexGuard<'_, DestinoMvm> {
        self.shards[0].lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Lee un valor enrutando por la serie, como `Leer` en el shard correcto.
    pub fn leer(&self, ns: &str, subs: &[String]) -> Option<String> {
        let idx = crate::cadena::Serie::desde_subs(ns, subs)
            .map(|(s, _)| self.indice_serie(&s))
            .unwrap_or(0);
        self.con_shard(idx, |d| d.leer(ns, subs))
    }

    fn indice_serie(&self, serie: &crate::cadena::Serie) -> usize {
        // FNV-1a estable (no depende del `Hasher` de la versión de Rust), para
        // que un reinicio enrute la misma serie al mismo shard.
        let etiqueta = serie.etiqueta();
        let mut h: u64 = 0xcbf2_9ce4_8422_2325;
        for b in serie
            .ns
            .as_bytes()
            .iter()
            .chain(std::iter::once(&0xff))
            .chain(etiqueta.as_bytes().iter())
        {
            h ^= u64::from(*b);
            h = h.wrapping_mul(0x0000_0100_0000_01b3);
        }
        (h as usize) % self.shards.len()
    }

    fn con_shard<T>(
        &self,
        idx: usize,
        f: impl FnOnce(&mut DestinoMvm) -> T,
    ) -> T {
        let mut g = self.shards[idx].lock().unwrap_or_else(|e| e.into_inner());
        f(&mut g)
    }

    fn candado_serie(
        &self,
        serie: &crate::cadena::Serie,
    ) -> std::sync::Arc<std::sync::Mutex<()>> {
        let key = format!("{}::{}", serie.ns, serie.etiqueta());
        let mut map = self
            .series_locks
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        map.entry(key)
            .or_insert_with(|| std::sync::Arc::new(std::sync::Mutex::new(())))
            .clone()
    }
}

impl Destino for DestinoShard {
    fn set(&mut self, ns: &str, subs: &[String], valor: &str) -> Result<usize, String> {
        // La muestra lleva el número como último subíndice; el estado ^CADENA
        // va por `guardar`, que enruta con la `Serie` directamente.
        let idx = crate::cadena::Serie::desde_subs(ns, subs)
            .map(|(s, _)| self.indice_serie(&s))
            .unwrap_or(0);
        self.con_shard(idx, |d| d.set(ns, subs, valor))
    }

    fn acepta_escrituras(&self) -> bool {
        self.shards
            .iter()
            .all(|s| s.lock().unwrap_or_else(|e| e.into_inner()).acepta_escrituras())
    }
}

impl crate::cadena::EstadoCadena for DestinoShard {
    fn ultima(&self, serie: &crate::cadena::Serie) -> Option<u64> {
        self.con_shard(self.indice_serie(serie), |d| d.ultima(serie))
    }

    fn hash_ultimo(&self, serie: &crate::cadena::Serie) -> Option<String> {
        self.con_shard(self.indice_serie(serie), |d| d.hash_ultimo(serie))
    }

    fn guardar(
        &mut self,
        serie: &crate::cadena::Serie,
        numero: u64,
        hash: &str,
    ) -> Result<(), String> {
        self.con_shard(self.indice_serie(serie), |d| d.guardar(serie, numero, hash))
    }

    fn aplicar_frame(
        &mut self,
        w: &crate::aplicar::Escritura,
        firmante: Option<&crate::identidad::Identidad>,
        log: &mut dyn FnMut(&str),
    ) -> Result<crate::destino::Aplicado, crate::aplicar::ErrorAplicar> {
        let (serie, _) = crate::cadena::Serie::desde_subs(&w.ns, &w.subs)?;
        let candado = self.candado_serie(&serie);
        let _guard = candado.lock().unwrap_or_else(|e| e.into_inner());
        crate::cadena::aplicar_encadenado_destino(self, w, firmante, log)
    }

    fn hashes_del_bloque(
        &self,
        serie: &crate::cadena::Serie,
        bloque: u64,
    ) -> Option<Vec<String>> {
        self.con_shard(self.indice_serie(serie), |d| d.hashes_del_bloque(serie, bloque))
    }

    fn guardar_sello(
        &mut self,
        serie: &crate::cadena::Serie,
        sello: &crate::cadena::SelloFirmado,
    ) -> Result<(), String> {
        self.con_shard(self.indice_serie(serie), |d| d.guardar_sello(serie, sello))
    }
}

/// Registro de flota leído de la PDB.
///
/// Formato: `^FLOTA(<ns>, <barco>, "clave")` = clave pública Ed25519 del barco
/// y `^FLOTA(<ns>, <barco>, "certificado")` = línea del certificado firmado por
/// la raíz del armador.
///
/// El `ns` es el namespace donde el barco publica (p.ej. `FLOTA`), de modo que
/// un mismo nodo puede servir a varias flotas sin mezclarlas.
#[derive(Debug, Default)]
pub struct RegistroPdb {
    barcos: std::collections::HashMap<String, crate::entrada::BarcoConocido>,
}

impl RegistroPdb {
    pub fn len(&self) -> usize {
        self.barcos.len()
    }
    pub fn is_empty(&self) -> bool {
        self.barcos.is_empty()
    }
    /// Todos los barcos del registro, para construir el conjunto de peers.
    pub fn barcos(&self) -> &std::collections::HashMap<String, crate::entrada::BarcoConocido> {
        &self.barcos
    }
    /// Alta directa (operaciones/tests); en producción se llena desde `^FLOTA`.
    pub fn insertar(&mut self, nombre: impl Into<String>, barco: crate::entrada::BarcoConocido) {
        self.barcos.insert(nombre.into(), barco);
    }

    /// Busca un barco por su **clave pública** (hex), que es como llega la
    /// identidad en un anuncio de descubrimiento (ADR-004).
    ///
    /// El registro indexa por nombre, así que se recorre. La comparación es
    /// insensible a mayúsculas: el hex del anuncio y el de `^FLOTA` pueden
    /// haberse escrito con distinto caso.
    pub fn por_clave(&self, clave_hex: &str) -> Option<&crate::entrada::BarcoConocido> {
        let buscada = clave_hex.trim().to_ascii_lowercase();
        if buscada.is_empty() {
            return None;
        }
        self.barcos
            .values()
            .find(|b| b.clave.trim().to_ascii_lowercase() == buscada)
    }

    /// ¿La clave es de esta flota? Es la pregunta que decide `confianza=si`.
    pub fn contiene_clave(&self, clave_hex: &str) -> bool {
        self.por_clave(clave_hex).is_some()
    }
}

impl crate::entrada::RegistroFlota for RegistroPdb {
    fn barco(&self, nombre: &str) -> Option<crate::entrada::BarcoConocido> {
        self.barcos.get(nombre).cloned()
    }
}

/// Carga el registro de flota de la PDB.
///
/// Formato: `^FLOTA(<barco>, "clave")` y `^FLOTA(<barco>, "certificado")`.
///
/// El namespace se fija por convenio (`FLOTA`) en vez de descubrirlo recorriendo
/// todos los namespaces: recorrer la PDB entera al arrancar para adivinar dónde
/// está el registro es caro y frágil, y el registro de flota es algo que el
/// operador conoce. Los barcos se descubren con `$O` sobre `^FLOTA`.
pub fn registro_de_flota(host: &MemoryHost) -> RegistroPdb {
    use lumen_mlight::Subscript;
    let mut reg = RegistroPdb::default();

    // $O(^FLOTA("")) para recorrer los barcos.
    let mut actual: Option<Subscript> = None;
    loop {
        let barco = match host
            .order(NS_FLOTA, &[], actual.as_ref(), 1)
            .ok()
            .flatten()
        {
            Some(s) => s,
            None => break,
        };
        let nombre = match &barco {
            Subscript::String(s) => s.clone(),
            Subscript::Number(n) => n.to_string(),
        };
        actual = Some(barco);

        let clave = host
            .get(NS_FLOTA, &[Subscript::String(nombre.clone()), Subscript::String("clave".into())])
            .ok()
            .flatten()
            .map(|v| v.as_string());
        let cert = host
            .get(
                NS_FLOTA,
                &[Subscript::String(nombre.clone()), Subscript::String("certificado".into())],
            )
            .ok()
            .flatten()
            .map(|v| v.as_string());
        let ml_dsa = host
            .get(
                NS_FLOTA,
                &[Subscript::String(nombre.clone()), Subscript::String("ml_dsa".into())],
            )
            .ok()
            .flatten()
            .map(|v| v.as_string())
            .filter(|s| !s.trim().is_empty());

        let revocado = host
            .get(
                NS_FLOTA,
                &[
                    Subscript::String(nombre.clone()),
                    Subscript::String("revocado".into()),
                ],
            )
            .ok()
            .flatten()
            .map(|v| v.as_string())
            .map(|s| {
                let s = s.trim().to_ascii_lowercase();
                s == "1" || s == "true" || s == "si" || s == "sí"
            })
            .unwrap_or(false);
        if revocado {
            continue;
        }

        // ADR-003 describe una flota con raíz: clave + certificado emitido por
        // el armador. Una LAN sin PKI usa el modelo `pin` (TOFU): se conoce la
        // clave del par, no hay certificado que la acredite. Antes esto se
        // descartaba en silencio, así que sembrar `^FLOTA(<nodo>,"clave")` no
        // servía de nada y todo entraba como no confiable (visto el 7-dic-2026).
        //
        // Se acepta la entrada con certificado vacío = «clave conocida, sin
        // flota». NO se relaja la verificación de flota: quien necesite probar
        // pertenencia (entrada.rs) sigue exigiendo certificado y falla sin él.
        if let Some(clave) = clave {
            if !clave.trim().is_empty() {
                reg.barcos.insert(
                    nombre,
                    crate::entrada::BarcoConocido {
                        clave: clave.trim().to_string(),
                        certificado: cert.unwrap_or_default().trim().to_string(),
                        ml_dsa: ml_dsa.map(|m| m.trim().to_string()),
                    },
                );
            }
        }
    }
    reg
}

/// Namespace por convenio del registro de flota.
pub const NS_FLOTA: &str = "FLOTA";

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn el_registro_acepta_clave_conocida_sin_certificado() {
        // Modelo `pin` de una LAN sin PKI: se conoce la clave y no hay
        // certificado. Debe entrar (y `contiene_clave` debe verla).
        let mut r = RegistroPdb::default();
        r.insertar(
            "LAN1",
            crate::entrada::BarcoConocido {
                clave: "ab".repeat(32),
                certificado: String::new(),
                ml_dsa: None,
            },
        );
        assert!(r.contiene_clave(&"ab".repeat(32)));
        assert_eq!(r.por_clave(&"ab".repeat(32)).unwrap().certificado, "");
    }

    #[test]
    fn el_registro_encuentra_por_clave_y_no_por_nombre() {
        let mut r = RegistroPdb::default();
        r.insertar(
            "ESTRELLA",
            crate::entrada::BarcoConocido {
                clave: "AB".repeat(32),
                certificado: "cert".into(),
                ml_dsa: None,
            },
        );
        r.insertar(
            "SIRIUS",
            crate::entrada::BarcoConocido {
                clave: "cd".repeat(32),
                certificado: "cert".into(),
                ml_dsa: None,
            },
        );
        // Case-insensitive: el anuncio puede traer otro caso.
        assert!(r.contiene_clave(&"ab".repeat(32)));
        assert!(r.contiene_clave(&"CD".repeat(32)));
        assert!(!r.contiene_clave(&"ee".repeat(32)));
        assert!(r.contiene_clave(&format!("  {}  ", "Ab".repeat(32))));
        // Vacío nunca es de la flota.
        assert!(!r.contiene_clave(""));
        assert_eq!(r.por_clave(&"ab".repeat(32)).unwrap().certificado, "cert");
    }

    #[test]
    fn sub_entero_se_reconoce() {
        assert_eq!(sub_de_texto("1"), Subscript::Number(1.0));
        assert_eq!(sub_de_texto("42"), Subscript::Number(42.0));
        assert_eq!(sub_de_texto("-7"), Subscript::Number(-7.0));
    }

    #[test]
    fn sub_que_parece_numero_pero_no_lo_es_queda_cadena() {
        // "1.0" -> el canónico es "1", no coincide: se deja como cadena.
        assert_eq!(sub_de_texto("1.0"), Subscript::String("1.0".into()));
        assert_eq!(sub_de_texto("+1"), Subscript::String("+1".into()));
        assert_eq!(sub_de_texto("007"), Subscript::String("007".into()));
    }

    #[test]
    fn sub_de_texto_queda_cadena() {
        assert_eq!(sub_de_texto("lat"), Subscript::String("lat".into()));
        assert_eq!(sub_de_texto("BARCO-1"), Subscript::String("BARCO-1".into()));
    }

    #[test]
    fn sub_decimal_se_reconoce() {
        assert_eq!(sub_de_texto("41.38"), Subscript::Number(41.38));
    }

    #[test]
    fn pdb_temporal_escribe_y_lee() {
        let dir = std::env::temp_dir().join(format!("lumen-nodo-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let ruta = dir.join("t.db");
        let ruta_s = ruta.to_string_lossy().to_string();

        {
            let mut d = DestinoMvm::abrir_sqlite(&ruta_s, false).expect("abrir");
            d.set("FLOTA", &["BARCO".into(), "lat".into()], "41.38")
                .expect("set");
            assert_eq!(
                d.leer("FLOTA", &["BARCO".into(), "lat".into()]).as_deref(),
                Some("41.38")
            );
            assert_eq!(d.existe("FLOTA", &["BARCO".into(), "lat".into()]), 1);
        }
        // Reabrir: el dato debe seguir ahí (persistencia real, no RAM).
        {
            let d = DestinoMvm::abrir_sqlite(&ruta_s, false).expect("reabrir");
            assert_eq!(
                d.leer("FLOTA", &["BARCO".into(), "lat".into()]).as_deref(),
                Some("41.38"),
                "el dato debe persistir tras cerrar y reabrir"
            );
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn solo_lectura_no_escribe() {
        let dir = std::env::temp_dir().join(format!("lumen-nodo-ro-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let ruta = dir.join("ro.db").to_string_lossy().to_string();
        let mut d = DestinoMvm::abrir_sqlite(&ruta, true).expect("abrir");
        assert!(!d.acepta_escrituras());
        // El set directo al host sigue funcionando (es el trait, no la política);
        // la política la aplica `destino::aplicar`.
        assert!(d.set("A", &["k".into()], "v").is_ok());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// LMDB trabaja sobre un DIRECTORIO, no un fichero. Este test fija ese
    /// contrato y comprueba que lo escrito sobrevive a cerrar y reabrir el
    /// entorno (que es lo que hace un nodo al reiniciar).
    #[cfg(feature = "motor-lmdb")]
    #[test]
    fn lmdb_escribe_lee_y_persiste() {
        let dir = std::env::temp_dir().join(format!("lumen-nodo-lmdb-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let dir_s = dir.to_string_lossy().to_string();

        {
            let mut d = DestinoMvm::abrir_lmdb(&dir_s, false).expect("abrir lmdb");
            assert_eq!(d.motor(), crate::profile::Storage::Lmdb);
            d.set("FLOTA", &["BARCO".into(), "lat".into()], "41.38")
                .expect("set lmdb");
            assert_eq!(
                d.leer("FLOTA", &["BARCO".into(), "lat".into()]).as_deref(),
                Some("41.38")
            );
            assert_eq!(d.existe("FLOTA", &["BARCO".into(), "lat".into()]), 1);
        }
        // Reabrir el entorno: el dato debe seguir.
        {
            let d = DestinoMvm::abrir_lmdb(&dir_s, false).expect("reabrir lmdb");
            assert_eq!(
                d.leer("FLOTA", &["BARCO".into(), "lat".into()]).as_deref(),
                Some("41.38"),
                "LMDB debe persistir el SET tras cerrar y reabrir"
            );
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Un nodo que escribe por LMDB debe leer lo MISMO que escribiría por
    /// sqlite para el mismo `^NS(subs)`. Si divergen, el tipo de subíndice se
    /// está perdiendo en algún camino.
    #[cfg(feature = "motor-lmdb")]
    #[test]
    fn lmdb_y_sqlite_ven_la_misma_clave() {
        let base = std::env::temp_dir().join(format!("lumen-nodo-par-{}", std::process::id()));
        let dir_lmdb = base.join("lmdb");
        std::fs::create_dir_all(&dir_lmdb).unwrap();
        let ruta_sqlite = base.join("s.db").to_string_lossy().to_string();

        let mut por_lmdb =
            DestinoMvm::abrir_lmdb(&dir_lmdb.to_string_lossy(), false).expect("lmdb");
        let mut por_sqlite = DestinoMvm::abrir_sqlite(&ruta_sqlite, false).expect("sqlite");

        // Clave con subíndice numérico y con cadena: las dos deben coincidir.
        por_lmdb.set("T", &["1".into(), "lat".into()], "a").unwrap();
        por_sqlite.set("T", &["1".into(), "lat".into()], "a").unwrap();
        por_lmdb.set("T", &["BARCO".into()], "b").unwrap();
        por_sqlite.set("T", &["BARCO".into()], "b").unwrap();

        assert_eq!(
            por_lmdb.leer("T", &["1".into(), "lat".into()]),
            por_sqlite.leer("T", &["1".into(), "lat".into()]),
            "subindice numerico: lmdb y sqlite deben coincidir"
        );
        assert_eq!(
            por_lmdb.leer("T", &["BARCO".into()]),
            por_sqlite.leer("T", &["BARCO".into()]),
            "subindice cadena: lmdb y sqlite deben coincidir"
        );
        drop(por_lmdb);
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn sello_v2_se_guarda_y_verifica_en_pdb() {
        use crate::cadena::EstadoCadena;
        let dir = std::env::temp_dir().join(format!("lumen-nodo-sello-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let ruta = dir.join("s.db").to_string_lossy().to_string();
        let mut d = DestinoMvm::abrir_sqlite(&ruta, false).expect("abrir");
        let serie = crate::cadena::Serie {
            ns: "FLOTA".into(),
            clave: vec!["B1".into(), "lat".into()],
        };
        let hash = "a".repeat(64);
        let firma = "b".repeat(128);
        for n in 1..=crate::cadena::MUESTRAS_POR_BLOQUE {
            let mut subs = serie.clave.clone();
            subs.push(n.to_string());
            d.set("FLOTA", &subs, &format!("41.1||{hash}|{firma}"))
                .expect("muestra");
        }
        let hashes = d.hashes_del_bloque(&serie, 1).expect("hashes del bloque");
        assert_eq!(hashes.len(), crate::cadena::MUESTRAS_POR_BLOQUE as usize);
        let sello = crate::cadena::sello_bloque("", &hashes);
        let id = crate::identidad::Identidad::generar();
        let msg =
            crate::cadena::SelloFirmado::mensaje_canonico_v2("FLOTA", "B1/lat", 1, &sello);
        let sf = crate::cadena::SelloFirmado {
            bloque: 1,
            sello,
            firma: id.firmar_hex(&msg),
            firma_ml_dsa: Some(id.firmar_ml_dsa_hex(&msg)),
        };
        d.guardar_sello(&serie, &sf).expect("guardar sello");
        let leido = d
            .leer(
                crate::cadena::NS_CADENA,
                &[
                    "FLOTA".into(),
                    "B1/lat".into(),
                    "sello".into(),
                    "1".into(),
                ],
            )
            .expect("leer sello");
        let releido = crate::cadena::SelloFirmado::desde_texto(&leido).expect("parsear sello");
        assert!(releido
            .verificar_completa(
                &id.clave_publica_hex(),
                Some(&id.clave_publica_ml_dsa_hex()),
                "FLOTA",
                "B1/lat",
            )
            .is_ok());
        drop(d);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn barco_revocado_no_entra_en_el_registro() {
        use crate::cadena::EstadoCadena;
        use crate::destino::Destino;
        let dir = std::env::temp_dir().join(format!("lumen-nodo-rev-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let ruta = dir.join("rev.db").to_string_lossy().to_string();
        let mut d = DestinoMvm::abrir_sqlite(&ruta, false).expect("abrir");
        d.set(NS_FLOTA, &["B1".into(), "clave".into()], &"a".repeat(64))
            .unwrap();
        d.set(
            NS_FLOTA,
            &["B1".into(), "certificado".into()],
            "LUMEN-FLOTA/v2|A|B1|clave|firma|ml",
        )
        .unwrap();
        d.set(NS_FLOTA, &["B1".into(), "revocado".into()], "1")
            .unwrap();
        let reg = registro_de_flota(d.host());
        assert!(!reg.barcos().contains_key("B1"), "revocado no debe cargarse");
        d.set(NS_FLOTA, &["B1".into(), "revocado".into()], "0")
            .unwrap();
        let reg = registro_de_flota(d.host());
        assert!(reg.barcos().contains_key("B1"), "reactivado debe cargarse");
        drop(d);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn series_locks_son_por_serie() {
        use std::sync::Arc;

        let dir = std::env::temp_dir().join(format!("lumen-nodo-series-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let ruta = dir.join("s.db").to_string_lossy().to_string();
        let d = DestinoMvm::abrir_sqlite(&ruta, false).expect("abrir");
        let shard = DestinoShard::de_unico(d);

        let s1 = crate::cadena::Serie {
            ns: "FLOTA".into(),
            clave: vec!["B1".into(), "lat".into()],
        };
        let s1b = crate::cadena::Serie {
            ns: "FLOTA".into(),
            clave: vec!["B1".into(), "lat".into()],
        };
        let s2 = crate::cadena::Serie {
            ns: "FLOTA".into(),
            clave: vec!["B2".into(), "lat".into()],
        };

        let a = shard.candado_serie(&s1);
        let b = shard.candado_serie(&s1b);
        let c = shard.candado_serie(&s2);
        assert!(Arc::ptr_eq(&a, &b), "la misma serie comparte lock");
        assert!(!Arc::ptr_eq(&a, &c), "series distintas no comparten lock");
        drop(shard);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn sharding_reparte_muestras_y_lee_su_shard() {
        use crate::destino::Destino as _;

        let base = std::env::temp_dir().join(format!("lumen-nodo-shard-{}", std::process::id()));
        std::fs::create_dir_all(&base).unwrap();
        let ruta = base.join("base.db").to_string_lossy().to_string();
        let d0 = DestinoMvm::abrir_sqlite(&ruta, false).expect("abrir base");
        let mut shard = DestinoShard::abrir(
            d0,
            &ruta,
            crate::profile::Storage::Sqlite,
            4,
            false,
            false,
        )
        .expect("abrir shards");

        let mut escritos = Vec::new();
        for i in 0..20 {
            let subs = vec!["B".to_string(), format!("lat{i}"), "1".to_string()];
            let valor = format!("v{i}");
            shard.set("FLOTA", &subs, &valor).expect("set shard");
            escritos.push((subs, valor));
        }
        for (subs, valor) in &escritos {
            assert_eq!(
                shard.leer("FLOTA", subs).as_deref(),
                Some(valor.as_str()),
                "el shard debe devolver lo que se escribio"
            );
        }
        for i in 1..4 {
            assert!(
                std::path::Path::new(&format!("{ruta}.shard{i}")).exists(),
                "el shard {i} debe existir"
            );
        }
        let _ = std::fs::remove_dir_all(&base);
    }
}
