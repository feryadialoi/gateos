//! Cryptographic primitives: AES-256-GCM envelope encryption for provider
//! credentials and secure token generation/hashing for sessions and gateway
//! credentials (SECURITY-SENSITIVE — changes require review).
//!
//! Envelope format: `v1:{key_id}:{base64url(nonce || ciphertext || tag)}`
//! - nonce: 96 bits, random per encryption
//! - master keys are supplied externally via env, never stored in PostgreSQL

use aes_gcm::aead::Aead;
use aes_gcm::{Aes256Gcm, KeyInit, Nonce};
use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use rand::TryRngCore;
use sha2::{Digest, Sha256};

const NONCE_LEN: usize = 12;
const KEY_LEN: usize = 32;
const ENVELOPE_VERSION: &str = "v1";

#[derive(Debug, thiserror::Error)]
pub enum CryptoError {
    #[error("no encryption key configured")]
    NoKey,
    #[error("malformed envelope: {0}")]
    Malformed(&'static str),
    #[error("unknown key id: {0}")]
    UnknownKeyId(String),
    #[error("encryption failed")]
    Encrypt,
    #[error("base64 decode failed")]
    Base64,
    #[error("invalid version tag: {0}")]
    Version(String),
}

/// A set of encryption keys; the first entry encrypts, all entries decrypt.
/// Supports rotations: add a new key at the front, keep the old one for decrypts.
#[derive(Debug, Clone)]
pub struct CryptoKeys {
    pub active_key_id: String,
    keys: Vec<(String, [u8; KEY_LEN])>,
}

impl CryptoKeys {
    /// Parses `REACTED_KEYS_B64`: comma-separated base64 keys, optionally
    /// `id=base64` entries (default id is the configured active key id).
    pub fn parse(raw: &str, active_key_id: &str) -> Result<Self, CryptoError> {
        let mut keys = Vec::new();
        let mut active: Option<String> = None;
        for part in raw.split(',') {
            let part = part.trim();
            if part.is_empty() {
                continue;
            }
            let (id, b64) = match part.split_once('=') {
                Some((id, b64)) => (id.trim().to_string(), b64.trim()),
                None => (active_key_id.to_string(), part),
            };
            let key = URL_SAFE_NO_PAD
                .decode(b64)
                .or_else(|_| base64::engine::general_purpose::STANDARD.decode(b64))
                .map_err(|_| CryptoError::Base64)?
                .try_into()
                .map_err(|_| CryptoError::Malformed("key must be 32 bytes"))?;
            if keys
                .iter()
                .any(|(existing, _): &(String, [u8; KEY_LEN])| *existing == id)
            {
                return Err(CryptoError::Malformed("duplicate key id"));
            }
            if active.is_none() {
                active = Some(id.clone());
            }
            keys.push((id, key));
        }
        if keys.is_empty() {
            return Err(CryptoError::NoKey);
        }
        Ok(Self {
            active_key_id: active.expect("checked above"),
            keys,
        })
    }

    /// Encrypts plaintext with the active key.
    pub fn encrypt(&self, plaintext: &[u8]) -> Result<String, CryptoError> {
        let (key_id, key) = self
            .keys
            .first()
            .ok_or(CryptoError::NoKey)
            .map(|(id, key)| (id.clone(), *key))?;
        let cipher = Aes256Gcm::new_from_slice(&key).map_err(|_| CryptoError::Encrypt)?;
        let mut nonce_bytes = [0u8; NONCE_LEN];
        rand::rngs::OsRng
            .try_fill_bytes(&mut nonce_bytes)
            .map_err(|_| CryptoError::Encrypt)?;
        let nonce = Nonce::from_slice(&nonce_bytes);
        let ciphertext = cipher
            .encrypt(nonce, plaintext)
            .map_err(|_| CryptoError::Encrypt)?;
        let mut packed = Vec::with_capacity(NONCE_LEN + ciphertext.len());
        packed.extend_from_slice(&nonce_bytes);
        packed.extend_from_slice(&ciphertext);
        Ok(format!(
            "{ENVELOPE_VERSION}:{key_id}:{}",
            URL_SAFE_NO_PAD.encode(packed)
        ))
    }

