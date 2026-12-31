//! Write operations: full replacement of a source cache and sync metadata.

use std::collections::{HashMap, HashSet};

use rusqlite::{Connection, OptionalExtension, Transaction};

use crate::error::AppError;
use crate::services::directory_cursor::{DirectoryCommit, DirectoryCursor};

use super::full_match::unchanged_full_rows;
use super::lookups::{resolve_lookup, resolve_org, source_kind, upsert_source};
use super::model::{OrgSyncMeta, UserRecord};
use super::ownership::{
    external_visible, invalidate_external_suppression, mark_external_visible,
    persist_visible_owner, visible_owner, DisplayOwner,
};
use super::{unix_now, Db, ExternalSnapshot};

impl Db {
    /// Fully replaces the AD source cache: upsert of received records,
    /// deletion of disappeared records, lookup cleanup, and `sync_meta` update -
    /// in one transaction.
    ///
    /// Retained for tests and single-org callers; the multi-org sync path
    /// uses [`replace_org_users_deferred`] instead.
    #[cfg(test)]
    pub fn replace_org_users(
        &self,
        source_org: &str,
        users: &[UserRecord],
    ) -> Result<usize, AppError> {
        self.replace_org_users_impl(
            source_org,
            users,
            true,
            None,
            Some(super::ownership::FIXTURE_OWNER),
        )
    }

    /// Same as [`replace_org_users`] but skips persisting the in-memory SQLite
    /// cache to the encrypted container. Intended for batch sync runs that
    /// persist once at the end of a multi-organization cycle.
    #[cfg(test)]
    pub(crate) fn replace_org_users_deferred(
        &self,
        source_org: &str,
        users: &[UserRecord],
    ) -> Result<usize, AppError> {
        self.replace_org_users_impl(
            source_org,
            users,
            false,
            None,
            Some(super::ownership::FIXTURE_OWNER),
        )
    }

    /// Applies the `uSNChanged` delta without removing disappeared records: deletions
    /// arrive only via a full selection (periodic or manual).
    ///
    /// Retained for tests and single-org callers; the multi-org sync path
    /// uses [`merge_org_users_deferred`] instead.
    #[cfg(test)]
    pub fn merge_org_users(
        &self,
        source_org: &str,
        users: &[UserRecord],
    ) -> Result<usize, AppError> {
        self.merge_org_users_impl(
            source_org,
            users,
            true,
            None,
            Some(super::ownership::FIXTURE_OWNER),
        )
    }

    /// Same as [`merge_org_users`] but skips persisting the in-memory SQLite
    /// cache to the encrypted container. Intended for batch sync runs that
    /// persist once at the end of a multi-organization cycle.
    #[cfg(test)]
    pub(crate) fn merge_org_users_deferred(
        &self,
        source_org: &str,
        users: &[UserRecord],
    ) -> Result<usize, AppError> {
        self.merge_org_users_impl(
            source_org,
            users,
            false,
            None,
            Some(super::ownership::FIXTURE_OWNER),
        )
    }

    /// Fully replaces the external phone file cache
    /// ([`crate::services::external`]): the same steps as for an AD source,
    /// plus deletion of the previous external source's records (the file header
    /// renamed, the file was replaced with another) - in one transaction.
    #[cfg(test)]
    pub fn replace_external_users(
        &self,
        organization: &str,
        users: &[UserRecord],
    ) -> Result<usize, AppError> {
        let mut conn = self.lock();
        let now = unix_now();
        let tx = conn.transaction()?;
        let was_visible = external_visible(&tx)?;
        {
            let source_id = upsert_source(&tx, organization, source_kind::EXTERNAL)?;
            insert_users(&tx, source_id, users, now, RowUpdateMode::FullSnapshot)?;
            delete_vanished(&tx, source_id)?;
            tx.execute(
                "DELETE FROM users WHERE source_id IN
                    (SELECT id FROM sources WHERE kind = ?1 AND id != ?2)",
                rusqlite::params![source_kind::EXTERNAL, source_id],
            )?;
            cleanup_orphans(&tx)?;
            upsert_sync_meta(&tx, source_id, users.len(), None, true)?;
        }
        mark_external_visible(&tx, false, None)?;
        tx.commit()?;
        if !was_visible {
            self.visibility_changed();
        } else {
            self.invalidate_search_cache();
        }
        conn.execute_batch("PRAGMA optimize;")?;
        drop(conn);
        self.flush()?;
        Ok(users.len())
    }

