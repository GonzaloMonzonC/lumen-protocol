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
