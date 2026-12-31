//! Complete, bounded RFC 2696 directory paging over one bound LDAP session.
use std::time::Duration;

use ldap3::controls::{PagedResults, RawControl};
use ldap3::{Ldap, LdapResult, Scope, SearchEntry};

use crate::error::AppError;

use super::check_limits;
use super::errors::classify_search_result;
use super::model::{RawUser, PAGE_SIZE};

const PAGED_RESULTS_OID: &str = "1.2.840.113556.1.4.319";
const DOMAIN_SCOPE_OID: &str = "1.2.840.113556.1.4.1339";
const MAX_COOKIE_BYTES: usize = 64 * 1024;
// With the requested page size of 500, 200,000 users need 400 pages.
// Allow smaller server-side pages, but bound even a misbehaving server.
const MAX_PAGES: usize = 4096;
const MAX_EMPTY_PAGES: usize = 16;

fn protocol(message: &'static str) -> AppError {
    AppError::LdapProtocol(message.into())
}

fn invalid_control() -> AppError {
    protocol("Invalid LDAP paging response control")
}

/// Flat definite-length BER reader for RFC 2696's two-field value. Do not
/// call ldap3's panicking RawControl::parse or recurse into arbitrary BER.
fn take_tlv<'a>(input: &mut &'a [u8], tag: u8) -> Option<&'a [u8]> {
    let (&actual, rest) = input.split_first()?;
    if actual != tag {
        return None;
    }
    let (&first_len, mut rest) = rest.split_first()?;
    let len = if first_len < 128 {
        usize::from(first_len)
    } else {
        let octets = usize::from(first_len & 0x7f);
        if octets == 0 || octets > std::mem::size_of::<usize>() || rest.len() < octets {
            return None;
        }
        let mut len = 0usize;
        for byte in &rest[..octets] {
            len = len.checked_mul(256)?.checked_add(usize::from(*byte))?;
        }
        rest = &rest[octets..];
        len
    };
    if len > rest.len() {
        return None;
    }
    let (value, remaining) = rest.split_at(len);
    *input = remaining;
    Some(value)
}

fn decode_cookie(value: &[u8]) -> Result<Vec<u8>, AppError> {
    if value.len() > MAX_COOKIE_BYTES + 32 {
        return Err(invalid_control());
    }
    let mut outer = value;
    let mut sequence = take_tlv(&mut outer, 0x30).ok_or_else(invalid_control)?;
    let size = take_tlv(&mut sequence, 0x02).ok_or_else(invalid_control)?;
    // Estimate is a nonnegative LDAP INTEGER within the RFC's maxInt.
    // It is not authoritative, and is never used for allocation.
    if size.is_empty()
        || size.len() > 4
        || size[0] & 0x80 != 0
        || (size.len() > 1 && size[0] == 0 && size[1] & 0x80 == 0)
    {
        return Err(invalid_control());
    }
    let cookie = take_tlv(&mut sequence, 0x04).ok_or_else(invalid_control)?;
    if !outer.is_empty() || !sequence.is_empty() || cookie.len() > MAX_COOKIE_BYTES {
        return Err(invalid_control());
    }
    Ok(cookie.to_vec())
}

fn response_cookie(result: &LdapResult) -> Result<Vec<u8>, AppError> {
    let mut controls = result
        .ctrls
        .iter()
        .filter(|control| control.1.ctype == PAGED_RESULTS_OID);
    let response = controls.next().ok_or_else(invalid_control)?;
    if controls.next().is_some() {
        return Err(invalid_control());
    }
    decode_cookie(response.1.val.as_deref().ok_or_else(invalid_control)?)
}

/// A successful directory selection is not exposed until a successful final
/// page with an empty cookie. Every intermediate result must also succeed.
#[derive(Default)]
pub(super) struct DirectoryPages {
    users: Vec<RawUser>,
    total_photo_bytes: u64,
    cookie: Vec<u8>,
    completed_pages: usize,
    page_start: usize,
    empty_pages: usize,
    finished: bool,
    failed: bool,
}

