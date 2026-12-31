//! Exact equality for full directory snapshots. Numeric USNs alone are not
//! comparable across controllers. All comparisons happen within the write
//! transaction; unchanged rows are only skipped when both search indexes agree.
use std::collections::{HashMap, HashSet};

use rusqlite::{types::ValueRef, Row, Transaction};

use crate::error::AppError;
use crate::services::tokens::company_key;

use super::model::UserRecord;
use super::write::substr_columns;

type Incoming<'a> = HashMap<&'a str, Option<&'a UserRecord>>;

/// The map and candidate set contain only borrowed GUIDs/records. Photo BLOBs
/// are compared by reference to the current SQL row, not copied into a second
/// directory-sized collection. An unindexed FTS GUID is scanned only once per
/// index, never queried individually for every contact.
pub(super) fn unchanged_full_rows<'a>(
    tx: &Transaction<'_>,
    source_id: i64,
    users: &'a [UserRecord],
) -> Result<HashSet<&'a str>, AppError> {
    if users.is_empty() {
        return Ok(HashSet::new());
    }
    let has_rows: bool = tx.query_row(
        "SELECT EXISTS(SELECT 1 FROM users WHERE source_id = ?1)",
        [source_id],
        |row| row.get(0),
    )?;
    if !has_rows {
        return Ok(HashSet::new());
    }

    let mut incoming = Incoming::with_capacity(users.len());
    for user in users {
        // A duplicate GUID in the input is not eligible for the shortcut.
        // Do not choose an arbitrary input occurrence as proof of equality.
        incoming
            .entry(user.object_guid.as_str())
            .and_modify(|record| *record = None)
            .or_insert(Some(user));
    }

    let mut unchanged = HashSet::new();
    {
        let mut stmt = tx.prepare(
            "SELECT u.object_guid, u.usn_changed, u.sam_account_name,
                    u.first_name, u.last_name, u.middle_name, u.display_name,
                    u.sort_key, u.title, u.email, u.ip_phone, u.phone_external,
                    u.phone_mobile, u.pager, u.manager, u.manager_guid, u.photo,
                    u.org_id, orgs.name_key, orgs.name, u.department_id,
                    departments.name, u.location_id, locations.name, label.name
             FROM users u
             LEFT JOIN orgs ON orgs.id = u.org_id
             LEFT JOIN user_company_label AS label ON label.object_guid=u.object_guid AND label.source_id=u.source_id AND label.org_id=u.org_id
             LEFT JOIN departments ON departments.id = u.department_id
             LEFT JOIN locations ON locations.id = u.location_id
             WHERE u.source_id = ?1",
        )?;
        let mut rows = stmt.query([source_id])?;
        while let Some(row) = rows.next()? {
            let guid_ref = row.get_ref(0)?;
            let Ok(guid) = guid_ref.as_str() else {
                continue;
            };
            if let Some(user) = incoming.get(guid).copied().flatten() {
                if user_matches(row, user)? {
                    unchanged.insert(user.object_guid.as_str());
                }
            }
        }
    }

    // FTS GUID is UNINDEXED. A single streaming scan plus membership checks is
    // bounded by index size even when most of the source is unchanged.
    retain_matching_index(
        tx,
        "SELECT object_guid, display_name, department, company, title, email, tokens FROM users_fts",
        &incoming,
        &mut unchanged,
        |row, user| {
            Ok(text_equals(row, 1, Some(&user.display_name))?
                && text_equals(row, 2, user.department.as_deref())?
                && text_equals(row, 3, user.company.as_deref())?
                && text_equals(row, 4, user.title.as_deref())?
                && text_equals(row, 5, user.email.as_deref())?
                && text_equals(row, 6, Some(&user.tokens))?)
        },
    )?;
    retain_matching_index(
        tx,
        "SELECT object_guid, hay, phones FROM users_substr",
        &incoming,
        &mut unchanged,
        |row, user| {
            let (hay, phones) = substr_columns(user);
            Ok(text_equals(row, 1, Some(&hay))? && text_equals(row, 2, Some(&phones))?)
        },
    )?;
    Ok(unchanged)
}

