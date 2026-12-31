//! Schema constants: version, DDL, and the selection column set.
//!
//! Column comments are part of the delivery: the database structure is read
//! not only queries, but people.

use rusqlite::{Connection, OptionalExtension};
use tracing::warn;

use crate::error::AppError;

/// Cache schema version (`PRAGMA user_version`).
///
/// v2: trigram index `users_substr` for substring search without a full
/// LIKE table scan; v3: `users.manager_guid` - clickable supervisor
/// (the card opens by GUID without a name search); v4: `sources.kind` -
/// the "external" source for external phone file records (Yealink
/// IPPhoneBook), loaded into the lookup equally with AD employees;
/// v5: `sync_meta.last_usn`/`last_full_sync_at` - delta sync.
/// v6: `users.photo` - avatar from AD `thumbnailPhoto` (BLOB, fetched on demand).
/// The cache is a recoverable mirror, but unknown or nonempty malformed
/// bases are never discarded automatically ([`ensure_schema`]).
pub(super) const SCHEMA_VERSION: i64 = 6;

/// Employee selection columns - the order strictly matches
/// [`row_to_employee`]. Lookup values are fetched via JOIN:
/// `sources.name` - sync source, `departments.name` -
/// department, proven visible company spelling - organization, `locations.name` - office.
// Only the normalized key is read from the base lookup. The display variant
// is independently proven by a currently visible source and an actual raw
// label. Keeping this projection out of ordinary COUNT joins avoids claiming
// a hidden source's canonical spelling and repeating label work for every row.
macro_rules! visible_company_expression {
    () => { "COALESCE((SELECT MAX(label.name) FROM org_source_label AS label
        WHERE label.org_id=orgs.id AND label.source_id IN (SELECT id FROM visible_sources_v2)
        AND EXISTS (SELECT 1 FROM user_company_label AS raw
            WHERE raw.org_id=label.org_id AND raw.source_id=label.source_id AND raw.name=label.name)), orgs.name_key)" };
}
pub(super) const VISIBLE_COMPANY_NAME: &str = visible_company_expression!();
pub(super) const EMPLOYEE_COLUMNS: &str = concat!(
    "users.object_guid, sources.name, users.sam_account_name, \
     users.first_name, users.last_name, users.middle_name, users.display_name, users.title, \
     departments.name, ",
    visible_company_expression!(),
    ", locations.name, users.email, users.ip_phone, \
     users.phone_external, users.phone_mobile, users.manager, users.usn_changed, \
     users.updated_at, users.pager, users.manager_guid"
);

/// Common part of all selections: joining the source and lookups to `users`.
///
/// `JOIN sources` - a user always has a source; lookups are
/// joined via `LEFT JOIN` - organization/department/office may
/// be unfilled. All relationships are "one-to-one-or-zero"; rows are not
/// duplicated, so `COUNT(*)` with the same JOINs gives the exact number.
pub(super) const LOOKUP_JOINS: &str = " JOIN sources ON sources.id = users.source_id \
     LEFT JOIN orgs ON orgs.id = users.org_id \
     LEFT JOIN departments ON departments.id = users.department_id \
     LEFT JOIN locations ON locations.id = users.location_id";
/// Current schema. Column comments are part of the delivery:
/// the database structure is read not only by queries, but by people.
pub(super) const CREATE_SCHEMA: &str = "
-- Sync source: AD connection from application settings
-- or an external phone file (kind = 'external').
CREATE TABLE IF NOT EXISTS sources (
    id   INTEGER PRIMARY KEY,
    name TEXT NOT NULL UNIQUE,
    kind TEXT NOT NULL DEFAULT 'ad'   -- 'ad' - AD connection, 'external' - phone book file
);

-- Organizations (AD `company`): one row per group of spelling variants.
CREATE TABLE IF NOT EXISTS orgs (
    id       INTEGER PRIMARY KEY,
    name     TEXT NOT NULL,             -- display name variant
    name_key TEXT NOT NULL UNIQUE       -- normalized key: lowercase, no extra whitespace
);

-- Departments (AD `department`).
CREATE TABLE IF NOT EXISTS departments (
    id   INTEGER PRIMARY KEY,
    name TEXT NOT NULL UNIQUE
);

-- Offices/addresses (AD `physicalDeliveryOfficeName`).
CREATE TABLE IF NOT EXISTS locations (
    id   INTEGER PRIMARY KEY,
    name TEXT NOT NULL UNIQUE
);