impl DirectoryPages {
    pub(super) fn request_controls(&self, domain_scope: bool) -> Result<Vec<RawControl>, AppError> {
        if self.failed || self.finished || self.completed_pages >= MAX_PAGES {
            return Err(protocol("LDAP paging limit exceeded"));
        }
        let mut paging: RawControl = PagedResults {
            size: PAGE_SIZE,
            cookie: self.cookie.clone(),
        }
        .into();
        paging.crit = true;
        let mut controls = vec![paging];
        if domain_scope {
            controls.push(RawControl {
                ctype: DOMAIN_SCOPE_OID.into(),
                crit: true,
                val: None,
            });
        }
        Ok(controls)
    }

    pub(super) fn push(&mut self, user: RawUser) -> Result<(), AppError> {
        if self.failed || self.finished {
            return Err(protocol("LDAP selection already completed"));
        }
        let photo_bytes = user.photo.as_ref().map_or(0, |photo| photo.len() as u64);
        let total = self
            .total_photo_bytes
            .checked_add(photo_bytes)
            .ok_or_else(|| protocol("LDAP photo limit exceeded"))?;
        if let Err(error) = check_limits(self.users.len() + 1, total) {
            self.failed = true;
            return Err(error);
        }
        self.total_photo_bytes = total;
        self.users.push(user);
        Ok(())
    }

    pub(super) fn complete_page(
        &mut self,
        url: &str,
        result: &LdapResult,
    ) -> Result<bool, AppError> {
        let outcome = self.complete_page_inner(url, result);
        if outcome.is_err() {
            self.failed = true;
        }
        outcome
    }

    fn complete_page_inner(&mut self, url: &str, result: &LdapResult) -> Result<bool, AppError> {
        if self.failed || self.finished || self.completed_pages >= MAX_PAGES {
            return Err(protocol("LDAP paging limit exceeded"));
        }
        if result.rc != 0 {
            return Err(classify_search_result(url, result));
        }
        if !result.refs.is_empty() {
            return Err(protocol(
                "LDAP returned referrals; directory selection is incomplete",
            ));
        }
        let cookie = response_cookie(result)?;
        self.completed_pages += 1;
        if !cookie.is_empty() {
            if self.users.len() == self.page_start {
                self.empty_pages += 1;
                if self.empty_pages > MAX_EMPTY_PAGES {
                    return Err(protocol("LDAP paging did not make progress"));
                }
            } else {
                self.empty_pages = 0;
            }
            if self.completed_pages >= MAX_PAGES {
                return Err(protocol("LDAP paging limit exceeded"));
            }
        }
        self.page_start = self.users.len();
        self.finished = cookie.is_empty();
        self.cookie = cookie;
        Ok(self.finished)
    }

    pub(super) fn progress(&self) -> (usize, usize) {
        (self.users.len(), self.completed_pages)
    }

    pub(super) fn into_users(self) -> Result<Vec<RawUser>, AppError> {
        if self.finished && !self.failed {
            Ok(self.users)
        } else {
            Err(protocol("LDAP directory selection is incomplete"))
        }
    }
}

/// Explicit AD Global Catalog endpoints may intentionally cover multiple
/// naming contexts. Domain-scope would narrow such a request. Nonstandard
/// proxy ports cannot be distinguished reliably by the URL alone.
pub(super) fn is_explicit_global_catalog(url: &str) -> bool {
    url::Url::parse(url)
        .ok()
        .is_some_and(|url| matches!(url.port(), Some(3268 | 3269)))
}

fn advertises_domain_scope(entry: &SearchEntry) -> bool {
    entry.attrs.iter().any(|(name, values)| {
        name.eq_ignore_ascii_case("supportedControl")
            && values.iter().any(|value| value == DOMAIN_SCOPE_OID)
    })
}

