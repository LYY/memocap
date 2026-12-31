use std::{
    fs,
    path::{Path, PathBuf},
    process::{Command, Output},
};

struct CliFixture {
    _temp: tempfile::TempDir,
    data_dir: PathBuf,
    home: PathBuf,
    repo_a: PathBuf,
    repo_b: PathBuf,
}

impl CliFixture {
    fn new() -> Self {
        let temp = tempfile::tempdir().unwrap();
        let data_dir = temp.path().join("data");
        let home = temp.path().join("home");
        let repo_a = temp.path().join("repo-a");
        let repo_b = temp.path().join("repo-b");
        fs::create_dir_all(&data_dir).unwrap();
        fs::create_dir_all(&home).unwrap();
        init_repo(&repo_a);
        init_repo(&repo_b);
        Self {
            _temp: temp,
            data_dir,
            home,
            repo_a,
            repo_b,
        }
    }

    fn run(&self, cwd: &Path, arguments: &[&str]) -> Output {
        let mut command = self.command(cwd, &self.data_dir, arguments);
        command.output().unwrap()
    }

    fn command(&self, cwd: &Path, data_dir: &Path, arguments: &[&str]) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_memocap"));
        command
            .args(arguments)
            .current_dir(cwd)
            .env("MEMOCAP_DATA_DIR", data_dir)
            .env("MEMOCAP_HOME", &self.home)
            .env_remove("MEMOCAP_DB")
            .env_remove("MEMOCAP_ADDR")
            .env_remove("MEMOCAP_URL")
            .env_remove("MEMOCAP_ADDRESS")
            .env_remove("MEMOCAP_TOKEN");
        command
    }
}

fn init_repo(path: &Path) {
    fs::create_dir_all(path).unwrap();
    let status = Command::new("git")
        .args(["init", "--quiet"])
        .current_dir(path)
        .env("GIT_MASTER", "1")
        .status()
        .unwrap();
    assert!(status.success());
}