    /// Replaces all external phone book sources atomically. Every selected file
    /// is one source; sources that disappeared from the selection are removed.
    #[cfg(test)]
    pub fn replace_external_sources(
        &self,
        sources: &[(String, Vec<UserRecord>)],
    ) -> Result<usize, AppError> {
        self.replace_external_sources_checked(sources, self.external_snapshot()?, false, None)
            .map(|(count, _)| count)
    }

    #[cfg(test)]
    pub(crate) fn replace_external_sources_checked(
        &self,
        sources: &[(String, Vec<UserRecord>)],
        snapshot: ExternalSnapshot,
        depends_on_directory: bool,
        config_digest: Option<&[u8; 32]>,
    ) -> Result<(usize, u64), AppError> {
        self.replace_external_sources_with_provenance(
            sources,
            snapshot,
            depends_on_directory,
            config_digest,
            None,
        )
    }

    pub(crate) fn replace_external_sources_with_provenance(
        &self,
        sources: &[(String, Vec<UserRecord>)],
        snapshot: ExternalSnapshot,
        depends_on_directory: bool,
        config_digest: Option<&[u8; 32]>,
        origins: Option<&[Option<[u8; 32]>]>,
    ) -> Result<(usize, u64), AppError> {
        use super::external_annotations::{batch_digest, BatchPlan};
        let mut conn = self.lock();
        self.check_external_snapshot(snapshot)?;
        let now = unix_now();
        let tx = conn.transaction()?;
        let was_visible = external_visible(&tx)?;
        let previous = batch_digest(&tx)?;
        let plan = BatchPlan::prepare(&tx, sources, origins, config_digest)?;
        let mut total = 0usize;
        tx.execute(
            "DELETE FROM sources WHERE kind=?1",
            rusqlite::params![source_kind::EXTERNAL],
        )?;
        for (index, (organization, users)) in sources.iter().enumerate() {
            let source_id = upsert_source(&tx, organization, source_kind::EXTERNAL)?;
            insert_users(&tx, source_id, users, now, RowUpdateMode::FullSnapshot)?;
            upsert_sync_meta(&tx, source_id, users.len(), None, true)?;
            plan.install_source(&tx, index, source_id)?;
            total += users.len();
        }
        cleanup_orphans(&tx)?;
        mark_external_visible(&tx, depends_on_directory, config_digest)?;
        plan.install_batch(&tx)?;
        tx.commit()?;
        if !was_visible || previous != Some(plan.digest()) {
            self.visibility_changed();
        } else {
            self.invalidate_search_cache();
        }
        conn.execute_batch("PRAGMA optimize;")?;
        let epoch = self.visibility_epoch()?;
        drop(conn);
        self.flush()?;
        self.check_visibility_epoch(epoch)?;
        Ok((total, epoch))
    }

    #[cfg(test)]
    pub fn clear_external_users(&self) -> Result<usize, AppError> {
        self.clear_external_users_checked(self.external_snapshot()?)
            .map(|(count, _)| count)
    }

