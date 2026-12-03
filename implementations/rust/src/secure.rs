//! LUMEN Secure Transport — cifrado de trama cableado en la capa `Transport`.
//!
//! Envuelve cualquier [`Transport`] y cifra/descifra **frames LUMEN completos**
//! usando [`crate::crypto::Cipher`] (X25519 + ChaCha20-Poly1305 + HKDF-SHA256).
//!
//! ## Qué garantiza
//!
//! - Confidencialidad e integridad del payload de cada frame (AEAD).
//! - El tipo de frame y los flags (excepto `FLAG_ENCRYPTED`) van como AAD:
//!   no se pueden alterar sin que falle la autenticación.
//! - Ventana anti-replay de 64 nonces por dirección (la del `Cipher`).
//!
//! ## Qué NO hace (importante)
//!
//! - **No autentica al par.** El intercambio X25519 es oportunista: un
//!   atacante activo puede completar dos handshakes independientes (MITM).
//!   Para autenticar hace falta fijar la clave del par, correr sobre TLS o
//!   firmar el transcript con la identidad Ed25519 (siguiente fase).
//! - Solo cifra los frames posteriores al handshake PROBE/PROBE_ACK. El PROBE
//!   y el PROBE_ACK viajan en claro (solo llevan claves públicas).
//! - No sustituye a TLS: es una capa de aplicación, pensada para dar
//!   confidencialidad extremo a extremo cuando el frame atraviesa un relay
//!   que termina TLS.
//!
//! ## Estado
//!
//! Experimental y **opt-in**. No está cableado en ningún servidor de
//! producción todavía: se activa llamando a [`client_connect`] /
//! [`server_accept`]. Sin esa llamada, nada cambia.
//!
//! ## Contrato de escritura
//!
//! Cada `write_all` debe llevar **exactamente un frame LUMEN completo**
//! (es lo que hace todo el código del crate: `frame::build` + `write_all`).
//! Si el buffer no contiene un frame completo, se devuelve error en vez de
//! partir el frame en trozos.

use std::io;

use crate::crypto::Cipher;
use crate::frame;
use crate::handshake;
use crate::transport::Transport;

/// Transporte que cifra y descifra frames LUMEN sobre otro transporte.
///
/// El transporte interno puede ser TCP, Unix socket, stdio o cualquier otro
/// que implemente [`Transport`]. El cifrado es por frame: el frame que ve el
/// consumidor es un frame LUMEN normal (sin `FLAG_ENCRYPTED`); el que viaja
/// por el cable lleva `FLAG_ENCRYPTED` y el payload cifrado.
pub struct SecureTransport {
    inner: Box<dyn Transport>,
    cipher: Cipher,
    /// Frame descifrado pendiente de servir al llamador.
    read_buf: Vec<u8>,
    read_pos: usize,
    /// ¿Se negoció KEM híbrido X25519 + ML-KEM-768?
    pqc: bool,
    /// ¿Se autenticó también con ML-DSA-65?
    auth_pqc: bool,
}

impl SecureTransport {
    /// Envuelve `inner` con un cifrado ya negociado.
    pub fn new(inner: Box<dyn Transport>, cipher: Cipher) -> Self {
        Self {
            inner,
            cipher,
            read_buf: Vec::new(),
            read_pos: 0,
            pqc: false,
            auth_pqc: false,
        }
    }

    /// Marca el canal como post-cuántico (informativo para logs y tests).
    pub fn with_pqc(mut self, pqc: bool) -> Self {
        self.pqc = pqc;
        self
    }

    /// Marca la autenticación como post-cuántica (ML-DSA-65).
    pub fn with_auth_pqc(mut self, auth_pqc: bool) -> Self {
        self.auth_pqc = auth_pqc;
        self
    }

    /// Devuelve el transporte interno (pierde el estado de cifrado).
    pub fn into_inner(self) -> Box<dyn Transport> {
        self.inner
    }

    /// Lee un frame completo del cable, lo descifra y lo devuelve como frame
    /// claro (sin `FLAG_ENCRYPTED`) listo para el parser normal.
    fn read_plaintext_frame(&mut self) -> io::Result<Vec<u8>> {
        let raw = handshake::read_frame(&mut *self.inner)?;
        let (frame_type, flags, payload) = match frame::parse(&raw) {
            frame::ParseResult::Complete { frame, consumed } if consumed == raw.len() => {
                (frame.frame_type, frame.flags, frame.payload.to_vec())
            }
            _ => {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "secure transport: frame malformado o con bytes de sobra",
                ))
            }
        };

        if flags & frame::FLAG_ENCRYPTED == 0 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "secure transport: frame sin cifrar en un canal cifrado",
            ));
        }

        // El AAD se construyó con los flags originales, SIN el bit ENCRYPTED.
        let clear_flags = flags & !frame::FLAG_ENCRYPTED;
        let plaintext = self
            .cipher
            .decrypt(frame_type, clear_flags, &payload)
            .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e.to_string()))?;

        let mut out = vec![0u8; frame::build_size(plaintext.len())];
        frame::build(frame_type, clear_flags, &plaintext, &mut out);
        Ok(out)
    }
}