-- Employees. Repeated values are moved to lookups (FK);
-- text is stored once; cascades keep the cache consistent.
CREATE TABLE IF NOT EXISTS users (
    object_guid      TEXT PRIMARY KEY,  -- AD objectGUID, immutable
    source_id        INTEGER NOT NULL REFERENCES sources(id) ON DELETE CASCADE,
    org_id           INTEGER REFERENCES orgs(id) ON DELETE SET NULL,
    department_id    INTEGER REFERENCES departments(id) ON DELETE SET NULL,
    location_id      INTEGER REFERENCES locations(id) ON DELETE SET NULL,
    sam_account_name TEXT,              -- account (AD sAMAccountName)
    first_name       TEXT,
    last_name        TEXT,
    middle_name      TEXT,
    display_name     TEXT NOT NULL,     -- display name (AD displayName / CN)
    sort_key         TEXT NOT NULL,     -- lowercase name: sorting that accounts for Cyrillic
    title            TEXT,              -- job title (AD title)
    email            TEXT,              -- AD mail
    ip_phone         TEXT,              -- internal IP telephony number (AD ipPhone)
    phone_external   TEXT,              -- external/landline number
    phone_mobile     TEXT,              -- mobile (AD mobile)
    pager            TEXT,              -- TrueConf ID (AD pager)
    manager          TEXT,              -- supervisor name (resolved from DN during sync)
    manager_guid     TEXT,              -- supervisor GUID: the card opens on click without a name search
    usn_changed      INTEGER,           -- AD uSNChanged: skip unchanged records during reindexing
    updated_at       INTEGER NOT NULL,  -- record update time, unix seconds
    photo            BLOB               -- avatar (AD thumbnailPhoto); NULL - letter avatar
);

CREATE INDEX IF NOT EXISTS idx_users_source     ON users(source_id);
CREATE INDEX IF NOT EXISTS idx_users_org        ON users(org_id);
CREATE INDEX IF NOT EXISTS idx_users_department ON users(department_id);
CREATE INDEX IF NOT EXISTS idx_users_sort_key   ON users(sort_key);

-- FTS5 search index. Denormalization here is intentional: the index
-- is rebuilt on every organization sync and does not participate
-- in storing lookup values.
CREATE VIRTUAL TABLE IF NOT EXISTS users_fts USING fts5(
    object_guid UNINDEXED,
    display_name,
    department,
    company,
    title,
    email,
    tokens,
    tokenize = 'unicode61'
);

-- Trigram index for substring search ('bukhg' -> 'Bukhgalteriya', phone
-- tails in any formatting) without a LIKE scan over all rows.
-- Values are stored normalized: hay - lowercase (Unicode folding
-- is done by Rust; SQLite lower() does not know Cyrillic), phones - digits only;
-- trigrams are case_sensitive, so the query arrives already normalized.
CREATE VIRTUAL TABLE IF NOT EXISTS users_substr USING fts5(
    object_guid UNINDEXED,
    hay,
    phones,
    tokenize = 'trigram case_sensitive 1'
);

-- Metadata of each source's last sync.
CREATE TABLE IF NOT EXISTS sync_meta (
    source_id         INTEGER PRIMARY KEY REFERENCES sources(id) ON DELETE CASCADE,
    last_sync_at      INTEGER,
    last_count        INTEGER,
    last_error        TEXT,
    -- uSNChanged up to which the cache is guaranteed applied (for delta).
    last_usn          INTEGER,
    -- When the last full selection was performed (for deletions).
    last_full_sync_at INTEGER
);
";

