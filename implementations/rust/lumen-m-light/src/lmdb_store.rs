//! lmdb_store.rs — backend LMDB (feature "lmdb") para MemoryHost.
//!
//! Modo DIRECTO: las operaciones van contra LMDB (mmap) SIN precargar la PDB en
//! el BTreeMap → «solo el puntero en RAM» (RSS acotado por la caché del kernel;
//! medido en la DS216se: 2–4× más rápido que SQLite, hasta 14× en caliente).
//!
//! Layout de claves:  ns_bytes || 0x00 || encode_subkey(subs)
//!   - `ns` es ASCII sin 0x00 → el separador 0x00 es inequívoco.
//!   - subkey = encoding canónico del camino SQLite: 01+f64BE (nums) /
//!     02+ascii+FF (strings), y un 0xFF FINAL de formato (encode_subkey).
//!
//! ⚠️ Dos sutilezas del encoding (verificadas con tests 20-sep-2026):
//!   1) El 0xFF final es TERMINADOR del nodo: los descendientes de `subs`
//!      empiezan con byte 01/02 (< 0xFF) y ordenan ANTES del nodo. Para rangos
//!      de subárbol el prefijo va SIN ese terminador:
//!      rango = (P, P+0x00FF]  con P = ns||0||concat(encode_one_sub(subs)).
//!   2) El byte-order NO es el canónico de M para strings-prefijo ("ab" < "a" en
//!      bytes; "a" < "ab" canónico). Por eso $O enumera hijos con saltos de
//!      cursor (log n por hijo) y luego ordena con `canonical_cmp` igual que el
//!      host RAM → paridad exacta entre backends.
//!
//! Valores: value.as_string().as_bytes() — misma convención que la columna
//!   `value` de SQLite (el conversor SQLite→LMDB copia 1:1).
//!
//! Transacciones TSTART/TCOMMIT/TROLLBACK: write-behind anidables. Los writes
//! dentro de una txn se acumulan en memoria (con read-your-writes) y se aplican
//! al disco en UNA sola write-txn al TCOMMIT más externo → 1 fsync por txn
//! (los sets sueltos pagan ~70 ms de fsync cada uno en HDD; con TS/TC = 1).
//! TROLLBACK descarta el nivel SIN tocar disco. SET/KILL fuera de txn:
//! autocommit durable (semántica intacta). Sin atomicidad ante crash a mitad
//! de txn (se pierden los pendientes sin aplicar; el disco queda consistente).
//! put_many no se usa dentro de txns.
//!
//! Hechos en el hierro (19/20-sep-2026): heed 0.22 compila a armv7-unknown-
//! linux-musleabi (con wrapper tools/cc-arm.py + vendor-patch de lmdb-master-sys
//! para cross-builds desde Windows) y CORRE en la DS216se (kernel 3.2).
//! mapsize: LUMEN_LMDB_MAPSIZE_MB (default 1024; clamp ≤1400 en 32-bit).

use crate::host::{
    decode_subkey, decode_subkey_crudo, encode_one_sub, encode_one_sub_crudo, encode_subkey,
    first_sub_with_len, GlobalEntry,
};
use crate::value::num_canonico;
use crate::{Subscript, Value};
use heed::types::Bytes;
use heed::{Database, Env, EnvOpenOptions};
use std::ops::Bound;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;

/// Nivel de txn (write-behind): clave → (previo [None=no existía], nuevo [None=borrar]).
/// El "previo" se captura en el PRIMER toque de la clave dentro del nivel (visible
/// vía niveles externos + disco) → el merge de savepoint conserva el más antiguo
/// y el rollback externo restaura el estado pre-txn correcto.
#[derive(Clone, Default)]
struct TxnLevel {
    ops: std::collections::HashMap<Vec<u8>, (Option<Vec<u8>>, Option<Vec<u8>>)>,
}

/// Caché de hijos por nivel (para $O): clave = prefijo del parent.
struct OrderCache {
    version: u64,
    map: std::collections::HashMap<Vec<u8>, Vec<Subscript>>,
}

/// Siguiente (dir>=0) / anterior (dir<0) respecto a `current` en una lista de
/// hijos ordenada canónicamente (misma semántica que el host RAM).
fn order_search(
    list: &[Subscript],
    current: Option<&Subscript>,
    direction: i32,
) -> Option<Subscript> {
    if direction >= 0 {
        let start = match current {
            Some(cur) => list
                .partition_point(|c| c.canonical_cmp(cur) != std::cmp::Ordering::Greater),
            None => 0,
        };
        list.get(start).cloned()
    } else {
        let end = match current {
            Some(cur) => list.partition_point(|c| c.canonical_cmp(cur) == std::cmp::Ordering::Less),
            None => list.len(),
        };
        end.checked_sub(1).and_then(|i| list.get(i).cloned())
    }
}

pub struct LmdbStore {
    env: Env,
    db: Database<Bytes, Bytes>,
    /// Tamano actual del mapa, en MB. Crece si se llena (ver `crecer_si_lleno`).
    mapsize_mb: usize,
    /// Techo del mapa. En 32 bits lo impone el espacio de direcciones (~1400 MB);
    /// en 64 bits no hay techo practico.
    mapsize_max_mb: usize,
    /// Niveles de TSTART abiertos (write-behind), en orden cronológico.
    txns: Vec<TxnLevel>,
    /// Caché de hijos por parent para $O (invalidada por versión en cada write).
    /// ⚠️ Asume un único proceso escritor (modelo del nodo); otro proceso que
    /// escriba no la invalida (el modo LMDB del motor es de proceso único).
    order_cache: Mutex<OrderCache>,
    write_version: AtomicU64,
}

impl Clone for LmdbStore {
    fn clone(&self) -> Self {
        // Comparte el env (mismo proceso; modelo estándar de LMDB) y re-abre el
        // handle de la DB por nombre — barato, no toca ficheros.
        let rtxn = self.env.read_txn().expect("lmdb clone: read_txn");
        let db = self
            .env
            .open_database::<Bytes, Bytes>(&rtxn, Some("globals"))
            .expect("lmdb clone: open_database")
            .expect("lmdb clone: db globals existe");
        Self {
            env: self.env.clone(),
            db,
            mapsize_mb: self.mapsize_mb,
            mapsize_max_mb: self.mapsize_max_mb,
            txns: self.txns.clone(),
            order_cache: Mutex::new(OrderCache { version: 0, map: Default::default() }),
            write_version: AtomicU64::new(self.write_version.load(Ordering::Relaxed)),
        }
    }
}

/// Clave-prefijo SIN el 0xFF final de formato: ns || 0x00 || concat(encode_one_sub).
/// Es el prefijo que cubre el subárbol entero de `subs` (nodo + descendientes).
fn prefix_key(ns: &str, subs: &[Subscript]) -> Vec<u8> {
    let mut k = Vec::with_capacity(ns.len() + 1 + subs.len() * 10 + 2);
    k.extend_from_slice(ns.as_bytes());
    k.push(0);
    for s in subs {
        k.extend(encode_one_sub(s));
    }
    k
}

/// Clave exacta del nodo `subs`: prefix != + 0xFF final (= encode_subkey envuelto).
fn node_key(ns: &str, subs: &[Subscript]) -> Vec<u8> {
    let mut k = prefix_key(ns, subs);
    k.push(0xFF);
    k
}

/// Clave exacta dentro del índice del RAG (codificación cruda, ver
/// `ragidx_subkey`). Debe coincidir byte a byte con lo que lee `ragidx_get`.
fn ragidx_node_key(subs: &[Subscript]) -> Vec<u8> {
    let mut k = Vec::with_capacity(subs.len() * 10 + 12);
    k.extend_from_slice(b"RAGIDX");
    k.push(0);
    for s in subs {
        k.extend(encode_one_sub_crudo(s));
    }
    k.push(0xFF);
    k
}

