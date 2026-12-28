use super::*;
use rusqlite::hooks::{AuthAction, AuthContext, Authorization};
use std::{
    collections::HashSet,
    path::Path,
    sync::{Arc, Barrier},
};

fn legacy(connection: &Connection) {
    connection.execute_batch(baseline::CORE).unwrap();
    connection.execute_batch(baseline::EVENTS).unwrap();
    connection.execute_batch(baseline::ACTIVITY).unwrap();
    connection.execute_batch(identity::SQL).unwrap();
    connection
        .execute_batch(
            "INSERT INTO activity_events VALUES(801,'opaque','recall','read',0,'original-time',' { \"unknown\": true } ');
             INSERT INTO memories(id,content,created_at,updated_at) VALUES(97,'preserve memory','before','before');",
        )
        .unwrap();
}

fn prepare(connection: &mut Connection) -> Result<super::super::SchemaLifecycle> {
    prepare_existing(connection, Path::new("schema-test.sqlite"))
}

fn assert_preserved_rows(connection: &Connection) {
    assert_eq!(
        connection
            .query_row(
                "SELECT sequence,recorded_at,event_json FROM activity_events",
                [],
                |row| Ok((
                    row.get::<_, i64>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)?,
                )),
            )
            .unwrap(),
        (
            801,
            "original-time".into(),
            " { \"unknown\": true } ".into(),
        )
    );
    assert_eq!(
        connection
            .query_row("SELECT id,content FROM memories", [], |row| Ok((
                row.get::<_, i64>(0)?,
                row.get::<_, String>(1)?,
            )))
            .unwrap(),
        (97, "preserve memory".into())
    );
}

#[test]
fn upgrade_ddl_and_metadata_roll_back_together_on_authorizer_failure() {
    let mut connection = Connection::open_in_memory().unwrap();
    legacy(&connection);
    let before = structure::objects(&connection).unwrap();
    connection.authorizer(Some(|context: AuthContext<'_>| match context.action {
        AuthAction::Update {
            table_name: "schema_metadata",
            ..
        } => Authorization::Deny,
        _ => Authorization::Allow,
    }));

    assert!(prepare(&mut connection).is_err());

    assert_eq!(
        version(&connection).unwrap(),
        SchemaVersion { major: 2, minor: 3 }
    );
    assert!(validate(&connection).is_ok());
    assert_eq!(structure::objects(&connection).unwrap(), before);
    assert_preserved_rows(&connection);
}

