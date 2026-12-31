//! Configuration store: encrypted atomic `config.json` writes and keyring secrets.
//!
//! * `config.json` is AES-256-GCM encrypted (`KMPBCFG1`) and written atomically
//!   (temp file + rename) - no readable settings and no corruption on power loss.
//! * LDAP bind account passwords **never** end up in `config.json`,
//!   nor into the frontend.
//! * When an organization is deleted, its secret is guaranteed to be removed from the keyring.

use std::collections::{HashMap, HashSet};
use std::fs;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::{LazyLock, Mutex};

use getrandom::getrandom;
use sha2::{Digest, Sha256};
use tracing::{info, warn};
use zeroize::Zeroizing;

use crate::error::AppError;

use super::crypto;
use super::model::{AppConfig, LdapOrgConfig, LdapOrgInput, SaveConfigRequest};
use super::validate::{
    normalize_language, normalize_theme, resolve_enterprise_group_id, validate_org_groups,
    validate_orgs,
};

const CONFIG_FILE: &str = "config.json";
/// The keyring service is shared by all application secrets: LDAP passwords
/// (`ldap2:<identity hash>`) and the cache encryption key (`db-key`).
pub(crate) const KEYRING_SERVICE: &str = "kmaruda-phonebook";

// Serialize config changes and credential reads/writes; no LDAP I/O under this guard.
static CONFIG_CREDENTIAL_LOCK: LazyLock<Mutex<SyncRevisions>> =
    LazyLock::new(|| Mutex::new(SyncRevisions::default()));

/// In-process token for an effective connection captured before LDAP work.
/// The random cursor owner is process-local: it never authorizes reuse after restart.
#[derive(Clone)]
pub(crate) struct SyncConnection {
    pub(crate) connection: LdapOrgConfig,
    revision: u64,
    pub(crate) cursor_owner: [u8; 16],
}

struct DirectorySyncState {
    test_mode: bool,
    connections: HashMap<String, SyncConnection>,
}

#[derive(Default)]
struct SyncRevisions {
    next_revision: u64,
    directories: HashMap<PathBuf, DirectorySyncState>,
}

impl SyncRevisions {
    fn next_id(counter: &mut u64) -> Result<u64, AppError> {
        *counter = counter
            .checked_add(1)
            .ok_or_else(|| AppError::Internal("LDAP sync revision exhausted".into()))?;
        Ok(*counter)
    }

    /// Plan an observation without changing the state. During save the plan is
    /// installed only after the new effective configuration is committed.
    fn plan(&self, dir: &Path, config: &AppConfig) -> Result<(DirectorySyncState, u64), AppError> {
        let previous = self.directories.get(dir);
        let mut next = self.next_revision;
        let mut connections = HashMap::with_capacity(config.ldap_configs.len());
        for connection in &config.ldap_configs {
            let known = previous
                .filter(|state| state.test_mode == config.test_mode)
                .and_then(|state| state.connections.get(&connection.organization))
                .filter(|saved| same_connection(&saved.connection, connection));
            let (revision, cursor_owner) = match known {
                Some(saved) => (saved.revision, saved.cursor_owner),
                None => (Self::next_id(&mut next)?, new_cursor_owner()?),
            };
            if connections
                .insert(
                    connection.organization.clone(),
                    SyncConnection {
                        connection: connection.clone(),
                        revision,
                        cursor_owner,
                    },
                )
                .is_some()
            {
                return Err(AppError::Config("Duplicate LDAP organization".into()));
            }
        }
        Ok((
            DirectorySyncState {
                test_mode: config.test_mode,
                connections,
            },
            next,
        ))
    }

    fn install(&mut self, dir: &Path, plan: (DirectorySyncState, u64)) {
        let (state, next) = plan;
        self.next_revision = next;
        self.directories.insert(dir.to_path_buf(), state);
    }

    fn observe(&mut self, dir: &Path, config: &AppConfig) -> Result<(), AppError> {
        match self.plan(dir, config) {
            Ok(plan) => {
                self.install(dir, plan);
                Ok(())
            }
            Err(error) => {
                // An ambiguous/unreadable observed state cannot establish
                // continuity even if the next read returns an old identity.
                self.invalidate(dir);
                Err(error)
            }
        }
    }

    fn invalidate(&mut self, dir: &Path) {
        self.directories.remove(dir);
    }

    fn current(&self, dir: &Path, requested: &SyncConnection) -> bool {
        self.directories
            .get(dir)
            .filter(|state| !state.test_mode)
            .and_then(|state| state.connections.get(&requested.connection.organization))
            .is_some_and(|saved| {
                saved.revision == requested.revision
                    && same_connection(&saved.connection, &requested.connection)
            })
    }

    /// A validated keyring mutation may take effect even if its API returns an
    /// error. Invalidate the affected token before invoking it, while still
    /// under the config/credential lock. Rejected drafts never reach this step.
    fn mutate_credential<T>(
        &mut self,
        dir: &Path,
        config: &AppConfig,
        connection: &LdapOrgConfig,
        mutate: impl FnOnce() -> Result<T, AppError>,
    ) -> Result<T, AppError> {
        self.observe(dir, config)?;
        if requires_password(connection) {
            let saved = self
                .directories
                .get_mut(dir)
                .and_then(|state| state.connections.get_mut(&connection.organization))
                .filter(|saved| same_connection(&saved.connection, connection))
                .ok_or_else(|| {
                    AppError::Validation("LDAP connection identity does not match".into())
                })?;
            let owner = new_cursor_owner()?;
            saved.revision = Self::next_id(&mut self.next_revision)?;
            saved.cursor_owner = owner;
        }
        mutate()
    }
}

