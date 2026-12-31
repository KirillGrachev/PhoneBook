//! Local contact cache: SQLite + full-text search (FTS5).
//!
//! The database is the only data source for results: search never goes
//! directly to AD (this is fast and works offline), while catalog sync
//! is performed by a separate background process [`crate::services::sync`].
//!
//! # Schema (normalized to 3NF)
//!
//! Repeated text values are stored **exactly once** in
//! lookups, and `users` references them via foreign keys:
//!
//! ```text
//! sources ──┬──< users >──┬── orgs         organization (AD company)
//! │             ├── departments  department (AD department)
//! sync_meta ┘             └── locations    office/address (AD physicalDeliveryOfficeName)
//!
//! users_fts - search index (intentionally denormalized, rebuilt during sync)
//! ```
//!
//! * `sources` - record sources: AD connections from application settings
//!   (`kind = 'ad'`) and the external phone file (`kind = 'external'`,
//!   [`crate::services::external`]). The employee cache belongs to the source
//!   and is fully replaced when it is synchronized again
//!   (`ON DELETE CASCADE`).
//! * `orgs` - one row per group of spelling variants: `name_key`
//!   (normalized key - SQLite `lower()` does not know Cyrillic, therefore
//!   the key is computed in Rust), `name` is the display variant.
//! * `departments`, `locations` - lookups with unique names;
//!   values no longer referenced by anyone are removed during
//!   sync together with disappeared employees.
//! * `users` - employee: identifiers (GUID, SAM, full name), contacts
//!   (email, phone numbers, `pager` - TrueConf ID), job title/supervisor,
//!   lookup references and sync metadata (`usn_changed`, `updated_at`).
//!
//! Integrity is enforced by schema constraints, not query code:
//! `PRIMARY KEY`, `UNIQUE`, `NOT NULL`, and `FOREIGN KEY` (`PRAGMA foreign_keys=ON`).
//! Healthy current schemas receive additive extensions. Only demonstrably empty legacy or
//! malformed bases may be rebuilt ([`schema::ensure_schema`]); nonempty or unknown data are preserved.
//!
//!
//! # Encryption
//!
//! The working database lives in memory, while on disk there is only the `KMPBENC1` container
//! (AES-256-GCM over a serialized SQLite image): without the key the file
//! is unreadable even if the disk leaks, and the GCM auth tag rejects tampering. The key
//! is stored in the system secret store (Windows Credential Manager) and
//! never reaches disk - details in [`encryption`]. A file that is not
//! a container (foreign, corrupted, lost key), it is zeroed and
//! recreated: sync will restore the data. Every cache change
//! immediately resaves the container ([`Db::flush`]).

use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use rusqlite::{Connection, OpenFlags};
use tracing::warn;

use crate::error::AppError;

mod dedup;
pub(crate) mod encryption;
mod external_annotations;
mod full_match;
mod lookups;
mod model;
mod ownership;
mod read;
mod schema;
mod write;

#[cfg(test)]
mod tests;

pub use dedup::DuplicatesPreview;
pub use model::{AdDuplicateRecord, Employee, SearchPage, SearchParams, UserRecord};
pub(crate) use ownership::DisplayOwner;

/// Small cache of ready pages: repeated/backward input must not every
/// time serialize on the shared `Mutex<Connection>`.
const SEARCH_CACHE_LIMIT: usize = 64;
/// The encrypted configuration is limited to 1 MiB, including saved identifiers.
const MAX_SAVED_SELECTION_BYTES: usize = 1024 * 1024;
/// Avoid retaining large favorite sets as keys in the shared page cache.
const MAX_CACHED_SAVED_IDS: usize = 5_000;

/// Maximum avatar size served from the cache (2 MiB). Read queries bound the
/// photo payload by this limit so an oversized blob is never fully allocated.
pub const PHOTO_MAX_BYTES: usize = 2 * 1024 * 1024;

#[derive(Default)]
struct SearchCache {
    entries: VecDeque<((u64, SearchParams), SearchPage)>,
}

impl SearchCache {
    fn get(&self, key: &(u64, SearchParams)) -> Option<SearchPage> {
        self.entries
            .iter()
            .find(|(entry, _)| entry == key)
            .map(|(_, page)| page.clone())
    }

