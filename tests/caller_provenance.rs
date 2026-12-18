#[path = "support/observable.rs"]
mod support;
use serde_json::{json, Value};

const CALLER: &str =
    r#"{"actor":"plugin","session_id":"session-typed","message_id":"message-typed"}"#;

#[test]
fn cli_caller_survives_core_commit_and_activity_failure_without_replay() {
    let f = support::Fixture::new();
    let inserted = f.json(
        &[
            "remember",
            "--repo",
            f.b.to_str().unwrap(),
            "--caller-json",
            CALLER,
            "--json",
            "--",
            "literal --caller-json",
        ],
        true,
    );
    assert_eq!(
        inserted["caller"],
        serde_json::from_str::<Value>(CALLER).unwrap()
    );
    let activity = f.json(
        &[
            "activity",
            "list",
            "--writes",
            "--session",
            "session-typed",
            "--json",
        ],
        true,
    );
    let context = &activity["events"][0]["context"];
    assert_eq!(context["actor"], "plugin");
    assert_eq!(context["message_id"], "message-typed");
    assert_eq!(context["origin"], "cli");
    let invalid = f.json(
        &[
            "remember",
            "must not commit",
            "--caller-json",
            r#"{"actor":"plugin","session_id":"\n"}"#,
            "--json",
        ],
        false,
    );
    assert_eq!(invalid["status"], "failed");
    drop(memocap::store::open(&f.database).unwrap());
    memocap::store::open(&f.database).unwrap().execute_batch("CREATE TRIGGER reject_activity BEFORE INSERT ON activity_events BEGIN SELECT RAISE(FAIL,'injected activity failure'); END;").unwrap();
    let committed = f.json(
        &[
            "--caller-json",
            CALLER,
            "remember",
            "activity failure once",
            "--json",
        ],
        true,
    );
    assert_eq!(committed["activity_status"], "failed");
    assert_eq!(committed["caller"]["session_id"], "session-typed");
    let core = memocap::store::open(&f.database).unwrap();
    assert_eq!(
        core.query_row("SELECT count(*) FROM memories", [], |row| row
            .get::<_, i64>(0))
            .unwrap(),
        2
    );
}

#[test]
fn independent_observations_keep_a_typed_durable_parent_recall() {
    let f = support::Fixture::new();
    let recall = f.json(&["recall", "missing", "--json"], true);
    let related = recall["operation_id"].clone();
    let mut payload = json!({"operation_id":"00000000-0000-0000-0000-000000000861", "related_operation_id": related,
        "started_at":chrono::Utc::now().to_rfc3339(),"elapsed_ms":0,
        "context":{"repository_ids":[],"actor":"plugin","session_id":"related-session","message_id":"related-message","origin":"plugin","backend":"local"},
        "detail":{"phase":"injection_prepared","metadata":{"status":"ok","injected_ids":[],"cache_hit":true}},"receipt":null});
    let mut store = memocap::activity::ActivityStore::open(&f.database).unwrap();
    let event = serde_json::from_value(payload.clone()).unwrap();
    assert_eq!(
        store.record(&event).unwrap(),
        memocap::activity::RecordOutcome::Recorded
    );
    payload["detail"]["phase"] = json!("injection_observed");
    let event = serde_json::from_value(payload.clone()).unwrap();
    assert_eq!(
        store.record(&event).unwrap(),
        memocap::activity::RecordOutcome::Recorded
    );
    drop(store);
    let shown = f.json(
        &[
            "activity",
            "show",
            "00000000-0000-0000-0000-000000000861",
            "--json",
        ],
        true,
    );
    assert_eq!(shown["events"].as_array().unwrap().len(), 2);
    assert!(shown["events"]
        .as_array()
        .unwrap()
        .iter()
        .all(|entry| entry["related_operation_id"] == related));
    let main = rusqlite::Connection::open(&f.database).unwrap();
    main.execute(
        "UPDATE activity_events SET started_at_ms=0 WHERE operation_id=?1",
        [related.as_str().unwrap()],
    )
    .unwrap();
    drop(main);
    let expired = f.json(
        &["activity", "show", related.as_str().unwrap(), "--json"],
        true,
    );
    assert_eq!(expired["history_status"], "not_found_or_expired");
    let retained = f.json(
        &[
            "activity",
            "show",
            "00000000-0000-0000-0000-000000000861",
            "--json",
        ],
        true,
    );
    assert_eq!(retained["events"][0]["related_operation_id"], related);
    payload["related_operation_id"] = json!("operation:invalid");
    assert!(serde_json::from_value::<memocap::activity::ActivityEvent>(payload).is_err());
}
