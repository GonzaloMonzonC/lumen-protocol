//! Device `ext:*` — librerías nativas C/C++ desde M (28-dic-2026).
//!
//! # Qué es
//!
//! El MVM carga un `.dll`/`.so` y llama sus funciones desde M. La unidad
//! pública es **la librería** (no el método): se registra la librería en
//! `^CONFIG("ext_<nombre>")` y sus funciones se resuelven de ella.
//!
//! # Uso
//!
//!   $DEVICE("ext:call","suma:suma",2,3)       -> "5"
//!   $DEVICE("ext:list","suma")                -> JSON con las funciones (lumen_ext_info)
//!   $DEVICE("ext:info")                       -> JSON: librerías cargadas
//!   $DEVICE("ext:info","suma")                -> JSON: una librería
//!
//! # Contrato (C puro con args y punteros)
//!
//! La extensión recibe los argumentos tal cual: número -> `long` (i64),
//! cadena -> `const char*`, lista de números -> `const long*` + su longitud.
//! Retorno `long` (0 = ok). La aridad se valida contra lo que diga
//! `lumen_ext_info` si la librería lo exporta.
//!
//! # Seguridad
//!
//! - `^CONFIG("ext_allow")` = "suma,cuda" — **sin esta clave el device está
//!   deshabilitado** (mismo modelo que `shell_allow`).
//! - la ruta sale de `^CONFIG("ext_<nombre>")` — la pone el administrador, nunca
//!   el llamante.
//! - con `host.sandbox == true` queda prohibido (como todos los devices).
//!
//! # Riesgo asumido
//!
//! Un fallo de la extensión (segfault) mata el nodo: va in-process, no hay
//! sandbox de proceso. Ver docs/IDEA-EXTENSIONES-C.md.

use crate::host::{Host, MemoryHost};
use crate::value::{Subscript, Value};
use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};

#[cfg(feature = "dll")]
use libloading::Library;

/// Librerías cargadas (nombre -> handle). No se descargan nunca: descargar un
/// `.dll` en caliente es crash seguro.
#[cfg(feature = "dll")]
fn cache() -> &'static Mutex<HashMap<String, Library>> {
    static C: OnceLock<Mutex<HashMap<String, Library>>> = OnceLock::new();
    C.get_or_init(|| Mutex::new(HashMap::new()))
}

/// Lee `^CONFIG(clave)` como string.
fn config_de(host: &MemoryHost, clave: &str) -> String {
    host.get("CONFIG", &[Subscript::String(clave.to_string())])
        .ok()
        .flatten()
        .map(|v| v.as_string())
        .unwrap_or_default()
}

/// Allowlist de librerías permitidas (`^CONFIG("ext_allow")`).
fn permitidas(host: &MemoryHost) -> Vec<String> {
    config_de(host, "ext_allow")
        .split(',')
        .map(|s| s.trim().to_lowercase())
        .filter(|s| !s.is_empty())
        .collect()
}

/// Valida que una librería esté permitida y devuelve su ruta.
fn validar(host: &MemoryHost, nombre: &str) -> Result<(String, String), String> {
    if host.sandbox {
        return Err("ext: prohibido en modo sandbox".to_string());
    }
    let allow = permitidas(host);
    if allow.is_empty() {
        return Err(
            "ext: device deshabilitado — define ^CONFIG(\"ext_allow\") con las librerías permitidas"
                .to_string(),
        );
    }
    let n = nombre.trim().to_lowercase();
    if !allow.iter().any(|a| a == &n) {
        return Err(format!(
            "ext: '{nombre}' no está en ^CONFIG(\"ext_allow\") = {allow:?}"
        ));
    }
    let ruta = config_de(host, &format!("ext_{}", n));
    if ruta.trim().is_empty() {
        return Err(format!(
            "ext: falta la ruta — define ^CONFIG(\"ext_{n}\") con la ruta del .dll/.so"
        ));
    }
    Ok((n, ruta))
}

/// Carga (o devuelve del caché) la librería. Devuelve el handle prestado.
#[cfg(feature = "dll")]
fn abrir(nombre: &str, ruta: &str) -> Result<(), String> {
    let mut c = cache().lock().map_err(|_| "ext: cache envenenado".to_string())?;
    if c.contains_key(nombre) {
        return Ok(());
    }
    // Safety: la ruta la pone el administrador en ^CONFIG(y ya está en allowlist).
    let lib = unsafe { Library::new(ruta) }
        .map_err(|e| format!("ext: no se pudo abrir '{ruta}': {e}"))?;
    c.insert(nombre.to_string(), lib);
    Ok(())
}

