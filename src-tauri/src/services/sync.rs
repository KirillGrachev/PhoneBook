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
        #[serde(rename = "visibilityEpoch")]
        visibility_epoch: String,
        organization: String,
    },
    Progress {
        #[serde(rename = "visibilityEpoch")]
        visibility_epoch: String,
        organization: String,
        fetched: usize,
    },
    Finished {
        #[serde(rename = "visibilityEpoch")]
        visibility_epoch: String,
        organization: String,
        count: usize,
        duration_ms: u64,
    },
    Error {
        #[serde(rename = "visibilityEpoch")]
        visibility_epoch: String,
        organization: String,
        code: String,
        message: String,
    },
    RunFinished {
        #[serde(rename = "visibilityEpoch")]
        visibility_epoch: String,
    },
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
    pub verification_required: bool,
}

/// Aggregate status for the `get_sync_status` command.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SyncStatus {
    pub visibility_epoch: String,
    pub running: bool,
    pub organizations: Vec<OrgSyncState>,
}

#[derive(Default)]
struct Inner {
    running: AtomicBool,
    running_orgs: Mutex<HashMap<String, u64>>,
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
        if let Ok(mut running) = self.inner.running_orgs.lock() {
            running.clear();
        }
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
            let state = finish_app.state::<AppState>();
            emit(
                &finish_app,
                SyncEvent::RunFinished {
                    visibility_epoch: state.db.directory_visibility().epoch,
                },
            )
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
        if spawn_refresh_external(state.db.clone(), state.config_dir.clone(), config.clone()).await
        {
            self.mark_external_refreshed(&config.external_phonebook_paths);
        }

        let orgs: Vec<&SyncConnection> = connections
            .iter()
            .filter(|snapshot| policy::is_configured(&snapshot.connection))
            .collect();

