//! Application configuration and secret store.
//!
//! Principles:
//! * `config.json` is an AES-256-GCM container (`KMPBCFG1`) written atomically
//!   (temp file + rename), so no readable settings ever reach disk.
//! * LDAP bind account passwords **never** end up in `config.json`,
//!   nor into the frontend. They are stored in the system secret store
//!   (Windows Credential Manager / macOS Keychain / Secret Service),
//!   while the configuration carries only the `hasPassword` flag.
//! * When an organization is deleted, its secret is guaranteed to be removed from the keyring.
pub(crate) mod annotations;
pub(crate) mod crypto;
mod embedded;
pub(crate) mod evidence;
mod exchange_contract;
mod model;
mod ownership;
pub(crate) mod share;
pub(crate) mod store;
mod validate;

pub use model::{AppConfig, LdapOrgConfig, LdapOrgInput, SaveConfigRequest};
pub use share::{ConfigShareFile, OrgGroupsShareFile, CONFIG_SHARE_FILE_NAME, SHARE_FILE_NAME};
pub use store::ConfigStore;

#[cfg(test)]
mod tests {
    use std::fs;

    use crate::error::AppError;

    use super::validate::{normalize_language, normalize_theme, validate_orgs};
    use super::*;

    #[test]
    fn defaults_are_applied_to_partial_json() {
        // An old-format config: no new fields — serialization must not fail.
        let json = r#"{ "theme": "dark", "language": "en" }"#;
        let config: AppConfig = serde_json::from_str(json).expect("parse");
        assert_eq!(config.theme, "dark");
        assert_eq!(config.language, "en");
        assert!(!config.global_mode);
        assert!(config.ldap_configs.is_empty());
        assert_eq!(config.sync_interval_hours, 24);
        assert!(config.animations_enabled);
        assert!(config.show_avatars);
    }

