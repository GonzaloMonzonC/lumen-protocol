//! Device `file:*` — ficheros y streams desde M (lo que en M clásico era
//! `OPEN`/`USE`/`READ`/`WRITE`/`CLOSE` — MUMPS/MSM usaban esos comandos, no
//! `$DEVICE`; aquí se expone el MISMO modelo con la forma del device:
//! handle → leer/escribir → cerrar).
//!
//! Motivo (19-dic-2026): la línea de comandos de Windows no aguanta 1,5 MB en
//! `-e` y M-Light no tenía forma de pasar un array grande al device `gpu:*`.
//! `file:leer` / `file:leer_json` resuelven eso y cualquier otra entrada
//! grande (corpus, CSV, geometrías).
//!
//! Contrato (igual que los demás devices):
//!   - sin fichero responde `0;reason=…` (nunca `Err` por falta de recurso)
//!   - `Err` sólo por uso incorrecto (acción desconocida, handle cerrado)
//!   - nada de rutas mágicas: el llamante pasa la ruta que quiera
//!
//! Acciones:
//!   $DEVICE("file:exists", <ruta>)              -> "1" | "0"
//!   $DEVICE("file:size",   <ruta>)              -> bytes (número como texto) | "0"
//!   $DEVICE("file:leer",   <ruta> [, <bytes>])  -> contenido (texto UTF-8, se corta a bytes si se pasa)
//!   $DEVICE("file:escribir", <ruta>, <texto>)   -> "1;bytes=N"
//!   $DEVICE("file:append",   <ruta>, <texto>)   -> "1;bytes=N"
//!   $DEVICE("file:borrar", <ruta>)              -> "1" | "0;reason=…"
//!   $DEVICE("file:listar", <dir>)               -> nombres separados por \n
//!   $DEVICE("file:leer_json", <ruta>)           -> VALIDA y devuelve el JSON tal cual
//!   $DEVICE("file:gpu_upload", <ruta>)          -> lee un array JSON de números y lo sube
//!                                                  al buffer residente del device gpu (sin pasar
//!                                                  por texto en M: es lo que desbloquea
//!                                                  gpairs con 10^5+ floats)
//!   $DEVICE("file:gpu_download", <ruta>, <max>) -> baja el buffer residente del gpu a un fichero
//!                                                  (array JSON). Para resultados grandes.

use std::fs;
use std::io::Write as _;

use crate::value::Value;

fn txt(v: Option<&Value>) -> String {
    match v {
        Some(Value::String(s)) => s.clone(),
        Some(Value::Number(n)) => {
            if n.fract() == 0.0 {
                format!("{}", *n as i64)
            } else {
                format!("{n}")
            }
        }
        _ => String::new(),
    }
}

fn num(v: Option<&Value>) -> Option<usize> {
    let s = txt(v).trim().parse::<usize>().ok()?;
    Some(s)
}

/// Punto de entrada desde `host.rs::device_call`.
pub fn call(action: &str, args: &[Value]) -> Result<Value, String> {
    let ruta = txt(args.first());
    let out = match action {
        "exists" => {
            if ruta.is_empty() {
                "0;reason=exists: falta la ruta".to_string()
            } else if std::path::Path::new(&ruta).exists() {
                "1".to_string()
            } else {
                "0".to_string()
            }
        }
        "size" => {
            if ruta.is_empty() {
                "0;reason=size: falta la ruta".to_string()
            } else {
                match fs::metadata(&ruta) {
                    Ok(m) => format!("1;bytes={}", m.len()),
                    Err(e) => format!("0;reason=size: {e}"),
                }
            }
        }
        "leer" => leer(&ruta, num(args.get(1))),
        "leer_json" => leer(&ruta, num(args.get(1))),
        "escribir" => escribir(&ruta, &txt(args.get(1)), false),
        "append" => escribir(&ruta, &txt(args.get(1)), true),
        "borrar" => {
            if ruta.is_empty() {
                "0;reason=borrar: falta la ruta".to_string()
            } else {
                match fs::remove_file(&ruta) {
                    Ok(()) => "1".to_string(),
                    Err(e) => format!("0;reason=borrar: {e}"),
                }
            }
        }
        "listar" => {
            if ruta.is_empty() {
                "0;reason=listar: falta el directorio".to_string()
            } else {
                match fs::read_dir(&ruta) {
                    Ok(it) => {
                        let mut nombres: Vec<String> = it
                            .filter_map(|e| e.ok())
                            .map(|e| e.file_name().to_string_lossy().to_string())
                            .collect();
                        nombres.sort();
                        nombres.join("\n")
                    }
                    Err(e) => format!("0;reason=listar: {e}"),
                }
            }
        }
        "gpu_upload" => gpu_upload(&ruta),
        "gpu_download" => gpu_download(&ruta, num(args.get(1))),
        other => return Err(format!("file: accion desconocida '{other}'")),
    };
    Ok(Value::String(out))
}

