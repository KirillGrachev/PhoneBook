//! Settings exchange files: transferring configuration between machines.
//!
//! Organization groups and all configuration live in the local `config.json`
//! (the SQLite cache is only a recoverable mirror of AD). Exchange files are a way
//! transfer these settings to another PC: export writes them to "Documents",
//! import reads and validates the format before applying it.
//!
//! The formats are self-documenting and versioned: the `format` marker protects against
//! accidental import of foreign JSON; `version` - against future-format files.
//! Secrets (LDAP passwords) never leave the machine in any format.

use std::collections::HashSet;
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

use crate::error::AppError;

use super::exchange_contract::{parse_config_share, ExchangeConfigError, MAX_EXCHANGE_BYTES};
use super::model::{AppConfig, OrgGroup};
use super::validate::validate_org_groups;

pub use super::exchange_contract::{ConfigShareFile, CONFIG_SHARE_FORMAT, CONFIG_SHARE_VERSION};

/// Format marker: importing foreign JSON is rejected with a clear error.
pub const SHARE_FORMAT: &str = "kmaruda-phonebook/org-groups";
/// Current format version.
pub const SHARE_VERSION: u32 = 1;
/// File name suggested when exporting.
pub const SHARE_FILE_NAME: &str = "kmaruda-org-groups.json";

/// Contents of the organization group exchange file.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OrgGroupsShareFile {
    /// Format marker ([`SHARE_FORMAT`]).
    pub format: String,
    /// Format version ([`SHARE_VERSION`]).
    pub version: u32,
    /// Export moment (unix seconds): a reference field for the recipient.
    #[serde(default)]
    pub exported_at: Option<i64>,
    /// Organization groups (union filters).
    pub groups: Vec<OrgGroup>,
    /// Group mark for the "KMAruda" tab on the source machine. May
    /// point to a group the recipient does not have after merging - then
    /// the mark is ignored; someone else's tab is not broken.
    #[serde(default)]
    pub enterprise_group_id: Option<String>,
}

impl OrgGroupsShareFile {
    /// Build an exchange file from the current configuration.
    pub fn new(groups: Vec<OrgGroup>, enterprise_group_id: Option<String>) -> Self {
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|duration| duration.as_secs() as i64)
            .unwrap_or(0);
        Self {
            format: SHARE_FORMAT.to_string(),
            version: SHARE_VERSION,
            exported_at: Some(now),
            groups,
            enterprise_group_id,
        }
        .normalized()
    }

    /// Parse and validate the exchange file contents.
    pub fn parse(content: &str) -> Result<Self, AppError> {
        if content.len() > MAX_EXCHANGE_BYTES {
            return Err(AppError::Config(format!(
                "Файл слишком большой ({} байт, максимум {} байт)",
                content.len(),
                MAX_EXCHANGE_BYTES
            )));
        }

        #[derive(Deserialize)]
        struct FormatProbe {
            #[serde(default)]
            format: Option<String>,
        }

        // The Organization groups screen is also a convenient place to pick a
        // full configuration export. Accept it and take only its groups
        // instead of failing with a confusing "missing field `groups`".
        if let Ok(probe) = serde_json::from_str::<FormatProbe>(content) {
            if probe.format.as_deref() == Some(CONFIG_SHARE_FORMAT) {
                let config = ConfigShareFile::parse(content)?;
                return Ok(Self::new(config.org_groups, config.enterprise_group_id));
            }
        }

        let mut file: Self = serde_json::from_str(content).map_err(|error| {
            AppError::Validation(format!(
                "Файл групп организаций не является корректным JSON (строка {}, столбец {})",
                error.line(),
                error.column()
            ))
        })?;
        file.validate_header()?;
        file.groups = validate_org_groups(file.groups)?;
        Ok(file)
    }

    fn validate_header(&self) -> Result<(), AppError> {
        if self.format != SHARE_FORMAT {
            return Err(AppError::Validation(
                "Это не файл групп организаций KMAruda PhoneBook".into(),
            ));
        }
        if self.version != SHARE_VERSION {
            return Err(AppError::Validation(format!(
                "Неподдерживаемая версия формата файла групп организаций ({})",
                self.version
            )));
        }
        Ok(())
    }

    /// Normalized form: whitespace trimmed, empty organizations removed,
    /// organization duplicates within the group are collapsed.
    fn normalized(mut self) -> Self {
        for group in &mut self.groups {
            group.name = group.name.trim().to_string();
            let mut seen: HashSet<String> = HashSet::new();
            group.orgs = group
                .orgs
                .iter()
                .map(|org| org.trim().to_string())
                .filter(|org| !org.is_empty())
                .filter(|org| seen.insert(org.clone()))
                .collect();
        }
        self
    }

    /// Pretty JSON for writing to the exchange file.
    pub fn render(&self) -> Result<String, AppError> {
        serde_json::to_string_pretty(self)
            .map_err(|_| AppError::Internal("не удалось сериализовать группы организаций".into()))
    }
}

