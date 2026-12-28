use memocap::{
    revision,
    scope::PlacementId,
    store::{self, RememberOptions},
};
use rusqlite::Connection;

fn database() -> (tempfile::TempDir, Connection) {
    let directory = tempfile::tempdir().unwrap();
    let connection = store::open(&directory.path().join("memory.db")).unwrap();
    (directory, connection)
}

fn universal() -> PlacementId {
    PlacementId::Universal
}

#[test]
fn remember_registers_the_insert_as_revision_one() {
    let (_directory, connection) = database();

    let id = store::remember_at(
        &connection,
        &universal(),
        "revision baseline",
        "note",
        "tag",
        RememberOptions {
            topic_key: None,
            force: true,
            overwrite_id: None,
        },
    )
    .unwrap();

    let row: (i64, String, String) = connection
        .query_row(
            "SELECT revision, content, state FROM memory_revisions WHERE memory_id=?1",
            [id],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )
        .unwrap();
    assert_eq!(
        row,
        (1, "revision baseline".to_owned(), "active".to_owned())
    );
}

#[test]
fn remember_rejects_id_overwrite_instead_of_bypassing_revisions() {
    let (_directory, connection) = database();
    let id = store::remember_at(
        &connection,
        &universal(),
        "original",
        "note",
        "",
        RememberOptions {
            topic_key: None,
            force: true,
            overwrite_id: None,
        },
    )
    .unwrap();

    let failure = store::remember_at(
        &connection,
        &universal(),
        "replacement",
        "note",
        "",
        RememberOptions {
            topic_key: None,
            force: true,
            overwrite_id: Some(id),
        },
    )
    .unwrap_err()
    .to_string();
    assert!(failure.contains("remember only inserts"), "{failure}");
    assert_eq!(
        connection
            .query_row("SELECT content FROM memories WHERE id=?1", [id], |row| {
                row.get::<_, String>(0)
            })
            .unwrap(),
        "original"
    );
    assert_eq!(
        connection
            .query_row(
                "SELECT COUNT(*) FROM memory_revisions WHERE memory_id=?1",
                [id],
                |row| row.get::<_, i64>(0)
            )
            .unwrap(),
        1
    );
}

#[test]
fn revise_is_idempotent_for_the_same_operation_and_rejects_a_conflict() {
    let (_directory, connection) = database();
    let id = store::remember_at(
        &connection,
        &universal(),
        "before",
        "note",
        "",
        RememberOptions {
            topic_key: None,
            force: true,
            overwrite_id: None,
        },
    )
    .unwrap();
    let request = revision::RevisionRequest::edit(id, universal(), 1, "op-1", "after");
    let first = revision::revise(&connection, &request).unwrap();
    let replay = revision::revise(&connection, &request).unwrap();
    assert_eq!(first, replay);
    assert_eq!(
        connection
            .query_row(
                "SELECT COUNT(*) FROM memory_revisions WHERE memory_id=?1",
                [id],
                |row| row.get::<_, i64>(0)
            )
            .unwrap(),
        2
    );

    let conflict = revision::RevisionRequest::edit(id, universal(), 1, "op-1", "other");
    assert!(revision::revise(&connection, &conflict).is_err());
}

#[test]
fn lifecycle_actions_write_revision_states_and_verify_requires_evidence() {
    let (_directory, connection) = database();
    let id = store::remember_at(
        &connection,
        &universal(),
        "lifecycle baseline",
        "note",
        "",
        RememberOptions {
            topic_key: None,
            force: true,
            overwrite_id: None,
        },
    )
    .unwrap();

    let review = revision::RevisionRequest::mark_review(id, universal(), 1, "op-review");
    let review_receipt = revision::revise(&connection, &review).unwrap();
    assert_eq!(review_receipt.revision, 2);
    assert_eq!(review_receipt.state, "needs_review");
    let edit =
        revision::RevisionRequest::edit(id, universal(), 2, "op-edit-review", "edited pending");
    assert!(revision::revise(&connection, &edit).is_err());

    let verify = revision::RevisionRequest::verify(id, universal(), 2, "op-verify", "evidence");
    let verify_receipt = revision::revise(&connection, &verify).unwrap();
    assert_eq!(verify_receipt.state, "active");
    assert_eq!(
        revision::history(&connection, id, &universal())
            .unwrap()
            .len(),
        3
    );

    let missing_evidence =
        revision::RevisionRequest::verify(id, universal(), 3, "op-no-evidence", "");
    assert!(revision::revise(&connection, &missing_evidence).is_err());
}