    #[cfg(test)]
    pub(crate) fn clear_external_users_checked(
        &self,
        snapshot: ExternalSnapshot,
    ) -> Result<(usize, u64), AppError> {
        let mut conn = self.lock();
        self.check_external_snapshot(snapshot)?;
        let tx = conn.transaction()?;
        let was_visible = external_visible(&tx)?;
        let removed = tx.execute(
            "DELETE FROM users WHERE source_id IN (SELECT id FROM sources WHERE kind=?1)",
            rusqlite::params![source_kind::EXTERNAL],
        )?;
        cleanup_orphans(&tx)?;
        tx.execute(
            "DELETE FROM sources WHERE kind=?1",
            rusqlite::params![source_kind::EXTERNAL],
        )?;
        let had_provenance = tx.execute("DELETE FROM external_annotation_sources", [])? > 0;
        tx.execute("DELETE FROM external_annotation_batch", [])?;
        mark_external_visible(&tx, false, None)?;
        tx.commit()?;
        if !was_visible || removed > 0 || had_provenance {
            self.visibility_changed();
        } else {
            self.invalidate_search_cache();
        }
        let epoch = self.visibility_epoch()?;
        drop(conn);
        // Persist the cleared derivation basis even if there were zero rows.
        self.flush()?;
        self.check_visibility_epoch(epoch)?;
        Ok((removed, epoch))
    }
    #[cfg(test)]
    pub fn set_sync_error(&self, organization: &str, message: &str) -> Result<(), AppError> {
        self.set_sync_error_deferred(organization, message)?;
        self.flush()
    }

    /// The caller can flush after releasing the configuration commit guard.
    pub(crate) fn set_sync_error_deferred(
        &self,
        organization: &str,
        message: &str,
    ) -> Result<(), AppError> {
        let conn = self.lock();
        // The source is created even on a failed first sync —
        // the error must be visible in settings.
        let source_id = upsert_source(&conn, organization, source_kind::AD)?;
        conn.execute(
            "INSERT INTO sync_meta (source_id, last_sync_at, last_count, last_error)
             VALUES (?1, NULL, NULL, ?2)
             ON CONFLICT(source_id) DO UPDATE SET last_error = excluded.last_error",
            rusqlite::params![source_id, sanitize_sync_error(message)],
        )?;
        Ok(())
    }

    pub fn sync_meta(&self) -> Result<Vec<OrgSyncMeta>, AppError> {
        self.sync_metadata(false)
    }

    pub(crate) fn visible_sync_meta(&self) -> Result<Vec<OrgSyncMeta>, AppError> {
        let epoch = self.visibility_epoch()?;
        let metas = self.sync_metadata(true)?;
        self.check_visibility_epoch(epoch)?;
        Ok(metas)
    }

