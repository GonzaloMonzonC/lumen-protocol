//! E2E del cifrado de trama cableado: TCP real, loopback, handshake PROBE.
//!
//! Qué prueba:
//!   1. Cliente y servidor negocian `encryption` y hablan cifrado.
//!   2. El texto claro **no aparece** en ningún byte del cable.
//!   3. El consumidor sigue viendo frames LUMEN normales (sin FLAG_ENCRYPTED).
//!   4. Si el cliente no pide cifrado, todo sigue funcionando en claro
//!      (fallback: no rompe a nadie).

use std::io;
use std::net::TcpListener;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use lumen::frame::{self, FLAG_ENCRYPTED, TYPE_REQUEST, TYPE_RESPONSE};
use lumen::secure;
use lumen::transport::{TcpTransport, Transport};

const SECRET: &str = "telemetria-confidencial-42";

/// Transporte que envuelve TCP y graba todo lo que pasa por el cable.
struct Recording {
    inner: TcpTransport,
    inbound: Arc<Mutex<Vec<u8>>>,
    outbound: Arc<Mutex<Vec<u8>>>,
}

impl Transport for Recording {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let n = self.inner.read(buf)?;
        self.inbound.lock().unwrap().extend_from_slice(&buf[..n]);
        Ok(n)
    }

    fn write_all(&mut self, buf: &[u8]) -> io::Result<()> {
        self.inner.write_all(buf)?;
        self.outbound.lock().unwrap().extend_from_slice(buf);
        Ok(())
    }

    fn flush(&mut self) -> io::Result<()> {
        self.inner.flush()
    }
}

/// Lee exactamente un frame del transporte y devuelve sus bytes.
fn read_one_frame(t: &mut dyn Transport) -> Vec<u8> {
    let mut buf = Vec::new();
    let mut tmp = [0u8; 256];
    loop {
        let n = t.read(&mut tmp).expect("read");
        assert!(n > 0, "EOF antes de completar el frame");
        buf.extend_from_slice(&tmp[..n]);
        if let frame::ParseResult::Complete { consumed, .. } = frame::parse(&buf) {
            assert_eq!(consumed, buf.len(), "llegaron bytes de más en un solo read");
            return buf;
        }
    }
}

/// Descompone un stream de bytes en frames: (tipo, flags, payload).
fn desglose(bytes: &[u8]) -> Vec<(u8, u8, Vec<u8>)> {
    let mut out = Vec::new();
    let mut off = 0;
    while off < bytes.len() {
        match frame::parse(&bytes[off..]) {
            frame::ParseResult::Complete { frame, consumed } => {
                out.push((frame.frame_type, frame.flags, frame.payload.to_vec()));
                off += consumed;
            }
            _ => break,
        }
    }
    out
}

fn contiene(haystack: &[u8], needle: &[u8]) -> bool {
    haystack.windows(needle.len()).any(|w| w == needle)
}

