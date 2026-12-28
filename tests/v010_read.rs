use std::{path::Path, process::Command};

use memocap::{
    discovery::Discovery,
    revision::{self, LifecycleState, RevisionRequest},
    scope::{PlacementId, RepositoryId},
    store::{self, MatchMode, RecallOptions},
    workbench_read::{ReadErrorCode, WorkbenchRead},
};
use rusqlite::{types::Value, Connection, OpenFlags};
use serde_json::Value as Json;

type Rows = Vec<Vec<Value>>;

#[derive(Debug, PartialEq)]
struct Snapshot {
    schema: Rows,
    tables: Vec<(String, Rows)>,
}

fn snapshot(path: &Path) -> Snapshot {
    let connection = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
    let schema = rows(
        &connection,
        "SELECT type,name,tbl_name,sql FROM sqlite_schema ORDER BY type,name",
    );
    let tables = connection
        .prepare("SELECT name FROM sqlite_schema WHERE type='table' ORDER BY name")
        .unwrap()
        .query_map([], |row| row.get::<_, String>(0))
        .unwrap()
        .collect::<rusqlite::Result<Vec<_>>>()
        .unwrap()
        .into_iter()
        .map(|table| {
            let quoted = table.replace('"', "\"\"");
            let select = format!("SELECT * FROM \"{quoted}\"");
            let width = connection.prepare(&select).unwrap().column_count();
            let order = (1..=width)
                .map(|n| n.to_string())
                .collect::<Vec<_>>()
                .join(",");
            let contents = rows(&connection, &format!("{select} ORDER BY {order}"));
            (table, contents)
        })
        .collect();
    Snapshot { schema, tables }
}

fn rows(connection: &Connection, sql: &str) -> Rows {
    let mut statement = connection.prepare(sql).unwrap();
    let width = statement.column_count();
    statement
        .query_map([], |row| (0..width).map(|column| row.get(column)).collect())
        .unwrap()
        .collect::<rusqlite::Result<_>>()
        .unwrap()
}

fn repository(hex: char) -> RepositoryId {
    format!("repository:{}", hex.to_string().repeat(64))
        .parse()
        .unwrap()
}

#[test]
fn historical_schema_requires_upgrade_for_every_workbench_read_without_writes() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("historical.db");
    std::fs::write(&path, include_bytes!("fixtures/v011/empty.sqlite")).unwrap();
    let connection = Connection::open(&path).unwrap();
    connection.execute_batch("INSERT INTO memories(id,content,created_at,updated_at) VALUES(41,'historical telescope','before','before');
        INSERT INTO memory_provenance VALUES(41,7,'universal',NULL,NULL,'copy','historical-operation','before','note');
        INSERT INTO activity_events VALUES(901,'historical-operation','recall','read',0,'before','{}');").unwrap();
    drop(connection);
    let before = snapshot(&path);
    let strict = store::open_strict_readonly(&path, std::time::Duration::from_millis(37)).unwrap();
    assert!(store::schema::version(&strict).unwrap().needs_upgrade());
    assert!(!strict.is_autocommit());
    assert_eq!(
        rows(&strict, "PRAGMA busy_timeout"),
        vec![vec![Value::Integer(37)]]
    );
    drop(strict);
    let codes = read_codes(&path);
    assert_eq!(snapshot(&path), before);
    assert_eq!(codes, [Err(ReadErrorCode::UpgradeNeeded); 4]);
}

fn read_codes(path: &Path) -> [Result<(), ReadErrorCode>; 4] {
    let read = WorkbenchRead::new(path);
    [
        read.placements().map(|_| ()).map_err(|e| e.code),
        read.list(Some("universal"), None, Some(1), 0)
            .map(|_| ())
            .map_err(|e| e.code),
        read.detail(41, "universal").map(|_| ()).map_err(|e| e.code),
        read.search("telescope", Discovery::Library, None, None, Some(1), None)
            .map(|_| ())
            .map_err(|e| e.code),
    ]
}

#[test]
fn missing_file_or_ancestor_is_not_initialized_without_creation() {
    let root = tempfile::tempdir().unwrap();
    for name in ["schema.db", "missing/nested/schema.db"] {
        let path = root.path().join(name);
        assert_eq!(read_codes(&path), [Err(ReadErrorCode::NotInitialized); 4]);
        assert_eq!(root.path().read_dir().unwrap().count(), 0);
    }
}