/// Additive extension to the existing v6 cache. A new user_version would make
/// an older client recreate the whole cache. Legacy sync_meta writers must
/// invalidate the extension, including on an equal or NULL cursor update.
const CURSOR_SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS ad_sync_state (
    source_id INTEGER PRIMARY KEY REFERENCES sync_meta(source_id) ON DELETE CASCADE,
    owner BLOB NOT NULL CHECK(typeof(owner)='blob' AND length(owner)=16),
    identity BLOB NOT NULL CHECK(typeof(identity)='blob' AND length(identity)=32),
    watermark INTEGER NOT NULL CHECK(typeof(watermark)='integer' AND watermark>=0),
    algorithm INTEGER NOT NULL CHECK(algorithm=2)
);
CREATE TRIGGER IF NOT EXISTS invalidate_ad_cursor_insert AFTER INSERT ON sync_meta
BEGIN DELETE FROM ad_sync_state WHERE source_id=NEW.source_id; END;
CREATE TRIGGER IF NOT EXISTS invalidate_ad_cursor_update
AFTER UPDATE OF last_usn,last_full_sync_at,last_count ON sync_meta
BEGIN DELETE FROM ad_sync_state WHERE source_id=NEW.source_id; END;
CREATE TRIGGER IF NOT EXISTS invalidate_ad_cursor_delete AFTER DELETE ON sync_meta
BEGIN DELETE FROM ad_sync_state WHERE source_id=OLD.source_id; END;
";

/// Ownership is additive to v6. The runtime flag is serialized with the
/// in-memory image but MUST be cleared on every restore before any reads.
/// Separate triggers invalidate ownership on writes made by older binaries.
const OWNER_SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS ad_cache_owner (
    source_id INTEGER PRIMARY KEY REFERENCES sync_meta(source_id) ON DELETE CASCADE,
    token BLOB NOT NULL CHECK(typeof(token)='blob' AND length(token)=16),
    durable INTEGER NOT NULL CHECK(durable IN (0,1))
);
CREATE TABLE IF NOT EXISTS ad_cache_visible (
    source_id INTEGER PRIMARY KEY REFERENCES ad_cache_owner(source_id) ON DELETE CASCADE,
    token BLOB NOT NULL CHECK(typeof(token)='blob' AND length(token)=16)
);
CREATE TRIGGER IF NOT EXISTS invalidate_ad_owner_insert AFTER INSERT ON sync_meta
BEGIN DELETE FROM ad_cache_owner WHERE source_id=NEW.source_id; END;
CREATE TRIGGER IF NOT EXISTS invalidate_ad_owner_update
AFTER UPDATE OF last_usn,last_full_sync_at,last_count ON sync_meta
BEGIN DELETE FROM ad_cache_owner WHERE source_id=NEW.source_id; END;
CREATE TRIGGER IF NOT EXISTS invalidate_ad_owner_delete AFTER DELETE ON sync_meta
BEGIN DELETE FROM ad_cache_owner WHERE source_id=OLD.source_id; END;
-- A filtered external cache is derived from the currently visible AD set.
-- Its prior omissions must not remain observable after AD ownership changes.
CREATE TABLE IF NOT EXISTS external_cache_state (
    singleton INTEGER PRIMARY KEY CHECK(singleton=1),
    visible INTEGER NOT NULL CHECK(visible IN (0,1)),
    depends_on_directory INTEGER NOT NULL CHECK(depends_on_directory IN (0,1)),
    valid INTEGER NOT NULL CHECK(valid IN (0,1)),
    config_digest BLOB CHECK(config_digest IS NULL OR (typeof(config_digest)='blob' AND length(config_digest)=32))
);
INSERT OR IGNORE INTO external_cache_state(singleton,visible,depends_on_directory,valid) VALUES(1,0,1,0);
-- No FK: an old/deleted source must remain in the expected basis, not
-- disappear via cascade and accidentally match the remaining owners.
CREATE TABLE IF NOT EXISTS external_cache_basis (
    source_id INTEGER PRIMARY KEY,
    token BLOB NOT NULL CHECK(typeof(token)='blob' AND length(token)=16)
);
-- External contact annotation provenance is separate from row display and
-- the AD suppression basis. A private token represents one verified origin.
CREATE TABLE IF NOT EXISTS external_annotation_sources (
    source_id INTEGER PRIMARY KEY REFERENCES sources(id) ON DELETE CASCADE,
    token BLOB NOT NULL UNIQUE CHECK(typeof(token)='blob' AND length(token)=16),
    origin_scope BLOB UNIQUE CHECK(origin_scope IS NULL OR (typeof(origin_scope)='blob' AND length(origin_scope)=32)),
    config_digest BLOB CHECK(config_digest IS NULL OR (typeof(config_digest)='blob' AND length(config_digest)=32))
);
CREATE TABLE IF NOT EXISTS external_annotation_rows (
    object_guid TEXT PRIMARY KEY REFERENCES users(object_guid) ON DELETE CASCADE,
    source_id INTEGER NOT NULL REFERENCES external_annotation_sources(source_id) ON DELETE CASCADE,
    row_token BLOB NOT NULL CHECK(typeof(row_token)='blob' AND length(row_token)=16),
    row_digest BLOB NOT NULL CHECK(typeof(row_digest)='blob' AND length(row_digest)=32)
);
CREATE TABLE IF NOT EXISTS external_annotation_batch (
    singleton INTEGER PRIMARY KEY CHECK(singleton=1),
    digest BLOB NOT NULL CHECK(typeof(digest)='blob' AND length(digest)=32)
);
-- Old writers cannot preserve stale path/row evidence. The new complete
-- replacement installs provenance after all row and sync_meta mutations.
CREATE TRIGGER IF NOT EXISTS retire_external_annotation_on_source_delete AFTER DELETE ON sources
WHEN OLD.kind='external'
BEGIN
    DELETE FROM external_annotation_sources WHERE source_id=OLD.id;
    DELETE FROM external_annotation_batch;
