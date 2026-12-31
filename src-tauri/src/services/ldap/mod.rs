//! Native LDAP client on `ldap3` (tokio): Active Directory queries
//! executed directly, without external scripts or system modules.
//!
//! * paginated search (`PagedResults` adapter) - catalogs larger than
//!   1000 records are not truncated;
//! * StartTLS and LDAPS, optionally without certificate verification (internal CAs);
//! * timeouts: `conn_timeout` for connection and `with_timeout` for operations;
//! * decoding binary AD attributes: `objectGUID`, `uSNChanged`
//!   (considering that ldap3 moves values that accidentally ended up as
//!   valid UTF-8 in string attributes);
//! * diagnostics of AD authentication failure codes (`data 52e`, etc.).
mod connect;
mod errors;
mod model;
mod parse;

pub use model::{ConnectionTest, DirectoryCredentials, RawUser, USER_FILTER};

/// Opaque LDAP filter for user selection. Only constructed via [`user_filter_since`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UserFilter {
    inner: String,
}

impl UserFilter {
    pub fn as_str(&self) -> &str {
        &self.inner
    }
}

/// LDAP filter metacharacters: `*`, `(`, `)`, `\`, NUL. A filter value
/// containing any of them could alter the filter semantics, so values embedded
/// into a filter must be checked before use.
fn contains_filter_metachars(value: &str) -> bool {
    value
        .chars()
        .any(|c| matches!(c, '*' | '(' | ')' | '\\' | '\0'))
}

/// Renders an `i64` for embedding into an LDAP filter value. Decimal `i64`
/// rendering only produces ASCII digits and '-', so metacharacters cannot
/// appear; the debug assertion enforces this invariant so a future change to
/// the value type cannot silently introduce filter injection.
fn usn_filter_value(usn: i64) -> String {
    let rendered = usn.to_string();
    debug_assert!(
        !contains_filter_metachars(&rendered),
        "USN value must not contain LDAP filter metacharacters"
    );
    rendered
}

/// Filter for incremental selection: all live users whose
/// `uSNChanged` greater than or equal to `since` (inclusive). `None` - full selection.
pub fn user_filter_since(since: Option<i64>) -> UserFilter {
    let inner = match since {
        Some(usn) => format!("(&{USER_FILTER}(uSNChanged>={}))", usn_filter_value(usn)),
        None => USER_FILTER.to_string(),
    };
    UserFilter { inner }
}

use std::time::Instant;

use ldap3::adapters::{Adapter, EntriesOnly, PagedResults};
use ldap3::{Scope, SearchEntry, SearchOptions, SearchResult};
use tracing::{debug, info};

use crate::error::AppError;

use connect::connect_and_bind;
use errors::{classify_error, classify_search_result};
use model::{PAGE_SIZE, USER_ATTRIBUTES};
use parse::{attr_ci, map_entry, non_empty};

const MAX_FETCH_USERS: usize = 200_000;
const MAX_FETCH_PHOTO_BYTES: u64 = 256 * 1024 * 1024;

/// Pure helper: checks whether adding a user would exceed the bounded-memory limits.
/// Returns `Ok(())` if within limits, or `Err(AppError::LdapProtocol)` with a Russian message.
fn check_limits(user_count: usize, photo_bytes: u64) -> Result<(), AppError> {
    if user_count > MAX_FETCH_USERS {
        return Err(AppError::LdapProtocol(format!(
            "Превышен лимит количества пользователей при выборке из LDAP: {} (максимум {})",
            user_count, MAX_FETCH_USERS
        )));
    }
    if photo_bytes > MAX_FETCH_PHOTO_BYTES {
        return Err(AppError::LdapProtocol(format!(
            "Превышен лимит суммарного размера фотографий при выборке из LDAP: {} байт (максимум {} байт)",
            photo_bytes, MAX_FETCH_PHOTO_BYTES
        )));
    }
    Ok(())
}