#[test]
fn cifrado_e2e_por_tcp_no_filtra_el_texto() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let inbound = Arc::new(Mutex::new(Vec::new()));
    let outbound = Arc::new(Mutex::new(Vec::new()));

    let in_srv = inbound.clone();
    let out_srv = outbound.clone();
    let server = thread::spawn(move || -> Result<(), String> {
        let (stream, _) = listener.accept().map_err(|e| e.to_string())?;
        stream
            .set_read_timeout(Some(Duration::from_secs(5)))
            .map_err(|e| e.to_string())?;
        let tcp = TcpTransport::new(stream).map_err(|e| e.to_string())?;
        let rec = Recording {
            inner: tcp,
            inbound: in_srv,
            outbound: out_srv,
        };
        let (mut t, enc) = secure::server_accept(Box::new(rec), &["compression", "encryption"])
            .map_err(|e| e.to_string())?;
        assert!(enc, "el servidor debió negociar cifrado");

        let req = read_one_frame(&mut *t);
        let (ft, flags, payload) = desglose(&req).into_iter().next().unwrap();
        assert_eq!(ft, TYPE_REQUEST);
        assert_eq!(flags & FLAG_ENCRYPTED, 0, "el consumidor ve frames claros");
        assert_eq!(payload, SECRET.as_bytes(), "payload descifrado incorrecto");

        let mut out = vec![0u8; frame::build_size(8)];
        let n = frame::build(TYPE_RESPONSE, 0, b"recibido", &mut out);
        out.truncate(n);
        t.write_all(&out).map_err(|e| e.to_string())?;
        Ok(())
    });

    let stream = std::net::TcpStream::connect(addr).unwrap();
    stream
        .set_read_timeout(Some(Duration::from_secs(5)))
        .unwrap();
    let tcp = TcpTransport::new(stream).unwrap();
    let (mut t, enc) =
        secure::client_connect(Box::new(tcp), &["compression", "encryption"], true).unwrap();
    assert!(enc, "el cliente debió negociar cifrado");

    let mut out = vec![0u8; frame::build_size(SECRET.len())];
    let n = frame::build(TYPE_REQUEST, 0, SECRET.as_bytes(), &mut out);
    out.truncate(n);
    t.write_all(&out).unwrap();

    let resp = read_one_frame(&mut *t);
    let (ft, flags, payload) = desglose(&resp).into_iter().next().unwrap();
    assert_eq!(ft, TYPE_RESPONSE);
    assert_eq!(flags & FLAG_ENCRYPTED, 0);
    assert_eq!(payload, b"recibido");

    server.join().unwrap().unwrap();

    let inb = inbound.lock().unwrap().clone();
    let outb = outbound.lock().unwrap().clone();

    assert!(
        !contiene(&inb, SECRET.as_bytes()),
        "el secreto viajó en claro cliente→servidor"
    );
    assert!(
        !contiene(&outb, SECRET.as_bytes()),
        "el secreto viajó en claro servidor→cliente"
    );

    let frames_in = desglose(&inb);
    assert!(
        frames_in.iter().any(|(ft, _, _)| *ft == frame::TYPE_PROBE),
        "el PROBE debe viajar en claro"
    );
    let request = frames_in
        .iter()
        .find(|(ft, _, _)| *ft == TYPE_REQUEST)
        .expect("no llegó ningún REQUEST al servidor");
    assert_ne!(
        request.1 & FLAG_ENCRYPTED,
        0,
        "el REQUEST debe llevar FLAG_ENCRYPTED en el cable"
    );
}

#[test]
fn sin_negociacion_sigue_en_claro_y_funciona() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let inbound = Arc::new(Mutex::new(Vec::new()));
    let outbound = Arc::new(Mutex::new(Vec::new()));

    let in_srv = inbound.clone();
    let out_srv = outbound.clone();
    let server = thread::spawn(move || -> Result<(), String> {
        let (stream, _) = listener.accept().map_err(|e| e.to_string())?;
        stream
            .set_read_timeout(Some(Duration::from_secs(5)))
            .map_err(|e| e.to_string())?;
        let tcp = TcpTransport::new(stream).map_err(|e| e.to_string())?;
        let rec = Recording {
            inner: tcp,
            inbound: in_srv,
            outbound: out_srv,
        };
        let (mut t, enc) = secure::server_accept(Box::new(rec), &["compression", "encryption"])
            .map_err(|e| e.to_string())?;
        assert!(!enc, "sin oferta del cliente no debe haber cifrado");

        let req = read_one_frame(&mut *t);
        let (ft, _, payload) = desglose(&req).into_iter().next().unwrap();
        assert_eq!(ft, TYPE_REQUEST);
        assert_eq!(payload, SECRET.as_bytes());
        Ok(())
    });

    let stream = std::net::TcpStream::connect(addr).unwrap();
    stream
        .set_read_timeout(Some(Duration::from_secs(5)))
        .unwrap();
    let tcp = TcpTransport::new(stream).unwrap();
    let (mut t, enc) = secure::client_connect(Box::new(tcp), &["compression"], false).unwrap();
    assert!(!enc, "el cliente no pidió cifrado");

    let mut out = vec![0u8; frame::build_size(SECRET.len())];
    let n = frame::build(TYPE_REQUEST, 0, SECRET.as_bytes(), &mut out);
    out.truncate(n);
    t.write_all(&out).unwrap();

    server.join().unwrap().unwrap();

    // En claro de verdad: el secreto aparece tal cual en el cable.
    let inb = inbound.lock().unwrap().clone();
    assert!(
        contiene(&inb, SECRET.as_bytes()),
        "el fallback debería seguir en claro (control negativo del test)"
    );
}

