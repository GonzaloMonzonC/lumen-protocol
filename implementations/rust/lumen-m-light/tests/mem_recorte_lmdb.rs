//! Reproducción del fallo de recorte de `^SESSION("llm",<cliente>,<sesión>,"hist",n)`.
//!
//! El nodo escribe la historia con subscripts STRING que parecen números
//! (`Subscript::String("12")`, ver `mem_key` en lumen-mvm/serve.rs). El recorte
//! hace `KILL ^SESSION("llm",cliente,sesión,"hist",i)` con el mismo subscript
//! STRING. Sobre RAM funciona (compara los Subscript tal cual). Sobre LMDB no:
//! `kill_raw` filtra con `key_matches_subtree`, que DECODIFICA la clave de disco
//! y `decode_subkey` pasa cada subscript por `canonizado()` → `String("12")` se
//! convierte en `Number(12)` → el comparador exige el mismo tipo → `false` →
//! **cero claves borradas, sin error**.
//!
//! Ejecutar: cargo test --features lmdb --test mem_recorte_lmdb
#![cfg(feature = "lmdb")]

use lumen_mlight::{Host, MemoryHost, Subscript, Value};

/// Directorio temporal que se borra SIEMPRE, también si el test falla.
/// Cada env LMDB reserva su `data.mdb` entero (1 GB con el mapsize por
/// defecto): sin esto, una tanda de tests con fallos deja decenas de GB en
/// `%TEMP%` y la siguiente tanda muere con «os error 112» (disco lleno).
struct TmpLmdb(String);

impl TmpLmdb {
    fn nuevo(tag: &str) -> Self {
        let d = std::env::temp_dir().join(format!(
            "lumen_recorte_{}_{}_{}",
            tag,
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let _ = std::fs::remove_dir_all(&d);
        TmpLmdb(d.to_string_lossy().into_owned())
    }
    fn dir(&self) -> &str {
        &self.0
    }
}

impl Drop for TmpLmdb {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// La clave que usa lumen-mvm: TODO strings, incluido el índice.
fn mem_key(cliente: &str, sesion: &str, tail: &[&str]) -> Vec<Subscript> {
    let mut k = vec![
        Subscript::String("llm".into()),
        Subscript::String(cliente.into()),
        Subscript::String(sesion.into()),
    ];
    for s in tail {
        k.push(Subscript::String((*s).into()));
    }
    k
}

#[test]
fn kill_de_un_nodo_historico_borra_de_verdad_en_lmdb() {
    let dir = TmpLmdb::nuevo("basico");
    let mut h = MemoryHost::from_lmdb(dir.dir()).expect("abrir LMDB");

    for i in 1..=6 {
        let idx = i.to_string();
        h.set(
            "SESSION",
            &mem_key("hermes", "s1", &["hist", &idx]),
            Value::String(format!("U: m{i}")),
        )
        .expect("set");
    }

    // Antes: las 6 están.
    assert_eq!(
        h.get("SESSION", &mem_key("hermes", "s1", &["hist", "3"]))
            .unwrap()
            .map(|v| v.as_string()),
        Some("U: m3".to_string())
    );

    // KILL de un solo nodo del histórico.
    let n = h
        .kill("SESSION", &mem_key("hermes", "s1", &["hist", "3"]))
        .expect("kill");

    assert_eq!(n, 1, "el KILL debe borrar exactamente 1 clave, borró {n}");
    assert!(
        h.get("SESSION", &mem_key("hermes", "s1", &["hist", "3"]))
            .unwrap()
            .is_none(),
        "la clave 3 debe desaparecer del disco"
    );
    // Y no debe llevarse por delante las vecinas.
    assert!(h
        .get("SESSION", &mem_key("hermes", "s1", &["hist", "2"]))
        .unwrap()
        .is_some());
    assert!(h
        .get("SESSION", &mem_key("hermes", "s1", &["hist", "4"]))
        .unwrap()
        .is_some());

    drop(h);
}

/// El caso real: 14 turnos = 28 mensajes, el contrato es quedarse con 24.
/// Este test replica el bucle de `memory_store` de lumen-mvm sin depender de él.
#[test]
fn el_recorte_deja_24_mensajes_vivos_como_el_contrato() {
    let dir = TmpLmdb::nuevo("contrato");
    let mut h = MemoryHost::from_lmdb(dir.dir()).expect("abrir LMDB");

    let mut n: i64 = 0;
    let mut first: i64 = 0;
    let mut dijo = String::new();

    for turno in 0..14 {
        for (p, txt) in [("U", format!("pregunta {turno}")), ("A", format!("respuesta {turno}"))] {
            n += 1;
            let idx = n.to_string();
            h.set(
                "SESSION",
                &mem_key("hermes", "recorte", &["hist", &idx]),
                Value::String(format!("{p}: {txt}")),
            )
            .expect("set");
        }
        if first <= 0 {
            first = if n > 23 { n - 23 } else { 1 };
            h.set(
                "SESSION",
                &mem_key("hermes", "recorte", &["hist", "first"]),
                Value::String(first.to_string()),
            )
            .expect("set first");
        }
        if n > 24 {
            let keep = n - 23;
            if keep > first {
                for i in first..keep {
                    let idx = i.to_string();
                    let _ = h
                        .kill("SESSION", &mem_key("hermes", "recorte", &["hist", &idx]))
                        .expect("kill");
                }
                first = keep;
                h.set(
                    "SESSION",
                    &mem_key("hermes", "recorte", &["hist", "first"]),
                    Value::String(first.to_string()),
                )
                .expect("set first");
            }
        }
    }

    // Contar las claves vivas de la historia (sin n ni first).
    let mut vivas = 0;
    let mut i = 1i64;
    while i <= n {
        let idx = i.to_string();
        if h.get("SESSION", &mem_key("hermes", "recorte", &["hist", &idx]))
            .unwrap()
            .is_some()
        {
            vivas += 1;
            if dijo.len() < 200 {
                dijo.push_str(&format!("{i} "));
            }
        }
        i += 1;
    }

    println!("n = {n} · first = {first} · claves vivas = {vivas}");
    println!("vivas: {}", dijo.trim());

    assert_eq!(vivas, 24, "el contrato son 24 mensajes vivos, hay {vivas}");

    drop(h);
}
