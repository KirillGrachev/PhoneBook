//! Encrypted file log writer.
//!
//! Release builds have no console, but log lines can contain organization
//! names and internal paths. The file is therefore a binary container:
//! `KMPBLOG1` followed by records of `len(u32 LE) | nonce(12) | AES-GCM
//! ciphertext`. The key is the same protected application key used by the
//! encrypted cache/config. Legacy plaintext logs are removed on startup.

use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::path::Path;

use aes_gcm::{aead::Aead, Aes256Gcm, KeyInit, Nonce};
use getrandom::getrandom;
use zeroize::Zeroizing;

const MAGIC: &[u8; 8] = b"KMPBLOG1";
const NONCE_BYTES: usize = 12;
const LOG_FILE: &str = "phonebook.log";

pub struct EncryptedLogWriter {
    file: File,
    key: Zeroizing<[u8; 32]>,
}

impl EncryptedLogWriter {
    pub fn new(dir: &Path, key_path: &Path) -> io::Result<Self> {
        fs::create_dir_all(dir)?;
        let path = dir.join(LOG_FILE);
        let key = crate::services::config::crypto::config_key(key_path)
            .map_err(|e| io::Error::other(e.to_string()))?;
        remove_legacy_logs(dir, &path)?;
        let mut file = OpenOptions::new().create(true).append(true).open(&path)?;
        if file.metadata()?.len() == 0 {
            file.write_all(MAGIC)?;
        }
        Ok(Self { file, key })
    }
}

impl Write for EncryptedLogWriter {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        if buf.is_empty() {
            return Ok(0);
        }
        let mut nonce = [0u8; NONCE_BYTES];
        getrandom(&mut nonce).map_err(|e| io::Error::other(e.to_string()))?;
        let cipher = Aes256Gcm::new_from_slice(&self.key[..])
            .map_err(|e| io::Error::other(e.to_string()))?;
        let ciphertext = cipher
            .encrypt(Nonce::from_slice(&nonce), buf)
            .map_err(|e| io::Error::other(e.to_string()))?;
        self.file.write_all(&(buf.len() as u32).to_le_bytes())?;
        self.file.write_all(&nonce)?;
        self.file.write_all(&ciphertext)?;
        Ok(buf.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        self.file.flush()
    }
}

/// Old versions wrote readable daily logs. Do not keep them beside the
/// encrypted store: reading them would bypass the at-rest protection.
fn remove_legacy_logs(dir: &Path, current: &Path) -> io::Result<()> {
    if let Ok(bytes) = fs::read(current) {
        if !bytes.starts_with(MAGIC) {
            fs::remove_file(current)?;
        }
    }
    let Ok(entries) = fs::read_dir(dir) else {
        return Ok(());
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
        if name.starts_with("phonebook.log.") {
            let _ = fs::remove_file(path);
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn log_file_is_encrypted_and_has_no_plaintext_marker() {
        let dir = std::env::temp_dir().join(format!(
            "kma-log-test-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .expect("time")
                .as_nanos()
        ));
        fs::create_dir_all(&dir).expect("dir");
        let mut writer = EncryptedLogWriter::new(&dir, &dir.join("config.json")).expect("writer");
        writer
            .write_all(b"Secret organization and ldap://dc.internal")
            .expect("write");
        writer.flush().expect("flush");
        drop(writer);

        let bytes = fs::read(dir.join(LOG_FILE)).expect("log");
        assert!(bytes.starts_with(MAGIC));
        assert!(!String::from_utf8_lossy(&bytes).contains("Secret organization"));
        let _ = fs::remove_dir_all(&dir);
    }
}