    fn put(&mut self, key: (u64, SearchParams), page: SearchPage) {
        if self.entries.len() >= SEARCH_CACHE_LIMIT {
            self.entries.pop_front();
        }
        self.entries.push_back((key, page));
    }

    fn clear(&mut self) {
        self.entries.clear();
    }
}

/// Public ownership epoch is an opaque decimal string, never a private token.
#[derive(Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DirectoryVisibility {
    pub epoch: String,
    pub available: bool,
}

#[derive(Clone, Copy)]
pub(crate) struct ExternalSnapshot {
    visibility: u64,
    generation: u64,
}

type VisibilityListener = Arc<dyn Fn(DirectoryVisibility) + Send + Sync>;

pub struct Db {
    conn: Arc<Mutex<Connection>>,
    /// A shared guard orders snapshots and encrypted file replacements across clones.
    flush_lock: Arc<Mutex<()>>,
    /// Encrypted container path; `None` for in-memory databases (tests) -
    /// there flush() does not write to disk.
    path: Option<PathBuf>,
    /// AES-256 container key (zeroized on last drop; zero in tests, unused).
    key: Arc<zeroize::Zeroizing<[u8; 32]>>,
    search_generation: Arc<AtomicU64>,
    visibility_epoch: Arc<AtomicU64>,
    visibility_blocked: Arc<AtomicBool>,
    visibility_listener: Arc<Mutex<Option<VisibilityListener>>>,
    search_cache: Arc<Mutex<SearchCache>>,
    /// Read-only connections to the same shared-cache in-memory DB. Empty in
    /// tests; production uses 4 so cold searches do not wait on
    /// the single `Mutex<Connection>`.
    readers: Arc<Mutex<Vec<Connection>>>,
}

impl Clone for Db {
    fn clone(&self) -> Self {
        Self {
            conn: Arc::clone(&self.conn),
            flush_lock: Arc::clone(&self.flush_lock),
            path: self.path.clone(),
            key: Arc::clone(&self.key),
            search_generation: Arc::clone(&self.search_generation),
            visibility_epoch: Arc::clone(&self.visibility_epoch),
            visibility_blocked: Arc::clone(&self.visibility_blocked),
            visibility_listener: Arc::clone(&self.visibility_listener),
            search_cache: Arc::clone(&self.search_cache),
            readers: Arc::clone(&self.readers),
        }
    }
}

pub fn unix_now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}
impl Db {
    pub fn open(db_path: &Path) -> Result<Self, AppError> {
        if let Some(parent) = db_path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let key = encryption::database_key(db_path)?;
        let image = match encryption::load(db_path, &key)? {
            encryption::LoadOutcome::Bytes(bytes) => Some(zeroize::Zeroizing::new(bytes)),
            encryption::LoadOutcome::Missing => None,
            encryption::LoadOutcome::Foreign => {
                warn!(target: "db", "файл кэша не является нашим контейнером — пересоздаю");
                encryption::wipe_database_files(db_path)?;
                None
            }
            encryption::LoadOutcome::WrongKey => {
                if let Some(quarantined) = encryption::quarantine_database_file(db_path)? {
                    warn!(
                        target: "db",
                        path = %quarantined.display(),
                        "ключ кэша не подошёл — контейнер сохранён, создаю новый кэш"
                    );
                }
                None
            }
        };
        // A shared-cache in-memory DB lets read-only connections see the same
        // cache without copying it. The name is unique within the process.
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let db_uri = format!(
            "file:phonebook-{}-{nanos}?mode=memory&cache=shared",
            std::process::id()
        );
        let flags = OpenFlags::SQLITE_OPEN_URI
            | OpenFlags::SQLITE_OPEN_READ_WRITE
            | OpenFlags::SQLITE_OPEN_CREATE;
        let mut conn = Connection::open_with_flags(&db_uri, flags)?;
        Self::apply_pragmas(&conn)?;
        if let Some(bytes) = image.as_ref() {
            encryption::restore(&mut conn, bytes)?;
        }
        schema::ensure_schema(&conn)?;
        // Serialized runtime authorization is untrusted at startup. Reset it
        // before opening the shared read pool or returning any Db handle.
        ownership::reset_runtime_visibility(&conn)?;

        let mut readers = Vec::new();
        for _ in 0..4 {
            match Connection::open_with_flags(&db_uri, flags) {
                Ok(reader) => {
                    Self::apply_pragmas(&reader)?;
                    // The DDL might not reach the shared-cache reader (e.g.,
                    // after deserializing the image); the schema must be visible.
                    schema::ensure_schema(&reader)?;
                    readers.push(reader);
                }
                Err(error) => warn!(target: "db", %error, "read-соединение не открылось"),
            }
        }

        let db = Self {
            conn: Arc::new(Mutex::new(conn)),
            flush_lock: Arc::new(Mutex::new(())),
            path: Some(db_path.to_path_buf()),
            key: Arc::new(key),
            search_generation: Arc::new(AtomicU64::new(0)),
            visibility_epoch: Arc::new(AtomicU64::new(0)),
            visibility_blocked: Arc::new(AtomicBool::new(false)),
            visibility_listener: Arc::new(Mutex::new(None)),
            search_cache: Arc::new(Mutex::new(SearchCache::default())),
            readers: Arc::new(Mutex::new(readers)),
        };
        // Pin the container immediately: a fresh database or an image after deserialize -
        // an up-to-date encrypted file is always on disk.
        db.flush()?;
        Ok(db)
    }

