//! Same-session AD identity and high-water discovery. Unavailable capability
//! permits a full-only refresh, never a reusable delta cursor.
use std::time::Duration;

use ldap3::exop::WhoAmI;
use ldap3::{Ldap, Scope, SearchEntry};
use sha2::{Digest, Sha256};

use crate::error::AppError;
use crate::services::directory_cursor::DirectoryIdentity;

use super::model::DirectoryCredentials;
use super::paging::is_explicit_global_catalog;
use super::parse::{decode_usn_changed, single_attribute_bytes};

const WHOAMI_OID: &str = "1.3.6.1.4.1.4203.1.11.3";
const ROOT_ATTRIBUTES: &[&str] = &[
    "dnsHostName",
    "dsServiceName",
    "highestCommittedUSN",
    "isSynchronized",
    "supportedExtension",
];

fn invalid_identity() -> AppError {
    AppError::LdapProtocol("Invalid LDAP directory identity response".into())
}

pub(super) fn verified_display_transport(
    credentials: &DirectoryCredentials<'_>,
    selected_url: &str,
) -> bool {
    !credentials.allow_invalid_tls
        && url::Url::parse(selected_url).ok().is_some_and(|url| {
            url.scheme() == "ldaps" || (url.scheme() == "ldap" && credentials.use_start_tls)
        })
}

pub(super) fn eligible_transport(
    credentials: &DirectoryCredentials<'_>,
    selected_url: &str,
) -> bool {
    verified_display_transport(credentials, selected_url)
        && !is_explicit_global_catalog(selected_url)
}

fn scalar<'a>(entry: &'a SearchEntry, name: &str) -> Result<Option<&'a [u8]>, AppError> {
    single_attribute_bytes(entry, name).map_err(|_| invalid_identity())
}

fn bounded_text(value: &[u8], limit: usize) -> Result<&str, AppError> {
    let text = std::str::from_utf8(value).map_err(|_| invalid_identity())?;
    if text.is_empty() || text.len() > limit || text.chars().any(char::is_control) {
        return Err(invalid_identity());
    }
    Ok(text)
}

struct RootIdentity {
    dns: String,
    service_dn: String,
    watermark: i64,
}

fn parse_root(entry: &SearchEntry) -> Result<Option<RootIdentity>, AppError> {
    let synchronized = scalar(entry, "isSynchronized")?;
    if let Some(value) = synchronized {
        if value.eq_ignore_ascii_case(b"FALSE") {
            return Err(AppError::LdapProtocol(
                "LDAP directory is not synchronized".into(),
            ));
        }
        if !value.eq_ignore_ascii_case(b"TRUE") {
            return Err(invalid_identity());
        }
    }
    let dns = scalar(entry, "dnsHostName")?
        .map(|value| -> Result<String, AppError> {
            let name = bounded_text(value, 254)?;
            let name = name.strip_suffix('.').unwrap_or(name);
            if name.trim().is_empty() {
                return Err(invalid_identity());
            }
            Ok(name.to_ascii_lowercase())
        })
        .transpose()?;
    let service_dn = scalar(entry, "dsServiceName")?
        .map(|value| bounded_text(value, 4096).map(str::to_owned))
        .transpose()?;
    let watermark = scalar(entry, "highestCommittedUSN")?
        .map(|value| decode_usn_changed(value).ok_or_else(invalid_identity))
        .transpose()?;
    let (Some(dns), Some(service_dn), Some(watermark), Some(_)) =
        (dns, service_dn, watermark, synchronized)
    else {
        return Ok(None);
    };

    Ok(Some(RootIdentity {
        dns,
        service_dn,
        watermark,
    }))
}

fn advertises_whoami(entry: &SearchEntry) -> bool {
    entry.attrs.iter().any(|(name, values)| {
        name.eq_ignore_ascii_case("supportedExtension")
            && values.iter().any(|value| value == WHOAMI_OID)
    })
}

fn display_digest(authzid: &str) -> [u8; 32] {
    let mut hash = Sha256::new();
    hash.update(b"phonebook/directory-display-principal/v1\0");
    hash.update((authzid.len() as u64).to_le_bytes());
    hash.update(authzid.as_bytes());
    hash.finalize().into()
}

fn parse_invocation(entry: &SearchEntry) -> Result<Option<[u8; 16]>, AppError> {
    scalar(entry, "invocationId")?
        .map(|value| value.try_into().map_err(|_| invalid_identity()))
        .transpose()
}