        if orgs.is_empty() {
            if force {
                emit(
                    app,
                    SyncEvent::Error {
                        visibility_epoch: state.db.directory_visibility().epoch,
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
            let visible = state
                .db
                .current_display_owner(&org.connection.organization)?
                .is_some();
            if !should_sync_organization(
                scheduled,
                if visible { last_sync } else { None },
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
        if config.external_phonebook_enabled
            && !config.external_phonebook_paths.is_empty()
            && spawn_refresh_external(state.db.clone(), state.config_dir.clone(), config.clone())
                .await
        {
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
        let started = Instant::now();

        // Local credential and ownership capture is config-ordered, blocking
        // work. The exact secret is moved to the LDAP operation, never SQL.
        let saved = snapshot.clone();
        let config_dir = state.config_dir.clone();
        let prepare_db = db.clone();
        let mut attempt = match tokio::task::spawn_blocking(move || {
            ConfigStore::prepare_display_attempt(&config_dir, &prepare_db, &saved)
        })
        .await
        {
            Ok(Ok(value)) => value,
            Ok(Err(error)) => {
                report_failure(app, state, snapshot, &error).await;
                return;
            }
            Err(_) => {
                report_failure(
                    app,
                    state,
                    snapshot,
                    &AppError::Internal("Could not establish LDAP authentication".into()),
                )
                .await;
                return;
            }
        };
        let epoch = attempt.visibility_epoch;
        if db.check_visibility_epoch(epoch).is_err() {
            return;
        }
        emit(
            app,
            SyncEvent::Started {
                organization: name.clone(),
                visibility_epoch: epoch.to_string(),
            },
        );
        self.set_org_running(&name, Some(epoch));

        let db_meta = db.clone();
        let meta_name = name.clone();
        let visible = attempt.visible_owner;
        let reusable = attempt.reusable_auth;
        let meta_result = tokio::task::spawn_blocking(move || {
            let meta = db_meta
                .sync_meta()?
                .into_iter()
                .find(|meta| meta.organization == meta_name);
            let prior = if visible && reusable {
                db_meta.directory_cursor(&meta_name)?
            } else {
                None
            };
            Ok::<_, AppError>((meta, prior))
        })
        .await;
        let (meta, prior) = match meta_result {
            Ok(Ok(value)) => value,
            Ok(Err(error)) => {
                drop(attempt.password.take());
                report_failure(app, state, snapshot, &error).await;
                self.set_org_running(&name, None);
                return;
            }
            Err(_) => {
                drop(attempt.password.take());
                report_failure(
                    app,
                    state,
                    snapshot,
                    &AppError::Internal("Could not read LDAP cursor metadata".into()),
                )
                .await;
                self.set_org_running(&name, None);
                return;
            }
        };
        let needs_full = full_selection_due(
            force || !visible || !reusable,
            meta.and_then(|m| m.last_full_sync_at),
            crate::services::db::unix_now(),
        );

        let password = attempt.password.take();
        let fetched = {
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
            let mut retries = 0u32;
            loop {
                let progress_app = app.clone();
                let progress_org = name.clone();
                let progress_db = db.clone();
                let principal_db = db.clone();
                let principal_dir = state.config_dir.clone();
                let principal_snapshot = snapshot.clone();
                let result = ldap::fetch_users(
                    credentials.clone(),
                    snapshot.cursor_owner,
                    prior.as_ref(),
                    needs_full,
                    attempt.expected_principal,
                    reusable,
                    move |principal| {
                        let db = principal_db.clone();
                        let dir = principal_dir.clone();
                        let requested = principal_snapshot.clone();
                        async move {
                            tokio::task::spawn_blocking(move || {
                                ConfigStore::observe_display_principal(
                                    &dir, &db, &requested, principal,
                                )
                            })
                            .await
                            .map_err(|_| {
                                AppError::Internal("Could not verify LDAP display identity".into())
                            })?
                        }
                    },
                    move |count| {
                        // Do not expose counts before ownership is established,
                        // or after an owner/config change invalidated this run.
                        if visible && progress_db.check_visibility_epoch(epoch).is_ok() {
                            emit(
                                &progress_app,
                                SyncEvent::Progress {
                                    organization: progress_org.clone(),
                                    fetched: count,
                                    visibility_epoch: epoch.to_string(),
                                },
                            );
                        }
                    },
                )
                .await;
                match result {
                    Err(error) if retries < 2 && is_transient_ldap_error(&error) => {
                        retries += 1;
                        let delay = Duration::from_millis(500 * 2u64.pow(retries));
                        warn!(
                            attempt = retries,
                            delay_ms = delay.as_millis() as u64,
                            code = error.code(),
                            "Retrying LDAP selection"
                        );
                        tokio::time::sleep(delay).await;
                    }
                    other => break other,
                }
            }
        };
        drop(password);

        match fetched {
            Ok(fetched) => {
                let user_records = records::build_records(fetched.users);
                let selection = fetched.selection;
                let db_write = db.clone();
                let config_dir = state.config_dir.clone();
                let requested = snapshot.clone();
                let finish_app = app.clone();
                let write_result = tokio::task::spawn_blocking(move || {
                    let result = ConfigStore::commit_display_attempt(
                        &config_dir,
                        &db_write,
                        &requested,
                        &attempt,
                        fetched.display_principal,
                        fetched.durable_context,
                        &user_records,
                        &selection,
                    )?;
                    if let Some((count, committed_epoch)) = result {
                        // A separate short config-ordered check prevents an
                        // already superseded result/event escaping after SQL.
                        let _ = ConfigStore::with_current_sync_connection(
                            &config_dir,
                            &requested,
                            || {
                                db_write.check_visibility_epoch(committed_epoch)?;
                                emit(
                                    &finish_app,
                                    SyncEvent::Finished {
                                        organization: requested.connection.organization.clone(),
                                        count,
                                        duration_ms: started.elapsed().as_millis() as u64,
                                        visibility_epoch: committed_epoch.to_string(),
                                    },
                                );
                                Ok(())
                            },
                        );
                    }
                    Ok::<_, AppError>(result)
                })
                .await;
                match write_result {
                    Ok(Ok(Some(_))) => {}
                    Ok(Ok(None)) => info!("Discarded sync result for changed configuration"),
                    Ok(Err(error)) => report_failure(app, state, snapshot, &error).await,
                    Err(_) => {
                        report_failure(
                            app,
                            state,
                            snapshot,
                            &AppError::Internal("Could not commit LDAP directory".into()),
                        )
                        .await
                    }
                }
            }
            Err(error) => {
                // A failed network attempt still observes out-of-band local
                // credential changes. Suppress stale error/count payloads.
                let check_db = db.clone();
                let check_dir = state.config_dir.clone();
                let check_snapshot = snapshot.clone();
                let current = tokio::task::spawn_blocking(move || {
                    ConfigStore::display_attempt_still_current(
                        &check_dir,
                        &check_db,
                        &check_snapshot,
                        &attempt,
                    )
                })
                .await;
                if matches!(current, Ok(Ok(true))) {
                    report_failure(app, state, snapshot, &error).await;
                }
            }
        }
        self.set_org_running(&name, None);
    }

    fn set_org_running(&self, organization: &str, epoch: Option<u64>) {
        if let Ok(mut orgs) = self.inner.running_orgs.lock() {
            if let Some(epoch) = epoch {
                orgs.insert(organization.to_string(), epoch);
            } else {
                orgs.remove(organization);
            }
        }
    }

    /// Public status contains only current configured source names. Old
    /// timestamps/counts/errors are withheld while ownership is unverified.
    pub fn status(&self, db: &Db, configured_orgs: &[String]) -> Result<SyncStatus, AppError> {
        let epoch = db.visibility_epoch()?;
        let metas = db.visible_sync_meta()?;
        let running_orgs = self
            .inner
            .running_orgs
            .lock()
            .map(|g| g.clone())
            .unwrap_or_default();
        let organizations = configured_orgs
            .iter()
            .map(|name| {
                let meta = metas.iter().find(|meta| &meta.organization == name);
                OrgSyncState {
                    organization: name.clone(),
                    running: running_orgs.get(name) == Some(&epoch),
                    last_sync_at: meta.and_then(|m| m.last_sync_at),
                    last_count: meta.and_then(|m| m.last_count),
                    last_error: meta.and_then(|m| m.last_error.clone()),
                    verification_required: meta.is_none(),
                }
            })
            .collect();
        db.check_visibility_epoch(epoch)?;
        Ok(SyncStatus {
            visibility_epoch: epoch.to_string(),
            running: self.is_running(),
            organizations,
        })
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
                        let pending = db_check.external_cache_pending().unwrap_or(false);
                        (config, needs, pending)
                    })
                })
                .await;

                match scheduler_result {
                    Ok(Ok((config, needs, pending))) => {
                        if needs {
                            info!("кэш устарел или пуст — запускаю фоновую синхронизацию");
                            self.run_scheduled(&app).await;
                        } else if !external_initialized
                            || self.external_refresh_due(&config)
                            || (pending
                                && config.external_phonebook_enabled
                                && config.external_phonebook_paths.iter().any(|path| {
                                    config
                                        .external_phonebook_intervals
                                        .get(path)
                                        .is_some_and(|hours| *hours > 0)
                                }))
                        {
                            // External files are still re-read as one atomic
                            // batch; the per-file interval decides when the
                            // batch is due.
                            if spawn_refresh_external(
                                state.db.clone(),
                                state.config_dir.clone(),
                                config.clone(),
                            )
                            .await
                            {
                                self.mark_external_refreshed(&config.external_phonebook_paths);
                            }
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
fn refresh_external(db: &Db, dir: &std::path::Path, config: &AppConfig) -> bool {
    match external::refresh_current(db, dir, config) {
        Ok(external::ExternalRefresh::Loaded { sources, count }) => {
            info!(files = sources.len(), count, "External phonebook refreshed");
            true
        }
        Ok(external::ExternalRefresh::Disabled) => true,
        Ok(
            external::ExternalRefresh::Cached { .. }
            | external::ExternalRefresh::VerificationRequired,
        ) => false,
        Err(error) => {
            warn!(code = error.code(), "External phonebook refresh failed");
            false
        }
    }
}

/// XML loading happens on a blocking worker, before the exact config and
/// directory-generation commit guard. Failed refreshes are not marked fresh.
async fn spawn_refresh_external(db: Db, dir: std::path::PathBuf, config: AppConfig) -> bool {
    match tokio::task::spawn_blocking(move || refresh_external(&db, &dir, &config)).await {
        Ok(result) => result,
        Err(_) => {
            warn!("External phonebook refresh task failed");
            false
        }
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
    let code = error.code().to_string();
    let write_result = tokio::task::spawn_blocking(move || {
        ConfigStore::with_current_sync_connection(&config_dir, &saved_connection, || {
            warn!(code=%code,"LDAP sync failed");
            let epoch = db_err.visibility_epoch()?;
            let result =
                db_err.set_sync_error_deferred(&saved_connection.connection.organization, &code);
            emit(
                &finish_app,
                SyncEvent::Error {
                    visibility_epoch: epoch.to_string(),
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

#[cfg(test)]
mod public_status_tests {
    use super::*;
    #[test]
    fn hidden_or_removed_source_metadata_is_not_public_status() {
        let db = Db::open_in_memory().unwrap();
        db.replace_org_users("Current", &[]).unwrap();
        db.replace_org_users("Removed", &[]).unwrap();
        db.hide_directory_source("Current").unwrap();
        let status = SyncManager::new().status(&db, &["Current".into()]).unwrap();
        assert_eq!(status.organizations.len(), 1);
        let source = &status.organizations[0];
        assert_eq!(source.organization, "Current");
        assert!(source.verification_required);
        assert!(
            source.last_count.is_none()
                && source.last_sync_at.is_none()
                && source.last_error.is_none()
        );
        assert_eq!(status.visibility_epoch, db.directory_visibility().epoch);
    }
}
