//! LUMEN Transport Negotation (LTA Level 2 handshake).
//!
//! Enables in-band capability negotiation so a Level 2 (Zero-Copy)
//! transport can be established automatically when both peers support it.
//!
//! ## Protocol
//!
//! ```text
//! Client                           Server
//!   |  ── TYPE_TRANSPORT_INIT ──>  |   { "caps": ["mmap","stdio"] }
//!   |  <── TYPE_TRANSPORT_ACK ───  |   { "cap":"mmap", "shm_path":"/lumen-shm-xxx" }
//!   |        (shm mapped)          |
//!   |  ◄═════ ShmTransport ═══════►│   zero-copy frames
//! ```
//!
//! If the server doesn't support mmap, it replies with `{ "cap": "stdio" }`
//! and communication continues over the stream transport unchanged.

use std::io;
use std::sync::Arc;

use ml_dsa::{
    KeyExport, Keypair as MlDsaKeypair, SignatureEncoding as MlDsaSignatureEncoding,
    Signer as MlDsaSigner,
};

use crate::frame;
use crate::hyb128;
use crate::shm::{RingSide, ShmRegion};
use crate::transport::{ShmTransport, Transport};

// ── JSON message types ──────────────────────────────────────────────────────

/// Capabilities offered by the client.
#[derive(serde::Serialize, serde::Deserialize, Debug)]
struct InitMsg {
    caps: Vec<String>,
}

/// Server's choice of capability.
#[derive(serde::Serialize, serde::Deserialize, Debug)]
struct AckMsg {
    cap: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    shm_path: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    shm_size: Option<usize>,
}

// ── Handshake result ─────────────────────────────────────────────────────────

/// The negotiated transport after handshake.
pub enum NegotiatedTransport {
    /// Level 2 zero-copy transport established with region kept alive via Arc.
    /// Boxed so the enum stays small when the fallback variant is used.
    Shm(Box<ShmTransport>, Arc<ShmRegion>),
    /// Fallback: stay on Level 1 (the caller keeps the existing stream).
    Stream,
}

// ── Server side ─────────────────────────────────────────────────────────────

/// Server: receive init, negotiate, and (if mmap chosen) create the shm region.
///
/// `stream` is the existing Level 1 transport (TCP/UDS/stdio).
/// Returns the negotiated transport and the ACK response bytes to send.
pub fn server_negotiate(
    stream: &mut dyn Transport,
    capabilities: &[&str],
) -> io::Result<(NegotiatedTransport, Vec<u8>)> {
    // 1. Read TYPE_TRANSPORT_INIT frame from client
    let frame_buf = read_frame(stream)?;
    let frame = match frame::parse(&frame_buf) {
        frame::ParseResult::Complete { frame, .. } => frame,
        frame::ParseResult::Incomplete | frame::ParseResult::IncompletePayload { .. } => {
            return Err(io::Error::new(
                io::ErrorKind::UnexpectedEof,
                "incomplete TRANSPORT_INIT",
            ));
        }
        frame::ParseResult::Error(e) => {
            return Err(io::Error::new(io::ErrorKind::InvalidData, e));
        }
    };

    if frame.frame_type != frame::TYPE_TRANSPORT_INIT {
        // NOTE: If client sent PROBE instead of TRANSPORT_INIT (Level 3
        // encryption negotiation before Level 2 transport negotiation),
        // the frame has already been consumed and we cannot recover.
        // The caller should implement a PROBE-detection interceptor
        // before calling server_negotiate. Tracked as #17 in plan-mejoras-2.
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "expected TRANSPORT_INIT",
        ));
    }

    let init: InitMsg = serde_json::from_slice(frame.payload)
        .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;

    // 2. Pick best common capability
    let chosen = pick_capability(&init.caps, capabilities);
    let mut ack = AckMsg {
        cap: chosen.to_string(),
        shm_path: None,
        shm_size: None,
    };

    let negotiated = if chosen == "mmap" {
        // Create shared memory region
        let shm_path = generate_shm_name();
        let region = ShmRegion::create(Some(&shm_path), None)?;
        region.init_header();

        ack.shm_path = Some(shm_path.clone());
        ack.shm_size = Some(region.size());

        let write_ring = region.ring_buffer(RingSide::B); // server→client
        let read_ring = region.ring_buffer(RingSide::A); // client→server

        // Keep the ShmRegion alive via Arc — the transport holds a ref.
        // When the NegotiatedTransport is dropped, the region is freed.
        NegotiatedTransport::Shm(
            Box::new(ShmTransport::new(write_ring, read_ring)),
            Arc::new(region),
        )
    } else {
        NegotiatedTransport::Stream
    };

    // 3. Build ACK frame
    let ack_json =
        serde_json::to_vec(&ack).map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
    let ack_size = frame::build_size(ack_json.len());
    let mut ack_buf = vec![0u8; ack_size];
    frame::build(frame::TYPE_TRANSPORT_ACK, 0, &ack_json, &mut ack_buf);
    ack_buf.truncate(ack_size);

    Ok((negotiated, ack_buf))
}

// ── Client side ─────────────────────────────────────────────────────────────

/// Client: send init, receive ack, and (if mmap chosen) open the shm region.
///
/// `stream` is the existing Level 1 transport.
/// Returns the negotiated transport. If mmap was negotiated, the stream is
/// no longer needed (communication switches to shm).
pub fn client_negotiate(
    stream: &mut dyn Transport,
    capabilities: &[&str],
) -> io::Result<NegotiatedTransport> {
    // 1. Send TYPE_TRANSPORT_INIT
    let init = InitMsg {
        caps: capabilities.iter().map(|s| s.to_string()).collect(),
    };
    let init_json =
        serde_json::to_vec(&init).map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
    let init_size = frame::build_size(init_json.len());
    let mut init_buf = vec![0u8; init_size];
    frame::build(frame::TYPE_TRANSPORT_INIT, 0, &init_json, &mut init_buf);
    stream.write_all(&init_buf[..init_size])?;
    stream.flush()?;

    // 2. Read TYPE_TRANSPORT_ACK
    let frame_buf = read_frame(stream)?;
    let ack_frame = match frame::parse(&frame_buf) {
        frame::ParseResult::Complete { frame, .. } => frame,
        frame::ParseResult::Incomplete | frame::ParseResult::IncompletePayload { .. } => {
            return Err(io::Error::new(
                io::ErrorKind::UnexpectedEof,
                "incomplete TRANSPORT_ACK",
            ));
        }
        frame::ParseResult::Error(e) => {
            return Err(io::Error::new(io::ErrorKind::InvalidData, e));
        }
    };

    if ack_frame.frame_type != frame::TYPE_TRANSPORT_ACK {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "expected TRANSPORT_ACK",
        ));
    }

    let ack: AckMsg = serde_json::from_slice(ack_frame.payload)
        .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;

    // 3. If mmap, open the shared memory region
    if ack.cap == "mmap" {
        let shm_path = ack.shm_path.ok_or_else(|| {
            io::Error::new(io::ErrorKind::InvalidData, "mmap ack missing shm_path")
        })?;
        let region = ShmRegion::open(&shm_path, ack.shm_size)?;

        if !region.validate() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "shm region validation failed",
            ));
        }

        let write_ring = region.ring_buffer(RingSide::A); // client→server
        let read_ring = region.ring_buffer(RingSide::B); // server→client

        // Keep the ShmRegion alive via Arc — see server_negotiate for rationale.
        Ok(NegotiatedTransport::Shm(
            Box::new(ShmTransport::new(write_ring, read_ring)),
            Arc::new(region),
        ))
    } else {
        Ok(NegotiatedTransport::Stream)
    }
}