    fn sync_metadata(&self, visible_only: bool) -> Result<Vec<OrgSyncMeta>, AppError> {
        let conn = self.lock();
        let visibility = if visible_only {
            "JOIN visible_sources_v2 ON visible_sources_v2.id=sources.id"
        } else {
            ""
        };
        let mut stmt=conn.prepare(&format!(
            "SELECT sources.name, sync_meta.last_sync_at, sync_meta.last_count, sync_meta.last_error,
                    sync_meta.last_usn, sync_meta.last_full_sync_at
             FROM sync_meta JOIN sources ON sources.id=sync_meta.source_id
             {visibility} ORDER BY sources.name"
        ))?;
        let rows = stmt.query_map([], |row| {
            Ok(OrgSyncMeta {
                organization: row.get(0)?,
                last_sync_at: row.get(1)?,
                last_count: row.get(2)?,
                last_error: row.get(3)?,
                last_usn: row.get(4)?,
                last_full_sync_at: row.get(5)?,
            })
        })?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row?);
        }
        Ok(out)
    }

    /// Only v2 cursors are eligible. The legacy numeric field is intentionally
    /// ignored even if it contains a plausible value.
    pub(crate) fn directory_cursor(
        &self,
        source_org: &str,
    ) -> Result<Option<DirectoryCursor>, AppError> {
        let conn = self.lock();
        read_directory_cursor(&conn, source_org)
    }

    /// The caller has completed and verified the entire LDAP selection and
    /// holds the existing current-config commit guard. Rows and cursor share
    /// one SQLite transaction; stale deltas fail before changing any row.
    #[cfg(test)]
    pub(crate) fn apply_directory_selection_deferred(
        &self,
        source_org: &str,
        users: &[UserRecord],
        selection: &DirectoryCommit,
    ) -> Result<usize, AppError> {
        self.apply_owned_directory_selection_deferred(
            source_org,
            users,
            selection,
            super::ownership::FIXTURE_OWNER,
        )
    }

    /// The production path cannot commit directory rows without an explicit
    /// display owner established by the current local/online evidence guard.
    pub(crate) fn apply_owned_directory_selection_deferred(
        &self,
        source_org: &str,
        users: &[UserRecord],
        selection: &DirectoryCommit,
        owner: DisplayOwner,
    ) -> Result<usize, AppError> {
        if selection.full() {
            self.replace_org_users_impl(source_org, users, false, Some(selection), Some(owner))
        } else {
            self.merge_org_users_impl(source_org, users, false, Some(selection), Some(owner))
        }
    }
    // ---- private helpers ----------------------------------------------------

    fn replace_org_users_impl(
        &self,
        source_org: &str,
        users: &[UserRecord],
        flush: bool,
        selection: Option<&DirectoryCommit>,
        owner: Option<DisplayOwner>,
    ) -> Result<usize, AppError> {
        let mut conn = self.lock();
        let now = unix_now();
        let tx = conn.transaction()?;
        let external_before = external_visible(&tx)?;
        let mut visibility_changed = {
            let source_id = upsert_source(&tx, source_org, source_kind::AD)?;
            let prior_owner = visible_owner(&tx, source_id)?;
            let changed = insert_users(&tx, source_id, users, now, RowUpdateMode::FullSnapshot)?;
            let removed = delete_vanished(&tx, source_id)?;
            cleanup_orphans(&tx)?;
            let legacy_usn = if selection.is_none() {
                max_usn(users)
            } else {
                None
            };
            upsert_sync_meta(&tx, source_id, users.len(), legacy_usn, true)?;
            if let Some(selection) = selection {
                persist_directory_cursor(&tx, source_id, selection.next.as_ref())?;
            }
            if let Some(owner) = owner {
                persist_visible_owner(&tx, source_id, owner)?;
            }
            prior_owner != owner || changed || removed > 0
        };
        if visibility_changed {
            invalidate_external_suppression(&tx)?;
        }
        visibility_changed |= external_before && !external_visible(&tx)?;
        tx.commit()?;
        if visibility_changed {
            self.visibility_changed();
        } else {
            self.invalidate_search_cache();
        }
        conn.execute_batch("PRAGMA optimize;")?;
        drop(conn);
        if flush {
            // The cache changed — the container on disk must stay current.
            self.flush()?;
        }
        Ok(users.len())
    }

    fn merge_org_users_impl(
        &self,
        source_org: &str,
        users: &[UserRecord],
        flush: bool,
        selection: Option<&DirectoryCommit>,
        owner: Option<DisplayOwner>,
    ) -> Result<usize, AppError> {
        let mut conn = self.lock();
        let now = unix_now();
        let tx = conn.transaction()?;
        let external_before = external_visible(&tx)?;
        let (total, changed) = {
            let source_id = upsert_source(&tx, source_org, source_kind::AD)?;
            if let Some(selection) = selection {
                if owner.is_none() || visible_owner(&tx, source_id)? != owner {
                    return Err(AppError::LdapProtocol(
                        "LDAP directory display owner changed before commit".into(),
                    ));
                }
                let current = read_directory_cursor(&tx, source_org)?;
                if current.as_ref() != selection.prior.as_ref()
                    || !selection
                        .prior
                        .as_ref()
                        .zip(selection.next.as_ref())
                        .is_some_and(|(prior, next)| {
                            prior.owner == next.owner
                                && prior.identity == next.identity
                                && next.watermark >= prior.watermark
                                && selection.since().is_some()
                        })
                {
                    return Err(AppError::LdapProtocol(
                        "LDAP directory cursor changed before commit".into(),
                    ));
                }
            }
            let changed = insert_users(&tx, source_id, users, now, RowUpdateMode::Delta)?;
            let total: i64 = tx.query_row(
                "SELECT COUNT(*) FROM users WHERE source_id = ?1",
                [source_id],
                |row| row.get(0),
            )?;
            let legacy_usn = if selection.is_none() {
                max_usn(users)
            } else {
                None
            };
            upsert_sync_meta(&tx, source_id, total as usize, legacy_usn, false)?;
            if let Some(selection) = selection {
                persist_directory_cursor(&tx, source_id, selection.next.as_ref())?;
            }
            if let Some(owner) = owner {
                persist_visible_owner(&tx, source_id, owner)?;
            }
            (total as usize, changed)
        };
        let external_hidden = external_before && !external_visible(&tx)?;
        tx.commit()?;
        if changed || external_hidden {
            self.visibility_changed();
        } else {
            self.invalidate_search_cache();
        }
        drop(conn);
        if flush {
            self.flush()?;
        }
        Ok(total)
    }
}

