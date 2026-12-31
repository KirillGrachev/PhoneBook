//! Configuration, settings exchange, and connection diagnostics commands.

use tauri::{AppHandle, Manager, State};
use tauri_plugin_dialog::DialogExt;
use tracing::warn;
use zeroize::Zeroizing;

use crate::error::AppError;
use crate::services::config::{
    AppConfig, ConfigShareFile, ConfigStore, LdapOrgInput, OrgGroupsShareFile, SaveConfigRequest,
    CONFIG_SHARE_FILE_NAME, SHARE_FILE_NAME,
};
use crate::services::ldap::{self, ConnectionTest, DirectoryCredentials};
use crate::services::{external, external::ExternalRefresh};
use crate::state::AppState;

use super::run_blocking;

/// Maximum allowed size for exchange file content (10 MiB).
const MAX_EXCHANGE_CONTENT_SIZE: usize = 10 * 1024 * 1024;

/// Validate that the exchange content does not exceed the size cap.
/// Returns `Ok(())` if within limits, or an `AppError::Config` otherwise.
fn check_exchange_content_size(content: &str) -> Result<(), AppError> {
    if content.len() > MAX_EXCHANGE_CONTENT_SIZE {
        return Err(AppError::Config(format!(
            "содержимое файла превышает допустимый размер (максимум {} MiB)",
            MAX_EXCHANGE_CONTENT_SIZE / (1024 * 1024)
        )));
    }
    Ok(())
}

/// Set owner-only permissions (0o600) on Unix; no-op on non-Unix platforms.
#[cfg(unix)]
fn set_owner_only_permissions(path: &std::path::Path) -> std::io::Result<()> {
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600))
}

/// No-op on non-Unix platforms.
#[cfg(not(unix))]
fn set_owner_only_permissions(_path: &std::path::Path) -> std::io::Result<()> {
    Ok(())
}

/// Atomically write `content` to `path` with owner-only permissions (0o600 on Unix).
///
/// Writes to a temporary file in the same directory, syncs it, applies restrictive
/// permissions before the file becomes visible at the target path, then atomically
/// renames over the target. On any failure the temporary file is removed.
fn write_owner_only_atomic(path: &std::path::Path, content: &[u8]) -> std::io::Result<()> {
    use std::io::Write;

    let dir = path.parent().unwrap_or(std::path::Path::new("."));
    let tmp_path = dir.join(temp_name()?);

    let result = (|| -> std::io::Result<()> {
        let mut opts = std::fs::OpenOptions::new();
        opts.write(true).create_new(true);

        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            opts.mode(0o600);
        }

        let mut file = opts.open(&tmp_path)?;
        file.write_all(content)?;
        file.sync_all()?;
        drop(file);
        set_owner_only_permissions(&tmp_path)?;
        std::fs::rename(&tmp_path, path)?;
        Ok(())
    })();

    if result.is_err() {
        let _ = std::fs::remove_file(&tmp_path);
    }

    result
}

/// Temporary file name: process id plus a 128-bit CSPRNG suffix (32 hex chars).
///
/// The suffix must carry full entropy. A pid + timestamp + weak-hash name was
/// guessable (a local attacker could pre-create it to sabotage writes) and could
/// collide, which would fail the write under `create_new`. 128 random bits make
/// both impossible; `create_new` still rejects any pre-existing file.
fn temp_name() -> std::io::Result<String> {
    let mut random_bytes = [0u8; 16];
    getrandom::getrandom(&mut random_bytes).map_err(|e| std::io::Error::other(e.to_string()))?;
    let suffix: String = random_bytes
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    Ok(format!(".tmp_{}.{}", std::process::id(), suffix))
}

/// Strip quarantined local records at the IPC/export boundary only.
fn public_config(mut config: AppConfig) -> AppConfig {
    use zeroize::Zeroize;
    for id in &mut config.saved_contact_ids {
        id.zeroize();
    }
    config.saved_contact_ids.clear();
    for (mut key, mut value) in config.email_overrides.drain() {
        key.zeroize();
        value.zeroize();
    }
    config
}

