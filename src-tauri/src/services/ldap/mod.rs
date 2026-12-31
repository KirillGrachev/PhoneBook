//! Native LDAP client on `ldap3` (tokio): Active Directory queries
//! executed directly, without external scripts or system modules.
//!
//! * paginated search with per-page completion checks - catalogs larger than
//!   1000 records are not truncated;
//! * StartTLS and LDAPS, optionally without certificate verification (internal CAs);
//! * timeouts: `conn_timeout` for connection and `with_timeout` for operations;
//! * binary AD objectGUID and decimal LDAP INTEGER uSNChanged decoding
//!   (considering that ldap3 moves values that accidentally ended up as
//!   valid UTF-8 in string attributes);
//! * diagnostics of AD authentication failure codes (`data 52e`, etc.).
mod connect;
mod cursor;
mod errors;
mod model;
mod paging;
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

use ldap3::{Scope, SearchEntry, SearchOptions, SearchResult};
use tracing::{debug, info};

use crate::error::AppError;
use crate::services::directory_cursor::{DirectoryCommit, DirectoryCursor};

use connect::connect_and_bind;
use errors::{classify_error, classify_search_result};
use model::USER_ATTRIBUTES;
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

/// Full cycle of selecting catalog users with paginated search.
///
/// `progress` is called after each page is received - used
/// for live sync events.
pub(crate) struct DirectoryFetch {
    pub(crate) users: Vec<RawUser>,
    pub(crate) selection: DirectoryCommit,
    pub(crate) display_principal: Option<[u8; 32]>,
    pub(crate) durable_context: bool,
}

/// Revoke any previously visible data when an actual differing principal is
/// observed. The caller implements this callback under config->DB lock and
/// does not hold that lock across network I/O.
#[allow(clippy::too_many_arguments)]
pub(crate) async fn fetch_users<F, P, PFut>(
    credentials: DirectoryCredentials<'_>,
    owner: [u8; 16],
    prior: Option<&DirectoryCursor>,
    force_full: bool,
    expected_display_principal: Option<[u8; 32]>,
    reusable_auth: bool,
    mut observe_principal: P,
    mut progress: F,
) -> Result<DirectoryFetch, AppError>
where
    F: FnMut(usize),
    P: FnMut([u8; 32]) -> PFut,
    PFut: std::future::Future<Output = Result<bool, AppError>>,
{
    let base_dn = credentials.base_dn.trim();
    if base_dn.is_empty() {
        return Err(AppError::Validation(
            "Укажите Base DN (например, DC=kmaruda,DC=ru) в настройках Active Directory".into(),
        ));
    }

    let (mut session, _) = connect_and_bind(&credentials).await?;
    let timeout = credentials.operation_timeout();
    // Standard Global Catalog ports can serve multiple naming contexts.
    // Do not narrow their explicitly configured scope.
    let domain_scope = !paging::is_explicit_global_catalog(&session.url)
        && paging::supports_domain_scope(&mut session.ldap, timeout).await;
    let fetch_started = Instant::now();

    // Each raw streaming search represents one page on this bound session.
    // No adapter can hide its SearchResultDone, controls or referrals.
    let result: Result<DirectoryFetch, AppError> = async {
        // Every connection attempt discovers the actual controller and its
        // pre-query watermark, including after failover or retry.
        let verified_transport = cursor::verified_display_transport(&credentials, &session.url);
        let durable_context = session.normal_auth_context && reusable_auth;
        let reusable_cursor =
            durable_context && cursor::eligible_transport(&credentials, &session.url);
        let before = if verified_transport {
            cursor::probe(&mut session.ldap, timeout, reusable_cursor).await?
        } else {
            cursor::IdentityProbe::default()
        };
        // A retry after a preceding attempt revoked the owner must still
        // take a full selection, even if its principal returns to A.
        let reusable_display = match before.principal {
            Some(principal) => observe_principal(principal).await?,
            None => false,
        };
        let selection = DirectoryCommit::plan(
            owner,
            prior,
            before.cursor.as_ref(),
            force_full
                || !durable_context
                || !reusable_display
                || display_requires_full(expected_display_principal, before.principal),
        );
        let filter = user_filter_since(selection.since());
        let mut pages = paging::DirectoryPages::default();
        loop {
            let controls = pages.request_controls(domain_scope)?;
            let mut stream = session
                .ldap
                .with_timeout(timeout)
                .with_controls(controls)
                .streaming_search(base_dn, Scope::Subtree, filter.as_str(), USER_ATTRIBUTES)
                .await
                .map_err(|error| classify_error(&session.url, &error))?;

            let read_result: Result<(), AppError> = async {
                loop {
                    let entry = stream
                        .next()
                        .await
                        .map_err(|error| classify_error(&session.url, &error))?;
                    let Some(entry) = entry else { break };
                    if entry.is_ref() || entry.is_intermediate() {
                        return Err(AppError::LdapProtocol(
                            "Unexpected LDAP search referral or intermediate response".into(),
                        ));
                    }
                    let user = map_entry(entry)?;
                    if selection.next.is_some() && user.usn_changed.is_none() {
                        return Err(AppError::LdapProtocol(
                            "LDAP directory record is missing uSNChanged".into(),
                        ));
                    }
                    pages.push(user)?;
                }
                Ok(())
            }
            .await;
            let id = stream.ldap_handle().last_id();
            let completion = stream.finish().await;
            if let Err(error) = read_result {
                // Do not continue a partially drained page or reuse its cookie.
                let _ = stream.ldap_handle().abandon(id).await;
                return Err(error);
            }
            drop(stream);
            let finished = pages.complete_page(&session.url, &completion)?;
            let (count, page_count) = pages.progress();
            debug!(fetched = count, pages = page_count, "LDAP page completed");
            progress(count);
            if finished {
                info!(
                    count,
                    pages = page_count,
                    elapsed_ms = fetch_started.elapsed().as_millis() as u64,
                    "LDAP directory selection completed"
                );
                let users = pages.into_users()?;
                let after = if verified_transport {
                    cursor::probe(&mut session.ldap, timeout, reusable_cursor).await?
                } else {
                    cursor::IdentityProbe::default()
                };
                if let Some(principal) = after.principal {
                    observe_principal(principal).await?;
                }
                if selection.next.is_some() && !selection.verified_after(after.cursor.as_ref()) {
                    return Err(AppError::LdapProtocol(
                        "LDAP directory identity changed during selection".into(),
                    ));
                }
                let display_principal = verified_display_after(before.principal, after.principal)?;
                return Ok(DirectoryFetch {
                    users,
                    selection,
                    display_principal,
                    durable_context,
                });
            }
        }
    }
    .await;

    let _ = session.ldap.unbind().await;
    // session.drop stops the driver and closes the socket deterministically.

    result
}

