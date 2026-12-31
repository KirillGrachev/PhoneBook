//! Display ownership is separate from the process-local LDAP cursor.
//! A successful full selection may establish visibility. Delta writes need
//! the exact visible owner. Restore never trusts serialized visibility flags.

use rusqlite::{Connection, OptionalExtension, Transaction};
use std::sync::atomic::Ordering;

use super::Db;
use crate::error::AppError;
use crate::services::config::annotations::{valid_id, AnnotationOwner};
use std::collections::HashMap;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) struct DisplayOwner {
    pub(crate) token: [u8; 16],
    /// False for complete current-process selections without durable proof.
    pub(crate) durable: bool,
}

pub(super) fn reset_runtime_visibility(conn: &Connection) -> Result<(), AppError> {
    conn.execute("DELETE FROM ad_cache_visible", [])?;
    // Startup does not change the persisted derivation basis. Reauthorization
    // must compare all restored exact tokens before revealing filtered XML.
    conn.execute(
        "UPDATE external_cache_state SET visible=0 WHERE singleton=1 AND visible=1",
        [],
    )?;
    Ok(())
}

pub(super) fn external_visible(conn: &Connection) -> Result<bool, AppError> {
    Ok(conn.query_row(
        "SELECT visible FROM external_cache_state WHERE singleton=1",
        [],
        |row| row.get(0),
    )?)
}

/// Only caches whose filtering depended on AD are hidden. The original XML
/// can restore all external contacts after a verified refresh; if unavailable
/// the encrypted old subset is retained but not displayed.
pub(super) fn invalidate_external_suppression(conn: &Connection) -> Result<(), AppError> {
    conn.execute(
        "UPDATE external_cache_state SET visible=0,valid=0
        WHERE singleton=1 AND depends_on_directory=1 AND (visible=1 OR valid=1)",
        [],
    )?;
    Ok(())
}