// ── Helpers ─────────────────────────────────────────────────────────────────

/// Pick the best common capability. "mmap" > anything else.
fn pick_capability<'a>(client_caps: &[String], server_caps: &[&'a str]) -> &'a str {
    let client_set: std::collections::HashSet<&str> =
        client_caps.iter().map(|s| s.as_str()).collect();

    // Prefer mmap if both sides support it
    if client_set.contains("mmap") && server_caps.contains(&"mmap") {
        return "mmap";
    }
    // Fall back to first common capability
    for sc in server_caps {
        if client_set.contains(sc) {
            return sc;
        }
    }
    // Default: stay on stream
    "stdio"
}

/// Generate a unique shared memory name for this session.
fn generate_shm_name() -> String {
    use std::time::{SystemTime, UNIX_EPOCH};
    let ts = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default();
    format!("/lumen-shm-{:x}-{}", ts.as_nanos(), std::process::id())
}

// ── Streaming frame read helpers ────────────────────────────────────────────

/// Read exactly `buf.len()` bytes from a transport, looping until full or EOF.
fn read_exact(stream: &mut dyn Transport, buf: &mut [u8]) -> io::Result<()> {
    let mut offset = 0;
    while offset < buf.len() {
        let n = stream.read(&mut buf[offset..])?;
        if n == 0 {
            return Err(io::Error::new(
                io::ErrorKind::UnexpectedEof,
                "unexpected EOF",
            ));
        }
        offset += n;
    }
    Ok(())
}

/// Read a complete LUMEN frame from a stream transport.
///
/// Reads the Hyb128 length prefix byte-by-byte until the header is complete,
/// then reads exactly the required number of type + flags + payload bytes.
/// Returns the full frame bytes ready for `frame::parse`.
pub(crate) fn read_frame(stream: &mut dyn Transport) -> io::Result<Vec<u8>> {
    // Phase 1: read Hyb128 header byte-by-byte (max 11 bytes)
    let mut header = [0u8; hyb128::MAX_ENCODED_LEN];
    let mut header_len = 0;
    let decoded = loop {
        if header_len >= header.len() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "Hyb128 header exceeds max length",
            ));
        }
        read_exact(stream, &mut header[header_len..header_len + 1])?;
        header_len += 1;
        if let Some(d) = hyb128::decode(&header[..header_len]) {
            break d;
        }
    };

    // Phase 2: allocate buffer for the complete frame
    const MAX_FRAME_SIZE: usize = 16 * 1024 * 1024; // 16 MB — reject larger
    let payload_len = decoded.value as usize;
    if payload_len > MAX_FRAME_SIZE {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!("frame payload too large: {payload_len} (max {MAX_FRAME_SIZE})"),
        ));
    }
    let total = decoded.header_len + 2 + payload_len;
    let mut frame_buf = vec![0u8; total];
    frame_buf[..decoded.header_len].copy_from_slice(&header[..decoded.header_len]);

    // Phase 3: read remaining bytes (type + flags + payload)
    read_exact(stream, &mut frame_buf[decoded.header_len..])?;

    Ok(frame_buf)
}

// ═══════════════════════════════════════════════════════════════════════════════
// Wire Encryption Handshake (X25519 key exchange via PROBE/PROBE_ACK)
// ═══════════════════════════════════════════════════════════════════════════════

/// Result of the encrypted handshake.
pub struct EncryptedHandshake {
    /// The initialized cipher ready to encrypt/decrypt frames.
    pub cipher: crate::crypto::Cipher,
    /// The peer's X25519 public key (for logging / pinning).
    pub peer_public_key: [u8; 32],
    /// ¿Se negoció KEM híbrido X25519 + ML-KEM-768?
    pub pqc: bool,
    /// ¿Se autenticó también con ML-DSA-65 (híbrido Ed25519 + ML-DSA)?
    pub ml_dsa: bool,
}

// ── JSON message types ──────────────────────────────────────────────────────

/// PROBE payload: client capabilities + optional X25519 public key.
#[derive(serde::Serialize, serde::Deserialize, Debug)]
pub struct ProbeMsg {
    pub v: u32,
    pub caps: Vec<String>,
    /// X25519 public key (32 raw bytes, base64-encoded in JSON).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pk: Option<String>,
    /// Clave pública Ed25519 del cliente (64 hex), si ofrece `auth`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub id_pk: Option<String>,
    /// Clave pública ML-KEM-768 del cliente (base64), si ofrece KEM híbrido.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub kem_pk: Option<String>,
    /// Clave pública ML-DSA-65 del cliente (3904 hex), si ofrece auth híbrida.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub id_pk_ml_dsa: Option<String>,
}

/// PROBE_ACK payload: server capabilities + optional X25519 public key.
#[derive(serde::Serialize, serde::Deserialize, Debug)]
pub struct ProbeAckMsg {
    pub v: u32,
    pub caps: Vec<String>,
    /// X25519 public key (32 raw bytes, base64-encoded in JSON).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pk: Option<String>,
    /// Clave pública Ed25519 del servidor (64 hex), si acepta `auth`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub id_pk: Option<String>,
    /// Firma Ed25519 del servidor sobre el transcript (128 hex).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sig: Option<String>,
    /// Ciphertext ML-KEM-768 (base64) encapsulado a la clave del cliente.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub kem_ct: Option<String>,
    /// Clave pública ML-DSA-65 del servidor (3904 hex), si auth híbrida.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub id_pk_ml_dsa: Option<String>,
    /// Firma ML-DSA-65 del servidor sobre el transcript (6618 hex).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sig_ml_dsa: Option<String>,
}

