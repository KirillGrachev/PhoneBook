//! Configuration store: encrypted atomic `config.json` writes and keyring secrets.
//!
//! * `config.json` is AES-256-GCM encrypted (`KMPBCFG1`) and written atomically
//!   (temp file + rename) - no readable settings and no corruption on power loss.
//! * LDAP bind account passwords **never** end up in `config.json`,
//!   nor into the frontend.
//! * When an organization is deleted, its secret is guaranteed to be removed from the keyring.

use std::collections::{HashMap, HashSet};
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

use getrandom::getrandom;
use tracing::{info, warn};
use zeroize::Zeroizing;

use crate::error::AppError;

use super::crypto;
use super::model::{AppConfig, SaveConfigRequest};
use super::validate::{
    normalize_language, normalize_theme, resolve_enterprise_group_id, validate_org_groups,
    validate_orgs,
};

const CONFIG_FILE: &str = "config.json";
/// The keyring service is shared by all application secrets: LDAP passwords
/// (`ldap:<org>`) and the cache encryption key (`db-key`, see `db::encryption`).
pub(crate) const KEYRING_SERVICE: &str = "kmaruda-phonebook";

const MAX_EXTERNAL_PATHS: usize = 100;
const MAX_EXTERNAL_PATH_CHARS: usize = 4096;

pub struct ConfigStore;

impl ConfigStore {
    /// Path to `config.json` inside the application data folder.
    pub fn config_path(dir: &Path) -> PathBuf {
        dir.join(CONFIG_FILE)
    }

    /// Configuration loading. Missing file -> default values,
    /// corrupted -> `.corrupt` backup and default values (without wiping the DB:
    /// the contact cache survives the config problem).
    pub fn load(dir: &Path) -> Result<AppConfig, AppError> {
        let path = Self::config_path(dir);
        let plaintext_on_disk = Self::is_plaintext(&path)?;
        let mut config = Self::load_from_disk(&path)?;
        // Migrate the legacy single path into the list on first load.
        if config.external_phonebook_paths.is_empty() {
            if let Some(path) = config.external_phonebook_path.take() {
                config.external_phonebook_paths = normalize_external_paths(vec![path], None);
            }
        }
        config.external_phonebook_path = config.external_phonebook_paths.first().cloned();
        // Managed fields are computed on every load; never trust a stale
        // `managed` flag written to disk.
        config.managed = false;
        config.managed_profile = None;
        config.managed_revision = None;
        Self::attach_password_flags(&mut config);
        if plaintext_on_disk {
            // One-time migration writes the local config, not the managed
            // overlay: the embedded profile must never leak into config.json.
            Self::write_atomic(&path, &config)?;
            info!("config.json migrated to encrypted storage");
        }
        if let Some(profile) = super::embedded::profile() {
            apply_managed(&mut config, profile);
        }
        Self::attach_password_flags(&mut config);
        Ok(config)
    }

    fn is_plaintext(path: &Path) -> Result<bool, AppError> {
        match fs::read(path) {
            Ok(bytes) => Ok(!bytes.is_empty() && !crypto::is_encrypted(&bytes)),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(false),
            Err(error) => Err(error.into()),
        }
    }

