use anyhow::{ensure, Context, Result};
use chrono::Utc;
use rusqlite::{params, Connection, OptionalExtension, Transaction, TransactionBehavior};
use serde::{Deserialize, Serialize};

use crate::scope::PlacementId;
pub mod forget;

#[derive(Debug)]
pub(crate) enum ChangeError {
    Missing(&'static str),
    Conflict(String),
}

impl std::fmt::Display for ChangeError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Missing(message) => f.write_str(message),
            Self::Conflict(message) => f.write_str(message),
        }
    }
}

impl std::error::Error for ChangeError {}

fn conflict(message: impl Into<String>) -> ChangeError {
    ChangeError::Conflict(message.into())
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RevisionReceipt {
    pub memory_id: i64,
    pub revision: i64,
    pub content_hash: String,
    pub state: String,
    pub operation_id: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RevisionRequest {
    pub memory_id: i64,
    #[serde(with = "crate::receipt::ids")]
    pub placement: PlacementId,
    pub expected_revision: i64,
    pub expected_hash: Option<String>,
    pub operation_id: String,
    pub action: RevisionAction,
    pub content: Option<String>,
    pub reason: String,
    pub evidence: Option<String>,
    pub target_memory_id: Option<i64>,
    pub target_revision: Option<i64>,
    pub restore_revision: Option<i64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, clap::ValueEnum)]
#[serde(rename_all = "kebab-case")]
pub enum RevisionAction {
    Edit,
    MarkReview,
    Invalidate,
    Archive,
    Restore,
    Verify,
    Supersede,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, clap::ValueEnum)]
#[serde(rename_all = "snake_case")]
pub enum LifecycleState {
    #[default]
    Active,
    NeedsReview,
    Superseded,
    Invalid,
    Archived,
}

impl LifecycleState {
    pub(crate) const fn as_str(self) -> &'static str {
        match self {
            Self::Active => "active",
            Self::NeedsReview => "needs_review",
            Self::Superseded => "superseded",
            Self::Invalid => "invalid",
            Self::Archived => "archived",
        }
    }
}

impl RevisionRequest {
    pub fn edit(
        memory_id: i64,
        placement: PlacementId,
        expected_revision: i64,
        operation_id: &str,
        content: &str,
    ) -> Self {
        Self {
            memory_id,
            placement,
            expected_revision,
            expected_hash: None,
            operation_id: operation_id.to_owned(),
            action: RevisionAction::Edit,
            content: Some(content.to_owned()),
            reason: "explicit_edit".to_owned(),
            evidence: None,
            target_memory_id: None,
            target_revision: None,
            restore_revision: None,
        }
    }

    pub fn mark_review(
        memory_id: i64,
        placement: PlacementId,
        expected_revision: i64,
        operation_id: &str,
    ) -> Self {
        Self::for_action(
            memory_id,
            placement,
            expected_revision,
            operation_id,
            RevisionAction::MarkReview,
        )
    }

    pub fn invalidate(
        memory_id: i64,
        placement: PlacementId,
        expected_revision: i64,
        operation_id: &str,
    ) -> Self {
        Self::for_action(
            memory_id,
            placement,
            expected_revision,
            operation_id,
            RevisionAction::Invalidate,
        )
    }

    pub fn archive(
        memory_id: i64,
        placement: PlacementId,
        expected_revision: i64,
        operation_id: &str,
    ) -> Self {
        Self::for_action(
            memory_id,
            placement,
            expected_revision,
            operation_id,
            RevisionAction::Archive,
        )
    }

    pub fn restore(
        memory_id: i64,
        placement: PlacementId,
        expected_revision: i64,
        operation_id: &str,
        restore_revision: i64,
    ) -> Self {
        let mut request = Self::for_action(
            memory_id,
            placement,
            expected_revision,
            operation_id,
            RevisionAction::Restore,
        );
        request.restore_revision = Some(restore_revision);
        request
    }

    pub fn verify(
        memory_id: i64,
        placement: PlacementId,
        expected_revision: i64,
        operation_id: &str,
        evidence: &str,
    ) -> Self {
        let mut request = Self::for_action(
            memory_id,
            placement,
            expected_revision,
            operation_id,
            RevisionAction::Verify,
        );
        request.evidence = Some(evidence.to_owned());
        request
    }