#[test]
fn restore_uses_historical_body_and_requires_explicit_replacement_version() {
    let (_directory, connection) = database();
    let insert = |body| {
        store::remember_at(
            &connection,
            &universal(),
            body,
            "note",
            "",
            RememberOptions {
                topic_key: None,
                force: true,
                overwrite_id: None,
            },
        )
        .unwrap()
    };
    let id = insert("historical body");
    let replacement = insert("replacement body");
    revision::revise(
        &connection,
        &revision::RevisionRequest::edit(id, universal(), 1, "edit", "changed body"),
    )
    .unwrap();
    let mut supersede =
        revision::RevisionRequest::supersede(id, universal(), 2, "supersede", replacement);
    assert!(revision::revise(&connection, &supersede).is_err());
    supersede.target_revision = Some(1);
    revision::revise(&connection, &supersede).unwrap();
    let restored = revision::revise(
        &connection,
        &revision::RevisionRequest::restore(id, universal(), 3, "restore", 1),
    )
    .unwrap();
    assert_eq!(
        (restored.state.as_str(), restored.content_hash),
        ("needs_review", revision::content_hash("historical body"))
    );
    let mut verify =
        revision::RevisionRequest::verify(id, universal(), 4, "verify", "confirmed directly");
    assert!(revision::revise(&connection, &verify).is_err());
    verify.target_memory_id = Some(replacement);
    verify.target_revision = Some(1);
    assert_eq!(
        revision::revise(&connection, &verify).unwrap().state,
        "active"
    );
    assert_ne!(
        revision::history(&connection, replacement, &universal()).unwrap()[0].state,
        "active"
    );
    assert_eq!(
        connection
            .query_row("SELECT COUNT(*) FROM memory_links", [], |r| r
                .get::<_, i64>(0))
            .unwrap(),
        0
    );
}

#[test]
fn cli_revision_read_history_and_forget_are_exact_and_confirmed() {
    use std::{
        io::Write,
        process::{Command, Stdio},
    };
    let (directory, connection) = database();
    let id = store::remember_at(
        &connection,
        &universal(),
        "sentinelbefore",
        "note",
        "",
        RememberOptions {
            topic_key: None,
            force: true,
            overwrite_id: None,
        },
    )
    .unwrap();
    let id_arg = id.to_string();
    let run = |args: &[&str], input: &str| {
        let mut child = Command::new(env!("CARGO_BIN_EXE_memocap"))
            .env("MEMOCAP_HOME", directory.path())
            .env("MEMOCAP_DB", directory.path().join("memory.db"))
            .args(args)
            .arg("--json")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        child
            .stdin
            .take()
            .unwrap()
            .write_all(input.as_bytes())
            .unwrap();
        let output = child.wait_with_output().unwrap();
        let value: serde_json::Value = serde_json::from_slice(&output.stdout)
            .unwrap_or_else(|_| panic!("{}", String::from_utf8_lossy(&output.stderr)));
        (output.status.success(), value)
    };
    let (ok, read) = run(&["read", &id_arg, "--placement", "universal"], "");
    assert!(ok, "{read}");
    assert_eq!(read["results"][0]["revision"], 1);
    let (ok, preview) = run(
        &["forget", &id_arg, "--placement", "universal", "--preview"],
        "",
    );
    assert!(ok, "{preview}");
    let stale = preview["forget_preview"]["digest"].as_str().unwrap();
    assert!(!run(&["forget", &id_arg, "--universal"], "").0);
    let (_, revised) = run(
        &[
            "revise",
            &id_arg,
            "--placement",
            "universal",
            "--expected-revision",
            "1",
            "--action",
            "edit",
            "--operation-id",
            "00000000-0000-0000-0000-000000000801",
        ],
        r#"{"reason":"correction","body":"sentinelafter"}"#,
    );
    assert_eq!(revised["revision_result"]["revision"], 2, "{revised}");
    connection
        .execute("DELETE FROM activity_events", [])
        .unwrap();
    let (ok, result) = run(
        &[
            "operation",
            "result",
            "00000000-0000-0000-0000-000000000801",
        ],
        "",
    );
    assert!(ok, "{result}");
    assert_eq!(result["revision_result"], revised["revision_result"]);
    let (_, history) = run(&["history", &id_arg, "--placement", "universal"], "");
    assert_eq!(history["revisions"][0]["content"], "sentinelafter");
    assert_eq!(history["revisions"][1]["content"], "sentinelbefore");
    let confirm = |digest| {
        run(
            &[
                "forget",
                &id_arg,
                "--placement",
                "universal",
                "--confirm",
                digest,
                "--expected-revision",
                "2",
                "--operation-id",
                "00000000-0000-0000-0000-000000000802",
            ],
            "",
        )
    };
    assert!(!confirm(stale).0);
    let (ok, preview) = run(
        &["forget", &id_arg, "--placement", "universal", "--preview"],
        "",
    );
    assert!(ok, "{preview}");
    let digest = preview["forget_preview"]["digest"].as_str().unwrap();
    assert!(confirm(digest).0);
    assert!(confirm(digest).0);
    let (_, result) = run(
        &[
            "operation",
            "result",
            "00000000-0000-0000-0000-000000000802",
        ],
        "",
    );
    assert_eq!(result["mutation_code"], "committed");
    assert!(result.get("revision_result").is_none());
    for sql in ["SELECT count(*) FROM memories","SELECT count(*) FROM memory_revisions","SELECT count(*) FROM memories_fts WHERE memories_fts MATCH 'sentinelafter OR sentinelbefore'"] {
        assert_eq!(connection.query_row(sql,[],|r| r.get::<_,i64>(0)).unwrap(),0, "{sql}");
    }
    assert!(
        store::remember_at(
            &connection,
            &universal(),
            "new memory",
            "note",
            "",
            RememberOptions {
                topic_key: None,
                force: true,
                overwrite_id: None
            }
        )
        .unwrap()
            > id
    );
}

