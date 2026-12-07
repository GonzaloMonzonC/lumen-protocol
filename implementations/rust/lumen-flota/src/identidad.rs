//! Identidad criptográfica de nodo y raíz de armador (`identity=pubkey`).
//!
//! ## El problema que resuelve
//!
//! Con `identity=pin`, la confianza es **un hash copiado a mano**. Sirve para
//! PC↔NAS; no sirve para una flota, porque un barco no puede llevar un pin por
//! cada par y alguien tendría que actualizarlos uno a uno.
//!
//! Aquí el nodo **es** su clave: un par Ed25519. Y por encima hay una **raíz de
//! armador** que firma las claves de sus barcos, de modo que un barco puede
//! verificar a otro sin conocerlo de antes:
//!
//! ```text
//!   RAÍZ DEL ARMADOR (Ed25519)
//!      └── firma ──▶ clave del BARCO A
//!                     └── firma ──▶ sus muestras, sus anuncios
//! ```
//!
//! Un barco B acepta a A si: (1) la clave de A verifica la firma de lo que
//! envía, y (2) esa clave está firmada por la raíz del armador que B ya tiene.
//! **Sin listas de hashes y sin autoridad remota.**
//!
//! ## Por qué Ed25519 y no reutilizar X25519
//!
//! X25519 (`crypto.rs`) sirve para **acordar** una clave simétrica (Diffie-
//! Hellman). No sirve para **firmar**: no hay verificación de autoría con una
//! clave pública. Son primitivas distintas y el propio `crypto.rs` lo apunta en
//! su documentación. Para identidad hace falta firma.
//!
//! ## Lo que esta pieza NO hace
//!
//! No sustituye a TLS. QUIC ya va cifrado con TLS 1.3 y `identity=pin` ya
//! verifica el certificado. Esto añade **autoría verificable**: quién firmó
//! esto, y bajo qué flota. Son cosas distintas y complementarias.

use ed25519_dalek::{Signature, Signer, SigningKey, Verifier, VerifyingKey};
use hkdf::Hkdf;
use ml_dsa::{
    B32 as MlDsaSeed, EncodedVerifyingKey, KeyExport as MlDsaKeyExport,
    KeyInit as MlDsaKeyInit, Keypair as MlDsaKeypair, MlDsa65,
    Signature as MlDsaSignature, SignatureEncoding as MlDsaSignatureEncoding,
    Signer as MlDsaSigner, SigningKey as MlDsaSigningKey, Verifier as MlDsaVerifier,
    VerifyingKey as MlDsaVerifyingKey,
};
use rand::rngs::OsRng;
use rand::RngCore;
use sha2::Sha256;

/// Longitud de una clave pública Ed25519 en bytes.
pub const CLAVE_PUBLICA_LEN: usize = 32;
/// Longitud de una clave privada (semilla) Ed25519 en bytes.
pub const CLAVE_PRIVADA_LEN: usize = 32;
/// Longitud de una firma Ed25519 en bytes.
pub const FIRMA_LEN: usize = 64;
/// Longitud de una clave pública ML-DSA-65 en bytes (FIPS 204).
pub const CLAVE_PUBLICA_ML_DSA_LEN: usize = 1952;
/// Longitud de una firma ML-DSA-65 en bytes (FIPS 204).
pub const FIRMA_ML_DSA_LEN: usize = 3309;

/// Errores de identidad.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ErrorIdentidad {
    /// Clave pública con longitud incorrecta o punto inválido.
    ClaveInvalida(String),
    /// Firma con longitud incorrecta.
    FirmaInvalida(String),
    /// La firma no corresponde a esa clave y ese mensaje.
    FirmaNoVerifica,
    /// No hay raíz de armador configurada: no se puede verificar pertenencia.
    SinRaiz,
    /// La clave del par no está firmada por la raíz configurada.
    NoPerteneceALaFlota { clave: String },
    /// La flota exige v2 (raíz ML-DSA configurada) y el certificado es v1.
    CertificadoV1SinMlDsa,
    /// El certificado es v2 y falta la raíz ML-DSA para verificarlo.
    RaizMlDsaRequerida,
    /// La flota exige sello v2 (ML-DSA) y el sello es v1.
    SelloV1SinMlDsa,
    /// El sello es v2 y falta la clave ML-DSA para verificarlo.
    SelloMlDsaRequerida,
    /// Texto en hex mal formado.
    HexInvalido(String),
}

impl std::fmt::Display for ErrorIdentidad {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ErrorIdentidad::ClaveInvalida(m) => write!(f, "clave publica invalida: {m}"),
            ErrorIdentidad::FirmaInvalida(m) => write!(f, "firma invalida: {m}"),
            ErrorIdentidad::FirmaNoVerifica => write!(f, "la firma no corresponde a esa clave"),
            ErrorIdentidad::SinRaiz => {
                write!(f, "no hay raiz de armador configurada: no se puede verificar la flota")
            }
            ErrorIdentidad::NoPerteneceALaFlota { clave } => write!(
                f,
                "la clave {clave} NO esta firmada por la raiz del armador: no pertenece a esta flota"
            ),
            ErrorIdentidad::CertificadoV1SinMlDsa => write!(
                f,
                "certificado v1 (solo Ed25519) rechazado: esta flota exige v2 con ML-DSA"
            ),
            ErrorIdentidad::RaizMlDsaRequerida => write!(
                f,
                "certificado v2 con ML-DSA, pero falta raiz_armador_ml_dsa para verificarlo"
            ),
            ErrorIdentidad::SelloV1SinMlDsa => write!(
                f,
                "sello v1 (solo Ed25519) rechazado: se exige sello v2 con ML-DSA"
            ),
            ErrorIdentidad::SelloMlDsaRequerida => write!(
                f,
                "sello v2 con ML-DSA, pero falta la clave ML-DSA del firmante"
            ),
            ErrorIdentidad::HexInvalido(m) => write!(f, "hex invalido: {m}"),
        }
    }
}