fn new_cursor_owner() -> Result<[u8; 16], AppError> {
    let mut owner = [0; 16];
    getrandom(&mut owner)
        .map_err(|_| AppError::Internal("Could not establish LDAP cursor ownership".into()))?;
    Ok(owner)
}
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
        let mut revisions = CONFIG_CREDENTIAL_LOCK
            .lock()
            .map_err(|_| AppError::Config("Configuration lock unavailable".into()))?;
        let mut config = Self::load_effective(dir).inspect_err(|_| revisions.invalidate(dir))?;
        revisions.observe(dir, &config)?;
        Self::attach_password_flags(&mut config);
        Ok(config)
    }

    fn load_effective(dir: &Path) -> Result<AppConfig, AppError> {
        let path = Self::config_path(dir);
        let plaintext_on_disk = Self::is_plaintext(&path)?;
        let mut config = Self::load_from_disk(&path)?;
        config.language = normalize_language(&config.language);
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
        if plaintext_on_disk {
            // One-time migration writes the local config, not the managed
            // overlay: the embedded profile must never leak into config.json.
            Self::write_atomic(&path, &config)?;
            info!("config.json migrated to encrypted storage");
        }
        if let Some(profile) = super::embedded::profile() {
            apply_managed(&mut config, profile);
        }
        Ok(config)
    }

    // Read a bounded number of bytes before allocating or decoding the file.
    // Legacy plaintext must fit the future encrypted container as well.
    fn read_bounded(path: &Path) -> Result<Option<Vec<u8>>, AppError> {
        let file = match fs::File::open(path) {
            Ok(file) => file,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(error) => return Err(error.into()),
        };
        let mut bytes = Zeroizing::new(Vec::new());
        file.take(crypto::MAX_CONTAINER_BYTES as u64 + 1)
            .read_to_end(&mut bytes)?;
        let limit = if crypto::is_encrypted(&bytes) {
            crypto::MAX_CONTAINER_BYTES
        } else {
            crypto::MAX_PLAINTEXT_BYTES
        };
        if bytes.len() > limit {
            return Err(AppError::Config(
                "config file exceeds the maximum size".into(),
            ));
        }
        Ok(Some(std::mem::take(&mut *bytes)))
    }

    fn is_plaintext(path: &Path) -> Result<bool, AppError> {
        Ok(Self::read_bounded(path)?
            .map(Zeroizing::new)
            .is_some_and(|bytes| !bytes.is_empty() && !crypto::is_encrypted(&bytes)))
    }

    pub(super) fn load_from_disk(path: &Path) -> Result<AppConfig, AppError> {
        let Some(bytes) = Self::read_bounded(path)? else {
            return Ok(AppConfig::default());
        };
        let plain = if crypto::is_encrypted(&bytes) {
            match crypto::config_key(path).and_then(|key| crypto::decrypt(&bytes, &key)) {
                Ok(plain) => Zeroizing::new(plain),
                Err(primary_err) => {
                    // Try legacy key for migration.
                    match crypto::legacy_config_key(path)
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
            org.has_password = Self::bound_password_flag(org);
        }
    }

    /// Configuration validation and atomic save.
    /// Returns the saved configuration (with up-to-date `hasPassword`).
    pub fn save(dir: &Path, request: SaveConfigRequest) -> Result<AppConfig, AppError> {
        let mut revisions = CONFIG_CREDENTIAL_LOCK
            .lock()
            .map_err(|_| AppError::Config("Configuration lock unavailable".into()))?;
        let path = Self::config_path(dir);
        let previous = Self::load_from_disk(&path).inspect_err(|_| revisions.invalidate(dir))?;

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

        let mut previous_effective = previous.clone();
        if let Some(profile) = super::embedded::profile() {
            apply_managed(&mut previous_effective, profile);
        }
        // A malformed legacy input can still be repaired by a valid save.
        // If it cannot be observed unambiguously, discard its old tokens.
        let _ = revisions.observe(dir, &previous_effective);
        let plan = revisions.plan(dir, &config)?;
        Self::write_atomic(&path, &config)?;
        revisions.install(dir, plan);

        // Only after the config is committed, discard credentials tied to
        // removed or changed connections. Legacy name-only keys are never read.
        for old in &previous.ldap_configs {
            if !config
                .ldap_configs
                .iter()
                .any(|current| same_connection(old, current))
            {
                Self::delete_bound_password(old);
            }
        }
        Self::attach_password_flags(&mut config);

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
        for connection in &mut disk.ldap_configs {
            connection.has_password = false;
        }
        let json = Zeroizing::new(
            serde_json::to_vec_pretty(&disk)
                .map_err(|e| AppError::Internal(format!("сериализация конфигурации: {e}")))?,
        );
        let key = crypto::config_key(path)?;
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

    fn entry(connection: &LdapOrgConfig) -> Result<keyring::Entry, AppError> {
        keyring::Entry::new(KEYRING_SERVICE, &credential_user(connection))
            .map_err(|_| AppError::Config("Credential store unavailable".into()))
    }

    fn bound_password_flag(connection: &LdapOrgConfig) -> bool {
        #[cfg(test)]
        {
            let _ = connection;
            false
        }
        #[cfg(not(test))]
        {
            if connection.use_integrated_auth
                || connection
                    .bind_dn
                    .as_ref()
                    .is_none_or(|dn| dn.trim().is_empty())
            {
                return false;
            }
            Self::entry(connection)
                .ok()
                .and_then(|entry| entry.get_password().ok())
                .map(Zeroizing::new)
                .is_some()
        }
    }

    fn delete_entry(entry: keyring::Entry) -> Result<(), AppError> {
        match entry.delete_credential() {
            Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
            Err(_) => Err(AppError::Config(
                "Could not clear the saved LDAP password".into(),
            )),
        }
    }

    fn delete_bound_password(connection: &LdapOrgConfig) {
        #[cfg(test)]
        let _ = connection;
        #[cfg(not(test))]
        if Self::entry(connection)
            .and_then(Self::delete_entry)
            .is_err()
        {
            warn!("failed to remove obsolete bound LDAP credential");
        }
    }

    fn effective_on_disk(dir: &Path) -> Result<AppConfig, AppError> {
        let mut current = Self::load_from_disk(&Self::config_path(dir))?;
        if let Some(profile) = super::embedded::profile() {
            apply_managed(&mut current, profile);
        }
        Ok(current)
    }

    /// Capture the effective configuration and its revision tokens together,
    /// before password lookup or any network operation starts. This only
    /// tracks observed changes in this process, not persistent cache ownership.
    pub(crate) fn sync_snapshot(dir: &Path) -> Result<(AppConfig, Vec<SyncConnection>), AppError> {
        let mut revisions = CONFIG_CREDENTIAL_LOCK
            .lock()
            .map_err(|_| AppError::Config("Configuration lock unavailable".into()))?;
        let config = Self::load_effective(dir).inspect_err(|_| revisions.invalidate(dir))?;
        revisions.observe(dir, &config)?;
        let state = revisions
            .directories
            .get(dir)
            .ok_or_else(|| AppError::Internal("LDAP sync revision missing".into()))?;
        let connections = config
            .ldap_configs
            .iter()
            .map(|org| {
                state
                    .connections
                    .get(&org.organization)
                    .cloned()
                    .ok_or_else(|| AppError::Internal("LDAP sync revision missing".into()))
            })
            .collect::<Result<Vec<_>, _>>()?;
        Ok((config, connections))
    }

    /// Run a synchronous cache commit only while its captured connection and
    /// revision remain current. The same guard as save() prevents changes
    /// between this check and SQL. No LDAP I/O or ConfigStore re-entry here.
    pub(crate) fn with_current_sync_connection<T>(
        dir: &Path,
        requested: &SyncConnection,
        commit: impl FnOnce() -> Result<T, AppError>,
    ) -> Result<Option<T>, AppError> {
        let mut revisions = CONFIG_CREDENTIAL_LOCK
            .lock()
            .map_err(|_| AppError::Config("Configuration lock unavailable".into()))?;
        let current = Self::effective_on_disk(dir).inspect_err(|_| revisions.invalidate(dir))?;
        revisions.observe(dir, &current)?;
        if !revisions.current(dir, requested) {
            return Ok(None);
        }
        commit().map(Some)
    }

    pub(crate) fn password_for_sync_connection(
        dir: &Path,
        requested: &SyncConnection,
    ) -> Result<Option<Zeroizing<String>>, AppError> {
        Self::password_for_sync_connection_with(dir, requested, Self::read_password)
    }

    fn password_for_sync_connection_with(
        dir: &Path,
        requested: &SyncConnection,
        read: impl FnOnce(&LdapOrgConfig) -> Result<Option<Zeroizing<String>>, AppError>,
    ) -> Result<Option<Zeroizing<String>>, AppError> {
        let mut revisions = CONFIG_CREDENTIAL_LOCK
            .lock()
            .map_err(|_| AppError::Config("Configuration lock unavailable".into()))?;
        let current = Self::effective_on_disk(dir).inspect_err(|_| revisions.invalidate(dir))?;
        revisions.observe(dir, &current)?;
        if !revisions.current(dir, requested) {
            return Err(AppError::Validation("LDAP sync connection changed".into()));
        }
        read(&requested.connection)
    }

    pub fn password_for_diagnostic(
        dir: &Path,
        org: LdapOrgInput,
    ) -> Result<Option<Zeroizing<String>>, AppError> {
        let requested = validate_orgs(vec![org])?.remove(0);
        Self::password_for_saved_identity(dir, &requested)
    }

    pub fn password_for_saved_identity(
        dir: &Path,
        requested: &LdapOrgConfig,
    ) -> Result<Option<Zeroizing<String>>, AppError> {
        let mut revisions = CONFIG_CREDENTIAL_LOCK
            .lock()
            .map_err(|_| AppError::Config("Configuration lock unavailable".into()))?;
        let current = Self::effective_on_disk(dir).inspect_err(|_| revisions.invalidate(dir))?;
        revisions.observe(dir, &current)?;
        let Some(saved) = find_saved_identity(&current.ldap_configs, requested) else {
            // An unsaved diagnostic may not borrow a password belonging to a
            // different current connection.
            return Err(AppError::Validation(
                "Save the LDAP connection before using its saved password".into(),
            ));
        };
        Self::read_password(saved)
    }

    fn read_password(saved: &LdapOrgConfig) -> Result<Option<Zeroizing<String>>, AppError> {
        if !requires_password(saved) {
            return Ok(None);
        }
        read_bound_password(saved, |user| {
            let entry = keyring::Entry::new(KEYRING_SERVICE, user)
                .map_err(|_| AppError::Config("Credential store unavailable".into()))?;
            match entry.get_password() {
                Ok(password) => Ok(Some(Zeroizing::new(password))),
                Err(keyring::Error::NoEntry) => Ok(None),
                Err(_) => Err(AppError::Config("Credential store unavailable".into())),
            }
        })
    }

    /// A password entered in an unsaved or rejected draft must not be stored
    /// against another connection having the same organization name.
    pub fn set_password_for_connection(
        dir: &Path,
        organization: &str,
        password: Option<Zeroizing<String>>,
        org: Option<LdapOrgInput>,
    ) -> Result<(), AppError> {
        let mut revisions = CONFIG_CREDENTIAL_LOCK
            .lock()
            .map_err(|_| AppError::Config("Configuration lock unavailable".into()))?;
        let organization = crate::services::tokens::collapse_spaces(organization.trim());
        if organization.is_empty() {
            return Err(AppError::Validation("Select an LDAP organization".into()));
        }
        if let Some(password) = password.filter(|value| !value.is_empty()) {
            if password.trim().is_empty() {
                return Err(AppError::Validation("LDAP password cannot be blank".into()));
            }
            let requested = org.ok_or_else(|| {
                AppError::Validation("Save the LDAP connection before saving its password".into())
            })?;
            let requested = validate_orgs(vec![requested])?.remove(0);
            let current =
                Self::effective_on_disk(dir).inspect_err(|_| revisions.invalidate(dir))?;
            let saved =
                find_saved_identity(&current.ldap_configs, &requested).ok_or_else(|| {
                    AppError::Validation(
                        "Save the LDAP connection before saving its password".into(),
                    )
                })?;
            if saved.organization != organization || !requires_password(saved) {
                return Err(AppError::Validation(
                    "LDAP connection identity does not match".into(),
                ));
            }
            let entry = Self::entry(saved)?;
            revisions.mutate_credential(dir, &current, saved, || {
                entry
                    .set_password(&password)
                    .map_err(|_| AppError::Config("Could not save the LDAP password".into()))
            })?;
        } else {
            // Clear for the persisted connection, even if the UI has a rejected
            // edit. Explicit clear also removes the old name-only key, unread.
            let current =
                Self::effective_on_disk(dir).inspect_err(|_| revisions.invalidate(dir))?;
            if let Some(saved) = current
                .ldap_configs
                .iter()
                .find(|saved| saved.organization == organization)
            {
                let entry = Self::entry(saved)?;
                revisions.mutate_credential(dir, &current, saved, || Self::delete_entry(entry))?;
            }
            let legacy = keyring::Entry::new(KEYRING_SERVICE, &format!("ldap:{organization}"))
                .map_err(|_| AppError::Config("Credential store unavailable".into()))?;
            Self::delete_entry(legacy)?;
        }
        Ok(())
    }
}

fn requires_password(connection: &LdapOrgConfig) -> bool {
    !connection.use_integrated_auth
        && connection
            .bind_dn
            .as_ref()
            .is_some_and(|dn| !dn.trim().is_empty())
}

/// Credentials belong to the exact configuration, not merely its display name.
/// Ignore the computed has_password bit; changing any authentication or
/// endpoint setting requires a new explicit secret.
fn same_connection(left: &LdapOrgConfig, right: &LdapOrgConfig) -> bool {
    left.organization == right.organization
        && left.ldap_url == right.ldap_url
        && left.base_dn == right.base_dn
        && left.bind_dn == right.bind_dn
        && left.use_integrated_auth == right.use_integrated_auth
        && left.use_start_tls == right.use_start_tls
        && left.allow_invalid_tls == right.allow_invalid_tls
}

fn find_saved_identity<'a>(
    configs: &'a [LdapOrgConfig],
    requested: &LdapOrgConfig,
) -> Option<&'a LdapOrgConfig> {
    configs
        .iter()
        .find(|saved| same_connection(saved, requested))
}