#[test]
fn database_errors_are_independent_of_diagnostic_words_in_paths() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("requires upgrade.db");
    std::fs::write(&path, b"not a sqlite database").unwrap();
    assert_eq!(read_codes(&path), [Err(ReadErrorCode::Corrupt); 4]);
    let path = root.path().join("schema.db");
    let c = store::open(&path).unwrap();
    c.execute_batch("UPDATE schema_metadata SET minor=5")
        .unwrap();
    assert_eq!(read_codes(&path), [Err(ReadErrorCode::FutureSchema); 4]);
    c.execute_batch("UPDATE schema_metadata SET minor='bad'")
        .unwrap();
    assert_eq!(read_codes(&path), [Err(ReadErrorCode::Corrupt); 4]);
}

fn seed(path: &Path) -> (RepositoryId, i64, i64) {
    let connection = store::open(path).unwrap();
    let first = repository('a');
    let second = repository('b');
    let one = store::remember(
        &connection,
        "第一条包含搜索词的记忆",
        "context",
        "one",
        first.as_str(),
        true,
        None,
    )
    .unwrap();
    let two = store::remember(
        &connection,
        "第二条包含搜索词的记忆",
        "decision",
        "two",
        second.as_str(),
        true,
        None,
    )
    .unwrap();
    (first, one, two)
}

fn cli_json(home: &Path, database: &Path, args: &[&str]) -> Json {
    let output = Command::new(env!("CARGO_BIN_EXE_memocap"))
        .env_clear()
        .env("PATH", std::env::var_os("PATH").unwrap_or_default())
        .env("HOME", home)
        .env("MEMOCAP_HOME", home)
        .env("MEMOCAP_DB", database)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .current_dir(home)
        .args(args)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{args:?}: {} {}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    serde_json::from_slice(&output.stdout).unwrap()
}

fn decimal_ids(ids: &Json) -> Vec<String> {
    ids.as_array()
        .unwrap()
        .iter()
        .map(|id| id.as_i64().unwrap().to_string())
        .collect()
}