    pub(super) fn load_from_disk(path: &Path) -> Result<AppConfig, AppError> {
        let bytes = match fs::read(path) {
            Ok(bytes) => bytes,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                return Ok(AppConfig::default());
            }
            Err(error) => return Err(error.into()),
        };
        let plain = if crypto::is_encrypted(&bytes) {
            match crypto::config_key(path)
                .map(Zeroizing::new)
                .and_then(|key| crypto::decrypt(&bytes, &key))
            {
                Ok(plain) => Zeroizing::new(plain),
                Err(primary_err) => {
                    // Try legacy key for migration.
                    match crypto::legacy_config_key(path)
                        .map(Zeroizing::new)
                        .and_then(|key| crypto::decrypt(&bytes, &key))
                    {
                        Ok(plain) => {
                            let plain = Zeroizing::new(plain);
                            // Parse to verify the legacy decryption produced valid JSON.
                            match serde_json::from_slice::<AppConfig>(&plain) {
                                Ok(config) => {
                                    info!("config.json decrypted with legacy key, migrating to derived key");
                                    if let Err(e) = Self::write_atomic(path, &config) {
                                        warn!(error = %e, "failed to migrate config.json to derived key");
                                    }
                                    return Ok(config);
                                }
                                Err(_) => {
                                    // Legacy key decrypted but JSON is invalid - fall through
                                    // to the normal corrupt-JSON handling below.
                                    plain
                                }
                            }
                        }
                        Err(_legacy_err) => {
                            // Both keys failed - return the original config_key error.
                            return Err(primary_err);
                        }
                    }
                }
            }
        } else {
            Zeroizing::new(bytes)
        };
        match serde_json::from_slice::<AppConfig>(&plain) {
            Ok(config) => Ok(config),
            Err(_) => {
                warn!("config.json повреждён, делаю резервную копию и использую значения по умолчанию");
                let backup = path.with_extension("json.corrupt");
                let _ = fs::rename(path, &backup);
                Ok(AppConfig::default())
            }
        }
    }

    fn attach_password_flags(config: &mut AppConfig) {
        for org in &mut config.ldap_configs {
            org.has_password = Self::get_password(&org.organization).is_some();
        }
    }

    /// Configuration validation and atomic save.
    /// Returns the saved configuration (with up-to-date `hasPassword`).
    pub fn save(dir: &Path, request: SaveConfigRequest) -> Result<AppConfig, AppError> {
        let path = Self::config_path(dir);
        let previous = Self::load_from_disk(&path)?;

        let ldap_configs = validate_orgs(request.ldap_configs)?;
        let org_groups = validate_org_groups(request.org_groups)?;
        let enterprise_group_id =
            resolve_enterprise_group_id(&org_groups, request.enterprise_group_id);
        let external_phonebook_paths = normalize_external_paths(
            request.external_phonebook_paths,
            request.external_phonebook_path,
        );
        let external_phonebook_intervals = normalize_external_intervals(
            request.external_phonebook_intervals,
            &external_phonebook_paths,
        );

        // Secrets of deleted organizations must not remain in the keyring.
        let kept: Vec<&str> = ldap_configs
            .iter()
            .map(|o| o.organization.as_str())
            .collect();
        for old in &previous.ldap_configs {
            if !kept.contains(&old.organization.as_str())
                && Self::delete_password(&old.organization).is_some()
            {
                info!(organization = %old.organization, "удалён секрет удалённой организации");
            }
        }

        let mut config = AppConfig {
            theme: normalize_theme(&request.theme),
            language: normalize_language(&request.language),
            global_mode: request.global_mode,
            saved_contact_ids: request.saved_contact_ids,
            ldap_configs,
            test_mode: request.test_mode,
            animations_enabled: request.animations_enabled,
            show_avatars: request.show_avatars,
            sync_interval_hours: request.sync_interval_hours.clamp(1, 168),
            ldap_connect_timeout_secs: request.ldap_connect_timeout_secs.clamp(1, 300),
            ldap_operation_timeout_secs: request.ldap_operation_timeout_secs.clamp(1, 300),
            hide_empty_contacts: request.hide_empty_contacts,
            email_overrides: request.email_overrides,
            org_groups,
            enterprise_group_id,
            external_phonebook_path: external_phonebook_paths.first().cloned(),
            external_phonebook_paths,
            external_phonebook_enabled: request.external_phonebook_enabled,
            external_phonebook_intervals,
            external_hide_ad_duplicates: request.external_hide_ad_duplicates,
            version: Some(env!("CARGO_PKG_VERSION").to_string()),
            managed: false,
            managed_profile: None,
            managed_revision: None,
        };

        // The UI is disabled for managed sections, but a direct IPC call could
        // still send overridden values. Rust remains the source of truth.
        if let Some(profile) = super::embedded::profile() {
            apply_managed(&mut config, profile);
        }

        Self::write_atomic(&path, &config)?;
        Ok(config)
    }

    /// Temporary file name: process id plus a 128-bit CSPRNG suffix (32 hex chars).
    ///
    /// The suffix must carry full entropy. A predictable name is guessable: a
    /// local attacker could pre-create or symlink it to sabotage the write.
    /// 128 random bits make that impossible; `create_new` still rejects any
    /// pre-existing file.
    fn temp_name(path: &Path) -> Result<PathBuf, AppError> {
        let mut random_bytes = [0u8; 16];
        getrandom(&mut random_bytes)
            .map_err(|e| AppError::Internal(format!("генерация имени временного файла: {e}")))?;
        let suffix: String = random_bytes
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect();
        Ok(path.with_file_name(format!(".tmp_{}.{}", std::process::id(), suffix)))
    }

    fn write_atomic(path: &Path, config: &AppConfig) -> Result<(), AppError> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        // `managed` and profile metadata are runtime-only; keep config.json a
        // normal local file even when the embedded profile is active.
        let mut disk = config.clone();
        disk.managed = false;
        disk.managed_profile = None;
        disk.managed_revision = None;
        let json = Zeroizing::new(
            serde_json::to_vec_pretty(&disk)
                .map_err(|e| AppError::Internal(format!("сериализация конфигурации: {e}")))?,
        );
        let key = Zeroizing::new(crypto::config_key(path)?);
        let encrypted = crypto::encrypt(&json, &key)?;
        let tmp = Self::temp_name(path)?;
        let result = (|| -> Result<(), AppError> {
            let mut opts = fs::OpenOptions::new();
            opts.write(true).create_new(true);
            #[cfg(unix)]
            {
                use std::os::unix::fs::OpenOptionsExt;
                opts.mode(0o600);
            }
            let mut file = opts.open(&tmp)?;
            file.write_all(&encrypted)?;
            // Sync the contents before rename: otherwise a power failure
            // could yield an empty/partial config.json.
            file.sync_all()?;
            drop(file);
            fs::rename(&tmp, path)?;
            Ok(())
        })();
        if result.is_err() {
            let _ = fs::remove_file(&tmp);
        }
        result?;
        info!("конфигурация сохранена");
        Ok(())
    }

    /// keyring entry for an organization's LDAP secret (`ldap:<org>`).
    fn entry(organization: &str) -> Option<keyring::Entry> {
        keyring::Entry::new(KEYRING_SERVICE, &format!("ldap:{organization}")).ok()
    }

    /// `Some(password)` - set/update; `None` - delete the secret.
    pub fn set_password(organization: &str, password: Option<String>) -> Result<(), AppError> {
        let organization = organization.trim();
        if organization.is_empty() {
            return Err(AppError::Validation(
                "Секрет можно сохранить только для организации с непустым названием".into(),
            ));
        }
        let Some(entry) = Self::entry(organization) else {
            return Err(AppError::Config(
                "Системное хранилище секретов недоступно на этой платформе".into(),
            ));
        };
        match password {
            Some(pw) if !pw.is_empty() => entry.set_password(&pw).map_err(|e| {
                AppError::Config(format!(
                    "не удалось сохранить пароль в системном хранилище: {e}"
                ))
            }),
            _ => {
                Self::delete_password(organization);
                Ok(())
            }
        }
    }

    pub fn get_password(organization: &str) -> Option<String> {
        Self::entry(organization)?.get_password().ok()
    }

    /// Deletes the secret; returns `Some(())` if the entry existed.
    fn delete_password(organization: &str) -> Option<()> {
        let entry = Self::entry(organization)?;
        match entry.delete_credential() {
            Ok(()) => Some(()),
            Err(keyring::Error::NoEntry) => None,
            Err(e) => {
                warn!(organization, error = %e, "не удалось удалить секрет из keyring");
                None
            }
        }
    }
}

