//! Device `py:call` — un Python CALIENTE por tarjeta, hablando por SHM (28-dic-2026).
//!
//! # El problema que resuelve
//!
//! `shell:exec` arranca un proceso NUEVO en cada llamada. Medido en el asus:
//! el arranque de `python inmo_puente.py` (import de inmo_api) + el `run_e`
//! del nodo cuestan **1,3 s por petición**, aunque la respuesta esté cacheada.
//!
//! # La idea (lo de siempre: el intérprete se queda vivo)
//!
//! La primera llamada arranca el proceso; las siguientes le hablan por un
//! anillo de memoria compartida (LUMEN Level 2, `src/shm.rs` — el mismo
//! formato que `implementations/python/src/lumen/shm.py`, byte a byte).
//! **Cero copia por tubería, cero HTTP: es la misma máquina.**
//! Si no se usa en `IDLE_SECS` (600 s = 10 min), se apaga. Si muere, se relanza.
//!
//! # Transporte: LUMEN SHM (dos anillos SPSC en un mmap)
//!
//!   Ring A: MVM -> Python      (el device ESCRIBE aquí y LEE de B)
//!   Ring B: Python -> MVM
//!
//! Un "frame" es: 4 bytes LE de longitud + payload. El payload es el JSON de
//! la petición:  {"m":"<metodo>","q":"<query>","c":"<cuerpo>"}
//! La respuesta es el texto que el Python escriba (JSON) — se devuelve tal cual
//! como valor M (string), igual que hacía `shell:exec` con su stdout.
//!
//! # Tamaño de la región
//!
//! La región se parte en dos anillos iguales (data_len/2 cada uno). El `/boot`
//! son ~10 MB, así que por defecto se pide **32 MB** (anillo de ~16 MB, que es
//! además el MAX_SHM_FRAME = 16 MiB de shm.rs). Se puede cambiar por tarjeta:
//!
//!   ^CONFIG("py_call") = "inmo=<bin>|<arg1>|<arg2>|32"
//!
//! # Seguridad
//!
//! Igual que `shell:exec`: `^CONFIG("shell_allow")` obligatorio. La tarjeta se
//! resuelve con `^CONFIG("py_call")` — una tarjeta es un nombre, nunca texto
//! libre del llamante.

use crate::host::{Host, MemoryHost};
use crate::shm::{RingSide, ShmRegion};
use crate::value::Value;
use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};
use std::process::{Child, Command, Stdio};

const MAX_SALIDA: usize = 32 * 1024 * 1024;
/// 10 min sin uso -> se apaga (lo pide el usuario: "si no lo volvemos a llamar
/// en 10 minutos, pues no se caiga").
const IDLE_SECS: u64 = 600;
/// Tamaño por defecto de la región SHM: 32 MB -> anillo de ~16 MB (cabe /boot).
const SHM_MB_DEFECTO: usize = 32;

struct Caliente {
    child: Child,
    region: ShmRegion,
    /// Anillo de ENVIO (MVM -> Python): side A (la escribe el cliente/MVM).
    envio: crate::shm::ShmRingBuffer,
    /// Anillo de RESPUESTA (Python -> MVM): side B.
    respuesta: crate::shm::ShmRingBuffer,
    ultimo: Instant,
}

impl Caliente {
    fn vivo(&mut self) -> bool {
        matches!(self.child.try_wait(), Ok(None))
    }
}

fn pool() -> &'static Mutex<HashMap<String, Caliente>> {
    static P: OnceLock<Mutex<HashMap<String, Caliente>>> = OnceLock::new();
    P.get_or_init(|| Mutex::new(HashMap::new()))
}

/// Lee `^CONFIG(clave)` como string.
fn config_de(host: &MemoryHost, clave: &str) -> String {
    host.get("CONFIG", &[crate::value::Subscript::String(clave.to_string())])
        .ok()
        .flatten()
        .map(|v| v.as_string())
        .unwrap_or_default()
}