#[test]
fn same_fixture_cli_parity_and_all_table_readonly_snapshot() {
    let root = tempfile::tempdir().unwrap();
    let cli_home = tempfile::tempdir().unwrap();
    let path = root.path().join("memory.db");
    let cli_path = cli_home.path().join("copy.db");
    let repository = repository('a');
    let placement = repository.as_str();
    let high = 9_007_199_254_740_993_i64;
    let long_body = format!("telescope {}", "中文🙂e\u{301}".repeat(1700));
    let connection = store::open(&path).unwrap();
    connection.execute_batch("INSERT INTO domains VALUES('optics','before'),('attached','before');
        INSERT INTO memories(id,content,kind,created_at,updated_at,placement_kind,domain_id) VALUES(41,'telescope telescope telescope','decision','before','same','domain','optics');
        INSERT INTO memories(id,content,kind,created_at,updated_at) VALUES(42,'telescope universal','context','before','same');
        INSERT INTO activity_events VALUES(901,'fixture-operation','recall','read',0,'before','{}');").unwrap();
    for id in [41_i64, 42] {
        connection.execute(
            "INSERT INTO memory_revisions(memory_id,revision,content,kind,tags,topic_key,placement_kind,domain_id,origin,state,reason,created_at,updated_at)
             SELECT id,1,content,kind,tags,topic_key,placement_kind,domain_id,'legacy_baseline','active','legacy_baseline',created_at,updated_at
             FROM memories WHERE id=?1",
            [id],
        ).unwrap();
    }
    connection
        .execute(
            "INSERT INTO repository_domain_attachments VALUES(?1,'attached',0)",
            [placement],
        )
        .unwrap();
    connection
        .execute(
            "INSERT INTO repository_metadata VALUES(?1,'fixture','/synthetic','local','before',0)",
            [placement],
        )
        .unwrap();
    connection
        .execute(
            "INSERT INTO repository_identities VALUES(?1,'fixture','name','local',NULL,'before')",
            [placement],
        )
        .unwrap();
    connection
        .execute(
            "INSERT INTO repository_locations VALUES(?1,'/synthetic','before','local')",
            [placement],
        )
        .unwrap();
    connection.execute("INSERT INTO operation_ledger VALUES('fixture-operation',?1,'fingerprint','copy','{}','before')",[placement]).unwrap();
    for (id, body) in [(high, long_body.as_str()), (high + 1, "telescope short")] {
        connection.execute("INSERT INTO memories(id,content,kind,created_at,updated_at,scope,placement_kind,repository_id) VALUES(?1,?2,'context','before','same',?3,'repository',?3)", rusqlite::params![id,body,placement]).unwrap();
        connection.execute(
            "INSERT INTO memory_revisions(memory_id,revision,content,kind,tags,topic_key,placement_kind,repository_id,origin,state,reason,created_at,updated_at)
             SELECT id,1,content,kind,tags,topic_key,placement_kind,repository_id,'legacy_baseline','active','legacy_baseline',created_at,updated_at
             FROM memories WHERE id=?1",
            [id],
        ).unwrap();
    }
    connection.execute("INSERT INTO memory_provenance VALUES(?1,?2,'repository',?3,NULL,'copy','fixture-operation','before','note')", rusqlite::params![high+1, high, placement]).unwrap();
    connection
        .execute_batch("PRAGMA wal_checkpoint(TRUNCATE);")
        .unwrap();
    drop(connection);
    std::fs::copy(&path, &cli_path).unwrap();
    let before = snapshot(&path);
    assert_eq!(snapshot(&cli_path), before);

    let read = WorkbenchRead::new(&path);
    let placements = read.placements().unwrap();
    assert!(placements
        .iter()
        .any(|p| p.placement == "domain:optics" && p.count == 1));
    for (offset, expected) in [
        (0, vec![(high + 1).to_string()]),
        (1, vec![high.to_string()]),
        (2, vec![]),
    ] {
        let page = read.list(Some(placement), None, Some(1), offset).unwrap();
        let receipt = cli_json(
            cli_home.path(),
            &cli_path,
            &[
                "list",
                "--placement",
                placement,
                "--limit",
                "1",
                "--offset",
                &offset.to_string(),
                "--json",
            ],
        );
        let ids = page
            .items
            .iter()
            .map(|item| item.id.clone())
            .collect::<Vec<_>>();
        assert_eq!(ids, expected);
        assert_eq!(ids, decimal_ids(&receipt["returned_ids"]));
        assert_eq!(page.has_more, offset == 0);
        assert_eq!(page.has_more, receipt["truncated"].as_bool().unwrap());
    }
    let detail = read.detail(high, placement).unwrap();
    assert_eq!(detail.memory.content, long_body);
    assert_eq!(detail.memory.id, high.to_string());
    assert!(detail.repository_context.is_some());
    let copied = read.detail(high + 1, placement).unwrap();
    assert_eq!(
        copied.provenance.unwrap()["source_memory_id"],
        high.to_string()
    );

    for (discovery, selector, total) in [
        (Discovery::Library, vec!["--library"], 4),
        (
            Discovery::Origins {
                placements: vec![
                    PlacementId::Repository(repository.clone()),
                    "domain:optics".parse().unwrap(),
                ]
                .try_into()
                .unwrap(),
            },
            vec!["--placement", placement, "--placement", "domain:optics"],
            3,
        ),
    ] {
        for (limit, budget, reason) in [
            (20, None, None),
            (1, None, Some("limit")),
            (20, Some(1), Some("first_budget_stop")),
            (1, Some(1), Some("both")),
        ] {
            let result = read
                .search(
                    "telescope",
                    discovery.clone(),
                    None,
                    None,
                    Some(limit),
                    budget,
                )
                .unwrap();
            let limit_arg = limit.to_string();
            let budget_arg = budget.map(|n| n.to_string());
            let mut args = vec!["recall", "telescope", "--limit", &limit_arg, "--json"];
            args.extend(selector.iter().copied());
            if let Some(value) = &budget_arg {
                args.extend(["--max-chars", value]);
            }
            let receipt = cli_json(cli_home.path(), &cli_path, &args);
            assert_eq!(result.matched_count, total);
            assert_eq!(result.matched_ids, decimal_ids(&receipt["matched_ids"]));
            assert_eq!(result.returned_ids, decimal_ids(&receipt["returned_ids"]));
            assert_eq!(result.returned_count, result.returned_ids.len());
            assert_eq!(result.truncated, receipt["truncated"].as_bool().unwrap());
            assert_eq!(result.truncation_reason.as_deref(), reason);
            let cli_results = receipt["results"].as_array().unwrap();
            assert_eq!(result.results.len(), cli_results.len());
            for (actual, expected) in result.results.iter().zip(cli_results) {
                assert_eq!(
                    actual.memory.id,
                    expected["memory"]["id"].as_i64().unwrap().to_string()
                );
                assert_eq!(
                    actual.memory.content,
                    expected["memory"]["content"].as_str().unwrap()
                );
                assert_eq!(
                    actual.memory.placement,
                    expected["memory"]["placement"].as_str().unwrap()
                );
            }
        }
    }
    assert_eq!(snapshot(&path), before);
}

#[test]
fn read_inventory_detail_and_paging_use_exact_placement() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("memory.db");
    let (repository, id, other_id) = seed(&path);
    let read = WorkbenchRead::new(&path);

    let placements = read.placements().unwrap();
    assert!(placements
        .iter()
        .any(|item| item.placement == repository.to_string()));

    let page = read
        .list(Some(repository.as_str()), None, Some(1), 0)
        .unwrap();
    assert_eq!(page.items.len(), 1);
    assert_eq!(page.items[0].id, id.to_string());
    assert!(!page.has_more);
    assert_eq!(page.items[0].summary, "第一条包含搜索词的记忆");

    let detail = read.detail(id, repository.as_str()).unwrap();
    assert_eq!(detail.memory.id, id.to_string());
    assert_eq!(detail.memory.placement, repository.to_string());
    assert_eq!(detail.memory.content, "第一条包含搜索词的记忆");
    assert!(read.detail(other_id, repository.as_str()).is_err());
    assert!(read.detail(id, "universal").is_err());
}