/// Return accumulated directory entries only after the server confirms the search completed.
/// A size limit or any other terminal error means the selection is incomplete.
fn finish_directory_fetch(
    url: &str,
    result: &ldap3::LdapResult,
    users: Vec<RawUser>,
) -> Result<Vec<RawUser>, AppError> {
    if result.rc == 0 {
        Ok(users)
    } else {
        Err(classify_search_result(url, result))
    }
}

/// Full cycle of selecting catalog users with paginated search.
///
/// `progress` is called after each page is received - used
/// for live sync events.
pub async fn fetch_users<F>(
    credentials: DirectoryCredentials<'_>,
    filter: &UserFilter,
    mut progress: F,
) -> Result<Vec<RawUser>, AppError>
where
    F: FnMut(usize),
{
    let base_dn = credentials.base_dn.trim();
    if base_dn.is_empty() {
        return Err(AppError::Validation(
            "Укажите Base DN (например, DC=kmaruda,DC=ru) в настройках Active Directory".into(),
        ));
    }

    let (mut session, _) = connect_and_bind(&credentials).await?;

    let attributes: Vec<&str> = USER_ATTRIBUTES.to_vec();

    let adapters: Vec<Box<dyn Adapter<_, _>>> = vec![
        Box::new(EntriesOnly::new()),
        Box::new(PagedResults::new(PAGE_SIZE)),
    ];

    let fetch_started = Instant::now();

    // Wrap all streaming work in an inner async block so we can always unbind.
    let result: Result<Vec<RawUser>, AppError> = async {
        let mut stream = session
            .ldap
            .with_timeout(credentials.operation_timeout())
            .streaming_search_with(
                adapters,
                base_dn,
                Scope::Subtree,
                filter.as_str(),
                attributes,
            )
            .await
            .map_err(|e| classify_error(&session.url, &e))?;

        let mut pages = 0usize;
        let mut users = Vec::new();
        let mut total_photo_bytes: u64 = 0;
        loop {
            let entry = stream
                .next()
                .await
                .map_err(|e| classify_error(&session.url, &e))?;
            let Some(entry) = entry else { break };
            let user = map_entry(entry);
            if let Some(ref photo) = user.photo {
                total_photo_bytes += photo.len() as u64;
            }
            check_limits(users.len() + 1, total_photo_bytes)?;
            users.push(user);
            if users.len() % PAGE_SIZE as usize == 0 {
                pages += 1;
                debug!(
                    fetched = users.len(),
                    pages,
                    elapsed_ms = fetch_started.elapsed().as_millis() as u64,
                    "LDAP: страница получена"
                );
                progress(users.len());
            }
        }

        let finish_result = stream.finish().await;
        let users = finish_directory_fetch(&session.url, &finish_result, users)?;

        info!(
            count = users.len(),
            pages,
            elapsed_ms = fetch_started.elapsed().as_millis() as u64,
            "LDAP: выборка пользователей завершена"
        );
        Ok(users)
    }
    .await;

    let _ = session.ldap.unbind().await;
    // session.drop stops the driver and closes the socket deterministically.

    result
}

