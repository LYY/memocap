use anyhow::{bail, ensure, Context, Result};
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::{collections::BTreeSet, fs, path::Path};

const CASE_IDS: &[&str] = &[
    "B01", "B02", "B03", "B04", "B05", "H01", "H02", "W01", "W02", "T01", "C01", "C02", "C03",
    "C04", "C05", "M01", "M02", "M03", "M04", "M05", "M06", "M07", "M08", "M09", "M10", "M11",
    "M12",
];

#[derive(Deserialize)]
struct Receipt {
    schema_version: u32,
    task: u32,
    status: String,
    source: Identity,
    binary: Identity,
    harness: Identity,
    cases: Vec<Case>,
}

#[derive(Deserialize)]
struct Identity {
    sha256: String,
}

#[derive(Deserialize, PartialEq)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
enum Status {
    Pass,
    Fail,
    NotRun,
}

#[derive(Deserialize)]
struct Case {
    id: String,
    status: Status,
    command: String,
    platform: String,
    strategy: String,
    expected: String,
    actual: String,
    source_sha256: String,
    binary_sha256: String,
    harness_sha256: String,
    evidence: Vec<Artifact>,
}

#[derive(Deserialize)]
struct Artifact {
    path: String,
    sha256: String,
    bytes: u64,
}

fn validate(receipt: &Receipt, root: &Path, expected: [&str; 3]) -> Result<()> {
    ensure!(
        receipt.schema_version == 1 && receipt.task == 10,
        "wrong receipt schema or task"
    );
    ensure!(
        matches!(receipt.status.as_str(), "offline_pass" | "offline_blocked"),
        "unknown offline verdict"
    );
    for (label, actual, expected) in [
        ("source_sha256", &receipt.source.sha256, expected[0]),
        ("binary_sha256", &receipt.binary.sha256, expected[1]),
        ("harness_sha256", &receipt.harness.sha256, expected[2]),
    ] {
        ensure!(
            expected.len() == 64
                && expected
                    .bytes()
                    .all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')),
            "invalid expected {label}"
        );
        ensure!(actual == expected, "receipt {label} mismatch");
    }

    let mut missing = CASE_IDS.iter().copied().collect::<BTreeSet<_>>();
    let root = root.canonicalize()?;
    for case in &receipt.cases {
        let id = &case.id;
        ensure!(
            missing.remove(id.as_str()),
            "unexpected or duplicate case {id}"
        );
        for (label, actual, expected) in [
            ("source_sha256", &case.source_sha256, expected[0]),
            ("binary_sha256", &case.binary_sha256, expected[1]),
            ("harness_sha256", &case.harness_sha256, expected[2]),
        ] {
            ensure!(actual == expected, "case {id} {label} mismatch");
        }
        for text in [
            &case.command,
            &case.platform,
            &case.strategy,
            &case.expected,
            &case.actual,
        ] {
            ensure!(
                !text.trim().is_empty(),
                "case {id} has missing traceability"
            );
        }
        match case.status {
            Status::NotRun => ensure!(
                case.evidence.is_empty(),
                "case {id} NOT_RUN cannot claim evidence"
            ),
            Status::Pass | Status::Fail => {
                ensure!(!case.evidence.is_empty(), "case {id} is missing evidence")
            }
        }
        if matches!(id.as_str(), "H01" | "H02") {
            ensure!(
                case.status == Status::NotRun,
                "case {id} requires an authorized real host"
            );
        } else if receipt.status == "offline_pass" {
            ensure!(
                case.status == Status::Pass,
                "case {id} prevents offline PASS"
            );
        }
        for artifact in &case.evidence {
            validate_artifact(&root, artifact)
                .with_context(|| format!("case {id} evidence {}", artifact.path))?;
        }
    }
    if let Some(id) = missing.first() {
        bail!("missing planned case {id}");
    }
    Ok(())
}

fn validate_artifact(root: &Path, item: &Artifact) -> Result<()> {
    let relative = Path::new(&item.path);
    ensure!(
        relative
            .components()
            .all(|c| matches!(c, std::path::Component::Normal(_))),
        "expected a relative evidence path"
    );
    let path = root.join(relative).canonicalize()?;
    ensure!(
        path.starts_with(root) && path.is_file(),
        "evidence is not a file inside the attempt"
    );
    let bytes = fs::read(path)?;
    ensure!(
        bytes.iter().any(|b| !b.is_ascii_whitespace()),
        "empty evidence file"
    );
    ensure!(
        u64::try_from(bytes.len())? == item.bytes,
        "evidence size mismatch"
    );
    ensure!(
        format!("{:x}", Sha256::digest(&bytes)) == item.sha256,
        "evidence SHA-256 mismatch"
    );
    Ok(())
}

fn validate_file(path: &Path, expected: [&str; 3]) -> Result<()> {
    let receipt = serde_json::from_slice(&fs::read(path)?)?;
    validate(
        &receipt,
        path.parent().context("missing attempt directory")?,
        expected,
    )
}

#[test]
fn validates_task10_receipt_when_supplied() -> Result<()> {
    let Some(path) = std::env::var_os("MEMOCAP_V011_ACCEPTANCE_RECEIPT") else {
        println!("External Task 10 receipt not supplied; synthetic controls are separate tests");
        return Ok(());
    };
    let digest_keys = [
        "MEMOCAP_V011_SOURCE_SHA256",
        "MEMOCAP_V011_BINARY_SHA256",
        "MEMOCAP_V011_HARNESS_SHA256",
    ];
    let [source, binary, harness] = digest_keys.map(std::env::var);
    validate_file(Path::new(&path), [&source?, &binary?, &harness?])?;
    println!("Validated Task 10 receipt against evidence files and independent identities");
    Ok(())
}

