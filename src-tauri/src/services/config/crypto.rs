//! Encryption of `config.json` at rest.
//!
//! The configuration contains internal server addresses, organization names,
//! saved contacts and local contact overrides, so it is stored as an
//! AES-256-GCM container instead of readable JSON:
//! `KMPBCFG1 | nonce(12) | ciphertext+tag`.
//!
//! The config key is derived from the database key via a domain-separated
//! SHA-256 derivation so that the two keys are cryptographically independent.
//! The store falls back to the raw database key for previously encrypted
//! configs and re-encrypts them with the derived key on load. Tests use a fixed
//! local key so they do not need an OS secret service.

use std::path::Path;

use aes_gcm::{aead::Aead, Aes256Gcm, KeyInit, Nonce};
use getrandom::getrandom;
use sha2::{Digest, Sha256};
use zeroize::{Zeroize, Zeroizing};

use crate::error::AppError;

pub const MAGIC: &[u8; 8] = b"KMPBCFG1";
const NONCE_BYTES: usize = 12;
const HEADER_BYTES: usize = MAGIC.len() + NONCE_BYTES;
const KEY_BYTES: usize = 32;
/// AES-GCM authentication tag length (16 bytes). A valid container must have at
/// least this many bytes of ciphertext+tag after the header.
const GCM_TAG_LEN: usize = 16;
/// `config.json` is small, so refuse oversized containers before any allocation
/// or decryption work: a crafted or corrupted file must not drive the cipher.
pub(super) const MAX_CONTAINER_BYTES: usize = 1024 * 1024;
pub(super) const MAX_PLAINTEXT_BYTES: usize = MAX_CONTAINER_BYTES - HEADER_BYTES - GCM_TAG_LEN;

/// Domain separation context for deriving the config key from the database key.
const CONFIG_KEY_CONTEXT: &[u8] = b"kmaruda-phonebook/config-key/v1";

/// Deterministic domain-separated derivation of the config encryption key.
///
/// Hashes `CONFIG_KEY_CONTEXT || db_key` with SHA-256 and uses the 32-byte
/// digest as the config key. This ensures the config key is independent from
/// the database cache key even though they share the same source material.
pub fn derive_config_key(db_key: &[u8; KEY_BYTES]) -> Zeroizing<[u8; KEY_BYTES]> {
    let mut hasher = Sha256::new();
    hasher.update(CONFIG_KEY_CONTEXT);
    hasher.update(db_key);
    let mut digest = hasher.finalize();
    let mut key = Zeroizing::new([0u8; KEY_BYTES]);
    key.copy_from_slice(&digest);
    digest[..].zeroize();
    key
}

pub fn is_encrypted(bytes: &[u8]) -> bool {
    bytes.starts_with(MAGIC)
}

/// Load the config key. In tests this returns the derived form of a fixed local
/// key; in production it loads the database key and derives the config key from
/// it via domain-separated SHA-256.
#[cfg(test)]
pub fn config_key(_path: &Path) -> Result<Zeroizing<[u8; KEY_BYTES]>, AppError> {
    let raw = [0x5au8; KEY_BYTES];
    Ok(derive_config_key(&raw))
}

/// Legacy config key: in production returns the raw database key (no derivation);
/// in tests returns the fixed local key directly. Used for migration fallback.
#[cfg(test)]
pub fn legacy_config_key(_path: &Path) -> Result<Zeroizing<[u8; KEY_BYTES]>, AppError> {
    Ok(Zeroizing::new([0x5au8; KEY_BYTES]))
}

#[cfg(not(test))]
pub fn legacy_config_key(path: &Path) -> Result<Zeroizing<[u8; KEY_BYTES]>, AppError> {
    crate::services::db::encryption::database_key(path)
}

#[cfg(not(test))]
pub fn config_key(path: &Path) -> Result<Zeroizing<[u8; KEY_BYTES]>, AppError> {
    let db_key = crate::services::db::encryption::database_key(path)?;
    Ok(derive_config_key(&db_key))
}

