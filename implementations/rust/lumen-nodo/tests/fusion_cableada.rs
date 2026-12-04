//! Fusion CABLEADA en la recepcion — el camino real, no la funcion aislada.
//!
//! `fusion_ramas.rs` prueba que `fusionar()` decide bien. Esto prueba que
//! `recibir_hechos_con_cota_y_fusion` la usa: que un conflicto fusionable deja
//! de estar en cuarentena y produce un hecho de resolucion persistido.
//!
//! ## Como se monta el conflicto
//!
//! Un conflicto es **dos ramas en la MISMA posicion** (`nodo`, `serie`, `seq`)
//! con instancias distintas. El camino mas simple: el nodo ya tiene `seq=0` de
//! `inst-A`, y llega `seq=0` de `inst-B`. Las dos son la posicion 0.
//!
//! La recepcion exige la cadena completa ("falta seq 0 antes de 1"), asi que un
//! `seq=1` necesita su `seq=0`. Para el conflicto directo se usa `seq=0`.

use lumen_mlight::MemoryHost;
use lumen_nodo_lib::conflicto::SERIE_CONFLICTOS;
use lumen_nodo_lib::fusion::{PoliticaFusion, PoliticaFusionPorSerie, SERIE_RESOLUCIONES};
use lumen_nodo_lib::hechos_store;
use lumen_nodo_lib::hechos_wire::{recibir_hechos_con_cota, recibir_hechos_con_cota_y_fusion};
use lumen_nodo_lib::replicacion::{Hecho, TipoHecho};

