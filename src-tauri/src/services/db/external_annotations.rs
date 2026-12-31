//! Exact, private provenance for contacts imported from external files.
//! The plan is computed from a complete parsed batch before replacing any
//! source. An unavailable path proof never grants persistent continuity.
use std::collections::{BTreeMap, HashSet};
use std::sync::atomic::Ordering;

use getrandom::getrandom;
use rusqlite::{Connection, OptionalExtension, Transaction};
use sha2::{Digest, Sha256};

use super::{Db, UserRecord};
use crate::error::AppError;

fn unavailable() -> AppError {
    AppError::Validation("External contact annotation provenance unavailable".into())
}

fn append(hash: &mut Sha256, value: &[u8]) {
    hash.update((value.len() as u64).to_le_bytes());
    hash.update(value);
}

/// Exact normalized input, not the public FNV GUID. Distinguishes None
/// from an empty string and all field boundaries; no unkeyed credential
/// hashes or path strings are stored or logged.
pub(super) fn row_digest(user: &UserRecord) -> [u8; 32] {
    let mut hash = Sha256::new();
    hash.update(b"phonebook/external-annotation-row/v1\0");
    for value in [
        Some(user.object_guid.as_str()),
        Some(user.display_name.as_str()),
        user.sam_account_name.as_deref(),
        user.first_name.as_deref(),
        user.last_name.as_deref(),
        user.middle_name.as_deref(),
        user.title.as_deref(),
        user.department.as_deref(),
        user.company.as_deref(),
        user.office.as_deref(),
        user.email.as_deref(),
        user.ip_phone.as_deref(),
        user.phone_external.as_deref(),
        user.phone_mobile.as_deref(),
        user.manager.as_deref(),
        user.manager_guid.as_deref(),
        user.pager.as_deref(),
    ] {
        match value {
            Some(value) => {
                hash.update([1]);
                append(&mut hash, value.as_bytes());
            }
            None => hash.update([0]),
        }
    }
    // External production rows never have photos or USNs. Cover these
    // columns too, so future writers cannot accidentally omit them.
    match user.usn_changed {
        Some(usn) => {
            hash.update([1]);
            hash.update(usn.to_le_bytes());
        }
        None => hash.update([0]),
    }
    match user.photo.as_deref() {
        Some(photo) => {
            hash.update([1]);
            append(&mut hash, photo);
        }
        None => hash.update([0]),
    }
    hash.finalize().into()
}

struct SourcePlan<'a> {
    token: [u8; 16],
    scope: Option<[u8; 32]>,
    rows: BTreeMap<&'a str, ([u8; 32], [u8; 16])>,
}

pub(super) struct BatchPlan<'a> {
    sources: Vec<SourcePlan<'a>>,
    config: Option<[u8; 32]>,
    digest: [u8; 32],
}

fn previous_token(
    conn: &Connection,
    scope: &[u8; 32],
    config: &[u8; 32],
) -> Result<Option<[u8; 16]>, AppError> {
    let value: Option<Vec<u8>> = conn.query_row(
        "SELECT token FROM external_annotation_sources WHERE origin_scope=?1 AND config_digest=?2",
        rusqlite::params![scope.as_slice(),config.as_slice()], |row| row.get(0)
    ).optional()?;
    value
        .map(|token| token.try_into().map_err(|_| unavailable()))
        .transpose()
}

fn new_token() -> Result<[u8; 16], AppError> {
    let mut token = [0; 16];
    getrandom(&mut token).map_err(|_| unavailable())?;
    Ok(token)
}