END;
CREATE TRIGGER IF NOT EXISTS retire_external_annotation_on_source_relabel AFTER UPDATE OF name,kind ON sources
WHEN (OLD.kind='external' OR NEW.kind='external') AND (OLD.name<>NEW.name OR OLD.kind<>NEW.kind)
BEGIN
    DELETE FROM external_annotation_sources WHERE source_id=OLD.id;
    DELETE FROM external_annotation_batch;
END;
CREATE TRIGGER IF NOT EXISTS retire_external_annotation_on_insert AFTER INSERT ON users
WHEN EXISTS(SELECT 1 FROM sources WHERE id=NEW.source_id AND kind='external')
BEGIN
    DELETE FROM external_annotation_sources WHERE source_id=NEW.source_id;
    DELETE FROM external_annotation_batch;
END;
CREATE TRIGGER IF NOT EXISTS retire_external_annotation_on_update AFTER UPDATE ON users
WHEN EXISTS(SELECT 1 FROM sources WHERE id=NEW.source_id AND kind='external')
    OR EXISTS(SELECT 1 FROM external_annotation_sources WHERE source_id=OLD.source_id)
BEGIN
    DELETE FROM external_annotation_sources WHERE source_id IN (OLD.source_id,NEW.source_id);
    DELETE FROM external_annotation_batch;
END;
CREATE TRIGGER IF NOT EXISTS retire_external_annotation_on_delete AFTER DELETE ON users
WHEN EXISTS(SELECT 1 FROM sources WHERE id=OLD.source_id AND kind='external')
    OR EXISTS(SELECT 1 FROM external_annotation_sources WHERE source_id=OLD.source_id)
BEGIN
    DELETE FROM external_annotation_sources WHERE source_id=OLD.source_id;
    DELETE FROM external_annotation_batch;
END;
CREATE TRIGGER IF NOT EXISTS retire_external_annotation_on_meta_insert AFTER INSERT ON sync_meta
WHEN EXISTS(SELECT 1 FROM sources WHERE id=NEW.source_id AND kind='external')
BEGIN
    DELETE FROM external_annotation_sources WHERE source_id=NEW.source_id;
    DELETE FROM external_annotation_batch;
END;
CREATE TRIGGER IF NOT EXISTS retire_external_annotation_on_meta_update
AFTER UPDATE OF last_count,last_sync_at ON sync_meta
WHEN EXISTS(SELECT 1 FROM sources WHERE id=NEW.source_id AND kind='external')
BEGIN
    DELETE FROM external_annotation_sources WHERE source_id=NEW.source_id;
    DELETE FROM external_annotation_batch;
END;
CREATE TRIGGER IF NOT EXISTS retire_external_annotation_on_meta_delete AFTER DELETE ON sync_meta
WHEN EXISTS(SELECT 1 FROM external_annotation_sources WHERE source_id=OLD.source_id)
BEGIN
    DELETE FROM external_annotation_sources WHERE source_id=OLD.source_id;
    DELETE FROM external_annotation_batch;
