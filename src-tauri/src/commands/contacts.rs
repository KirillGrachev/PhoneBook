//! Directory commands.
//!
//! All selections come from the local SQLite cache - but run in a pool
//! blocking tasks via [`super::run_blocking`]: synchronous commands
//! Tauri v2 run on the window's main thread, and waiting for the cache mutex
//! (background sync holds it in a large transaction) would freeze
//! the whole UI. An async command hands the wait to the runtime; the window stays alive.

use tauri::State;

use crate::error::AppError;
use crate::services::db::{
    Db, DuplicatesPreview, Employee, SearchPage, SearchParams, PHOTO_MAX_BYTES,
};
use crate::state::AppState;

use super::run_blocking;

/// Initial/current visibility epoch for frontend query quarantine. No
/// credential, source identifier or private owner token crosses IPC.
#[tauri::command]
pub fn get_directory_visibility(
    state: State<'_, AppState>,
) -> crate::services::db::DirectoryVisibility {
    state.db.directory_visibility()
}

async fn visible_result<T: Send + 'static>(
    db: Db,
    job: impl FnOnce(&Db) -> Result<T, AppError> + Send + 'static,
) -> Result<T, AppError> {
    let epoch = db.visibility_epoch()?;
    let read_db = db.clone();
    let result = run_blocking(move || job(&read_db)).await?;
    db.check_visibility_epoch(epoch)?;
    Ok(result)
}

/// Contact search/browse.
///
/// The whole request contract is described by [`SearchParams`] (deserialized from
/// IPC payload; all fields are optional):
/// * `ids` - exact selection (the "My contacts" tab);
/// * `query` - full-text search (FTS5 + LIKE complement, keyboard layouts);
/// * `organization`/`organizations`/`source_org`/`department` - filters
///   (`organization` - by the AD `company` attribute with name normalization:
///   an exact key or the single lookup containing it;
///   `organizations` - union of organizations of the filter group from settings:
/// each name is resolved as `organization`; results consider the
///   union; an unresolved strict group returns nothing;
///   `source_org` - by the sync source organization; includes accounts
///   without `company`; a pair of identical `organization`+`source_org` names -
///   enterprise tab fallback to the source if the name is not found in
/// `company`; for `organizations` the same fallback triggers when
///   no group name was resolved);
/// * `title`/`office` - exact filters: clicking a job title or office
///   in the card opens the list of people with the same job title / in the same
///   office (analogous to the `department` filter);
/// * `hide_empty` (default `true`) - hide accounts without email and phones;
/// * without parameters - an alphabetical list limited by `limit`.
#[tauri::command]
pub async fn search_contacts(
    state: State<'_, AppState>,
    params: SearchParams,
) -> Result<SearchPage, AppError> {
    let db = state.db.clone();
    visible_result(db, move |db| search_directory(db, params)).await
}

fn search_directory(db: &Db, mut params: SearchParams) -> Result<SearchPage, AppError> {
    // The IPC boundary does not trust the request size: without a clamp a single call could
    // request the whole catalog, a giant offset, or tens of thousands of ids.
    params.limit = Some(params.limit.unwrap_or(300).clamp(1, 1_000));
    params.offset = Some(params.offset.unwrap_or(0).min(1_000_000));
    if let Some(query) = params.query.as_mut() {
        if query.chars().count() > 512 {
            *query = query.chars().take(512).collect();
        }
    }

    // A caller can reload or run an independent search concurrently. Its old
    // sequence number cannot identify another caller's result.
    db.search(params)
}

/// Contact card by GUID.
#[tauri::command]
pub async fn get_contact(state: State<'_, AppState>, id: String) -> Result<Employee, AppError> {
    let db = state.db.clone();
    visible_result(db, move |db| db.get_by_id(&id)).await
}

/// Avatar of a contact as a `data:` URL, or `null` when there is no photo.
///
/// Fetched lazily for the open card only, so search pages stay small. The MIME
/// type is sniffed from the magic bytes (AD `thumbnailPhoto` is usually JPEG).
#[tauri::command]
pub async fn get_contact_photo(
    state: State<'_, AppState>,
    id: String,
) -> Result<Option<String>, AppError> {
    let db = state.db.clone();
    visible_result(db, move |db| {
        let bytes = db.get_photo(&id)?;
        Ok(bytes.as_ref().and_then(|b| encode_contact_photo(b)))
    })
    .await
}