/// Tarjeta -> (binario, args, shm_mb).
/// Formato: "inmo=<bin>|<arg1>|<arg2>|32"  (el último, si es numérico, es el
/// tamaño de la región en MB). Varias tarjetas separadas por ';'.
fn resolver_tarjeta(host: &MemoryHost, tarjeta: &str) -> Result<(String, Vec<String>, usize), String> {
    let cfg = config_de(host, "py_call");
    if cfg.trim().is_empty() {
        return Err(
            "py:call: device deshabilitado — define ^CONFIG(\"py_call\") con \"tarjeta=binario|arg1|arg2|shm_mb;…\""
                .to_string(),
        );
    }
    for parte in cfg.split(';') {
        let p = parte.trim();
        if p.is_empty() {
            continue;
        }
        if let Some((nombre, resto)) = p.split_once('=') {
            if nombre.trim() == tarjeta {
                let mut trozos: Vec<String> = resto.split('|').map(|s| s.trim().to_string()).collect();
                let bin = trozos.first().cloned().unwrap_or_default();
                if bin.is_empty() {
                    return Err(format!("py:call: tarjeta '{tarjeta}' sin binario"));
                }
                let mut shm_mb = SHM_MB_DEFECTO;
                if trozos.len() > 1 {
                    if let Ok(n) = trozos[trozos.len() - 1].parse::<usize>() {
                        shm_mb = n.clamp(16, 256);
                        trozos.pop();
                    }
                }
                trozos.remove(0);
                return Ok((bin, trozos, shm_mb));
            }
        }
    }
    Err(format!("py:call: tarjeta '{tarjeta}' no está en ^CONFIG(\"py_call\")"))
}

/// Lanza el proceso caliente con `--vivo --shm <nombre> --shm-mb <mb>`.
///
/// 28-dic-2026: en Windows el hijo se cuelga de un **Job Object** con
/// KILL_ON_JOB_CLOSE: si el MVM muere (o acaba un `-e`), el Python caliente
/// muere con él. Sin esto los hijos quedan huérfanos leyendo la misma region
/// SHM -> carreras ("Expecting value: line 1 column 1", medido).
fn lanzar(bin: &str, args: &[String], shm_nombre: &str, shm_mb: usize) -> Result<Child, String> {
    let mut cmd = Command::new(bin);
    cmd.args(args)
        .arg("--vivo")
        .arg("--shm")
        .arg(shm_nombre)
        .arg("--shm-mb")
        .arg(shm_mb.to_string())
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    let child = cmd
        .spawn()
        .map_err(|e| format!("py:call: no se pudo lanzar '{bin}': {e}"))?;
    #[cfg(windows)]
    job_del_hijo(child.id());
    Ok(child)
}

/// Mete el proceso (por PID) en un Job Object con KILL_ON_JOB_CLOSE.
///
/// El job se pide con nombre ("lumen-pyc-<pid del MVM>") para que todos los
/// hijos de ESTE MVM compartan job; cuando el MVM suelta su handle, el SO mata
/// a todos. Se guarda el handle en un OnceLock para que no se cierre antes.
#[cfg(windows)]
fn job_del_hijo(pid: u32) {
    use std::sync::OnceLock;
    static JOB: OnceLock<isize> = OnceLock::new();

    extern "system" {
        fn CreateJobObjectW(a: *const u8, n: *const u16) -> isize;
        fn AssignProcessToJobObject(job: isize, proc_: isize) -> i32;
        fn OpenProcess(access: u32, inherit: i32, pid: u32) -> isize;
        fn CloseHandle(h: isize) -> i32;
        fn SetInformationJobObject(job: isize, class: u32, info: *const u8, len: u32) -> i32;
    }
    const PROCESS_ALL_ACCESS: u32 = 0x1F0FFF;
    const JOB_OBJECT_EXTENDED_LIMIT_INFORMATION_CLASS: u32 = 9;
    const JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE: u32 = 0x2000;

    // El job se crea una vez por proceso MVM (nombre unico no hace falta: es
    // anonimo y el handle se guarda en el static; el SO lo cierra al morir).
    let job = *JOB.get_or_init(|| unsafe {
        let job = CreateJobObjectW(std::ptr::null(), std::ptr::null());
        if job != 0 {
            // struct JOBOBJECT_EXTENDED_LIMIT_INFORMATION (64 bits):
            //   PerProcessUserTimeLimit : i64   (bytes  0..8)
            //   PerJobUserTimeLimit     : i64   (bytes  8..16)
            //   LimitFlags              : u32   (bytes 16..20)  <-- AQUI
            //   ...
            //   total 144 bytes.
            // (Si LimitFlags va en el byte 0 el SO lo ignora y el hijo no muere:
            //  medido. Es lo que pasaba.)
            let mut buf = [0u8; 144];
            buf[16..20].copy_from_slice(&JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE.to_le_bytes());
            SetInformationJobObject(
                job,
                JOB_OBJECT_EXTENDED_LIMIT_INFORMATION_CLASS,
                buf.as_ptr(),
                buf.len() as u32,
            );
        }
        job
    });
    if job == 0 {
        return;
    }
    unsafe {
        let h = OpenProcess(PROCESS_ALL_ACCESS, 0, pid);
        if h != 0 {
            AssignProcessToJobObject(job, h);
            CloseHandle(h);
        }
    }
}

