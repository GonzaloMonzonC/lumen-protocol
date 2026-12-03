//! E2E de la autenticación mutua híbrida (Ed25519 + ML-DSA-65) en el nodo.
//!
//! Lo que prueba:
//!   1. `identity=pubkey` + `peer_pubkey` + `peer_ml_dsa` arranca cliente y servidor.
//!   2. El handshake híbrido se ejecuta **sobre** la conexión QUIC.
//!   3. Un frame normal viaja después por el `SecureTransport` autenticado.
//!
//! No prueba la firma de hechos (eso está en `quic_e2e.rs`): aquí el objeto es
//! el canal, no el contenido.

#![cfg(feature = "quic")]

use lumen::frame;
use lumen::transport::Transport;
use lumen_nodo_lib::identidad::Identidad;
use lumen_nodo_lib::nodo;
use lumen_nodo_lib::profile::{minimal_profile, Identity, Sign};
use std::sync::mpsc;
use std::thread;
use std::time::Duration;

fn perfil_pubkey(propia: &Identidad, peer: &Identidad) -> lumen_nodo_lib::profile::Profile {
    let mut p = minimal_profile();
    p.identity = Identity::Pubkey;
    p.clave_publica = Some(propia.clave_publica_hex());
    p.peer_pubkey = Some(peer.clave_publica_hex());
    p.peer_ml_dsa = Some(peer.clave_publica_ml_dsa_hex());
    p.sign = Sign::HashChain;
    p.listen = Some("127.0.0.1:0".parse().unwrap());
    p.validate().expect("perfil pubkey valido");
    p
}

fn perfil_hub(propia: &Identidad, peers: &[&Identidad]) -> lumen_nodo_lib::profile::Profile {
    let mut p = minimal_profile();
    p.identity = Identity::Pubkey;
    p.clave_publica = Some(propia.clave_publica_hex());
    p.peer_pubkeys = Some(
        peers
            .iter()
            .map(|x| x.clave_publica_hex())
            .collect::<Vec<_>>()
            .join(","),
    );
    p.peer_ml_dsas = Some(
        peers
            .iter()
            .map(|x| x.clave_publica_ml_dsa_hex())
            .collect::<Vec<_>>()
            .join(","),
    );
    p.sign = Sign::HashChain;
    p.listen = Some("127.0.0.1:0".parse().unwrap());
    p.validate().expect("perfil hub valido");
    p
}

#[test]
fn hub_multi_peer_acepta_dos_clientes_por_quic() {
    let cliente1 = Identidad::generar();
    let cliente2 = Identidad::generar();
    let servidor = Identidad::generar();

    let p_serv = perfil_hub(&servidor, &[&cliente1, &cliente2]);
    let p1 = perfil_pubkey(&cliente1, &servidor);
    let p2 = perfil_pubkey(&cliente2, &servidor);
    let auth_serv =
        nodo::auth_config_con_identidad(&p_serv, &servidor).expect("auth_config del hub");

    let (tx, rx) = mpsc::channel::<String>();
    let hilo = thread::spawn(move || -> Result<(), String> {
        let (mut ep, _huella) = nodo::escuchar(&p_serv, None)?;
        let addr = ep.local_addr().map_err(|e| e.to_string())?.to_string();
        tx.send(addr).unwrap();
        let auth = auth_serv;

        for esperado in ["^AUTH=1", "^AUTH=2"] {
            let inicio = std::time::Instant::now();
            let t = loop {
                if inicio.elapsed() > Duration::from_secs(10) {
                    return Err(format!("timeout esperando {esperado}"));
                }
                match ep.aceptar_con_timeout(Duration::from_millis(200)) {
                    Ok(Some(t)) => break t,
                    Ok(None) => continue,
                    Err(e) => {
                        return Err(e.to_string());
                    }
                }
            };
            let mut t = lumen::secure::server_accept_authenticated(Box::new(t), &[], &auth)
                .map_err(|e| format!("auth servidor: {e}"))?;
            assert!(t.is_pqc());
            assert!(t.is_auth_pqc());

            let mut buf = Vec::new();
            let mut tmp = [0u8; 1024];
            loop {
                let n = t.read(&mut tmp).map_err(|e| e.to_string())?;
                if n == 0 {
                    return Err("EOF antes del frame".into());
                }
                buf.extend_from_slice(&tmp[..n]);
                if let frame::ParseResult::Complete { frame, .. } = frame::parse(&buf) {
                    let payload = String::from_utf8_lossy(frame.payload).to_string();
                    if payload != esperado {
                        return Err(format!("payload inesperado: {payload}, se esperaba {esperado}"));
                    }
                    let mut out = vec![0u8; frame::build_size(2)];
                    let n = frame::build(frame::TYPE_RESPONSE, 0, b"ok", &mut out);
                    t.write_all(&out[..n]).map_err(|e| e.to_string())?;
                    break;
                }
            }
            // Dar un respiro al endpoint antes de aceptar la siguiente.
            thread::sleep(Duration::from_millis(100));
        }
        Ok(())
    });

    let addr = rx
        .recv_timeout(Duration::from_secs(5))
        .expect("direccion del servidor");

    for (perfil, semilla, msg) in [
        (&p1, cliente1.semilla_hex(), "^AUTH=1"),
        (&p2, cliente2.semilla_hex(), "^AUTH=2"),
    ] {
        let auth = nodo::auth_config(perfil, Some(&semilla)).expect("auth cliente");
        let mut ep =
            nodo::conectar_como_cliente(perfil, Some(&semilla)).expect("cliente quic");
        let t = ep.connect(&addr).expect("conectar");
        let mut t = lumen::secure::client_connect_authenticated(Box::new(t), &[], &auth)
            .expect("auth cliente sobre quic");
        assert!(t.is_pqc());
        assert!(t.is_auth_pqc());
        let mut out = vec![0u8; frame::build_size(msg.len())];
        let n = frame::build(frame::TYPE_REQUEST, 0, msg.as_bytes(), &mut out);
        t.write_all(&out[..n]).expect("escribir frame");

        // Esperar la respuesta del hub: mantiene viva la conexión hasta que
        // el servidor ha leído el frame (si cerramos antes, se pierde).
        let mut buf = Vec::new();
        let mut tmp = [0u8; 1024];
        let resp = loop {
            let n = t.read(&mut tmp).expect("leer respuesta");
            if n == 0 {
                panic!("EOF antes de la respuesta");
            }
            buf.extend_from_slice(&tmp[..n]);
            if let frame::ParseResult::Complete { frame, .. } = frame::parse(&buf) {
                break frame;
            }
        };
        assert_eq!(resp.frame_type, frame::TYPE_RESPONSE);
        assert_eq!(resp.payload, b"ok");
    }

    hilo.join()
        .unwrap()
        .expect("el hub debe aceptar a los dos clientes");
}