fn assert_success(output: &Output) {
    assert!(
        output.status.success(),
        "stdout: {}\nstderr: {}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
}

fn assert_failure(output: &Output, expected: &str) {
    assert!(
        !output.status.success(),
        "stdout: {}\nstderr: {}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(
        String::from_utf8_lossy(&output.stderr).contains(expected),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
}

fn saved_id(output: &Output) -> i64 {
    String::from_utf8_lossy(&output.stdout)
        .trim()
        .strip_prefix("saved #")
        .unwrap()
        .parse()
        .unwrap()
}

#[test]
fn exact_origin_recall_isolates_repositories_and_default_forget_stays_scoped() {
    let fixture = CliFixture::new();

    let a = fixture.run(&fixture.repo_a, &["remember", "alpha isolation"]);
    assert_success(&a);
    let a_id = saved_id(&a);
    let b = fixture.run(&fixture.repo_b, &["remember", "bravo isolation"]);
    assert_success(&b);

    let repository = memocap::scope::resolve_readonly(&fixture.repo_a).unwrap();
    let a_recall = fixture.run(
        &fixture.repo_a,
        &[
            "recall",
            "isolation",
            "--placement",
            repository.repository().as_str(),
        ],
    );
    assert_success(&a_recall);
    let a_recall = String::from_utf8_lossy(&a_recall.stdout);
    assert!(a_recall.contains("alpha isolation"));
    assert!(!a_recall.contains("bravo isolation"));
    assert!(a_recall.contains("placement: repository:"));

    let cross_scope_forget = fixture.run(&fixture.repo_b, &["forget", &a_id.to_string()]);
    assert_failure(
        &cross_scope_forget,
        "permanent deletion requires --placement and --preview or --confirm",
    );
    let repo_b_placement = memocap::scope::resolve_readonly(&fixture.repo_b).unwrap();
    let wrong_placement_preview = fixture.run(
        &fixture.repo_b,
        &[
            "forget",
            &a_id.to_string(),
            "--placement",
            repo_b_placement.repository().as_str(),
            "--preview",
            "--json",
        ],
    );
    assert_failure(
        &wrong_placement_preview,
        "memory not found in requested placement",
    );
    let wrong_placement_receipt: serde_json::Value =
        serde_json::from_slice(&wrong_placement_preview.stdout).unwrap();
    assert_eq!(wrong_placement_receipt["status"], "failed");
    assert!(wrong_placement_receipt["error"]["message"]
        .as_str()
        .unwrap()
        .contains("memory not found in requested placement"));

    let a_list = fixture.run(&fixture.repo_a, &["list"]);
    assert_success(&a_list);
    assert!(String::from_utf8_lossy(&a_list.stdout).contains("alpha isolation"));
}

#[test]
fn placement_selectors_store_identical_content_independently() {
    // Given
    let fixture = CliFixture::new();
    for domain in ["platform/rust", "platform/sqlite"] {
        assert_success(&fixture.run(&fixture.repo_a, &["scope", "domain", "create", domain]));
        assert_success(&fixture.run(&fixture.repo_a, &["scope", "domain", "attach", domain]));
    }

    // When
    let repository = fixture.run(&fixture.repo_a, &["remember", "shared placement value"]);
    let rust_domain = fixture.run(
        &fixture.repo_a,
        &[
            "remember",
            "shared placement value",
            "--domain",
            "platform/rust",
        ],
    );
    let sqlite_domain = fixture.run(
        &fixture.repo_a,
        &[
            "remember",
            "shared placement value",
            "--domain",
            "platform/sqlite",
        ],
    );
    let universal = fixture.run(
        &fixture.repo_a,
        &["remember", "shared placement value", "--universal"],
    );
    let rust_domain_list = fixture.run(&fixture.repo_a, &["list", "--domain", "platform/rust"]);
    let sqlite_domain_list = fixture.run(&fixture.repo_a, &["list", "--domain", "platform/sqlite"]);
    let universal_list = fixture.run(&fixture.repo_a, &["list", "--universal"]);

    // Then
    assert_success(&repository);
    assert_success(&rust_domain);
    assert_success(&sqlite_domain);
    assert_success(&universal);
    for (output, placement) in [
        (&rust_domain_list, "placement: domain:platform/rust"),
        (&sqlite_domain_list, "placement: domain:platform/sqlite"),
        (&universal_list, "placement: universal"),
    ] {
        assert_success(output);
        let output = String::from_utf8_lossy(&output.stdout);
        assert!(output.contains("shared placement value"));
        assert!(output.contains(placement));
    }
}

#[test]
fn domain_selector_requires_attachment_and_mutates_only_its_exact_placement() {
    // Given
    let fixture = CliFixture::new();
    assert_success(&fixture.run(
        &fixture.repo_a,
        &["scope", "domain", "create", "platform/rust"],
    ));

    // When
    let unattached = fixture.run(
        &fixture.repo_a,
        &["remember", "must stay absent", "--domain", "platform/rust"],
    );
    assert_success(&fixture.run(
        &fixture.repo_a,
        &["scope", "domain", "attach", "platform/rust"],
    ));
    let repository = fixture.run(&fixture.repo_a, &["remember", "repository value"]);
    let domain = fixture.run(
        &fixture.repo_a,
        &["remember", "domain value", "--domain", "platform/rust"],
    );
    let universal = fixture.run(
        &fixture.repo_a,
        &["remember", "universal value", "--universal"],
    );
    let wrong_delete = fixture.run(
        &fixture.repo_a,
        &[
            "forget",
            &saved_id(&repository).to_string(),
            "--placement",
            "domain:platform/rust",
            "--preview",
            "--json",
        ],
    );

    // Then
    assert_failure(&unattached, "is not attached to this repository");
    assert_success(&repository);
    assert_success(&domain);
    assert_success(&universal);
    assert_failure(&wrong_delete, "memory not found in requested placement");
    let wrong_delete_receipt: serde_json::Value =
        serde_json::from_slice(&wrong_delete.stdout).unwrap();
    assert_eq!(wrong_delete_receipt["status"], "failed");
    assert!(wrong_delete_receipt["error"]["message"]
        .as_str()
        .unwrap()
        .contains("memory not found in requested placement"));
    let domain_list = fixture.run(&fixture.repo_a, &["list", "--domain", "platform/rust"]);
    assert_success(&domain_list);
    let domain_list = String::from_utf8_lossy(&domain_list.stdout);
    assert!(domain_list.contains("domain value"));
    assert!(!domain_list.contains("repository value"));
    assert!(!domain_list.contains("universal value"));
    let repository_list = fixture.run(&fixture.repo_a, &["list"]);
    assert_success(&repository_list);
    assert!(String::from_utf8_lossy(&repository_list.stdout).contains("repository value"));
    let universal_list = fixture.run(&fixture.repo_a, &["list", "--universal"]);
    assert_success(&universal_list);
    assert!(String::from_utf8_lossy(&universal_list.stdout).contains("universal value"));
}

#[test]
fn retired_cli_surfaces_and_global_flags_are_rejected() {
    // Given
    let fixture = CliFixture::new();

    // When
    let global_flags = [
        ["remember", "value", "--global"].as_slice(),
        ["recall", "value", "--global"].as_slice(),
        ["list", "--global"].as_slice(),
        ["forget", "1", "--global"].as_slice(),
        ["status", "--global"].as_slice(),
    ];
    let retired_commands = [
        ["scope", "migrate", "--from", "global", "--id", "1"].as_slice(),
        ["serve"].as_slice(),
        ["install"].as_slice(),
        ["uninstall"].as_slice(),
    ];

    // Then
    for arguments in global_flags {
        assert_failure(
            &fixture.run(&fixture.repo_a, arguments),
            "unexpected argument '--global'",
        );
    }
    for arguments in retired_commands {
        assert_failure(
            &fixture.run(&fixture.repo_a, arguments),
            "unrecognized subcommand",
        );
    }
}

#[test]
fn no_argument_help_replaces_ui_and_works_without_tty_or_database() {
    let fixture = CliFixture::new();
    let database = fixture.data_dir.join("memocap.db");

    let help = fixture
        .command(&fixture.repo_a, &fixture.data_dir, &[])
        .stdin(std::process::Stdio::null())
        .output()
        .unwrap();
    assert_success(&help);
    let help_text = String::from_utf8_lossy(&help.stdout);
    assert!(help_text.contains("Usage: memocap"), "{help_text}");
    assert!(!help_text.contains("serve"), "{help_text}");
    assert!(!help_text.contains("  ui"), "{help_text}");
    assert!(!database.exists());
    assert!(!database.with_extension("db.activity.sqlite").exists());

    let ui = fixture.run(&fixture.repo_a, &["ui"]);
    assert_failure(&ui, "unrecognized subcommand");
    assert!(!database.exists());
}

#[test]
fn readonly_status_and_inventory_queries_preserve_bytes_and_exact_placements() {
    let fixture = CliFixture::new();
    let database = fixture.data_dir.join("memocap.db");

    let missing = fixture.run(&fixture.repo_a, &["status", "--read-only", "--json"]);
    assert_success(&missing);
    let missing: serde_json::Value = serde_json::from_slice(&missing.stdout).unwrap();
    assert_eq!(missing["inspection"]["core_status"], "not_initialized");
    assert!(!database.exists());

    let alpha = fixture.run(
        &fixture.repo_a,
        &["--json", "remember", "alpha contract item"],
    );
    assert_success(&alpha);
    let alpha: serde_json::Value = serde_json::from_slice(&alpha.stdout).unwrap();
    let alpha_placement = alpha["targets"][0]["repository_id"]
        .as_str()
        .unwrap()
        .to_owned();
    let bravo = fixture.run(
        &fixture.repo_b,
        &["--json", "remember", "bravo contract item"],
    );
    assert_success(&bravo);
    let bravo: serde_json::Value = serde_json::from_slice(&bravo.stdout).unwrap();
    let bravo_placement = bravo["targets"][0]["repository_id"]
        .as_str()
        .unwrap()
        .to_owned();
    assert_ne!(alpha_placement, bravo_placement);
    assert_success(&fixture.run(
        &fixture.repo_a,
        &["remember", "universal contract item", "--universal"],
    ));

    let before = fs::read(&database).unwrap();
    let status = fixture.run(&fixture.repo_a, &["status", "--read-only", "--json"]);
    assert_success(&status);
    let status: serde_json::Value = serde_json::from_slice(&status.stdout).unwrap();
    assert_eq!(status["backend"], "local");
    assert_eq!(status["inspection"]["core_status"], "ready");
    assert_eq!(status["inspection"]["activity_status"], "ready");
    assert_eq!(fs::read(&database).unwrap(), before);
    assert!(!database.with_extension("db.activity.sqlite").exists());

    let inventory = fixture.run(&fixture.repo_a, &["scope", "list", "--all", "--json"]);
    assert_success(&inventory);
    let inventory: serde_json::Value = serde_json::from_slice(&inventory.stdout).unwrap();
    let inventory = inventory["inventory"].as_array().unwrap();
    for (placement, count) in [
        (alpha_placement.as_str(), 1),
        (bravo_placement.as_str(), 1),
        ("universal", 1),
    ] {
        assert!(inventory
            .iter()
            .any(|entry| { entry["placement"] == placement && entry["count"] == count }));
    }
    assert_eq!(
        inventory
            .iter()
            .map(|entry| entry["count"].as_i64().unwrap())
            .sum::<i64>(),
        3
    );

    let visible = fixture.run(&fixture.repo_a, &["list", "--json"]);
    assert_success(&visible);
    let visible: serde_json::Value = serde_json::from_slice(&visible.stdout).unwrap();
    let visible = visible["results"].as_array().unwrap();
    assert_eq!(visible.len(), 2);
    assert!(visible
        .iter()
        .any(|entry| entry["memory"]["content"] == "alpha contract item"));
    assert!(visible
        .iter()
        .any(|entry| entry["memory"]["content"] == "universal contract item"));
    assert!(!visible
        .iter()
        .any(|entry| entry["memory"]["content"] == "bravo contract item"));

    for (placement, expected, absent) in [
        (
            bravo_placement.as_str(),
            "bravo contract item",
            ["alpha contract item", "universal contract item"],
        ),
        (
            "universal",
            "universal contract item",
            ["alpha contract item", "bravo contract item"],
        ),
    ] {
        let exact = fixture.run(
            &fixture.repo_a,
            &[
                "list",
                "--placement",
                placement,
                "--limit",
                "20",
                "--offset",
                "0",
                "--json",
            ],
        );
        assert_success(&exact);
        let exact: serde_json::Value = serde_json::from_slice(&exact.stdout).unwrap();
        assert_eq!(exact["searched_placements"], serde_json::json!([placement]));
        let results = exact["results"].as_array().unwrap();
        assert_eq!(results.len(), 1);
        assert_eq!(results[0]["memory"]["content"], expected);
        assert_eq!(results[0]["memory"]["placement"], placement);
        for content in absent {
            assert!(!results
                .iter()
                .any(|entry| entry["memory"]["content"] == content));
        }
    }
}

#[test]
fn conflicting_placement_selectors_fail_without_creating_a_database() {
    // Given
    let fixture = CliFixture::new();

    // When
    let conflict = fixture.run(
        &fixture.repo_a,
        &[
            "remember",
            "must not be stored",
            "--domain",
            "platform/rust",
            "--universal",
        ],
    );

    // Then
    assert_failure(&conflict, "cannot be used with");
    assert!(!fixture.data_dir.join("memocap.db").exists());
}

#[test]
fn malformed_repository_config_fails_before_opening_local_database() {
    let fixture = CliFixture::new();
    let configured = Command::new("git")
        .args([
            "config",
            "--local",
            "memocap.repository-id",
            "repository:bad",
        ])
        .current_dir(&fixture.repo_a)
        .output()
        .unwrap();
    assert_success(&configured);

    let failure = fixture.run(&fixture.repo_a, &["remember", "must not open the database"]);

    assert_failure(&failure, "local repository ID configuration is invalid");
    assert!(!fixture.data_dir.join("memocap.db").exists());
    let persisted = Command::new("git")
        .args(["config", "--local", "--get", "memocap.repository-id"])
        .current_dir(&fixture.repo_a)
        .output()
        .unwrap();
    assert_success(&persisted);
    assert_eq!(
        String::from_utf8_lossy(&persisted.stdout).trim(),
        "repository:bad"
    );
}

#[test]
fn legacy_address_configuration_is_rejected_before_writes_and_organize() {
    for variable in ["MEMOCAP_ADDR", "MEMOCAP_URL", "MEMOCAP_ADDRESS"] {
        // Given
        let fixture = CliFixture::new();
        let address = "http://127.0.0.1:1/legacy-address-secret-marker";
        let token = "legacy-token-secret-marker";
        let git_config = fs::read(fixture.repo_a.join(".git/config")).unwrap();

        // When: write
        let write = fixture
            .command(
                &fixture.repo_a,
                &fixture.data_dir,
                &["remember", "must not be written"],
            )
            .env(variable, address)
            .env("MEMOCAP_TOKEN", token)
            .output()
            .unwrap();

        // Then: explicit rejection before target resolution/Git writes
        assert!(!write.status.success());
        let write_stderr = String::from_utf8_lossy(&write.stderr);
        let write_stdout = String::from_utf8_lossy(&write.stdout);
        assert!(
            write_stderr.contains("legacy remote"),
            "stderr: {write_stderr}\nstdout: {write_stdout}"
        );
        assert!(!write_stderr.contains(address));
        assert!(!write_stdout.contains(address));
        assert!(!write_stderr.contains(token));
        assert!(!write_stdout.contains(token));
        assert!(!fixture.data_dir.join("memocap.db").exists());
        assert_eq!(
            fs::read(fixture.repo_a.join(".git/config")).unwrap(),
            git_config
        );

        // When: organize
        let organize = fixture
            .command(
                &fixture.repo_a,
                &fixture.data_dir,
                &["organize", "page", "--json"],
            )
            .env(variable, address)
            .env("MEMOCAP_TOKEN", token)
            .stdin(std::process::Stdio::null())
            .output()
            .unwrap();

        // Then: explicit rejection before organize dispatch
        assert!(!organize.status.success());
        let organize_stderr = String::from_utf8_lossy(&organize.stderr);
        let organize_stdout = String::from_utf8_lossy(&organize.stdout);
        assert!(
            organize_stderr.contains("legacy remote"),
            "stderr: {organize_stderr}\nstdout: {organize_stdout}"
        );
        assert!(!organize_stderr.contains(address));
        assert!(!organize_stdout.contains(address));
        assert!(!organize_stderr.contains(token));
        assert!(!organize_stdout.contains(token));
        assert!(!fixture.data_dir.join("memocap.db").exists());
        assert_eq!(
            fs::read(fixture.repo_a.join(".git/config")).unwrap(),
            git_config
        );
    }

    // Token-only keeps the original local target selection.
    let fixture = CliFixture::new();
    let output = fixture
        .command(
            &fixture.repo_a,
            &fixture.data_dir,
            &["remember", "token only stays local", "--json"],
        )
        .env("MEMOCAP_TOKEN", "ignored-local-token")
        .output()
        .unwrap();
    assert_success(&output);
    assert!(fixture.data_dir.join("memocap.db").exists());
    let receipt: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(receipt["backend"], "local");
}

#[test]
fn ordinary_command_text_and_json_results_stay_paired() {
    let fixture = CliFixture::new();
    let text = fixture.run(
        &fixture.repo_a,
        &["remember", "paired 中文 memory", "--force"],
    );
    assert_success(&text);
    let id = saved_id(&text);

    let text_list = fixture.run(&fixture.repo_a, &["list", "--limit", "10"]);
    assert_success(&text_list);
    assert!(String::from_utf8_lossy(&text_list.stdout).contains("paired 中文 memory"));
    let json_list_output = fixture.run(&fixture.repo_a, &["--json", "list", "--limit", "10"]);
    assert_success(&json_list_output);
    let json_list: serde_json::Value = serde_json::from_slice(&json_list_output.stdout).unwrap();
    assert_eq!(json_list["status"], "ok");
    assert_eq!(json_list["returned_ids"], serde_json::json!([id]));
    assert_eq!(
        json_list["results"][0]["memory"]["content"],
        "paired 中文 memory"
    );

    let text_recall = fixture.run(&fixture.repo_a, &["recall", "中文", "--match", "any"]);
    assert_success(&text_recall);
    assert!(String::from_utf8_lossy(&text_recall.stdout).contains("paired 中文 memory"));
    let json_recall_output = fixture.run(
        &fixture.repo_a,
        &["--json", "recall", "中文", "--match", "any"],
    );
    assert_success(&json_recall_output);
    let json_recall: serde_json::Value =
        serde_json::from_slice(&json_recall_output.stdout).unwrap();
    assert_eq!(json_recall["status"], "ok");
    assert!(json_recall["returned_ids"]
        .as_array()
        .unwrap()
        .contains(&serde_json::json!(id)));
    assert_eq!(
        json_recall["results"][0]["memory"]["content"],
        "paired 中文 memory"
    );

    let text_status = fixture.run(&fixture.repo_a, &["status"]);
    assert_success(&text_status);
    assert!(String::from_utf8_lossy(&text_status.stdout).contains("core: ready"));
    let json_status_output = fixture.run(&fixture.repo_a, &["--json", "status"]);
    assert_success(&json_status_output);
    let json_status: serde_json::Value =
        serde_json::from_slice(&json_status_output.stdout).unwrap();
    assert_eq!(json_status["inspection"]["core_status"], "ready");
}

#[test]
fn credential_rejections_and_sanitized_queries_do_not_echo_local_output() {
    let fixture = CliFixture::new();
    let secret = "inline-secret-123";
    let rejected = fixture.run(
        &fixture.repo_a,
        &["remember", &format!("password={secret}")],
    );
    assert_failure(&rejected, "obvious credential");
    assert!(!String::from_utf8_lossy(&rejected.stdout).contains(secret));
    assert!(!String::from_utf8_lossy(&rejected.stderr).contains(secret));

    let rejected_json = fixture.run(
        &fixture.repo_a,
        &[
            "--json",
            "remember",
            &format!("Authorization: Bearer {secret}"),
        ],
    );
    assert!(!rejected_json.status.success());
    let raw = String::from_utf8_lossy(&rejected_json.stdout);
    assert!(!raw.contains(secret));
    let value: serde_json::Value = serde_json::from_str(&raw).unwrap();
    assert_eq!(value["status"], "failed");
    assert!(value["error"]["message"]
        .as_str()
        .unwrap()
        .contains("obvious credential"));

    let ordinary = fixture.run(
        &fixture.repo_a,
        &[
            "remember",
            "UID-4821 ERR_AUTH_401 PR-77 Trace-123 password_reset_error",
        ],
    );
    assert_success(&ordinary);

    let query = "Bearer query-secret-456";
    let text_query = fixture.run(&fixture.repo_a, &["recall", query]);
    assert_success(&text_query);
    assert!(!String::from_utf8_lossy(&text_query.stdout).contains("query-secret-456"));
    assert!(!String::from_utf8_lossy(&text_query.stderr).contains("query-secret-456"));
    let json_query = fixture.run(&fixture.repo_a, &["--json", "recall", query]);
    assert_success(&json_query);
    let raw_query = String::from_utf8_lossy(&json_query.stdout);
    assert!(!raw_query.contains("query-secret-456"));
    let value: serde_json::Value = serde_json::from_str(&raw_query).unwrap();
    assert_eq!(value["query_terms"], serde_json::json!([]));
    assert_eq!(value["status"], "empty");

    let activity = fixture.run(&fixture.repo_a, &["--json", "activity", "list"]);
    assert_success(&activity);
    assert!(!String::from_utf8_lossy(&activity.stdout).contains("query-secret-456"));

    let private_key =
        "-----BEGIN PRIVATE KEY-----\nsynthetic-private-body\n-----END PRIVATE KEY-----";
    let private_key_content = format!("key material: {private_key}");
    let rejected_key = fixture.run(
        &fixture.repo_a,
        &["--json", "remember", &private_key_content],
    );
    assert!(!rejected_key.status.success());
    let raw_key = String::from_utf8_lossy(&rejected_key.stdout);
    assert!(!raw_key.contains("synthetic-private-body"));
    let value: serde_json::Value = serde_json::from_str(&raw_key).unwrap();
    assert!(value["error"]["message"]
        .as_str()
        .unwrap()
        .contains("obvious credential"));

    let parse = fixture.run(
        &fixture.repo_a,
        &[
            "--json",
            "remember",
            "password=parse-secret-789",
            "--unknown-flag",
        ],
    );
    assert!(!parse.status.success());
    let raw_parse = String::from_utf8_lossy(&parse.stdout);
    assert!(!raw_parse.contains("parse-secret-789"));
    let value: serde_json::Value = serde_json::from_str(&raw_parse).unwrap();
    assert_eq!(value["error"]["code"], "invalid_arguments");

    let parse_value = fixture.run(
        &fixture.repo_a,
        &[
            "--json",
            "recall",
            "probe",
            "--limit",
            "password=parse-value-secret",
        ],
    );
    assert!(!parse_value.status.success());
    assert!(!String::from_utf8_lossy(&parse_value.stdout).contains("parse-value-secret"));
    assert!(!String::from_utf8_lossy(&parse_value.stderr).contains("parse-value-secret"));
    let value: serde_json::Value = serde_json::from_slice(&parse_value.stdout).unwrap();
    assert_eq!(value["error"]["code"], "invalid_arguments");

    let parse_text = fixture.run(
        &fixture.repo_a,
        &["recall", "probe", "--limit", "password=parse-text-secret"],
    );
    assert!(!parse_text.status.success());
    assert!(!String::from_utf8_lossy(&parse_text.stdout).contains("parse-text-secret"));
    assert!(!String::from_utf8_lossy(&parse_text.stderr).contains("parse-text-secret"));
}

#[test]
fn prefixed_credential_assignments_are_blocked_and_mixed_recalls_omit_all_activity_terms() {
    let fixture = CliFixture::new();
    for (content, secret) in [
        ("DB_PASSWORD=cli-prefixed-secret-1", "cli-prefixed-secret-1"),
        (
            "OPENAI_API_KEY=cli-prefixed-secret-2",
            "cli-prefixed-secret-2",
        ),
        ("my_token: cli-prefixed-secret-3", "cli-prefixed-secret-3"),
        (
            "\"client_secret\": \"cli-prefixed-secret-4\"",
            "cli-prefixed-secret-4",
        ),
        ("x-api-key=cli-prefixed-secret-5", "cli-prefixed-secret-5"),
        ("dbPassword: cli-prefixed-secret-6", "cli-prefixed-secret-6"),
        ("apiKey=cli-prefixed-secret-7", "cli-prefixed-secret-7"),
    ] {
        let text = fixture.run(&fixture.repo_a, &["remember", content]);
        assert_failure(&text, "obvious credential");
        assert!(!String::from_utf8_lossy(&text.stdout).contains(secret));
        assert!(!String::from_utf8_lossy(&text.stderr).contains(secret));

        let json = fixture.run(&fixture.repo_a, &["--json", "remember", content]);
        assert!(!json.status.success());
        let stdout = String::from_utf8_lossy(&json.stdout);
        let stderr = String::from_utf8_lossy(&json.stderr);
        assert!(!stdout.contains(secret));
        assert!(!stderr.contains(secret));
        let receipt: serde_json::Value = serde_json::from_str(&stdout).unwrap();
        assert_eq!(receipt["status"], "failed");
        assert!(receipt["error"]["message"]
            .as_str()
            .unwrap()
            .contains("obvious credential"));
    }

    let ordinary_content = "mixed recall marker UID-4821 ERR_AUTH_401 PR-77 Trace-123 password_reset_error=ERR_AUTH_401 token_count=5 api_key_rotation=2 public_key=pub-2026-0002 order_id=ORD-2026-0001";
    let ordinary = fixture.run(&fixture.repo_a, &["remember", ordinary_content]);
    assert_success(&ordinary);
    let ordinary_id = saved_id(&ordinary);

    let secret = "mixed-query-secret-999";
    let query = format!("mixed recall marker DB_PASSWORD={secret}");
    let text_query = fixture.run(&fixture.repo_a, &["recall", &query, "--match", "any"]);
    assert_success(&text_query);
    let text_stdout = String::from_utf8_lossy(&text_query.stdout);
    let text_stderr = String::from_utf8_lossy(&text_query.stderr);
    assert!(!text_stdout.contains(secret));
    assert!(!text_stderr.contains(secret));

    let json_query = fixture.run(
        &fixture.repo_a,
        &["--json", "recall", &query, "--match", "any"],
    );
    assert_success(&json_query);
    let raw_query = String::from_utf8_lossy(&json_query.stdout);
    assert!(!raw_query.contains(secret));
    let receipt: serde_json::Value = serde_json::from_str(&raw_query).unwrap();
    assert_eq!(receipt["query_terms"], serde_json::json!([]));
    assert!(receipt["matched_ids"]
        .as_array()
        .unwrap()
        .contains(&serde_json::json!(ordinary_id)));
    assert!(receipt["returned_ids"]
        .as_array()
        .unwrap()
        .contains(&serde_json::json!(ordinary_id)));

    let text_activity = fixture.run(&fixture.repo_a, &["activity", "list"]);
    assert_success(&text_activity);
    let text_activity_stdout = String::from_utf8_lossy(&text_activity.stdout);
    assert!(!text_activity_stdout.contains(secret));

    let json_activity = fixture.run(&fixture.repo_a, &["--json", "activity", "list"]);
    assert_success(&json_activity);
    let raw_activity = String::from_utf8_lossy(&json_activity.stdout);
    assert!(!raw_activity.contains(secret));
    let activity: serde_json::Value = serde_json::from_str(&raw_activity).unwrap();
    let recalls = activity["events"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|event| event["detail"]["phase"] == "recall")
        .collect::<Vec<_>>();
    assert_eq!(recalls.len(), 2);
    for recall in recalls {
        assert_eq!(
            recall["detail"]["metadata"]["query_terms"],
            serde_json::json!([])
        );
    }

    let connection = rusqlite::Connection::open(fixture.data_dir.join("memocap.db")).unwrap();
    let memories = connection
        .prepare("SELECT content FROM memories")
        .unwrap()
        .query_map([], |row| row.get::<_, String>(0))
        .unwrap()
        .collect::<rusqlite::Result<Vec<_>>>()
        .unwrap();
    assert!(memories.iter().any(|content| content == ordinary_content));
    assert!(!memories.iter().any(|content| content.contains(secret)));
    let stored_events = connection
        .prepare("SELECT event_json FROM activity_events")
        .unwrap()
        .query_map([], |row| row.get::<_, String>(0))
        .unwrap()
        .collect::<rusqlite::Result<Vec<_>>>()
        .unwrap();
    assert!(!stored_events.iter().any(|json| json.contains(secret)));
}
