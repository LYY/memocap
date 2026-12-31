use std::{
    fs,
    path::PathBuf,
    process::{Command, Output},
};

use rusqlite::Connection;

struct Fixture {
    _temp: tempfile::TempDir,
    data_dir: PathBuf,
    home: PathBuf,
    repository: PathBuf,
}

impl Fixture {
    fn new() -> Self {
        let temp = tempfile::tempdir().unwrap();
        let data_dir = temp.path().join("data");
        let home = temp.path().join("home");
        let repository = temp.path().join("repository");
        fs::create_dir_all(&data_dir).unwrap();
        fs::create_dir_all(&home).unwrap();
        fs::create_dir_all(&repository).unwrap();
        let initialized = Command::new("git")
            .args(["init", "--quiet"])
            .current_dir(&repository)
            .status()
            .unwrap();
        assert!(initialized.success());
        Self {
            _temp: temp,
            data_dir,
            home,
            repository,
        }
    }

    fn run(&self, arguments: &[&str]) -> Output {
        Command::new(env!("CARGO_BIN_EXE_memocap"))
            .args(arguments)
            .current_dir(&self.repository)
            .env("MEMOCAP_DATA_DIR", &self.data_dir)
            .env("MEMOCAP_DB", self.data_dir.join("memocap.db"))
            .env("MEMOCAP_HOME", &self.home)
            .env_remove("MEMOCAP_ADDR")
            .env_remove("MEMOCAP_TOKEN")
            .output()
            .unwrap()
    }
}

