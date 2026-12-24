use memocap::activity::{
    self, workbench, ActivityContext, ActivityDetail, ActivityEvent, ActivityStore, RecallActivity,
    RecallStatus,
};
use memocap::scope::OperationId;

fn event(seed: &str, detail: ActivityDetail) -> ActivityEvent {
    ActivityEvent {
        operation_id: OperationId::from_request_fingerprint(seed),
        related_operation_id: None,
        started_at: chrono::Utc::now().to_rfc3339(),
        elapsed_ms: 0,
        context: ActivityContext {
            actor: "Bearer top-secret".into(),
            ..Default::default()
        },
        detail,
        receipt: None,
    }
}

#[test]
fn list_is_redacted_and_revision_is_stable() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("db");
    let mut store = ActivityStore::open(&path).unwrap();
    store
        .record(&event(
            "read",
            ActivityDetail::Recall(RecallActivity {
                status: RecallStatus::Ok,
                searched_placements: vec!["universal".parse().unwrap()],
                query_terms: vec!["password=secret".into()],
                matched_ids: vec![1, 2],
                returned_ids: vec![1],
            }),
        ))
        .unwrap();
    let result = workbench::list(&store, &workbench::WorkbenchQuery::default()).unwrap();
    assert_eq!(result.items.len(), 1);
    assert_eq!(result.items[0].status, "ok");
    assert_eq!(
        result.snapshot.revision,
        workbench::list(&store, &result.snapshot.filters)
            .unwrap()
            .snapshot
            .revision
    );
    assert!(!to_value(&result).unwrap().to_string().contains("secret"));
    let detail = workbench::show(
        &store,
        &result.items[0].operation_id,
        &WorkbenchQuery {
            phase: Some("recall".into()),
            ..result.snapshot.filters.clone()
        },
    )
    .unwrap();
    let detail = to_value(detail).unwrap();
    assert_eq!(detail[0]["context"]["actor"], "[redacted]");
    assert_eq!(
        detail[0]["detail"],
        json!({"phase":"recall","metadata":{"status":"ok","searched_placements":["universal"],"query_terms":[],"matched_ids":["1","2"],"returned_ids":["1"]}})
    );
}

#[test]
fn analytics_drilldown_rejects_changed_snapshot_and_cleanup_is_single_use() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("db");
    let mut store = ActivityStore::open(&path).unwrap();
    store
        .record(&event(
            "empty",
            ActivityDetail::Recall(RecallActivity {
                status: RecallStatus::Empty,
                searched_placements: vec![],
                query_terms: vec![],
                matched_ids: vec![],
                returned_ids: vec![],
            }),
        ))
        .unwrap();
    let query = workbench::WorkbenchQuery::default();
    let analytics = workbench::analytics(&store, &query).unwrap();
    assert_eq!(analytics.aggregate.metrics["recall_empty"].numerator, 1);
    let pinned = ActivityStore::open_readonly(&path).unwrap();
    Connection::open(&path)
        .unwrap()
        .execute_batch(
            "UPDATE activity_events SET event_json=json_set(event_json,'$.elapsed_ms',80)",
        )
        .unwrap();
    let snap = &analytics.snapshot;
    assert!(workbench::drilldown(
        &pinned,
        &snap.filters,
        "recall_empty",
        "numerator",
        &snap.revision
    )
    .is_ok());
    drop(pinned);
    let current = ActivityStore::open_readonly(&path).unwrap();
    let err = workbench::drilldown(
        &current,
        &snap.filters,
        "recall_empty",
        "numerator",
        &snap.revision,
    )
    .unwrap_err();
    let workbench::DrilldownError::SnapshotChanged(changed) = err else {
        panic!("expected changed snapshot")
    };
    assert_ne!(changed.revision, snap.revision);
    assert_eq!(
        changed.revision,
        workbench::analytics(&current, &snap.filters)
            .unwrap()
            .snapshot
            .revision
    );
    drop(current);
    let registry = workbench::CleanupRegistry::new();
    let from = "2000-01-01T00:00:00Z";
    let to = "2999-01-01T00:00:00Z";
    let preview = workbench::preview_cleanup(&store, &registry, "page", from, to).unwrap();
    let deleted = workbench::confirm_cleanup(
        &store,
        &registry,
        "page",
        &preview.preview_id,
        from,
        to,
        true,
    )
    .unwrap();
    assert_eq!(deleted.deleted, 1);
    assert_eq!(
        workbench::analytics(&store, &query)
            .unwrap()
            .aggregate
            .metrics["recall_empty"]
            .value,
        None
    );
    assert!(workbench::confirm_cleanup(
        &store,
        &registry,
        "page",
        &preview.preview_id,
        from,
        to,
        true
    )
    .is_err());
    assert!(activity::ActivityStore::open_readonly(&path)
        .unwrap()
        .list(&Default::default())
        .unwrap()
        .is_empty());
}

