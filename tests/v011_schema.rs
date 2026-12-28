use memocap::{
    activity::{ActivityError, ActivityStore},
    inspection,
    scope::RepositoryId,
    store,
};
use rusqlite::{types::Value, Connection, OpenFlags};
use std::fs;

#[allow(dead_code)]
#[path = "support/v011.rs"]
mod fixture;

fn repository() -> RepositoryId {
    format!("repository:{}", "a".repeat(64)).parse().unwrap()
}

fn version(connection: &Connection) -> (i64, i64) {
    connection
        .query_row("SELECT major,minor FROM schema_metadata", [], |row| {
            Ok((row.get(0)?, row.get(1)?))
        })
        .unwrap()
}

type LegacyRow = (
    i64,
    String,
    String,
    String,
    String,
    String,
    Option<String>,
    Option<String>,
    String,
    String,
);

fn copy_frozen(path: &std::path::Path) {
    fs::write(path, include_bytes!("fixtures/v011/empty.sqlite")).unwrap();
}

#[test]
fn schema_24_structure_is_strict_for_new_tables() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("core.db");

    let connection = store::open(&path).unwrap();

    assert_eq!(version(&connection), (2, 4));
    for table in [
        "memory_revisions",
        "candidates",
        "mutation_results",
        "memory_links",
    ] {
        assert!(
            connection
                .query_row(
                    "SELECT 1 FROM sqlite_schema WHERE type='table' AND name=?1",
                    [table],
                    |row| row.get::<_, i64>(0),
                )
                .is_ok(),
            "missing {table}"
        );
        assert_eq!(
            connection
                .query_row(
                    "SELECT strict FROM pragma_table_list WHERE name=?1",
                    [table],
                    |row| row.get::<_, i64>(0),
                )
                .unwrap(),
            1,
            "schema 2.4 table {table} is not STRICT"
        );
    }
}

#[test]
fn version_gate_recognizes_exact_legacy_old_future_and_corrupt_versions() {
    for (label, mutation) in [
        ("legacy", "UPDATE schema_metadata SET minor=3"),
        ("old", "UPDATE schema_metadata SET minor=2"),
        ("future", "UPDATE schema_metadata SET minor=5"),
        ("corrupt", "DELETE FROM schema_metadata"),
    ] {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join(format!("{label}.db"));
        copy_frozen(&path);
        let connection = Connection::open(&path).unwrap();
        connection.execute_batch(mutation).unwrap();
        drop(connection);
        let before = fs::read(&path).unwrap();

        if label == "legacy" {
            assert!(store::open(&path).is_err(), "{label}");
            let inspected = inspection::inspect(&path, &repository()).unwrap();
            assert_eq!(inspected.core_status, "upgrade_needed");
            assert_eq!(inspected.schema_version.as_deref(), Some("2.3"));
        } else {
            assert!(store::open(&path).is_err(), "{label}");
            assert!(
                inspection::inspect(&path, &repository()).is_err(),
                "{label}"
            );
        }
        assert_eq!(fs::read(&path).unwrap(), before, "{label} was mutated");
    }
}

#[test]
fn ordinary_open_and_read_only_inspection_do_not_upgrade_schema_23() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("legacy.db");
    copy_frozen(&path);
    let before = fs::read(&path).unwrap();

    assert!(store::open(&path).is_err());
    let inspected = inspection::inspect(&path, &repository()).unwrap();
    assert_eq!(inspected.core_status, "upgrade_needed");
    assert_eq!(inspected.schema_version.as_deref(), Some("2.3"));
    assert_eq!(fs::read(&path).unwrap(), before);
}

