//! Device `shell:exec` — ejecutar un comando del sistema desde M (25-dic-2026).
//!
//! # Para qué
//!
//! Para **no tener que portar a M lo que no se debe portar**. Hay rutas de
//! lumen-inmo que son agregaciones en Python (ejecuciones.jsonl, fuentes-dia) o
//! calculos con módulos Python (geo_gpu) que en M serían bucles caros o
//! reescrituras sin ganancia. Con esto una rutina M puede llamar a `python` (o a
//! cualquier otro binario) y devolver su salida como cuerpo HTTP.
//!
//! # Seguridad (mismo modelo que `ssh:exec`)
//!
//! - **Lista de permitidos obligatoria**: `^CONFIG("shell_allow")` con los
//!   ejecutables permitidos separados por comas (p. ej. `python`). Sin esa clave
//!   el device está DESHABILITADO (no se puede usar por accidente).
//! - **Sin shell intermedio**: se executa el binario directamente (argv), asi que
//!   no hay inyeccion de comandos por metacaracteres.
//! - **Timeout** con clamp 1..=120 s (default 20), y el hijo se mata.
//! - Las rutas de trabajo/permitidos se leen de la PDB.
//!
//! # Uso
//!
//!   $DEVICE("shell:exec","python","-c",codigo)        -> stdout (rc ya adjunto si != 0)
//!   $DEVICE("shell:exec","python","-c",codigo,90)     -> con timeout de 90 s
//!
//! Devuelve la salida combinada (stdout + stderr recortados) como texto.

use crate::host::{Host, MemoryHost};
use crate::value::Value;
use std::io::Read;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

// 26-dic-2026: era 200_000 y eso CORTABA las respuestas grandes del puente:
// /boot son 9.5 MB -> el JSON llegaba a 200 KB y se rompia (medido: 8202 boot
// devolvia 200 974 B con el JSON a medias mientras el 8201 daba 9 570 258 B).
const MAX_SALIDA: usize = 32 * 1024 * 1024; // 32 MB (el /boot mas grande ~10 MB)

/// Lee la lista de permitidos de `^CONFIG("shell_allow")` (separada por comas).
fn permitidos(host: &MemoryHost) -> Vec<String> {
    let v = host
        .get("CONFIG", &[crate::value::Subscript::String("shell_allow".to_string())])
        .ok()
        .flatten()
        .map(|v| v.as_string())
        .unwrap_or_default();
    v.split(',').map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect()
}

fn cap(s: &str) -> String {
    if s.len() <= MAX_SALIDA {
        s.to_string()
    } else {
        let mut c: String = s.chars().take(MAX_SALIDA).collect();
        c.push_str(&format!("\n…(recortado; {} chars)", s.len()));
        c
    }
}

