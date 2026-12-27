//! Encryption of `config.json` at rest.
//!
//! The configuration contains internal server addresses, organization names,
//! saved contacts and local contact overrides, so it is stored as an
//! AES-256-GCM container instead of readable JSON:
//! `KMPBCFG1 | nonce(12) | ciphertext+tag`.
//!
//! The key comes from the same protected key store as the database key
//! (Windows Credential Manager with a DPAPI file fallback); tests use a fixed
//! local key so they do not need an OS secret service.

use std::path::Path;

use aes_gcm::{aead::Aead, Aes256Gcm, KeyInit, Nonce};
use getrandom::getrandom;

use crate::error::AppError;

pub const MAGIC: &[u8; 8] = b"KMPBCFG1";
const NONCE_BYTES: usize = 12;
const HEADER_BYTES: usize = MAGIC.len() + NONCE_BYTES;
const KEY_BYTES: usize = 32;
/// `config.json` is small, so refuse oversized containers before any allocation
/// or decryption work: a crafted or corrupted file must not drive the cipher.
const MAX_CONTAINER_BYTES: usize = 1024 * 1024;

pub fn is_encrypted(bytes: &[u8]) -> bool {
    bytes.starts_with(MAGIC)
}

/// Load the config key. In tests this is deterministic; in production it is the
/// same protected key material as the encrypted cache.
#[cfg(test)]
pub fn config_key(_path: &Path) -> Result<[u8; KEY_BYTES], AppError> {
    Ok([0x5a; KEY_BYTES])
}

#[cfg(not(test))]
pub fn config_key(path: &Path) -> Result<[u8; KEY_BYTES], AppError> {
    crate::services::db::encryption::database_key(path)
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
}