// ── Autenticación mutua Ed25519 ─────────────────────────────────────────────

use base64::Engine;
use ed25519_dalek::{Signer, SigningKey, VerifyingKey};
use lumen::handshake::{transcript_auth, AuthConfig, ProbeAckMsg, ProbeMsg};

fn identidad() -> (SigningKey, VerifyingKey) {
    let sk = SigningKey::generate(&mut rand::rngs::OsRng);
    let vk = sk.verifying_key();
    (sk, vk)
}

fn hexs(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn hex32(s: &str) -> [u8; 32] {
    let mut out = [0u8; 32];
    for i in 0..32 {
        out[i] = u8::from_str_radix(&s[i * 2..i * 2 + 2], 16).unwrap();
    }
    out
}

#[test]
fn auth_e2e_por_tcp() {
    let (server_sk, server_vk) = identidad();
    let (client_sk, client_vk) = identidad();
    let server_auth = AuthConfig::new(server_sk, client_vk);
    let client_auth = AuthConfig::new(client_sk, server_vk);

    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let inbound = Arc::new(Mutex::new(Vec::new()));
    let outbound = Arc::new(Mutex::new(Vec::new()));
    let in_srv = inbound.clone();
    let out_srv = outbound.clone();

    let server = thread::spawn(move || -> Result<(), String> {
        let (stream, _) = listener.accept().map_err(|e| e.to_string())?;
        stream
            .set_read_timeout(Some(Duration::from_secs(5)))
            .map_err(|e| e.to_string())?;
        let tcp = TcpTransport::new(stream).map_err(|e| e.to_string())?;
        let rec = Recording {
            inner: tcp,
            inbound: in_srv,
            outbound: out_srv,
        };
        let mut t = secure::server_accept_authenticated(
            Box::new(rec),
            &["compression"],
            &server_auth,
        )
        .map_err(|e| format!("server auth: {e}"))?;
        assert!(t.is_pqc(), "el servidor debe negociar KEM híbrido");

        let req = read_one_frame(&mut *t);
        let (ft, flags, payload) = desglose(&req).into_iter().next().unwrap();
        assert_eq!(ft, TYPE_REQUEST);
        assert_eq!(flags & FLAG_ENCRYPTED, 0, "el consumidor ve frames claros");
        assert_eq!(payload, SECRET.as_bytes());

        let mut out = vec![0u8; frame::build_size(8)];
        let n = frame::build(TYPE_RESPONSE, 0, b"recibido", &mut out);
        out.truncate(n);
        t.write_all(&out).map_err(|e| e.to_string())?;
        Ok(())
    });

    let stream = std::net::TcpStream::connect(addr).unwrap();
    stream
        .set_read_timeout(Some(Duration::from_secs(5)))
        .unwrap();
    let tcp = TcpTransport::new(stream).unwrap();
    let mut t = secure::client_connect_authenticated(Box::new(tcp), &["compression"], &client_auth)
        .expect("el cliente autenticado debe conectar");
    assert!(t.is_pqc(), "el cliente debe negociar KEM híbrido");

    let mut out = vec![0u8; frame::build_size(SECRET.len())];
    let n = frame::build(TYPE_REQUEST, 0, SECRET.as_bytes(), &mut out);
    out.truncate(n);
    t.write_all(&out).unwrap();

    let resp = read_one_frame(&mut *t);
    let (ft, _, payload) = desglose(&resp).into_iter().next().unwrap();
    assert_eq!(ft, TYPE_RESPONSE);
    assert_eq!(payload, b"recibido");

    server.join().unwrap().unwrap();

    let inb = inbound.lock().unwrap().clone();
    assert!(
        !contiene(&inb, SECRET.as_bytes()),
        "el secreto viajó en claro con auth activa"
    );
    let frames = desglose(&inb);
    let auth_frame = frames
        .iter()
        .find(|(ft, _, _)| *ft == frame::TYPE_AUTH)
        .expect("el cliente debe mandar un AUTH");
    assert_eq!(
        auth_frame.1 & FLAG_ENCRYPTED,
        0,
        "el AUTH viaja en claro (solo clave pública y firma)"
    );
    let request = frames
        .iter()
        .find(|(ft, _, _)| *ft == TYPE_REQUEST)
        .unwrap();
    assert_ne!(request.1 & FLAG_ENCRYPTED, 0);
}

#[test]
fn auth_e2e_ml_dsa_hibrido_por_tcp() {
    use ml_dsa::{Generate, Keypair};

    let (server_sk, server_vk) = identidad();
    let (client_sk, client_vk) = identidad();
    let server_ml_sk = ml_dsa::SigningKey::<ml_dsa::MlDsa65>::generate();
    let server_ml_vk = server_ml_sk.verifying_key();
    let client_ml_sk = ml_dsa::SigningKey::<ml_dsa::MlDsa65>::generate();
    let client_ml_vk = client_ml_sk.verifying_key();

    let server_auth = AuthConfig::new(server_sk, client_vk).con_ml_dsa(server_ml_sk, client_ml_vk);
    let client_auth = AuthConfig::new(client_sk, server_vk).con_ml_dsa(client_ml_sk, server_ml_vk);

    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let inbound = Arc::new(Mutex::new(Vec::new()));
    let outbound = Arc::new(Mutex::new(Vec::new()));
    let in_srv = inbound.clone();
    let out_srv = outbound.clone();

    let server = thread::spawn(move || -> Result<(), String> {
        let (stream, _) = listener.accept().map_err(|e| e.to_string())?;
        stream
            .set_read_timeout(Some(Duration::from_secs(5)))
            .map_err(|e| e.to_string())?;
        let tcp = TcpTransport::new(stream).map_err(|e| e.to_string())?;
        let rec = Recording {
            inner: tcp,
            inbound: in_srv,
            outbound: out_srv,
        };
        let mut t = secure::server_accept_authenticated(
            Box::new(rec),
            &["compression"],
            &server_auth,
        )
        .map_err(|e| format!("server auth ML-DSA: {e}"))?;
        assert!(t.is_pqc(), "el servidor debe negociar KEM híbrido");
        assert!(t.is_auth_pqc(), "el servidor debe autenticar con ML-DSA");

        let req = read_one_frame(&mut *t);
        let (ft, _, payload) = desglose(&req).into_iter().next().unwrap();
        assert_eq!(ft, TYPE_REQUEST);
        assert_eq!(payload, SECRET.as_bytes());

        let mut out = vec![0u8; frame::build_size(8)];
        let n = frame::build(TYPE_RESPONSE, 0, b"recibido", &mut out);
        out.truncate(n);
        t.write_all(&out).map_err(|e| e.to_string())?;
        Ok(())
    });

    let stream = std::net::TcpStream::connect(addr).unwrap();
    stream
        .set_read_timeout(Some(Duration::from_secs(5)))
        .unwrap();
    let tcp = TcpTransport::new(stream).unwrap();
    let mut t = secure::client_connect_authenticated(Box::new(tcp), &["compression"], &client_auth)
        .expect("el cliente ML-DSA debe conectar");
    assert!(t.is_pqc(), "el cliente debe negociar KEM híbrido");
    assert!(t.is_auth_pqc(), "el cliente debe autenticar con ML-DSA");

    let mut out = vec![0u8; frame::build_size(SECRET.len())];
    let n = frame::build(TYPE_REQUEST, 0, SECRET.as_bytes(), &mut out);
    out.truncate(n);
    t.write_all(&out).unwrap();

    let resp = read_one_frame(&mut *t);
    let (ft, _, payload) = desglose(&resp).into_iter().next().unwrap();
    assert_eq!(ft, TYPE_RESPONSE);
    assert_eq!(payload, b"recibido");

    server.join().unwrap().unwrap();
    let inb = inbound.lock().unwrap().clone();
    assert!(!contiene(&inb, SECRET.as_bytes()));
}

#[test]
fn ml_dsa_no_hace_downgrade_si_el_par_no_lo_tiene() {
    use ml_dsa::{Generate, Keypair};

    let (server_sk, server_vk) = identidad();
    let (client_sk, client_vk) = identidad();
    let client_ml_sk = ml_dsa::SigningKey::<ml_dsa::MlDsa65>::generate();
    let client_ml_vk = client_ml_sk.verifying_key();

    // Servidor solo Ed25519; cliente exige ML-DSA.
    let server_auth = AuthConfig::new(server_sk, client_vk);
    let client_auth = AuthConfig::new(client_sk, server_vk).con_ml_dsa(client_ml_sk, client_ml_vk);

    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let server = thread::spawn(move || -> Result<String, String> {
        let (stream, _) = listener.accept().map_err(|e| e.to_string())?;
        stream
            .set_read_timeout(Some(Duration::from_secs(5)))
            .map_err(|e| e.to_string())?;
        let tcp = TcpTransport::new(stream).map_err(|e| e.to_string())?;
        match secure::server_accept_authenticated(Box::new(tcp), &[], &server_auth) {
            Ok(_) => Err("el servidor NO deberia aceptar ML-DSA sin tenerlo".into()),
            Err(e) => Ok(e.to_string()),
        }
    });

    let stream = std::net::TcpStream::connect(addr).unwrap();
    stream
        .set_read_timeout(Some(Duration::from_secs(5)))
        .unwrap();
    let tcp = TcpTransport::new(stream).unwrap();
    let client = secure::client_connect_authenticated(Box::new(tcp), &[], &client_auth);
    assert!(client.is_err(), "el cliente no debe conectar sin ML-DSA en el par");

    let err = server.join().unwrap().unwrap();
    assert!(
        err.contains("ML-DSA"),
        "el servidor debe rechazar por ML-DSA, no por otra cosa: {err}"
    );
}

#[test]
fn multi_peer_acepta_dos_clientes_distintos() {
    let (server_sk, server_vk) = identidad();
    let (c1_sk, c1_vk) = identidad();
    let (c2_sk, c2_vk) = identidad();

    // Un hub con DOS peers autorizados; cada cliente tiene su propia identidad.
    let server_auth = AuthConfig::new(server_sk, c1_vk).add_peer(c2_vk, None);

    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();

    let server = thread::spawn(move || -> Result<(), String> {
        for esperado in [b"uno".as_slice(), b"dos".as_slice()] {
            let (stream, _) = listener.accept().map_err(|e| e.to_string())?;
            stream
                .set_read_timeout(Some(Duration::from_secs(5)))
                .map_err(|e| e.to_string())?;
            let tcp = TcpTransport::new(stream).map_err(|e| e.to_string())?;
            let mut t = secure::server_accept_authenticated(Box::new(tcp), &[], &server_auth)
                .map_err(|e| format!("server multi-peer: {e}"))?;
            let req = read_one_frame(&mut *t);
            let (ft, _, payload) = desglose(&req).into_iter().next().unwrap();
            assert_eq!(ft, TYPE_REQUEST);
            assert_eq!(payload, esperado);

            let mut out = vec![0u8; frame::build_size(2)];
            let n = frame::build(TYPE_RESPONSE, 0, b"ok", &mut out);
            out.truncate(n);
            t.write_all(&out).map_err(|e| e.to_string())?;
        }
        Ok(())
    });

    for (sk, msg) in [(c1_sk, b"uno".as_slice()), (c2_sk, b"dos".as_slice())] {
        let stream = std::net::TcpStream::connect(addr).unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(5)))
            .unwrap();
        let tcp = TcpTransport::new(stream).unwrap();
        let ca = AuthConfig::new(sk, server_vk);
        let mut t = secure::client_connect_authenticated(Box::new(tcp), &[], &ca)
            .expect("cliente multi-peer debe conectar");
        let mut out = vec![0u8; frame::build_size(msg.len())];
        let n = frame::build(TYPE_REQUEST, 0, msg, &mut out);
        out.truncate(n);
        t.write_all(&out).unwrap();
        let resp = read_one_frame(&mut *t);
        let (ft, _, payload) = desglose(&resp).into_iter().next().unwrap();
        assert_eq!(ft, TYPE_RESPONSE);
        assert_eq!(payload, b"ok");
    }

    server.join().unwrap().unwrap();
}