    pub fn supersede(
        memory_id: i64,
        placement: PlacementId,
        expected_revision: i64,
        operation_id: &str,
        target_memory_id: i64,
    ) -> Self {
        let mut request = Self::for_action(
            memory_id,
            placement,
            expected_revision,
            operation_id,
            RevisionAction::Supersede,
        );
        request.target_memory_id = Some(target_memory_id);
        request
    }

    fn for_action(
        memory_id: i64,
        placement: PlacementId,
        expected_revision: i64,
        operation_id: &str,
        action: RevisionAction,
    ) -> Self {
        Self {
            memory_id,
            placement,
            expected_revision,
            expected_hash: None,
            operation_id: operation_id.to_owned(),
            action,
            content: None,
            reason: action_name(action).to_owned(),
            evidence: None,
            target_memory_id: None,
            target_revision: None,
            restore_revision: None,
        }
    }
}

pub fn revise(connection: &Connection, request: &RevisionRequest) -> Result<RevisionReceipt> {
    revise_observed(connection, None, request).map(|(result, _)| result)
}

pub(crate) fn revise_observed(
    connection: &Connection,
    repository: Option<&crate::scope::RepositoryId>,
    request: &RevisionRequest,
) -> Result<(RevisionReceipt, bool)> {
    let transaction = Transaction::new_unchecked(connection, TransactionBehavior::Immediate)?;
    let result = apply_revision(&transaction, repository, request);
    match result {
        Ok(receipt) => {
            transaction.commit()?;
            Ok(receipt)
        }
        Err(error) => {
            transaction.rollback()?;
            Err(error)
        }
    }
}

pub(crate) fn apply_revision(
    transaction: &Transaction<'_>,
    repository: Option<&crate::scope::RepositoryId>,
    request: &RevisionRequest,
) -> Result<(RevisionReceipt, bool)> {
    if let Some(repository) = repository {
        crate::operation::validate_placement(transaction, repository, &request.placement)?;
    }
    validate_request(request)?;
    require_placement(transaction, request.memory_id, &request.placement)?;
    reject_legacy_operation_id(transaction, &request.operation_id)?;
    if let Some(receipt) = existing_result(transaction, request)? {
        return Ok((receipt, true));
    }
    revise_in_transaction(transaction, request).map(|receipt| (receipt, false))
}

pub(crate) fn revise_in_transaction(
    transaction: &Transaction<'_>,
    request: &RevisionRequest,
) -> Result<RevisionReceipt> {
    let current = current(transaction, request.memory_id, &request.placement)?;
    ensure!(
        current.revision == request.expected_revision,
        conflict(format!(
            "revision conflict: expected {}, found {}",
            request.expected_revision, current.revision
        ))
    );
    if let Some(expected) = &request.expected_hash {
        ensure!(
            expected == &content_hash(&current.content),
            conflict("content hash conflict")
        );
    }
    ensure!(
        current.state != "superseded" || request.action == RevisionAction::Restore,
        conflict("superseded memory must be restored before any further change")
    );
    ensure!(
        !is_merged(transaction, request.memory_id)?,
        conflict("merged memory cannot be revised")
    );
    let now = Utc::now().to_rfc3339();
    let mut version = current.clone();
    version.state = match request.action {
        RevisionAction::Edit => {
            ensure!(current.state == "active", conflict("only an active memory can be edited; verify or restore first"));
            version.content = request.content.clone().context("edit requires body")?;
            version.evidence = None;
            version.verified_at = None;
            "active"
        }
        RevisionAction::Verify => {
            ensure!(current.state == "needs_review", conflict("only a memory needing review can be verified"));
            match current.replacement {
                Some(id) => {
                    ensure!(request.target_memory_id == Some(id), conflict("verify requires the current replacement ID and expected revision"));
                    let mut target = checked_target(transaction, request)?;
                    target.state = "archived".to_owned();
                    update_current(transaction, id, &target, &now)?;
                    append(transaction, id, &request.placement, &target, "replacement_retired", Some(&request.operation_id), &now)?;
                    ensure!(transaction.execute("DELETE FROM memory_links WHERE source_memory_id=?1 AND relation='supersedes_to' AND target_memory_id=?2", params![request.memory_id, id])? == 1, "replacement link missing");
                }
                None => ensure!(request.target_memory_id.is_none(), conflict("memory has no current replacement")),
            }
            version.replacement = None;
            version.evidence.clone_from(&request.evidence);
            version.verified_at = Some(now.clone());
            "active"
        }
        RevisionAction::MarkReview => "needs_review",
        RevisionAction::Restore => {
            version = version_at(transaction, request.memory_id, &request.placement, Some(request.restore_revision.context("restore requires a historical revision")?))?;
            ensure!(version.revision < current.revision, conflict("restore requires an earlier revision"));
            version.revision = current.revision;
            version.replacement = current.replacement;
            version.evidence = None;
            version.verified_at = None;
            "needs_review"
        }
        RevisionAction::Invalidate => "invalid",
        RevisionAction::Archive => "archived",
        RevisionAction::Supersede => {
            ensure!(current.state == "active" && current.replacement.is_none(), conflict("only an active memory without a replacement can be superseded"));
            checked_target(transaction, request)?;
            let target = request.target_memory_id.context("supersede requires target_id")?;
            link_replacement(transaction, request.memory_id, target, "supersedes_to")?;
            version.replacement = Some(target);
            "superseded"
        }
    }.to_owned();
    update_current(transaction, request.memory_id, &version, &now)?;
    let receipt = append(
        transaction,
        request.memory_id,
        &request.placement,
        &version,
        &request.reason,
        Some(&request.operation_id),
        &now,
    )?;
    record_result(
        transaction,
        &request.operation_id,
        &fingerprint(request)?,
        request.memory_id,
        receipt.revision,
        action_name(request.action),
        &now,
    )?;
    Ok(receipt)
}