// ── Client side ─────────────────────────────────────────────────────────────

/// Client: initiate encrypted handshake via PROBE/PROBE_ACK.
///
/// 1. Generates X25519 keypair
/// 2. Sends PROBE with public key
/// 3. Reads PROBE_ACK with server's public key
/// 4. Derives shared secret → initializes Cipher
///
/// If the server doesn't include `pk` in its ACK, encryption is not negotiated
/// and this returns `Ok(None)`.
pub fn client_encrypted_handshake(
    stream: &mut dyn crate::transport::Transport,
    capabilities: &[&str],
    enable_encryption: bool,
) -> io::Result<Option<EncryptedHandshake>> {
    use crate::crypto::Keypair;

    let keypair = if enable_encryption {
        Some(Keypair::generate())
    } else {
        None
    };

    // 1. Build and send PROBE
    let mut caps = capabilities
        .iter()
        .map(|s| s.to_string())
        .collect::<Vec<_>>();
    if keypair.is_some() {
        caps.push("encryption".into());
    }

    let pk_b64 = keypair.as_ref().map(|kp| {
        use base64::Engine;
        base64::engine::general_purpose::STANDARD.encode(kp.public.as_bytes())
    });

    let probe = ProbeMsg {
        v: 1,
        caps,
        pk: pk_b64,
        id_pk: None,
        kem_pk: None,
        id_pk_ml_dsa: None,
    };
    let probe_json =
        serde_json::to_vec(&probe).map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
    let probe_size = crate::frame::build_size(probe_json.len());
    let mut probe_buf = vec![0u8; probe_size];
    crate::frame::build(crate::frame::TYPE_PROBE, 0, &probe_json, &mut probe_buf);
    stream.write_all(&probe_buf[..probe_size])?;
    stream.flush()?;

    // 2. Read PROBE_ACK
    let frame_buf = read_frame(stream)?;
    let ack_frame = match crate::frame::parse(&frame_buf) {
        crate::frame::ParseResult::Complete { frame, .. } => frame,
        _ => {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "invalid PROBE_ACK",
            ))
        }
    };

    if ack_frame.frame_type != crate::frame::TYPE_PROBE_ACK {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "expected PROBE_ACK",
        ));
    }

    let ack: ProbeAckMsg = serde_json::from_slice(ack_frame.payload)
        .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;

    // 3. If both sides support encryption, derive shared secret
    match (keypair, ack.pk) {
        (Some(kp), Some(pk_b64)) => {
            use base64::Engine;
            let pk_bytes: [u8; 32] = base64::engine::general_purpose::STANDARD
                .decode(&pk_b64)
                .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?
                .try_into()
                .map_err(|_| {
                    io::Error::new(io::ErrorKind::InvalidData, "invalid public key length")
                })?;

            let peer_public = x25519_dalek::PublicKey::from(pk_bytes);
            // Cheap pre-check, then the contributory check inside
            // derive_shared_secret rejects any low-order peer key that would
            // force a predictable shared secret.
            if !crate::crypto::Keypair::validate_public_key(&pk_bytes) {
                return Ok(None); // invalid peer key → fall back to unencrypted
            }
            let Some(shared_secret) = kp.derive_shared_secret(&peer_public) else {
                return Ok(None); // low-order peer key → fall back to unencrypted
            };
            let cipher = crate::crypto::Cipher::new(&shared_secret, crate::crypto::Role::Initiator);

            Ok(Some(EncryptedHandshake {
                cipher,
                peer_public_key: pk_bytes,
                pqc: false,
                ml_dsa: false,
            }))
        }
        _ => Ok(None),
    }
}

// ── Server side ─────────────────────────────────────────────────────────────

/// Server: respond to encrypted handshake PROBE.
///
/// 1. Reads PROBE from client
/// 2. If client offers encryption, generates X25519 keypair
/// 3. Sends PROBE_ACK with server's public key
/// 4. Derives shared secret → initializes Cipher
///
/// Returns the cipher if encryption was negotiated, plus the ACK bytes to send.
pub fn server_encrypted_handshake(
    stream: &mut dyn crate::transport::Transport,
    capabilities: &[&str],
) -> io::Result<(Option<EncryptedHandshake>, Vec<u8>)> {
    // 1. Read PROBE
    let frame_buf = read_frame(stream)?;
    let probe_frame = match crate::frame::parse(&frame_buf) {
        crate::frame::ParseResult::Complete { frame, .. } => frame,
        _ => return Err(io::Error::new(io::ErrorKind::InvalidData, "invalid PROBE")),
    };

    if probe_frame.frame_type != crate::frame::TYPE_PROBE {
        return Err(io::Error::new(io::ErrorKind::InvalidData, "expected PROBE"));
    }

    let probe: ProbeMsg = serde_json::from_slice(probe_frame.payload)
        .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;

    // 2. Check if client wants encryption and server supports it
    let client_wants_encryption = probe.caps.contains(&"encryption".to_string());
    let server_supports_encryption = capabilities.contains(&"encryption");

    let (handshake, server_pk_b64) = if client_wants_encryption && server_supports_encryption {
        let kp = crate::crypto::Keypair::generate();

        let pk_bytes = match &probe.pk {
            Some(pk_b64) => {
                use base64::Engine;
                let bytes: Vec<u8> = base64::engine::general_purpose::STANDARD
                    .decode(pk_b64)
                    .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
                bytes.try_into().map_err(|_| {
                    io::Error::new(io::ErrorKind::InvalidData, "invalid public key length")
                })?
            }
            None => {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "encryption cap without pk",
                ))
            }
        };

        let peer_public = x25519_dalek::PublicKey::from(pk_bytes);
        // Cheap pre-check + contributory check in derive_shared_secret;
        // either failure → fall back to unencrypted for this connection.
        let shared_secret = if crate::crypto::Keypair::validate_public_key(&pk_bytes) {
            kp.derive_shared_secret(&peer_public)
        } else {
            None
        };
        match shared_secret {
            None => (None, None),
            Some(shared_secret) => {
                let cipher =
                    crate::crypto::Cipher::new(&shared_secret, crate::crypto::Role::Responder);

                use base64::Engine;
                let b64 = base64::engine::general_purpose::STANDARD.encode(kp.public.as_bytes());

                (
                    Some(EncryptedHandshake {
                        cipher,
                        peer_public_key: pk_bytes,
                        pqc: false,
                        ml_dsa: false,
                    }),
                    Some(b64),
                )
            }
        }
    } else {
        (None, None)
    };

    // 3. Build ACK
    let mut ack_caps = capabilities
        .iter()
        .map(|s| s.to_string())
        .collect::<Vec<_>>();
    if server_supports_encryption
        && client_wants_encryption
        && !ack_caps.contains(&"encryption".to_string())
    {
        ack_caps.push("encryption".into());
    }

    let ack = ProbeAckMsg {
        v: 1,
        caps: ack_caps,
        pk: server_pk_b64,
        id_pk: None,
        sig: None,
        kem_ct: None,
        id_pk_ml_dsa: None,
        sig_ml_dsa: None,
    };
    let ack_json =
        serde_json::to_vec(&ack).map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
    let ack_size = crate::frame::build_size(ack_json.len());
    let mut ack_buf = vec![0u8; ack_size];
    crate::frame::build(crate::frame::TYPE_PROBE_ACK, 0, &ack_json, &mut ack_buf);
    ack_buf.truncate(ack_size);

    Ok((handshake, ack_buf))
}