/// Encodes raw image bytes into a `data:` URL, returning `None` when the payload
/// is empty, has an unknown MIME type, or exceeds [`PHOTO_MAX_BYTES`].
fn encode_contact_photo(bytes: &[u8]) -> Option<String> {
    if bytes.is_empty() || bytes.len() > PHOTO_MAX_BYTES {
        return None;
    }
    let mime = sniff_image_mime(bytes)?;
    Some(format!(
        "data:{mime};base64,{}",
        crate::services::base64::encode(bytes)
    ))
}

/// Detects the image MIME type from magic bytes; `None` for unknown payloads.
fn sniff_image_mime(bytes: &[u8]) -> Option<&'static str> {
    if bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
        Some("image/jpeg")
    } else if bytes.starts_with(&[0x89, 0x50, 0x4E, 0x47]) {
        Some("image/png")
    } else if bytes.starts_with(b"GIF8") {
        Some("image/gif")
    } else if bytes.starts_with(b"BM") {
        Some("image/bmp")
    } else {
        None
    }
}

/// Organization list for the filter.
#[tauri::command]
pub async fn list_organizations(state: State<'_, AppState>) -> Result<Vec<String>, AppError> {
    let db = state.db.clone();
    visible_result(db, Db::list_organizations).await
}

/// Total number of contacts in the cache (first-run UX).
#[tauri::command]
pub async fn count_contacts(state: State<'_, AppState>) -> Result<u64, AppError> {
    let db = state.db.clone();
    visible_result(db, Db::count).await
}

/// Account duplicate preview: how many clusters and records the cleanup will remove
/// (the match rule is in [`crate::services::db::dedup`]).
#[tauri::command]
pub async fn preview_duplicate_contacts(
    state: State<'_, AppState>,
) -> Result<DuplicatesPreview, AppError> {
    let db = state.db.clone();
    visible_result(db, Db::duplicates_preview).await
}

pub(super) fn parse_visibility_epoch(value: &str) -> Result<u64, AppError> {
    if value.is_empty() || value.len() > 20 || !value.bytes().all(|byte| byte.is_ascii_digit()) {
        return Err(AppError::Validation("Invalid directory visibility".into()));
    }
    let epoch = value
        .parse::<u64>()
        .map_err(|_| AppError::Validation("Invalid directory visibility".into()))?;
    if epoch.to_string() != value {
        return Err(AppError::Validation("Invalid directory visibility".into()));
    }
    Ok(epoch)
}

fn deduplicate_at_visibility(
    dir: &std::path::Path,
    db: &Db,
    epoch: u64,
) -> Result<usize, AppError> {
    // The preview epoch is checked under the config -> DB ordering, not
    // replaced with the epoch of an unrelated directory at IPC admission.
    crate::services::config::ConfigStore::with_current_directory_view(dir, db, epoch, || {
        db.deduplicate()
    })
}

/// Local annotation requests do not accept or return a private owner token.
#[tauri::command]
pub async fn get_contact_annotation(
    id: String,
    visibility_epoch: String,
    state: State<'_, AppState>,
) -> Result<crate::services::config::annotations::ContactAnnotation, AppError> {
    let epoch = parse_visibility_epoch(&visibility_epoch)?;
    let dir = state.config_dir.clone();
    let db = state.db.clone();
    run_blocking(move || {
        crate::services::config::ConfigStore::contact_annotation(&dir, &db, epoch, &id, None)
    })
    .await
}

#[tauri::command]
pub async fn set_contact_annotation(
    id: String,
    visibility_epoch: String,
    change: crate::services::config::annotations::AnnotationChange,
    state: State<'_, AppState>,
) -> Result<crate::services::config::annotations::ContactAnnotation, AppError> {
    let epoch = parse_visibility_epoch(&visibility_epoch)?;
    let dir = state.config_dir.clone();
    let db = state.db.clone();
    run_blocking(move || {
        crate::services::config::ConfigStore::contact_annotation(
            &dir,
            &db,
            epoch,
            &id,
            Some(change),
        )
    })
    .await
}

#[tauri::command]
pub async fn get_visible_favorites(
    visibility_epoch: String,
    state: State<'_, AppState>,
) -> Result<crate::services::config::annotations::VisibleFavorites, AppError> {
    let epoch = parse_visibility_epoch(&visibility_epoch)?;
    let dir = state.config_dir.clone();
    let db = state.db.clone();
    run_blocking(move || crate::services::config::ConfigStore::visible_favorites(&dir, &db, epoch))
        .await
}