    #[test]
    fn config_is_encrypted_on_disk() {
        let dir = std::env::temp_dir().join(format!(
            "kma-cfg-encrypted-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .expect("time")
                .as_nanos()
        ));
        fs::create_dir_all(&dir).expect("temp dir");
        let path = dir.join("config.json");
        fs::write(
            &path,
            r#"{ "theme": "dark", "ldapConfigs": [{ "organization": "Secret Org", "ldapUrl": "ldap://dc.internal", "baseDn": "DC=internal", "useIntegratedAuth": true }] }"#,
        )
        .expect("legacy config");

        let loaded = ConfigStore::load(&dir).expect("migrating load");
        assert_eq!(loaded.theme, "dark");
        let raw = fs::read(&path).expect("encrypted config");
        assert!(super::crypto::is_encrypted(&raw));
        assert!(!String::from_utf8_lossy(&raw).contains("Secret Org"));
        assert!(!path.with_extension("json.tmp").exists());

        let again = ConfigStore::load_from_disk(&path).expect("encrypted reload");
        assert_eq!(again.ldap_configs[0].organization, "Secret Org");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn corrupt_json_falls_back_to_defaults() {
        let dir = std::env::temp_dir().join(format!("kma-cfg-test-{}", std::process::id()));
        let _ = fs::create_dir_all(&dir);
        let path = dir.join("config.json");
        fs::write(&path, "{ not json !!").expect("write");

        let config = ConfigStore::load_from_disk(&path).expect("load corrupt config");
        assert_eq!(config.theme, "system");
        assert!(path.with_extension("json.corrupt").exists(), "бэкап создан");

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn validates_org_inputs() {
        let ok = validate_orgs(vec![LdapOrgInput {
            organization: "  КМАруда ".into(),
            ldap_url: "LDAP://dc1.kmaruda.ru".into(),
            base_dn: " DC=kmaruda,DC=ru ".into(),
            bind_dn: Some("  ".into()),
            use_start_tls: false,
            allow_invalid_tls: false,
            use_integrated_auth: true,
        }]);
        // Is the LDAP URL case-insensitive in the scheme? We require a strict prefix —
        // therefore uppercase must be rejected.
        assert!(ok.is_err(), "схема в верхнем регистре отклоняется");

        let ok = validate_orgs(vec![LdapOrgInput {
            organization: "  КМАруда ".into(),
            ldap_url: "ldap://dc1.kmaruda.ru".into(),
            base_dn: " DC=kmaruda,DC=ru ".into(),
            bind_dn: Some("  ".into()),
            use_start_tls: false,
            allow_invalid_tls: false,
            use_integrated_auth: true,
        }])
        .expect("valid");
        assert_eq!(ok[0].organization, "КМАруда");
        assert_eq!(ok[0].base_dn, "DC=kmaruda,DC=ru");
        assert_eq!(ok[0].bind_dn, None, "пустой bind_dn нормализуется в None");

        let dup = validate_orgs(vec![
            LdapOrgInput {
                organization: "Org".into(),
                ldap_url: String::new(),
                base_dn: String::new(),
                bind_dn: None,
                use_start_tls: false,
                allow_invalid_tls: false,
                use_integrated_auth: true,
            },
            LdapOrgInput {
                organization: "org".into(),
                ldap_url: String::new(),
                base_dn: String::new(),
                bind_dn: None,
                use_start_tls: false,
                allow_invalid_tls: false,
                use_integrated_auth: true,
            },
        ]);
        assert!(
            matches!(dup, Err(AppError::Validation(_))),
            "дубликаты отклоняются"
        );
    }

    #[test]
    fn normalizes_theme_and_language() {
        assert_eq!(normalize_theme("dark"), "dark");
        assert_eq!(normalize_theme("hacker"), "system");
        assert_eq!(normalize_language("en"), "en");
        assert_eq!(normalize_language("de"), "de");
        assert_eq!(normalize_language("PT-PT"), "pt");
        assert_eq!(normalize_language("az-Latn-AZ"), "az");
        assert_eq!(normalize_language("uz_Latn_UZ"), "uz");
        assert_eq!(normalize_language("es-419"), "es");
        assert_eq!(normalize_language("zz"), "en");
        assert_eq!(normalize_language("de-DE-extra"), "en");
        for code in [
            "az", "be", "bg", "cs", "da", "de", "el", "en", "es", "et", "fi", "fr", "ga", "hr",
            "hu", "hy", "it", "ka", "kk", "ky", "lt", "lv", "mt", "nl", "pl", "pt", "ro", "ru",
            "sk", "sl", "sv", "tg", "tk", "uk", "uz",
        ] {
            assert_eq!(normalize_language(code), code);
            let config = AppConfig {
                language: code.to_string(),
                ..AppConfig::default()
            };
            let rendered = super::share::ConfigShareFile::new(config)
                .render()
                .expect("export");
            let imported = super::share::ConfigShareFile::parse(&rendered).expect("import");
            assert_eq!(imported.language, code);
        }
    }

    #[test]
    fn config_save_load_preserves_all_35_ui_languages_in_default_and_managed() {
        let dir = std::env::temp_dir().join(format!(
            "phonebook-ui35-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .expect("clock")
                .as_nanos()
        ));
        fs::create_dir(&dir).expect("isolated language test directory");
        let mut cases: Vec<(&str, &str)> = [
            "az", "be", "bg", "cs", "da", "de", "el", "en", "es", "et", "fi", "fr", "ga", "hr",
            "hu", "hy", "it", "ka", "kk", "ky", "lt", "lv", "mt", "nl", "pl", "pt", "ro", "ru",
            "sk", "sl", "sv", "tg", "tk", "uk", "uz",
        ]
        .into_iter()
        .map(|code| (code, code))
        .collect();
        cases.extend([("az-Latn-AZ", "az"), ("uz_Latn_UZ", "uz"), ("zz", "en")]);
        for (requested, expected) in cases {
            let request: SaveConfigRequest =
                serde_json::from_value(serde_json::json!({"language": requested}))
                    .expect("synthetic language request");
            let saved = ConfigStore::save(&dir, request).expect("save language");
            assert_eq!(saved.language, expected);
            let loaded = ConfigStore::load(&dir).expect("load language");
            assert_eq!(loaded.language, expected);
            assert_eq!(loaded.managed, cfg!(feature = "embedded-config"));
            #[cfg(feature = "embedded-config")]
            assert_eq!(loaded.managed_profile.as_deref(), Some("test-profile"));
            let disk = ConfigStore::load_from_disk(&ConfigStore::config_path(&dir))
                .expect("read local preference");
            assert_eq!(disk.language, expected);
            assert!(!disk.managed);
        }
        fs::remove_dir_all(&dir).expect("remove isolated language test directory");
    }

    #[cfg(feature = "embedded-config")]
    fn managed_temp_dir() -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "kma-embedded-test-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .expect("time")
                .as_nanos()
        ));
        fs::create_dir_all(&dir).expect("temp dir");
        dir
    }

    #[cfg(feature = "embedded-config")]
    #[test]
    fn managed_profile_overlays_admin_fields_and_keeps_user_fields() {
        let dir = managed_temp_dir();
        let path = dir.join("config.json");
        fs::write(
            &path,
            serde_json::json!({
                "theme": "light",
                "language": "ru",
                "savedContactIds": ["saved-1"],
                "ldapConfigs": [],
                "orgGroups": [],
                "enterpriseGroupId": null
            })
            .to_string(),
        )
        .expect("write local config");

        let config = ConfigStore::load(&dir).expect("load");
        assert!(config.managed);
        assert_eq!(config.managed_profile.as_deref(), Some("test-profile"));
        assert_eq!(config.managed_revision, Some(7));
        assert_eq!(config.theme, "light");
        assert_eq!(config.language, "ru");
        assert_eq!(config.saved_contact_ids, vec!["saved-1".to_string()]);
        assert_eq!(config.ldap_configs[0].organization, "Test KMAruda");
        assert_eq!(
            config.enterprise_group_id.as_deref(),
            Some("embedded-test-group")
        );

        let _ = fs::remove_dir_all(&dir);
    }

    #[cfg(feature = "embedded-config")]
    #[test]
    fn save_cannot_override_managed_fields() {
        let dir = managed_temp_dir();
        let request: SaveConfigRequest = serde_json::from_value(serde_json::json!({
            "theme": "dark",
            "language": "en",
            "ldapConfigs": [{
                "organization": "Local override",
                "ldapUrl": "ldap://local.test",
                "baseDn": "DC=local,DC=test",
                "useIntegratedAuth": true
            }],
            "orgGroups": [],
            "enterpriseGroupId": null
        }))
        .expect("request");

        let saved = ConfigStore::save(&dir, request).expect("save");
        assert!(saved.managed);
        assert_eq!(saved.ldap_configs[0].organization, "Test KMAruda");
        assert_eq!(saved.theme, "dark", "user theme is local");

        let disk =
            ConfigStore::load_from_disk(&ConfigStore::config_path(&dir)).expect("load disk config");
        assert!(!disk.managed, "managed flag is runtime-only");
        assert_eq!(disk.ldap_configs[0].organization, "Test KMAruda");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn legacy_config_key_is_migrated_on_load() {
        let dir = std::env::temp_dir().join(format!(
            "kma-cfg-legacy-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .expect("time")
                .as_nanos()
        ));
        fs::create_dir_all(&dir).expect("temp dir");
        let path = ConfigStore::config_path(&dir);

        let config = serde_json::json!({
            "theme": "dark",
            "language": "en",
            "ldapConfigs": []
        });
        let plaintext = serde_json::to_vec(&config).expect("serialize");
        let legacy_key = super::crypto::legacy_config_key(&path).expect("legacy key");
        let ciphertext = super::crypto::encrypt(&plaintext, &legacy_key).expect("legacy encrypt");
        fs::write(&path, &ciphertext).expect("write legacy ciphertext");

        let loaded = ConfigStore::load_from_disk(&path).expect("legacy migration load");
        assert_eq!(loaded.theme, "dark");
        assert!(
            !path.with_extension("json.tmp").exists(),
            "temp file removed"
        );

        let raw = fs::read(&path).expect("read migrated config");
        let derived_key = super::crypto::config_key(&path).expect("derived key");
        let decrypted =
            super::crypto::decrypt(&raw, &derived_key).expect("decrypt with derived key");
        let parsed: serde_json::Value = serde_json::from_slice(&decrypted).expect("parse json");
        assert_eq!(parsed["theme"], "dark");

        assert!(
            super::crypto::decrypt(&raw, &legacy_key).is_err(),
            "legacy key no longer works after migration"
        );

        let _ = fs::remove_dir_all(&dir);
    }
}
