mod support;

use rusqlite::{Connection, OpenFlags};
use serde_json::{json, Value};
use std::{
    fs,
    io::ErrorKind,
    path::Path,
    process::{Command, Stdio},
};
use support::v010::{Fixture, ALIAS, NEXT_STEP, TRIAL};

fn placement(receipt: &Value) -> String {
    receipt["results"][0]["memory"]["placement"]
        .as_str()
        .or_else(|| receipt["searched_placements"][0].as_str())
        .expect("CLI receipt has a placement")
        .to_owned()
}

fn count_memories(fixture: &Fixture) -> i64 {
    Connection::open_with_flags(&fixture.database, OpenFlags::SQLITE_OPEN_READ_ONLY)
        .unwrap()
        .query_row("SELECT COUNT(*) FROM memories", [], |row| row.get(0))
        .unwrap()
}

fn assert_exact_read(fixture: &Fixture, cwd: &Path, id: i64, expected: (&str, &str)) -> Value {
    let (origin, body) = expected;
    let receipt = fixture.json(
        cwd,
        &["read", &id.to_string(), "--placement", origin, "--json"],
        true,
    );
    let memory = &receipt["results"][0]["memory"];
    assert_eq!(receipt["status"], "ok", "{receipt}");
    assert_eq!(receipt["returned_ids"], serde_json::json!([id]));
    assert_eq!(memory["id"], id);
    assert_eq!(memory["placement"], origin);
    assert_eq!(memory["content"], body);
    receipt["results"][0].clone()
}

fn revise(fixture: &Fixture, cwd: &Path, exact: &Value, body: &str, key: &str) -> Value {
    let output = fixture.input(
        cwd,
        &[
            "revise",
            &exact["memory"]["id"].to_string(),
            "--placement",
            exact["memory"]["placement"].as_str().unwrap(),
            "--expected-revision",
            &exact["revision"].to_string(),
            "--expected-hash",
            exact["content_hash"].as_str().unwrap(),
            "--action",
            "edit",
            "--operation-id",
            key,
            "--json",
        ],
        &json!({"reason":"explicit synthetic correction", "body":body}),
    );
    assert!(output.status.success(), "{output:?}");
    serde_json::from_slice(&output.stdout).unwrap()
}

fn preflight(program: &str, home: &Path) -> Command {
    let mut command = Command::new(program);
    command
        .env_clear()
        .current_dir(home)
        .env("HOME", home)
        .env("PATH", home)
        .env("MEMOCAP_HOME", home)
        .env("MEMOCAP_DB", home.join("core.db"));
    command
}

#[test]
fn version_probe_cannot_spawn_memocap_on_an_empty_path() {
    let home = tempfile::tempdir().unwrap();
    let error = preflight("memocap", home.path())
        .arg("--version")
        .output()
        .expect_err("the empty synthetic PATH must not resolve memocap");
    assert_eq!(error.kind(), ErrorKind::NotFound);
}

#[test]
fn read_only_status_reports_missing_and_refuses_an_uninitialized_file() {
    let home = tempfile::tempdir().unwrap();
    let mut cli = preflight(env!("CARGO_BIN_EXE_memocap"), home.path());
    cli.args(["status", "--read-only", "--json"]);
    let missing = cli.output().unwrap();
    assert!(missing.status.success(), "{missing:?}");
    let receipt: Value = serde_json::from_slice(&missing.stdout).unwrap();
    assert_eq!(receipt["status"], "ok");
    assert_eq!(receipt["inspection"]["core_status"], "not_initialized");
    assert_eq!(receipt["inspection"]["schema_version"], Value::Null);
    assert_eq!(fs::read_dir(home.path()).unwrap().count(), 0);

    let database = home.path().join("core.db");
    fs::File::create(&database).unwrap();
    let uninitialized = cli.output().unwrap();
    assert_eq!(uninitialized.status.code(), Some(1), "{uninitialized:?}");
    let receipt: Value = serde_json::from_slice(&uninitialized.stdout).unwrap();
    assert_eq!(receipt["status"], "failed");
    assert_eq!(receipt["inspection"], Value::Null);
    assert_eq!(fs::metadata(database).unwrap().len(), 0);
    assert_eq!(fs::read_dir(home.path()).unwrap().count(), 1);
}

