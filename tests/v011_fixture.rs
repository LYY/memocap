#[path = "support/v011.rs"]
mod v011;

use rusqlite::Connection;
use serde_json::{json, Value};
use std::{fs, process::Command};
use v011::{capture_ids, snapshot, Frozen};

#[test]
fn independent_copies_match_frozen_v0101_structure_and_rows() {
    let ids = capture_ids();
    assert_eq!(
        ids.source_commit,
        "50cf3683adac112a5f3ded54f0639521346517a6"
    );
    assert_eq!((&*ids.package, &*ids.schema), ("0.10.1", "2.3"));

    for kind in [Frozen::Empty, Frozen::Seeded, Frozen::Wal] {
        let fixture = kind.copy();
        let db = fixture.readonly();
        assert!(
            kind.differences(&db).is_empty(),
            "{:?}",
            kind.differences(&db)
        );
        let actual = snapshot(&db);
        assert_eq!(actual["version"], json!([[1, 2, 3]]));
        assert_eq!(actual["integrity"], "ok");
        assert_eq!(actual["foreign_key_violations"], 0);
    }
}

#[test]
fn same_topic_resolves_to_a_and_e_but_only_a_is_in_trial() {
    let ids = capture_ids();
    let a = ids.memories["A"];
    let e = ids.memories["E"];
    let empty = snapshot(&Frozen::Empty.copy().readonly());
    let seeded = snapshot(&Frozen::Seeded.copy().readonly());
    let wal = Frozen::Wal.copy();
    let db = wal.readonly();
    let actual = snapshot(&db);
    assert_eq!(empty["fts_trial"], json!([]));
    assert_eq!(seeded["fts_trial"], json!([a]));
    assert_eq!(actual["fts_trial"], json!([a, e]));
    assert_eq!(actual["fts_alias"], json!([a, e]));

    let mut query = db
        .prepare(
            "SELECT m.id,m.placement_kind,coalesce(m.domain_id,m.repository_id)
         FROM memories_fts JOIN memories m ON m.id=memories_fts.rowid
         WHERE memories_fts MATCH '\"trial-credit\"' AND m.topic_key='trial-credit'
         ORDER BY m.id",
        )
        .unwrap();
    let matching = query
        .query_map([], |row| {
            Ok((
                row.get::<_, i64>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
            ))
        })
        .unwrap()
        .collect::<rusqlite::Result<Vec<_>>>()
        .unwrap();
    assert_eq!(
        matching,
        [
            (a, "domain".into(), "trial".into()),
            (e, "repository".into(), ids.repositories["other"].clone())
        ]
    );
}

#[test]
fn credit_pending_environment_and_unverified_legacy_row_do_not_collapse() {
    let ids = capture_ids();
    let fixture = Frozen::Seeded.copy();
    let db = fixture.readonly();
    let actual = snapshot(&db);
    let [b, c, d] = [ids.memories["B"], ids.memories["C"], ids.memories["D"]];
    let mut expected = [b, c, d];
    expected.sort_unstable();
    assert_eq!(actual["fts_pending"], json!(expected));
    for (id, repo, content) in [
        (b, "benefits", "已核对合成正式回执"),
        (c, "console", "只使用模拟结算"),
        (d, "benefits", "没有结算回执"),
    ] {
        let (repo_id, body): (String, String) = db.query_row(
            "SELECT repository_id,content FROM memories WHERE id=?1 AND placement_kind='repository'",
            [id], |row| Ok((row.get(0)?, row.get(1)?)),
        ).unwrap();
        assert_eq!(repo_id, ids.repositories[repo]);
        assert!(
            body.contains(content),
            "wrong environment or evidence for #{id}"
        );
    }
    assert_eq!(
        db.query_row(
            "SELECT count(*) FROM memory_provenance WHERE memory_id=?1",
            [d],
            |row| row.get::<_, i64>(0)
        )
        .unwrap(),
        0
    );
}

