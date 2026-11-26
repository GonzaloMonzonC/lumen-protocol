//! ¿Cómo puede un hilo leer el LMDB que el hilo principal tiene abierto?
//!
//! Tres hipótesis, en orden de preferencia:
//!
//! 1. **Reabrir** con las mismas opciones → FALLA. `heed` registra los entornos
//!    abiertos por proceso y `EnvOpenOptions::open()` no reutiliza el existente:
//!    "environment already open in this program".
//! 2. **Clonar el store** (`LmdbStore` es `Clone` y comparte el `Env`) → esta es
//!    la vía que este test verifica.
//! 3. Canales mpsc (lo que proponía el diagnóstico) → funciona, pero es más
//!    código y añade riesgo de bloqueo.
//!
//! Si (2) funciona, el hub puede servir series desde el hilo sin canales.

#![cfg(feature = "motor-lmdb")]

use lumen_mlight::{Host, MemoryHost};
use lumen_nodo_lib::hechos_store;
use lumen_nodo_lib::replicacion::Hecho;

fn hecho(nodo: &str, seq: u64, inst: &str) -> Hecho {
    Hecho {
        version: 3,
        nodo: nodo.into(),
        serie: "gps".into(),
        seq,
        instance_id: inst.into(),
        clave: "gps".into(),
        valor: format!("lat={seq}"),
        epoch: 1,
        ts: seq,
        ..Default::default()
    }
}

fn dir_de_prueba(nombre: &str) -> String {
    let dir = std::env::temp_dir().join(format!("lumen-{nombre}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("crear dir");
    dir.to_string_lossy().to_string()
}

#[test]
fn clonar_el_host_permite_leer_desde_otro_hilo() {
    let dir = dir_de_prueba("lmdb-clon");

    // El principal abre y escribe 10 hechos de barco (instancia no vacia), que es
    // justo el caso que rompia contar_serie.
    let mut host = MemoryHost::from_lmdb_con_durabilidad(&dir, true).expect("abrir principal");
    for seq in 0..10u64 {
        hechos_store::guardar(&mut host, &hecho("B-A", seq, "inst-1")).expect("guardar");
    }

    // El hilo recibe un CLON del host: mismo Env, sin reabrir.
    let host_hilo = host.clone();
    let hilo = std::thread::spawn(move || -> u64 {
        hechos_store::contar_serie(&host_hilo, "B-A", "gps")
    });

    let n = hilo.join().expect("sin panico");
    println!("LECTURA POR CLON OK: {n} hechos");
    assert_eq!(n, 10, "el clon debe ver los 10 hechos del principal");
}

#[test]
fn el_clon_ve_lo_que_el_principal_escribe_despues_de_clonar() {
    let dir = dir_de_prueba("lmdb-clon-concurrente");

    let mut host = MemoryHost::from_lmdb_con_durabilidad(&dir, true).expect("abrir principal");
    for seq in 0..5u64 {
        hechos_store::guardar(&mut host, &hecho("B-A", seq, "inst-1")).expect("guardar");
    }

    // Clonamos AHORA (5 hechos)...
    let host_hilo = host.clone();

    // ...y el principal sigue escribiendo DESPUES del clon.
    for seq in 5..12u64 {
        hechos_store::guardar(&mut host, &hecho("B-A", seq, "inst-1")).expect("guardar");
    }

    // El hilo debe ver los 12: el Env es compartido, no una foto.
    let hilo = std::thread::spawn(move || -> u64 {
        hechos_store::contar_serie(&host_hilo, "B-A", "gps")
    });
    let n = hilo.join().expect("sin panico");
    println!("LECTURA POR CLON (tras escrituras) OK: {n} hechos");
    assert_eq!(n, 12, "el clon comparte el Env: debe ver tambien lo escrito despues");
}

#[test]
fn el_catalogo_se_lee_desde_el_hilo() {
    let dir = dir_de_prueba("lmdb-catalogo");

    let mut host = MemoryHost::from_lmdb_con_durabilidad(&dir, true).expect("abrir principal");
    for seq in 0..3u64 {
        hechos_store::guardar(&mut host, &hecho("B-A", seq, "inst-1")).expect("guardar");
        hechos_store::guardar(&mut host, &hecho("B-B", seq, "inst-2")).expect("guardar");
    }

    let host_hilo = host.clone();
    let hilo = std::thread::spawn(move || -> Vec<(String, String)> {
        hechos_store::catalogo(&host_hilo)
    });

    let cat = hilo.join().expect("sin panico");
    println!("CATALOGO DESDE EL HILO: {cat:?}");
    assert_eq!(
        cat,
        vec![
            ("B-A".to_string(), "gps".to_string()),
            ("B-B".to_string(), "gps".to_string()),
        ],
        "el catalogo debe listar las dos series de barco"
    );
}
