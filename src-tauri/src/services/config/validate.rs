//! Validation and normalization of configuration input data.

use crate::error::AppError;
use url::Url;

use super::model::{default_language, default_theme, LdapOrgConfig, LdapOrgInput, OrgGroup};

pub(super) fn validate_orgs(inputs: Vec<LdapOrgInput>) -> Result<Vec<LdapOrgConfig>, AppError> {
    let mut configs = Vec::with_capacity(inputs.len());
    let mut seen = std::collections::HashSet::new();

    for input in inputs {
        // Extra spaces are collapsed: "AO  Kombinat" and "AO Kombinat" are
        // one organization; there must be no invisible duplicates in filters.
        let organization = crate::services::tokens::collapse_spaces(input.organization.trim());
        if organization.is_empty() {
            return Err(AppError::Validation(
                "Название организации не может быть пустым".into(),
            ));
        }
        if !seen.insert(organization.to_lowercase()) {
            return Err(AppError::Validation(format!(
                "Организация «{organization}» указана дважды"
            )));
        }

        let ldap_url = input.ldap_url.trim().to_string();
        validate_ldap_urls(&ldap_url)?;

        configs.push(LdapOrgConfig {
            organization,
            ldap_url,
            base_dn: input.base_dn.trim().to_string(),
            bind_dn: input
                .bind_dn
                .map(|v| v.trim().to_string())
                .filter(|v| !v.is_empty()),
            use_start_tls: input.use_start_tls,
            allow_invalid_tls: input.allow_invalid_tls,
            use_integrated_auth: input.use_integrated_auth,
            has_password: false, // filled when loading from the keyring
        });
    }
    Ok(configs)
}

fn validate_ldap_urls(ldap_url: &str) -> Result<(), AppError> {
    let urls: Vec<&str> = ldap_url
        .split([',', ';'])
        .map(str::trim)
        .filter(|url| !url.is_empty())
        .collect();

    for url in urls {
        // Case-sensitive: the url crate lowercases schemes, so LDAP:// would
        // pass Url::parse but must be rejected (strict prefix requirement).
        if !(url.starts_with("ldap://") || url.starts_with("ldaps://")) {
            return Err(AppError::Validation(
                "Адрес сервера должен начинаться с ldap:// или ldaps://".into(),
            ));
        }

        let parsed = Url::parse(url)
            .map_err(|_| AppError::Validation("Некорректный адрес сервера LDAP".into()))?;

        if parsed
            .host()
            .is_none_or(|host| matches!(host, url::Host::Domain(domain) if domain.is_empty()))
        {
            return Err(AppError::Validation(
                "Адрес сервера должен содержать имя сервера".into(),
            ));
        }

        if !parsed.username().is_empty() || parsed.password().is_some() {
            return Err(AppError::Validation(
                "Адрес сервера не должен содержать логин или пароль".into(),
            ));
        }

        if parsed.query().is_some() || parsed.fragment().is_some() {
            return Err(AppError::Validation(
                "Адрес сервера не должен содержать параметры запроса или фрагмент".into(),
            ));
        }
    }

    Ok(())
}

pub(super) fn normalize_theme(value: &str) -> String {
    match value {
        "light" | "dark" | "system" => value.to_string(),
        _ => default_theme(),
    }
}

pub(super) fn normalize_language(value: &str) -> String {
    match value {
        "ru" | "en" => value.to_string(),
        _ => default_language(),
    }
}