#[test]
fn forget_rejects_dependencies_and_binds_related_candidate_rows() {
    let (_directory, connection) = database();
    let insert = |body| {
        store::remember_at(
            &connection,
            &universal(),
            body,
            "note",
            "",
            RememberOptions {
                topic_key: None,
                force: true,
                overwrite_id: None,
            },
        )
        .unwrap()
    };
    let target = insert("target sentinel");
    let dependent = insert("dependent sentinel");
    connection.execute("INSERT INTO candidates(id,source_event,input_fingerprint,policy,trigger,preview_version,suggestion,conditions,target_memory_id,status,created_at) VALUES ('c','event','hash','policy','explicit',1,'candidate sentinel','{}',?1,'pending','now')",[target]).unwrap();
    connection
        .execute(
            "INSERT INTO memory_links VALUES (?1,'reference',?2)",
            [dependent, target],
        )
        .unwrap();
    let preview = revision::forget::preview(&connection, target, &universal()).unwrap();
    assert_eq!(preview.external_dependencies, 1);
    assert!(revision::forget::confirm(
        &connection,
        target,
        &universal(),
        1,
        &preview.digest,
        "remove"
    )
    .is_err());
    connection.execute("DELETE FROM memory_links", []).unwrap();
    let preview = revision::forget::preview(&connection, target, &universal()).unwrap();
    connection
        .execute("UPDATE candidates SET suggestion='different sentinel'", [])
        .unwrap();
    assert!(revision::forget::confirm(
        &connection,
        target,
        &universal(),
        1,
        &preview.digest,
        "remove"
    )
    .is_err());
    let preview = revision::forget::preview(&connection, target, &universal()).unwrap();
    assert_eq!(preview.candidates, 1);
    assert!(!revision::forget::confirm(
        &connection,
        target,
        &universal(),
        1,
        &preview.digest,
        "remove"
    )
    .unwrap());
    assert_eq!(
        connection
            .query_row("SELECT count(*) FROM candidates", [], |row| row
                .get::<_, i64>(0))
            .unwrap(),
        0
    );
}

#[test]
fn inactive_revisions_remain_addressable_without_being_recalled_or_shadowing() {
    use memocap::{discovery::Discovery, scope::RepositoryId};
    let (_directory, connection) = database();
    let repository: RepositoryId = format!("repository:{}", "a".repeat(64)).parse().unwrap();
    let local = PlacementId::Repository(repository.clone());
    let options = || RememberOptions {
        topic_key: Some("visibility"),
        force: true,
        overwrite_id: None,
    };
    let saved = store::remember_at(
        &connection,
        &local,
        "visibility local",
        "note",
        "",
        options(),
    )
    .unwrap();
    let fallback = store::remember_at(
        &connection,
        &universal(),
        "visibility global",
        "note",
        "",
        options(),
    )
    .unwrap();
    revision::revise(
        &connection,
        &revision::RevisionRequest::mark_review(saved, local.clone(), 1, "review-local"),
    )
    .unwrap();

    let sources = store::visible_sources(&connection, &repository).unwrap();
    let query = store::RecallOptions {
        query: "visibility",
        limit: 10,
        kind: None,
        max_chars: None,
        match_mode: store::MatchMode::All,
    };
    assert_eq!(
        store::recall_discovery(&connection, &Discovery::Library, query)
            .unwrap()
            .iter()
            .map(|row| row.memory.id)
            .collect::<Vec<_>>(),
        [fallback]
    );
    assert_eq!(
        store::recall_visible(&connection, &sources, "visibility", 10, None, None)
            .unwrap()
            .iter()
            .map(|row| row.memory.id)
            .collect::<Vec<_>>(),
        [fallback]
    );
    assert!(
        store::recall_at(&connection, &local, "visibility", 10, None, None)
            .unwrap()
            .is_empty()
    );
    assert_eq!(
        store::visible_status(&connection, &sources)
            .unwrap()
            .effective_total,
        1
    );
    assert_eq!(
        store::visible_status(&connection, &sources)
            .unwrap()
            .addressable_total,
        2
    );
    assert_eq!(
        revision::current(&connection, saved, &local).unwrap().state,
        "needs_review"
    );
}