impl std::error::Error for ErrorIdentidad {}

/// Identidad de un nodo: su par Ed25519 y su par ML-DSA-65.
///
/// La semilla maestra (32 bytes) sigue siendo **una sola**. Ed25519 se deriva
/// igual que siempre (compatibilidad con identidades existentes); ML-DSA-65 se
/// deriva de la misma semilla con HKDF y una etiqueta de dominio distinta.
pub struct Identidad {
    firmante: SigningKey,
    ml_dsa: MlDsaSigningKey<MlDsa65>,
}

impl Identidad {
    /// Genera una identidad nueva con entropía del sistema.
    pub fn generar() -> Self {
        let mut semilla = [0u8; CLAVE_PRIVADA_LEN];
        OsRng.fill_bytes(&mut semilla);
        Self::desde_semilla(&semilla)
    }

    /// Reconstruye la identidad desde su semilla (32 bytes).
    pub fn desde_semilla(semilla: &[u8; CLAVE_PRIVADA_LEN]) -> Self {
        let ml_seed = derivar_semilla_ml_dsa(semilla);
        Self {
            firmante: SigningKey::from_bytes(semilla),
            ml_dsa: MlDsaSigningKey::<MlDsa65>::from_seed(&MlDsaSeed::from(ml_seed)),
        }
    }

    /// Reconstruye desde hex (lo que se guarda en la PDB).
    pub fn desde_hex(hex: &str) -> Result<Self, ErrorIdentidad> {
        let bytes = hex_a_bytes(hex)?;
        if bytes.len() != CLAVE_PRIVADA_LEN {
            return Err(ErrorIdentidad::ClaveInvalida(format!(
                "semilla de {} bytes, se esperaban {CLAVE_PRIVADA_LEN}",
                bytes.len()
            )));
        }
        let mut s = [0u8; CLAVE_PRIVADA_LEN];
        s.copy_from_slice(&bytes);
        Ok(Self::desde_semilla(&s))
    }

    /// Clave pública del nodo (lo que se publica y se firma).
    pub fn clave_publica(&self) -> [u8; CLAVE_PUBLICA_LEN] {
        self.firmante.verifying_key().to_bytes()
    }

    /// Clave pública en hex (para la PDB y los anuncios).
    pub fn clave_publica_hex(&self) -> String {
        bytes_a_hex(&self.clave_publica())
    }

    /// Semilla en hex. **Es un secreto**: solo para persistirla.
    pub fn semilla_hex(&self) -> String {
        bytes_a_hex(&self.firmante.to_bytes())
    }

    /// Firma un mensaje.
    pub fn firmar(&self, mensaje: &[u8]) -> [u8; FIRMA_LEN] {
        self.firmante.sign(mensaje).to_bytes()
    }

    /// Firma en hex.
    pub fn firmar_hex(&self, mensaje: &[u8]) -> String {
        bytes_a_hex(&self.firmar(mensaje))
    }