const SOURCE: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
const BINARY: &str = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";
const HARNESS: &str = "cccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccc";
const EXPECTED: [&str; 3] = [SOURCE, BINARY, HARNESS];

fn sample(root: &Path) -> serde_json::Value {
    use serde_json::json;

    let report = b"synthetic observation: pass\n";
    fs::write(root.join("synthetic.log"), report).unwrap();
    let artifact = json!({"path": "synthetic.log", "sha256": format!("{:x}", Sha256::digest(report)), "bytes": report.len()});
    let cases = CASE_IDS.iter().map(|id| {
        let host = matches!(*id, "H01" | "H02");
        json!({
            "id": id, "status": if host { "NOT_RUN" } else { "PASS" },
            "command": if host { "not invoked" } else { "synthetic check" },
            "platform": "synthetic", "strategy": "synthetic sample",
            "expected": "passing observation", "actual": if host { "host not authorized" } else { "passing observation" },
            "source_sha256": SOURCE, "binary_sha256": BINARY, "harness_sha256": HARNESS,
            "evidence": if host { vec![] } else { vec![artifact.clone()] },
        })
    }).collect::<Vec<_>>();
    json!({"schema_version": 1, "task": 10, "status": "offline_pass", "cases": cases,
        "source": { "sha256": SOURCE }, "binary": { "sha256": BINARY }, "harness": { "sha256": HARNESS }})
}

#[test]
fn receipt_accepts_valid_synthetic_sample() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("task-10-v0-11.json");
    fs::write(&path, serde_json::to_vec(&sample(root.path())).unwrap()).unwrap();

    validate_file(&path, EXPECTED).unwrap();
}

#[test]
fn receipt_rejects_missing_case() {
    let root = tempfile::tempdir().unwrap();
    let mut sample = sample(root.path());
    sample["cases"].as_array_mut().unwrap().remove(0);
    let receipt = serde_json::from_value(sample).unwrap();

    let error = validate(&receipt, root.path(), EXPECTED).unwrap_err();
    assert_eq!(error.to_string(), "missing planned case B01");
}

#[test]
fn receipt_rejects_consistent_but_wrong_digest() {
    let root = tempfile::tempdir().unwrap();
    let receipt = serde_json::from_value(sample(root.path())).unwrap();

    let error = validate(&receipt, root.path(), [SOURCE, HARNESS, HARNESS]).unwrap_err();
    assert_eq!(error.to_string(), "receipt binary_sha256 mismatch");
}

#[test]
fn receipt_rejects_fabricated_success_with_empty_logs() {
    let root = tempfile::tempdir().unwrap();
    let receipt = serde_json::from_value(sample(root.path())).unwrap();
    fs::write(root.path().join("synthetic.log"), []).unwrap();

    let error = validate(&receipt, root.path(), EXPECTED).unwrap_err();
    assert_eq!(
        format!("{error:#}"),
        "case B01 evidence synthetic.log: empty evidence file"
    );
}

#[test]
fn receipt_rejects_missing_evidence_file() {
    let root = tempfile::tempdir().unwrap();
    let receipt = serde_json::from_value(sample(root.path())).unwrap();
    fs::remove_file(root.path().join("synthetic.log")).unwrap();

    let error = validate(&receipt, root.path(), EXPECTED).unwrap_err();
    assert_eq!(error.to_string(), "case B01 evidence synthetic.log");
    assert_eq!(
        error.downcast_ref::<std::io::Error>().unwrap().kind(),
        std::io::ErrorKind::NotFound
    );
}

#[test]
fn receipt_rejects_nonempty_evidence_with_wrong_declared_size() {
    let root = tempfile::tempdir().unwrap();
    let mut sample = sample(root.path());
    sample["cases"][0]["evidence"][0]["bytes"] = 1.into();
    let receipt = serde_json::from_value(sample).unwrap();

    let error = validate(&receipt, root.path(), EXPECTED).unwrap_err();
    assert_eq!(
        format!("{error:#}"),
        "case B01 evidence synthetic.log: evidence size mismatch"
    );
}

#[test]
fn receipt_rejects_well_formed_but_wrong_evidence_digest() {
    let root = tempfile::tempdir().unwrap();
    let mut sample = sample(root.path());
    sample["cases"][0]["evidence"][0]["sha256"] = SOURCE.into();
    let receipt = serde_json::from_value(sample).unwrap();

    let error = validate(&receipt, root.path(), EXPECTED).unwrap_err();
    assert_eq!(
        format!("{error:#}"),
        "case B01 evidence synthetic.log: evidence SHA-256 mismatch"
    );
}

#[cfg(unix)]
#[test]
fn receipt_rejects_symlink_to_evidence_outside_attempt() {
    let scratch = tempfile::tempdir().unwrap();
    let root = scratch.path().join("attempt");
    fs::create_dir(&root).unwrap();
    let receipt = serde_json::from_value(sample(&root)).unwrap();
    let log = root.join("synthetic.log");
    let outside = scratch.path().join("synthetic.log");
    fs::rename(&log, &outside).unwrap();
    std::os::unix::fs::symlink(outside, log).unwrap();

    let error = validate(&receipt, &root, EXPECTED).unwrap_err();
    assert_eq!(
        format!("{error:#}"),
        "case B01 evidence synthetic.log: evidence is not a file inside the attempt"
    );
}