END;
-- Also cover older row writers, including deduplication without sync_meta.
CREATE TRIGGER IF NOT EXISTS invalidate_external_on_ad_insert AFTER INSERT ON users
WHEN EXISTS(SELECT 1 FROM sources WHERE id=NEW.source_id AND kind='ad')
BEGIN UPDATE external_cache_state SET visible=0,valid=0 WHERE singleton=1 AND depends_on_directory=1 AND (visible=1 OR valid=1); END;
CREATE TRIGGER IF NOT EXISTS invalidate_external_on_ad_update AFTER UPDATE ON users
WHEN EXISTS(SELECT 1 FROM sources WHERE id=NEW.source_id AND kind='ad')
    OR EXISTS(SELECT 1 FROM external_cache_basis WHERE source_id=OLD.source_id)
BEGIN UPDATE external_cache_state SET visible=0,valid=0 WHERE singleton=1 AND depends_on_directory=1 AND (visible=1 OR valid=1); END;
CREATE TRIGGER IF NOT EXISTS invalidate_external_on_ad_delete AFTER DELETE ON users
WHEN EXISTS(SELECT 1 FROM sources WHERE id=OLD.source_id AND kind='ad')
    OR EXISTS(SELECT 1 FROM external_cache_basis WHERE source_id=OLD.source_id)
BEGIN UPDATE external_cache_state SET visible=0,valid=0 WHERE singleton=1 AND depends_on_directory=1 AND (visible=1 OR valid=1); END;
CREATE TRIGGER IF NOT EXISTS invalidate_external_cache_insert AFTER INSERT ON sync_meta
WHEN EXISTS(SELECT 1 FROM sources WHERE id=NEW.source_id AND kind='external')
BEGIN UPDATE external_cache_state SET visible=0,depends_on_directory=1,valid=0 WHERE singleton=1; END;
CREATE TRIGGER IF NOT EXISTS invalidate_external_cache_update
AFTER UPDATE OF last_count,last_sync_at ON sync_meta
WHEN EXISTS(SELECT 1 FROM sources WHERE id=NEW.source_id AND kind='external')
BEGIN UPDATE external_cache_state SET visible=0,depends_on_directory=1,valid=0 WHERE singleton=1; END;
-- Materialize only the verified source-ID list once per query, never all
-- contact rows. The source predicate below still checks exact owner tokens,
-- source kind, and external availability. Hidden rows cannot enter results.
CREATE VIEW IF NOT EXISTS visible_users_v2 AS
SELECT users.* FROM users WHERE users.source_id IN (SELECT id FROM visible_sources_v2);
-- Preserve the actual company variant supplied by each row. Legacy rows
-- without current proof fall back to the normalized organization key.
CREATE TABLE IF NOT EXISTS user_company_label (
    object_guid TEXT PRIMARY KEY REFERENCES users(object_guid) ON DELETE CASCADE,
    source_id INTEGER NOT NULL REFERENCES sources(id) ON DELETE CASCADE,
    org_id INTEGER NOT NULL REFERENCES orgs(id) ON DELETE CASCADE,
    name TEXT NOT NULL CHECK(length(name)>0)
);
CREATE INDEX IF NOT EXISTS idx_company_label_group
    ON user_company_label(org_id,source_id,name DESC);
CREATE TABLE IF NOT EXISTS org_source_label (
    org_id INTEGER NOT NULL REFERENCES orgs(id) ON DELETE CASCADE,
    source_id INTEGER NOT NULL REFERENCES sources(id) ON DELETE CASCADE,
    name TEXT NOT NULL,
    PRIMARY KEY(org_id,source_id)
);
CREATE TRIGGER IF NOT EXISTS validate_company_label_insert
BEFORE INSERT ON user_company_label
WHEN NOT EXISTS (SELECT 1 FROM users WHERE object_guid=NEW.object_guid
    AND source_id=NEW.source_id AND org_id=NEW.org_id)
BEGIN SELECT RAISE(ABORT,'invalid company label provenance'); END;
CREATE TRIGGER IF NOT EXISTS insert_company_label
AFTER INSERT ON user_company_label
BEGIN
    INSERT INTO org_source_label(org_id,source_id,name) VALUES(NEW.org_id,NEW.source_id,NEW.name)
    ON CONFLICT(org_id,source_id) DO UPDATE SET name=excluded.name
    WHERE excluded.name>org_source_label.name;
END;
CREATE TRIGGER IF NOT EXISTS delete_company_label
AFTER DELETE ON user_company_label
-- No recompute while the aggregate still has a matching actual raw row.
WHEN NOT EXISTS (SELECT 1 FROM org_source_label AS active
    WHERE active.org_id=OLD.org_id AND active.source_id=OLD.source_id
    AND EXISTS (SELECT 1 FROM user_company_label AS raw
        WHERE raw.org_id=active.org_id AND raw.source_id=active.source_id AND raw.name=active.name))