pub(super) fn mark_external_visible(
    conn: &Connection,
    depends: bool,
    config_digest: Option<&[u8; 32]>,
) -> Result<(), AppError> {
    conn.execute("DELETE FROM external_cache_basis", [])?;
    if depends {
        conn.execute(
            "INSERT INTO external_cache_basis(source_id,token)
             SELECT owner.source_id,owner.token FROM ad_cache_owner AS owner
             JOIN ad_cache_visible AS visible ON visible.source_id=owner.source_id
             WHERE visible.token=owner.token",
            [],
        )?;
    }
    conn.execute("UPDATE external_cache_state SET visible=1,valid=1,depends_on_directory=?1,config_digest=?2 WHERE singleton=1",
        rusqlite::params![depends,config_digest.map(|value| &value[..])])?;
    Ok(())
}
pub(super) fn visible_owner(
    conn: &Connection,
    source_id: i64,
) -> Result<Option<DisplayOwner>, AppError> {
    let row: Option<(Vec<u8>, bool)> = conn
        .query_row(
            "SELECT owner.token, owner.durable FROM ad_cache_owner AS owner
         JOIN ad_cache_visible AS visible ON visible.source_id=owner.source_id
         WHERE owner.source_id=?1 AND visible.token=owner.token",
            [source_id],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()?;
    Ok(row.and_then(|(token, durable)| {
        Some(DisplayOwner {
            token: token.try_into().ok()?,
            durable,
        })
    }))
}

pub(super) fn persist_visible_owner(
    tx: &Transaction<'_>,
    source_id: i64,
    owner: DisplayOwner,
) -> Result<(), AppError> {
    // Metadata writes may have invalidated old ownership via a trigger.
    tx.execute(
        "INSERT INTO ad_cache_owner(source_id,token,durable) VALUES(?1,?2,?3)
         ON CONFLICT(source_id) DO UPDATE SET token=excluded.token,durable=excluded.durable",
        rusqlite::params![source_id, &owner.token[..], owner.durable],
    )?;
    tx.execute(
        "INSERT INTO ad_cache_visible(source_id,token) VALUES(?1,?2)
         ON CONFLICT(source_id) DO UPDATE SET token=excluded.token",
        rusqlite::params![source_id, &owner.token[..]],
    )?;
    Ok(())
}

impl Db {
    /// Resolve exact visible AD and external owners for supplied IDs. The
    /// caller holds the config lock, and the bounded indexed query never
    /// scans all 50k directory rows merely to resolve a favorite set.
    pub(crate) fn annotation_owners(
        &self,
        ids: &[&str],
    ) -> Result<HashMap<String, AnnotationOwner>, AppError> {
        const BATCH: usize = 400;
        if ids.len() > 10_000 || ids.iter().any(|id| !valid_id(id)) {
            return Err(AppError::Validation("Invalid annotation selection".into()));
        }
        let epoch = self.visibility_epoch()?;
        let conn = self.lock();
        let mut result = HashMap::new();
        for batch in ids.chunks(BATCH) {
            let placeholders = std::iter::repeat_n("?", batch.len())
                .collect::<Vec<_>>()
                .join(",");
            let sql = format!(
                "SELECT users.object_guid, owner.token
                 FROM users JOIN sources ON sources.id=users.source_id
                 JOIN ad_cache_owner AS owner ON owner.source_id=users.source_id
                 JOIN ad_cache_visible AS visible ON visible.source_id=users.source_id AND visible.token=owner.token
                 WHERE sources.kind='ad' AND users.object_guid IN ({placeholders})"
            );
            let mut statement = conn.prepare(&sql)?;
            let found = statement
                .query_map(rusqlite::params_from_iter(batch.iter().copied()), |row| {
                    Ok((row.get::<_, String>(0)?, row.get::<_, Vec<u8>>(1)?))
                })?;
            for row in found {
                let (id, token) = row?;
                let token: [u8; 16] = token
                    .try_into()
                    .map_err(|_| AppError::Validation("Directory ownership unavailable".into()))?;
                result.insert(id, AnnotationOwner::ad(&token));
            }
            if external_visible(&conn)? {
                let sql=format!(
                    "SELECT users.object_guid,proof.token,row_proof.row_token,row_proof.row_digest
                     FROM users JOIN sources ON sources.id=users.source_id
                     JOIN external_annotation_sources AS proof ON proof.source_id=users.source_id
                     JOIN external_annotation_rows AS row_proof ON row_proof.object_guid=users.object_guid AND row_proof.source_id=users.source_id
                     WHERE sources.kind='external' AND users.object_guid IN ({placeholders})"
                );
                let mut statement = conn.prepare(&sql)?;
                let found = statement.query_map(
                    rusqlite::params_from_iter(batch.iter().copied()),
                    |row| {
                        Ok((
                            row.get::<_, String>(0)?,
                            row.get::<_, Vec<u8>>(1)?,
                            row.get::<_, Vec<u8>>(2)?,
                            row.get::<_, Vec<u8>>(3)?,
                        ))
                    },
                )?;
                for row in found {
                    let (id, token, row_token, digest) = row?;
                    let token: [u8; 16] = token.try_into().map_err(|_| {
                        AppError::Validation("External annotation provenance unavailable".into())
                    })?;
                    let digest: [u8; 32] = digest.try_into().map_err(|_| {
                        AppError::Validation("External annotation provenance unavailable".into())
                    })?;
                    let row_token: [u8; 16] = row_token.try_into().map_err(|_| {
                        AppError::Validation("External annotation provenance unavailable".into())
                    })?;
                    result.insert(id, AnnotationOwner::external(&token, &row_token, &digest));
                }
            }
        }
        drop(conn);
        self.check_visibility_epoch(epoch)?;
        Ok(result)
    }

    /// Authorize an existing durable exact-owner image only after the caller
    /// verifies private ledger and current local authentication evidence.
    /// This does not create, refresh, or recover an owner.
    pub(crate) fn restore_display_owner(
        &self,
        source: &str,
        token: &[u8; 16],
    ) -> Result<bool, AppError> {
        self.visibility_epoch()?;
        let mut conn = self.lock();
        let tx = conn.transaction()?;
        let changed = tx.execute(
            "INSERT INTO ad_cache_visible(source_id, token)
             SELECT owner.source_id, owner.token FROM ad_cache_owner AS owner
             JOIN sources ON sources.id=owner.source_id
             WHERE sources.name=?1 AND sources.kind='ad' AND owner.durable=1 AND owner.token=?2
             ON CONFLICT(source_id) DO UPDATE SET token=excluded.token
             WHERE ad_cache_visible.token<>excluded.token",
            rusqlite::params![source, &token[..]],
        )?;
        let authorized: bool = tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM ad_cache_owner AS owner
             JOIN ad_cache_visible AS visible ON visible.source_id=owner.source_id
             JOIN sources ON sources.id=owner.source_id
             WHERE sources.name=?1 AND sources.kind='ad' AND owner.durable=1
               AND owner.token=?2 AND visible.token=owner.token)",
            rusqlite::params![source, &token[..]],
            |row| row.get(0),
        )?;
        if changed > 0 && external_visible(&tx)? {
            invalidate_external_suppression(&tx)?;
        }
        tx.commit()?;
        if changed > 0 {
            self.visibility_changed();
        }
        Ok(authorized)
    }
    /// The caller orders this before any owner-affecting mutation using the
    /// configuration lock. Old rows remain present, but not visible.
    pub(crate) fn hide_directory_source(&self, source: &str) -> Result<(), AppError> {
        self.hide_directory_sources(&[source])
    }

    /// Batch under CONFIG_CREDENTIAL_LOCK. On failure remain globally blocked
    /// until a deliberate all-source reset establishes a consistent boundary.
    pub(crate) fn hide_directory_sources(&self, sources: &[&str]) -> Result<(), AppError> {
        if sources.is_empty() {
            return Ok(());
        }
        if self.visibility_blocked.swap(true, Ordering::SeqCst) {
            return Err(AppError::Validation(
                "Directory ownership unavailable".into(),
            ));
        }
        self.visibility_changed();
        let mut conn = self.lock();
        let tx = conn.transaction()?;
        let mut removed = 0usize;
        for source in sources {
            removed += tx.execute(
                "DELETE FROM ad_cache_visible WHERE source_id IN
                 (SELECT id FROM sources WHERE name=?1 AND kind='ad')",
                [source],
            )?;
        }
        if removed > 0 {
            invalidate_external_suppression(&tx)?;
        }
        tx.commit()?;
        self.visibility_blocked.store(false, Ordering::SeqCst);
        self.visibility_changed();
        Ok(())
    }

    /// Explicit recovery from an ambiguous/failed visibility operation. Never
    /// re-enable an individual old owner as a side effect of clearing this
    /// flag. Only an independently verified later restore can reveal rows.
    pub(crate) fn hide_all_directory_sources(&self) -> Result<(), AppError> {
        self.visibility_blocked.store(true, Ordering::SeqCst);
        self.visibility_changed();
        let conn = self.lock();
        reset_runtime_visibility(&conn)?;
        conn.execute(
            "UPDATE external_cache_state SET visible=0,valid=0 WHERE singleton=1",
            [],
        )?;
        self.visibility_blocked.store(false, Ordering::SeqCst);
        self.visibility_changed();
        Ok(())
    }

    /// Startup-only reset before reading local proof. No persisted external
    /// basis is invalidated until exact restoration has been evaluated.
    pub(crate) fn reset_directory_visibility_for_startup(&self) -> Result<(), AppError> {
        self.visibility_blocked.store(true, Ordering::SeqCst);
        self.visibility_changed();
        let conn = self.lock();
        reset_runtime_visibility(&conn)?;
        self.visibility_blocked.store(false, Ordering::SeqCst);
        self.visibility_changed();
        Ok(())
    }

    pub(crate) fn restore_external_basis(
        &self,
        config_digest: &[u8; 32],
    ) -> Result<bool, AppError> {
        self.visibility_epoch()?;
        let conn = self.lock();
        let changed=conn.execute(
            "UPDATE external_cache_state SET visible=1
             WHERE singleton=1 AND visible=0 AND valid=1 AND config_digest=?1
             AND EXISTS (SELECT 1 FROM external_annotation_batch WHERE singleton=1)
             AND NOT EXISTS (SELECT 1 FROM sources s LEFT JOIN external_annotation_sources p ON p.source_id=s.id
                WHERE s.kind='external' AND (p.origin_scope IS NULL OR p.config_digest IS NULL OR p.config_digest<>?1))
             AND (depends_on_directory=0 OR (
             NOT EXISTS (SELECT 1 FROM ad_cache_owner AS owner JOIN ad_cache_visible AS visible ON visible.source_id=owner.source_id WHERE visible.token=owner.token AND owner.durable=0)
             AND NOT EXISTS (
                 SELECT source_id,token FROM external_cache_basis
                 EXCEPT SELECT owner.source_id,owner.token FROM ad_cache_owner AS owner
                    JOIN ad_cache_visible AS visible ON visible.source_id=owner.source_id
                    WHERE visible.token=owner.token
             ) AND NOT EXISTS (
                 SELECT owner.source_id,owner.token FROM ad_cache_owner AS owner
                    JOIN ad_cache_visible AS visible ON visible.source_id=owner.source_id
                    WHERE visible.token=owner.token
                 EXCEPT SELECT source_id,token FROM external_cache_basis
             )))",
             [&config_digest[..]],
        )?;
        if changed > 0 {
            self.visibility_changed();
        }
        Ok(changed > 0)
    }

    /// A change in the external suppression configuration invalidates an
    /// old filtered subset without deleting any external records.
    pub(crate) fn external_cache_pending(&self) -> Result<bool, AppError> {
        let conn = self.lock();
        Ok(conn.query_row(
            "SELECT EXISTS(SELECT 1 FROM external_cache_state
             WHERE singleton=1 AND visible=0)
             AND EXISTS(SELECT 1 FROM sources WHERE kind='external')",
            [],
            |row| row.get(0),
        )?)
    }

    /// Scope revocation applies to raw and filtered external data alike.
    /// Keep old rows encrypted; invalidate their authorization before a new
    /// config is published, even when the previous cache was already hidden.
    pub(crate) fn hide_external_cache(&self) -> Result<(), AppError> {
        let result = (|| {
            let conn = self.lock();
            let changed = conn.execute("UPDATE external_cache_state SET visible=0,valid=0 WHERE singleton=1 AND (visible=1 OR valid=1)", [])?;
            if changed > 0 {
                self.visibility_changed();
            }
            drop(conn);
            self.flush()
        })();
        if result.is_err() {
            self.visibility_blocked.store(true, Ordering::SeqCst);
            self.visibility_changed();
        }
        result
    }
    /// Permanently retire ownership metadata (not contacts) when observed
    /// authentication has changed. Flush establishes a second durable
    /// revocation boundary if the private ledger cannot be saved.
    pub(crate) fn retire_display_owner(&self, source: &str) -> Result<(), AppError> {
        self.hide_directory_source(source)?;
        let conn = self.lock();
        conn.execute(
            "DELETE FROM ad_cache_owner WHERE source_id IN
             (SELECT id FROM sources WHERE name=?1 AND kind='ad')",
            [source],
        )?;
        drop(conn);
        self.flush()
    }

    /// A scope mismatch after restart cannot establish any durable owner.
    /// Keep all encrypted contact rows, but persist retirement of their proofs.
    pub(crate) fn retire_all_display_owners(&self) -> Result<(), AppError> {
        self.hide_all_directory_sources()?;
        let conn = self.lock();
        conn.execute("DELETE FROM ad_cache_owner", [])?;
        drop(conn);
        self.flush()
    }

    pub(crate) fn current_display_owner(
        &self,
        source: &str,
    ) -> Result<Option<DisplayOwner>, AppError> {
        self.visibility_epoch()?;
        let conn = self.lock();
        let source_id: Option<i64> = conn
            .query_row(
                "SELECT id FROM sources WHERE name=?1 AND kind='ad'",
                [source],
                |row| row.get(0),
            )
            .optional()?;
        match source_id {
            Some(id) => visible_owner(&conn, id),
            None => Ok(None),
        }
    }
}

// This token is used only by the explicit old synthetic fixture helpers. Real
// LDAP selections must receive an owner from the verified evidence provider.
#[cfg(test)]
pub(super) const FIXTURE_OWNER: DisplayOwner = DisplayOwner {
    token: [0x55; 16],
    durable: false,
};