fn success(output: &Output) {
    assert!(
        output.status.success(),
        "stdout: {}\nstderr: {}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
}

fn saved_id(output: &Output) -> String {
    String::from_utf8_lossy(&output.stdout)
        .trim()
        .strip_prefix("saved #")
        .unwrap()
        .to_owned()
}

fn output_text(output: Output) -> String {
    success(&output);
    String::from_utf8(output.stdout).unwrap()
}

fn position(text: &str, needle: &str) -> usize {
    text.find(needle)
        .unwrap_or_else(|| panic!("{needle:?} missing from {text:?}"))
}

#[test]
fn library_recall_preserves_origins_while_list_and_status_explain_the_visible_stack() {
    // Given
    let fixture = Fixture::new();
    for domain in ["engineering/rust", "engineering/sqlite"] {
        success(&fixture.run(&["scope", "domain", "create", domain]));
        success(&fixture.run(&["scope", "domain", "attach", domain]));
    }
    success(&fixture.run(&[
        "remember",
        "alpha repository weak result",
        "--topic",
        "RÜST STATUS",
    ]));
    success(&fixture.run(&[
        "remember",
        "alpha first-domain hidden result",
        "--domain",
        "engineering/rust",
        "--topic",
        "rüst status",
    ]));
    success(&fixture.run(&[
        "remember",
        "alpha first-domain collision result",
        "--domain",
        "engineering/rust",
        "--topic",
        "collision",
    ]));
    success(&fixture.run(&[
        "remember",
        "alpha second-domain collision result",
        "--domain",
        "engineering/sqlite",
        "--topic",
        "collision",
    ]));
    success(&fixture.run(&[
        "remember",
        "alpha universal hidden repository result",
        "--universal",
        "--topic",
        "rüst status",
    ]));
    success(&fixture.run(&[
        "remember",
        "alpha universal hidden domain result",
        "--universal",
        "--topic",
        "collision",
    ]));
    success(&fixture.run(&[
        "remember",
        "alpha alpha alpha universal strong unkeyed result",
        "--universal",
        "--topic",
        "  ",
    ]));

    // When
    let recall = output_text(fixture.run(&["recall", "alpha", "--limit", "20"]));
    let limited = output_text(fixture.run(&["recall", "alpha", "--limit", "1"]));
    let list = output_text(fixture.run(&["list", "--limit", "20"]));
    let status = output_text(fixture.run(&["status"]));

    // Then
    assert!(recall.contains("alpha repository weak result"));
    assert!(recall.contains("alpha first-domain collision result"));
    assert!(recall.contains("alpha second-domain collision result"));
    assert!(recall.contains("alpha alpha alpha universal strong unkeyed result"));
    assert!(recall.contains("alpha first-domain hidden result"));
    assert!(recall.contains("alpha universal hidden repository result"));
    assert!(recall.contains("alpha universal hidden domain result"));
    assert!(
        position(&recall, "alpha alpha alpha universal strong unkeyed result")
            < position(&recall, "alpha repository weak result")
    );
    assert!(
        position(&recall, "alpha second-domain collision result")
            < position(&recall, "alpha first-domain collision result")
    );
    assert!(
        position(&recall, "alpha alpha alpha universal strong unkeyed result")
            < position(&recall, "alpha second-domain collision result")
    );
    assert!(recall.contains("source_order: 0"));
    assert!(recall.contains("visibility: visible"));
    assert!(limited.contains("alpha alpha alpha universal strong unkeyed result"));
    assert!(!limited.contains("alpha repository weak result"));
    assert!(!limited.contains("alpha first-domain collision result"));
    assert!(!limited.contains("alpha second-domain collision result"));
    assert!(!limited.contains("alpha first-domain hidden result"));
    assert!(!limited.contains("alpha universal hidden repository result"));
    assert!(!limited.contains("alpha universal hidden domain result"));
    assert!(list.contains("alpha first-domain hidden result"));
    assert!(list.contains("alpha universal hidden repository result"));
    assert!(list.contains("visibility: shadowed"));
    assert!(list.contains("shadowed_by: source 0"));
    assert!(list.contains("shadowed_by: source 1"));
    assert!(status.contains("schema_version: 2.4"));
    assert!(status.contains("addressable_total: 7"));
    assert!(status.contains("effective_total: 4"));
    assert_eq!(
        Connection::open(fixture.data_dir.join("memocap.db"))
            .unwrap()
            .query_row("SELECT COUNT(*) FROM memories", [], |row| row
                .get::<_, i64>(0))
            .unwrap(),
        7
    );
}

#[test]
fn deleting_a_topic_origin_removes_only_that_candidate_from_library_recall() {
    // Given
    let fixture = Fixture::new();
    success(&fixture.run(&["scope", "domain", "create", "engineering/rust"]));
    success(&fixture.run(&["scope", "domain", "attach", "engineering/rust"]));
    let repository = fixture.run(&[
        "remember",
        "release repository result",
        "--topic",
        "release",
    ]);
    let domain = fixture.run(&[
        "remember",
        "release domain result",
        "--domain",
        "engineering/rust",
        "--topic",
        "release",
    ]);
    success(&fixture.run(&[
        "remember",
        "release universal result",
        "--universal",
        "--topic",
        "release",
    ]));

    // When
    let before = output_text(fixture.run(&["recall", "release", "--limit", "20"]));
    success(&repository);
    success(&domain);
    assert!(!fixture
        .run(&["forget", &saved_id(&repository)])
        .status
        .success());
    let scope: serde_json::Value =
        serde_json::from_str(&output_text(fixture.run(&["scope", "show", "--json"]))).unwrap();
    let repository_placement = scope["targets"][0]["repository_id"].as_str().unwrap();
    let forget = |id: &str, placement: &str, operation_id: &str| {
        let preview: serde_json::Value = serde_json::from_str(&output_text(fixture.run(&[
            "forget",
            id,
            "--placement",
            placement,
            "--preview",
            "--json",
        ])))
        .unwrap();
        let impact = &preview["forget_preview"];
        let revision = impact["revision"].as_i64().unwrap().to_string();
        let result: serde_json::Value = serde_json::from_str(&output_text(fixture.run(&[
            "forget",
            id,
            "--placement",
            placement,
            "--confirm",
            impact["digest"].as_str().unwrap(),
            "--expected-revision",
            &revision,
            "--operation-id",
            operation_id,
            "--json",
        ])))
        .unwrap();
        assert_eq!(result["status"], "deleted");
        assert_eq!(result["outcome"], "committed");
    };
    forget(
        &saved_id(&repository),
        repository_placement,
        "00000000-0000-0000-0000-000000000901",
    );
    let after_repository_delete = output_text(fixture.run(&["recall", "release", "--limit", "20"]));
    forget(
        &saved_id(&domain),
        "domain:engineering/rust",
        "00000000-0000-0000-0000-000000000902",
    );
    let after_domain_delete = output_text(fixture.run(&["recall", "release", "--limit", "20"]));

    // Then
    assert!(before.contains("release repository result"));
    assert!(before.contains("release domain result"));
    assert!(before.contains("release universal result"));
    assert!(!after_repository_delete.contains("release repository result"));
    assert!(after_repository_delete.contains("release domain result"));
    assert!(after_repository_delete.contains("release universal result"));
    assert!(!after_domain_delete.contains("release domain result"));
    assert!(!after_domain_delete.contains("release repository result"));
    assert!(after_domain_delete.contains("release universal result"));
}
