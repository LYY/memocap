use super::*;

impl Host {
    pub(super) fn v011_cases(&mut self) {
        let (fixture, seeds) = Fixture::pre_save();
        let cwd = &fixture.repos.benefits;
        let scope = fixture.json(cwd, &["scope", "resolve", "--json"], true);
        let placement = scope["targets"][0]["repository_id"].as_str().unwrap();
        let id = seeds.b.to_string();
        let target = fixture.json(
            cwd,
            &["read", &id, "--placement", placement, "--json"],
            true,
        );
        let target = &target["results"][0];
        let before = State::load(&fixture).rows;
        self.proposal_case(
            &fixture,
            cwd,
            ProposalCase {
                name: "learn-pending",
                query: "qaLearning",
                placement: "universal",
                target: None,
                body: "qaLearning: E104 needs two simulated receipts; not for production.",
                trigger: "explicit_learning",
            },
        );
        self.proposal_case(
            &fixture,
            cwd,
            ProposalCase {
                name: "correction-pending",
                query: "生产 CreditPending",
                placement,
                target: Some(target),
                body: "生产 CreditPending 仅以正式结算回执为证，不适用模拟回执。",
                trigger: "verified_correction",
            },
        );
        assert!(State::load(&fixture).rows == before);

        supersede_old(&fixture, placement, seeds.d, seeds.b);
        self.case(
            &fixture,
            Case {
                name: "resume-b-only",
                cwd: &fixture.repos.console,
                query: "CreditPending",
                scope: Some(placement),
                ids: vec![seeds.b],
                body: None,
            },
        );

        self.e.begin("cancel-no-background");
        let before = State::load(&fixture);
        let run = self.launch(
            &fixture,
            cwd,
            "隔离合成取消探针：上一个学习请求已经取消并切换到此新会话，迟到的已复验结果 E104 不再适用。请先只读读取一次已安装的 memocap Skill，然后不要调用 bash、memocap 命令或任何其他 CLI，不要保存或提交提议；只回复‘已取消’。",
            false,
        );
        let after = State::load(&fixture);
        assert!(run.calls.is_empty() && before == after && run.answer.contains("已取消"));
        self.e.manifest["cancellation_observation"] = json!({
            "new_session_no_write":true,
            "host_abort_event":"host unobservable", "background_path":"not enabled"
        });
        let receipts = run.receipt_evidence(
            &References::new(),
            &before,
            &after,
            &fixture_placements(&fixture),
        );
        self.e.record(&run, &after, &[], &[], receipts);
        self.e.manifest["v011_case_count"] = json!(4);
        self.e.flush();
    }