/// Duplicate cleanup for the directory epoch confirmed by the user.
#[tauri::command]
pub async fn deduplicate_contacts(
    visibility_epoch: String,
    state: State<'_, AppState>,
) -> Result<usize, AppError> {
    let epoch = parse_visibility_epoch(&visibility_epoch)?;
    let db = state.db.clone();
    let dir = state.config_dir.clone();
    run_blocking(move || deduplicate_at_visibility(&dir, &db, epoch)).await
}

#[cfg(test)]
mod tests {
    use super::*;

    fn demo_record(
        id: &str,
        name: &str,
        org: &str,
        department: &str,
    ) -> crate::services::db::UserRecord {
        crate::services::db::UserRecord {
            object_guid: id.into(),
            sam_account_name: Some(id.into()),
            first_name: None,
            last_name: None,
            middle_name: None,
            display_name: name.into(),
            sort_key: crate::services::tokens::sort_key(name),
            title: Some("Demo Role".into()),
            department: Some(department.into()),
            company: Some(org.into()),
            office: Some("Demo Office".into()),
            email: Some(format!("{id}@example.invalid")),
            ip_phone: None,
            phone_external: None,
            phone_mobile: None,
            manager: None,
            manager_guid: None,
            pager: None,
            usn_changed: None,
            tokens: crate::services::tokens::initials_tokens(name).join(" "),
            photo: None,
        }
    }

    #[test]
    fn visibility_epoch_accepts_only_canonical_u64() {
        assert_eq!(parse_visibility_epoch("0").unwrap(), 0);
        assert_eq!(
            parse_visibility_epoch("18446744073709551615").unwrap(),
            u64::MAX
        );
        for invalid in ["", "+1", "-1", "01", " 1", "18446744073709551616", "1.0"] {
            assert!(parse_visibility_epoch(invalid).is_err());
        }
    }

    #[test]
    fn duplicate_confirmation_for_retired_epoch_cannot_mutate_current_directory() {
        let db = Db::open_in_memory().unwrap();
        let mut a = demo_record("a", "Synthetic Person", "Demo", "Support");
        let mut b = demo_record("b", "Synthetic Person", "Demo", "Support");
        a.email = Some("same@example.invalid".into());
        b.email = a.email.clone();
        db.replace_org_users("Demo", &[a, b]).unwrap();
        db.replace_org_users("Other", &[demo_record("c", "Other Person", "Other", "IT")])
            .unwrap();
        assert_eq!(db.duplicates_preview().unwrap().removable, 1);
        let before = db.visibility_epoch().unwrap();
        db.hide_directory_sources(&["Other"]).unwrap();
        let current = db.visibility_epoch().unwrap();
        assert_ne!(before, current);
        let mut random = [0u8; 16];
        getrandom::getrandom(&mut random).unwrap();
        let dir =
            std::env::temp_dir().join(format!("phonebook-epoch-{}", u128::from_le_bytes(random)));
        // Absent synthetic configuration: defaults only, no keyring or disk writes.
        assert!(!dir.exists());
        assert!(deduplicate_at_visibility(&dir, &db, before).is_err());
        assert_eq!(db.duplicates_preview().unwrap().removable, 1);
        assert_eq!(deduplicate_at_visibility(&dir, &db, current).unwrap(), 1);
        assert_eq!(db.duplicates_preview().unwrap().removable, 0);
        assert!(!dir.exists());
    }

    #[test]
    fn search_results_never_depend_on_legacy_request_sequence() {
        let db = Db::open_in_memory().unwrap();
        db.replace_org_users(
            "Demo Alpha",
            &[demo_record(
                "alpha",
                "Alpha Person",
                "Demo Alpha",
                "Support",
            )],
        )
        .unwrap();
        db.replace_org_users(
            "Demo Beta",
            &[demo_record("beta", "Beta Person", "Demo Beta", "Research")],
        )
        .unwrap();

        let assert_page = |params, expected| {
            let page = search_directory(&db, params).unwrap();
            assert_eq!(page.total, 1);
            assert_eq!(page.items[0].object_guid, expected);
        };
        assert_page(
            SearchParams {
                query: Some("Alpha".into()),
                request_id: Some(u64::MAX),
                ..Default::default()
            },
            "alpha",
        );
        // Webview reload resets the old JS counter. This independent filter still works.
        assert_page(
            SearchParams {
                organization: Some("Demo Beta".into()),
                department: Some("Research".into()),
                request_id: Some(1),
                ..Default::default()
            },
            "beta",
        );
        // A missing manager is not the last successful page.
        let page = search_directory(
            &db,
            SearchParams {
                query: Some("Missing Person".into()),
                request_id: Some(2),
                limit: Some(1),
                ..Default::default()
            },
        )
        .unwrap();
        assert_eq!(page.total, 0);
        assert!(page.items.is_empty());
        // Same query and same filters still use the exact DB cache across IDs.
        assert_page(
            SearchParams {
                query: Some("Alpha".into()),
                request_id: Some(0),
                ..Default::default()
            },
            "alpha",
        );
    }