impl Transport for SecureTransport {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if self.read_pos >= self.read_buf.len() {
            self.read_buf = self.read_plaintext_frame()?;
            self.read_pos = 0;
        }
        let remaining = &self.read_buf[self.read_pos..];
        let n = remaining.len().min(buf.len());
        buf[..n].copy_from_slice(&remaining[..n]);
        self.read_pos += n;
        Ok(n)
    }

    fn write_all(&mut self, buf: &[u8]) -> io::Result<()> {
        let (frame_type, flags, payload) = match frame::parse(buf) {
            frame::ParseResult::Complete { frame, consumed } if consumed == buf.len() => {
                (frame.frame_type, frame.flags, frame.payload)
            }
            _ => {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "secure transport: write_all espera exactamente un frame LUMEN completo",
                ))
            }
        };

        let clear_flags = flags & !frame::FLAG_ENCRYPTED;
        let encrypted = self.cipher.encrypt(frame_type, clear_flags, payload);
        let mut out = vec![0u8; frame::build_size(encrypted.len())];
        frame::build(
            frame_type,
            clear_flags | frame::FLAG_ENCRYPTED,
            &encrypted,
            &mut out,
        );
        self.inner.write_all(&out)?;
        self.inner.flush()
    }

    fn flush(&mut self) -> io::Result<()> {
        self.inner.flush()
    }

    fn is_pqc(&self) -> bool {
        self.pqc
    }

    fn is_auth_pqc(&self) -> bool {
        self.auth_pqc
    }
}

// ── Handshake + envoltura ───────────────────────────────────────────────────

/// Cliente: hace PROBE/PROBE_ACK y devuelve el transporte ya envuelto.
///
/// - `Ok((transporte, true))` si el servidor aceptó cifrado.
/// - `Ok((transporte, false))` si no lo aceptó: se sigue en claro (fallback,
///   el mismo comportamiento que antes de cablear esto).
///
/// No rompe a un servidor antiguo: si no soporta `encryption`, el PROBE_ACK
/// llega sin `pk` y se devuelve el transporte original sin tocar.
pub fn client_connect(
    transport: Box<dyn Transport>,
    capabilities: &[&str],
    enable_encryption: bool,
) -> io::Result<(Box<dyn Transport>, bool)> {
    let mut inner = transport;
    let handshake =
        handshake::client_encrypted_handshake(&mut *inner, capabilities, enable_encryption)?;
    match handshake {
        Some(h) => Ok((
            Box::new(SecureTransport::new(inner, h.cipher).with_pqc(h.pqc).with_auth_pqc(h.ml_dsa)),
            true,
        )),
        None => Ok((inner, false)),
    }
}

/// Servidor: lee el PROBE, escribe el PROBE_ACK en claro y devuelve el
/// transporte ya envuelto (si se negoció cifrado).
///
/// El ACK se escribe **antes** de envolver, porque el cliente todavía no
/// tiene claves cuando lo lee.
pub fn server_accept(
    mut transport: Box<dyn Transport>,
    capabilities: &[&str],
) -> io::Result<(Box<dyn Transport>, bool)> {
    let (handshake, ack) = handshake::server_encrypted_handshake(&mut *transport, capabilities)?;
    transport.write_all(&ack)?;
    transport.flush()?;
    match handshake {
        Some(h) => Ok((
            Box::new(SecureTransport::new(transport, h.cipher).with_pqc(h.pqc).with_auth_pqc(h.ml_dsa)),
            true,
        )),
        None => Ok((transport, false)),
    }
}

// ── Autenticación mutua (Ed25519) ───────────────────────────────────────────

/// Cliente: handshake cifrado **autenticado** con Ed25519.
///
/// Verifica la identidad y la firma del servidor sobre el transcript; si el
/// par no soporta `auth`, falla (no degrada a cifrado oportunista).
pub fn client_connect_authenticated(
    transport: Box<dyn Transport>,
    capabilities: &[&str],
    auth: &crate::handshake::AuthConfig,
) -> io::Result<Box<dyn Transport>> {
    let mut inner = transport;
    let hs = handshake::client_authenticated_handshake(&mut *inner, capabilities, auth)?;
    Ok(Box::new(
        SecureTransport::new(inner, hs.cipher)
            .with_pqc(hs.pqc)
            .with_auth_pqc(hs.ml_dsa),
    ))
}