#[test]
fn identities_and_transfer_provenance_match_real_ids() {
    let ids = capture_ids();
    let actual = snapshot(&Frozen::Wal.copy().readonly());
    let console = &ids.repositories["console"];
    assert_eq!(ids.repositories["console-branch"], *console);
    assert_eq!(
        ids.repositories["console-detached/src/components"],
        *console
    );
    for (repo, remote) in [
        ("console", "engineering/console"),
        ("benefits", "engineering/benefits"),
        ("settlement", "engineering/settlement"),
        ("other", "unrelated/other"),
    ] {
        let row = actual["identities"]
            .as_array()
            .unwrap()
            .iter()
            .find(|row| row[0] == ids.repositories[repo])
            .unwrap();
        assert_eq!(
            &row.as_array().unwrap()[1..5],
            &[
                json!(remote),
                json!("remote"),
                json!("local"),
                json!(format!("example.invalid/{remote}"))
            ]
        );
    }
    let mut attached: Vec<_> = ["benefits", "console", "settlement"]
        .map(|repo| json!([ids.repositories[repo], "trial", 0]))
        .into();
    attached.sort_by(|left, right| left[0].as_str().cmp(&right[0].as_str()));
    assert_eq!(actual["attachments"], json!(attached));
    let provenance = actual["provenance"].as_array().unwrap();
    assert_eq!(provenance.len(), 1);
    assert_eq!(
        &provenance[0].as_array().unwrap()[..7],
        &[
            json!(ids.memories["convention"]),
            json!(ids.memories["convention_source"]),
            json!("repository"),
            json!(ids.repositories["settlement"]),
            Value::Null,
            json!("copy"),
            json!(ids.copy_operation),
        ]
    );
    let ledger = actual["ledger"].as_array().unwrap();
    assert_eq!(ledger.len(), 1);
    assert_eq!(ledger[0][0], ids.copy_operation);
    let result: Value = serde_json::from_str(ledger[0][4].as_str().unwrap()).unwrap();
    assert_eq!(result["memory_id"], ids.memories["convention"]);
    assert_eq!(result["to"], "domain:trial");
}

#[test]
fn matching_schema_version_does_not_hide_malformed_ddl() {
    let fixture = Frozen::Seeded.copy();
    let db = Connection::open(&fixture.database).unwrap();
    db.execute_batch("DROP TRIGGER memories_ai").unwrap();
    assert_eq!(
        Frozen::Seeded.differences(&db),
        ["ddl"],
        "missing FTS insert trigger"
    );
}

#[test]
fn matching_schema_version_does_not_hide_missing_ledger() {
    let fixture = Frozen::Seeded.copy();
    let db = Connection::open(&fixture.database).unwrap();
    assert_eq!(db.execute("DELETE FROM operation_ledger", []).unwrap(), 1);
    assert_eq!(
        Frozen::Seeded.differences(&db),
        ["ledger"],
        "missing committed transfer ledger"
    );
    assert!(Frozen::Seeded
        .differences(&Frozen::Seeded.copy().readonly())
        .is_empty());
}

#[test]
fn wal_capture_preserves_committed_extension_and_prior_activity_bytes() {
    let seeded = snapshot(&Frozen::Seeded.copy().readonly());
    let wal = snapshot(&Frozen::Wal.copy().readonly());
    assert_eq!(seeded["extension"], json!([["seed", "00FF"]]));
    assert_eq!(
        wal["extension"],
        json!([["seed", "00FF"], ["wal-committed", "01FE"]])
    );
    let prior = seeded["activity"].as_array().unwrap();
    let captured = wal["activity"].as_array().unwrap();
    assert_eq!(captured.len(), prior.len() + 1);
    assert_eq!(&captured[..prior.len()], prior);
}

#[test]
fn credential_sentinel_fails_without_persisting_in_sqlite_or_output() {
    let home = tempfile::Builder::new()
        .prefix("v011-denied-")
        .tempdir()
        .unwrap();
    let db = home.path().join("core.db");
    let cli = |args: &[&str]| {
        let mut command = Command::new(env!("CARGO_BIN_EXE_memocap"));
        command
            .env_clear()
            .env("HOME", home.path())
            .env("MEMOCAP_DB", &db)
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .current_dir(home.path());
        if let Some(path) = std::env::var_os("PATH") {
            command.env("PATH", path);
        }
        command.args(args).output().unwrap()
    };
    assert!(cli(&["activity", "prepare", "--json"]).status.success());
    let before = fs::read(&db).unwrap();
    let sentinel = "MEMOCAP_V011_SYNTHETIC_SENTINEL_NOT_A_SECRET";
    let denied = cli(&["remember", &format!("password={sentinel}"), "--json"]);
    assert_eq!(denied.status.code(), Some(1));
    let receipt: Value = serde_json::from_slice(&denied.stdout).unwrap();
    assert_eq!(receipt["status"], "failed");
    assert_eq!(receipt["error"]["code"], "operation_failed");
    assert_eq!(receipt["returned_ids"], json!([]));
    let combined = [denied.stdout, denied.stderr].concat();
    assert!(!String::from_utf8_lossy(&combined).contains(sentinel));
    assert_eq!(fs::read(&db).unwrap(), before);
    for entry in fs::read_dir(home.path()).unwrap() {
        let entry = entry.unwrap();
        if entry.file_type().unwrap().is_file() {
            assert!(!fs::read(entry.path())
                .unwrap()
                .windows(sentinel.len())
                .any(|bytes| bytes == sentinel.as_bytes()));
        }
    }
}
