//! Orchestration of Active Directory -> local cache sync.
//!
//! Key properties:
//! * **Single-flight**: simultaneous runs are impossible (manual button,
//!   the initial schedule and the periodic tick do not overlap).
//! * **Non-blocking UI**: sync is always background; the frontend receives
//!   live `directory-sync` events (started/progress/finished/error/runFinished)
//!   and invalidates react-query caches on completion.
//! * **Cache freshness**: the scheduler runs sync only if
//!   [`crate::services::policy::needs_sync`] says the cache is empty or stale.
//! * An error in one organization does not interrupt sync of the others;
//!   the last error is saved in `sync_meta` and visible in settings.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager};
use tracing::{info, warn};

use crate::error::AppError;
use crate::services::config::{store::SyncConnection, AppConfig, ConfigStore};
use crate::services::db::Db;
use crate::services::ldap::{self, DirectoryCredentials};
use crate::services::{external, policy, records};
use crate::state::AppState;

/// Tauri event name with sync progress.
pub const SYNC_EVENT: &str = "directory-sync";

/// Pause before the first check at application startup - let the UI render.
const STARTUP_DELAY: Duration = Duration::from_secs(6);
/// How often the scheduler checks cache freshness.
const SCHEDULE_TICK: Duration = Duration::from_secs(20 * 60);
/// A full selection is needed for deletions: the delta does not see AD tombstones.
const FULL_SYNC_INTERVAL: i64 = 24 * 60 * 60;

/// Sync events for the frontend.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase", tag = "state")]
pub enum SyncEvent {
    Started {
        organization: String,
    },
    Progress {
        organization: String,
        fetched: usize,
    },
    Finished {
        organization: String,
        count: usize,
        duration_ms: u64,
    },
    Error {
        organization: String,
        code: String,
        message: String,
    },
    RunFinished,
}

/// Organization sync state (for the settings UI).
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OrgSyncState {
    pub organization: String,
    pub running: bool,
    pub last_sync_at: Option<i64>,
    pub last_count: Option<i64>,
    pub last_error: Option<String>,
}

/// Aggregate status for the `get_sync_status` command.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SyncStatus {
    pub running: bool,
    pub organizations: Vec<OrgSyncState>,
}

#[derive(Default)]
struct Inner {
    running: AtomicBool,
    running_orgs: Mutex<Vec<String>>,
    /// Last successful batch read of external XML files, keyed by path.
    external_last_refresh: Mutex<HashMap<String, Instant>>,
}

#[derive(Clone)]
pub struct SyncManager {
    inner: Arc<Inner>,
}

impl Default for SyncManager {
    fn default() -> Self {
        Self::new()
    }
}

/// Clears the `running` flag and emits `RunFinished` on drop, so cleanup
/// happens even if the run panics. The flag is claimed via [`SyncManager::try_begin`].
struct RunGuard {
    inner: Arc<Inner>,
    on_finish: Option<Box<dyn FnOnce() + Send>>,
}

impl RunGuard {
    fn new(inner: Arc<Inner>, on_finish: impl FnOnce() + Send + 'static) -> Self {
        Self {
            inner,
            on_finish: Some(Box::new(on_finish)),
        }
    }
}

impl Drop for RunGuard {
    fn drop(&mut self) {
        self.inner.running.store(false, Ordering::SeqCst);
        if let Some(on_finish) = self.on_finish.take() {
            on_finish();
        }
    }
}

impl SyncManager {
    pub fn new() -> Self {
        Self {
            inner: Arc::new(Inner::default()),
        }
    }

    pub fn is_running(&self) -> bool {
        self.inner.running.load(Ordering::SeqCst)
    }

    /// Atomically claims the single-flight slot. `false` when a run is active.
    fn try_begin(&self) -> bool {
        self.inner
            .running
            .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
            .is_ok()
    }

    fn mark_external_refreshed(&self, paths: &[String]) {
        let now = Instant::now();
        let mut last = self
            .inner
            .external_last_refresh
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        for path in paths {
            last.insert(path.clone(), now);
        }
    }

