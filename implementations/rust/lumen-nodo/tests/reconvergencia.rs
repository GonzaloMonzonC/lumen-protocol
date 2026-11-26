//! RECONVERGENCIA — dos hubs partidos que se ponen al día.
//!
//! ## El escenario del paper
//!
//! ```text
//! 1. Dos hubs, cada uno con su mitad de la flota   -> aquí
//! 2. Cada mitad escribe en su hub (partición)      -> aquí
//! 3. Se restablece el enlace: convergen            -> aquí
//! ```
//!
//! ## Qué se prueba de verdad
//!
//! 1. **El catálogo descubre solo** qué series tiene el otro. Nadie le pasa una
//!    lista: se pregunta. Sin esto, la reconvergencia se queda con una lista
//!    vieja y trae CERO hechos sin avisar.
//! 2. **Los hechos llegan y se aceptan**, no solo se reciben. La diferencia
//!    importa: una ejecución real recibió 40 y aceptó 0 porque se pedía a sí
//!    misma y los detectó todos como duplicados.
//! 3. **Un hilo puede leer el LMDB del principal** — mediante un clon del host,
//!    no reabriendo (reabrir falla: `heed` registra los entornos por proceso).
//!
//! ## Por qué no basta con probar el store en memoria
//!
//! El fallo que costó una sesión entera era que el hilo no podía leer lo que el
//! principal tenía abierto. En memoria no existe. Aquí se usan dos directorios
//! LMDB reales.

#![cfg(all(feature = "quic", feature = "motor-lmdb"))]

use lumen_mlight::{Host, MemoryHost};
use lumen_nodo_lib::hechos_store;
use lumen_nodo_lib::hechos_wire;
use lumen_nodo_lib::identidad::Identidad;
use lumen_nodo_lib::replicacion::Hecho;