/// AD advertises domain-scope in rootDSE. Generic servers lacking this
/// capability continue using standard paging, but referrals are never chased.
/// Probe only the same bound session and never log raw results. An unsupported
/// probe is not itself a reason to reject a referral-free directory search.
pub(super) async fn supports_domain_scope(ldap: &mut Ldap, timeout: Duration) -> bool {
    let Ok(mut stream) = ldap
        .with_timeout(timeout)
        .streaming_search("", Scope::Base, "(objectClass=*)", ["supportedControl"])
        .await
    else {
        return false;
    };

    let supported = match stream.next().await {
        Ok(Some(entry)) if !entry.is_ref() && !entry.is_intermediate() => {
            let entry = SearchEntry::construct(entry);
            let advertised = advertises_domain_scope(&entry);
            match stream.next().await {
                Ok(None) => Some(advertised),
                _ => None,
            }
        }
        Ok(None) => Some(false),
        _ => None,
    };
    // Finish the bounded base query. Early termination cannot be taken as
    // evidence of capability; abandon it before using the handle again.
    let id = stream.ldap_handle().last_id();
    let result = stream.finish().await;
    if supported.is_none() {
        let _ = stream.ldap_handle().abandon(id).await;
    }
    supported == Some(true) && result.rc == 0 && result.refs.is_empty()
}
#[cfg(test)]
mod tests {
    use super::*;
    use ldap3::controls::Control;
    use std::collections::HashMap;

    const URL: &str = "ldaps://example.invalid";

    fn response(cookie: &[u8]) -> LdapResult {
        LdapResult {
            rc: 0,
            matched: String::new(),
            text: String::new(),
            refs: vec![],
            ctrls: vec![Control(
                None,
                PagedResults {
                    size: i32::MAX,
                    cookie: cookie.to_vec(),
                }
                .into(),
            )],
        }
    }

    #[test]
    fn decoder_accepts_only_bounded_complete_paging_values() {
        for cookie in [vec![], vec![0, 0xff], vec![7; MAX_COOKIE_BYTES]] {
            let result = response(&cookie);
            assert_eq!(response_cookie(&result).unwrap(), cookie);
        }
        let oversized = response(&vec![1; MAX_COOKIE_BYTES + 1]);
        assert!(response_cookie(&oversized).is_err());

        let valid = [0x30, 0x05, 0x02, 0x01, 0x00, 0x04, 0x00];
        assert!(decode_cookie(&valid).unwrap().is_empty());
        for truncated in 0..valid.len() {
            assert!(decode_cookie(&valid[..truncated]).is_err());
        }
        for malformed in [
            vec![0x31, 5, 2, 1, 0, 4, 0],          // wrong sequence
            vec![0x30, 0x80, 2, 1, 0, 4, 0, 0, 0], // indefinite
            vec![0x30, 0xff],                      // excessive length bytes
            vec![0x30, 0x88, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff],
            vec![0x30, 5, 3, 1, 0, 4, 0],    // wrong integer tag
            vec![0x30, 5, 2, 1, 0x80, 4, 0], // negative
            vec![0x30, 9, 2, 5, 0, 0x80, 0, 0, 0, 4, 0], // overflow
            vec![0x30, 6, 2, 2, 0, 0, 4, 0], // invalid INTEGER padding
            vec![0x30, 5, 2, 1, 0, 0x24, 0], // constructed string
            vec![0x30, 5, 2, 1, 0, 5, 0],    // wrong cookie tag
            vec![0x30, 7, 2, 1, 0, 4, 0, 5, 0], // extra sequence component
            vec![0x30, 5, 2, 1, 0, 4, 0, 5, 0], // trailing bytes
        ] {
            assert!(decode_cookie(&malformed).is_err(), "{malformed:?}");
        }
    }

    #[test]
    fn response_requires_exactly_one_paging_control_and_value() {
        let mut result = response(b"");
        result.ctrls[0].1.val = None;
        assert!(response_cookie(&result).is_err());

        let mut result = response(b"");
        result.ctrls[0].1.ctype = "1.2.3.4".into();
        assert!(response_cookie(&result).is_err());

        let mut result = response(b"");
        result.ctrls.push(response(b"other").ctrls.remove(0));
        assert!(response_cookie(&result).is_err());

        let mut result = response(b"");
        result.ctrls.push(Control(
            None,
            RawControl {
                ctype: "1.2.3.4".into(),
                crit: false,
                val: None,
            },
        ));
        assert!(response_cookie(&result).unwrap().is_empty());
    }

