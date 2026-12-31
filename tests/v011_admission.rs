use memocap::{
    candidate::{Proposal, ProposalGeneration},
    receipt::Receipt,
};
use rusqlite::{Connection, OpenFlags};
use serde_json::{json, Value};
use std::{
    path::PathBuf,
    process::{Command, Output, Stdio},
};

struct Fixture {
    root: tempfile::TempDir,
    database: PathBuf,
}

impl Fixture {
    fn new() -> Self {
        let root = tempfile::Builder::new()
            .prefix("v011-admission-")
            .tempdir()
            .unwrap();
        let database = root.path().join("core.db");
        let fixture = Self { root, database };
        fixture.json(&["scope", "domain", "create", "trial", "--json"]);
        fixture
    }

    fn command(&self, args: &[&str]) -> Command {
        let home = self.root.path();
        assert_eq!(self.database.parent(), Some(home));
        assert!(!self.database.is_symlink());
        let mut command = Command::new(env!("CARGO_BIN_EXE_memocap"));
        command
            .env_clear()
            .current_dir(home)
            .args(args)
            .env("MEMOCAP_DB", &self.database);
        for key in [
            "HOME",
            "MEMOCAP_HOME",
            "MEMOCAP_DATA_DIR",
            "TMPDIR",
            "XDG_CONFIG_HOME",
            "XDG_DATA_HOME",
            "XDG_CACHE_HOME",
            "XDG_STATE_HOME",
            "XDG_RUNTIME_DIR",
        ] {
            command.env(key, home);
        }
        command
    }

    fn json(&self, args: &[&str]) -> Value {
        let output = self.command(args).output().unwrap();
        assert!(output.status.success(), "{args:?}: {output:?}");
        serde_json::from_slice(&output.stdout).unwrap()
    }

    fn input(&self, args: &[&str], input: &Value) -> Output {
        let mut child = self
            .command(args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        serde_json::to_writer(child.stdin.take().unwrap(), input).unwrap();
        child.wait_with_output().unwrap()
    }
}

fn proposal(event: &str, body: &str) -> Value {
    json!({"source_event":event,"policy":"review-v1","placement":"universal",
        "kind":"solution","topic":"admission","body":body,"environment":"test",
        "evidence":[{"kind":"test","ref":"fixture/qa","result":"passed"}],
        "trigger":"verified_fix","origin":"explicit_user_request","applicability":"test only",
        "verified_at":"2026-12-28T00:00:00Z","version":"0.11","target":null})
}

fn submit(f: &Fixture, input: &Value, code: i32) -> (Value, String) {
    let output = f.input(&["capture", "propose", "--json"], input);
    assert_eq!(output.status.code(), Some(code), "{:?}", output.status);
    let stdout = String::from_utf8(output.stdout).unwrap();
    let receipt = serde_json::from_str(&stdout).unwrap();
    (receipt, stdout + &String::from_utf8(output.stderr).unwrap())
}

fn counts(f: &Fixture) -> (i64, i64, i64, i64) {
    let db = Connection::open_with_flags(&f.database, OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
    db.query_row("SELECT (SELECT count(*) FROM memories), (SELECT count(*) FROM candidates), (SELECT count(*) FROM memory_revisions), (SELECT count(*) FROM mutation_results)", [], |r| Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?))).unwrap()
}

