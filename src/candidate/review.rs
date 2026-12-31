use super::*;
use crate::activity::{
    self, ActivityBackend, ActivityContext, ActivityDetail, ActivityEvent, ActivityOrigin,
    CaptureReviewActivity, CaptureReviewStatus,
};

pub(super) fn preview(
    path: &Path,
    repository: &RepositoryId,
    id: &OperationId,
    input: &Preview,
    receipt: &mut Receipt,
) -> Result<()> {
    let connection = snapshot(path)?.context("candidate not found")?;
    preview_in_snapshot(&connection, Some(repository), id, input, receipt)
}

pub(crate) fn preview_in_snapshot(
    connection: &Connection,
    repository: Option<&RepositoryId>,
    id: &OperationId,
    input: &Preview,
    receipt: &mut Receipt,
) -> Result<()> {
    let candidate = authorized(connection, repository, id)?;
    ensure!(
        candidate.listing.status == State::Pending,
        ReviewError::AlreadyReviewed
    );
    let mut view = view(connection, &candidate)?;
    let body = review_body(&candidate, input.decision, input.body.as_deref())?;
    if let Some(reason) = admission_failure(&candidate, &body, None) {
        return refuse(receipt, reason);
    }
    let current = current_target(connection, &candidate.proposal)?;
    if candidate.proposal.target.is_some() && input.decision != Decision::Reject {
        if let Some((target, version)) = &current {
            if !editable(connection, target.id, version)? {
                return conflict(
                    receipt,
                    view,
                    "target_changed",
                    "candidate target is no longer editable",
                );
            }
        } else {
            return conflict(
                receipt,
                view,
                "target_changed",
                "candidate target no longer exists in the proposed placement",
            );
        }
    }
    let body_hash = revision::content_hash(&body);
    let token = confirm_token(
        &candidate,
        input.decision,
        &body_hash,
        current.as_ref().map(|(target, _)| target),
    )?;
    view.preview_version = candidate.preview_version;
    view.preview_token = Some(token);
    view.reject_preview_token = Some(confirm_token(
        &candidate,
        Decision::Reject,
        &revision::content_hash(&candidate.proposal.body),
        current.as_ref().map(|(target, _)| target),
    )?);
    view.after = body;
    receipt.candidate = Some(view);
    Ok(())
}

pub(super) fn review(
    path: &Path,
    repository: &RepositoryId,
    id: &OperationId,
    input: &Review,
    receipt: &mut Receipt,
) -> Result<()> {
    let connection = existing_writer(path)?;
    let transaction = Transaction::new_unchecked(&connection, TransactionBehavior::Immediate)?;
    let Some(applied) = apply_review(&transaction, Some(repository), id, input, receipt)? else {
        return Ok(());
    };
    transaction.commit()?;
    committed(
        path,
        repository,
        id,
        input,
        receipt,
        applied.view,
        applied.result,
    );
    if !applied.replayed {
        record_activity(path, repository, input, receipt, applied.result);
    }
    Ok(())
}

pub(crate) struct AppliedReview {
    pub view: View,
    pub result: Option<(i64, i64)>,
    pub replayed: bool,
}