BEGIN
    DELETE FROM org_source_label WHERE org_id=OLD.org_id AND source_id=OLD.source_id AND name=OLD.name;
    INSERT OR IGNORE INTO org_source_label(org_id,source_id,name)
        SELECT raw.org_id,raw.source_id,raw.name FROM user_company_label AS raw
        JOIN sources ON sources.id=raw.source_id JOIN orgs ON orgs.id=raw.org_id
        WHERE raw.org_id=OLD.org_id AND raw.source_id=OLD.source_id ORDER BY raw.name DESC LIMIT 1;
END;
-- Older writers don't maintain provenance. Any row update invalidates the
-- old label; our writer inserts a fresh label only after the actual row.
CREATE TRIGGER IF NOT EXISTS invalidate_company_label_update
AFTER UPDATE ON users
BEGIN DELETE FROM user_company_label WHERE object_guid=OLD.object_guid; END;
CREATE VIEW IF NOT EXISTS visible_sources_v2 AS
SELECT sources.id FROM sources WHERE (sources.kind='external' AND EXISTS(SELECT 1 FROM external_cache_state WHERE singleton=1 AND visible=1)) OR (sources.kind='ad' AND EXISTS (
    SELECT 1 FROM ad_cache_owner AS owner
    JOIN ad_cache_visible AS visible ON visible.source_id=owner.source_id
    WHERE owner.source_id=sources.id AND visible.token=owner.token
));
-- A small indexed per-source aggregate avoids rescanning FTS or all contacts
-- for each result. Verify that the aggregate still has an actual raw label.
CREATE VIEW IF NOT EXISTS visible_orgs_v3 AS
SELECT orgs.id, orgs.name_key, COALESCE((
    SELECT MAX(label.name) FROM org_source_label AS label
    WHERE label.org_id=orgs.id AND label.source_id IN (SELECT id FROM visible_sources_v2) AND EXISTS (
        SELECT 1 FROM user_company_label AS raw
        WHERE raw.org_id=label.org_id AND raw.source_id=label.source_id AND raw.name=label.name
    )
), orgs.name_key) AS name
FROM orgs WHERE EXISTS (SELECT 1 FROM visible_users_v2 WHERE visible_users_v2.org_id=orgs.id);
";

fn ensure_cursor_schema(conn: &Connection) -> Result<(), AppError> {
    let tx = conn.unchecked_transaction()?;
    tx.execute_batch(CURSOR_SCHEMA)?;
    tx.execute_batch(OWNER_SCHEMA)?;
    // A malformed extension is an error, never a reason to drop the base cache.
    let _ = tx.prepare(
        "SELECT source_id,owner,identity,watermark,algorithm FROM ad_sync_state LIMIT 0",
    )?;
    let _ = tx.prepare("SELECT source_id,token,durable FROM ad_cache_owner LIMIT 0")?;
    let _ = tx.prepare("SELECT source_id,token FROM ad_cache_visible LIMIT 0")?;
    let _ = tx.prepare("SELECT object_guid FROM visible_users_v2 LIMIT 0")?;
    let _ = tx.prepare(
        "SELECT token,origin_scope,config_digest FROM external_annotation_sources LIMIT 0",
    )?;
    let _ = tx.prepare(
        "SELECT object_guid,source_id,row_token,row_digest FROM external_annotation_rows LIMIT 0",
    )?;
    let _ =
        tx.prepare("SELECT object_guid,source_id,org_id,name FROM user_company_label LIMIT 0")?;
    let _ = tx.prepare("SELECT org_id,source_id,name FROM org_source_label LIMIT 0")?;
    let _ = tx.prepare("SELECT id,name,name_key FROM visible_orgs_v3 LIMIT 0")?;
    tx.commit()?;
    Ok(())
}