    /// In-memory database - for unit tests (no file on disk, flush() is a no-op).
    #[cfg(test)]
    pub fn open_in_memory() -> Result<Self, AppError> {
        let conn = Connection::open_in_memory()?;
        Self::apply_pragmas(&conn)?;
        schema::ensure_schema(&conn)?;
        Ok(Self {
            conn: Arc::new(Mutex::new(conn)),
            flush_lock: Arc::new(Mutex::new(())),
            path: None,
            key: Arc::new(zeroize::Zeroizing::new([0u8; 32])),
            search_generation: Arc::new(AtomicU64::new(0)),
            visibility_epoch: Arc::new(AtomicU64::new(0)),
            visibility_blocked: Arc::new(AtomicBool::new(false)),
            visibility_listener: Arc::new(Mutex::new(None)),
            search_cache: Arc::new(Mutex::new(SearchCache::default())),
            readers: Arc::new(Mutex::new(Vec::new())),
        })
    }

    /// Test copy of the production path: shared-cache in-memory + read pool.
    #[cfg(test)]
    pub fn open_shared_in_memory() -> Result<Self, AppError> {
        let uri = format!(
            "file:phonebook-test-{}-{}?mode=memory&cache=shared",
            std::process::id(),
            unix_now()
        );
        let flags = OpenFlags::SQLITE_OPEN_URI
            | OpenFlags::SQLITE_OPEN_READ_WRITE
            | OpenFlags::SQLITE_OPEN_CREATE;
        let conn = Connection::open_with_flags(&uri, flags)?;
        Self::apply_pragmas(&conn)?;
        schema::ensure_schema(&conn)?;
        let mut readers = Vec::new();
        for _ in 0..2 {
            let reader = Connection::open_with_flags(&uri, flags)?;
            Self::apply_pragmas(&reader)?;
            schema::ensure_schema(&reader)?;
            readers.push(reader);
        }
        Ok(Self {
            conn: Arc::new(Mutex::new(conn)),
            flush_lock: Arc::new(Mutex::new(())),
            path: None,
            key: Arc::new(zeroize::Zeroizing::new([0u8; 32])),
            search_generation: Arc::new(AtomicU64::new(0)),
            visibility_epoch: Arc::new(AtomicU64::new(0)),
            visibility_blocked: Arc::new(AtomicBool::new(false)),
            visibility_listener: Arc::new(Mutex::new(None)),
            search_cache: Arc::new(Mutex::new(SearchCache::default())),
            readers: Arc::new(Mutex::new(readers)),
        })
    }

    fn apply_pragmas(conn: &Connection) -> Result<(), AppError> {
        // The database lives in memory: WAL/synchronous do not apply.
        // Foreign keys in SQLite are off by default: without this pragma
        // REFERENCES in the schema would be just documentation.
        conn.pragma_update(None, "foreign_keys", "ON")?;
        // Shared-cache readers/writer may wait on each other; we do not hand out
        // immediate SQLITE_BUSY, but wait up to 5 seconds.
        conn.busy_timeout(Duration::from_secs(5))?;
        Ok(())
    }

