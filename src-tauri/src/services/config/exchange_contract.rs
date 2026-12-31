//! Shared configuration exchange admission for runtime imports and managed builds.

use std::{collections::HashSet, fmt};

use serde::{Deserialize, Serialize};

use super::model::{AppConfig, OrgGroup};

pub(crate) const MAX_EXCHANGE_BYTES: usize = 10 * 1024 * 1024;

/// Configuration exchange file format marker.
pub const CONFIG_SHARE_FORMAT: &str = "kmaruda-phonebook/config";
/// Current version of the configuration exchange file format.
pub const CONFIG_SHARE_VERSION: u32 = 1;

/// Configuration exchange file: full transfer of settings to another PC
/// (appearance, AD connections without secrets, groups, external phone file).
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ConfigShareFile {
    /// Format marker ([`CONFIG_SHARE_FORMAT`]).
    pub format: String,
    /// Format version ([`CONFIG_SHARE_VERSION`]).
    pub version: u32,
    /// Export moment (unix seconds): a reference field for the recipient.
    #[serde(default)]
    pub exported_at: Option<i64>,
    /// Rollout profile name (optional; for embedded builds).
    #[serde(default)]
    pub profile: Option<String>,
    /// Rollout profile revision (optional; for diagnostics).
    #[serde(default)]
    pub revision: Option<u32>,
    /// Source machine configuration.
    pub config: AppConfig,
}

#[derive(Debug)]
pub(crate) enum GroupValidationError {
    EmptyId,
    DuplicateId,
    EmptyName,
    DuplicateName,
}

impl GroupValidationError {
    pub(crate) fn message(&self) -> &'static str {
        match self {
            Self::EmptyId => "Идентификатор группы организаций не может быть пустым",
            Self::DuplicateId => "Повторяющийся идентификатор группы организаций",
            Self::EmptyName => "Название группы организаций не может быть пустым",
            Self::DuplicateName => "Повторяющееся название группы организаций",
        }
    }
}

pub(crate) fn normalize_org_groups(
    groups: Vec<OrgGroup>,
) -> Result<Vec<OrgGroup>, GroupValidationError> {
    let mut validated = Vec::with_capacity(groups.len());
    let mut seen_ids = HashSet::new();
    let mut seen_names = HashSet::new();

    for group in groups {
        let id = group.id.trim().to_string();
        if id.is_empty() {
            return Err(GroupValidationError::EmptyId);
        }
        if !seen_ids.insert(id.to_lowercase()) {
            return Err(GroupValidationError::DuplicateId);
        }
        let name = group.name.split_whitespace().collect::<Vec<_>>().join(" ");
        if name.is_empty() {
            return Err(GroupValidationError::EmptyName);
        }
        if !seen_names.insert(name.to_lowercase()) {
            return Err(GroupValidationError::DuplicateName);
        }

        let mut orgs = Vec::with_capacity(group.orgs.len());
        let mut seen_orgs = HashSet::new();
        for org in group.orgs {
            let org = org.split_whitespace().collect::<Vec<_>>().join(" ");
            if !org.is_empty() && seen_orgs.insert(org.to_lowercase()) {
                orgs.push(org);
            }
        }
        validated.push(OrgGroup { id, name, orgs });
    }
    Ok(validated)
}

#[derive(Debug)]
pub(crate) enum ExchangeConfigError {
    TooLarge(usize),
    Json { line: usize, column: usize },
    ForeignFormat,
    UnsupportedVersion(u32),
    Groups(GroupValidationError),
}

impl fmt::Display for ExchangeConfigError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::TooLarge(size) => write!(f, "Файл конфигурации слишком большой ({size} байт, максимум {MAX_EXCHANGE_BYTES} байт)"),
            Self::Json { line, column } => write!(f, "Файл конфигурации не является корректным JSON (строка {line}, столбец {column})"),
            Self::ForeignFormat => f.write_str("Это не файл конфигурации KMAruda PhoneBook"),
            Self::UnsupportedVersion(version) => write!(f, "Неподдерживаемая версия формата файла конфигурации ({version})"),
            Self::Groups(error) => f.write_str(error.message()),
        }
    }
}

pub(crate) fn parse_config_share(content: &str) -> Result<ConfigShareFile, ExchangeConfigError> {
    if content.len() > MAX_EXCHANGE_BYTES {
        return Err(ExchangeConfigError::TooLarge(content.len()));
    }
    let mut file: ConfigShareFile =
        serde_json::from_str(content).map_err(|error| ExchangeConfigError::Json {
            line: error.line(),
            column: error.column(),
        })?;
    if file.format != CONFIG_SHARE_FORMAT {
        return Err(ExchangeConfigError::ForeignFormat);
    }
    if file.version != CONFIG_SHARE_VERSION {
        return Err(ExchangeConfigError::UnsupportedVersion(file.version));
    }
    file.config.org_groups =
        normalize_org_groups(file.config.org_groups).map_err(ExchangeConfigError::Groups)?;

    // Imported configs must not silently enable insecure TLS or automatic
    // external-file reads; the user can enable them manually.
    for org in &mut file.config.ldap_configs {
        org.has_password = false;
        org.allow_invalid_tls = false;
    }
    file.config.external_phonebook_enabled = false;
    file.config.language = super::model::normalize_language(&file.config.language);
    Ok(file)
}