/// Structural schema self-check: key columns of the current version.
///
/// A single `PRAGMA user_version` stamp is not a guarantee: the database could have been created
/// "mixed" build whose version number is already current, while individual
/// tables - still old (partially applied updates, manual edits).
/// Each probe is an empty `SELECT`: if a column is missing it fails at the stage
/// query preparation, and costs nothing on a healthy schema.
const STRUCTURE_PROBES: &[&str] = &[
    "SELECT last_usn FROM sync_meta LIMIT 0", // v5 delta sync
    "SELECT last_full_sync_at FROM sync_meta LIMIT 0",
    "SELECT kind FROM sources LIMIT 0", // v4 external sources
    "SELECT manager_guid FROM users LIMIT 0", // v3 manager link
    "SELECT photo FROM users LIMIT 0",  // v6 avatar blob
    "SELECT pager FROM users LIMIT 0",  // TrueConf ID
    "SELECT usn_changed FROM users LIMIT 0", // delta bookkeeping
    "SELECT updated_at FROM users LIMIT 0",
    "SELECT sort_key FROM users LIMIT 0",
    "SELECT object_guid FROM users_substr LIMIT 0", // v2 substring index
    "SELECT hay FROM users_substr LIMIT 0",
    "SELECT tokens FROM users_fts LIMIT 0", // full-text index
];

/// Whether the table structure matches the current schema version.
fn structure_matches(conn: &Connection) -> bool {
    STRUCTURE_PROBES
        .iter()
        .all(|probe| conn.prepare(probe).is_ok())
}

/// A malformed base is rebuildable only when every known data-bearing table
/// is demonstrably empty. Unrecognized or unreadable schema is not consent
/// to destroy an encrypted cache; errors preserve the original container.
fn base_demonstrably_empty(conn: &Connection) -> Result<bool, AppError> {
    let data_tables = [
        "sources",
        "users",
        "orgs",
        "departments",
        "locations",
        "sync_meta",
        "users_fts",
        "users_substr",
        "ad_sync_state",
        "ad_cache_owner",
        "ad_cache_visible",
        "user_company_label",
        "org_source_label",
        "external_cache_basis",
        "external_annotation_rows",
        "external_annotation_sources",
        "external_annotation_batch",
    ];
    // Unknown table names could carry data from another edition or repair.
    // FTS5 shadow tables are covered by probing their logical parent tables.
    let mut names = conn.prepare(
        "SELECT name FROM sqlite_master WHERE type='table' AND name NOT GLOB 'sqlite_*'",
    )?;
    for name in names.query_map([], |row| row.get::<_, String>(0))? {
        let name = name?;
        let known = data_tables.contains(&name.as_str())
            || name == "external_cache_state"
            || ["users_fts", "users_substr"].iter().any(|prefix| {
                name.strip_prefix(*prefix).is_some_and(|suffix| {
                    matches!(
                        suffix,
                        "_data" | "_idx" | "_content" | "_docsize" | "_config"
                    )
                })
            });
        if !known {
            return Ok(false);
        }
    }
    drop(names);
    for table in data_tables {
        let kind: Option<String> = conn
            .query_row(
                "SELECT type FROM sqlite_master WHERE name=?1",
                [table],
                |row| row.get(0),
            )
            .optional()?;
        if let Some(kind) = kind {
            if kind != "table" {
                return Ok(false);
            }
            // Names are compile-time fixed identifiers, never external input.
            if conn.query_row(
                &format!("SELECT EXISTS(SELECT 1 FROM {table})"),
                [],
                |row| row.get::<_, bool>(0),
            )? {
                return Ok(false);
            }
        }
    }
    let kind: Option<String> = conn
        .query_row(
            "SELECT type FROM sqlite_master WHERE name='external_cache_state'",
            [],
            |row| row.get(0),
        )
        .optional()?;
    if let Some(kind) = kind {
        if kind!="table" || conn.query_row("SELECT EXISTS(SELECT 1 FROM external_cache_state WHERE visible<>0 OR valid<>0 OR config_digest IS NOT NULL)",[],|row|row.get::<_,bool>(0))? { return Ok(false); }
    }
    Ok(true)
}