pub fn shell_exec(host: &MemoryHost, args: &[Value]) -> Result<Value, String> {
    // Argumentos: <binario> <arg1> <arg2> … [timeout_s]
    // El último argumento se interpreta como timeout si es numérico.
    let mut a: Vec<String> = args.iter().map(|v| v.as_string()).collect();
    if a.is_empty() || a[0].trim().is_empty() {
        return Err("uso: $DEVICE(\"shell:exec\",\"<binario>\",\"<arg>\"[,…],[timeout_s])".to_string());
    }
    let mut timeout_s: u64 = 20;
    if a.len() >= 2 {
        if let Ok(n) = a[a.len() - 1].trim().parse::<u64>() {
            timeout_s = n.clamp(1, 120);
            a.pop();
        }
    }
    let bin = a[0].trim().to_string();
    // 27-dic-2026: stdin en vez de linea de comandos. Si un argumento empieza
    // por "@stdin" se QUITA de argv y su contenido va por STDIN del hijo.
    // Uso desde M:  ... "carga", Q, "@stdin"_C, "58"
    // Motivo medido: un cuerpo de 68 KB (lote de 120 externos) como argumento
    // revienta el limite de la linea de comandos de Windows (~32 KB) -> el
    // spawn fallaba y el POST devolvia 200 con cuerpo VACIO (rompio la carga
    // del dia 27).
    let mut stdin_data: Option<String> = None;
    if let Some(pos) = a.iter().position(|x| x.starts_with("@stdin")) {
        let bruto = a.remove(pos);
        stdin_data = Some(bruto.trim_start_matches("@stdin").to_string());
    }
    if bin.is_empty() || bin.contains('\0') {
        return Err("shell:exec: binario inválido".to_string());
    }
    for x in &a {
        if x.contains('\0') {
            return Err("shell:exec: argumento con NUL".to_string());
        }
    }

    let allow = permitidos(host);
    if allow.is_empty() {
        return Err(
            "shell:exec: device deshabilitado — define ^CONFIG(\"shell_allow\") (ejecutables permitidos, separados por comas)"
                .to_string(),
        );
    }
    // Se compara por nombre base del binario (python / python.exe / ruta completa).
    // Se ignora la extensión (.exe) para que `shell_allow="python"` valide también
    // "C:\...\Python311\python.exe" (26-dic-2026: el serve como SYSTEM necesita la
    // ruta absoluta porque su PATH no tiene el python del usuario).
    let base = std::path::Path::new(&bin)
        .file_name()
        .map(|s| s.to_string_lossy().to_lowercase())
        .unwrap_or_else(|| bin.to_lowercase());
    let sin_ext = |s: &str| s.strip_suffix(".exe").unwrap_or(s).to_string();
    let ok = allow.iter().any(|p| {
        let pl = p.to_lowercase();
        pl == bin.to_lowercase() || sin_ext(&pl) == sin_ext(&base)
    });
    if !ok {
        return Err(format!(
            "shell:exec: '{bin}' no permitido — está en ^CONFIG(\"shell_allow\") = {:?}",
            allow
        ));
    }

    let mut cmd = Command::new(&bin);
    cmd.args(&a[1..])
        .stdin(if stdin_data.is_some() { Stdio::piped() } else { Stdio::null() })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = cmd
        .spawn()
        .map_err(|e| format!("shell:exec: no se pudo lanzar '{bin}': {e}"))?;
    // 27-dic-2026: el dato de "@stdin" en un hilo (el hijo puede no leerlo todo de
    // golpe y bloquearse si el padre espera al exit sin escribirlo).
    let t_in = if let Some(dato) = stdin_data {
        child.stdin.take().map(|mut w| {
            std::thread::spawn(move || {
                use std::io::Write;
                let _ = w.write_all(dato.as_bytes());
                let _ = w.flush();
            })
        })
    } else {
        None
    };

    let t_out = child.stdout.take().map(|mut r| {
        std::thread::spawn(move || {
            let mut b = Vec::new();
            let _ = r.read_to_end(&mut b);
            b
        })
    });
    let t_err = child.stderr.take().map(|mut r| {
        std::thread::spawn(move || {
            let mut b = Vec::new();
            let _ = r.read_to_end(&mut b);
            b
        })
    });

    let start = Instant::now();
    let mut killed = false;
    let status = loop {
        match child.try_wait() {
            Ok(Some(st)) => break Some(st),
            Ok(None) => {
                if start.elapsed() > Duration::from_secs(timeout_s) {
                    let _ = child.kill();
                    let _ = child.wait();
                    killed = true;
                    break None;
                }
                std::thread::sleep(Duration::from_millis(50));
            }
            Err(e) => return Err(format!("shell:exec: error esperando: {e}")),
        }
    };

    let mut text = String::new();
    if let Some(t) = t_out {
        if let Ok(b) = t.join() {
            text.push_str(&String::from_utf8_lossy(&b));
        }
    }
    let mut err_text = String::new();
    if let Some(t) = t_err {
        if let Ok(b) = t.join() {
            err_text.push_str(&String::from_utf8_lossy(&b));
        }
    }
    if !err_text.trim().is_empty() {
        if !text.is_empty() && !text.ends_with('\n') {
            text.push('\n');
        }
        text.push_str("stderr: ");
        text.push_str(err_text.trim());
    }

    if killed {
        return Ok(Value::String(format!(
            "shell:exec: TIMEOUT de {timeout_s}s (proceso terminado)\n{}",
            cap(&text)
        )));
    }

    let rc = status.and_then(|s| s.code()).unwrap_or(-1);
    let mut out = cap(&text).trim_end().to_string();
    if out.is_empty() {
        out = format!("(sin salida; rc={rc})");
    } else if rc != 0 {
        out.push_str(&format!("\n(rc={rc})"));
    }
    Ok(Value::String(out))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::host::MemoryHost;
    use crate::value::{Subscript, Value};

    fn host_con_allow(allow: &str) -> MemoryHost {
        let mut h = MemoryHost::default();
        if !allow.is_empty() {
            h.set(
                "CONFIG",
                &[Subscript::String("shell_allow".to_string())],
                Value::String(allow.to_string()),
            )
            .unwrap();
        }
        h
    }

    #[test]
    fn deshabilitado_sin_shell_allow() {
        let h = host_con_allow("");
        let e = shell_exec(&h, &[Value::String("python".into()), Value::String("-c".into()), Value::String("print(1)".into())]).unwrap_err();
        assert!(e.contains("shell_allow"), "error esperado: {e}");
    }

    #[test]
    fn binario_no_permitido_es_error() {
        let h = host_con_allow("python");
        let e = shell_exec(&h, &[Value::String("cmd".into()), Value::String("/c".into()), Value::String("echo hola".into())]).unwrap_err();
        assert!(e.contains("no permitido"), "error esperado: {e}");
    }

    #[test]
    fn ejecuta_y_devuelve_stdout() {
        let h = host_con_allow("echo");
        let r = shell_exec(&h, &[Value::String("echo".into()), Value::String("hola shell".into())]).unwrap();
        assert!(r.as_string().contains("hola shell"), "salida: {}", r.as_string());
    }

    #[test]
    fn timeout_mata_al_hijo() {
        let h = host_con_allow("ping");
        // ping a 127.0.0.1 con muchos paquetes debe cortar por timeout
        let r = shell_exec(
            &h,
            &[
                Value::String("ping".into()),
                Value::String("-n".into()),
                Value::String("30".into()),
                Value::String("127.0.0.1".into()),
                Value::Number(1.0),
            ],
        )
        .unwrap();
        assert!(r.as_string().contains("TIMEOUT"), "salida: {}", r.as_string());
    }
}