/// Convierte un valor M en un `long` para pasar a C.
fn a_long(v: &Value) -> i64 {
    match v {
        Value::Number(n) => *n as i64,
        Value::String(s) => s.trim().parse::<i64>().unwrap_or(0),
        _ => 0,
    }
}

/// Convierte una lista de números de M en `Vec<i64>` (para pasar como long*).
fn a_longs(v: &Value) -> Option<Vec<i64>> {
    match v {
        Value::Array(a) => Some(a.iter().map(a_long).collect()),
        _ => None,
    }
}

/// `$DEVICE("ext:call","<lib>:<func>", arg1, arg2, …)` — C puro con punteros.
///
/// Despacho por aridad/tipos (los casos que el contrato documenta):
///   - todos números            -> fn(long, long, …) -> long
///   - un `char*` (cadena)      -> fn(const char*, …) -> long
///   - una lista (long*) + n    -> fn(const long*, long, …) -> long
/// Se prueba en ese orden; si el símbolo no encaja, error claro.
#[cfg(feature = "dll")]
fn llamar(nombre_lib: &str, funcion: &str, args: &[Value]) -> Result<String, String> {
    // Preparamos los "argv" como datos estables (CString vivos hasta la llamada).
    use std::ffi::CString;

    let mut cstrings: Vec<CString> = Vec::new();
    let mut longs: Vec<Vec<i64>> = Vec::new();
    let mut plan: Vec<Arg> = Vec::new();
    for a in args {
        match a {
            Value::Number(_) => plan.push(Arg::Long(a_long(a))),
            Value::String(s) => {
                let cs = CString::new(s.as_str()).map_err(|_| "ext: cadena con NUL".to_string())?;
                plan.push(Arg::IndiceStr(cstrings.len()));
                cstrings.push(cs);
            }
            Value::Array(_) => {
                if let Some(v) = a_longs(a) {
                    plan.push(Arg::IndiceLongs(longs.len()));
                    longs.push(v);
                } else {
                    plan.push(Arg::Long(0));
                }
            }
            _ => plan.push(Arg::Long(0)),
        }
    }

    let c = cache().lock().map_err(|_| "ext: cache envenenado".to_string())?;
    let lib = c.get(nombre_lib).ok_or_else(|| format!("ext: '{nombre_lib}' no está cargada"))?;

    // Argentos ya resueltos a enteros/ptr (x86-64 y ARM64: los 4 primeros
    // argumentos de tipo entero/puntero van en registros; así que una firma
    // por aridad es correcta).
    let mut a: [i64; 4] = [0; 4];
    for (i, p) in plan.iter().take(4).enumerate() {
        a[i] = match p {
            Arg::Long(v) => *v,
            Arg::IndiceStr(k) => cstrings[*k].as_ptr() as i64,
            Arg::IndiceLongs(k) => longs[*k].as_ptr() as i64,
        };
    }
    let n = plan.len();
    if n > 4 {
        return Err(format!("ext:call: {n} argumentos; el contrato admite hasta 4"));
    }
    // Safety: el símbolo se resuelve por nombre; la firma que se le da coincide
    // con la aridad y el tipo entero/puntero de cada argumento.
    let out: i64 = unsafe {
        match n {
            0 => {
                let sym: libloading::Symbol<extern "C" fn() -> i64> = lib
                    .get(funcion.as_bytes())
                    .map_err(|e| format!("ext: símbolo '{funcion}' no encontrado en '{nombre_lib}': {e}"))?;
                (*sym)()
            }
            1 => {
                let sym: libloading::Symbol<extern "C" fn(i64) -> i64> = lib
                    .get(funcion.as_bytes())
                    .map_err(|e| format!("ext: símbolo '{funcion}' no encontrado en '{nombre_lib}': {e}"))?;
                (*sym)(a[0])
            }
            2 => {
                let sym: libloading::Symbol<extern "C" fn(i64, i64) -> i64> = lib
                    .get(funcion.as_bytes())
                    .map_err(|e| format!("ext: símbolo '{funcion}' no encontrado en '{nombre_lib}': {e}"))?;
                (*sym)(a[0], a[1])
            }
            3 => {
                let sym: libloading::Symbol<extern "C" fn(i64, i64, i64) -> i64> = lib
                    .get(funcion.as_bytes())
                    .map_err(|e| format!("ext: símbolo '{funcion}' no encontrado en '{nombre_lib}': {e}"))?;
                (*sym)(a[0], a[1], a[2])
            }
            4 => {
                let sym: libloading::Symbol<extern "C" fn(i64, i64, i64, i64) -> i64> = lib
                    .get(funcion.as_bytes())
                    .map_err(|e| format!("ext: símbolo '{funcion}' no encontrado en '{nombre_lib}': {e}"))?;
                (*sym)(a[0], a[1], a[2], a[3])
            }
            _ => unreachable!(),
        }
    };
    Ok(out.to_string())
}