    /// Carga la semilla desde un fichero (hex, 64 caracteres).
    ///
    /// ADR-003 manda que la semilla **no** viva en la PDB ni en el perfil: quien
    /// copie la base no debe llevarse la identidad del nodo. Se ignoran líneas
    /// en blanco y comentarios (`#`).
    pub fn desde_fichero(ruta: impl AsRef<std::path::Path>) -> std::io::Result<Identidad> {
        let txt = std::fs::read_to_string(ruta)?;
        let hex = txt
            .lines()
            .map(str::trim)
            .find(|l| !l.is_empty() && !l.starts_with('#'))
            .ok_or_else(|| {
                std::io::Error::new(
                    std::io::ErrorKind::InvalidData,
                    "fichero de semilla vacío",
                )
            })?;
        Identidad::desde_hex(hex).map_err(|e| {
            std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                format!("semilla inválida en el fichero: {e:?}"),
            )
        })
    }

    /// Guarda la semilla con permisos **0600** (Unix). En Windows el modo no
    /// aplica: la protección es la ACL de la carpeta.
    pub fn guardar_en_fichero(&self, ruta: impl AsRef<std::path::Path>) -> std::io::Result<()> {
        use std::io::Write;
        let mut opciones = std::fs::OpenOptions::new();
        opciones.create(true).write(true).truncate(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            opciones.mode(0o600);
        }
        let mut f = opciones.open(ruta)?;
        writeln!(f, "{}", self.semilla_hex())?;
        f.sync_all()?;
        Ok(())
    }

    /// Carga la identidad o la crea si no existe. Devuelve `(identidad, creada)`.
    pub fn cargar_o_crear(ruta: impl AsRef<std::path::Path>) -> std::io::Result<(Identidad, bool)> {
        let ruta = ruta.as_ref();
        if ruta.exists() {
            Ok((Identidad::desde_fichero(ruta)?, false))
        } else {
            let i = Identidad::generar();
            i.guardar_en_fichero(ruta)?;
            Ok((i, true))
        }
    }

    /// Clave pública ML-DSA-65 (1952 bytes).
    pub fn clave_publica_ml_dsa(&self) -> Vec<u8> {
        self.ml_dsa.verifying_key().to_bytes().as_slice().to_vec()
    }

    /// Clave pública ML-DSA-65 en hex (3904 caracteres).
    pub fn clave_publica_ml_dsa_hex(&self) -> String {
        bytes_a_hex(&self.clave_publica_ml_dsa())
    }

    /// Firma ML-DSA-65 (3309 bytes).
    pub fn firmar_ml_dsa(&self, mensaje: &[u8]) -> Vec<u8> {
        self.ml_dsa.sign(mensaje).to_bytes().as_slice().to_vec()
    }

    /// Firma ML-DSA-65 en hex (6618 caracteres).
    pub fn firmar_ml_dsa_hex(&self, mensaje: &[u8]) -> String {
        bytes_a_hex(&self.firmar_ml_dsa(mensaje))
    }

    /// Configuración de autenticación mutua para el handshake LUMEN.
    ///
    /// `peer_public` es la clave Ed25519 **esperada** del par (32 bytes).
    /// `peer_ml_dsa` es la clave ML-DSA-65 esperada (1952 bytes), si el par
    /// usa el modo híbrido PQC. Sin ella, la autenticación es solo Ed25519.
    pub fn auth_config(
        &self,
        peer_public: &[u8; 32],
        peer_ml_dsa: Option<&[u8]>,
    ) -> Result<lumen::handshake::AuthConfig, String> {
        let peer = VerifyingKey::from_bytes(peer_public)
            .map_err(|e| format!("clave publica del par invalida: {e}"))?;
        let mut cfg = lumen::handshake::AuthConfig::new(self.firmante.clone(), peer);
        if let Some(peer_bytes) = peer_ml_dsa {
            let peer_vk = ml_dsa_publica_desde_bytes(peer_bytes)
                .map_err(|e| format!("clave ML-DSA del par invalida: {e}"))?;
            let own = MlDsaSigningKey::<MlDsa65>::from_seed(&self.ml_dsa.to_seed());
            cfg = cfg.con_ml_dsa(own, peer_vk);
        }
        Ok(cfg)
    }

    /// Config multi-peer: N claves autorizadas (servidor/hub).
    ///
    /// La clave ML-DSA propia se incluye siempre; el handshake solo la usa
    /// para los peers cuya entrada tenga `ml_dsa`.
    pub fn auth_config_multi(
        &self,
        peers: Vec<lumen::handshake::PeerAuth>,
    ) -> lumen::handshake::AuthConfig {
        let own = MlDsaSigningKey::<MlDsa65>::from_seed(&self.ml_dsa.to_seed());
        lumen::handshake::AuthConfig::with_peers(self.firmante.clone(), Some(own), peers)
    }
}

/// Verifica una firma con una clave pública.
pub fn verificar(
    clave_publica: &[u8],
    mensaje: &[u8],
    firma: &[u8],
) -> Result<(), ErrorIdentidad> {
    if clave_publica.len() != CLAVE_PUBLICA_LEN {
        return Err(ErrorIdentidad::ClaveInvalida(format!(
            "{} bytes, se esperaban {CLAVE_PUBLICA_LEN}",
            clave_publica.len()
        )));
    }
    if firma.len() != FIRMA_LEN {
        return Err(ErrorIdentidad::FirmaInvalida(format!(
            "{} bytes, se esperaban {FIRMA_LEN}",
            firma.len()
        )));
    }
    let mut c = [0u8; CLAVE_PUBLICA_LEN];
    c.copy_from_slice(clave_publica);
    let vk = VerifyingKey::from_bytes(&c)
        .map_err(|e| ErrorIdentidad::ClaveInvalida(e.to_string()))?;
    let mut f = [0u8; FIRMA_LEN];
    f.copy_from_slice(firma);
    let sig = Signature::from_bytes(&f);
    vk.verify(mensaje, &sig)
        .map_err(|_| ErrorIdentidad::FirmaNoVerifica)
}

/// Verifica una firma en hex.
pub fn verificar_hex(clave_hex: &str, mensaje: &[u8], firma_hex: &str) -> Result<(), ErrorIdentidad> {
    let clave = hex_a_bytes(clave_hex)?;
    let firma = hex_a_bytes(firma_hex)?;
    verificar(&clave, mensaje, &firma)
}

// ── ML-DSA-65 (FIPS 204) ────────────────────────────────────────────────────

/// Reconstruye una clave pública ML-DSA-65 desde sus 1952 bytes.
pub fn ml_dsa_publica_desde_bytes(
    bytes: &[u8],
) -> Result<MlDsaVerifyingKey<MlDsa65>, ErrorIdentidad> {
    let enc: EncodedVerifyingKey<MlDsa65> = bytes.try_into().map_err(|_| {
        ErrorIdentidad::ClaveInvalida(format!(
            "ML-DSA de {} bytes, se esperaban {CLAVE_PUBLICA_ML_DSA_LEN}",
            bytes.len()
        ))
    })?;
    Ok(MlDsaVerifyingKey::<MlDsa65>::new(&enc))
}

/// Reconstruye una clave pública ML-DSA-65 desde hex.
pub fn ml_dsa_publica_desde_hex(
    hex: &str,
) -> Result<MlDsaVerifyingKey<MlDsa65>, ErrorIdentidad> {
    let bytes = hex_a_bytes(hex)?;
    ml_dsa_publica_desde_bytes(&bytes)
}

