#[path = "support/observable.rs"]
mod support;
use std::{io::Write, process::Stdio};
use support::Fixture;

#[test]
fn receipts_distinguish_insert_update_reject_empty_and_parse_failure() {
    let f = Fixture::new();
    let inserted = f.json(&["remember", "unique receipt memory", "--json"], true);
    assert_eq!(inserted["status"], "inserted");
    assert_eq!(
        inserted["results"][0]["memory"]["content"],
        "unique receipt memory"
    );
    let obsolete = f.json(
        &["--json", "remember", "updated receipt memory", "--id", "1"],
        false,
    );
    assert_eq!(obsolete["status"], "failed");
    let id = inserted["returned_ids"][0].as_i64().unwrap();
    let placement = inserted["results"][0]["memory"]["placement"]
        .as_str()
        .unwrap();
    let mut child = f
        .command(&[
            "revise",
            &id.to_string(),
            "--placement",
            placement,
            "--expected-revision",
            "1",
            "--action",
            "edit",
            "--operation-id",
            "00000000-0000-0000-0000-000000000001",
            "--json",
        ])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(br#"{"reason":"correct receipt memory","body":"updated receipt memory"}"#)
        .unwrap();
    let output = child.wait_with_output().unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let updated: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(updated["status"], "updated");
    assert_eq!(updated["returned_ids"], serde_json::json!([id]));
    assert_eq!(updated["revision_result"]["memory_id"], id);
    assert_eq!(updated["revision_result"]["revision"], 2);
    let read = f.json(
        &["read", &id.to_string(), "--placement", placement, "--json"],
        true,
    );
    assert_eq!(
        read["results"][0]["memory"]["content"],
        "updated receipt memory"
    );
    let rejected = f.json(&["remember", "updated receipt memory", "--json"], false);
    assert_eq!(rejected["status"], "rejected");
    let empty = f.json(&["recall", "unfindable", "--json"], true);
    assert_eq!(empty["status"], "empty");
    assert!(empty["error"].is_null());
    let malformed = f.json(&["recall", "--unexpected", "--json"], false);
    assert_eq!(malformed["status"], "failed");
    assert_eq!(malformed["format_version"], 1);
}

#[test]
fn unknown_schema_refuses_without_activity_or_schema_mutation() {
    let f = Fixture::new();
    let connection = rusqlite::Connection::open(&f.database).unwrap();
    connection
        .execute_batch("CREATE TABLE foreign_data(id INTEGER);")
        .unwrap();
    drop(connection);
    let before = std::fs::read(&f.database).unwrap();
    f.json(&["status", "--read-only", "--json"], false);
    f.json(&["remember", "must not commit", "--json"], false);
    assert_eq!(std::fs::read(&f.database).unwrap(), before);
    assert!(!f.database.with_extension("db.activity.sqlite").exists());
}

#[test]
fn committed_write_remains_successful_when_activity_insert_fails() {
    let f = Fixture::new();
    memocap::store::open(&f.database).unwrap().execute_batch("CREATE TRIGGER reject_activity BEFORE INSERT ON activity_events BEGIN SELECT RAISE(FAIL,'injected activity failure'); END;").unwrap();
    let receipt = f.json(&["remember", "committed once", "--json"], true);
    assert_eq!(receipt["status"], "inserted");
    assert_eq!(receipt["activity_status"], "failed");
    assert!(receipt["warning"].is_string());
    let core = memocap::store::open(&f.database).unwrap();
    assert_eq!(
        core.query_row("SELECT count(*) FROM memories", [], |row| row
            .get::<_, i64>(0))
            .unwrap(),
        1
    );
}

#[test]
fn read_only_status_does_not_initialize_or_change_existing_databases() {
    let f = Fixture::new();
    let missing = f.json(&["status", "--read-only", "--json"], true);
    assert_eq!(missing["inspection"]["core_status"], "not_initialized");
    assert!(!f.database.exists());
    assert!(!f.database.with_extension("db.activity.sqlite").exists());
    f.json(&["remember", "readonly proof", "--json"], true);
    let core = std::fs::read(&f.database).unwrap();
    let ready = f.json(&["status", "--read-only", "--json"], true);
    assert_eq!(ready["inspection"]["core_status"], "ready");
    assert_eq!(ready["inspection"]["activity_status"], "ready");
    assert_eq!(std::fs::read(&f.database).unwrap(), core);
    let normal = f.json(&["status", "--json"], true);
    assert_eq!(normal["inspection"]["activity_status"], "ready");
}

#[test]
fn multi_target_receipt_preserves_origins_with_unknown_applicability_and_global_budget() {
    let f = Fixture::new();
    f.json(
        &[
            "remember",
            "shared release",
            "--universal",
            "--topic",
            "release",
            "--json",
        ],
        true,
    );
    f.json(
        &["remember", "local release", "--topic", "release", "--json"],
        true,
    );
    let receipt = f.json(
        &[
            "recall",
            "release",
            "--repo",
            f.a.to_str().unwrap(),
            "--repo",
            f.b.to_str().unwrap(),
            "--json",
        ],
        true,
    );
    assert_eq!(receipt["results"].as_array().unwrap().len(), 2);
    assert_eq!(
        receipt["results"][0]["applicable_repositories"]
            .as_array()
            .unwrap()
            .len(),
        0
    );
    assert_eq!(receipt["results"][0]["applicability"], "unknown");
    assert_ne!(
        receipt["results"][0]["memory"]["placement"],
        receipt["results"][1]["memory"]["placement"]
    );
    let limited = f.json(&["recall", "release", "--limit", "1", "--json"], true);
    assert_eq!(limited["returned_ids"].as_array().unwrap().len(), 1);
}

#[test]
fn recall_receipt_preserves_complete_matches_and_applicability_across_budgets() {
    let f = Fixture::new();
    let shared = f.json(&["remember", "fruit 中", "--universal", "--json"], true);
    let local = f.json(&["remember", "fruit 文", "--json"], true);
    let shared_id = shared["returned_ids"][0].clone();
    let local_id = local["returned_ids"][0].clone();
    let matched = serde_json::json!([local_id, shared_id]);

    for (limit, max_chars, count) in [
        ("20", "14", 2),
        ("20", "13", 1),
        ("20", "7", 1),
        ("20", "6", 0),
        ("20", "0", 0),
        ("1", "14", 1),
        ("0", "14", 0),
    ] {
        let receipt = f.json(
            &[
                "recall",
                "fruit",
                "--repo",
                f.a.to_str().unwrap(),
                "--repo",
                f.b.to_str().unwrap(),
                "--limit",
                limit,
                "--max-chars",
                max_chars,
                "--json",
            ],
            true,
        );

        assert_eq!(receipt["matched_ids"], matched);
        assert_eq!(
            receipt["returned_ids"].as_array().unwrap().as_slice(),
            &matched.as_array().unwrap()[..count]
        );
        assert_eq!(receipt["truncated"], count < 2);
        assert_eq!(receipt["status"], if count == 0 { "empty" } else { "ok" });
        for (result, content) in receipt["results"]
            .as_array()
            .unwrap()
            .iter()
            .zip(["fruit 文", "fruit 中"])
        {
            assert_eq!(result["memory"]["content"], content);
        }
        if count == 2 {
            assert_eq!(
                receipt["results"][1]["applicable_repositories"],
                serde_json::json!([])
            );
            assert_eq!(receipt["results"][1]["applicability"], "unknown");
        }
    }
}

#[test]
fn recall_receipt_rejects_out_of_sqlite_range_limit_after_recording_matches() {
    let f = Fixture::new();
    let saved = f.json(&["remember", "range boundary", "--json"], true);

    let receipt = f.json(
        &[
            "recall",
            "boundary",
            "--limit",
            "18446744073709551615",
            "--json",
        ],
        false,
    );

    assert_eq!(receipt["status"], "failed");
    assert_eq!(receipt["matched_ids"], saved["returned_ids"]);
    assert_eq!(receipt["returned_ids"], serde_json::json!([]));
    assert_eq!(
        receipt["error"]["message"],
        "memory limit exceeds SQLite range"
    );
}

#[test]
fn credential_query_omits_receipt_and_activity_query_terms() {
    let f = Fixture::new();
    let ordinary = f.json(
        &["recall", "UID-4821 ERR_AUTH_401 PR-77 Trace-123", "--json"],
        true,
    );
    assert_eq!(
        ordinary["query_terms"],
        serde_json::json!(["UID-4821", "ERR_AUTH_401", "PR-77", "Trace-123"])
    );

    let secret = "query-secret-654321";
    let credential = f.json(&["recall", &format!("Bearer {secret}"), "--json"], true);
    assert_eq!(credential["query_terms"], serde_json::json!([]));
    assert!(!serde_json::to_string(&credential).unwrap().contains(secret));

    let activity = f.json(&["activity", "list", "--json"], true);
    let events = activity["events"].as_array().unwrap();
    let recalls = events
        .iter()
        .filter(|event| event["detail"]["phase"] == "recall")
        .collect::<Vec<_>>();
    assert_eq!(recalls.len(), 2);
    let terms = recalls
        .iter()
        .map(|event| event["detail"]["metadata"]["query_terms"].clone())
        .collect::<Vec<_>>();
    assert!(terms.contains(&serde_json::json!([])));
    assert!(terms.contains(&serde_json::json!([
        "UID-4821",
        "ERR_AUTH_401",
        "PR-77",
        "Trace-123"
    ])));

    let connection = rusqlite::Connection::open(&f.database).unwrap();
    let stored = connection
        .prepare("SELECT event_json FROM activity_events WHERE phase='recall'")
        .unwrap()
        .query_map([], |row| row.get::<_, String>(0))
        .unwrap()
        .collect::<rusqlite::Result<Vec<_>>>()
        .unwrap();
    assert!(!stored.iter().any(|json| json.contains(secret)));
}

#[test]
fn historical_activity_display_masks_credentials_without_rewriting_storage() {
    let f = Fixture::new();
    let saved = f.json(&["remember", "history baseline", "--force", "--json"], true);
    let repository = saved["targets"][0]["repository_id"]
        .as_str()
        .unwrap()
        .to_string();
    let secret = "legacy-token-998877";
    let operation = "00000000-0000-0000-0000-000000000901";
    let started = chrono::Utc::now().to_rfc3339();
    let event = serde_json::json!({
        "operation_id": operation,
        "started_at": started,
        "elapsed_ms": 0,
        "context": {
            "repository_ids": [repository],
            "session_id": null,
            "message_id": format!("Bearer {secret}"),
            "actor": "password=legacy-actor-secret",
            "backend": "local",
            "origin": "cli"
        },
        "detail": {
            "phase": "recall",
            "metadata": {
                "status": "empty",
                "searched_placements": [],
                "query_terms": ["Authorization:", format!("DB_PASSWORD={secret}")],
                "matched_ids": [],
                "returned_ids": []
            }
        },
        "receipt": {
            "truncated": false,
            "result_limit": 3,
            "max_chars": 6000,
            "error_code": "ERR_AUTH_401"
        }
    });
    let connection = rusqlite::Connection::open(&f.database).unwrap();
    connection
        .execute(
            "INSERT INTO activity_events(operation_id,phase,category,started_at_ms,recorded_at,event_json) VALUES (?1,'recall','read',?2,?3,?4)",
            rusqlite::params![
                operation,
                chrono::Utc::now().timestamp_millis(),
                started,
                event.to_string()
            ],
        )
        .unwrap();
    let raw_before = connection
        .query_row(
            "SELECT event_json FROM activity_events WHERE operation_id=?1",
            [operation],
            |row| row.get::<_, String>(0),
        )
        .unwrap();
    drop(connection);

    let json_output = f.json(&["activity", "list", "--json"], true);
    assert_eq!(json_output["status"], "ok");
    let serialized = serde_json::to_string(&json_output).unwrap();
    assert!(!serialized.contains(secret));
    assert!(!serialized.contains("legacy-actor-secret"));
    let row = json_output["events"]
        .as_array()
        .unwrap()
        .iter()
        .find(|event| event["operation_id"] == operation)
        .unwrap();
    assert_eq!(row["context"]["actor"], "[redacted]");
    assert_eq!(row["context"]["message_id"], "[redacted]");
    assert_eq!(
        row["detail"]["metadata"]["query_terms"],
        serde_json::json!([])
    );
    assert_eq!(row["receipt"]["error_code"], "ERR_AUTH_401");

    let shown = f.json(&["activity", "show", operation, "--json"], true);
    let shown_serialized = serde_json::to_string(&shown).unwrap();
    assert!(!shown_serialized.contains(secret));
    assert_eq!(
        shown["events"][0]["detail"]["metadata"]["query_terms"],
        serde_json::json!([])
    );

    let text = f.command(&["activity", "list"]).output().unwrap();
    assert!(
        text.status.success(),
        "{}",
        String::from_utf8_lossy(&text.stderr)
    );
    let stdout = String::from_utf8_lossy(&text.stdout);
    assert!(!stdout.contains(secret));
    assert!(!stdout.contains("legacy-actor-secret"));
    assert!(stdout.contains(operation));

    let text_show = f
        .command(&["activity", "show", operation])
        .output()
        .unwrap();
    assert!(text_show.status.success());
    let stdout_show = String::from_utf8_lossy(&text_show.stdout);
    assert!(!stdout_show.contains(secret));
    assert!(stdout_show.contains("history: retained"));

    let connection = rusqlite::Connection::open(&f.database).unwrap();
    let raw_after = connection
        .query_row(
            "SELECT event_json FROM activity_events WHERE operation_id=?1",
            [operation],
            |row| row.get::<_, String>(0),
        )
        .unwrap();
    assert_eq!(raw_after, raw_before);
}

#[test]
fn prefixed_query_omits_all_matching_receipt_and_activity_query_terms() {
    let f = Fixture::new();
    let saved = f.json(
        &["remember", "mixed marker UID-4821", "--force", "--json"],
        true,
    );
    let id = saved["returned_ids"][0].clone();
    let secret = "json-query-secret-321";
    let query = format!("mixed marker DB_PASSWORD={secret}");
    let receipt = f.json(&["recall", &query, "--match", "any", "--json"], true);
    assert_eq!(receipt["query_terms"], serde_json::json!([]));
    assert!(receipt["matched_ids"].as_array().unwrap().contains(&id));
    assert!(receipt["returned_ids"].as_array().unwrap().contains(&id));
    assert!(!serde_json::to_string(&receipt).unwrap().contains(secret));

    let activity = f.json(&["activity", "list", "--json"], true);
    assert!(!serde_json::to_string(&activity).unwrap().contains(secret));
    let recalls = activity["events"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|event| event["detail"]["phase"] == "recall")
        .collect::<Vec<_>>();
    assert!(!recalls.is_empty());
    for recall in recalls {
        assert_eq!(
            recall["detail"]["metadata"]["query_terms"],
            serde_json::json!([])
        );
    }
    let connection = rusqlite::Connection::open(&f.database).unwrap();
    let stored = connection
        .prepare("SELECT event_json FROM activity_events WHERE phase='recall'")
        .unwrap()
        .query_map([], |row| row.get::<_, String>(0))
        .unwrap()
        .collect::<rusqlite::Result<Vec<_>>>()
        .unwrap();
    assert!(!stored.iter().any(|json| json.contains(secret)));
}

#[test]
fn legacy_credential_copy_is_rejected_and_move_preserves_historical_content() {
    let f = Fixture::new();
    f.json(&["remember", "safe baseline", "--force", "--json"], true);
    let secret = "legacy-copy-secret-888";
    let legacy_content = format!("DB_PASSWORD={secret}");
    let connection = rusqlite::Connection::open(&f.database).unwrap();
    connection
        .execute(
            "INSERT INTO memories(content,created_at,updated_at) VALUES(?1,'created','updated')",
            [&legacy_content],
        )
        .unwrap();
    let legacy_id = connection.last_insert_rowid();
    connection
        .execute(
            "INSERT INTO memory_revisions(
                memory_id,revision,summary,content,kind,tags,topic_key,placement_kind,
                repository_id,domain_id,origin,applicability,evidence,verified_at,state,
                reason,created_at,updated_at,replacement_memory_id,operation_id
            ) SELECT id,1,'',content,kind,tags,topic_key,placement_kind,
                repository_id,domain_id,'legacy_baseline',NULL,NULL,NULL,'active','legacy_baseline',
                created_at,updated_at,NULL,NULL FROM memories WHERE id=?1",
            [legacy_id],
        )
        .unwrap();
    drop(connection);
    f.json(&["scope", "domain", "create", "legacy", "--json"], true);
    f.json(&["scope", "domain", "attach", "legacy", "--json"], true);

    let text_copy = f
        .command(&[
            "scope",
            "copy",
            "--id",
            &legacy_id.to_string(),
            "--from",
            "universal",
            "--to",
            "domain:legacy",
        ])
        .output()
        .unwrap();
    assert!(!text_copy.status.success());
    assert!(String::from_utf8_lossy(&text_copy.stderr).contains("obvious credential"));
    assert!(!String::from_utf8_lossy(&text_copy.stderr).contains(secret));

    let json_copy = f
        .command(&[
            "scope",
            "copy",
            "--id",
            &legacy_id.to_string(),
            "--from",
            "universal",
            "--to",
            "domain:legacy",
            "--json",
        ])
        .output()
        .unwrap();
    assert!(!json_copy.status.success());
    let stdout = String::from_utf8_lossy(&json_copy.stdout);
    let stderr = String::from_utf8_lossy(&json_copy.stderr);
    assert!(!stdout.contains(secret));
    assert!(!stderr.contains(secret));
    let receipt: serde_json::Value = serde_json::from_str(&stdout).unwrap();
    assert_eq!(receipt["status"], "failed");
    assert!(receipt["error"]["message"]
        .as_str()
        .unwrap()
        .contains("obvious credential"));

    let connection = rusqlite::Connection::open(&f.database).unwrap();
    assert_eq!(
        connection
            .query_row("SELECT count(*) FROM memories", [], |row| row
                .get::<_, i64>(0))
            .unwrap(),
        2
    );
    assert_eq!(
        connection
            .query_row(
                "SELECT content FROM memories WHERE id=?1",
                [legacy_id],
                |row| row.get::<_, String>(0),
            )
            .unwrap(),
        legacy_content
    );
    assert_eq!(
        connection
            .query_row("SELECT count(*) FROM operation_ledger", [], |row| row
                .get::<_, i64>(0))
            .unwrap(),
        0
    );
    drop(connection);

    let moved = f.json(
        &[
            "scope",
            "move",
            "--id",
            &legacy_id.to_string(),
            "--from",
            "universal",
            "--to",
            "domain:legacy",
            "--yes",
            "--json",
        ],
        true,
    );
    assert!(moved["error"].is_null());
    assert_eq!(moved["returned_ids"], serde_json::json!([legacy_id]));
    assert!(!moved.to_string().contains(secret));
    let connection = rusqlite::Connection::open(&f.database).unwrap();
    assert_eq!(
        connection
            .query_row(
                "SELECT content FROM memories WHERE id=?1",
                [legacy_id],
                |row| row.get::<_, String>(0),
            )
            .unwrap(),
        legacy_content
    );
    let revisions = connection
        .prepare("SELECT revision, placement_kind, content FROM memory_revisions WHERE memory_id=?1 ORDER BY revision")
        .unwrap()
        .query_map([legacy_id], |row| {
            Ok((row.get::<_, i64>(0)?, row.get::<_, String>(1)?, row.get::<_, String>(2)?))
        })
        .unwrap()
        .collect::<rusqlite::Result<Vec<_>>>()
        .unwrap();
    assert_eq!(
        revisions,
        vec![
            (1, "universal".into(), legacy_content.clone()),
            (2, "domain".into(), legacy_content),
        ]
    );
    drop(connection);

    let copy_after_move = f.json(
        &[
            "scope",
            "copy",
            "--id",
            &legacy_id.to_string(),
            "--from",
            "domain:legacy",
            "--to",
            "universal",
            "--json",
        ],
        false,
    );
    assert!(copy_after_move["error"]["message"]
        .as_str()
        .unwrap()
        .contains("obvious credential"));
    assert!(!serde_json::to_string(&copy_after_move)
        .unwrap()
        .contains(secret));

    let safe = f.json(&["remember", "safe copy source", "--force", "--json"], true);
    let safe_id = safe["returned_ids"][0].clone();
    let note_secret = "note-secret-444";
    let note_copy = f.json(
        &[
            "scope",
            "copy",
            "--id",
            &safe_id.to_string(),
            "--from",
            "universal",
            "--to",
            "domain:legacy",
            "--note",
            &format!("DB_PASSWORD={note_secret}"),
            "--json",
        ],
        false,
    );
    assert!(note_copy["error"]["message"]
        .as_str()
        .unwrap()
        .contains("obvious credential"));
    assert!(!serde_json::to_string(&note_copy)
        .unwrap()
        .contains(note_secret));
}
