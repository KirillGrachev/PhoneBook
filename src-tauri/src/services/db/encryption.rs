//! Local cache encryption: AES-256-GCM over the serialized database.
//!
//! The working database lives in memory (`Connection::open_in_memory`), while on disk
//! there is only the `KMPBENC1` container = magic + nonce(12) + ciphertext
//! (a serialized SQLite image; AES-256-GCM, rusqlite `serialize` feature).
//! Unencrypted pages never reach disk: writing is
//! "serialize -> encrypt -> temp file -> rename". GCM provides
//! both confidentiality and integrity: tampering and a broken file are not
//! decrypted.
//!
//! The key (32 bytes from CSPRNG) is stored in the system secret store - on
//! Windows this is Credential Manager (protected by DPAPI and tied to the
//! Windows user account) - and never ends up in configuration, logs, or
//! IPC. No external build dependencies: encryption and SQLite are
//! pure-Rust/vendored C without OpenSSL, Perl, and NASM.
//!
//! The cache contains no unique data (starred contacts and settings live in
//! `config.json`, passwords in the keyring, employees from AD), therefore an
//! undecryptable file (lost key, corruption) or a file that is not
//! a container is zeroed and recreated: the nearest
//! sync will restore the contents.

use std::fs;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::Duration;

use aes_gcm::{aead::Aead, Aes256Gcm, KeyInit, Nonce};
use rusqlite::backup::Backup;
use rusqlite::serialize::OwnedData;
use rusqlite::{Connection, MAIN_DB};
use tracing::warn;
#[cfg(windows)]
use zeroize::Zeroize;
use zeroize::Zeroizing;

#[cfg(windows)]
use windows::Win32::Foundation::{LocalFree, HLOCAL};
#[cfg(windows)]
use windows::Win32::Security::Cryptography::{
    CryptProtectData, CryptUnprotectData, CRYPTPROTECT_UI_FORBIDDEN, CRYPT_INTEGER_BLOB,
};

use crate::error::AppError;
use crate::services::config::store::KEYRING_SERVICE;

/// AES-256 key length, bytes.
const KEY_BYTES: usize = 32;
pub(crate) type SecretKey = Zeroizing<[u8; KEY_BYTES]>;
static KEY_RECOVERY_LOCK: Mutex<()> = Mutex::new(());
// Recovery reads are exceptional; refuse an oversized encrypted file rather
// than risk memory exhaustion or overwrite a key that cannot be verified.
const MAX_RECOVERY_DB_BYTES: usize = 512 * 1024 * 1024;
const MAX_RECOVERY_CONFIG_BYTES: usize = 1024 * 1024;
#[cfg(windows)]
const MAX_DPAPI_FILE_BYTES: usize = 64 * 1024;

/// Database key entry name in the keyring (the service is shared with LDAP secrets).
const DB_KEY_USER: &str = "db-key";
/// Redundant copy: Windows Credential Manager occasionally drops a single
/// generic credential during upgrades; the backup lets the cache open again.
const DB_KEY_BACKUP_USER: &str = "db-key-backup";

/// A second key carrier independent of Credential Manager: a file next
/// with the database, encrypted by DPAPI (bound to the Windows account).
/// Credential Manager sometimes loses both generic entries (reinstallation,
/// profile cleanup, policy), and then the cache became inaccessible.
#[cfg(windows)]
const KEY_FILE_MAGIC: &[u8; 8] = b"KMPBKEY1";

/// Magic header of the encrypted container (format version).
const MAGIC: &[u8; 8] = b"KMPBENC1";

/// AES-GCM nonce length.
const NONCE_BYTES: usize = 12;

/// Container header size: magic + nonce.
const HEADER_BYTES: usize = MAGIC.len() + NONCE_BYTES;

/// Offsets of the format version numbers in the SQLite header: byte 18 - version
/// record; byte 19 - read version. The value 2 means WAL mode,
/// 1 - rollback journal.
const WRITE_VERSION_OFFSET: usize = 18;
const READ_VERSION_OFFSET: usize = 19;
const VERSION_WAL: u8 = 2;
const VERSION_ROLLBACK: u8 = 1;

/// SQLite file header length; a shorter image is not a database.
const SQLITE_HEADER_LEN: usize = 100;

/// Maximum number of quarantined containers kept on disk. A container whose
/// key did not match is dead weight: the oldest ones beyond this limit are
/// wiped so an unrecoverable cache does not accumulate.
const MAX_QUARANTINE_FILES: usize = 5;

/// Cache file read result.
pub enum LoadOutcome {
    /// The container is decrypted - a database image.
    Bytes(Vec<u8>),
    /// No file - the database is created from scratch.
    Missing,
    /// The file exists but is not our container (foreign/broken).
    Foreign,
    /// The container is ours, but the key did not match. Preserve the file for recovery
    /// instead of silently destroying a cache that may still be recoverable.
    WrongKey,
}

impl std::fmt::Debug for LoadOutcome {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Bytes(bytes) => formatter
                .debug_struct("Bytes")
                .field("len", &bytes.len())
                .finish(),
            Self::Missing => formatter.write_str("Missing"),
            Self::Foreign => formatter.write_str("Foreign"),
            Self::WrongKey => formatter.write_str("WrongKey"),
        }
    }
}