pub(crate) fn apply_review(
    transaction: &Transaction<'_>,
    repository: Option<&RepositoryId>,
    id: &OperationId,
    input: &Review,
    receipt: &mut Receipt,
) -> Result<Option<AppliedReview>> {
    ensure!(
        receipt.operation_id == input.operation_id.as_str(),
        "operation ID does not match request"
    );
    let mut candidate = authorized(transaction, repository, id)?;
    let body = review_body(&candidate, input.decision, input.body.as_deref())?;
    let reason = input
        .reason
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty());
    ensure!(
        reason.is_none_or(|value| value.len() <= 512 && !value.chars().any(char::is_control)),
        ReviewError::InvalidInput("invalid review reason")
    );
    if let Some(reason) = admission_failure(&candidate, &body, reason) {
        refuse(receipt, reason)?;
        return Ok(None);
    }
    let key = input.operation_id.as_str();
    revision::reject_legacy_operation_id(transaction, key)?;
    let digest = fingerprint(&(
        "candidate_review",
        id.as_str(),
        input.decision,
        input.preview_version,
        &input.preview_token,
        &body,
        reason,
    ))?;
    let previous = transaction.query_row("SELECT request_fingerprint,result_memory_id,result_revision FROM mutation_results WHERE operation_id=?1", [key],
        |row| Ok((row.get::<_, String>(0)?, row.get::<_, Option<i64>>(1)?, row.get::<_, Option<i64>>(2)?))).optional()?;
    if let Some((stored, memory, revision)) = previous {
        ensure!(
            stored == digest && candidate.listing.result_operation_id.as_deref() == Some(key),
            ReviewError::OperationConflict
        );
        return Ok(Some(AppliedReview {
            view: view(transaction, &candidate)?,
            result: memory.zip(revision),
            replayed: true,
        }));
    }
    ensure!(
        candidate.listing.status == State::Pending,
        ReviewError::AlreadyReviewed
    );
    if candidate.preview_version != input.preview_version
        || !admission::valid_hash(&input.preview_token)
    {
        return conflict(
            receipt,
            view(transaction, &candidate)?,
            "stale_preview",
            "candidate preview is stale",
        )
        .map(|()| None);
    }
    let body_hash = revision::content_hash(&body);
    let current = current_target(transaction, &candidate.proposal)?;
    let actual = current.as_ref().map(|(target, _)| target);
    let confirmed =
        input.preview_token == confirm_token(&candidate, input.decision, &body_hash, actual)?;
    let base = repository.is_some()
        && input.decision != Decision::Edit
        && input.preview_token == base_token(&candidate, input.decision)?;
    let old_target_preview = input.preview_token
        == confirm_token(
            &candidate,
            input.decision,
            &body_hash,
            candidate.proposal.target.as_ref(),
        )?;
    let expected = if confirmed {
        actual
    } else if base {
        candidate.proposal.target.as_ref()
    } else if old_target_preview {
        return conflict(
            receipt,
            view(transaction, &candidate)?,
            "target_changed",
            "candidate target changed; request a fresh preview",
        )
        .map(|()| None);
    } else {
        return conflict(
            receipt,
            view(transaction, &candidate)?,
            "stale_preview",
            "candidate preview does not confirm this decision and body",
        )
        .map(|()| None);
    };
    if actual != expected {
        return conflict(
            receipt,
            view(transaction, &candidate)?,
            "target_changed",
            "candidate target changed; request a fresh preview",
        )
        .map(|()| None);
    }
    if input.decision != Decision::Reject {
        if let Some((target, version)) = &current {
            if !editable(transaction, target.id, version)? {
                return conflict(
                    receipt,
                    view(transaction, &candidate)?,
                    "target_changed",
                    "candidate target is no longer editable",
                )
                .map(|()| None);
            }
        }
        let mut final_proposal = candidate.proposal.clone();
        final_proposal.body.clone_from(&body);
        match duplication(transaction, &final_proposal)? {
            Duplication::NoNewEvidence => {
                refuse(receipt, RejectionReason::DuplicateWithoutNewEvidence)?;
                return Ok(None);
            }
            Duplication::ExplicitTargetRequired => {
                return conflict(
                    receipt,
                    view(transaction, &candidate)?,
                    "target_required",
                    "matching fact requires an explicit update target",
                )
                .map(|()| None)
            }
            Duplication::None => {}
        }
    }
    let now = timestamp(Utc::now());
    let (state, result) = match input.decision {
        Decision::Reject => (State::Rejected, None),
        decision => {
            let version = save(transaction, &candidate.proposal, current, &body, key, &now)?;
            (
                if decision == Decision::Edit {
                    State::Edited
                } else {
                    State::Accepted
                },
                Some(version),
            )
        }
    };
    if let Some((memory, revision)) = result {
        revision::record_result(
            transaction,
            key,
            &digest,
            memory,
            revision,
            "candidate_save",
            &now,
        )?;
    } else {
        ensure!(transaction.execute("INSERT INTO mutation_results(operation_id,request_fingerprint,action,result_code,created_at) VALUES (?1,?2,'candidate_reject','committed',?3)", params![key, digest, now])? == 1, "reject result was not recorded");
    }
    candidate.conditions.reason = reason.map(str::to_owned);
    candidate.conditions.reviewed_body = (input.decision == Decision::Edit).then_some(body);
    candidate.conditions.preview = None;
    ensure!(transaction.execute("UPDATE candidates SET status=?2, reviewed_at=?3, result_operation_id=?4, conditions=?5 WHERE id=?1 AND status='pending'",
            params![id.as_str(), state.as_str(), now, key, serde_json::to_string(&candidate.conditions)?])? == 1, "candidate terminal state was not recorded");
    candidate.listing.status = state;
    candidate.listing.reviewed_at = Some(now);
    candidate.listing.result_operation_id = Some(key.to_owned());
    Ok(Some(AppliedReview {
        view: view(transaction, &candidate)?,
        result,
        replayed: false,
    }))
}

fn save(
    transaction: &Transaction<'_>,
    proposal: &Proposal,
    current: Option<(Target, revision::Version)>,
    body: &str,
    key: &str,
    now: &str,
) -> Result<(i64, i64)> {
    let evidence = serde_json::to_string(proposal)?;
    if let Some((target, mut version)) = current {
        version.content = body.to_owned();
        version.origin.clone_from(&proposal.origin);
        version.applicability = Some(proposal.applicability.clone());
        version.evidence = Some(evidence);
        version.verified_at = Some(proposal.verified_at.clone());
        revision::update_current(transaction, target.id, &version, now)?;
        let result = revision::append(
            transaction,
            target.id,
            &proposal.placement,
            &version,
            "capture_review",
            Some(key),
            now,
        )?;
        Ok((target.id, result.revision))
    } else {
        let id = store::remember_in_transaction(
            transaction,
            &proposal.placement,
            body,
            &proposal.kind,
            "",
            store::RememberOptions {
                topic_key: Some(&proposal.topic),
                force: true,
                overwrite_id: None,
            },
            Some(key),
        )?;
        ensure!(transaction.execute("UPDATE memory_revisions SET origin=?2,applicability=?3,evidence=?4,verified_at=?5,reason='capture_review' WHERE memory_id=?1 AND revision=1",
            params![id, proposal.origin, proposal.applicability, evidence, proposal.verified_at])? == 1, "capture evidence was not recorded");
        Ok((id, 1))
    }
}