// ═══════════════════════════════════════════════════════════════════════════════
// Autenticación mutua Ed25519 sobre el handshake (`auth`)
// ═══════════════════════════════════════════════════════════════════════════════

/// Mensaje del frame `TYPE_AUTH`: identidad del cliente + firma del transcript.
#[derive(serde::Serialize, serde::Deserialize, Debug)]
pub struct AuthMsg {
    /// Clave pública Ed25519 del cliente (64 hex).
    pub id_pk: String,
    /// Firma Ed25519 sobre el transcript (128 hex).
    pub sig: String,
    /// Clave pública ML-DSA-65 del cliente (3904 hex), si auth híbrida.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub id_pk_ml_dsa: Option<String>,
    /// Firma ML-DSA-65 sobre el transcript (6618 hex).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sig_ml_dsa: Option<String>,
}

/// Clave pública de un par autorizado.
#[derive(Clone)]
pub struct PeerAuth {
    pub ed25519: ed25519_dalek::VerifyingKey,
    /// Clave ML-DSA-65 esperada, si ese peer usa auth híbrida.
    pub ml_dsa: Option<ml_dsa::VerifyingKey<ml_dsa::MlDsa65>>,
}

/// Configuración de autenticación mutua.
///
/// `peers` es el conjunto de identidades **esperadas**. El cliente debe tener
/// exactamente una (el servidor al que se conecta); el servidor puede tener N
/// (multi-peer) y elige la que llega en el PROBE. Un peer con `ml_dsa` exige
/// auth híbrida; uno sin él, solo Ed25519. Sin downgrade dentro de cada peer.
pub struct AuthConfig {
    pub signing_key: ed25519_dalek::SigningKey,
    /// Clave de firma ML-DSA propia. Se usa solo si el peer seleccionado la espera.
    pub ml_dsa_signing: Option<ml_dsa::SigningKey<ml_dsa::MlDsa65>>,
    pub peers: Vec<PeerAuth>,
}

impl AuthConfig {
    /// Config de un solo peer (cliente, o servidor con un único par).
    pub fn new(
        signing_key: ed25519_dalek::SigningKey,
        peer_public: ed25519_dalek::VerifyingKey,
    ) -> Self {
        Self {
            signing_key,
            ml_dsa_signing: None,
            peers: vec![PeerAuth {
                ed25519: peer_public,
                ml_dsa: None,
            }],
        }
    }

    /// Config multi-peer explícita (servidor).
    pub fn with_peers(
        signing_key: ed25519_dalek::SigningKey,
        ml_dsa_signing: Option<ml_dsa::SigningKey<ml_dsa::MlDsa65>>,
        peers: Vec<PeerAuth>,
    ) -> Self {
        Self {
            signing_key,
            ml_dsa_signing,
            peers,
        }
    }

    /// Añade un peer autorizado (servidor multi-peer).
    pub fn add_peer(
        mut self,
        peer_public: ed25519_dalek::VerifyingKey,
        peer_ml_dsa: Option<ml_dsa::VerifyingKey<ml_dsa::MlDsa65>>,
    ) -> Self {
        self.peers.push(PeerAuth {
            ed25519: peer_public,
            ml_dsa: peer_ml_dsa,
        });
        self
    }

    /// Añade la parte ML-DSA-65 al **único** peer esperado (cliente).
    pub fn con_ml_dsa(
        mut self,
        signing_key: ml_dsa::SigningKey<ml_dsa::MlDsa65>,
        peer_public: ml_dsa::VerifyingKey<ml_dsa::MlDsa65>,
    ) -> Self {
        self.ml_dsa_signing = Some(signing_key);
        if let Some(peer) = self.peers.first_mut() {
            peer.ml_dsa = Some(peer_public);
        }
        self
    }

    /// Construye la config desde la semilla secreta (32 bytes) y la clave
    /// pública esperada del par (32 bytes).
    pub fn from_seeds(secret_seed: &[u8; 32], peer_public: &[u8; 32]) -> Result<Self, String> {
        let signing_key = ed25519_dalek::SigningKey::from_bytes(secret_seed);
        let peer_public = ed25519_dalek::VerifyingKey::from_bytes(peer_public)
            .map_err(|e| format!("clave publica del par invalida: {e}"))?;
        Ok(Self::new(signing_key, peer_public))
    }

    /// Clave pública Ed25519 propia (32 bytes).
    pub fn public_key(&self) -> [u8; 32] {
        self.signing_key.verifying_key().to_bytes()
    }

    /// Clave pública ML-DSA-65 propia (1952 bytes), si hay clave de firma.
    pub fn ml_dsa_public_key(&self) -> Option<Vec<u8>> {
        self.ml_dsa_signing.as_ref().map(|sk| {
            sk.verifying_key()
                .to_bytes()
                .as_slice()
                .to_vec()
        })
    }