/// Clave estilo python/qpdb (datos legacy): 0xFF tras CADA número y SIN
/// terminador final extra. Los datos escritos por qpdb/poli/python (y los
/// convertidos a LMDB desde SQLite) usan esta variante (compat 22-sep-2026).
fn legacy_variant_key(ns: &str, subs: &[Subscript]) -> Vec<u8> {
    let mut k = Vec::with_capacity(ns.len() + 1 + subs.len() * 10);
    k.extend_from_slice(ns.as_bytes());
    k.push(0);
    for s in subs {
        k.extend(encode_one_sub(s));
        if matches!(s, Subscript::Number(_)) {
            k.push(0xFF);
        }
    }
    k
}

/// ¿La clave `k` (completa, con ns) pertenece LÓGICAMENTE al subárbol `subs`?
/// Compara subscripts por VALOR (no por bytes) → cubre ambas convenciones.
///
/// ⚠️ La comparación va por la MISMA normalización que aplica el encoder
/// (`encode_one_sub` usa `numero()`): en disco `^G("12")` y `^G(12)` son la
/// MISMA clave, porque el encoder convierte el texto numérico en número al
/// escribir. Comparar tipos crudos (`String("12")` vs `Number(12)`) rompía el
/// recorte de memoria (12-dic-2026): el nodo escribe la historia con subscripts
/// STRING (`^SESSION("llm",cliente,sesión,"hist","12")`) y el KILL pide borrar
/// esa misma clave; el filtro veía `Number(12)` en disco, `String("12")` en la
/// petición, no casaba, y `kill_raw` devolvía **0 claves borradas sin error**
/// (el recorte avanzaba su contador igualmente → 28 mensajes vivos donde el
/// contrato dice 24, medido en el nodo neferu).
///
/// Se decodifica en CRUDO para no aplicar dos veces la regla de canonización y
/// para no mentir sobre lo que hay en disco; la equivalencia la resuelve
/// `mismo_nodo`, que es exactamente el criterio del encoder.
fn key_matches_subtree(k: &[u8], ns: &str, subs: &[Subscript]) -> bool {
    if let Some((kns, subkey)) = split_ns(k) {
        if kns != ns {
            return false;
        }
        let decoded = decode_subkey_crudo(subkey);
        decoded.len() >= subs.len()
            && decoded[..subs.len()]
                .iter()
                .zip(subs)
                .all(|(a, b)| mismo_nodo(a, b))
    } else {
        false
    }
}

/// ¿`a` y `b` designan el mismo nodo en disco? Mismo criterio que
/// `encode_one_sub`: si ambos tienen forma numérica, se comparan como números;
/// si no, como texto canónico. Así `String("03")`, `String("3")` y `Number(3)`
/// son el mismo nodo, que es lo que hace el encoder al escribir.
fn mismo_nodo(a: &Subscript, b: &Subscript) -> bool {
    match (a.numero(), b.numero()) {
        (Some(x), Some(y)) => x == y,
        (None, None) => a.canonico() == b.canonico(),
        _ => false,
    }
}

/// Devuelve (ns, subkey_bytes) de una clave. None si no hay separador (clave ajena).
fn split_ns(key: &[u8]) -> Option<(&str, &[u8])> {
    let i = key.iter().position(|b| *b == 0)?;
    std::str::from_utf8(&key[..i]).ok().map(|ns| (ns, &key[i + 1..]))
}

/// bytes → Value (misma política que la carga de SQLite: String).
fn bytes_to_value(b: &[u8]) -> Value {
    Value::cadena(String::from_utf8_lossy(b).into_owned())
}

fn map_err<E: std::fmt::Display>(what: &str, e: E) -> String {
    format!("LMDB {what}: {e}")
}

impl LmdbStore {
    /// Abre el store con la durabilidad por defecto.
    ///
    /// Compatibilidad: mantiene el comportamiento historico, que es leer
    /// `LUMEN_LMDB_NOSYNC` del entorno. **Para codigo nuevo usar
    /// [`open_con_durabilidad`]**, que hace la durabilidad explicita.
    pub fn open(dir: &str) -> Result<Self, String> {
        // NOSYNC opcional por entorno (LUMEN_LMDB_NOSYNC=1). Se conserva por
        // compatibilidad, pero el camino nuevo es el perfil de replicacion.
        let nosync = std::env::var("LUMEN_LMDB_NOSYNC")
            .map(|v| v == "1" || v.eq_ignore_ascii_case("true"))
            .unwrap_or(false);
        Self::open_con_durabilidad(dir, nosync)
    }

    /// Abre el store declarando la durabilidad **explicitamente**.
    ///
    /// `nosync = true` desactiva el `fsync` por commit. Medido en la NAS
    /// (ARMv7, disco lento): 71 ms por escritura con fsync frente a 0,41 ms sin
    /// el. 173x.
    ///
    /// Este es el unico sitio donde se decide. La variable de entorno solo se
    /// usa en [`open`] por compatibilidad, y no puede contradecir a quien llame
    /// aqui: hay una sola fuente de verdad por store.
    pub fn open_con_durabilidad(dir: &str, nosync: bool) -> Result<Self, String> {
        std::fs::create_dir_all(dir).map_err(|e| map_err(&format!("mkdir({dir})"), e))?;

        let pedido = std::env::var("LUMEN_LMDB_MAPSIZE_MB")
            .ok()
            .and_then(|v| v.trim().parse::<usize>().ok());
        let mut mapsize_mb: usize = match pedido {
            Some(v) => v,
            // Sin variable NO se pone un default plano de 1024 MB: en 32 bits ese
            // mapa se come el espacio de direcciones y el proceso muere al pedir
            // su primera asignacion grande («memory allocation of 1179648 bytes
            // failed» en la NAS, 7-dic-2026). Se deduce del fichero: 2x su tamaño,
            // mínimo 128 MB (suficiente para una PDB nueva).
            None => {
                // 02-ene-2027: en 64 bits era un 1024 PLANO, y una PDB que
                // crecia lo tocaba (data.mdb a 1.073.741.824 bytes exactos, la
                // carga del corpus del protocolo se quedo a 21.168 de 66.752
                // trozos sin decir nada de por que). Ahora se deduce del
                // fichero, como en 32 bits: 2x su tamano, minimo 128 MB.
                // `crecer_mapa()` sigue doblando si aun se llena.
                let f = std::path::Path::new(dir).join("data.mdb");
                let bytes = std::fs::metadata(&f).map(|m| m.len()).unwrap_or(0);
                let base = ((bytes / (1024 * 1024)) * 2).max(128) as usize;
                if cfg!(target_pointer_width = "32") { base.min(1400) } else { base }
            }
        };
        // 32-bit: el mapa debe caber en el espacio de direcciones (DS216se:
        // 2048 MB = ENOMEM; 1536 MB OK). Clamp de seguridad.
        if cfg!(target_pointer_width = "32") && mapsize_mb > 1400 {
            mapsize_mb = 1400;
        }
        // Techo del mapa. En 32 bits lo impone el espacio de direcciones; en
        // 64 bits no hay limite practico, asi que se deja crecer sin techo.
        let mapsize_max_mb: usize = if cfg!(target_pointer_width = "32") {
            1400
        } else {
            usize::MAX / (1024 * 1024)
        };

        let mut opts = EnvOpenOptions::new();
        // Lectores: el default de LMDB son 126, y cada proceso que muere con una
        // lectura abierta deja su slot ocupado (no se libera hasta el siguiente
        // reader_check). En la NAS eso se agotó el 7-dic: el nodo arrancó "sin
        // rutas" porque sus lecturas de ^CONFIG fallaban con MDB_READERS_FULL.
        // 512 slots cuestan ~32 KB de tabla y quitan el problema de raíz.
        let max_readers: u32 = std::env::var("LUMEN_LMDB_MAXREADERS")
            .ok()
            .and_then(|v| v.trim().parse().ok())
            .unwrap_or(512);
        opts.map_size(mapsize_mb * 1024 * 1024)
            .max_dbs(4)
            .max_readers(max_readers);
        if nosync {
            // SAFETY: NO_SYNC solo relaja la durabilidad (sin fsync por commit);
            // el env se usa en un nodo monoproceso con acceso controlado.
            unsafe {
                opts.flags(heed::EnvFlags::NO_SYNC);
            }
        }
        let env = unsafe {
            opts.open(dir)
                .map_err(|e| map_err(&format!("open({dir})"), e))?
        };
        let mut wtxn = env.write_txn().map_err(|e| map_err("write_txn(init)", e))?;
        let db: Database<Bytes, Bytes> = env
            .create_database(&mut wtxn, Some("globals"))
            .map_err(|e| map_err("create_database", e))?;
        wtxn.commit().map_err(|e| map_err("commit(init)", e))?;
        // Recupera los slots de lectores de procesos que murieron sin cerrar su
        // lectura. Sin esto, tras unos cuantos `-e` interrumpidos el store puede
        // devolver MDB_READERS_FULL a todo el que llegue después.
        if let Ok(n) = env.clear_stale_readers() {
            if n > 0 {
                eprintln!("[lmdb] {n} lector(es) obsoleto(s) liberado(s) en {dir}");
            }
        }

        Ok(Self {
            env,
            mapsize_mb,
            mapsize_max_mb,
            db,
            txns: Vec::new(),
            order_cache: Mutex::new(OrderCache { version: 0, map: Default::default() }),
            write_version: AtomicU64::new(1),
        })
    }