fn display_requires_full(expected: Option<[u8; 32]>, actual: Option<[u8; 32]>) -> bool {
    expected.is_none() || expected != actual
}

fn verified_display_after(
    before: Option<[u8; 32]>,
    after: Option<[u8; 32]>,
) -> Result<Option<[u8; 32]>, AppError> {
    match (before, after) {
        (Some(expected), Some(actual)) if expected == actual => Ok(Some(expected)),
        (Some(_), _) => Err(AppError::LdapProtocol(
            "LDAP authenticated identity changed during selection".into(),
        )),
        // Auth unavailable before selection cannot establish durable display
        // ownership, even if a principal becomes available afterwards.
        (None, _) => Ok(None),
    }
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

    fn terminal_result(rc: u32, cookie: Option<&[u8]>) -> ldap3::LdapResult {
        use ldap3::controls::{Control, PagedResults};
        ldap3::LdapResult {
            rc,
            matched: String::new(),
            text: "synthetic completion".into(),
            refs: vec![],
            ctrls: cookie
                .map(|cookie| {
                    Control(
                        None,
                        PagedResults {
                            size: 0,
                            cookie: cookie.to_vec(),
                        }
                        .into(),
                    )
                })
                .into_iter()
                .collect(),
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

        let url = "ldaps://example.invalid";
        let mut bad_pages = vec![
            terminal_result(3, Some(b"next")),
            terminal_result(4, Some(b"next")),
            terminal_result(11, Some(b"next")),
            terminal_result(0, None),
        ];
        let mut duplicate = terminal_result(0, Some(b""));
        duplicate
            .ctrls
            .push(terminal_result(0, Some(b"")).ctrls.remove(0));
        bad_pages.push(duplicate);
        let mut malformed = terminal_result(0, Some(b""));
        malformed.ctrls[0].1.val = Some(vec![0x30, 0x80]);
        bad_pages.push(malformed);
        let mut referral = terminal_result(0, Some(b""));
        referral.refs.push("ldap://referral.invalid".into());
        bad_pages.push(referral);

        for full in [true, false] {
            let db = Db::open_in_memory().expect("test database");
            let org = "Synthetic directory";
            db.replace_org_users_deferred(org, &build_records(vec![fetched_user("old", 417)]))
                .expect("seed cache");

            for bad in &bad_pages {
                let mut pages = paging::DirectoryPages::default();
                pages.push(fetched_user("partial", 800)).unwrap();
                assert!(!pages
                    .complete_page(url, &terminal_result(0, Some(b"next")))
                    .unwrap());
                pages.push(fetched_user("new", 900)).unwrap();
                // Both the accumulator and write paths are the actual production
                // components, but all LDAP results are synthetic.
                let outcome = pages.complete_page(url, bad);
                let error = outcome.expect_err("bad page accepted");
                assert!(matches!(&error, AppError::LdapProtocol(_)));
                assert!(!error.to_string().contains("referral.invalid"));
                assert!(pages.request_controls(false).is_err());
                let result = pages.into_users().and_then(|users| {
                    let records = build_records(users);
                    if full {
                        db.replace_org_users_deferred(org, &records)
                    } else {
                        db.merge_org_users_deferred(org, &records)
                    }
                });
                assert!(result.is_err());
                assert!(db.get_by_id("old").is_ok());
                assert!(db.get_by_id("partial").is_err());
                assert!(db.get_by_id("new").is_err());
                let meta = db.sync_meta().expect("metadata");
                assert_eq!(meta.len(), 1);
                assert_eq!(meta[0].last_usn, Some(417));
            }

            let mut pages = paging::DirectoryPages::default();
            pages.push(fetched_user("partial", 800)).unwrap();
            assert!(!pages
                .complete_page(url, &terminal_result(0, Some(b"next")))
                .unwrap());
            // Cookies are opaque: a server may reuse the same cookie while
            // delivering additional entries. Only progress and absolute caps
            // decide whether such a sequence is allowed.
            pages.push(fetched_user("middle", 850)).unwrap();
            assert!(!pages
                .complete_page(url, &terminal_result(0, Some(b"next")))
                .unwrap());
            pages.push(fetched_user("new", 900)).unwrap();
            assert!(pages
                .complete_page(url, &terminal_result(0, Some(b"")))
                .unwrap());
            let records = build_records(pages.into_users().expect("complete selection"));
            if full {
                db.replace_org_users_deferred(org, &records)
            } else {
                db.merge_org_users_deferred(org, &records)
            }
            .expect("successful write");
            assert_eq!(db.get_by_id("old").is_ok(), !full);
            assert!(db.get_by_id("partial").is_ok());
            assert!(db.get_by_id("middle").is_ok());
            assert!(db.get_by_id("new").is_ok());
            assert_eq!(db.sync_meta().expect("metadata")[0].last_usn, Some(900));
        }
    }

    #[test]
    fn complete_empty_directory_fetch_is_valid() {
        let mut pages = paging::DirectoryPages::default();
        assert!(pages
            .complete_page("ldaps://example.invalid", &terminal_result(0, Some(b"")))
            .unwrap());
        assert!(pages
            .into_users()
            .expect("complete empty selection")
            .is_empty());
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
        let result = tokio::runtime::Builder::new_current_thread()
            .build()
            .expect("runtime")
            .block_on(fetch_users(
                credentials,
                [0; 16],
                None,
                true,
                None,
                false,
                |_| async { Ok(false) },
                |_| {},
            ));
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

#[cfg(test)]
mod display_proof_tests {
    use super::{display_requires_full, verified_display_after};

    #[test]
    fn only_exact_verified_principal_allows_existing_delta() {
        let a = [1; 32];
        let b = [2; 32];
        assert!(!display_requires_full(Some(a), Some(a)));
        assert!(display_requires_full(Some(a), Some(b)));
        assert!(display_requires_full(Some(a), None));
        assert!(display_requires_full(None, Some(a)));
        assert!(display_requires_full(None, None));
    }

    #[test]
    fn display_proof_requires_same_authenticated_principal_before_and_after() {
        let a = [1; 32];
        let b = [2; 32];
        assert_eq!(verified_display_after(Some(a), Some(a)).unwrap(), Some(a));
        assert!(verified_display_after(Some(a), Some(b)).is_err());
        assert!(verified_display_after(Some(a), None).is_err());
        assert_eq!(verified_display_after(None, Some(b)).unwrap(), None);
        assert_eq!(verified_display_after(None, None).unwrap(), None);
    }
}