fn host_temporal(nombre: &str) -> MemoryHost {
    let d = std::env::temp_dir().join(format!("lumen-fusion-{nombre}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).expect("dir");
    MemoryHost::from_lmdb_con_durabilidad(d.to_str().unwrap(), true).expect("lmdb")
}

fn hecho(serie: &str, seq: u64, inst: &str, epoch: u64, valor: &str) -> Hecho {
    Hecho {
        version: 3,
        nodo: "BARCO-A".into(),
        serie: serie.into(),
        seq,
        instance_id: inst.into(),
        epoch,
        clave: serie.into(),
        valor: valor.into(),
        prev_hash: String::new(),
        tipo: TipoHecho::Idempotente,
        ts: 0,
        firma: None,
        firma_ml_dsa: None,
    }
}

fn mensaje(h: &Hecho) -> lumen_znet::DdpMessage {
    lumen_nodo_lib::hechos_wire::mensaje_de_hecho(h)
}

fn politicas_gps() -> PoliticaFusionPorSerie {
    let mut p = PoliticaFusionPorSerie::default();
    p.declarar("gps", PoliticaFusion::UltimoPorEpoch);
    p
}

/// Monta el escenario base: `inst-A` ya tiene `seq=0` en el store.
/// Llega entonces `seq=0` de `inst-B` por recepcion → mismo sitio, otra rama.
///
/// **OJO con el epoch.** Si los dos hechos tienen epoch DISTINTO en la misma
/// posicion, `conflicto::motivo_de` lo clasifica como `EpochSospechoso` — que
/// nunca se fusiona, y hace bien: puede ser una reinstalacion legitima o un
/// salto sospechoso, y el sistema no debe adivinar. Para probar la fusion de
/// `ValoresIncompatibles` los dos tienen que tener el MISMO epoch.
fn escenario(host: &mut MemoryHost, serie: &str) -> Hecho {
    let a = hecho(serie, 0, "inst-A", 10, "lat=41.1");
    hechos_store::guardar(host, &a).unwrap();
    hecho(serie, 0, "inst-B", 10, "lat=41.2")
}

#[test]
fn sin_politica_todo_va_a_cuarentena_como_antes() {
    // El camino viejo NO cambia: sin politica, el conflicto queda registrado y
    // las dos ramas coexisten. Esto es lo que protege a produccion.
    let mut host = host_temporal("a1");
    let b = escenario(&mut host, "gps");

    let r = recibir_hechos_con_cota(&mut host, &[mensaje(&b)], None, false, None);

    assert_eq!(r.conflictos, 1, "dos ramas en la misma posicion son conflicto");
    assert_eq!(r.fusionados, 0, "sin politica no se fusiona nada");
    assert_eq!(r.detalle_conflictos.len(), 1, "queda registrado para el operador");
    assert!(hechos_store::leer_todas_las_ramas(&host, "BARCO-A", SERIE_RESOLUCIONES).is_empty());
}

#[test]
fn con_politica_el_conflicto_de_gps_se_resuelve_y_queda_evidencia() {
    let mut host = host_temporal("a2");
    let b = escenario(&mut host, "gps");

    let r = recibir_hechos_con_cota_y_fusion(
        &mut host,
        &[mensaje(&b)],
        None,
        false,
        None,
        &politicas_gps(),
    );

    assert_eq!(r.conflictos, 1);
    assert_eq!(r.fusionados, 1, "la politica declarada lo resolvio");
    assert!(r.detalle_conflictos.is_empty(), "no queda pendiente de operador");

    let resoluciones = hechos_store::leer_todas_las_ramas(&host, "BARCO-A", SERIE_RESOLUCIONES);
    assert_eq!(resoluciones.len(), 1, "una resolucion persistida");
    let v = &resoluciones[0].valor;
    assert!(v.contains("perdedor_valor="), "el descartado queda escrito: {v}");
    assert!(v.contains("serie=gps"), "{v}");
    // Mismo epoch: desempata instance_id, y 'inst-B' > 'inst-A'.
    assert!(v.contains("ganador_instancia=inst-B"), "desempata por instancia: {v}");
}

#[test]
fn la_serie_no_declarada_sigue_en_cuarentena() {
    // Misma situacion en `decisiones`: NO se fusiona aunque haya politica para
    // otras series. Reescribir la historia no es una opcion.
    let mut host = host_temporal("a3");
    let b = escenario(&mut host, "decisiones");

    let r = recibir_hechos_con_cota_y_fusion(
        &mut host,
        &[mensaje(&b)],
        None,
        false,
        None,
        &politicas_gps(),
    );

    assert_eq!(r.conflictos, 1);
    assert_eq!(r.fusionados, 0, "decisiones no se fusiona");
    assert_eq!(r.detalle_conflictos.len(), 1);
    assert!(
        hechos_store::leer_todas_las_ramas(&host, "BARCO-A", SERIE_RESOLUCIONES).is_empty(),
        "no se invento una resolucion"
    );
}

#[test]
fn un_recurso_disputado_no_se_fusiona_ni_declarandolo() {
    // Doble cinturon: aunque alguien declare `reservas` fusionable, el motivo
    // RecursoDisputado no se resuelve solo NUNCA.
    let mut host = host_temporal("a4");

    let mut a = hecho("reservas", 0, "inst-A", 10, "aire=500");
    a.tipo = TipoHecho::RecursoExclusivo;
    hechos_store::guardar(&mut host, &a).unwrap();

    let mut b = hecho("reservas", 0, "inst-B", 11, "aire=300");
    b.tipo = TipoHecho::RecursoExclusivo;

    let mut p = PoliticaFusionPorSerie::default();
    p.declarar("reservas", PoliticaFusion::UltimoPorEpoch); // declarada a proposito

    let r = recibir_hechos_con_cota_y_fusion(&mut host, &[mensaje(&b)], None, false, None, &p);

    assert_eq!(r.fusionados, 0, "recurso disputado JAMAS se fusiona solo");
    assert_eq!(r.detalle_conflictos.len(), 1);
    assert!(hechos_store::leer_todas_las_ramas(&host, "BARCO-A", SERIE_RESOLUCIONES).is_empty());
}

#[test]
fn el_resumen_dice_por_que_no_se_fusiono() {
    let mut host = host_temporal("a5");
    let b = escenario(&mut host, "sensores");

    let r = recibir_hechos_con_cota_y_fusion(
        &mut host,
        &[mensaje(&b)],
        None,
        false,
        None,
        &politicas_gps(),
    );

    assert_eq!(r.fusionados, 0);
    assert_eq!(r.no_fusionados.len(), 1, "queda constancia del motivo");
    assert!(
        r.no_fusionados[0].starts_with("sensores"),
        "identifica la serie: {:?}",
        r.no_fusionados
    );
}

#[test]
fn epoch_distinto_no_se_fusiona_aunque_la_serie_este_declarada() {
    // `conflicto::motivo_de` clasifica epoch distinto en la misma posicion como
    // EpochSospechoso, que nunca se fusiona. Puede ser una reinstalacion
    // legitima o un salto sospechoso: el sistema no adivina.
    let mut host = host_temporal("a7");
    let a = hecho("gps", 0, "inst-A", 10, "lat=41.1");
    hechos_store::guardar(&mut host, &a).unwrap();
    let b = hecho("gps", 0, "inst-B", 11, "lat=41.2"); // epoch DISTINTO

    let r = recibir_hechos_con_cota_y_fusion(
        &mut host,
        &[mensaje(&b)],
        None,
        false,
        None,
        &politicas_gps(),
    );

    assert_eq!(r.conflictos, 1);
    assert_eq!(r.fusionados, 0, "epoch distinto no se fusiona nunca");
    assert!(hechos_store::leer_todas_las_ramas(&host, "BARCO-A", SERIE_RESOLUCIONES).is_empty());
}

#[test]
fn los_hechos_de_conflicto_no_se_fusionan_a_si_mismos() {
    // Un hecho de la serie `conflictos` no debe entrar en el bucle de fusion:
    // seria fusionar la evidencia de que hubo conflicto.
    let mut host = host_temporal("a6");
    let a = hecho(SERIE_CONFLICTOS, 0, "inst-A", 10, "motivo=x");
    hechos_store::guardar(&mut host, &a).unwrap();
    let b = hecho(SERIE_CONFLICTOS, 0, "inst-B", 11, "motivo=y");

    let mut p = PoliticaFusionPorSerie::default();
    p.declarar(SERIE_CONFLICTOS, PoliticaFusion::UltimoPorEpoch);
    p.declarar("*", PoliticaFusion::UltimoPorEpoch);

    let r = recibir_hechos_con_cota_y_fusion(&mut host, &[mensaje(&b)], None, false, None, &p);
    assert_eq!(r.fusionados, 0, "la evidencia de conflicto no se fusiona");
}