/// Validation and normalization of organization groups (union filters).
///
/// As for AD organizations: empty names are invalid; duplicate names and
/// identifiers are rejected; the group composition is reduced to non-empty
/// unique names. An empty organization within a group is not an error
/// (the frontend may have sent a draft chip), but an empty group name is a
/// validation error: without a name the filter cannot be distinguished from another.
pub(super) fn validate_org_groups(groups: Vec<OrgGroup>) -> Result<Vec<OrgGroup>, AppError> {
    let mut validated = Vec::with_capacity(groups.len());
    let mut seen_ids = std::collections::HashSet::new();
    let mut seen_names = std::collections::HashSet::new();

    for group in groups {
        let id = group.id.trim().to_string();
        if id.is_empty() {
            return Err(AppError::Validation(
                "Идентификатор группы организаций не может быть пустым".into(),
            ));
        }
        if !seen_ids.insert(id.to_lowercase()) {
            return Err(AppError::Validation(format!(
                "Группа с идентификатором «{id}» указана дважды"
            )));
        }
        let name = crate::services::tokens::collapse_spaces(group.name.trim());
        if name.is_empty() {
            return Err(AppError::Validation(
                "Название группы организаций не может быть пустым".into(),
            ));
        }
        if !seen_names.insert(name.to_lowercase()) {
            return Err(AppError::Validation(format!(
                "Группа организаций «{name}» указана дважды"
            )));
        }

        let mut orgs = Vec::with_capacity(group.orgs.len());
        let mut seen_orgs = std::collections::HashSet::new();
        for org in group.orgs {
            let org = crate::services::tokens::collapse_spaces(org.trim());
            if org.is_empty() || !seen_orgs.insert(org.to_lowercase()) {
                continue;
            }
            orgs.push(org);
        }
        validated.push(OrgGroup { id, name, orgs });
    }
    Ok(validated)
}

