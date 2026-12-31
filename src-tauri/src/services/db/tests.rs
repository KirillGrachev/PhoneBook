//! Cache unit tests: search, filters, sync, lookups, schema.

use super::*;

fn record(guid: &str, org: &str, display: &str, department: &str, phone_tail: &str) -> UserRecord {
    let tokens = crate::services::tokens::initials_tokens(display).join(" ");
    UserRecord {
        object_guid: guid.into(),
        sam_account_name: Some(guid.into()),
        first_name: None,
        last_name: None,
        middle_name: None,
        display_name: display.into(),
        sort_key: crate::services::tokens::sort_key(display),
        title: Some("Специалист".into()),
        department: Some(department.into()),
        company: Some(org.into()),
        office: Some("Каб. 101".into()),
        email: Some(format!("{guid}@kmaruda.ru")),
        ip_phone: Some(format!("56{phone_tail}")),
        phone_external: Some(format!("+7 (495) 123-{phone_tail}-89")),
        phone_mobile: None,
        manager: None,
        manager_guid: None,
        pager: None,
        usn_changed: Some(1),
        tokens,
        photo: None,
    }
}

fn sample_db() -> Db {
    let db = Db::open_in_memory().expect("in-memory db");
    db.replace_org_users(
        "КМАруда",
        &[
            record("g1", "КМАруда", "Иванов Иван Иванович", "IT отдел", "11"),
            record("g2", "КМАруда", "Петров Пётр Петрович", "Бухгалтерия", "22"),
        ],
    )
    .expect("sync org 1");
    db.replace_org_users(
        "Глобал Строй",
        &[record("g3", "Глобал Строй", "Смирнова Анна", "Кадры", "33")],
    )
    .expect("sync org 2");
    db
}

/// Number of rows in the table - for lookup deduplication checks.
fn table_count(db: &Db, table: &str) -> i64 {
    let guard = db.conn_for_tests().lock().expect("lock");
    guard
        .query_row(&format!("SELECT COUNT(*) FROM {table}"), [], |row| {
            row.get(0)
        })
        .expect("count")
}

#[test]
fn browse_returns_everything_sorted() {
    let db = sample_db();
    let all = db.search(SearchParams::default()).expect("browse").items;
    assert_eq!(all.len(), 3);
    assert_eq!(all[0].display_name.as_deref(), Some("Иванов Иван Иванович"));
}

#[test]
fn hide_empty_toggle_filters_accounts_without_contacts() {
    let db = Db::open_in_memory().expect("in-memory db");
    let mut empty = record("g4", "КМАруда", "Пустой Пользователь", "IT отдел", "44");
    empty.email = None;
    empty.ip_phone = None;
    empty.phone_external = None;
    empty.phone_mobile = None;
    db.replace_org_users(
        "КМАруда",
        &[
            record("g1", "КМАруда", "Иванов Иван Иванович", "IT отдел", "11"),
            empty,
        ],
    )
    .expect("sync");

    let hidden = db
        .search(SearchParams {
            hide_empty: true,
            ..Default::default()
        })
        .expect("search hidden");
    assert_eq!(hidden.total, 1, "учётка без почты и телефонов скрыта");
    assert_eq!(hidden.items[0].object_guid, "g1");

    let shown = db
        .search(SearchParams {
            hide_empty: false,
            ..Default::default()
        })
        .expect("search shown");
    assert_eq!(shown.total, 2, "выключенный тумблер показывает все учётки");
}

#[test]
fn searches_by_name_prefix() {
    let db = sample_db();
    let found = db
        .search(SearchParams {
            query: Some("иван".into()),
            ..Default::default()
        })
        .expect("search")
        .items;
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].object_guid, "g1");
}

#[test]
fn searches_by_full_email() {
    let db = sample_db();
    // The whole address: the FTS tokenizer splits it into parts, the query must
    // require all parts, rather than searching for one glued token.
    let found = db
        .search(SearchParams {
            query: Some("g1@kmaruda.ru".into()),
            ..Default::default()
        })
        .expect("email search")
        .items;
    assert_eq!(found.len(), 1, "найден ровно один адрес: {found:?}");
    assert_eq!(found[0].object_guid, "g1");

    let upper = db
        .search(SearchParams {
            query: Some("G1@KMARUDA.RU".into()),
            ..Default::default()
        })
        .expect("email search uppercase");
    assert_eq!(upper.total, 1, "регистр адреса не важен");
}

#[test]
fn searches_by_phone_tail_ignoring_formatting() {
    let db = sample_db();
    let found = db
        .search(SearchParams {
            query: Some("22-89".into()),
            ..Default::default()
        })
        .expect("search")
        .items;
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].object_guid, "g2");
}

#[test]
fn searches_with_wrong_keyboard_layout() {
    let db = sample_db();
    // "gtnhjd" — "petrov" typed on the English layout.
    let found = db
        .search(SearchParams {
            query: Some("gtnhjd".into()),
            ..Default::default()
        })
        .expect("search")
        .items;
    assert!(
        found.iter().any(|e| e.object_guid == "g2"),
        "найден Петров: {found:?}"
    );
}

#[test]
fn substring_match_works_via_trigram_index() {
    let db = sample_db();
    // "gal" is a substring in the middle of "Bukhgalteriya", the FTS prefix does not take it.
    let found = db
        .search(SearchParams {
            query: Some("хгал".into()),
            ..Default::default()
        })
        .expect("search")
        .items;
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].object_guid, "g2");
}

#[test]
fn trigram_substring_search_is_case_insensitive() {
    let db = sample_db();
    // An upper-case query finds a lower-case value: hay is stored
    // in lower; the query is normalized the same way.
    let upper = db
        .search(SearchParams {
            query: Some("БУХГ".into()),
            ..Default::default()
        })
        .expect("search");
    assert_eq!(upper.total, 1, "верхний регистр находит строчное значение");
}

#[test]
fn null_fts_guid_does_not_break_complement_count() {
    let db = sample_db();
    // Protection against NOT IN three-valued logic: an FTS row with a NULL guid must not
    // clear the extra results (object_guid is always present in the working database,
    // but the guard is cheap and pins the contract).
    {
        let conn = db.conn_for_tests().lock().expect("lock");
        conn.execute(
            "INSERT INTO users_fts (object_guid, display_name) VALUES (NULL, 'фантом')",
            [],
        )
        .expect("insert null guid");
    }
    let found = db
        .search(SearchParams {
            query: Some("хгал".into()),
            ..Default::default()
        })
        .expect("search");
    assert_eq!(found.total, 1, "NULL-guid не ломает NOT IN: {found:?}");
    assert_eq!(found.items[0].object_guid, "g2");
}

#[test]
fn short_substring_still_found_via_like() {
    let db = sample_db();
    // Two characters: unavailable to trigrams, the LIKE fallback works.
    let found = db
        .search(SearchParams {
            query: Some("ух".into()),
            ..Default::default()
        })
        .expect("search")
        .items;
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].object_guid, "g2");
}

#[test]
fn filters_by_organization_and_department() {
    let db = sample_db();
    let org = db
        .search(SearchParams {
            organization: Some("КМАруда".into()),
            ..Default::default()
        })
        .expect("org filter")
        .items;
    assert_eq!(org.len(), 2);

    let dept = db
        .search(SearchParams {
            organization: Some("КМАруда".into()),
            department: Some("Бухгалтерия".into()),
            ..Default::default()
        })
        .expect("dept filter")
        .items;
    assert_eq!(dept.len(), 1);
    assert_eq!(dept[0].object_guid, "g2");
}

#[test]
fn source_org_filter_includes_accounts_without_company() {
    let db = sample_db();
    // Service account from the "KMAruda" AD without the company attribute.
    let mut svc = record("g4", "КМАруда", "svc-backup", "IT отдел", "44");
    svc.company = None;
    db.replace_org_users(
        "КМАруда",
        &[
            record("g1", "КМАруда", "Иванов Иван Иванович", "IT отдел", "11"),
            record("g2", "КМАруда", "Петров Пётр Петрович", "Бухгалтерия", "22"),
            svc,
        ],
    )
    .expect("resync");

    // The AD company attribute filter excludes the service account.
    let by_company = db
        .search(SearchParams {
            organization: Some("КМАруда".into()),
            ..Default::default()
        })
        .expect("org filter")
        .items;
    assert_eq!(by_company.len(), 2);
    assert!(!by_company.iter().any(|e| e.object_guid == "g4"));

    // The sync source filter includes it (the "Enterprise" tab).
    let by_source = db
        .search(SearchParams {
            source_org: Some("КМАруда".into()),
            ..Default::default()
        })
        .expect("source filter")
        .items;
    assert_eq!(by_source.len(), 3);
    assert!(by_source.iter().any(|e| e.object_guid == "g4"));
    assert!(
        !by_source.iter().any(|e| e.object_guid == "g3"),
        "чужая организация не попадает в выдачу"
    );

    // The organization list for the filter contains no empty names.
    let orgs = db.list_organizations().expect("orgs");
    assert!(orgs.iter().all(|o| !o.trim().is_empty()));
}

#[test]
fn ids_selection_respects_limit_and_offset() {
    let db = sample_db();
    let page = db
        .search(SearchParams {
            ids: Some(vec!["g3".into(), "g1".into(), "g2".into()]),
            limit: Some(1),
            offset: Some(1),
            ..Default::default()
        })
        .expect("ids page");
    assert_eq!(page.total, 3);
    assert_eq!(page.items.len(), 1);
    assert_eq!(page.items[0].object_guid, "g2");
}

#[test]
fn saved_ids_are_a_bounded_stable_set_across_pages() {
    let db = Db::open_in_memory().unwrap();
    let mut records: Vec<_> = (0..1002)
        .map(|index| {
            record(
                &format!("saved-{index:04}"),
                "Demo",
                "Same name",
                "Team",
                "00",
            )
        })
        .collect();
    records[1001].email = None;
    records[1001].ip_phone = None;
    records[1001].phone_external = None;
    db.replace_org_users("Demo", &records).unwrap();
    let mut ids: Vec<_> = records
        .iter()
        .rev()
        .map(|record| record.object_guid.clone())
        .collect();
    ids.extend(["saved-0000".into(), "absent".into()]);
    let search = |offset, limit, hide_empty| {
        db.search(SearchParams {
            ids: Some(ids.clone()),
            offset: Some(offset),
            limit: Some(limit),
            hide_empty,
            ..Default::default()
        })
        .unwrap()
    };
    let first = search(0, 1000, false);
    let last = search(1000, 1000, false);
    assert_eq!(first.total, 1002);
    assert_eq!(last.total, 1002);
    assert_eq!(first.items.len(), 1000);
    assert_eq!(last.items.len(), 2);
    assert_eq!(first.items[0].object_guid, "saved-0000");
    assert_eq!(first.items[999].object_guid, "saved-0999");
    assert_eq!(last.items[0].object_guid, "saved-1000");
    assert_eq!(last.items[1].object_guid, "saved-1001");
    let filtered = search(1000, 1000, true);
    assert_eq!(filtered.total, 1001);
    assert_eq!(filtered.items.len(), 1);
    assert_eq!(filtered.items[0].object_guid, "saved-1000");
    assert!(search(1002, 300, false).items.is_empty());
    let empty = db
        .search(SearchParams {
            ids: Some(vec![]),
            ..Default::default()
        })
        .unwrap();
    assert_eq!(empty.total, 0);
    assert!(empty.items.is_empty());
    assert!(db
        .search(SearchParams {
            ids: Some(vec!["x".repeat(MAX_SAVED_SELECTION_BYTES)]),
            ..Default::default()
        })
        .is_err());
    assert_eq!(first.directory_generation, last.directory_generation);
    assert!(first.directory_generation.is_some());
    // Same-size metadata updates change the snapshot version as well.
    let before_change = search(1000, 300, false);
    records[1000].email = Some("changed@example.invalid".into());
    records[1000].usn_changed = Some(2);
    db.merge_org_users("Demo", std::slice::from_ref(&records[1000]))
        .unwrap();
    let after_change = search(1000, 300, false);
    assert_eq!(before_change.total, after_change.total);
    assert_ne!(
        before_change.directory_generation,
        after_change.directory_generation
    );
    assert_eq!(
        after_change.items[0].email.as_deref(),
        Some("changed@example.invalid")
    );
    // Previously cached short page must not survive a committed source update.
    let warm = search(1000, 300, false);
    assert_eq!(warm.total, 1002);
    records.pop();
    db.replace_org_users("Demo", &records).unwrap();
    let refreshed = search(1000, 300, false);
    assert_eq!(refreshed.total, 1001);
    assert_eq!(refreshed.items.len(), 1);
}

#[test]
fn saved_ids_support_valid_large_sets_and_exact_utf8_budget() {
    let db = Db::open_in_memory().unwrap();
    let records: Vec<_> = (0..5002)
        .map(|index| {
            record(
                &format!("saved-{index:04}"),
                "Demo",
                "Same name",
                "Team",
                "00",
            )
        })
        .collect();
    db.replace_org_users("Demo", &records).unwrap();
    let ids = records
        .iter()
        .rev()
        .map(|record| record.object_guid.clone())
        .collect();
    let page = db
        .search(SearchParams {
            ids: Some(ids),
            limit: Some(300),
            offset: Some(5000),
            ..Default::default()
        })
        .unwrap();
    assert_eq!(page.total, 5002);
    assert_eq!(
        page.items
            .iter()
            .map(|row| row.object_guid.as_str())
            .collect::<Vec<_>>(),
        vec!["saved-5000", "saved-5001"]
    );
    // Exactly 1 MiB is allowed, but JSON escape expansion is counted too.
    let exact = db
        .search(SearchParams {
            ids: Some(vec!["x".repeat(MAX_SAVED_SELECTION_BYTES - 4)]),
            ..Default::default()
        })
        .unwrap();
    assert_eq!(exact.total, 0);
    for oversized in [
        "\u{0410}".repeat(MAX_SAVED_SELECTION_BYTES / 2),
        "\0".repeat(MAX_SAVED_SELECTION_BYTES / 5),
    ] {
        assert!(db
            .search(SearchParams {
                ids: Some(vec![oversized]),
                ..Default::default()
            })
            .is_err());
    }
}

#[test]
fn saved_ids_preserve_russian_first_order_and_deterministic_ties() {
    let db = Db::open_in_memory().unwrap();
    let mut records = vec![
        record("yo", "Demo", "\u{0401}lka", "Team", "00"),
        record("a2", "Demo", "\u{0410}nna", "Team", "00"),
        record("a1", "Demo", "\u{0430}nna", "Team", "00"),
        record("ya", "Demo", "\u{042f}na", "Team", "00"),
        record("latin", "Demo", "Alice", "Team", "00"),
        record("rare", "Demo", "\u{0400}lena", "Team", "00"),
        record("empty", "Demo", "", "Team", "00"),
    ];
    records[6].sam_account_name = Some("Fallback name".into());
    db.replace_org_users("Demo", &records).unwrap();
    let ids = records
        .iter()
        .rev()
        .map(|record| record.object_guid.clone())
        .collect();
    let page = db
        .search(SearchParams {
            ids: Some(ids),
            ..Default::default()
        })
        .unwrap();
    assert_eq!(
        page.items
            .iter()
            .map(|row| row.object_guid.as_str())
            .collect::<Vec<_>>(),
        vec!["a1", "a2", "ya", "yo", "empty", "latin", "rare"]
    );
    // The UI can display the account fallback, but native ordering historically
    // uses the raw display name. It must not move this contact into another page.
    assert_eq!(
        page.items[4].sam_account_name.as_deref(),
        Some("Fallback name")
    );
}

#[test]
fn by_ids_selection() {
    let db = sample_db();
    let picked = db
        .search(SearchParams {
            ids: Some(vec!["g3".into(), "g1".into()]),
            ..Default::default()
        })
        .expect("ids")
        .items;
    assert_eq!(picked.len(), 2);
    // Sort alphabetically, not by id order.
    assert_eq!(picked[0].object_guid, "g1");
}

