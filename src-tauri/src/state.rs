//! Shared managed application state.

use std::fs;
use std::io::Read;
use std::path::{Component, Path, PathBuf};
use zeroize::Zeroizing;

use tauri::{AppHandle, Manager};
use tracing::{info, warn};

use crate::error::AppError;
use crate::services::db::Db;
use crate::services::sync::SyncManager;

/// Name of the data directory used by versions before 0.2.19.
/// The Tauri identifier (`com.kmaruda.phonebook`) must no longer be
/// the visible folder name in `%APPDATA%`.
const LEGACY_DATA_DIR: &str = "com.kmaruda.phonebook";

/// Last component of a path for logs and user-facing errors. Full paths embed
/// the user's drive letter and home directory name; only the folder name is
/// meaningful in diagnostics and never identifies the account.
fn dir_label(path: &Path) -> String {
    path.file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_else(|| "<unknown>".to_string())
}

/// State available to all commands via `State<'_, AppState>`.
///
/// Cheap-to-clone handle (`Arc` inside `Db` and `SyncManager`),
/// so background tasks can own it without borrowing `AppHandle`.
#[derive(Clone)]
pub struct AppState {
    /// Application data folder: `config.json` and `phonebook.db`.
    pub config_dir: PathBuf,
    pub db: Db,
    pub sync: SyncManager,
}

impl AppState {
    pub fn prepare_data_dir(app: &AppHandle) -> Result<PathBuf, AppError> {
        let config_dir = app.path().app_data_dir().map_err(|e| {
            AppError::Config(format!(
                "не удалось определить папку данных приложения: {e}"
            ))
        })?;
        migrate_legacy_app_data(app, &config_dir)?;
        Ok(config_dir)
    }

    pub fn init(config_dir: PathBuf) -> Result<Self, AppError> {
        let db = Db::open(&config_dir.join("phonebook.db"))?;
        if crate::services::config::ConfigStore::initialize_directory_ownership(&config_dir, &db)
            .is_err()
        {
            // Keep the application available, but never trust hidden rows.
            warn!("Directory ownership could not be established");
        }
        Ok(Self {
            config_dir,
            db,
            sync: SyncManager::new(),
        })
    }
}

/// Moves `%APPDATA%\com.kmaruda.phonebook` to the new directory
/// `%APPDATA%\KMAruda PhoneBook`, so an update does not start with an empty
/// cache and settings. First tries to atomically rename the directory; if
/// the new directory already exists, copies the missing files, and removes the old one.
fn migrate_legacy_app_data(app: &AppHandle, new_dir: &Path) -> Result<(), AppError> {
    let Some(old_dir) = legacy_data_dir(app) else {
        return Ok(());
    };
    if old_dir == new_dir || !old_dir.is_dir() {
        return Ok(());
    }

    match migrate_legacy_dir(&old_dir, new_dir) {
        Ok(true) => {
            info!(
                old = %dir_label(&old_dir),
                new = %dir_label(new_dir),
                "каталог данных приложения перенесён"
            );
            cleanup_legacy_local_data(app, new_dir);
        }
        Ok(false) => {}
        Err(error) => {
            warn!(
                old = %dir_label(&old_dir),
                new = %dir_label(new_dir),
                %error,
                "не удалось перенести каталог данных"
            );
            return Err(AppError::Config(format!(
                "не удалось перенести данные из {} в {}: {error}",
                dir_label(&old_dir),
                dir_label(new_dir)
            )));
        }
    }
    Ok(())
}

fn legacy_data_dir(app: &AppHandle) -> Option<PathBuf> {
    // `APPDATA` is %APPDATA% (Roaming). We do not use data_dir():
    // appDirectoriesOverride may change it too, and the old directory must be
    // found by exactly the old path.
    if let Some(dir) = std::env::var_os("APPDATA") {
        return Some(PathBuf::from(dir).join(LEGACY_DATA_DIR));
    }
    app.path()
        .data_dir()
        .ok()
        .map(|dir| dir.join(LEGACY_DATA_DIR))
}