#[test]
fn auth_rechaza_identidad_de_servidor_equivocada() {
    let (server_sk, _server_vk) = identidad();
    let (client_sk, client_vk) = identidad();
    let (_otro_sk, otro_vk) = identidad();

    let server_auth = AuthConfig::new(server_sk, client_vk);
    // El cliente espera OTRA identidad de servidor.
    let client_auth = AuthConfig::new(client_sk, otro_vk);

    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let server = thread::spawn(move || -> Result<(), String> {
        let (stream, _) = listener.accept().map_err(|e| e.to_string())?;
        stream
            .set_read_timeout(Some(Duration::from_secs(3)))
            .map_err(|e| e.to_string())?;
        let tcp = TcpTransport::new(stream).map_err(|e| e.to_string())?;
        // Enviará el ACK y se quedará esperando un AUTH que nunca llega.
        secure::server_accept_authenticated(Box::new(tcp), &[], &server_auth)
            .map(|_| ())
            .map_err(|e| e.to_string())
    });

    let stream = std::net::TcpStream::connect(addr).unwrap();
    stream
        .set_read_timeout(Some(Duration::from_secs(3)))
        .unwrap();
    let tcp = TcpTransport::new(stream).unwrap();
    let err = match secure::client_connect_authenticated(Box::new(tcp), &[], &client_auth) {
        Ok(_) => panic!("no debe aceptar un servidor con otra identidad"),
        Err(e) => e,
    };
    assert_eq!(err.kind(), io::ErrorKind::PermissionDenied);
    assert!(err.to_string().contains("identidad del servidor"));

    // El servidor termina con EOF al cerrar el cliente: no importa el detalle.
    let _ = server.join().unwrap();
}