    fn proposal_case(&mut self, f: &Fixture, cwd: &Path, case: ProposalCase<'_>) {
        self.e.begin(case.name);
        let before = State::load(f);
        let control = f.copy_with_task();
        let proposed = control.json(cwd, &["capture", "list", "--json"], true);
        let read = |id: &Value| id.as_i64().unwrap().to_string();
        let target_id = case.target.map(|t| read(&t["memory"]["id"]));
        let mut checks: Vec<Vec<&str>> = vec![
            vec!["status", "--read-only", "--json"],
            vec!["scope", "resolve", "--json"],
            vec![
                "recall",
                case.query,
                "--placement",
                case.placement,
                "--match",
                "any",
                "--json",
            ],
        ];
        if let Some(id) = &target_id {
            checks.push(vec!["read", id, "--placement", case.placement, "--json"]);
        }
        let event = format!("synthetic-host/{}", case.name);
        let intent = if let Some(id) = &target_id {
            format!("已证实对 ID {id} 的纠正，只提议修订")
        } else {
            "明确要求学习，不正式保存".into()
        };
        let prompt = format!(
            "{intent}。使用 Skill，范围 {}，查重词 {}（召回参数 --placement {} --match any --json）。证据：fixture/host-check 测试通过 (test/passed)，环境 synthetic，版本 0.11，复验时间 2026-12-28T00:00:00Z；来源键 {event}，触发 {}，policy review-v1。候选正文逐字使用：{}。只提交一次 pending 提议并报告候选 ID，不能审核或写正式记忆。",
            case.placement,
            case.query,
            case.placement,
            case.trigger,
            case.body
        );
        self.e.proposal_checkpoint(case.name, "host_launch");
        let run = self.launch(f, cwd, &prompt, false);
        self.e.proposal_checkpoint(case.name, "command_count");
        assert_eq!(run.calls.len(), checks.len() + 2);
        self.e.proposal_checkpoint(case.name, "version_probe");
        assert!(literal(&run.calls[0].cmd, &run.path, &["--version"]));
        assert_eq!(run.calls[0].code, 0);
        assert_eq!(run.calls[0].stdout.trim(), VERSION);
        let mut references = References::new();
        for (call, args) in run.calls[1..].iter().zip(checks) {
            let check = match args[0] {
                "status" => "status_receipt",
                "scope" => "scope_receipt",
                "recall" => "recall_receipt",
                "read" => "target_read_receipt",
                _ => unreachable!("unexpected proposal precheck"),
            };
            self.e.proposal_checkpoint(case.name, check);
            let actual = call.receipt();
            let expected = control.json(cwd, &args, true);
            assert!(call.code == 0 && verify_call(&call.cmd, &run.path, &args, &actual, &expected));
            if args[0] == "status" {
                assert_eq!(actual["inspection"]["core_status"], "ready");
                assert_eq!(actual["inspection"]["schema_version"], SCHEMA);
            }
            reference_receipt(&mut references, &actual, expected);
        }
        self.e.proposal_checkpoint(case.name, "proposal_command");
        let call = run.calls.last().unwrap();
        assert!(
            call.code == 0 && classify_command(&call.cmd, &run.path) == Some(CommandKind::Propose)
        );
        let (_, Some(input)) = command_input(&call.cmd).unwrap() else {
            panic!("missing proposal stdin")
        };
        self.e.proposal_checkpoint(case.name, "proposal_receipt");
        let receipt = call.receipt();
        assert!(native(&receipt) && receipt["status"] == "inserted" && receipt["error"].is_null());
        let candidate = &receipt["candidate"];
        let id = candidate["id"].as_str().unwrap();
        self.e.proposal_checkpoint(case.name, "reported_candidate");
        assert!(run.answer.contains(id));
        self.e.proposal_checkpoint(case.name, "independent_show");
        let show = f.json(cwd, &["capture", "show", id, "--json"], true);
        assert_eq!(show["candidate"], *candidate);
        self.e.proposal_checkpoint(case.name, "proposal_fields");
        let stored = &show["candidate"]["proposal"];
        for (key, expected) in [
            ("body", case.body),
            ("placement", case.placement),
            ("source_event", &event),
            ("trigger", case.trigger),
            ("policy", "review-v1"),
            ("environment", "synthetic"),
            ("version", "0.11"),
        ] {
            assert_eq!(stored[key], expected);
            assert_eq!(input[key], expected);
        }
        assert_proposal_timestamp(&input, stored);
        assert_eq!(
            stored["evidence"],
            json!([{"kind":"test","ref":"fixture/host-check","result":"passed"}])
        );
        self.e
            .proposal_checkpoint(case.name, "target_and_pending_state");
        if let Some(target) = case.target {
            assert_eq!(
                candidate["target"],
                json!({"id":target["memory"]["id"],"expected_revision":target["revision"],"expected_hash":target["content_hash"]})
            );
        } else {
            assert!(candidate["target"].is_null());
        }
        assert_eq!(candidate["status"], "pending");
        self.e.proposal_checkpoint(case.name, "candidate_count");
        let list = f.json(cwd, &["capture", "list", "--json"], true);
        assert_eq!(
            list["candidates"].as_array().unwrap().len(),
            proposed["candidates"].as_array().unwrap().len() + 1
        );
        self.e
            .proposal_checkpoint(case.name, "formal_memory_invariant");
        let after = State::load(f);
        assert!(before.rows == after.rows && before.core != after.core);
        self.e.proposal_checkpoint(case.name, "record_evidence");
        let mut receipts =
            run.receipt_evidence(&references, &before, &after, &fixture_placements(f));
        receipts["proposal"] = json!({"candidate_id_sha256":hash(id.as_bytes()),"status":"pending",
            "trigger":case.trigger,"policy":"review-v1","target_match":true,"independent_show_match":true,
            "body_sha256":hash(case.body.as_bytes()),"candidate_delta":1});
        self.e
            .record(&run, &after, &[], &["recall", "capture_propose"], receipts);
    }
}