/// Repair redundant key carriers only after authenticating the candidate
/// against existing encrypted data. Never overwrite conflicting unverified keys.
pub fn database_key(path: &Path) -> Result<SecretKey, AppError> {
    let _guard = KEY_RECOVERY_LOCK
        .lock()
        .map_err(|_| AppError::Config("Key recovery unavailable".into()))?;
    let dir = path.parent().unwrap_or_else(|| Path::new("."));
    let primary = keyring::Entry::new(KEYRING_SERVICE, DB_KEY_USER).ok();
    let backup = keyring::Entry::new(KEYRING_SERVICE, DB_KEY_BACKUP_USER).ok();
    let read_entry = |entry: Option<&keyring::Entry>| -> (Option<SecretKey>, bool) {
        let Some(entry) = entry else {
            return (None, false);
        };
        match read_key(entry) {
            Ok(key) => (key, true),
            Err(_) => {
                warn!(target: "db", "credential key carrier unavailable");
                (None, false)
            }
        }
    };
    let (primary_key, primary_read) = read_entry(primary.as_ref());
    let (backup_key, backup_read) = read_entry(backup.as_ref());
    // Older versions used path.with_extension("key") for each encrypted file.
    // Both DPAPI carriers belong to the same application key.
    #[cfg(windows)]
    let key_paths = [dir.join("phonebook.key"), dir.join("config.key")];
    #[cfg(not(windows))]
    let key_paths: [PathBuf; 0] = [];
    let file_keys: Vec<(Option<SecretKey>, bool)> = key_paths
        .iter()
        .map(|file| match read_key_file(file) {
            Ok(key) => (key, true),
            Err(_) => {
                warn!(target: "db", "DPAPI key carrier unavailable");
                (None, false)
            }
        })
        .collect();
    let carriers: Vec<Option<&SecretKey>> = [primary_key.as_ref(), backup_key.as_ref()]
        .into_iter()
        .chain(file_keys.iter().map(|(key, _)| key.as_ref()))
        .collect();
    let readable: Vec<bool> = [primary_read, backup_read]
        .into_iter()
        .chain(file_keys.iter().map(|(_, read)| *read))
        .collect();
    let store_error = readable.iter().any(|read| !read);
    // Ordinary settings loads need no database scan when all applicable
    // carriers agree and no repair is needed.
    if let Some(first) = agreed_complete_key(&carriers) {
        return Ok(Zeroizing::new(**first));
    }
    let database =
        read_recovery_container(&dir.join("phonebook.db"), MAGIC, MAX_RECOVERY_DB_BYTES)?;
    let config = read_recovery_container(
        &dir.join("config.json"),
        crate::services::config::crypto::MAGIC,
        MAX_RECOVERY_CONFIG_BYTES,
    )?;
    recover_and_repair(
        &carriers,
        database.as_deref(),
        config.as_deref(),
        store_error,
        |index, key| {
            // A read failure is not proof of absence. Do not overwrite an
            // unreadable carrier, even when another key authenticates.
            if !readable[index] {
                return false;
            }
            let result = match index {
                0 => primary.as_ref().map(|entry| set_key(entry, key)),
                1 => backup.as_ref().map(|entry| set_key(entry, key)),
                index => key_paths
                    .get(index - 2)
                    .map(|file| write_key_file(file, key)),
            };
            match result {
                Some(Ok(())) => true,
                Some(Err(_)) => {
                    warn!(target: "db", "key carrier repair failed");
                    false
                }
                None => false,
            }
        },
    )
}

fn agreed_complete_key<'a>(carriers: &[Option<&'a SecretKey>]) -> Option<&'a SecretKey> {
    let first = carriers.first().copied().flatten()?;
    carriers
        .iter()
        .all(|carrier| carrier.is_some_and(|candidate| **candidate == **first))
        .then_some(first)
}

/// The persistence callback is invoked only after recovery succeeds. Tests use
/// a mock callback instead of accessing any operating-system credential store.
fn recover_and_repair(
    carriers: &[Option<&SecretKey>],
    database: Option<&[u8]>,
    config: Option<&[u8]>,
    store_error: bool,
    mut persist: impl FnMut(usize, &SecretKey) -> bool,
) -> Result<SecretKey, AppError> {
    let candidates: Vec<&SecretKey> = carriers.iter().copied().flatten().collect();
    if database.is_none() && config.is_none() && store_error {
        return Err(AppError::Config(
            "Key store unavailable; recovery data preserved".into(),
        ));
    }
    let selected = select_recovery_key(&candidates, database, config)?;
    if store_error {
        // Existing authenticated data can still be read, but no carrier may
        // be altered while another carrier could not be read reliably.
        return selected.map(|key| Zeroizing::new(**key)).ok_or_else(|| {
            AppError::Config("Key store unavailable; recovery data preserved".into())
        });
    }
    let generated = selected.is_none();
    let key = match selected {
        Some(existing) => Zeroizing::new(**existing),
        None => generate_key()?,
    };
    let mut persisted = !generated;
    for (index, previous) in carriers.iter().enumerate() {
        if previous.is_none_or(|old| **old != *key) {
            persisted |= persist(index, &key);
        }
    }
    if !persisted {
        return Err(AppError::Config(
            "Could not persist new encryption key".into(),
        ));
    }
    Ok(key)
}

fn read_recovery_container(
    path: &Path,
    magic: &[u8; 8],
    limit: usize,
) -> Result<Option<Vec<u8>>, AppError> {
    let mut file = match fs::File::open(path) {
        Ok(file) => file,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error.into()),
    };
    let mut prefix = Vec::with_capacity(magic.len());
    (&mut file)
        .take(magic.len() as u64)
        .read_to_end(&mut prefix)?;
    if prefix.is_empty() || !magic.starts_with(&prefix) {
        return Ok(None);
    }
    // A truncated but recognizable magic is encrypted evidence too; do not
    // generate a replacement key merely because its container was damaged.
    if prefix.len() < magic.len() {
        return Ok(Some(prefix));
    }
    if file.metadata()?.len() > limit as u64 {
        return Err(AppError::Config(
            "Encrypted file too large for safe key recovery".into(),
        ));
    }
    let mut bytes = prefix;
    file.take((limit - magic.len() + 1) as u64)
        .read_to_end(&mut bytes)?;
    if bytes.len() > limit {
        return Err(AppError::Config(
            "Encrypted file too large for safe key recovery".into(),
        ));
    }
    Ok(Some(bytes))
}

