use anyhow::Result;
use rusqlite::{params, Connection, OptionalExtension};

use crate::{revision::LifecycleState, scope::PlacementId};

use super::super::{memory_from_row, placement_parts, Memory};

pub(crate) const CURRENT_STATE: &str =
    "(SELECT state FROM memory_revisions WHERE memory_id=m.id ORDER BY revision DESC LIMIT 1)";

pub(crate) fn memory_in_state(
    connection: &Connection,
    id: i64,
    placement: &PlacementId,
    state: LifecycleState,
) -> Result<Option<Memory>> {
    let (kind, repository, domain) = placement_parts(placement);
    Ok(connection
        .query_row(
            &format!(
                "SELECT id, content, kind, tags, created_at, updated_at, scope, topic_key,
                        placement_kind, repository_id, domain_id
                 FROM memories m
                 WHERE id=?1 AND placement_kind=?2 AND repository_id IS ?3 AND domain_id IS ?4
                   AND {CURRENT_STATE}=?5"
            ),
            params![id, kind, repository, domain, state.as_str()],
            memory_from_row,
        )
        .optional()?)
}

pub(crate) fn listed_memories(
    connection: &Connection,
    placement: &PlacementId,
    state: LifecycleState,
) -> Result<Vec<Memory>> {
    let (placement_kind, repository_id, domain_id) = placement_parts(placement);
    let mut statement = connection.prepare(&format!(
        "SELECT id, content, kind, tags, created_at, updated_at, scope, topic_key,
                placement_kind, repository_id, domain_id
         FROM memories m
         WHERE placement_kind = ?1
           AND repository_id IS ?2
           AND domain_id IS ?3
           AND {CURRENT_STATE} = ?4
         ORDER BY created_at DESC, id DESC",
    ))?;
    let rows = statement.query_map(
        params![placement_kind, repository_id, domain_id, state.as_str()],
        memory_from_row,
    )?;
    rows.collect::<rusqlite::Result<Vec<_>>>()
        .map_err(Into::into)
}

pub(crate) fn listed_memories_page(
    connection: &Connection,
    placement: Option<&PlacementId>,
    kind: Option<&str>,
    state: LifecycleState,
    limit: usize,
    offset: usize,
) -> Result<Vec<Memory>> {
    let limit =
        i64::try_from(limit).map_err(|_| anyhow::anyhow!("memory limit exceeds SQLite range"))?;
    let offset =
        i64::try_from(offset).map_err(|_| anyhow::anyhow!("memory offset exceeds SQLite range"))?;
    let mut statement = if placement.is_some() {
        connection.prepare(&format!(
            "SELECT id, content, kind, tags, created_at, updated_at, scope, topic_key,
                    placement_kind, repository_id, domain_id
             FROM memories m
             WHERE placement_kind = ?1
               AND repository_id IS ?2
               AND domain_id IS ?3
               AND (?4 = '' OR kind = ?4)
               AND {CURRENT_STATE} = ?5
             ORDER BY updated_at DESC, id DESC
             LIMIT ?6 OFFSET ?7",
        ))?
    } else {
        connection.prepare(&format!(
            "SELECT id, content, kind, tags, created_at, updated_at, scope, topic_key,
                    placement_kind, repository_id, domain_id
             FROM memories m
             WHERE (?1 = '' OR kind = ?1)
               AND {CURRENT_STATE} = ?2
             ORDER BY updated_at DESC, id DESC
             LIMIT ?3 OFFSET ?4",
        ))?
    };
    let rows = if let Some(placement) = placement {
        let (kind_name, repository_id, domain_id) = placement_parts(placement);
        statement.query_map(
            params![
                kind_name,
                repository_id,
                domain_id,
                kind.unwrap_or(""),
                state.as_str(),
                limit,
                offset
            ],
            memory_from_row,
        )?
    } else {
        statement.query_map(
            params![kind.unwrap_or(""), state.as_str(), limit, offset],
            memory_from_row,
        )?
    };
    rows.collect::<rusqlite::Result<Vec<_>>>()
        .map_err(Into::into)
}

pub(super) fn source_topics(
    connection: &Connection,
    placement: &PlacementId,
) -> Result<Vec<String>> {
    let (placement_kind, repository_id, domain_id) = placement_parts(placement);
    let mut statement = connection.prepare(&format!(
        "SELECT DISTINCT topic_key
         FROM memories m
         WHERE placement_kind = ?1
           AND repository_id IS ?2
           AND domain_id IS ?3
           AND topic_key <> ''
           AND {CURRENT_STATE} = 'active'",
    ))?;
    let rows = statement.query_map(params![placement_kind, repository_id, domain_id], |row| {
        row.get::<_, String>(0)
    })?;
    rows.collect::<rusqlite::Result<Vec<_>>>()
        .map_err(Into::into)
}