#[test]
fn mid_transaction_failures_restore_schema_rows_and_metadata() {
    for stage in ["create", "final_validation"] {
        let mut connection = Connection::open_in_memory().unwrap();
        legacy(&connection);
        let before = structure::objects(&connection).unwrap();
        let mut checks = 0;
        connection.authorizer(Some(move |context: AuthContext<'_>| {
            let denied = match context.action {
                AuthAction::CreateTable {
                    table_name: "memory_revisions",
                    ..
                } => stage == "create",
                AuthAction::Pragma {
                    pragma_name: "quick_check",
                    ..
                } => {
                    checks += 1;
                    stage == "final_validation" && checks == 3
                }
                _ => false,
            };
            if denied {
                Authorization::Deny
            } else {
                Authorization::Allow
            }
        }));

        let error = prepare(&mut connection).unwrap_err();
        assert_eq!(
            error.to_string(),
            "schema upgrade transaction rolled back",
            "{stage}: {error:#}"
        );
        assert_eq!(
            version(&connection).unwrap(),
            SchemaVersion { major: 2, minor: 3 }
        );
        assert_eq!(structure::objects(&connection).unwrap(), before, "{stage}");
        assert_preserved_rows(&connection);
        connection.authorizer(None::<fn(AuthContext<'_>) -> Authorization>);
        assert_eq!(
            prepare(&mut connection).unwrap(),
            super::super::SchemaLifecycle::Upgraded
        );
        assert_preserved_rows(&connection);
    }
}

#[test]
fn backup_artifact_cleanup_is_observable_and_idempotent() {
    let root = tempfile::tempdir().unwrap();
    let directory = root.path().join("backup");
    std::fs::create_dir(&directory).unwrap();
    let path = directory.join("database.sqlite");
    std::fs::write(&path, b"backup").unwrap();
    let mut artifact = BackupArtifact {
        path: path.clone(),
        directory: directory.clone(),
        cleaned: false,
    };

    artifact.cleanup().unwrap();
    artifact.cleanup().unwrap();
    assert!(!path.exists());
    assert!(!directory.exists());
}

#[test]
fn competing_prepares_revalidate_after_the_write_lock() {
    let root = tempfile::tempdir().unwrap();
    let database_name = format!(
        "contended-{}.db",
        root.path().file_name().unwrap().to_string_lossy()
    );
    let path = root.path().join(&database_name);
    let anchor = Connection::open(&path).unwrap();
    anchor.execute_batch("PRAGMA journal_mode=WAL;").unwrap();
    legacy(&anchor);
    drop(anchor);

    let mut first = Connection::open(&path).unwrap();
    first
        .busy_timeout(std::time::Duration::from_secs(2))
        .unwrap();
    first.execute_batch("PRAGMA foreign_keys=ON;").unwrap();
    let entered = Arc::new(Barrier::new(2));
    let release = Arc::new(Barrier::new(2));
    let entered_for_authorizer = entered.clone();
    let release_for_authorizer = release.clone();
    let mut paused = true;
    first.authorizer(Some(move |context: AuthContext<'_>| {
        if paused {
            if let AuthAction::Pragma {
                pragma_name: "quick_check",
                ..
            } = context.action
            {
                paused = false;
                entered_for_authorizer.wait();
                release_for_authorizer.wait();
            }
        }
        Authorization::Allow
    }));
    let mut second = Connection::open(&path).unwrap();
    second
        .busy_timeout(std::time::Duration::from_secs(2))
        .unwrap();
    second.execute_batch("PRAGMA foreign_keys=ON;").unwrap();

    let (first_result, second_result) = std::thread::scope(|scope| {
        let first_path = &path;
        let first_handle = scope.spawn(move || prepare_existing(&mut first, first_path));
        entered.wait();
        let second_result = prepare_existing(&mut second, &path);
        release.wait();
        (first_handle.join().unwrap(), second_result)
    });
    let results = [first_result.unwrap(), second_result.unwrap()];

    assert_eq!(
        results
            .iter()
            .filter(|result| **result == super::super::SchemaLifecycle::Upgraded)
            .count(),
        1
    );
    assert_eq!(
        results
            .iter()
            .filter(|result| **result == super::super::SchemaLifecycle::Opened)
            .count(),
        1
    );
    let connection = Connection::open(&path).unwrap();
    assert_eq!(
        version(&connection).unwrap(),
        SchemaVersion { major: 2, minor: 4 }
    );
    let backup_suffix = format!("-{database_name}");
    let leftovers = std::fs::read_dir(std::env::temp_dir())
        .unwrap()
        .filter_map(|entry| entry.ok())
        .map(|entry| entry.path())
        .filter(|path| {
            path.file_name()
                .and_then(|name| name.to_str())
                .is_some_and(|name| {
                    name.starts_with("memocap-schema-backup-") && name.ends_with(&backup_suffix)
                })
        })
        .collect::<HashSet<_>>();
    assert!(
        leftovers.is_empty(),
        "backup artifacts left behind: {leftovers:?}"
    );
}