    /// Decrypts an envelope with the key matching its id.
    pub fn decrypt(&self, envelope: &str) -> Result<Vec<u8>, CryptoError> {
        let mut parts = envelope.splitn(3, ':');
        let version = parts.next().ok_or(CryptoError::Malformed("version"))?;
        if version != ENVELOPE_VERSION {
            return Err(CryptoError::Version(version.to_string()));
        }
        let key_id = parts.next().ok_or(CryptoError::Malformed("key id"))?;
        let payload_b64 = parts.next().ok_or(CryptoError::Malformed("payload"))?;

        let key = &self
            .keys
            .iter()
            .find(|(id, _)| id == key_id)
            .ok_or_else(|| CryptoError::UnknownKeyId(key_id.to_string()))?
            .1;

        let packed = URL_SAFE_NO_PAD
            .decode(payload_b64)
            .map_err(|_| CryptoError::Base64)?;
        if packed.len() < NONCE_LEN + 16 {
            return Err(CryptoError::Malformed("payload too short"));
        }
        let (nonce_bytes, ciphertext) = packed.split_at(NONCE_LEN);
        let cipher = Aes256Gcm::new_from_slice(key).map_err(|_| CryptoError::Encrypt)?;
        cipher
            .decrypt(Nonce::from_slice(nonce_bytes), ciphertext)
            .map_err(|_| CryptoError::Encrypt)
    }
}

/// Generates an opaque 256-bit token with a human-friendly prefix.
/// Used for gateway credentials (`sg_`) and browser session cookie values.
pub fn generate_token(prefix: &str) -> String {
    let mut bytes = [0u8; 32];
    rand::rngs::OsRng
        .try_fill_bytes(&mut bytes)
        .expect("OS CSPRNG unavailable");
    format!("{prefix}{}", URL_SAFE_NO_PAD.encode(bytes))
}

/// One-way verifier for high-entropy opaque tokens (SHA-256 hex).
/// Tokens are 256-bit CSPRNG values, so a fast hash is the established practice
/// (Argon2/bcrypt are for low-entropy passwords only) — see ADR-0002.
pub fn hash_token(token: &str) -> String {
    let digest = Sha256::digest(token.as_bytes());
    hex::encode(digest)
}

/// The display prefix of a token, e.g. `sg_ab12cd34` (first 8 chars after `sg_`).
pub fn token_prefix(token: &str) -> String {
    let chars: usize = token.chars().count();
    token.chars().take(chars.min(11)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn keys() -> CryptoKeys {
        // 32 zero bytes base64url, active key id "k1" (test only)
        CryptoKeys::parse(URL_SAFE_NO_PAD.encode([0u8; 32]).as_str(), "k1").unwrap()
    }

    #[test]
    fn envelope_roundtrip() {
        let ks = keys();
        let envelope = ks.encrypt(b"bearer-token-secret").unwrap();
        assert!(envelope.starts_with("v1:k1:"));
        assert_eq!(ks.decrypt(&envelope).unwrap(), b"bearer-token-secret");
    }

    #[test]
    fn envelope_is_non_deterministic() {
        let ks = keys();
        let a = ks.encrypt(b"same").unwrap();
        let b = ks.encrypt(b"same").unwrap();
        assert_ne!(a, b, "nonce reuse would be catastrophic");
    }

    #[test]
    fn decrypt_with_rotated_key() {
        // data written with the *old* key (id "k1") must decrypt when "k1"
        // is no longer the active key
        let old = CryptoKeys::parse(URL_SAFE_NO_PAD.encode([1u8; 32]).as_str(), "k1").unwrap();
        let envelope = old.encrypt(b"payload").unwrap();

        let zero = URL_SAFE_NO_PAD.encode([0u8; 32]);
        let one = URL_SAFE_NO_PAD.encode([1u8; 32]);
        let rotated = CryptoKeys::parse(&format!("k0={zero},k1={one}"), "k0").unwrap();
        assert_eq!(rotated.decrypt(&envelope).unwrap(), b"payload");
        // new envelopes use the new active key
        assert!(rotated.encrypt(b"x").unwrap().starts_with("v1:k0:"));
    }

    #[test]
    fn decrypt_fails_with_wrong_key_and_garbage() {
        let ks = keys();
        let envelope = ks.encrypt(b"secret").unwrap();
        let other = CryptoKeys::parse(URL_SAFE_NO_PAD.encode([2u8; 32]).as_str(), "kx").unwrap();
        assert!(other.decrypt(&envelope).is_err());
        assert!(ks.decrypt("v1:k1:not-base64!").is_err());
        assert!(ks.decrypt("v2:k1:AAAA").is_err());
        assert!(ks.decrypt("nonsense").is_err());
    }

    #[test]
    fn tokens_are_unique_and_prefix_stable() {
        let a = generate_token("sg_");
        let b = generate_token("sg_");
        assert_ne!(a, b);
        assert!(a.starts_with("sg_"));
        assert_eq!(token_prefix(&a).len(), 11);
        assert_eq!(hash_token(&a), hash_token(&a));
        assert_ne!(hash_token(&a), hash_token(&b));
    }
}