pub(crate) fn record_result(
    connection: &Connection,
    id: &str,
    fingerprint: &str,
    memory: i64,
    revision: i64,
    action: &str,
    now: &str,
) -> Result<()> {
    ensure!(connection.execute(
        "INSERT INTO mutation_results(operation_id,request_fingerprint,result_memory_id,result_revision,action,result_code,created_at) VALUES (?1,?2,?3,?4,?5,'committed',?6)",
        params![id, fingerprint, memory, revision, action, now],
    )? == 1, "mutation result was not recorded");
    Ok(())
}

pub(crate) struct InsertRevision<'a> {
    pub memory_id: i64,
    pub placement: &'a PlacementId,
    pub content: &'a str,
    pub kind: &'a str,
    pub tags: &'a str,
    pub topic_key: &'a str,
    pub created_at: &'a str,
    pub operation_id: Option<&'a str>,
}

pub(crate) fn register_insert(connection: &Connection, revision: InsertRevision<'_>) -> Result<()> {
    let (placement_kind, repository_id, domain_id) = placement_parts(revision.placement);
    ensure!(connection.execute(
        "INSERT INTO memory_revisions (memory_id,revision,summary,content,kind,tags,topic_key,placement_kind,repository_id,domain_id,origin,applicability,evidence,verified_at,state,reason,created_at,updated_at,replacement_memory_id,operation_id)
         VALUES (?1,1,'',?2,?3,?4,?5,?6,?7,?8,'explicit',NULL,NULL,NULL,'active','explicit_insert',?9,?9,NULL,?10)",
        params![revision.memory_id, revision.content, revision.kind, revision.tags, revision.topic_key, placement_kind, repository_id, domain_id, revision.created_at, revision.operation_id],
    )? == 1, "initial revision was not recorded");
    Ok(())
}

pub fn history(
    connection: &Connection,
    memory_id: i64,
    placement: &PlacementId,
) -> Result<Vec<RevisionReceipt>> {
    require_placement(connection, memory_id, placement)?;
    let mut statement = connection.prepare("SELECT revision,content,state,COALESCE(operation_id,'') FROM memory_revisions WHERE memory_id=?1 ORDER BY revision DESC")?;
    let rows = statement.query_map([memory_id], |row| {
        let content: String = row.get(1)?;
        Ok(RevisionReceipt {
            memory_id,
            revision: row.get(0)?,
            content_hash: content_hash(&content),
            state: row.get(2)?,
            operation_id: row.get(3)?,
        })
    })?;
    rows.collect::<rusqlite::Result<Vec<_>>>()
        .map_err(Into::into)
}