fn read_directory_cursor(
    conn: &Connection,
    source_org: &str,
) -> Result<Option<DirectoryCursor>, AppError> {
    let row: Option<(Vec<u8>, Vec<u8>, i64)> = conn
        .query_row(
            "SELECT ad_sync_state.owner,ad_sync_state.identity,ad_sync_state.watermark
         FROM ad_sync_state JOIN sync_meta USING(source_id)
         JOIN sources ON sources.id=ad_sync_state.source_id
         WHERE sources.name=?1 AND sources.kind='ad' AND sync_meta.last_usn IS NULL
           AND ad_sync_state.algorithm=2",
            [source_org],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )
        .optional()?;
    Ok(row.and_then(|(owner, identity, watermark)| {
        (watermark >= 0).then_some(DirectoryCursor {
            owner: owner.try_into().ok()?,
            identity: identity.try_into().ok()?,
            watermark,
        })
    }))
}

fn persist_directory_cursor(
    tx: &Transaction<'_>,
    source_id: i64,
    cursor: Option<&DirectoryCursor>,
) -> Result<(), AppError> {
    // The trigger removes any prior v2 state. Keep the legacy field NULL so
    // a downgraded binary cannot consume the new algorithm's watermark.
    tx.execute(
        "UPDATE sync_meta SET last_usn=NULL WHERE source_id=?1",
        [source_id],
    )?;
    if let Some(cursor) = cursor {
        tx.execute(
            "INSERT INTO ad_sync_state(source_id,owner,identity,watermark,algorithm)
             VALUES (?1,?2,?3,?4,2)",
            rusqlite::params![
                source_id,
                cursor.owner.as_slice(),
                cursor.identity.as_slice(),
                cursor.watermark
            ],
        )?;
    }
    Ok(())
}

const INSERT_CHUNK_SIZE: usize = 2000;

#[derive(Clone, Copy, PartialEq, Eq)]
enum RowUpdateMode {
    FullSnapshot,
    Delta,
}