/// Verifica una firma ML-DSA-65.
pub fn verificar_ml_dsa(
    clave_publica: &[u8],
    mensaje: &[u8],
    firma: &[u8],
) -> Result<(), ErrorIdentidad> {
    let vk = ml_dsa_publica_desde_bytes(clave_publica)?;
    if firma.len() != FIRMA_ML_DSA_LEN {
        return Err(ErrorIdentidad::FirmaInvalida(format!(
            "{} bytes, se esperaban {FIRMA_ML_DSA_LEN}",
            firma.len()
        )));
    }
    let sig = MlDsaSignature::<MlDsa65>::try_from(firma)
        .map_err(|e| ErrorIdentidad::FirmaInvalida(e.to_string()))?;
    vk.verify(mensaje, &sig)
        .map_err(|_| ErrorIdentidad::FirmaNoVerifica)
}

/// Verifica una firma ML-DSA-65 en hex.
pub fn verificar_ml_dsa_hex(
    clave_hex: &str,
    mensaje: &[u8],
    firma_hex: &str,
) -> Result<(), ErrorIdentidad> {
    let clave = hex_a_bytes(clave_hex)?;
    let firma = hex_a_bytes(firma_hex)?;
    verificar_ml_dsa(&clave, mensaje, &firma)
}

/// Deriva la semilla ML-DSA-65 de la semilla maestra del nodo.
///
/// Se usa HKDF con una etiqueta de dominio distinta de la de Ed25519. La
/// semilla maestra NO se usa directamente como semilla ML-DSA: así ambas
/// claves son independientes aunque compartan el mismo secreto de origen.
fn derivar_semilla_ml_dsa(master: &[u8; CLAVE_PRIVADA_LEN]) -> [u8; 32] {
    let hk = Hkdf::<Sha256>::new(Some(b"lumen-identity-v1"), master);
    let mut out = [0u8; 32];
    hk.expand(b"ml-dsa-65", &mut out)
        .expect("HKDF-SHA256 con salida de 32 bytes no puede fallar");
    out
}

// ── Raíz de armador ────────────────────────────────────────────────────────

/// El certificado de flota: una clave de barco firmada por la raíz del armador.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CertificadoFlota {
    /// Nombre del armador (informativo, va dentro de lo firmado).
    pub armador: String,
    /// Identificador del barco (informativo, va dentro de lo firmado).
    pub barco: String,
    /// Clave pública del barco, en hex.
    pub clave_barco: String,
    /// Firma de la raíz sobre el mensaje canónico (Ed25519).
    pub firma_raiz: String,
    /// Firma ML-DSA-65 de la raíz sobre el mismo mensaje canónico.
    /// `None` = certificado v1 (solo Ed25519).
    pub firma_ml_dsa_raiz: Option<String>,
}

impl CertificadoFlota {
    /// Mensaje canónico que se firma.
    ///
    /// Se construye con un formato explícito y separado para que no haya
    /// ambigüedad: si se concatenara sin separadores, "ab"+"c" y "a"+"bc"
    /// darían el mismo mensaje y una firma valdría para otro certificado.
    pub fn mensaje_canonico(armador: &str, barco: &str, clave_barco_hex: &str) -> Vec<u8> {
        format!(
            "LUMEN-FLOTA/v1\narmador:{armador}\nbarco:{barco}\nclave:{clave_barco_hex}"
        )
        .into_bytes()
    }

    /// Mensaje canónico v2 (incluye la versión explícita).
    pub fn mensaje_canonico_v2(armador: &str, barco: &str, clave_barco_hex: &str) -> Vec<u8> {
        format!(
            "LUMEN-FLOTA/v2\narmador:{armador}\nbarco:{barco}\nclave:{clave_barco_hex}"
        )
        .into_bytes()
    }

    /// Crea un certificado v2: la raíz firma con Ed25519 **y** ML-DSA-65.
    pub fn emitir(
        raiz: &Identidad,
        armador: &str,
        barco: &str,
        clave_barco_hex: &str,
    ) -> Result<Self, ErrorIdentidad> {
        let clave = hex_a_bytes(clave_barco_hex)?;
        if clave.len() != CLAVE_PUBLICA_LEN {
            return Err(ErrorIdentidad::ClaveInvalida(format!(
                "clave del barco de {} bytes, se esperaban {CLAVE_PUBLICA_LEN}",
                clave.len()
            )));
        }
        let msg = Self::mensaje_canonico_v2(armador, barco, clave_barco_hex);
        Ok(Self {
            armador: armador.to_string(),
            barco: barco.to_string(),
            clave_barco: clave_barco_hex.to_lowercase(),
            firma_raiz: raiz.firmar_hex(&msg),
            firma_ml_dsa_raiz: Some(raiz.firmar_ml_dsa_hex(&msg)),
        })
    }

    /// Crea un certificado v1 (solo Ed25519), para compatibilidad/pruebas.
    pub fn emitir_v1(
        raiz: &Identidad,
        armador: &str,
        barco: &str,
        clave_barco_hex: &str,
    ) -> Result<Self, ErrorIdentidad> {
        let clave = hex_a_bytes(clave_barco_hex)?;
        if clave.len() != CLAVE_PUBLICA_LEN {
            return Err(ErrorIdentidad::ClaveInvalida(format!(
                "clave del barco de {} bytes, se esperaban {CLAVE_PUBLICA_LEN}",
                clave.len()
            )));
        }
        let msg = Self::mensaje_canonico(armador, barco, clave_barco_hex);
        Ok(Self {
            armador: armador.to_string(),
            barco: barco.to_string(),
            clave_barco: clave_barco_hex.to_lowercase(),
            firma_raiz: raiz.firmar_hex(&msg),
            firma_ml_dsa_raiz: None,
        })
    }