/// Connection diagnostics: bind, rootDSE, sample employee selection.
pub async fn test_connection(
    credentials: DirectoryCredentials<'_>,
) -> Result<ConnectionTest, AppError> {
    let (mut session, bind_ms) = connect_and_bind(&credentials).await?;

    // Wrap all diagnostic work in an inner async block so we can always unbind.
    let result: Result<ConnectionTest, AppError> = async {
        // rootDSE: the server name and the domain root (a hint for Base DN).
        let SearchResult(root_entries, root_result) = session
            .ldap
            .with_timeout(credentials.operation_timeout())
            .search(
                "",
                Scope::Base,
                "(objectClass=*)",
                vec!["dnsHostName", "defaultNamingContext"],
            )
            .await
            .map_err(|e| classify_error(&session.url, &e))?;

        let mut server_dns_name = None;
        let mut default_naming_context = None;
        if root_result.rc == 0 {
            for raw in root_entries {
                let entry = SearchEntry::construct(raw);
                server_dns_name = attr_ci(&entry, "dnsHostName");
                default_naming_context = attr_ci(&entry, "defaultNamingContext");
            }
        } else {
            debug!(rc = root_result.rc, "rootDSE недоступен (не критично)");
        }

        // A trial sample: we check that Base DN is valid and the search returns people.
        let base = non_empty(credentials.base_dn.trim())
            .or(default_naming_context.as_deref())
            .unwrap_or_default();
        let mut sample_names = Vec::new();
        let mut sample_is_truncated = false;
        if !base.is_empty() {
            // Bound the sample search: the subtree may hold far more entries than
            // the handful of names we display. The cap (6) is one above the display
            // count (5) so truncation detection below still works; once exceeded the
            // server returns rc 4 (sizeLimitExceeded), which is handled below.
            let SearchResult(entries, result) = session
                .ldap
                .with_timeout(credentials.operation_timeout())
                .with_search_options(SearchOptions::new().sizelimit(6))
                .search(base, Scope::Subtree, USER_FILTER, vec!["displayName"])
                .await
                .map_err(|e| classify_error(&session.url, &e))?;

            // rc 4 = sizeLimitExceeded: the server returned the first page — enough for the test.
            if result.rc == 0 || result.rc == 4 {
                for raw in entries {
                    let entry = SearchEntry::construct(raw);
                    if let Some(name) = attr_ci(&entry, "displayName") {
                        sample_names.push(name);
                    }
                }
                sample_is_truncated = sample_names.len() > 5;
                sample_names.truncate(5);
            } else {
                return Err(classify_search_result(&session.url, &result));
            }
        }

        Ok(ConnectionTest {
            bind_ms,
            server_dns_name,
            default_naming_context,
            sample_names,
            sample_is_truncated,
        })
    }
    .await;

    let _ = session.ldap.unbind().await;

    result
}
#[cfg(test)]
mod tests {
    use super::*;

    fn terminal_result(rc: u32) -> ldap3::LdapResult {
        ldap3::LdapResult {
            rc,
            matched: String::new(),
            text: "synthetic completion".into(),
            refs: vec![],
            ctrls: vec![],
        }
    }

    fn fetched_user(guid: &str, usn: i64) -> RawUser {
        RawUser {
            dn: format!("CN={guid},DC=example"),
            object_guid: guid.into(),
            sam_account_name: Some(guid.into()),
            first_name: None,
            last_name: None,
            middle_name: None,
            display_name: Some(guid.into()),
            title: None,
            department: None,
            company: None,
            office: None,
            email: None,
            ip_phone: None,
            phone_external: None,
            phone_mobile: None,
            manager_dn: None,
            pager: None,
            user_account_control: None,
            usn_changed: Some(usn),
            photo: None,
        }
    }

    #[test]
    fn incomplete_directory_fetch_cannot_replace_or_merge_rows() {
        use crate::services::{db::Db, records::build_records};

        for full in [true, false] {
            let db = Db::open_in_memory().expect("test database");
            let org = "Synthetic directory";
            db.replace_org_users_deferred(org, &build_records(vec![fetched_user("old", 417)]))
                .expect("seed cache");

            for rc in [3, 4, 11] {
                // The same terminal gate and write operations used by sync.
                let result = finish_directory_fetch(
                    "ldaps://example.invalid",
                    &terminal_result(rc),
                    vec![fetched_user("new", 900)],
                )
                .and_then(|users| {
                    let records = build_records(users);
                    if full {
                        db.replace_org_users_deferred(org, &records)
                    } else {
                        db.merge_org_users_deferred(org, &records)
                    }
                });
                assert!(matches!(result, Err(AppError::LdapProtocol(_))));
                assert!(db.get_by_id("old").is_ok());
                assert!(db.get_by_id("new").is_err());
                let meta = db.sync_meta().expect("metadata");
                assert_eq!(meta.len(), 1);
                assert_eq!(meta[0].last_usn, Some(417));
            }

            // A complete result uses the same path and advances the cursor.
            let users = finish_directory_fetch(
                "ldaps://example.invalid",
                &terminal_result(0),
                vec![fetched_user("new", 900)],
            )
            .expect("complete selection");
            let records = build_records(users);
            if full {
                db.replace_org_users_deferred(org, &records)
            } else {
                db.merge_org_users_deferred(org, &records)
            }
            .expect("successful write");
            assert_eq!(db.get_by_id("old").is_ok(), !full);
            assert!(db.get_by_id("new").is_ok());
            assert_eq!(db.sync_meta().expect("metadata")[0].last_usn, Some(900));
        }
    }