fn recortar(s: &str) -> String {
    if s.len() <= MAX_SALIDA {
        s.to_string()
    } else {
        format!("{}…(recortado; {} chars)", &s.chars().take(MAX_SALIDA).collect::<String>(), s.len())
    }
}

/// Nombre de la región SHM de una tarjeta. Prefijo "lumen-shm-" (el mismo que
/// documenta el Python) + la tarjeta + el PID del MVM. El PID garantiza que dos
/// MVM a la vez (o un `-e` tras otro) no compartan región.
fn nombre_shm(tarjeta: &str) -> String {
    format!("lumen-shm-{}-{}", tarjeta.replace('/', "_"), std::process::id())
}

/// Escribe la petición (frame) y espera la respuesta (frame) con plazo.
///
/// El `read_frame` de shm.rs es spin-blocking y sin plazo; por eso el bucle de
/// espera se hace aquí con `available()` y un reloj, en vez de llamarlo a pelo.
fn pedir(c: &Caliente, json: &str, timeout_s: u64) -> Result<String, String> {
    c.envio
        .write_frame(json.as_bytes())
        .map_err(|e| format!("py:call: write_frame: {e}"))?;

    let inicio = Instant::now();
    let mut buf: Vec<u8> = Vec::new();
    loop {
        if c.respuesta.available() > 0 {
            // Hay datos: el read_frame ya no se queda colgado en la cabecera
            // (el que escribe un frame lo escribe entero en un `write`).
            c.respuesta
                .read_frame(&mut buf)
                .map_err(|e| format!("py:call: read_frame: {e}"))?;
            let texto = String::from_utf8_lossy(&buf).to_string();
            return Ok(texto);
        }
        if inicio.elapsed() > Duration::from_secs(timeout_s) {
            return Err(format!("py:call: TIMEOUT de {timeout_s}s esperando respuesta"));
        }
        std::thread::sleep(Duration::from_millis(1));
    }
}

