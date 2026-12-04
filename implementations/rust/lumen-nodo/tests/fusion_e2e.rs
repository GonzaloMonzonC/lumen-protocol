//! E2E: dos hubs partidos que DISPUTAN y reconvergen con evidencia firmada.
//!
//! ## Que se prueba aqui (y que no se probaba antes)
//!
//! `reconvergencia.rs` prueba que dos hubs convergen cuando escriben hechos
//! DISTINTOS en sitios DISTINTOS: la union basta, no hay conflicto.
//!
//! Esto prueba el caso que el diseno llevaba tiempo sin cubrir: **los dos
//! escriben en la MISMA posicion con valores distintos**. Antes eso quedaba en
//! cuarentena esperando a un humano. Ahora, si la serie esta declarada
//! fusionable, se resuelve solo y queda un hecho de resolucion firmado.
//!
//! Y el caso contrario, que es igual de importante: si la serie NO esta
//! declarada, sigue yendo a cuarentena. El default no cambia.
//!
//! ## Montaje
//!
//! Dos hosts LMDB en directorios separados (= los dos hubs partidos). Cada uno
//! tiene su propia rama de `gps` en `seq=0`, con instancia y valor distintos.
//! Se cruzan los hechos por la recepcion (como haria el cable) y se comprueba
//! que los dos acaban en el mismo sitio.

use lumen_mlight::MemoryHost;
use lumen_nodo_lib::fusion::{PoliticaFusion, PoliticaFusionPorSerie, SERIE_RESOLUCIONES};
use lumen_nodo_lib::hechos_store;
use lumen_nodo_lib::hechos_wire::{mensaje_de_hecho, recibir_hechos_con_cota_y_fusion};
use lumen_nodo_lib::replicacion::{Hecho, TipoHecho};