/// File name suggested when exporting configuration.
pub const CONFIG_SHARE_FILE_NAME: &str = "kmaruda-config.json";

impl ConfigShareFile {
    /// Build an exchange file from the current configuration.
    pub fn new(config: AppConfig) -> Self {
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|duration| duration.as_secs() as i64)
            .unwrap_or(0);
        Self {
            format: CONFIG_SHARE_FORMAT.to_string(),
            version: CONFIG_SHARE_VERSION,
            exported_at: Some(now),
            profile: None,
            revision: None,
            config,
        }
    }

    /// Parse and validate the exchange file contents: foreign JSON and files
    /// future versions are rejected before applying settings.
    pub fn parse(content: &str) -> Result<AppConfig, AppError> {
        parse_config_share(content)
            .map(|file| file.config)
            .map_err(|error| match error {
                ExchangeConfigError::Groups(_) => AppError::Validation(error.to_string()),
                _ => AppError::Config(error.to_string()),
            })
    }

    /// Pretty JSON for writing to the exchange file.
    pub fn render(&self) -> Result<String, AppError> {
        serde_json::to_string_pretty(self)
            .map_err(|_| AppError::Internal("не удалось сериализовать конфигурацию".into()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn group(id: &str, name: &str, orgs: &[&str]) -> OrgGroup {
        OrgGroup {
            id: id.into(),
            name: name.into(),
            orgs: orgs.iter().map(|org| org.to_string()).collect(),
        }
    }

    const PRIVATE_MARKER: &str = "synthetic-private-exchange-marker";

    fn group_files(groups: &[OrgGroup]) -> (String, String) {
        (
            serde_json::json!({
                "format": SHARE_FORMAT, "version": SHARE_VERSION, "groups": groups,
            })
            .to_string(),
            serde_json::json!({
                "format": CONFIG_SHARE_FORMAT, "version": CONFIG_SHARE_VERSION,
                "config": { "orgGroups": groups },
            })
            .to_string(),
        )
    }

    fn assert_redacted(error: AppError) {
        assert!(!error.to_string().contains(PRIVATE_MARKER));
        let payload = serde_json::to_string(&error).expect("IPC error");
        assert!(
            !payload.contains(PRIVATE_MARKER),
            "input text leaked through IPC error"
        );
    }

    #[test]
    fn native_import_rejects_duplicate_groups_through_full_config() {
        let groups = vec![group("same", "First", &[]), group("same", "Second", &[])];
        let (direct, config) = group_files(&groups);
        assert!(OrgGroupsShareFile::parse(&direct).is_err());
        assert!(ConfigShareFile::parse(&config).is_err());
        assert!(OrgGroupsShareFile::parse(&config).is_err());
    }

    #[test]
    fn native_import_rejects_noncanonical_duplicate_ids_and_names() {
        for groups in [
            vec![group("g1", "First", &[]), group(" G1 ", "Second", &[])],
            vec![
                group("g1", "Ops East", &[]),
                group("g2", " ops   EAST ", &[]),
            ],
        ] {
            let (direct, config) = group_files(&groups);
            assert!(OrgGroupsShareFile::parse(&direct).is_err());
            assert!(ConfigShareFile::parse(&config).is_err());
            assert!(OrgGroupsShareFile::parse(&config).is_err());
        }
    }

    #[test]
    fn native_import_roundtrips_more_than_1000_valid_groups() {
        let groups: Vec<_> = (0..1001)
            .map(|i| group(&format!("g{i}"), &format!("Group {i}"), &[]))
            .collect();
        let mut merged = validate_org_groups(groups[..500].to_vec()).expect("first batch");
        merged.extend(validate_org_groups(groups[500..].to_vec()).expect("second batch"));
        let merged = validate_org_groups(merged).expect("merged configuration");
        let config = AppConfig {
            org_groups: merged.clone(),
            ..Default::default()
        };
        assert!(
            serde_json::to_vec_pretty(&config)
                .expect("persistable JSON")
                .len()
                < 1024 * 1024
        );
        let direct = OrgGroupsShareFile::new(merged.clone(), None)
            .render()
            .expect("group export");
        let full = ConfigShareFile::new(config)
            .render()
            .expect("config export");
        assert_eq!(
            OrgGroupsShareFile::parse(&direct).expect("direct").groups,
            groups
        );
        assert_eq!(
            ConfigShareFile::parse(&full).expect("full").org_groups,
            groups
        );
        assert_eq!(
            OrgGroupsShareFile::parse(&full).expect("projection").groups,
            groups
        );
        assert_eq!(
            parse_config_share(&full)
                .expect("managed")
                .config
                .org_groups,
            groups
        );
    }

    #[test]
    fn native_import_redacts_serde_type_errors() {
        let direct = serde_json::json!({
            "format": SHARE_FORMAT, "version": PRIVATE_MARKER, "groups": [],
        })
        .to_string();
        let config = serde_json::json!({
            "format": CONFIG_SHARE_FORMAT, "version": PRIVATE_MARKER, "config": {},
        })
        .to_string();
        assert_redacted(OrgGroupsShareFile::parse(&direct).expect_err("wrong version type"));
        assert_redacted(ConfigShareFile::parse(&config).expect_err("wrong version type"));
        assert_redacted(OrgGroupsShareFile::parse(&config).expect_err("wrong version type"));
    }

    #[test]
    fn native_import_redacts_foreign_format_markers() {
        let direct = serde_json::json!({
            "format": PRIVATE_MARKER, "version": SHARE_VERSION, "groups": [],
        })
        .to_string();
        let config = serde_json::json!({
            "format": PRIVATE_MARKER, "version": CONFIG_SHARE_VERSION, "config": {},
        })
        .to_string();
        assert_redacted(OrgGroupsShareFile::parse(&direct).expect_err("foreign format"));
        assert_redacted(ConfigShareFile::parse(&config).expect_err("foreign format"));
    }

    #[test]
    fn native_import_redacts_invalid_names_and_ids_in_every_route() {
        for groups in [
            vec![group(" ", PRIVATE_MARKER, &[])],
            vec![group(PRIVATE_MARKER, " ", &[])],
            vec![group("g1", "Name", &[]), group("g1", PRIVATE_MARKER, &[])],
            vec![
                group("g1", PRIVATE_MARKER, &[]),
                group("g2", PRIVATE_MARKER, &[]),
            ],
        ] {
            let (direct, config) = group_files(&groups);
            assert_redacted(OrgGroupsShareFile::parse(&direct).expect_err("invalid group"));
            assert_redacted(ConfigShareFile::parse(&config).expect_err("invalid group"));
            assert_redacted(OrgGroupsShareFile::parse(&config).expect_err("invalid group"));
        }
    }

    #[test]
    fn native_import_rejects_nonexistent_format_version_zero() {
        let direct = serde_json::json!({
            "format": SHARE_FORMAT, "version": 0, "groups": [],
        })
        .to_string();
        let config = serde_json::json!({
            "format": CONFIG_SHARE_FORMAT, "version": 0, "config": {},
        })
        .to_string();
        assert!(OrgGroupsShareFile::parse(&direct).is_err());
        assert!(ConfigShareFile::parse(&config).is_err());
        assert!(OrgGroupsShareFile::parse(&config).is_err());
    }

    #[test]
    fn native_import_normalizes_groups_consistently_with_config_save() {
        let groups = vec![group(" g1 ", " Ops   East ", &[" A  B ", "", "a b", "C"])];
        let expected = vec![group("g1", "Ops East", &["A B", "C"])];
        let (direct, config) = group_files(&groups);
        assert_eq!(
            OrgGroupsShareFile::parse(&direct).expect("direct").groups,
            expected
        );
        assert_eq!(
            ConfigShareFile::parse(&config).expect("full").org_groups,
            expected
        );
        assert_eq!(
            OrgGroupsShareFile::parse(&config)
                .expect("projected")
                .groups,
            expected
        );
    }

    #[test]
    fn roundtrip_parse_and_render() {
        let file = OrgGroupsShareFile::new(
            vec![group("g1", " КМАруда ", &["  КМАруда ", "КМАруда", ""])]
                .into_iter()
                .collect(),
            Some("g1".into()),
        );
        let parsed = OrgGroupsShareFile::parse(&file.render().expect("render")).expect("roundtrip");
        assert_eq!(parsed, file);
        // Normalization: spaces trimmed, an organization duplicate collapsed, an empty one removed.
        assert_eq!(parsed.groups[0].name, "КМАруда");
        assert_eq!(parsed.groups[0].orgs, vec!["КМАруда".to_string()]);
        assert_eq!(parsed.format, SHARE_FORMAT);
        assert_eq!(parsed.version, SHARE_VERSION);
        assert!(parsed.exported_at.is_some());
    }

    #[test]
    fn rejects_foreign_json() {
        let err = OrgGroupsShareFile::parse(r#"{"hello": "world"}"#).expect_err("foreign");
        assert!(matches!(err, AppError::Validation(_)));
        let err = OrgGroupsShareFile::parse(r#"{"format":"other","version":1,"groups":[]}"#)
            .expect_err("other format");
        assert!(err.to_string().contains("не файл групп организаций"));
    }

    #[test]
    fn rejects_future_version_and_broken_groups() {
        let future = r#"{"format":"kmaruda-phonebook/org-groups","version":99,"groups":[]}"#;
        assert!(OrgGroupsShareFile::parse(future).is_err());

        let dup = r#"{"format":"kmaruda-phonebook/org-groups","version":1,
            "groups":[{"id":"a","name":"X","orgs":[]},{"id":"a","name":"Y","orgs":[]}]}"#;
        assert!(OrgGroupsShareFile::parse(dup).is_err());

        let blank = r#"{"format":"kmaruda-phonebook/org-groups","version":1,
            "groups":[{"id":"a","name":"  ","orgs":[]}]}"#;
        assert!(OrgGroupsShareFile::parse(blank).is_err());
    }

    #[test]
    fn accepts_full_config_export_as_groups_file() {
        let group = group("g1", "KMAruda", &["AO Kombinat KMAruda"]);
        let config = AppConfig {
            org_groups: vec![group.clone()],
            enterprise_group_id: Some("g1".into()),
            ..Default::default()
        };
        let rendered = ConfigShareFile::new(config).render().expect("render");

        let parsed = OrgGroupsShareFile::parse(&rendered).expect("config import");
        assert_eq!(parsed.groups, vec![group]);
        assert_eq!(parsed.enterprise_group_id.as_deref(), Some("g1"));
        assert_eq!(parsed.format, SHARE_FORMAT);
    }

    #[test]
    fn config_share_roundtrip_keeps_settings() {
        let config = AppConfig {
            theme: "dark".to_string(),
            show_avatars: false,
            external_phonebook_path: Some("C:\\PhoneBook\\yealink.xml".to_string()),
            external_phonebook_paths: vec![
                "C:\\PhoneBook\\yealink.xml".to_string(),
                "C:\\PhoneBook\\office.xml".to_string(),
            ],
            external_phonebook_enabled: true,
            ldap_configs: vec![super::super::model::LdapOrgConfig {
                organization: "КМАруда".to_string(),
                ldap_url: "ldaps://dc1".to_string(),
                base_dn: "dc=kmaruda,dc=ru".to_string(),
                bind_dn: None,
                use_start_tls: false,
                allow_invalid_tls: true,
                use_integrated_auth: true,
                has_password: true,
            }],
            ..Default::default()
        };

        let rendered = ConfigShareFile::new(config.clone())
            .render()
            .expect("render");
        let parsed = ConfigShareFile::parse(&rendered).expect("parse");
        assert_eq!(parsed.theme, "dark");
        assert!(!parsed.show_avatars);
        assert_eq!(
            parsed.external_phonebook_path,
            config.external_phonebook_path
        );
        // Paths are preserved for the user to inspect.
        assert_eq!(
            parsed.external_phonebook_paths,
            config.external_phonebook_paths
        );
        // External phonebook is disabled on import; user must enable manually.
        assert!(!parsed.external_phonebook_enabled);
        // The secret is not transferred: the password flag is reset.
        assert!(!parsed.ldap_configs[0].has_password);
        // Insecure TLS is disabled on import; user must enable manually.
        assert!(!parsed.ldap_configs[0].allow_invalid_tls);
    }

    #[test]
    fn config_share_rejects_foreign_and_future_files() {
        let foreign = r#"{"format":"other/app","version":1,"config":{}}"#;
        assert!(ConfigShareFile::parse(foreign).is_err());
        let future = r#"{"format":"kmaruda-phonebook/config","version":99,"config":{}}"#;
        assert!(ConfigShareFile::parse(future).is_err());
        let broken = "{ not json";
        assert!(ConfigShareFile::parse(broken).is_err());
    }

    #[test]
    fn config_share_rejects_oversized_content() {
        // Build a string that exceeds MAX_EXCHANGE_BYTES.
        let big = "x".repeat(MAX_EXCHANGE_BYTES + 1);
        let err = ConfigShareFile::parse(&big).expect_err("oversized");
        assert!(matches!(err, AppError::Config(_)));

        let err2 = OrgGroupsShareFile::parse(&big).expect_err("oversized groups");
        assert!(matches!(err2, AppError::Config(_)));
    }
    #[test]
    fn native_import_preserves_legacy_groups_accepted_by_store() {
        let groups = vec![group("a\u{0001}b", "X\u{0007}", &["A"])];
        let canonical = validate_org_groups(groups).expect("historical store contract");
        let direct = OrgGroupsShareFile::new(canonical.clone(), None)
            .render()
            .expect("group export");
        let full = ConfigShareFile::new(AppConfig {
            org_groups: canonical.clone(),
            ..Default::default()
        })
        .render()
        .expect("config export");
        assert_eq!(
            OrgGroupsShareFile::parse(&direct).expect("direct").groups,
            canonical
        );
        assert_eq!(
            ConfigShareFile::parse(&full).expect("full").org_groups,
            canonical
        );
        assert_eq!(
            OrgGroupsShareFile::parse(&full).expect("projection").groups,
            canonical
        );
        assert_eq!(
            parse_config_share(&full)
                .expect("managed")
                .config
                .org_groups,
            canonical
        );
    }

    #[test]
    fn native_import_managed_admission_matches_runtime_and_redacts_metadata() {
        let valid = serde_json::json!({
            "format": CONFIG_SHARE_FORMAT, "version": CONFIG_SHARE_VERSION,
            "profile": "Synthetic", "revision": 7,
            "config": { "orgGroups": [group("g1", " Ops  East ", &[" A ", "a"])] },
        })
        .to_string();
        let managed = parse_config_share(&valid).expect("managed");
        assert_eq!(managed.profile.as_deref(), Some("Synthetic"));
        assert_eq!(managed.revision, Some(7));
        assert_eq!(
            managed.config.org_groups,
            ConfigShareFile::parse(&valid).expect("runtime").org_groups
        );
        for invalid in [
            serde_json::json!({"format": CONFIG_SHARE_FORMAT, "version": 1, "revision": PRIVATE_MARKER, "config": {}}).to_string(),
            serde_json::json!({"format": CONFIG_SHARE_FORMAT, "version": 0, "config": {}}).to_string(),
            serde_json::json!({"format": PRIVATE_MARKER, "version": 1, "config": {}}).to_string(),
            group_files(&[group("x", PRIVATE_MARKER, &[]), group(" X ", "Other", &[])]).1,
            "{".to_string(),
        ] {
            let error = parse_config_share(&invalid).expect_err("managed rejection");
            assert!(!error.to_string().contains(PRIVATE_MARKER));
            assert_redacted(ConfigShareFile::parse(&invalid).expect_err("runtime rejection"));
        }
    }
}