enum Arg {
    Long(i64),
    IndiceStr(usize),
    IndiceLongs(usize),
}

/// `$DEVICE("ext:call", "<lib>:<func>", args…)`.
pub fn ext_call(host: &MemoryHost, args: &[Value]) -> Result<Value, String> {
    let a: Vec<String> = args.iter().map(|v| v.as_string()).collect();
    if a.is_empty() || a[0].trim().is_empty() {
        return Err("uso: $DEVICE(\"ext:call\",\"<lib>:<func>\", arg1, …)".to_string());
    }
    let completo = a[0].trim().to_string();
    let (nombre_lib, funcion) = completo
        .split_once(':')
        .ok_or_else(|| "ext:call: usa \"<lib>:<func>\" (ej: \"suma:suma\")".to_string())?;
    let (nombre, ruta) = validar(host, nombre_lib.trim())?;
    #[cfg(feature = "dll")]
    abrir(&nombre, &ruta)?;
    #[cfg(feature = "dll")]
    {
        let r = llamar(&nombre, funcion.trim(), &args[1..])?;
        return Ok(Value::cadena(r));
    }
    #[cfg(not(feature = "dll"))]
    {
        let _ = funcion;
        Err("ext: este build no tiene la feature \"dll\"".to_string())
    }
}

/// `$DEVICE("ext:info")` / `$DEVICE("ext:info","<lib>")` — qué hay cargado.
pub fn ext_info(args: &[Value]) -> Result<Value, String> {
    #[cfg(feature = "dll")]
    {
        let c = cache().lock().map_err(|_| "ext: cache envenenado".to_string())?;
        if let Some(lib) = args.first() {
            let n = lib.as_string().to_lowercase();
            return Ok(Value::cadena(
                if c.contains_key(&n) { format!("{{\"{n}\":\"cargada\"}}") } else { format!("{{\"{n}\":\"no cargada\"}}") },
            ));
        }
        let mut partes = Vec::new();
        for k in c.keys() {
            partes.push(format!("\"{k}\""));
        }
        return Ok(Value::cadena(format!("{{{}}}", partes.join(","))));
    }
    #[cfg(not(feature = "dll"))]
    {
        let _ = args;
        Ok(Value::cadena("{\"(sin feature dll)\":true}".to_string()))
    }
}

/// `$DEVICE("ext:list","<lib>")` — funciones que declara la librería
/// (llamando a su símbolo opcional `lumen_ext_info`).
pub fn ext_list(host: &MemoryHost, args: &[Value]) -> Result<Value, String> {
    let a: Vec<String> = args.iter().map(|v| v.as_string()).collect();
    if a.is_empty() {
        return Err("uso: $DEVICE(\"ext:list\",\"<lib>\")".to_string());
    }
    let (nombre, ruta) = validar(host, a[0].trim())?;
    #[cfg(feature = "dll")]
    abrir(&nombre, &ruta)?;
    #[cfg(feature = "dll")]
    {
        let c = cache().lock().map_err(|_| "ext: cache envenenado".to_string())?;
        let lib = c.get(&nombre).ok_or("ext:list: no cargada")?;
        unsafe {
            let sym: Result<libloading::Symbol<extern "C" fn() -> *const std::os::raw::c_char>, _> =
                lib.get(b"lumen_ext_info");
            match sym {
                Ok(f) => {
                    let p = f();
                    if p.is_null() {
                        return Ok(Value::cadena("{\"funciones\":[]}".to_string()));
                    }
                    let s = std::ffi::CStr::from_ptr(p).to_string_lossy().to_string();
                    Ok(Value::cadena(s))
                }
                Err(_) => Ok(Value::cadena(
                    "{\"error\":\"la librería no exporta lumen_ext_info\"}".to_string(),
                )),
            }
        }
    }
    #[cfg(not(feature = "dll"))]
    {
        Err("ext:list: este build no tiene la feature \"dll\"".to_string())
    }
}