pub fn encrypt(plain: &[u8], key: &[u8; KEY_BYTES]) -> Result<Vec<u8>, AppError> {
    if plain.len() > MAX_PLAINTEXT_BYTES {
        return Err(AppError::Config(
            "config exceeds the maximum encrypted container size".into(),
        ));
    }
    let mut nonce = [0u8; NONCE_BYTES];
    getrandom(&mut nonce).map_err(|_| {
        tracing::error!("config encryption: failed to generate nonce");
        AppError::Internal("Encryption initialization failed".into())
    })?;

    let cipher = Aes256Gcm::new_from_slice(key).map_err(|_| {
        tracing::error!("config encryption: invalid key length");
        AppError::Internal("Encryption initialization failed".into())
    })?;

    let ciphertext = cipher
        .encrypt(Nonce::from_slice(&nonce), plain)
        .map_err(|_| {
            tracing::error!("config encryption: cipher operation failed");
            AppError::Internal("Encryption operation failed".into())
        })?;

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
    // Reject containers that are too short to contain a valid GCM tag.
    if data.len() < HEADER_BYTES + GCM_TAG_LEN {
        tracing::warn!(
            len = data.len(),
            min = HEADER_BYTES + GCM_TAG_LEN,
            "config decryption: container truncated"
        );
        return Err(AppError::Config(
            "config file is not an encrypted container".into(),
        ));
    }

    let nonce = Nonce::from_slice(&data[MAGIC.len()..HEADER_BYTES]);
    let cipher = Aes256Gcm::new_from_slice(key).map_err(|_| {
        tracing::error!("config decryption: invalid key length");
        AppError::Internal("Decryption initialization failed".into())
    })?;

    cipher.decrypt(nonce, &data[HEADER_BYTES..]).map_err(|_| {
        tracing::warn!("config decryption: authentication failed (wrong key or corrupted file)");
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
    fn rejects_plaintext_above_the_size_cap() {
        let plain = vec![b'x'; MAX_PLAINTEXT_BYTES + 1];
        assert!(matches!(
            encrypt(&plain, &[0x33; KEY_BYTES]),
            Err(AppError::Config(_))
        ));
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
        assert_eq!(*derived1, *derived2);

        // Domain-separated: the derived key must differ from the raw database key.
        assert_ne!(*derived1, db_key);

        // Also verify that different database keys produce different config keys.
        let other_db_key = [0x43u8; KEY_BYTES];
        let other_derived = derive_config_key(&other_db_key);
        assert_ne!(*derived1, *other_derived);
    }

    #[test]
    fn rejects_truncated_container_without_gcm_tag() {
        let key = [0x33u8; KEY_BYTES];
        // Build a container that has the magic + nonce header but fewer than
        // GCM_TAG_LEN bytes of ciphertext+tag.
        let mut truncated = Vec::with_capacity(HEADER_BYTES + 1);
        truncated.extend_from_slice(MAGIC);
        truncated.extend_from_slice(&[0u8; NONCE_BYTES]);
        truncated.push(0xAA); // only 1 byte after header, need at least 16

        let error = decrypt(&truncated, &key).expect_err("truncated container");
        assert!(matches!(error, AppError::Config(_)));
        assert!(error.to_string().contains("not an encrypted container"));
    }

    #[test]
    fn encrypt_empty_plaintext_produces_valid_container() {
        let key = [0x33u8; KEY_BYTES];
        let container = encrypt(&[], &key).expect("encrypt empty");
        // Must be at least HEADER_BYTES + GCM_TAG_LEN (empty plaintext still
        // produces a 16-byte authentication tag).
        assert!(container.len() >= HEADER_BYTES + GCM_TAG_LEN);
        assert_eq!(
            decrypt(&container, &key).expect("decrypt"),
            Vec::<u8>::new()
        );
    }

    #[test]
    fn internal_errors_do_not_leak_crypto_details() {
        // Verify that error messages from encrypt/decrypt do not contain
        // key material or raw cipher internals. We test with a valid key
        // and tampered data to ensure the error message is generic.
        let key = [0x33u8; KEY_BYTES];
        let plain = b"secret data";
        let encrypted = encrypt(plain, &key).expect("encrypt");

        // Tamper with ciphertext to trigger decryption failure.
        let mut broken = encrypted.clone();
        let last = broken.len() - 1;
        broken[last] ^= 0xFF;

        let error = decrypt(&broken, &key).expect_err("tampered");
        let msg = error.to_string();
        // The message should not contain the plaintext or key bytes.
        assert!(!msg.contains("secret"));
        assert!(!msg.contains(&format!("{:02x}", key[0])));
    }
}