#[test]
fn explicit_lifecycle_views_are_readonly_and_provenance_requires_an_active_in_scope_source() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("memory.db");
    let c = store::open(&path).unwrap();
    let destination = repository('a');
    let origin = repository('b');
    let save = |repository: &RepositoryId, body| {
        store::remember(&c, body, "context", "", repository.as_str(), true, None).unwrap()
    };
    let source = save(&origin, "retired evidence");
    let active_source = save(&origin, "active evidence");
    let copy_of_retired = save(&destination, "telescope with retired source");
    let copy_of_active = save(&destination, "telescope with active source");
    let pending = save(&destination, "telescope pending review");
    for (copy, related) in [(copy_of_retired, source), (copy_of_active, active_source)] {
        c.execute(
            "INSERT INTO memory_provenance VALUES (?1,?2,'repository',?3,NULL,'copy','synthetic-copy','before','evidence note')",
            rusqlite::params![copy, related, origin.as_str()],
        )
        .unwrap();
    }
    revision::revise(
        &c,
        &RevisionRequest::archive(
            source,
            PlacementId::Repository(origin.clone()),
            1,
            "archive-source",
        ),
    )
    .unwrap();
    revision::revise(
        &c,
        &RevisionRequest::mark_review(
            pending,
            PlacementId::Repository(destination.clone()),
            1,
            "review-destination",
        ),
    )
    .unwrap();
    drop(c);

    let before = snapshot(&path);
    let read = WorkbenchRead::new(&path);
    let destination_str = destination.as_str();
    let review = read
        .list_by_state(
            destination_str,
            None,
            LifecycleState::NeedsReview,
            Some(1),
            0,
        )
        .unwrap();
    assert_eq!(review.items.len(), 1);
    assert_eq!(review.items[0].id, pending.to_string());
    assert!(!review.has_more);
    let detail = read
        .detail_by_state(pending, destination_str, LifecycleState::NeedsReview)
        .unwrap();
    assert_eq!(detail.memory.content, "telescope pending review");
    assert_eq!(detail.state, LifecycleState::NeedsReview);
    assert_eq!(
        detail.applicability,
        memocap::receipt::Applicability::Unknown
    );
    assert!(read.detail(source, origin.as_str()).is_err());
    assert_eq!(
        read.detail_by_state(source, origin.as_str(), LifecycleState::Archived)
            .unwrap()
            .memory
            .content,
        "retired evidence"
    );
    assert!(read
        .detail(copy_of_active, destination_str)
        .unwrap()
        .provenance
        .is_none());

    let discovery = Discovery::Origins {
        placements: vec![PlacementId::Repository(destination)]
            .try_into()
            .unwrap(),
    };
    let selected = read
        .search("telescope", discovery, None, None, None, None)
        .unwrap();
    assert_eq!(selected.matched_count, 2);
    assert!(selected.results.iter().all(|row| row.provenance.is_none()));
    let library = read
        .search("telescope", Discovery::Library, None, None, None, None)
        .unwrap();
    assert_eq!(library.matched_ids, selected.matched_ids);
    let active_copy = library
        .results
        .iter()
        .find(|r| r.memory.id == copy_of_active.to_string())
        .unwrap();
    assert_eq!(
        active_copy.provenance.as_ref().unwrap()["source_memory_id"],
        active_source.to_string()
    );
    let retired_copy = library
        .results
        .iter()
        .find(|r| r.memory.id == copy_of_retired.to_string())
        .unwrap();
    assert!(retired_copy.provenance.is_none());
    assert_eq!(snapshot(&path), before);
}