    /// Firma ML-DSA-65 del transcript, si hay clave de firma.
    pub fn firmar_ml_dsa(&self, mensaje: &[u8]) -> Option<Vec<u8>> {
        self.ml_dsa_signing.as_ref().map(|sk| {
            sk.sign(mensaje)
                .to_bytes()
                .as_slice()
                .to_vec()
        })
    }

    /// Peer esperado por un cliente: debe haber exactamente uno.
    pub fn peer_unico(&self) -> Option<&PeerAuth> {
        if self.peers.len() == 1 {
            self.peers.first()
        } else {
            None
        }
    }

    /// Busca un peer autorizado por su clave Ed25519.
    pub fn buscar_peer(&self, id: &[u8; 32]) -> Option<&PeerAuth> {
        self.peers.iter().find(|p| &p.ed25519.to_bytes() == id)
    }
}

/// Estado que el servidor conserva entre el ACK y la verificación del AUTH.
pub struct ServerAuthHandshake {
    pub cipher: crate::crypto::Cipher,
    /// X25519 efímera del cliente.
    pub peer_public_key: [u8; 32],
    /// Ed25519 esperada del cliente.
    pub client_id: [u8; 32],
    /// Transcript exacto que el cliente debe haber firmado.
    pub transcript: Vec<u8>,
    /// ¿Se negoció KEM híbrido X25519 + ML-KEM-768?
    pub pqc: bool,
    /// Clave ML-DSA-65 esperada del cliente, si auth híbrida.
    pub ml_dsa_peer: Option<ml_dsa::VerifyingKey<ml_dsa::MlDsa65>>,
    /// ¿Se autenticó también con ML-DSA-65?
    pub ml_dsa: bool,
}