#[test]
fn resync_removes_stale_rows_of_that_org_only() {
    let db = sample_db();
    // Re-sync of KMAruda: Ivanov is "fired".
    db.replace_org_users(
        "КМАруда",
        &[record(
            "g2",
            "КМАруда",
            "Петров Пётр Петрович",
            "Бухгалтерия",
            "22",
        )],
    )
    .expect("resync");

    assert!(db.get_by_id("g1").is_err(), "Иванов удалён");
    assert!(db.get_by_id("g2").is_ok());
    assert!(db.get_by_id("g3").is_ok(), "другая организация не тронута");
    assert_eq!(db.count().expect("count"), 2);

    // FTS must not return "ghosts".
    let ghosts = db
        .search(SearchParams {
            query: Some("иванов".into()),
            ..Default::default()
        })
        .expect("search")
        .items;
    assert!(ghosts.is_empty());
}

#[test]
fn sync_meta_tracks_success_and_errors() {
    let db = sample_db();
    let meta = db.sync_meta().expect("meta");
    assert_eq!(meta.len(), 2);
    let kma = meta
        .iter()
        .find(|m| m.organization == "КМАруда")
        .expect("kma");
    assert_eq!(kma.last_count, Some(2));
    assert!(kma.last_error.is_none());
    assert!(kma.last_sync_at.unwrap() > 0);
    assert_eq!(kma.last_usn, Some(1));
    assert!(kma.last_full_sync_at.is_some());

    db.set_sync_error("КМАруда", "сервер недоступен")
        .expect("set error");
    let meta = db.sync_meta().expect("meta");
    let kma = meta.iter().find(|m| m.organization == "КМАруда").unwrap();
    assert_eq!(kma.last_error.as_deref(), Some("сервер недоступен"));
}

#[test]
fn concurrent_flushes_keep_newest_snapshot() {
    use std::sync::mpsc::{channel, RecvTimeoutError};
    use std::thread;

    const DEADLINE: Duration = Duration::from_secs(5);
    let mut db = Db::open_in_memory().expect("test db");
    // All saves below use the injected in-memory sink; this path is never opened.
    db.path = Some(PathBuf::from("synthetic-flush-test.db"));
    db.lock()
        .execute_batch(
            "CREATE TABLE flush_probe(value INTEGER); INSERT INTO flush_probe VALUES (1);",
        )
        .expect("seed");

    let (old_ready_tx, old_ready_rx) = channel();
    let (release_tx, release_rx) = channel();
    let (saved_tx, saved_rx) = channel::<Vec<u8>>();

    let first_db = db.clone();
    let first_saved = saved_tx.clone();
    let first = thread::spawn(move || {
        first_db.flush_with(|_, _, bytes| {
            old_ready_tx.send(()).expect("old snapshot");
            release_rx.recv_timeout(DEADLINE).expect("release old save");
            first_saved.send(bytes.to_vec()).expect("save old");
            Ok(())
        })
    });
    old_ready_rx.recv_timeout(DEADLINE).expect("first captured");

    // The writer's connection is available even while the first save is paused.
    {
        let conn = db.conn.try_lock().expect("save must not hold SQLite lock");
        conn.execute("UPDATE flush_probe SET value = 2", [])
            .expect("new committed data");
    }
    let guard_is_held = db.flush_lock.try_lock().is_err();

    let second_db = db.clone();
    let (second_ready_tx, second_ready_rx) = channel();
    let second = thread::spawn(move || {
        second_ready_tx.send(()).expect("second started");
        second_db.flush_with(|_, _, bytes| {
            saved_tx.send(bytes.to_vec()).expect("save new");
            Ok(())
        })
    });
    second_ready_rx
        .recv_timeout(DEADLINE)
        .expect("second started");

    // Capture a possible early write before releasing the first one; always
    // release and join both threads before asserting to avoid stranded tests.
    let early = saved_rx.recv_timeout(Duration::from_millis(150));
    release_tx.send(()).expect("release");
    first.join().expect("first thread").expect("first flush");
    second.join().expect("second thread").expect("second flush");
    assert!(guard_is_held, "the guard must be shared between clones");
    assert!(matches!(early, Err(RecvTimeoutError::Timeout)));
    let snapshots: Vec<_> = saved_rx.try_iter().collect();
    assert_eq!(snapshots.len(), 2);

    let read_value = |bytes: &[u8]| {
        let mut restored = Connection::open_in_memory().expect("restore db");
        encryption::restore(&mut restored, bytes).expect("restore synthetic snapshot");
        restored
            .query_row("SELECT value FROM flush_probe", [], |row| {
                row.get::<_, i64>(0)
            })
            .expect("restored value")
    };
    assert_eq!(read_value(&snapshots[0]), 1);
    assert_eq!(read_value(&snapshots[1]), 2);
}

#[test]
fn failed_flush_does_not_block_the_next_save() {
    let mut db = Db::open_in_memory().expect("test db");
    db.path = Some(PathBuf::from("synthetic-flush-test.db"));
    assert!(db
        .flush_with(|_, _, _| Err(AppError::Internal("synthetic save failure".into())))
        .is_err());
    db.flush_with(|_, _, _| Ok(())).expect("retry can save");
}

#[test]
fn shared_cache_serialize_restore_roundtrip() {
    let flags = OpenFlags::SQLITE_OPEN_URI
        | OpenFlags::SQLITE_OPEN_READ_WRITE
        | OpenFlags::SQLITE_OPEN_CREATE;
    let uri = format!(
        "file:phonebook-enc-{}-{}?mode=memory&cache=shared",
        std::process::id(),
        unix_now()
    );
    let mut source = Connection::open_with_flags(&uri, flags).expect("source");
    source
        .execute_batch("CREATE TABLE probe(value TEXT); INSERT INTO probe VALUES ('ok');")
        .expect("seed");
    let bytes = encryption::serialize(&mut source).expect("serialize");

    let target_uri = format!(
        "file:phonebook-enc-restored-{}-{}?mode=memory&cache=shared",
        std::process::id(),
        unix_now()
    );
    let mut target = Connection::open_with_flags(&target_uri, flags).expect("target");
    encryption::restore(&mut target, &bytes).expect("restore");
    let value: String = target
        .query_row("SELECT value FROM probe", [], |row| row.get(0))
        .expect("query");
    assert_eq!(value, "ok");
}

#[test]
fn email_with_underscore_is_searchable() {
    let db = sample_db();
    let mut user = record("g1", "КМАруда", "Грачёв Кирилл", "ИТ", "11");
    user.email = Some("Grachev_ke@metholding.com".into());
    user.usn_changed = Some(2);
    user.tokens = format!(
        "{} {}",
        user.tokens,
        crate::services::tokens::email_tokens("Grachev_ke@metholding.com").join(" ")
    );
    db.replace_org_users("КМАруда", &[user]).expect("seed");
    let page = db
        .search(SearchParams {
            query: Some("Grachev_ke@metholding.com".into()),
            ..Default::default()
        })
        .expect("search");
    assert_eq!(page.total, 1);
    assert_eq!(
        page.items[0].email.as_deref(),
        Some("Grachev_ke@metholding.com")
    );

    // Users often stop before «@»; the local part must stay searchable too.
    let local_part = db
        .search(SearchParams {
            query: Some("Grachev_ke".into()),
            ..Default::default()
        })
        .expect("local part search");
    assert_eq!(local_part.total, 1);
    assert_eq!(
        local_part.items[0].email.as_deref(),
        Some("Grachev_ke@metholding.com")
    );
}

#[test]
fn restored_shared_cache_is_visible_to_readers() {
    let flags = OpenFlags::SQLITE_OPEN_URI
        | OpenFlags::SQLITE_OPEN_READ_WRITE
        | OpenFlags::SQLITE_OPEN_CREATE;
    let uri = format!(
        "file:phonebook-restore-reader-{}-{}?mode=memory&cache=shared",
        std::process::id(),
        unix_now()
    );
    let mut source = Connection::open_with_flags(&uri, flags).expect("source");
    source
        .execute_batch("CREATE TABLE probe(value TEXT); INSERT INTO probe VALUES ('ok');")
        .expect("seed");
    let bytes = encryption::serialize(&mut source).expect("serialize");

    let target_uri = format!(
        "file:phonebook-restore-reader-target-{}-{}?mode=memory&cache=shared",
        std::process::id(),
        unix_now()
    );
    let mut target = Connection::open_with_flags(&target_uri, flags).expect("target");
    encryption::restore(&mut target, &bytes).expect("restore");

    let reader = Connection::open_with_flags(&target_uri, flags).expect("reader");
    let count: i64 = reader
        .query_row("SELECT COUNT(*) FROM probe", [], |row| row.get(0))
        .expect("reader query");
    assert_eq!(count, 1, "reader must see the restored shared-cache image");
}

#[test]
fn shared_cache_readers_serve_search() {
    let db = Db::open_shared_in_memory().expect("shared db");
    db.replace_org_users(
        "КМАруда",
        &[record("g1", "КМАруда", "Иванов Иван", "ИТ", "11")],
    )
    .expect("seed");
    let page = db
        .search(SearchParams {
            query: Some("Иванов".into()),
            ..Default::default()
        })
        .expect("search");
    assert_eq!(page.total, 1);
}

#[test]
fn reader_without_schema_falls_back_to_main_connection() {
    let base = sample_db();
    let db = Db {
        conn: Arc::clone(&base.conn),
        flush_lock: Arc::clone(&base.flush_lock),
        path: None,
        key: Arc::new(zeroize::Zeroizing::new([0u8; 32])),
        search_generation: Arc::new(AtomicU64::new(0)),
        visibility_epoch: Arc::new(AtomicU64::new(0)),
        visibility_blocked: Arc::new(std::sync::atomic::AtomicBool::new(false)),
        visibility_listener: Arc::new(Mutex::new(None)),
        search_cache: Arc::new(Mutex::new(SearchCache::default())),
        // An empty DB without a schema behaves like a broken shared-cache reader.
        readers: Arc::new(Mutex::new(vec![
            Connection::open_in_memory().expect("empty reader")
        ])),
    };

    let page = db
        .search(SearchParams {
            query: Some("Иванов".into()),
            ..Default::default()
        })
        .expect("fallback search");
    assert!(page.total > 0);
}

#[test]
fn search_cache_is_invalidated_by_writes() {
    let db = sample_db();
    let params = SearchParams {
        query: Some("Иванов".into()),
        ..Default::default()
    };
    assert!(db.search(params.clone()).expect("before").total > 0);

    let mut changed = record("g1", "КМАруда", "Сидоров Сидор", "ИТ отдел", "11");
    changed.usn_changed = Some(2);
    db.replace_org_users("КМАруда", &[changed]).expect("write");

    assert_eq!(db.search(params).expect("after").total, 0);
}

#[test]
fn delta_merge_does_not_delete_absent_users_and_tracks_usn() {
    let db = sample_db();
    let mut changed = record("g1", "КМАруда", "Иванов Иван Иванович", "IT отдел", "11");
    changed.display_name = "Иванов Иван Обновлённый".into();
    changed.usn_changed = Some(2);
    let total = db.merge_org_users("КМАруда", &[changed]).expect("merge");
    assert_eq!(total, 2, "g2 не удалён дельтой");
    let meta = db.sync_meta().expect("meta");
    let kma = meta
        .iter()
        .find(|m| m.organization == "КМАруда")
        .expect("kma");
    assert_eq!(kma.last_count, Some(2));
    assert_eq!(kma.last_usn, Some(2));
}

#[test]
fn empty_full_sync_clears_old_cursor_but_empty_delta_retains_it() {
    let db = Db::open_in_memory().expect("in-memory DB");
    let mut existing = record("fixture-guid", "Synthetic", "Synthetic Contact", "IT", "11");
    existing.usn_changed = Some(417);
    db.replace_org_users("Synthetic", std::slice::from_ref(&existing))
        .unwrap();
    let before = db.sync_meta().unwrap().remove(0);
    assert_eq!(before.last_usn, Some(417));

    db.merge_org_users("Synthetic", &[]).unwrap();
    let delta = db.sync_meta().unwrap().remove(0);
    assert_eq!(delta.last_usn, Some(417));
    assert_eq!(delta.last_count, Some(1));

    db.replace_org_users("Synthetic", &[]).unwrap();
    let empty = db.sync_meta().unwrap().remove(0);
    assert_eq!(empty.last_usn, None);
    assert_eq!(empty.last_count, Some(0));
    assert!(empty.last_full_sync_at.is_some());
    assert_eq!(db.search(SearchParams::default()).unwrap().total, 0);

    existing.usn_changed = Some(30);
    db.replace_org_users("Synthetic", &[existing]).unwrap();
    let fresh = db.sync_meta().unwrap().remove(0);
    assert_eq!(fresh.last_usn, Some(30));
    assert_eq!(fresh.last_count, Some(1));
}

#[test]
fn organizations_are_distinct_and_sorted() {
    let db = sample_db();
    let orgs = db.list_organizations().expect("orgs");
    assert_eq!(
        orgs,
        vec!["Глобал Строй".to_string(), "КМАруда".to_string()]
    );
}

#[test]
fn like_wildcards_do_not_leak_into_pattern() {
    let db = sample_db();
    // LIKE/FTS characters in the query are ignored (sanitized), rather than acting
    // as wildcards: a single "%" is equivalent to an empty query (browse).
    let wildcard = db
        .search(SearchParams {
            query: Some("%".into()),
            ..Default::default()
        })
        .expect("search");
    let browse = db.search(SearchParams::default()).expect("browse");
    assert_eq!(wildcard.total, browse.total);

    // Punctuation inside a word does not hinder search: "Ivan_ov" searches as "Ivanov".
    let underscore = db
        .search(SearchParams {
            query: Some("Иван_ов".into()),
            ..Default::default()
        })
        .expect("search");
    assert!(underscore.total >= 1);
}

#[test]
fn lookups_store_repeated_values_once() {
    let db = sample_db();
    // 3 employees, 2 organizations, 3 departments, one office for all.
    assert_eq!(table_count(&db, "users"), 3);
    assert_eq!(table_count(&db, "sources"), 2, "КМАруда и Глобал Строй");
    assert_eq!(table_count(&db, "orgs"), 2);
    assert_eq!(table_count(&db, "departments"), 3);
    assert_eq!(
        table_count(&db, "locations"),
        1,
        "одинаковый кабинет хранится одной строкой"
    );
}

#[test]
fn full_refresh_replaces_equal_numeric_usn_from_another_controller() {
    let db = Db::open_in_memory().expect("database");
    let source = "Synthetic directory";
    let mut before = record(
        "same-guid",
        "Fixture",
        "Before Alpha",
        "Old department",
        "11",
    );
    before.usn_changed = Some(417);
    before.photo = Some(vec![1, 2, 3]);
    before.email = Some("before@example.invalid".into());
    db.replace_org_users(source, &[before])
        .expect("first full sync");
    db.replace_org_users(
        "Other directory",
        &[record(
            "other-guid",
            "Other",
            "Other Contact",
            "Other",
            "22",
        )],
    )
    .unwrap();

    // The new controller can have assigned the same number to a different
    // version of this GUID. A full query must refresh every field and index.
    let mut after = record("same-guid", "Fixture", "After Beta", "New department", "33");
    after.usn_changed = Some(417);
    after.photo = Some(vec![4, 5, 6]);
    after.email = Some("after@example.invalid".into());
    db.replace_org_users(source, std::slice::from_ref(&after))
        .expect("second full sync");

    let employee = db.get_by_id("same-guid").unwrap();
    assert_eq!(employee.display_name.as_deref(), Some("After Beta"));
    assert_eq!(employee.department.as_deref(), Some("New department"));
    assert_eq!(employee.email.as_deref(), Some("after@example.invalid"));
    assert_eq!(employee.ip_phone.as_deref(), Some("5633"));
    assert_eq!(employee.usn_changed, Some(417));
    assert_eq!(db.get_photo("same-guid").unwrap(), after.photo);
    let search = |query: &str| {
        db.search(SearchParams {
            query: Some(query.into()),
            ..Default::default()
        })
        .unwrap()
    };
    assert_eq!(search("Before Alpha").total, 0);
    assert_eq!(search("5633").items[0].object_guid, "same-guid");
    assert_eq!(search("After Beta").items[0].object_guid, "same-guid");
    assert!(db.get_by_id("other-guid").is_ok());

    {
        let conn = db.conn_for_tests().lock().unwrap();
        conn.execute_batch(
            "CREATE TEMP TRIGGER reject_unnecessary_fixture BEFORE INSERT ON users
             WHEN NEW.object_guid = 'same-guid' BEGIN SELECT RAISE(ABORT, 'unchanged rewrite'); END;",
        )
        .unwrap();
    }

    // Repeating a stable full snapshot is semantically idempotent: no ghost
    // indexes or duplicate contacts, with the same source count and cursor.
    db.replace_org_users(source, std::slice::from_ref(&after))
        .unwrap();
    assert_eq!(search("After Beta").total, 1);
    assert_eq!(search("Before Alpha").total, 0);
    assert_eq!(table_count(&db, "users"), 2);
    assert_eq!(table_count(&db, "users_fts"), 2);
    assert_eq!(table_count(&db, "users_substr"), 2);
    let meta = db
        .sync_meta()
        .unwrap()
        .into_iter()
        .find(|m| m.organization == source)
        .unwrap();
    assert_eq!(meta.last_count, Some(1));
    assert_eq!(meta.last_usn, Some(417));
}