fn parse_authzid(value: Option<&[u8]>) -> Result<Option<&str>, AppError> {
    let Some(value) = value else {
        return Err(invalid_identity());
    };
    if value.is_empty() {
        // An anonymous bind cannot establish reusable authenticated ownership.
        return Ok(None);
    }
    let text = bounded_text(value, 4096)?;
    if text
        .strip_prefix("u:")
        .or_else(|| text.strip_prefix("dn:"))
        .is_none_or(|id| id.trim().is_empty())
    {
        return Err(invalid_identity());
    }
    Ok(Some(text))
}

fn digest_identity(root: &RootIdentity, invocation: &[u8; 16], authzid: &str) -> DirectoryIdentity {
    let mut hash = Sha256::new();
    hash.update(b"phonebook/ad-directory-cursor/v2\0");
    for value in [
        root.dns.as_bytes(),
        root.service_dn.as_bytes(),
        invocation.as_slice(),
        authzid.as_bytes(),
    ] {
        hash.update((value.len() as u64).to_le_bytes());
        hash.update(value);
    }
    DirectoryIdentity {
        digest: hash.finalize().into(),
        watermark: root.watermark,
    }
}

/// A metadata base query must produce at most one entry and a complete result.
/// Missing/unsupported metadata is not a failure of the user's full search.
async fn read_base(
    ldap: &mut Ldap,
    timeout: Duration,
    base: &str,
    attrs: &[&str],
) -> Result<Option<SearchEntry>, AppError> {
    let Ok(mut stream) = ldap
        .with_timeout(timeout)
        .streaming_search(base, Scope::Base, "(objectClass=*)", attrs)
        .await
    else {
        return Ok(None);
    };
    let mut result = match stream.next().await {
        Ok(Some(entry)) if !entry.is_ref() && !entry.is_intermediate() => {
            match stream.next().await {
                Ok(None) => Ok(Some(SearchEntry::construct(entry))),
                Ok(Some(_)) => Err(invalid_identity()),
                Err(_) => Ok(None),
            }
        }
        Ok(Some(entry)) if entry.is_ref() => Ok(None),
        Ok(Some(_)) => Err(invalid_identity()),
        Ok(None) | Err(_) => Ok(None),
    };
    let id = stream.ldap_handle().last_id();
    let completion = stream.finish().await;
    if completion.rc != 0 || !completion.refs.is_empty() {
        // Includes unavailable/unsupported queries and early-stream errors.
        let _ = stream.ldap_handle().abandon(id).await;
        if result.is_ok() {
            result = Ok(None);
        }
    } else if result.is_err() {
        let _ = stream.ldap_handle().abandon(id).await;
    }
    result
}

/// Display identity is independent of cursor capability. GC and a server
/// without readable NTDS metadata can still establish a same-session
/// authenticated display principal on verified TLS.
#[derive(Default)]
pub(super) struct IdentityProbe {
    pub(super) principal: Option<[u8; 32]>,
    pub(super) cursor: Option<DirectoryIdentity>,
}