    #[test]
    fn request_uses_exact_opaque_cookie_and_capability_based_domain_scope() {
        let mut pages = DirectoryPages::default();
        let initial = pages.request_controls(false).unwrap();
        assert_eq!(initial.len(), 1);
        assert!(initial[0].crit);
        assert_eq!(initial[0].ctype, PAGED_RESULTS_OID);
        assert!(decode_cookie(initial[0].val.as_deref().unwrap())
            .unwrap()
            .is_empty());

        let cookie = [0, 0xff, 0x13];
        assert!(!pages.complete_page(URL, &response(&cookie)).unwrap());
        let next = pages.request_controls(true).unwrap();
        assert_eq!(next.len(), 2);
        assert_eq!(
            decode_cookie(next[0].val.as_deref().unwrap()).unwrap(),
            cookie
        );
        assert_eq!(next[1].ctype, DOMAIN_SCOPE_OID);
        assert!(next[1].crit && next[1].val.is_none());
        assert!(pages.complete_page(URL, &response(b"")).unwrap());
        assert!(pages.request_controls(false).is_err());
        assert!(pages.into_users().unwrap().is_empty());

        let mut entry = SearchEntry {
            dn: String::new(),
            attrs: HashMap::new(),
            bin_attrs: HashMap::new(),
        };
        assert!(!advertises_domain_scope(&entry));
        entry
            .attrs
            .insert("supportedCONTROL".into(), vec![PAGED_RESULTS_OID.into()]);
        assert!(!advertises_domain_scope(&entry));
        entry
            .attrs
            .get_mut("supportedCONTROL")
            .unwrap()
            .push(DOMAIN_SCOPE_OID.into());
        assert!(advertises_domain_scope(&entry));
    }

    #[test]
    fn explicit_global_catalog_ports_preserve_cross_context_searches() {
        for url in [
            "ldap://dc.example.invalid:3268",
            "ldaps://dc.example.invalid:3269",
            "ldap://[2001:db8::1]:3268",
        ] {
            assert!(is_explicit_global_catalog(url), "{url}");
        }
        for url in [
            "ldap://dc.example.invalid",
            "ldaps://dc.example.invalid:636",
            "ldap://dc.example.invalid:389",
            "ldap://dc.example.invalid:12345",
            "ldap://dc.example.invalid/path:3268",
        ] {
            assert!(!is_explicit_global_catalog(url), "{url}");
        }
    }

    #[test]
    fn incomplete_empty_and_page_caps_are_fail_closed() {
        let mut empty = DirectoryPages::default();
        for _ in 0..MAX_EMPTY_PAGES {
            assert!(!empty
                .complete_page(URL, &response(b"same opaque cookie"))
                .unwrap());
        }
        assert!(empty
            .complete_page(URL, &response(b"same opaque cookie"))
            .is_err());
        assert!(empty.request_controls(false).is_err());
        assert!(empty.complete_page(URL, &response(b"")).is_err());
        assert!(empty.into_users().is_err());

        let mut pages = DirectoryPages {
            completed_pages: MAX_PAGES - 1,
            ..Default::default()
        };
        assert!(pages.request_controls(false).is_ok());
        assert!(pages.complete_page(URL, &response(b"nonterminal")).is_err());
        assert!(pages.into_users().is_err());

        let mut last = DirectoryPages {
            completed_pages: MAX_PAGES - 1,
            ..Default::default()
        };
        assert!(last.complete_page(URL, &response(b"")).unwrap());
        assert!(last.into_users().is_ok());

        let mut unfinished = DirectoryPages::default();
        assert!(!unfinished
            .complete_page(URL, &response(b"pending"))
            .unwrap());
        assert!(unfinished.into_users().is_err());
    }
}
