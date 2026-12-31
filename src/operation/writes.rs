use super::{Command, Request};
use crate::{
    activity::{ActivityDetail, WriteAction, WriteActivity, WriteStatus},
    receipt::{Receipt, Status},
    scope::PlacementId,
    store,
};
use anyhow::Result;
use rusqlite::Connection;
use std::{path::Path, time::Duration};

pub(super) fn execute(
    database: &Path,
    connection: &mut Connection,
    request: &Request,
    receipt: &mut Receipt,
) -> Result<Option<ActivityDetail>> {
    let repository = super::repository(request)?;
    let (action, status, ids, placements) = match &request.command {
        Command::Remember {
            content,
            kind,
            tags,
            topic,
            force,
            id,
            placement,
        } => {
            let placement = placement
                .clone()
                .unwrap_or_else(|| PlacementId::Repository(repository.clone()));
            let transaction =
                connection.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
            super::validate_placement(&transaction, repository, &placement)?;
            let operation_id = request.operation_id.as_str();
            crate::revision::reject_legacy_operation_id(&transaction, operation_id)?;
            let fingerprint = crate::revision::content_hash(&serde_json::to_string(&(
                repository.as_str(),
                placement.to_string(),
                &request.command,
            ))?);
            use rusqlite::OptionalExtension;
            let previous = transaction.query_row(
                "SELECT request_fingerprint,result_memory_id FROM mutation_results WHERE operation_id=?1",
                [operation_id], |row| Ok((row.get::<_, String>(0)?, row.get::<_, Option<i64>>(1)?)),
            ).optional()?;
            if let Some((stored, id)) = previous {
                anyhow::ensure!(
                    fingerprint == stored,
                    "operation ID conflict: request fingerprint differs"
                );
                let id =
                    id.ok_or_else(|| anyhow::anyhow!("operation result is no longer available"))?;
                crate::revision::require_placement(&transaction, id, &placement)?;
                transaction.commit()?;
                receipt.status = Status::Inserted;
                receipt.outcome = Some("committed".into());
                receipt.returned_ids = vec![id];
                receipt.searched_placements = vec![placement.to_string()];
                verify_result(database, repository, &placement, id, 1, receipt);
                return Ok(None);
            }
            let saved = store::remember_in_transaction(
                &transaction,
                &placement,
                content,
                kind,
                tags,
                store::RememberOptions {
                    topic_key: topic.as_deref(),
                    force: *force,
                    overwrite_id: *id,
                },
                Some(operation_id),
            )?;
            if let (PlacementId::Repository(repository), Some(descriptor)) = (
                &placement,
                receipt
                    .targets
                    .first()
                    .and_then(|target| target.descriptor.as_ref()),
            ) {
                crate::repository::record_identity(&transaction, repository, descriptor)?;
            }
            crate::revision::record_result(
                &transaction,
                operation_id,
                &fingerprint,
                saved,
                1,
                "remember",
                &chrono::Utc::now().to_rfc3339(),
            )?;
            transaction.commit()?;
            receipt.status = Status::Inserted;
            (
                WriteAction::Remember,
                WriteStatus::Inserted,
                vec![saved],
                vec![placement],
            )
        }
        Command::ForgetConfirm {
            id,
            placement,
            digest,
            expected_revision,
        } => {
            crate::revision::forget::confirm_authorized(
                connection,
                Some(repository),
                *id,
                placement,
                *expected_revision,
                digest,
                request.operation_id.as_str(),
            )?;
            receipt.status = Status::Deleted;
            receipt.outcome = Some("committed".into());
            receipt.returned_ids = vec![*id];
            receipt.searched_placements = vec![placement.to_string()];
            let verified =
                store::open_strict_readonly(database, Duration::from_secs(5)).and_then(|reader| {
                    let result = crate::revision::authorized_result(
                        &reader,
                        repository,
                        request.operation_id.as_str(),
                    )?;
                    Ok(result
                        .is_some_and(|(code, revision)| code == "committed" && revision.is_none())
                        && store::memory_by_id(&reader, *id)?.is_none())
                });
            if !verified.is_ok_and(|verified| verified) {
                unverified(receipt);
            }
            // Forget must not recreate an activity reference that it just removed.
            return Ok(None);
        }
        Command::Revise { change } => {
            anyhow::ensure!(
                change.operation_id == request.operation_id.as_str(),
                "operation ID does not match request"
            );
            let (result, replayed) =
                crate::revision::revise_observed(connection, Some(repository), change)?;
            receipt.status = Status::Updated;
            receipt.outcome = Some("committed".into());
            receipt.returned_ids = vec![change.memory_id];
            receipt.searched_placements = vec![change.placement.to_string()];
            receipt.revision_result = Some(result.clone());
            let verified =
                store::open_strict_readonly(database, Duration::from_secs(5)).and_then(|reader| {
                    super::validate_placement(&reader, repository, &change.placement)?;
                    crate::revision::result(
                        &reader,
                        change.memory_id,
                        &change.placement,
                        &change.operation_id,
                    )
                });
            if !verified.is_ok_and(|verified| verified.as_ref() == Some(&result)) {
                unverified(receipt);
            }
            if replayed {
                return Ok(None);
            }
            return Ok(Some(ActivityDetail::Write(WriteActivity {
                action: WriteAction::Revise,
                status: WriteStatus::Updated,
                memory_ids: vec![change.memory_id],
                placements: vec![change.placement.clone()],
            })));
        }
        Command::Transfer {
            action,
            id,
            from,
            to,
            idempotency_key,
            note,
        } => {
            let transfer = store::CopyMoveRequest::prepare(
                repository.clone(),
                store::CopyMoveInput {
                    action: *action,
                    memory_id: *id,
                    from: from.clone(),
                    to: to.clone(),
                    operation_id: idempotency_key.clone(),
                    applicability_note: note.clone(),
                },
            )?;
            receipt.operation_id = transfer.operation_id().to_string();
            let transfer = transfer.with_descriptor(
                receipt
                    .targets
                    .first()
                    .and_then(|target| target.descriptor.clone()),
            );
            let (committed, replayed) = store::copy_move_observed(connection, transfer)?;
            receipt.returned_ids = vec![committed.memory_id];
            receipt.searched_placements = vec![from.to_string(), to.to_string()];
            receipt.status = match action {
                store::CopyMoveAction::Copy => Status::Inserted,
                store::CopyMoveAction::Move => Status::Updated,
            };
            if replayed {
                materialize(database, repository, to, receipt);
                receipt.activity_status = "not_requested".into();
                receipt.warning =
                    Some("committed transfer replay; activity history may be unavailable".into());
                return Ok(None);
            }
            (
                match action {
                    store::CopyMoveAction::Copy => WriteAction::Copy,
                    store::CopyMoveAction::Move => WriteAction::Move,
                },
                match action {
                    store::CopyMoveAction::Copy => WriteStatus::Inserted,
                    store::CopyMoveAction::Move => WriteStatus::Updated,
                },
                vec![committed.memory_id],
                vec![from.clone(), to.clone()],
            )
        }
        _ => unreachable!(),
    };
    receipt.returned_ids = ids.clone();
    receipt.searched_placements = placements.iter().map(ToString::to_string).collect();
    for target in &mut receipt.targets {
        target.placements = receipt.searched_placements.clone();
    }
    receipt.outcome = Some("committed".into());
    if let Some(destination) = placements.last() {
        if action == WriteAction::Remember {
            verify_result(database, repository, destination, ids[0], 1, receipt);
        }
        materialize(database, repository, destination, receipt);
    }
    Ok(Some(ActivityDetail::Write(WriteActivity {
        action,
        status,
        memory_ids: ids,
        placements,
    })))
}