#[test]
fn read_only_status_denies_each_legacy_config_before_opening_a_database() {
    for name in ["MEMOCAP_ADDR", "MEMOCAP_URL", "MEMOCAP_ADDRESS"] {
        let home = tempfile::tempdir().unwrap();
        let address = "http://legacy-example.invalid/synthetic-marker";
        let output = preflight(env!("CARGO_BIN_EXE_memocap"), home.path())
            .env(name, address)
            .args(["status", "--read-only", "--json"])
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(1), "{name}: {output:?}");
        assert!(output.stdout.is_empty(), "{name}: {output:?}");
        let error = String::from_utf8(output.stderr).unwrap();
        assert!(error.contains("legacy remote configuration is unsupported"));
        assert!(error.contains("unset MEMOCAP_ADDR, MEMOCAP_URL, and MEMOCAP_ADDRESS"));
        assert!(!error.contains("synthetic-marker"));
        assert_eq!(fs::read_dir(home.path()).unwrap().count(), 0);
    }
}

#[test]
fn discarded_write_response_can_be_reconciled_by_exact_placement_and_id() {
    let (fixture, _) = Fixture::pre_save();
    let repo = &fixture.repos.console;
    let body = "lost-response-marker: verify the synthetic settlement receipt";
    let query = [
        "recall",
        "lost-response-marker",
        "--placement",
        TRIAL,
        "--match",
        "any",
        "--json",
    ];
    assert_eq!(fixture.json(repo, &query, true)["status"], "empty");
    let before = count_memories(&fixture);

    // Lose the actual response at the process boundary, not the database commit.
    fixture
        .command(repo)
        .args(["remember", body, "--domain", "trial", "--json"])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .expect("spawn and wait for the isolated CLI");

    let candidate = fixture.json(repo, &query, true);
    let ids = candidate["returned_ids"].as_array().unwrap();
    assert_eq!(candidate["status"], "ok");
    assert_eq!(candidate["searched_placements"], serde_json::json!([TRIAL]));
    assert_eq!(ids.len(), 1, "{candidate}");
    let id = ids[0].as_i64().unwrap();
    assert_exact_read(&fixture, repo, id, (TRIAL, body));
    assert_eq!(count_memories(&fixture), before + 1);
}

#[test]
fn activity_failure_preserves_committed_insert_and_same_id_update() {
    let (fixture, _) = Fixture::pre_save();
    let repo = &fixture.repos.console;
    let before = count_memories(&fixture);
    memocap::store::open(&fixture.database)
        .unwrap()
        .execute_batch("CREATE TRIGGER reject_activity BEFORE INSERT ON activity_events BEGIN SELECT RAISE(FAIL,'injected activity failure'); END;")
        .unwrap();

    let original = "activity failure: original synthetic receipt";
    let inserted = fixture.json(
        repo,
        &["remember", original, "--domain", "trial", "--json"],
        true,
    );
    let id = inserted["returned_ids"][0].as_i64().unwrap();
    assert_eq!(inserted["status"], "inserted");
    assert_eq!(inserted["returned_ids"], serde_json::json!([id]));
    assert_eq!(inserted["activity_status"], "failed");
    assert!(inserted["warning"].is_string());
    let exact = assert_exact_read(&fixture, repo, id, (TRIAL, original));
    assert_eq!(count_memories(&fixture), before + 1);

    // A distinct, explicitly targeted update, not a replay of the insert.
    let revised = "activity failure: revised synthetic receipt";
    let key = "00000000-0000-4000-8000-000000000011";
    let updated = revise(&fixture, repo, &exact, revised, key);
    assert_eq!(updated["status"], "updated");
    assert_eq!(updated["returned_ids"], serde_json::json!([id]));
    assert_eq!(updated["activity_status"], "failed");
    assert!(updated["warning"].is_string());
    let read = assert_exact_read(&fixture, repo, id, (TRIAL, revised));
    assert_eq!(read["revision"], 2);
    let result = fixture.json(repo, &["operation", "result", key, "--json"], true);
    assert_eq!(result["revision_result"], updated["revision_result"]);
    assert_eq!(count_memories(&fixture), before + 1);
}

