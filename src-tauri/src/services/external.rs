//! External phone file (Yealink IPPhoneBook): loading XML into a lookup.
//!
//! In the holding, some numbers live not in Active Directory but in an export of a
//! Yealink phone book (`IPPhoneBook/Menu/Unit`). The file is connected in
//! settings (path and flag are stored in `config.json`) and loaded into the local
//! cache as a separate source (`sources.kind = 'external'`), so its records
//! participate in search, filters, and cards equally with AD employees.
//!
//! File-to-card field mapping:
//! * `Unit/@Name` - display name;
//! * `Unit/@Phone1..Phone3` - internal, work, and mobile numbers;
//! * `Menu/@Name` - department (nested menus are parsed recursively);
//! * `IPPhoneBook/Title` - source name (organization in filters); without a title
//!   [`FALLBACK_TITLE`] is used.
//!
//! The external source cache is replaced entirely on every load (the same
//! doctrine as AD sync): file edits are picked up without
//! manual cleanup; disabling the option removes the records from results entirely.

use std::collections::{HashMap, HashSet};
use std::fs;
use std::io::Read;
use std::path::Path;

use serde::Serialize;
use sha2::{Digest, Sha256};
use tracing::{debug, info, warn};

use crate::error::AppError;
use crate::services::config::{AppConfig, ConfigStore};
use crate::services::db::{AdDuplicateRecord, Db, UserRecord};
use crate::services::tokens;

/// Source name when the file has no `IPPhoneBook/Title` header.
pub const FALLBACK_TITLE: &str = "Внешний телефонный файл";
/// Source name suffix in case of a collision with an AD organization: the source
/// with this name is already being synced with the catalog, and the caches must not be mixed.
pub const COLLISION_SUFFIX: &str = "(файл)";
/// File size limit: a phone book export is measured
/// kilobytes; a megabyte-sized XML was almost certainly selected by mistake.
const MAX_FILE_BYTES: u64 = 8 * 1024 * 1024;

pub use phonebook_xml::{ParsedPhonebook, PhonebookUnit};

/// Result of loading an external file into the cache (event DTO for the frontend).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase", tag = "state")]
pub enum ExternalRefresh {
    /// The option is off or the path is unset: the encrypted cache is hidden.
    Disabled,
    /// Files loaded: `sources` — one entry per imported file, `count` — total records.
    Loaded {
        sources: Vec<ExternalSource>,
        count: usize,
    },
    /// A source file disappeared or cannot be read; the previously cached
    /// external entries are kept and `count` reports how many are still usable.
    Cached { count: usize },
    /// Prior XML cannot be safely reused after a scope or ownership change.
    VerificationRequired,
}

/// One imported external phone book source.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ExternalSource {
    pub organization: String,
    pub count: usize,
}

/// Parse a Yealink phone book XML (`IPPhoneBook`).
///
/// The parsing itself lives in `phonebook-xml` so the fuzzer does not pull in Tauri/SQLite.
pub fn parse_phonebook_xml(xml: &str) -> Result<ParsedPhonebook, AppError> {
    let parsed = phonebook_xml::parse_phonebook_xml(xml)
        .map_err(|error| AppError::ExternalFile(error.to_string()))?;
    debug!(
        units = parsed.units.len(),
        "внешний телефонный файл разобран"
    );
    Ok(parsed)
}

/// Build cache records from the parsed file.
///
/// Record identifier - a deterministic FNV-1a fingerprint of the name,
/// departments and numbers: reloading the same file replaces the rows
/// in place, rather than multiplying duplicates. The `ext-` prefix excludes a collision with
/// GUIDs of AD employees.
pub fn build_records(parsed: &ParsedPhonebook, organization: &str) -> Vec<UserRecord> {
    parsed
        .units
        .iter()
        .map(|unit| {
            let mut token_parts = tokens::initials_tokens(&unit.name);
            token_parts.extend(tokens::phone_tokens(&[
                unit.phones[0].as_deref(),
                unit.phones[1].as_deref(),
                unit.phones[2].as_deref(),
            ]));

            UserRecord {
                object_guid: unit_guid(unit, organization),
                sam_account_name: None,
                first_name: None,
                last_name: None,
                middle_name: None,
                display_name: unit.name.clone(),
                sort_key: tokens::sort_key(&unit.name),
                title: None,
                department: unit.menu.clone(),
                company: Some(organization.to_string()),
                office: None,
                email: None,
                ip_phone: unit.phones[0].clone(),
                phone_external: unit.phones[1].clone(),
                phone_mobile: unit.phones[2].clone(),
                manager: None,
                manager_guid: None,
                pager: None,
                usn_changed: None,
                tokens: token_parts.join(" "),
                photo: None,
            }
        })
        .collect()
}