fn unverified(receipt: &mut Receipt) {
    receipt.outcome = Some("committed_unverified".into());
    receipt.warn("core committed; exact readback unavailable; query the operation result".into());
}

fn verify_result(
    database: &Path,
    repository: &crate::scope::RepositoryId,
    placement: &PlacementId,
    id: i64,
    expected_revision: i64,
    receipt: &mut Receipt,
) {
    let verified =
        store::open_strict_readonly(database, Duration::from_secs(5)).and_then(|reader| {
            super::validate_placement(&reader, repository, placement)?;
            crate::revision::result(&reader, id, placement, &receipt.operation_id)
        });
    match verified {
        Ok(Some(result)) if result.revision == expected_revision => {
            receipt.revision_result = Some(result)
        }
        _ => unverified(receipt),
    }
}

fn materialize(
    database: &Path,
    repository: &crate::scope::RepositoryId,
    placement: &PlacementId,
    receipt: &mut Receipt,
) {
    let Some(id) = receipt.returned_ids.first() else {
        return;
    };
    let exact = || -> Result<_> {
        let reader = store::open_strict_readonly(database, Duration::from_secs(5))?;
        let snapshot = reader;
        super::validate_placement(&snapshot, repository, placement)?;
        let memory = store::memory_by_id(&snapshot, *id)?
            .filter(|row| row.placement == placement.to_string());
        memory
            .map(|memory| {
                Ok((
                    memory,
                    crate::revision::read_metadata(&snapshot, *id, placement)?,
                ))
            })
            .transpose()
    };
    match exact() {
        Ok(Some((mut memory, mut revision))) => {
            for field in [
                &mut memory.content,
                &mut memory.kind,
                &mut memory.tags,
                &mut memory.topic_key,
            ] {
                *field = crate::credentials::mask(field);
            }
            if let Some(conditions) = &mut revision.conditions {
                *conditions = crate::credentials::mask(conditions);
            }
            receipt.results.push(crate::receipt::MemoryResult {
                memory,
                source_order: 0,
                visibility: "visible".into(),
                applicable_repositories: receipt
                    .targets
                    .iter()
                    .map(|target| target.repository_id.to_string())
                    .collect(),
                shadowed_by: None,
                applicability: None,
                revision: Some(revision),
            });
        }
        Ok(None) => {
            receipt.warning =
                Some("committed memory is no longer available for this receipt".into())
        }
        Err(_) => receipt.warning = Some("core committed; receipt memory could not be read".into()),
    }
}