#[test]
fn transfer_replay_preserves_committed_result_after_detach_and_move_keeps_history() {
    use memocap::store::{CopyMoveAction, CopyMoveInput, CopyMoveRequest};
    let (_directory, mut connection) = database();
    let repository = format!("repository:{}", "a".repeat(64)).parse().unwrap();
    let domain = "history-destination".parse().unwrap();
    store::create_domain(&mut connection, &domain).unwrap();
    store::attach_domain(&mut connection, &repository, &domain, None).unwrap();
    let destination = PlacementId::Domain(domain.clone());
    let id = store::remember_at(
        &connection,
        &universal(),
        "move history first",
        "note",
        "",
        RememberOptions {
            topic_key: None,
            force: true,
            overwrite_id: None,
        },
    )
    .unwrap();
    revision::revise(
        &connection,
        &revision::RevisionRequest::edit(
            id,
            universal(),
            1,
            "move-history-edit",
            "move history second",
        ),
    )
    .unwrap();
    let request = CopyMoveRequest::prepare(
        repository.clone(),
        CopyMoveInput {
            action: CopyMoveAction::Move,
            memory_id: id,
            from: universal(),
            to: destination.clone(),
            operation_id: None,
            applicability_note: None,
        },
    )
    .unwrap();
    store::copy_move(&mut connection, request.clone()).unwrap();
    assert!(revision::history(&connection, id, &universal()).is_err());
    assert_eq!(
        revision::history(&connection, id, &destination)
            .unwrap()
            .iter()
            .map(|entry| entry.revision)
            .collect::<Vec<_>>(),
        [3, 2, 1]
    );
    store::detach_domain(&mut connection, &repository, &domain).unwrap();
    let replayed = store::copy_move(&mut connection, request).unwrap();
    assert_eq!(replayed.memory_id, id);
    assert_eq!(
        connection
            .query_row(
                "SELECT count(*) FROM memory_revisions WHERE memory_id=?1",
                [id],
                |row| row.get::<_, i64>(0)
            )
            .unwrap(),
        3
    );
}

#[test]
fn restore_after_move_reads_history_from_the_original_placement() {
    use memocap::store::{CopyMoveAction, CopyMoveInput, CopyMoveRequest};
    let (_directory, mut connection) = database();
    let repository = format!("repository:{}", "b".repeat(64)).parse().unwrap();
    let domain = "restore-destination".parse().unwrap();
    store::create_domain(&mut connection, &domain).unwrap();
    store::attach_domain(&mut connection, &repository, &domain, None).unwrap();
    let destination = PlacementId::Domain(domain.clone());
    let id = store::remember_at(
        &connection,
        &universal(),
        "original body",
        "note",
        "",
        RememberOptions {
            topic_key: None,
            force: true,
            overwrite_id: None,
        },
    )
    .unwrap();
    revision::revise(
        &connection,
        &revision::RevisionRequest::edit(id, universal(), 1, "move-edit", "edited body"),
    )
    .unwrap();
    let request = CopyMoveRequest::prepare(
        repository,
        CopyMoveInput {
            action: CopyMoveAction::Move,
            memory_id: id,
            from: universal(),
            to: destination.clone(),
            operation_id: None,
            applicability_note: None,
        },
    )
    .unwrap();
    store::copy_move(&mut connection, request).unwrap();

    let receipt = revision::revise(
        &connection,
        &revision::RevisionRequest::restore(id, destination.clone(), 3, "move-restore", 1),
    )
    .unwrap();
    assert_eq!(receipt.revision, 4);
    assert_eq!(receipt.state, "needs_review");
    let current = revision::current(&connection, id, &destination).unwrap();
    assert_eq!(current.content, "original body");
    assert_eq!(current.state, "needs_review");
}