/// Inserts source records together with search indexes (FTS and trigram).
/// Only a delta can use the existing `uSNChanged` equality shortcut.
/// Full selections require exact stored content and search indexes to match,
/// since a different controller can assign the same USN to different data.
///
/// Lookup values are resolved to ids once per unique value:
/// thousands of employees in one department do not hammer the database.
///
/// Huge batches are processed in chunks: only the chunk's GUIDs go into
/// the temp tables, so peak memory stays bounded regardless of batch size.
fn insert_users(
    tx: &Transaction<'_>,
    source_id: i64,
    users: &[UserRecord],
    now: i64,
    mode: RowUpdateMode,
) -> Result<bool, AppError> {
    tx.execute_batch(
        "CREATE TEMP TABLE IF NOT EXISTS seen_guids (object_guid TEXT PRIMARY KEY);
         CREATE TEMP TABLE IF NOT EXISTS chunk_guids (object_guid TEXT PRIMARY KEY);
         CREATE TEMP TABLE IF NOT EXISTS chunk_changed (object_guid TEXT PRIMARY KEY);
         DELETE FROM seen_guids;",
    )?;

    // Build the already-required seen set once. The existing source index
    // proves there are no other actual source IDs in the common single-source
    // case; no source metadata or visibility assertion is trusted here.
    {
        let mut insert_seen =
            tx.prepare("INSERT OR IGNORE INTO seen_guids (object_guid) VALUES (?1)")?;
        for user in users {
            insert_seen.execute(rusqlite::params![user.object_guid])?;
        }
    }
    let has_other_source: bool = tx.query_row(
        "SELECT EXISTS(SELECT 1 FROM users WHERE source_id < ?1)
             OR EXISTS(SELECT 1 FROM users WHERE source_id > ?1)
             OR EXISTS(SELECT 1 FROM users WHERE source_id IS NULL)",
        [source_id],
        |row| row.get(0),
    )?;
    if has_other_source && tx.query_row(
        "SELECT EXISTS(SELECT 1 FROM seen_guids c CROSS JOIN users u ON u.object_guid=c.object_guid WHERE u.source_id IS NOT ?1)",
        [source_id], |row| row.get::<_,bool>(0),
    )? {
        return Err(AppError::Validation("Contact identifier belongs to another source".into()));
    }
    let mut insert_chunk_guid =
        tx.prepare("INSERT OR IGNORE INTO chunk_guids (object_guid) VALUES (?1)")?;
    let mut insert_chunk_changed =
        tx.prepare("INSERT OR IGNORE INTO chunk_changed (object_guid) VALUES (?1)")?;
    let mut select_existing = tx.prepare(
        "SELECT u.object_guid, u.usn_changed FROM users u
         JOIN chunk_guids c ON c.object_guid = u.object_guid
         WHERE u.source_id = ?1",
    )?;
    let mut delete_chunk_fts = tx.prepare(
        "DELETE FROM users_fts WHERE object_guid IN (SELECT object_guid FROM chunk_changed)",
    )?;
    let mut delete_chunk_substr = tx.prepare(
        "DELETE FROM users_substr WHERE object_guid IN (SELECT object_guid FROM chunk_changed)",
    )?;
    let mut insert_user = tx.prepare(
        "INSERT OR REPLACE INTO users (
            object_guid, source_id, org_id, department_id, location_id,
            sam_account_name, first_name, last_name, middle_name,
            display_name, sort_key, title, email,
            ip_phone, phone_external, phone_mobile, pager, manager, manager_guid,
            usn_changed, updated_at, photo
         ) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,?16,?17,?18,?19,?20,?21,?22)",
    )?;
    let mut insert_company_label = tx.prepare(
        "INSERT INTO user_company_label(object_guid,source_id,org_id,name) VALUES(?1,?2,?3,?4)",
    )?;
    let mut insert_substr =
        tx.prepare("INSERT INTO users_substr (object_guid, hay, phones) VALUES (?1, ?2, ?3)")?;
    let mut insert_fts = tx.prepare(
        "INSERT INTO users_fts (object_guid, display_name, department, company, title, email, tokens)
         VALUES (?1,?2,?3,?4,?5,?6,?7)",
    )?;

    let mut org_cache = HashMap::new();
    let mut department_cache = HashMap::new();
    let mut location_cache = HashMap::new();
    let unchanged_full = if mode == RowUpdateMode::FullSnapshot {
        unchanged_full_rows(tx, source_id, users)?
    } else {
        HashSet::new()
    };

    let mut any_changed = false;
    for chunk in users.chunks(INSERT_CHUNK_SIZE) {
        tx.execute("DELETE FROM chunk_guids", [])?;
        tx.execute("DELETE FROM chunk_changed", [])?;
        if mode == RowUpdateMode::Delta {
            for user in chunk {
                insert_chunk_guid.execute(rusqlite::params![user.object_guid])?;
            }
        }
        let mut existing: HashMap<String, Option<i64>> = HashMap::new();
        if mode == RowUpdateMode::Delta {
            let rows =
                select_existing.query_map([source_id], |row| Ok((row.get(0)?, row.get(1)?)))?;
            for row in rows {
                let (guid, usn) = row?;
                existing.insert(guid, usn);
            }
        }
        let mut changed: HashSet<&str> = HashSet::new();
        for user in chunk {
            let unchanged = match mode {
                RowUpdateMode::FullSnapshot => unchanged_full.contains(user.object_guid.as_str()),
                RowUpdateMode::Delta => matches!(
                    (existing.get(user.object_guid.as_str()), user.usn_changed),
                    (Some(Some(previous)), Some(next)) if *previous == next
                ),
            };
            if !unchanged {
                any_changed = true;
                changed.insert(user.object_guid.as_str());
                insert_chunk_changed.execute(rusqlite::params![user.object_guid])?;
            }
        }
        delete_chunk_fts.execute([])?;
        delete_chunk_substr.execute([])?;

        for user in chunk {
            if !changed.contains(user.object_guid.as_str()) {
                continue;
            }
            let org_id = resolve_org(tx, &mut org_cache, user.company.as_deref())?;
            let department_id = resolve_lookup(
                tx,
                &mut department_cache,
                "departments",
                user.department.as_deref(),
            )?;
            let location_id =
                resolve_lookup(tx, &mut location_cache, "locations", user.office.as_deref())?;

            insert_user.execute(rusqlite::params![
                user.object_guid,
                source_id,
                org_id,
                department_id,
                location_id,
                user.sam_account_name,
                user.first_name,
                user.last_name,
                user.middle_name,
                user.display_name,
                user.sort_key,
                user.title,
                user.email,
                user.ip_phone,
                user.phone_external,
                user.phone_mobile,
                user.pager,
                user.manager,
                user.manager_guid,
                user.usn_changed,
                now,
                user.photo,
            ])?;
            if let (Some(org_id), Some(name)) = (
                org_id,
                user.company
                    .as_deref()
                    .map(str::trim)
                    .filter(|name| !name.is_empty()),
            ) {
                insert_company_label.execute(rusqlite::params![
                    user.object_guid,
                    source_id,
                    org_id,
                    name
                ])?;
            }
            let (hay, phones) = substr_columns(user);
            insert_substr.execute(rusqlite::params![user.object_guid, hay, phones])?;
            insert_fts.execute(rusqlite::params![
                user.object_guid,
                user.display_name,
                user.department,
                user.company,
                user.title,
                user.email,
                user.tokens,
            ])?;
        }
    }
    Ok(any_changed)
}