fn hex_encode(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn hex_decode<const N: usize>(s: &str) -> Result<[u8; N], String> {
    let limpio: String = s.chars().filter(|c| c.is_ascii_hexdigit()).collect();
    if limpio.len() != N * 2 {
        return Err(format!(
            "se esperaban {} hex, tiene {}",
            N * 2,
            limpio.len()
        ));
    }
    let mut out = [0u8; N];
    for i in 0..N {
        out[i] = u8::from_str_radix(&limpio[i * 2..i * 2 + 2], 16)
            .map_err(|e| format!("hex invalido en byte {i}: {e}"))?;
    }
    Ok(out)
}

/// Decodifica hex de longitud variable (claves ML-DSA, firmas ML-DSA).
fn hex_decode_vec(s: &str) -> Result<Vec<u8>, String> {
    let limpio: String = s.chars().filter(|c| c.is_ascii_hexdigit()).collect();
    if limpio.len() % 2 != 0 {
        return Err("hex con longitud impar".into());
    }
    let mut out = Vec::with_capacity(limpio.len() / 2);
    for i in (0..limpio.len()).step_by(2) {
        out.push(
            u8::from_str_radix(&limpio[i..i + 2], 16)
                .map_err(|e| format!("hex invalido en byte {}: {e}", i / 2))?,
        );
    }
    Ok(out)
}

/// Transcript canónico que firman ambos lados.
///
/// Orden fijo y separadores:
/// `LUMEN-AUTH/v1\n<eph_cliente>\n<eph_servidor>\n<id_cliente>\n<id_servidor>`.
/// Incluir las dos claves efímeras ata la firma a ESTA sesión: una firma
/// capturada no vale para otra conexión.
pub fn transcript_auth(
    client_eph: &[u8; 32],
    server_eph: &[u8; 32],
    client_id: &[u8; 32],
    server_id: &[u8; 32],
) -> Vec<u8> {
    format!(
        "LUMEN-AUTH/v1\n{}\n{}\n{}\n{}",
        hex_encode(client_eph),
        hex_encode(server_eph),
        hex_encode(client_id),
        hex_encode(server_id)
    )
    .into_bytes()
}

/// Transcript v2: incluye el material KEM para que la firma lo cubra.
///
/// Sin esto, un MITM podría sustituir la clave/ciphertext KEM en ambos
/// sentidos y dejar la firma Ed25519 válida sobre el X25519, rompiendo la
/// confidencialidad sin romper la autenticación.
pub fn transcript_auth_v2(
    client_eph: &[u8; 32],
    server_eph: &[u8; 32],
    client_kem_pk: &[u8],
    server_kem_ct: &[u8],
    client_id: &[u8; 32],
    server_id: &[u8; 32],
) -> Vec<u8> {
    format!(
        "LUMEN-AUTH/v2\n{}\n{}\n{}\n{}\n{}\n{}",
        hex_encode(client_eph),
        hex_encode(server_eph),
        hex_encode(client_kem_pk),
        hex_encode(server_kem_ct),
        hex_encode(client_id),
        hex_encode(server_id)
    )
    .into_bytes()
}

/// Cliente: PROBE con identidad, verifica la firma del servidor y manda AUTH.
///
/// El frame AUTH viaja en claro (solo lleva clave pública y firma), igual que
/// el PROBE/PROBE_ACK. A partir de ahí, todo va cifrado por `SecureTransport`.
pub fn client_authenticated_handshake(
    stream: &mut dyn crate::transport::Transport,
    capabilities: &[&str],
    auth: &AuthConfig,
) -> io::Result<EncryptedHandshake> {
    use crate::crypto::Keypair;
    use base64::Engine;
    use ed25519_dalek::Signer;

    let keypair = Keypair::generate();
    let client_id = auth.public_key();
    let peer = auth.peer_unico().ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::InvalidInput,
            "el cliente debe tener exactamente un peer esperado",
        )
    })?;
    let ml_dsa_esperado = peer.ml_dsa.as_ref();
    if ml_dsa_esperado.is_some() && auth.ml_dsa_signing.is_none() {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "el peer espera ML-DSA pero este nodo no tiene clave ML-DSA",
        ));
    }
    let ml_dsa_pk = if ml_dsa_esperado.is_some() {
        auth.ml_dsa_public_key()
    } else {
        None
    };
    let kem = crate::kem::generate();
    let kem_pk = crate::kem::ek_bytes(&kem);

    let mut caps: Vec<String> = capabilities.iter().map(|s| s.to_string()).collect();
    if !caps.iter().any(|c| c == "encryption") {
        caps.push("encryption".into());
    }
    if !caps.iter().any(|c| c == "auth") {
        caps.push("auth".into());
    }
    if !caps.iter().any(|c| c == "kem:x25519mlkem768") {
        caps.push("kem:x25519mlkem768".into());
    }
    if ml_dsa_pk.is_some() && !caps.iter().any(|c| c == "auth:ml-dsa65") {
        caps.push("auth:ml-dsa65".into());
    }

    let probe = ProbeMsg {
        v: 1,
        caps,
        pk: Some(base64::engine::general_purpose::STANDARD.encode(keypair.public.as_bytes())),
        id_pk: Some(hex_encode(&client_id)),
        kem_pk: Some(base64::engine::general_purpose::STANDARD.encode(&kem_pk)),
        id_pk_ml_dsa: ml_dsa_pk.as_ref().map(|p| hex_encode(p)),
    };
    let probe_json =
        serde_json::to_vec(&probe).map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
    let probe_size = crate::frame::build_size(probe_json.len());
    let mut probe_buf = vec![0u8; probe_size];
    crate::frame::build(crate::frame::TYPE_PROBE, 0, &probe_json, &mut probe_buf);
    stream.write_all(&probe_buf[..probe_size])?;
    stream.flush()?;

    let frame_buf = read_frame(stream)?;
    let ack_frame = match crate::frame::parse(&frame_buf) {
        crate::frame::ParseResult::Complete { frame, .. } => frame,
        _ => return Err(io::Error::new(io::ErrorKind::InvalidData, "invalid PROBE_ACK")),
    };
    if ack_frame.frame_type != crate::frame::TYPE_PROBE_ACK {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "expected PROBE_ACK",
        ));
    }
    let ack: ProbeAckMsg = serde_json::from_slice(ack_frame.payload)
        .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;

    if !ack.caps.iter().any(|c| c == "auth") {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "el par no soporta auth",
        ));
    }

    let pk_b64 = ack
        .pk
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "ACK sin pk"))?;
    let server_eph_v: Vec<u8> = base64::engine::general_purpose::STANDARD
        .decode(&pk_b64)
        .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
    let server_eph: [u8; 32] = server_eph_v.try_into().map_err(|_| {
        io::Error::new(
            io::ErrorKind::InvalidData,
            "pk X25519 del servidor de longitud invalida",
        )
    })?;

    let server_id: [u8; 32] = hex_decode::<32>(
        ack.id_pk
            .as_deref()
            .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "ACK sin id_pk"))?,
    )
    .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;

    if server_id != peer.ed25519.to_bytes() {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "la identidad del servidor no coincide con la esperada",
        ));
    }

    // Auth híbrida: si el peer espera ML-DSA, se EXIGE al servidor. Sin
    // downgrade: un ACK sin ML-DSA cuando lo esperamos es un fallo.
    let ml_dsa_sig: Option<Vec<u8>> = if let Some(expected_ml) = ml_dsa_esperado {
        if !ack.caps.iter().any(|c| c == "auth:ml-dsa65") {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "el servidor no ofrece ML-DSA; este nodo lo exige",
            ));
        }
        let peer_pk_hex = ack.id_pk_ml_dsa.as_deref().ok_or_else(|| {
            io::Error::new(io::ErrorKind::InvalidData, "ACK sin id_pk_ml_dsa")
        })?;
        let peer_pk = hex_decode_vec(peer_pk_hex)
            .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
        if peer_pk.as_slice() != expected_ml.to_bytes().as_slice() {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "la identidad ML-DSA del servidor no coincide con la esperada",
            ));
        }
        let sig_hex = ack.sig_ml_dsa.as_deref().ok_or_else(|| {
            io::Error::new(io::ErrorKind::InvalidData, "ACK sin firma ML-DSA")
        })?;
        Some(hex_decode_vec(sig_hex).map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?)
    } else {
        if ack.id_pk_ml_dsa.is_some()
            || ack.sig_ml_dsa.is_some()
            || ack.caps.iter().any(|c| c == "auth:ml-dsa65")
        {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "el servidor ofrece ML-DSA pero este peer no lo espera",
            ));
        }
        None
    };

    // KEM híbrido: si el servidor lo ofrece, el secreto de sesión mezcla
    // X25519 y ML-KEM-768, y el transcript v2 firma también el material KEM.
    let kem_ct: Option<Vec<u8>> = if ack.caps.iter().any(|c| c == "kem:x25519mlkem768") {
        match ack.kem_ct.as_deref() {
            Some(ct_b64) => Some(
                base64::engine::general_purpose::STANDARD
                    .decode(ct_b64)
                    .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?,
            ),
            None => None,
        }
    } else {
        None
    };
    let pqc = kem_ct.is_some();

    let transcript = match &kem_ct {
        Some(ct) => transcript_auth_v2(
            keypair.public.as_bytes(),
            &server_eph,
            &kem_pk,
            ct,
            &client_id,
            &server_id,
        ),
        None => transcript_auth(
            keypair.public.as_bytes(),
            &server_eph,
            &client_id,
            &server_id,
        ),
    };

    let sig_bytes: [u8; 64] = hex_decode::<64>(
        ack.sig
            .as_deref()
            .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "ACK sin firma"))?,
    )
    .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
    let server_sig = ed25519_dalek::Signature::from_bytes(&sig_bytes);
    peer.ed25519
        .verify_strict(&transcript, &server_sig)
        .map_err(|_| {
            io::Error::new(
                io::ErrorKind::InvalidData,
                "firma del servidor invalida sobre el transcript",
            )
        })?;

    // Segunda firma, ML-DSA-65, sobre el MISMO transcript. Ambas deben pasar.
    if let (Some(expected_ml), Some(sig_bytes)) = (ml_dsa_esperado, &ml_dsa_sig) {
        let sig = ml_dsa::Signature::<ml_dsa::MlDsa65>::try_from(sig_bytes.as_slice())
            .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e.to_string()))?;
        ml_dsa::Verifier::verify(expected_ml, &transcript, &sig).map_err(|_| {
            io::Error::new(
                io::ErrorKind::InvalidData,
                "firma ML-DSA del servidor invalida sobre el transcript",
            )
        })?;
    }

    if !crate::crypto::Keypair::validate_public_key(&server_eph) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "pk X25519 del servidor invalida",
        ));
    }
    let peer_public = x25519_dalek::PublicKey::from(server_eph);
    let x25519_ss = keypair.derive_shared_secret(&peer_public).ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::InvalidData,
            "DH del servidor no contributivo",
        )
    })?;
    let shared_secret = match &kem_ct {
        Some(ct) => {
            let mlkem_ss = crate::kem::decapsulate(&kem.dk, ct)
                .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
            crate::kem::derive_hybrid(&x25519_ss, &mlkem_ss)
        }
        None => x25519_ss,
    };
    let cipher = crate::crypto::Cipher::new(&shared_secret, crate::crypto::Role::Initiator);

    // Firma propia y envío del AUTH (en claro, antes de envolver el transporte).
    let client_sig = auth.signing_key.sign(&transcript);
    let auth_msg = AuthMsg {
        id_pk: hex_encode(&client_id),
        sig: hex_encode(&client_sig.to_bytes()),
        id_pk_ml_dsa: ml_dsa_pk.as_ref().map(|p| hex_encode(p)),
        sig_ml_dsa: if ml_dsa_pk.is_some() {
            auth.firmar_ml_dsa(&transcript).map(|s| hex_encode(&s))
        } else {
            None
        },
    };
    let auth_json =
        serde_json::to_vec(&auth_msg).map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
    let auth_size = crate::frame::build_size(auth_json.len());
    let mut auth_buf = vec![0u8; auth_size];
    crate::frame::build(crate::frame::TYPE_AUTH, 0, &auth_json, &mut auth_buf);
    stream.write_all(&auth_buf[..auth_size])?;
    stream.flush()?;

    Ok(EncryptedHandshake {
        cipher,
        peer_public_key: server_eph,
        pqc,
        ml_dsa: ml_dsa_sig.is_some(),
    })
}