#[test]
fn auth_rechaza_firma_del_servidor_falsa() {
    let (_server_sk, server_vk) = identidad(); // identidad que el cliente espera
    let (client_sk, _client_vk) = identidad();
    let (impostor_sk, _impostor_vk) = identidad();
    let client_auth = AuthConfig::new(client_sk, server_vk);

    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let server = thread::spawn(move || -> Result<(), String> {
        let (stream, _) = listener.accept().map_err(|e| e.to_string())?;
        stream
            .set_read_timeout(Some(Duration::from_secs(3)))
            .map_err(|e| e.to_string())?;
        let mut tcp = TcpTransport::new(stream).map_err(|e| e.to_string())?;

        let probe_buf = read_one_frame(&mut tcp);
        let probe: ProbeMsg = match frame::parse(&probe_buf) {
            frame::ParseResult::Complete { frame, .. } => serde_json::from_slice(frame.payload)
                .map_err(|e| e.to_string())?,
            _ => return Err("PROBE malformado".into()),
        };
        let client_eph_b64 = probe.pk.ok_or("PROBE sin pk")?;
        let client_eph_v = base64::engine::general_purpose::STANDARD
            .decode(&client_eph_b64)
            .map_err(|e| e.to_string())?;
        let client_eph: [u8; 32] = client_eph_v.try_into().map_err(|_| "pk mala")?;
        let client_id = hex32(&probe.id_pk.ok_or("PROBE sin id_pk")?);

        let server_eph = lumen::crypto::Keypair::generate();
        let transcript = transcript_auth(
            &client_eph,
            server_eph.public.as_bytes(),
            &client_id,
            &server_vk.to_bytes(),
        );
        // Firma con una clave distinta, pero anuncia la identidad esperada.
        let sig = impostor_sk.sign(&transcript);
        let ack = ProbeAckMsg {
            v: 1,
            caps: vec!["encryption".into(), "auth".into()],
            pk: Some(
                base64::engine::general_purpose::STANDARD
                    .encode(server_eph.public.as_bytes()),
            ),
            id_pk: Some(hexs(&server_vk.to_bytes())),
            sig: Some(hexs(&sig.to_bytes())),
            kem_ct: None,
            id_pk_ml_dsa: None,
            sig_ml_dsa: None,
        };
        let json = serde_json::to_vec(&ack).map_err(|e| e.to_string())?;
        let mut buf = vec![0u8; frame::build_size(json.len())];
        let n = frame::build(frame::TYPE_PROBE_ACK, 0, &json, &mut buf);
        tcp.write_all(&buf[..n]).map_err(|e| e.to_string())?;
        tcp.flush().map_err(|e| e.to_string())?;
        Ok(())
    });

    let stream = std::net::TcpStream::connect(addr).unwrap();
    stream
        .set_read_timeout(Some(Duration::from_secs(3)))
        .unwrap();
    let tcp = TcpTransport::new(stream).unwrap();
    let err = match secure::client_connect_authenticated(Box::new(tcp), &[], &client_auth) {
        Ok(_) => panic!("una firma falsa no puede pasar"),
        Err(e) => e,
    };
    assert!(err.to_string().contains("firma del servidor"));

    server.join().unwrap().unwrap();
}

