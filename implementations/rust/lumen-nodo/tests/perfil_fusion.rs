//! El perfil declara qué series se fusionan. De punta a punta: JSON -> politica.
//!
//! Lo que se prueba aquí es que un operador pueda activar la fusión **sin tocar
//! código**, y que no pueda activarla por accidente.

use lumen_nodo_lib::fusion::PoliticaFusion;
use lumen_nodo_lib::replicacion::PerfilReplicacion;

/// Perfil mínimo válido, con el campo `fusion` inyectado.
fn perfil_con(fusion_json: &str) -> String {
    format!(
        r#"{{
  "retencion_modo": "todo",
  "retencion_horas": null,
  "replicacion": "todos",
  "firma": "por_hecho",
  "compactacion": "sellos",
  "conflicto": "manual",
  "durabilidad": "lote",
  "durabilidad_lote": 64,
  "mapsize_mb": 64,
  "fusion": {fusion_json}
}}"#
    )
}

#[test]
fn sin_campo_fusion_no_se_fusiona_nada() {
    // Un perfil viejo (sin `fusion`) tiene que seguir funcionando y NO cambiar
    // de comportamiento: todo a cuarentena.
    let json = r#"{
  "retencion_modo": "todo",
  "retencion_horas": null,
  "replicacion": "todos",
  "firma": "por_hecho",
  "compactacion": "sellos",
  "conflicto": "ultimo_gana",
  "durabilidad": "lote",
  "durabilidad_lote": 64,
  "mapsize_mb": 64
}"#;
    let p = PerfilReplicacion::desde_json(json).expect("perfil valido");
    p.validar().expect("valida");

    let pol = p.politicas_fusion();
    assert_eq!(pol.para("gps"), PoliticaFusion::RequiereOperador);
    assert_eq!(pol.para("sensores"), PoliticaFusion::RequiereOperador);
}

#[test]
fn declarar_gps_en_el_perfil_lo_activa() {
    let p = PerfilReplicacion::desde_json(&perfil_con(r#"{"gps": "ultimo-epoch"}"#))
        .expect("perfil valido");
    p.validar().expect("valida");

    let pol = p.politicas_fusion();
    assert_eq!(pol.para("gps"), PoliticaFusion::UltimoPorEpoch);
    // Lo no declarado sigue en cuarentena.
    assert_eq!(pol.para("decisiones"), PoliticaFusion::RequiereOperador);
    assert_eq!(pol.para("sensores"), PoliticaFusion::RequiereOperador);
}

#[test]
fn el_comodin_activa_el_defecto_sin_tocar_las_excepciones() {
    let p = PerfilReplicacion::desde_json(&perfil_con(
        r#"{"*": "ultimo-epoch", "decisiones": "requiere-operador"}"#,
    ))
    .expect("perfil valido");
    p.validar().expect("valida");

    let pol = p.politicas_fusion();
    assert_eq!(pol.para("gps"), PoliticaFusion::UltimoPorEpoch);
    assert_eq!(pol.para("sensores"), PoliticaFusion::UltimoPorEpoch);
    // La excepcion explicita manda: la historia no se reescribe.
    assert_eq!(pol.para("decisiones"), PoliticaFusion::RequiereOperador);
}

#[test]
fn una_politica_mal_escrita_falla_al_validar_no_al_fusionar() {
    // Un typo tiene que romper la CARGA del perfil. Si degradara en silencio,
    // el operador creeria que activo algo y no seria verdad.
    let p = PerfilReplicacion::desde_json(&perfil_con(r#"{"gps": "ultimo_epoca"}"#))
        .expect("el JSON parsea");
    let err = p.validar().expect_err("la validacion tiene que fallar");
    assert!(err.contains("gps"), "el error dice que clave: {err}");
    assert!(err.contains("ultimo_epoca"), "y que valor: {err}");
}

#[test]
fn las_etiquetas_historicas_siguen_valiendo() {
    // Los perfiles existentes usan `ultimo_gana` (guion bajo). No se rompen.
    let p = PerfilReplicacion::desde_json(&perfil_con(r#"{"gps": "ultimo_gana"}"#))
        .expect("perfil valido");
    p.validar().expect("valida");
    assert_eq!(p.politicas_fusion().para("gps"), PoliticaFusion::UltimoPorEpoch);
}

#[test]
fn los_perfiles_por_defecto_no_fusionan_nada() {
    // barco(), hub() y compania tienen que nacer en cuarentena. Si alguno
    // naciera fusionando, el comportamiento de produccion cambiaria sin que
    // nadie lo pidiera.
    for (nombre, p) in [
        ("barco", PerfilReplicacion::barco()),
        ("enjambre", PerfilReplicacion::enjambre()),
        ("ledger", PerfilReplicacion::ledger()),
        ("config", PerfilReplicacion::config()),
    ] {
        let pol = p.politicas_fusion();
        assert_eq!(
            pol.para("gps"),
            PoliticaFusion::RequiereOperador,
            "el perfil '{nombre}' no puede fusionar por defecto"
        );
    }
}