#[test]
fn cli_requires_explicit_json_prepare_for_exact_schema_23() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("core.db");
    copy_frozen(&path);
    let run = |args: &[&str]| {
        std::process::Command::new(env!("CARGO_BIN_EXE_memocap"))
            .args(args)
            .env_clear()
            .env("HOME", root.path())
            .env("MEMOCAP_HOME", root.path())
            .env("MEMOCAP_DB", &path)
            .current_dir(root.path())
            .output()
            .unwrap()
    };
    let before = fs::read(&path).unwrap();
    let status = run(&["status", "--read-only", "--json"]);
    assert!(status.status.success(), "{status:?}");
    let status: serde_json::Value = serde_json::from_slice(&status.stdout).unwrap();
    assert_eq!(status["inspection"]["core_status"], "upgrade_needed");
    assert_eq!(status["inspection"]["schema_version"], "2.3");

    let ordinary = run(&["list", "--universal", "--json"]);
    assert!(!ordinary.status.success(), "{ordinary:?}");
    assert!(String::from_utf8_lossy(&ordinary.stdout).contains("activity prepare --json"));
    assert_eq!(fs::read(&path).unwrap(), before);

    let unflagged = run(&["activity", "prepare"]);
    assert!(!unflagged.status.success(), "{unflagged:?}");
    assert!(String::from_utf8_lossy(&unflagged.stderr).contains("activity prepare --json"));
    assert_eq!(fs::read(&path).unwrap(), before);

    for _ in 0..2 {
        let prepared = run(&["activity", "prepare", "--json"]);
        assert!(prepared.status.success(), "{prepared:?}");
        let receipt: serde_json::Value = serde_json::from_slice(&prepared.stdout).unwrap();
        assert_eq!(receipt["operation"], "activity_prepare");
        assert_eq!(version(&Connection::open(&path).unwrap()), (2, 4));
    }

    for minor in [2, 5] {
        copy_frozen(&path);
        Connection::open(&path)
            .unwrap()
            .execute("UPDATE schema_metadata SET minor=?1", [minor])
            .unwrap();
        let before = fs::read(&path).unwrap();
        let refused = run(&["activity", "prepare", "--json"]);
        assert!(!refused.status.success(), "{refused:?}");
        assert_eq!(fs::read(&path).unwrap(), before);
    }
}

#[test]
fn explicit_prepare_upgrades_once_and_builds_legacy_revision_baselines() {
    let fixture = fixture::Frozen::Seeded.copy();
    let before = fixture::snapshot(&fixture.readonly());
    let before_activity: Vec<(i64, String, String)> = fixture
        .readonly()
        .prepare("SELECT sequence, recorded_at, event_json FROM activity_events ORDER BY sequence")
        .unwrap()
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))
        .unwrap()
        .collect::<rusqlite::Result<_>>()
        .unwrap();

    let prepared = ActivityStore::prepare(&fixture.database).unwrap();
    let connection = Connection::open(&fixture.database).unwrap();

    assert_eq!(version(&connection), (2, 4));
    let memories: i64 = connection
        .query_row("SELECT count(*) FROM memories", [], |row| row.get(0))
        .unwrap();
    let revisions: i64 = connection
        .query_row(
            "SELECT count(*) FROM memory_revisions WHERE revision=1 AND state='active' AND reason='legacy_baseline'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(revisions, memories);
    let after = fixture::snapshot(&connection);
    for section in ["memories", "provenance", "ledger", "activity", "extension"] {
        assert_eq!(
            after[section], before[section],
            "changed preserved section: {section}"
        );
    }
    for object in before["ddl"].as_array().unwrap() {
        assert!(
            after["ddl"].as_array().unwrap().contains(object),
            "removed or changed legacy DDL object: {object}"
        );
    }
    assert_eq!(
        connection
            .prepare(
                "SELECT sequence, recorded_at, event_json FROM activity_events ORDER BY sequence"
            )
            .unwrap()
            .query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))
            .unwrap()
            .collect::<rusqlite::Result<Vec<_>>>()
            .unwrap(),
        before_activity
    );
    drop(prepared);

    ActivityStore::prepare(&fixture.database).unwrap();
    assert_eq!(
        Connection::open(&fixture.database)
            .unwrap()
            .query_row("SELECT count(*) FROM memory_revisions", [], |row| row
                .get::<_, i64>(0))
            .unwrap(),
        revisions
    );
}