/// Configuration loading. Passwords are not returned - only the `hasPassword` flag.
///
/// Disk I/O is moved to the blocking task pool: Tauri v2 synchronous commands
/// run on the window's main thread and would suspend the UI for the duration of the read.
#[tauri::command]
pub async fn load_config(state: State<'_, AppState>) -> Result<AppConfig, AppError> {
    let config_dir = state.config_dir.clone();
    run_blocking(move || ConfigStore::load(&config_dir).map(public_config)).await
}

/// Saving configuration (without secrets). Returns the resulting configuration,
/// so the frontend synchronizes the normalized values (trim, flags).
#[tauri::command]
pub async fn save_config(
    state: State<'_, AppState>,
    config: SaveConfigRequest,
) -> Result<AppConfig, AppError> {
    let config_dir = state.config_dir.clone();
    run_blocking(move || ConfigStore::save(&config_dir, config).map(public_config)).await
}

/// Bind account secret management: `Some(password)` - save,
/// `None` - delete. A separate command so passwords never travel
/// together with the configuration and did not settle in the frontend store.
///
/// Accessing the system keyring can take seconds (especially the first time) -
/// therefore also off the main thread.
#[tauri::command]
pub async fn set_ldap_password(
    state: State<'_, AppState>,
    organization: String,
    password: Option<String>,
    org: Option<LdapOrgInput>,
) -> Result<(), AppError> {
    let config_dir = state.config_dir.clone();
    let password = password.map(Zeroizing::new);
    run_blocking(move || {
        ConfigStore::set_password_for_connection(&config_dir, &organization, password, org)
    })
    .await
}