fn authenticates(raw: &[u8], magic: &[u8; 8], key: &[u8; KEY_BYTES]) -> bool {
    if raw.len() < HEADER_BYTES + 16 || !raw.starts_with(magic) {
        return false;
    }
    // A successful AEAD authentication is the evidence. Never parse/log the
    // decrypted contents; wipe the temporary plaintext immediately.
    cipher(key)
        .decrypt(
            Nonce::from_slice(&raw[magic.len()..HEADER_BYTES]),
            &raw[HEADER_BYTES..],
        )
        .map(Zeroizing::new)
        .is_ok()
}

fn select_recovery_key<'a>(
    candidates: &[&'a SecretKey],
    database: Option<&[u8]>,
    config: Option<&[u8]>,
) -> Result<Option<&'a SecretKey>, AppError> {
    let mut selected: Option<&SecretKey> = None;
    let mut unique_candidates = 0;
    let mut selected_matches_all = false;
    let encrypted_exists = database.is_some() || config.is_some();
    for (index, &candidate) in candidates.iter().enumerate() {
        if candidates[..index]
            .iter()
            .any(|previous| ***previous == **candidate)
        {
            continue;
        }
        unique_candidates += 1;
        let (matches, matches_all) = if encrypted_exists {
            let database_matches = database.is_some_and(|raw| authenticates(raw, MAGIC, candidate));
            let config_matches = config.is_some_and(|raw| {
                let derived = crate::services::config::crypto::derive_config_key(candidate);
                authenticates(raw, crate::services::config::crypto::MAGIC, &derived)
                    || authenticates(raw, crate::services::config::crypto::MAGIC, candidate)
            });
            (
                database_matches || config_matches,
                (database.is_none() || database_matches) && (config.is_none() || config_matches),
            )
        } else {
            (true, true)
        };
        if matches {
            if selected.is_some_and(|existing| **existing != **candidate) {
                return Err(AppError::Config(
                    "Conflicting encryption keys; recovery data preserved".into(),
                ));
            }
            selected = Some(candidate);
            selected_matches_all = matches_all;
        }
    }
    // A damaged encrypted container may still need a competing recovery key.
    // Do not collapse different carriers unless one key authenticates all evidence.
    if unique_candidates > 1 && !selected_matches_all {
        return Err(AppError::Config(
            "Incomplete encryption key recovery; recovery data preserved".into(),
        ));
    }
    if encrypted_exists && selected.is_none() {
        return Err(AppError::Config(
            "No stored key authenticated the encrypted data; recovery data preserved".into(),
        ));
    }
    Ok(selected)
}

#[cfg(windows)]
fn read_key_file(path: &Path) -> Result<Option<SecretKey>, AppError> {
    let file = match fs::File::open(path) {
        Ok(file) => file,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error.into()),
    };
    let mut data = Vec::new();
    file.take(MAX_DPAPI_FILE_BYTES as u64 + 1)
        .read_to_end(&mut data)?;
    if data.len() > MAX_DPAPI_FILE_BYTES {
        return Err(AppError::Config("DPAPI key file too large".into()));
    }
    if !data.starts_with(KEY_FILE_MAGIC) {
        return Err(AppError::Config("Invalid DPAPI key file".into()));
    }
    Ok(Some(unprotect_key(&data[KEY_FILE_MAGIC.len()..])?))
}

#[cfg(not(windows))]
fn read_key_file(_path: &Path) -> Result<Option<SecretKey>, AppError> {
    Ok(None)
}

#[cfg(windows)]
fn write_key_file(path: &Path, key: &[u8; KEY_BYTES]) -> Result<(), AppError> {
    let protected = protect_key(key)?;
    let mut data = Vec::with_capacity(KEY_FILE_MAGIC.len() + protected.len());
    data.extend_from_slice(KEY_FILE_MAGIC);
    data.extend_from_slice(&protected);

    let mut random = [0u8; 16];
    fill_random(&mut random)?;
    let suffix: String = random.iter().map(|byte| format!("{byte:02x}")).collect();
    let temp_path = path.with_extension(format!("key.tmp-{suffix}"));
    let result = (|| -> Result<(), AppError> {
        let mut file = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&temp_path)?;
        file.write_all(&data)?;
        file.sync_all()?;
        drop(file);
        fs::rename(&temp_path, path)?;
        Ok(())
    })();
    if result.is_err() {
        let _ = fs::remove_file(&temp_path);
    }
    result?;
    Ok(())
}

#[cfg(not(windows))]
fn write_key_file(_path: &Path, _key: &[u8; KEY_BYTES]) -> Result<(), AppError> {
    Ok(())
}

#[cfg(windows)]
fn protect_key(key: &[u8; KEY_BYTES]) -> Result<Vec<u8>, AppError> {
    let input = CRYPT_INTEGER_BLOB {
        cbData: KEY_BYTES as u32,
        pbData: key.as_ptr() as *mut u8,
    };
    let mut output = CRYPT_INTEGER_BLOB::default();
    unsafe {
        CryptProtectData(
            &input,
            windows::core::w!("KMAruda PhoneBook database key"),
            None,
            None,
            None,
            CRYPTPROTECT_UI_FORBIDDEN,
            &mut output,
        )
        .map_err(|error| AppError::Config(format!("DPAPI: {error}")))?;

        let bytes = std::slice::from_raw_parts(output.pbData, output.cbData as usize).to_vec();
        let _ = LocalFree(Some(HLOCAL(output.pbData as _)));
        Ok(bytes)
    }
}