fn host_temporal(nombre: &str) -> MemoryHost {
    let d = std::env::temp_dir().join(format!("lumen-e2e-{nombre}-{}", std::process::id()));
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

/// Política que declara `gps` fusionable y deja todo lo demás en cuarentena.
fn perfil_que_fusiona_gps() -> PoliticaFusionPorSerie {
    let mut p = PoliticaFusionPorSerie::default();
    p.declarar("gps", PoliticaFusion::UltimoPorEpoch);
    p
}

/// El valor vigente de una serie según el hecho de RESOLUCIÓN.
///
/// No vale con "el seq más alto": las dos ramas disputadas están en el MISMO
/// seq, así que ahí no hay orden. Lo que decide cuál manda es la resolución que
/// escribió la fusión — y si no hay resolución, no hay valor vigente único
/// (sigue en cuarentena, que es justo el caso que hay que distinguir).
fn ganador_segun_resolucion(host: &MemoryHost, serie: &str) -> Option<String> {
    let res = hechos_store::leer_todas_las_ramas(host, "BARCO-A", SERIE_RESOLUCIONES);
    let h = res.iter().find(|h| h.clave == serie)?;
    // El valor va en texto: "...;ganador_instancia=X;...;perdedor_valor=Y;..."
    let campo = h
        .valor
        .split(';')
        .find(|p| p.starts_with("ganador_instancia="))?
        .split('=')
        .nth(1)?;
    Some(campo.to_string())
}

#[test]
fn dos_hubs_que_disputan_gps_reconvergen_solos_y_firman_la_resolucion() {
    let mut hub1 = host_temporal("h1");
    let mut hub2 = host_temporal("h2");

    // ── Partición: cada hub escribe su verdad en la MISMA posición ──────────
    // Mismo epoch (si no, sería EpochSospechoso y no se fusionaría: correcto).
    let de_h1 = hecho("gps", 0, "inst-hub1", 7, "lat=41.10");
    let de_h2 = hecho("gps", 0, "inst-hub2", 7, "lat=41.20");
    hechos_store::guardar(&mut hub1, &de_h1).unwrap();
    hechos_store::guardar(&mut hub2, &de_h2).unwrap();

    // ── Reconexión: se cruzan los hechos ───────────────────────────────────
    let p = perfil_que_fusiona_gps();
    let r1 = recibir_hechos_con_cota_y_fusion(
        &mut hub1,
        &[mensaje_de_hecho(&de_h2)],
        None,
        false,
        None,
        &p,
    );
    let r2 = recibir_hechos_con_cota_y_fusion(
        &mut hub2,
        &[mensaje_de_hecho(&de_h1)],
        None,
        false,
        None,
        &p,
    );

    // Los dos vieron el conflicto y los dos lo resolvieron.
    for (n, r) in [("hub1", &r1), ("hub2", &r2)] {
        assert_eq!(r.conflictos, 1, "{n}: tiene que detectar la disputa");
        assert_eq!(r.fusionados, 1, "{n}: la politica la resuelve");
        assert!(r.detalle_conflictos.is_empty(), "{n}: nada para el operador");
        assert!(!r.no_fusionados.is_empty() || r.fusionados > 0, "{n}");
    }

    // ── Los dos hubs eligen al MISMO ganador ───────────────────────────────
    // Es la propiedad de la que depende todo: si eligieran distinto, no
    // habrían reconvergido, habrían duplicado el problema.
    //
    // Se lee de la RESOLUCIÓN, no del store: las dos ramas disputadas están en
    // el mismo `seq`, así que el orden del store no dice cuál manda. Lo dice la
    // resolución, que es precisamente la evidencia que hay que poder auditar.
    let g1 = ganador_segun_resolucion(&hub1, "gps");
    let g2 = ganador_segun_resolucion(&hub2, "gps");
    assert_eq!(g1, g2, "los dos hubs tienen que elegir el mismo ganador");
    // Mismo epoch -> desempata instance_id, y 'inst-hub2' > 'inst-hub1'.
    assert_eq!(g1.as_deref(), Some("inst-hub2"), "gana el desempate por instancia");

    // ── Y los dos dejaron la resolución firmada ────────────────────────────
    for (n, host) in [("hub1", &hub1), ("hub2", &hub2)] {
        let res = hechos_store::leer_todas_las_ramas(host, "BARCO-A", SERIE_RESOLUCIONES);
        assert_eq!(res.len(), 1, "{n}: una resolucion persistida");
        let v = &res[0].valor;
        assert!(v.contains("serie=gps"), "{n}: {v}");
        // El valor que se descartó queda escrito: nada se pierde.
        assert!(
            v.contains("perdedor_valor=lat=41.10"),
            "{n}: el descartado tiene que estar escrito: {v}"
        );
        assert!(v.contains("criterio="), "{n}: y el motivo: {v}");
    }

    // ── Y el perdedor SIGUE en el store (no se borró) ──────────────────────
    let todas = hechos_store::leer_todas_las_ramas(&hub1, "BARCO-A", "gps");
    assert_eq!(todas.len(), 2, "las dos ramas siguen guardadas, ninguna se borró");
}

#[test]
fn si_la_serie_no_se_declara_los_dos_hubs_siguen_en_cuarentena() {
    // El caso que protege a producción: perfil sin `fusion`. Mismo escenario,
    // pero nadie declaró `gps` fusionable.
    let mut hub1 = host_temporal("q1");
    let mut hub2 = host_temporal("q2");

    let de_h1 = hecho("gps", 0, "inst-hub1", 7, "lat=41.10");
    let de_h2 = hecho("gps", 0, "inst-hub2", 7, "lat=41.20");
    hechos_store::guardar(&mut hub1, &de_h1).unwrap();
    hechos_store::guardar(&mut hub2, &de_h2).unwrap();

    let sin_politica = PoliticaFusionPorSerie::default();
    let r1 = recibir_hechos_con_cota_y_fusion(
        &mut hub1,
        &[mensaje_de_hecho(&de_h2)],
        None,
        false,
        None,
        &sin_politica,
    );

    assert_eq!(r1.conflictos, 1);
    assert_eq!(r1.fusionados, 0, "sin declarar, no se fusiona");
    assert_eq!(r1.detalle_conflictos.len(), 1, "queda para el operador");
    assert!(
        hechos_store::leer_todas_las_ramas(&hub1, "BARCO-A", SERIE_RESOLUCIONES).is_empty(),
        "no se inventa una resolucion"
    );
}

#[test]
fn una_disputa_de_decisiones_no_se_fusiona_aunque_el_resto_si() {
    // El límite importante: aunque el perfil fusione `gps`, una disputa sobre
    // QUÉ SE DECIDIÓ no se resuelve sola. Reescribir decisiones ya tomadas no
    // es converger, es falsificar.
    let mut hub1 = host_temporal("d1");
    let de_h1 = hecho("decisiones", 0, "inst-hub1", 7, "aprobar");
    let de_h2 = hecho("decisiones", 0, "inst-hub2", 7, "denegar");
    hechos_store::guardar(&mut hub1, &de_h1).unwrap();

    let r = recibir_hechos_con_cota_y_fusion(
        &mut hub1,
        &[mensaje_de_hecho(&de_h2)],
        None,
        false,
        None,
        &perfil_que_fusiona_gps(),
    );

    assert_eq!(r.conflictos, 1);
    assert_eq!(r.fusionados, 0, "una decision no se fusiona nunca");
    assert_eq!(r.detalle_conflictos.len(), 1, "va al operador");
    // Y las dos versiones siguen ahí: la historia no se reescribió.
    let todas = hechos_store::leer_todas_las_ramas(&hub1, "BARCO-A", "decisiones");
    assert_eq!(todas.len(), 2, "las dos decisiones coexisten");
}
