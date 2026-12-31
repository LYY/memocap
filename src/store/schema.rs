mod baseline;
mod identity;
mod lex;
mod structure;
mod upgrade;
mod validation;

use anyhow::{bail, ensure, Context, Result};
use rusqlite::{Connection, DatabaseName, OpenFlags, TransactionBehavior};
use std::{
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SchemaVersion {
    pub major: i64,
    pub minor: i64,
}

impl SchemaVersion {
    pub fn needs_upgrade(self) -> bool {
        self == Self { major: 2, minor: 3 }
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
        SchemaVersion { major: 2, minor: 3 } => upgrade::validate(connection)?,
        SchemaVersion { major: 2, minor: 4 } => validation::current(connection)?,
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
    let lifecycle = open_prepared(&mut connection)?;
    connection.execute_batch("PRAGMA journal_mode=WAL;")?;
    Ok((connection, lifecycle))
}

pub(crate) fn prepare(
    path: &Path,
    timeout: Duration,
) -> Result<(Connection, super::SchemaLifecycle)> {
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
    let lifecycle = prepare_existing(&mut connection, path)?;
    // Switching an existing database to WAL needs an exclusive lock even after
    // migration committed, and can fail if a competing prepare is still open.
    if lifecycle == super::SchemaLifecycle::Created {
        connection.execute_batch("PRAGMA journal_mode=WAL;")?;
    }
    Ok((connection, lifecycle))
}

/// Open an existing 2.4 database for a narrowly scoped maintenance operation.
/// This deliberately never creates directories, initializes schema, or runs a migration.
pub(crate) fn open_existing_writable(path: &Path, timeout: Duration) -> Result<Connection> {
    if path.file_name().is_none() {
        anyhow::bail!("database path needs a filename");
    }
    let connection = Connection::open_with_flags(
        path,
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
        version == (SchemaVersion { major: 2, minor: 4 }),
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

fn open_prepared(connection: &mut Connection) -> Result<super::SchemaLifecycle> {
    let transaction = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let lifecycle = if structure::objects(&transaction)?.is_empty() {
        transaction.execute_batch(baseline::CORE)?;
        transaction.execute_batch(baseline::EVENTS)?;
        transaction.execute_batch(baseline::ACTIVITY)?;
        transaction.execute_batch(identity::SQL)?;
        transaction.execute_batch(baseline::V24)?;
        transaction.execute("UPDATE schema_metadata SET minor=4 WHERE singleton=1", [])?;
        super::SchemaLifecycle::Created
    } else {
        match validate(&transaction)? {
            SchemaVersion { major: 2, minor: 4 } => super::SchemaLifecycle::Opened,
            _ => bail!(
                "database requires explicit preparation: run `memocap activity prepare --json`"
            ),
        }
    };
    ensure!(
        validate(&transaction)? == SchemaVersion { major: 2, minor: 4 },
        "schema preparation did not reach baseline"
    );
    transaction.commit()?;
    Ok(lifecycle)
}

fn prepare_existing(connection: &mut Connection, path: &Path) -> Result<super::SchemaLifecycle> {
    if structure::objects(connection)?.is_empty() {
        return open_prepared(connection);
    }
    // Validate and back up one consistent read snapshot. The authoritative
    // version check is repeated after BEGIN IMMEDIATE below.
    let snapshot = connection.transaction()?;
    let observed = validate(&snapshot)?;
    if observed == (SchemaVersion { major: 2, minor: 4 }) {
        snapshot.commit()?;
        return Ok(super::SchemaLifecycle::Opened);
    }
    ensure!(
        observed == (SchemaVersion { major: 2, minor: 3 }),
        "only exact schema 2.3 can be prepared"
    );
    let backup = backup_for_upgrade(&snapshot, path)?;
    if let Err(error) = snapshot.commit() {
        return complete_with_backup_cleanup(
            Err(anyhow::Error::new(error).context("legacy snapshot commit failed")),
            backup,
        );
    }

    let transaction = match connection.transaction_with_behavior(TransactionBehavior::Immediate) {
        Ok(transaction) => transaction,
        Err(error) => {
            return complete_with_backup_cleanup(
                Err(anyhow::Error::new(error).context("schema preparation write lock failed")),
                backup,
            )
        }
    };
    let locked = match validate(&transaction) {
        Ok(locked) => locked,
        Err(error) => {
            return complete_with_backup_cleanup(
                Err(error.context("locked revalidation failed")),
                backup,
            )
        }
    };
    if locked == (SchemaVersion { major: 2, minor: 4 }) {
        let result = transaction
            .commit()
            .map(|()| super::SchemaLifecycle::Opened)
            .map_err(|error| {
                anyhow::Error::new(error).context("competing preparation commit failed")
            });
        return complete_with_backup_cleanup(result, backup);
    }
    if locked != (SchemaVersion { major: 2, minor: 3 }) {
        return complete_with_backup_cleanup(
            Err(anyhow::anyhow!(
                "locked revalidation failed: schema changed before preparation lock"
            )),
            backup,
        );
    }
    let result = (|| {
        upgrade::apply(&transaction)?;
        transaction.execute("UPDATE schema_metadata SET minor=4 WHERE singleton=1", [])?;
        ensure!(
            validate(&transaction)? == (SchemaVersion { major: 2, minor: 4 }),
            "schema preparation did not reach 2.4"
        );
        transaction.commit()?;
        Ok(super::SchemaLifecycle::Upgraded)
    })()
    .map_err(|error| error.context("schema upgrade transaction rolled back"));
    complete_with_backup_cleanup(result, backup)
}

struct BackupArtifact {
    path: PathBuf,
    directory: PathBuf,
    cleaned: bool,
}

impl BackupArtifact {
    fn cleanup(&mut self) -> Result<()> {
        let mut errors = Vec::new();
        if let Err(error) = std::fs::remove_file(&self.path) {
            if error.kind() != std::io::ErrorKind::NotFound {
                errors.push(format!("{}: {error}", self.path.display()));
            }
        }
        match std::fs::read_dir(&self.directory) {
            Ok(entries) => {
                for entry in entries {
                    match entry {
                        Ok(entry) => {
                            let path = entry.path();
                            if path == self.path {
                                continue;
                            }
                            if let Err(error) = std::fs::remove_file(&path) {
                                if error.kind() != std::io::ErrorKind::NotFound {
                                    errors.push(format!("{}: {error}", path.display()));
                                }
                            }
                        }
                        Err(error) => errors.push(format!(
                            "read backup directory {}: {error}",
                            self.directory.display()
                        )),
                    }
                }
            }
            Err(error) if error.kind() != std::io::ErrorKind::NotFound => errors.push(format!(
                "read backup directory {}: {error}",
                self.directory.display()
            )),
            Err(_) => {}
        }
        if let Err(error) = std::fs::remove_dir(&self.directory) {
            if error.kind() != std::io::ErrorKind::NotFound {
                errors.push(format!("{}: {error}", self.directory.display()));
            }
        }
        if errors.is_empty() {
            self.cleaned = true;
            Ok(())
        } else {
            bail!("{}", errors.join("; "))
        }
    }
}

impl Drop for BackupArtifact {
    fn drop(&mut self) {
        if self.cleaned {
            return;
        }
        let _ = std::fs::remove_file(&self.path);
        if let Ok(entries) = std::fs::read_dir(&self.directory) {
            for entry in entries.flatten() {
                let _ = std::fs::remove_file(entry.path());
            }
        }
        let _ = std::fs::remove_dir(&self.directory);
    }
}

fn complete_with_backup_cleanup<T>(result: Result<T>, mut backup: BackupArtifact) -> Result<T> {
    match (result, backup.cleanup()) {
        (Ok(value), Ok(())) => Ok(value),
        (Err(error), Ok(())) => Err(error),
        (Ok(_), Err(error)) => Err(error.context("schema backup cleanup failed")),
        (Err(error), Err(cleanup_error)) => Err(error.context(format!(
            "schema backup cleanup also failed: {cleanup_error}"
        ))),
    }
}

fn backup_for_upgrade(connection: &Connection, path: &Path) -> Result<BackupArtifact> {
    static NEXT_BACKUP: AtomicU64 = AtomicU64::new(0);
    let ordinal = NEXT_BACKUP.fetch_add(1, Ordering::Relaxed);
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|error| anyhow::anyhow!("system clock before Unix epoch: {error}"))?
        .as_nanos();
    let filename = path
        .file_name()
        .ok_or_else(|| anyhow::anyhow!("database path needs a filename"))?;
    let filename_label = filename.to_string_lossy();
    let directory = std::env::temp_dir().join(format!(
        "memocap-schema-backup-{}-{stamp}-{ordinal}-{filename_label}",
        std::process::id(),
    ));
    let mut builder = std::fs::DirBuilder::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        builder.mode(0o700);
    }
    builder.create(&directory).with_context(|| {
        format!(
            "create private staged backup directory {}",
            directory.display()
        )
    })?;
    let backup = directory.join(filename);
    let artifact = BackupArtifact {
        path: backup.clone(),
        directory,
        cleaned: false,
    };
    let result = (|| {
        // `connection` is the already validated read transaction. Reopening
        // the file here would establish a newer WAL snapshot and could stage
        // rows that were committed after validation.
        connection
            .backup(DatabaseName::Main, &backup, None)
            .context("staged backup copy failed")?;
        let copy = Connection::open_with_flags(&backup, OpenFlags::SQLITE_OPEN_READ_ONLY)
            .context("open staged backup for validation")?;
        let copied_version = validate(&copy)?;
        ensure!(
            copied_version == (SchemaVersion { major: 2, minor: 3 }),
            "staged backup schema version is {}.{}, expected 2.3",
            copied_version.major,
            copied_version.minor
        );
        Ok(())
    })();
    match result {
        Ok(()) => Ok(artifact),
        Err(error) => complete_with_backup_cleanup(Err(error), artifact),
    }
}

#[cfg(test)]
mod testing;