#[cfg(windows)]
fn unprotect_key(blob: &[u8]) -> Result<SecretKey, AppError> {
    let input = CRYPT_INTEGER_BLOB {
        cbData: blob.len() as u32,
        pbData: blob.as_ptr() as *mut u8,
    };
    let mut output = CRYPT_INTEGER_BLOB::default();
    unsafe {
        CryptUnprotectData(
            &input,
            None,
            None,
            None,
            None,
            CRYPTPROTECT_UI_FORBIDDEN,
            &mut output,
        )
        .map_err(|error| AppError::Config(format!("DPAPI: {error}")))?;

        let size = output.cbData as usize;
        if output.pbData.is_null() || size != KEY_BYTES {
            if !output.pbData.is_null() && size > 0 {
                std::slice::from_raw_parts_mut(output.pbData, size).zeroize();
            }
            let _ = LocalFree(Some(HLOCAL(output.pbData as _)));
            return Err(AppError::Config("Invalid DPAPI key length".into()));
        }
        let mut key = Zeroizing::new([0u8; KEY_BYTES]);
        let output_bytes = std::slice::from_raw_parts_mut(output.pbData, size);
        key.copy_from_slice(output_bytes);
        output_bytes.zeroize();
        let _ = LocalFree(Some(HLOCAL(output.pbData as _)));
        Ok(key)
    }
}

fn read_key(entry: &keyring::Entry) -> Result<Option<SecretKey>, AppError> {
    match entry.get_password() {
        // The hex key is wiped when it leaves scope: the parsed [u8; 32]
        // stays alive, the intermediate string copy does not.
        Ok(hex) => {
            let hex = Zeroizing::new(hex);
            match parse_key_hex(&hex) {
                Some(key) => Ok(Some(key)),
                None => Err(AppError::Config("Invalid stored encryption key".into())),
            }
        }
        Err(keyring::Error::NoEntry) => Ok(None),
        Err(error) => Err(AppError::Config(format!(
            "хранилище секретов недоступно: {error}"
        ))),
    }
}

fn set_key(entry: &keyring::Entry, key: &[u8; KEY_BYTES]) -> Result<(), AppError> {
    let hex = key_hex(key);
    entry
        .set_password(&hex)
        .map_err(|e| AppError::Config(format!("не удалось сохранить ключ базы: {e}")))
}

/// Generate a CSPRNG key.
pub fn generate_key() -> Result<SecretKey, AppError> {
    let mut key = Zeroizing::new([0u8; KEY_BYTES]);
    fill_random(&mut *key)?;
    Ok(key)
}

/// Hex encoding of the database key; the copy is zeroized when dropped so
/// the key does not linger in freed heap memory.
fn key_hex(key: &[u8; KEY_BYTES]) -> Zeroizing<String> {
    const HEX: &[u8] = b"0123456789abcdef";
    let mut text = Zeroizing::new(String::with_capacity(KEY_BYTES * 2));
    for byte in key {
        text.push(HEX[(byte >> 4) as usize] as char);
        text.push(HEX[(byte & 15) as usize] as char);
    }
    text
}

fn parse_key_hex(hex: &str) -> Option<SecretKey> {
    let trimmed = hex.trim();
    if trimmed.len() != KEY_BYTES * 2 || !trimmed.is_char_boundary(0) {
        return None;
    }
    let mut key = Zeroizing::new([0u8; KEY_BYTES]);
    for (i, chunk) in trimmed.as_bytes().chunks(2).enumerate() {
        let byte = u8::from_str_radix(std::str::from_utf8(chunk).ok()?, 16).ok()?;
        key[i] = byte;
    }
    Some(key)
}

fn fill_random(buf: &mut [u8]) -> Result<(), AppError> {
    getrandom::getrandom(buf).map_err(|e| AppError::Internal(format!("CSPRNG: {e}")))
}

fn cipher(key: &[u8; KEY_BYTES]) -> Aes256Gcm {
    // The key is always exactly 32 bytes, new_from_slice cannot fail.
    Aes256Gcm::new_from_slice(key).expect("32-byte AES key")
}

/// Read the cache file and classify it. Decryption errors -
/// not an application error: the container is marked `Foreign` and recreated.
pub fn load(path: &Path, key: &[u8; KEY_BYTES]) -> Result<LoadOutcome, AppError> {
    let raw = match fs::read(path) {
        Ok(raw) => raw,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(LoadOutcome::Missing),
        Err(e) => return Err(e.into()),
    };
    if raw.len() < HEADER_BYTES || !raw.starts_with(MAGIC) {
        return Ok(LoadOutcome::Foreign);
    }
    let (nonce, ciphertext) = raw.split_at(HEADER_BYTES);
    match cipher(key).decrypt(Nonce::from_slice(&nonce[MAGIC.len()..]), ciphertext) {
        Ok(bytes) => Ok(LoadOutcome::Bytes(bytes)),
        // Our container, but the key did not fit: keep the file, do not overwrite.
        Err(_) => Ok(LoadOutcome::WrongKey),
    }
}