/// Administrative fields come from the embedded profile; theme/language/
/// favorites/email overrides remain local to the machine.
fn apply_managed(local: &mut AppConfig, profile: super::embedded::EmbeddedProfile) {
    let managed = profile.config;
    local.ldap_configs = managed.ldap_configs;
    local.org_groups = managed.org_groups;
    local.enterprise_group_id = managed.enterprise_group_id;
    local.global_mode = managed.global_mode;
    local.test_mode = managed.test_mode;
    local.sync_interval_hours = managed.sync_interval_hours;
    local.ldap_connect_timeout_secs = managed.ldap_connect_timeout_secs;
    local.ldap_operation_timeout_secs = managed.ldap_operation_timeout_secs;
    local.hide_empty_contacts = managed.hide_empty_contacts;
    local.external_phonebook_path = managed.external_phonebook_path;
    local.external_phonebook_paths = managed.external_phonebook_paths;
    local.external_phonebook_enabled = managed.external_phonebook_enabled;
    local.external_phonebook_intervals = managed.external_phonebook_intervals;
    local.external_hide_ad_duplicates = managed.external_hide_ad_duplicates;
    local.managed = true;
    local.managed_profile = profile.name;
    local.managed_revision = profile.revision;
}

/// Trims, drops empty entries and de-duplicates external phone book paths.
/// Windows paths are case-insensitive, so de-duplication folds case.
fn normalize_external_paths(paths: Vec<String>, legacy: Option<String>) -> Vec<String> {
    let mut seen = HashSet::new();
    let candidates = if paths.is_empty() {
        legacy.into_iter().collect::<Vec<_>>()
    } else {
        paths
    };
    candidates
        .into_iter()
        .take(MAX_EXTERNAL_PATHS)
        .filter(|path| path.chars().count() <= MAX_EXTERNAL_PATH_CHARS)
        .map(|path| path.trim().to_string())
        .filter(|path| !path.is_empty())
        .filter(|path| seen.insert(path.to_lowercase()))
        .collect()
}

