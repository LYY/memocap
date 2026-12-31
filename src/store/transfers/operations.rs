use anyhow::{bail, Context, Result};
use chrono::Utc;
use rusqlite::{params, OptionalExtension, Transaction, TransactionBehavior};

use crate::revision;
use crate::scope::{DomainId, OperationId, PlacementId, RepositoryId};

use super::{CopyMoveAction, CopyMoveRequest, CopyMoveResult, StoredResult};

pub fn copy_move(
    connection: &mut rusqlite::Connection,
    request: CopyMoveRequest,
) -> Result<CopyMoveResult> {
    copy_move_observed(connection, request).map(|(result, _)| result)
}

pub fn copy_move_observed(
    connection: &mut rusqlite::Connection,
    request: CopyMoveRequest,
) -> Result<(CopyMoveResult, bool)> {
    let transaction = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
    if let Some(result) = replay_result(&transaction, &request)? {
        transaction.commit()?;
        return Ok((result, true));
    }
    if request.from == request.to {
        bail!("source and destination placements must differ");
    }
    validate_placement(&transaction, request.repository(), request.from())?;
    validate_placement(&transaction, request.repository(), request.to())?;
    if revision::require_placement(&transaction, request.memory_id, &request.from).is_err() {
        bail!(
            "memory #{} not found in source placement",
            request.memory_id
        );
    }
    let mut version = revision::current(&transaction, request.memory_id, &request.from)?;
    if version.state != "active" {
        bail!("only an active memory can change placement");
    }
    if request.action == CopyMoveAction::Move {
        let linked: bool = transaction.query_row(
            "SELECT EXISTS(SELECT 1 FROM memory_links WHERE source_memory_id=?1 OR target_memory_id=?1)",
            [request.memory_id], |row| row.get(0),
        )?;
        if linked {
            bail!("resolve memory links before moving this memory");
        }
    }
    let memory_id = match request.action {
        CopyMoveAction::Copy => copy_memory(&transaction, &request)?,
        CopyMoveAction::Move => move_memory(&transaction, &request)?,
    };
    if let (PlacementId::Repository(repository), Some(descriptor)) =
        (&request.to, &request.descriptor)
    {
        crate::repository::record_identity(&transaction, repository, descriptor)?;
    }
    let created_at = Utc::now().to_rfc3339();
    record_provenance(&transaction, &request, memory_id, &created_at)?;
    if request.action == CopyMoveAction::Copy {
        version.revision = 0;
    }
    if let Some(note) = &request.applicability_note {
        version.applicability = Some(match &version.applicability {
            Some(original) if original != note => format!("{original}\n{note}"),
            Some(original) => original.clone(),
            None => note.clone(),
        });
    }
    let revision = match request.action {
        CopyMoveAction::Copy => revision::append(
            &transaction,
            memory_id,
            &request.to,
            &version,
            request.action.as_str(),
            Some(request.operation_id.as_str()),
            &created_at,
        ),
        CopyMoveAction::Move => revision::append_move(
            &transaction,
            memory_id,
            &request.to,
            &version,
            request.operation_id.as_str(),
            &created_at,
        ),
    }?;
    revision::record_result(
        &transaction,
        request.operation_id.as_str(),
        request.request_fingerprint.as_str(),
        memory_id,
        revision.revision,
        request.action.as_str(),
        &created_at,
    )?;
    let result = CopyMoveResult {
        action: request.action,
        memory_id,
        from: request.from.clone(),
        to: request.to.clone(),
        operation_id: request.operation_id.clone(),
    };
    let result_json = serde_json::to_string(&StoredResult::from(&result))
        .context("serialize copy/move result")?;
    transaction.execute(
        "INSERT INTO operation_ledger (
             operation_id, repository_id, request_fingerprint, mutation, result_json, created_at
         ) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        params![
            request.operation_id.as_str(),
            request.repository.as_str(),
            request.request_fingerprint.as_str(),
            request.mutation_json,
            result_json,
            created_at,
        ],
    )?;
    transaction.commit()?;
    Ok((result, false))
}

fn validate_placement(
    transaction: &rusqlite::Connection,
    repository: &RepositoryId,
    placement: &PlacementId,
) -> Result<()> {
    match placement {
        PlacementId::Repository(placement_repository) if placement_repository != repository => {
            bail!("repository placement must match the current repository");
        }
        PlacementId::Repository(_) | PlacementId::Universal => Ok(()),
        PlacementId::Domain(domain) => validate_domain_placement(transaction, repository, domain),
    }
}

fn validate_domain_placement(
    transaction: &rusqlite::Connection,
    repository: &RepositoryId,
    domain: &DomainId,
) -> Result<()> {
    let exists = transaction.query_row(
        "SELECT EXISTS(SELECT 1 FROM domains WHERE domain_id = ?1)",
        [domain.as_str()],
        |row| row.get::<_, i64>(0),
    )?;
    if exists == 0 {
        bail!("domain {domain} does not exist");
    }
    let attached = transaction.query_row(
        "SELECT EXISTS(
             SELECT 1 FROM repository_domain_attachments
             WHERE repository_id = ?1 AND domain_id = ?2
         )",
        params![repository.as_str(), domain.as_str()],
        |row| row.get::<_, i64>(0),
    )?;
    if attached == 0 {
        bail!("domain {domain} is not attached to this repository");
    }
    Ok(())
}

pub fn replay_copy_move(
    connection: &rusqlite::Connection,
    request: &CopyMoveRequest,
) -> Result<Option<CopyMoveResult>> {
    replay_result(connection, request)
}