#[test]
fn auth_rechaza_cliente_no_autorizado() {
    let (server_sk, server_vk) = identidad();
    let (_esperado_sk, esperado_vk) = identidad();
    let (otro_sk, _otro_vk) = identidad();

    // El servidor espera al cliente "esperado", pero se conecta "otro".
    let server_auth = AuthConfig::new(server_sk, esperado_vk);
    let client_auth = AuthConfig::new(otro_sk, server_vk);

    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let server = thread::spawn(move || -> Result<(), String> {
        let (stream, _) = listener.accept().map_err(|e| e.to_string())?;
        stream
            .set_read_timeout(Some(Duration::from_secs(3)))
            .map_err(|e| e.to_string())?;
        let tcp = TcpTransport::new(stream).map_err(|e| e.to_string())?;
        // Rechaza en el PROBE: el id del cliente no es el esperado.
        secure::server_accept_authenticated(Box::new(tcp), &[], &server_auth)
            .map(|_| ())
            .map_err(|e| e.to_string())
    });

    let stream = std::net::TcpStream::connect(addr).unwrap();
    stream
        .set_read_timeout(Some(Duration::from_secs(3)))
        .unwrap();
    let tcp = TcpTransport::new(stream).unwrap();
    let res = secure::client_connect_authenticated(Box::new(tcp), &[], &client_auth);
    // El servidor corta antes del ACK: el cliente ve EOF, no PermissionDenied.
    assert!(res.is_err(), "el cliente no debe quedar conectado");

    let server_err = server.join().unwrap().unwrap_err();
    assert!(
        server_err.contains("identidad del cliente"),
        "el servidor debe rechazar por identidad: {server_err}"
    );
}