#[test]
fn remember_request_replays_core_result_even_if_activity_failed() {
    use memocap::{activity::ActivityBackend, operation};
    use serde_json::json;
    let (directory, connection) = database();
    let path = directory.path().join("memory.db");
    connection.execute_batch("CREATE TRIGGER fail_activity BEFORE INSERT ON activity_events BEGIN SELECT RAISE(ABORT,'activity unavailable'); END;").unwrap();
    let mut wire = json!({
        "operation_id":"00000000-0000-0000-0000-000000000901",
        "targets":[{"repository_id":format!("repository:{}", "a".repeat(64)),"canonical_path":null,"identity_source":"explicit","placements":[]}],
        "command":{"operation":"remember","content":"idempotent insert","kind":"note","tags":"","force":true,"placement":"universal"}
    });
    let run = |value: &serde_json::Value| {
        operation::execute(
            &path,
            &serde_json::from_value(value.clone()).unwrap(),
            ActivityBackend::Local,
        )
    };
    let first = run(&wire);
    assert!(first.succeeded(), "{:?}", first.error);
    assert_eq!(first.activity_status, "failed");
    let replay = run(&wire);
    assert!(replay.succeeded(), "{:?}", replay.error);
    assert_eq!(replay.returned_ids, first.returned_ids);
    assert_eq!(replay.activity_status, "not_requested");
    wire["command"]["content"] = json!("different request");
    assert!(!run(&wire).succeeded());
    assert_eq!(
        connection
            .query_row("SELECT count(*) FROM memories", [], |row| row
                .get::<_, i64>(0))
            .unwrap(),
        1
    );
    assert_eq!(
        connection
            .query_row("SELECT count(*) FROM memory_revisions", [], |row| row
                .get::<_, i64>(0))
            .unwrap(),
        1
    );
}

#[test]
fn stale_revision_cannot_reenter_after_an_aba_restore() {
    let (_directory, connection) = database();
    let id = store::remember_at(
        &connection,
        &universal(),
        "aba original",
        "note",
        "",
        RememberOptions {
            topic_key: None,
            force: true,
            overwrite_id: None,
        },
    )
    .unwrap();
    revision::revise(
        &connection,
        &revision::RevisionRequest::edit(id, universal(), 1, "aba-edit", "aba changed"),
    )
    .unwrap();
    revision::revise(
        &connection,
        &revision::RevisionRequest::restore(id, universal(), 2, "aba-restore", 1),
    )
    .unwrap();

    let stale = revision::RevisionRequest::edit(id, universal(), 1, "aba-stale", "aba stale");
    assert!(revision::revise(&connection, &stale).is_err());
    let unverified =
        revision::RevisionRequest::edit(id, universal(), 3, "aba-unverified", "aba unverified");
    assert!(revision::revise(&connection, &unverified).is_err());
    assert_eq!(
        revision::current(&connection, id, &universal())
            .unwrap()
            .content,
        "aba original"
    );
    assert_eq!(
        connection
            .query_row(
                "SELECT COUNT(*) FROM memory_revisions WHERE memory_id=?1",
                [id],
                |row| row.get::<_, i64>(0)
            )
            .unwrap(),
        3
    );
}

#[test]
fn revision_failure_rolls_back_memory_revision_and_fts_together() {
    let (_directory, connection) = database();
    let id = store::remember_at(
        &connection,
        &universal(),
        "rollback before",
        "note",
        "",
        RememberOptions {
            topic_key: None,
            force: true,
            overwrite_id: None,
        },
    )
    .unwrap();
    connection
        .execute_batch("CREATE TRIGGER fail_revision BEFORE INSERT ON memory_revisions WHEN new.revision=2 BEGIN SELECT RAISE(ABORT,'injected revision failure'); END;")
        .unwrap();

    let error = revision::revise(
        &connection,
        &revision::RevisionRequest::edit(id, universal(), 1, "rollback-edit", "rollback after"),
    )
    .unwrap_err()
    .to_string();
    assert!(error.contains("injected revision failure"), "{error}");
    assert_eq!(
        store::memory_by_id(&connection, id)
            .unwrap()
            .unwrap()
            .content,
        "rollback before"
    );
    assert_eq!(
        revision::history(&connection, id, &universal())
            .unwrap()
            .len(),
        1
    );
    assert_eq!(
        store::recall_at(&connection, &universal(), "rollback before", 10, None, None)
            .unwrap()
            .len(),
        1
    );
    assert!(
        store::recall_at(&connection, &universal(), "rollback after", 10, None, None)
            .unwrap()
            .is_empty()
    );
}