/// Deterministic external source record identifier (FNV-1a 64).
fn unit_guid(unit: &PhonebookUnit, organization: &str) -> String {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for part in [
        organization,
        unit.name.as_str(),
        unit.menu.as_deref().unwrap_or_default(),
        unit.phones[0].as_deref().unwrap_or_default(),
        unit.phones[1].as_deref().unwrap_or_default(),
        unit.phones[2].as_deref().unwrap_or_default(),
    ] {
        for byte in part.as_bytes().iter().chain(b"\x1f") {
            hash ^= u64::from(*byte);
            hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
        }
    }
    format!("ext-{hash:016x}")
}

/// Keeps the already-cached external entries when a source file disappears.
/// The database cache is encrypted like the rest of the directory; no
/// plaintext XML copy is written next to the source.
fn cached_fallback(db: &Db) -> Result<ExternalRefresh, AppError> {
    if db.external_cache_pending()? {
        return Ok(ExternalRefresh::VerificationRequired);
    }
    let count = db.external_count()?;
    if count == 0 {
        return Err(AppError::ExternalFile(
            "External phonebook unavailable".into(),
        ));
    }
    warn!("External phonebook unavailable; using verified cache");
    Ok(ExternalRefresh::Cached { count })
}

/// Read at most `MAX_FILE_BYTES + 1` bytes from the file.
/// Returns an error if the file exceeds the limit without loading it all.
/// The opened handle, not a separately resolved path, is the source proof.
/// Unavailable canonical evidence still permits a complete process-only
/// external import. No path or handle identity is exposed to IPC or logs.
#[cfg(windows)]
fn opened_origin(file: &fs::File, _path: &str) -> Option<Vec<u8>> {
    use std::os::windows::io::AsRawHandle;
    use windows::Win32::{
        Foundation::HANDLE,
        Storage::FileSystem::{
            GetFinalPathNameByHandleW, FILE_NAME_NORMALIZED, GETFINALPATHNAMEBYHANDLE_FLAGS,
            VOLUME_NAME_DOS,
        },
    };
    let mut buffer = vec![0u16; 32768];
    // SAFETY: File owns the open handle and buffer is writable for the call.
    let length = unsafe {
        GetFinalPathNameByHandleW(
            HANDLE(file.as_raw_handle()),
            &mut buffer,
            GETFINALPATHNAMEBYHANDLE_FLAGS(FILE_NAME_NORMALIZED.0 | VOLUME_NAME_DOS.0),
        )
    } as usize;
    if length == 0 || length >= buffer.len() {
        return None;
    }
    Some(
        buffer[..length]
            .iter()
            .flat_map(|unit| unit.to_le_bytes())
            .collect(),
    )
}

#[cfg(unix)]
fn opened_origin(file: &fs::File, path: &str) -> Option<Vec<u8>> {
    use std::os::unix::ffi::OsStrExt;
    use std::os::unix::fs::MetadataExt;
    let canonical = fs::canonicalize(path).ok()?;
    let actual = file.metadata().ok()?;
    let candidate = fs::metadata(&canonical).ok()?;
    if actual.dev() != candidate.dev() || actual.ino() != candidate.ino() {
        return None;
    }
    Some(canonical.as_os_str().as_bytes().to_vec())
}

#[cfg(not(any(windows, unix)))]
fn opened_origin(_file: &fs::File, _path: &str) -> Option<Vec<u8>> {
    None
}

fn origin_scope(
    configured: &str,
    before: Option<Vec<u8>>,
    after: Option<Vec<u8>>,
) -> Option<[u8; 32]> {
    let before = before?;
    if after.as_deref() != Some(before.as_slice()) || before.is_empty() {
        return None;
    }
    let mut hash = Sha256::new();
    hash.update(b"phonebook/external-annotation-origin/v1\0");
    for value in [configured.as_bytes(), before.as_slice()] {
        hash.update((value.len() as u64).to_le_bytes());
        hash.update(value);
    }
    Some(hash.finalize().into())
}