/// Generates a random hex string of `len` bytes using `getrandom`.
fn random_hex(len: usize) -> std::io::Result<String> {
    let mut buf = vec![0u8; len];
    getrandom::getrandom(&mut buf).map_err(|e| std::io::Error::other(e.to_string()))?;
    Ok(buf.iter().map(|b| format!("{b:02x}")).collect())
}

/// Defense-in-depth guard for migration entries: `child` must be exactly one
/// plain-name component deeper than `root`. Rejects `..`, `.`, absolute paths
/// and anything that would escape the destination directory. Lexical check
/// only, because the destination may not exist yet (no canonicalization).
fn is_direct_child(root: &Path, child: &Path) -> bool {
    let root_parts: Vec<Component> = root.components().collect();
    let child_parts: Vec<Component> = child.components().collect();
    if child_parts.len() != root_parts.len() + 1 {
        return false;
    }
    if !child_parts[..root_parts.len()].iter().eq(root_parts.iter()) {
        return false;
    }
    matches!(child_parts.last(), Some(Component::Normal(_)))
}

/// Recursively copies `src` into `dst`, creating subdirectories as needed.
/// Each file is first copied to an unpredictable temporary name and then
/// atomically renamed into place so an interrupted copy never leaves a
/// partial final file. If the destination file already exists it is kept
/// (not overwritten).
fn copy_dir_recursive(src: &Path, dst: &Path) -> std::io::Result<()> {
    fs::create_dir_all(dst)?;
    for entry in fs::read_dir(src)? {
        let entry = entry?;
        let file_type = entry.file_type()?;
        let dest_path = dst.join(entry.file_name());

        // Entry names come from the filesystem and cannot contain separators,
        // but the check makes the invariant explicit and blocks any crafted
        // name (e.g. via a future caller) from escaping `dst`.
        if !is_direct_child(dst, &dest_path) {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "entry name escapes the destination directory",
            ));
        }

        if file_type.is_dir() {
            copy_dir_recursive(&entry.path(), &dest_path)?;
        } else if file_type.is_file() {
            if !dest_path.exists() {
                // Generate an unpredictable temporary name.
                let tmp_path = dst.join(format!(".migration-tmp-{}", random_hex(16)?));

                // Create the temp file with create_new(true) to avoid collisions.
                let mut src_file = fs::File::open(entry.path())?;
                let mut tmp_file = fs::OpenOptions::new()
                    .write(true)
                    .create_new(true)
                    .open(&tmp_path)?;

                // Copy contents via std::io::copy.
                if let Err(e) = std::io::copy(&mut src_file, &mut tmp_file) {
                    drop(tmp_file);
                    fs::remove_file(&tmp_path).ok();
                    return Err(e);
                }

                // Sync to ensure data is flushed to disk before rename.
                if let Err(e) = tmp_file.sync_all() {
                    drop(tmp_file);
                    fs::remove_file(&tmp_path).ok();
                    return Err(e);
                }
                drop(tmp_file);

                // Preserve the source file's permissions.
                let src_metadata = fs::metadata(entry.path())?;
                if let Err(e) = fs::set_permissions(&tmp_path, src_metadata.permissions()) {
                    fs::remove_file(&tmp_path).ok();
                    return Err(e);
                }

                // Atomically rename into place. If the destination appeared
                // between the exists() check and this call (another app
                // instance racing the migration), keep the existing file per
                // the documented semantics instead of failing the run.
                match fs::rename(&tmp_path, &dest_path) {
                    Ok(()) => {}
                    Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
                        fs::remove_file(&tmp_path).ok();
                    }
                    Err(e) => {
                        fs::remove_file(&tmp_path).ok();
                        return Err(e);
                    }
                }
            }
        } else {
            // Only the entry name: the error text can reach the user-facing
            // AppError message, so the full source path must not be embedded.
            return Err(std::io::Error::new(
                std::io::ErrorKind::Unsupported,
                format!(
                    "unsupported file type for {}: {:?}",
                    entry.file_name().to_string_lossy(),
                    file_type
                ),
            ));
        }
    }
    Ok(())
}