#[test]
fn migration_legacy_baseline() {
    let fixture = fixture::Frozen::Seeded.copy();
    let legacy_rows: Vec<LegacyRow> = fixture
        .readonly()
        .prepare(
            "SELECT id, content, kind, tags, topic_key, placement_kind,
                    repository_id, domain_id, created_at, updated_at
             FROM memories ORDER BY id",
        )
        .unwrap()
        .query_map([], |row| {
            Ok((
                row.get(0)?,
                row.get(1)?,
                row.get(2)?,
                row.get(3)?,
                row.get(4)?,
                row.get(5)?,
                row.get(6)?,
                row.get(7)?,
                row.get(8)?,
                row.get(9)?,
            ))
        })
        .unwrap()
        .collect::<rusqlite::Result<_>>()
        .unwrap();

    drop(ActivityStore::prepare(&fixture.database).unwrap());
    let connection = Connection::open(&fixture.database).unwrap();

    assert_eq!(version(&connection), (2, 4));
    let legacy_count = legacy_rows.len() as i64;
    for (
        id,
        content,
        kind,
        tags,
        topic_key,
        placement_kind,
        repository_id,
        domain_id,
        created_at,
        updated_at,
    ) in legacy_rows
    {
        let revision: Vec<Value> = connection
            .query_row(
                "SELECT revision, summary, content, kind, tags, topic_key,
                        placement_kind, repository_id, domain_id, origin,
                        applicability, evidence, verified_at, state, reason,
                        created_at, updated_at, replacement_memory_id, operation_id
                 FROM memory_revisions WHERE memory_id=?1",
                [id],
                |row| (0..19).map(|column| row.get(column)).collect(),
            )
            .unwrap();

        assert_eq!(
            revision,
            vec![
                Value::Integer(1),
                Value::Text(String::new()),
                Value::Text(content),
                Value::Text(kind),
                Value::Text(tags),
                Value::Text(topic_key),
                Value::Text(placement_kind),
                repository_id.map_or(Value::Null, Value::Text),
                domain_id.map_or(Value::Null, Value::Text),
                Value::Text("legacy_baseline".to_owned()),
                Value::Null,
                Value::Null,
                Value::Null,
                Value::Text("active".to_owned()),
                Value::Text("legacy_baseline".to_owned()),
                Value::Text(created_at),
                Value::Text(updated_at),
                Value::Null,
                Value::Null,
            ]
        );
    }

    for table in ["candidates", "mutation_results", "memory_links"] {
        assert_eq!(
            connection
                .query_row(&format!("SELECT count(*) FROM {table}"), [], |row| {
                    row.get::<_, i64>(0)
                })
                .unwrap(),
            0,
            "legacy migration must not invent {table} rows"
        );
    }
    assert!(connection
        .query_row(
            "SELECT 1 FROM sqlite_schema WHERE type='index' AND name='memory_revisions_by_memory'",
            [],
            |row| row.get::<_, i64>(0),
        )
        .is_ok());
    assert_eq!(
        connection
            .query_row("SELECT count(*) FROM memories_fts", [], |row| {
                row.get::<_, i64>(0)
            })
            .unwrap(),
        legacy_count
    );
    assert!(
        connection
            .query_row(
                "SELECT count(*) FROM memories_fts WHERE memories_fts MATCH 'synthetic'",
                [],
                |row| row.get::<_, i64>(0),
            )
            .unwrap()
            > 0
    );
}