/// Deletes employees that disappeared from this source's catalog.
fn delete_vanished(tx: &Transaction<'_>, source_id: i64) -> Result<usize, AppError> {
    Ok(tx.execute(
        "DELETE FROM users WHERE source_id = ?1 AND object_guid NOT IN (SELECT object_guid FROM seen_guids)",
        rusqlite::params![source_id],
    )?)
}

/// Cleanup of orphaned search index rows and lookup values,
/// that no one references anymore (the department was disbanded, the organization
/// disappeared from AD, the external file is disabled).
fn cleanup_orphans(tx: &Transaction<'_>) -> Result<(), AppError> {
    tx.execute(
        "DELETE FROM users_fts WHERE object_guid NOT IN (SELECT object_guid FROM users)",
        [],
    )?;
    tx.execute(
        "DELETE FROM users_substr WHERE object_guid NOT IN (SELECT object_guid FROM users)",
        [],
    )?;
    tx.execute_batch(
        "DELETE FROM departments WHERE id NOT IN
            (SELECT department_id FROM users WHERE department_id IS NOT NULL);
         DELETE FROM locations WHERE id NOT IN
            (SELECT location_id FROM users WHERE location_id IS NOT NULL);
         DELETE FROM orgs WHERE id NOT IN
            (SELECT org_id FROM users WHERE org_id IS NOT NULL);",
    )?;
    Ok(())
}