/// Keep an encrypted container whose key did not match instead of deleting it.
/// The file is useless without the key, but a later recovery can still try an
/// older key copy; the app starts with a fresh cache in the meantime.
pub fn quarantine_database_file(path: &Path) -> Result<Option<PathBuf>, AppError> {
    if !path.exists() {
        return Ok(None);
    }
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_secs())
        .unwrap_or(0);
    let target = path.with_extension(format!("db.unreadable-{stamp}"));
    fs::rename(path, &target)?;
    prune_quarantine_files(path, &target);
    Ok(Some(target))
}

/// Drop the oldest quarantined containers beyond `MAX_QUARANTINE_FILES`.
/// The just-quarantined file is never removed. Best effort: failures are
/// logged, never propagated, because the quarantine itself already succeeded.
fn prune_quarantine_files(path: &Path, newest: &Path) {
    let parent = match path.parent() {
        Some(parent) => parent,
        None => return,
    };
    let prefix = match path.file_stem().and_then(|stem| stem.to_str()) {
        Some(stem) => format!("{stem}.db.unreadable-"),
        None => return,
    };
    let mut quarantined: Vec<(u64, PathBuf)> = match fs::read_dir(parent) {
        Ok(entries) => entries
            .flatten()
            .filter_map(|entry| {
                let name = entry.file_name();
                let stamp = name
                    .to_string_lossy()
                    .strip_prefix(&prefix)?
                    .parse::<u64>()
                    .ok()?;
                Some((stamp, entry.path()))
            })
            .collect(),
        Err(error) => {
            warn!(target: "db", %error, "не удалось прочитать каталог кэша для очистки карантина");
            return;
        }
    };
    if quarantined.len() <= MAX_QUARANTINE_FILES {
        return;
    }
    quarantined.sort_by_key(|(stamp, _)| *stamp);
    let excess = quarantined.len() - MAX_QUARANTINE_FILES;
    for (_, file) in quarantined.into_iter().take(excess) {
        if file == newest {
            continue;
        }
        if let Err(error) = secure_wipe(&file) {
            warn!(target: "db", %error, "не удалось удалить старый карантинный файл кэша");
        }
    }
}

/// Encrypt the database image and atomically replace the cache file.
pub fn save(path: &Path, key: &[u8; KEY_BYTES], plaintext: &[u8]) -> Result<(), AppError> {
    let mut nonce = [0u8; NONCE_BYTES];
    fill_random(&mut nonce)?;
    let ciphertext = cipher(key)
        .encrypt(Nonce::from_slice(&nonce), plaintext)
        .map_err(|e| AppError::Internal(format!("не удалось зашифровать кэш: {e}")))?;
    let tmp = tmp_path(path);
    let mut file = fs::File::create(&tmp)?;
    file.write_all(MAGIC)?;
    file.write_all(&nonce)?;
    file.write_all(&ciphertext)?;
    file.sync_all()?;
    // An open handle blocks rename and delete on Windows; close it before
    // the swap so a retry can actually replace the target.
    drop(file);
    rename_with_retry(&tmp, path)?;
    Ok(())
}

/// Replace the cache file with the temp container, retrying once after a
/// short pause: Windows briefly holds the target while a handle is closing.
/// On failure the temp file is removed so no orphan `.db.enctmp` is left.
fn rename_with_retry(tmp: &Path, path: &Path) -> Result<(), AppError> {
    match fs::rename(tmp, path) {
        Ok(()) => Ok(()),
        Err(first_error) => {
            std::thread::sleep(Duration::from_millis(50));
            match fs::rename(tmp, path) {
                Ok(()) => Ok(()),
                Err(retry_error) => {
                    warn!(
                        target: "db",
                        %retry_error,
                        first_error = %first_error,
                        "не удалось атомарно заменить файл кэша — удаляю временный контейнер"
                    );
                    let _ = fs::remove_file(tmp);
                    Err(retry_error.into())
                }
            }
        }
    }
}

/// Serialize the open database into an image.
pub fn serialize(conn: &mut Connection) -> Result<Vec<u8>, AppError> {
    let data = conn.serialize(MAIN_DB)?;
    Ok(data.to_vec())
}

/// Restore the database from an image: copy the bytes into SQLite memory and
/// deserialize.
///
/// # Safety contract
/// The buffer is allocated by `sqlite3_malloc` and passed to `OwnedData`, which
/// frees it via `sqlite3_free` when the database is closed.
pub fn restore(conn: &mut Connection, bytes: &[u8]) -> Result<(), AppError> {
    let len = i32::try_from(bytes.len())
        .map_err(|_| AppError::Internal("образ кэша слишком большой".into()))?;
    // We deserialize the image into a separate connection, then copy it into the
    // target via the backup API. Direct sqlite3_deserialize on a shared-cache
    // connection replaces the image only for that connection: the reader pool
    // continues to see an empty database, and the contact list after restart
    // turns out empty while count/sync_meta are live. Backup writes pages
    // through the normal SQLite mechanism, so the data is visible to all connections
    // in the shared cache.
    let mut source = Connection::open_in_memory()?;
    unsafe {
        let buf = rusqlite::ffi::sqlite3_malloc(len);
        if buf.is_null() {
            return Err(AppError::Internal("не хватило памяти на образ кэша".into()));
        }
        std::ptr::copy_nonoverlapping(bytes.as_ptr(), buf.cast::<u8>(), bytes.len());
        // A WAL image cannot be deserialized (see force_rollback_header) —
        // edit the header on the copy already passed into SQLite ownership.
        force_rollback_header(std::slice::from_raw_parts_mut(
            buf.cast::<u8>(),
            bytes.len(),
        ));
        let owned = match std::ptr::NonNull::new(buf.cast::<u8>()) {
            Some(ptr) => OwnedData::from_raw_nonnull(ptr, bytes.len()),
            None => return Err(AppError::Internal("пустой образ кэша".into())),
        };
        source.deserialize(MAIN_DB, owned, false)?;
    }

    let backup = Backup::new(&source, conn)?;
    backup.run_to_completion(1024, Duration::ZERO, None)?;
    Ok(())
}