#[test]
fn migration_legacy_baseline_preserves_wal_fixture_rows_and_extension() {
    let fixture = fixture::Frozen::Wal.copy();
    let setup = Connection::open(&fixture.database).unwrap();
    assert_eq!(
        setup
            .query_row("PRAGMA journal_mode=WAL", [], |row| row.get::<_, String>(0))
            .unwrap(),
        "wal"
    );
    drop(setup);
    let before = fixture::snapshot(&fixture.readonly());
    let before_activity: Vec<(i64, String, String)> = fixture
        .readonly()
        .prepare("SELECT sequence, recorded_at, event_json FROM activity_events ORDER BY sequence")
        .unwrap()
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))
        .unwrap()
        .collect::<rusqlite::Result<_>>()
        .unwrap();

    drop(ActivityStore::prepare(&fixture.database).unwrap());
    let connection = Connection::open(&fixture.database).unwrap();

    assert_eq!(version(&connection), (2, 4));
    assert_eq!(
        connection
            .query_row("PRAGMA journal_mode", [], |row| row.get::<_, String>(0))
            .unwrap(),
        "wal"
    );
    for section in ["memories", "provenance", "ledger", "activity", "extension"] {
        assert_eq!(fixture::snapshot(&connection)[section], before[section]);
    }
    assert_eq!(
        connection
            .prepare(
                "SELECT sequence, recorded_at, event_json FROM activity_events ORDER BY sequence",
            )
            .unwrap()
            .query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))
            .unwrap()
            .collect::<rusqlite::Result<Vec<_>>>()
            .unwrap(),
        before_activity
    );
    assert_eq!(
        connection
            .query_row("SELECT count(*) FROM memory_revisions", [], |row| {
                row.get::<_, i64>(0)
            })
            .unwrap(),
        connection
            .query_row("SELECT count(*) FROM memories", [], |row| {
                row.get::<_, i64>(0)
            })
            .unwrap()
    );

    connection
        .execute(
            "INSERT INTO activity_events(operation_id,phase,category,started_at_ms,recorded_at,event_json)
             VALUES('2b-after', 'capture_review', 'read', 1, 'after', '{}')",
            [],
        )
        .unwrap();
    assert_eq!(
        connection
            .query_row(
                "SELECT event_json FROM activity_events WHERE operation_id='2b-after'",
                [],
                |row| row.get::<_, String>(0),
            )
            .unwrap(),
        "{}"
    );
}

#[test]
fn occupied_revision_table_rejects_prepare_without_partial_writes() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("occupied.db");
    copy_frozen(&path);
    let connection = Connection::open(&path).unwrap();
    connection
        .execute_batch("CREATE TABLE memory_revisions (sentinel TEXT); INSERT INTO memory_revisions VALUES ('keep');")
        .unwrap();
    drop(connection);
    let before = fs::read(&path).unwrap();

    assert!(ActivityStore::prepare(&path).is_err());
    assert_eq!(fs::read(&path).unwrap(), before);
    let readonly = Connection::open_with_flags(&path, OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
    assert_eq!(version(&readonly), (2, 3));
    assert_eq!(
        readonly
            .query_row("SELECT sentinel FROM memory_revisions", [], |row| row
                .get::<_, String>(0))
            .unwrap(),
        "keep"
    );
}