#[test]
fn auth_falla_si_el_par_no_lo_soporta() {
    let (_server_sk, server_vk) = identidad();
    let (client_sk, _client_vk) = identidad();
    let client_auth = AuthConfig::new(client_sk, server_vk);

    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let server = thread::spawn(move || -> Result<(), String> {
        let (stream, _) = listener.accept().map_err(|e| e.to_string())?;
        stream
            .set_read_timeout(Some(Duration::from_secs(3)))
            .map_err(|e| e.to_string())?;
        let tcp = TcpTransport::new(stream).map_err(|e| e.to_string())?;
        // Servidor solo oportunista: no ofrece auth.
        let _ = secure::server_accept(Box::new(tcp), &["compression"])
            .map_err(|e| e.to_string())?;
        Ok(())
    });

    let stream = std::net::TcpStream::connect(addr).unwrap();
    stream
        .set_read_timeout(Some(Duration::from_secs(3)))
        .unwrap();
    let tcp = TcpTransport::new(stream).unwrap();
    let err = match secure::client_connect_authenticated(Box::new(tcp), &[], &client_auth) {
        Ok(_) => panic!("sin auth en el par, no debe degradar"),
        Err(e) => e,
    };
    assert_eq!(err.kind(), io::ErrorKind::PermissionDenied);
    assert!(err.to_string().contains("no soporta auth"));

    server.join().unwrap().unwrap();
}