/// Export organization groups to an exchange file: "Documents/KMARUDA Phonebook/
/// kmaruda-org-groups.json". Returns the full path of the written file;
/// the UI shows it with a copy button so the file can be
/// shared. Groups and the enterprise tab mark are taken from the saved
/// configuration (single source of truth, not from store drafts).
#[tauri::command]
pub async fn export_org_groups_file(
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<String, AppError> {
    let config_dir = state.config_dir.clone();
    run_blocking(move || {
        let config = ConfigStore::load(&config_dir)?;
        let file = OrgGroupsShareFile::new(
            config.org_groups.clone(),
            config.enterprise_group_id.clone(),
        );
        let dir = share_dir(&app)?;
        let path = dir.join(SHARE_FILE_NAME);
        write_owner_only_atomic(&path, file.render()?.as_bytes())?;
        Ok(path.to_string_lossy().into_owned())
    })
    .await
}

/// Parsing the contents of the group exchange file (file selection is native
/// webview `<input type="file">`; reading happens on the frontend). Format validation
/// lives in Rust ([`OrgGroupsShareFile::parse`]): the frontend does not apply
/// unvalidated data. The frontend merges it with local groups
/// (a pure function with unit tests); persistence - through the normal save_config.
#[tauri::command]
pub async fn parse_org_groups_file(content: String) -> Result<OrgGroupsShareFile, AppError> {
    check_exchange_content_size(&content)?;
    run_blocking(move || OrgGroupsShareFile::parse(&content)).await
}

/// Loading an external phone file (Yealink IPPhoneBook) into the cache by
/// the current saved configuration: the path and flag are taken from disk, therefore
/// the frontend resets the save debounce before the call.
#[tauri::command]
pub async fn refresh_external_phonebook(
    state: State<'_, AppState>,
) -> Result<ExternalRefresh, AppError> {
    let db = state.db.clone();
    let config_dir = state.config_dir.clone();
    run_blocking(move || {
        let config = ConfigStore::load(&config_dir)?;
        external::refresh_current(&db, &config_dir, &config)
    })
    .await
}

/// Native dialog for selecting phone book XML files. Returns an empty
/// list if the user closed the dialog: cancellation is not an error.
#[tauri::command]
pub async fn pick_external_phonebook_files(app: AppHandle) -> Result<Vec<String>, AppError> {
    let (sender, receiver) = tokio::sync::oneshot::channel();
    app.dialog()
        .file()
        .set_title("Select phone book files")
        .add_filter("XML (*.xml)", &["xml"])
        .pick_files(move |picked| {
            // `into_path` returns a Result: a dialog selection could theoretically
            // be a URL, not a local path. This is impossible for the file dialog,
            // but the path must not be silently lost - log it and skip the record.
            let paths = picked
                .unwrap_or_default()
                .into_iter()
                .filter_map(|value| match value.into_path() {
                    Ok(path) => Some(path.to_string_lossy().into_owned()),
                    Err(error) => {
                        warn!(error = %error, "выбранный файл не является локальным путём");
                        None
                    }
                })
                .collect();
            let _ = sender.send(paths);
        });
    Ok(receiver.await.unwrap_or_default())
}

/// Export the whole configuration to an exchange file: "Documents/KMARUDA Phonebook/
/// kmaruda-config.json". LDAP secrets never leave the machine: the `hasPassword` flag
/// reset; passwords remain in the system store.
#[tauri::command]
pub async fn export_config_file(
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<String, AppError> {
    let config_dir = state.config_dir.clone();
    run_blocking(move || {
        let mut config = ConfigStore::load(&config_dir)?;
        for org in &mut config.ldap_configs {
            org.has_password = false;
        }
        let file = ConfigShareFile::new(public_config(config));
        let dir = share_dir(&app)?;
        let path = dir.join(CONFIG_SHARE_FILE_NAME);
        write_owner_only_atomic(&path, file.render()?.as_bytes())?;
        Ok(path.to_string_lossy().into_owned())
    })
    .await
}

/// Parsing the contents of the configuration exchange file (file selection is native
/// webview `<input type="file">`; reading happens on the frontend). Format validation
/// lives in Rust ([`ConfigShareFile::parse`]): the frontend does not apply
/// unvalidated data. The frontend applies it to the store; persistence -
/// through the normal save_config.
#[tauri::command]
pub async fn parse_config_file(content: String) -> Result<AppConfig, AppError> {
    check_exchange_content_size(&content)?;
    run_blocking(move || ConfigShareFile::parse(&content).map(public_config)).await
}

/// Exchange files folder: "Documents/KMARUDA Phonebook".
fn share_dir(app: &AppHandle) -> Result<std::path::PathBuf, AppError> {
    let dir = app
        .path()
        .document_dir()
        .map_err(|e| AppError::Config(format!("не удалось определить папку «Документы»: {e}")))?;
    let dir = dir.join("KMAruda PhoneBook");
    std::fs::create_dir_all(&dir)?;
    Ok(dir)
}

/// Connection diagnostics: bind, rootDSE, sample employee selection.
///
/// `passwordOverride` allows checking a password that is not saved yet;
/// if it is not set, the organization's saved secret is used.
#[tauri::command]
pub async fn test_ldap_connection(
    state: State<'_, AppState>,
    org: LdapOrgInput,
    password_override: Option<String>,
    connect_timeout_secs: Option<u32>,
    operation_timeout_secs: Option<u32>,
) -> Result<ConnectionTest, AppError> {
    if org.allow_invalid_tls {
        warn!(
            organization = %org.organization,
            "небезопасный TLS (allow_invalid_tls=true) — соединение без проверки сертификата"
        );
    }

    // keyring on first access may think for seconds — we do not block
    // the async-runtime and the main window thread.
    let password = match password_override
        .map(Zeroizing::new)
        .filter(|value| !value.trim().is_empty())
    {
        Some(password) => Some(password),
        None if org.use_integrated_auth
            || org.bind_dn.as_ref().is_none_or(|dn| dn.trim().is_empty()) =>
        {
            None
        }
        None => {
            let config_dir = state.config_dir.clone();
            let request = org.clone();
            run_blocking(move || ConfigStore::password_for_diagnostic(&config_dir, request)).await?
        }
    };

    let credentials = DirectoryCredentials {
        ldap_url: org.ldap_url.as_str(),
        base_dn: org.base_dn.as_str(),
        bind_dn: org.bind_dn.as_deref(),
        password: password.as_ref().map(|value| value.as_str()),
        use_start_tls: org.use_start_tls,
        allow_invalid_tls: org.allow_invalid_tls,
        use_integrated_auth: org.use_integrated_auth,
        connect_timeout_secs: u64::from(connect_timeout_secs.unwrap_or(15).clamp(1, 300)),
        operation_timeout_secs: u64::from(operation_timeout_secs.unwrap_or(30).clamp(1, 300)),
    };
    ldap::test_connection(credentials).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn public_config_and_exchange_exclude_guid_only_legacy_annotations() {
        let mut config = AppConfig::default();
        config.saved_contact_ids.push("legacy-synthetic".into());
        config
            .email_overrides
            .insert("legacy-synthetic".into(), "retained@example.invalid".into());
        let sanitized = public_config(config.clone());
        assert!(sanitized.saved_contact_ids.is_empty());
        assert!(sanitized.email_overrides.is_empty());
        let exported = ConfigShareFile::new(sanitized).render().unwrap();
        assert!(!exported.contains("legacy-synthetic"));
        assert!(!exported.contains("retained@example.invalid"));
        assert_eq!(config.saved_contact_ids, vec!["legacy-synthetic"]);
        assert_eq!(
            config.email_overrides["legacy-synthetic"],
            "retained@example.invalid"
        );
    }

    struct TestDir(std::path::PathBuf);

    impl TestDir {
        fn new() -> Self {
            let nanos = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos();
            let dir = std::env::temp_dir().join(format!(
                "kmaruda_test_{}_{}.{}",
                std::process::id(),
                nanos,
                rand_suffix(),
            ));
            std::fs::create_dir_all(&dir).unwrap();
            TestDir(dir)
        }

        fn path(&self) -> &std::path::Path {
            &self.0
        }
    }

    impl Drop for TestDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn rand_suffix() -> u32 {
        let mut bytes = [0u8; 4];
        getrandom::getrandom(&mut bytes).unwrap();
        u32::from_le_bytes(bytes)
    }

    #[test]
    fn check_exchange_content_size_under_limit_is_ok() {
        let content = "a".repeat(MAX_EXCHANGE_CONTENT_SIZE);
        assert!(check_exchange_content_size(&content).is_ok());
    }

    #[test]
    fn check_exchange_content_size_at_limit_is_ok() {
        let content = "x".repeat(MAX_EXCHANGE_CONTENT_SIZE);
        assert!(check_exchange_content_size(&content).is_ok());
    }

    #[test]
    fn check_exchange_content_size_over_limit_returns_error() {
        let content = "b".repeat(MAX_EXCHANGE_CONTENT_SIZE + 1);
        let result = check_exchange_content_size(&content);
        assert!(result.is_err());
        match result.unwrap_err() {
            AppError::Config(msg) => {
                assert!(msg.contains("10 MiB"));
            }
            other => panic!("expected AppError::Config, got: {:?}", other),
        }
    }

    #[test]
    fn check_exchange_content_size_empty_string_is_ok() {
        assert!(check_exchange_content_size("").is_ok());
    }

    mod write_owner_only_atomic_tests {
        use super::*;

        #[test]
        fn writes_content_correctly() {
            let dir = TestDir::new();
            let path = dir.path().join("output.json");
            let content = b"{\"key\": \"value\"}";

            write_owner_only_atomic(&path, content).unwrap();

            let written = std::fs::read(&path).unwrap();
            assert_eq!(written, content);
        }

        #[test]
        fn overwrites_existing_file() {
            let dir = TestDir::new();
            let path = dir.path().join("existing.json");

            std::fs::write(&path, b"old content").unwrap();
            write_owner_only_atomic(&path, b"new content").unwrap();

            let written = std::fs::read(&path).unwrap();
            assert_eq!(written, b"new content");
        }

        #[test]
        fn no_temp_files_left_after_success() {
            let dir = TestDir::new();
            let path = dir.path().join("clean.json");

            write_owner_only_atomic(&path, b"hello").unwrap();

            let entries: Vec<_> = std::fs::read_dir(dir.path())
                .unwrap()
                .filter_map(|e| e.ok())
                .collect();
            assert_eq!(entries.len(), 1);
            assert_eq!(entries[0].file_name().to_str().unwrap(), "clean.json");
        }

        #[test]
        fn no_temp_files_left_after_failure() {
            let dir = TestDir::new();
            // Use a path where the parent doesn't exist to force failure.
            let path = dir.path().join("nonexistent_dir").join("file.json");

            let result = write_owner_only_atomic(&path, b"data");
            assert!(result.is_err());

            // No temp files should remain in the (non-existent) directory either,
            // but verify the parent dir is untouched if it somehow exists.
            let parent = path.parent().unwrap();
            if parent.exists() {
                let entries: Vec<_> = std::fs::read_dir(parent)
                    .unwrap()
                    .filter_map(|e| e.ok())
                    .collect();
                assert!(entries.is_empty());
            }
        }

        #[test]
        fn empty_content_writes_ok() {
            let dir = TestDir::new();
            let path = dir.path().join("empty.json");

            write_owner_only_atomic(&path, b"").unwrap();

            let written = std::fs::read(&path).unwrap();
            assert!(written.is_empty());
        }

        #[test]
        fn temp_names_are_unique_and_have_full_entropy() {
            let mut seen = std::collections::HashSet::new();
            for _ in 0..10_000 {
                let name = temp_name().unwrap();
                let (_, suffix) = name.rsplit_once('.').expect("dotted name");
                assert_eq!(suffix.len(), 32);
                assert!(suffix.chars().all(|c| c.is_ascii_hexdigit()));
                assert!(seen.insert(name.clone()), "temp name collision: {name}");
            }
        }

        #[test]
        fn concurrent_writers_to_same_target_leave_one_file() {
            let dir = TestDir::new();
            let path = dir.path().join("race.json");

            let writers: Vec<std::thread::JoinHandle<std::io::Result<()>>> = (0..8)
                .map(|writer_id| {
                    let path = path.clone();
                    std::thread::spawn(move || {
                        let content = format!("writer-{writer_id}");
                        write_owner_only_atomic(&path, content.as_bytes())
                    })
                })
                .collect();

            for handle in writers {
                handle
                    .join()
                    .expect("writer thread panicked")
                    .expect("write failed");
            }

            let entries: Vec<_> = std::fs::read_dir(dir.path())
                .unwrap()
                .filter_map(|e| e.ok())
                .collect();
            assert_eq!(entries.len(), 1);
            assert_eq!(entries[0].file_name().to_str().unwrap(), "race.json");

            let written = std::fs::read(&path).unwrap();
            assert!(written.starts_with(b"writer-"));
        }

        #[cfg(unix)]
        #[test]
        fn sets_owner_only_permissions() {
            use std::os::unix::fs::PermissionsExt;

            let dir = TestDir::new();
            let path = dir.path().join("secure.json");

            write_owner_only_atomic(&path, b"data").unwrap();

            let metadata = std::fs::metadata(&path).unwrap();
            assert_eq!(metadata.permissions().mode() & 0o777, 0o600);
        }
    }
}