/// Exactly one matching row per GUID is required. Missing, mismatched and
/// duplicate index rows must be rebuilt by the normal full write path.
fn retain_matching_index<'a>(
    tx: &Transaction<'_>,
    sql: &str,
    incoming: &Incoming<'a>,
    unchanged: &mut HashSet<&'a str>,
    matches: impl Fn(&Row<'_>, &UserRecord) -> rusqlite::Result<bool>,
) -> rusqlite::Result<()> {
    if unchanged.is_empty() {
        return Ok(());
    }
    let mut seen = HashSet::with_capacity(unchanged.len());
    let mut stmt = tx.prepare(sql)?;
    let mut rows = stmt.query([])?;
    while let Some(row) = rows.next()? {
        let guid_ref = row.get_ref(0)?;
        let Ok(guid) = guid_ref.as_str() else {
            continue;
        };
        let Some(&key) = unchanged.get(guid) else {
            continue;
        };
        let Some(user) = incoming.get(key).copied().flatten() else {
            unchanged.remove(key);
            continue;
        };
        if !seen.insert(key) || !matches(row, user)? {
            unchanged.remove(key);
        }
    }
    unchanged.retain(|guid| seen.contains(guid));
    Ok(())
}

fn text_equals(row: &Row<'_>, index: usize, expected: Option<&str>) -> rusqlite::Result<bool> {
    Ok(match (row.get_ref(index)?, expected) {
        (ValueRef::Null, None) => true,
        (ValueRef::Text(actual), Some(value)) => actual == value.as_bytes(),
        _ => false,
    })
}

fn integer_equals(row: &Row<'_>, index: usize, expected: Option<i64>) -> rusqlite::Result<bool> {
    Ok(match (row.get_ref(index)?, expected) {
        (ValueRef::Null, None) => true,
        (ValueRef::Integer(actual), Some(value)) => actual == value,
        _ => false,
    })
}

fn blob_equals(row: &Row<'_>, index: usize, expected: Option<&[u8]>) -> rusqlite::Result<bool> {
    Ok(match (row.get_ref(index)?, expected) {
        (ValueRef::Null, None) => true,
        (ValueRef::Blob(actual), Some(value)) => actual == value,
        _ => false,
    })
}

fn nonempty_lookup(value: Option<&str>) -> Option<&str> {
    value.map(str::trim).filter(|name| !name.is_empty())
}

fn lookup_matches(
    row: &Row<'_>,
    id: usize,
    name: usize,
    expected: Option<&str>,
) -> rusqlite::Result<bool> {
    let expected = nonempty_lookup(expected);
    let id_matches = matches!(
        (row.get_ref(id)?, expected),
        (ValueRef::Null, None) | (ValueRef::Integer(_), Some(_))
    );
    Ok(id_matches && text_equals(row, name, expected)?)
}

fn company_matches(row: &Row<'_>, value: Option<&str>) -> rusqlite::Result<bool> {
    let Some(name) = nonempty_lookup(value) else {
        return Ok(matches!(row.get_ref(17)?, ValueRef::Null)
            && text_equals(row, 18, None)?
            && text_equals(row, 19, None)?
            && text_equals(row, 24, None)?);
    };
    // resolve_org uses company_key and only updates the canonical display
    // spelling if the trimmed input is bytewise larger (SQLite BINARY).
    // A larger stored spelling is already what reinserting this row preserves.
    Ok(matches!(row.get_ref(17)?, ValueRef::Integer(_))
        && text_equals(row, 18, Some(&company_key(name)))?
        && matches!(row.get_ref(19)?, ValueRef::Text(stored) if stored >= name.as_bytes())
        && text_equals(row, 24, Some(name))?)
}

fn user_matches(row: &Row<'_>, user: &UserRecord) -> rusqlite::Result<bool> {
    // USN is itself a persisted field used by later delta merges; unequal
    // numeric values can reject equality early, but equal ones prove nothing.
    Ok(integer_equals(row, 1, user.usn_changed)?
        && text_equals(row, 2, user.sam_account_name.as_deref())?
        && text_equals(row, 3, user.first_name.as_deref())?
        && text_equals(row, 4, user.last_name.as_deref())?
        && text_equals(row, 5, user.middle_name.as_deref())?
        && text_equals(row, 6, Some(&user.display_name))?
        && text_equals(row, 7, Some(&user.sort_key))?
        && text_equals(row, 8, user.title.as_deref())?
        && text_equals(row, 9, user.email.as_deref())?
        && text_equals(row, 10, user.ip_phone.as_deref())?
        && text_equals(row, 11, user.phone_external.as_deref())?
        && text_equals(row, 12, user.phone_mobile.as_deref())?
        && text_equals(row, 13, user.pager.as_deref())?
        && text_equals(row, 14, user.manager.as_deref())?
        && text_equals(row, 15, user.manager_guid.as_deref())?
        && blob_equals(row, 16, user.photo.as_deref())?
        && company_matches(row, user.company.as_deref())?
        && lookup_matches(row, 20, 21, user.department.as_deref())?
        && lookup_matches(row, 22, 23, user.office.as_deref())?)
}
