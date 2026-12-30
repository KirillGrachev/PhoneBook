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
    run_blocking(move || search_directory(&db, params)).await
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
    run_blocking(move || db.get_by_id(&id)).await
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
    run_blocking(move || {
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
    run_blocking(move || db.list_organizations()).await
}

/// Total number of contacts in the cache (first-run UX).
#[tauri::command]
pub async fn count_contacts(state: State<'_, AppState>) -> Result<u64, AppError> {
    let db = state.db.clone();
    run_blocking(move || db.count()).await
}

/// Account duplicate preview: how many clusters and records the cleanup will remove
/// (the match rule is in [`crate::services::db::dedup`]).
#[tauri::command]
pub async fn preview_duplicate_contacts(
    state: State<'_, AppState>,
) -> Result<DuplicatesPreview, AppError> {
    let db = state.db.clone();
    run_blocking(move || db.duplicates_preview()).await
}

/// Duplicate cleanup: returns the number of deleted records.
#[tauri::command]
pub async fn deduplicate_contacts(state: State<'_, AppState>) -> Result<usize, AppError> {
    let db = state.db.clone();
    run_blocking(move || db.deduplicate()).await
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
