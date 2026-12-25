//! Device `pdb:json` — leer globals de la PDB y devolver JSON **escapado por Rust**.
//!
//! # Por qué existe (medido 2026-12-25)
//!
//! Al portar rutas de lumen-inmo al `--serve` (rutas dinámicas `^RUTA`, ADR-008)
//! apareció un muro: hay que devolver JSON con los valores de `^INMOAPP(...)`, que
//! son trozos de JSON (182 trozos de 100 chars para «chat») y **contienen comillas y
//! backslashes**.
//!
//! En M no se puede:
//!   - `$TR` es carácter-a-carácter (spec MUMPS): `$TR(x,"\"","\\\"")` convierte `"`
//!     en `\`, **no** en `\"`. No expande.
//!   - Un bucle char a char con `$E` **agotó la memoria**: `memory allocation of
//!     65953136 bytes failed` (construir cadenas en M es cuadrático: `R=R_C` copia
//!     la cadena cada vez).
//!   - No hay `$ZCONVERT` ni device de escape.
//!
//! Rust ya lo hace bien en todas partes (`serde_json`). Este device expone eso a M:
//! lee el global y devuelve **el valor ya escapado**, sin que M toque un solo byte.
//!
//! # Contrato
//!
//! ```text
//! $DEVICE("pdb:json", <ns>, <sub1> [, <sub2> …])  -> {"ok":true,"valor":"…"}
//! $DEVICE("pdb:json", <ns>, <sub1>, …, "crudo")   -> el valor tal cual (JSON ya válido)
//! ```
//!
//! - `valor`: **cadena JSON escapada** (`\"`, `\\`), lista para meter entre comillas.
//! - Si el nodo tiene **hijos** y no valor (es el caso de `^INMOAPP("chat")`), se
//!   **concatenan los subnodos** (`^INMOAPP("chat",1)`, `(…,2)`, …, en orden `$O`)
//!   — igual que hace `leer_sync()` de `inmo_api.py`.
//! - `crudo`: devuelve el valor concatenado **sin escapar**, para cuando el propio
//!   valor ya es un JSON válido (p.ej. `^INMOAPP("altas")` es `[...]`).
//! - No hay `Err` por falta de dato: se devuelve `{"ok":true,"valor":""}`.
//! - `Err` sólo por uso incorrecto (ns vacío).

use serde_json::{json, Value as Json};

use crate::host::{Host, MemoryHost};
use crate::value::{Subscript, Value};

/// Llamada: `$DEVICE("pdb:json", ns, subs…)`.
///
/// `args` ya viene sin la acción: args[0] = ns, args[1..] = subs (strings).
pub fn call(host: &MemoryHost, args: &[Value]) -> Result<Value, String> {
    let ns = args
        .first()
        .map(|v| v.as_string())
        .unwrap_or_default()
        .trim()
        .to_string();
    if ns.is_empty() {
        return Err("uso: $DEVICE(\"pdb:json\",\"<ns>\",\"<sub>\"[,…])".to_string());
    }

    // ¿último argumento = "crudo" (devolver tal cual, sin escapar)?
    let mut subs: Vec<Subscript> = Vec::new();
    let mut crudo = false;
    let n = args.len();
    for (i, a) in args[1..].iter().enumerate() {
        let s = a.as_string();
        if i + 2 == n && s.trim() == "crudo" {
            crudo = true;
            continue;
        }
        subs.push(Subscript::String(s));
    }

    let valor = lee_valor_o_hijos(host, &ns, &subs)?;

    let out: Json = if crudo {
        json!({"ok": true, "ns": ns, "valor": valor, "crudo": true})
    } else {
        json!({"ok": true, "ns": ns, "valor": valor})
    };
    Ok(Value::String(out.to_string()))
}

/// Acción `pdb:jsonv` — como `pdb:json` pero devuelve **sólo el valor escapado
/// y entre comillas** (`"…"`), listo para concatenar en un JSON mayor desde M.
///
///   $DEVICE("pdb:jsonv","INMOAPP","notas")  ->  "{\"a\":1}"
///
/// Es lo que necesitan las rutas dinámicas (`^RUTA`) para armar
/// `{"scopes":{"notas":"…","chat":"…"}}` sin tocar un byte de escape en M.
pub fn call_valor(host: &MemoryHost, args: &[Value]) -> Result<Value, String> {
    let ns = args
        .first()
        .map(|v| v.as_string())
        .unwrap_or_default()
        .trim()
        .to_string();
    if ns.is_empty() {
        return Err("uso: $DEVICE(\"pdb:jsonv\",\"<ns>\",\"<sub>\"[,…])".to_string());
    }
    let subs: Vec<Subscript> = args[1..]
        .iter()
        .map(|a| Subscript::String(a.as_string()))
        .collect();
    let valor = lee_valor_o_hijos(host, &ns, &subs)?;
    // serde_json::to_string escapa y pone las comillas: es exactamente lo que se
    // quiere concatenar en un JSON construido a mano en M.
    Ok(Value::String(
        serde_json::to_string(&valor).map_err(|e| format!("pdb:jsonv: {e}"))?,
    ))
}

