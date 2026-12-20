mod baseline;
mod identity;
mod lex;
mod prior;
mod structure;
mod upgrade;
mod validation;

use anyhow::{bail, ensure, Result};
use rusqlite::{Connection, OpenFlags, TransactionBehavior};
use std::{path::Path, time::Duration};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SchemaVersion {
    pub major: i64,
    pub minor: i64,
}

impl SchemaVersion {
    pub fn needs_upgrade(self) -> bool {
        self == Self { major: 2, minor: 2 }
    }
}

pub fn version(connection: &Connection) -> Result<SchemaVersion> {
    let mut statement = connection.prepare("SELECT singleton,major,minor FROM schema_metadata")?;
    let rows = statement
        .query_map([], |row| {
            Ok((
                row.get::<_, i64>(0)?,
                row.get::<_, i64>(1)?,
                row.get::<_, i64>(2)?,
            ))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    match rows.as_slice() {
        [(1, major, minor)] if *major >= 1 && *minor >= 0 => Ok(SchemaVersion {
            major: *major,
            minor: *minor,
        }),
        _ => bail!("database schema metadata is malformed"),
    }
}

#[derive(Debug)]
pub(crate) struct UnsupportedVersion(pub SchemaVersion);

impl std::fmt::Display for UnsupportedVersion {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "database schema version {}.{} is not supported",
            self.0.major, self.0.minor
        )
    }
}

impl std::error::Error for UnsupportedVersion {}

pub fn validate(connection: &Connection) -> Result<SchemaVersion> {
    let version = version(connection)?;
    match version {
        SchemaVersion { major: 2, minor: 2 } => upgrade::validate(connection)?,
        SchemaVersion { major: 2, minor: 3 } => validation::current(connection)?,
        _ => return Err(UnsupportedVersion(version).into()),
    }
    Ok(version)
}

pub(crate) fn open(path: &Path, timeout: Duration) -> Result<(Connection, super::SchemaLifecycle)> {
    let parent = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    std::fs::create_dir_all(parent)?;
    let filename = path
        .file_name()
        .ok_or_else(|| anyhow::anyhow!("database path needs a filename"))?;
    let resolved = parent.canonicalize()?.join(filename);
    let mut connection = Connection::open_with_flags(
        resolved,
        OpenFlags::SQLITE_OPEN_READ_WRITE
            | OpenFlags::SQLITE_OPEN_CREATE
            | OpenFlags::SQLITE_OPEN_NO_MUTEX
            | OpenFlags::SQLITE_OPEN_NOFOLLOW,
    )?;
    connection.busy_timeout(timeout)?;
    connection.execute_batch("PRAGMA foreign_keys=ON;")?;
    let lifecycle = prepare(&mut connection)?;
    connection.execute_batch("PRAGMA journal_mode=WAL;")?;
    Ok((connection, lifecycle))
}

/// Open an existing 2.3 database for a narrowly scoped maintenance operation.
/// This deliberately never creates directories, initializes schema, or runs a migration.
pub(crate) fn open_existing_writable(path: &Path, timeout: Duration) -> Result<Connection> {
    let resolved = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."))
        .canonicalize()?
        .join(
            path.file_name()
                .ok_or_else(|| anyhow::anyhow!("database path needs a filename"))?,
        );
    let connection = Connection::open_with_flags(
        resolved,
        OpenFlags::SQLITE_OPEN_READ_WRITE
            | OpenFlags::SQLITE_OPEN_NO_MUTEX
            | OpenFlags::SQLITE_OPEN_NOFOLLOW,
    )?;
    connection.busy_timeout(timeout)?;
    connection.execute_batch("PRAGMA foreign_keys=ON;")?;
    Ok(connection)
}

pub(crate) fn validate_existing_transaction(connection: &Connection) -> Result<()> {
    let version = validate(connection)?;
    ensure!(
        version == (SchemaVersion { major: 2, minor: 3 }),
        "unsupported schema for maintenance"
    );
    for object in structure::objects(connection)? {
        if matches!(
            (object.kind.as_str(), object.name.as_str()),
            ("table", "activity_events") | ("index", "activity_retention")
        ) {
            continue;
        }
        let dependency = lex::tokens(&object.sql)?.iter().any(|token| match token {
            lex::Token::Word(name) | lex::Token::String(name) => {
                name.eq_ignore_ascii_case("activity_events")
            }
            lex::Token::Symbol(_) => false,
        });
        ensure!(
            !object.table.eq_ignore_ascii_case("activity_events") && !dependency,
            "unsupported activity dependency"
        );
    }
    let inward:bool=connection.query_row("SELECT EXISTS(SELECT 1 FROM sqlite_schema s JOIN pragma_foreign_key_list(s.name) f WHERE s.type='table' AND f.[table]='activity_events' COLLATE NOCASE)",[],|r|r.get(0))?;
    ensure!(!inward, "unsupported activity foreign key");
    Ok(())
}

fn prepare(connection: &mut Connection) -> Result<super::SchemaLifecycle> {
    let transaction = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let lifecycle = if structure::objects(&transaction)?.is_empty() {
        transaction.execute_batch(baseline::CORE)?;
        transaction.execute_batch(baseline::EVENTS)?;
        transaction.execute_batch(baseline::ACTIVITY)?;
        transaction.execute_batch(identity::SQL)?;
        super::SchemaLifecycle::Created
    } else {
        match validate(&transaction)? {
            SchemaVersion { major: 2, minor: 2 } => {
                upgrade::apply(&transaction)?;
                transaction.execute("UPDATE schema_metadata SET minor=3 WHERE singleton=1", [])?;
                super::SchemaLifecycle::Upgraded
            }
            SchemaVersion { major: 2, minor: 3 } => super::SchemaLifecycle::Opened,
            _ => bail!("no registered schema migration"),
        }
    };
    ensure!(
        validate(&transaction)? == SchemaVersion { major: 2, minor: 3 },
        "schema preparation did not reach baseline"
    );
    transaction.commit()?;
    Ok(lifecycle)
}

#[cfg(test)]
mod testing;
