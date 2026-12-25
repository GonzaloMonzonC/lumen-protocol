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

/// Acción `pdb:jsonarr` — **el array JSON de un namespace entero**, montado en Rust.
///
///   $DEVICE("pdb:jsonarr","INMJSON")  ->  [<json1>,<json2>,…]
///
/// Recorre los hijos de primer nivel (`^NS(k)`), concatena los subnodos de cada uno
/// (como hace `leer_ns()` de `inmo_api.py` con INMOUT/DEMOUT/CONOUT) y los une en
/// un array JSON.
///
/// **Por qué en Rust**: la alternativa era que la rutina M concatenara 3,5 MB
/// (INMOUT son 3,55 MB en 3276 registros). Construir cadenas en M es cuadrático y
/// 61 KB ya agotaban la memoria (medido 25-dic-2026). Aquí el coste es lineal.
///
/// Si un hijo no es JSON válido se devuelve tal cual como cadena (no se revienta).
pub fn call_array(host: &MemoryHost, args: &[Value]) -> Result<Value, String> {
    let ns = args
        .first()
        .map(|v| v.as_string())
        .unwrap_or_default()
        .trim()
        .to_string();
    if ns.is_empty() {
        return Err("uso: $DEVICE(\"pdb:jsonarr\",\"<ns>\")".to_string());
    }

    // 3er argumento opcional `"noext"`: saltar los registros de portales.
    // El nodo (inmo_api.py /api/inmo/inmuebles) hace:
    //   lst = [x for x in lst if not str(x.get("ref") or "").startswith("ext:")]
    // INMJSON tiene 3276 registros y 3097 son externos (ext:<fuente>:<id>): sin
    // este filtro la ruta pesaba 3,46 MB y el nodo devuelve 179 (1,15 MB).
    let saltar_ext = args
        .get(2)
        .map(|v| v.as_string().trim() == "noext")
        .unwrap_or(false);

    let mut trozos: Vec<String> = Vec::new();
    let mut cur: Option<Subscript> = None;
    loop {
        let Some(k) = host.order(&ns, &[], cur.as_ref(), 1)? else {
            break;
        };
        let ruta = [k.clone()];
        let v = lee_valor_o_hijos(host, &ns, &ruta)?;
        if !v.is_empty() && !(saltar_ext && es_externo(&v)) {
            trozos.push(v);
        }
        cur = Some(k);
    }

    // Montar el array: cada trozo entra como JSON si parsea (para no doble-escapar);
    // si no parsea, entra como cadena escapada (honesto: no se pierde el dato).
    let mut out = String::from("[");
    for (i, t) in trozos.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        match serde_json::from_str::<Json>(t) {
            Ok(_) => out.push_str(t),
            Err(_) => {
                out.push_str(&serde_json::to_string(t).map_err(|e| format!("pdb:jsonarr: {e}"))?)
            }
        }
    }
    out.push(']');

    // 2º argumento = NOMBRE DEL CAMPO: devuelve `{"n":N,"<campo>":[…]}` ya montado.
    // Es lo que necesitan las rutas de inmo: `{"ok":true,"n":N,"inmuebles":[…]}`.
    // Hacerlo aquí evita que M tenga que trocear 3,5 MB con $P (sería cuadrático).
    if let Some(campo) = args.get(1).map(|v| v.as_string().trim().to_string()) {
        if !campo.is_empty() {
            let n = trozos.len();
            let out2 = format!("{{\"n\":{n},\"{campo}\":{out}}}");
            return Ok(Value::String(out2));
        }
    }
    Ok(Value::String(out))
}