#[test]
fn hub_acepta_dos_clientes_en_paralelo() {
    use std::sync::Arc;

    let cliente1 = Identidad::generar();
    let cliente2 = Identidad::generar();
    let servidor = Identidad::generar();

    let p_serv = perfil_hub(&servidor, &[&cliente1, &cliente2]);
    let p1 = perfil_pubkey(&cliente1, &servidor);
    let p2 = perfil_pubkey(&cliente2, &servidor);
    let auth_serv =
        Arc::new(nodo::auth_config_con_identidad(&p_serv, &servidor).expect("auth hub"));

    let (tx, rx) = mpsc::channel::<String>();
    let hub = thread::spawn(move || -> Result<(), String> {
        let (mut ep, _huella) = nodo::escuchar(&p_serv, None)?;
        tx.send(ep.local_addr().map_err(|e| e.to_string())?.to_string())
            .unwrap();

        let mut workers = Vec::new();
        for esperado in ["^PAR=1", "^PAR=2"] {
            let inicio = std::time::Instant::now();
            let t = loop {
                if inicio.elapsed() > Duration::from_secs(10) {
                    return Err(format!("timeout esperando {esperado}"));
                }
                match ep.aceptar_conexion_con_timeout(Duration::from_millis(200)) {
                    Ok(Some(t)) => break t,
                    Ok(None) => continue,
                    Err(e) => return Err(e.to_string()),
                }
            };
            let auth = Arc::clone(&auth_serv);
            workers.push(thread::spawn(move || -> Result<(), String> {
                let mut t = t;
                t.aceptar_stream().map_err(|e| e.to_string())?;
                let mut t = lumen::secure::server_accept_authenticated(Box::new(t), &[], &auth)
                    .map_err(|e| format!("auth servidor: {e}"))?;
                assert!(t.is_auth_pqc());

                let mut buf = Vec::new();
                let mut tmp = [0u8; 1024];
                loop {
                    let n = t.read(&mut tmp).map_err(|e| e.to_string())?;
                    if n == 0 {
                        return Err("EOF antes del frame".into());
                    }
                    buf.extend_from_slice(&tmp[..n]);
                    if let frame::ParseResult::Complete { frame, .. } = frame::parse(&buf) {
                        let payload = String::from_utf8_lossy(frame.payload).to_string();
                        if payload != "^PAR=1" && payload != "^PAR=2" {
                            return Err(format!("payload inesperado: {payload}"));
                        }
                        let mut out = vec![0u8; frame::build_size(2)];
                        let n = frame::build(frame::TYPE_RESPONSE, 0, b"ok", &mut out);
                        t.write_all(&out[..n]).map_err(|e| e.to_string())?;
                        // Mantener viva la conexión hasta que el cliente lea.
                        thread::sleep(Duration::from_millis(200));
                        break;
                    }
                }
                Ok(())
            }));
        }
        for w in workers {
            w.join().unwrap()?;
        }
        Ok(())
    });

    let addr = rx
        .recv_timeout(Duration::from_secs(5))
        .expect("direccion del hub");
    let mut clientes = Vec::new();
    for (perfil, semilla, msg) in [
        (p1, cliente1.semilla_hex(), "^PAR=1"),
        (p2, cliente2.semilla_hex(), "^PAR=2"),
    ] {
        let addr = addr.clone();
        clientes.push(thread::spawn(move || -> Result<(), String> {
            let auth = nodo::auth_config(&perfil, Some(&semilla))?;
            let mut ep = nodo::conectar_como_cliente(&perfil, Some(&semilla))?;
            let t = ep.connect(&addr).map_err(|e| e.to_string())?;
            let mut t = lumen::secure::client_connect_authenticated(Box::new(t), &[], &auth)
                .map_err(|e| e.to_string())?;
            assert!(t.is_auth_pqc());

            let mut out = vec![0u8; frame::build_size(msg.len())];
            let n = frame::build(frame::TYPE_REQUEST, 0, msg.as_bytes(), &mut out);
            t.write_all(&out[..n]).map_err(|e| e.to_string())?;

            let mut buf = Vec::new();
            let mut tmp = [0u8; 1024];
            loop {
                let n = t.read(&mut tmp).map_err(|e| e.to_string())?;
                if n == 0 {
                    return Err("EOF antes de la respuesta".into());
                }
                buf.extend_from_slice(&tmp[..n]);
                if let frame::ParseResult::Complete { frame, .. } = frame::parse(&buf) {
                    assert_eq!(frame.frame_type, frame::TYPE_RESPONSE);
                    assert_eq!(frame.payload, b"ok");
                    break;
                }
            }
            Ok(())
        }));
    }
    let mut errores = Vec::new();
    for c in clientes {
        match c.join().unwrap() {
            Ok(()) => {}
            Err(e) => errores.push(e),
        }
    }
    let hub_res = hub.join().unwrap();
    if let Err(e) = &hub_res {
        eprintln!("hub paralelo: {e}");
    }
    assert!(errores.is_empty(), "clientes: {errores:?}");
    hub_res.expect("hub paralelo");
}