#[test]
fn writes_committed_after_snapshot_are_preserved_by_locked_upgrade() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("snapshot-race.db");
    let anchor = Connection::open(&path).unwrap();
    anchor.execute_batch("PRAGMA journal_mode=WAL;").unwrap();
    legacy(&anchor);
    drop(anchor);

    let mut migrating = Connection::open(&path).unwrap();
    migrating
        .busy_timeout(std::time::Duration::from_secs(2))
        .unwrap();
    migrating.execute_batch("PRAGMA foreign_keys=ON;").unwrap();
    let snapshot_started = Arc::new(Barrier::new(2));
    let release_snapshot = Arc::new(Barrier::new(2));
    let started = snapshot_started.clone();
    let release = release_snapshot.clone();
    let mut paused = true;
    migrating.authorizer(Some(move |context: AuthContext<'_>| {
        if paused {
            if let AuthAction::Pragma {
                pragma_name: "quick_check",
                ..
            } = context.action
            {
                paused = false;
                started.wait();
                release.wait();
            }
        }
        Authorization::Allow
    }));

    let writer = Connection::open(&path).unwrap();
    writer
        .busy_timeout(std::time::Duration::from_secs(2))
        .unwrap();
    writer.execute_batch("PRAGMA foreign_keys=ON;").unwrap();
    let migration = std::thread::scope(|scope| {
        let handle = scope.spawn(move || prepare(&mut migrating));
        snapshot_started.wait();
        let written = writer.execute(
            "INSERT INTO memories(id,content,created_at,updated_at) VALUES(98,'committed after snapshot','after','after')",
            [],
        );
        release_snapshot.wait();
        written.unwrap();
        handle.join().unwrap()
    });

    assert_eq!(migration.unwrap(), super::super::SchemaLifecycle::Upgraded);
    let connection = Connection::open(&path).unwrap();
    assert_eq!(
        version(&connection).unwrap(),
        SchemaVersion { major: 2, minor: 4 }
    );
    assert_eq!(
        connection
            .query_row("SELECT content FROM memories WHERE id=98", [], |row| row
                .get::<_, String>(
                0
            ))
            .unwrap(),
        "committed after snapshot"
    );
    assert_eq!(
        connection
            .query_row(
                "SELECT state FROM memory_revisions WHERE memory_id=98 AND revision=1",
                [],
                |row| row.get::<_, String>(0),
            )
            .unwrap(),
        "active"
    );
}

#[test]
fn backup_is_exact_snapshot_during_wal_race() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("backup-snapshot.db");
    let anchor = Connection::open(&path).unwrap();
    anchor
        .execute_batch("PRAGMA journal_mode=WAL; PRAGMA wal_autocheckpoint=0;")
        .unwrap();
    legacy(&anchor);
    let wal = path.with_file_name("backup-snapshot.db-wal");
    assert!(std::fs::metadata(wal).unwrap().len() > 32);

    let mut migrating = Connection::open(&path).unwrap();
    migrating
        .busy_timeout(std::time::Duration::from_secs(2))
        .unwrap();
    let snapshot = migrating.transaction().unwrap();
    assert_eq!(
        version(&snapshot).unwrap(),
        SchemaVersion { major: 2, minor: 3 }
    );

    let writer = Connection::open(&path).unwrap();
    writer
        .execute(
            "INSERT INTO memories(id,content,created_at,updated_at)
             VALUES(98,'committed after snapshot','after','after')",
            [],
        )
        .unwrap();

    let mut artifact = backup_for_upgrade(&snapshot, &path).unwrap();
    let backup =
        Connection::open_with_flags(&artifact.path, OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
    assert_eq!(
        version(&backup).unwrap(),
        SchemaVersion { major: 2, minor: 3 }
    );
    assert_preserved_rows(&backup);
    assert!(
        backup
            .query_row("SELECT 1 FROM memories WHERE id=98", [], |row| row
                .get::<_, i64>(0))
            .is_err(),
        "backup included a commit newer than the validated snapshot"
    );
    drop(backup);
    drop(snapshot);
    artifact.cleanup().unwrap();
}

#[test]
fn interrupted_fresh_creation_rolls_back_all_objects() {
    let mut connection = Connection::open_in_memory().unwrap();
    let before = structure::objects(&connection).unwrap();
    connection.authorizer(Some(|context: AuthContext<'_>| match context.action {
        AuthAction::CreateTable {
            table_name: "memory_revisions",
            ..
        } => Authorization::Deny,
        _ => Authorization::Allow,
    }));

    assert!(open_prepared(&mut connection).is_err());
    assert_eq!(structure::objects(&connection).unwrap(), before);
}
