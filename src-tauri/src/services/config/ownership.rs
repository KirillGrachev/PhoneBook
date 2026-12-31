//! Private display-ownership persistence, independent of the LDAP delta cursor.
//!
//! A config marker is the durable write-ahead revocation boundary. A ledger
//! with a different marker, unavailable local evidence, or invalid contents
//! must not authorize old rows. The sidecar is never part of AppConfig or IPC.
//! D2 must enforce this boundary for every directory-cache read and write.

use std::fs;
use std::io::{Read, Write};
use std::path::Path;

use aes_gcm::{
    aead::{Aead, Payload},
    Aes256Gcm, KeyInit, Nonce,
};
use getrandom::getrandom;
use hkdf::Hkdf;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use zeroize::Zeroizing;

use super::crypto;
use crate::error::AppError;

const FILE: &str = "directory-owners.bin";
const MAX_ENTRIES: usize = 2048;
const MAX_PASSWORD_PROOF_BYTES: usize = 4096;
const MAX_BYTES: usize = crypto::MAX_CONTAINER_BYTES;

#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct Marker([u8; 16]);

impl Marker {
    pub(super) fn from_bytes(bytes: [u8; 16]) -> Self {
        Self(bytes)
    }
    pub(super) fn bytes(self) -> [u8; 16] {
        self.0
    }
    pub(super) fn fresh() -> Result<Self, AppError> {
        let mut bytes = [0; 16];
        getrandom(&mut bytes).map_err(|_| unavailable())?;
        Ok(Self(bytes))
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct Identity([u8; 32]);

impl Identity {
    pub(super) fn bytes(&self) -> &[u8; 32] {
        &self.0
    }
    /// Caller supplies canonical, length-delimited nonsecret source identity.
    /// Match the exact effective connection, not a display label alone.
    pub(super) fn of(canonical: &[u8]) -> Self {
        let mut hash = Sha256::new();
        hash.update(b"phonebook/directory-owner/source/v1\0");
        hash.update(canonical);
        Self(hash.finalize().into())
    }
}

// AES-GCM authenticates an empty message with the exact secret and source as
// associated data. A fresh nonce per proof avoids a reusable raw password
// digest. The verification key is distinct from encrypted ledger/config keys.
// No plaintext credential or unkeyed credential hash is retained.
#[derive(Clone, Serialize, Deserialize)]
pub(super) struct PasswordProof {
    nonce: [u8; 12],
    tag: [u8; 16],
}

impl PasswordProof {
    fn aad(source: Identity, password: &str) -> Zeroizing<Vec<u8>> {
        let mut aad = Zeroizing::new(Vec::new());
        aad.extend_from_slice(b"phonebook/directory-owner/password/v1\0");
        aad.extend_from_slice(&source.0);
        aad.extend_from_slice(password.as_bytes());
        aad
    }

    pub(super) fn new(key: &[u8; 32], source: Identity, password: &str) -> Result<Self, AppError> {
        if password.is_empty() || password.len() > MAX_PASSWORD_PROOF_BYTES {
            return Err(unavailable());
        }
        let key = derive(key, b"phonebook/directory-owner/password-key/v1\0")?;
        let cipher = Aes256Gcm::new_from_slice(&*key).map_err(|_| unavailable())?;
        let mut nonce = [0; 12];
        getrandom(&mut nonce).map_err(|_| unavailable())?;
        let aad = Self::aad(source, password);
        let tag = cipher
            .encrypt(
                Nonce::from_slice(&nonce),
                Payload {
                    msg: &[],
                    aad: &aad,
                },
            )
            .map_err(|_| unavailable())?;
        let tag = tag.try_into().map_err(|_| unavailable())?;
        Ok(Self { nonce, tag })
    }

    pub(super) fn matches(&self, key: &[u8; 32], source: Identity, password: &str) -> bool {
        if password.is_empty() || password.len() > MAX_PASSWORD_PROOF_BYTES {
            return false;
        }
        let Ok(key) = derive(key, b"phonebook/directory-owner/password-key/v1\0") else {
            return false;
        };
        let Ok(cipher) = Aes256Gcm::new_from_slice(&*key) else {
            return false;
        };
        let aad = Self::aad(source, password);
        cipher
            .decrypt(
                Nonce::from_slice(&self.nonce),
                Payload {
                    msg: &self.tag,
                    aad: &aad,
                },
            )
            .is_ok()
    }
}

// Integrated proof is scoped to an actual OS logon session, not just a
// username. The platform provider and online authenticated proof are D2 work.
#[derive(Clone, Serialize, Deserialize)]
pub(super) enum LocalProof {
    Password(PasswordProof),
    IntegratedSession([u8; 32]),
}

#[derive(Clone, Serialize, Deserialize)]
pub(super) struct Owner {
    pub(super) source: Identity,
    pub(super) token: Marker,
    pub(super) bound_principal: [u8; 32],
    pub(super) local: LocalProof,
}

#[derive(Serialize, Deserialize)]
pub(super) struct Ledger {
    format: u8,
    marker: Marker,
    scope: [u8; 32],
    entries: Vec<Owner>,
}

impl Ledger {
    pub(super) fn empty(marker: Marker, scope: [u8; 32]) -> Self {
        Self {
            format: 2,
            marker,
            scope,
            entries: Vec::new(),
        }
    }

    /// Only the unchanged effective sources may carry proof across a
    /// successfully committed new config marker.
    pub(super) fn rebind(
        &mut self,
        marker: Marker,
        scope: [u8; 32],
        keep: impl Fn(Identity) -> bool,
    ) {
        self.entries.retain(|entry| keep(entry.source));
        self.marker = marker;
        self.scope = scope;
    }

    pub(super) fn get(&self, source: Identity) -> Option<&Owner> {
        self.entries.iter().find(|entry| entry.source == source)
    }

    pub(super) fn insert(&mut self, owner: Owner) -> Result<(), AppError> {
        if let Some(entry) = self
            .entries
            .iter_mut()
            .find(|entry| entry.source == owner.source)
        {
            *entry = owner;
        } else {
            if self.entries.len() >= MAX_ENTRIES {
                return Err(unavailable());
            }
            self.entries.push(owner);
        }
        Ok(())
    }

    fn valid(&self, marker: Marker, scope: [u8; 32]) -> bool {
        if self.format != 2
            || self.marker != marker
            || self.scope != scope
            || self.entries.len() > MAX_ENTRIES
        {
            return false;
        }
        // Bound the uniqueness scan, even for an authenticated malformed ledger.
        let mut keys: Vec<_> = self.entries.iter().map(|entry| entry.source.0).collect();
        keys.sort_unstable();
        !keys.windows(2).any(|pair| pair[0] == pair[1])
    }

    /// Never adopt a ledger without a matching authenticated config marker.
    pub(super) fn read(
        dir: &Path,
        marker: Marker,
        scope: [u8; 32],
        key: &[u8; 32],
    ) -> Result<Self, AppError> {
        check_directory(dir)?;
        let file = open_checked(&dir.join(FILE))?;
        let mut bytes = Vec::new();
        file.take(MAX_BYTES as u64 + 1)
            .read_to_end(&mut bytes)
            .map_err(|_| unavailable())?;
        if bytes.len() > MAX_BYTES {
            return Err(unavailable());
        }
        let key = derive(key, b"phonebook/directory-owner/ledger-key/v1\0")?;
        let plain = Zeroizing::new(crypto::decrypt(&bytes, &key).map_err(|_| unavailable())?);
        let ledger: Self = serde_json::from_slice(&plain).map_err(|_| unavailable())?;
        if !ledger.valid(marker, scope) {
            return Err(unavailable());
        }
        Ok(ledger)
    }

    pub(super) fn write(&self, dir: &Path, key: &[u8; 32]) -> Result<(), AppError> {
        if !self.valid(self.marker, self.scope) {
            return Err(unavailable());
        }
        let plain = Zeroizing::new(serde_json::to_vec(self).map_err(|_| unavailable())?);
        let key = derive(key, b"phonebook/directory-owner/ledger-key/v1\0")?;
        let container = crypto::encrypt(&plain, &key).map_err(|_| unavailable())?;
        let mut suffix = [0; 16];
        getrandom(&mut suffix).map_err(|_| unavailable())?;
        check_directory(dir)?;
        let path = dir.join(FILE);
        // Do not open or modify an existing link target.
        match fs::symlink_metadata(&path) {
            Ok(_) => {
                let _ = open_checked(&path)?;
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(_) => return Err(unavailable()),
        }
        let temp = dir.join(format!(
            ".directory-owners-{:032x}.tmp",
            u128::from_le_bytes(suffix)
        ));
        let mut options = fs::OpenOptions::new();
        options.create_new(true).write(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let mut file = options.open(&temp).map_err(|_| unavailable())?;
        let result = check_regular_handle(&file)
            .and_then(|_| file.write_all(&container).and_then(|_| file.sync_all()));
        drop(file);
        let result = result.and_then(|_| durable_replace(&temp, &path));
        if result.is_err() {
            let _ = fs::remove_file(&temp);
        }
        result.map_err(|_| unavailable())
    }
}

/// Reject ordinary links, reparse points, and multiply-linked files in the
/// application data directory. This is not a barrier against an administrator
/// or a same-account adversary who can replace the app-data directory itself.
pub(super) fn check_directory(dir: &Path) -> Result<(), AppError> {
    let meta = fs::symlink_metadata(dir).map_err(|_| unavailable())?;
    if !meta.is_dir() || meta.file_type().is_symlink() {
        return Err(unavailable());
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        use windows::Win32::Storage::FileSystem::FILE_ATTRIBUTE_REPARSE_POINT;
        if meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT.0 != 0 {
            return Err(unavailable());
        }
    }
    Ok(())
}

pub(super) fn open_checked(path: &Path) -> Result<fs::File, AppError> {
    let meta = fs::symlink_metadata(path).map_err(|_| unavailable())?;
    if !meta.is_file() || meta.file_type().is_symlink() {
        return Err(unavailable());
    }
    let mut options = fs::OpenOptions::new();
    options.read(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        use windows::Win32::Storage::FileSystem::FILE_FLAG_OPEN_REPARSE_POINT;
        options.custom_flags(FILE_FLAG_OPEN_REPARSE_POINT.0);
    }
    let file = options.open(path).map_err(|_| unavailable())?;
    check_regular_handle(&file).map_err(|_| unavailable())?;
    Ok(file)
}

pub(super) fn check_regular_handle(file: &fs::File) -> std::io::Result<()> {
    let meta = file.metadata()?;
    if !meta.is_file() {
        return Err(std::io::Error::other("Directory ownership unavailable"));
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        if meta.nlink() != 1 {
            return Err(std::io::Error::other("Directory ownership unavailable"));
        }
    }
    #[cfg(windows)]
    {
        use std::os::windows::io::AsRawHandle;
        use windows::Win32::{
            Foundation::HANDLE,
            Storage::FileSystem::{
                GetFileInformationByHandle, BY_HANDLE_FILE_INFORMATION,
                FILE_ATTRIBUTE_REPARSE_POINT,
            },
        };
        let mut info = BY_HANDLE_FILE_INFORMATION::default();
        // SAFETY: the File owns a valid handle and the writable info lives
        // through the synchronous call.
        unsafe { GetFileInformationByHandle(HANDLE(file.as_raw_handle()), &mut info) }
            .map_err(|_| std::io::Error::other("Directory ownership unavailable"))?;
        if info.nNumberOfLinks != 1 || info.dwFileAttributes & FILE_ATTRIBUTE_REPARSE_POINT.0 != 0 {
            return Err(std::io::Error::other("Directory ownership unavailable"));
        }
    }
    Ok(())
}

/// Temp and destination are siblings. Flush file contents before this call,
/// then request durable replacement on Windows or sync the parent on Unix.
/// A post-rename sync error is ambiguous; callers must retain revocation.
pub(super) fn durable_replace(temp: &Path, path: &Path) -> std::io::Result<()> {
    #[cfg(windows)]
    {
        use std::os::windows::ffi::OsStrExt;
        use windows::{
            core::PCWSTR,
            Win32::Storage::FileSystem::{
                MoveFileExW, MOVEFILE_REPLACE_EXISTING, MOVEFILE_WRITE_THROUGH,
            },
        };
        let wide = |value: &Path| -> std::io::Result<Vec<u16>> {
            let mut result: Vec<u16> = value.as_os_str().encode_wide().collect();
            if result.contains(&0) {
                return Err(std::io::Error::other("Invalid path"));
            }
            result.push(0);
            Ok(result)
        };
        let from = wide(temp)?;
        let to = wide(path)?;
        // SAFETY: both UTF-16 paths are terminated and live throughout the
        // synchronous call. No cross-volume copy flag is enabled.
        unsafe {
            MoveFileExW(
                PCWSTR(from.as_ptr()),
                PCWSTR(to.as_ptr()),
                MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH,
            )
        }
        .map_err(|_| std::io::Error::other("Atomic replacement unavailable"))
    }
    #[cfg(not(windows))]
    {
        fs::rename(temp, path)?;
        #[cfg(unix)]
        fs::File::open(
            path.parent()
                .ok_or_else(|| std::io::Error::other("Missing parent"))?,
        )?
        .sync_all()?;
        Ok(())
    }
}

pub(super) fn derive(key: &[u8; 32], context: &[u8]) -> Result<Zeroizing<[u8; 32]>, AppError> {
    let hkdf = Hkdf::<Sha256>::new(None, key);
    let mut output = Zeroizing::new([0; 32]);
    hkdf.expand(context, &mut *output)
        .map_err(|_| unavailable())?;
    Ok(output)
}

fn unavailable() -> AppError {
    AppError::Config("Directory ownership unavailable".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn password_proof_is_bound_to_source_exact_bytes_and_key() {
        let key = [7; 32];
        let source = Identity::of(b"synthetic A");
        let proof = PasswordProof::new(&key, source, " fictional password ").unwrap();
        assert!(proof.matches(&key, source, " fictional password "));
        assert!(!proof.matches(&key, source, "fictional password"));
        assert!(!proof.matches(&key, Identity::of(b"synthetic B"), " fictional password "));
        assert!(!proof.matches(&[8; 32], source, " fictional password "));
        assert!(
            PasswordProof::new(&key, source, &"x".repeat(MAX_PASSWORD_PROOF_BYTES + 1)).is_err()
        );
        assert!(!proof.matches(&key, source, &"x".repeat(MAX_PASSWORD_PROOF_BYTES + 1)));
        let second = PasswordProof::new(&key, source, " fictional password ").unwrap();
        assert_ne!(proof.nonce, second.nonce);
        assert!(!serde_json::to_string(&proof).unwrap().contains("fictional"));
    }

    #[test]
    fn ledger_rejects_stale_marker_duplicate_source_and_missing_file() {
        let dir = std::env::temp_dir().join(format!(
            "phonebook-owner-{:032x}",
            u128::from_le_bytes(Marker::fresh().unwrap().0)
        ));
        fs::create_dir(&dir).unwrap();
        let key = [7; 32];
        let marker = Marker::fresh().unwrap();
        assert!(Ledger::read(&dir, marker, [6; 32], &key).is_err());
        let mut ledger = Ledger::empty(marker, [6; 32]);
        let source = Identity::of(b"synthetic");
        let owner = Owner {
            source,
            token: Marker::fresh().unwrap(),
            bound_principal: [1; 32],
            local: LocalProof::IntegratedSession([2; 32]),
        };
        ledger.insert(owner.clone()).unwrap();
        ledger.write(&dir, &key).unwrap();
        assert!(Ledger::read(&dir, marker, [6; 32], &key)
            .unwrap()
            .get(source)
            .is_some());
        assert!(Ledger::read(&dir, Marker::fresh().unwrap(), [6; 32], &key).is_err());
        assert!(Ledger::read(&dir, marker, [6; 32], &[8; 32]).is_err());
        assert!(Ledger::read(&dir, marker, [7; 32], &key).is_err());
        ledger.entries.push(owner);
        assert!(ledger.write(&dir, &key).is_err());
        // A multiply-linked ledger may not authorize ownership or be replaced.
        let alias = dir.join("fixture-hardlink");
        fs::hard_link(dir.join(FILE), &alias).unwrap();
        assert!(Ledger::read(&dir, marker, [6; 32], &key).is_err());
        let replacement = Ledger::empty(marker, [6; 32]);
        assert!(replacement.write(&dir, &key).is_err());
        fs::remove_file(alias).unwrap();
        assert!(Ledger::read(&dir, marker, [6; 32], &key).is_ok());
        let mut corrupt = fs::read(dir.join(FILE)).unwrap();
        let last = corrupt.len() - 1;
        corrupt[last] ^= 1;
        fs::write(dir.join(FILE), corrupt).unwrap();
        assert!(Ledger::read(&dir, marker, [6; 32], &key).is_err());
        fs::remove_dir_all(dir).unwrap();
    }
}