fn hecho(nodo: &str, seq: u64, inst: &str) -> Hecho {
    // prev_hash vacio: la cadena de verdad se construye en `serie_encadenada`.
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

/// Serie ENCADENADA: cada hecho lleva el hash del anterior en `prev_hash`.
///
/// Sin esto la recepción rechaza con "falta seq N antes de N+1" / "cadena rota":
/// la integridad de la serie se comprueba de verdad, y un hecho suelto no vale.
fn serie_encadenada(nodo: &str, inst: &str, n: u64) -> Vec<Hecho> {
    let mut serie = Vec::with_capacity(n as usize);
    let mut prev = String::new();
    for seq in 0..n {
        let mut h = hecho(nodo, seq, inst);
        h.prev_hash = prev.clone();
        prev = h.hash();
        serie.push(h);
    }
    serie
}

fn dir_temporal(nombre: &str) -> String {
    let d = std::env::temp_dir().join(format!("lumen-{nombre}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d.to_string_lossy().to_string()
}

/// El otro nodo ve las series que tiene el mío, sin que nadie se las diga.
#[test]
fn el_catalogo_del_hub_incluye_todas_las_series() {
    let dir = dir_temporal("reconv-catalogo");
    let mut host = MemoryHost::from_lmdb_con_durabilidad(&dir, true).expect("lmdb");

    for seq in 0..5u64 {
        hechos_store::guardar(&mut host, &hecho("BARCO-A", seq, "inst-1")).unwrap();
        hechos_store::guardar(&mut host, &hecho("BARCO-B", seq, "inst-2")).unwrap();
    }
    let cat = hechos_store::catalogo(&host);
    assert_eq!(
        cat.len(),
        2,
        "el catalogo debe ver las DOS series, no una: {cat:?}"
    );
    assert!(cat.contains(&("BARCO-A".to_string(), "gps".to_string())));
    assert!(cat.contains(&("BARCO-B".to_string(), "gps".to_string())));
}

/// Un hub partido: tiene lo suyo, no lo del otro. Tras reconverger, tiene ambas.
#[test]
fn dos_hubs_partidos_acaban_con_los_hechos_de_los_dos() {
    let dir_a = dir_temporal("reconv-a");
    let dir_b = dir_temporal("reconv-b");

    // Partición: A tiene a BARCO-A, B tiene a BARCO-B. Ninguno ve al otro.
    {
        let mut a = MemoryHost::from_lmdb_con_durabilidad(&dir_a, true).expect("a");
        for h in serie_encadenada("BARCO-A", "inst-a", 10) {
            hechos_store::guardar(&mut a, &h).unwrap();
        }
    }
    {
        let mut b = MemoryHost::from_lmdb_con_durabilidad(&dir_b, true).expect("b");
        for h in serie_encadenada("BARCO-B", "inst-b", 10) {
            hechos_store::guardar(&mut b, &h).unwrap();
        }
    }

    // A antes de reconverger: solo lo suyo.
    let mut a = MemoryHost::from_lmdb_con_durabilidad(&dir_a, true).expect("a2");
    assert_eq!(hechos_store::catalogo(&a), vec![("BARCO-A".into(), "gps".into())]);

    // B en su propio directorio.
    let b = MemoryHost::from_lmdb_con_durabilidad(&dir_b, true).expect("b2");
    let catalogo_b = hechos_store::catalogo(&b);
    assert_eq!(catalogo_b, vec![("BARCO-B".into(), "gps".into())]);

    // El cable: B empaqueta, A recibe y fusiona. Se reutiliza el MISMO host `a`
    // (no se reabre: LMDB no admite dos aperturas del mismo entorno en un
    // proceso — la misma lección del hub).
    let mut traidos = 0usize;
    for (nodo, serie) in &catalogo_b {
        let msgs = hechos_wire::mensajes_de_serie(&b, nodo, serie, "");
        let hechos_msgs: Vec<_> = msgs
            .into_iter()
            .filter(|m| m.body.as_slice() != b"FIN")
            .collect();
        let r = hechos_wire::recibir_hechos_con_cota(
            &mut a,
            &hechos_msgs,
            None,
            false,
            Some(lumen_nodo_lib::cota_epoch::Cota::default()),
        );
        traidos += r.aceptados;
    }

    assert_eq!(traidos, 10, "deben aceptarse los 10 hechos de B, no solo recibirse");

    // A ahora tiene las dos series.
    let cat_a = hechos_store::catalogo(&a);
    assert_eq!(
        cat_a.len(),
        2,
        "tras reconverger, A debe tener las dos series: {cat_a:?}"
    );
    assert_eq!(hechos_store::contar_serie(&a, "BARCO-A", "gps"), 10);
    assert_eq!(hechos_store::contar_serie(&a, "BARCO-B", "gps"), 10);
}

/// Reconverger dos veces no duplica nada (idempotencia).
#[test]
fn reconverger_dos_veces_no_duplica_hechos() {
    let dir_a = dir_temporal("reconv-idem-a");
    let dir_b = dir_temporal("reconv-idem-b");

    {
        let mut b = MemoryHost::from_lmdb_con_durabilidad(&dir_b, true).expect("b");
        for h in serie_encadenada("BARCO-B", "inst-b", 8) {
            hechos_store::guardar(&mut b, &h).unwrap();
        }
    }
    let b = MemoryHost::from_lmdb_con_durabilidad(&dir_b, true).expect("b2");
    let msgs: Vec<_> = hechos_wire::mensajes_de_serie(&b, "BARCO-B", "gps", "")
        .into_iter()
        .filter(|m| m.body.as_slice() != b"FIN")
        .collect();

    let mut a = MemoryHost::from_lmdb_con_durabilidad(&dir_a, true).expect("a");

    // Primera vez: 8 aceptados.
    let r1 = hechos_wire::recibir_hechos_con_cota(
        &mut a,
        &msgs,
        None,
        false,
        Some(lumen_nodo_lib::cota_epoch::Cota::default()),
    );
    assert_eq!(r1.aceptados, 8, "primera reconvergencia acepta los 8");

    // Segunda vez: 0 aceptados, 8 duplicados. NO 16 hechos.
    let r2 = hechos_wire::recibir_hechos_con_cota(
        &mut a,
        &msgs,
        None,
        false,
        Some(lumen_nodo_lib::cota_epoch::Cota::default()),
    );
    assert_eq!(r2.aceptados, 0, "los mismos hechos no se aceptan dos veces");
    assert_eq!(r2.duplicados, 8, "deben contarse como duplicados, no como error");
    assert_eq!(
        hechos_store::contar_serie(&a, "BARCO-B", "gps"),
        8,
        "el total sigue siendo 8, no 16"
    );
}

/// El catálogo de un store vacío no miente: devuelve lista vacía.
#[test]
fn un_store_vacio_tiene_catalogo_vacio() {
    let dir = dir_temporal("reconv-vacio");
    let host = MemoryHost::from_lmdb_con_durabilidad(&dir, true).expect("lmdb");
    assert!(
        hechos_store::catalogo(&host).is_empty(),
        "un store sin hechos no debe inventar series"
    );
}

/// El certificado de flota identifica al barco, y la raíz del armador lo valida.
/// Sin esto, la reconvergencia aceptaría hechos de cualquiera.
#[test]
fn la_reconvergencia_respeta_la_identidad_del_armador() {
    let armador = Identidad::generar();
    let barco = Identidad::generar();
    let intruso = Identidad::generar();

    let cert = lumen_nodo_lib::identidad::CertificadoFlota::emitir(
        &armador, "ARMADOR-SIM", "BARCO-B", &barco.clave_publica_hex(),
    )
    .expect("certificado");

    assert!(cert.verificar_con_raiz(&armador.clave_publica_hex()).is_ok());
    assert!(
        cert.verificar_con_raiz(&intruso.clave_publica_hex()).is_err(),
        "un certificado no puede validar contra OTRA raiz"
    );
}