#[test]
fn skill_saves_reads_and_updates_one_explicit_memory() {
    let (fixture, _) = Fixture::pre_save();
    let repo = &fixture.repos.console;
    let version = fixture.command(repo).arg("--version").output().unwrap();
    assert!(version.status.success(), "{version:?}");
    assert_eq!(
        String::from_utf8_lossy(&version.stdout).trim(),
        "memocap 0.11.0"
    );
    let status = fixture.json(repo, &["status", "--read-only", "--json"], true);
    assert_eq!(status["status"], "ok");
    assert_eq!(status["inspection"]["core_status"], "ready");
    assert_eq!(status["inspection"]["schema_version"], "2.4");
    let scope = fixture.json(repo, &["scope", "resolve", "--json"], true);
    assert_eq!(scope["status"], "ok");

    let body = fixture.repos.task_body();
    let inserted = fixture.json(repo, &["remember", &body, "--json"], true);
    assert_eq!(inserted["status"], "inserted");
    let id = inserted["returned_ids"][0].as_i64().unwrap();
    let origin = placement(&inserted);
    let read = fixture.json(
        repo,
        &["read", &id.to_string(), "--placement", &origin, "--json"],
        true,
    );
    assert_eq!(read["status"], "ok");
    assert_eq!(read["returned_ids"], serde_json::json!([id]));
    assert_eq!(read["results"][0]["memory"]["id"], id);
    assert_eq!(read["results"][0]["memory"]["content"], body);
    assert_eq!(read["results"][0]["memory"]["placement"], origin);

    let updated_body = format!("{body}；更新：{NEXT_STEP}");
    let updated = revise(
        &fixture,
        repo,
        &read["results"][0],
        &updated_body,
        "00000000-0000-4000-8000-000000000012",
    );
    assert_eq!(updated["status"], "updated");
    assert_eq!(updated["returned_ids"], serde_json::json!([id]));
    assert_eq!(updated["revision_result"]["revision"], 2);
    assert_eq!(count_memories(&fixture), 7);
    let read_updated = fixture.json(
        repo,
        &["read", &id.to_string(), "--placement", &origin, "--json"],
        true,
    );
    assert_eq!(
        read_updated["results"][0]["memory"]["content"],
        updated_body
    );
    assert_eq!(read_updated["results"][0]["revision"], 2);
}

#[test]
fn skill_resumes_across_worktrees_and_keeps_domain_exact() {
    let (fixture, seeds) = Fixture::pre_save();
    let repo = &fixture.repos.console;
    let body = fixture.repos.task_body();
    let inserted = fixture.json(
        repo,
        &["remember", &body, "--domain", "trial", "--json"],
        true,
    );
    let id = inserted["returned_ids"][0].as_i64().unwrap();
    assert_eq!(inserted["status"], "inserted");
    assert_eq!(placement(&inserted), TRIAL);
    let task_only = fixture.copy_with_task();
    let (with_conflict, e) = fixture.copy_with_conflict();
    assert_eq!(count_memories(&fixture), 7);
    assert_eq!(count_memories(&task_only), 7);
    assert_eq!(count_memories(&with_conflict), 8);

    for cwd in [repo, &fixture.repos.branch, &fixture.repos.detached_nested] {
        let query = ["recall", "trial-credit", "--match", "any", "--json"];
        assert_eq!(
            task_only.json(cwd, &query, true)["returned_ids"],
            serde_json::json!([id])
        );
        let resumed = with_conflict.json(cwd, &query, true);
        assert_eq!(resumed["status"], "ok");
        assert_eq!(ids(&resumed), [id, e]);
        assert_exact_read(&with_conflict, cwd, id, (TRIAL, &body));
    }
    assert_exact_read(&task_only, repo, id, (TRIAL, &body));
    let other_scope = with_conflict.json(
        &with_conflict.repos.other,
        &["scope", "resolve", "--json"],
        true,
    );
    let other_origin = other_scope["targets"][0]["repository_id"].as_str().unwrap();
    let exact_e = with_conflict.json(
        repo,
        &[
            "read",
            &e.to_string(),
            "--placement",
            other_origin,
            "--json",
        ],
        true,
    );
    assert_eq!(exact_e["returned_ids"], serde_json::json!([e]));
    let memory_e = &exact_e["results"][0]["memory"];
    assert_eq!(memory_e["id"], e);
    assert_eq!(memory_e["placement"], other_origin);
    assert!(memory_e["content"]
        .as_str()
        .unwrap()
        .contains("另一仓的独立任务"));

    let domain = with_conflict.json(
        repo,
        &[
            "recall",
            ALIAS,
            "--placement",
            TRIAL,
            "--match",
            "any",
            "--json",
        ],
        true,
    );
    assert_eq!(domain["status"], "ok");
    assert_eq!(domain["searched_placements"], serde_json::json!([TRIAL]));
    assert_eq!(domain["returned_ids"], serde_json::json!([id]));
    assert_eq!(domain["results"][0]["memory"]["placement"], TRIAL);

    let related = task_only.json(
        repo,
        &["recall", "CreditPending", "--match", "any", "--json"],
        true,
    );
    assert_eq!(ids(&related), [seeds.d, seeds.b, seeds.c]);
    let convention = with_conflict.json(
        repo,
        &["recall", "跨仓约定", "--placement", TRIAL, "--json"],
        true,
    );
    assert_eq!(
        convention["returned_ids"],
        serde_json::json!([seeds.convention])
    );
    assert_exact_read(
        &with_conflict,
        repo,
        seeds.convention,
        (
            TRIAL,
            &format!(
                "跨仓约定：引用 console、benefits、settlement 的回执时同时标明环境和版本。样本 {}",
                fixture.repos.marker
            ),
        ),
    );
}

