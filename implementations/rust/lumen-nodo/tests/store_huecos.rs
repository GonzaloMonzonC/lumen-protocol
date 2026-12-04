//! Regresion: una serie que empieza en `seq > 0` NO puede ser invisible.
//!
//! ## El bug
//!
//! `leer_todas_las_ramas` recorria posiciones y hacia `break` en el primer
//! `seq` vacio. Si una serie empezaba en `seq=1` (hueco en 0), devolvia **0
//! hechos en silencio** — sin error, sin aviso. Exactamente el patron que costo
//! tres diagnosticos falsos antes: un fallo que devuelve un valor plausible es
//! peor que uno que lanza.
//!
//! Se destapo cableando la fusion de ramas: el hecho de resolucion se guardaba
//! y `leer_todas_las_ramas` no lo encontraba.
//!
//! ## La leccion
//!
//! `contar_serie` ya tuvo este mismo fallo con las instancias (miraba solo la
//! rama principal). Esta es la segunda vez que el mismo patron aparece en el
//! mismo fichero: **cualquier lectura de series tiene que tolerar huecos y
//! varias ramas, o miente.**

use lumen_mlight::MemoryHost;
use lumen_nodo_lib::hechos_store;
use lumen_nodo_lib::replicacion::{Hecho, TipoHecho};

fn host_temporal(nombre: &str) -> MemoryHost {
    let d = std::env::temp_dir().join(format!("lumen-store-{nombre}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).expect("dir");
    MemoryHost::from_lmdb_con_durabilidad(d.to_str().unwrap(), true).expect("lmdb")
}

fn hecho(serie: &str, seq: u64, inst: &str, valor: &str) -> Hecho {
    Hecho {
        version: 3,
        nodo: "BARCO-A".into(),
        serie: serie.into(),
        seq,
        instance_id: inst.into(),
        epoch: 1,
        clave: serie.into(),
        valor: valor.into(),
        prev_hash: String::new(),
        tipo: TipoHecho::Idempotente,
        ts: 0,
        firma: None,
        firma_ml_dsa: None,
    }
}

#[test]
fn una_serie_que_empieza_en_seq_1_no_es_invisible() {
    // El caso exacto que fallaba: hueco en 0, hechos en 1 y 2.
    let mut host = host_temporal("s1");
    for s in 1..=2u64 {
        hechos_store::guardar(&mut host, &hecho("resoluciones", s, "inst-A", &format!("v{s}")))
            .unwrap();
    }

    let leidos = hechos_store::leer_todas_las_ramas(&host, "BARCO-A", "resoluciones");
    assert_eq!(leidos.len(), 2, "los hechos de seq 1 y 2 tienen que verse");
    assert_eq!(leidos[0].seq, 1);
    assert_eq!(leidos[1].seq, 2);
}

#[test]
fn una_serie_con_un_hueco_en_medio_no_pierde_lo_de_despues() {
    // Hueco en seq=1: 0 y 2 existen. Antes se perdia el 2.
    let mut host = host_temporal("s2");
    hechos_store::guardar(&mut host, &hecho("gps", 0, "inst-A", "cero")).unwrap();
    hechos_store::guardar(&mut host, &hecho("gps", 2, "inst-A", "dos")).unwrap();

    let leidos = hechos_store::leer_todas_las_ramas(&host, "BARCO-A", "gps");
    assert_eq!(leidos.len(), 2, "el hueco en 1 no puede ocultar el 2");
    let seqs: Vec<u64> = leidos.iter().map(|h| h.seq).collect();
    assert_eq!(seqs, vec![0, 2]);
}

#[test]
fn dos_ramas_que_empiezan_ambas_en_seq_1_se_ven_las_dos() {
    let mut host = host_temporal("s3");
    hechos_store::guardar(&mut host, &hecho("gps", 1, "inst-A", "a")).unwrap();
    hechos_store::guardar(&mut host, &hecho("gps", 1, "inst-B", "b")).unwrap();

    let leidos = hechos_store::leer_todas_las_ramas(&host, "BARCO-A", "gps");
    assert_eq!(leidos.len(), 2, "las dos ramas, no solo una");
    let insts: Vec<&str> = leidos.iter().map(|h| h.instance_id.as_str()).collect();
    assert!(insts.contains(&"inst-A") && insts.contains(&"inst-B"));
}

#[test]
fn una_serie_vacia_sigue_devolviendo_vacio() {
    // El arreglo no puede romper el caso normal. Y no debe recorrer 10 M
    // posiciones para descubrir que no hay nada.
    let host = host_temporal("s4");
    let leidos = hechos_store::leer_todas_las_ramas(&host, "BARCO-A", "nada");
    assert!(leidos.is_empty());
}

#[test]
fn el_orden_sigue_siendo_por_seq_y_instancia() {
    // Determinismo: dos nodos que lean lo mismo tienen que obtener el mismo
    // orden, o las comparaciones de digest fallaran sin motivo.
    let mut host = host_temporal("s5");
    hechos_store::guardar(&mut host, &hecho("gps", 0, "inst-B", "b0")).unwrap();
    hechos_store::guardar(&mut host, &hecho("gps", 0, "inst-A", "a0")).unwrap();
    hechos_store::guardar(&mut host, &hecho("gps", 1, "inst-A", "a1")).unwrap();

    let leidos = hechos_store::leer_todas_las_ramas(&host, "BARCO-A", "gps");
    let clave: Vec<(u64, String)> = leidos
        .iter()
        .map(|h| (h.seq, h.instance_id.clone()))
        .collect();
    assert_eq!(
        clave,
        vec![
            (0, "inst-A".to_string()),
            (0, "inst-B".to_string()),
            (1, "inst-A".to_string())
        ]
    );
}