    #[test]
    fn complete_empty_directory_fetch_is_valid() {
        let users = finish_directory_fetch("ldaps://example.invalid", &terminal_result(0), vec![])
            .expect("complete empty selection");
        assert!(users.is_empty());
    }

    #[test]
    fn builds_full_and_incremental_filters() {
        let full = user_filter_since(None);
        assert_eq!(full.as_str(), USER_FILTER);
        let incremental = user_filter_since(Some(42));
        // USER_FILTER is itself an `(&...)` group, so the incremental form nests
        // it; nested `&` groups are valid LDAP and logically equivalent to a flat one.
        assert_eq!(
            incremental.as_str(),
            "(&(&(objectCategory=person)(objectClass=user)(!(userAccountControl:1.2.840.113556.1.4.803:=2)))(uSNChanged>=42))"
        );
    }

    #[test]
    fn detects_filter_metachars() {
        assert!(contains_filter_metachars("*()\\\0"));
        assert!(contains_filter_metachars("a*b"));
        assert!(!contains_filter_metachars("42"));
        assert!(!contains_filter_metachars("-9223372036854775808"));
    }

    #[test]
    fn usn_values_never_carry_filter_metachars() {
        for usn in [i64::MIN, -1, 0, 1, 42, i64::MAX] {
            let value = usn_filter_value(usn);
            assert!(
                !contains_filter_metachars(&value),
                "unsafe USN rendering: {value}"
            );
            let filter = user_filter_since(Some(usn));
            let rendered = filter.as_str();
            assert!(rendered.ends_with(&format!("(uSNChanged>={usn}))")));
            assert_eq!(
                rendered.chars().filter(|&c| c == '(').count(),
                rendered.chars().filter(|&c| c == ')').count(),
                "unbalanced parentheses for usn {usn}"
            );
        }
        assert_eq!(usn_filter_value(i64::MIN), "-9223372036854775808");
        assert_eq!(usn_filter_value(i64::MAX), "9223372036854775807");
    }

    #[test]
    fn rejects_invalid_urls() {
        let credentials = DirectoryCredentials {
            ldap_url: "http://dc1.kmaruda.ru",
            base_dn: "DC=x",
            bind_dn: None,
            password: None,
            use_start_tls: false,
            allow_invalid_tls: false,
            use_integrated_auth: true,
            connect_timeout_secs: 15,
            operation_timeout_secs: 30,
        };
        let filter = user_filter_since(None);
        let result = tokio::runtime::Builder::new_current_thread()
            .build()
            .expect("runtime")
            .block_on(fetch_users(credentials, &filter, |_| {}));
        assert!(matches!(result, Err(AppError::Validation(_))));
    }

    #[test]
    fn check_limits_within_bounds() {
        assert!(check_limits(1000, 1024).is_ok());
        assert!(check_limits(MAX_FETCH_USERS, MAX_FETCH_PHOTO_BYTES).is_ok());
        assert!(check_limits(0, 0).is_ok());
    }

    #[test]
    fn check_limits_user_count_exceeded() {
        let result = check_limits(MAX_FETCH_USERS + 1, 0);
        assert!(matches!(result, Err(AppError::LdapProtocol(_))));
        if let Err(AppError::LdapProtocol(msg)) = result {
            assert!(msg.contains("лимит количества пользователей"));
        }
    }

    #[test]
    fn check_limits_photo_bytes_exceeded() {
        let result = check_limits(1, MAX_FETCH_PHOTO_BYTES + 1);
        assert!(matches!(result, Err(AppError::LdapProtocol(_))));
        if let Err(AppError::LdapProtocol(msg)) = result {
            assert!(msg.contains("лимит"));
            assert!(msg.contains("фотографий"));
        }
    }
}
