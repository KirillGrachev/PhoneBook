//! Encryption of `config.json` at rest.
//!
//! The configuration contains internal server addresses, organization names,
//! saved contacts and local contact overrides, so it is stored as an
//! AES-256-GCM container instead of readable JSON:
//! `KMPBCFG1 | nonce(12) | ciphertext+tag`.
//!
//! The config key is derived from the database key via a domain-separated
//! SHA-256 derivation so that the two keys are cryptographically independent.
//! A legacy fallback (using the raw database key directly) is planned in the
//! store to allow migration of previously encrypted configs. Tests use a fixed
//! local key so they do not need an OS secret service.

use std::path::Path;

use aes_gcm::{aead::Aead, Aes256Gcm, KeyInit, Nonce};
use getrandom::getrandom;
use sha2::{Digest, Sha256};

use crate::error::AppError;

pub const MAGIC: &[u8; 8] = b"KMPBCFG1";
const NONCE_BYTES: usize = 12;
const HEADER_BYTES: usize = MAGIC.len() + NONCE_BYTES;
const KEY_BYTES: usize = 32;
/// `config.json` is small, so refuse oversized containers before any allocation
/// or decryption work: a crafted or corrupted file must not drive the cipher.
const MAX_CONTAINER_BYTES: usize = 1024 * 1024;

/// Domain separation context for deriving the config key from the database key.
const CONFIG_KEY_CONTEXT: &[u8] = b"kmaruda-phonebook/config-key/v1";

/// Deterministic domain-separated derivation of the config encryption key.
///
/// Hashes `CONFIG_KEY_CONTEXT || db_key` with SHA-256 and uses the 32-byte
/// digest as the config key. This ensures the config key is independent from
/// the database cache key even though they share the same source material.
pub fn derive_config_key(db_key: &[u8; KEY_BYTES]) -> [u8; KEY_BYTES] {
    let mut hasher = Sha256::new();
    hasher.update(CONFIG_KEY_CONTEXT);
    hasher.update(db_key);
    let digest = hasher.finalize();
    let mut key = [0u8; KEY_BYTES];
    key.copy_from_slice(&digest);
    key
}

pub fn is_encrypted(bytes: &[u8]) -> bool {
    bytes.starts_with(MAGIC)
}

/// Load the config key. In tests this returns the derived form of a fixed local
/// key; in production it loads the database key and derives the config key from
/// it via domain-separated SHA-256.
#[cfg(test)]
pub fn config_key(_path: &Path) -> Result<[u8; KEY_BYTES], AppError> {
    let raw = [0x5au8; KEY_BYTES];
    Ok(derive_config_key(&raw))
}

/// Legacy config key: in production returns the raw database key (no derivation);
/// in tests returns the fixed local key directly. Used for migration fallback.
#[cfg(test)]
pub fn legacy_config_key(_path: &Path) -> Result<[u8; KEY_BYTES], AppError> {
    Ok([0x5au8; KEY_BYTES])
}

#[cfg(not(test))]
pub fn legacy_config_key(path: &Path) -> Result<[u8; KEY_BYTES], AppError> {
    crate::services::db::encryption::database_key(path)
}

#[cfg(not(test))]
pub fn config_key(path: &Path) -> Result<[u8; KEY_BYTES], AppError> {
    let db_key = crate::services::db::encryption::database_key(path)?;
    Ok(derive_config_key(&db_key))
}

pub fn encrypt(plain: &[u8], key: &[u8; KEY_BYTES]) -> Result<Vec<u8>, AppError> {
    let mut nonce = [0u8; NONCE_BYTES];
    getrandom(&mut nonce).map_err(|e| AppError::Internal(format!("config nonce: {e}")))?;
    let cipher = Aes256Gcm::new_from_slice(key)
        .map_err(|e| AppError::Internal(format!("config key: {e}")))?;
    let ciphertext = cipher
        .encrypt(Nonce::from_slice(&nonce), plain)
        .map_err(|e| AppError::Internal(format!("config encryption: {e}")))?;

    let mut out = Vec::with_capacity(HEADER_BYTES + ciphertext.len());
    out.extend_from_slice(MAGIC);
    out.extend_from_slice(&nonce);
    out.extend_from_slice(&ciphertext);
    Ok(out)
}

pub fn decrypt(data: &[u8], key: &[u8; KEY_BYTES]) -> Result<Vec<u8>, AppError> {
    if data.len() > MAX_CONTAINER_BYTES {
        return Err(AppError::Config(
            "config file exceeds the maximum encrypted container size".into(),
        ));
    }
    if data.len() < HEADER_BYTES || !is_encrypted(data) {
        return Err(AppError::Config(
            "config file is not an encrypted container".into(),
        ));
    }
    let nonce = Nonce::from_slice(&data[MAGIC.len()..HEADER_BYTES]);
    let cipher = Aes256Gcm::new_from_slice(key)
        .map_err(|e| AppError::Internal(format!("config key: {e}")))?;
    cipher.decrypt(nonce, &data[HEADER_BYTES..]).map_err(|_| {
        AppError::Config("config decryption failed (wrong key or corrupted file)".into())
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrips_and_detects_tampering() {
        let key = [0x33u8; KEY_BYTES];
        let plain = br#"{"theme":"dark"}"#;
        let encrypted = encrypt(plain, &key).expect("encrypt");
        assert!(is_encrypted(&encrypted));
        assert_eq!(decrypt(&encrypted, &key).expect("decrypt"), plain);

        let mut broken = encrypted;
        let last = broken.len() - 1;
        broken[last] ^= 0x01;
        assert!(decrypt(&broken, &key).is_err());
    }

    #[test]
    fn rejects_containers_above_the_size_cap() {
        let key = [0x33u8; KEY_BYTES];
        let mut oversized = vec![0u8; MAX_CONTAINER_BYTES + 1];
        oversized[..MAGIC.len()].copy_from_slice(MAGIC);
        let error = decrypt(&oversized, &key).expect_err("oversized container");
        assert!(matches!(error, AppError::Config(_)));
        assert!(error.to_string().contains("size"));
    }

    #[test]
    fn accepts_container_exactly_at_the_size_cap() {
        let key = [0x33u8; KEY_BYTES];
        let overhead = encrypt(&[], &key).expect("encrypt").len() - HEADER_BYTES;
        let plain = vec![b'x'; MAX_CONTAINER_BYTES - HEADER_BYTES - overhead];
        let container = encrypt(&plain, &key).expect("encrypt");
        assert_eq!(container.len(), MAX_CONTAINER_BYTES);
        assert_eq!(decrypt(&container, &key).expect("decrypt"), plain);
    }

    #[test]
    fn derived_config_key_differs_from_database_key_and_is_deterministic() {
        let db_key = [0x42u8; KEY_BYTES];
        let derived1 = derive_config_key(&db_key);
        let derived2 = derive_config_key(&db_key);

        // Deterministic: same input always produces the same output.
        assert_eq!(derived1, derived2);

        // Domain-separated: the derived key must differ from the raw database key.
        assert_ne!(derived1, db_key);

        // Also verify that different database keys produce different config keys.
        let other_db_key = [0x43u8; KEY_BYTES];
        let other_derived = derive_config_key(&other_db_key);
        assert_ne!(derived1, other_derived);
    }
}