/// Successful source sync metadata: time and number of received records,
/// the previous error is reset.
fn max_usn(users: &[UserRecord]) -> Option<i64> {
    users.iter().filter_map(|user| user.usn_changed).max()
}

fn upsert_sync_meta(
    tx: &Transaction<'_>,
    source_id: i64,
    count: usize,
    last_usn: Option<i64>,
    full: bool,
) -> Result<(), AppError> {
    let now = unix_now();
    let full_at = full.then_some(now);
    tx.execute(
        "INSERT INTO sync_meta
            (source_id, last_sync_at, last_count, last_error, last_usn, last_full_sync_at)
         VALUES (?1, ?2, ?3, NULL, ?4, ?5)
         ON CONFLICT(source_id) DO UPDATE SET
            last_sync_at      = excluded.last_sync_at,
            last_count        = excluded.last_count,
            last_error        = NULL,
            last_usn          = CASE WHEN ?6 THEN excluded.last_usn
                                     ELSE COALESCE(excluded.last_usn, sync_meta.last_usn) END,
            last_full_sync_at = COALESCE(excluded.last_full_sync_at, sync_meta.last_full_sync_at)",
        rusqlite::params![source_id, now, count as i64, last_usn, full_at, full],
    )?;
    Ok(())
}

/// Trigram index columns: hay - text fields in lowercase
/// (Unicode folding on the Rust side); phones - only phone digits,
/// so tails are found regardless of formatting.
pub(super) fn substr_columns(user: &UserRecord) -> (String, String) {
    let hay = [
        user.display_name.as_str(),
        user.email.as_deref().unwrap_or_default(),
        user.department.as_deref().unwrap_or_default(),
        user.company.as_deref().unwrap_or_default(),
        user.office.as_deref().unwrap_or_default(),
        user.title.as_deref().unwrap_or_default(),
        user.sam_account_name.as_deref().unwrap_or_default(),
    ]
    .join(" ")
    .to_lowercase();
    let phones = [
        user.ip_phone.as_deref(),
        user.phone_external.as_deref(),
        user.phone_mobile.as_deref(),
    ]
    .iter()
    .flatten()
    .map(|phone| {
        phone
            .chars()
            .filter(|c| c.is_ascii_digit())
            .collect::<String>()
    })
    .collect::<Vec<_>>()
    .join(" ");
    (hay, phones)
}

/// Maximum number of characters kept in `sync_meta.last_error`.
const SYNC_ERROR_MAX_LEN: usize = 256;

/// Sanitizes a sync error before it is stored in `sync_meta.last_error`.
///
/// The text is diagnostic only - the UI localizes errors via the error code -
/// so it must not carry credentials. Tokens that contain `@` (e-mail addresses,
/// principal names and similar identity strings) are replaced with a placeholder;
/// every other token, separator and hostname is kept verbatim. Control characters
/// are collapsed to a single space, and the result is truncated to
/// [`SYNC_ERROR_MAX_LEN`] characters so a pathological message cannot bloat the
/// database.
fn sanitize_sync_error(message: &str) -> String {
    let mut out = String::with_capacity(message.len());
    let mut token = String::new();
    let mut has_email = false;

    for ch in message.chars() {
        let is_token_char = ch.is_alphanumeric() || matches!(ch, '.' | '_' | '%' | '+' | '-' | '@');
        if is_token_char {
            if ch == '@' {
                has_email = true;
            }
            token.push(ch);
        } else {
            if !token.is_empty() {
                if has_email {
                    out.push_str("[скрыто]");
                } else {
                    out.push_str(&token);
                }
                token.clear();
                has_email = false;
            }
            out.push(if ch.is_control() { ' ' } else { ch });
        }
    }
    if !token.is_empty() {
        if has_email {
            out.push_str("[скрыто]");
        } else {
            out.push_str(&token);
        }
    }

    if out.chars().count() <= SYNC_ERROR_MAX_LEN {
        return out;
    }
    let truncated: String = out.chars().take(SYNC_ERROR_MAX_LEN).collect();
    format!("{truncated}…")
}