/// A new namespace avoids even a crafted legacy organization colliding with
/// an identity key. Length prefixes distinguish compound strings unambiguously.
fn credential_user(connection: &LdapOrgConfig) -> String {
    let mut hash = Sha256::new();
    hash.update(b"phonebook/ldap-credential/v2\0");
    for value in [
        &connection.organization,
        &connection.ldap_url,
        &connection.base_dn,
    ] {
        hash.update((value.len() as u64).to_le_bytes());
        hash.update(value.as_bytes());
    }
    match &connection.bind_dn {
        Some(value) => {
            hash.update([1]);
            hash.update((value.len() as u64).to_le_bytes());
            hash.update(value.as_bytes());
        }
        None => hash.update([0]),
    }
    hash.update([
        connection.use_start_tls as u8,
        connection.allow_invalid_tls as u8,
        connection.use_integrated_auth as u8,
    ]);
    format!("ldap2:{:x}", hash.finalize())
}

fn read_bound_password(
    connection: &LdapOrgConfig,
    mut read: impl FnMut(&str) -> Result<Option<Zeroizing<String>>, AppError>,
) -> Result<Option<Zeroizing<String>>, AppError> {
    // Never fall back to a legacy name-only key. A configured simple bind
    // must not silently become anonymous after the security upgrade.
    match read(&credential_user(connection))? {
        Some(password) if !password.trim().is_empty() => Ok(Some(password)),
        _ => Err(AppError::Validation(
            "Re-enter the LDAP password for this connection".into(),
        )),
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

    fn size_test_dir() -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "phonebook-config-size-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn oversized_config_write_preserves_previous_file() {
        let dir = size_test_dir();
        let path = dir.join(CONFIG_FILE);
        ConfigStore::write_atomic(&path, &AppConfig::default()).unwrap();
        let original = fs::read(&path).unwrap();
        let mut config = AppConfig::default();
        config
            .saved_contact_ids
            .push("x".repeat(crypto::MAX_PLAINTEXT_BYTES + 1));
        assert!(matches!(
            ConfigStore::write_atomic(&path, &config),
            Err(AppError::Config(_))
        ));
        assert_eq!(fs::read(&path).unwrap(), original);
        assert!(ConfigStore::load_from_disk(&path).is_ok());
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn oversized_legacy_or_encrypted_input_is_preserved() {
        let dir = size_test_dir();
        let path = dir.join(CONFIG_FILE);
        for encrypted in [false, true] {
            let mut original = vec![b'x'; crypto::MAX_CONTAINER_BYTES + 1];
            if encrypted {
                original[..crypto::MAGIC.len()].copy_from_slice(crypto::MAGIC);
            }
            fs::write(&path, &original).unwrap();
            assert!(matches!(
                ConfigStore::load_from_disk(&path),
                Err(AppError::Config(_))
            ));
            assert!(matches!(
                ConfigStore::is_plaintext(&path),
                Err(AppError::Config(_))
            ));
            assert_eq!(fs::read(&path).unwrap(), original);
        }
        fs::remove_dir_all(&dir).unwrap();
    }

    fn synthetic_connection() -> LdapOrgConfig {
        LdapOrgConfig {
            organization: "Synthetic".into(),
            ldap_url: "ldaps://directory.invalid".into(),
            base_dn: "DC=synthetic".into(),
            bind_dn: Some("CN=fixture".into()),
            use_start_tls: false,
            allow_invalid_tls: false,
            use_integrated_auth: false,
            has_password: true,
        }
    }

    #[test]
    fn cursor_owner_is_process_local_and_rotates_with_effective_revision() {
        let dir = Path::new("synthetic-memory-only");
        let saved = synthetic_connection();
        let mut config = AppConfig {
            ldap_configs: vec![saved.clone()],
            ..Default::default()
        };
        let mut first = SyncRevisions::default();
        first.observe(dir, &config).unwrap();
        let initial = first.directories[dir].connections[&saved.organization].cursor_owner;
        config.theme = "light".into();
        first.observe(dir, &config).unwrap();
        assert_eq!(
            first.directories[dir].connections[&saved.organization].cursor_owner,
            initial
        );
        let mut restarted = SyncRevisions::default();
        restarted.observe(dir, &config).unwrap();
        assert_ne!(
            restarted.directories[dir].connections[&saved.organization].cursor_owner,
            initial
        );
        config.ldap_configs[0].ldap_url = "ldaps://other.invalid".into();
        first.observe(dir, &config).unwrap();
        config.ldap_configs[0] = saved.clone();
        first.observe(dir, &config).unwrap();
        let restored = first.directories[dir].connections[&saved.organization].cursor_owner;
        assert_ne!(restored, initial);
        assert!(first
            .mutate_credential(dir, &config, &saved, || Err::<(), _>(AppError::Config(
                "synthetic ambiguous failure".into()
            )))
            .is_err());
        assert_ne!(
            first.directories[dir].connections[&saved.organization].cursor_owner,
            restored
        );
    }

    #[test]
    fn existing_secret_cannot_be_retargeted_or_reused_by_new_org() {
        let saved = synthetic_connection();
        let bound = credential_user(&saved);
        assert_eq!(bound.len(), 70);
        assert!(bound.starts_with("ldap2:"));
        let legacy = format!("ldap:{}", saved.organization);
        let mut changed = saved.clone();
        changed.ldap_url = "ldaps://other.invalid".into();
        assert_ne!(credential_user(&changed), bound);
        let store = HashMap::from([
            (bound.clone(), "bound-fixture".to_string()),
            (legacy.clone(), "legacy-fixture".to_string()),
        ]);
        assert_eq!(
            read_bound_password(&saved, |key| Ok(store
                .get(key)
                .cloned()
                .map(Zeroizing::new)))
            .unwrap()
            .as_ref()
            .map(|value| value.as_str()),
            Some("bound-fixture")
        );
        let mut seen = Vec::new();
        assert!(read_bound_password(&changed, |key| {
            seen.push(key.to_owned());
            Ok(store.get(key).cloned().map(Zeroizing::new))
        })
        .is_err());
        assert_eq!(seen, vec![credential_user(&changed)]);
        assert!(!seen.contains(&legacy));
        assert!(
            read_bound_password(&saved, |_| Err(AppError::Config("mock failure".into()))).is_err()
        );
        changed = saved.clone();
        changed.has_password = false;
        assert_eq!(credential_user(&changed), bound);
    }

    #[test]
    fn unsaved_connection_cannot_use_or_store_a_password() {
        let dir = size_test_dir();
        let saved = synthetic_connection();
        let mut config = AppConfig::default();
        config.ldap_configs.push(saved.clone());
        ConfigStore::write_atomic(&dir.join(CONFIG_FILE), &config).unwrap();
        let mut changed = saved.clone();
        changed.ldap_url = "ldaps://other.invalid".into();
        let request = LdapOrgInput {
            organization: changed.organization.clone(),
            ldap_url: changed.ldap_url.clone(),
            base_dn: changed.base_dn.clone(),
            bind_dn: changed.bind_dn.clone(),
            use_start_tls: changed.use_start_tls,
            allow_invalid_tls: changed.allow_invalid_tls,
            use_integrated_auth: changed.use_integrated_auth,
        };
        // Both must reject before any credential-store access. No real keyring
        // entries or LDAP connections are needed by these regressions.
        assert!(ConfigStore::password_for_saved_identity(&dir, &changed).is_err());
        assert!(ConfigStore::password_for_diagnostic(&dir, request.clone()).is_err());
        assert!(ConfigStore::set_password_for_connection(
            &dir,
            &changed.organization,
            Some(Zeroizing::new("synthetic-password".into())),
            Some(request)
        )
        .is_err());
        fs::remove_dir_all(&dir).unwrap();
    }

    // The managed profile is deliberately fixed and may replace the fixture
    // connection, so this test uses the ordinary configurable build.
    #[cfg(not(feature = "embedded-config"))]
    #[tokio::test]
    async fn stale_sync_completion_cannot_write_after_configuration_save() {
        use crate::services::db::{Db, SearchParams, UserRecord};
        use tokio::sync::oneshot;

        // A simulated fetch owns only its snapshot while awaiting the gate;
        // the settings save takes place before either successful rows or an
        // error are committed. No network or real credential store is used.
        for change in [
            "endpoint",
            "remove",
            "test-mode",
            "unrelated",
            "endpoint-aba",
            "remove-readd",
            "test-mode-aba",
            "other-org",
        ] {
            let dir = size_test_dir();
            let saved = synthetic_connection();
            let mut other = saved.clone();
            other.organization = "Other fixture".into();
            let mut config = AppConfig::default();
            config.ldap_configs.extend([saved.clone(), other.clone()]);
            ConfigStore::write_atomic(&dir.join(CONFIG_FILE), &config).unwrap();
            let (_, snapshots) = ConfigStore::sync_snapshot(&dir).unwrap();
            let snapshot = snapshots[0].clone();
            let other_snapshot = snapshots[1].clone();
            let db = Db::open_in_memory().unwrap();
            let task_db = db.clone();
            let task_dir = dir.clone();
            let task_org = snapshot.clone();
            let (fetch_started, started) = oneshot::channel();
            let (release_fetch, released) = oneshot::channel();
            let completion = tokio::spawn(async move {
                fetch_started.send(()).unwrap();
                released.await.unwrap();
                tokio::task::spawn_blocking(move || {
                    let record = UserRecord {
                        object_guid: "fixture-guid".into(),
                        sam_account_name: None,
                        first_name: None,
                        last_name: None,
                        middle_name: None,
                        display_name: "Synthetic Contact".into(),
                        sort_key: "synthetic contact".into(),
                        title: None,
                        department: None,
                        company: None,
                        office: None,
                        email: Some("fixture@example.invalid".into()),
                        ip_phone: None,
                        phone_external: None,
                        phone_mobile: None,
                        manager: None,
                        manager_guid: None,
                        pager: None,
                        usn_changed: Some(417),
                        tokens: "synthetic fixture".into(),
                        photo: None,
                    };
                    let result =
                        ConfigStore::with_current_sync_connection(&task_dir, &task_org, || {
                            task_db.replace_org_users_deferred(
                                &task_org.connection.organization,
                                &[record],
                            )
                        })
                        .unwrap();
                    let failure =
                        ConfigStore::with_current_sync_connection(&task_dir, &task_org, || {
                            task_db.set_sync_error_deferred(
                                &task_org.connection.organization,
                                "fixture",
                            )
                        })
                        .unwrap();
                    (result, failure)
                })
                .await
                .unwrap()
            });

            started.await.unwrap();
            let mut changed = saved.clone();
            let mut changed_other = other.clone();
            if matches!(change, "endpoint" | "endpoint-aba") {
                changed.ldap_url = "ldaps://other.invalid".into();
            }
            if change == "other-org" {
                changed_other.ldap_url = "ldaps://second-change.invalid".into();
            }
            let orgs = if matches!(change, "remove" | "remove-readd") {
                vec![changed_other]
            } else {
                vec![changed, changed_other]
            };
            let request: SaveConfigRequest = serde_json::from_value(serde_json::json!({
                "ldapConfigs": orgs,
                "testMode": matches!(change, "test-mode" | "test-mode-aba"),
                "theme": "light",
                "language": "de"
            }))
            .unwrap();
            let save_dir = dir.clone();
            tokio::task::spawn_blocking(move || ConfigStore::save(&save_dir, request))
                .await
                .unwrap()
                .unwrap();
            if matches!(change, "endpoint-aba" | "remove-readd" | "test-mode-aba") {
                let request = serde_json::from_value(serde_json::json!({
                    "ldapConfigs": [saved.clone(), other.clone()],
                    "testMode": false,
                    "theme": "light",
                    "language": "de"
                }))
                .unwrap();
                let save_dir = dir.clone();
                tokio::task::spawn_blocking(move || ConfigStore::save(&save_dir, request))
                    .await
                    .unwrap()
                    .unwrap();
                let (_, after) = ConfigStore::sync_snapshot(&dir).unwrap();
                assert!(after[0].revision > snapshot.revision, "{change}");
                assert!(same_connection(&after[0].connection, &snapshot.connection));
            }
            let expected_current = matches!(change, "unrelated" | "other-org");
            let mut read_called = false;
            let password_result =
                ConfigStore::password_for_sync_connection_with(&dir, &snapshot, |_| {
                    read_called = true;
                    Ok(None)
                });
            assert_eq!(read_called, expected_current, "{change}");
            assert_eq!(password_result.is_ok(), expected_current, "{change}");
            // Changes to the first organization must not revoke the other one.
            let other_current = !matches!(change, "other-org" | "test-mode" | "test-mode-aba");
            assert_eq!(
                ConfigStore::with_current_sync_connection(&dir, &other_snapshot, || Ok(()))
                    .unwrap()
                    .is_some(),
                other_current,
                "{change}"
            );
            release_fetch.send(()).unwrap();
            let (rows, failure) = completion.await.unwrap();
            let metadata = db.sync_meta().unwrap();
            if expected_current {
                assert_eq!(rows, Some(1));
                assert_eq!(failure, Some(()));
                assert_eq!(metadata.len(), 1);
                assert_eq!(metadata[0].last_usn, Some(417));
                assert_eq!(db.search(SearchParams::default()).unwrap().total, 1);
                assert_eq!(metadata[0].last_error.as_deref(), Some("fixture"));
            } else {
                assert_eq!(rows, None, "{change}");
                assert_eq!(failure, None, "{change}");
                assert!(metadata.is_empty(), "{change}");
                assert_eq!(db.search(SearchParams::default()).unwrap().total, 0);
            }
            fs::remove_dir_all(&dir).unwrap();
        }
    }

    #[cfg(not(feature = "embedded-config"))]
    #[test]
    fn credential_mutation_revokes_only_its_connection_even_on_ambiguous_failure() {
        let dir = size_test_dir();
        let saved = synthetic_connection();
        let mut other = saved.clone();
        other.organization = "Other fixture".into();
        let mut config = AppConfig::default();
        config.ldap_configs.extend([saved.clone(), other]);
        ConfigStore::write_atomic(&dir.join(CONFIG_FILE), &config).unwrap();
        let (_, before) = ConfigStore::sync_snapshot(&dir).unwrap();

        // The rejected request cannot reach the keyring or revoke the token.
        assert!(ConfigStore::set_password_for_connection(
            &dir,
            &saved.organization,
            Some(Zeroizing::new("   ".into())),
            None,
        )
        .is_err());
        assert!(
            ConfigStore::with_current_sync_connection(&dir, &before[0], || Ok(()))
                .unwrap()
                .is_some()
        );

        for failed in [true, false] {
            let (_, active) = ConfigStore::sync_snapshot(&dir).unwrap();
            let mut mutation_called = false;
            {
                let mut revisions = CONFIG_CREDENTIAL_LOCK.lock().unwrap();
                let current = ConfigStore::effective_on_disk(&dir).unwrap();
                let effective = find_saved_identity(&current.ldap_configs, &saved).unwrap();
                let result = revisions.mutate_credential(&dir, &current, effective, || {
                    mutation_called = true;
                    if failed {
                        Err(AppError::Config("mock ambiguous keyring write".into()))
                    } else {
                        Ok(())
                    }
                });
                assert_eq!(result.is_err(), failed);
            }
            assert!(mutation_called);
            assert!(
                ConfigStore::with_current_sync_connection(&dir, &active[0], || Ok(()))
                    .unwrap()
                    .is_none()
            );
            assert!(
                ConfigStore::with_current_sync_connection(&dir, &active[1], || Ok(()))
                    .unwrap()
                    .is_some()
            );
            let (_, refreshed) = ConfigStore::sync_snapshot(&dir).unwrap();
            assert!(refreshed[0].revision > active[0].revision);
            assert_ne!(refreshed[0].cursor_owner, active[0].cursor_owner);
            assert_eq!(refreshed[1].cursor_owner, before[1].cursor_owner);
            assert_eq!(refreshed[1].revision, before[1].revision);
        }
        fs::remove_dir_all(&dir).unwrap();
    }

    #[cfg(not(feature = "embedded-config"))]
    #[test]
    fn rejected_configuration_save_does_not_revoke_sync_revision() {
        let dir = size_test_dir();
        let saved = synthetic_connection();
        let mut config = AppConfig::default();
        config.ldap_configs.push(saved.clone());
        ConfigStore::write_atomic(&dir.join(CONFIG_FILE), &config).unwrap();
        let (_, before) = ConfigStore::sync_snapshot(&dir).unwrap();
        let request = serde_json::from_value(serde_json::json!({
            "ldapConfigs": [saved.clone(), saved.clone()]
        }))
        .unwrap();
        assert!(ConfigStore::save(&dir, request).is_err());
        assert!(
            ConfigStore::with_current_sync_connection(&dir, &before[0], || Ok(()))
                .unwrap()
                .is_some()
        );

        // The second request validates but cannot be persisted: encrypted
        // configuration has a bounded size. Its revision plan must not commit.
        let mut changed = saved;
        changed.ldap_url = "ldaps://other.invalid".into();
        let request = serde_json::from_value(serde_json::json!({
            "ldapConfigs": [changed],
            "savedContactIds": ["x".repeat(crypto::MAX_PLAINTEXT_BYTES + 1)]
        }))
        .unwrap();
        assert!(ConfigStore::save(&dir, request).is_err());
        assert!(
            ConfigStore::with_current_sync_connection(&dir, &before[0], || Ok(()))
                .unwrap()
                .is_some()
        );
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn ambiguous_observed_config_cannot_restore_an_old_revision() {
        let dir = Path::new("synthetic-config-dir");
        let connection = synthetic_connection();
        let mut config = AppConfig::default();
        config.ldap_configs.push(connection.clone());
        let mut revisions = SyncRevisions::default();
        revisions.observe(dir, &config).unwrap();
        let before = revisions.directories[dir].connections[&connection.organization].clone();
        config.ldap_configs.push(connection.clone());
        assert!(revisions.observe(dir, &config).is_err());
        let _ = config.ldap_configs.pop();
        revisions.observe(dir, &config).unwrap();
        assert!(!revisions.current(dir, &before));
        let after = &revisions.directories[dir].connections[&connection.organization];
        assert!(after.revision > before.revision);
    }

    #[test]
    fn inactive_password_storage_does_not_revoke_integrated_auth_revision() {
        let dir = Path::new("synthetic-config-dir");
        let mut connection = synthetic_connection();
        connection.use_integrated_auth = true;
        let mut config = AppConfig::default();
        config.ldap_configs.push(connection.clone());
        let mut revisions = SyncRevisions::default();
        revisions.observe(dir, &config).unwrap();
        let before = revisions.directories[dir].connections[&connection.organization].clone();
        let mut mutation_called = false;
        revisions
            .mutate_credential(dir, &config, &connection, || {
                mutation_called = true;
                Ok(())
            })
            .unwrap();
        assert!(mutation_called);
        assert!(revisions.current(dir, &before));
    }

    #[cfg(feature = "embedded-config")]
    #[test]
    fn managed_overlay_ignored_draft_does_not_revoke_sync_revision() {
        let dir = size_test_dir();
        ConfigStore::write_atomic(&dir.join(CONFIG_FILE), &AppConfig::default()).unwrap();
        let (_, before) = ConfigStore::sync_snapshot(&dir).unwrap();
        assert!(!before.is_empty());
        let request = serde_json::from_value(serde_json::json!({
            "ldapConfigs": [synthetic_connection()], "theme": "light", "language": "de"
        }))
        .unwrap();
        ConfigStore::save(&dir, request).unwrap();
        let (_, after) = ConfigStore::sync_snapshot(&dir).unwrap();
        assert_eq!(before.len(), after.len());
        for (old, new) in before.iter().zip(&after) {
            assert!(same_connection(&old.connection, &new.connection));
            assert_eq!(old.revision, new.revision);
        }
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn managed_profile_accepts_only_its_exact_connection_identity() {
        let old = synthetic_connection();
        let mut managed = old.clone();
        managed.ldap_url = "ldaps://managed.invalid".into();
        managed.has_password = false;
        let mut local = AppConfig::default();
        local.ldap_configs.push(old.clone());
        let mut profile = AppConfig::default();
        profile.ldap_configs.push(managed.clone());
        apply_managed(
            &mut local,
            super::super::embedded::EmbeddedProfile {
                config: profile,
                name: None,
                revision: None,
            },
        );
        assert_eq!(
            find_saved_identity(&local.ldap_configs, &managed),
            Some(&managed)
        );
        assert!(find_saved_identity(&local.ldap_configs, &old).is_none());
        let mut changed = managed.clone();
        changed.allow_invalid_tls = true;
        assert!(find_saved_identity(&local.ldap_configs, &changed).is_none());
        assert_ne!(credential_user(&old), credential_user(&managed));
        assert!(read_bound_password(&managed, |user| {
            assert_eq!(user, credential_user(&managed));
            Ok(None)
        })
        .is_err());
    }

    #[test]
    fn changing_ldap_auth_or_tls_settings_is_not_same_connection() {
        let saved = synthetic_connection();
        let mut changed = saved.clone();
        changed.bind_dn = Some("CN=other".into());
        assert!(!same_connection(&saved, &changed));
        assert_ne!(credential_user(&saved), credential_user(&changed));
        changed = saved.clone();
        changed.base_dn = "DC=other".into();
        assert!(!same_connection(&saved, &changed));
        assert_ne!(credential_user(&saved), credential_user(&changed));
        changed = saved.clone();
        changed.use_start_tls = true;
        assert!(!same_connection(&saved, &changed));
        assert_ne!(credential_user(&saved), credential_user(&changed));
        changed = saved.clone();
        changed.allow_invalid_tls = true;
        assert!(!same_connection(&saved, &changed));
        assert_ne!(credential_user(&saved), credential_user(&changed));
        changed = saved.clone();
        changed.use_integrated_auth = true;
        assert!(!same_connection(&saved, &changed));
        assert_ne!(credential_user(&saved), credential_user(&changed));
    }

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
