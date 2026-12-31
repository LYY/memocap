use serde_json::Value;
use std::{env, fs, path::Path, process::Command};

const README: &str = include_str!("../README.md");
const README_CN: &str = include_str!("../README-CN.md");
const ORIGINAL: &str = "Use the local fixture for smoke tests.";
const REVISED: &str = "Use the read-only local fixture for smoke tests.";

fn example(document: &str, id: &str) -> String {
    let marker = format!("<!-- example:{id} -->\n\n```sh\n");
    document
        .split_once(&marker)
        .and_then(|(_, rest)| rest.split_once("\n```"))
        .unwrap_or_else(|| panic!("missing runnable example: {id}"))
        .0
        .to_owned()
}

fn run(root: &Path, script: &str, success: bool) -> Vec<Value> {
    let binary = Path::new(env!("CARGO_BIN_EXE_memocap"));
    let path = env::join_paths([
        binary.parent().unwrap(),
        Path::new("/usr/bin"),
        Path::new("/bin"),
    ])
    .expect("construct example PATH");
    let cwd = root.join("cwd");
    let db = cwd.join("example.sqlite");
    fs::create_dir_all(&cwd).expect("create example cwd");
    assert_eq!(cwd.canonicalize().unwrap(), cwd);
    assert!(db.starts_with(root));
    match db.symlink_metadata() {
        Ok(metadata) => assert!(metadata.is_file() && db.canonicalize().unwrap() == db),
        Err(error) => assert_eq!(error.kind(), std::io::ErrorKind::NotFound),
    }

    let mut command = Command::new("/bin/sh");
    command
        .args(["-eu", "-c", script])
        .env_clear()
        .env("PATH", path)
        .env("MEMOCAP_DB", db)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .current_dir(cwd);
    for name in [
        "HOME",
        "MEMOCAP_HOME",
        "MEMOCAP_DATA_DIR",
        "XDG_CONFIG_HOME",
        "XDG_DATA_HOME",
        "XDG_CACHE_HOME",
        "XDG_STATE_HOME",
        "XDG_RUNTIME_DIR",
    ] {
        let dir = root.join(name);
        fs::create_dir_all(&dir).unwrap();
        command.env(name, dir);
    }
    let output = command.output().expect("execute documented commands");
    assert_eq!(
        output.status.success(),
        success,
        "{}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout)
        .unwrap()
        .lines()
        .map(|line| {
            let receipt: Value = serde_json::from_str(line).expect("JSON receipt from example");
            assert_eq!(receipt["format_version"], 1);
            assert_eq!(receipt["package_version"], "0.11.0");
            receipt
        })
        .collect()
}

#[test]
fn documented_save_revision_and_stale_writer_round_trip() {
    for (language, document) in [("en", README), ("zh", README_CN)] {
        let directory = tempfile::Builder::new()
            .prefix(&format!("memocap-v011-examples-{language}-"))
            .tempdir()
            .expect("own example scratch directory");
        let root = directory.path().canonicalize().unwrap();

        let receipts = run(&root, &example(document, "v011-save-revise"), true);
        let [prepare, status, save, before, revise, result, after] = receipts.as_slice() else {
            panic!(
                "expected seven receipts in {language}, got {}",
                receipts.len()
            );
        };
        assert_eq!(prepare["status"], "ok");
        assert_eq!(status["inspection"]["core_status"], "ready");
        assert_eq!(status["inspection"]["schema_version"], "2.4");
        assert_eq!(save["status"], "inserted");
        assert_eq!(save["outcome"], "committed");
        assert_eq!(save["returned_ids"], serde_json::json!([1]));
        assert_eq!(before["results"][0]["memory"]["content"], ORIGINAL);
        assert_eq!(before["results"][0]["revision"], 1);
        assert_eq!(revise["status"], "updated");
        assert_eq!(revise["outcome"], "committed");
        assert_eq!(revise["revision_result"]["memory_id"], 1);
        assert_eq!(revise["revision_result"]["revision"], 2);
        assert_eq!(result["mutation_code"], "committed");
        assert_eq!(result["revision_result"], revise["revision_result"]);
        assert_eq!(after["results"][0]["memory"]["id"], 1);
        assert_eq!(after["results"][0]["memory"]["placement"], "universal");
        assert_eq!(after["results"][0]["memory"]["content"], REVISED);
        assert_eq!(after["results"][0]["revision"], 2);

        let stale = run(&root, &example(document, "v011-stale-revision"), false);
        let [failure] = stale.as_slice() else {
            panic!("expected one failure receipt in {language}");
        };
        assert_eq!(failure["status"], "failed");
        assert_eq!(failure["error"]["code"], "operation_failed");
        assert!(failure["error"]["message"]
            .as_str()
            .unwrap()
            .contains("revision conflict"));

        let readback = run(&root, &example(document, "v011-read-history"), true);
        let [current, history] = readback.as_slice() else {
            panic!("expected exact read and history receipts in {language}");
        };
        assert_eq!(current["results"], after["results"]);
        let versions = history["revisions"].as_array().unwrap();
        assert_eq!(versions.len(), 2);
        assert_eq!(versions[0]["revision"], 2);
        assert_eq!(versions[0]["content"], REVISED);
        assert_eq!(versions[1]["revision"], 1);
        assert_eq!(versions[1]["content"], ORIGINAL);
        directory.close().expect("remove example scratch directory");
    }
}