/// Healthy v6 bases receive additive ownership tables without removing rows.
/// Only demonstrably empty legacy or malformed bases can be rebuilt.
pub(super) fn ensure_schema(conn: &Connection) -> Result<(), AppError> {
    let version: i64 = conn.pragma_query_value(None, "user_version", |row| row.get(0))?;
    let structure_ok = version == SCHEMA_VERSION && structure_matches(conn);
    if structure_ok {
        return ensure_cursor_schema(conn);
    }
    if version > SCHEMA_VERSION || !base_demonstrably_empty(conn)? {
        return Err(AppError::Db(
            "Unrecognized or nonempty malformed cache; original data preserved".into(),
        ));
    }
    if version == SCHEMA_VERSION {
        warn!(
            target: "db",
            version,
            "структура кэша не соответствует версии схемы — кэш пересоздан"
        );
    } else if version != 0 {
        warn!(
            target: "db",
            from = version,
            to = SCHEMA_VERSION,
            "версия схемы кэша не совпадает с актуальной — кэш пересоздан"
        );
    }
    let tx = conn.unchecked_transaction()?;
    tx.execute_batch(
        "DROP TRIGGER IF EXISTS invalidate_ad_cursor_insert;
         DROP TRIGGER IF EXISTS invalidate_ad_cursor_update;
         DROP TRIGGER IF EXISTS invalidate_ad_cursor_delete;
         DROP TRIGGER IF EXISTS invalidate_ad_owner_insert;
         DROP TRIGGER IF EXISTS invalidate_ad_owner_update;
         DROP TRIGGER IF EXISTS invalidate_ad_owner_delete;
         DROP TRIGGER IF EXISTS retire_external_annotation_on_source_delete;
         DROP TRIGGER IF EXISTS retire_external_annotation_on_source_relabel;
         DROP TRIGGER IF EXISTS retire_external_annotation_on_insert;
         DROP TRIGGER IF EXISTS retire_external_annotation_on_update;
         DROP TRIGGER IF EXISTS retire_external_annotation_on_delete;
         DROP TRIGGER IF EXISTS retire_external_annotation_on_meta_insert;
         DROP TRIGGER IF EXISTS retire_external_annotation_on_meta_update;
         DROP TRIGGER IF EXISTS retire_external_annotation_on_meta_delete;
         DROP TRIGGER IF EXISTS invalidate_external_on_ad_insert;
         DROP TRIGGER IF EXISTS invalidate_external_on_ad_update;
         DROP TRIGGER IF EXISTS invalidate_external_on_ad_delete;
         DROP TRIGGER IF EXISTS invalidate_external_cache_insert;
         DROP TRIGGER IF EXISTS invalidate_external_cache_update;
         DROP TRIGGER IF EXISTS validate_company_label_insert;
         DROP TRIGGER IF EXISTS insert_company_label;
         DROP TRIGGER IF EXISTS delete_company_label;
         DROP TRIGGER IF EXISTS invalidate_company_label_update;
         DROP VIEW IF EXISTS visible_orgs_v3;
         DROP VIEW IF EXISTS visible_sources_v2;
         DROP VIEW IF EXISTS visible_users_v2;
         DROP VIEW IF EXISTS visible_orgs_v2;
         DROP VIEW IF EXISTS visible_sources;
         DROP VIEW IF EXISTS visible_orgs;
         DROP TABLE IF EXISTS user_company_label;
         DROP TABLE IF EXISTS org_source_label;
         DROP VIEW IF EXISTS visible_users;
         DROP TABLE IF EXISTS external_annotation_rows;
         DROP TABLE IF EXISTS external_annotation_sources;
         DROP TABLE IF EXISTS external_annotation_batch;
         DROP TABLE IF EXISTS external_cache_basis;
         DROP TABLE IF EXISTS external_cache_state;
         DROP TABLE IF EXISTS ad_cache_visible;
         DROP TABLE IF EXISTS ad_cache_owner;
         DROP TABLE IF EXISTS ad_sync_state;
         DROP TABLE IF EXISTS users_fts;
         DROP TABLE IF EXISTS users_substr;
         DROP TABLE IF EXISTS users;
         DROP TABLE IF EXISTS sync_meta;
         DROP TABLE IF EXISTS departments;
         DROP TABLE IF EXISTS locations;
         DROP TABLE IF EXISTS orgs;
         DROP TABLE IF EXISTS sources;",
    )?;
    tx.execute_batch(CREATE_SCHEMA)?;
    // Self-check after recreation: if the key columns are still missing,
    // means `CREATE_SCHEMA` itself is outdated in the build - report it explicitly, instead
    // so that sync does not later fail with "no such column".
    if !structure_matches(&tx) {
        return Err(AppError::Db(
            "самопроверка схемы после пересоздания не прошла".to_string(),
        ));
    }
    tx.pragma_update(None, "user_version", SCHEMA_VERSION)?;
    tx.commit()?;
    ensure_cursor_schema(conn)
}