fn read_file_bounded(path: &str) -> Result<(String, Option<[u8; 32]>), AppError> {
    let mut file = fs::File::open(path)
        .map_err(|_| AppError::ExternalFile("External phonebook unavailable".into()))?;
    if !file
        .metadata()
        .map_err(|_| AppError::ExternalFile("External phonebook unavailable".into()))?
        .is_file()
    {
        return Err(AppError::ExternalFile(
            "External phonebook is not a regular file".into(),
        ));
    }
    let before = opened_origin(&file, path);
    let mut buffer = Vec::new();
    (&mut file)
        .take(MAX_FILE_BYTES + 1)
        .read_to_end(&mut buffer)
        .map_err(|_| AppError::ExternalFile("External phonebook read failed".into()))?;
    if buffer.len() as u64 > MAX_FILE_BYTES {
        return Err(AppError::ExternalFile(
            "External phonebook exceeds file size limit".into(),
        ));
    }
    let scope = origin_scope(path, before, opened_origin(&file, path));
    let content = String::from_utf8(buffer)
        .map_err(|_| AppError::ExternalFile("External phonebook is not UTF-8".into()))?;
    Ok((content, scope))
}

/// Build a HashMap of normalized AD display names for O(1) duplicate lookup.
fn build_ad_duplicate_map(
    ad_contacts: &[AdDuplicateRecord],
) -> HashMap<String, Vec<&AdDuplicateRecord>> {
    let mut map: HashMap<String, Vec<&AdDuplicateRecord>> = HashMap::new();
    for ad in ad_contacts {
        let name = normalized_text(&ad.display_name);
        if !name.is_empty() {
            map.entry(name).or_default().push(ad);
        }
    }
    map
}

/// Check if a record is a duplicate of any AD contact using the pre-built map.
fn is_ad_duplicate_with_map(
    record: &UserRecord,
    ad_map: &HashMap<String, Vec<&AdDuplicateRecord>>,
) -> bool {
    let name = normalized_text(&record.display_name);
    if name.is_empty() {
        return false;
    }
    let candidates = match ad_map.get(&name) {
        Some(candidates) => candidates,
        None => return false,
    };
    candidates.iter().any(|ad| {
        same_text(record.email.as_deref(), ad.email.as_deref())
            || same_phone(record.ip_phone.as_deref(), ad.ip_phone.as_deref())
            || same_phone(
                record.phone_external.as_deref(),
                ad.phone_external.as_deref(),
            )
            || same_phone(record.phone_mobile.as_deref(), ad.phone_mobile.as_deref())
            || same_text(record.title.as_deref(), ad.title.as_deref())
            || same_text(record.department.as_deref(), ad.department.as_deref())
            || same_text(record.company.as_deref(), ad.company.as_deref())
            || same_text(record.office.as_deref(), ad.office.as_deref())
    })
}

/// Load external phone files into the cache according to settings.
///
/// Each file becomes a separate lookup source. All files
/// checked before writing to the DB: a broken file does not leave a partially updated
/// cache. If the source file disappeared, the previously encrypted cache is kept.
pub(crate) fn refresh_current(
    db: &Db,
    dir: &Path,
    config: &AppConfig,
) -> Result<ExternalRefresh, AppError> {
    refresh_impl(
        db,
        config.external_phonebook_enabled,
        &config.external_phonebook_paths,
        config.external_hide_ad_duplicates,
        Some((dir, config)),
    )
}

#[cfg(test)]
pub fn refresh(
    db: &Db,
    enabled: bool,
    paths: &[String],
    hide_ad_duplicates: bool,
) -> Result<ExternalRefresh, AppError> {
    refresh_impl(db, enabled, paths, hide_ad_duplicates, None)
}

fn commit_current<T>(
    guard: Option<(&Path, &AppConfig)>,
    commit: impl FnOnce() -> Result<T, AppError>,
) -> Result<T, AppError> {
    match guard {
        Some((dir, config)) => ConfigStore::with_current_external_config(dir, config, commit),
        None => commit(), // isolated synthetic fixture path only
    }
}