/// Joins the legacy directory onto `base` and rejects targets that overlap
/// with the active data directory. `LOCALAPPDATA` is environment-controlled,
/// so a tampered value must not point the cleanup at live data.
fn legacy_local_cleanup_target(base: &Path, config_dir: &Path) -> Option<PathBuf> {
    let candidate = base.join(LEGACY_DATA_DIR);
    if candidate == config_dir || config_dir.starts_with(&candidate) {
        return None;
    }
    Some(candidate)
}

/// The old `%APPDATA%\com.kmaruda.phonebook` contains only the cache,
/// WebView2 profile and logs. After the main data is transferred it can be removed,
/// so the profile does not keep a second, no-longer-used folder.
fn cleanup_legacy_local_data(app: &AppHandle, config_dir: &Path) {
    let base = std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .or_else(|| app.path().local_data_dir().ok());
    let Some(base) = base else {
        return;
    };
    let Some(old_dir) = legacy_local_cleanup_target(&base, config_dir) else {
        return;
    };
    if !old_dir.is_dir() {
        return;
    }
    match fs::remove_dir_all(&old_dir) {
        Ok(()) => info!(
            path = %dir_label(&old_dir),
            "старый каталог локальных данных удалён"
        ),
        Err(error) => warn!(
            path = %dir_label(&old_dir),
            %error,
            "не удалось удалить старый каталог локальных данных"
        ),
    }
}

// Do not discard an old encrypted container or its only DPAPI recovery key
// when the destination already contains a different protected file.
fn ensure_protected_migration_no_conflict(old: &Path, new: &Path) -> std::io::Result<()> {
    for (name, magic) in [
        ("phonebook.key", None),
        ("config.key", None),
        ("phonebook.db", Some(b"KMPBENC1")),
        ("config.json", Some(b"KMPBCFG1")),
        ("contact-annotations.bin", None),
        ("directory-owners.bin", None),
    ] {
        let source = old.join(name);
        let destination = new.join(name);
        let (source_meta, destination_meta) = match (
            fs::symlink_metadata(&source),
            fs::symlink_metadata(&destination),
        ) {
            (Ok(source), Ok(destination)) => (source, destination),
            (Err(error), _) | (_, Err(error)) if error.kind() == std::io::ErrorKind::NotFound => {
                continue
            }
            (Err(error), _) | (_, Err(error)) => return Err(error),
        };
        if !source_meta.file_type().is_file() || !destination_meta.file_type().is_file() {
            return Err(std::io::Error::other(
                "Unsupported protected migration file type; original data preserved",
            ));
        }
        if let Some(magic) = magic {
            let recognized = |path: &Path| -> std::io::Result<bool> {
                let mut prefix = Vec::with_capacity(magic.len());
                fs::File::open(path)?
                    .take(magic.len() as u64)
                    .read_to_end(&mut prefix)?;
                Ok(!prefix.is_empty() && magic.starts_with(&prefix))
            };
            if !recognized(&source)? && !recognized(&destination)? {
                continue;
            }
        }
        if source_meta.len() != destination_meta.len() || !files_equal(&source, &destination)? {
            return Err(std::io::Error::other(
                "Conflicting protected migration files; original data preserved",
            ));
        }
    }
    Ok(())
}

fn files_equal(left: &Path, right: &Path) -> std::io::Result<bool> {
    let mut left = fs::File::open(left)?;
    let mut right = fs::File::open(right)?;
    let mut a = Zeroizing::new([0u8; 8192]);
    let mut b = Zeroizing::new([0u8; 8192]);
    loop {
        let count = left.read(&mut *a)?;
        if count == 0 {
            return Ok(right.read(&mut *b)? == 0);
        }
        match right.read_exact(&mut b[..count]) {
            Ok(()) => {}
            Err(error) if error.kind() == std::io::ErrorKind::UnexpectedEof => return Ok(false),
            Err(error) => return Err(error),
        }
        if a[..count] != b[..count] {
            return Ok(false);
        }
    }
}