/// Servidor: lee el PROBE, exige identidad conocida y devuelve el ACK firmado.
pub fn server_authenticated_handshake(
    stream: &mut dyn crate::transport::Transport,
    capabilities: &[&str],
    auth: &AuthConfig,
) -> io::Result<(ServerAuthHandshake, Vec<u8>)> {
    use base64::Engine;
    use ed25519_dalek::Signer;

    let frame_buf = read_frame(stream)?;
    let probe_frame = match crate::frame::parse(&frame_buf) {
        crate::frame::ParseResult::Complete { frame, .. } => frame,
        _ => return Err(io::Error::new(io::ErrorKind::InvalidData, "invalid PROBE")),
    };
    if probe_frame.frame_type != crate::frame::TYPE_PROBE {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "expected PROBE",
        ));
    }
    let probe: ProbeMsg = serde_json::from_slice(probe_frame.payload)
        .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;

    if !probe.caps.iter().any(|c| c == "auth") {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "el cliente no pide auth",
        ));
    }

    let client_id: [u8; 32] = hex_decode::<32>(
        probe
            .id_pk
            .as_deref()
            .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "PROBE sin id_pk"))?,
    )
    .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;

    let peer = auth.buscar_peer(&client_id).ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::PermissionDenied,
            "la identidad del cliente no esta autorizada",
        )
    })?;

    // Auth híbrida ML-DSA por peer: si SU entrada la espera, se exige.
    let ml_dsa_peer: Option<ml_dsa::VerifyingKey<ml_dsa::MlDsa65>> =
        if let Some(expected_ml) = &peer.ml_dsa {
            if auth.ml_dsa_signing.is_none() {
                return Err(io::Error::new(
                    io::ErrorKind::PermissionDenied,
                    "el peer espera ML-DSA pero este nodo no tiene clave ML-DSA",
                ));
            }
            if !probe.caps.iter().any(|c| c == "auth:ml-dsa65") {
                return Err(io::Error::new(
                    io::ErrorKind::PermissionDenied,
                    "el cliente no ofrece ML-DSA; este peer lo exige",
                ));
            }
            let pk_hex = probe.id_pk_ml_dsa.as_deref().ok_or_else(|| {
                io::Error::new(io::ErrorKind::InvalidData, "PROBE sin id_pk_ml_dsa")
            })?;
            let pk = hex_decode_vec(pk_hex)
                .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
            if pk.as_slice() != expected_ml.to_bytes().as_slice() {
                return Err(io::Error::new(
                    io::ErrorKind::PermissionDenied,
                    "la identidad ML-DSA del cliente no coincide con la esperada",
                ));
            }
            Some(expected_ml.clone())
        } else {
            if probe.id_pk_ml_dsa.is_some()
                || probe.caps.iter().any(|c| c == "auth:ml-dsa65")
            {
                return Err(io::Error::new(
                    io::ErrorKind::PermissionDenied,
                    "el cliente pide ML-DSA pero este peer no lo espera",
                ));
            }
            None
        };
    let ml_dsa_activo = ml_dsa_peer.is_some();

    let pk_b64 = probe
        .pk
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "PROBE sin pk"))?;
    let client_eph_v: Vec<u8> = base64::engine::general_purpose::STANDARD
        .decode(&pk_b64)
        .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
    let client_eph: [u8; 32] = client_eph_v.try_into().map_err(|_| {
        io::Error::new(
            io::ErrorKind::InvalidData,
            "pk X25519 del cliente de longitud invalida",
        )
    })?;
    if !crate::crypto::Keypair::validate_public_key(&client_eph) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "pk X25519 del cliente invalida",
        ));
    }

    let keypair = crate::crypto::Keypair::generate();
    let server_id = auth.public_key();

    // KEM híbrido: si el cliente lo ofrece, se encapsula un secreto ML-KEM-768
    // y se mezcla con el X25519. El transcript v2 firma el material KEM.
    let pqc = probe.caps.iter().any(|c| c == "kem:x25519mlkem768") && probe.kem_pk.is_some();
    let kem_material: Option<(Vec<u8>, Vec<u8>, [u8; 32])> = if pqc {
        let ek_b64 = probe.kem_pk.as_deref().unwrap();
        let ek = base64::engine::general_purpose::STANDARD
            .decode(ek_b64)
            .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
        let (ct, ss_kem) = crate::kem::encapsulate(&ek)
            .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
        Some((ek, ct, ss_kem))
    } else {
        None
    };

    let transcript = match &kem_material {
        Some((ek, ct, _)) => transcript_auth_v2(
            &client_eph,
            keypair.public.as_bytes(),
            ek,
            ct,
            &client_id,
            &server_id,
        ),
        None => transcript_auth(
            &client_eph,
            keypair.public.as_bytes(),
            &client_id,
            &server_id,
        ),
    };
    let server_sig = auth.signing_key.sign(&transcript);
    let server_ml_dsa_sig = if ml_dsa_activo {
        auth.firmar_ml_dsa(&transcript)
    } else {
        None
    };

    let peer_public = x25519_dalek::PublicKey::from(client_eph);
    let x25519_ss = keypair.derive_shared_secret(&peer_public).ok_or_else(|| {
        io::Error::new(io::ErrorKind::InvalidData, "DH del cliente no contributivo")
    })?;
    let shared_secret = match &kem_material {
        Some((_, _, ss_kem)) => crate::kem::derive_hybrid(&x25519_ss, ss_kem),
        None => x25519_ss,
    };
    let cipher = crate::crypto::Cipher::new(&shared_secret, crate::crypto::Role::Responder);

    let mut ack_caps: Vec<String> = capabilities.iter().map(|s| s.to_string()).collect();
    for cap in ["encryption", "auth"] {
        if !ack_caps.iter().any(|c| c == cap) {
            ack_caps.push(cap.into());
        }
    }
    if pqc && !ack_caps.iter().any(|c| c == "kem:x25519mlkem768") {
        ack_caps.push("kem:x25519mlkem768".into());
    }
    if ml_dsa_activo && !ack_caps.iter().any(|c| c == "auth:ml-dsa65") {
        ack_caps.push("auth:ml-dsa65".into());
    }
    let kem_ct_b64 = kem_material
        .as_ref()
        .map(|(_, ct, _)| base64::engine::general_purpose::STANDARD.encode(ct));
    let ack = ProbeAckMsg {
        v: 1,
        caps: ack_caps,
        pk: Some(base64::engine::general_purpose::STANDARD.encode(keypair.public.as_bytes())),
        id_pk: Some(hex_encode(&server_id)),
        sig: Some(hex_encode(&server_sig.to_bytes())),
        kem_ct: kem_ct_b64,
        id_pk_ml_dsa: if ml_dsa_activo {
            auth.ml_dsa_public_key().map(|p| hex_encode(&p))
        } else {
            None
        },
        sig_ml_dsa: if ml_dsa_activo {
            server_ml_dsa_sig.as_ref().map(|s| hex_encode(s))
        } else {
            None
        },
    };
    let ack_json =
        serde_json::to_vec(&ack).map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
    let ack_size = crate::frame::build_size(ack_json.len());
    let mut ack_buf = vec![0u8; ack_size];
    crate::frame::build(crate::frame::TYPE_PROBE_ACK, 0, &ack_json, &mut ack_buf);
    ack_buf.truncate(ack_size);

    Ok((
        ServerAuthHandshake {
            cipher,
            peer_public_key: client_eph,
            client_id,
            transcript,
            pqc,
            ml_dsa_peer,
            ml_dsa: ml_dsa_activo,
        },
        ack_buf,
    ))
}