impl<'a> BatchPlan<'a> {
    pub(super) fn prepare(
        conn: &Connection,
        sources: &'a [(String, Vec<UserRecord>)],
        origins: Option<&[Option<[u8; 32]>]>,
        config: Option<&[u8; 32]>,
    ) -> Result<Self, AppError> {
        if origins.is_some_and(|origins| origins.len() != sources.len()) {
            return Err(unavailable());
        }
        let mut ad_collision=conn.prepare(
            "SELECT EXISTS(SELECT 1 FROM users JOIN sources ON sources.id=users.source_id WHERE object_guid=?1 AND sources.kind='ad')")?;
        let mut previous_row=conn.prepare(
            "SELECT row_proof.row_token FROM external_annotation_rows AS row_proof
             JOIN external_annotation_sources AS source_proof ON source_proof.source_id=row_proof.source_id
             WHERE source_proof.token=?1 AND row_proof.object_guid=?2 AND row_proof.row_digest=?3")?;
        let mut global_ids = HashSet::new();
        let mut global_scopes = HashSet::new();
        let mut plans = Vec::with_capacity(sources.len());
        // All new row instances in a batch can share one random nonce:
        // their exact row digests already include distinct GUIDs. This avoids
        // a system CSPRNG call for every row in a large XML phonebook.
        let batch_nonce = new_token()?;
        let mut digest = Sha256::new();
        digest.update(b"phonebook/external-annotation-batch/v1\0");
        digest.update((sources.len() as u64).to_le_bytes());
        for (index, (name, users)) in sources.iter().enumerate() {
            let scope = origins
                .and_then(|origins| origins[index])
                .filter(|_| config.is_some());
            if let Some(scope) = scope {
                if !global_scopes.insert(scope) {
                    return Err(unavailable());
                }
            }
            let previous = match (scope.as_ref(), config) {
                (Some(scope), Some(config)) => previous_token(conn, scope, config)?,
                _ => None,
            };
            let token = match previous {
                Some(token) => token,
                None => new_token()?,
            };
            let mut rows: BTreeMap<&str, ([u8; 32], [u8; 16])> = BTreeMap::new();
            for user in users {
                let key = user.object_guid.as_str();
                let row = row_digest(user);
                if let Some(previous) = rows.get(key) {
                    if previous.0 != row {
                        return Err(unavailable());
                    }
                } else {
                    if !global_ids.insert(key) {
                        return Err(unavailable());
                    }
                    // External GUIDs cannot supersede a currently cached AD row.
                    let ad: bool = ad_collision.query_row([key], |r| r.get(0))?;
                    if ad {
                        return Err(unavailable());
                    }
                    // Even exact A -> B -> A field transitions cannot revive
                    // retired annotations. Reuse only the immediately prior row proof.
                    let old: Option<Vec<u8>> = previous_row
                        .query_row(
                            rusqlite::params![token.as_slice(), key, row.as_slice()],
                            |r| r.get(0),
                        )
                        .optional()?;
                    let row_token = match old {
                        Some(token) => token.try_into().map_err(|_| unavailable())?,
                        None => batch_nonce,
                    };
                    rows.insert(key, (row, row_token));
                }
            }
            append(&mut digest, name.as_bytes());
            digest.update(token);
            digest.update((rows.len() as u64).to_le_bytes());
            for (id, (row, row_token)) in &rows {
                append(&mut digest, id.as_bytes());
                digest.update(row_token);
                digest.update(row);
            }
            plans.push(SourcePlan { token, scope, rows });
        }
        Ok(Self {
            sources: plans,
            config: config.copied(),
            digest: digest.finalize().into(),
        })
    }

    pub(super) fn install_source(
        &self,
        tx: &Transaction<'_>,
        index: usize,
        source: i64,
    ) -> Result<(), AppError> {
        let plan = self.sources.get(index).ok_or_else(unavailable)?;
        tx.execute(
            "INSERT INTO external_annotation_sources(source_id,token,origin_scope,config_digest) VALUES(?1,?2,?3,?4)",
            rusqlite::params![source,plan.token.as_slice(),plan.scope.as_ref().map(|v|v.as_slice()),self.config.as_ref().map(|v|v.as_slice())])?;
        let mut statement = tx.prepare(
            "INSERT INTO external_annotation_rows(object_guid,source_id,row_token,row_digest)
             SELECT object_guid,source_id,?3,?4 FROM users WHERE object_guid=?1 AND source_id=?2",
        )?;
        for (id, (row, row_token)) in &plan.rows {
            if statement.execute(rusqlite::params![
                id,
                source,
                row_token.as_slice(),
                row.as_slice()
            ])? != 1
            {
                return Err(unavailable());
            }
        }
        Ok(())
    }

    pub(super) fn install_batch(&self, tx: &Transaction<'_>) -> Result<(), AppError> {
        tx.execute(
            "INSERT OR REPLACE INTO external_annotation_batch(singleton,digest) VALUES(1,?1)",
            [self.digest.as_slice()],
        )?;
        Ok(())
    }

    pub(super) fn digest(&self) -> [u8; 32] {
        self.digest
    }
}

pub(super) fn batch_digest(conn: &Connection) -> Result<Option<[u8; 32]>, AppError> {
    let value: Option<Vec<u8>> = conn
        .query_row(
            "SELECT digest FROM external_annotation_batch WHERE singleton=1",
            [],
            |row| row.get(0),
        )
        .optional()?;
    value
        .map(|value| value.try_into().map_err(|_| unavailable()))
        .transpose()
}

impl Db {
    /// Config write-ahead revocation. Force-flush even when no in-memory
    /// token remains: a previous durable flush may have failed.
    pub(crate) fn retire_external_annotations(&self) -> Result<(), AppError> {
        self.retire_external_annotation_proof(None, true)
    }

    /// Startup may retain only verified origin metadata with the exact
    /// persisted config scope. Process-only tokens are never restored.
    pub(crate) fn retire_unverified_external_annotations(
        &self,
        digest: &[u8; 32],
    ) -> Result<(), AppError> {
        self.retire_external_annotation_proof(Some(digest), false)
    }

    fn retire_external_annotation_proof(
        &self,
        scope: Option<&[u8; 32]>,
        force_flush: bool,
    ) -> Result<(), AppError> {
        let result: Result<(), AppError> = (|| {
            let mut conn = self.lock();
            let tx = conn.transaction()?;
            let removed=match scope {
                Some(scope)=>tx.execute("DELETE FROM external_annotation_sources WHERE origin_scope IS NULL OR config_digest IS NULL OR config_digest<>?1",[scope.as_slice()])?,
                None=>tx.execute("DELETE FROM external_annotation_sources",[])?,
            };
            if removed > 0 {
                tx.execute("DELETE FROM external_annotation_batch", [])?;
            }
            tx.commit()?;
            drop(conn);
            if removed > 0 || force_flush {
                self.visibility_changed();
            }
            if removed > 0 || force_flush {
                self.flush()?;
            }
            Ok(())
        })();
        if result.is_err() {
            self.visibility_blocked.store(true, Ordering::SeqCst);
            self.visibility_changed();
        }
        result
    }
}