/// Binding the "KMAruda" tab to a group: the reference must point to
/// an existing group; otherwise the tab falls back to the first AD connection's
/// organization instead of an empty list.
pub(super) fn resolve_enterprise_group_id(
    groups: &[OrgGroup],
    id: Option<String>,
) -> Option<String> {
    let id = id?.trim().to_string();
    groups
        .iter()
        .find(|group| group.id.eq_ignore_ascii_case(&id))
        .map(|group| group.id.clone())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn group(id: &str, name: &str, orgs: &[&str]) -> OrgGroup {
        OrgGroup {
            id: id.into(),
            name: name.into(),
            orgs: orgs.iter().map(|o| (*o).to_string()).collect(),
        }
    }

    #[test]
    fn trims_and_deduplicates_group_content() {
        let validated = validate_org_groups(vec![group(
            " g1 ",
            "  КМАруда  ",
            &[" АО Комбинат ", "", "ао комбинат", "АО Комбинат", "Рудник"],
        )])
        .expect("valid group");
        assert_eq!(validated.len(), 1);
        assert_eq!(validated[0].id, "g1");
        assert_eq!(validated[0].name, "КМАруда");
        // The organization case matters (the display name), duplicates and empties are removed.
        assert_eq!(validated[0].orgs, vec!["АО Комбинат", "Рудник"]);
    }

    #[test]
    fn rejects_empty_and_duplicate_group_names() {
        assert!(validate_org_groups(vec![group("g1", "  ", &["АО"])]).is_err());
        assert!(validate_org_groups(vec![
            group("g1", "КМАруда", &["АО"]),
            group("g2", "кмаруда", &["ООО"]),
        ])
        .is_err());
        assert!(validate_org_groups(vec![
            group("g1", "КМАруда", &["АО"]),
            group(" g1 ", "Другая", &["ООО"]),
        ])
        .is_err());
        assert!(validate_org_groups(vec![group("", "КМАруда", &["АО"])]).is_err());
    }

    #[test]
    fn organization_names_collapse_spaces() {
        // "AO  Kombinat" and "AO Kombinat" are one organization: extra spaces
        // collapsed so no twins live in filters and groups.
        let configs = validate_orgs(vec![LdapOrgInput {
            organization: "  АО   Комбинат  КМАруда ".into(),
            ldap_url: "ldap://dc.kmaruda.ru".into(),
            base_dn: "DC=kmaruda,DC=ru".into(),
            bind_dn: None,
            use_start_tls: false,
            allow_invalid_tls: false,
            use_integrated_auth: true,
        }])
        .expect("valid");
        assert_eq!(configs[0].organization, "АО Комбинат КМАруда");
    }

    #[test]
    fn enterprise_group_id_must_reference_existing_group() {
        let groups = validate_org_groups(vec![group("g1", "КМАруда", &["АО"])]).expect("valid");
        assert_eq!(
            resolve_enterprise_group_id(&groups, Some("g1".into())),
            Some("g1".to_string())
        );
        assert_eq!(
            resolve_enterprise_group_id(&groups, Some("g2".into())),
            None
        );
        assert_eq!(resolve_enterprise_group_id(&groups, None), None);
    }

    #[test]
    fn validates_ldap_urls_scheme_and_host() {
        // Valid URLs pass
        assert!(validate_ldap_urls("ldap://dc.kmaruda.ru").is_ok());
        assert!(validate_ldap_urls("ldaps://dc1:636").is_ok());
        assert!(validate_ldap_urls("ldap://[::1]:389").is_ok());
        assert!(validate_ldap_urls("").is_ok());

        // Uppercase scheme rejected (case-sensitive prefix check)
        assert!(validate_ldap_urls("LDAP://dc").is_err());

        // Non-LDAP schemes rejected
        assert!(validate_ldap_urls("http://dc").is_err());
        assert!(validate_ldap_urls("https://dc").is_err());

        // Missing host rejected
        assert!(validate_ldap_urls("ldap://").is_err());
        assert!(validate_ldap_urls("ldap:///foo").is_err());

        // Userinfo rejected
        assert!(validate_ldap_urls("ldap://user:pass@dc").is_err());
        assert!(validate_ldap_urls("ldap://user@dc").is_err());

        // Multiple URLs validated (comma/semicolon separated)
        assert!(validate_ldap_urls("ldap://dc1, ldaps://dc2:636").is_ok());
        assert!(validate_ldap_urls("ldap://dc1; ldap://").is_err());
    }

    #[test]
    fn rejects_url_with_password_and_error_does_not_leak_it() {
        let err = validate_ldap_urls("ldap://admin:s3cr3tP@ssw0rd@dc.kmaruda.ru")
            .expect_err("must reject");
        let msg = format!("{err}");
        assert!(
            !msg.contains("s3cr3tP@ssw0rd"),
            "error message must not contain the password, got: {msg}"
        );
        assert!(
            !msg.contains("admin:s3cr3tP@ssw0rd"),
            "error message must not contain userinfo, got: {msg}"
        );
    }

    #[test]
    fn rejects_url_with_query_and_fragment() {
        let err =
            validate_ldap_urls("ldap://dc.kmaruda.ru?attr=uid").expect_err("must reject query");
        let msg = format!("{err}");
        assert!(
            !msg.contains("dc.kmaruda.ru"),
            "error message must not contain the host, got: {msg}"
        );

        let err2 =
            validate_ldap_urls("ldap://dc.kmaruda.ru#section").expect_err("must reject fragment");
        let msg2 = format!("{err2}");
        assert!(
            !msg2.contains("dc.kmaruda.ru"),
            "error message must not contain the host, got: {msg2}"
        );
    }

    #[test]
    fn error_messages_never_echo_raw_url() {
        // Scheme error
        let err = validate_ldap_urls("http://user:secret@dc").expect_err("must reject");
        let msg = format!("{err}");
        assert!(
            !msg.contains("secret"),
            "scheme error must not leak password"
        );
        assert!(!msg.contains("user"), "scheme error must not leak username");

        // Parse error (uppercase scheme)
        let err2 = validate_ldap_urls("LDAP://dc").expect_err("must reject");
        let msg2 = format!("{err2}");
        assert!(!msg2.contains("LDAP"), "parse error must not echo input");

        // Host error
        let err3 = validate_ldap_urls("ldap://").expect_err("must reject");
        let msg3 = format!("{err3}");
        assert!(!msg3.is_empty(), "host error must have a message");
    }
}