    /// True when at least one selected file has a configured interval that has
    /// elapsed. External files are still re-read as one atomic batch.
    fn external_refresh_due(&self, config: &AppConfig) -> bool {
        let last = self
            .inner
            .external_last_refresh
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        config.external_phonebook_paths.iter().any(|path| {
            let hours = config
                .external_phonebook_intervals
                .get(path)
                .copied()
                .unwrap_or(0);
            if hours == 0 {
                return false;
            }
            last.get(path)
                .map(|instant| instant.elapsed() >= Duration::from_secs(u64::from(hours) * 3600))
                .unwrap_or(true)
        })
    }

    /// Starts sync in the background without blocking the caller.
    /// Returns `false` if a run is already in progress.
    pub fn spawn(&self, app: AppHandle, force: bool) -> bool {
        if !self.try_begin() {
            return false;
        }
        let manager = self.clone();
        tauri::async_runtime::spawn(async move {
            manager.run_claimed(app, force, false).await;
        });
        true
    }

    /// Scheduled sync run (single-flight), respecting each source's freshness.
    async fn run_scheduled(&self, app: &AppHandle) {
        if !self.try_begin() {
            info!("синхронизация уже выполняется — новый запуск пропущен");
            return;
        }
        self.run_claimed(app.clone(), false, true).await;
    }

    /// Runs a claimed sync and guarantees cleanup: the `running` flag is
    /// cleared and `RunFinished` is emitted even if the run panics.
    async fn run_claimed(&self, app: AppHandle, force: bool, scheduled: bool) {
        let finish_app = app.clone();
        let _guard = RunGuard::new(self.inner.clone(), move || {
            emit(&finish_app, SyncEvent::RunFinished)
        });
        if let Err(e) = self.run_inner(&app, force, scheduled).await {
            warn!(error = %e, "сбой прогона синхронизации");
        }
    }

    async fn run_inner(
        &self,
        app: &AppHandle,
        force: bool,
        scheduled: bool,
    ) -> Result<(), AppError> {
        let state = app.state::<AppState>().inner().clone();
        let config_dir = state.config_dir.clone();
        let (config, connections) =
            tokio::task::spawn_blocking(move || ConfigStore::sync_snapshot(&config_dir))
                .await
                .map_err(|e| AppError::Internal(format!("загрузка конфигурации: {e}")))??;

        if config.test_mode {
            info!("тестовый режим: синхронизация с AD пропущена");
            return Ok(());
        }

        // The external phone file does not depend on AD connections: we load before
        // organization checks, so the lookup works even without the catalog.
        spawn_refresh_external(state.db.clone(), config.clone()).await;
        self.mark_external_refreshed(&config.external_phonebook_paths);

        let orgs: Vec<&SyncConnection> = connections
            .iter()
            .filter(|snapshot| policy::is_configured(&snapshot.connection))
            .collect();

        if orgs.is_empty() {
            if force {
                emit(
                    app,
                    SyncEvent::Error {
                        organization: String::new(),
                        code: AppError::Config(String::new()).code().to_string(),
                        message: "CONFIG_ERROR".into(),
                    },
                );
            } else {
                info!("подключения к AD не настроены — синхронизация пропущена");
            }
            return Ok(());
        }

        // Organizations are synchronized sequentially: we do not create
        // parallel load on the domain controllers.
        let metas = if !scheduled {
            Vec::new()
        } else {
            let db = state.db.clone();
            tokio::task::spawn_blocking(move || db.sync_meta())
                .await
                .map_err(|_| {
                    AppError::Internal("Could not read directory sync schedule".into())
                })??
        };
        for org in orgs {
            let last_sync = metas
                .iter()
                .find(|meta| meta.organization == org.connection.organization)
                .and_then(|meta| meta.last_sync_at);
            if !should_sync_organization(
                scheduled,
                last_sync,
                config.sync_interval_hours,
                crate::services::db::unix_now(),
            ) {
                continue;
            }
            self.sync_org(
                app,
                &state,
                org,
                force,
                config.ldap_connect_timeout_secs,
                config.ldap_operation_timeout_secs,
            )
            .await;
        }

        // AD sync may add an employee that was not yet in the cache at
        // the first load of the external file. Reapply the files,
        // to cut off newly appeared Yealink + AD duplicates by full name and contacts.
        if config.external_phonebook_enabled && !config.external_phonebook_paths.is_empty() {
            spawn_refresh_external(state.db.clone(), config.clone()).await;
            self.mark_external_refreshed(&config.external_phonebook_paths);
        }

        // Recoverable from AD; a single container flush after all organizations
        // replaces per-org rewrites, eliminating redundant I/O.
        let flush_db = state.db.clone();
        match tokio::task::spawn_blocking(move || flush_db.flush()).await {
            Ok(Ok(())) => {}
            Ok(Err(e)) => warn!(error = %e, "flush кэша после синхронизации завершился ошибкой"),
            Err(e) => warn!(error = %e, "flush кэша: ошибка spawn_blocking"),
        }

        Ok(())
    }

