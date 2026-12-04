//! Fusion de ramas — lo que se fusiona, lo que NO, y que el perdedor nunca se pierde.
//!
//! El caso que justifica todo esto esta en `no_fusiona_recurso_disputado`: dos
//! ramas reservando el mismo recurso convergen perfectamente a un estado con
//! doble asignacion. Converger no es corregir.

use lumen_nodo_lib::conflicto::MotivoConflicto;
use lumen_nodo_lib::fusion::{
    fusionar, PoliticaFusion, PoliticaFusionPorSerie, NoFusionado, SERIE_RESOLUCIONES,
};
use lumen_nodo_lib::replicacion::{Hecho, TipoHecho};

/// Hecho de prueba. `hash` sintetico: aqui no se verifica cadena, solo la
/// decision de fusion.
fn hecho(serie: &str, inst: &str, epoch: u64, valor: &str) -> Hecho {
    Hecho {
        version: 3,
        nodo: "BARCO-A".into(),
        serie: serie.into(),
        seq: 1,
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

fn politicas(gps: &str) -> PoliticaFusionPorSerie {
    let mut p = PoliticaFusionPorSerie::default();
    p.declarar("gps", PoliticaFusion::desde_etiqueta(gps));
    p
}

// ── Lo que NO se fusiona ────────────────────────────────────────────────────

#[test]
fn no_fusiona_recurso_disputado() {
    // Smith: dos ramas reservan el mismo aire -> convergen a doble asignacion.
    let a = hecho("reservas", "inst-A", 10, "aire=500");
    let b = hecho("reservas", "inst-B", 11, "aire=300");
    let p = politicas("ultimo-epoch");

    let r = fusionar(&a, &b, MotivoConflicto::RecursoDisputado, &p);
    assert!(matches!(r, Err(NoFusionado::MotivoNoFusionable(MotivoConflicto::RecursoDisputado))));
}

#[test]
fn no_fusiona_decision_de_seguridad() {
    let a = hecho("seguridad", "inst-A", 10, "viraje=izquierda");
    let b = hecho("seguridad", "inst-B", 11, "viraje=derecha");
    let p = politicas("ultimo-epoch");

    let r = fusionar(&a, &b, MotivoConflicto::DecisionDeSeguridad, &p);
    assert!(matches!(r, Err(NoFusionado::MotivoNoFusionable(_))));
}

#[test]
fn no_fusiona_epoch_sospechoso() {
    let a = hecho("gps", "inst-A", 10, "lat=1");
    let b = hecho("gps", "inst-B", 999_999, "lat=2");
    let p = politicas("ultimo-epoch");

    let r = fusionar(&a, &b, MotivoConflicto::EpochSospechoso, &p);
    assert!(matches!(r, Err(NoFusionado::MotivoNoFusionable(_))));
}

#[test]
fn no_fusiona_serie_no_declarada() {
    // `decisiones` NO esta en el perfil: aunque el motivo sea fusible, la serie
    // no lo es. Es el caso que impide reescribir la historia.
    let a = hecho("decisiones", "inst-A", 10, "aprobar");
    let b = hecho("decisiones", "inst-B", 11, "denegar");
    let p = politicas("ultimo-epoch"); // solo declara gps

    let r = fusionar(&a, &b, MotivoConflicto::ValoresIncompatibles, &p);
    match r {
        Err(NoFusionado::SerieNoDeclarada(s)) => assert_eq!(s, "decisiones"),
        otro => panic!("esperaba SerieNoDeclarada, dio {otro:?}"),
    }
}

#[test]
fn por_defecto_no_fusiona_nada() {
    // Una serie nueva nace en cuarentena. Sin declaracion explicita, no se toca.
    let p = PoliticaFusionPorSerie::default();
    assert_eq!(p.para("serie-que-nadie-declaro"), PoliticaFusion::RequiereOperador);
}

#[test]
fn el_perfil_global_no_activa_fusion_por_si_solo() {
    // `conflicto: "ultimo_gana"` en el perfil NO basta: hace falta declarar la
    // serie. Esto es lo que impide que un perfil viejo active fusiones nuevas.
    let p = PoliticaFusionPorSerie::default();
    let a = hecho("sensores", "inst-A", 10, "temp=20");
    let b = hecho("sensores", "inst-B", 11, "temp=25");
    let r = fusionar(&a, &b, MotivoConflicto::ValoresIncompatibles, &p);
    assert!(r.is_err());
}

// ── Lo que SI se fusiona ────────────────────────────────────────────────────

#[test]
fn fusiona_gps_gana_el_epoch_mayor() {
    let a = hecho("gps", "inst-A", 10, "lat=41.1");
    let b = hecho("gps", "inst-B", 11, "lat=41.2");
    let p = politicas("ultimo-epoch");

    let f = fusionar(&a, &b, MotivoConflicto::ValoresIncompatibles, &p).unwrap();
    assert_eq!(f.ganador.valor, "lat=41.2");
    assert_eq!(f.ganador.epoch, 11);
    // El perdedor NO se pierde: viaja en el resultado.
    assert_eq!(f.perdedor.valor, "lat=41.1");
    assert_eq!(f.perdedor.epoch, 10);
}

#[test]
fn fusiona_gps_gana_el_epoch_menor_con_primero() {
    let a = hecho("gps", "inst-A", 10, "lat=41.1");
    let b = hecho("gps", "inst-B", 11, "lat=41.2");
    let p = politicas("primero-epoch");

    let f = fusionar(&a, &b, MotivoConflicto::ValoresIncompatibles, &p).unwrap();
    assert_eq!(f.ganador.valor, "lat=41.1");
    assert_eq!(f.perdedor.valor, "lat=41.2");
}

#[test]
fn empate_de_epoch_desempata_por_instancia() {
    // Determinista: dos nodos con el mismo par eligen el mismo ganador.
    let a = hecho("gps", "inst-A", 10, "lat=1");
    let b = hecho("gps", "inst-B", 10, "lat=2");
    let p = politicas("ultimo-epoch");

    let f1 = fusionar(&a, &b, MotivoConflicto::ValoresIncompatibles, &p).unwrap();
    let f2 = fusionar(&b, &a, MotivoConflicto::ValoresIncompatibles, &p).unwrap();

    // Da igual el orden en que lleguen los hechos.
    assert_eq!(f1.ganador.instance_id, f2.ganador.instance_id);
    assert_eq!(f1.ganador.instance_id, "inst-B"); // 'B' > 'A'
    assert!(f1.criterio.contains("empate"));
}

#[test]
fn la_fusion_es_simetrica_en_el_ganador() {
    // El ganador no depende del orden de los argumentos. Sin esto, dos hubs
    // elegirian distinto y NO convergerian.
    let a = hecho("gps", "inst-A", 3, "v=a");
    let b = hecho("gps", "inst-B", 7, "v=b");
    let p = politicas("ultimo-epoch");

    let f1 = fusionar(&a, &b, MotivoConflicto::ValoresIncompatibles, &p).unwrap();
    let f2 = fusionar(&b, &a, MotivoConflicto::ValoresIncompatibles, &p).unwrap();
    assert_eq!(f1.ganador.hash(), f2.ganador.hash());
}

#[test]
fn el_criterio_explica_la_decision() {
    let a = hecho("gps", "inst-A", 10, "lat=1");
    let b = hecho("gps", "inst-B", 11, "lat=2");
    let p = politicas("ultimo-epoch");
    let f = fusionar(&a, &b, MotivoConflicto::ValoresIncompatibles, &p).unwrap();
    // Quien audite tiene que poder leer POR QUE gano ese.
    assert!(f.criterio.contains("11") && f.criterio.contains("10"));
}

// ── El hecho de resolucion ──────────────────────────────────────────────────

#[test]
fn la_resolucion_nombra_a_los_dos_y_al_perdedor() {
    use lumen_nodo_lib::fusion::hecho_de_resolucion;

    let a = hecho("gps", "inst-A", 10, "lat=41.1");
    let b = hecho("gps", "inst-B", 11, "lat=41.2");
    let p = politicas("ultimo-epoch");
    let f = fusionar(&a, &b, MotivoConflicto::ValoresIncompatibles, &p).unwrap();

    let h = hecho_de_resolucion(
        "BARCO-A", "inst-A", 12, 1, "gps", &f.ganador, &f.perdedor, &f.criterio, "",
    );

    assert_eq!(h.serie, SERIE_RESOLUCIONES);
    // El valor descartado esta escrito, legible, dentro del hecho.
    assert!(h.valor.contains("perdedor_valor=lat=41.1"));
    assert!(h.valor.contains("ganador_instancia=inst-B"));
    assert!(h.valor.contains("serie=gps"));
}

// ── Interpretacion de etiquetas ─────────────────────────────────────────────

#[test]
fn una_etiqueta_desconocida_no_activa_fusion() {
    // Un error de tecleo en el perfil debe dejar todo en cuarentena, no
    // activar algo raro.
    assert_eq!(
        PoliticaFusion::desde_etiqueta("ultimo_gana_typo"),
        PoliticaFusion::RequiereOperador
    );
    assert_eq!(PoliticaFusion::desde_etiqueta(""), PoliticaFusion::RequiereOperador);
}

#[test]
fn las_etiquetas_documentadas_se_leen() {
    assert_eq!(PoliticaFusion::desde_etiqueta("ultimo-epoch"), PoliticaFusion::UltimoPorEpoch);
    assert_eq!(PoliticaFusion::desde_etiqueta("primero-epoch"), PoliticaFusion::PrimeroPorEpoch);
    assert_eq!(PoliticaFusion::desde_etiqueta("requiere-operador"), PoliticaFusion::RequiereOperador);
    // Compatibilidad con lo que ya escribian los perfiles existentes.
    assert_eq!(PoliticaFusion::desde_etiqueta("ultimo_gana"), PoliticaFusion::UltimoPorEpoch);
}

#[test]
fn el_comodin_fija_el_defecto() {
    let mut p = PoliticaFusionPorSerie::default();
    p.declarar("*", PoliticaFusion::UltimoPorEpoch);
    p.declarar("decisiones", PoliticaFusion::RequiereOperador);

    assert_eq!(p.para("sensores"), PoliticaFusion::UltimoPorEpoch);
    assert_eq!(p.para("gps"), PoliticaFusion::UltimoPorEpoch);
    // La excepcion explicita manda sobre el comodin.
    assert_eq!(p.para("decisiones"), PoliticaFusion::RequiereOperador);
}