#[test]
fn delta_equal_usn_shortcut_and_changed_usn_update_are_preserved() {
    let db = Db::open_in_memory().expect("database");
    let source = "Synthetic directory";
    db.replace_org_users(
        source,
        &[
            record("same-guid", "Fixture", "Before Alpha", "IT", "11"),
            record("unseen-guid", "Fixture", "Unseen Contact", "IT", "22"),
        ],
    )
    .unwrap();
    let same_usn = record("same-guid", "Fixture", "After Beta", "IT", "11");
    db.merge_org_users(source, &[same_usn]).unwrap();
    assert_eq!(
        db.get_by_id("same-guid").unwrap().display_name.as_deref(),
        Some("Before Alpha")
    );
    assert!(db.get_by_id("unseen-guid").is_ok());

    let mut changed = record("same-guid", "Fixture", "After Beta", "IT", "33");
    changed.usn_changed = Some(2);
    db.merge_org_users(source, &[changed]).unwrap();
    assert_eq!(
        db.get_by_id("same-guid").unwrap().display_name.as_deref(),
        Some("After Beta")
    );
    assert!(db.get_by_id("unseen-guid").is_ok());
    let search = db
        .search(SearchParams {
            query: Some("After Beta".into()),
            ..Default::default()
        })
        .unwrap();
    assert_eq!(search.total, 1);
    assert_eq!(search.items[0].object_guid, "same-guid");
    let meta = db.sync_meta().unwrap().remove(0);
    assert_eq!(meta.last_count, Some(2));
    assert_eq!(meta.last_usn, Some(2));
}

#[test]
fn failed_full_refresh_preserves_rows_indexes_and_cursor() {
    let db = Db::open_in_memory().expect("database");
    let source = "Synthetic directory";
    let mut before = record("same-guid", "Fixture", "Before Alpha", "IT", "11");
    before.usn_changed = Some(417);
    db.replace_org_users(source, &[before]).unwrap();
    {
        let conn = db.conn_for_tests().lock().unwrap();
        conn.execute_batch(
            "CREATE TEMP TRIGGER reject_fixture BEFORE INSERT ON users
            WHEN NEW.object_guid = 'bad-guid' BEGIN SELECT RAISE(ABORT, 'fixture rejection'); END;",
        )
        .unwrap();
    }
    let mut changed = record("same-guid", "Fixture", "After Beta", "HR", "33");
    changed.usn_changed = Some(417);
    let mut bad = record("bad-guid", "Fixture", "Rejected Contact", "HR", "44");
    bad.usn_changed = Some(900);
    assert!(db.replace_org_users(source, &[changed, bad]).is_err());
    assert_eq!(
        db.get_by_id("same-guid").unwrap().display_name.as_deref(),
        Some("Before Alpha")
    );
    assert!(db.get_by_id("bad-guid").is_err());
    let search = |query: &str| {
        db.search(SearchParams {
            query: Some(query.into()),
            ..Default::default()
        })
        .unwrap()
    };
    assert_eq!(search("Before Alpha").total, 1);
    assert_eq!(search("After Beta").total, 0);
    assert_eq!(table_count(&db, "users_fts"), 1);
    assert_eq!(table_count(&db, "users_substr"), 1);
    assert_eq!(db.sync_meta().unwrap()[0].last_usn, Some(417));
}

#[test]
fn stale_sync_prunes_unused_lookups() {
    let db = sample_db();
    // Petrov is transferred to "HR" without an office, Ivanov is fired:
    // "IT department" and "Accounting" are no longer needed by anyone.
    let mut moved = record("g2", "КМАруда", "Петров Пётр Петрович", "Кадры", "22");
    moved.office = None;
    moved.usn_changed = Some(2); // AD raised uSNChanged on transfer
    db.replace_org_users("КМАруда", &[moved]).expect("resync");

    let guard = db.conn_for_tests().lock().expect("lock");
    let mut stmt = guard
        .prepare("SELECT name FROM departments ORDER BY name")
        .expect("prepare");
    let names: Vec<String> = stmt
        .query_map([], |row| row.get(0))
        .expect("query")
        .filter_map(Result::ok)
        .collect();
    assert_eq!(names, vec!["Кадры".to_string()]);
    // "Office 101" is still needed by Smirnova from another organization.
    drop(stmt);
    // The connection mutex is not reentrant: we release it before accessing table_count.
    drop(guard);
    assert_eq!(table_count(&db, "locations"), 1);
}

#[test]
fn foreign_keys_are_enforced() {
    let db = sample_db();
    let guard = db.conn_for_tests().lock().expect("lock");
    let inserted = guard.execute(
        "INSERT INTO users (object_guid, source_id, display_name, sort_key, updated_at)
             VALUES ('ghost', 9999, 'Призрак', 'призрак', 0)",
        [],
    );
    assert!(
        inserted.is_err(),
        "ссылка на несуществующий источник должна отклоняться"
    );
}

#[test]
fn organizations_deduplicate_case_and_spaces() {
    let db = sample_db();
    // Organization spelling variants: case and extra spaces.
    let mut first = record("d1", "Тест", "Один Иванов", "Отдел", "31");
    first.company = Some("ТЕСТ".into());
    let mut second = record("d2", "Тест", "Два Иванов", "Отдел", "32");
    second.company = Some("Тест ".into());
    db.replace_org_users("Тест", &[first, second])
        .expect("sync");

    let orgs = db.list_organizations().expect("orgs");
    let test_orgs: Vec<&String> = orgs
        .iter()
        .filter(|o| o.to_lowercase().trim() == "тест")
        .collect();
    assert_eq!(
        test_orgs.len(),
        1,
        "варианты регистра/пробелов дедуплицируются: {orgs:?}"
    );
    assert_eq!(
        test_orgs[0], "Тест",
        "отображаемый вариант — смешанный регистр, а не капс"
    );
}

#[test]
fn limit_is_respected_but_total_is_exact() {
    let db = sample_db();
    let page = db
        .search(SearchParams {
            limit: Some(2),
            ..Default::default()
        })
        .expect("browse");
    assert_eq!(page.items.len(), 2);
    assert_eq!(page.total, 3, "total — полное число контактов, без limit");
}

#[test]
fn latin_names_sort_after_cyrillic() {
    let db = sample_db();
    db.replace_org_users(
        "КМАруда",
        &[
            record("z1", "КМАруда", "adm-service", "IT отдел", "91"),
            record("z2", "КМАруда", "Абакин Пётр", "IT отдел", "92"),
        ],
    )
    .expect("sync");
    let page = db.search(SearchParams::default()).expect("browse");
    let first = page.items[0].display_name.as_deref().unwrap_or_default();
    let first_lower = first.to_lowercase();
    assert!(
        first_lower
            .chars()
            .next()
            .map(|c| matches!(c, 'а'..='я' | 'ё'))
            .unwrap_or(false),
        "первым должен быть контакт на кириллице, получен: {first}"
    );
    let last = page
        .items
        .last()
        .unwrap()
        .display_name
        .as_deref()
        .unwrap_or_default();
    assert_eq!(last, "adm-service");
}

#[test]
fn organization_filter_resolves_settings_name_to_company() {
    // The name from AD settings ("KMAruda") differs from the company attribute
    // ("AO Kombinat KMAruda"): the enterprise filter must find the single
    // the lookup containing it, rather than returning the whole sync source.
    let db = Db::open_in_memory().expect("in-memory db");
    db.replace_org_users(
        "КМАруда",
        &[
            record("e1", "АО Комбинат КМАруда", "Иванов Иван", "Цех", "41"),
            record("e2", "АО Комбинат КМАруда", "Петров Пётр", "Цех", "42"),
        ],
    )
    .expect("sync source 1");
    db.replace_org_users(
        "Глобал Строй",
        &[record("e3", "Глобал Строй", "Смирнова Анна", "Кадры", "43")],
    )
    .expect("sync source 2");

    let found = db
        .search(SearchParams {
            organization: Some("КМАруда".into()),
            source_org: Some("КМАруда".into()),
            ..Default::default()
        })
        .expect("search");
    assert_eq!(found.total, 2);
}

#[test]
fn organization_filter_falls_back_to_source_when_company_unknown() {
    // The name from settings occurs in no company: the pair
    // organization+source_org with the same name degrades to a filter by
    // source; a strict organization filter without a duplicate stays strict.
    let db = Db::open_in_memory().expect("in-memory db");
    db.replace_org_users(
        "КМАруда",
        &[
            record("e1", "Комбинат Рудный", "Иванов Иван", "Цех", "41"),
            record("e2", "Комбинат Рудный", "Петров Пётр", "Цех", "42"),
        ],
    )
    .expect("sync source");

    let fallback = db
        .search(SearchParams {
            organization: Some("КМАруда".into()),
            source_org: Some("КМАруда".into()),
            ..Default::default()
        })
        .expect("search");
    assert_eq!(fallback.total, 2);

    let strict = db
        .search(SearchParams {
            organization: Some("КМАруда".into()),
            ..Default::default()
        })
        .expect("search");
    assert_eq!(strict.total, 0);
}