pub fn operation_status(
    connection: &rusqlite::Connection,
    repository: &RepositoryId,
    operation_id: &OperationId,
    request_fingerprint: &str,
) -> Result<Option<CopyMoveResult>> {
    let row = connection
        .query_row(
            "SELECT request_fingerprint, result_json
             FROM operation_ledger
             WHERE operation_id = ?1 AND repository_id = ?2",
            params![operation_id.as_str(), repository.as_str()],
            |row| Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?)),
        )
        .optional()?;
    let Some((stored_fingerprint, result_json)) = row else {
        return Ok(None);
    };
    if stored_fingerprint != request_fingerprint {
        bail!("operation ID conflict: request fingerprint differs");
    }
    serde_json::from_str::<StoredResult>(&result_json)
        .context("operation ledger contains invalid result")?
        .into_result()
        .map(Some)
}

fn replay_result(
    connection: &rusqlite::Connection,
    request: &CopyMoveRequest,
) -> Result<Option<CopyMoveResult>> {
    let row = connection
        .query_row(
            "SELECT request_fingerprint, result_json
             FROM operation_ledger WHERE operation_id = ?1",
            [request.operation_id.as_str()],
            |row| Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?)),
        )
        .optional()?;
    let Some((fingerprint, result_json)) = row else {
        let used: bool = connection.query_row(
            "SELECT EXISTS(SELECT 1 FROM mutation_results WHERE operation_id=?1)",
            [request.operation_id.as_str()],
            |row| row.get(0),
        )?;
        if used {
            bail!("operation ID conflict: already used by a mutation");
        }
        return Ok(None);
    };
    if fingerprint != request.request_fingerprint.as_str() {
        bail!("operation ID conflict: request fingerprint differs");
    }
    let result = serde_json::from_str::<StoredResult>(&result_json)
        .context("operation ledger contains invalid result")?
        .into_result()?;
    Ok(Some(result))
}

fn copy_memory(transaction: &Transaction<'_>, request: &CopyMoveRequest) -> Result<i64> {
    let (destination_kind, destination_repository, destination_domain) =
        super::super::placement_parts(&request.to);
    let (source_kind, source_repository, source_domain) =
        super::super::placement_parts(&request.from);
    let source: Option<(String, String, String, String)> = transaction
        .query_row(
            "SELECT content, kind, tags, topic_key
             FROM memories
             WHERE id = ?1 AND placement_kind = ?2
               AND repository_id IS ?3 AND domain_id IS ?4",
            params![
                request.memory_id,
                source_kind,
                source_repository,
                source_domain,
            ],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
        )
        .optional()?;
    let Some((content, kind, tags, topic_key)) = source else {
        bail!(
            "memory #{} not found in source placement",
            request.memory_id
        );
    };
    if crate::credentials::contains(&content)
        || crate::credentials::contains(&kind)
        || crate::credentials::contains(&tags)
        || crate::credentials::contains(&topic_key)
    {
        bail!("memory contains an obvious credential; remove it before saving");
    }
    let id = revision::forget::next_memory_id(transaction)?;
    let copied = transaction.execute(
        "INSERT INTO memories (
             id, content, kind, tags, created_at, updated_at, scope, topic_key,
             placement_kind, repository_id, domain_id
         )
         SELECT ?9, content, kind, tags, created_at, updated_at, ?1, topic_key, ?2, ?3, ?4
         FROM memories
         WHERE id = ?5 AND placement_kind = ?6
           AND repository_id IS ?7 AND domain_id IS ?8",
        params![
            super::super::legacy_scope(&request.to),
            destination_kind,
            destination_repository,
            destination_domain,
            request.memory_id,
            source_kind,
            source_repository,
            source_domain,
            id,
        ],
    )?;
    if copied != 1 {
        bail!(
            "memory #{} not found in source placement",
            request.memory_id
        );
    }
    Ok(id)
}

fn move_memory(transaction: &Transaction<'_>, request: &CopyMoveRequest) -> Result<i64> {
    let (destination_kind, destination_repository, destination_domain) =
        super::super::placement_parts(&request.to);
    let (source_kind, source_repository, source_domain) =
        super::super::placement_parts(&request.from);
    let moved = transaction.execute(
        "UPDATE memories
         SET scope = ?1, placement_kind = ?2, repository_id = ?3, domain_id = ?4
         WHERE id = ?5 AND placement_kind = ?6
           AND repository_id IS ?7 AND domain_id IS ?8",
        params![
            super::super::legacy_scope(&request.to),
            destination_kind,
            destination_repository,
            destination_domain,
            request.memory_id,
            source_kind,
            source_repository,
            source_domain,
        ],
    )?;
    if moved != 1 {
        bail!(
            "memory #{} not found in source placement",
            request.memory_id
        );
    }
    Ok(request.memory_id)
}

fn record_provenance(
    transaction: &Transaction<'_>,
    request: &CopyMoveRequest,
    memory_id: i64,
    created_at: &str,
) -> Result<()> {
    let (source_kind, source_repository, source_domain) =
        super::super::placement_parts(&request.from);
    transaction.execute(
        "INSERT INTO memory_provenance (
             memory_id, source_memory_id, source_placement_kind, source_repository_id,
             source_domain_id, action, operation_id, created_at, applicability_note
         ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)
         ON CONFLICT(memory_id) DO NOTHING",
        params![
            memory_id,
            request.memory_id,
            source_kind,
            source_repository,
            source_domain,
            request.action.as_str(),
            request.operation_id.as_str(),
            created_at,
            request.applicability_note.as_deref(),
        ],
    )?;
    Ok(())
}