    /// Tamaño del mapa (diagnóstico).
    pub fn mapsize_bytes(&self) -> usize {
        self.env.info().map_size
    }

    // ── operaciones crudas (ns + subs → bytes) ──────────────────────────

    pub fn get_raw(&self, ns: &str, subs: &[Subscript]) -> Result<Option<Vec<u8>>, String> {
        let key = node_key(ns, subs);
        if let Some(v) = self.overlay_get(&key) {
            return Ok(v); // la txn manda (read-your-writes)
        }
        let rtxn = self.env.read_txn().map_err(|e| map_err("read_txn", e))?;
        if let Some(v) = self.db.get(&rtxn, &key).map_err(|e| map_err("get", e))? {
            return Ok(Some(v.to_vec()));
        }
        // Compat 22-sep-2026: datos legacy (python/qpdb → convertidos a LMDB)
        // sin terminador final de nodo y con 0xFF tras números → variante legacy.
        let legacy = legacy_variant_key(ns, subs);
        if legacy != key {
            if let Some(v) = self
                .db
                .get(&rtxn, &legacy)
                .map_err(|e| map_err("get(legacy)", e))?
            {
                return Ok(Some(v.to_vec()));
            }
        }
        Ok(None)
    }

    /// Estado de una clave según los niveles abiertos (innermost primero).
    /// None = ningún nivel opina; Some(None) = borrada; Some(Some(v)) = valor.
    fn overlay_get(&self, key: &[u8]) -> Option<Option<Vec<u8>>> {
        for level in self.txns.iter().rev() {
            if let Some((_prev, next)) = level.ops.get(key) {
                return Some(next.clone());
            }
        }
        None
    }

    /// Valor visible AHORA (overlay de txns + disco).
    fn visible(&self, key: &[u8]) -> Result<Option<Vec<u8>>, String> {
        if let Some(v) = self.overlay_get(key) {
            return Ok(v);
        }
        let rtxn = self.env.read_txn().map_err(|e| map_err("read_txn(visible)", e))?;
        Ok(self
            .db
            .get(&rtxn, key)
            .map_err(|e| map_err("get(visible)", e))?
            .map(|v| v.to_vec()))
    }

    pub fn set_raw(&mut self, ns: &str, subs: &[Subscript], val: &[u8]) -> Result<(), String> {
        let key = node_key(ns, subs);
        if !self.txns.is_empty() {
            // Write-behind: acumular en el nivel abierto (cero disco hasta TCOMMIT).
            let mut prev = self.visible(&key)?;
            if prev.is_none() {
                // compat legacy (22-sep-2026): el valor previo puede vivir en la
                // variante python (sin FF final / con FF tras números)
                let legacy = legacy_variant_key(ns, subs);
                if legacy != key {
                    prev = self.visible(&legacy)?;
                }
            }
            if let Some(level) = self.txns.last_mut() {
                level.ops.entry(key).or_insert((prev, None)).1 = Some(val.to_vec());
            }
            return Ok(());
        }
        // Escritura con CRECIMIENTO AUTOMATICO del mapa.
        //
        // `MDB_MAP_FULL` no es un fallo del sistema: es que el nodo crecio mas de
        // lo estimado al arrancar. LMDB permite ampliar el mapa en caliente, asi
        // que se amplia y se reintenta. El MAPSIZE de arranque pasa a ser un
        // SUELO, no un techo.
        //
        // Antes este error se propagaba como un string generico y el nodo
        // perdia hechos en silencio: costo horas de diagnostico.
        let mut intentos = 0;
        loop {
            let mut wtxn = self
                .env
                .write_txn()
                .map_err(|e| map_err("write_txn(set)", e))?;
            let r_put = self.db.put(&mut wtxn, &key, val).map_err(|e| map_err("put", e));
            match r_put {
                Ok(()) => match wtxn.commit().map_err(|e| map_err("commit(set)", e)) {
                    Ok(()) => {
                        self.invalidate();
                        return Ok(());
                    }
                    Err(e) if Self::es_mapa_lleno(&e) && intentos < 8 => {
                        intentos += 1;
                        if !self.crecer_mapa()? {
                            return Err(format!("{e} (mapa en el techo: {} MB)", self.mapsize_mb));
                        }
                    }
                    Err(e) if Self::es_mapa_lleno(&e) => {
                        return Err(format!(
                            "{e} · el mapa LMDB sigue lleno tras {intentos} ampliaciones ({} MB). Sube LUMEN_LMDB_MAPSIZE_MB o libera espacio.",
                            self.mapsize_mb
                        ))
                    }
                    Err(e) => return Err(e),
                },
                Err(e) if Self::es_mapa_lleno(&e) && intentos < 8 => {
                    intentos += 1;
                    drop(wtxn);
                    if !self.crecer_mapa()? {
                        return Err(format!("{e} (mapa en el techo: {} MB)", self.mapsize_mb));
                    }
                }
                Err(e) if Self::es_mapa_lleno(&e) => {
                    return Err(format!(
                        "{e} · el mapa LMDB sigue lleno tras {intentos} ampliaciones ({} MB). Sube LUMEN_LMDB_MAPSIZE_MB o libera espacio.",
                        self.mapsize_mb
                    ))
                }
                Err(e) => return Err(e),
            }
        }
    }

    /// Inserción masiva en UNA sola write-transaction (conversores / bulk load).
    /// `rows` = (ns, subkey YA codificado, value bytes). No entra en el undo-log
    /// (uso: migración one-shot fuera de transacciones M).
    pub fn put_many(&mut self, rows: &[(String, Vec<u8>, Vec<u8>)]) -> Result<usize, String> {
        if !self.txns.is_empty() {
            return Err("LMDB put_many: no soportado con TSTART abierta (uso: conversores, fuera de txns)".to_string());
        }
        let mut wtxn = self.env.write_txn().map_err(|e| map_err("write_txn(put_many)", e))?;
        for (ns, subkey, val) in rows {
            let mut k = Vec::with_capacity(ns.len() + 1 + subkey.len());
            k.extend_from_slice(ns.as_bytes());
            k.push(0);
            k.extend_from_slice(subkey);
            self.db.put(&mut wtxn, &k, val).map_err(|e| map_err("put_many", e))?;
        }
        wtxn.commit().map_err(|e| map_err("commit(put_many)", e))?;
        self.invalidate();
        Ok(rows.len())
    }


    /// ¿Es este error un mapa lleno?
    ///
    /// `MDB_MAP_FULL` es un error **esperable y recuperable**, no una excepción:
    /// significa que el nodo creció más de lo que se estimó al arrancar.
    /// LMDB permite ampliar el mapa en caliente con `mdb_env_set_mapsize`.
    fn es_mapa_lleno(e: &str) -> bool {
        e.contains("MDB_MAP_FULL") || e.contains("mapsize limit reached")
    }

