//! Integración del device `gpu:*` a través del camino real de M
//! (`execute_json` → compilador → VM → `device_call`), no llamando a `gpu.rs`
//! por dentro: lo que se prueba es que una rutina pueda usarlo.
//!
//! Sin adapter de GPU el test NO falla: imprime el motivo y sale. El caso
//! degradado (`$DEVICE` devuelve "0;…" y la rutina cae a su camino en M) es
//! parte del contrato, y un nodo sin GPU tiene que seguir pasando la suite.

#![cfg(all(feature = "gpu", not(target_arch = "wasm32")))]

use lumen_mlight::ffi::execute_json;
use serde_json::Value as Json;

/// Ejecuta un script M y devuelve los globals como mapa "ns:subs" -> string.
fn corre(script: &str) -> (bool, std::collections::BTreeMap<String, String>, String) {
    let req = serde_json::json!({
        "source": script,
        "gas_limit": 5_000_000u64,
    });
    let raw = execute_json(&req.to_string());
    let resp: Json = serde_json::from_str(&raw).expect("respuesta JSON");
    let ok = resp["ok"].as_bool().unwrap_or(false);
    let mut map = std::collections::BTreeMap::new();
    if let Some(gs) = resp["globals"].as_array() {
        for g in gs {
            let ns = g["ns"].as_str().unwrap_or("").to_string();
            let subs: Vec<String> = g["subs"]
                .as_array()
                .map(|a| {
                    a.iter()
                        .map(|s| match s {
                            Json::String(t) => t.clone(),
                            other => other.to_string(),
                        })
                        .collect()
                })
                .unwrap_or_default();
            let val = match &g["value"] {
                Json::String(t) => t.clone(),
                other => other.to_string(),
            };
            map.insert(format!("{ns}:{}", subs.join(",")), val);
        }
    }
    (ok, map, raw)
}

#[test]
fn m_puede_consultar_la_gpu_sin_romper_si_no_hay() {
    let (ok, g, raw) = corre(
        r#"
S ^T("info")=$DEVICE("gpu:info")
Q
"#,
    );
    assert!(ok, "el script M fallo: {raw}");
    let info = g.get("T:info").cloned().unwrap_or_default();
    println!("gpu:info desde M -> {info}");
    assert!(
        info.starts_with("1;backend=") || info.starts_with("0;reason="),
        "contrato roto: {info}"
    );
    // `sys:has` tiene que coincidir con la realidad del build, no con un deseo.
    let (ok2, g2, raw2) = corre(
        r#"
S ^T("has")=$DEVICE("sys:has","gpu:info")
Q
"#,
    );
    assert!(ok2, "{raw2}");
    assert_eq!(g2.get("T:has").cloned().unwrap_or_default(), "1");
}

#[test]
fn m_usa_la_gpu_y_el_resultado_coincide_con_la_cuenta_en_m() {
    // Dos agentes idénticos: SoA de 8 floats cada uno.
    // energia, animo, hambre, social, comida, dinero, x, y
    let script = r#"
S J="[20,20,20,20,1,10,0,0,20,20,20,20,1,10,0,0]"
S ^T("up")=$DEVICE("gpu:upload",J)
S ^T("run")=$DEVICE("gpu:run","needs_step","3")
S ^T("down")=$DEVICE("gpu:download","16")
Q
"#;
    let (ok, g, raw) = corre(script);
    assert!(ok, "el script M fallo: {raw}");

    let up = g.get("T:up").cloned().unwrap_or_default();
    if up.starts_with("0;") {
        eprintln!("skip: sin GPU en este host ({up}) — el fallback es el camino valido");
        return;
    }
    assert_eq!(up, "1;floats=16", "upload: {up}");
    let run = g.get("T:run").cloned().unwrap_or_default();
    assert!(run.starts_with("1;op=needs_step"), "run: {run}");

    let down = g.get("T:down").cloned().unwrap_or_default();
    let vals: Vec<f64> = serde_json::from_str(&down).expect("download devolvio JSON");

    // Cuenta a mano, 3 horas con dt=1 sobre (20,20,20,20, comida=1, dinero=10):
    //   h1: hambre 23 · social 18 · energia 19,6 · animo 19,82
    //   h2: hambre 26 · social 16 · energia 19,2 · animo 19,56
    //   h3: hambre 29 · social 14 · energia 18,8 · animo 19,22
    let esperado = [18.8, 19.22, 29.0, 14.0];
    for (i, e) in esperado.iter().enumerate() {
        let got = vals[i];
        assert!(
            (got - e).abs() < 1e-2,
            "pos {i}: gpu={got} esperado={e} (todo: {vals:?})"
        );
    }
    // Los dos agentes tienen que evolucionar igual: el kernel no debe mezclar
    // el estado de vecinos de índice.
    for i in 0..8 {
        assert!(
            (vals[i] - vals[8 + i]).abs() < 1e-6,
            "agente 0 y 1 divergen en el campo {i}: {} vs {}",
            vals[i],
            vals[8 + i]
        );
    }
    println!("gpu desde M OK: {vals:?}");
}

#[test]
fn op_desconocida_es_error_de_uso() {
    let script = r#"
S J="[1,2,3,4,5,6,7,8]"
S ^T("up")=$DEVICE("gpu:upload",J)
S ^T("bad")=$DEVICE("gpu:run","no_existe","1")
Q
"#;
    let (ok, g, raw) = corre(script);
    // Puede fallar el script entero (MDEV) o devolver "0;reason=…": las dos
    // formas son honestas; lo que no vale es un "1".
    if ok {
        let up = g.get("T:up").cloned().unwrap_or_default();
        if up.starts_with("0;") {
            eprintln!("skip: sin GPU ({up})");
            return;
        }
        let bad = g.get("T:bad").cloned().unwrap_or_default();
        assert!(bad.starts_with("0;"), "op desconocida devolvio: {bad}");
    } else {
        assert!(raw.contains("no_existe") || raw.contains("MDEV"), "{raw}");
    }
}