/// Rewrite the image header's WAL flag to rollback mode.
///
/// SQLite documentation for `sqlite3_deserialize`: an image in WAL mode
/// cannot be used - any database access will end with
/// `SQLITE_CANTOPEN`; the caller may rewrite the format version numbers
/// (bytes 18 and 19) to `0x01` before the call, forcibly putting the image into
/// rollback mode. The working database lives in memory and is serialized into
/// rollback mode, so the edit is a defensive normalization of the image before
/// recovery.
fn force_rollback_header(image: &mut [u8]) {
    if image.len() < SQLITE_HEADER_LEN {
        return;
    }
    if image[WRITE_VERSION_OFFSET] == VERSION_WAL && image[READ_VERSION_OFFSET] == VERSION_WAL {
        image[WRITE_VERSION_OFFSET] = VERSION_ROLLBACK;
        image[READ_VERSION_OFFSET] = VERSION_ROLLBACK;
        warn!(target: "db", "образ кэша в WAL-формате — перевожу в rollback-режим для восстановления");
    }
}

/// Full list of cache files: the container and the temporary write file.
/// The cache has no journals (WAL/SHM): the working database lives in memory.
pub fn database_files(path: &Path) -> Vec<PathBuf> {
    vec![path.to_path_buf(), tmp_path(path)]
}

fn tmp_path(path: &Path) -> PathBuf {
    path.with_extension("db.enctmp")
}

/// Zero out and delete the database files and the temporary container.
pub fn wipe_database_files(path: &Path) -> Result<(), AppError> {
    for file in database_files(path) {
        secure_wipe(&file)?;
    }
    Ok(())
}