#[test]
fn cleanup_preview_is_page_scoped_expiring_and_rejects_mutated_rows() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("db");
    let mut store = ActivityStore::open(&path).unwrap();
    store
        .record(&event(
            "one",
            ActivityDetail::Recall(RecallActivity {
                status: RecallStatus::Failed,
                searched_placements: vec![],
                query_terms: vec![],
                matched_ids: vec![],
                returned_ids: vec![],
            }),
        ))
        .unwrap();
    let now = std::sync::Arc::new(std::sync::Mutex::new(1_000_000_i64));
    let clock = now.clone();
    let registry = workbench::CleanupRegistry::with_clock(move || *clock.lock().unwrap());
    let preview = workbench::preview_cleanup(
        &store,
        &registry,
        "page-a",
        "2000-01-01T00:00:00Z",
        "2999-01-01T00:00:00Z",
    )
    .unwrap();
    assert!(workbench::confirm_cleanup(
        &store,
        &registry,
        "page-b",
        &preview.preview_id,
        "2000-01-01T00:00:00Z",
        "2999-01-01T00:00:00Z",
        true
    )
    .is_err());
    let preview = preview_cleanup(&store, &registry, "page-a", FROM, TO).unwrap();
    let canceled = preview_cleanup(&store, &registry, "page-b", FROM, TO).unwrap();
    let before = image(&path);
    *now.lock().unwrap() += 300_000;
    assert!(matches!(
        registry.cancel("page-b", &canceled.preview_id),
        Err(ActivityError::Conflict)
    ));
    assert!(matches!(
        workbench::confirm_cleanup(
            &store,
            &registry,
            "page-a",
            &preview.preview_id,
            "2000-01-01T00:00:00Z",
            "2999-01-01T00:00:00Z",
            true
        ),
        Err(ActivityError::Conflict)
    ));
    assert_eq!(image(&path), before);
    let preview = workbench::preview_cleanup(
        &store,
        &registry,
        "page-a",
        "2000-01-01T00:00:00Z",
        "2999-01-01T00:00:00Z",
    )
    .unwrap();
    rusqlite::Connection::open(&path)
        .unwrap()
        .execute(
            "UPDATE activity_events SET event_json=json_set(event_json,'$.elapsed_ms',42)",
            [],
        )
        .unwrap();
    let changed = image(&path);
    assert!(matches!(
        workbench::confirm_cleanup(
            &store,
            &registry,
            "page-a",
            &preview.preview_id,
            "2000-01-01T00:00:00Z",
            "2999-01-01T00:00:00Z",
            true
        ),
        Err(ActivityError::Conflict)
    ));
    assert_eq!(image(&path), changed);
    assert_eq!(
        rusqlite::Connection::open(&path)
            .unwrap()
            .query_row("SELECT count(*) FROM activity_events", [], |r| r
                .get::<_, i64>(0))
            .unwrap(),
        1
    );
}

#[test]
fn corrupt_historic_row_is_an_explicit_error() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("db");
    let store = ActivityStore::open(&path).unwrap();
    rusqlite::Connection::open(&path)
        .unwrap()
        .execute(
            "INSERT INTO activity_events(sequence,operation_id,phase,category,started_at_ms,recorded_at,event_json) VALUES (1,'operation:bad','recall','read',946684800000,'2000-01-01T00:00:00Z','{}')",
            [],
        )
        .unwrap();
    let error = workbench::list(
        &store,
        &workbench::WorkbenchQuery {
            as_of: Some("2000-01-02T00:00:00Z".into()),
            ..Default::default()
        },
    )
    .unwrap_err();
    assert!(matches!(error, activity::ActivityError::Corrupt(_)));
}

