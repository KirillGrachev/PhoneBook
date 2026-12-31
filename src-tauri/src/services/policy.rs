//! Sync decision rules (pure logic, no Tauri).

use crate::services::config::{AppConfig, LdapOrgConfig};
use crate::services::db::{unix_now, Db};

/// An organization is considered configured if the server and Base DN are specified.
pub fn is_configured(org: &LdapOrgConfig) -> bool {
    !org.ldap_url.trim().is_empty() && !org.base_dn.trim().is_empty()
}

/// Whether background sync is needed:
/// there is a configured source whose last successful selection is missing or stale.
pub fn needs_sync(db: &Db, config: &AppConfig) -> bool {
    if config.test_mode {
        return false;
    }
    let configured: Vec<&LdapOrgConfig> = config
        .ldap_configs
        .iter()
        .filter(|org| is_configured(org))
        .collect();
    if configured.is_empty() {
        return false;
    }
    let metas = db.sync_meta().unwrap_or_default();
    let now = unix_now();

    configured.iter().any(|org| {
        let last = metas
            .iter()
            .find(|meta| meta.organization == org.organization)
            .and_then(|meta| meta.last_sync_at);
        let visible = db
            .current_display_owner(&org.organization)
            .ok()
            .flatten()
            .is_some();
        organization_due(
            if visible { last } else { None },
            config.sync_interval_hours,
            now,
        )
    })
}

/// A successful empty directory is still fresh. Evaluate each source on its
/// own schedule so an offline neighbor cannot force repeated full selections.
pub(crate) fn organization_due(last_sync: Option<i64>, interval_hours: u32, now: i64) -> bool {
    let interval = i64::from(interval_hours.clamp(1, 168)) * 3600;
    last_sync.is_none_or(|last| now.saturating_sub(last) >= interval)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::services::db::UserRecord;

    fn config_with_org(url: &str, base: &str) -> AppConfig {
        AppConfig {
            ldap_configs: vec![LdapOrgConfig {
                organization: "Org".into(),
                ldap_url: url.into(),
                base_dn: base.into(),
                bind_dn: None,
                use_start_tls: false,
                allow_invalid_tls: false,
                use_integrated_auth: true,
                has_password: false,
            }],
            ..Default::default()
        }
    }

    fn record(guid: &str) -> UserRecord {
        UserRecord {
            object_guid: guid.into(),
            sam_account_name: None,
            first_name: None,
            last_name: None,
            middle_name: None,
            display_name: "Иванов".into(),
            sort_key: "иванов".into(),
            title: None,
            department: None,
            company: Some("Org".into()),
            office: None,
            email: None,
            ip_phone: None,
            phone_external: None,
            phone_mobile: None,
            manager: None,
            manager_guid: None,
            pager: None,
            usn_changed: None,
            tokens: String::new(),
            photo: None,
        }
    }

    #[test]
    fn needs_sync_on_empty_cache() {
        let db = Db::open_in_memory().expect("db");
        assert!(needs_sync(&db, &config_with_org("ldap://dc", "DC=x")));
    }

    #[test]
    fn no_sync_after_fresh_sync() {
        let db = Db::open_in_memory().expect("db");
        db.replace_org_users("Org", &[record("g1")]).expect("sync");
        assert!(!needs_sync(&db, &config_with_org("ldap://dc", "DC=x")));
    }

    #[test]
    fn successful_empty_directory_is_fresh_and_due_is_per_source() {
        let db = Db::open_in_memory().unwrap();
        let mut config = config_with_org("ldap://dc", "DC=x");
        config.sync_interval_hours = 1;
        db.replace_org_users("Org", &[]).unwrap();
        assert_eq!(db.count().unwrap(), 0);
        assert!(!needs_sync(&db, &config));
        let now = unix_now();
        let fresh = db.sync_meta().unwrap()[0].last_sync_at;
        assert!(!organization_due(fresh, 1, now));
        assert!(organization_due(None, 1, now));
        assert!(organization_due(Some(now - 3600), 1, now));
        let mut other = config.ldap_configs[0].clone();
        other.organization = "Offline neighbor".into();
        config.ldap_configs.push(other);
        assert!(needs_sync(&db, &config));
        assert!(!organization_due(fresh, 1, now));
    }

    #[test]
    fn no_sync_without_configuration() {
        let db = Db::open_in_memory().expect("db");
        assert!(!needs_sync(&db, &AppConfig::default()));
        assert!(
            !needs_sync(&db, &config_with_org("", "DC=x")),
            "пустой URL — не настроено"
        );
    }

    #[test]
    fn no_sync_in_test_mode() {
        let db = Db::open_in_memory().expect("db");
        let config = AppConfig {
            test_mode: true,
            ..config_with_org("ldap://dc", "DC=x")
        };
        assert!(!needs_sync(&db, &config));
    }

    #[test]
    fn syncs_when_interval_expired() {
        let db = Db::open_in_memory().expect("db");
        db.replace_org_users("Org", &[record("g1")]).expect("sync");

        // We artificially "age" the synchronization mark.
        {
            let conn = std::sync::Arc::clone(db.conn_for_tests());
            let guard = conn.lock().expect("lock");
            guard
                .execute(
                    "UPDATE sync_meta SET last_sync_at = ?1
                     WHERE source_id = (SELECT id FROM sources WHERE name = 'Org')",
                    [unix_now() - 48 * 3600],
                )
                .expect("update");
        }

        let config = AppConfig {
            sync_interval_hours: 24,
            ..config_with_org("ldap://dc", "DC=x")
        };
        assert!(
            needs_sync(&db, &config),
            "кэш старше интервала — нужна синхронизация"
        );
    }
}

#[cfg(test)]
mod hidden_source_tests {
    use super::*;
    #[test]
    fn fresh_metadata_cannot_skip_a_hidden_source() {
        let db = Db::open_in_memory().unwrap();
        let config = AppConfig {
            ldap_configs: vec![LdapOrgConfig {
                organization: "Fixture".into(),
                ldap_url: "ldaps://directory.invalid".into(),
                base_dn: "DC=fixture".into(),
                bind_dn: None,
                use_start_tls: false,
                allow_invalid_tls: false,
                use_integrated_auth: true,
                has_password: false,
            }],
            ..Default::default()
        };
        db.replace_org_users("Fixture", &[]).unwrap();
        assert!(!needs_sync(&db, &config));
        db.hide_directory_source("Fixture").unwrap();
        assert!(needs_sync(&db, &config));
    }
}