    /// Amplía el mapa al doble si cabe bajo el techo.
    ///
    /// Devuelve `Ok(true)` si creció (y por tanto merece reintentar la escritura).
    ///
    /// ## Por qué esto y no un `MAPSIZE` fijo
    ///
    /// Un valor fijo obliga a adivinar el futuro. Para un barco es fácil (sabes
    /// cuántas muestras por hora); para un ledger con usuarios que crecen, es
    /// imposible. Medido: 1 GB aguanta 24 días de 40 barcos, pero **4 horas** de
    /// un ledger con 1 millón de usuarios.
    ///
    /// Con esto, el `MAPSIZE` de arranque pasa a ser un **suelo**, no un techo.
    pub fn crecer_mapa(&mut self) -> Result<bool, String> {
        let nuevo = self.mapsize_mb.saturating_mul(2);
        if nuevo > self.mapsize_max_mb || nuevo == self.mapsize_mb {
            return Ok(false); // ya en el techo (32 bits: 1400 MB)
        }
        // SAFETY: `set_mapsize` solo amplia el mmap. Es seguro mientras no haya
        // transacciones de escritura abiertas en OTRO hilo apuntando al mapa
        // viejo; el modelo del nodo es de un escritor (ver `order_cache`).
        //  exige multiplo del tamano de pagina: 1 MB siempre lo es.
        let size = nuevo.saturating_mul(1024 * 1024);
        // SAFETY: ampliar el mmap es seguro mientras no haya transacciones de
        // escritura abiertas en otro hilo apuntando al mapa viejo. El modelo del
        // nodo es de un escritor (ver la nota de order_cache).
        unsafe { self.env.resize(size) }
            .map_err(|e| format!("resize({nuevo} MB): {e}"))?;
        self.mapsize_mb = nuevo;
        eprintln!("· mapa LMDB ampliado a {nuevo} MB");
        Ok(true)
    }

    /// MB actuales del mapa.
    pub fn mapsize_actual_mb(&self) -> usize {
        self.mapsize_mb
    }

    /// Nº total de claves (verificación del conversor).
    pub fn count(&self) -> Result<u64, String> {
        let rtxn = self.env.read_txn().map_err(|e| map_err("read_txn(count)", e))?;
        self.db.len(&rtxn).map_err(|e| map_err("len", e))
    }

    /// Lectura cruda por subkey ya codificado (verificación del conversor).
    pub fn get_raw_subkey(&self, ns: &str, subkey: &[u8]) -> Result<Option<Vec<u8>>, String> {
        let mut k = Vec::with_capacity(ns.len() + 1 + subkey.len());
        k.extend_from_slice(ns.as_bytes());
        k.push(0);
        k.extend_from_slice(subkey);
        let rtxn = self.env.read_txn().map_err(|e| map_err("read_txn", e))?;
        Ok(self
            .db
            .get(&rtxn, &k)
            .map_err(|e| map_err("get", e))?
            .map(|v| v.to_vec()))
    }

    /// KILL ^ns(subs...): borra el nodo y todo su subárbol. Devuelve nº de claves.
    /// Cubre AMBAS convenciones de clave (canónica del motor + legacy python):
    /// ventana [min(Pc,Pl), max(Pc,Pl)+0xFFFF] + filtro lógico
    /// `key_matches_subtree`. El rango exacto (P, P+0xFF] fallaba con filas
    /// legacy (nodo python sin FF final, 22-sep-2026).
    pub fn kill_raw(&mut self, ns: &str, subs: &[Subscript]) -> Result<u64, String> {
        let start = prefix_key(ns, subs);
        let legacy = legacy_variant_key(ns, subs);
        let floor = if legacy < start { legacy.clone() } else { start.clone() };
        let mut ceil = if legacy > start { legacy.clone() } else { start.clone() };
        ceil.push(0xFF);
        ceil.push(0xFF);

        if !self.txns.is_empty() {
            // Write-behind: registrar deletes en el nivel (sin tocar disco).
            let mut keys: Vec<Vec<u8>> = Vec::new();
            {
                let rtxn = self.env.read_txn().map_err(|e| map_err("read_txn(kill)", e))?;
                let iter = self
                    .db
                    .range(
                        &rtxn,
                        &(Bound::Included(floor.as_slice()), Bound::Included(ceil.as_slice())),
                    )
                    .map_err(|e| map_err("range(kill)", e))?;
                for item in iter {
                    let (k, _v) = item.map_err(|e| map_err("iter(kill)", e))?;
                    if !key_matches_subtree(k, ns, subs) {
                        continue;
                    }
                    // ya "borrada" en el overlay → no cuenta
                    if matches!(self.overlay_get(k), Some(None)) {
                        continue;
                    }
                    keys.push(k.to_vec());
                }
            }
            // + claves creadas en txns bajo el subárbol lógico
            for level in &self.txns {
                for (k, (_prev, next)) in level.ops.iter() {
                    if next.is_some()
                        && key_matches_subtree(k, ns, subs)
                        && !keys.iter().any(|e| e == k)
                    {
                        keys.push(k.clone());
                    }
                }
            }
            let n = keys.len() as u64;
            let mut ops: Vec<(Vec<u8>, Option<Vec<u8>>)> = Vec::with_capacity(keys.len());
            for k in keys {
                let prev = self.visible(&k)?;
                ops.push((k, prev));
            }
            if let Some(level) = self.txns.last_mut() {
                for (k, prev) in ops {
                    level.ops.entry(k).or_insert((prev, None)).1 = None;
                }
            }
            return Ok(n);
        }

        // Disco: recolectar (read txn) y borrar (write txn).
        let keys: Vec<Vec<u8>> = {
            let rtxn = self.env.read_txn().map_err(|e| map_err("read_txn(kill)", e))?;
            let mut v: Vec<Vec<u8>> = Vec::new();
            let iter = self
                .db
                .range(
                    &rtxn,
                    &(Bound::Included(floor.as_slice()), Bound::Included(ceil.as_slice())),
                )
                .map_err(|e| map_err("range(kill)", e))?;
            for item in iter {
                let (k, _v) = item.map_err(|e| map_err("iter(kill)", e))?;
                if key_matches_subtree(k, ns, subs) {
                    v.push(k.to_vec());
                }
            }
            v
        };
        let mut wtxn = self.env.write_txn().map_err(|e| map_err("write_txn(kill)", e))?;
        for k in &keys {
            self.db
                .delete(&mut wtxn, k)
                .map_err(|e| map_err("delete(kill)", e))?;
        }
        wtxn.commit().map_err(|e| map_err("commit(kill)", e))?;
        self.invalidate();
        Ok(keys.len() as u64)
    }