#[test]
fn encrypted_container_full_lifecycle() {
    // The full encrypted cache cycle: memory → a container on disk →
    // memory, on the real schema (lookups + FTS5 + triggers).
    let dir = std::env::temp_dir().join(format!("kmpb-lifecycle-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("temp dir");
    let path = dir.join("phonebook.db");
    encryption::wipe_database_files(&path).expect("clean");

    let key = encryption::generate_key().expect("key");

    // 1. Fill the in-memory database through the normal synchronization path.
    let db = Db::open_in_memory().expect("open");
    db.replace_org_users(
        "КМАруда",
        &[record("g1", "КМАруда", "Смирнов Иван", "ИТ", "11")],
    )
    .expect("sync");
    let image = {
        let mut conn = db.lock();
        encryption::serialize(&mut conn).expect("serialize")
    };

    // 2. On disk there is only the container: neither a SQLite header nor data.
    encryption::save(&path, &key, &image).expect("save");
    let raw = std::fs::read(&path).expect("read");
    assert!(raw.starts_with(b"KMPBENC1"));
    assert!(!raw.windows(16).any(|w| w == b"SQLite format 3\0"));
    assert!(!String::from_utf8_lossy(&raw).contains("Смирнов"));

    // 3. Loading with the same key restores the database entirely.
    let restored = match encryption::load(&path, &key).expect("load") {
        encryption::LoadOutcome::Bytes(bytes) => bytes,
        other => panic!("unexpected outcome: {other:?}"),
    };
    let mut conn = Connection::open_in_memory().expect("conn");
    encryption::restore(&mut conn, &restored).expect("restore");
    let db2 = Db {
        conn: Arc::new(Mutex::new(conn)),
        flush_lock: Arc::new(Mutex::new(())),
        path: Some(path.clone()),
        key: Arc::new(key.clone()),
        search_generation: Arc::new(AtomicU64::new(0)),
        visibility_epoch: Arc::new(AtomicU64::new(0)),
        visibility_blocked: Arc::new(std::sync::atomic::AtomicBool::new(false)),
        visibility_listener: Arc::new(Mutex::new(None)),
        search_cache: Arc::new(Mutex::new(SearchCache::default())),
        readers: Arc::new(Mutex::new(Vec::new())),
    };
    assert_eq!(db2.count().expect("count"), 1);

    // Full-text search survived serialize/deserialize.
    let page = db2
        .search(SearchParams {
            query: Some("Смир".into()),
            ..Default::default()
        })
        .expect("search");
    assert_eq!(page.total, 1);
    assert_eq!(page.items[0].display_name.as_deref(), Some("Смирнов Иван"));

    // 4. A write in the restored database itself updates the container (flush).
    db2.replace_org_users(
        "КМАруда",
        &[
            record("g1", "КМАруда", "Смирнов Иван", "ИТ", "11"),
            record("g2", "КМАруда", "Петров Пётр", "ИТ", "22"),
        ],
    )
    .expect("sync 2");
    match encryption::load(&path, &key).expect("load 2") {
        encryption::LoadOutcome::Bytes(bytes) => {
            let mut conn = Connection::open_in_memory().expect("conn");
            encryption::restore(&mut conn, &bytes).expect("restore");
            let db3 = Db {
                conn: Arc::new(Mutex::new(conn)),
                flush_lock: Arc::new(Mutex::new(())),
                path: None,
                key: Arc::new(zeroize::Zeroizing::new([0u8; 32])),
                search_generation: Arc::new(AtomicU64::new(0)),
                visibility_epoch: Arc::new(AtomicU64::new(0)),
                visibility_blocked: Arc::new(std::sync::atomic::AtomicBool::new(false)),
                visibility_listener: Arc::new(Mutex::new(None)),
                search_cache: Arc::new(Mutex::new(SearchCache::default())),
                readers: Arc::new(Mutex::new(Vec::new())),
            };
            assert_eq!(db3.count().expect("count"), 2);
        }
        other => panic!("unexpected outcome: {other:?}"),
    }

    encryption::wipe_database_files(&path).expect("wipe");
    assert!(!path.exists());
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn search_handles_five_thousand_records() {
    let db = Db::open_in_memory().expect("db");
    let users = (0..5_000)
        .map(|i| {
            record(
                &format!("load-{i}"),
                "Load Test",
                &format!("Load User {i:05}"),
                "Operations",
                &format!("{:04}", i % 10_000),
            )
        })
        .collect::<Vec<_>>();
    db.replace_org_users("Load Test", &users).expect("load");

    let started = std::time::Instant::now();
    let page = db
        .search(SearchParams {
            query: Some("Load User 04999".into()),
            ..Default::default()
        })
        .expect("search");
    assert!(page.total > 0, "5k-record search returned no rows");
    assert!(started.elapsed() < std::time::Duration::from_secs(5));
}

#[test]
fn corrupt_or_truncated_container_is_rejected() {
    let dir = std::env::temp_dir().join(format!(
        "kmpb-corrupt-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .expect("time")
            .as_nanos()
    ));
    std::fs::create_dir_all(&dir).expect("temp dir");
    let path = dir.join("phonebook.db");
    let key = encryption::generate_key().expect("key");
    let image = b"not a sqlite image".to_vec();
    encryption::save(&path, &key, &image).expect("save");

    // Truncated container: header exists, ciphertext cannot be authenticated.
    let mut bytes = std::fs::read(&path).expect("read");
    bytes.truncate(12);
    std::fs::write(&path, &bytes).expect("truncate");
    assert!(matches!(
        encryption::load(&path, &key).expect("load"),
        encryption::LoadOutcome::Foreign
    ));

    // A container encrypted for another key must not restore either.
    encryption::save(&path, &key, &image).expect("save");
    let other_key = encryption::generate_key().expect("other key");
    assert!(matches!(
        encryption::load(&path, &other_key).expect("load"),
        encryption::LoadOutcome::WrongKey
    ));

    encryption::wipe_database_files(&path).expect("wipe");
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn multi_org_filter_unions_companies() {
    // A filter group: the union of organizations considers the accounts of each,
    // not only the first one (the "KMAruda" tab in the non-global version).
    let db = sample_db();
    let union = db
        .search(SearchParams {
            organizations: Some(vec!["КМАруда".into(), "Глобал Строй".into()]),
            ..Default::default()
        })
        .expect("union search");
    assert_eq!(union.total, 3);

    let single = db
        .search(SearchParams {
            organizations: Some(vec!["Глобал Строй".into()]),
            ..Default::default()
        })
        .expect("single search");
    assert_eq!(single.total, 1);
    assert_eq!(single.items[0].object_guid, "g3");
}

#[test]
fn multi_org_filter_resolves_variant_names() {
    // Group names may differ from the company attribute (a name from settings,
    // legal entity quotes): each resolves to its own lookup.
    let db = Db::open_in_memory().expect("in-memory db");
    db.replace_org_users(
        "КМАруда",
        &[
            record("m1", "АО Комбинат КМАруда", "Иванов Иван", "Цех", "41"),
            record("m2", "АО Комбинат КМАруда", "Петров Пётр", "Цех", "42"),
            record(
                "m3",
                "ООО \"Рудник Северный\"",
                "Смирнова Анна",
                "Карьер",
                "43",
            ),
        ],
    )
    .expect("sync");

    let found = db
        .search(SearchParams {
            organizations: Some(vec!["Комбинат КМАруда".into(), "Рудник Северный".into()]),
            ..Default::default()
        })
        .expect("search");
    assert_eq!(found.total, 3);

    // Deduplication: both group names point to the same lookup.
    let dup = db
        .search(SearchParams {
            organizations: Some(vec![
                "Комбинат КМАруда".into(),
                "АО Комбинат КМАруда".into(),
            ]),
            ..Default::default()
        })
        .expect("search");
    assert_eq!(dup.total, 2);
}

#[test]
fn multi_org_filter_without_resolution_matches_nothing() {
    // A strict group (without the source_org marker) whose organizations disappeared from
    // AD: the result is empty, not "the whole holding".
    let db = sample_db();
    let found = db
        .search(SearchParams {
            organizations: Some(vec!["Нет такой организации".into()]),
            ..Default::default()
        })
        .expect("search");
    assert_eq!(found.total, 0);
}

#[test]
fn multi_org_filter_falls_back_to_source_when_pair_given() {
    // The enterprise tab passes source_org as a marker: no group name
    // not found in company -> fall back to the sync source.
    let db = Db::open_in_memory().expect("in-memory db");
    db.replace_org_users(
        "КМАруда",
        &[
            record("f1", "Комбинат Рудный", "Иванов Иван", "Цех", "41"),
            record("f2", "Комбинат Рудный", "Петров Пётр", "Цех", "42"),
        ],
    )
    .expect("sync");

    let fallback = db
        .search(SearchParams {
            organizations: Some(vec!["КМАруда".into(), "Тоже нет".into()]),
            source_org: Some("КМАруда".into()),
            ..Default::default()
        })
        .expect("search");
    assert_eq!(fallback.total, 2);

    // Partial resolution: only the organizations found are considered,
    // the fallback does not mix in the whole source.
    let partial = db
        .search(SearchParams {
            organizations: Some(vec!["Комбинат Рудный".into(), "Тоже нет".into()]),
            source_org: Some("КМАруда".into()),
            ..Default::default()
        })
        .expect("search");
    assert_eq!(partial.total, 2);

    let unknown_source = db
        .search(SearchParams {
            organizations: Some(vec!["КМАруда".into()]),
            source_org: Some("Другой источник".into()),
            ..Default::default()
        })
        .expect("search");
    assert_eq!(unknown_source.total, 0);
}

#[test]
fn schema_version_mismatch_recreates_cache() {
    use super::schema::{ensure_schema, CREATE_SCHEMA, SCHEMA_VERSION};

    let conn = Connection::open_in_memory().expect("conn");
    Db::apply_pragmas(&conn).expect("pragmas");
    conn.execute_batch(CREATE_SCHEMA).expect("schema");
    conn.pragma_update(None, "user_version", 5).expect("stamp");

    ensure_schema(&conn).expect("ensure");

    let version: i64 = conn
        .pragma_query_value(None, "user_version", |row| row.get(0))
        .expect("version");
    assert_eq!(version, SCHEMA_VERSION);
    let sources: i64 = conn
        .query_row("SELECT COUNT(*) FROM sources", [], |row| row.get(0))
        .expect("count");
    assert_eq!(sources, 0, "кэш пересоздан с нуля: зеркало восстановимо");

    // A repeated call on the current version is a no-op, it does not touch data.
    conn.execute("INSERT INTO sources (name) VALUES ('КМАруда')", [])
        .expect("row");
    ensure_schema(&conn).expect("ensure again");
    let sources: i64 = conn
        .query_row("SELECT COUNT(*) FROM sources", [], |row| row.get(0))
        .expect("count");
    assert_eq!(sources, 1, "совпадение версии — no-op");
}

#[test]
fn mixed_schema_structure_self_heals() {
    use super::schema::{ensure_schema, SCHEMA_VERSION};

    // A "mixed" build database: the version stamp is current, but in `sources`
    // no `kind` column - exactly the situation in which sync
    // external file fails with "no such column: kind".
    let conn = Connection::open_in_memory().expect("conn");
    Db::apply_pragmas(&conn).expect("pragmas");
    conn.execute_batch("CREATE TABLE sources(id INTEGER PRIMARY KEY,name TEXT NOT NULL UNIQUE);")
        .unwrap();
    conn.pragma_update(None, "user_version", SCHEMA_VERSION)
        .unwrap();
    let version: i64 = conn
        .pragma_query_value(None, "user_version", |row| row.get(0))
        .expect("version");
    assert_eq!(version, SCHEMA_VERSION, "штамп версии не менялся");

    // The structure self-check detects substitution and recreates the cache.
    ensure_schema(&conn).expect("self-heal");
    conn.prepare("SELECT kind FROM sources LIMIT 0")
        .expect("колонка kind вернулась");
    let sources: i64 = conn
        .query_row("SELECT COUNT(*) FROM sources", [], |row| row.get(0))
        .expect("count");
    assert_eq!(sources, 0, "кэш пересоздан с нуля: зеркало восстановимо");
    let version: i64 = conn
        .pragma_query_value(None, "user_version", |row| row.get(0))
        .expect("version");
    assert_eq!(version, SCHEMA_VERSION);
}

#[test]
fn missing_pager_column_self_heals() {
    use super::schema::ensure_schema;

    // A real case with an old database: `user_version` is already 5, but the columns
    // `pager` (TrueConf ID) is absent. Previously this was discovered only after
    // manual DB deletion; the structural probe must recreate the cache itself.
    let conn = Connection::open_in_memory().expect("conn");
    Db::apply_pragmas(&conn).expect("pragmas");
    ensure_schema(&conn).expect("ensure");
    conn.execute_batch("ALTER TABLE users DROP COLUMN pager")
        .expect("drop pager");

    ensure_schema(&conn).expect("self-heal");
    conn.prepare("SELECT pager FROM users LIMIT 0")
        .expect("колонка pager вернулась");
    let sources: i64 = conn
        .query_row("SELECT COUNT(*) FROM sources", [], |row| row.get(0))
        .expect("count");
    assert_eq!(sources, 0, "кэш пересоздан с нуля: зеркало восстановимо");
}

#[test]
fn punctuation_in_query_does_not_break_search() {
    let db = sample_db();
    // Comma and punctuation are sanitized: "Smirnov, Ivan" searches the same,
    // that "Smirnov Ivan", rather than turning into a trigram phrase with a comma.
    let with_comma = db
        .search(SearchParams {
            query: Some("Иванов, Иван".into()),
            ..Default::default()
        })
        .expect("search");
    let plain = db
        .search(SearchParams {
            query: Some("Иванов Иван".into()),
            ..Default::default()
        })
        .expect("search");
    assert_eq!(with_comma.total, plain.total);
    assert!(with_comma.total >= 1);
}

#[test]
fn punctuation_only_query_falls_back_to_browse() {
    let db = sample_db();
    // One comma is not a query: the result equals browsing without search.
    let comma = db
        .search(SearchParams {
            query: Some(",".into()),
            ..Default::default()
        })
        .expect("search");
    let browse = db.search(SearchParams::default()).expect("browse");
    assert_eq!(comma.total, browse.total);
}

#[test]
fn layout_variants_include_punctuation_mapping() {
    let db = sample_db();
    // `,j,f` on the Russian layout is "boba": a layout variant
    // built before punctuation is discarded; a comma is treated as "b".
    let expr = crate::services::tokens::build_fts_query(",j,f").expect("expr");
    assert!(expr.contains("боба"), "вариант с запятой как «б»: {expr}");

    // A single comma is equivalent to searching for "b".
    let comma = db
        .search(SearchParams {
            query: Some(",".into()),
            ..Default::default()
        })
        .expect("search");
    let bee = db
        .search(SearchParams {
            query: Some("б".into()),
            ..Default::default()
        })
        .expect("search");
    assert_eq!(comma.total, bee.total);
}

#[test]
fn comma_and_dot_reach_layout_letters() {
    let db = sample_db();
    // A comma on the Russian layout is "b": "Bukhgalteriya" is found,
    // although sanitization for trigrams/LIKE discards punctuation.
    let comma = db
        .search(SearchParams {
            query: Some(",".into()),
            ..Default::default()
        })
        .expect("search");
    assert!(comma.total >= 1);
    assert!(comma
        .items
        .iter()
        .any(|e| e.department.as_deref() == Some("Бухгалтерия")));

    // A dot is "yu": a separate database with this name.
    let db2 = Db::open_in_memory().expect("db");
    db2.replace_org_users(
        "КМАруда",
        &[record("g9", "КМАруда", "Юдин Юлий", "Кадры", "77")],
    )
    .expect("sync");
    let dot = db2
        .search(SearchParams {
            query: Some(".".into()),
            ..Default::default()
        })
        .expect("search");
    assert_eq!(dot.total, 1);
    assert_eq!(dot.items[0].object_guid, "g9");
}

#[test]
fn offset_pages_are_disjoint_and_stable() {
    let db = sample_db();
    let first = db
        .search(SearchParams {
            limit: Some(2),
            offset: Some(0),
            ..Default::default()
        })
        .expect("page 0");
    let second = db
        .search(SearchParams {
            limit: Some(2),
            offset: Some(2),
            ..Default::default()
        })
        .expect("page 1");
    assert_eq!(first.items.len(), 2);
    assert_eq!(second.items.len(), 1);
    assert_eq!(first.total, 3);
    assert_eq!(second.total, 3, "total не зависит от порции");
    let guids: Vec<&str> = first
        .items
        .iter()
        .chain(second.items.iter())
        .map(|e| e.object_guid.as_str())
        .collect();
    let mut deduped = guids.clone();
    deduped.sort_unstable();
    deduped.dedup();
    assert_eq!(guids.len(), deduped.len(), "порции не пересекаются");
}

#[test]
fn mixed_fts_and_trigram_pages_are_exact() {
    let db = Db::open_in_memory().expect("in-memory db");
    let mut records = Vec::new();
    // 5 matches by FTS prefix: "Ivanov" is a separate token.
    for i in 0..5 {
        records.push(record(
            &format!("fts-{i}"),
            "КМАруда",
            "Иванов Иван",
            "IT отдел",
            "11",
        ));
    }
    // 5 matches by trigram only: "ivan" is a substring of "Polivanov".
    for i in 0..5 {
        records.push(record(
            &format!("sub-{i}"),
            "КМАруда",
            "Поливанов Пётр",
            "Бухгалтерия",
            "22",
        ));
    }
    db.replace_org_users("КМАруда", &records).expect("sync");

    let mut guids = Vec::new();
    for offset in [0, 4, 8] {
        let page = db
            .search(SearchParams {
                query: Some("Иван".into()),
                limit: Some(4),
                offset: Some(offset),
                ..Default::default()
            })
            .expect("search page");
        assert_eq!(page.total, 10, "total не зависит от страницы");
        guids.extend(page.items.into_iter().map(|item| item.object_guid));
    }
    assert_eq!(guids.len(), 10, "все страницы вместе дают всю выдачу");
    let mut unique = guids.clone();
    unique.sort();
    unique.dedup();
    assert_eq!(
        unique.len(),
        10,
        "страницы не пересекаются и не теряют записи"
    );
}

#[test]
fn title_filter_finds_people_with_same_title() {
    let db = Db::open_in_memory().expect("db");
    let mut engineer = record("g1", "КМАруда", "Иванов Иван", "IT отдел", "11");
    engineer.title = Some("Инженер".into());
    let mut manager = record("g2", "КМАруда", "Петров Пётр", "IT отдел", "22");
    manager.title = Some("Начальник отдела".into());
    db.replace_org_users("КМАруда", &[engineer, manager])
        .expect("sync");

    let engineers = db
        .search(SearchParams {
            title: Some("Инженер".into()),
            ..Default::default()
        })
        .expect("search");
    assert_eq!(engineers.total, 1);
    assert_eq!(engineers.items[0].object_guid, "g1");
    let none = db
        .search(SearchParams {
            title: Some("Вертолётоводитель".into()),
            ..Default::default()
        })
        .expect("search");
    assert_eq!(none.total, 0);
}

#[test]
fn office_filter_finds_people_in_same_office() {
    let db = Db::open_in_memory().expect("db");
    let mut first = record("g1", "КМАруда", "Иванов Иван", "IT отдел", "11");
    first.office = Some("Каб. 401".into());
    let mut second = record("g2", "КМАруда", "Петров Пётр", "IT отдел", "22");
    second.office = Some("Каб. 401".into());
    let mut third = record("g3", "КМАруда", "Сидоров Сергей", "Бухгалтерия", "33");
    third.office = Some("Каб. 210".into());
    db.replace_org_users("КМАруда", &[first, second, third])
        .expect("sync");

    // Clicking an office: an exact filter returns only office neighbors.
    let roommates = db
        .search(SearchParams {
            office: Some("Каб. 401".into()),
            ..Default::default()
        })
        .expect("search");
    assert_eq!(roommates.total, 2);
    let mut guids: Vec<&str> = roommates
        .items
        .iter()
        .map(|e| e.object_guid.as_str())
        .collect();
    guids.sort_unstable();
    assert_eq!(guids, vec!["g1", "g2"]);

    // An empty office string is not considered a filter (like department/title).
    let unfiltered = db
        .search(SearchParams {
            office: Some("   ".into()),
            ..Default::default()
        })
        .expect("search");
    assert_eq!(unfiltered.total, 3);

    let none = db
        .search(SearchParams {
            office: Some("Каб. 999".into()),
            ..Default::default()
        })
        .expect("search");
    assert_eq!(none.total, 0);
}

#[test]
fn manager_guid_roundtrips_to_employee() {
    let db = Db::open_in_memory().expect("db");
    let mut record = record("g1", "КМАруда", "Иванов Иван", "IT отдел", "11");
    record.manager = Some("Петров Пётр".into());
    record.manager_guid = Some("g0".into());
    db.replace_org_users("КМАруда", &[record]).expect("sync");
    let employee = db.get_by_id("g1").expect("employee");
    assert_eq!(employee.manager_guid.as_deref(), Some("g0"));
}

/// External phone file record: minimal fields; the number is required.
fn external_record(guid: &str, display: &str, phone: &str) -> UserRecord {
    let tokens = crate::services::tokens::initials_tokens(display).join(" ");
    UserRecord {
        object_guid: guid.into(),
        sam_account_name: None,
        first_name: None,
        last_name: None,
        middle_name: None,
        display_name: display.into(),
        sort_key: crate::services::tokens::sort_key(display),
        title: None,
        department: Some("Тестовое".into()),
        company: Some("Yealink".into()),
        office: None,
        email: None,
        ip_phone: Some(phone.into()),
        phone_external: None,
        phone_mobile: None,
        manager: None,
        manager_guid: None,
        pager: None,
        usn_changed: None,
        tokens,
        photo: None,
    }
}

#[test]
fn external_source_replaces_renames_and_clears() {
    let db = sample_db();
    let replaced = db
        .replace_external_users(
            "Yealink",
            &[
                external_record("ext-1", "ТЕСТ", "310"),
                external_record("ext-2", "Тест 1", "311"),
            ],
        )
        .expect("replace external");
    assert_eq!(replaced, 2);

    // The source is visible in the organization filter, records are searched by number.
    let orgs = db.list_organizations().expect("orgs");
    assert!(orgs.contains(&"Yealink".to_string()));
    let page = db
        .search(SearchParams {
            query: Some("310".into()),
            ..Default::default()
        })
        .expect("search");
    assert_eq!(page.total, 1);
    assert_eq!(page.items[0].display_name.as_deref(), Some("ТЕСТ"));

    // Renaming the source (the file header changed) removes the old cache:
    // the external record's organization matches the source name, as in live mode.
    let mut renamed = external_record("ext-3", "Тест 2", "312");
    renamed.company = Some("Yealink v2".into());
    db.replace_external_users("Yealink v2", &[renamed])
        .expect("replace renamed");
    let orgs = db.list_organizations().expect("orgs");
    assert!(!orgs.contains(&"Yealink".to_string()));
    assert!(orgs.contains(&"Yealink v2".to_string()));
    // AD records are untouched: 3 employees + 1 external.
    assert_eq!(db.count().expect("count"), 4);

    // Disabling the option clears the external cache entirely, the meta goes by cascade.
    let cleared = db.clear_external_users().expect("clear");
    assert_eq!(cleared, 1);
    assert_eq!(db.count().expect("count"), 3);
    let orgs = db.list_organizations().expect("orgs");
    assert!(!orgs.contains(&"Yealink v2".to_string()));
    let metas = db.sync_meta().expect("meta");
    assert!(metas.iter().all(|meta| meta.organization != "Yealink v2"));
}

#[test]
fn source_kind_distinguishes_ad_and_external() {
    let db = sample_db();
    assert_eq!(
        db.source_kind("КМАруда").expect("kind").as_deref(),
        Some("ad")
    );
    assert_eq!(db.source_kind("нет такого").expect("kind"), None);
    db.replace_external_users("Yealink", &[external_record("ext-1", "ТЕСТ", "310")])
        .expect("replace");
    assert_eq!(
        db.source_kind("Yealink").expect("kind").as_deref(),
        Some("external")
    );
}

#[test]
fn external_records_are_excluded_from_duplicate_clusters() {
    let db = sample_db();
    // A full "twin" of an AD employee from the external file: the same name and phone.
    let mut twin = external_record("ext-twin", "Иванов Иван Иванович", "5611");
    twin.company = Some("КМАруда".into());
    twin.department = Some("IT отдел".into());
    db.replace_external_users("Yealink", &[twin])
        .expect("replace");

    let preview = db.duplicates_preview().expect("preview");
    assert_eq!(
        preview.groups, 0,
        "внешний файл не должен участвовать в уборке дубликатов: {:?}",
        preview.removable_names
    );
}

/// Search load benchmark: 50k contacts, p50/p95/p99 for typical queries
/// and concurrent load with 1/2/4/8 threads.
///
/// Manual run (not executed in a normal `cargo test`):
///
/// ```text
/// cargo test --manifest-path src-tauri/Cargo.toml search_load_benchmark -- --ignored --nocapture
/// ```
///
/// The database size and iteration count can be overridden:
/// `PB_BENCH_ROWS=100000 PB_BENCH_ITERS=200`.
#[test]
#[ignore = "manual load benchmark"]
fn search_load_benchmark() {
    use std::sync::{Arc, Barrier};
    use std::time::{Duration, Instant};

    use crate::services::tokens::{email_tokens, initials_tokens, phone_tokens};

    const SURNAMES: &[&str] = &[
        "Иванов",
        "Петров",
        "Смирнов",
        "Кузнецов",
        "Соколов",
        "Попов",
        "Лебедев",
        "Козлов",
        "Новиков",
        "Морозов",
    ];
    const NAMES: &[&str] = &[
        "Иван",
        "Пётр",
        "Алексей",
        "Дмитрий",
        "Сергей",
        "Андрей",
        "Михаил",
        "Николай",
    ];
    const DEPARTMENTS: &[&str] = &[
        "Бухгалтерия",
        "IT отдел",
        "Кадры",
        "Продажи",
        "Логистика",
        "Склад",
        "Главный инженер",
    ];
    const TITLES: &[&str] = &[
        "Специалист",
        "Ведущий инженер",
        "Начальник отдела",
        "Менеджер",
        "Бухгалтер",
    ];

    fn load_record(i: usize) -> UserRecord {
        let surname = SURNAMES[i % SURNAMES.len()];
        let name = NAMES[(i / SURNAMES.len()) % NAMES.len()];
        let department = DEPARTMENTS[(i / 7) % DEPARTMENTS.len()];
        let title = TITLES[(i / 11) % TITLES.len()];
        let display_name = format!("{surname} {name} {i:05}");
        // Every 25th account is "empty": we check hide_empty under load.
        let blank = i.is_multiple_of(25);
        let email = (!blank).then(|| format!("user{i}@kmaruda.ru"));
        let ip_phone = (!blank).then(|| format!("56{:04}", i % 10_000));
        let phone_external = (!blank).then(|| format!("+7 (495) 123-{:02}-89", i % 100));
        let phone_mobile =
            (!blank).then(|| format!("+7 (9{:02}) 000-00-{:02}", i % 100, (i / 7) % 100));

        let mut tokens = initials_tokens(&display_name);
        tokens.extend(email_tokens(email.as_deref().unwrap_or_default()));
        tokens.extend(phone_tokens(&[
            ip_phone.as_deref(),
            phone_external.as_deref(),
            phone_mobile.as_deref(),
        ]));
        tokens.sort();
        tokens.dedup();

        UserRecord {
            object_guid: format!("guid-{i:08}"),
            sam_account_name: Some(format!("user{i}")),
            first_name: Some(name.into()),
            last_name: Some(surname.into()),
            middle_name: Some("Иванович".into()),
            display_name: display_name.clone(),
            sort_key: display_name.to_lowercase(),
            title: Some(title.into()),
            department: Some(department.into()),
            company: Some("КМАруда".into()),
            office: Some(format!("Каб. {}", 100 + i % 50)),
            email,
            ip_phone,
            phone_external,
            phone_mobile,
            manager: None,
            manager_guid: None,
            pager: Some(format!("tc-{i}")),
            usn_changed: Some(i as i64),
            tokens: tokens.join(" "),
            photo: None,
        }
    }

    fn percentile(sorted: &[Duration], p: f64) -> f64 {
        let idx = ((sorted.len() as f64 * p).ceil() as usize)
            .saturating_sub(1)
            .min(sorted.len().saturating_sub(1));
        sorted[idx].as_secs_f64() * 1000.0
    }

    let rows = std::env::var("PB_BENCH_ROWS")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(50_000usize)
        .clamp(1_000, 200_000);
    let iters = std::env::var("PB_BENCH_ITERS")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(100usize)
        .clamp(10, 1_000);

    eprintln!("=== PhoneBook search load test: rows={rows}, iters={iters} ===");
    let records: Vec<UserRecord> = (0..rows).map(load_record).collect();
    let db = Db::open_shared_in_memory().expect("shared in-memory db");
    let seed_start = Instant::now();
    db.replace_org_users("КМАруда", &records).expect("seed");
    eprintln!(
        "seed: {:.2}s ({:.0} rows/s)",
        seed_start.elapsed().as_secs_f64(),
        rows as f64 / seed_start.elapsed().as_secs_f64()
    );

    type Case = (&'static str, fn() -> SearchParams);
    let cases: Vec<Case> = vec![
        ("browse 300", || SearchParams {
            limit: Some(300),
            hide_empty: true,
            ..Default::default()
        }),
        ("name prefix", || SearchParams {
            query: Some("Иван".into()),
            limit: Some(300),
            hide_empty: true,
            ..Default::default()
        }),
        ("substring trigram", || SearchParams {
            query: Some("хгал".into()),
            limit: Some(300),
            hide_empty: true,
            ..Default::default()
        }),
        ("email exact", || SearchParams {
            query: Some("user12345@kmaruda.ru".into()),
            limit: Some(300),
            hide_empty: true,
            ..Default::default()
        }),
        ("phone tail 2 digits", || SearchParams {
            query: Some("22-89".into()),
            limit: Some(300),
            hide_empty: true,
            ..Default::default()
        }),
        ("name + org filter", || SearchParams {
            query: Some("Иван".into()),
            organization: Some("КМАруда".into()),
            limit: Some(300),
            hide_empty: true,
            ..Default::default()
        }),
        ("name + hide empty", || SearchParams {
            query: Some("Петров".into()),
            limit: Some(300),
            hide_empty: true,
            ..Default::default()
        }),
        ("deep page offset", || SearchParams {
            query: Some("Иван".into()),
            limit: Some(100),
            offset: Some(5_000),
            hide_empty: true,
            ..Default::default()
        }),
    ];

    eprintln!(
        "{:<22} {:>10} {:>10} {:>10} {:>10} {:>8}",
        "case", "p50,ms", "p95,ms", "p99,ms", "avg,ms", "hits"
    );
    for (name, make) in &cases {
        for _ in 0..10 {
            std::hint::black_box(db.search(make()).expect("warmup"));
        }
        let mut latencies = Vec::with_capacity(iters);
        let mut hits = 0u64;
        for _ in 0..iters {
            let start = Instant::now();
            let page = db.search(make()).expect("search");
            latencies.push(start.elapsed());
            hits = page.total;
        }
        latencies.sort();
        let avg = latencies.iter().map(|d| d.as_secs_f64()).sum::<f64>() / latencies.len() as f64
            * 1000.0;
        eprintln!(
            "{:<22} {:>10.2} {:>10.2} {:>10.2} {:>10.2} {:>8}",
            name,
            percentile(&latencies, 0.50),
            percentile(&latencies, 0.95),
            percentile(&latencies, 0.99),
            avg,
            hits
        );
    }

    eprintln!("--- concurrent search (shared SQLite connection) ---");
    eprintln!(
        "{:<8} {:>10} {:>10} {:>10} {:>10}",
        "workers", "qps", "p50,ms", "p95,ms", "p99,ms"
    );
    for workers in [1usize, 2, 4, 8] {
        let barrier = Arc::new(Barrier::new(workers + 1));
        let per_worker = iters;
        let mut handles = Vec::with_capacity(workers);
        for _ in 0..workers {
            let db = db.clone();
            let barrier = barrier.clone();
            handles.push(std::thread::spawn(move || {
                let queries = ["Иван", "хгал", "user12345@kmaruda.ru", "22-89"];
                let mut latencies = Vec::with_capacity(per_worker);
                barrier.wait();
                for i in 0..per_worker {
                    let start = Instant::now();
                    let page = db
                        .search(SearchParams {
                            query: Some(queries[i % queries.len()].into()),
                            limit: Some(100),
                            hide_empty: true,
                            ..Default::default()
                        })
                        .expect("concurrent search");
                    latencies.push(start.elapsed());
                    std::hint::black_box(page.total);
                }
                latencies
            }));
        }
        barrier.wait();
        let start = Instant::now();
        let mut latencies = Vec::with_capacity(workers * per_worker);
        for handle in handles {
            latencies.extend(handle.join().expect("worker"));
        }
        let elapsed = start.elapsed();
        latencies.sort();
        eprintln!(
            "{:<8} {:>10.1} {:>10.2} {:>10.2} {:>10.2}",
            workers,
            (workers * per_worker) as f64 / elapsed.as_secs_f64(),
            percentile(&latencies, 0.50),
            percentile(&latencies, 0.95),
            percentile(&latencies, 0.99)
        );
    }
    eprintln!("=== done ===");
}

#[test]
fn repeated_external_refresh_does_not_accumulate_rows() {
    let db = sample_db();
    let records = [
        external_record("ext-1", "ТЕСТ", "310"),
        external_record("ext-2", "Тест 1", "311"),
    ];

    for _ in 0..5 {
        assert_eq!(
            db.replace_external_users("Yealink", &records)
                .expect("replace external"),
            2
        );
    }

    assert_eq!(db.external_count().expect("external count"), 2);
    assert_eq!(db.count().expect("count"), 5);
    assert_eq!(table_count(&db, "users"), 5);
    assert_eq!(table_count(&db, "users_fts"), 5);
    assert_eq!(table_count(&db, "users_substr"), 5);
    assert_eq!(
        table_count(&db, "sync_meta"),
        3,
        "two AD sources + external"
    );
}

#[test]
fn deferred_org_write_does_not_persist_until_flush() {
    let unique = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let dir = std::env::temp_dir().join(format!(
        "phonebook-deferred-{}-{}",
        std::process::id(),
        unique
    ));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("phonebook.db");
    encryption::wipe_database_files(&path).expect("clean");
    let key = encryption::generate_key().expect("key");
    let org = "test-org";
    let db = Db::open_in_memory().unwrap();
    db.replace_org_users(org, &[record("g1", org, "Alice", "Eng", "1234")])
        .unwrap();
    let image = {
        let mut conn = db.lock();
        encryption::serialize(&mut conn).expect("serialize")
    };
    encryption::save(&path, &key, &image).unwrap();
    let pre_bytes = std::fs::read(&path).unwrap();
    let outcome = encryption::load(&path, &key).unwrap();
    let mut conn2 = rusqlite::Connection::open_in_memory().unwrap();
    match outcome {
        encryption::LoadOutcome::Bytes(bytes) => {
            encryption::restore(&mut conn2, &bytes).unwrap();
        }
        other => panic!("unexpected outcome: {other:?}"),
    }
    let db2 = Db {
        conn: std::sync::Arc::new(std::sync::Mutex::new(conn2)),
        flush_lock: Arc::new(Mutex::new(())),
        path: Some(path.clone()),
        key: std::sync::Arc::new(key.clone()),
        search_generation: std::sync::Arc::new(std::sync::atomic::AtomicU64::new(0)),
        visibility_epoch: Arc::new(AtomicU64::new(0)),
        visibility_blocked: Arc::new(std::sync::atomic::AtomicBool::new(false)),
        visibility_listener: Arc::new(Mutex::new(None)),
        search_cache: std::sync::Arc::new(std::sync::Mutex::new(SearchCache::default())),
        readers: std::sync::Arc::new(std::sync::Mutex::new(Vec::new())),
    };
    let g1 = record("g1", org, "Alice", "Eng", "1234");
    let g2 = record("g2", org, "Bob", "Sales", "5678");
    db2.replace_org_users_deferred(org, &[g1, g2]).unwrap();
    let after_deferred = std::fs::read(&path).unwrap();
    assert_eq!(
        pre_bytes, after_deferred,
        "deferred write must not persist until flush"
    );
    db2.flush().unwrap();
    let after_flush = std::fs::read(&path).unwrap();
    assert_ne!(
        pre_bytes, after_flush,
        "flush must persist deferred changes"
    );
    let outcome2 = encryption::load(&path, &key).unwrap();
    let mut verify_conn = rusqlite::Connection::open_in_memory().unwrap();
    match outcome2 {
        encryption::LoadOutcome::Bytes(bytes) => {
            encryption::restore(&mut verify_conn, &bytes).unwrap();
        }
        other => panic!("unexpected outcome: {other:?}"),
    }
    let verify_db = Db {
        conn: std::sync::Arc::new(std::sync::Mutex::new(verify_conn)),
        flush_lock: Arc::new(Mutex::new(())),
        path: None,
        key: std::sync::Arc::new(key),
        search_generation: std::sync::Arc::new(std::sync::atomic::AtomicU64::new(0)),
        visibility_epoch: Arc::new(AtomicU64::new(0)),
        visibility_blocked: Arc::new(std::sync::atomic::AtomicBool::new(false)),
        visibility_listener: Arc::new(Mutex::new(None)),
        search_cache: std::sync::Arc::new(std::sync::Mutex::new(SearchCache::default())),
        readers: std::sync::Arc::new(std::sync::Mutex::new(Vec::new())),
    };
    let count = verify_db.count().expect("count");
    assert_eq!(count, 2);
    drop(db2);
    encryption::wipe_database_files(&path).expect("clean");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn get_photo_oversized_blob_is_rejected() {
    let db = Db::open_in_memory().expect("in-memory db");
    let mut user = record("g1", "КМАруда", "Иванов Иван", "IT", "11");
    user.photo = Some(vec![0xAB; PHOTO_MAX_BYTES + 1]);
    db.replace_org_users("КМАруда", &[user]).expect("sync");
    assert!(
        db.get_photo("g1").expect("photo").is_none(),
        "blob over the cap is not returned"
    );
}

#[test]
fn get_photo_blob_at_cap_is_returned() {
    let db = Db::open_in_memory().expect("in-memory db");
    let mut user = record("g1", "КМАруда", "Иванов Иван", "IT", "11");
    user.photo = Some(vec![0xCD; PHOTO_MAX_BYTES]);
    db.replace_org_users("КМАруда", &[user]).expect("sync");
    let photo = db.get_photo("g1").expect("photo");
    assert_eq!(photo.map(|bytes| bytes.len()), Some(PHOTO_MAX_BYTES));
}

#[test]
fn get_photo_missing_or_null_returns_none() {
    let db = sample_db();
    assert!(db.get_photo("g1").expect("photo").is_none());
    assert!(db.get_photo("no-such-guid").expect("photo").is_none());
}

fn complete_full_fixture() -> UserRecord {
    let mut row = record(
        "exact-guid",
        "  Fixture Company  ",
        "Complete Contact",
        "  IT  ",
        "11",
    );
    row.first_name = Some("First".into());
    row.last_name = Some("Last".into());
    row.middle_name = Some("Middle".into());
    row.office = Some("  101  ".into());
    row.phone_mobile = Some("123456789".into());
    row.manager = Some("Manager".into());
    row.manager_guid = Some("manager-guid".into());
    row.pager = Some("pager".into());
    row.photo = Some(vec![1, 2, 3]);
    row.tokens = "fixturetoken".into();
    row
}

#[test]
fn full_snapshot_skip_requires_every_persisted_field_and_index_value() {
    let db = Db::open_in_memory().unwrap();
    let source = "Synthetic directory";
    db.replace_org_users(source, &[complete_full_fixture()])
        .unwrap();
    let mut conn = db.conn_for_tests().lock().unwrap();
    let source_id: i64 = conn
        .query_row("SELECT id FROM sources WHERE name=?1", [source], |row| {
            row.get(0)
        })
        .unwrap();
    let tx = conn.transaction().unwrap();
    let fixture = complete_full_fixture();
    assert!(
        full_match::unchanged_full_rows(&tx, source_id, std::slice::from_ref(&fixture))
            .unwrap()
            .contains("exact-guid")
    );
    type FixtureChange = (&'static str, fn(&mut UserRecord));
    let changes: [FixtureChange; 22] = [
        ("usn", |r| r.usn_changed = Some(2)),
        ("account", |r| r.sam_account_name = None),
        ("first", |r| r.first_name = Some("Different".into())),
        ("last", |r| r.last_name = Some("Different".into())),
        ("middle", |r| r.middle_name = Some("Different".into())),
        ("display", |r| r.display_name.push('X')),
        ("sort", |r| r.sort_key.push('X')),
        ("title", |r| r.title = None),
        ("email", |r| r.email = Some(String::new())),
        ("ip", |r| r.ip_phone = None),
        ("external", |r| r.phone_external = None),
        ("mobile", |r| r.phone_mobile = None),
        ("pager", |r| r.pager = None),
        ("manager", |r| r.manager = None),
        ("manager guid", |r| r.manager_guid = None),
        ("photo bytes", |r| r.photo = Some(vec![1, 2, 4])),
        ("photo null", |r| r.photo = None),
        ("company", |r| r.company = Some("other company".into())),
        ("raw company", |r| {
            r.company = Some("Fixture Company".into())
        }),
        ("raw department", |r| r.department = Some("IT".into())),
        ("raw office", |r| r.office = Some("101".into())),
        ("tokens", |r| r.tokens.push('X')),
    ];
    for (field, change) in changes {
        let mut row = complete_full_fixture();
        change(&mut row);
        assert!(
            full_match::unchanged_full_rows(&tx, source_id, &[row])
                .unwrap()
                .is_empty(),
            "{field}"
        );
    }
    assert!(
        full_match::unchanged_full_rows(
            &tx,
            source_id,
            &[complete_full_fixture(), complete_full_fixture()]
        )
        .unwrap()
        .is_empty(),
        "ambiguous duplicate GUID"
    );
}

#[test]
fn full_snapshot_repairs_missing_stale_and_duplicate_search_index_rows() {
    let db = Db::open_in_memory().unwrap();
    let source = "Synthetic directory";
    let fixture = complete_full_fixture();
    db.replace_org_users(source, std::slice::from_ref(&fixture))
        .unwrap();
    let (expected_hay, expected_phones) = write::substr_columns(&fixture);
    for corruption in [
        "DELETE FROM users_fts",
        "UPDATE users_fts SET tokens='unexpectedtoken'",
        "INSERT INTO users_fts(object_guid,display_name,department,company,title,email,tokens) SELECT object_guid,display_name,department,company,title,email,tokens FROM users_fts",
        "DELETE FROM users_substr",
        "UPDATE users_substr SET hay='incorrect'",
        "UPDATE users_substr SET phones='9999'",
        "INSERT INTO users_substr(object_guid,hay,phones) SELECT object_guid,hay,phones FROM users_substr",
    ] {
        db.conn_for_tests().lock().unwrap().execute_batch(corruption).unwrap();
        db.replace_org_users(source, std::slice::from_ref(&fixture)).unwrap();
        let conn = db.conn_for_tests().lock().unwrap();
        let fts: (i64, String) = conn.query_row("SELECT count(*),tokens FROM users_fts", [], |row| Ok((row.get(0)?,row.get(1)?))).unwrap();
        let substr: (i64, String, String) = conn.query_row("SELECT count(*),hay,phones FROM users_substr", [], |row| Ok((row.get(0)?,row.get(1)?,row.get(2)?))).unwrap();
        assert_eq!(fts, (1, fixture.tokens.clone()), "{corruption}");
        assert_eq!(substr, (1, expected_hay.clone(), expected_phones.clone()), "{corruption}");
    }
}

#[test]
fn full_snapshot_skip_respects_shared_company_display_variant() {
    let db = Db::open_in_memory().unwrap();
    let source = "Synthetic directory";
    let a = record("a", "Fixture Company", "First", "IT", "11");
    let b = record("b", "fixture company", "Second", "IT", "22");
    let rows = [a, b];
    db.replace_org_users(source, &rows).unwrap();
    let mut conn = db.conn_for_tests().lock().unwrap();
    let source_id: i64 = conn
        .query_row("SELECT id FROM sources WHERE name=?1", [source], |row| {
            row.get(0)
        })
        .unwrap();
    let tx = conn.transaction().unwrap();
    let unchanged = full_match::unchanged_full_rows(&tx, source_id, &rows).unwrap();
    assert_eq!(unchanged.len(), 2);
}

#[test]
fn legacy_cursor_migration_preserves_rows_and_never_reuses_old_number() {
    use crate::services::directory_cursor::{DirectoryCommit, DirectoryIdentity};
    let bogus = i64::from_be_bytes(*b"12345678");
    // A standalone in-memory fixture with the old v6 tables only.
    let old_conn = rusqlite::Connection::open_in_memory().unwrap();
    old_conn.execute_batch(schema::CREATE_SCHEMA).unwrap();
    old_conn.pragma_update(None, "user_version", 6).unwrap();
    old_conn
        .execute(
            "INSERT INTO sources(id,name,kind) VALUES(1,'Synthetic directory','ad')",
            [],
        )
        .unwrap();
    old_conn.execute("INSERT INTO users(object_guid,source_id,display_name,sort_key,usn_changed,updated_at) VALUES('legacy-guid',1,'Old Contact','old contact',?1,0)",[bogus]).unwrap();
    old_conn
        .execute(
            "INSERT INTO sync_meta(source_id,last_usn) VALUES(1,?1)",
            [bogus],
        )
        .unwrap();
    schema::ensure_schema(&old_conn).unwrap();
    let version: i64 = old_conn
        .pragma_query_value(None, "user_version", |row| row.get(0))
        .unwrap();
    assert_eq!(version, 6);
    let unchanged: i64 = old_conn
        .query_row(
            "SELECT usn_changed FROM users WHERE object_guid='legacy-guid'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(unchanged, bogus);
    assert_eq!(
        old_conn
            .query_row("SELECT count(*) FROM ad_sync_state", [], |row| row
                .get::<_, i64>(0))
            .unwrap(),
        0
    );

    let db = Db::open_in_memory().unwrap();
    let source = "Synthetic directory";
    let mut old = record("legacy-guid", "Fixture", "Old Contact", "IT", "11");
    old.usn_changed = Some(bogus);
    db.replace_org_users(source, &[old]).unwrap();
    assert!(db.directory_cursor(source).unwrap().is_none());
    let identity = DirectoryIdentity {
        digest: [2; 32],
        watermark: 12_345_678,
    };
    let plan = DirectoryCommit::plan([1; 16], None, Some(&identity), false);
    assert!(plan.full());
    let mut refresh = record("legacy-guid", "Fixture", "Correct Contact", "IT", "11");
    refresh.usn_changed = Some(12_345_678);
    db.apply_directory_selection_deferred(source, &[refresh], &plan)
        .unwrap();
    assert_eq!(
        db.get_by_id("legacy-guid").unwrap().usn_changed,
        Some(12_345_678)
    );
    assert_eq!(db.sync_meta().unwrap()[0].last_usn, None);
    assert!(db.directory_cursor(source).unwrap().as_ref() == plan.next.as_ref());
}

#[test]
fn directory_cursor_commit_uses_pre_query_watermark_and_invalidates_legacy_writes() {
    use crate::services::directory_cursor::{DirectoryCommit, DirectoryIdentity};
    let db = Db::open_in_memory().unwrap();
    let source = "Synthetic directory";
    let owner = [1; 16];
    let identity = |dc, watermark| DirectoryIdentity {
        digest: [dc; 32],
        watermark,
    };
    let full = DirectoryCommit::plan(owner, None, Some(&identity(2, 100)), false);
    let mut user = record("shared-guid", "Fixture", "Initial", "IT", "11");
    // A row may be newer than the pre-query watermark; next delta must revisit it.
    user.usn_changed = Some(150);
    db.apply_directory_selection_deferred(source, &[user], &full)
        .unwrap();
    assert_eq!(db.directory_cursor(source).unwrap().unwrap().watermark, 100);
    let prior = db.directory_cursor(source).unwrap().unwrap();
    let delta = DirectoryCommit::plan(owner, Some(&prior), Some(&identity(2, 120)), false);
    assert_eq!(delta.since(), Some(101));
    db.apply_directory_selection_deferred(source, &[], &delta)
        .unwrap();
    assert_eq!(db.directory_cursor(source).unwrap().unwrap().watermark, 120);
    assert!(db.get_by_id("shared-guid").is_ok());
    assert_eq!(db.sync_meta().unwrap()[0].last_usn, None);

    let prior = db.directory_cursor(source).unwrap().unwrap();
    // Same GUID and numeric USN may represent different data on another DC.
    let switched = DirectoryCommit::plan(owner, Some(&prior), Some(&identity(3, 120)), false);
    assert!(switched.full());
    let mut changed = record("shared-guid", "Fixture", "New controller", "HR", "22");
    changed.usn_changed = Some(150);
    db.apply_directory_selection_deferred(source, &[changed], &switched)
        .unwrap();
    assert_eq!(
        db.get_by_id("shared-guid").unwrap().display_name.as_deref(),
        Some("New controller")
    );

    let prior = db.directory_cursor(source).unwrap().unwrap();
    let stale = DirectoryCommit::plan(owner, Some(&prior), Some(&identity(3, 130)), false);
    assert!(!stale.full());
    // Simulate a downgraded binary's metadata upsert even if it writes the
    // same NULL cursor. The trigger must invalidate the new state.
    {
        let conn = db.conn_for_tests().lock().unwrap();
        conn.execute(
            "UPDATE sync_meta SET last_usn=NULL, last_count=last_count",
            [],
        )
        .unwrap();
    }
    assert!(db.directory_cursor(source).unwrap().is_none());
    let bogus = record("unexpected-guid", "Fixture", "Stale result", "IT", "33");
    assert!(db
        .apply_directory_selection_deferred(source, &[bogus], &stale)
        .is_err());
    assert!(db.get_by_id("unexpected-guid").is_err());
    // Downgraded metadata writes now invalidate display ownership too.
    assert!(db.get_by_id("shared-guid").is_err());
    assert_eq!(table_count(&db, "users"), 1);
    let fallback = DirectoryCommit::plan(owner, None, None, false);
    db.apply_directory_selection_deferred(source, &[], &fallback)
        .unwrap();
    assert!(db.directory_cursor(source).unwrap().is_none());
    assert_eq!(db.sync_meta().unwrap()[0].last_usn, None);
    assert_eq!(db.count().unwrap(), 0);
}

#[test]
fn directory_cursor_and_rows_roll_back_together_on_failed_delta() {
    use crate::services::directory_cursor::{DirectoryCommit, DirectoryIdentity};
    let db = Db::open_in_memory().unwrap();
    let source = "Synthetic directory";
    let owner = [1; 16];
    let full = DirectoryCommit::plan(
        owner,
        None,
        Some(&DirectoryIdentity {
            digest: [2; 32],
            watermark: 100,
        }),
        false,
    );
    db.apply_directory_selection_deferred(
        source,
        &[record("old", "Fixture", "Old", "IT", "11")],
        &full,
    )
    .unwrap();
    let before = db.directory_cursor(source).unwrap().unwrap();
    let next = DirectoryCommit::plan(
        owner,
        Some(&before),
        Some(&DirectoryIdentity {
            digest: [2; 32],
            watermark: 200,
        }),
        false,
    );
    {
        let conn = db.conn_for_tests().lock().unwrap();
        conn.execute_batch("CREATE TEMP TRIGGER reject_delta_fixture BEFORE INSERT ON users WHEN NEW.object_guid='bad' BEGIN SELECT RAISE(ABORT,'fixture rejection'); END;").unwrap();
    }
    assert!(db
        .apply_directory_selection_deferred(
            source,
            &[
                record("new", "Fixture", "New", "IT", "22"),
                record("bad", "Fixture", "Bad", "IT", "33")
            ],
            &next
        )
        .is_err());
    assert!(db.directory_cursor(source).unwrap().as_ref() == Some(&before));
    assert!(db.get_by_id("old").is_ok() && db.get_by_id("new").is_err());
}

#[test]
fn display_owner_hides_warmed_search_card_photo_saved_ids_and_preserves_rows() {
    use crate::services::directory_cursor::DirectoryCommit;
    let db = Db::open_in_memory().unwrap();
    let source = "Synthetic A";
    let token = [9; 16];
    let owner = DisplayOwner {
        token,
        durable: true,
    };
    let full = DirectoryCommit::plan([1; 16], None, None, false);
    let mut secret = record(
        "hidden-guid",
        "Private Fixture",
        "Private Contact",
        "Private Department",
        "11",
    );
    secret.photo = Some(vec![1, 2, 3]);
    db.apply_owned_directory_selection_deferred(source, &[secret], &full, owner)
        .unwrap();
    db.replace_org_users(
        "Synthetic B",
        &[record(
            "visible-guid",
            "Public Fixture",
            "Public Contact",
            "IT",
            "22",
        )],
    )
    .unwrap();
    let query = SearchParams {
        query: Some("Private".into()),
        ..Default::default()
    };
    assert_eq!(db.search(query.clone()).unwrap().total, 1);
    assert_eq!(db.get_photo("hidden-guid").unwrap(), Some(vec![1, 2, 3]));
    let epoch = db.visibility_epoch().unwrap();
    db.hide_directory_source(source).unwrap();
    assert!(db.check_visibility_epoch(epoch).is_err());
    assert_eq!(table_count(&db, "users"), 2);
    assert_eq!(db.count().unwrap(), 1);
    assert_eq!(db.search(query).unwrap().total, 0);
    assert_eq!(
        db.search(SearchParams {
            ids: Some(vec!["hidden-guid".into(), "visible-guid".into()]),
            ..Default::default()
        })
        .unwrap()
        .total,
        1
    );
    assert!(db.get_by_id("hidden-guid").is_err());
    assert_eq!(db.get_photo("hidden-guid").unwrap(), None);
    assert_eq!(
        db.list_organizations().unwrap(),
        vec!["Public Fixture".to_string()]
    );
    assert_eq!(db.ad_duplicates().unwrap().len(), 1);
    assert!(!db.restore_display_owner(source, &[8; 16]).unwrap());
    assert!(db.restore_display_owner(source, &token).unwrap());
    assert_eq!(db.count().unwrap(), 2);
    // Simulate startup reset using exact same primitive as Db::open.
    {
        let conn = db.conn_for_tests().lock().unwrap();
        super::ownership::reset_runtime_visibility(&conn).unwrap();
    }
    db.visibility_changed();
    assert_eq!(db.count().unwrap(), 0);
    assert!(!db
        .restore_display_owner("Synthetic B", &super::ownership::FIXTURE_OWNER.token)
        .unwrap());
    assert!(db.restore_display_owner(source, &token).unwrap());
    assert_eq!(db.count().unwrap(), 1);
}

#[test]
fn display_owner_rejects_delta_from_hidden_or_different_owner_without_row_changes() {
    use crate::services::directory_cursor::{DirectoryCommit, DirectoryIdentity};
    let db = Db::open_in_memory().unwrap();
    let source = "Synthetic";
    let token = [9; 16];
    let owner = DisplayOwner {
        token,
        durable: true,
    };
    let identity = |watermark| DirectoryIdentity {
        digest: [2; 32],
        watermark,
    };
    let full = DirectoryCommit::plan([1; 16], None, Some(&identity(100)), false);
    db.apply_owned_directory_selection_deferred(
        source,
        &[record("initial", "Fixture", "Initial", "IT", "11")],
        &full,
        owner,
    )
    .unwrap();
    let prior = db.directory_cursor(source).unwrap().unwrap();
    let delta = DirectoryCommit::plan([1; 16], Some(&prior), Some(&identity(101)), false);
    let changed = [record("wrong", "Fixture", "Wrong", "IT", "22")];
    let different = DisplayOwner {
        token: [8; 16],
        durable: true,
    };
    assert!(db
        .apply_owned_directory_selection_deferred(source, &changed, &delta, different)
        .is_err());
    db.hide_directory_source(source).unwrap();
    assert!(db
        .apply_owned_directory_selection_deferred(source, &changed, &delta, owner)
        .is_err());
    assert_eq!(table_count(&db, "users"), 1);
    assert_eq!(db.directory_cursor(source).unwrap().unwrap().watermark, 100);
    assert_eq!(db.count().unwrap(), 0);
    assert!(db.restore_display_owner(source, &token).unwrap());
    db.apply_owned_directory_selection_deferred(source, &changed, &delta, owner)
        .unwrap();
    assert_eq!(db.count().unwrap(), 2);
}

#[test]
fn external_source_collision_cannot_relabel_hidden_directory_cache() {
    let db = Db::open_in_memory().unwrap();
    db.replace_org_users(
        "Reserved",
        &[record("private", "Fixture", "Private", "IT", "11")],
    )
    .unwrap();
    db.hide_directory_source("Reserved").unwrap();
    db.replace_external_users(
        "Existing",
        &[record("external", "Public", "External", "IT", "22")],
    )
    .unwrap();
    assert!(db
        .replace_external_sources(&[(
            "Reserved".into(),
            vec![record("new", "Public", "New", "IT", "33")]
        )])
        .is_err());
    assert_eq!(db.source_kind("Reserved").unwrap().as_deref(), Some("ad"));
    assert_eq!(table_count(&db, "users"), 2);
    assert!(db.get_by_id("private").is_err());
    assert!(db.get_by_id("external").is_ok());
}

#[test]
fn visible_company_label_never_uses_hidden_or_removed_source_variant() {
    let db = Db::open_in_memory().unwrap();
    // Same normalized key, distinct case/spacing. The lexically larger hidden
    // spelling must not leak via a shared canonical lookup, even after removal.
    db.replace_org_users("A", &[record("a", "fixture", "A", "IT", "11")])
        .unwrap();
    db.replace_org_users("B", &[record("b", "Fixture", "B", "IT", "22")])
        .unwrap();
    assert_eq!(
        db.list_organizations().unwrap(),
        vec!["fixture".to_string()]
    );
    db.hide_directory_source("A").unwrap();
    assert_eq!(
        db.list_organizations().unwrap(),
        vec!["Fixture".to_string()]
    );
    assert_eq!(
        db.get_by_id("b").unwrap().company.as_deref(),
        Some("Fixture")
    );
    db.replace_org_users("A", &[]).unwrap();
    assert_eq!(
        db.list_organizations().unwrap(),
        vec!["Fixture".to_string()]
    );
    assert_eq!(
        db.get_by_id("b").unwrap().company.as_deref(),
        Some("Fixture")
    );
    // A replacement row with identical GUID and numeric USN must still prove
    // its actual label; no stale hidden spelling survives the update.
    db.replace_org_users("B", &[record("b", "FIXTURE", "B", "IT", "22")])
        .unwrap();
    assert_eq!(
        db.list_organizations().unwrap(),
        vec!["FIXTURE".to_string()]
    );
    assert_eq!(table_count(&db, "user_company_label"), 1);
    assert_eq!(table_count(&db, "org_source_label"), 1);
}

#[test]
fn old_row_writer_invalidates_label_and_full_rebuilds_exact_provenance() {
    let db = Db::open_in_memory().unwrap();
    let user = || record("external", "Fixture", "External", "IT", "11");
    db.replace_external_users("External", &[user()]).unwrap();
    assert_eq!(
        db.list_organizations().unwrap(),
        vec!["Fixture".to_string()]
    );
    {
        let conn = db.conn_for_tests().lock().unwrap();
        conn.execute(
            "UPDATE users SET updated_at=updated_at WHERE object_guid='external'",
            [],
        )
        .unwrap();
    }
    assert_eq!(table_count(&db, "user_company_label"), 0);
    assert_eq!(table_count(&db, "org_source_label"), 0);
    assert_eq!(
        db.list_organizations().unwrap(),
        vec!["fixture".to_string()]
    );
    db.replace_external_users("External", &[user()]).unwrap();
    assert_eq!(
        db.list_organizations().unwrap(),
        vec!["Fixture".to_string()]
    );
    db.clear_external_users().unwrap();
    assert_eq!(table_count(&db, "user_company_label"), 0);
    assert_eq!(table_count(&db, "org_source_label"), 0);
}

#[test]
fn source_label_delete_recomputes_indexed_maximum_and_handles_source_cascade() {
    let db = Db::open_in_memory().unwrap();
    db.replace_external_sources(&[(
        "File".into(),
        vec![
            record("a", "fixture", "First", "IT", "11"),
            record("b", "Fixture", "Second", "IT", "22"),
        ],
    )])
    .unwrap();
    assert_eq!(
        db.list_organizations().unwrap(),
        vec!["fixture".to_string()]
    );
    {
        let conn = db.conn_for_tests().lock().unwrap();
        conn.execute("DELETE FROM users WHERE object_guid='a'", [])
            .unwrap();
    }
    assert_eq!(
        db.list_organizations().unwrap(),
        vec!["Fixture".to_string()]
    );
    db.replace_external_sources(&[]).unwrap();
    assert_eq!(table_count(&db, "user_company_label"), 0);
    assert_eq!(table_count(&db, "org_source_label"), 0);
}

#[test]
fn filtered_external_basis_restores_only_exact_durable_owners_and_same_config() {
    use crate::services::directory_cursor::DirectoryCommit;
    let db = Db::open_in_memory().unwrap();
    let owner = DisplayOwner {
        token: [9; 16],
        durable: true,
    };
    let full = DirectoryCommit::plan([1; 16], None, None, true);
    let source = "AD fixture";
    db.apply_owned_directory_selection_deferred(
        source,
        &[record("ad", "Fixture", "AD", "IT", "11")],
        &full,
        owner,
    )
    .unwrap();
    let external = [(
        "XML fixture".into(),
        vec![record("xml", "XML", "XML", "IT", "22")],
    )];
    let digest = [5; 32];
    db.replace_external_sources_with_provenance(
        &external,
        db.external_snapshot().unwrap(),
        true,
        Some(&digest),
        Some(&[Some([7; 32])]),
    )
    .unwrap();
    assert_eq!(db.external_count().unwrap(), 1);
    // Exact same authenticated full with identical rows does not hide a
    // valid filtered external cache unnecessarily.
    db.apply_owned_directory_selection_deferred(
        source,
        &[record("ad", "Fixture", "AD", "IT", "11")],
        &full,
        owner,
    )
    .unwrap();
    assert_eq!(db.external_count().unwrap(), 1);
    db.reset_directory_visibility_for_startup().unwrap();
    assert_eq!(db.count().unwrap(), 0);
    assert!(db.restore_display_owner(source, &owner.token).unwrap());
    assert!(!db.restore_external_basis(&[6; 32]).unwrap());
    assert_eq!(db.external_count().unwrap(), 0);
    assert!(db.restore_external_basis(&digest).unwrap());
    assert_eq!(db.external_count().unwrap(), 1);
    // A changed identity invalidates the filtered subset, but the row remains.
    db.hide_directory_source(source).unwrap();
    assert_eq!(db.external_count().unwrap(), 0);
    assert!(db.external_cache_pending().unwrap());
    assert_eq!(table_count(&db, "users"), 2);
    assert!(db.restore_display_owner(source, &owner.token).unwrap());
    assert!(!db.restore_external_basis(&digest).unwrap());
    assert_eq!(db.external_count().unwrap(), 0);
}

#[test]
fn external_suppression_commit_rejects_stale_directory_snapshot_and_keeps_rows() {
    let db = Db::open_in_memory().unwrap();
    db.replace_org_users("AD", &[record("ad", "Fixture", "AD", "IT", "11")])
        .unwrap();
    let external = [(
        "XML".into(),
        vec![record("old", "XML", "Old XML", "IT", "22")],
    )];
    db.replace_external_sources_checked(
        &external,
        db.external_snapshot().unwrap(),
        true,
        Some(&[5; 32]),
    )
    .unwrap();
    let stale = db.external_snapshot().unwrap();
    assert_eq!(db.ad_duplicates().unwrap().len(), 1);
    db.hide_directory_source("AD").unwrap();
    let replacement = [(
        "XML".into(),
        vec![record("new", "XML", "New XML", "IT", "33")],
    )];
    assert!(db
        .replace_external_sources_checked(&replacement, stale, true, Some(&[5; 32]))
        .is_err());
    assert_eq!(table_count(&db, "users"), 2);
    assert!(db.get_by_id("old").is_err());
    assert!(db.get_by_id("new").is_err());
    assert!(db.ad_duplicates().unwrap().is_empty());
    db.replace_external_sources_checked(
        &replacement,
        db.external_snapshot().unwrap(),
        false,
        Some(&[5; 32]),
    )
    .unwrap();
    assert!(db.get_by_id("new").is_ok());
    db.hide_directory_source("AD").unwrap();
    assert!(db.get_by_id("new").is_ok());
}

#[test]
fn legacy_ad_row_mutation_invalidates_external_basis_even_without_metadata_update() {
    use crate::services::directory_cursor::DirectoryCommit;
    let db = Db::open_in_memory().unwrap();
    let owner = DisplayOwner {
        token: [9; 16],
        durable: true,
    };
    let full = DirectoryCommit::plan([1; 16], None, None, true);
    db.apply_owned_directory_selection_deferred(
        "AD",
        &[record("ad", "Fixture", "AD", "IT", "11")],
        &full,
        owner,
    )
    .unwrap();
    let external = [("XML".into(), vec![record("xml", "XML", "XML", "IT", "22")])];
    db.replace_external_sources_checked(
        &external,
        db.external_snapshot().unwrap(),
        true,
        Some(&[5; 32]),
    )
    .unwrap();
    {
        let conn = db.conn_for_tests().lock().unwrap();
        conn.execute("DELETE FROM users WHERE object_guid='ad'", [])
            .unwrap();
    }
    db.reset_directory_visibility_for_startup().unwrap();
    assert!(db.restore_display_owner("AD", &owner.token).unwrap());
    assert!(!db.restore_external_basis(&[5; 32]).unwrap());
    assert_eq!(db.external_count().unwrap(), 0);
    assert_eq!(table_count(&db, "users"), 1);
}
#[test]
fn visibility_failure_stays_blocked_until_explicit_consistent_recovery() {
    let db = Db::open_in_memory().unwrap();
    db.replace_org_users("A", &[record("a", "Fixture", "A", "IT", "11")])
        .unwrap();
    {
        let conn = db.conn_for_tests().lock().unwrap();
        conn.execute_batch("CREATE TEMP TRIGGER reject_visibility_delete BEFORE DELETE ON ad_cache_visible BEGIN SELECT RAISE(ABORT,'synthetic'); END;").unwrap();
    }
    assert!(db.hide_directory_source("A").is_err());
    assert!(!db.directory_visibility().available);
    assert!(db.count().is_err());
    assert!(db.hide_directory_source("A").is_err());
    {
        let conn = db.conn_for_tests().lock().unwrap();
        conn.execute_batch("DROP TRIGGER reject_visibility_delete;")
            .unwrap();
    }
    db.hide_all_directory_sources().unwrap();
    assert!(db.directory_visibility().available);
    assert_eq!(db.count().unwrap(), 0);
    assert_eq!(table_count(&db, "users"), 1);
}

#[test]
fn external_annotation_exact_origin_and_row_proof_preserve_only_current_instance() {
    let db = Db::open_in_memory().unwrap();
    let config = [5; 32];
    let origin = [Some([6; 32])];
    let initial = [(
        "XML fixture".into(),
        vec![record("xml", "Old contact", "XML", "IT", "11")],
    )];
    db.replace_external_sources_with_provenance(
        &initial,
        db.external_snapshot().unwrap(),
        false,
        Some(&config),
        Some(&origin),
    )
    .unwrap();
    let first = db.annotation_owners(&["xml"]).unwrap()["xml"];
    let epoch = db.visibility_epoch().unwrap();
    db.replace_external_sources_with_provenance(
        &initial,
        db.external_snapshot().unwrap(),
        false,
        Some(&config),
        Some(&origin),
    )
    .unwrap();
    assert!(db.annotation_owners(&["xml"]).unwrap()["xml"] == first);
    assert_eq!(db.visibility_epoch().unwrap(), epoch);
    db.reset_directory_visibility_for_startup().unwrap();
    db.retire_unverified_external_annotations(&config).unwrap();
    assert!(db.annotation_owners(&["xml"]).unwrap().is_empty());
    assert!(db.restore_external_basis(&config).unwrap());
    assert!(db.annotation_owners(&["xml"]).unwrap()["xml"] == first);
    let changed = [(
        "XML fixture".into(),
        vec![record("xml", "Different contact", "XML", "IT", "99")],
    )];
    db.replace_external_sources_with_provenance(
        &changed,
        db.external_snapshot().unwrap(),
        false,
        Some(&config),
        Some(&origin),
    )
    .unwrap();
    let second = db.annotation_owners(&["xml"]).unwrap()["xml"];
    assert!(second != first);
    assert!(db.visibility_epoch().unwrap() > epoch);
    db.replace_external_sources_with_provenance(
        &initial,
        db.external_snapshot().unwrap(),
        false,
        Some(&config),
        Some(&origin),
    )
    .unwrap();
    assert!(db.annotation_owners(&["xml"]).unwrap()["xml"] != first);
    // Same GUID and fields from another actual origin cannot adopt prior data.
    let before = db.annotation_owners(&["xml"]).unwrap()["xml"];
    db.replace_external_sources_with_provenance(
        &initial,
        db.external_snapshot().unwrap(),
        false,
        Some(&config),
        Some(&[Some([7; 32])]),
    )
    .unwrap();
    assert!(db.annotation_owners(&["xml"]).unwrap()["xml"] != before);
}

#[test]
fn external_annotation_unknown_origin_is_process_only_and_config_aba_retires_tokens() {
    let db = Db::open_in_memory().unwrap();
    let data = [(
        "XML".into(),
        vec![record("xml", "Fixture", "XML", "IT", "11")],
    )];
    let digest = [5; 32];
    db.replace_external_sources_with_provenance(
        &data,
        db.external_snapshot().unwrap(),
        false,
        Some(&digest),
        Some(&[None]),
    )
    .unwrap();
    assert!(db.annotation_owners(&["xml"]).unwrap().contains_key("xml"));
    db.reset_directory_visibility_for_startup().unwrap();
    db.retire_unverified_external_annotations(&digest).unwrap();
    assert!(db.annotation_owners(&["xml"]).unwrap().is_empty());
    assert_eq!(table_count(&db, "users"), 1);
    let origin = [Some([6; 32])];
    db.replace_external_sources_with_provenance(
        &data,
        db.external_snapshot().unwrap(),
        false,
        Some(&digest),
        Some(&origin),
    )
    .unwrap();
    let first = db.annotation_owners(&["xml"]).unwrap()["xml"];
    let stale = db.external_snapshot().unwrap();
    db.retire_external_annotations().unwrap();
    assert!(db.annotation_owners(&["xml"]).unwrap().is_empty());
    assert!(db
        .replace_external_sources_with_provenance(&data, stale, false, Some(&digest), Some(&origin))
        .is_err());
    db.retire_external_annotations().unwrap();
    db.replace_external_sources_with_provenance(
        &data,
        db.external_snapshot().unwrap(),
        false,
        Some(&digest),
        Some(&origin),
    )
    .unwrap();
    assert!(db.annotation_owners(&["xml"]).unwrap()["xml"] != first);
}

#[test]
fn external_annotation_colliding_guid_rolls_back_before_cache_replacement() {
    let db = Db::open_in_memory().unwrap();
    let data = [(
        "XML".into(),
        vec![record("xml", "Fixture", "XML", "IT", "11")],
    )];
    let digest = [5; 32];
    let origin = [Some([6; 32])];
    db.replace_external_sources_with_provenance(
        &data,
        db.external_snapshot().unwrap(),
        false,
        Some(&digest),
        Some(&origin),
    )
    .unwrap();
    let owner = db.annotation_owners(&["xml"]).unwrap()["xml"];
    let epoch = db.visibility_epoch().unwrap();
    let collision = [(
        "XML".into(),
        vec![
            record("xml", "Fixture", "XML", "IT", "11"),
            record("xml", "Other", "XML", "IT", "99"),
        ],
    )];
    assert!(db
        .replace_external_sources_with_provenance(
            &collision,
            db.external_snapshot().unwrap(),
            false,
            Some(&digest),
            Some(&origin)
        )
        .is_err());
    let cross_scope = [
        ("A".into(), vec![record("xml", "Fixture", "A", "IT", "11")]),
        ("B".into(), vec![record("xml", "Fixture", "B", "IT", "11")]),
    ];
    assert!(db
        .replace_external_sources_with_provenance(
            &cross_scope,
            db.external_snapshot().unwrap(),
            false,
            Some(&digest),
            Some(&[Some([8; 32]), Some([9; 32])])
        )
        .is_err());
    assert_eq!(db.visibility_epoch().unwrap(), epoch);
    assert_eq!(table_count(&db, "users"), 1);
    assert!(db.annotation_owners(&["xml"]).unwrap()["xml"] == owner);
}

#[test]
fn old_external_writer_cannot_leave_live_annotation_metadata() {
    let db = Db::open_in_memory().unwrap();
    let data = [(
        "XML".into(),
        vec![record("xml", "Fixture", "XML", "IT", "11")],
    )];
    db.replace_external_sources_with_provenance(
        &data,
        db.external_snapshot().unwrap(),
        false,
        Some(&[5; 32]),
        Some(&[Some([6; 32])]),
    )
    .unwrap();
    assert!(db.annotation_owners(&["xml"]).unwrap().contains_key("xml"));
    let conn = db.conn_for_tests().lock().unwrap();
    conn.execute(
        "UPDATE users SET display_name='Changed fixture' WHERE object_guid='xml'",
        [],
    )
    .unwrap();
    drop(conn);
    assert!(db.annotation_owners(&["xml"]).unwrap().is_empty());
    assert_eq!(table_count(&db, "users"), 1);
}

#[test]
fn cross_source_guid_collision_rolls_back_full_and_delta_without_retiring_owner() {
    use crate::services::directory_cursor::{DirectoryCommit, DirectoryIdentity};
    let db = Db::open_in_memory().unwrap();
    let a = DisplayOwner {
        token: [8; 16],
        durable: true,
    };
    let b = DisplayOwner {
        token: [9; 16],
        durable: true,
    };
    let identity = |watermark| DirectoryIdentity {
        digest: [3; 32],
        watermark,
    };
    let full = DirectoryCommit::plan([1; 16], None, Some(&identity(100)), false);
    db.apply_owned_directory_selection_deferred(
        "A",
        &[record("shared", "A", "Owner A", "IT", "11")],
        &full,
        a,
    )
    .unwrap();
    db.apply_owned_directory_selection_deferred(
        "B",
        &[record("existing-b", "B", "Owner B", "IT", "22")],
        &full,
        b,
    )
    .unwrap();
    let before = db.directory_cursor("B").unwrap().unwrap();
    let epoch = db.visibility_epoch().unwrap();
    let annotation = db.annotation_owners(&["shared"]).unwrap();
    let mut incoming = (0..2000)
        .map(|i| record(&format!("new-b-{i}"), "B", "Synthetic", "IT", "33"))
        .collect::<Vec<_>>();
    incoming.push(record("shared", "B", "Wrong owner", "IT", "44"));
    let delta = DirectoryCommit::plan([1; 16], Some(&before), Some(&identity(101)), false);
    for plan in [&full, &delta] {
        assert!(db
            .apply_owned_directory_selection_deferred("B", &incoming, plan, b)
            .is_err());
        assert_eq!(db.count().unwrap(), 2);
        assert!(db.directory_cursor("B").unwrap().as_ref() == Some(&before));
        assert_eq!(db.visibility_epoch().unwrap(), epoch);
        assert!(db.annotation_owners(&["shared"]).unwrap() == annotation);
        assert!(db.get_by_id("new-b-0").is_err());
        assert!(db.get_by_id("existing-b").is_ok());
    }
    let xml = [(
        "XML".into(),
        vec![record("external-only", "XML", "XML", "IT", "55")],
    )];
    db.replace_external_sources_with_provenance(
        &xml,
        db.external_snapshot().unwrap(),
        false,
        Some(&[4; 32]),
        Some(&[Some([5; 32])]),
    )
    .unwrap();
    assert!(db
        .apply_owned_directory_selection_deferred(
            "B",
            &[record("external-only", "B", "Wrong", "IT", "55")],
            &full,
            b
        )
        .is_err());
    assert!(db
        .replace_external_sources_with_provenance(
            &[(
                "XML".into(),
                vec![record("shared", "XML", "Wrong", "IT", "55")]
            )],
            db.external_snapshot().unwrap(),
            false,
            Some(&[4; 32]),
            Some(&[Some([5; 32])])
        )
        .is_err());
    assert_eq!(db.count().unwrap(), 3);
}

#[test]
fn same_owner_contact_changes_retire_actions_but_identical_full_and_empty_delta_do_not() {
    use crate::services::directory_cursor::{DirectoryCommit, DirectoryIdentity};
    let db = Db::open_in_memory().unwrap();
    let owner = DisplayOwner {
        token: [8; 16],
        durable: true,
    };
    let identity = |watermark| DirectoryIdentity {
        digest: [3; 32],
        watermark,
    };
    let full = DirectoryCommit::plan([1; 16], None, Some(&identity(100)), false);
    let row = record("shared", "A", "Original", "IT", "11");
    db.apply_owned_directory_selection_deferred("A", std::slice::from_ref(&row), &full, owner)
        .unwrap();
    let initial = db.visibility_epoch().unwrap();
    db.apply_owned_directory_selection_deferred("A", std::slice::from_ref(&row), &full, owner)
        .unwrap();
    assert_eq!(db.visibility_epoch().unwrap(), initial);
    let prior = db.directory_cursor("A").unwrap().unwrap();
    let empty = DirectoryCommit::plan([1; 16], Some(&prior), Some(&identity(101)), false);
    db.apply_owned_directory_selection_deferred("A", &[], &empty, owner)
        .unwrap();
    assert_eq!(db.visibility_epoch().unwrap(), initial);
    let mut changed = row;
    changed.email = Some("changed@example.test".into());
    db.apply_owned_directory_selection_deferred("A", &[changed], &full, owner)
        .unwrap();
    assert!(db.check_visibility_epoch(initial).is_err());
    let changed_epoch = db.visibility_epoch().unwrap();
    db.apply_owned_directory_selection_deferred("A", &[], &full, owner)
        .unwrap();
    assert!(db.check_visibility_epoch(changed_epoch).is_err());
}

#[test]
fn raw_external_cache_requires_verified_scope_at_restart_and_retirement_preserves_rows() {
    let db = Db::open_in_memory().unwrap();
    let data = [(
        "XML".into(),
        vec![record("xml", "XML", "Example", "IT", "11")],
    )];
    let digest = [4; 32];
    db.replace_external_sources_with_provenance(
        &data,
        db.external_snapshot().unwrap(),
        false,
        Some(&digest),
        Some(&[Some([5; 32])]),
    )
    .unwrap();
    db.reset_directory_visibility_for_startup().unwrap();
    assert_eq!(db.external_count().unwrap(), 0);
    assert!(!db.restore_external_basis(&[6; 32]).unwrap());
    assert!(db.restore_external_basis(&digest).unwrap());
    assert_eq!(db.external_count().unwrap(), 1);
    db.hide_external_cache().unwrap();
    assert_eq!(db.external_count().unwrap(), 0);
    assert_eq!(table_count(&db, "users"), 1);
    assert!(!db.restore_external_basis(&digest).unwrap());
    db.replace_external_sources_with_provenance(
        &data,
        db.external_snapshot().unwrap(),
        false,
        Some(&digest),
        Some(&[None]),
    )
    .unwrap();
    assert_eq!(db.external_count().unwrap(), 1);
    db.reset_directory_visibility_for_startup().unwrap();
    assert!(!db.restore_external_basis(&digest).unwrap());
    assert_eq!(table_count(&db, "users"), 1);
}

#[test]
fn malformed_nonempty_or_future_schema_is_not_recreated() {
    use super::schema::{ensure_schema, SCHEMA_VERSION};
    let conn = Connection::open_in_memory().unwrap();
    conn.execute_batch("CREATE TABLE sources(id INTEGER PRIMARY KEY,name TEXT NOT NULL UNIQUE); INSERT INTO sources VALUES(1,'synthetic preserved');").unwrap();
    conn.pragma_update(None, "user_version", SCHEMA_VERSION)
        .unwrap();
    assert!(ensure_schema(&conn).is_err());
    assert_eq!(
        conn.query_row("SELECT name FROM sources WHERE id=1", [], |row| row
            .get::<_, String>(0))
            .unwrap(),
        "synthetic preserved"
    );
    assert!(conn.prepare("SELECT kind FROM sources").is_err());
    conn.pragma_update(None, "user_version", SCHEMA_VERSION + 1)
        .unwrap();
    assert!(ensure_schema(&conn).is_err());
    assert_eq!(
        conn.query_row("SELECT count(*) FROM sources", [], |row| row
            .get::<_, i64>(0))
            .unwrap(),
        1
    );
}

#[test]
fn malformed_cache_with_unknown_table_is_preserved() {
    use super::schema::{ensure_schema, SCHEMA_VERSION};
    let conn = Connection::open_in_memory().unwrap();
    conn.execute_batch("CREATE TABLE sqliteX_private_data(value TEXT); INSERT INTO sqliteX_private_data VALUES('synthetic proof');").unwrap();
    conn.pragma_update(None, "user_version", SCHEMA_VERSION)
        .unwrap();
    assert!(ensure_schema(&conn).is_err());
    assert_eq!(
        conn.query_row("SELECT value FROM sqliteX_private_data", [], |row| row
            .get::<_, String>(
            0
        ))
        .unwrap(),
        "synthetic proof"
    );
}

#[test]
fn indexed_visible_queries_preserve_labels_filters_order_and_hidden_rows() {
    let db = Db::open_in_memory().unwrap();
    db.replace_org_users(
        "Hidden",
        &[record("hidden", "fixture", "A hidden", "IT", "11")],
    )
    .unwrap();
    db.replace_org_users(
        "Visible",
        &[
            record("b", "Fixture", "Beta", "IT", "22"),
            record("a", "Fixture", "Alpha", "IT", "33"),
            record("c", "Another", "Gamma", "IT", "44"),
        ],
    )
    .unwrap();
    db.hide_directory_source("Hidden").unwrap();
    assert_eq!(db.count().unwrap(), 3);
    assert_eq!(table_count(&db, "users"), 4);
    let browse = db
        .search(SearchParams {
            limit: Some(2),
            ..Default::default()
        })
        .unwrap();
    assert_eq!(browse.total, 3);
    assert_eq!(
        browse
            .items
            .iter()
            .map(|r| r.object_guid.as_str())
            .collect::<Vec<_>>(),
        vec!["a", "b"]
    );
    assert!(browse
        .items
        .iter()
        .all(|r| r.company.as_deref() == Some("Fixture")));
    let next = db
        .search(SearchParams {
            limit: Some(2),
            offset: Some(2),
            ..Default::default()
        })
        .unwrap();
    assert_eq!(next.items[0].object_guid, "c");
    let filtered = db
        .search(SearchParams {
            organization: Some("fixture".into()),
            ..Default::default()
        })
        .unwrap();
    assert_eq!(filtered.total, 2);
    assert!(filtered
        .items
        .iter()
        .all(|r| r.company.as_deref() == Some("Fixture")));
    let short = db
        .search(SearchParams {
            query: Some("Fi".into()),
            ..Default::default()
        })
        .unwrap();
    assert_eq!(short.total, 2);
    assert!(short
        .items
        .iter()
        .all(|r| r.company.as_deref() == Some("Fixture")));
    let saved = db
        .search(SearchParams {
            ids: Some(vec!["hidden".into(), "b".into(), "a".into()]),
            ..Default::default()
        })
        .unwrap();
    assert_eq!(saved.total, 2);
    assert_eq!(
        saved
            .items
            .iter()
            .map(|r| r.object_guid.as_str())
            .collect::<Vec<_>>(),
        vec!["a", "b"]
    );
    assert!(saved
        .items
        .iter()
        .all(|r| r.company.as_deref() == Some("Fixture")));
    assert!(db.get_by_id("hidden").is_err());
    let duplicates = db.ad_duplicates().unwrap();
    assert_eq!(duplicates.len(), 3);
    assert!(duplicates
        .iter()
        .all(|r| r.company.as_deref() != Some("fixture")));
    // Query-plan evidence: materialize only source IDs; never a per-row
    // visibility test or full visible contact relation.
    let conn = db.conn_for_tests().lock().unwrap();
    let mut stmt = conn
        .prepare("EXPLAIN QUERY PLAN SELECT COUNT(*) FROM visible_users_v2")
        .unwrap();
    let plan = stmt
        .query_map([], |row| row.get::<_, String>(3))
        .unwrap()
        .collect::<Result<Vec<_>, _>>()
        .unwrap();
    assert!(
        plan.iter().any(|line| line.contains("LIST SUBQUERY")),
        "{plan:?}"
    );
    assert!(
        plan.iter().any(|line| line.contains("idx_users_source")),
        "{plan:?}"
    );
    println!("synthetic visible count plan: {plan:?}");
}

#[test]
fn indexed_label_removal_preserves_equal_maximum_until_last_proven_row() {
    let db = Db::open_in_memory().unwrap();
    db.replace_org_users(
        "A",
        &[
            record("a", "fixture", "A", "IT", "11"),
            record("b", "fixture", "B", "IT", "22"),
            record("c", "Fixture", "C", "IT", "33"),
        ],
    )
    .unwrap();
    assert_eq!(db.list_organizations().unwrap(), vec!["fixture"]);
    db.replace_org_users(
        "A",
        &[
            record("b", "fixture", "B", "IT", "22"),
            record("c", "Fixture", "C", "IT", "33"),
        ],
    )
    .unwrap();
    assert_eq!(db.list_organizations().unwrap(), vec!["fixture"]);
    assert_eq!(
        db.get_by_id("c").unwrap().company.as_deref(),
        Some("fixture")
    );
    db.replace_org_users("A", &[record("c", "Fixture", "C", "IT", "33")])
        .unwrap();
    assert_eq!(db.list_organizations().unwrap(), vec!["Fixture"]);
    assert_eq!(
        db.get_by_id("c").unwrap().company.as_deref(),
        Some("Fixture")
    );
    assert_eq!(table_count(&db, "org_source_label"), 1);
}

#[test]
fn collision_preflight_rejects_orphaned_other_source_id_even_without_source_metadata() {
    let db = Db::open_in_memory().unwrap();
    {
        let conn = db.conn_for_tests().lock().unwrap();
        conn.execute_batch("PRAGMA foreign_keys=OFF; INSERT INTO users(object_guid,source_id,display_name,sort_key,updated_at) VALUES('orphan-guid',-900,'Synthetic orphan','synthetic orphan',1); PRAGMA foreign_keys=ON;").unwrap();
    }
    let epoch = db.visibility_epoch().unwrap();
    assert!(db
        .replace_org_users(
            "New source",
            &[record("orphan-guid", "A", "Wrong", "IT", "11")]
        )
        .is_err());
    assert_eq!(db.visibility_epoch().unwrap(), epoch);
    assert_eq!(table_count(&db, "users"), 1);
    let conn = db.conn_for_tests().lock().unwrap();
    assert_eq!(
        conn.query_row(
            "SELECT source_id FROM users WHERE object_guid='orphan-guid'",
            [],
            |row| row.get::<_, i64>(0)
        )
        .unwrap(),
        -900
    );
}