#[test]
fn auth_mutua_ed25519_ml_dsa_sobre_quic_real() {
    let cliente = Identidad::generar();
    let servidor = Identidad::generar();

    let p_serv = perfil_pubkey(&servidor, &cliente);
    let p_cli = perfil_pubkey(&cliente, &servidor);

    let (tx, rx) = mpsc::channel::<String>();
    let hilo = thread::spawn(move || -> Result<(), String> {
        let (mut ep, _huella) = nodo::escuchar(&p_serv, None)?;
        tx.send(
            ep.local_addr()
                .map_err(|e| e.to_string())?
                .to_string(),
        )
        .unwrap();

        let t = ep
            .aceptar_con_timeout(Duration::from_secs(5))
            .map_err(|e| e.to_string())?
            .ok_or("no llego ninguna conexion")?;

        let auth = nodo::auth_config_con_identidad(&p_serv, &servidor)?;
        let mut t = lumen::secure::server_accept_authenticated(Box::new(t), &[], &auth)
            .map_err(|e| format!("auth servidor: {e}"))?;
        assert!(t.is_pqc(), "el servidor debe negociar KEM híbrido");
        assert!(t.is_auth_pqc(), "el servidor debe autenticar con ML-DSA");

        let mut buf = Vec::new();
        let mut tmp = [0u8; 1024];
        loop {
            let n = t.read(&mut tmp).map_err(|e| e.to_string())?;
            if n == 0 {
                return Err("EOF antes del frame".into());
            }
            buf.extend_from_slice(&tmp[..n]);
            if let frame::ParseResult::Complete { frame, .. } = frame::parse(&buf) {
                let payload = String::from_utf8_lossy(frame.payload).to_string();
                if payload != "^AUTH=ok" {
                    return Err(format!("payload inesperado: {payload}"));
                }
                return Ok(());
            }
        }
    });

    let addr = rx
        .recv_timeout(Duration::from_secs(5))
        .expect("direccion del servidor");
    let semilla = cliente.semilla_hex();
    let auth = nodo::auth_config(&p_cli, Some(&semilla)).expect("auth cliente");
    let mut ep = nodo::conectar_como_cliente(&p_cli, Some(&semilla)).expect("cliente quic");
    let t = ep.connect(&addr).expect("conectar");
    let mut t = lumen::secure::client_connect_authenticated(Box::new(t), &[], &auth)
        .expect("auth cliente sobre quic");
    assert!(t.is_pqc(), "el cliente debe negociar KEM híbrido");
    assert!(t.is_auth_pqc(), "el cliente debe autenticar con ML-DSA");

    let mut out = vec![0u8; frame::build_size(8)];
    let n = frame::build(frame::TYPE_REQUEST, 0, b"^AUTH=ok", &mut out);
    t.write_all(&out[..n]).expect("escribir frame");

    hilo.join()
        .unwrap()
        .expect("el servidor debe aceptar el frame autenticado");
}