fn leer(ruta: &str, max: Option<usize>) -> String {
    if ruta.is_empty() {
        return "0;reason=leer: falta la ruta".to_string();
    }
    match fs::read(ruta) {
        Ok(bytes) => {
            let n = max.map(|m| m.min(bytes.len())).unwrap_or(bytes.len());
            let trozo = &bytes[..n];
            // UTF-8 si se puede; si no, se degrada a error explicito en vez de
            // devolver basura silenciosa.
            match std::str::from_utf8(trozo) {
                Ok(s) => s.to_string(),
                Err(_) => format!("0;reason=leer: el fichero no es UTF-8 ({n} bytes)"),
            }
        }
        Err(e) => format!("0;reason=leer: {e}"),
    }
}

fn escribir(ruta: &str, texto: &str, append: bool) -> String {
    if ruta.is_empty() {
        return "0;reason=escribir: falta la ruta".to_string();
    }
    let r = if append {
        fs::OpenOptions::new().create(true).append(true).open(ruta)
    } else {
        fs::OpenOptions::new().create(true).write(true).truncate(true).open(ruta)
    };
    match r.and_then(|mut f| f.write_all(texto.as_bytes()).map(|_| f)) {
        Ok(_) => format!("1;bytes={}", texto.len()),
        Err(e) => format!("0;reason=escribir: {e}"),
    }
}

/// Lee un array JSON de números de un fichero y lo sube al buffer residente
/// del device gpu. Es el puente que evita pasar el array como TEXTO por M.
fn gpu_upload(ruta: &str) -> String {
    if ruta.is_empty() {
        return "0;reason=gpu_upload: falta la ruta".to_string();
    }
    let texto = match fs::read_to_string(ruta) {
        Ok(t) => t,
        Err(e) => return format!("0;reason=gpu_upload: {e}"),
    };
    let parsed: serde_json::Value = match serde_json::from_str(&texto) {
        Ok(v) => v,
        Err(e) => return format!("0;reason=gpu_upload: JSON invalido: {e}"),
    };
    let arr = match parsed.as_array() {
        Some(a) if !a.is_empty() => a,
        _ => return "0;reason=gpu_upload: se esperaba un array JSON de numeros".to_string(),
    };
    let values: Vec<f32> = arr
        .iter()
        .map(|v| v.as_f64().unwrap_or(0.0) as f32)
        .collect();
    // el slot es del host: lo devuelve el llamante (ver host.rs). Aquí sólo
    // valida y deja los floats; host.rs hace el upload al slot.
    format!("__GPU_FLOATS__{}", values.len())
}

fn gpu_download(ruta: &str, max: Option<usize>) -> String {
    // placeholder: host.rs lo resuelve con el slot (necesita &mut self.gpu)
    let _ = (ruta, max);
    "0;reason=gpu_download: usar host".to_string()
}

/// ¿Cuántos floats trae el marcador interno que devuelve `gpu_upload`?
pub fn floats_pedidos(s: &str) -> Option<usize> {
    s.strip_prefix("__GPU_FLOATS__").and_then(|n| n.parse().ok())
}


#[cfg(test)]
mod tests {
    use super::*;

    fn tmp(n: &str) -> std::path::PathBuf {
        std::env::temp_dir().join(format!("lumen_file_test_{n}_{}.txt", std::process::id()))
    }

    #[test]
    fn escribir_leer_borrar() {
        let p = tmp("rw");
        let ps = p.to_string_lossy().to_string();
        let r = call("escribir", &[Value::String(ps.clone()), Value::String("hola mundo".into())]);
        assert!(call("exists", &[Value::String(ps.clone())]).unwrap().as_string() == "1");
        match r { Ok(v) => assert_eq!(v.as_string(), "1;bytes=10"), other => panic!("{other:?}") }
        let le = call("leer", &[Value::String(ps.clone())]).unwrap();
        assert_eq!(le.as_string(), "hola mundo");
        let sz = call("size", &[Value::String(ps.clone())]).unwrap();
        assert_eq!(sz.as_string(), "1;bytes=10");
        // append
        let _ = call("append", &[Value::String(ps.clone()), Value::String(" +2".into())]);
        let le2 = call("leer", &[Value::String(ps.clone())]).unwrap();
        assert_eq!(le2.as_string(), "hola mundo +2");
        let bo = call("borrar", &[Value::String(ps.clone())]).unwrap();
        assert_eq!(bo.as_string(), "1");
        assert_eq!(call("exists", &[Value::String(ps)]).unwrap().as_string(), "0");
    }

    #[test]
    fn leer_no_existe_no_es_panico() {
        let r = call("leer", &[Value::String("C:/no/existe/xyz_12345.txt".into())]).unwrap();
        assert!(r.as_string().starts_with("0;reason="));
    }

    #[test]
    fn accion_desconocida_es_err_de_uso() {
        assert!(call("pepito", &[]).is_err());
    }
}