#[test]
fn scoped_rank_preserves_native_fts_phrases_tags_and_ties_on_a_query_only_snapshot() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("memory.db");
    let c = store::open(&path).unwrap();
    let seed = |body: &str, tags: &str| {
        store::remember(&c, body, "note", tags, "global", true, None).unwrap()
    };
    let first_tie = seed("orbit/path", "");
    let second_tie = seed("orbit/path", "");
    let in_tags = seed("look here", "ORBIT/path");
    let in_both = seed("orbit/path orbit/path", "orbit/path");
    seed("path orbit", "");
    seed("orbit elsewhere path", "");
    seed("synthetic filler", "");
    c.execute("UPDATE memories SET created_at='same timestamp'", [])
        .unwrap();
    let expected = c
        .prepare(
            "SELECT rowid FROM memories_fts WHERE memories_fts MATCH ?1
             ORDER BY bm25(memories_fts), rowid DESC",
        )
        .unwrap()
        .query_map([r#""orbit/path""#], |row| row.get::<_, i64>(0))
        .unwrap()
        .collect::<rusqlite::Result<Vec<_>>>()
        .unwrap();
    assert_eq!(expected, [in_both, second_tie, first_tie, in_tags]);
    drop(c);

    let before = snapshot(&path);
    let c = store::open_strict_readonly(&path, std::time::Duration::from_secs(5)).unwrap();
    c.execute_batch("PRAGMA query_only = ON;").unwrap();
    let options = RecallOptions {
        query: "orbit/path",
        kind: Some("note"),
        match_mode: MatchMode::All,
        limit: 20,
        max_chars: None,
    };
    let placement = PlacementId::Universal;
    let discovery = Discovery::Origins {
        placements: vec![placement.clone()].try_into().unwrap(),
    };
    let matches = store::recall_discovery(&c, &discovery, options).unwrap();
    assert_eq!(
        matches.iter().map(|m| m.memory.id).collect::<Vec<_>>(),
        expected
    );
    for memories in [
        store::recall(&c, options.query, options.limit, options.kind, None).unwrap(),
        store::recall_at(
            &c,
            &placement,
            options.query,
            options.limit,
            options.kind,
            None,
        )
        .unwrap(),
        store::recall_visible_with_options(&c, &[store::single_visible_source(placement)], options)
            .unwrap()
            .into_iter()
            .map(|m| m.memory)
            .collect(),
    ] {
        assert_eq!(
            memories,
            matches.iter().map(|m| m.memory.clone()).collect::<Vec<_>>()
        );
    }
    assert!(!c.is_autocommit());
    assert!(c
        .query_row("PRAGMA query_only", [], |row| row.get::<_, bool>(0))
        .unwrap());
    assert!(rows(&c, "SELECT name FROM sqlite_temp_schema").is_empty());
    drop(c);

    let read = WorkbenchRead::new(&path);
    let searched = read
        .search(options.query, discovery, None, options.kind, Some(2), None)
        .unwrap();
    let ids = expected.iter().map(ToString::to_string).collect::<Vec<_>>();
    assert_eq!(searched.matched_ids, ids);
    assert_eq!(searched.returned_ids, &ids[..2]);
    assert_eq!(searched.results[0].memory.content, "orbit/path orbit/path");
    assert_eq!(
        read.detail(in_both, "universal").unwrap().memory.tags,
        "orbit/path"
    );
    assert_eq!(snapshot(&path), before);
}

#[test]
fn search_returns_ranked_ids_and_complete_body_budget_without_writes() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("memory.db");
    let (repository, first, _) = seed(&path);
    let before = Connection::open(&path)
        .unwrap()
        .query_row("SELECT count(*) FROM memories", [], |row| {
            row.get::<_, i64>(0)
        })
        .unwrap();
    let read = WorkbenchRead::new(&path);
    let response = read
        .search(
            "搜索词",
            Discovery::Origins {
                placements: vec![PlacementId::Repository(repository.clone())]
                    .try_into()
                    .unwrap(),
            },
            None,
            None,
            Some(20),
            Some(1),
        )
        .unwrap();
    assert_eq!(response.scope, vec![repository.to_string()]);
    assert_eq!(response.matched_count, 1);
    assert_eq!(response.matched_ids, vec![first.to_string()]);
    assert!(response.returned_ids.is_empty());
    assert_eq!(
        response.truncation_reason.as_deref(),
        Some("first_budget_stop")
    );
    assert_eq!(response.results.len(), 0);
    let after = Connection::open(&path)
        .unwrap()
        .query_row("SELECT count(*) FROM memories", [], |row| {
            row.get::<_, i64>(0)
        })
        .unwrap();
    assert_eq!(before, after);
}