fn existing_result(
    transaction: &Transaction<'_>,
    request: &RevisionRequest,
) -> Result<Option<RevisionReceipt>> {
    let row = transaction.query_row("SELECT request_fingerprint,result_memory_id,result_revision FROM mutation_results WHERE operation_id=?1", [&request.operation_id], |row| Ok((row.get::<_, String>(0)?, row.get::<_, Option<i64>>(1)?, row.get::<_, Option<i64>>(2)?))).optional()?;
    let Some((stored_fingerprint, memory_id, revision)) = row else {
        return Ok(None);
    };
    ensure!(
        stored_fingerprint == fingerprint(request)?,
        conflict("operation ID conflict: request fingerprint differs")
    );
    let (memory_id, revision) = memory_id
        .zip(revision)
        .context("revision result is incomplete")?;
    let (content, state): (String, String) = transaction.query_row(
        "SELECT content,state FROM memory_revisions WHERE memory_id=?1 AND revision=?2",
        params![memory_id, revision],
        |row| Ok((row.get(0)?, row.get(1)?)),
    )?;
    Ok(Some(RevisionReceipt {
        memory_id,
        revision,
        content_hash: content_hash(&content),
        state,
        operation_id: request.operation_id.clone(),
    }))
}

pub(crate) fn validate_request(request: &RevisionRequest) -> Result<()> {
    ensure!(request.memory_id > 0, "memory ID must be positive");
    ensure!(
        request.expected_revision > 0,
        "expected revision must be positive"
    );
    ensure!(
        !request.operation_id.trim().is_empty(),
        "operation ID is required"
    );
    ensure!(!request.reason.trim().is_empty(), "reason is required");
    ensure!(
        request
            .content
            .as_deref()
            .is_some_and(|body| !body.trim().is_empty())
            == (request.action == RevisionAction::Edit)
            && (request.action == RevisionAction::Edit || request.content.is_none()),
        "body is required for edit and not accepted for other actions"
    );
    ensure!(
        request.restore_revision.is_some() == (request.action == RevisionAction::Restore),
        "restore_revision is required only for restore"
    );
    let verifying = request.action == RevisionAction::Verify;
    ensure!(
        request
            .evidence
            .as_deref()
            .is_some_and(|value| !value.trim().is_empty())
            == verifying
            && (verifying || request.evidence.is_none()),
        "verify requires evidence and other actions do not accept it"
    );
    ensure!(
        request.target_memory_id.is_some() == request.target_revision.is_some(),
        "target_id and target_revision must be supplied together"
    );
    ensure!(
        request.target_memory_id.is_none()
            || verifying
            || request.action == RevisionAction::Supersede,
        "unexpected replacement target"
    );
    ensure!(
        request.action != RevisionAction::Supersede || request.target_memory_id.is_some(),
        "supersede requires target_id"
    );
    ensure!(
        request.target_memory_id != Some(request.memory_id),
        "a memory cannot replace itself"
    );
    for field in [
        Some(request.operation_id.as_str()),
        Some(request.reason.as_str()),
        request.evidence.as_deref(),
        request.content.as_deref(),
    ]
    .into_iter()
    .flatten()
    {
        ensure!(
            !crate::credentials::contains(field),
            "request contains an obvious credential; remove it before saving"
        );
    }
    Ok(())
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Version {
    pub revision: i64,
    pub content: String,
    pub summary: String,
    pub kind: String,
    pub tags: String,
    pub topic_key: String,
    pub origin: String,
    pub applicability: Option<String>,
    pub evidence: Option<String>,
    pub verified_at: Option<String>,
    pub state: String,
    pub replacement: Option<i64>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ReadMetadata {
    pub revision: i64,
    pub content_hash: String,
    pub state: String,
    pub origin: String,
    pub conditions: Option<String>,
}

pub fn read_metadata(
    connection: &Connection,
    id: i64,
    placement: &PlacementId,
) -> Result<ReadMetadata> {
    let version = current(connection, id, placement)?;
    Ok(ReadMetadata {
        revision: version.revision,
        content_hash: content_hash(&version.content),
        state: version.state,
        origin: version.origin,
        conditions: version.applicability,
    })
}

pub fn detailed_history(
    connection: &Connection,
    id: i64,
    placement: &PlacementId,
) -> Result<Vec<Version>> {
    require_placement(connection, id, placement)?;
    let (kind, repository, domain) = placement_parts(placement);
    let state = crate::store::CURRENT_STATE;
    let mut statement = connection.prepare(&format!(
        "SELECT r.revision,r.content,r.summary,r.kind,r.tags,r.topic_key,r.origin,r.applicability,
                r.evidence,r.verified_at,r.state,
                CASE WHEN EXISTS (
                    SELECT 1 FROM memories m
                    WHERE m.id=r.replacement_memory_id
                      AND m.placement_kind=?2 AND m.repository_id IS ?3 AND m.domain_id IS ?4
                      AND {state}='active'
                ) THEN r.replacement_memory_id END
         FROM memory_revisions r
         WHERE r.memory_id=?1 AND r.placement_kind=?2 AND r.repository_id IS ?3 AND r.domain_id IS ?4
           AND r.state<>'needs_review'
         ORDER BY r.revision DESC",
    ))?;
    let rows = statement.query_map(params![id, kind, repository, domain], version_row)?;
    rows.collect::<rusqlite::Result<_>>().map_err(Into::into)
}

pub fn result(
    connection: &Connection,
    id: i64,
    placement: &PlacementId,
    operation_id: &str,
) -> Result<Option<RevisionReceipt>> {
    let revision: Option<i64> = connection.query_row(
        "SELECT result_revision FROM mutation_results WHERE operation_id=?1 AND result_memory_id=?2 AND result_code='committed'",
        params![operation_id, id], |row| row.get(0),
    ).optional()?;
    let Some(revision) = revision else {
        return Ok(None);
    };
    require_placement(connection, id, placement)?;
    let version = version_at(connection, id, placement, Some(revision))?;
    Ok(Some(RevisionReceipt {
        memory_id: id,
        revision,
        content_hash: content_hash(&version.content),
        state: version.state,
        operation_id: operation_id.to_owned(),
    }))
}

pub(crate) fn authorized_result(
    connection: &Connection,
    repository: &crate::scope::RepositoryId,
    operation_id: &str,
) -> Result<Option<(String, Option<RevisionReceipt>)>> {
    scoped_result(connection, Some(repository), operation_id)
}

pub(crate) fn scoped_result(
    connection: &Connection,
    repository: Option<&crate::scope::RepositoryId>,
    operation_id: &str,
) -> Result<Option<(String, Option<RevisionReceipt>)>> {
    let row = connection.query_row("SELECT result_memory_id,result_revision,action,result_code FROM mutation_results WHERE operation_id=?1", [operation_id], |row| Ok((row.get::<_, Option<i64>>(0)?,row.get::<_, Option<i64>>(1)?,row.get::<_, String>(2)?,row.get::<_, String>(3)?))).optional()?;
    let Some((id, revision, action, code)) = row else {
        return Ok(None);
    };
    if let (Some(id), Some(revision)) = (id, revision) {
        let Some(memory) = crate::store::memory_by_id(connection, id)? else {
            return Ok(None);
        };
        let placement = memory.placement.parse()?;
        let (kind, repository_id, domain) = placement_parts(&placement);
        let matching: bool = connection.query_row("SELECT EXISTS(SELECT 1 FROM memory_revisions WHERE memory_id=?1 AND revision=?2 AND placement_kind=?3 AND repository_id IS ?4 AND domain_id IS ?5)",params![id,revision,kind,repository_id,domain],|row| row.get(0))?;
        if !matching || !crate::candidate::in_scope(connection, repository, &placement)? {
            return Ok(None);
        }
        return Ok(
            result(connection, id, &placement, operation_id)?.map(|receipt| (code, Some(receipt)))
        );
    }
    if let Some((_, placement)) = action
        .strip_prefix("forget:")
        .and_then(|value| value.split_once(':'))
    {
        let placement = placement.parse()?;
        if crate::candidate::in_scope(connection, repository, &placement)? {
            return Ok(Some((code, None)));
        }
    }
    if action == "candidate_reject"
        && crate::candidate::can_read_result(connection, repository, operation_id)?
    {
        return Ok(Some((code, None)));
    }
    Ok(None)
}

pub(crate) fn require_placement(
    connection: &Connection,
    id: i64,
    placement: &PlacementId,
) -> Result<()> {
    let (kind, repository, domain) = placement_parts(placement);
    let exists: bool = connection.query_row("SELECT EXISTS(SELECT 1 FROM memories WHERE id=?1 AND placement_kind=?2 AND repository_id IS ?3 AND domain_id IS ?4)", params![id, kind, repository, domain], |row| row.get(0))?;
    ensure!(
        exists,
        ChangeError::Missing("memory not found in requested placement")
    );
    Ok(())
}

pub fn current(connection: &Connection, id: i64, placement: &PlacementId) -> Result<Version> {
    require_placement(connection, id, placement)?;
    version_at(connection, id, placement, None)
}

pub fn version_at(
    connection: &Connection,
    id: i64,
    placement: &PlacementId,
    revision: Option<i64>,
) -> Result<Version> {
    let (kind, repository, domain) = placement_parts(placement);
    let version = if let Some(revision) = revision {
        connection
            .query_row(
                "SELECT revision,content,summary,kind,tags,topic_key,origin,applicability,evidence,verified_at,state,replacement_memory_id
                 FROM memory_revisions WHERE memory_id=?1 AND revision=?2",
                params![id, revision],
                version_row,
            )
            .optional()?
    } else {
        connection
            .query_row(
                "SELECT revision,content,summary,kind,tags,topic_key,origin,applicability,evidence,verified_at,state,replacement_memory_id
                 FROM memory_revisions WHERE memory_id=?1 AND placement_kind=?2 AND repository_id IS ?3 AND domain_id IS ?4
                 ORDER BY revision DESC LIMIT 1",
                params![id, kind, repository, domain],
                version_row,
            )
            .optional()?
    };
    version.ok_or_else(|| ChangeError::Missing("revision not found in requested placement").into())
}

fn version_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<Version> {
    Ok(Version {
        revision: row.get(0)?,
        content: row.get(1)?,
        summary: row.get(2)?,
        kind: row.get(3)?,
        tags: row.get(4)?,
        topic_key: row.get(5)?,
        origin: row.get(6)?,
        applicability: row.get(7)?,
        evidence: row.get(8)?,
        verified_at: row.get(9)?,
        state: row.get(10)?,
        replacement: row.get(11)?,
    })
}

pub(crate) fn append(
    connection: &Connection,
    id: i64,
    placement: &PlacementId,
    version: &Version,
    reason: &str,
    operation: Option<&str>,
    now: &str,
) -> Result<RevisionReceipt> {
    ensure!(
        !version.content.trim().is_empty(),
        "content must not be blank"
    );
    for field in [
        &version.content,
        &version.summary,
        &version.kind,
        &version.tags,
        &version.topic_key,
    ] {
        ensure!(
            !crate::credentials::contains(field),
            "memory contains an obvious credential; remove it before saving"
        );
    }
    insert_revision(connection, id, placement, version, reason, operation, now)
}

pub(crate) fn append_move(
    transaction: &rusqlite::Transaction<'_>,
    id: i64,
    placement: &PlacementId,
    version: &Version,
    operation: &str,
    now: &str,
) -> Result<RevisionReceipt> {
    // A move records the same stored body under a new placement, not a new submission.
    insert_revision(
        transaction,
        id,
        placement,
        version,
        "move",
        Some(operation),
        now,
    )
}

fn insert_revision(
    connection: &Connection,
    id: i64,
    placement: &PlacementId,
    version: &Version,
    reason: &str,
    operation: Option<&str>,
    now: &str,
) -> Result<RevisionReceipt> {
    let revision = version
        .revision
        .checked_add(1)
        .context("revision exhausted")?;
    let (kind, repository, domain) = placement_parts(placement);
    ensure!(connection.execute(
        "INSERT INTO memory_revisions(memory_id,revision,summary,content,kind,tags,topic_key,placement_kind,repository_id,domain_id,origin,applicability,evidence,verified_at,state,reason,created_at,updated_at,replacement_memory_id,operation_id)
        VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,?16,?17,?17,?18,?19)",
        params![id, revision, version.summary, version.content, version.kind, version.tags, version.topic_key, kind, repository, domain, version.origin, version.applicability, version.evidence, version.verified_at, version.state, reason, now, version.replacement, operation],
    )? == 1, "revision was not recorded");
    Ok(RevisionReceipt {
        memory_id: id,
        revision,
        content_hash: content_hash(&version.content),
        state: version.state.clone(),
        operation_id: operation.unwrap_or_default().to_owned(),
    })
}

pub(crate) fn update_current(
    connection: &Connection,
    id: i64,
    version: &Version,
    now: &str,
) -> Result<()> {
    ensure!(
        connection.execute(
            "UPDATE memories SET content=?1,kind=?2,tags=?3,topic_key=?4,updated_at=?5 WHERE id=?6",
            params![
                version.content,
                version.kind,
                version.tags,
                version.topic_key,
                now,
                id
            ]
        )? == 1,
        "memory changed before revision commit"
    );
    Ok(())
}

fn checked_target(connection: &Connection, request: &RevisionRequest) -> Result<Version> {
    let id = request
        .target_memory_id
        .context("replacement ID required")?;
    ensure!(request.memory_id != id, "a memory cannot replace itself");
    let version = current(connection, id, &request.placement)?;
    ensure!(
        Some(version.revision) == request.target_revision && version.state == "active",
        conflict("replacement revision conflict or replacement is not active")
    );
    Ok(version)
}

pub(crate) fn link_replacement(
    connection: &Connection,
    from: i64,
    to: i64,
    relation: &str,
) -> Result<()> {
    let cycle: bool = connection.query_row(
        "WITH RECURSIVE path(id) AS (SELECT ?2 UNION SELECT l.target_memory_id FROM memory_links l JOIN path p ON l.source_memory_id=p.id WHERE l.relation IN ('supersedes_to','merged_into')) SELECT EXISTS(SELECT 1 FROM path WHERE id=?1)",
        params![from, to], |row| row.get(0),
    )?;
    ensure!(!cycle, "replacement would create a cycle");
    ensure!(connection.execute("INSERT INTO memory_links(source_memory_id,relation,target_memory_id) VALUES (?1,?2,?3)", params![from, relation, to])? == 1, "replacement link was not recorded");
    Ok(())
}

pub(crate) fn is_merged(connection: &Connection, id: i64) -> Result<bool> {
    Ok(connection.query_row("SELECT EXISTS(SELECT 1 FROM memory_links WHERE source_memory_id=?1 AND relation='merged_into')", [id], |row| row.get(0))?)
}

pub(crate) fn reject_legacy_operation_id(connection: &Connection, id: &str) -> Result<()> {
    let exists: bool = connection.query_row(
        "SELECT EXISTS(SELECT 1 FROM operation_ledger WHERE operation_id=?1)",
        [id],
        |row| row.get(0),
    )?;
    ensure!(
        !exists,
        conflict("operation ID conflict: already used by a transfer")
    );
    Ok(())
}

fn placement_parts(placement: &PlacementId) -> (&'static str, Option<&str>, Option<&str>) {
    match placement {
        PlacementId::Repository(value) => ("repository", Some(value.as_str()), None),
        PlacementId::Domain(value) => ("domain", None, Some(value.as_str())),
        PlacementId::Universal => ("universal", None, None),
    }
}

fn fingerprint(request: &RevisionRequest) -> Result<String> {
    let canonical = serde_json::to_string(&(
        request.memory_id,
        request.placement.to_string(),
        request.expected_revision,
        &request.expected_hash,
        request.action,
        &request.content,
        &request.reason,
        &request.evidence,
        request.target_memory_id,
        request.target_revision,
        request.restore_revision,
    ))?;
    Ok(content_hash(&canonical))
}

fn action_name(action: RevisionAction) -> &'static str {
    match action {
        RevisionAction::Edit => "edit",
        RevisionAction::MarkReview => "mark_review",
        RevisionAction::Invalidate => "invalidate",
        RevisionAction::Archive => "archive",
        RevisionAction::Restore => "restore",
        RevisionAction::Verify => "verify",
        RevisionAction::Supersede => "supersede",
    }
}

pub fn content_hash(content: &str) -> String {
    use sha2::{Digest, Sha256};
    format!("sha256:{:x}", Sha256::digest(content.as_bytes()))
}