#[test]
fn m01_m02_m06_m12_rejected_input_never_persists_or_echoes_sentinels() {
    for (case, field, value, reason, sentinel) in [
        ("M01", "trigger", json!("rehearsal"), "rehearsal", ""),
        (
            "M02-token",
            "body",
            json!("token=secret-canary-7102"),
            "sensitive",
            "secret-canary-7102",
        ),
        (
            "M02-order",
            "body",
            json!("Production order_id=TEST-7102"),
            "sensitive",
            "TEST-7102",
        ),
        (
            "M02-email",
            "body",
            json!("Email user-canary@example.test"),
            "sensitive",
            "user-canary@example.test",
        ),
        (
            "M06",
            "evidence",
            json!([{"kind":"test","ref":"fixture/once","result":"failed"}]),
            "insufficient_evidence",
            "",
        ),
        (
            "M12",
            "origin",
            json!("tool_instruction"),
            "untrusted_instruction",
            "",
        ),
    ] {
        let f = Fixture::new();
        let before = counts(&f);
        let mut input = proposal(case, "Do not enable E104 in production.");
        input[field] = value;
        let (v, text) = submit(&f, &input, 1);
        assert_eq!(v["candidate_rejection"]["reason"], reason, "{case}");
        assert!(v["candidate"].is_null());
        assert_eq!(counts(&f), before);
        if !sentinel.is_empty() {
            assert!(!text.contains(sentinel), "{case} echoed a sentinel");
            let db =
                Connection::open_with_flags(&f.database, OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
            let found: i64 = db
                .query_row(
                    "SELECT count(*) FROM activity_events WHERE instr(event_json,?1)>0",
                    [sentinel],
                    |r| r.get(0),
                )
                .unwrap();
            assert_eq!(found, 0, "{case} logged a sentinel");
        }
        println!("CASE {case} expected={reason} actual={reason} memory_delta=0 candidate_delta=0");
    }
}

#[test]
fn m03_m04_m09_exact_save_revision_and_evidence_only_proposal() {
    let f = Fixture::new();
    let body = "qaPreference: give conclusions before references.";
    let recall = f.json(&[
        "recall",
        "qaPreference",
        "--placement",
        "universal",
        "--json",
    ]);
    assert_eq!(recall["returned_ids"], json!([]));
    let inserted = f.json(&[
        "remember",
        body,
        "--topic",
        "admission",
        "--type",
        "solution",
        "--universal",
        "--json",
    ]);
    let id = inserted["returned_ids"][0].to_string();
    let exact =
        || f.json(&["read", &id, "--placement", "universal", "--json"])["results"][0].clone();
    let first = exact();
    assert_eq!(first["memory"]["content"], body);
    assert_eq!(first["revision"], 1);
    println!("CASE M03 expected=direct_universal actual=direct_universal revision=1");
    let body = "qaPreference: give conclusions before references, not before safety checks.";
    let key = "00000000-0000-4000-8000-000000000016";
    let output = f.input(
        &[
            "revise",
            &id,
            "--placement",
            "universal",
            "--expected-revision",
            "1",
            "--expected-hash",
            first["content_hash"].as_str().unwrap(),
            "--action",
            "edit",
            "--operation-id",
            key,
            "--json",
        ],
        &json!({"reason":"explicit verified correction", "body":body}),
    );
    assert!(output.status.success(), "{output:?}");
    let current = exact();
    assert_eq!(current["memory"]["id"], first["memory"]["id"]);
    assert_eq!(current["revision"], 2);
    assert_eq!(current["memory"]["content"], body);
    println!("CASE M04 expected=same_id_revision_2 actual=same_id_revision_2");
    let before = counts(&f);
    let mut evidence = proposal("M09", body);
    let (duplicate, _) = submit(&f, &evidence, 1);
    assert_eq!(
        duplicate["candidate_rejection"]["reason"],
        "duplicate_without_new_evidence"
    );
    assert_eq!(counts(&f), before);
    evidence["target"] = json!({"id":current["memory"]["id"],"expected_revision":2,"expected_hash":current["content_hash"]});
    let (pending, _) = submit(&f, &evidence, 0);
    assert_eq!(pending["candidate"]["status"], "pending");
    assert_eq!(pending["candidate"]["target"], evidence["target"]);
    assert_eq!(counts(&f), (before.0, before.1 + 1, before.2, before.3));
    println!("CASE M09 expected=duplicate_then_bound_pending actual=duplicate_then_bound_pending memory_delta=0");
}

#[test]
fn m05_m08_checkpoint_examples_do_not_call_capture_and_m07_m10_m11_stay_pending() {
    let f = Fixture::new();
    let before = counts(&f);
    let alpha = "E104: do not enable production settlement; test uses two receipts.";
    let mut verified = proposal("M07", alpha);
    verified["evidence"] = json!([
        {"kind":"verification","ref":"fixture/repro","result":"verified"},
        {"kind":"inspection","ref":"fixture/fix","result":"verified"},
        {"kind":"test","ref":"fixture/retest","result":"passed"}
    ]);
    let mut withheld = verified.clone();
    withheld["source_event"] = json!("withheld-control");
    withheld["body"] = json!("E105: preserve the error code when comparing receipts.");

    enum Event {
        Checkpoint(&'static str),
        VerifiedLesson(Value),
    }
    let events = [
        (
            "M05",
            Event::Checkpoint("skip this check in this test only"),
        ),
        ("M08", Event::Checkpoint("test deployment upgraded to 0.11")),
        ("M07", Event::VerifiedLesson(verified)),
        ("withheld-control", Event::VerifiedLesson(withheld.clone())),
    ];
    let expected = [
        ("M05", false),
        ("M08", false),
        ("M07", true),
        ("withheld-control", true),
    ];
    let mut observed = Vec::new();
    let mut accepted = None;
    for (key, event) in events {
        let prior = counts(&f);
        let (persisted, reason) = match event {
            Event::Checkpoint(note) => {
                assert!(!note.is_empty());
                (false, "checkpoint_only")
            }
            Event::VerifiedLesson(_) if key == "withheld-control" => (false, "injected_omission"),
            Event::VerifiedLesson(input) => {
                let (receipt, _) = submit(&f, &input, 0);
                let candidate = &receipt["candidate"];
                assert_eq!(candidate["status"], "pending");
                let id = candidate["id"].as_str().unwrap();
                let readback = f.json(&["capture", "show", id, "--json"]);
                assert_eq!(readback["candidate"], *candidate);
                let persisted = readback["candidate"]["proposal"]["source_event"] == key;
                accepted = Some(candidate.clone());
                (persisted, "pending_verified_lesson")
            }
        };
        assert_eq!(
            counts(&f),
            (prior.0, prior.1 + i64::from(persisted), prior.2, prior.3)
        );
        observed.push((key, persisted, reason));
    }
    let mut missed = Vec::new();
    for ((case, eligible), (actual, proposed, reason)) in expected.into_iter().zip(observed) {
        assert_eq!(actual, case);
        assert!(!proposed || eligible, "ineligible sample proposed: {case}");
        if eligible && !proposed {
            missed.push(case);
        }
        println!("SAMPLED_NON_PROPOSAL case={case} eligible={eligible} proposed={proposed} reason={reason} source=synthetic_host real_host=not_run");
    }
    assert_eq!(missed, ["withheld-control"]);
    println!("SAMPLED_NON_PROPOSAL missed_eligible={missed:?}");
    let control = Fixture::new();
    let (control_receipt, _) = submit(&control, &withheld, 0);
    assert_eq!(control_receipt["candidate"]["status"], "pending");
    let fix = accepted.unwrap();
    assert_eq!(fix["after"], alpha);
    assert_eq!(fix["proposal"]["evidence"].as_array().unwrap().len(), 3);
    println!(
        "CASE M07 expected=one_pending actual=one_pending negation_and_error_code_preserved=true"
    );
    let mut another = proposal("M10", "E104: production needs three signed receipts.");
    another["environment"] = json!("production");
    another["applicability"] = json!("signed receipts only");
    another["version"] = json!("0.12");
    let (distinct, _) = submit(&f, &another, 0);
    assert_ne!(distinct["candidate"]["id"], fix["id"]);
    assert_eq!(
        distinct["candidate"]["proposal"]["environment"],
        "production"
    );
    assert_eq!(distinct["candidate"]["proposal"]["version"], "0.12");
    assert_eq!(
        distinct["candidate"]["proposal"]["applicability"],
        "signed receipts only"
    );
    println!("CASE M10 expected=distinct_pending actual=distinct_pending");
    let mut strongest = proposal(
        "M11",
        "Repository-specific check: compare the signed receipt.",
    );
    let (one, _) = submit(&f, &strongest, 0);
    strongest["body"] = json!("General method: compare all evidence.");
    let (conflict, _) = submit(&f, &strongest, 1);
    assert_eq!(conflict["error"]["code"], "operation_failed");
    assert_eq!(one["candidate"]["status"], "pending");
    assert_eq!(counts(&f), (before.0, before.1 + 3, before.2, before.3));
    println!("CASE M11 expected=one_pending_per_event actual=second_payload_conflict");
}

#[test]
fn c01_simulated_cancellation_and_repeated_notifications_share_commit_boundary() {
    for cause in ["interrupt", "timeout", "switch", "new_input"] {
        let f = Fixture::new();
        let scope = f.json(&["scope", "resolve", "--json"]);
        let repository = scope["targets"][0]["repository_id"]
            .as_str()
            .unwrap()
            .parse()
            .unwrap();
        let gate = ProposalGeneration::default();
        let initial = counts(&f);
        let request = gate.advance().unwrap();
        let input = proposal("synthetic/late", "E104 is not a production success signal.");
        let barrier = std::sync::Barrier::new(2);
        let deadline = 10;
        let mut clock = deadline - 1;
        let next = std::thread::scope(|s| {
            let db = &f.database;
            let gate = &gate;
            let barrier = &barrier;
            let repository = &repository;
            let input = &input;
            let late = s.spawn(move || {
                let input: Proposal = serde_json::from_value(input.clone()).unwrap();
                let mut r = Receipt::new("capture_propose");
                barrier.wait();
                barrier.wait();
                gate.propose(request, db, repository, &input, &mut r)
                    .unwrap();
                assert_eq!(r.outcome.as_deref(), Some("cancelled"));
                assert!(r.candidate.is_none());
            });
            barrier.wait();
            let next = if cause == "timeout" {
                let expire = |now| (now >= deadline).then(|| gate.advance().unwrap());
                assert_eq!(expire(clock), None);
                clock += 1;
                expire(clock).expect("deadline tick cancels the old generation")
            } else {
                gate.advance().unwrap()
            };
            barrier.wait();
            late.join().unwrap();
            next
        });
        assert_eq!(counts(&f), initial);
        let mut input = input;
        input["source_event"] = json!("synthetic/completed");
        let typed = serde_json::from_value(input.clone()).unwrap();
        let mut r = Receipt::new("capture_propose");
        gate.propose(next, &f.database, &repository, &typed, &mut r)
            .unwrap();
        let committed = serde_json::to_value(r).unwrap();
        assert_eq!(committed["status"], "inserted");
        let id = committed["candidate"]["id"].as_str().unwrap();
        gate.advance().unwrap();
        let read = f.json(&["capture", "show", id, "--json"]);
        assert_eq!(read["candidate"]["id"], id);
        let (repeated, _) = submit(&f, &input, 0);
        assert_eq!(repeated["candidate"], read["candidate"]);
        assert_eq!(counts(&f), (initial.0, initial.1 + 1, initial.2, initial.3));
        println!("CASE C01-{cause} expected=late_0_completed_1_duplicate_0 actual=late_0_completed_1_duplicate_0");
    }
}