/// Entrada del device:
/// `$DEVICE("py:call","<tarjeta>","<metodo>","<query>","<cuerpo>",[timeout_s])`
pub fn py_call(host: &MemoryHost, args: &[Value]) -> Result<Value, String> {
    let a: Vec<String> = args.iter().map(|v| v.as_string()).collect();
    if a.is_empty() || a[0].trim().is_empty() {
        return Err("uso: $DEVICE(\"py:call\",\"<tarjeta>\",\"<metodo>\",\"<query>\",\"<cuerpo>\"[,[timeout_s]])".to_string());
    }
    let tarjeta = a[0].trim().to_string();
    let metodo = a.get(1).cloned().unwrap_or_default();
    let query = a.get(2).cloned().unwrap_or_default();
    let cuerpo = a.get(3).cloned().unwrap_or_default();
    let mut timeout_s: u64 = 60;
    if let Some(x) = a.get(4) {
        if let Ok(n) = x.trim().parse::<u64>() {
            timeout_s = n.clamp(1, 300);
        }
    }

    // Permitido: misma lista que shell:exec.
    let allow = config_de(host, "shell_allow");
    let allow: Vec<String> = allow.split(',').map(|s| s.trim().to_lowercase()).filter(|s| !s.is_empty()).collect();
    let (bin, args_bin, shm_mb) = resolver_tarjeta(host, &tarjeta)?;
    if allow.is_empty() {
        return Err("py:call: deshabilitado — falta ^CONFIG(\"shell_allow\")".to_string());
    }
    let base = std::path::Path::new(&bin)
        .file_name()
        .map(|s| s.to_string_lossy().to_lowercase())
        .unwrap_or_else(|| bin.to_lowercase());
    let sin_ext = |s: &str| s.strip_suffix(".exe").unwrap_or(s).to_string();
    let ok = allow.iter().any(|p| p == &bin.to_lowercase() || sin_ext(p) == sin_ext(&base));
    if !ok {
        return Err(format!("py:call: '{bin}' no permitido en ^CONFIG(\"shell_allow\") = {allow:?}"));
    }

    let json = serde_json::json!({ "m": metodo, "q": query, "c": cuerpo }).to_string();

    let mut pool = pool().lock().map_err(|_| "py:call: pool envenenado".to_string())?;

    // Limpieza: matar los que lleven IDLE_SECS sin uso.
    let ahora = Instant::now();
    let caducados: Vec<String> = pool
        .iter()
        .filter(|(_, c)| ahora.duration_since(c.ultimo) > Duration::from_secs(IDLE_SECS))
        .map(|(k, _)| k.clone())
        .collect();
    for k in caducados {
        if let Some(mut c) = pool.remove(&k) {
            let _ = c.child.kill();
            let _ = c.child.wait();
        }
    }

    // ¿Hay caliente y vivo?
    let necesita_lanzar = match pool.get_mut(&tarjeta) {
        Some(c) => !c.vivo(),
        None => true,
    };

    if necesita_lanzar {
        pool.remove(&tarjeta);
        let nombre = nombre_shm(&tarjeta);
        // Region: el MVM la CREA (es el dueño del ciclo de vida); el Python la
        // abre. Se recrea siempre al lanzar el proceso (así no hay estado sucio
        // de un proceso anterior).
        let region = ShmRegion::create(Some(&nombre), Some(shm_mb * 1024 * 1024))
            .map_err(|e| format!("py:call: create shm '{nombre}': {e}"))?;
        region.init_header();
        let envio = region.ring_buffer(RingSide::A);
        let respuesta = region.ring_buffer(RingSide::B);
        let child = lanzar(&bin, &args_bin, &nombre, shm_mb)?;
        pool.insert(
            tarjeta.clone(),
            Caliente { child, region, envio, respuesta, ultimo: Instant::now() },
        );
        // pequeño respiro para que el Python mapee la region (medido en local:
        // el mapa es ~2 ms; 150 ms de margen es de sobra y solo se paga al lanzar)
        std::thread::sleep(Duration::from_millis(150));
    }

    let r = {
        let c = pool.get_mut(&tarjeta).ok_or("py:call: no hay caliente")?;
        let out = pedir(c, &json, timeout_s);
        c.ultimo = Instant::now();
        out
    };

    // Si falló (hijo muerto), se descarta para que la próxima relance.
    if r.is_err() {
        if let Some(mut c2) = pool.remove(&tarjeta) {
            let _ = c2.child.kill();
            let _ = c2.child.wait();
        }
    }
    let texto = r?;
    Ok(Value::cadena(recortar(&texto)))
}

/// `$DEVICE("py:status")` -> estado del pool.
pub fn py_status() -> Result<Value, String> {
    let pool = pool().lock().map_err(|_| "py:call: pool envenenado".to_string())?;
    let ahora = Instant::now();
    let mut partes = Vec::new();
    for (k, c) in pool.iter() {
        let secs = ahora.duration_since(c.ultimo).as_secs();
        partes.push(format!("{k}:vivo,idle={secs}s"));
    }
    if partes.is_empty() {
        return Ok(Value::cadena("(ningún python caliente)".to_string()));
    }
    Ok(Value::cadena(partes.join("; ")))
}

/// Mata todos los calientes (para shutdown limpio).
pub fn py_call_apagar() {
    if let Ok(mut pool) = pool().lock() {
        for (_, c) in pool.iter_mut() {
            let _ = c.child.kill();
            let _ = c.child.wait();
        }
        pool.clear();
    }
}