fn refresh_impl(
    db: &Db,
    enabled: bool,
    paths: &[String],
    hide_ad_duplicates: bool,
    guard: Option<(&Path, &AppConfig)>,
) -> Result<ExternalRefresh, AppError> {
    let snapshot = db.external_snapshot()?;
    let config_digest = guard.map(|(_, config)| ConfigStore::external_config_digest(config));
    // Deduplicate configured paths after trimming, preserving original order and source labels.
    let mut seen_paths = HashSet::new();
    let paths: Vec<&str> = paths
        .iter()
        .map(|path| path.trim())
        .filter(|path| !path.is_empty())
        .filter(|path| seen_paths.insert(path.to_string()))
        .collect();
    if !enabled || paths.is_empty() {
        // Disable is a visibility change, not authorization to erase a cache.
        // Keep the encrypted prior batch, but its retired scope cannot be reused.
        return commit_current(guard, || {
            db.check_external_snapshot(snapshot)?;
            db.hide_external_cache()?;
            Ok(ExternalRefresh::Disabled)
        });
    }

    let mut loaded: Vec<(String, Vec<UserRecord>)> = Vec::new();
    let mut origins = Vec::new();
    let mut used_names = HashSet::new();
    let reserved: HashSet<String> = guard
        .map(|(_, config)| {
            config
                .ldap_configs
                .iter()
                .map(|org| org.organization.to_lowercase())
                .collect()
        })
        .unwrap_or_default();
    let ad_contacts = if hide_ad_duplicates {
        db.ad_duplicates()?
    } else {
        Vec::new()
    };
    let ad_map = build_ad_duplicate_map(&ad_contacts);

    for path in paths {
        let metadata = match fs::metadata(path) {
            Ok(metadata) => metadata,
            Err(_) => {
                return commit_current(guard, || {
                    db.check_external_snapshot(snapshot)?;
                    let result = cached_fallback(db)?;
                    db.check_external_snapshot(snapshot)?;
                    Ok(result)
                });
            }
        };
        if metadata.len() > MAX_FILE_BYTES {
            return Err(AppError::ExternalFile(
                "External phonebook exceeds file size limit".into(),
            ));
        }
        let (content, origin) = match read_file_bounded(path) {
            Ok(content) => content,
            Err(_) => {
                return commit_current(guard, || {
                    db.check_external_snapshot(snapshot)?;
                    let result = cached_fallback(db)?;
                    db.check_external_snapshot(snapshot)?;
                    Ok(result)
                });
            }
        };
        let parsed = parse_phonebook_xml(&content)?;

        let fallback = Path::new(path)
            .file_stem()
            .and_then(|stem| stem.to_str())
            .map(tokens::collapse_spaces)
            .filter(|stem| !stem.is_empty())
            .unwrap_or_else(|| FALLBACK_TITLE.to_string());
        let mut organization = parsed.title.clone().unwrap_or(fallback);

        // Collision with an AD source: the caches must not be mixed.
        if reserved.contains(&organization.to_lowercase())
            || db.source_kind(&organization)?.as_deref() == Some("ad")
        {
            organization = format!("{organization} {COLLISION_SUFFIX}");
        }
        // Duplicate titles among the selected files: keep every source distinct.
        let base = organization.clone();
        let mut suffix = 2;
        while used_names.contains(&organization.to_lowercase())
            || reserved.contains(&organization.to_lowercase())
            || db.source_kind(&organization)?.as_deref() == Some("ad")
        {
            organization = format!("{base} ({suffix})");
            suffix += 1;
        }
        used_names.insert(organization.to_lowercase());

        let records = build_records(&parsed, &organization);
        let records = if hide_ad_duplicates {
            records
                .into_iter()
                .filter(|record| !is_ad_duplicate_with_map(record, &ad_map))
                .collect::<Vec<_>>()
        } else {
            records
        };
        origins.push(origin);
        loaded.push((organization, records));
    }

    let (count, epoch) = commit_current(guard, || {
        db.replace_external_sources_with_provenance(
            &loaded,
            snapshot,
            hide_ad_duplicates,
            config_digest.as_ref(),
            Some(&origins),
        )
    })?;
    db.check_visibility_epoch(epoch)?;
    let sources = loaded
        .iter()
        .map(|(organization, records)| ExternalSource {
            organization: organization.clone(),
            count: records.len(),
        })
        .collect::<Vec<_>>();
    info!(
        files = sources.len(),
        count, "внешние телефонные файлы загружены в справочник"
    );
    Ok(ExternalRefresh::Loaded { sources, count })
}

