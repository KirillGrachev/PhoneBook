//! Embedded configuration profile (only builds with `--features embedded-config`).
//!
//! Payload is a regular `kmaruda-phonebook/config` export file obtained via the
//! "Export configuration" button on the reference machine. The build embeds only
//! validated model fields, excluding unknown fields and clearing credential flags.

#[cfg(feature = "embedded-config")]
use super::exchange_contract::parse_config_share;
use super::AppConfig;

#[cfg(feature = "embedded-config")]
const EMBEDDED_JSON: &str = include_str!(concat!(env!("OUT_DIR"), "/embedded-config.json"));

/// Parsed embedded profile.
#[derive(Debug, Clone)]
pub struct EmbeddedProfile {
    pub config: AppConfig,
    pub name: Option<String>,
    pub revision: Option<u32>,
}

/// `None` - a normal build; `Some` - a managed rollout.
pub fn profile() -> Option<EmbeddedProfile> {
    #[cfg(feature = "embedded-config")]
    {
        let file = parse_config_share(EMBEDDED_JSON)
            .expect("embedded profile was validated during the build");
        Some(EmbeddedProfile {
            config: file.config,
            name: file.profile,
            revision: file.revision,
        })
    }
    #[cfg(not(feature = "embedded-config"))]
    {
        None
    }
}

#[cfg(all(test, feature = "embedded-config"))]
mod tests {
    #[test]
    fn embedded_profile_is_typed_and_sanitized() {
        let embedded: serde_json::Value =
            serde_json::from_str(super::EMBEDDED_JSON).expect("valid embedded JSON");
        let admitted = super::parse_config_share(super::EMBEDDED_JSON).expect("admitted profile");
        assert_eq!(
            embedded,
            serde_json::to_value(&admitted).expect("typed embedded profile")
        );
        let profile = super::profile().expect("embedded profile");
        assert_eq!(profile.name, admitted.profile);
        assert_eq!(profile.revision, admitted.revision);
        assert!(!profile.config.external_phonebook_enabled);
        assert!(profile
            .config
            .ldap_configs
            .iter()
            .all(|org| !org.has_password && !org.allow_invalid_tls));
    }

    #[test]
    fn embedded_profile_parses() {
        let profile = super::profile().expect("embedded profile");
        assert!(!profile.config.ldap_configs.is_empty());
    }
}
