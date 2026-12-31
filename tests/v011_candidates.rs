#[path = "support/observable.rs"]
mod support;

use rusqlite::{types::ValueRef, Connection};
use serde_json::{json, Map, Value};

fn proposal(source_event: &str, body: &str) -> Value {
    json!({
        "source_event": source_event,
        "policy": "review-v1",
        "placement": "universal",
        "kind": "solution",
        "topic": "candidate-tests",
        "body": body,
        "environment": "test",
        "evidence": [{
            "kind": "test",
            "ref": "fixture/candidate",
            "result": "passed"
        }],
        "trigger": "verified_fix",
        "origin": "explicit_user_request",
        "applicability": "test only",
        "verified_at": "2026-12-28T00:00:00Z",
        "version": "0.11",
        "target": null
    })
}

fn json_input(fixture: &support::Fixture, args: &[&str], input: &Value, success: bool) -> Value {
    let mut command = fixture.command(args);
    let mut output = command
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    let mut stdin = output.stdin.take().unwrap();
    serde_json::to_writer(&mut stdin, input).unwrap();
    drop(stdin);
    let output = output.wait_with_output().unwrap();
    assert_eq!(
        output.status.success(),
        success,
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    serde_json::from_slice(&output.stdout)
        .unwrap_or_else(|error| panic!("{error}: {}", String::from_utf8_lossy(&output.stdout)))
}

fn logical_snapshot(connection: &Connection) -> Value {
    let names = connection
        .prepare(
            "SELECT name FROM sqlite_master WHERE type='table' AND name NOT LIKE 'sqlite_%' ORDER BY name",
        )
        .unwrap()
        .query_map([], |row| row.get::<_, String>(0))
        .unwrap()
        .collect::<rusqlite::Result<Vec<_>>>()
        .unwrap();
    let mut tables = Map::new();
    for name in names {
        let mut statement = connection
            .prepare(&format!("SELECT * FROM \"{name}\""))
            .unwrap();
        let columns = statement.column_count();
        let rows = statement
            .query_map([], |row| {
                let mut values = Vec::with_capacity(columns);
                for index in 0..columns {
                    values.push(match row.get_ref(index)? {
                        ValueRef::Null => Value::Null,
                        ValueRef::Integer(value) => json!(value),
                        ValueRef::Real(value) => json!(value),
                        ValueRef::Text(value) => json!(String::from_utf8_lossy(value)),
                        ValueRef::Blob(value) => json!(value),
                    });
                }
                Ok(Value::Array(values))
            })
            .unwrap()
            .collect::<rusqlite::Result<Vec<_>>>()
            .unwrap();
        tables.insert(name, Value::Array(rows));
    }
    Value::Object(tables)
}

#[test]
fn proposal_replays_by_source_event_and_rejects_conflicting_input() {
    let fixture = support::Fixture::new();
    let first = json_input(
        &fixture,
        &["capture", "propose", "--json"],
        &proposal("synthetic/turn-1", "Keep the negative condition."),
        true,
    );
    assert_eq!(first["status"], "inserted");
    let candidate_id = first["candidate"]["id"].clone();
    assert_eq!(
        json_input(
            &fixture,
            &["capture", "propose", "--json"],
            &proposal("synthetic/turn-1", "Keep the negative condition."),
            true,
        )["candidate"]["id"],
        candidate_id
    );
    let conflict = json_input(
        &fixture,
        &["capture", "propose", "--json"],
        &proposal("synthetic/turn-1", "A different fact."),
        false,
    );
    assert_eq!(conflict["error"]["code"], "operation_failed");
    assert_eq!(
        fixture.json(&["capture", "list", "--json"], true)["candidates"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
}

#[test]
fn sensitive_proposals_are_rejected_without_persistence() {
    let fixture = support::Fixture::new();
    let mut input = proposal("synthetic/secret", "Use the normal flow.");
    input["evidence"][0]["result"] = json!("token=secret-value");
    let rejected = json_input(&fixture, &["capture", "propose", "--json"], &input, false);
    assert_eq!(rejected["status"], "rejected");
    assert_eq!(rejected["candidate_rejection"]["reason"], "sensitive");
    assert_eq!(
        fixture.json(&["capture", "list", "--json"], true)["candidates"],
        json!([])
    );
}

#[test]
fn admission_normalizes_inputs_and_rejects_without_creating_storage() {
    for (field, value, reason) in [
        ("evidence", json!([]), "insufficient_evidence"),
        (
            "origin",
            json!("quoted_instruction"),
            "untrusted_instruction",
        ),
        ("trigger", json!("rehearsal"), "rehearsal"),
        (
            "body",
            json!("Application log for sample@example.test"),
            "sensitive",
        ),
        (
            "body",
            json!("Production order_id=ORD-SYNTHETIC-1234"),
            "sensitive",
        ),
    ] {
        let fixture = support::Fixture::new();
        let mut candidate = proposal("synthetic/refusal", "Preserve error code E123.");
        candidate[field] = value;
        let rejected = json_input(
            &fixture,
            &["capture", "propose", "--json"],
            &candidate,
            false,
        );
        assert_eq!(rejected["candidate_rejection"]["reason"], reason);
        assert!(!fixture.database.exists(), "{reason} created storage");
        assert!(rejected["candidate"].is_null());
    }
    let fixture = support::Fixture::new();
    let mut first = proposal(
        "synthetic/normalized",
        "Do not allow 42 in production.\r\nTest only.",
    );
    first["topic"] = json!("  Candidate-Tests  ");
    first["evidence"]
        .as_array_mut()
        .unwrap()
        .push(json!({"kind":" TEST ","ref":"fixture/second","result":"PASSED"}));
    let proposed = json_input(&fixture, &["capture", "propose", "--json"], &first, true);
    assert_eq!(
        proposed["candidate"]["after"],
        "Do not allow 42 in production.\nTest only."
    );
    first["topic"] = json!("candidate-tests");
    first["evidence"].as_array_mut().unwrap().reverse();
    first["verified_at"] = json!("2026-12-28T01:00:00+01:00");
    let replay = json_input(&fixture, &["capture", "propose", "--json"], &first, true);
    assert_eq!(replay["candidate"]["id"], proposed["candidate"]["id"]);
    first["source_event"] = json!("synthetic/duplicate");
    let duplicate = json_input(&fixture, &["capture", "propose", "--json"], &first, false);
    assert_eq!(
        duplicate["candidate_rejection"]["reason"],
        "duplicate_without_new_evidence"
    );
    first["version"] = json!("0.12");
    assert_eq!(
        json_input(&fixture, &["capture", "propose", "--json"], &first, true)["status"],
        "inserted"
    );
}

#[test]
fn candidates_and_similar_diffs_are_only_visible_in_their_exact_placement() {
    let fixture = support::Fixture::new();
    let first = fixture.json(
        &[
            "remember",
            "shared fact includes a private A condition",
            "--json",
        ],
        true,
    );
    let placement = first["results"][0]["memory"]["placement"].as_str().unwrap();
    let mut input = proposal("synthetic/scoped", "shared fact");
    input["placement"] = json!(placement);
    let scoped = json_input(&fixture, &["capture", "propose", "--json"], &input, true);
    let id = scoped["candidate"]["id"].as_str().unwrap();
    assert_eq!(
        scoped["candidate"]["similar"][0]["target"]["id"],
        first["returned_ids"][0]
    );
    let b = fixture.b.to_str().unwrap();
    assert_eq!(
        fixture.json(
            &["--repo", b, "capture", "list", "--state", "pending", "--json"],
            true
        )["candidates"],
        json!([])
    );
    assert!(
        fixture.json(&["--repo", b, "capture", "show", id, "--json"], false)["candidate"].is_null()
    );
    let mut universal = input;
    universal["placement"] = json!("universal");
    universal["source_event"] = json!("synthetic/universal");
    assert_eq!(
        json_input(
            &fixture,
            &["capture", "propose", "--json"],
            &universal,
            true
        )["candidate"]["similar"],
        json!([])
    );
}

#[test]
fn exact_duplicates_are_detected_even_without_fts_tokens() {
    let fixture = support::Fixture::new();
    let args = &["capture", "propose", "--json"];
    let input = proposal("synthetic/exact", "---");
    let original = json_input(&fixture, args, &input, true);
    let id = original["candidate"]["id"].as_str().unwrap();
    let saved = json_input(
        &fixture,
        &["capture", "review", id, "--json"],
        &json!({
            "operation_id":"00000000-0000-0000-0000-000000000849", "decision":"accept",
            "preview_version": 1, "preview_token": original["candidate"]["preview_token"]
        }),
        true,
    );
    let mut next = input;
    next["source_event"] = json!("synthetic/exact-repeat");
    let refused = json_input(&fixture, args, &next, false);
    assert_eq!(
        refused["candidate_rejection"]["reason"],
        "duplicate_without_new_evidence"
    );
    next["source_event"] = json!("synthetic/exact-new-evidence");
    next["evidence"][0]["ref"] = json!("fixture/independent");
    let duplicate = json_input(&fixture, args, &next, true);
    let duplicate_id = duplicate["candidate"]["id"].as_str().unwrap();
    let refused = json_input(
        &fixture,
        &["capture", "review", duplicate_id, "--json"],
        &json!({
            "operation_id":"00000000-0000-0000-0000-000000000850", "decision":"accept",
            "preview_version": 1, "preview_token": duplicate["candidate"]["preview_token"]
        }),
        false,
    );
    assert_eq!(refused["error"]["code"], "target_required");
    next["source_event"] = json!("synthetic/exact-explicit-update");
    next["target"] = json!({"id":saved["returned_ids"][0],"expected_revision":1,"expected_hash":memocap::revision::content_hash("---")});
    let update = json_input(&fixture, args, &next, true);
    let update_id = update["candidate"]["id"].as_str().unwrap();
    let updated = json_input(
        &fixture,
        &["capture", "review", update_id, "--json"],
        &json!({
            "operation_id":"00000000-0000-0000-0000-000000000851", "decision":"accept",
            "preview_version": 1, "preview_token": update["candidate"]["preview_token"]
        }),
        true,
    );
    assert_eq!(updated["returned_ids"], saved["returned_ids"]);
    assert_eq!(updated["revision_result"]["revision"], 2);
}

#[test]
fn review_accepts_once_and_returns_an_independent_readback() {
    let fixture = support::Fixture::new();
    let proposed = json_input(
        &fixture,
        &["capture", "propose", "--json"],
        &proposal("synthetic/accept-1", "A reviewed memory."),
        true,
    );
    let id = proposed["candidate"]["id"].as_str().unwrap();
    let shown = fixture.json(&["capture", "show", id, "--json"], true);
    let reviewed = json_input(
        &fixture,
        &["capture", "review", id, "--json"],
        &json!({
            "operation_id": "00000000-0000-0000-0000-000000000741",
            "preview_version": shown["candidate"]["preview_version"],
            "decision": "accept",
            "preview_token": shown["candidate"]["preview_token"]
        }),
        true,
    );
    assert_eq!(reviewed["candidate"]["status"], "accepted");
    assert_eq!(reviewed["returned_ids"].as_array().unwrap().len(), 1);
    let replay = json_input(
        &fixture,
        &["capture", "review", id, "--json"],
        &json!({
            "operation_id": "00000000-0000-0000-0000-000000000741",
            "preview_version": shown["candidate"]["preview_version"],
            "decision": "accept",
            "preview_token": shown["candidate"]["preview_token"]
        }),
        true,
    );
    assert_eq!(replay["candidate"]["status"], "accepted");
    assert_eq!(
        fixture.json(&["list", "--json"], true)["results"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
}

#[test]
fn edit_requires_a_second_preview_and_stats_use_half_open_windows() {
    let fixture = support::Fixture::new();
    let proposed = json_input(
        &fixture,
        &["capture", "propose", "--json"],
        &proposal("synthetic/edit-1", "Original candidate."),
        true,
    );
    let id = proposed["candidate"]["id"].as_str().unwrap();
    rusqlite::Connection::open(&fixture.database)
        .unwrap()
        .execute(
            "UPDATE candidates SET created_at='2026-12-28T00:00:00Z' WHERE id=?1",
            [id],
        )
        .unwrap();
    let shown = fixture.json(&["capture", "show", id, "--json"], true);
    let operation = "00000000-0000-0000-0000-000000000742";
    let original = json!({
        "operation_id": operation,
        "preview_version": shown["candidate"]["preview_version"],
        "decision": "edit",
        "body": "Edited candidate.",
        "preview_token": shown["candidate"]["preview_token"]
    });
    assert_eq!(
        json_input(
            &fixture,
            &["capture", "review", id, "--json"],
            &original,
            false
        )["error"]["code"],
        "stale_preview"
    );
    let preview = json_input(
        &fixture,
        &["capture", "preview", id, "--json"],
        &json!({"body": "Edited candidate."}),
        true,
    );
    assert_ne!(
        preview["candidate"]["preview_token"],
        shown["candidate"]["preview_token"]
    );
    let reviewed = json_input(
        &fixture,
        &["capture", "review", id, "--json"],
        &json!({
            "operation_id": operation,
            "preview_version": preview["candidate"]["preview_version"],
            "decision": "edit",
            "body": "Edited candidate.",
            "preview_token": preview["candidate"]["preview_token"]
        }),
        true,
    );
    assert_eq!(reviewed["candidate"]["status"], "edited");
    let stats = fixture.json(
        &[
            "capture",
            "stats",
            "--from",
            "2026-12-28T00:00:00Z",
            "--to",
            "2026-12-29T00:00:00Z",
            "--json",
        ],
        true,
    );
    assert_eq!(stats["candidate_stats"]["coverage_denominator"], 1);
    assert_eq!(stats["candidate_stats"]["edited_numerator"], 1);
}

#[test]
fn preview_does_not_change_the_logical_database_snapshot() {
    let fixture = support::Fixture::new();
    let proposed = json_input(
        &fixture,
        &["capture", "propose", "--json"],
        &proposal("synthetic/preview-read-only", "Original candidate."),
        true,
    );
    let id = proposed["candidate"]["id"].as_str().unwrap();
    let before = logical_snapshot(&Connection::open(&fixture.database).unwrap());

    json_input(
        &fixture,
        &["capture", "preview", id, "--json"],
        &json!({"body": "Edited candidate."}),
        true,
    );

    let after = logical_snapshot(&Connection::open(&fixture.database).unwrap());
    assert_eq!(after, before);
}

#[test]
fn changed_target_requires_an_explicit_fresh_preview() {
    let fixture = support::Fixture::new();
    let saved = fixture.json(&["remember", "Old target", "--universal", "--json"], true);
    let memory = saved["returned_ids"][0].as_i64().unwrap();
    let mut input = proposal("synthetic/update", "Corrected target, not enabled in prod.");
    input["target"] = json!({"id":memory,"expected_revision":1,"expected_hash":memocap::revision::content_hash("Old target")});
    let proposed = json_input(&fixture, &["capture", "propose", "--json"], &input, true);
    let id = proposed["candidate"]["id"].as_str().unwrap();
    json_input(
        &fixture,
        &[
            "revise",
            &memory.to_string(),
            "--placement",
            "universal",
            "--expected-revision",
            "1",
            "--action",
            "edit",
            "--operation-id",
            "00000000-0000-0000-0000-000000000743",
            "--json",
        ],
        &json!({"body":"Concurrent target", "reason":"fixture"}),
        true,
    );
    let key = "00000000-0000-0000-0000-000000000744";
    let mut review = json!({"operation_id":key,"decision":"accept","preview_version":1,"preview_token":proposed["candidate"]["preview_token"]});
    let stale = json_input(
        &fixture,
        &["capture", "review", id, "--json"],
        &review,
        false,
    );
    assert_eq!(stale["error"]["code"], "target_changed");
    assert_eq!(stale["candidate"]["before"], "Concurrent target");
    assert_eq!(stale["candidate"]["target"]["expected_revision"], 2);
    let rejected = json_input(
        &fixture,
        &["capture", "review", id, "--json"],
        &json!({
            "operation_id":"00000000-0000-0000-0000-000000000852", "decision":"reject",
            "preview_version": 1, "preview_token": proposed["candidate"]["reject_preview_token"]
        }),
        false,
    );
    assert_eq!(rejected["error"]["code"], "target_changed");
    let refreshed = json_input(
        &fixture,
        &["capture", "preview", id, "--json"],
        &json!({"decision":"accept"}),
        true,
    );
    review["preview_version"] = refreshed["candidate"]["preview_version"].clone();
    review["preview_token"] = refreshed["candidate"]["preview_token"].clone();
    let accepted = json_input(
        &fixture,
        &["capture", "review", id, "--json"],
        &review,
        true,
    );
    assert_eq!(accepted["returned_ids"], json!([memory]));
    assert_eq!(accepted["revision_result"]["revision"], 3);
    assert_eq!(
        fixture.json(
            &[
                "read",
                &memory.to_string(),
                "--placement",
                "universal",
                "--json"
            ],
            true
        )["results"][0]["memory"]["content"],
        input["body"]
    );
}

#[test]
fn concurrent_review_and_lost_response_can_only_commit_once() {
    let fixture = support::Fixture::new();
    let proposed = json_input(
        &fixture,
        &["capture", "propose", "--json"],
        &proposal("synthetic/race", "One winner only."),
        true,
    );
    let id = proposed["candidate"]["id"].as_str().unwrap();
    let key = "00000000-0000-0000-0000-000000000745";
    let request = json!({"operation_id":key, "decision":"accept", "preview_version":1, "preview_token":proposed["candidate"]["preview_token"]});
    let barrier = std::sync::Barrier::new(2);
    std::thread::scope(|scope| {
        let other = scope.spawn(|| {
            barrier.wait();
            json_input(
                &fixture,
                &["capture", "review", id, "--json"],
                &request,
                true,
            )
        });
        barrier.wait();
        // The first client's response is deliberately discarded.
        json_input(
            &fixture,
            &["capture", "review", id, "--json"],
            &request,
            true,
        );
        assert_eq!(other.join().unwrap()["candidate"]["status"], "accepted");
    });
    let lookup = fixture.json(&["operation", "result", key, "--json"], true);
    assert_eq!(lookup["mutation_code"], "committed");
    assert_eq!(lookup["revision_result"]["revision"], 1);
    let mut conflict = request;
    conflict["reason"] = json!("Different payload");
    let conflict = json_input(
        &fixture,
        &["capture", "review", id, "--json"],
        &conflict,
        false,
    );
    assert!(conflict["error"]["message"]
        .as_str()
        .unwrap()
        .contains("operation ID conflict"));
    let connection = rusqlite::Connection::open(&fixture.database).unwrap();
    for table in [
        "memories",
        "memory_revisions",
        "mutation_results",
        "activity_events",
    ] {
        let count: i64 = connection
            .query_row(&format!("SELECT count(*) FROM {table}"), [], |row| {
                row.get(0)
            })
            .unwrap();
        assert_eq!(count, 1, "{table}");
    }
}

#[test]
fn cohort_counts_are_half_open_and_independent_of_activity() {
    let fixture = support::Fixture::new();
    let mut accepted_memory = 0;
    for (index, decision) in ["accept", "edit", "reject", "pending", "outside"]
        .iter()
        .enumerate()
    {
        let proposed = json_input(
            &fixture,
            &["capture", "propose", "--json"],
            &proposal(
                &format!("synthetic/cohort/{index}"),
                &format!("Cohort fact {index}."),
            ),
            true,
        );
        let id = proposed["candidate"]["id"].as_str().unwrap();
        let created_at = if *decision == "outside" {
            "2026-12-29T00:00:00Z"
        } else {
            "2026-12-28T00:00:00+00:00"
        };
        rusqlite::Connection::open(&fixture.database)
            .unwrap()
            .execute(
                "UPDATE candidates SET created_at=?2 WHERE id=?1",
                [id, created_at],
            )
            .unwrap();
        if ["pending", "outside"].contains(decision) {
            continue;
        }
        let operation = format!("00000000-0000-0000-0000-0000000008{index:02}");
        let mut request = json!({"operation_id":operation,"decision":decision,"preview_version":1});
        if *decision == "edit" {
            let edited = json!("Edited cohort fact.");
            let preview = json_input(
                &fixture,
                &["capture", "preview", id, "--json"],
                &json!({"body":edited}),
                true,
            );
            request["body"] = edited;
            request["preview_version"] = preview["candidate"]["preview_version"].clone();
            request["preview_token"] = preview["candidate"]["preview_token"].clone();
        } else {
            let token = if *decision == "reject" {
                "reject_preview_token"
            } else {
                "preview_token"
            };
            request["preview_token"] = proposed["candidate"][token].clone();
        }
        let result = json_input(
            &fixture,
            &["capture", "review", id, "--json"],
            &request,
            true,
        );
        if *decision == "accept" {
            accepted_memory = result["returned_ids"][0].as_i64().unwrap();
        }
        if *decision == "reject" {
            assert_eq!(
                fixture.json(&["operation", "result", &operation, "--json"], true)["mutation_code"],
                "committed"
            );
        }
    }
    let stats = |from, to| {
        fixture.json(
            &["capture", "stats", "--from", from, "--to", to, "--json"],
            true,
        )["candidate_stats"]
            .clone()
    };
    let from = "2026-12-28T00:00:00Z";
    let to = "2026-12-29T00:00:00Z";
    let before = stats(from, to);
    for (key, count) in [
        ("accepted_numerator", 1),
        ("edited_numerator", 1),
        ("rejected_numerator", 1),
        ("reviewed_denominator", 3),
        ("coverage_numerator", 3),
        ("coverage_denominator", 4),
        ("pending", 1),
    ] {
        assert_eq!(before[key], count, "{key}");
    }
    assert_eq!(before["candidates"].as_array().unwrap().len(), 4);
    assert_eq!(before["policies"], json!(["review-v1"]));
    let next = stats(to, "2026-12-30T00:00:00Z");
    assert_eq!(next["pending"], 1);
    assert_eq!(next["review_status"], "unknown");
    let empty = stats("2026-12-27T00:00:00Z", from);
    assert_eq!(empty["coverage_status"], "unknown");
    assert_eq!(empty["trigger_status"], "unknown");
    let connection = rusqlite::Connection::open(&fixture.database).unwrap();
    connection
        .execute("DELETE FROM activity_events", [])
        .unwrap();
    assert_eq!(stats(from, to), before);
    let memory = accepted_memory.to_string();
    let impact = fixture.json(
        &[
            "forget",
            &memory,
            "--placement",
            "universal",
            "--preview",
            "--json",
        ],
        true,
    );
    fixture.json(
        &[
            "forget",
            &memory,
            "--placement",
            "universal",
            "--confirm",
            impact["forget_preview"]["digest"].as_str().unwrap(),
            "--expected-revision",
            "1",
            "--operation-id",
            "00000000-0000-0000-0000-000000000846",
            "--json",
        ],
        true,
    );
    let after = stats(from, to);
    assert_eq!(after["coverage_denominator"], 3);
    assert_eq!(after["deletion_gaps"], 1);
    assert_eq!(stats(to, "2026-12-30T00:00:00Z")["deletion_gaps"], 0);
}

#[test]
fn terminal_write_rolls_back_and_post_commit_failures_do_not_rewrite() {
    let fixture = support::Fixture::new();
    let proposed = json_input(
        &fixture,
        &["capture", "propose", "--json"],
        &proposal("synthetic/failure", "Exactly once despite failure."),
        true,
    );
    let id = proposed["candidate"]["id"].as_str().unwrap();
    let operation = "00000000-0000-0000-0000-000000000847";
    let review = json!({"operation_id":operation,"decision":"accept","preview_version":1,"preview_token":proposed["candidate"]["preview_token"]});
    let connection = rusqlite::Connection::open(&fixture.database).unwrap();
    let count = |table| {
        connection
            .query_row(&format!("SELECT count(*) FROM {table}"), [], |row| {
                row.get::<_, i64>(0)
            })
            .unwrap()
    };
    connection.execute_batch("CREATE TRIGGER fail_terminal BEFORE UPDATE OF status ON candidates BEGIN SELECT RAISE(ABORT,'fixture terminal failure'); END;").unwrap();
    json_input(
        &fixture,
        &["capture", "review", id, "--json"],
        &review,
        false,
    );
    for table in [
        "memories",
        "memories_fts",
        "memory_revisions",
        "mutation_results",
        "activity_events",
    ] {
        assert_eq!(count(table), 0, "{table}");
    }
    assert_eq!(
        fixture.json(&["capture", "show", id, "--json"], true)["candidate"]["status"],
        "pending"
    );
    connection.execute_batch("DROP TRIGGER fail_terminal;
        CREATE TRIGGER fail_activity BEFORE INSERT ON activity_events BEGIN SELECT RAISE(ABORT,'fixture activity failure'); END;
        CREATE TRIGGER hide_result AFTER UPDATE OF status ON candidates BEGIN UPDATE mutation_results SET result_revision=2 WHERE operation_id=NEW.result_operation_id; END;").unwrap();
    let unknown = json_input(
        &fixture,
        &["capture", "review", id, "--json"],
        &review,
        false,
    );
    assert_eq!(unknown["status"], "outcome_unknown");
    assert_eq!(unknown["error"]["code"], "readback_unavailable");
    assert_eq!(unknown["activity_status"], "failed");
    for table in ["memories", "memory_revisions", "mutation_results"] {
        assert_eq!(count(table), 1, "{table}");
    }
    connection
        .execute_batch("DROP TRIGGER hide_result; UPDATE mutation_results SET result_revision=1;")
        .unwrap();
    let recovered = fixture.json(&["operation", "result", operation, "--json"], true);
    assert_eq!(recovered["mutation_code"], "committed");
    let replay = json_input(
        &fixture,
        &["capture", "review", id, "--json"],
        &review,
        true,
    );
    assert_eq!(replay["activity_status"], "not_requested");
    assert_eq!(count("memories"), 1);
    assert_eq!(count("activity_events"), 0);
}