/// Full name + any non-empty contact/attribute matches an AD contact.
///
/// An external record is considered a duplicate only on a name match; a single
/// phone/email without a name match is not enough.
#[cfg(test)]
fn is_ad_duplicate(record: &UserRecord, ad_contacts: &[AdDuplicateRecord]) -> bool {
    let name = normalized_text(&record.display_name);
    if name.is_empty() {
        return false;
    }
    ad_contacts.iter().any(|ad| {
        normalized_text(&ad.display_name) == name
            && (same_text(record.email.as_deref(), ad.email.as_deref())
                || same_phone(record.ip_phone.as_deref(), ad.ip_phone.as_deref())
                || same_phone(
                    record.phone_external.as_deref(),
                    ad.phone_external.as_deref(),
                )
                || same_phone(record.phone_mobile.as_deref(), ad.phone_mobile.as_deref())
                || same_text(record.title.as_deref(), ad.title.as_deref())
                || same_text(record.department.as_deref(), ad.department.as_deref())
                || same_text(record.company.as_deref(), ad.company.as_deref())
                || same_text(record.office.as_deref(), ad.office.as_deref()))
    })
}

fn normalized_text(value: &str) -> String {
    tokens::collapse_spaces(value).to_lowercase()
}

fn same_text(left: Option<&str>, right: Option<&str>) -> bool {
    let left = left.map(normalized_text).filter(|value| !value.is_empty());
    let right = right.map(normalized_text).filter(|value| !value.is_empty());
    matches!((left, right), (Some(left), Some(right)) if left == right)
}

