use anyhow::Result;
use rusqlite::{Connection, OpenFlags};
use std::path::Path;

pub(crate) fn sqlite_unavailable(code: Option<rusqlite::ErrorCode>) -> bool {
    use rusqlite::ErrorCode::*;
    matches!(
        code,
        Some(
            CannotOpen
                | PermissionDenied
                | ReadOnly
                | SystemIoFailure
                | FileLockingProtocolFailed
                | AuthorizationForStatementDenied
        )
    )
}

pub(crate) fn open(path: &Path) -> Result<Connection> {
    if path.file_name().is_none() {
        anyhow::bail!("database path needs a filename");
    }
    if path.symlink_metadata()?.file_type().is_symlink() {
        anyhow::bail!("database path must not be a symbolic link");
    }
    // SQLite's NOFOLLOW also rejects paths whose parent contains a symlink
    // (for example macOS /var -> /private/var). The final path is checked
    // above, and Workbench pins the parent before serving requests.
    let connection = Connection::open_with_flags(
        path,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )?;
    connection.execute_batch("BEGIN;")?;
    Ok(connection)
}
