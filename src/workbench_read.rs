//! Read-only application services for the local Workbench.
//!
//! This module deliberately owns its SQLite connection.  Callers cannot pass a
//! writable connection or accidentally invoke the CLI operation dispatcher.

use std::{path::PathBuf, str::FromStr, time::Duration};

use rusqlite::OptionalExtension;
use serde::{Deserialize, Serialize};

use crate::{
    discovery::Discovery,
    inventory,
    revision::LifecycleState,
    scope::PlacementId,
    store::{self, MatchMode, Memory, RecallOptions},
};

const DEFAULT_LIMIT: usize = 20;
const MAX_LIMIT: usize = 100;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReadErrorCode {
    NotInitialized,
    UpgradeNeeded,
    FutureSchema,
    Corrupt,
    Unreadable,
    InvalidRequest,
    NotFound,
}

#[derive(Debug)]
pub struct ReadError {
    pub code: ReadErrorCode,
    pub message: String,
}

impl std::fmt::Display for ReadError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}
impl std::error::Error for ReadError {}

fn error(code: ReadErrorCode, message: impl Into<String>) -> ReadError {
    ReadError {
        code,
        message: message.into(),
    }
}

#[derive(Debug, Clone)]
pub struct WorkbenchRead {
    db_path: PathBuf,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct PlacementCount {
    pub placement: String,
    pub count: i64,
    pub recommendable_count: i64,
    pub states: inventory::LifecycleCounts,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Page<T> {
    pub items: Vec<T>,
    pub limit: usize,
    pub offset: usize,
    pub has_more: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct MemoryListItem {
    pub id: String,
    pub placement: String,
    pub kind: String,
    pub topic: String,
    pub tags: String,
    pub summary: String,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct MemoryDetail {
    pub memory: MemoryJson,
    pub state: LifecycleState,
    pub applicability: crate::receipt::Applicability,
    pub repository_context: Option<serde_json::Value>,
    pub provenance: Option<serde_json::Value>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct MemoryJson {
    pub id: String,
    pub content: String,
    pub kind: String,
    pub tags: String,
    pub created_at: String,
    pub updated_at: String,
    pub scope: String,
    pub topic_key: String,
    pub placement: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct SearchResponse {
    pub scope: Vec<String>,
    pub matched_ids: Vec<String>,
    pub returned_ids: Vec<String>,
    pub results: Vec<MemoryDetail>,
    pub truncated: bool,
    pub truncation_reason: Option<String>,
    pub matched_count: usize,
    pub returned_count: usize,
    pub unavailable_filter: Option<String>,
    pub unavailable_score: Option<String>,
}

impl WorkbenchRead {
    pub fn new(path: impl Into<PathBuf>) -> Self {
        Self {
            db_path: path.into(),
        }
    }

    pub fn readiness(&self) -> Result<&'static str, ReadError> {
        let (_, version) =
            store::strict_snapshot(&self.db_path, Duration::from_secs(5)).map_err(|e| {
                let missing = e
                    .downcast_ref::<std::io::Error>()
                    .is_some_and(|io| io.kind() == std::io::ErrorKind::NotFound)
                    || (sqlite_code(&e) == Some(rusqlite::ErrorCode::CannotOpen)
                        && self
                            .db_path
                            .symlink_metadata()
                            .is_err_and(|io| io.kind() == std::io::ErrorKind::NotFound));
                if missing {
                    error(ReadErrorCode::NotInitialized, "database is not initialized")
                } else {
                    db_error(e)
                }
            })?;
        if version.needs_upgrade() {
            return Err(error(
                ReadErrorCode::UpgradeNeeded,
                "schema requires upgrade",
            ));
        }
        Ok("ready")
    }

    pub(crate) fn connection(&self) -> Result<rusqlite::Connection, ReadError> {
        let (connection, version) = store::strict_snapshot(&self.db_path, Duration::from_secs(5))
            .map_err(|e| {
            // SQLite reports CANTOPEN for both missing files and denied access.
            let missing = e
                .downcast_ref::<std::io::Error>()
                .is_some_and(|io| io.kind() == std::io::ErrorKind::NotFound)
                || (sqlite_code(&e) == Some(rusqlite::ErrorCode::CannotOpen)
                    && self
                        .db_path
                        .symlink_metadata()
                        .is_err_and(|io| io.kind() == std::io::ErrorKind::NotFound));
            if missing {
                error(ReadErrorCode::NotInitialized, "database is not initialized")
            } else {
                db_error(e)
            }
        })?;
        if version.needs_upgrade() {
            return Err(error(
                ReadErrorCode::UpgradeNeeded,
                "schema requires upgrade",
            ));
        }
        Ok(connection)
    }

    pub fn placements(&self) -> Result<Vec<PlacementCount>, ReadError> {
        let c = self.connection()?;
        inventory::placements(&c)
            .map(|rows| {
                rows.into_iter()
                    .map(|r| PlacementCount {
                        placement: r.placement,
                        count: r.count,
                        recommendable_count: r.recommendable_count,
                        states: r.states,
                    })
                    .collect()
            })
            .map_err(db_error)
    }

    pub fn list(
        &self,
        placement: Option<&str>,
        kind: Option<&str>,
        limit: Option<usize>,
        offset: usize,
    ) -> Result<Page<MemoryListItem>, ReadError> {
        self.list_selected(placement, kind, LifecycleState::Active, limit, offset)
    }

    pub fn list_by_state(
        &self,
        placement: &str,
        kind: Option<&str>,
        state: LifecycleState,
        limit: Option<usize>,
        offset: usize,
    ) -> Result<Page<MemoryListItem>, ReadError> {
        self.list_selected(Some(placement), kind, state, limit, offset)
    }

    pub(crate) fn list_selected(
        &self,
        placement: Option<&str>,
        kind: Option<&str>,
        state: LifecycleState,
        limit: Option<usize>,
        offset: usize,
    ) -> Result<Page<MemoryListItem>, ReadError> {
        let limit = checked_limit(limit)?;
        let offset = checked_offset(offset)?;
        let c = self.connection()?;
        let placement = parse_placement(placement)?;
        let kind = kind.map(str::trim).filter(|v| !v.is_empty());
        let rows = store::listed_memories_page(
            &c,
            placement.as_ref(),
            kind,
            state,
            limit.checked_add(1).ok_or_else(|| invalid("limit"))?,
            offset,
        )
        .map_err(db_error)?;
        let mut items = rows
            .into_iter()
            .map(MemoryListItem::from)
            .collect::<Vec<_>>();
        let has_more = items.len() > limit;
        items.truncate(limit);
        Ok(Page {
            items,
            limit,
            offset,
            has_more,
        })
    }

    pub fn detail(&self, id: i64, placement: &str) -> Result<MemoryDetail, ReadError> {
        self.detail_by_state(id, placement, LifecycleState::Active)
    }

    pub fn detail_by_state(
        &self,
        id: i64,
        placement: &str,
        state: LifecycleState,
    ) -> Result<MemoryDetail, ReadError> {
        if id <= 0 {
            return Err(invalid("id"));
        }
        let placement: PlacementId = placement.parse().map_err(|_| invalid("placement"))?;
        let c = self.connection()?;
        let memory = store::memory_in_state(&c, id, &placement, state)
            .map_err(db_error)?
            .ok_or_else(|| error(ReadErrorCode::NotFound, "memory not found"))?;
        let related_in_scope = |source: &PlacementId| source == &placement;
        detail_with_metadata(&c, memory, state, related_in_scope)
    }

    pub fn search(
        &self,
        query: &str,
        placements: Discovery,
        match_mode: Option<MatchMode>,
        kind: Option<&str>,
        limit: Option<usize>,
        max_chars: Option<usize>,
    ) -> Result<SearchResponse, ReadError> {
        if query.len() > 4096 {
            return Err(invalid("query"));
        }
        if max_chars.is_some_and(|n| n > 100_000) {
            return Err(invalid("max_chars"));
        }
        let limit = checked_limit(limit)?;
        let c = self.connection()?;
        let mode = match_mode.unwrap_or_default();
        let options = RecallOptions {
            query,
            match_mode: mode,
            kind,
            // The discovery query is the ranked candidate source.  Apply the
            // caller's limit only in the shared complete-body budget helper so
            // matched_ids remains the full ranked scope, as the CLI receipt
            // does.
            limit: i64::MAX as usize,
            max_chars: None,
        };
        let mut matches = store::recall_discovery(&c, &placements, options).map_err(db_error)?;
        let matched_ids = matches
            .iter()
            .map(|m| m.memory.id.to_string())
            .collect::<Vec<_>>();
        let before = matches.len();
        store::budget_targeted_memories_strict(&mut matches, limit, max_chars).map_err(db_error)?;
        let returned_ids = matches
            .iter()
            .map(|m| m.memory.id.to_string())
            .collect::<Vec<_>>();
        let limited = before > limit;
        let budget_stopped = max_chars.is_some() && returned_ids.len() < before.min(limit);
        let reason = if limited || budget_stopped {
            Some(
                if limited && budget_stopped {
                    "both"
                } else if limited {
                    "limit"
                } else {
                    "first_budget_stop"
                }
                .into(),
            )
        } else {
            None
        };
        let returned_count = returned_ids.len();
        let truncated = before > returned_ids.len();
        Ok(SearchResponse {
            scope: discovery_scope(&placements),
            matched_ids,
            returned_ids,
            results: matches
                .into_iter()
                .map(|entry| {
                    detail_with_metadata(&c, entry.memory, LifecycleState::Active, |source| {
                        match &placements {
                            Discovery::Library => true,
                            Discovery::Origins { placements } => {
                                placements.as_slice().contains(source)
                            }
                        }
                    })
                })
                .collect::<Result<Vec<_>, _>>()?,
            truncated,
            truncation_reason: reason,
            matched_count: before,
            returned_count,
            unavailable_filter: None,
            unavailable_score: None,
        })
    }
}

impl From<Memory> for MemoryJson {
    fn from(m: Memory) -> Self {
        Self {
            id: m.id.to_string(),
            content: m.content,
            kind: m.kind,
            tags: m.tags,
            created_at: m.created_at,
            updated_at: m.updated_at,
            scope: m.scope,
            topic_key: m.topic_key,
            placement: m.placement,
        }
    }
}
fn detail_with_metadata(
    connection: &rusqlite::Connection,
    memory: Memory,
    state: LifecycleState,
    related_in_scope: impl FnOnce(&PlacementId) -> bool,
) -> Result<MemoryDetail, ReadError> {
    let id = memory.id;
    let repository_context =
        if let Ok(repository) = memory.placement.parse::<crate::scope::RepositoryId>() {
            let context = crate::repository::context(connection, &repository).map_err(db_error)?;
            if context.identity.is_some() || !context.locations.is_empty() {
                Some(serde_json::to_value(context).map_err(|e| db_error(e.into()))?)
            } else {
                None
            }
        } else {
            None
        };
    Ok(MemoryDetail {
        memory: memory.into(),
        state,
        applicability: crate::receipt::Applicability::Unknown,
        repository_context,
        provenance: if state == LifecycleState::Active {
            provenance(connection, id, related_in_scope)?
        } else {
            None
        },
    })
}

fn provenance(
    connection: &rusqlite::Connection,
    id: i64,
    related_in_scope: impl FnOnce(&PlacementId) -> bool,
) -> Result<Option<serde_json::Value>, ReadError> {
    let row = connection
        .query_row(
            "SELECT source_memory_id, source_placement_kind, source_repository_id,
                    source_domain_id, action, operation_id, created_at, applicability_note
             FROM memory_provenance WHERE memory_id=?1",
            [id],
            |row| {
                Ok((
                    row.get::<_, i64>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, Option<String>>(2)?,
                    row.get::<_, Option<String>>(3)?,
                    row.get::<_, String>(4)?,
                    row.get::<_, String>(5)?,
                    row.get::<_, String>(6)?,
                    row.get::<_, Option<String>>(7)?,
                ))
            },
        )
        .optional()
        .map_err(sqlite_error)?;
    let Some((source_memory_id, kind, repository, domain, action, operation_id, created_at, note)) =
        row
    else {
        return Ok(None);
    };
    let source_placement = match (kind.as_str(), repository.as_deref(), domain.as_deref()) {
        ("repository", Some(value), None) => value.to_owned(),
        ("domain", None, Some(value)) => format!("domain:{value}"),
        ("universal", None, None) => "universal".to_owned(),
        _ => return Err(error(ReadErrorCode::Corrupt, "invalid memory provenance")),
    };
    let placement: PlacementId = source_placement.parse().map_err(|_| {
        error(
            ReadErrorCode::Corrupt,
            "invalid memory provenance placement",
        )
    })?;
    if !related_in_scope(&placement)
        || store::memory_in_state(
            connection,
            source_memory_id,
            &placement,
            LifecycleState::Active,
        )
        .map_err(db_error)?
        .is_none()
    {
        return Ok(None);
    }
    Ok(Some(serde_json::json!({
        "source_memory_id": source_memory_id.to_string(),
        "source_placement": source_placement,
        "action": action,
        "operation_id": operation_id,
        "created_at": created_at,
        "applicability_note": note,
    })))
}
fn discovery_scope(d: &Discovery) -> Vec<String> {
    match d {
        Discovery::Library => vec!["library".into()],
        Discovery::Origins { placements } => placements
            .as_slice()
            .iter()
            .map(ToString::to_string)
            .collect(),
    }
}
fn checked_limit(limit: Option<usize>) -> Result<usize, ReadError> {
    let n = limit.unwrap_or(DEFAULT_LIMIT);
    if n == 0 || n > MAX_LIMIT {
        Err(invalid("limit"))
    } else {
        Ok(n)
    }
}
fn checked_offset(offset: usize) -> Result<usize, ReadError> {
    i64::try_from(offset).map_err(|_| invalid("offset"))?;
    Ok(offset)
}
fn invalid(field: &str) -> ReadError {
    error(ReadErrorCode::InvalidRequest, format!("invalid {field}"))
}
fn parse_placement(value: Option<&str>) -> Result<Option<PlacementId>, ReadError> {
    value
        .map(|v| PlacementId::from_str(v).map_err(|_| invalid("placement")))
        .transpose()
}
fn sqlite_code(e: &anyhow::Error) -> Option<rusqlite::ErrorCode> {
    e.downcast_ref::<rusqlite::Error>()?.sqlite_error_code()
}
fn db_error(e: anyhow::Error) -> ReadError {
    use rusqlite::ErrorCode::*;
    let code = if e.is::<store::LexicalQueryLimit>() {
        ReadErrorCode::InvalidRequest
    } else if let Some(store::schema::UnsupportedVersion(v)) = e.downcast_ref() {
        if (v.major, v.minor) > (2, 3) {
            ReadErrorCode::FutureSchema
        } else {
            ReadErrorCode::Corrupt
        }
    } else if e.is::<std::io::Error>()
        || matches!(sqlite_code(&e), Some(DatabaseBusy | DatabaseLocked))
        || crate::readonly::sqlite_unavailable(sqlite_code(&e))
    {
        ReadErrorCode::Unreadable
    } else {
        ReadErrorCode::Corrupt
    };
    error(code, e.to_string())
}
fn sqlite_error(e: rusqlite::Error) -> ReadError {
    db_error(e.into())
}
impl From<Memory> for MemoryListItem {
    fn from(memory: Memory) -> Self {
        Self {
            id: memory.id.to_string(),
            placement: memory.placement,
            kind: memory.kind,
            tags: memory.tags,
            topic: memory.topic_key,
            summary: memory.content.chars().take(200).collect(),
            created_at: memory.created_at,
            updated_at: memory.updated_at,
        }
    }
}