    #[test]
    fn later_scope_completion_does_not_replace_an_earlier_request() {
        let db = Db::open_in_memory().unwrap();
        db.replace_org_users(
            "Demo",
            &[
                demo_record("alpha", "Alpha Person", "Demo", "Support"),
                demo_record("beta", "Beta Person", "Demo", "Research"),
            ],
        )
        .unwrap();
        let (ready, waiting) = std::sync::mpsc::channel();
        let (release, proceed) = std::sync::mpsc::channel();
        let old_db = db.clone();
        let old = std::thread::spawn(move || {
            ready.send(()).unwrap();
            proceed.recv().unwrap();
            search_directory(
                &old_db,
                SearchParams {
                    query: Some("Alpha".into()),
                    request_id: Some(1),
                    ..Default::default()
                },
            )
            .unwrap()
        });
        waiting.recv().unwrap();
        let newer = search_directory(
            &db,
            SearchParams {
                department: Some("Research".into()),
                request_id: Some(2),
                ..Default::default()
            },
        )
        .unwrap();
        release.send(()).unwrap();
        let earlier = old.join().unwrap();
        assert_eq!(newer.items[0].object_guid, "beta");
        assert_eq!(earlier.items[0].object_guid, "alpha");
        assert_eq!(earlier.total, 1);
    }

    #[test]
    fn encode_contact_photo_empty_returns_none() {
        assert_eq!(encode_contact_photo(&[]), None);
    }

    #[test]
    fn encode_contact_photo_unknown_mime_returns_none() {
        let bytes = b"not an image at all";
        assert_eq!(encode_contact_photo(bytes), None);
    }

    #[test]
    fn encode_contact_photo_oversized_returns_none() {
        // Build a JPEG-magic payload that exceeds the 2 MiB cap.
        let mut bytes = vec![0xFF, 0xD8, 0xFF];
        bytes.resize(PHOTO_MAX_BYTES + 1, 0);
        assert_eq!(encode_contact_photo(&bytes), None);
    }

    #[test]
    fn encode_contact_photo_jpeg_at_cap_succeeds() {
        // JPEG magic + padding to exactly the cap.
        let mut bytes = vec![0xFF, 0xD8, 0xFF];
        bytes.resize(PHOTO_MAX_BYTES, 0);
        let result = encode_contact_photo(&bytes);
        assert!(result.is_some());
        let url = result.unwrap();
        assert!(url.starts_with("data:image/jpeg;base64,"));
    }

    #[test]
    fn encode_contact_photo_png_normal_size() {
        // Minimal PNG-like magic bytes followed by some data.
        let mut bytes = vec![0x89, 0x50, 0x4E, 0x47];
        bytes.extend_from_slice(&[0x0D, 0x0A, 0x1A, 0x0A]); // PNG header remainder
        bytes.extend_from_slice(b"fake-png-data");
        let result = encode_contact_photo(&bytes);
        assert!(result.is_some());
        let url = result.unwrap();
        assert!(url.starts_with("data:image/png;base64,"));
    }

    #[test]
    fn encode_contact_photo_gif_normal_size() {
        let mut bytes = b"GIF89a".to_vec();
        bytes.extend_from_slice(b"\x00\x00");
        let result = encode_contact_photo(&bytes);
        assert!(result.is_some());
        let url = result.unwrap();
        assert!(url.starts_with("data:image/gif;base64,"));
    }

    #[test]
    fn encode_contact_photo_bmp_normal_size() {
        let mut bytes = b"BM".to_vec();
        bytes.extend_from_slice(&[0x00; 20]);
        let result = encode_contact_photo(&bytes);
        assert!(result.is_some());
        let url = result.unwrap();
        assert!(url.starts_with("data:image/bmp;base64,"));
    }
}