#[test]
fn concurrent_confirmation_has_one_effect() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("db");
    let mut store = ActivityStore::open(&path).unwrap();
    store
        .record(&event(
            "concurrent",
            ActivityDetail::Recall(RecallActivity {
                status: RecallStatus::Empty,
                searched_placements: vec![],
                query_terms: vec![],
                matched_ids: vec![],
                returned_ids: vec![],
            }),
        ))
        .unwrap();
    let registry = workbench::CleanupRegistry::new();
    let preview = workbench::preview_cleanup(
        &store,
        &registry,
        "page",
        "2000-01-01T00:00:00Z",
        "2999-01-01T00:00:00Z",
    )
    .unwrap();
    let registry_a = registry.clone();
    let registry_b = registry.clone();
    let path_a = path.clone();
    let path_b = path.clone();
    let id = preview.preview_id.clone();
    let barrier = std::sync::Arc::new(std::sync::Barrier::new(2));
    let a_barrier = barrier.clone();
    let b_barrier = barrier.clone();
    let a = std::thread::spawn(move || {
        a_barrier.wait();
        let store = ActivityStore::open_readonly(&path_a).unwrap();
        workbench::confirm_cleanup(
            &store,
            &registry_a,
            "page",
            &id,
            "2000-01-01T00:00:00Z",
            "2999-01-01T00:00:00Z",
            true,
        )
    });
    let id_b = preview.preview_id;
    let b = std::thread::spawn(move || {
        b_barrier.wait();
        let store = ActivityStore::open_readonly(&path_b).unwrap();
        workbench::confirm_cleanup(
            &store,
            &registry_b,
            "page",
            &id_b,
            "2000-01-01T00:00:00Z",
            "2999-01-01T00:00:00Z",
            true,
        )
    });
    let results = [a.join().unwrap(), b.join().unwrap()];
    assert_eq!(
        results
            .iter()
            .filter(|x| matches!(x, Err(ActivityError::Conflict)))
            .count(),
        1
    );
    assert_eq!(results.iter().filter(|result| result.is_ok()).count(), 1);
    assert_eq!(
        rusqlite::Connection::open(&path)
            .unwrap()
            .query_row("SELECT count(*) FROM activity_events", [], |r| r
                .get::<_, i64>(0))
            .unwrap(),
        0
    );
}