#[test]
fn failure_rollback_restores_legacy_after_injected_mid_upgrade_failure() {
    let fixture = fixture::Frozen::Seeded.copy();
    let connection = Connection::open(&fixture.database).unwrap();
    connection
        .execute_batch(
            "PRAGMA foreign_keys=OFF;
         INSERT INTO memories(
             id,content,created_at,updated_at,placement_kind,domain_id
         ) VALUES(998,'orphaned upgrade input','before','before','domain','missing-domain');",
        )
        .unwrap();
    drop(connection);
    let before = fixture::snapshot(&fixture.readonly());

    assert!(matches!(
        ActivityStore::prepare(&fixture.database),
        Err(ActivityError::Sqlite(error))
            if error.sqlite_error_code() == Some(rusqlite::ErrorCode::ConstraintViolation)
    ));
    assert_eq!(fixture::snapshot(&fixture.readonly()), before);

    let connection = Connection::open(&fixture.database).unwrap();
    assert_eq!(version(&connection), (2, 3));
    assert!(connection
        .query_row(
            "SELECT 1 FROM sqlite_schema WHERE type='table' AND name='memory_revisions'",
            [],
            |row| row.get::<_, i64>(0),
        )
        .is_err());
    assert_eq!(
        connection
            .query_row("SELECT content FROM memories WHERE id=998", [], |row| {
                row.get::<_, String>(0)
            })
            .unwrap(),
        "orphaned upgrade input"
    );
    connection
        .execute(
            "INSERT INTO domains VALUES('missing-domain','recovered')",
            [],
        )
        .unwrap();
    drop(connection);
    drop(ActivityStore::prepare(&fixture.database).unwrap());
    let connection = fixture.readonly();
    assert_eq!(version(&connection), (2, 4));
    assert_eq!(
        connection
            .query_row(
                "SELECT domain_id FROM memory_revisions WHERE memory_id=998 AND revision=1",
                [],
                |row| row.get::<_, String>(0)
            )
            .unwrap(),
        "missing-domain"
    );
}

#[test]
fn lock_contention_returns_without_partial_upgrade() {
    let fixture = fixture::Frozen::Wal.copy();
    let blocker = Connection::open(&fixture.database).unwrap();
    blocker
        .execute_batch("PRAGMA journal_mode=WAL; BEGIN IMMEDIATE;")
        .unwrap();
    let before = fixture::snapshot(&fixture.readonly());

    let result = ActivityStore::prepare(&fixture.database);

    assert!(
        matches!(result, Err(ActivityError::Busy)),
        "preparation must report a busy writer lock"
    );
    assert_eq!(fixture::snapshot(&fixture.readonly()), before);
    let connection = Connection::open(&fixture.database).unwrap();
    assert_eq!(version(&connection), (2, 3));
    assert!(connection
        .query_row(
            "SELECT 1 FROM sqlite_schema WHERE type='table' AND name='memory_revisions'",
            [],
            |row| row.get::<_, i64>(0),
        )
        .is_err());
    drop(blocker);
    drop(ActivityStore::prepare(&fixture.database).unwrap());
    assert_eq!(version(&fixture.readonly()), (2, 4));
}

#[test]
fn concurrent_upgrade_is_exactly_once_and_idempotent() {
    use std::sync::{Arc, Barrier};

    let fixture = fixture::Frozen::Wal.copy();
    let path = Arc::new(fixture.database.clone());
    let start = Arc::new(Barrier::new(2));
    let (first, second) = std::thread::scope(|scope| {
        let first_path = path.clone();
        let first_start = start.clone();
        let first = scope.spawn(move || {
            first_start.wait();
            ActivityStore::prepare(&first_path)
                .map(|_| ())
                .map_err(|error| error.to_string())
        });
        let second_path = path.clone();
        let second_start = start.clone();
        let second = scope.spawn(move || {
            second_start.wait();
            ActivityStore::prepare(&second_path)
                .map(|_| ())
                .map_err(|error| error.to_string())
        });
        (first.join().unwrap(), second.join().unwrap())
    });

    assert!(
        first.is_ok() && second.is_ok(),
        "both prepare callers must succeed: first={first:?}, second={second:?}"
    );
    let connection = Connection::open(&fixture.database).unwrap();
    assert_eq!(version(&connection), (2, 4));
    assert_eq!(
        connection
            .query_row("PRAGMA journal_mode", [], |row| row.get::<_, String>(0))
            .unwrap(),
        "delete"
    );
    assert_eq!(
        connection
            .query_row(
                "SELECT count(*) FROM memory_revisions WHERE revision=1 AND origin='legacy_baseline'",
                [],
                |row| row.get::<_, i64>(0),
            )
            .unwrap(),
        connection
            .query_row("SELECT count(*) FROM memories", [], |row| row.get::<_, i64>(0))
            .unwrap()
    );
}