/// Servidor: handshake cifrado **autenticado** con Ed25519.
///
/// Exige que el cliente sea la identidad esperada y que firme el transcript.
pub fn server_accept_authenticated(
    mut transport: Box<dyn Transport>,
    capabilities: &[&str],
    auth: &crate::handshake::AuthConfig,
) -> io::Result<Box<dyn Transport>> {
    let (hs, ack) =
        handshake::server_authenticated_handshake(&mut *transport, capabilities, auth)?;
    transport.write_all(&ack)?;
    transport.flush()?;
    handshake::verify_client_auth(&mut *transport, &hs, &auth.peer_public)?;
    Ok(Box::new(
        SecureTransport::new(transport, hs.cipher)
            .with_pqc(hs.pqc)
            .with_auth_pqc(hs.ml_dsa),
    ))
}

// ── Tests unitarios ─────────────────────────────────────────────────────────

#[cfg(test)]
mod tests {
    use super::*;
    use crate::crypto::{Keypair, Role};
    use crate::frame::{self, TYPE_REQUEST};

    /// Transporte en memoria: sirve para probar el wrapper sin red.
    struct MemTransport {
        input: Vec<u8>,
        pos: usize,
        #[allow(dead_code)]
        output: Vec<u8>,
    }

    impl MemTransport {
        fn with_input(input: Vec<u8>) -> Self {
            Self {
                input,
                pos: 0,
                output: Vec::new(),
            }
        }
    }

    impl Transport for MemTransport {
        fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
            if self.pos >= self.input.len() {
                return Ok(0);
            }
            let n = (self.input.len() - self.pos).min(buf.len());
            buf[..n].copy_from_slice(&self.input[self.pos..self.pos + n]);
            self.pos += n;
            Ok(n)
        }

        fn write_all(&mut self, buf: &[u8]) -> io::Result<()> {
            self.output.extend_from_slice(buf);
            Ok(())
        }

        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    fn cipher_pair() -> (Cipher, Cipher) {
        let a = Keypair::generate();
        let b = Keypair::generate();
        let shared = a.derive_shared_secret(&b.public).unwrap();
        (
            Cipher::new(&shared, Role::Initiator),
            Cipher::new(&shared, Role::Responder),
        )
    }

    fn encrypted_frame(cipher: &mut Cipher, plaintext: &[u8]) -> Vec<u8> {
        let payload = cipher.encrypt(TYPE_REQUEST, 0, plaintext);
        let mut out = vec![0u8; frame::build_size(payload.len())];
        let n = frame::build(TYPE_REQUEST, frame::FLAG_ENCRYPTED, &payload, &mut out);
        out.truncate(n);
        out
    }

    #[test]
    fn decrypts_a_valid_encrypted_frame() {
        let (mut initiator, responder) = cipher_pair();
        let wire = encrypted_frame(&mut initiator, b"hola cifrado");
        let mem = MemTransport::with_input(wire);
        let mut secure = SecureTransport::new(Box::new(mem), responder);

        let mut buf = Vec::new();
        let mut tmp = [0u8; 256];
        loop {
            let n = secure.read(&mut tmp).unwrap();
            assert!(n > 0, "EOF antes de completar el frame");
            buf.extend_from_slice(&tmp[..n]);
            if let frame::ParseResult::Complete { frame, consumed } = frame::parse(&buf) {
                assert_eq!(consumed, buf.len());
                assert_eq!(frame.flags & frame::FLAG_ENCRYPTED, 0);
                assert_eq!(frame.payload, b"hola cifrado");
                break;
            }
        }
    }

    #[test]
    fn rejects_unencrypted_frame_on_encrypted_channel() {
        let (_initiator, responder) = cipher_pair();
        let mut plain = vec![0u8; frame::build_size(4)];
        let n = frame::build(TYPE_REQUEST, 0, b"hola", &mut plain);
        plain.truncate(n);

        let mem = MemTransport::with_input(plain);
        let mut secure = SecureTransport::new(Box::new(mem), responder);
        let mut buf = [0u8; 64];
        let err = secure.read(&mut buf).unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::InvalidData);
        assert!(err.to_string().contains("sin cifrar"));
    }

    #[test]
    fn tampered_ciphertext_is_rejected() {
        let (mut initiator, responder) = cipher_pair();
        let mut wire = encrypted_frame(&mut initiator, b"no me toques");
        // El último byte es parte del tag Poly1305: cambiarlo invalida el AEAD.
        let last = wire.len() - 1;
        wire[last] ^= 0xFF;

        let mem = MemTransport::with_input(wire);
        let mut secure = SecureTransport::new(Box::new(mem), responder);
        let mut buf = [0u8; 64];
        let err = secure.read(&mut buf).unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::InvalidData);
        assert!(err.to_string().contains("authentication failed"));
    }

    #[test]
    fn write_all_rejects_partial_frames() {
        let (_initiator, responder) = cipher_pair();
        let mem = MemTransport::with_input(Vec::new());
        let mut secure = SecureTransport::new(Box::new(mem), responder);
        let err = secure.write_all(b"no soy un frame").unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::InvalidData);
    }
}