    /// $DATA: 0 / 1 / 10 / 11 (solo local).
    pub fn data_raw(&self, ns: &str, subs: &[Subscript]) -> Result<u8, String> {
        let start = prefix_key(ns, subs);
        let mut node = start.clone();
        node.push(0xFF);
        let rtxn = self.env.read_txn().map_err(|e| map_err("read_txn(data)", e))?;
        let own = match self.overlay_get(&node) {
            Some(v) => v.is_some(),
            None => {
                let direct = self
                    .db
                    .get(&rtxn, &node)
                    .map_err(|e| map_err("get(data)", e))?;
                if direct.is_some() {
                    true
                } else {
                    // compat legacy (22-sep-2026): nodo en variante python
                    let legacy = legacy_variant_key(ns, subs);
                    legacy != node
                        && self
                            .db
                            .get(&rtxn, &legacy)
                            .map_err(|e| map_err("get(data/legacy)", e))?
                            .is_some()
                }
            }
        };
        // hijo = clave del subárbol (cualquiera de las DOS convenciones: canónica
        // o legacy python) distinta del propio nodo en sus dos variantes.
        // Ventana [min(Pc,Pl), max(Pc,Pl)+0xFFFF] + filtro lógico: en un store
        // mixto el orden "nodo tras descendientes" ya no basta (22-sep-2026).
        let legacy_node = legacy_variant_key(ns, subs);
        let floor = if legacy_node < start { legacy_node.clone() } else { start.clone() };
        let mut ceil = if legacy_node > start { legacy_node.clone() } else { start.clone() };
        ceil.push(0xFF);
        ceil.push(0xFF);
        let mut child = false;
        let iter = self
            .db
            .range(
                &rtxn,
                &(Bound::Included(floor.as_slice()), Bound::Included(ceil.as_slice())),
            )
            .map_err(|e| map_err("range(data)", e))?;
        for item in iter {
            let (k, _v) = item.map_err(|e| map_err("iter(data)", e))?;
            if k == node.as_slice() || k == legacy_node.as_slice() {
                continue; // el propio nodo no es hijo
            }
            if !key_matches_subtree(k, ns, subs) {
                continue; // hermano vecino (p.ej. números cercanos) fuera del subárbol
            }
            if matches!(self.overlay_get(k), Some(None)) {
                continue; // borrada en txn
            }
            child = true;
            break;
        }
        if !child && !self.txns.is_empty() {
            'outer: for level in &self.txns {
                for (k, (_prev, next)) in level.ops.iter() {
                    if next.is_some()
                        && key_matches_subtree(k, ns, subs)
                        && k.as_slice() != node.as_slice()
                        && k.as_slice() != legacy_node.as_slice()
                    {
                        child = true;
                        break 'outer;
                    }
                }
            }
        }
        Ok(match (own, child) {
            (true, true) => 11,
            (true, false) => 1,
            (false, true) => 10,
            (false, false) => 0,
        })
    }

    /// Enumera los hijos directos de `parent` en orden canónico M (números por
    /// valor, luego strings lexicográficas — igual que el host RAM).
    /// Saltos de cursor: O(log n) por hijo, UNA vez por parent (caché hasta el
    /// siguiente write) → $O queda O(log k) por paso.
    pub fn order_candidates(&self, ns: &str, parent: &[Subscript]) -> Result<Vec<Subscript>, String> {
        let pfx = prefix_key(ns, parent);
        if !self.txns.is_empty() {
            // Con txn abierta: sin caché (los pendientes pueden añadir/quitar hijos).
            return self.enumerate_children_txn(&pfx);
        }
        if let Some(list) = self.cache_get(&pfx) {
            return Ok(list);
        }
        let list = self.enumerate_children(&pfx)?;
        self.cache_put(pfx, list.clone());
        Ok(list)
    }

    /// Enumeración cruda (byte-order con saltos) + re-orden canónico. Sin caché.
    ///
    /// 29-dic-2026: usa `db.prefix_iter` (UN cursor, avance secuencial) en vez
    /// de `get_greater_than` en bucle (que re-creaba el cursor y hacia seek
    /// desde la raíz del B-tree en CADA hijo). Medido: $O 2o nivel sobre
    /// ^INMJSON(K,N) 707 ms -> ver medicion al commit.
    fn enumerate_children(&self, pfx: &[u8]) -> Result<Vec<Subscript>, String> {
        let rtxn = self.env.read_txn().map_err(|e| map_err("read_txn(cand)", e))?;
        let mut out: Vec<Subscript> = Vec::new();
        let mut seen_para: Option<Vec<u8>> = None; // ultimo sub ya anotado (bytes)
        let mut it = match self.db.prefix_iter(&rtxn, pfx) {
            Ok(it) => it,
            Err(e) => return Err(map_err("cand(prefix_iter)", e)),
        };
        while let Some(item) = it.next() {
            let (k, _v) = match item {
                Ok(kv) => kv,
                Err(e) => return Err(map_err("cand(next)", e)),
            };
            if k.len() <= pfx.len() {
                continue;
            }
            let rest = &k[pfx.len()..];
            if rest[0] == 0xFF {
                break; // nodo del propio `parent` (P+FF) → no hay más hijos
            }
            // Primer sub + longitud EXACTA vía la MISMA lógica que decode_subkey
            // (fix 2026-09-20: el boundary "estructural" anterior cortaba la lista
            // con nums canónicos cuyo f64 contiene 0xFF en mantisa — ahora cursor
            // y valores nunca divergen porque comparten decode_step).
            let (sub, boundary) = match first_sub_with_len(rest) {
                Some(v) => v,
                None => break,
            };
            // El iterador es secuencial: los hijos llegan agrupados (el byte-order
            // mantiene juntos los del mismo primer sub), asi que basta deduplicar
            // contra el ultimo anotado en vez de saltar el subarbol con un seek.
            let clave = rest[..boundary].to_vec();
            if seen_para.as_deref() != Some(clave.as_slice()) {
                seen_para = Some(clave);
                out.push(sub);
            }
        }
        // Orden canónico M + dedup (el byte-order no vale para strings-prefijo)
        out.sort_by(|a, b| a.canonical_cmp(b));
        out.dedup();
        Ok(out)
    }

    /// Enumera hijos con txn abierta: disco + overlay (altas y bajas), sin caché.
    fn enumerate_children_txn(&self, pfx: &[u8]) -> Result<Vec<Subscript>, String> {
        let mut out = self.enumerate_children(pfx)?;
        let mut added: Vec<Vec<u8>> = Vec::new(); // bytes del primer sub (nuevo)
        let mut del_candidates: Vec<Vec<u8>> = Vec::new(); // bytes del primer sub (candidato a borrar)
        for level in &self.txns {
            for (k, (_prev, next)) in level.ops.iter() {
                if k.len() > pfx.len() && k.starts_with(pfx) {
                    let rest = &k[pfx.len()..];
                    if rest[0] == 0xFF {
                        continue; // nodo del propio parent
                    }
                    if let Some((_sub, len)) = first_sub_with_len(rest) {
                        let enc = rest[..len].to_vec();
                        if next.is_some() {
                            added.push(enc);
                        } else {
                            del_candidates.push(enc);
                        }
                    }
                }
            }
        }
        // ¿algún candidato a borrado ya NO existe? → quitar de la lista
        let mut dead: Vec<Vec<u8>> = Vec::new();
        for enc in del_candidates {
            let mut p2 = pfx.to_vec();
            p2.extend_from_slice(&enc);
            if !self.subtree_exists(&p2)? {
                // Comparar con la MISMA forma que encode_one_sub (los subkeys
                // qpdb/poli llevan \xff tras el número; encode_one_sub no).
                let canon = first_sub_with_len(&enc)
                    .map(|(s, _)| encode_one_sub(&s))
                    .unwrap_or(enc);
                dead.push(canon);
            }
        }
        out.retain(|s| {
            let e = encode_one_sub(s);
            !dead.iter().any(|d| *d == e)
        });
        for enc in added {
            if let Some((sub, _len)) = first_sub_with_len(&enc) {
                out.push(sub);
            }
        }
        out.sort_by(|a, b| a.canonical_cmp(b));
        out.dedup();
        Ok(out)
    }

    /// ¿Existe alguna clave viva bajo el subárbol `p2` (disco u overlay, con
    /// precedencia del nivel más interno)? Rango (p2, p2+0xFF]: node + descendientes.
    fn subtree_exists(&self, p2: &[u8]) -> Result<bool, String> {
        let mut end = p2.to_vec();
        end.push(0xFF);
        {
            let rtxn = self.env.read_txn().map_err(|e| map_err("read_txn(exists)", e))?;
            let iter = self
                .db
                .range(
                    &rtxn,
                    &(Bound::Excluded(p2), Bound::Included(end.as_slice())),
                )
                .map_err(|e| map_err("range(exists)", e))?;
            for item in iter {
                let (k, _v) = item.map_err(|e| map_err("iter(exists)", e))?;
                match self.overlay_get(k) {
                    Some(None) => continue, // borrada esperando commit
                    _ => return Ok(true),
                }
            }
        }
        // claves vivas solo en overlay (creadas en txn)
        let mut seen: std::collections::HashSet<Vec<u8>> = Default::default();
        for level in &self.txns {
            for k2 in level.ops.keys() {
                if k2.len() > p2.len() && k2.starts_with(p2) && seen.insert(k2.clone()) {
                    if let Some(Some(_)) = self.overlay_get(k2) {
                        return Ok(true);
                    }
                }
            }
        }
        Ok(false)
    }

    fn cache_get(&self, pfx: &[u8]) -> Option<Vec<Subscript>> {
        let c = self.order_cache.lock().ok()?;
        if c.version != self.write_version.load(Ordering::Relaxed) {
            return None;
        }
        c.map.get(pfx).cloned()
    }

    fn cache_put(&self, pfx: Vec<u8>, list: Vec<Subscript>) {
        if let Ok(mut c) = self.order_cache.lock() {
            let v = self.write_version.load(Ordering::Relaxed);
            if c.version != v {
                c.map.clear();
                c.version = v;
            }
            // 29-dic-2026: tope 32 -> 65536. Un scan (p. ej. ^BOOTJSON: 26.439
            // $O sobre ^INMJSON(K,N), 7 chunks x 3555 K) hacia que la cache se
            // vaciara entera cada ~5 claves -> se perdia TODO el reaprovecha-
            // miento y cada $O volvia a enumerar desde LMDB.
            // Medido en el asus (misma PDB, solo este cambio):
            //   $O 2o nivel (26.439 llamadas)  1.645 ms -> 707 ms
            //   ^BOOTOUT (7,2 MB)              2.900 ms -> 1.878 ms
            //   boot /api/inmo/boot            4,96 s   -> 3,84 s
            if c.map.len() > 65536 {
                c.map.clear();
            }
            c.map.insert(pfx, list);
        }
    }

    /// Invalida la caché de $O (cualquier write cambia los hijos).
    fn invalidate(&self) {
        self.write_version.fetch_add(1, Ordering::Relaxed);
    }

    /// Respuesta de $O desde la caché SIN clonar la lista completa:
    /// None = caché no válida (toca enumerar); Some(r) = resultado directo.
    fn cached_order(
        &self,
        pfx: &[u8],
        current: Option<&Subscript>,
        direction: i32,
    ) -> Option<Option<Subscript>> {
        let c = self.order_cache.lock().ok()?;
        if c.version != self.write_version.load(Ordering::Relaxed) {
            return None;
        }
        let list = c.map.get(pfx)?;
        Some(order_search(list, current, direction))
    }

    /// $O forward/backward con semántica canónica idéntica al host RAM.
    /// Camino caliente SIN clonar la lista cacheada: la búsqueda binaria va
    /// dentro del candado y solo se clona el subscript devuelto. (Antes cada
    /// paso clonaba los k hijos → 0,6 ms/paso con 82k hijos; incidente
    /// 22-sep-2026: scan de ^CHANGES en 52 s cuando debe ser <1 s.)
    pub fn order_raw(
        &self,
        ns: &str,
        parent: &[Subscript],
        current: Option<&Subscript>,
        direction: i32,
    ) -> Result<Option<Subscript>, String> {
        let pfx = prefix_key(ns, parent);
        if self.txns.is_empty() {
            if let Some(r) = self.cached_order(&pfx, current, direction) {
                return Ok(r);
            }
            let list = self.enumerate_children(&pfx)?;
            let r = order_search(&list, current, direction);
            self.cache_put(pfx, list); // se mueve a la caché, sin clon
            return Ok(r);
        }
        let list = self.enumerate_children_txn(&pfx)?;
        Ok(order_search(&list, current, direction))
    }

    /// Todas las entradas (dumps, fibers, ffi) — decodifica ns + subs + value.
    /// Con txn abierta, fusiona el overlay (borrados fuera, pendientes dentro).
    pub fn entries_raw(&self) -> Result<Vec<GlobalEntry>, String> {
        let mut map: std::collections::BTreeMap<Vec<u8>, Vec<u8>> = Default::default();
        {
            let rtxn = self.env.read_txn().map_err(|e| map_err("read_txn(entries)", e))?;
            for item in self.db.iter(&rtxn).map_err(|e| map_err("iter(entries)", e))? {
                let (k, v) = item.map_err(|e| map_err("row(entries)", e))?;
                map.insert(k.to_vec(), v.to_vec());
            }
        }
        for level in &self.txns {
            for k in level.ops.keys() {
                match self.overlay_get(k) {
                    Some(Some(v)) => {
                        map.insert(k.clone(), v);
                    }
                    Some(None) => {
                        map.remove(k);
                    }
                    None => {}
                }
            }
        }
        let mut out: Vec<GlobalEntry> = Vec::new();
        for (k, v) in &map {
            if let Some((ns, subkey)) = split_ns(k) {
                out.push(GlobalEntry {
                    ns: ns.to_string(),
                    subs: decode_subkey(subkey),
                    value: bytes_to_value(v),
                });
            }
        }
        Ok(out)
    }

    /// Volcado ^NS("doc",id,"texto") → [(id, texto)] sin materializar todo (filtra).
    pub fn rag_docs(&self, ns: &str) -> Result<Vec<(String, String)>, String> {
        let rtxn = self.env.read_txn().map_err(|e| map_err("read_txn(rag)", e))?;
        let pfx = prefix_key(ns, &[]);
        let mut end = pfx.clone();
        end.push(0xFF);
        let mut out = Vec::new();
        let iter = self
            .db
            .range(
                &rtxn,
                &(Bound::Excluded(pfx.as_slice()), Bound::Included(end.as_slice())),
            )
            .map_err(|e| map_err("range(rag)", e))?;
        for item in iter {
            let (k, v) = item.map_err(|e| map_err("iter(rag)", e))?;
            let subs = decode_subkey(&k[pfx.len()..]);
            if subs.len() != 3 {
                continue;
            }
            let es_doc = matches!(&subs[0], Subscript::String(x) if x.as_str() == "doc");
            let es_texto = matches!(&subs[2], Subscript::String(x) if x.as_str() == "texto");
            if es_doc && es_texto {
                let txt = String::from_utf8_lossy(v).into_owned();
                if !txt.trim().is_empty() {
                    let id = match &subs[1] {
                        Subscript::String(x) => x.clone(),
                        Subscript::Number(n) => n.to_string(),
                    };
                    out.push((id, txt));
                }
            }
        }
        Ok(out)
    }

    // ══════════════════════════════════════════════════════════════════════
    // ÍNDICE INVERTIDO DEL RAG (5-dic-2026)
    //
    // POR QUÉ: `rag_docs()` es O(corpus) por consulta — copia los 2.318 docs
    // (1,8 MB) del LMDB a memoria y los tokeniza ENTEROS en cada llamada.
    // Medido en el nodo (ARMv7, 1 núcleo): 1.272 ms por consulta. Con los
    // 47.630 chunks de la KB de Zalo serían ~27 s por consulta: inservible.
    //
    // QUÉ: índice invertido en su propio namespace, con los postings
    // empaquetados (una clave por término) para que una consulta haga un
    // puñado de point-gets en lugar de recorrer el corpus.
    //
    // Claves (namespace `RAGIDX`):
    //   ("state")     = "building" | "ready"  ← protocolo de publicación
    //   ("meta")      = "v=1;ns=..;n=..;totaltok=..;chars=..;hash=..;built=.."
    //   ("d",   i)    = docid                  (i = índice 0..n-1)
    //   ("dlb", b)    = u16 LE × 256           (dl de los docs del bloque b)
    //   ("t",  term)  = [df u32 LE] + varint(docidx-anterior) + varint(tf)…
    //
    // DOS REGLAS QUE NO SON NEGOCIABLES:
    //  1. `("meta")` se escribe EL ÚLTIMO. Sin meta no hay índice: el lector
    //     cae al scan. Un build interrumpido (crash, MAP_FULL) deja claves
    //     huérfanas pero NUNCA un índice a medias que parezca bueno.
    //  2. Los dtos se escriben con `put_many`, que NO amplía el mapa (a
    //     diferencia de `set_raw`). El serve tiene el env mapeado a 1.024 MB
    //     y ampliarlo desde otro proceso lo dejaría con un mmap viejo.
    //     MDB_MAP_FULL aborta limpio.
    // ══════════════════════════════════════════════════════════════════════

    /// Namespace del índice invertido del RAG.
    pub const RAGIDX: &'static str = "RAGIDX";

    /// Subclave tal como la espera `put_many`: concat(encode_one_sub) + 0xFF.
    /// Construida a mano (no vía `encode_subkey`) para que sea idéntica a
    /// `node_key(RAGIDX, subs)` **por construcción**.
    ///
    /// CRUDA a propósito: las claves del índice son hashes hexadecimales, y la
    /// forma canónica MUMPS convertiría en número un hash que fuese todo
    /// dígitos (`"1e5"` → 100000), mezclando dos términos. El índice no es el
    /// espacio de nombres de M; se queda con la codificación por tipo.
    fn ragidx_subkey(subs: &[Subscript]) -> Vec<u8> {
        let mut k = Vec::with_capacity(subs.len() * 10 + 2);
        for s in subs {
            k.extend(encode_one_sub_crudo(s));
        }
        k.push(0xFF);
        k
    }

    /// Point-get dentro del índice.
    pub fn ragidx_get(&self, subs: &[Subscript]) -> Result<Option<Vec<u8>>, String> {
        self.get_raw_subkey(Self::RAGIDX, &Self::ragidx_subkey(subs))
    }

    /// Escritura en lote (una transacción por llamada). NO amplía el mapa.
    pub fn ragidx_put_many(
        &mut self,
        rows: &[(Vec<Subscript>, Vec<u8>)],
    ) -> Result<usize, String> {
        if !self.txns.is_empty() {
            return Err("RAGIDX put_many: no soportado con TSTART abierta".to_string());
        }
        let mut wtxn = self
            .env
            .write_txn()
            .map_err(|e| map_err("write_txn(ragidx)", e))?;
        for (subs, val) in rows {
            let k = ragidx_node_key(subs);
            self.db
                .put(&mut wtxn, &k, val)
                .map_err(|e| map_err("put(ragidx)", e))?;
        }
        wtxn.commit().map_err(|e| map_err("commit(ragidx)", e))?;
        self.invalidate();
        Ok(rows.len())
    }

    /// Migra claves con subíndice de TEXTO numérico (`"14"`) a la forma
    /// canónica (`14`). Devuelve `(migradas, colapsadas)`.
    ///
    /// Mismo motivo que en SQLite: el motor distinguía por tipo y las filas
    /// escritas como texto quedarían invisibles al canonicalizar la clave.
    /// Se salta `RAGIDX` (codificación cruda) y las claves de la variante
    /// legacy de qpdb (ya numéricas, no las toca).
    pub fn migra_subindices(&mut self) -> Result<(u64, u64), String> {
        let mut cambios: Vec<(Vec<u8>, Vec<u8>)> = Vec::new();
        let mut colapsadas = 0u64;
        {
            let rtxn = self.env.read_txn().map_err(|e| map_err("read_txn(migra)", e))?;
            let iter = self.db.iter(&rtxn).map_err(|e| map_err("iter(migra)", e))?;
            for item in iter {
                let (k, _v) = item.map_err(|e| map_err("item(migra)", e))?;
                let pos = match k.iter().position(|b| *b == 0) {
                    Some(p) => p,
                    None => continue,
                };
                let ns = &k[..pos];
                if ns == Self::RAGIDX.as_bytes() {
                    continue;
                }
                let subkey = &k[pos + 1..];
                let subs = decode_subkey_crudo(subkey);
                let tiene_texto_num = subs
                    .iter()
                    .any(|s| matches!(s, Subscript::String(t) if num_canonico(t).is_some()));
                if !tiene_texto_num {
                    continue;
                }
                let nueva_sub = encode_subkey(&subs);
                if nueva_sub == subkey {
                    continue;
                }
                let mut nk = ns.to_vec();
                nk.push(0);
                nk.extend_from_slice(&nueva_sub);
                if self
                    .db
                    .get(&rtxn, &nk)
                    .map_err(|e| map_err("get(migra)", e))?
                    .is_some()
                {
                    colapsadas += 1;
                }
                cambios.push((k.to_vec(), nk));
            }
        }
        if cambios.is_empty() {
            return Ok((0, 0));
        }
        let mut migradas = 0u64;
        let mut wtxn = self
            .env
            .write_txn()
            .map_err(|e| map_err("write_txn(migra)", e))?;
        for (vieja, nueva) in cambios {
            let val = match self.db.get(&wtxn, &vieja).map_err(|e| map_err("get2(migra)", e))? {
                Some(v) => v.to_vec(),
                None => continue,
            };
            if self
                .db
                .get(&wtxn, &nueva)
                .map_err(|e| map_err("get3(migra)", e))?
                .is_none()
            {
                self.db
                    .put(&mut wtxn, &nueva, &val)
                    .map_err(|e| map_err("put(migra)", e))?;
                migradas += 1;
            }
            self.db
                .delete(&mut wtxn, &vieja)
                .map_err(|e| map_err("del(migra)", e))?;
        }
        wtxn.commit().map_err(|e| map_err("commit(migra)", e))?;
        self.invalidate();
        Ok((migradas, colapsadas))
    }

    /// Borra el índice entero (reconstrucción limpia).
    pub fn ragidx_clear(&mut self) -> Result<u64, String> {
        self.kill_raw(Self::RAGIDX, &[])
    }

    /// Meta del índice, si existe.
    pub fn ragidx_meta(&self) -> Result<Option<String>, String> {
        Ok(self
            .ragidx_get(&[Subscript::String("meta".to_string())])?
            .map(|v| String::from_utf8_lossy(&v).into_owned()))
    }

    /// Estado de publicación ("building" / "ready").
    pub fn ragidx_state(&self) -> Result<Option<String>, String> {
        Ok(self
            .ragidx_get(&[Subscript::String("state".to_string())])?
            .map(|v| String::from_utf8_lossy(&v).into_owned()))
    }

    /// Postings empaquetados de un término.
    pub fn ragidx_posting(&self, term: &str) -> Result<Option<Vec<u8>>, String> {
        self.ragidx_get(&[
            Subscript::String("t".to_string()),
            Subscript::String(term.to_string()),
        ])
    }

    /// Bloque de longitudes (256 docs × u16 LE).
    pub fn ragidx_dlb(&self, bloque: u32) -> Result<Option<Vec<u8>>, String> {
        self.ragidx_get(&[
            Subscript::String("dlb".to_string()),
            Subscript::Number(bloque as f64),
        ])
    }

    /// docid del índice i.
    pub fn ragidx_docid(&self, i: u32) -> Result<Option<String>, String> {
        Ok(self
            .ragidx_get(&[
                Subscript::String("d".to_string()),
                Subscript::Number(i as f64),
            ])?
            .map(|v| String::from_utf8_lossy(&v).into_owned()))
    }

    /// Recorre el docmap completo → [(i, docid)]. Un solo range scan.
    /// Se usa en el camino con `filtro` y en las comprobaciones de deriva.
    pub fn ragidx_docmap(&self) -> Result<Vec<(u32, String)>, String> {
        let pfx = prefix_key(Self::RAGIDX, &[Subscript::String("d".to_string())]);
        let mut end = pfx.clone();
        end.push(0xFF);
        let rtxn = self
            .env
            .read_txn()
            .map_err(|e| map_err("read_txn(docmap)", e))?;
        let iter = self
            .db
            .range(
                &rtxn,
                &(Bound::Excluded(pfx.as_slice()), Bound::Included(end.as_slice())),
            )
            .map_err(|e| map_err("range(docmap)", e))?;
        let mut out = Vec::new();
        for item in iter {
            let (k, v) = item.map_err(|e| map_err("iter(docmap)", e))?;
            let subs = decode_subkey(&k[pfx.len()..]);
            if subs.len() != 1 {
                continue;
            }
            if let Subscript::Number(n) = &subs[0] {
                out.push((
                    *n as u32,
                    String::from_utf8_lossy(v.as_ref()).into_owned(),
                ));
            }
        }
        out.sort_by_key(|(i, _)| *i);
        Ok(out)
    }

    /// Docs por lotes, sin materializar el corpus entero.
    ///
    /// El build del índice NO puede llamar a `rag_docs()`: con 47.630 chunks
    /// serían ~45 MB de texto en una máquina con 37 MB libres. Aquí se piden
    /// de 500 en 500 abriendo una read-txn corta por lote.
    /// Devuelve `(lote, cursor)`. El cursor es la CLAVE CRUDA del último doc
    /// devuelto, para pasarla como `after` en la llamada siguiente.
    ///
    /// 5-dic-2026 — POR QUÉ CLAVE CRUDA Y NO EL ID:
    /// Antes se reconstruía la clave a partir del id con `Subscript::String(id)`.
    /// Eso solo es correcto para corpus con ids de TEXTO. Un id numérico se
    /// guarda como `\x01 + f64 BE 8B`, que ordena POR DEBAJO de la codificación
    /// de texto (`\x02`); al reconstruirlo como string, el cursor caía después
    /// de todos los ids numéricos y el build se paraba en el primer lote: un
    /// corpus numérico de >500 docs se indexaba a medias EN SILENCIO.
    /// Devolviendo la clave tal cual está en disco, el cursor vale para ambos
    /// formatos y para cualquier id raro (con 0xFF, con bytes UTF-8, etc.).
    pub fn rag_docs_batch(
        &self,
        ns: &str,
        after: Option<&[u8]>,
        limit: usize,
    ) -> Result<(Vec<(String, String)>, Option<Vec<u8>>), String> {
        // 5-dic-2026 (FIX 1): se parte del prefijo del NAMESPACE, no del de "doc".
        // Con `&["doc"]` la decodificación de la cola devolvía solo 2 subscripts
        // y el filtro `subs.len() != 3` descartaba TODAS las claves → índice
        // vacío publicado en silencio. Se replica el esquema de `rag_docs`.
        //
        // 5-dic-2026 (FIX 2, causa raíz del bucle infinito): el cursor `after`
        // se construía con `prefix_key`, que es el PREFIJO del subárbol (sin el
        // 0xFF final). La clave real del documento es `node_key = prefijo + 0xFF`,
        // es decir MAYOR que el prefijo; por tanto `Bound::Excluded(prefijo)` NO
        // excluía al documento y el siguiente lote volvía a empezar por él.
        // `after` se quedaba clavado en el último id y `rag:index:build` no
        // terminaba nunca (medido: 14,3 M de "docs" sobre un corpus de 3).
        // El cursor debe ser la clave EXACTA del nodo.
        let base = prefix_key(ns, &[]);
        let inicio = match after {
            Some(a) => a.to_vec(),
            None => base.clone(),
        };
        let mut fin = base.clone();
        fin.push(0xFF);
        let rtxn = self
            .env
            .read_txn()
            .map_err(|e| map_err("read_txn(batch)", e))?;
        let iter = self
            .db
            .range(
                &rtxn,
                &(Bound::Excluded(inicio.as_slice()), Bound::Included(fin.as_slice())),
            )
            .map_err(|e| map_err("range(batch)", e))?;
        let mut out = Vec::with_capacity(limit.min(1024));
        let mut cursor: Option<Vec<u8>> = None;
        for item in iter {
            let (k, v) = item.map_err(|e| map_err("iter(batch)", e))?;
            let subs = decode_subkey(&k[base.len()..]);
            if subs.len() != 3 {
                continue;
            }
            let es_doc = matches!(&subs[0], Subscript::String(x) if x.as_str() == "doc");
            let es_texto = matches!(&subs[2], Subscript::String(x) if x.as_str() == "texto");
            if !(es_doc && es_texto) {
                continue;
            }
            let txt = String::from_utf8_lossy(v.as_ref()).into_owned();
            if txt.trim().is_empty() {
                continue;
            }
            let id = match &subs[1] {
                Subscript::String(x) => x.clone(),
                Subscript::Number(n) => n.to_string(),
            };
            // Cursor = clave de ESTE doc. Si se descarta el doc por límite, el
            // cursor se queda en el último aceptado y no se pierde ninguno.
            out.push((id, txt));
            cursor = Some(k.to_vec());
            if out.len() >= limit {
                break;
            }
        }
        Ok((out, cursor))
    }

    /// Bytes libres estimados dentro del mapa LMDB.
    ///
    /// heed no expone el tamaño de página, así que uso 4096 (el valor de LMDB en
    /// Linux y Windows). Es una ESTIMACIÓN para diagnóstico: el guardia real es
    /// `put_many`, que falla limpio con MAP_FULL y no amplía el mapa.
    pub fn headroom_bytes(&self) -> usize {
        let info = self.env.info();
        let usado = info.last_page_number as usize * 4096;
        (info.map_size as usize).saturating_sub(usado)
    }

    // ── transacciones (write-behind por nivel) ─────────────────────────

    pub fn tstart(&mut self) {
        self.txns.push(TxnLevel::default());
    }

    pub fn tlevel(&self) -> usize {
        self.txns.len()
    }

    /// Cierra el nivel: si queda alguno abierto → merge de savepoint (conserva el
    /// previo más antiguo); si es el externo → aplica TODO en UNA write-txn (1 fsync).
    pub fn tcommit(&mut self) -> Result<(), String> {
        let level = self
            .txns
            .pop()
            .ok_or_else(|| "TCOMMIT without TSTART".to_string())?;
        if let Some(parent) = self.txns.last_mut() {
            for (k, (prev, next)) in level.ops {
                match parent.ops.get_mut(&k) {
                    Some(e) => e.1 = next,
                    None => {
                        parent.ops.insert(k, (prev, next));
                    }
                }
            }
            return Ok(());
        }
        if level.ops.is_empty() {
            return Ok(());
        }
        let mut wtxn = self.env.write_txn().map_err(|e| map_err("write_txn(tcommit)", e))?;
        for (k, (_prev, next)) in level.ops {
            match next {
                Some(v) => {
                    self.db.put(&mut wtxn, &k, &v).map_err(|e| map_err("put(tcommit)", e))?;
                }
                None => {
                    self.db.delete(&mut wtxn, &k).map_err(|e| map_err("del(tcommit)", e))?;
                }
            }
        }
        wtxn.commit().map_err(|e| map_err("commit(tcommit)", e))?;
        self.invalidate();
        Ok(())
    }

    /// Descarta el nivel abierto: los pendientes NUNCA tocaron disco → se tiran.
    pub fn trollback(&mut self) -> Result<(), String> {
        self.txns
            .pop()
            .map(|_| ())
            .ok_or_else(|| "TROLLBACK without TSTART".to_string())
    }
}