    async fn sync_org(
        &self,
        app: &AppHandle,
        state: &AppState,
        snapshot: &SyncConnection,
        force: bool,
        connect_timeout_secs: u32,
        operation_timeout_secs: u32,
    ) {
        let db = &state.db;
        let org = &snapshot.connection;
        let name = org.organization.clone();
        emit(
            app,
            SyncEvent::Started {
                organization: name.clone(),
            },
        );
        self.set_org_running(&name, true);
        let started = Instant::now();

        // Legacy last_usn is never consumed. Resolve the persisted v2 state
        // before binding, then select mode against the actual controller
        // inside each LDAP attempt (including retries).
        let db_meta = db.clone();
        let meta_name = name.clone();
        let meta_result = tokio::task::spawn_blocking(move || {
            let meta = db_meta
                .sync_meta()?
                .into_iter()
                .find(|meta| meta.organization == meta_name);
            let prior = db_meta.directory_cursor(&meta_name)?;
            Ok::<_, AppError>((meta, prior))
        })
        .await;
        let (meta, prior) = match meta_result {
            Ok(Ok(value)) => value,
            Ok(Err(error)) => {
                report_failure(app, state, snapshot, &error).await;
                self.set_org_running(&name, false);
                return;
            }
            Err(_) => {
                let error = AppError::Internal("Could not read LDAP cursor metadata".into());
                report_failure(app, state, snapshot, &error).await;
                self.set_org_running(&name, false);
                return;
            }
        };
        let needs_full = full_selection_due(
            force,
            meta.and_then(|meta| meta.last_full_sync_at),
            crate::services::db::unix_now(),
        );

        // Own the password only while LDAP fetch/retry is active.
        let fetched = {
            let saved_connection = snapshot.clone();
            let config_dir = state.config_dir.clone();
            let password = match tokio::task::spawn_blocking(move || {
                ConfigStore::password_for_sync_connection(&config_dir, &saved_connection)
            })
            .await
            {
                Ok(Ok(password)) => password,
                Ok(Err(error)) => {
                    report_failure(app, state, snapshot, &error).await;
                    self.set_org_running(&name, false);
                    return;
                }
                Err(error) => {
                    let error = AppError::Internal(format!("keyring: {error}"));
                    report_failure(app, state, snapshot, &error).await;
                    self.set_org_running(&name, false);
                    return;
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
                connect_timeout_secs: u64::from(connect_timeout_secs),
                operation_timeout_secs: u64::from(operation_timeout_secs),
            };

            // A transient DC reset should not discard the whole organization:
            // retry the complete fetch with a short exponential backoff. The
            // cache is only written after a successful fetch, so an interrupted
            // attempt cannot leave partial rows.
            let mut attempt = 0u32;
            loop {
                let progress_app = app.clone();
                let progress_org = name.clone();
                let result = ldap::fetch_users(
                    credentials.clone(),
                    snapshot.cursor_owner,
                    prior.as_ref(),
                    needs_full,
                    move |count| {
                        emit(
                            &progress_app,
                            SyncEvent::Progress {
                                organization: progress_org.clone(),
                                fetched: count,
                            },
                        );
                    },
                )
                .await;

                match result {
                    Err(error) if attempt < 2 && is_transient_ldap_error(&error) => {
                        attempt += 1;
                        let delay = Duration::from_millis(500 * 2u64.pow(attempt));
                        warn!(
                            organization = %name,
                            attempt,
                            delay_ms = delay.as_millis() as u64,
                            error = %error,
                            "временная ошибка LDAP — повторяю выборку"
                        );
                        tokio::time::sleep(delay).await;
                    }
                    other => break other,
                }
            }
        };

        match fetched {
            Ok(fetched) => {
                let user_records = records::build_records(fetched.users);
                let selection = fetched.selection;
                let db_write = db.clone();
                let write_name = name.clone();
                let config_dir = state.config_dir.clone();
                let saved_connection = snapshot.clone();
                let finish_app = app.clone();
                let write_result = tokio::task::spawn_blocking(move || {
                    ConfigStore::with_current_sync_connection(
                        &config_dir,
                        &saved_connection,
                        || {
                            let count = db_write.apply_directory_selection_deferred(&write_name, &user_records, &selection)?;
                            info!(organization = %write_name, count, "синхронизация организации завершена");
                            emit(
                                &finish_app,
                                SyncEvent::Finished {
                                    organization: write_name.clone(),
                                    count,
                                    duration_ms: started.elapsed().as_millis() as u64,
                                },
                            );
                            Ok(count)
                        },
                    )
                })
                .await;
                match write_result {
                    Ok(Ok(Some(_))) => {}
                    Ok(Ok(None)) => info!("Discarded sync result for changed configuration"),
                    Ok(Err(e)) => report_failure(app, state, snapshot, &e).await,
                    Err(e) => {
                        let error = AppError::Internal(format!("db write: {e}"));
                        report_failure(app, state, snapshot, &error).await;
                    }
                }
            }
            Err(e) => report_failure(app, state, snapshot, &e).await,
        }

        self.set_org_running(&name, false);
    }

    fn set_org_running(&self, organization: &str, running: bool) {
        if let Ok(mut orgs) = self.inner.running_orgs.lock() {
            orgs.retain(|name| name != organization);
            if running {
                orgs.push(organization.to_string());
            }
        }
    }

    /// Aggregate status: persistent metadata from the DB + live state.
    pub fn status(&self, db: &Db, configured_orgs: &[String]) -> SyncStatus {
        let metas = db.sync_meta().unwrap_or_default();
        let running_orgs = self
            .inner
            .running_orgs
            .lock()
            .map(|g| g.clone())
            .unwrap_or_default();

        let mut organizations: Vec<OrgSyncState> = metas
            .into_iter()
            .map(|meta| OrgSyncState {
                organization: meta.organization.clone(),
                running: running_orgs.contains(&meta.organization),
                last_sync_at: meta.last_sync_at,
                last_count: meta.last_count,
                last_error: meta.last_error,
            })
            .collect();

        // Organizations from the config without meta (never synchronized yet).
        for name in configured_orgs {
            if !organizations
                .iter()
                .any(|state| &state.organization == name)
            {
                organizations.push(OrgSyncState {
                    organization: name.clone(),
                    running: running_orgs.contains(name),
                    last_sync_at: None,
                    last_count: None,
                    last_error: None,
                });
            }
        }

        SyncStatus {
            running: self.is_running(),
            organizations,
        }
    }

    /// Background scheduler: startup check + periodic freshness control.
    pub fn spawn_scheduler(self, app: AppHandle) {
        tauri::async_runtime::spawn(async move {
            tokio::time::sleep(STARTUP_DELAY).await;
            let mut external_initialized = false;
            loop {
                let state = app.state::<AppState>().inner().clone();
                let config_dir = state.config_dir.clone();
                let db_check = state.db.clone();
                let scheduler_result = tokio::task::spawn_blocking(move || {
                    ConfigStore::load(&config_dir).map(|config| {
                        let needs = policy::needs_sync(&db_check, &config);
                        (config, needs)
                    })
                })
                .await;

                match scheduler_result {
                    Ok(Ok((config, needs))) => {
                        if needs {
                            info!("кэш устарел или пуст — запускаю фоновую синхронизацию");
                            self.run_scheduled(&app).await;
                        } else if !external_initialized || self.external_refresh_due(&config) {
                            // External files are still re-read as one atomic
                            // batch; the per-file interval decides when the
                            // batch is due.
                            spawn_refresh_external(state.db.clone(), config.clone()).await;
                            self.mark_external_refreshed(&config.external_phonebook_paths);
                        }
                        external_initialized = true;
                    }
                    Ok(Err(e)) => {
                        warn!(error = %e, "планировщик: не удалось прочитать конфигурацию")
                    }
                    Err(e) => warn!(error = %e, "планировщик: ошибка spawn_blocking"),
                }
                tokio::time::sleep(SCHEDULE_TICK).await;
            }
        });
    }
}

fn should_sync_organization(
    scheduled: bool,
    last_sync: Option<i64>,
    interval_hours: u32,
    now: i64,
) -> bool {
    !scheduled || policy::organization_due(last_sync, interval_hours, now)
}

fn full_selection_due(force: bool, last_full: Option<i64>, now: i64) -> bool {
    force || last_full.is_none_or(|last| now.saturating_sub(last) >= FULL_SYNC_INTERVAL)
}

/// Network/timeout failures are worth retrying; auth, TLS and validation are not.
fn is_transient_ldap_error(error: &AppError) -> bool {
    matches!(error, AppError::LdapUnreachable(_) | AppError::LdapTimeout)
}

/// Loading the external phone file according to the current configuration.
/// An error (file deleted, broken XML) does not interrupt sync: it is logged.
fn refresh_external(db: &Db, config: &AppConfig) {
    match external::refresh(
        db,
        config.external_phonebook_enabled,
        &config.external_phonebook_paths,
        config.external_hide_ad_duplicates,
    ) {
        Ok(external::ExternalRefresh::Loaded { sources, count }) => {
            info!(
                files = sources.len(),
                count, "внешние телефонные файлы загружены"
            );
        }
        Ok(_) => {}
        Err(e) => warn!(error = %e, "внешний телефонный файл не загружен"),
    }
}

/// Spawns `refresh_external` on a blocking thread pool so the async runtime
/// is not blocked by synchronous DB/file I/O. Logs JoinError if the task panics.
async fn spawn_refresh_external(db: Db, config: AppConfig) {
    if let Err(e) = tokio::task::spawn_blocking(move || refresh_external(&db, &config)).await {
        warn!(error = %e, "внешний телефонный файл: ошибка spawn_blocking");
    }
}

fn emit(app: &AppHandle, event: SyncEvent) {
    if let Err(e) = app.emit(SYNC_EVENT, event) {
        warn!(error = %e, "не удалось отправить событие синхронизации");
    }
}

async fn report_failure(
    app: &AppHandle,
    state: &AppState,
    snapshot: &SyncConnection,
    error: &AppError,
) {
    let finish_app = app.clone();
    let config_dir = state.config_dir.clone();
    let saved_connection = snapshot.clone();
    let db_err = state.db.clone();
    let msg_err = error.to_string();
    let code = error.code().to_string();
    let write_result = tokio::task::spawn_blocking(move || {
        ConfigStore::with_current_sync_connection(&config_dir, &saved_connection, || {
            warn!(organization = %saved_connection.connection.organization, error = %msg_err, "LDAP sync failed");
            let result = db_err.set_sync_error_deferred(&saved_connection.connection.organization, &code);
            emit(
                &finish_app,
                SyncEvent::Error {
                    organization: saved_connection.connection.organization.clone(),
                    message: code.clone(),
                    code,
                },
            );
            result
        })
    })
    .await;
    match write_result {
        Ok(Ok(None)) => info!("Discarded sync error for changed configuration"),
        Ok(Ok(Some(()))) => {
            let db = state.db.clone();
            match tokio::task::spawn_blocking(move || db.flush()).await {
                Ok(Ok(())) => {}
                Ok(Err(error)) => warn!(%error, "Could not flush sync error"),
                Err(error) => warn!(%error, "Sync error flush task failed"),
            }
        }
        Ok(Err(error)) => warn!(%error, "Could not commit sync error"),
        Err(error) => warn!(%error, "Sync error task failed"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_scheduler_skips_fresh_sources_explicit_request_does_not() {
        let now = 123456;
        assert!(!should_sync_organization(true, Some(now), 1, now));
        assert!(should_sync_organization(true, None, 1, now));
        assert!(should_sync_organization(true, Some(now - 3600), 1, now));
        assert!(should_sync_organization(false, Some(now), 1, now));
        assert!(should_sync_organization(false, None, 1, now));
    }

    #[test]
    fn mandatory_full_refresh_uses_24_hour_boundary() {
        let now = 123456;
        assert!(full_selection_due(false, None, now));
        assert!(!full_selection_due(
            false,
            Some(now - FULL_SYNC_INTERVAL + 1),
            now
        ));
        assert!(full_selection_due(
            false,
            Some(now - FULL_SYNC_INTERVAL),
            now
        ));
        assert!(full_selection_due(true, Some(now), now));
    }

    #[test]
    fn retries_only_transient_ldap_errors() {
        assert!(is_transient_ldap_error(&AppError::LdapTimeout));
        assert!(is_transient_ldap_error(&AppError::LdapUnreachable(
            "reset".into()
        )));
        assert!(!is_transient_ldap_error(&AppError::LdapAuth(
            "bad password".into()
        )));
        assert!(!is_transient_ldap_error(&AppError::LdapTls(
            "bad certificate".into()
        )));
        assert!(!is_transient_ldap_error(&AppError::Validation(
            "bad input".into()
        )));
    }

    #[test]
    fn external_refresh_due_honors_per_file_intervals() {
        let manager = SyncManager::new();
        let mut config = AppConfig {
            external_phonebook_paths: vec!["a.xml".into()],
            ..Default::default()
        };
        config
            .external_phonebook_intervals
            .insert("a.xml".into(), 24);

        assert!(manager.external_refresh_due(&config), "no refresh yet");
        manager.mark_external_refreshed(&config.external_phonebook_paths);
        assert!(!manager.external_refresh_due(&config), "just refreshed");

        config.external_phonebook_paths.push("b.xml".into());
        config
            .external_phonebook_intervals
            .insert("b.xml".into(), 1);
        assert!(
            manager.external_refresh_due(&config),
            "a newly scheduled file is due immediately"
        );

        config.external_phonebook_intervals.clear();
        assert!(
            !manager.external_refresh_due(&config),
            "manual-only files never trigger the scheduler"
        );
    }

    #[test]
    fn try_begin_claims_single_flight_slot() {
        let manager = SyncManager::new();
        assert!(manager.try_begin(), "first claim succeeds");
        assert!(
            !manager.try_begin(),
            "second claim is rejected while a run is active"
        );
        assert!(manager.is_running());
        manager.inner.running.store(false, Ordering::SeqCst);
        assert!(
            manager.try_begin(),
            "claim succeeds again once the run ended"
        );
    }

    #[test]
    fn run_guard_clears_flag_and_fires_on_finish_on_drop() {
        let inner = Arc::new(Inner::default());
        inner.running.store(true, Ordering::SeqCst);
        let counter = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let counter_clone = counter.clone();
        {
            let _guard = RunGuard::new(inner.clone(), move || {
                counter_clone.fetch_add(1, Ordering::SeqCst);
            });
            assert!(inner.running.load(Ordering::SeqCst));
        }
        assert!(
            !inner.running.load(Ordering::SeqCst),
            "flag cleared on drop"
        );
        assert_eq!(
            counter.load(Ordering::SeqCst),
            1,
            "on_finish fired exactly once"
        );
    }

    #[test]
    fn run_guard_cleans_up_even_when_the_run_panics() {
        let inner = Arc::new(Inner::default());
        inner.running.store(true, Ordering::SeqCst);
        let counter = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let counter_clone = counter.clone();
        let inner_check = inner.clone();
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(move || {
            let _guard = RunGuard::new(inner, move || {
                counter_clone.fetch_add(1, Ordering::SeqCst);
            });
            panic!("simulated run failure");
        }));
        assert!(result.is_err());
        assert!(
            !inner_check.running.load(Ordering::SeqCst),
            "flag cleared during unwind"
        );
        assert_eq!(
            counter.load(Ordering::SeqCst),
            1,
            "on_finish fired during unwind"
        );
    }
}