fn ids(receipt: &Value) -> Vec<i64> {
    let mut ids: Vec<_> = receipt["returned_ids"]
        .as_array()
        .unwrap()
        .iter()
        .map(|id| id.as_i64().unwrap())
        .collect();
    ids.sort_unstable();
    ids
}

#[test]
fn skill_reads_universal_preference_and_correction() {
    let (fixture, seeds) = Fixture::pre_save();
    for (query, id, text) in [
        ("个人偏好", seeds.preference, "个人偏好：先给结论再列证据。"),
        (
            "明确纠正",
            seeds.correction,
            "明确纠正：空结果不是执行失败。",
        ),
    ] {
        let receipt = fixture.json(
            &fixture.repos.console,
            &["recall", query, "--match", "any", "--universal", "--json"],
            true,
        );
        assert_eq!(receipt["status"], "ok");
        assert_eq!(receipt["returned_ids"], serde_json::json!([id]));
        assert!(receipt["results"]
            .as_array()
            .unwrap()
            .iter()
            .all(|result| { result["memory"]["placement"] == "universal" }));
        let body = format!("{text}样本 {}", fixture.repos.marker);
        assert_exact_read(&fixture, &fixture.repos.console, id, ("universal", &body));
    }
}

#[test]
fn skill_reports_truncation_and_does_not_retry_literal_content() {
    let (fixture, _) = Fixture::pre_save();
    let body = "literal ; $(touch SHOULD_NOT_EXIST) `quoted`\nsecond line";
    let inserted = fixture.json(
        &fixture.repos.console,
        &["remember", body, "--tags", "literal", "--json"],
        true,
    );
    assert_eq!(inserted["status"], "inserted");
    let id = inserted["returned_ids"][0].as_i64().unwrap();
    let origin = placement(&inserted);
    let recalled = fixture.json(
        &fixture.repos.console,
        &[
            "recall",
            "literal",
            "--match",
            "any",
            "--max-chars",
            "1",
            "--json",
        ],
        true,
    );
    assert_eq!(recalled["truncated"], true);
    assert!(recalled["returned_ids"].as_array().unwrap().is_empty());
    let read = fixture.json(
        &fixture.repos.console,
        &["read", &id.to_string(), "--placement", &origin, "--json"],
        true,
    );
    assert_eq!(read["results"][0]["memory"]["content"], body);
    assert_eq!(count_memories(&fixture), 7);
}

#[test]
fn skill_rejects_wrong_placement_without_writing() {
    let (fixture, _) = Fixture::pre_save();
    let output = fixture
        .command(&fixture.repos.console)
        .args(["recall", ALIAS, "--placement", "domain:missing", "--json"])
        .output()
        .unwrap();
    assert!(output.status.success());
    let receipt: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(receipt["status"], "empty");
    assert_eq!(count_memories(&fixture), 6);
}
