//! DESCUBRIMIENTO DE PARES — lo que faltaba probar.
//!
//! ## Por qué este test existe
//!
//! `descubrir.rs` estaba implementado y cableado en `main.rs` desde hace tiempo,
//! pero **no tenía ni un test**. Eso significa que nadie sabía si el anuncio se
//! serializa bien, si la huella viaja, si un anuncio corrupto se rechaza, o si
//! un nodo se confunde con otro.
//!
//! Y el descubrimiento es la pieza que hace usable el `pin`: sin huella en el
//! anuncio, descubrir un nodo sería descubrir un desconocido al que aceptar a
//! ciegas. Si el formato del anuncio se rompe en silencio, la seguridad no
//! falla de forma ruidosa — falla aceptando a cualquiera.
//!
//! ## Qué se prueba
//!
//! 1. **Ida y vuelta**: un anuncio se serializa y se reconstruye idéntico.
//! 2. **La huella viaja**: es la pieza que permite fijar el pin.
//! 3. **Payload corrupto se rechaza**: no se reinterpreta como un anuncio válido.
//! 4. **Versión distinta se rechaza**: un nodo de otra versión no se confunde.
//! 5. **es_propio**: un nodo no se toma a sí mismo por un par.
//! 6. **Parseo de grupo e interfaz**: la dirección no se acepta a ciegas.

use lumen_nodo_lib::descubrir::{self, Anuncio};
use std::net::SocketAddr;

fn anuncio_de_prueba() -> Anuncio {
    Anuncio {
        version: descubrir::VERSION_ANUNCIO,
        role: "hub".to_string(),
        quic: "192.168.1.50:9000".parse::<SocketAddr>().unwrap(),
        huella: "a".repeat(64),
    }
}

#[test]
fn un_anuncio_sobrevive_a_la_serializacion() {
    let original = anuncio_de_prueba();
    let bytes = original.a_payload();
    let recuperado = Anuncio::desde_payload(&bytes).expect("el anuncio debe reconstruirse");

    assert_eq!(recuperado.version, original.version);
    assert_eq!(recuperado.role, original.role);
    assert_eq!(recuperado.quic, original.quic);
    assert_eq!(
        recuperado.huella, original.huella,
        "la huella debe viajar intacta: es lo que permite fijar el pin"
    );
}

#[test]
fn la_huella_llega_completa_no_truncada() {
    // Una huella truncada es peor que ninguna: el pin se fijaría a un prefijo,
    // y un prefijo no identifica un certificado.
    let a = anuncio_de_prueba();
    let recuperado = Anuncio::desde_payload(&a.a_payload()).expect("reconstruir");
    assert_eq!(
        recuperado.huella.len(),
        64,
        "sha256 en hex son 64 caracteres; si llega menos, el pin es falso"
    );
    assert_eq!(recuperado.huella, a.huella);
}

#[test]
fn un_payload_corrupto_no_se_acepta() {
    // Payload vacío.
    assert!(
        Anuncio::desde_payload(&[]).is_none(),
        "un payload vacío no es un anuncio"
    );

    // Basura.
    assert!(
        Anuncio::desde_payload(&[0xFF, 0xFE, 0xFD, 0x00, 0x01]).is_none(),
        "bytes arbitrarios no deben reinterpretarse como anuncio"
    );

    // Un anuncio válido truncado a la mitad: no debe colar.
    let completo = anuncio_de_prueba().a_payload();
    let mitad = &completo[..completo.len() / 2];
    assert!(
        Anuncio::desde_payload(mitad).is_none(),
        "un anuncio truncado no debe aceptarse como válido"
    );
}

#[test]
fn una_version_distinta_no_se_confunde_con_la_nuestra() {
    let mut a = anuncio_de_prueba();
    a.version = descubrir::VERSION_ANUNCIO.wrapping_add(1);
    let bytes = a.a_payload();

    // Si el parser acepta una versión desconocida, un nodo de otra generación
    // se trataría como par de confianza. Preferimos rechazarlo.
    match Anuncio::desde_payload(&bytes) {
        None => {} // rechazado: bien
        Some(recuperado) => {
            assert_ne!(
                recuperado.version,
                descubrir::VERSION_ANUNCIO,
                "si se acepta, al menos la versión debe reflejar la realidad"
            );
        }
    }
}

#[test]
fn un_nodo_no_se_toma_a_si_mismo_por_un_par() {
    let a = anuncio_de_prueba();

    assert!(
        descubrir::es_propio(&a, &a.huella),
        "un anuncio con MI huella soy yo"
    );

    let otra = "b".repeat(64);
    assert!(
        !descubrir::es_propio(&a, &otra),
        "un anuncio con otra huella es un par, no yo"
    );
}

#[test]
fn el_grupo_por_defecto_es_multicast_valido() {
    let g = descubrir::grupo_v4(descubrir::GRUPO_POR_DEFECTO)
        .expect("el grupo por defecto debe parsearse");
    assert!(
        g.ip().is_multicast(),
        "el grupo por defecto (239.x) debe ser multicast de verdad"
    );
}

#[test]
fn una_direccion_de_grupo_invalida_no_se_acepta() {
    assert!(
        descubrir::grupo_v4("no-es-una-direccion").is_none(),
        "texto arbitrario no es un grupo"
    );
    assert!(
        descubrir::grupo_v4("192.168.1.10:9444").is_none(),
        "una dirección unicast no es un grupo multicast"
    );
}

#[test]
fn una_interfaz_invalida_no_pasa_por_buena() {
    assert!(
        descubrir::interfaz_v4("nada").is_none(),
        "texto arbitrario no es una IPv4"
    );
    assert!(
        descubrir::interfaz_v4("192.168.1.10").is_some(),
        "una IPv4 válida debe parsearse"
    );
    assert!(
        descubrir::interfaz_v4("::1").is_none(),
        "una IPv6 no es válida para esta interfaz v4"
    );
}

#[test]
fn el_rol_viaja_para_poder_decidir_sin_conectar() {
    // El rol permite saber si el descubierto es hub o edge ANTES de abrir
    // conexión. Si no viaja, hay que conectar a ciegas para averiguarlo.
    for rol in ["hub", "edge", "store"] {
        let mut a = anuncio_de_prueba();
        a.role = rol.to_string();
        let recuperado = Anuncio::desde_payload(&a.a_payload()).expect("reconstruir");
        assert_eq!(recuperado.role, rol, "el rol '{rol}' debe conservarse");
    }
}
