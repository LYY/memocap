use rusqlite::{Connection, OpenFlags};
use serde::Deserialize;
use serde_json::Value;
use std::{collections::BTreeMap, fs, path::PathBuf};
use tempfile::TempDir;

const SNAPSHOT: &str = include_str!("../fixtures/v011/snapshot.sql");
const EXTENSION: &str = include_str!("../fixtures/v011/extension.sql");

#[derive(Clone, Copy)]
pub enum Frozen {
    Empty,
    Seeded,
    Wal,
}

impl Frozen {
    fn artifacts(self) -> (&'static [u8], &'static str) {
        match self {
            Self::Empty => (
                include_bytes!("../fixtures/v011/empty.sqlite"),
                include_str!("../fixtures/v011/empty.json"),
            ),
            Self::Seeded => (
                include_bytes!("../fixtures/v011/seeded.sqlite"),
                include_str!("../fixtures/v011/seeded.json"),
            ),
            Self::Wal => (
                include_bytes!("../fixtures/v011/wal.sqlite"),
                include_str!("../fixtures/v011/wal.json"),
            ),
        }
    }

    pub fn copy(self) -> PriorFixture {
        let root = tempfile::Builder::new()
            .prefix("v011-prior-")
            .tempdir()
            .unwrap();
        let database = root.path().join("core.db");
        fs::write(&database, self.artifacts().0).unwrap();
        PriorFixture {
            database,
            _root: root,
        }
    }

    pub fn expected(self) -> Value {
        serde_json::from_str(self.artifacts().1).unwrap()
    }

    pub fn differences(self, db: &Connection) -> Vec<String> {
        let expected = self.expected();
        let actual = snapshot(db);
        expected
            .as_object()
            .unwrap()
            .keys()
            .chain(actual.as_object().unwrap().keys())
            .collect::<std::collections::BTreeSet<_>>()
            .into_iter()
            .filter(|section| expected.get(*section) != actual.get(*section))
            .cloned()
            .collect()
    }
}

pub struct PriorFixture {
    pub database: PathBuf,
    _root: TempDir,
}

impl PriorFixture {
    pub fn readonly(&self) -> Connection {
        Connection::open_with_flags(&self.database, OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap()
    }
}

#[derive(Deserialize)]
pub struct CaptureIds {
    pub source_commit: String,
    pub package: String,
    pub schema: String,
    pub repositories: BTreeMap<String, String>,
    pub memories: BTreeMap<String, i64>,
    pub copy_operation: String,
}

pub fn capture_ids() -> CaptureIds {
    serde_json::from_str(include_str!("../fixtures/v011/ids.json")).unwrap()
}

pub fn snapshot(db: &Connection) -> Value {
    let raw: String = db.query_row(SNAPSHOT, [], |row| row.get(0)).unwrap();
    let mut result: Value = serde_json::from_str(&raw).unwrap();
    if result["ddl"]
        .as_array()
        .unwrap()
        .iter()
        .any(|row| row[0] == "table" && row[1] == "fixture_extension")
    {
        let data: String = db.query_row(EXTENSION, [], |row| row.get(0)).unwrap();
        result["extension"] = serde_json::from_str(&data).unwrap();
    }
    result
}