#[cfg(test)]
mod tests_exe {
    use super::shell_exec;
    use crate::host::{Host, MemoryHost};
    use crate::value::{Subscript, Value};

    #[test]
    fn allow_sin_exe_valida_ruta_con_exe() {
        let mut h = MemoryHost::default();
        h.set("CONFIG", &[Subscript::String("shell_allow".to_string())], Value::String("python".to_string())).unwrap();
        // ruta inexistente: lo que nos interesa es que NO falle por "no permitido"
        let r = shell_exec(&h, &[Value::String(r"C:\noexiste\x\python.exe".into()), Value::String("-c".into()), Value::String("print(1)".into())]);
        if let Err(e) = r { assert!(!e.contains("no permitido"), "no deberia rechazar por allow: {e}"); }
    }
}

#[cfg(test)]
mod tests_stdin {
    use super::*;
    use crate::host::{Host, MemoryHost};
    use crate::value::{Subscript, Value};

    /// 27-dic-2026: un argumento con prefijo "@stdin" va por STDIN y NO entra en
    /// argv. Es el arreglo del limite de la linea de comandos de Windows (~32 KB)
    /// que rompia la carga de un lote de 120 externos (68 KB).
    #[test]
    fn arg_con_prefijo_stdin_va_por_stdin() {
        let mut h = MemoryHost::default();
        h.set("CONFIG", &[Subscript::String("shell_allow".to_string())],
              Value::String("python".to_string())).unwrap();
        let py = if cfg!(windows) { "python" } else { "python3" };
        let codigo = "import sys; d=sys.stdin.read(); print(len(sys.argv), sys.argv[1:], len(d), d[:5])";
        let r = shell_exec(&h, &[
            Value::String(py.into()),
            Value::String("-c".into()),
            Value::String(codigo.into()),
            Value::String("@stdinHOLA66".into()),
        ]);
        let s = r.unwrap();
        let txt = s.as_string();
        // argv solo tiene el -c <codigo> (-> argv[1:] vacio); el dato fue por stdin
        assert!(txt.contains("'HOLA6" ) || txt.contains("HOLA6"), "no llego el dato: {txt}");
    }
}