fn confirm_token(
    candidate: &Candidate,
    decision: Decision,
    body_hash: &str,
    target: Option<&Target>,
) -> Result<String> {
    fingerprint(&(
        "candidate_confirm",
        &candidate.listing.id,
        &candidate.conditions.nonce,
        candidate.preview_version,
        decision,
        body_hash,
        target,
    ))
}

fn existing_writer(path: &Path) -> Result<Connection> {
    ensure!(snapshot(path)?.is_some(), "candidate not found");
    store::open(path)
}

fn review_body(candidate: &Candidate, decision: Decision, input: Option<&str>) -> Result<String> {
    match (decision, input) {
        (Decision::Edit, Some(body)) => {
            let body = admission::body(body);
            ensure!(
                admission::valid_body(&body),
                ReviewError::InvalidInput("invalid edit body")
            );
            Ok(body)
        }
        (Decision::Accept | Decision::Reject, None) => Ok(candidate.proposal.body.clone()),
        _ => bail!(ReviewError::InvalidInput(
            "only an edit requires a complete body"
        )),
    }
}

fn admission_failure(
    candidate: &Candidate,
    body: &str,
    reason: Option<&str>,
) -> Option<RejectionReason> {
    if admission::sensitive(body) || reason.is_some_and(admission::sensitive) {
        return Some(RejectionReason::Sensitive);
    }
    candidate.proposal.refusal()
}

fn conflict(receipt: &mut Receipt, view: View, code: &str, message: &str) -> Result<()> {
    receipt.candidate = Some(view);
    receipt.fail(code, message.to_owned());
    receipt.status = Status::Rejected;
    Ok(())
}

fn committed(
    path: &Path,
    repository: &RepositoryId,
    id: &OperationId,
    input: &Review,
    receipt: &mut Receipt,
    view: View,
    result: Option<(i64, i64)>,
) {
    let readback: Result<Option<revision::RevisionReceipt>> = (|| {
        let reader = snapshot(path)?.context("core is missing")?;
        let saved = authorized(&reader, Some(repository), id)?;
        ensure!(
            saved.listing.status == view.candidate.status
                && saved.listing.result_operation_id.as_deref()
                    == Some(input.operation_id.as_str()),
            "candidate review was not read back"
        );
        let (code, version) =
            revision::authorized_result(&reader, repository, input.operation_id.as_str())?
                .context("operation result unavailable")?;
        ensure!(
            code == "committed"
                && version
                    .as_ref()
                    .map(|version| (version.memory_id, version.revision))
                    == result,
            "operation result differs"
        );
        if let Some(version) = &version {
            ensure!(
                version.content_hash == revision::content_hash(&view.after),
                "committed body differs"
            );
        }
        Ok(version)
    })();
    receipt.candidate = Some(view);
    match readback {
        Ok(version) => {
            receipt.outcome = Some("committed".into());
            receipt.mutation_code = Some("committed".into());
            receipt.returned_ids = version.iter().map(|version| version.memory_id).collect();
            receipt.revision_result = version;
        }
        Err(_) => {
            receipt.fail(
                "readback_unavailable",
                "review could not be independently verified; look up its operation ID".into(),
            );
            receipt.status = Status::OutcomeUnknown;
            receipt.outcome = Some("unknown".into());
        }
    }
}

fn record_activity(
    path: &Path,
    repository: &RepositoryId,
    input: &Review,
    receipt: &mut Receipt,
    result: Option<(i64, i64)>,
) {
    let remote = receipt.backend == "remote";
    let detail = CaptureReviewActivity {
        status: if result.is_some() {
            CaptureReviewStatus::Saved
        } else {
            CaptureReviewStatus::Denied
        },
        reason: if result.is_some() {
            "review_saved"
        } else {
            "review_denied"
        }
        .into(),
        memory_ids: result.iter().map(|(id, _)| *id).collect(),
        model_calls: 0,
        tool_calls: 0,
        write_attempts: u64::from(result.is_some()),
    };
    receipt.activity(activity::record_after_commit(
        path,
        &ActivityEvent {
            operation_id: input.operation_id.clone(),
            related_operation_id: None,
            started_at: receipt.started_at.clone(),
            elapsed_ms: receipt.elapsed_ms,
            context: ActivityContext {
                repository_ids: vec![repository.clone()],
                actor: receipt.caller.actor.clone(),
                session_id: None,
                message_id: None,
                backend: if remote {
                    ActivityBackend::Remote
                } else {
                    ActivityBackend::Local
                },
                origin: if remote {
                    ActivityOrigin::Server
                } else {
                    ActivityOrigin::Cli
                },
            },
            detail: ActivityDetail::CaptureReview(detail),
            receipt: None,
        },
    ));
}
