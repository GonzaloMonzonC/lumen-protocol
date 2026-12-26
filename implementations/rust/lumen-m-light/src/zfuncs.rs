//! Funciones MUMPS/InterSystems clásicas que faltaban (26-dic-2026).
//!
//! El motor no tiene `chrono`: la conversión de `$HOROLOG` a fecha se hace con
//! el algoritmo civil-from-days de Howard Hinnant (exacto, ~10 lineas).
//!
//! # Semántica (según el estándar, y qué se deja fuera)
//!
//! ## `$ZDATE(h[,formato])`
//! InterSystems: `$ZDATE(horolog, formato[, errores])` con formato de letras:
//!   YYYY  año 4 cifras · YY 2 · MM mes · DD día · HH hora · MM minuto · SS segundo
//! (ojo: en InterSystems MM es el mes o el minuto según el contexto; aquí se
//!  acepta el formato habitual `YYYY-MM-DD` y `YYYY-MM-DD HH:MM:SS`).
//! Si no se pasa formato: `YYYY-MM-DD HH:MM:SS` (útil y sin ambigüedad).
//! **No** se implementa: el 3er arg (errores) ni los formatos US.
//!
//! ## `$ZCONVERT(s, "U"|"L")`
//! InterSystems: `$ZCONVERT(cadena, "U")` -> MAYUSCULAS,
//! `$ZCONVERT(cadena, "L")` -> minusculas. Otro 2º argumento -> error claro.
//! **No** se implementa: `$ZCONVERT(cadena,"I")` (títulos) ni `"W"`/`"T"`.
//!
//! ## `$ZTR(s, desde, hasta)`
//! `$TRANSLATE` de MUMPS es 1-a-1 (no expande). `$ZTR` de algunos dialectos SÍ
//! expande: cada carácter de `desde` se sustituye por la **cadena** correspondiente
//! (separadas por el mismo criterio 1-a-1 si `hasta` trae un carácter; para
//! expandir se separa `hasta` por `,` o `.` — aquí por `.` como en MSM).
//! Con 2 argumentos BORRA (como $TR).

/// $HOROLOG del epoch Unix (dia 0 = 1840-12-31). Mismo valor que `vm.rs`.
const HOROLOG_UNIX_EPOCH_DAYS: u64 = 47117;

/// Civil date from days since 1970-01-01 (Howard Hinnant).
/// Devuelve (anio, mes, dia) con mes 1..12.
fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64; // [0, 146096]
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365; // [0, 399]
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100); // [0, 365]
    let mp = (5 * doy + 2) / 153; // [0, 11]
    let d = doy - (153 * mp + 2) / 5 + 1; // [1, 31]
    let m = if mp < 10 { mp + 3 } else { mp - 9 }; // [1, 12]
    (y + if m <= 2 { 1 } else { 0 }, m as u32, d as u32)
}

/// Divide un `$HOROLOG` ("67930,4655") en (dias, segundos). Acepta tambien solo dias.
fn parte_horolog(h: &str) -> Option<(i64, i64)> {
    let s = h.trim();
    if s.is_empty() {
        return None;
    }
    let (d, seg) = match s.split_once(',') {
        Some((a, b)) => (a.trim(), b.trim()),
        None => (s, "0"),
    };
    let dias: i64 = d.parse().ok()?;
    let segs: i64 = seg.parse().ok()?;
    Some((dias, segs))
}

/// `$ZDATE(horolog[,formato])` -> fecha/hora formateada.
///
/// Formato: letras YYYY, YY, MM (mes), DD, HH, MM/MM, SS. Para que MM no sea
/// ambiguo: se sustituyen los tokens mas largos primero (YYYY antes YY).
/// Sin formato: "YYYY-MM-DD HH:MM:SS".
pub fn zdate(h: &str, formato: &str) -> Result<String, String> {
    let Some((dias, segs)) = parte_horolog(h) else {
        return Err(format!("$ZDATE: horolog invalido '{h}' (espera $H, p.ej. 67930,4655)"));
    };
    let unix_dias = dias - HOROLOG_UNIX_EPOCH_DAYS as i64;
    let (a, m, d) = civil_from_days(unix_dias);
    let hh = (segs / 3600) % 24;
    let mi = (segs % 3600) / 60;
    let ss = segs % 60;
    if formato.trim() == "%Y-%m-%d" || formato.trim() == "%Y-%m-%dT%H:%M:%S" {
        // comodidad: si alguien pasa un strftime de Python, se respeta
        let base = format!("{:04}-{:02}-{:02}", a, m, d);
        return Ok(if formato.contains('T') {
            format!("{base}T{:02}:{:02}:{:02}", hh, mi, ss)
        } else {
            base
        });
    }
    if formato.trim().is_empty() {
        return Ok(format!("{:04}-{:02}-{:02} {:02}:{:02}:{:02}", a, m, d, hh, mi, ss));
    }
    // formato con letras: sustituir en una pasada (los tokens se reconocen por largo)
    let mut out = String::new();
    let b: Vec<char> = formato.chars().collect();
    let mut i = 0;
    while i < b.len() {
        // token mas largo primero
        let tok: &str = if b.len() - i >= 4 {
            &b[i..i + 4].iter().collect::<String>()
        } else {
            ""
        };
        match tok {
            "YYYY" => {
                out.push_str(&format!("{:04}", a));
                i += 4;
                continue;
            }
            _ => {}
        }
        let t2: String = if b.len() - i >= 2 {
            b[i..i + 2].iter().collect()
        } else {
            String::new()
        };
        match t2.as_str() {
            "YY" => {
                out.push_str(&format!("{:02}", a % 100));
                i += 2;
                continue;
            }
            "MM" => {
                // Mes si lo que sigue no es ':' (heuristico) — en InterSystems es "mes";
                // los minutos suelen ir con HH:MM, asi que si el anterior fue HH -> minuto.
                if out.ends_with(':') {
                    out.push_str(&format!("{:02}", mi));
                } else {
                    out.push_str(&format!("{:02}", m));
                }
                i += 2;
                continue;
            }
            "DD" => {
                out.push_str(&format!("{:02}", d));
                i += 2;
                continue;
            }
            "HH" => {
                out.push_str(&format!("{:02}", hh));
                i += 2;
                continue;
            }
            "SS" => {
                out.push_str(&format!("{:02}", ss));
                i += 2;
                continue;
            }
            _ => {}
        }
        out.push(b[i]);
        i += 1;
    }
    Ok(out)
}