#[test]
fn lexical_rejection_is_distinct_from_damaged_stored_text() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("memory.db");
    seed(&path);
    let read = WorkbenchRead::new(&path);
    let query: String = (0x4e00..0x4e00 + 67)
        .map(|n| char::from_u32(n).unwrap())
        .collect();
    assert_eq!(query.len(), 201);
    let search = |q: &str| read.search(q, Discovery::Library, None, None, None, None);
    search(&query[..198]).unwrap();
    let rejected = search(&query).unwrap_err();
    Connection::open(&path)
        .unwrap()
        .execute_batch("UPDATE memories SET tags=x'FF'")
        .unwrap();
    assert_eq!(
        search(&query[..198]).unwrap_err().code,
        ReadErrorCode::Corrupt
    );
    assert_eq!(rejected.code, ReadErrorCode::InvalidRequest);
}

#[test]
fn missing_database_is_not_initialized_and_invalid_limits_are_rejected() {
    let root = tempfile::tempdir().unwrap();
    let read = WorkbenchRead::new(root.path().join("missing.db"));
    let error = read.placements().unwrap_err();
    assert_eq!(
        error.code,
        memocap::workbench_read::ReadErrorCode::NotInitialized
    );

    let path = root.path().join("memory.db");
    seed(&path);
    let read = WorkbenchRead::new(path);
    assert!(read.list(None, None, Some(0), 0).is_err());
    assert!(read.list(None, None, Some(101), 0).is_err());
    assert!(read
        .search("x", Discovery::Library, None, None, Some(0), None)
        .is_err());
    assert!(read
        .search(
            &"x".repeat(4097),
            Discovery::Library,
            None,
            None,
            None,
            None
        )
        .is_err());
    assert_eq!(
        read.list(None, None, None, i64::MAX as usize + 1)
            .unwrap_err()
            .code,
        ReadErrorCode::InvalidRequest
    );
    assert!(read.list(None, None, None, i64::MAX as usize).is_ok());
}

#[cfg(unix)]
#[test]
fn inaccessible_existing_parent_and_database_are_unreadable() {
    for name in [
        "memory.db",
        "schema.db",
        "requires upgrade.db",
        "future schema.db",
    ] {
        check_inaccessible(name);
    }
}