    /// Verifica solo la firma Ed25519 de la raíz.
    ///
    /// Para un certificado v2 esto **no** comprueba la firma ML-DSA; usa
    /// `verificar_con_raiz_completa` en cualquier camino de seguridad.
    pub fn verificar_con_raiz(&self, raiz_clave_publica_hex: &str) -> Result<(), ErrorIdentidad> {
        let msg = if self.firma_ml_dsa_raiz.is_some() {
            Self::mensaje_canonico_v2(&self.armador, &self.barco, &self.clave_barco)
        } else {
            Self::mensaje_canonico(&self.armador, &self.barco, &self.clave_barco)
        };
        verificar_hex(raiz_clave_publica_hex, &msg, &self.firma_raiz)
            .map_err(|_| ErrorIdentidad::NoPerteneceALaFlota {
                clave: self.clave_barco.clone(),
            })
    }

    /// Verificación completa: Ed25519 + ML-DSA-65 cuando el certificado es v2.
    ///
    /// - v1 + raíz ML-DSA configurada → se rechaza (no hay downgrade).
    /// - v2 sin raíz ML-DSA → se rechaza (no se puede comprobar la firma PQC).
    /// - v2 + raíz ML-DSA → se comprueban **ambas** firmas.
    pub fn verificar_con_raiz_completa(
        &self,
        raiz_clave_publica_hex: &str,
        raiz_ml_dsa_hex: Option<&str>,
    ) -> Result<(), ErrorIdentidad> {
        match (&self.firma_ml_dsa_raiz, raiz_ml_dsa_hex) {
            (None, Some(_)) => Err(ErrorIdentidad::CertificadoV1SinMlDsa),
            (None, None) => self.verificar_con_raiz(raiz_clave_publica_hex),
            (Some(_), None) => Err(ErrorIdentidad::RaizMlDsaRequerida),
            (Some(firma_ml), Some(root_ml)) => {
                self.verificar_con_raiz(raiz_clave_publica_hex)?;
                let msg =
                    Self::mensaje_canonico_v2(&self.armador, &self.barco, &self.clave_barco);
                verificar_ml_dsa_hex(root_ml, &msg, firma_ml)
                    .map_err(|_| ErrorIdentidad::FirmaNoVerifica)
            }
        }
    }

    /// Serializa a texto plano. v2 lleva prefijo y cinco campos tras él;
    /// v1 conserva `armador|barco|clave|firma`.
    pub fn a_texto(&self) -> String {
        match &self.firma_ml_dsa_raiz {
            Some(ml) => format!(
                "LUMEN-FLOTA/v2|{}|{}|{}|{}|{}",
                self.armador, self.barco, self.clave_barco, self.firma_raiz, ml
            ),
            None => format!(
                "{}|{}|{}|{}",
                self.armador, self.barco, self.clave_barco, self.firma_raiz
            ),
        }
    }

    /// Parsea v1 (4 campos) o v2 (`LUMEN-FLOTA/v2|` + 5 campos).
    pub fn desde_texto(texto: &str) -> Result<Self, ErrorIdentidad> {
        let texto = texto.trim();
        if let Some(resto) = texto.strip_prefix("LUMEN-FLOTA/v2|") {
            let c: Vec<&str> = resto.split('|').collect();
            if c.len() != 5 {
                return Err(ErrorIdentidad::FirmaInvalida(format!(
                    "certificado v2 con {} campos, se esperaban 5",
                    c.len()
                )));
            }
            return Ok(Self {
                armador: c[0].to_string(),
                barco: c[1].to_string(),
                clave_barco: c[2].to_string(),
                firma_raiz: c[3].to_string(),
                firma_ml_dsa_raiz: Some(c[4].to_string()),
            });
        }
        let c: Vec<&str> = texto.split('|').collect();
        if c.len() != 4 {
            return Err(ErrorIdentidad::FirmaInvalida(format!(
                "certificado con {} campos, se esperaban 4",
                c.len()
            )));
        }
        Ok(Self {
            armador: c[0].to_string(),
            barco: c[1].to_string(),
            clave_barco: c[2].to_string(),
            firma_raiz: c[3].to_string(),
            firma_ml_dsa_raiz: None,
        })
    }
}

/// Verifica que una clave de barco pertenece a la flota Y que firmó un mensaje.
///
/// Es la comprobación completa que hace falta al recibir un anuncio o una
/// muestra: la firma tiene que ser del barco, y la clave del barco tiene que
/// colgar de la raíz del armador.
pub fn verificar_miembro(
    certificado: &CertificadoFlota,
    raiz_clave_publica_hex: &str,
    mensaje: &[u8],
    firma_hex: &str,
) -> Result<(), ErrorIdentidad> {
    // 1. ¿La raíz del armador emitió este certificado?
    certificado.verificar_con_raiz(raiz_clave_publica_hex)?;
    // 2. ¿Esta firma la hizo la clave de ese certificado?
    verificar_hex(&certificado.clave_barco, mensaje, firma_hex)
}