impl LmdbStore {
    /// Abre la base en **SOLO LECTURA** (MDB_RDONLY).
    ///
    /// Para el sandbox y para enseñar la base a otro nodo: cualquier intento de
    /// escritura falla en vez de corromper nada. No crea la base si no existe
    /// (en solo lectura no se puede) — devuelve error y quien llama lo dice.
    pub fn open_ro(dir: &str) -> Result<Self, String> {
        let mapsize_mb: usize = std::env::var("LUMEN_LMDB_MAPSIZE_MB")
            .ok()
            .and_then(|v| v.trim().parse().ok())
            .unwrap_or(1024);
        let mut opts = EnvOpenOptions::new();
        opts.map_size(mapsize_mb * 1024 * 1024)
            .max_dbs(4)
            .max_readers(512);
        // SAFETY: MDB_RDONLY solo restringe; no relaja ninguna garantía.
        unsafe {
            opts.flags(heed::EnvFlags::READ_ONLY);
        }
        let env = unsafe {
            opts.open(dir)
                .map_err(|e| map_err(&format!("open_ro({dir})"), e))?
        };
        let rtxn = env.read_txn().map_err(|e| map_err("read_txn(ro)", e))?;
        let db: Database<Bytes, Bytes> = env
            .open_database(&rtxn, Some("globals"))
            .map_err(|e| map_err("open_database(ro)", e))?
            .ok_or_else(|| format!("{dir}: no existe la base 'globals' (en solo lectura no se crea)"))?;
        drop(rtxn);
        Ok(Self {
            env,
            mapsize_mb,
            mapsize_max_mb: mapsize_mb,
            db,
            txns: Vec::new(),
            order_cache: Mutex::new(OrderCache { version: 0, map: Default::default() }),
            write_version: AtomicU64::new(1),
        })
    }
}