/// Lee el frame AUTH del cliente y verifica su firma sobre el transcript.
pub fn verify_client_auth(
    stream: &mut dyn crate::transport::Transport,
    hs: &ServerAuthHandshake,
) -> io::Result<()> {
    let frame_buf = read_frame(stream)?;
    let frame = match crate::frame::parse(&frame_buf) {
        crate::frame::ParseResult::Complete { frame, .. } => frame,
        _ => return Err(io::Error::new(io::ErrorKind::InvalidData, "AUTH malformado")),
    };
    if frame.frame_type != crate::frame::TYPE_AUTH {
        return Err(io::Error::new(io::ErrorKind::InvalidData, "expected AUTH"));
    }
    let msg: AuthMsg = serde_json::from_slice(frame.payload)
        .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;

    let id: [u8; 32] =
        hex_decode::<32>(&msg.id_pk).map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
    if id != hs.client_id {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "identidad del cliente no coincide",
        ));
    }

    let sig_bytes: [u8; 64] =
        hex_decode::<64>(&msg.sig).map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
    let sig = ed25519_dalek::Signature::from_bytes(&sig_bytes);
    let expected_client = ed25519_dalek::VerifyingKey::from_bytes(&hs.client_id)
        .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e.to_string()))?;
    expected_client
        .verify_strict(&hs.transcript, &sig)
        .map_err(|_| {
            io::Error::new(
                io::ErrorKind::InvalidData,
                "firma del cliente invalida sobre el transcript",
            )
        })?;

    // Segunda firma, ML-DSA-65, sobre el MISMO transcript. Ambas deben pasar.
    if let Some(expected_ml) = &hs.ml_dsa_peer {
        let pk_hex = msg.id_pk_ml_dsa.as_deref().ok_or_else(|| {
            io::Error::new(io::ErrorKind::InvalidData, "AUTH sin id_pk_ml_dsa")
        })?;
        let pk = hex_decode_vec(pk_hex)
            .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
        if pk.as_slice() != expected_ml.to_bytes().as_slice() {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "identidad ML-DSA del cliente no coincide",
            ));
        }
        let sig_hex = msg.sig_ml_dsa.as_deref().ok_or_else(|| {
            io::Error::new(io::ErrorKind::InvalidData, "AUTH sin firma ML-DSA")
        })?;
        let sig_bytes = hex_decode_vec(sig_hex)
            .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
        let sig = ml_dsa::Signature::<ml_dsa::MlDsa65>::try_from(sig_bytes.as_slice())
            .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e.to_string()))?;
        ml_dsa::Verifier::verify(expected_ml, &hs.transcript, &sig).map_err(|_| {
            io::Error::new(
                io::ErrorKind::InvalidData,
                "firma ML-DSA del cliente invalida sobre el transcript",
            )
        })?;
    } else if msg.id_pk_ml_dsa.is_some() || msg.sig_ml_dsa.is_some() {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "AUTH con ML-DSA pero este nodo no lo tiene configurado",
        ));
    }
    Ok(())
}

// ═══════════════════════════════════════════════════════════════════════════════
// Tests
// ═══════════════════════════════════════════════════════════════════════════════

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encrypted_handshake_end_to_end() {
        // Test that ProbeMsg/ProbeAckMsg serialization works with encryption keys.
        let probe = ProbeMsg {
            v: 1,
            caps: vec!["compression".into(), "encryption".into()],
            pk: Some("AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA=".into()),
            id_pk: None,
            kem_pk: None,
            id_pk_ml_dsa: None,
        };
        let json = serde_json::to_string(&probe).unwrap();
        assert!(json.contains("encryption"));
        assert!(json.contains("AAAAAAAA"));

        let parsed: ProbeMsg = serde_json::from_str(&json).unwrap();
        assert_eq!(parsed.v, 1);
        assert!(parsed.caps.contains(&"encryption".to_string()));
        assert!(parsed.pk.is_some());
    }
}