pub(super) async fn probe(
    ldap: &mut Ldap,
    timeout: Duration,
    reusable_cursor: bool,
) -> Result<IdentityProbe, AppError> {
    let Some(entry) = read_base(ldap, timeout, "", ROOT_ATTRIBUTES).await? else {
        return Ok(IdentityProbe::default());
    };
    // Validate AD cursor metadata only for eligible non-GC endpoints. A
    // complete generic/GC result can establish display auth without an USN.
    let root = if reusable_cursor {
        parse_root(&entry)?
    } else {
        None
    };
    if !advertises_whoami(&entry) {
        return Ok(IdentityProbe::default());
    }
    let Ok(result) = ldap.with_timeout(timeout).extended(WhoAmI).await else {
        return Ok(IdentityProbe::default());
    };
    if result.1.rc != 0 || !result.1.refs.is_empty() {
        return Ok(IdentityProbe::default());
    }
    if result
        .0
        .name
        .as_deref()
        .is_some_and(|oid| oid != WHOAMI_OID)
    {
        return Err(invalid_identity());
    }
    let Some(authzid) = parse_authzid(result.0.val.as_deref())? else {
        return Ok(IdentityProbe::default());
    };
    let principal = Some(display_digest(authzid));
    let cursor = if let Some(root) = root {
        if let Some(ntds) = read_base(ldap, timeout, &root.service_dn, &["invocationId"]).await? {
            parse_invocation(&ntds)?.map(|invocation| digest_identity(&root, &invocation, authzid))
        } else {
            None
        }
    } else {
        None
    };
    Ok(IdentityProbe { principal, cursor })
}
#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    fn root() -> SearchEntry {
        SearchEntry {
            dn: String::new(),
            attrs: HashMap::from([
                ("dnsHostName".into(), vec!["DC.example.invalid.".into()]),
                (
                    "dsServiceName".into(),
                    vec!["CN=NTDS Settings,CN=Fixture".into()],
                ),
                ("highestCommittedUSN".into(), vec!["12345678".into()]),
                ("isSynchronized".into(), vec!["TRUE".into()]),
                ("supportedExtension".into(), vec![WHOAMI_OID.into()]),
            ]),
            bin_attrs: HashMap::new(),
        }
    }

    #[test]
    fn metadata_distinguishes_unavailable_from_invalid_identity() {
        let mut entry = root();
        let parsed = parse_root(&entry).unwrap().unwrap();
        assert_eq!(parsed.dns, "dc.example.invalid");
        assert_eq!(parsed.watermark, 12_345_678);
        assert!(advertises_whoami(&entry));
        entry.attrs.remove("dnsHostName");
        assert!(parse_root(&entry).unwrap().is_none());
        entry
            .attrs
            .insert("isSynchronized".into(), vec!["FALSE".into()]);
        assert!(parse_root(&entry).is_err());
        let mut entry = root();
        entry.attrs.insert(
            "highestCommittedUSN".into(),
            vec!["9223372036854775808".into()],
        );
        assert!(parse_root(&entry).is_err());

        let mut ntds = SearchEntry {
            dn: String::new(),
            attrs: HashMap::new(),
            bin_attrs: HashMap::new(),
        };
        assert!(parse_invocation(&ntds).unwrap().is_none());
        ntds.bin_attrs
            .insert("invocationID".into(), vec![vec![42; 16]]);
        assert_eq!(parse_invocation(&ntds).unwrap(), Some([42; 16]));
        ntds.bin_attrs
            .insert("invocationID".into(), vec![vec![42; 15]]);
        assert!(parse_invocation(&ntds).is_err());
        assert_eq!(
            parse_authzid(Some(b"u:EXAMPLE\\fixture")).unwrap(),
            Some("u:EXAMPLE\\fixture")
        );
        assert!(parse_authzid(Some(b"")).unwrap().is_none());
        assert!(parse_authzid(None).is_err());
        assert!(parse_authzid(Some(&[0xff])).is_err());
    }

    #[test]
    fn digest_binds_controller_invocation_and_actual_authzid_not_watermark() {
        let mut parsed = parse_root(&root()).unwrap().unwrap();
        let first = digest_identity(&parsed, &[1; 16], "u:EXAMPLE\\fixture");
        parsed.watermark += 1;
        assert!(first.digest == digest_identity(&parsed, &[1; 16], "u:EXAMPLE\\fixture").digest);
        assert!(first.digest != digest_identity(&parsed, &[2; 16], "u:EXAMPLE\\fixture").digest);
        assert!(first.digest != digest_identity(&parsed, &[1; 16], "u:EXAMPLE\\different").digest);
        parsed.dns = "other.example.invalid".into();
        assert!(first.digest != digest_identity(&parsed, &[1; 16], "u:EXAMPLE\\fixture").digest);
    }

    #[test]
    fn reusable_cursor_requires_verified_tls_and_non_gc_endpoint() {
        let mut credentials = DirectoryCredentials {
            ldap_url: "ldap://dc.example.invalid",
            base_dn: "DC=example",
            bind_dn: None,
            password: None,
            use_start_tls: false,
            allow_invalid_tls: false,
            use_integrated_auth: true,
            connect_timeout_secs: 30,
            operation_timeout_secs: 30,
        };
        assert!(!eligible_transport(
            &credentials,
            "ldap://dc.example.invalid"
        ));
        assert!(eligible_transport(
            &credentials,
            "ldaps://dc.example.invalid"
        ));
        credentials.use_start_tls = true;
        assert!(eligible_transport(
            &credentials,
            "ldap://dc.example.invalid"
        ));
        assert!(!eligible_transport(
            &credentials,
            "ldaps://dc.example.invalid:3269"
        ));
        assert!(verified_display_transport(
            &credentials,
            "ldaps://dc.example.invalid:3269"
        ));
        credentials.allow_invalid_tls = true;
        assert!(!eligible_transport(
            &credentials,
            "ldaps://dc.example.invalid"
        ));
    }
}