/// Overwrite the file with zeros and delete it: nothing must remain on disk
/// neither ciphertext with a lost key nor the contents of foreign files.
pub fn secure_wipe(path: &Path) -> Result<(), AppError> {
    if !path.exists() {
        return Ok(());
    }
    let len = fs::metadata(path)?.len();
    let mut file = fs::File::create(path)?;
    std::io::copy(&mut std::io::repeat(0u8).take(len), &mut file)?;
    file.sync_all()?;
    drop(file);
    fs::remove_file(path)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(byte: u8) -> [u8; KEY_BYTES] {
        [byte; KEY_BYTES]
    }

    fn temp_dir() -> PathBuf {
        std::env::temp_dir().join(format!("kmpb-enc-test-{}", std::process::id()))
    }

    fn db_path(tag: &str) -> PathBuf {
        let dir = temp_dir();
        fs::create_dir_all(&dir).expect("temp dir");
        dir.join(format!("{tag}.db"))
    }

    #[test]
    fn generated_keys_are_unique_and_hex_roundtrip() {
        let a = generate_key().expect("key a");
        let b = generate_key().expect("key b");
        assert_ne!(*a, *b);
        let hex = key_hex(&a);
        assert_eq!(hex.len(), 64);
        assert_eq!(parse_key_hex(&hex).as_deref(), Some(&*a));
        assert!(parse_key_hex("deadbeef").is_none());
        assert!(parse_key_hex(&"z".repeat(64)).is_none());
    }

    fn synthetic_container(magic: &[u8; 8], key: &[u8; KEY_BYTES], plaintext: &[u8]) -> Vec<u8> {
        let nonce = [0x42; NONCE_BYTES]; // deterministic fixture, never a production nonce
        let mut raw = magic.to_vec();
        raw.extend_from_slice(&nonce);
        raw.extend_from_slice(
            &cipher(key)
                .encrypt(Nonce::from_slice(&nonce), plaintext)
                .unwrap(),
        );
        raw
    }

    #[test]
    fn fully_agreeing_carriers_do_not_need_recovery_scan() {
        let first = Zeroizing::new(key(11));
        let duplicate = Zeroizing::new(key(11));
        let other = Zeroizing::new(key(12));
        assert_eq!(
            agreed_complete_key(&[
                Some(&first),
                Some(&duplicate),
                Some(&first),
                Some(&duplicate)
            ])
            .map(|key| **key),
            Some(*first)
        );
        assert!(agreed_complete_key(&[Some(&first), None]).is_none());
        assert!(agreed_complete_key(&[Some(&first), Some(&other)]).is_none());
    }

    #[test]
    fn stale_primary_is_repaired_only_with_authenticated_backup() {
        let stale = Zeroizing::new(key(17));
        let correct = Zeroizing::new(key(23));
        let database = synthetic_container(MAGIC, &correct, b"synthetic database");
        let config_key = crate::services::config::crypto::derive_config_key(&correct);
        let config = synthetic_container(
            crate::services::config::crypto::MAGIC,
            &config_key,
            b"synthetic settings",
        );
        let mut repaired = Vec::new();
        let selected = recover_and_repair(
            &[Some(&stale), Some(&correct), Some(&correct), None],
            Some(&database),
            Some(&config),
            false,
            |index, material| {
                assert_eq!(**material, *correct);
                repaired.push(index);
                true
            },
        )
        .expect("recover authenticated backup");
        assert_eq!(*selected, *correct);
        assert_eq!(repaired, vec![0, 3]);
    }

    #[test]
    fn conflicting_authenticated_containers_never_repair_any_carrier() {
        let db_key = Zeroizing::new(key(31));
        let other_key = Zeroizing::new(key(32));
        let database = synthetic_container(MAGIC, &db_key, b"synthetic db");
        let derived = crate::services::config::crypto::derive_config_key(&other_key);
        let config = synthetic_container(
            crate::services::config::crypto::MAGIC,
            &derived,
            b"synthetic config",
        );
        let result = recover_and_repair(
            &[Some(&db_key), Some(&other_key), None],
            Some(&database),
            Some(&config),
            false,
            |_, _| panic!("conflict must not write"),
        );
        assert!(result.is_err());
    }

    #[test]
    fn conflicting_carriers_with_partial_authenticated_evidence_never_repair() {
        let correct = Zeroizing::new(key(33));
        let other = Zeroizing::new(key(34));
        let database = synthetic_container(MAGIC, &correct, b"synthetic db");
        let derived = crate::services::config::crypto::derive_config_key(&other);
        let mut damaged_config = synthetic_container(
            crate::services::config::crypto::MAGIC,
            &derived,
            b"synthetic config",
        );
        damaged_config.pop();
        let config_magic = crate::services::config::crypto::MAGIC;
        for damaged in [&damaged_config[..], &config_magic[..4]] {
            assert!(recover_and_repair(
                &[Some(&correct), Some(&other), None],
                Some(&database),
                Some(damaged),
                false,
                |_, _| panic!("partial evidence cannot replace competing carriers"),
            )
            .is_err());
        }
        let good_config = synthetic_container(config_magic, &derived, b"synthetic config");
        assert!(recover_and_repair(
            &[Some(&correct), Some(&other), None],
            Some(&MAGIC[..4]),
            Some(&good_config),
            false,
            |_, _| panic!("partial evidence cannot replace competing carriers"),
        )
        .is_err());
        // Missing carriers alone do not introduce a competing key. Existing
        // authenticated data can still recover when the other file is damaged.
        let recovered = recover_and_repair(
            &[Some(&correct), None, Some(&correct)],
            Some(&database),
            Some(&damaged_config),
            false,
            |index, material| {
                assert_eq!(index, 1);
                assert_eq!(**material, *correct);
                true
            },
        )
        .unwrap();
        assert_eq!(*recovered, *correct);
    }

    #[test]
    fn missing_or_incorrect_candidates_preserve_existing_encrypted_data() {
        let wrong = Zeroizing::new(key(41));
        let actual = key(42);
        let database = synthetic_container(MAGIC, &actual, b"synthetic db");
        for carriers in [vec![Some(&wrong), None], vec![None, None]] {
            assert!(
                recover_and_repair(&carriers, Some(&database), None, false, |_, _| panic!(
                    "unverified key must not write"
                ))
                .is_err()
            );
        }
        assert!(recover_and_repair(
            &[Some(&wrong), None],
            Some(MAGIC),
            None,
            false,
            |_, _| panic!("truncated encrypted container must not write")
        )
        .is_err());
    }

    #[test]
    fn authenticated_read_survives_carrier_error_without_any_repair() {
        let correct = Zeroizing::new(key(49));
        let database = synthetic_container(MAGIC, &correct, b"synthetic db");
        let selected = recover_and_repair(
            &[Some(&correct), None, None],
            Some(&database),
            None,
            true,
            |_, _| panic!("a read failure must never repair any carrier"),
        )
        .unwrap();
        assert_eq!(*selected, *correct);
    }

    #[test]
    fn legacy_config_authenticates_the_correct_recovery_key() {
        let stale = Zeroizing::new(key(52));
        let correct = Zeroizing::new(key(53));
        let legacy = synthetic_container(
            crate::services::config::crypto::MAGIC,
            &correct,
            b"legacy fixture",
        );
        let mut repaired = Vec::new();
        let result = recover_and_repair(
            &[Some(&stale), None, Some(&correct)],
            None,
            Some(&legacy),
            false,
            |index, material| {
                assert_eq!(**material, *correct);
                repaired.push(index);
                true
            },
        )
        .unwrap();
        assert_eq!(*result, *correct);
        assert_eq!(repaired, vec![0, 1]);
    }

    #[test]
    fn fresh_provisioning_without_encrypted_data_requires_persistence() {
        let mut saved = Vec::new();
        let generated = recover_and_repair(&[None, None], None, None, false, |index, material| {
            saved.push((index, Zeroizing::new(**material)));
            true
        })
        .unwrap();
        assert!(saved.iter().all(|(_, key)| **key == *generated));
        assert_eq!(saved.len(), 2);
        assert!(recover_and_repair(&[None, None], None, None, false, |_, _| false).is_err());
        assert!(
            recover_and_repair(&[None, None], None, None, true, |_, _| panic!(
                "unavailable store must not provision"
            ))
            .is_err()
        );
        let a = Zeroizing::new(key(55));
        let b = Zeroizing::new(key(56));
        assert!(
            recover_and_repair(&[Some(&a), Some(&b)], None, None, false, |_, _| panic!(
                "unvalidated conflict must not write"
            ))
            .is_err()
        );
    }

    #[test]
    fn recovery_reader_preserves_recognizable_truncated_and_oversized_files() {
        let path = db_path("recovery-read");
        fs::write(&path, &MAGIC[..4]).unwrap();
        assert_eq!(
            read_recovery_container(&path, MAGIC, 64)
                .unwrap()
                .as_deref(),
            Some(&MAGIC[..4])
        );
        let mut oversized = MAGIC.to_vec();
        oversized.resize(65, 0);
        fs::write(&path, &oversized).unwrap();
        assert!(read_recovery_container(&path, MAGIC, 64).is_err());
        assert_eq!(fs::read(&path).unwrap(), oversized);
        fs::remove_file(&path).unwrap();
    }

    #[test]
    fn save_then_load_roundtrips() {
        let path = db_path("roundtrip");
        let k = key(7);
        let payload = b"sqlite-image-bytes";
        save(&path, &k, payload).expect("save");
        let raw = fs::read(&path).expect("read");
        assert!(raw.starts_with(MAGIC));
        assert_eq!(raw.len(), HEADER_BYTES + payload.len() + 16); // + GCM tag
        match load(&path, &k).expect("load") {
            LoadOutcome::Bytes(b) => assert_eq!(b, payload),
            other => panic!("unexpected outcome: {other:?}"),
        }
        wipe_database_files(&path).expect("wipe");
        assert!(!path.exists());
    }

    #[test]
    fn wrong_key_tampering_and_foreign_files_are_rejected() {
        let path = db_path("reject");
        let k = key(9);
        save(&path, &k, b"payload").expect("save");
        assert!(matches!(
            load(&path, &key(10)).expect("load"),
            LoadOutcome::WrongKey
        ));

        // A flipped ciphertext bit → the auth tag does not match → WrongKey.
        let mut raw = fs::read(&path).expect("read");
        let i = raw.len() - 3;
        raw[i] ^= 0xFF;
        fs::write(&path, &raw).expect("write");
        assert!(matches!(
            load(&path, &k).expect("load"),
            LoadOutcome::WrongKey
        ));

        fs::write(&path, b"garbage-not-a-db").expect("write");
        assert!(matches!(
            load(&path, &k).expect("load"),
            LoadOutcome::Foreign
        ));
        wipe_database_files(&path).expect("wipe");
    }

    #[test]
    fn missing_file_is_missing() {
        let path = db_path("missing");
        let _ = fs::remove_file(&path);
        assert!(matches!(
            load(&path, &key(1)).expect("load"),
            LoadOutcome::Missing
        ));
    }

    #[test]
    fn plaintext_sqlite_file_is_foreign() {
        let path = db_path("plaintext");
        let k = key(3);
        // A file with a SQLite header is not our container: recreate it.
        fs::write(&path, b"SQLite format 3\0....").expect("write");
        assert!(matches!(
            load(&path, &k).expect("load"),
            LoadOutcome::Foreign
        ));
        wipe_database_files(&path).expect("wipe");
    }

    #[test]
    fn restore_of_empty_image_does_not_panic() {
        let mut conn = Connection::open_in_memory().expect("conn");
        let _ = restore(&mut conn, &[]);
    }

    #[cfg(windows)]
    #[test]
    fn dpapi_key_file_roundtrip() {
        let path = db_path("dpapi-key").with_extension("key");
        let expected = key(7);
        write_key_file(&path, &expected).expect("write key file");
        assert_eq!(
            read_key_file(&path).expect("read key file").as_deref(),
            Some(&expected)
        );
        let _ = fs::remove_file(&path);
        let _ = fs::remove_file(path.with_extension("key.tmp"));
    }

    #[test]
    fn rename_with_retry_replaces_target_and_leaves_no_temp() {
        let path = db_path("rename");
        let tmp = tmp_path(&path);
        fs::write(&path, b"old").expect("write old");
        fs::write(&tmp, b"new").expect("write tmp");
        rename_with_retry(&tmp, &path).expect("rename");
        assert_eq!(fs::read(&path).expect("read"), b"new");
        assert!(!tmp.exists());
        let _ = fs::remove_file(&path);
    }

    #[test]
    fn prune_keeps_newest_quarantine_files() {
        let dir = temp_dir().join("prune");
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("prune dir");
        let path = dir.join("x.db");
        let stamps: Vec<u64> = (1..=MAX_QUARANTINE_FILES as u64 + 2).collect();
        let files: Vec<(u64, PathBuf)> = stamps
            .iter()
            .map(|stamp| (*stamp, dir.join(format!("x.db.unreadable-{stamp}"))))
            .collect();
        for (_, file) in &files {
            fs::write(file, b"quarantined").expect("write quarantine");
        }
        let newest = files.last().expect("newest").1.clone();
        prune_quarantine_files(&path, &newest);
        let keep_from = stamps.len() - MAX_QUARANTINE_FILES;
        for (index, (stamp, file)) in files.iter().enumerate() {
            if index < keep_from {
                assert!(!file.exists(), "stamp {stamp} must be wiped");
            } else {
                assert!(file.exists(), "stamp {stamp} must survive");
            }
        }
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn prune_never_removes_the_newest_quarantine_file() {
        let dir = temp_dir().join("prune-guard");
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("prune-guard dir");
        let path = dir.join("x.db");
        // The just-quarantined file carries the oldest stamp: the guard must
        // keep it even though it sorts first for removal.
        let stamps: Vec<u64> = (100..100 + MAX_QUARANTINE_FILES as u64 + 2).collect();
        let files: Vec<(u64, PathBuf)> = stamps
            .iter()
            .map(|stamp| (*stamp, dir.join(format!("x.db.unreadable-{stamp}"))))
            .collect();
        for (_, file) in &files {
            fs::write(file, b"quarantined").expect("write quarantine");
        }
        let newest = files.first().expect("newest").1.clone();
        prune_quarantine_files(&path, &newest);
        assert!(files[0].1.exists(), "newest stamp must survive");
        assert!(!files[1].1.exists(), "second-oldest stamp must be wiped");
        for (_, file) in files.iter().skip(2) {
            assert!(file.exists(), "newer stamps must survive");
        }
        let _ = fs::remove_dir_all(&dir);
    }
}