/// Keep schedules only for selected files; `0` means manual refresh.
fn normalize_external_intervals(
    intervals: HashMap<String, u32>,
    paths: &[String],
) -> HashMap<String, u32> {
    paths
        .iter()
        .filter_map(|path| {
            intervals
                .get(path)
                .copied()
                .filter(|hours| *hours > 0)
                .map(|hours| (path.clone(), hours.clamp(1, 168)))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalize_external_paths_trims_and_dedupes() {
        let paths = vec![
            "  /home/user/contacts.csv  ".to_string(),
            "/home/user/contacts.csv".to_string(),
            "".to_string(),
            "   ".to_string(),
        ];
        let result = normalize_external_paths(paths, None);
        assert_eq!(result, vec!["/home/user/contacts.csv"]);
    }

    #[test]
    fn normalize_external_paths_case_insensitive_dedup() {
        let paths = vec![
            "/Home/User/Contacts.CSV".to_string(),
            "/home/user/contacts.csv".to_string(),
        ];
        let result = normalize_external_paths(paths, None);
        assert_eq!(result.len(), 1);
    }

    #[test]
    fn normalize_external_paths_limits_to_max() {
        let paths: Vec<String> = (0..200).map(|i| format!("/path/{i}.csv")).collect();
        let result = normalize_external_paths(paths, None);
        assert_eq!(result.len(), MAX_EXTERNAL_PATHS);
    }

    #[test]
    fn normalize_external_paths_drops_long_paths() {
        let long_path = "x".repeat(MAX_EXTERNAL_PATH_CHARS + 1);
        let short_path = "/valid/path.csv".to_string();
        let paths = vec![long_path, short_path];
        let result = normalize_external_paths(paths, None);
        assert_eq!(result, vec!["/valid/path.csv"]);
    }

    #[test]
    fn normalize_external_paths_legacy_fallback() {
        let legacy = Some("  /legacy/path.csv  ".to_string());
        let result = normalize_external_paths(vec![], legacy);
        assert_eq!(result, vec!["/legacy/path.csv"]);
    }

    #[test]
    fn normalize_external_paths_prefers_list_over_legacy() {
        let paths = vec!["/new/path.csv".to_string()];
        let legacy = Some("/old/path.csv".to_string());
        let result = normalize_external_paths(paths, legacy);
        assert_eq!(result, vec!["/new/path.csv"]);
    }

    #[test]
    fn normalize_external_paths_empty_after_filtering() {
        let paths = vec!["".to_string(), "   ".to_string()];
        let result = normalize_external_paths(paths, None);
        assert!(result.is_empty());
    }
}