/// Variante completa: exige también la firma ML-DSA de la raíz en certificados v2.
pub fn verificar_miembro_completa(
    certificado: &CertificadoFlota,
    raiz_clave_publica_hex: &str,
    raiz_ml_dsa_hex: Option<&str>,
    mensaje: &[u8],
    firma_hex: &str,
) -> Result<(), ErrorIdentidad> {
    certificado.verificar_con_raiz_completa(raiz_clave_publica_hex, raiz_ml_dsa_hex)?;
    verificar_hex(&certificado.clave_barco, mensaje, firma_hex)
}

// ── Hex ────────────────────────────────────────────────────────────────────

/// Decodifica una clave pública en hex a sus bytes.
///
/// Expuesta porque el receptor de hechos necesita la clave del certificado en
/// bytes para verificar los sellos, y duplicar el decodificador de hex en otro
/// módulo es pedir que se desincronicen.
pub fn hex_a_bytes_publico(hex: &str) -> Result<Vec<u8>, ErrorIdentidad> {
    hex_a_bytes(hex)
}

fn hex_a_bytes(hex: &str) -> Result<Vec<u8>, ErrorIdentidad> {
    let limpio: String = hex.chars().filter(|c| !c.is_whitespace()).collect();
    if limpio.len() % 2 != 0 {
        return Err(ErrorIdentidad::HexInvalido("longitud impar".into()));
    }
    let mut out = Vec::with_capacity(limpio.len() / 2);
    let bytes = limpio.as_bytes();
    for i in (0..bytes.len()).step_by(2) {
        let par = std::str::from_utf8(&bytes[i..i + 2])
            .map_err(|_| ErrorIdentidad::HexInvalido("no es ascii".into()))?;
        let b = u8::from_str_radix(par, 16)
            .map_err(|_| ErrorIdentidad::HexInvalido(par.to_string()))?;
        out.push(b);
    }
    Ok(out)
}