use activity::{
    ActivityError, ReceiptDetails, RecordOutcome, WriteAction, WriteActivity, WriteStatus,
};
use rusqlite::Connection;
use serde_json::{json, to_value};
use std::{collections::BTreeMap, fs, path::Path};
use workbench::{confirm_cleanup, preview_cleanup, CleanupRegistry, WorkbenchQuery};
const FROM: &str = "2000-01-01T00:00:00Z";
const TO: &str = "2999-01-01T00:00:00Z";
const BIG: i64 = 9007199254740993;
fn recall(seed: &str, status: RecallStatus, ids: Vec<i64>) -> ActivityEvent {
    event(
        seed,
        ActivityDetail::Recall(RecallActivity {
            status,
            searched_placements: vec![],
            query_terms: vec![],
            matched_ids: ids.clone(),
            returned_ids: ids,
        }),
    )
}
fn fixture() -> (tempfile::TempDir, ActivityStore) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("db");
    let mut store = ActivityStore::open(&path).unwrap();
    store
        .record(&recall("target", RecallStatus::Empty, vec![]))
        .unwrap();
    Connection::open(&path).unwrap().execute_batch("INSERT INTO memories(content,created_at,updated_at) VALUES('seed','a','b'); INSERT INTO operation_ledger VALUES('op','repo','fp','change','{}','now'); CREATE TABLE extra(x); INSERT INTO extra VALUES(x'0001');").unwrap();
    (dir, store)
}
type Image = BTreeMap<String, Vec<Vec<rusqlite::types::Value>>>;
fn image(path: &Path) -> Image {
    let db = Connection::open_with_flags(path, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
    db.execute_batch("BEGIN").unwrap();
    let mut names = db
        .prepare("SELECT name FROM sqlite_schema WHERE type='table' UNION SELECT 'sqlite_schema'")
        .unwrap();
    names
        .query_map([], |r| r.get::<_, String>(0))
        .unwrap()
        .map(|name| {
            let name = name.unwrap();
            let table = name.replace('"', "\"\"");
            let n = db
                .prepare(&format!("SELECT * FROM \"{table}\" "))
                .unwrap()
                .column_count();
            let order = (1..=n).map(|x| x.to_string()).collect::<Vec<_>>().join(",");
            let mut q = db
                .prepare(&format!("SELECT * FROM \"{table}\" ORDER BY {order}"))
                .unwrap();
            let data = q
                .query_map([], |r| {
                    (0..n)
                        .map(|i| r.get(i))
                        .collect::<rusqlite::Result<Vec<_>>>()
                })
                .unwrap()
                .collect::<rusqlite::Result<_>>()
                .unwrap();
            (name, data)
        })
        .collect()
}
fn token(s: &ActivityStore, r: &CleanupRegistry, page: &str) -> String {
    preview_cleanup(s, r, page, FROM, TO).unwrap().preview_id
}
fn confirm(
    s: &ActivityStore,
    r: &CleanupRegistry,
    id: &str,
) -> activity::Result<workbench::CleanupResult> {
    confirm_cleanup(s, r, "owner", id, FROM, TO, true)
}
#[test]
fn identical_rows_in_replacement_file_have_no_authority() {
    let (dir, s) = fixture();
    let p = s.path().to_owned();
    drop(s);
    let r = CleanupRegistry::new();
    let id = token(&ActivityStore::open_readonly(&p).unwrap(), &r, "owner");
    let old = dir.path().join("old");
    fs::rename(&p, &old).unwrap();
    fs::copy(&old, &p).unwrap();
    let before = image(&old);
    assert_eq!(image(&p), before);
    let result = confirm(&ActivityStore::open_readonly(&p).unwrap(), &r, &id);
    assert_eq!(image(&p), before);
    assert_eq!(image(&old), before);
    assert!(matches!(result, Err(ActivityError::Conflict)));
}
#[test]
fn dependencies_added_after_preview_cannot_change_other_tables() {
    for sql in ["CREATE TABLE child(k REFERENCES AcTiViTy_EvEnTs(sequence) ON DELETE CASCADE);INSERT INTO child VALUES(1)","CREATE TABLE child(k REFERENCES activity_events(sequence) ON DELETE CASCADE);INSERT INTO child VALUES(1)","CREATE TRIGGER wipe AFTER DELETE ON ACTIVITY_EVENTS BEGIN DELETE FROM extra; END", "CREATE VIEW dependent AS SELECT * FROM ACTIVITY_EVENTS", "UPDATE schema_metadata SET minor=99"]{
 let (_dir,s)=fixture();let r=CleanupRegistry::new();let id=token(&s,&r,"owner");
 Connection::open(s.path()).unwrap().execute_batch(sql).unwrap();let before=image(s.path());let result=confirm(&s,&r,&id);
 assert_eq!(image(s.path()),before,"{sql}");assert!(result.is_err(),"{sql}");
 }
}

#[test]
fn wrong_page_confirm_and_cancel_leave_owner_authorized() {
    for cancel in [true, false] {
        let (_dir, s) = fixture();
        let r = CleanupRegistry::new();
        let id = token(&s, &r, "owner");
        let other = token(&s, &r, "other");
        let before = image(s.path());
        if cancel {
            assert!(matches!(
                r.cancel("other", &id),
                Err(ActivityError::Conflict)
            ));
        } else {
            assert!(matches!(
                confirm_cleanup(&s, &r, "other", &id, FROM, TO, true),
                Err(ActivityError::Conflict)
            ));
        }
        r.cancel("other", &other).unwrap();
        assert_eq!(image(s.path()), before);
        assert_eq!(confirm(&s, &r, &id).unwrap().deleted, 1);
    }
}
#[test]
fn replacement_and_cancellation_revoke_unique_ids() {
    let (_dir, s) = fixture();
    let r = CleanupRegistry::new();
    let before = image(s.path());
    let ids = (0..64).map(|_| token(&s, &r, "owner")).collect::<Vec<_>>();
    assert_eq!(
        ids.iter().collect::<std::collections::HashSet<_>>().len(),
        64
    );
    assert!(matches!(
        confirm(&s, &r, &ids[62]),
        Err(ActivityError::Conflict)
    ));
    r.cancel("owner", &ids[63]).unwrap();
    assert!(matches!(
        confirm(&s, &r, &ids[63]),
        Err(ActivityError::Conflict)
    ));
    assert_eq!(image(s.path()), before);
}
#[test]
fn capacity_refuses_new_page_until_expiry() {
    use std::sync::{
        atomic::{AtomicI64, Ordering},
        Arc,
    };
    let now = Arc::new(AtomicI64::new(0));
    let clock = now.clone();
    let r = CleanupRegistry::with_clock(move || clock.load(Ordering::SeqCst));
    let (_dir, s) = fixture();
    for i in 0..32 {
        token(&s, &r, &i.to_string());
    }
    token(&s, &r, "0");
    assert!(matches!(
        preview_cleanup(&s, &r, "owner", FROM, TO),
        Err(ActivityError::Busy)
    ));
    now.store(300000, Ordering::SeqCst);
    let id = token(&s, &r, "owner");
    assert_eq!(confirm(&s, &r, &id).unwrap().deleted, 1);
}
#[test]
fn expires_while_acquiring_immediate_transaction() {
    let (_dir, s) = fixture();
    let path = s.path().to_owned();
    let before = image(&path);
    let r = CleanupRegistry::with_clock(move || {
        let c = Connection::open(&path).unwrap();
        c.busy_timeout(std::time::Duration::ZERO).unwrap();
        if c.execute_batch("BEGIN IMMEDIATE").is_err() {
            300000
        } else {
            0
        }
    });
    let id = token(&s, &r, "owner");
    assert!(matches!(confirm(&s, &r, &id), Err(ActivityError::Conflict)));
    assert_eq!(image(s.path()), before);
}

#[test]
fn busy_begin_and_blocked_commit_leave_entire_database_unchanged() {
    for lock in ["BEGIN IMMEDIATE", "BEGIN; SELECT * FROM activity_events"] {
        let (_dir, s) = fixture();
        let path = s.path().to_owned();
        drop(s);
        let c = Connection::open(&path).unwrap();
        c.execute_batch("PRAGMA journal_mode=DELETE").unwrap();
        let s = ActivityStore::open_readonly(&path).unwrap();
        let r = CleanupRegistry::new();
        let id = token(&s, &r, "owner");
        let before = image(&path);
        c.execute_batch(lock).unwrap();
        assert!(matches!(confirm(&s, &r, &id), Err(ActivityError::Busy)));
        c.execute_batch("ROLLBACK").unwrap();
        assert_eq!(image(&path), before);
        assert!(matches!(confirm(&s, &r, &id), Err(ActivityError::Conflict)));
    }
}

#[test]
fn rollback_journal_cleanup_succeeds_with_the_preview_snapshot_open() {
    let (_dir, store) = fixture();
    let path = store.path().to_owned();
    drop(store);

    let connection = Connection::open(&path).unwrap();
    connection
        .execute_batch("PRAGMA journal_mode=DELETE")
        .unwrap();
    drop(connection);

    let store = ActivityStore::open_readonly(&path).unwrap();
    let registry = CleanupRegistry::new();
    let preview = preview_cleanup(&store, &registry, "owner", FROM, TO).unwrap();
    let result = confirm(&store, &registry, &preview.preview_id).unwrap();

    assert_eq!(result.deleted, 1);
    assert_eq!(result.readback_count, Some(0));
    assert_eq!(image(&path)["activity_events"].len(), 0);
}

#[test]
fn explicit_range_and_database_are_required() {
    let (_a, s) = fixture();
    let (_b, other) = fixture();
    let before = image(s.path());
    let second = image(other.path());
    let r = CleanupRegistry::new();
    assert!(matches!(
        confirm_cleanup(&s, &r, "owner", &token(&s, &r, "owner"), FROM, TO, false),
        Err(ActivityError::InvalidInput(_))
    ));
    assert!(matches!(
        confirm_cleanup(
            &s,
            &r,
            "owner",
            &token(&s, &r, "owner"),
            "2001-01-01T00:00:00Z",
            TO,
            true
        ),
        Err(ActivityError::Conflict)
    ));
    assert!(matches!(
        confirm(&other, &r, &token(&s, &r, "owner")),
        Err(ActivityError::Conflict)
    ));
    assert_eq!(image(s.path()), before);
    assert_eq!(image(other.path()), second);
}
#[test]
fn physical_selection_visible_impact_and_total_readback() {
    let (_dir, mut s) = fixture();
    for seed in ["expired", "hit", "outside"] {
        let mut e = recall(seed, RecallStatus::Ok, vec![1]);
        if seed == "outside" {
            e.started_at = TO.into();
        }
        s.record(&e).unwrap();
    }
    let db = Connection::open(s.path()).unwrap();
    db.execute_batch("UPDATE activity_events SET started_at_ms=946684800000,event_json=json_set(event_json,'$.started_at','2000-01-01T00:00:00Z') WHERE sequence=2").unwrap();
    let r = CleanupRegistry::new();
    let p = preview_cleanup(&s, &r, "owner", FROM, TO).unwrap();
    let mut expected = image(s.path());
    expected
        .get_mut("activity_events")
        .unwrap()
        .retain(|row| row[0] == rusqlite::types::Value::Integer(4));
    let result = confirm(&s, &r, &p.preview_id).unwrap();
    assert_eq!(image(s.path()), expected);
    assert_eq!(
        (
            p.count,
            p.visible_count,
            result.deleted,
            result.readback_count,
            result.readback_unknown
        ),
        (3, 2, 3, Some(1), false)
    );
    let wire = to_value(p).unwrap();
    assert_eq!(wire["remaining"], 1);
    assert_eq!(
        wire["aggregate_before"]["metrics"]["recall_empty"]["value"],
        1.0 / 3.0
    );
    assert_eq!(
        wire["aggregate_after"]["metrics"]["recall_empty"]["value"],
        0.0
    );
}

fn sample() -> (tempfile::TempDir, ActivityStore, WorkbenchQuery) {
    let dir = tempfile::tempdir().unwrap();
    let mut s = ActivityStore::open(&dir.path().join("db")).unwrap();
    for (name, status, flag, ms) in [
        ("hit", RecallStatus::Ok, Some(false), 12),
        ("missing", RecallStatus::Ok, None, 0),
        ("empty", RecallStatus::Empty, Some(true), 5),
        ("failed", RecallStatus::Failed, None, 900),
        ("edge", RecallStatus::Skipped, None, 99),
    ] {
        let mut e = recall(
            name,
            status,
            if status == RecallStatus::Ok {
                vec![BIG]
            } else {
                vec![]
            },
        );
        e.started_at = match name {
            "hit" => "2099-12-31T23:59:59.999Z",
            "edge" => "2100-01-01T00:00:00.001Z",
            _ => "2100-01-01T00:00:00Z",
        }
        .into();
        e.elapsed_ms = ms;
        e.receipt = flag.map(|truncated| ReceiptDetails {
            truncated,
            ..Default::default()
        });
        assert_eq!(s.record(&e).unwrap(), RecordOutcome::Recorded);
        assert_eq!(s.record(&e).unwrap(), RecordOutcome::Duplicate);
    }
    (
        dir,
        s,
        WorkbenchQuery {
            from: Some("2100-01-01T07:59:59.999+08:00".into()),
            to: Some("2100-01-01T00:00:00.001Z".into()),
            as_of: Some("2100-01-01T00:00:01Z".into()),
            ..Default::default()
        },
    )
}
#[test]
fn retained_recall_exact_populations_and_nearest_rank() {
    let (_dir, s, q) = sample();
    let a = workbench::analytics(&s, &q).unwrap();
    assert_eq!(a.aggregate.metrics["recall_success"].numerator, 3);
    assert_eq!(a.aggregate.metrics["recall_failed"].numerator, 1);
    let j = to_value(a).unwrap();
    assert_eq!(j["metrics"]["recall_empty"]["value"], 1.0 / 3.0);
    assert_eq!(
        j["metrics"]["recall_truncated"],
        json!({"numerator":1,"denominator":2,"eligible_count":3,"unknown_count":1,"value":0.5,"coverage":2.0/3.0})
    );
    assert_eq!(
        j["latency"]["recall"],
        json!({"n":3,"p50_ms":5,"p95_ms":12})
    );
    assert_eq!(
        j["per_category"]["read"],
        json!({"count":4,"min_ms":4102444799999_i64,"max_ms":4102444800000_i64})
    );
    assert_eq!(j["snapshot"]["from"], "2099-12-31T23:59:59.999Z");
}
#[test]
fn drilldown_roles_match_exact_operations() {
    let (_dir, s, q) = sample();
    let a = workbench::analytics(&s, &q).unwrap();
    let rev = &a.snapshot.revision;
    for (metric, role, names) in [
        (
            "recall_empty",
            "denominator",
            vec!["empty", "missing", "hit"],
        ),
        ("recall_empty", "numerator", vec!["empty"]),
        ("recall_empty", "unknown", vec![]),
        ("recall_truncated", "unknown", vec!["missing"]),
        ("recall_truncated", "denominator", vec!["empty", "hit"]),
        ("recall_truncated", "numerator", vec!["empty"]),
        ("recall_failed", "numerator", vec!["failed"]),
    ] {
        let d = workbench::drilldown(&s, &q, metric, role, rev).unwrap();
        assert_eq!(
            d.items
                .iter()
                .map(|x| x.operation_id.clone())
                .collect::<Vec<_>>(),
            names
                .iter()
                .map(|n| OperationId::from_request_fingerprint(n).to_string())
                .collect::<Vec<_>>()
        );
    }
}
#[test]
fn invalid_roles_metrics_and_missing_phase_do_not_widen_queries() {
    let (_dir, s, mut q) = sample();
    let rev = workbench::analytics(&s, &q).unwrap().snapshot.revision;
    for (m, role) in [("bad", "numerator"), ("recall_empty", "bad")] {
        assert!(workbench::drilldown(&s, &q, m, role, &rev).is_err());
    }
    assert!(workbench::show(&s, "op", &q).is_err());
    q.metric = Some("bad".into());
    assert!(workbench::list(&s, &q).is_err());
    q.metric = Some("recall_empty".into());
    assert_eq!(workbench::list(&s, &q).unwrap().total, 1);
}
#[test]
fn inconsistent_pairs_are_unknown_and_skips_are_separate() {
    let (_dir, mut s, mut q) = sample();
    q.to = None;
    let mut e = recall("contradiction", RecallStatus::Empty, vec![1]);
    e.started_at = "2100-01-01T00:00:00Z".into();
    s.record(&e).unwrap();
    let a = workbench::analytics(&s, &q).unwrap();
    let m = &a.aggregate.metrics["recall_empty"];
    assert_eq!((m.numerator, m.denominator, m.unknown_count), (1, 3, 1));
    assert_eq!(a.aggregate.metrics["recall_skipped"].numerator, 1);
    let d = workbench::drilldown(&s, &q, "recall_empty", "unknown", &a.snapshot.revision).unwrap();
    assert_eq!(d.items.len(), 1);
    assert_eq!(d.items[0].operation_id, e.operation_id.to_string());
}
#[test]
fn write_status_counts_operations_not_ids_and_never_expires() {
    let (_dir, mut s) = fixture();
    let statuses = [
        WriteStatus::Inserted,
        WriteStatus::Updated,
        WriteStatus::Deleted,
        WriteStatus::Rejected,
        WriteStatus::Failed,
        WriteStatus::OutcomeUnknown,
    ];
    for (i, status) in statuses.into_iter().enumerate() {
        let mut e = event(
            &format!("w{i}"),
            ActivityDetail::Write(WriteActivity {
                action: WriteAction::Remember,
                status,
                memory_ids: vec![1, BIG],
                placements: vec![],
            }),
        );
        e.started_at = FROM.into();
        e.elapsed_ms = [0, 0, 42, 90, 91, 92][i];
        s.record(&e).unwrap();
    }
    let j = to_value(workbench::analytics(&s, &Default::default()).unwrap()).unwrap();
    assert_eq!(
        j["per_phase"]["write"],
        json!({"inserted":1,"updated":1,"deleted":1,"failed":1,"rejected":1,"outcome_unknown":1})
    );
    assert_eq!(j["latency"]["write"], json!({"n":3,"p50_ms":0,"p95_ms":42}));
}
#[test]
fn malformed_receipt_cannot_hide_behind_filters() {
    let (_dir, s) = fixture();
    Connection::open(s.path())
        .unwrap()
        .execute_batch(
            "UPDATE activity_events SET event_json=json_set(event_json,'$.receipt',json('{}'))",
        )
        .unwrap();
    for q in [
        WorkbenchQuery {
            status: Some("failed".into()),
            ..Default::default()
        },
        WorkbenchQuery {
            repository: Some("absent".into()),
            ..Default::default()
        },
        WorkbenchQuery {
            metric: Some("recall_empty".into()),
            ..Default::default()
        },
    ] {
        assert!(matches!(
            workbench::analytics(&s, &q),
            Err(ActivityError::Corrupt(_))
        ));
    }
    assert!(matches!(
        preview_cleanup(&s, &CleanupRegistry::new(), "a", FROM, TO),
        Err(ActivityError::Corrupt(_))
    ));
}
#[test]
fn invalid_enum_never_echoes_input() {
    let (_dir, s) = fixture();
    Connection::open(s.path()).unwrap().execute_batch("UPDATE activity_events SET event_json=json_set(event_json,'$.detail.metadata.status','Bearer synthetic-marker')").unwrap();
    let err = workbench::list(&s, &Default::default()).unwrap_err();
    assert!(matches!(err, ActivityError::Corrupt(_)));
    assert!(!format!("{err} {err:?}").contains("synthetic-marker"));
}
#[test]
fn nested_identity_strings_are_web_only() {
    let (_dir, mut s) = fixture();
    let reference = json!({"id":BIG,"placement":"universal","content_hash":"a".repeat(64)});
    let detail=serde_json::from_value(json!({"phase":"injection_prepared","metadata":{"status":"ok","injected_ids":[BIG],"cache_hit":false,"references":[{"id":BIG,"placement":"universal","completeness":"full","content_hash":"a".repeat(64),"read":{"tool":"memocap_read","arguments":reference}}],"discovery":{"kind":"library"},"truncated":false}})).unwrap();
    let e = event("target", detail);
    s.record(&e).unwrap();
    Connection::open(s.path())
        .unwrap()
        .execute(
            "UPDATE activity_events SET sequence=?1 WHERE sequence=2",
            [BIG],
        )
        .unwrap();
    let mut q = WorkbenchQuery {
        operation_id: Some(e.operation_id.to_string()),
        ..Default::default()
    };
    let list = workbench::list(&s, &q).unwrap();
    assert_eq!(list.total, 2);
    assert_eq!(
        to_value(list).unwrap()["items"][0]["sequence"],
        BIG.to_string()
    );
    q.phase = Some("injection_prepared".into());
    let web = to_value(workbench::show(&s, &e.operation_id.to_string(), &q).unwrap()).unwrap();
    for key in [
        "/0/event_id",
        "/0/detail/metadata/injected_ids/0",
        "/0/detail/metadata/references/0/id",
        "/0/detail/metadata/references/0/read/arguments/id",
    ] {
        assert_eq!(web.pointer(key).unwrap(), &json!(BIG.to_string()));
    }
    assert_eq!(
        to_value(s.show(&e.operation_id).unwrap()).unwrap()[1]["event_id"],
        BIG
    );
}