/// **El corazón**: `$G(nodo)` y, si está vacío, concatena sus hijos en orden `$O`.
///
/// Es lo que hace `leer_sync()` en `inmo_api.py`:
/// ```text
/// S V=$G(^INMOAPP(k))
/// I V="" D
/// . F  S N=$O(^INMOAPP(k,N)) Q:N=""  D  S V=V_$G(^INMOAPP(k,N))
/// ```
fn lee_valor_o_hijos(
    host: &MemoryHost,
    ns: &str,
    subs: &[Subscript],
) -> Result<String, String> {
    let mut v = match host.get(ns, subs)? {
        Some(Value::String(s)) => s,
        Some(otro) => otro.as_string(),
        None => String::new(),
    };
    if v.is_empty() {
        let mut cur: Option<Subscript> = None;
        loop {
            let next = host.order(ns, subs, cur.as_ref(), 1)?;
            match next {
                None => break,
                Some(s) => {
                    let mut ruta = subs.to_vec();
                    ruta.push(s.clone());
                    if let Some(Value::String(t)) = host.get(ns, &ruta)? {
                        v.push_str(&t);
                    }
                    cur = Some(s);
                }
            }
        }
    }
    Ok(v)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn host_con(entradas: Vec<(&str, Vec<&str>, &str)>) -> MemoryHost {
        let mut h = MemoryHost::default();
        for (ns, subs, val) in entradas {
            let ss: Vec<Subscript> = subs
                .into_iter()
                .map(|s| Subscript::String(s.to_string()))
                .collect();
            h.set(ns, &ss, Value::String(val.to_string())).unwrap();
        }
        h
    }

    #[test]
    fn valor_simple_escapa_comillas() {
        let h = host_con(vec![("INMOAPP", vec!["notas"], "{\"a\":1}")]);
        let r = call(&h, &[Value::String("INMOAPP".into()), Value::String("notas".into())]).unwrap();
        let s = r.as_string();
        let j: Json = serde_json::from_str(&s).unwrap();
        assert_eq!(j["valor"], "{\"a\":1}");           // al parsear vuelve el original
        assert!(s.contains("\\\""), "debe ir escapado: {s}");
    }

    #[test]
    fn concatena_subnodos_en_orden() {
        let h = host_con(vec![
            ("INMOAPP", vec!["chat", "1"], "aaa"),
            ("INMOAPP", vec!["chat", "2"], "bbb"),
            ("INMOAPP", vec!["chat", "3"], "ccc"),
        ]);
        let r = call(&h, &[Value::String("INMOAPP".into()), Value::String("chat".into())]).unwrap();
        let j: Json = serde_json::from_str(&r.as_string()).unwrap();
        assert_eq!(j["valor"], "aaabbbccc");
    }

    #[test]
    fn crudo_no_escapa() {
        let h = host_con(vec![("INMOAPP", vec!["altas"], "[{\"x\":1}]")]);
        let r = call(&h, &[
            Value::String("INMOAPP".into()),
            Value::String("altas".into()),
            Value::String("crudo".into()),
        ]).unwrap();
        let s = r.as_string();
        let j: Json = serde_json::from_str(&s).unwrap();
        assert_eq!(j["valor"], "[{\"x\":1}]");
        assert_eq!(j["crudo"], true);
    }

    #[test]
    fn sin_dato_devuelve_vacio_no_err() {
        let h = host_con(vec![]);
        let r = call(&h, &[Value::String("INMOAPP".into()), Value::String("voz".into())]).unwrap();
        let j: Json = serde_json::from_str(&r.as_string()).unwrap();
        assert_eq!(j["valor"], "");
    }

    #[test]
    fn ns_vacio_es_error() {
        let h = host_con(vec![]);
        assert!(call(&h, &[]).is_err());
    }

    #[test]
    fn jsonv_devuelve_valor_entre_comillas_y_escapado() {
        let h = host_con(vec![("INMOAPP", vec!["altas"], "[{\"x\":1}]")]);
        let r = call_valor(&h, &[Value::String("INMOAPP".into()), Value::String("altas".into())]).unwrap();
        let s = r.as_string();
        // debe ser una cadena JSON: parseable y con el original dentro
        let j: Json = serde_json::from_str(&s).unwrap();
        assert_eq!(j.as_str().unwrap(), "[{\"x\":1}]");
    }

    #[test]
    fn jsonv_concatena_subnodos() {
        let h = host_con(vec![
            ("INMOAPP", vec!["chat", "1"], "aa"),
            ("INMOAPP", vec!["chat", "2"], "bb"),
        ]);
        let r = call_valor(&h, &[Value::String("INMOAPP".into()), Value::String("chat".into())]).unwrap();
        let j: Json = serde_json::from_str(&r.as_string()).unwrap();
        assert_eq!(j.as_str().unwrap(), "aabb");
    }
}
