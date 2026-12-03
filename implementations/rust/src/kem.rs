//! ML-KEM-768 (FIPS 203) — piezas para el handshake híbrido X25519 + ML-KEM.
//!
//! El KEM aporta la parte post-cuántica: un adversario que grabe hoy y tenga un
//! ordenador cuántico mañana no puede derivar el secreto de sesión a partir del
//! X25519. El X25519 se mantiene para que la seguridad no dependa solo de la
//! confianza en los retículos (defensa en profundidad, como X25519MLKEM768 en
//! TLS 1.3).
//!
//! La combinatoria es HKDF-SHA256 sobre `x25519_ss || mlkem_ss` con etiquetas
//! de dominio propias. No se usa el secreto KEM en crudo.

use hkdf::Hkdf;
use kem::{Decapsulate, Encapsulate};
use ml_kem::kem::{DecapsulationKey, EncapsulationKey};
use ml_kem::{
    Ciphertext, Encoded, EncodedSizeUser, KemCore, MlKem768, MlKem768Params, SharedKey,
};
use sha2::Sha256;

/// Par de claves ML-KEM-768 de una sesión (el cliente genera el suyo).
pub struct KemKeypair {
    pub dk: DecapsulationKey<MlKem768Params>,
    pub ek: EncapsulationKey<MlKem768Params>,
}

/// Genera un par ML-KEM-768 efímero.
pub fn generate() -> KemKeypair {
    let (dk, ek) = MlKem768::generate(&mut rand::rngs::OsRng);
    KemKeypair { dk, ek }
}

/// Clave pública de encapsulación en bytes (1184 B para ML-KEM-768).
pub fn ek_bytes(kp: &KemKeypair) -> Vec<u8> {
    kp.ek.as_bytes().as_slice().to_vec()
}

/// Encapsula un secreto contra la clave pública del cliente.
///
/// Devuelve `(ciphertext, shared_secret)`. El ciphertext va en el ACK; el
/// cliente lo decapsula con su clave privada.
pub fn encapsulate(ek_bytes_in: &[u8]) -> Result<(Vec<u8>, [u8; 32]), String> {
    let encoded: Encoded<EncapsulationKey<MlKem768Params>> = ek_bytes_in
        .try_into()
        .map_err(|_| format!("ML-KEM ek de tamano invalido: {}", ek_bytes_in.len()))?;
    let ek = EncapsulationKey::<MlKem768Params>::from_bytes(&encoded);
    let (ct, ss): (Ciphertext<MlKem768>, SharedKey<MlKem768>) = ek
        .encapsulate(&mut rand::rngs::OsRng)
        .map_err(|e| format!("ML-KEM encapsulate: {e:?}"))?;
    let ss: [u8; 32] = ss
        .as_slice()
        .try_into()
        .map_err(|_| "ML-KEM shared secret de longitud invalida".to_string())?;
    Ok((ct.as_slice().to_vec(), ss))
}

/// Decapsula el ciphertext del servidor con la clave privada del cliente.
pub fn decapsulate(
    dk: &DecapsulationKey<MlKem768Params>,
    ct_bytes: &[u8],
) -> Result<[u8; 32], String> {
    let ct: Ciphertext<MlKem768> = ct_bytes
        .try_into()
        .map_err(|_| format!("ML-KEM ct de tamano invalido: {}", ct_bytes.len()))?;
    let ss: SharedKey<MlKem768> = dk
        .decapsulate(&ct)
        .map_err(|_| "ML-KEM decapsulate fallo".to_string())?;
    ss.as_slice()
        .try_into()
        .map_err(|_| "ML-KEM shared secret de longitud invalida".to_string())
}

/// Deriva el secreto híbrido X25519 + ML-KEM-768.
///
/// `HKDF-SHA256(salt = "lumen-hybrid-v1", ikm = x25519_ss || mlkem_ss)`.
/// Si cualquiera de los dos secretos es distinto, el resultado es distinto:
/// no hay forma de que un atacante que rompa solo uno de los dos controle la
/// sesión.
pub fn derive_hybrid(x25519_ss: &[u8; 32], mlkem_ss: &[u8; 32]) -> [u8; 32] {
    let mut ikm = [0u8; 64];
    ikm[..32].copy_from_slice(x25519_ss);
    ikm[32..].copy_from_slice(mlkem_ss);
    let hkdf = Hkdf::<Sha256>::new(Some(b"lumen-hybrid-v1"), &ikm);
    let mut out = [0u8; 32];
    hkdf.expand(b"lumen-x25519-mlkem768", &mut out)
        .expect("HKDF expand no falla con 32 bytes");
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encapsular_y_decapsular_da_el_mismo_secreto() {
        let kp = generate();
        let ek = ek_bytes(&kp);
        let (ct, ss_env) = encapsulate(&ek).expect("encapsular");
        let ss_dec = decapsulate(&kp.dk, &ct).expect("decapsular");
        assert_eq!(ss_env, ss_dec);
    }

    #[test]
    fn ciphertext_corrupto_no_da_el_mismo_secreto() {
        let kp = generate();
        let ek = ek_bytes(&kp);
        let (mut ct, ss_env) = encapsulate(&ek).expect("encapsular");
        let last = ct.len() - 1;
        ct[last] ^= 0xFF;
        let ss_dec = decapsulate(&kp.dk, &ct).expect("ML-KEM no falla, devuelve otro secreto");
        assert_ne!(ss_env, ss_dec, "un ct alterado no puede dar el mismo secreto");
    }

    #[test]
    fn hibrido_cambia_si_cambia_cualquiera_de_los_dos() {
        let a = [1u8; 32];
        let b = [2u8; 32];
        let c = [3u8; 32];
        let base = derive_hybrid(&a, &b);
        assert_ne!(base, derive_hybrid(&c, &b));
        assert_ne!(base, derive_hybrid(&a, &c));
    }
}