/// `$ZCONVERT(cadena,"U"|"L")` — mayusculas / minusculas.
pub fn zconvert(s: &str, modo: &str) -> Result<String, String> {
    match modo.trim().to_uppercase().as_str() {
        "U" => Ok(s.to_uppercase()),
        "L" => Ok(s.to_lowercase()),
        otro => Err(format!(
            "$ZCONVERT: modo '{otro}' no soportado (solo \"U\" y \"L\"; el \"I\" de titulos no esta)"
        )),
    }
}

/// `$ZTR(s, desde, hasta)` — translate que **expande** (a diferencia de `$TR`).
///
/// En MUMPS `$TRANSLATE` es caracter-a-caracter. En MSM/otro `$ZTR` permite
/// que cada caracter de `desde` se cambie por una CADENA de `hasta`. Convenio:
/// los reemplazos de `hasta` van separados por `.` (1-a-1 -> si no hay punto,
/// se usa el caracter en la misma posicion, como $TR).
/// Con 2 argumentos (sin `hasta`) BORRA los caracteres de `desde`.
pub fn ztr(s: &str, desde: &str, hasta: Option<&str>) -> String {
    let from: Vec<char> = desde.chars().collect();
    let (reps, borrar): (Vec<String>, bool) = match hasta {
        None => (Vec::new(), true),
        Some(h) => {
            if h.contains('.') {
                (h.split('.').map(|x| x.to_string()).collect(), false)
            } else {
                // modo 1-a-1 como $TR
                (h.chars().map(|c| c.to_string()).collect(), false)
            }
        }
    };
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        match from.iter().position(|&f| f == ch) {
            None => out.push(ch),
            Some(i) => {
                if borrar {
                    continue;
                }
                if let Some(r) = reps.get(i) {
                    out.push_str(r);
                } else if let Some(last) = reps.last() {
                    // si hay menos reemplazos que caracteres: se usa el primero
                    out.push_str(if reps.is_empty() { "" } else { last });
                }
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn zdate_sin_formato() {
        // 67930,4655 -> 2026-12-26 01:17:35 (comprobado con python)
        let r = zdate("67930,4655", "").unwrap();
        assert_eq!(r, "2026-12-26 01:17:35", "salio: {r}");
    }

    #[test]
    fn zdate_formato_iso() {
        assert_eq!(zdate("67930,4655", "YYYY-MM-DD").unwrap(), "2026-12-26");
    }

    #[test]
    fn zdate_formato_con_hora() {
        assert_eq!(zdate("67930,0", "YYYY-MM-DD HH:MM:SS").unwrap(), "2026-12-26 00:00:00");
    }

    #[test]
    fn zdate_horolog_invalido_es_error() {
        assert!(zdate("noes", "").is_err());
    }

    #[test]
    fn zconvert_mayus_y_minus() {
        assert_eq!(zconvert("Hola Mundo", "U").unwrap(), "HOLA MUNDO");
        assert_eq!(zconvert("Hola Mundo", "L").unwrap(), "hola mundo");
        assert!(zconvert("x", "I").is_err());
    }

    #[test]
    fn ztr_expande_y_borra() {
        // Convenio: los reemplazos de `hasta` van separados por "." para expandir
        // (1 -> UNO, 2 -> DOS). Sin punto, es 1-a-1 como $TR.
        assert_eq!(ztr("a1b2", "12", Some("UNO.DOS")), "aUNObDOS");
        // sin punto: 1-a-1 (como $TR)
        assert_eq!(ztr("abc", "b", Some("-")), "a-c");
        assert_eq!(ztr("a1b", "1", Some("UNO")), "aUb");
        // sin `hasta`: borra
        assert_eq!(ztr("a1b", "1", None), "ab");
    }
}