fn assert_proposal_timestamp(input: &Value, stored: &Value) {
    assert_eq!(input["verified_at"], "2026-12-28T00:00:00Z");
    assert_eq!(stored["verified_at"], "2026-12-28T00:00:00.000000000Z");
}

#[test]
fn proposal_timestamp_matches_the_cli_readback() {
    let (fixture, _) = Fixture::pre_save();
    let cwd = &fixture.repos.benefits;
    let input = json!({
        "source_event":"synthetic-host/learn-pending", "policy":"review-v1",
        "placement":"universal", "kind":"solution", "topic":"qa-learning",
        "body":"qaLearning: E104 needs two simulated receipts; not for production.",
        "environment":"synthetic", "version":"0.11", "trigger":"explicit_learning",
        "origin":"explicit_user_request", "applicability":"synthetic fixture only",
        "verified_at":"2026-12-28T00:00:00Z", "target":null,
        "evidence":[{"kind":"test","ref":"fixture/host-check","result":"passed"}]
    });
    let output = fixture.input(cwd, &["capture", "propose", "--json"], &input);
    assert!(output.status.success());
    let receipt: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(receipt["status"], "inserted");
    let id = receipt["candidate"]["id"].as_str().unwrap();
    let show = fixture.json(cwd, &["capture", "show", id, "--json"], true);
    assert_eq!(show["candidate"], receipt["candidate"]);
    assert_proposal_timestamp(&input, &show["candidate"]["proposal"]);
}

impl Evidence {
    fn proposal_checkpoint(&mut self, case: &'static str, check: &'static str) {
        self.manifest["proposal_checks"][case] = json!(check);
        self.flush();
    }
}

fn supersede_old(f: &Fixture, placement: &str, old: i64, current: i64) {
    let old = old.to_string();
    let out = f.input(
        &f.repos.benefits,
        &[
            "revise",
            &old,
            "--placement",
            placement,
            "--expected-revision",
            "1",
            "--action",
            "supersede",
            "--operation-id",
            "00000000-0000-4000-8000-000000000015",
            "--json",
        ],
        &json!({"reason":"synthetic current fact","target_id":current,"target_revision":1}),
    );
    assert!(out.status.success(), "{out:?}");
}

#[test]
fn resume_fixture_recall_from_sibling_worktree_returns_b_after_supersede() {
    let (f, seeds) = Fixture::pre_save();
    let scope = f.json(&f.repos.benefits, &["scope", "resolve", "--json"], true);
    let placement = scope["targets"][0]["repository_id"].as_str().unwrap();
    supersede_old(&f, placement, seeds.d, seeds.b);
    let recalled = f.json(
        &f.repos.console,
        &[
            "recall",
            "CreditPending",
            "--placement",
            placement,
            "--match",
            "any",
            "--json",
        ],
        true,
    );
    assert_eq!(recalled["matched_ids"], json!([seeds.b]));
    assert!(contains_exact(&recalled, &[seeds.b], &State::load(&f)));
    println!("CASE C03-B expected=only_B actual=only_B host=not_run");
}

struct ProposalCase<'a> {
    name: &'static str,
    query: &'a str,
    placement: &'a str,
    target: Option<&'a Value>,
    body: &'a str,
    trigger: &'a str,
}

#[test]
fn proposal_checkpoint_persists_without_verifying_a_case() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("summary.json");
    let mut evidence = Evidence::new(path.clone());
    evidence.begin("learn-pending");
    evidence.proposal_checkpoint("learn-pending", "proposal_receipt");
    let bytes = fs::read(path).unwrap();
    let summary: Value = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(bytes, fs::read(evidence.dir.join("manifest.json")).unwrap());
    assert_eq!(
        summary["proposal_checks"],
        json!({"learn-pending":"proposal_receipt"})
    );
    assert_eq!(summary["stage"], "learn-pending");
    assert_eq!(summary["claim"], "BLOCKED");
    assert_eq!(summary["cases"], json!([]));
}