/// ¿Este JSON es de un portal (`ref` que empieza por `ext:`)?
///
/// Mismo criterio que `inmo_api.py`: `str(x.get('ref')).startswith('ext:')`.
/// Se mira el texto del JSON (no se parsea entero: son 3,5 MB y aquí se ahorra
/// un parseo por registro) buscando `"ref"` seguido de `: ` y `ext:`.
fn es_externo(valor_json: &str) -> bool {
    // Normalizar espacios: el JSON de INMJSON viene con `"ref": "ext:..."`.
    let v = valor_json;
    let mut desde = 0usize;
    while let Some(p) = v[desde..].find("\"ref\"") {
        let i = desde + p + 5;
        // saltar espacios, dos puntos y espacios
        let mut j = i;
        let b = v.as_bytes();
        while j < b.len() && (b[j] == b' ' || b[j] == b'\t') {
            j += 1;
        }
        if j < b.len() && b[j] == b':' {
            j += 1;
            while j < b.len() && (b[j] == b' ' || b[j] == b'\t') {
                j += 1;
            }
            // el valor es una cadena JSON: empieza con comilla (`"ext:...`)
            if j < b.len() && b[j] == b'"' {
                j += 1;
            }
            if v[j..].starts_with("ext:") {
                return true;
            }
        }
        desde = i;
    }
    false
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
    fn jsonarr_monta_un_array_de_los_hijos() {
        let h = host_con(vec![
            ("INMJSON", vec!["a1"], "{\"ref\":\"a1\",\"p\":1}"),
            ("INMJSON", vec!["a2"], "{\"ref\":\"a2\",\"p\":2}"),
        ]);
        let r = call_array(&h, &[Value::String("INMJSON".into())]).unwrap();
        let j: Json = serde_json::from_str(&r.as_string()).unwrap();
        assert_eq!(j.as_array().unwrap().len(), 2);
        assert_eq!(j[0]["ref"], "a1");
        assert_eq!(j[1]["p"], 2);
    }

    #[test]
    fn jsonarr_concatena_subnodos_de_cada_hijo() {
        let h = host_con(vec![
            ("X", vec!["k1", "1"], "{\"a\":"),
            ("X", vec!["k1", "2"], "1}"),
        ]);
        let r = call_array(&h, &[Value::String("X".into())]).unwrap();
        let j: Json = serde_json::from_str(&r.as_string()).unwrap();
        assert_eq!(j[0]["a"], 1);
    }

    #[test]
    fn jsonarr_noext_salta_los_de_portal() {
        let h = host_con(vec![
            ("X", vec!["1"], "{\"ref\": \"25.017169\", \"p\":1}"),
            ("X", vec!["2"], "{\"ref\": \"ext:fotocasa:99\", \"p\":2}"),
            ("X", vec!["3"], "{\"ref\":\"ext:idealista:7\"}"),
            ("X", vec!["4"], "{\"ref\": \"25.019708\"}"),
        ]);
        let r = call_array(&h, &[
            Value::String("X".into()),
            Value::String("inmuebles".into()),
            Value::String("noext".into()),
        ]).unwrap();
        let j: Json = serde_json::from_str(&r.as_string()).unwrap();
        assert_eq!(j["n"], 2, "quedan solo los 2 internos");
        assert_eq!(j["inmuebles"].as_array().unwrap().len(), 2);
    }

    #[test]
    fn jsonarr_con_campo_devuelve_n_y_el_array() {
        let h = host_con(vec![
            ("INMJSON", vec!["a1"], "{\"ref\":\"a1\"}"),
            ("INMJSON", vec!["a2"], "{\"ref\":\"a2\"}"),
            ("INMJSON", vec!["a3"], "{\"ref\":\"a3\"}"),
        ]);
        let r = call_array(&h, &[
            Value::String("INMJSON".into()),
            Value::String("inmuebles".into()),
        ]).unwrap();
        let j: Json = serde_json::from_str(&r.as_string()).unwrap();
        assert_eq!(j["n"], 3);
        assert_eq!(j["inmuebles"].as_array().unwrap().len(), 3);
    }

    #[test]
    fn jsonarr_NS_vacio_es_error() {
        let h = host_con(vec![]);
        assert!(call_array(&h, &[]).is_err());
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

#[cfg(test)]
mod test_es_externo {
    use super::es_externo;

    #[test]
    fn detecta_ext_en_ref() {
        assert!(es_externo("{\"ref\": \"ext:fotocasa:99\", \"p\":2}"));
        assert!(!es_externo("{\"ref\": \"25.017169\", \"p\":1}"));
    }
}