/// Extracted separately to test the transfer without a Tauri `AppHandle`.
fn migrate_legacy_dir(old_dir: &Path, new_dir: &Path) -> std::io::Result<bool> {
    if !old_dir.is_dir() || old_dir == new_dir {
        return Ok(false);
    }

    if !new_dir.exists() {
        if let Some(parent) = new_dir.parent() {
            fs::create_dir_all(parent)?;
        }
        if fs::rename(old_dir, new_dir).is_ok() {
            return Ok(true);
        }
    }

    ensure_protected_migration_no_conflict(old_dir, new_dir)?;
    // Copy everything recursively (files and subdirectories).
    copy_dir_recursive(old_dir, new_dir)?;
    // All entries have been transferred successfully; safe to remove old dir.
    fs::remove_dir_all(old_dir)?;
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "kmaruda-state-{name}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .expect("time")
                .as_nanos()
        ));
        fs::create_dir_all(&dir).expect("temp dir");
        dir
    }

    #[test]
    fn migrates_legacy_directory_when_new_does_not_exist() {
        let root = temp_dir("rename");
        let old = root.join(LEGACY_DATA_DIR);
        let new = root.join("KMAruda PhoneBook");
        fs::create_dir_all(&old).expect("old dir");
        fs::write(old.join("config.json"), b"{}").expect("config");
        fs::write(old.join("phonebook.db"), b"db").expect("db");

        assert!(migrate_legacy_dir(&old, &new).expect("migrate"));
        assert!(!old.exists());
        assert_eq!(fs::read(new.join("config.json")).expect("config"), b"{}");
        assert_eq!(fs::read(new.join("phonebook.db")).expect("db"), b"db");
        fs::remove_dir_all(root).ok();
    }

    #[test]
    fn merges_missing_files_when_new_directory_exists() {
        let root = temp_dir("merge");
        let old = root.join(LEGACY_DATA_DIR);
        let new = root.join("KMAruda PhoneBook");
        fs::create_dir_all(&old).expect("old dir");
        fs::create_dir_all(&new).expect("new dir");
        fs::write(old.join("config.json"), b"old").expect("old config");
        fs::write(old.join("phonebook.db"), b"old db").expect("old db");
        fs::write(new.join("config.json"), b"new").expect("new config");

        assert!(migrate_legacy_dir(&old, &new).expect("migrate"));
        assert!(!old.exists());
        assert_eq!(fs::read(new.join("config.json")).expect("config"), b"new");
        assert_eq!(fs::read(new.join("phonebook.db")).expect("db"), b"old db");
        fs::remove_dir_all(root).ok();
    }

    #[test]
    fn migrates_nested_subdirectory_files() {
        let root = temp_dir("nested");
        let old = root.join(LEGACY_DATA_DIR);
        let new = root.join("KMAruda PhoneBook");
        fs::create_dir_all(&old).expect("old dir");
        fs::create_dir_all(old.join("subdir")).expect("subdir");
        fs::create_dir_all(old.join("subdir").join("deep")).expect("deep dir");
        fs::write(old.join("config.json"), b"{}").expect("config");
        fs::write(old.join("subdir").join("data.txt"), b"nested").expect("nested file");
        fs::write(old.join("subdir").join("deep").join("inner.db"), b"deep db").expect("deep file");

        assert!(migrate_legacy_dir(&old, &new).expect("migrate"));
        assert!(!old.exists());
        assert_eq!(fs::read(new.join("config.json")).expect("config"), b"{}");
        assert_eq!(
            fs::read(new.join("subdir").join("data.txt")).expect("nested file"),
            b"nested"
        );
        assert_eq!(
            fs::read(new.join("subdir").join("deep").join("inner.db")).expect("deep file"),
            b"deep db"
        );
        fs::remove_dir_all(root).ok();
    }

    #[test]
    fn moves_existing_encrypted_data_without_provisioning_fresh_carriers() {
        let root = temp_dir("protected-migration");
        let old = root.join(LEGACY_DATA_DIR);
        let new = root.join("KMAruda PhoneBook");
        fs::create_dir_all(&old).unwrap();
        fs::create_dir_all(&new).unwrap();
        fs::write(old.join("phonebook.db"), b"KMPBENC1synthetic").unwrap();
        fs::write(old.join("config.key"), b"KMPBKEY1synthetic-carrier").unwrap();
        assert!(migrate_legacy_dir(&old, &new).unwrap());
        assert_eq!(
            fs::read(new.join("phonebook.db")).unwrap(),
            b"KMPBENC1synthetic"
        );
        assert_eq!(
            fs::read(new.join("config.key")).unwrap(),
            b"KMPBKEY1synthetic-carrier"
        );
        assert!(!new.join("phonebook.key").exists());
        assert!(!old.exists());
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn protected_file_conflict_preserves_both_directories() {
        let root = temp_dir("protected-conflict");
        let old = root.join(LEGACY_DATA_DIR);
        let new = root.join("KMAruda PhoneBook");
        fs::create_dir_all(&old).unwrap();
        fs::create_dir_all(&new).unwrap();
        fs::write(old.join("phonebook.key"), b"KMPBKEY1old").unwrap();
        fs::write(new.join("phonebook.key"), b"KMPBKEY1new").unwrap();
        fs::write(old.join("phonebook.db"), b"KMPBENC1synthetic").unwrap();
        assert!(migrate_legacy_dir(&old, &new).is_err());
        assert_eq!(fs::read(old.join("phonebook.key")).unwrap(), b"KMPBKEY1old");
        assert_eq!(fs::read(new.join("phonebook.key")).unwrap(), b"KMPBKEY1new");
        assert!(old.join("phonebook.db").exists());
        assert!(!new.join("phonebook.db").exists());
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn private_sidecar_migration_conflicts_preserve_both_directories() {
        for name in ["directory-owners.bin", "contact-annotations.bin"] {
            let root = temp_dir("sidecar-migration");
            let old = root.join(LEGACY_DATA_DIR);
            let new = root.join("KMAruda PhoneBook");
            fs::create_dir_all(&old).unwrap();
            fs::create_dir_all(&new).unwrap();
            fs::write(old.join(name), b"same-size-a").unwrap();
            fs::write(new.join(name), b"same-size-b").unwrap();
            assert!(migrate_legacy_dir(&old, &new).is_err());
            assert_eq!(fs::read(old.join(name)).unwrap(), b"same-size-a");
            assert_eq!(fs::read(new.join(name)).unwrap(), b"same-size-b");
            fs::write(new.join(name), b"same-size-a").unwrap();
            assert!(migrate_legacy_dir(&old, &new).unwrap());
            assert_eq!(fs::read(new.join(name)).unwrap(), b"same-size-a");
            fs::remove_dir_all(root).unwrap();
        }
    }

    #[test]
    fn truncated_encrypted_prefix_conflict_preserves_both_directories() {
        let root = temp_dir("truncated-protected-conflict");
        let old = root.join(LEGACY_DATA_DIR);
        let new = root.join("KMAruda PhoneBook");
        fs::create_dir_all(&old).unwrap();
        fs::create_dir_all(&new).unwrap();
        for (name, magic) in [("phonebook.db", b"KMPBENC1"), ("config.json", b"KMPBCFG1")] {
            for length in 1..magic.len() {
                for (source, destination) in [
                    (&magic[..length], &b"plain"[..]),
                    (&b"plain"[..], &magic[..length]),
                ] {
                    fs::write(old.join(name), source).unwrap();
                    fs::write(new.join(name), destination).unwrap();
                    assert!(migrate_legacy_dir(&old, &new).is_err());
                    assert_eq!(fs::read(old.join(name)).unwrap(), source);
                    assert_eq!(fs::read(new.join(name)).unwrap(), destination);
                }
            }
            fs::remove_file(old.join(name)).unwrap();
            fs::remove_file(new.join(name)).unwrap();
        }
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn preserves_existing_destination_files() {
        let root = temp_dir("preserve");
        let old = root.join(LEGACY_DATA_DIR);
        let new = root.join("KMAruda PhoneBook");
        fs::create_dir_all(&old).expect("old dir");
        fs::create_dir_all(old.join("subdir")).expect("old subdir");
        fs::create_dir_all(new.join("subdir")).expect("new subdir");
        fs::write(old.join("config.json"), b"old config").expect("old config");
        fs::write(old.join("phonebook.db"), b"old db").expect("old db");
        fs::write(old.join("subdir").join("extra.txt"), b"extra old").expect("extra old");
        fs::write(new.join("config.json"), b"new config").expect("new config");
        fs::write(new.join("phonebook.db"), b"new db").expect("new db");

        assert!(migrate_legacy_dir(&old, &new).expect("migrate"));
        assert!(!old.exists());
        // Existing files must be preserved.
        assert_eq!(
            fs::read(new.join("config.json")).expect("config"),
            b"new config"
        );
        assert_eq!(fs::read(new.join("phonebook.db")).expect("db"), b"new db");
        // Missing file from old dir should have been copied.
        assert_eq!(
            fs::read(new.join("subdir").join("extra.txt")).expect("extra"),
            b"extra old"
        );
        fs::remove_dir_all(root).ok();
    }

    #[cfg(unix)]
    #[test]
    fn unsupported_symlink_prevents_deletion() {
        let root = temp_dir("special");
        let old = root.join(LEGACY_DATA_DIR);
        let new = root.join("KMAruda PhoneBook");
        fs::create_dir_all(&old).expect("old dir");
        fs::write(old.join("config.json"), b"{}").expect("config");

        // The atomic rename fast path never inspects entries and succeeds on
        // Linux even with a dangling symlink present, so pre-create the
        // destination to force the copy path where unsupported types are
        // rejected.
        fs::create_dir_all(&new).expect("new dir");

        // Create a dangling symlink which is neither file nor directory.
        let link_path = old.join("dangling_link");
        std::os::unix::fs::symlink("/nonexistent/target", &link_path)
            .expect("failed to create dangling symlink for test");

        // Migration should fail because of the unsupported entry.
        let result = migrate_legacy_dir(&old, &new);
        assert!(result.is_err());
        // Old directory must still exist (not deleted).
        assert!(old.exists());
        assert!(link_path.symlink_metadata().is_ok());
        // The unsupported entry must not be propagated to the new directory.
        assert!(!new.join("dangling_link").exists());

        fs::remove_file(&link_path).ok();
        fs::remove_dir_all(root).ok();
    }

    #[test]
    fn cleanup_target_is_normal_legacy_path() {
        let base = PathBuf::from("/tmp/localdata");
        let config_dir = PathBuf::from("/tmp/KMAruda PhoneBook");
        let target = legacy_local_cleanup_target(&base, &config_dir);
        assert_eq!(target, Some(base.join(LEGACY_DATA_DIR)));
    }

    #[test]
    fn cleanup_target_rejects_exact_config_dir_overlap() {
        let base = PathBuf::from("/tmp");
        let config_dir = base.join(LEGACY_DATA_DIR);
        assert_eq!(legacy_local_cleanup_target(&base, &config_dir), None);
    }

    #[test]
    fn cleanup_target_rejects_config_dir_inside_candidate() {
        let base = PathBuf::from("/tmp");
        let config_dir = base.join(LEGACY_DATA_DIR).join("subdir");
        assert_eq!(legacy_local_cleanup_target(&base, &config_dir), None);
    }
}