    /// Serialize the database, encrypt it, and atomically write the container.
    /// Called after every cache change; for in-memory databases (tests)
    /// this is a no-op.
    pub(crate) fn flush(&self) -> Result<(), AppError> {
        self.flush_with(encryption::save)
    }

    fn flush_with(
        &self,
        save: impl FnOnce(&Path, &[u8; 32], &[u8]) -> Result<(), AppError>,
    ) -> Result<(), AppError> {
        let Some(path) = self.path.as_deref() else {
            return Ok(());
        };
        // Lock order is flush_lock -> conn. All writers release conn before
        // calling flush. Keep the guard through the encrypted replacement so
        // an older snapshot cannot overwrite a newer one, and two saves cannot
        // use the same temporary container concurrently within this Db.
        let _flush = self
            .flush_lock
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        let mut conn = self.lock();
        let bytes = zeroize::Zeroizing::new(encryption::serialize(&mut conn)?);
        drop(conn);
        // Searches and mutations are not blocked by encryption or disk I/O.
        save(path, &self.key, &bytes)
    }
    fn lock(&self) -> MutexGuard<'_, Connection> {
        // A poisoned mutex (a panic in another command) must not crash
        // the whole application - the connection remains valid.
        self.conn.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn checkout_read(&self) -> Option<Connection> {
        self.readers
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .pop()
    }

    fn return_read(&self, conn: Connection) {
        self.readers
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(conn);
    }

    /// A native read captures this before querying and rejects results if
    /// ownership was revoked before the result could be returned.
    pub(crate) fn visibility_epoch(&self) -> Result<u64, AppError> {
        if self.visibility_blocked.load(Ordering::SeqCst) {
            return Err(AppError::Validation(
                "Directory ownership unavailable".into(),
            ));
        }
        Ok(self.visibility_epoch.load(Ordering::SeqCst))
    }

    pub(crate) fn check_visibility_epoch(&self, before: u64) -> Result<(), AppError> {
        if self.visibility_epoch()? != before {
            return Err(AppError::Validation("Directory ownership changed".into()));
        }
        Ok(())
    }

    pub(crate) fn external_snapshot(&self) -> Result<ExternalSnapshot, AppError> {
        Ok(ExternalSnapshot {
            visibility: self.visibility_epoch()?,
            generation: self.search_generation.load(Ordering::SeqCst),
        })
    }

    pub(crate) fn check_external_snapshot(
        &self,
        snapshot: ExternalSnapshot,
    ) -> Result<(), AppError> {
        self.check_visibility_epoch(snapshot.visibility)?;
        if self.search_generation.load(Ordering::SeqCst) != snapshot.generation {
            return Err(AppError::Validation(
                "Directory changed during external refresh".into(),
            ));
        }
        Ok(())
    }

    pub(crate) fn directory_visibility(&self) -> DirectoryVisibility {
        DirectoryVisibility {
            epoch: self.visibility_epoch.load(Ordering::SeqCst).to_string(),
            available: !self.visibility_blocked.load(Ordering::SeqCst),
        }
    }

    pub(crate) fn set_visibility_listener(
        &self,
        listener: impl Fn(DirectoryVisibility) + Send + Sync + 'static,
    ) {
        let mut slot = self
            .visibility_listener
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        *slot = Some(Arc::new(listener));
    }

    fn visibility_changed(&self) {
        self.visibility_epoch.fetch_add(1, Ordering::SeqCst);
        self.invalidate_search_cache();
        let listener = self
            .visibility_listener
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone();
        if let Some(listener) = listener {
            listener(self.directory_visibility());
        }
    }

    fn invalidate_search_cache(&self) {
        self.search_generation.fetch_add(1, Ordering::SeqCst);
        self.search_cache
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clear();
    }

    /// Connection access for tests (e.g. tweaking sync_meta).
    #[cfg(test)]
    pub fn conn_for_tests(&self) -> &Arc<Mutex<Connection>> {
        &self.conn
    }
}