#[cfg(unix)]
fn check_inaccessible(name: &str) {
    use std::os::unix::fs::PermissionsExt;

    let root = tempfile::tempdir().unwrap();
    let parent = root.path().join("private");
    std::fs::create_dir(&parent).unwrap();
    let database = parent.join(name);
    seed(&database);

    let original_parent = std::fs::metadata(&parent).unwrap().permissions().mode();
    let original_file = std::fs::metadata(&database).unwrap().permissions().mode();
    let restore = || {
        let _ = std::fs::set_permissions(&parent, std::fs::Permissions::from_mode(original_parent));
        let _ = std::fs::set_permissions(&database, std::fs::Permissions::from_mode(original_file));
    };

    std::fs::set_permissions(&database, std::fs::Permissions::from_mode(0o000)).unwrap();
    let file = read_codes(&database);
    restore();

    std::fs::set_permissions(&parent, std::fs::Permissions::from_mode(0o000)).unwrap();
    let ancestor = read_codes(&database);
    restore();
    assert_eq!(
        ancestor,
        [Err(ReadErrorCode::Unreadable); 4],
        "parent of {name}"
    );
    assert_eq!(file, [Err(ReadErrorCode::Unreadable); 4], "{name}");
}

#[test]
fn metadata_only_prior_version_with_invalid_ddl_is_corrupt() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("invalid-prior.db");
    seed(&path);
    let connection = Connection::open(&path).unwrap();
    connection
        .execute_batch(
            "ALTER TABLE activity_events ADD COLUMN unsupported TEXT;
             UPDATE schema_metadata SET minor=3;",
        )
        .unwrap();
    drop(connection);

    assert_eq!(read_codes(&path), [Err(ReadErrorCode::Corrupt); 4]);
}

#[test]
fn high_sqlite_ids_are_decimal_strings_and_schema_failures_are_distinct() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("memory.db");
    let (selected_repository, _, _) = seed(&path);
    let high = 9_007_199_254_740_993_i64;
    let connection = store::open(&path).unwrap();
    connection
        .execute(
            "INSERT INTO memories
             (id,content,kind,tags,created_at,updated_at,scope,topic_key,placement_kind,repository_id,domain_id)
             VALUES (?1,'high-id body','context','',?2,?2,?3,'','repository',?3,NULL)",
            rusqlite::params![
                high,
                "2026-01-01T00:00:00Z",
                selected_repository.as_str()
            ],
        )
        .unwrap();
    connection.execute(
        "INSERT INTO memory_revisions(memory_id,revision,content,kind,tags,topic_key,placement_kind,repository_id,origin,state,reason,created_at,updated_at)
         SELECT id,1,content,kind,tags,topic_key,placement_kind,repository_id,'legacy_baseline','active','legacy_baseline',created_at,updated_at
         FROM memories WHERE id=?1",
        [high],
    ).unwrap();
    drop(connection);

    let read = WorkbenchRead::new(&path);
    let page = read
        .list(Some(selected_repository.as_str()), None, None, 0)
        .unwrap();
    assert!(page.items.iter().any(|item| item.id == high.to_string()));
    let detail = read.detail(high, selected_repository.as_str()).unwrap();
    assert_eq!(detail.memory.id, high.to_string());
    let other = repository('b').to_string();
    assert!(read.detail(high, &other).is_err());

    let future_path = root.path().join("future.db");
    let connection = store::open(&future_path).unwrap();
    connection
        .execute("UPDATE schema_metadata SET major=9", [])
        .unwrap();
    drop(connection);
    assert_eq!(
        WorkbenchRead::new(&future_path)
            .placements()
            .unwrap_err()
            .code,
        memocap::workbench_read::ReadErrorCode::FutureSchema
    );

    let corrupt_path = root.path().join("corrupt.db");
    std::fs::write(&corrupt_path, b"not sqlite").unwrap();
    assert_eq!(
        WorkbenchRead::new(corrupt_path)
            .placements()
            .unwrap_err()
            .code,
        memocap::workbench_read::ReadErrorCode::Corrupt
    );
}