fn bytes_a_hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn la_semilla_va_y_vuelve_por_fichero() {
        let dir = std::env::temp_dir().join(format!("lumen_id_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let ruta = dir.join("clave.key");

        let a = Identidad::generar();
        a.guardar_en_fichero(&ruta).unwrap();
        let b = Identidad::desde_fichero(&ruta).unwrap();
        assert_eq!(a.clave_publica(), b.clave_publica());

        // En Unix la semilla no debe ser legible por el resto del mundo.
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let modo = std::fs::metadata(&ruta).unwrap().permissions().mode() & 0o777;
            assert_eq!(modo, 0o600, "la semilla debe quedar en 0600");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn cargar_o_crear_crea_una_vez_y_reutiliza() {
        let dir = std::env::temp_dir().join(format!("lumen_id_cc_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let ruta = dir.join("clave.key");
        let _ = std::fs::remove_file(&ruta);

        let (a, creada) = Identidad::cargar_o_crear(&ruta).unwrap();
        assert!(creada, "la primera vez debe crearla");
        let (b, creada2) = Identidad::cargar_o_crear(&ruta).unwrap();
        assert!(!creada2, "la segunda debe reutilizarla");
        assert_eq!(a.clave_publica(), b.clave_publica());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn un_fichero_de_semilla_corrupto_da_error() {
        let dir = std::env::temp_dir().join(format!("lumen_id_bad_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let ruta = dir.join("mala.key");
        std::fs::write(&ruta, "esto no es hex\n").unwrap();
        assert!(Identidad::desde_fichero(&ruta).is_err());
        // Sin líneas útiles (sólo comentarios) también es error, no identidad nueva.
        std::fs::write(&ruta, "# comentario\n\n").unwrap();
        assert!(Identidad::desde_fichero(&ruta).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn identidad_genera_clave_de_32_bytes() {
        let id = Identidad::generar();
        assert_eq!(id.clave_publica().len(), CLAVE_PUBLICA_LEN);
        assert_eq!(id.clave_publica_hex().len(), 64);
    }

    #[test]
    fn dos_identidades_son_distintas() {
        assert_ne!(
            Identidad::generar().clave_publica_hex(),
            Identidad::generar().clave_publica_hex()
        );
    }

    #[test]
    fn firmar_y_verificar() {
        let id = Identidad::generar();
        let msg = b"^FLOTA(BARCO,lat,1)=41.38";
        let firma = id.firmar(msg);
        assert!(verificar(&id.clave_publica(), msg, &firma).is_ok());
    }

    #[test]
    fn firma_de_otro_mensaje_no_vale() {
        let id = Identidad::generar();
        let firma = id.firmar(b"mensaje A");
        assert_eq!(
            verificar(&id.clave_publica(), b"mensaje B", &firma).unwrap_err(),
            ErrorIdentidad::FirmaNoVerifica
        );
    }

    #[test]
    fn firma_de_otra_identidad_no_vale() {
        let a = Identidad::generar();
        let b = Identidad::generar();
        let firma = a.firmar(b"x");
        assert_eq!(
            verificar(&b.clave_publica(), b"x", &firma).unwrap_err(),
            ErrorIdentidad::FirmaNoVerifica
        );
    }

    #[test]
    fn semilla_ida_y_vuelta() {
        let id = Identidad::generar();
        let hex = id.semilla_hex();
        let id2 = Identidad::desde_hex(&hex).expect("desde hex");
        assert_eq!(id.clave_publica_hex(), id2.clave_publica_hex());
        // Y firma igual (misma clave privada).
        assert_eq!(id.firmar(b"x"), id2.firmar(b"x"));
    }

    #[test]
    fn ml_dsa_se_deriva_de_la_misma_semilla() {
        let id = Identidad::generar();
        let id2 = Identidad::desde_hex(&id.semilla_hex()).expect("desde hex");
        assert_eq!(id.clave_publica_ml_dsa_hex(), id2.clave_publica_ml_dsa_hex());
        assert_eq!(id.clave_publica_ml_dsa().len(), CLAVE_PUBLICA_ML_DSA_LEN);
    }

    #[test]
    fn ml_dsa_firma_y_verifica() {
        let id = Identidad::generar();
        let msg = b"LUMEN-AUTH/v2\ntranscript";
        let firma = id.firmar_ml_dsa(msg);
        assert_eq!(firma.len(), FIRMA_ML_DSA_LEN);
        assert!(verificar_ml_dsa(&id.clave_publica_ml_dsa(), msg, &firma).is_ok());
    }

    #[test]
    fn ml_dsa_firma_de_otro_mensaje_no_vale() {
        let id = Identidad::generar();
        let firma = id.firmar_ml_dsa(b"mensaje A");
        assert_eq!(
            verificar_ml_dsa(&id.clave_publica_ml_dsa(), b"mensaje B", &firma).unwrap_err(),
            ErrorIdentidad::FirmaNoVerifica
        );
    }

    #[test]
    fn ml_dsa_firma_de_otra_identidad_no_vale() {
        let a = Identidad::generar();
        let b = Identidad::generar();
        let firma = a.firmar_ml_dsa(b"x");
        assert_eq!(
            verificar_ml_dsa(&b.clave_publica_ml_dsa(), b"x", &firma).unwrap_err(),
            ErrorIdentidad::FirmaNoVerifica
        );
    }

    #[test]
    fn semilla_de_longitud_mala_se_rechaza() {
        assert!(Identidad::desde_hex("abcd").is_err());
        assert!(Identidad::desde_hex(&"zz".repeat(32)).is_err());
    }

    #[test]
    fn clave_publica_de_longitud_mala_no_verifica() {
        assert!(matches!(
            verificar(&[0u8; 16], b"x", &[0u8; 64]),
            Err(ErrorIdentidad::ClaveInvalida(_))
        ));
    }

    #[test]
    fn firma_de_longitud_mala_no_verifica() {
        let id = Identidad::generar();
        assert!(matches!(
            verificar(&id.clave_publica(), b"x", &[0u8; 10]),
            Err(ErrorIdentidad::FirmaInvalida(_))
        ));
    }

    // ── Certificado de flota ─────────────────────────────────────
    #[test]
    fn el_armador_emite_y_verifica_un_certificado() {
        let raiz = Identidad::generar();
        let barco = Identidad::generar();
        let cert = CertificadoFlota::emitir(
            &raiz,
            "Armadora Ejemplo",
            "BARCO-A",
            &barco.clave_publica_hex(),
        )
        .expect("emitir");
        assert!(cert.verificar_con_raiz(&raiz.clave_publica_hex()).is_ok());
    }

    #[test]
    fn una_raiz_distinta_no_valida_el_certificado() {
        let raiz = Identidad::generar();
        let otra_raiz = Identidad::generar();
        let barco = Identidad::generar();
        let cert = CertificadoFlota::emitir(&raiz, "A", "B", &barco.clave_publica_hex()).unwrap();
        // Otra flota no debe aceptar a este barco.
        assert!(matches!(
            cert.verificar_con_raiz(&otra_raiz.clave_publica_hex()),
            Err(ErrorIdentidad::NoPerteneceALaFlota { .. })
        ));
    }

    #[test]
    fn un_certificado_manipulado_no_verifica() {
        let raiz = Identidad::generar();
        let barco = Identidad::generar();
        let mut cert =
            CertificadoFlota::emitir(&raiz, "A", "B", &barco.clave_publica_hex()).unwrap();
        // Cambiar el nombre del barco invalida la firma (va dentro del canónico).
        cert.barco = "BARCO-PIRATA".into();
        assert!(cert.verificar_con_raiz(&raiz.clave_publica_hex()).is_err());
    }

    #[test]
    fn cambiar_la_clave_del_barco_invalida_la_firma() {
        let raiz = Identidad::generar();
        let barco = Identidad::generar();
        let otro = Identidad::generar();
        let mut cert =
            CertificadoFlota::emitir(&raiz, "A", "B", &barco.clave_publica_hex()).unwrap();
        cert.clave_barco = otro.clave_publica_hex();
        assert!(cert.verificar_con_raiz(&raiz.clave_publica_hex()).is_err());
    }

    /// El mensaje canónico tiene separadores: "ab"+"c" no debe colisionar con
    /// "a"+"bc".
    #[test]
    fn el_mensaje_canonico_no_es_ambiguo() {
        let m1 = CertificadoFlota::mensaje_canonico("ab", "c", "00");
        let m2 = CertificadoFlota::mensaje_canonico("a", "bc", "00");
        assert_ne!(m1, m2);
    }

    #[test]
    fn certificado_ida_y_vuelta_por_texto() {
        let raiz = Identidad::generar();
        let barco = Identidad::generar();
        let cert = CertificadoFlota::emitir(&raiz, "Armadora", "B-1", &barco.clave_publica_hex())
            .unwrap();
        let texto = cert.a_texto();
        assert_eq!(CertificadoFlota::desde_texto(&texto).unwrap(), cert);
        assert!(cert.verificar_con_raiz(&raiz.clave_publica_hex()).is_ok());
    }

    #[test]
    fn certificado_con_campos_de_menos_no_parsea() {
        assert!(CertificadoFlota::desde_texto("a|b|c").is_err());
        assert!(CertificadoFlota::desde_texto("").is_err());
    }

    // ── La comprobación completa ─────────────────────────────────
    #[test]
    fn miembro_de_la_flota_con_firma_buena() {
        let raiz = Identidad::generar();
        let barco = Identidad::generar();
        let cert =
            CertificadoFlota::emitir(&raiz, "Armadora", "B-1", &barco.clave_publica_hex()).unwrap();
        let msg = b"^FLOTA(B-1,lat,1)=41.38";
        let firma = barco.firmar_hex(msg);
        assert!(verificar_miembro(&cert, &raiz.clave_publica_hex(), msg, &firma).is_ok());
    }

    #[test]
    fn un_barco_ajeno_no_puede_firmar_como_si_fuera_de_la_flota() {
        let raiz = Identidad::generar();
        let barco = Identidad::generar();
        let impostor = Identidad::generar();
        let cert =
            CertificadoFlota::emitir(&raiz, "Armadora", "B-1", &barco.clave_publica_hex()).unwrap();
        let msg = b"^FLOTA(B-1,lat,1)=0";
        // El impostor firma con SU clave, no con la del barco del certificado.
        let firma_impostor = impostor.firmar_hex(msg);
        assert_eq!(
            verificar_miembro(&cert, &raiz.clave_publica_hex(), msg, &firma_impostor).unwrap_err(),
            ErrorIdentidad::FirmaNoVerifica
        );
    }

    #[test]
    fn un_certificado_de_otra_flota_se_rechaza_aunque_la_firma_sea_buena() {
        let raiz = Identidad::generar();
        let otra_raiz = Identidad::generar();
        let barco = Identidad::generar();
        // El certificado lo emite OTRA raíz.
        let cert =
            CertificadoFlota::emitir(&otra_raiz, "Otra", "B-9", &barco.clave_publica_hex()).unwrap();
        let msg = b"x";
        let firma = barco.firmar_hex(msg);
        // Nuestra raíz no debe aceptarlo.
        assert!(matches!(
            verificar_miembro(&cert, &raiz.clave_publica_hex(), msg, &firma),
            Err(ErrorIdentidad::NoPerteneceALaFlota { .. })
        ));
    }

    #[test]
    fn certificado_v2_verifica_ed_y_ml_dsa() {
        let raiz = Identidad::generar();
        let barco = Identidad::generar();
        let cert =
            CertificadoFlota::emitir(&raiz, "Armadora", "B-2", &barco.clave_publica_hex()).unwrap();
        assert!(cert.firma_ml_dsa_raiz.is_some());
        assert!(cert
            .verificar_con_raiz_completa(
                &raiz.clave_publica_hex(),
                Some(&raiz.clave_publica_ml_dsa_hex())
            )
            .is_ok());
    }

    #[test]
    fn certificado_v2_sin_raiz_ml_se_rechaza() {
        let raiz = Identidad::generar();
        let barco = Identidad::generar();
        let cert =
            CertificadoFlota::emitir(&raiz, "Armadora", "B-2", &barco.clave_publica_hex()).unwrap();
        assert_eq!(
            cert.verificar_con_raiz_completa(&raiz.clave_publica_hex(), None)
                .unwrap_err(),
            ErrorIdentidad::RaizMlDsaRequerida
        );
    }

    #[test]
    fn certificado_v1_se_rechaza_si_la_flota_exige_ml_dsa() {
        let raiz = Identidad::generar();
        let barco = Identidad::generar();
        let cert =
            CertificadoFlota::emitir_v1(&raiz, "Armadora", "B-2", &barco.clave_publica_hex())
                .unwrap();
        assert_eq!(
            cert.verificar_con_raiz_completa(
                &raiz.clave_publica_hex(),
                Some(&raiz.clave_publica_ml_dsa_hex())
            )
            .unwrap_err(),
            ErrorIdentidad::CertificadoV1SinMlDsa
        );
    }

    #[test]
    fn certificado_v2_con_firma_ml_manipulada_se_rechaza() {
        let raiz = Identidad::generar();
        let barco = Identidad::generar();
        let mut cert =
            CertificadoFlota::emitir(&raiz, "Armadora", "B-2", &barco.clave_publica_hex()).unwrap();
        let mut f = cert.firma_ml_dsa_raiz.take().unwrap();
        let primero = f.remove(0);
        f.insert(0, if primero == '0' { '1' } else { '0' });
        cert.firma_ml_dsa_raiz = Some(f);
        assert_eq!(
            cert.verificar_con_raiz_completa(
                &raiz.clave_publica_hex(),
                Some(&raiz.clave_publica_ml_dsa_hex())
            )
            .unwrap_err(),
            ErrorIdentidad::FirmaNoVerifica
        );
    }

    #[test]
    fn certificado_v2_ida_y_vuelta_por_texto() {
        let raiz = Identidad::generar();
        let barco = Identidad::generar();
        let cert =
            CertificadoFlota::emitir(&raiz, "Armadora", "B-2", &barco.clave_publica_hex()).unwrap();
        let texto = cert.a_texto();
        assert!(texto.starts_with("LUMEN-FLOTA/v2|"));
        assert_eq!(CertificadoFlota::desde_texto(&texto).unwrap(), cert);
    }
}