fn same_phone(left: Option<&str>, right: Option<&str>) -> bool {
    let digits = |value: &str| {
        value
            .chars()
            .filter(|c| c.is_ascii_digit())
            .collect::<String>()
    };
    let left = left.map(digits).filter(|value| !value.is_empty());
    let right = right.map(digits).filter(|value| !value.is_empty());
    matches!((left, right), (Some(left), Some(right)) if left == right)
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    #[test]
    fn exact_origin_scope_requires_same_opened_handle_path_and_configured_path() {
        let path = Some(b"synthetic opened path".to_vec());
        let a = origin_scope("synthetic configured A", path.clone(), path.clone()).unwrap();
        let same = origin_scope("synthetic configured A", path.clone(), path.clone()).unwrap();
        let other = origin_scope("synthetic configured B", path.clone(), path.clone()).unwrap();
        assert_eq!(a, same);
        assert_ne!(a, other);
        assert!(origin_scope(
            "synthetic configured A",
            path.clone(),
            Some(b"other opened path".to_vec())
        )
        .is_none());
        assert!(origin_scope("synthetic configured A", None, path.clone()).is_none());
        assert!(origin_scope("synthetic configured A", path, None).is_none());
    }

    #[cfg(any(windows, unix))]
    #[test]
    fn synthetic_local_file_uses_its_opened_handle_origin() {
        let mut random = [0; 16];
        getrandom::getrandom(&mut random).unwrap();
        let path = std::env::temp_dir().join(format!(
            "phonebook-origin-{:032x}.xml",
            u128::from_le_bytes(random)
        ));
        let mut options = fs::OpenOptions::new();
        options.create_new(true).write(true);
        use std::io::Write;
        let mut file = options.open(&path).unwrap();
        file.write_all(b"<IPPhoneBook/>").unwrap();
        drop(file);
        let path_text = path.to_str().unwrap();
        let (content, proof) = read_file_bounded(path_text).unwrap();
        assert_eq!(content, "<IPPhoneBook/>");
        assert!(proof.is_some());
        assert_eq!(proof, read_file_bounded(path_text).unwrap().1);
        fs::remove_file(path).unwrap();
    }

    proptest! {
        #[test]
        fn parser_never_panics_on_arbitrary_xml(input in "\\PC{0,2048}") {
            let _ = parse_phonebook_xml(&input);
        }
    }

    const SAMPLE: &str = r#"<?xml version="1.0" encoding="utf-8"?>
<IPPhoneBook>
  <Title>Yealink</Title>
  <Menu Name="Тестовое">
    <Unit Name="ТЕСТ" Phone1="310" Phone2="" Phone3="" default_photo="Resource:" />
    <Unit Name="Тест &amp; Ко" Phone1="311" Phone2="8-495-100" Phone3="" default_photo="Resource:" />
    <Menu Name="Вложенное">
      <Unit Name="Вложенный пункт" Phone1="312" />
    </Menu>
  </Menu>
  <Unit Name="Без меню" Phone1="300" />
</IPPhoneBook>"#;

    #[test]
    fn parses_units_menus_and_title() {
        let parsed = parse_phonebook_xml(SAMPLE).expect("parse");
        assert_eq!(parsed.title.as_deref(), Some("Yealink"));
        assert_eq!(parsed.units.len(), 4);

        let first = &parsed.units[0];
        assert_eq!(first.name, "ТЕСТ");
        assert_eq!(first.phones[0].as_deref(), Some("310"));
        assert_eq!(first.phones[1], None);
        assert_eq!(first.menu.as_deref(), Some("Тестовое"));

        let second = &parsed.units[1];
        assert_eq!(second.name, "Тест & Ко");
        assert_eq!(second.phones[1].as_deref(), Some("8-495-100"));

        let nested = &parsed.units[2];
        assert_eq!(nested.menu.as_deref(), Some("Вложенное"));

        let plain = &parsed.units[3];
        assert_eq!(plain.menu, None);
    }

    #[test]
    fn malformed_xml_is_external_file_error() {
        let error = parse_phonebook_xml("<IPPhoneBook><Menu Name=\"x\">").expect_err("error");
        assert_eq!(error.code(), "EXTERNAL_FILE");
    }

    #[test]
    fn file_without_units_is_rejected() {
        let error = parse_phonebook_xml("<IPPhoneBook><Title>Yealink</Title></IPPhoneBook>")
            .expect_err("error");
        assert_eq!(error.code(), "EXTERNAL_FILE");
    }

    #[test]
    fn bom_is_tolerated() {
        let parsed = parse_phonebook_xml(&format!("\u{feff}{SAMPLE}")).expect("parse");
        assert_eq!(parsed.title.as_deref(), Some("Yealink"));
    }

    #[test]
    fn records_map_phones_and_department() {
        let parsed = parse_phonebook_xml(SAMPLE).expect("parse");
        let records = build_records(&parsed, "Yealink");
        assert_eq!(records.len(), 4);

        let first = &records[0];
        assert_eq!(first.display_name, "ТЕСТ");
        assert_eq!(first.ip_phone.as_deref(), Some("310"));
        assert_eq!(first.department.as_deref(), Some("Тестовое"));
        assert_eq!(first.company.as_deref(), Some("Yealink"));
        // The number also searches the tail: the trigram index is built on the same tokens.
        assert!(first.tokens.contains("310"));
    }

    #[test]
    fn guid_is_deterministic_and_content_dependent() {
        let parsed = parse_phonebook_xml(SAMPLE).expect("parse");
        let again = parse_phonebook_xml(SAMPLE).expect("parse");
        let left = build_records(&parsed, "Yealink");
        let right = build_records(&again, "Yealink");
        assert_eq!(left[0].object_guid, right[0].object_guid);
        assert_ne!(left[0].object_guid, left[1].object_guid);
        assert!(left[0].object_guid.starts_with("ext-"));
    }

    #[test]
    fn xml_to_db_is_searchable_by_name_and_phone_tail() {
        use crate::services::db::{Db, SearchParams};

        let parsed = parse_phonebook_xml(SAMPLE).expect("parse");
        let records = build_records(&parsed, "Yealink");
        let db = Db::open_in_memory().expect("db");
        db.replace_external_users("Yealink", &records)
            .expect("load");

        let by_name = db
            .search(SearchParams {
                query: Some("Тест".into()),
                ..Default::default()
            })
            .expect("name search");
        assert!(by_name.items.iter().any(|item| item
            .display_name
            .as_deref()
            .unwrap_or_default()
            .contains("Тест")));

        let by_phone = db
            .search(SearchParams {
                query: Some("100".into()),
                ..Default::default()
            })
            .expect("phone search");
        assert!(by_phone.items.iter().any(|item| item
            .display_name
            .as_deref()
            .unwrap_or_default()
            .contains("Тест & Ко")));
    }

    #[test]
    fn refresh_imports_each_file_as_its_own_source() {
        use crate::services::db::Db;

        let db = Db::open_in_memory().expect("db");
        let dir = std::env::temp_dir().join(format!(
            "kmpb-external-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .expect("time")
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).expect("temp dir");
        let first = dir.join("first.xml");
        let second = dir.join("second.xml");
        std::fs::write(&first, SAMPLE.replace("Yealink", "Source A")).expect("first");
        std::fs::write(&second, SAMPLE.replace("Yealink", "Source B")).expect("second");

        let paths = vec![
            first.to_string_lossy().into_owned(),
            second.to_string_lossy().into_owned(),
        ];
        let result = refresh(&db, true, &paths, true).expect("refresh");
        let ExternalRefresh::Loaded { sources, count } = result else {
            panic!("expected loaded result");
        };
        assert_eq!(count, 8);
        assert_eq!(sources.len(), 2);
        assert_eq!(sources[0].organization, "Source A");
        assert_eq!(sources[1].organization, "Source B");
        assert_eq!(db.count().expect("count"), 8);
        let orgs = db.list_organizations().expect("orgs");
        assert!(orgs.contains(&"Source A".to_string()));
        assert!(orgs.contains(&"Source B".to_string()));

        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn missing_source_keeps_cached_entries() {
        use crate::services::db::Db;

        let db = Db::open_in_memory().expect("db");
        let parsed = parse_phonebook_xml(SAMPLE).expect("parse");
        let records = build_records(&parsed, "Yealink");
        db.replace_external_sources(&[("Yealink".to_string(), records)])
            .expect("load");

        let missing = std::env::temp_dir()
            .join("kmpb-external-missing.xml")
            .to_string_lossy()
            .into_owned();
        let result = refresh(&db, true, &[missing], true).expect("cached fallback");
        assert_eq!(result, ExternalRefresh::Cached { count: 4 });
        assert_eq!(db.external_count().expect("count"), 4);
    }

    #[test]
    fn external_duplicate_of_ad_contact_is_filtered() {
        let parsed = parse_phonebook_xml(SAMPLE).expect("parse");
        let records = build_records(&parsed, "Yealink");
        let external = &records[0];
        let ad = AdDuplicateRecord {
            display_name: external.display_name.clone(),
            title: None,
            department: external.department.clone(),
            company: None,
            office: None,
            email: None,
            ip_phone: external.ip_phone.clone(),
            phone_external: None,
            phone_mobile: None,
        };

        assert!(is_ad_duplicate(external, std::slice::from_ref(&ad)));

        let mut wrong_name = ad.clone();
        wrong_name.display_name = format!("{} 2", external.display_name);
        assert!(!is_ad_duplicate(external, &[wrong_name]));

        let unrelated = AdDuplicateRecord {
            display_name: external.display_name.clone(),
            title: None,
            department: None,
            company: None,
            office: None,
            email: Some("other@example.invalid".into()),
            ip_phone: Some("999999".into()),
            phone_external: None,
            phone_mobile: None,
        };
        assert!(!is_ad_duplicate(external, &[unrelated]));
    }

    #[test]
    fn duplicate_detection_with_map_matches_original() {
        let parsed = parse_phonebook_xml(SAMPLE).expect("parse");
        let records = build_records(&parsed, "Yealink");
        let external = &records[0];

        let ad = AdDuplicateRecord {
            display_name: external.display_name.clone(),
            title: None,
            department: external.department.clone(),
            company: None,
            office: None,
            email: None,
            ip_phone: external.ip_phone.clone(),
            phone_external: None,
            phone_mobile: None,
        };

        let ad_contacts = vec![ad];
        let ad_map = build_ad_duplicate_map(&ad_contacts);

        // Map-based result must match original slice-based result.
        assert_eq!(
            is_ad_duplicate_with_map(external, &ad_map),
            is_ad_duplicate(external, &ad_contacts)
        );

        // Wrong name: no match in either.
        let mut wrong_name_record = ad_contacts[0].clone();
        wrong_name_record.display_name = format!("{} 2", external.display_name);
        let wrong_contacts = vec![wrong_name_record];
        let wrong_map = build_ad_duplicate_map(&wrong_contacts);
        assert_eq!(
            is_ad_duplicate_with_map(external, &wrong_map),
            is_ad_duplicate(external, &wrong_contacts)
        );
        assert!(!is_ad_duplicate_with_map(external, &wrong_map));

        // Unrelated contact: same name but no matching attributes.
        let unrelated = AdDuplicateRecord {
            display_name: external.display_name.clone(),
            title: None,
            department: None,
            company: None,
            office: None,
            email: Some("other@example.invalid".into()),
            ip_phone: Some("999999".into()),
            phone_external: None,
            phone_mobile: None,
        };
        let unrelated_contacts = vec![unrelated];
        let unrelated_map = build_ad_duplicate_map(&unrelated_contacts);
        assert_eq!(
            is_ad_duplicate_with_map(external, &unrelated_map),
            is_ad_duplicate(external, &unrelated_contacts)
        );
        assert!(!is_ad_duplicate_with_map(external, &unrelated_map));

        // Empty AD contacts: no duplicates.
        let empty_map = build_ad_duplicate_map(&[]);
        assert!(!is_ad_duplicate_with_map(external, &empty_map));
    }

    #[test]
    fn oversized_file_is_rejected_without_full_read() {
        use crate::services::db::Db;

        let db = Db::open_in_memory().expect("db");
        let dir = std::env::temp_dir().join(format!(
            "kmpb-external-oversize-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .expect("time")
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).expect("temp dir");

        // Create a file larger than MAX_FILE_BYTES.
        let big_file = dir.join("big.xml");
        let mut content = String::from(
            "<?xml version=\"1.0\" encoding=\"utf-8\"?>\n<IPPhoneBook>\n<Title>Big</Title>\n",
        );
        // Pad with enough data to exceed MAX_FILE_BYTES (8 MB).
        let padding_line = "A".repeat(1024);
        while content.len() as u64 <= MAX_FILE_BYTES {
            content.push_str(&padding_line);
            content.push('\n');
        }
        std::fs::write(&big_file, &content).expect("write big file");

        let path = big_file.to_string_lossy().into_owned();
        let result = refresh(&db, true, &[path], false);
        // Should fail with ExternalFile error about oversized file.
        assert!(result.is_err());
        let error = result.unwrap_err();
        assert_eq!(error.code(), "EXTERNAL_FILE");

        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn configured_path_dedupe_preserves_order() {
        use crate::services::db::Db;

        let db = Db::open_in_memory().expect("db");
        let dir = std::env::temp_dir().join(format!(
            "kmpb-external-dedupe-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .expect("time")
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).expect("temp dir");

        let first = dir.join("first.xml");
        std::fs::write(&first, SAMPLE.replace("Yealink", "Source A")).expect("first");

        let first_path = first.to_string_lossy().into_owned();

        // Pass the same path multiple times (with whitespace variations).
        let paths = vec![
            format!("  {}  ", first_path),
            first_path.clone(),
            format!(" {}", first_path),
        ];

        let result = refresh(&db, true, &paths, false).expect("refresh");
        let ExternalRefresh::Loaded { sources, count } = result else {
            panic!("expected loaded result");
        };
        // Should only load once despite duplicate paths.
        assert_eq!(sources.len(), 1);
        assert_eq!(count, 4);

        std::fs::remove_dir_all(&dir).ok();
    }
}

#[cfg(test)]
mod ownership_external_tests {
    use super::*;
    use crate::services::db::DisplayOwner;
    use crate::services::directory_cursor::DirectoryCommit;
    #[test]
    fn missing_xml_reports_verification_without_old_filtered_count() {
        let db = Db::open_in_memory().unwrap();
        let owner = DisplayOwner {
            token: [9; 16],
            durable: true,
        };
        let full = DirectoryCommit::plan([1; 16], None, None, true);
        db.apply_owned_directory_selection_deferred("AD", &[], &full, owner)
            .unwrap();
        // Empty XML source is still a successfully selected source and its
        // basis must not be interpreted as a verified empty after revocation.
        db.replace_external_sources_checked(
            &[("XML".into(), Vec::new())],
            db.external_snapshot().unwrap(),
            true,
            Some(&[5; 32]),
        )
        .unwrap();
        db.hide_directory_source("AD").unwrap();
        let missing = std::env::temp_dir().join(format!(
            "phonebook-ownership-missing-{}-{}.xml",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let result = refresh(&db, true, &[missing.to_string_lossy().into_owned()], true).unwrap();
        assert_eq!(result, ExternalRefresh::VerificationRequired);
    }
}
