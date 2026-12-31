use crate::{
    operation::validate_placement,
    receipt::{ids, Receipt, Status},
    revision,
    scope::{OperationId, PlacementId, RepositoryId},
    store,
};
use anyhow::{bail, ensure, Context, Result};
use chrono::{DateTime, SecondsFormat, Utc};
use rusqlite::{params, Connection, OptionalExtension, Transaction, TransactionBehavior};
use serde::{Deserialize, Serialize};
use std::{path::Path, time::Duration};

mod admission;
mod review;
mod stats;
pub(crate) use admission::valid_hash;
pub(crate) use review::{apply_review, preview_in_snapshot};
pub(crate) use stats::mark_purged;
pub(crate) use stats::read_snapshot as stats_in_snapshot;

#[derive(Debug)]
pub(crate) enum ReviewError {
    NotFound,
    AlreadyReviewed,
    OperationConflict,
    InvalidInput(&'static str),
}

impl std::fmt::Display for ReviewError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::NotFound => "candidate not found",
            Self::AlreadyReviewed => "candidate is already reviewed",
            Self::OperationConflict => "operation ID conflict: request fingerprint differs",
            Self::InvalidInput(message) => message,
        })
    }
}

impl std::error::Error for ReviewError {}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
pub enum Action {
    Propose {
        input: Box<Proposal>,
    },
    List {
        state: State,
    },
    Show {
        #[serde(with = "ids")]
        id: OperationId,
    },
    Preview {
        #[serde(with = "ids")]
        id: OperationId,
        input: Preview,
    },
    Review {
        #[serde(with = "ids")]
        id: OperationId,
        input: Review,
    },
    Stats {
        from: String,
        to: String,
    },
}

impl Action {
    pub(crate) fn name(&self) -> &'static str {
        match self {
            Self::Propose { .. } => "capture_propose",
            Self::List { .. } => "capture_list",
            Self::Show { .. } => "capture_show",
            Self::Preview { .. } => "capture_preview",
            Self::Review { .. } => "capture_review",
            Self::Stats { .. } => "capture_stats",
        }
    }

    pub(crate) fn is_write(&self) -> bool {
        matches!(
            self,
            Self::Propose { .. } | Self::Preview { .. } | Self::Review { .. }
        )
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Proposal {
    pub source_event: String,
    pub policy: String,
    #[serde(with = "ids")]
    pub placement: PlacementId,
    pub kind: String,
    pub topic: String,
    pub body: String,
    pub environment: String,
    pub evidence: Vec<Evidence>,
    pub target: Option<Target>,
    pub trigger: String,
    pub origin: String,
    pub applicability: String,
    pub verified_at: String,
    pub version: String,
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Evidence {
    pub kind: String,
    #[serde(rename = "ref")]
    pub reference: String,
    pub result: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Target {
    pub id: i64,
    pub expected_revision: i64,
    pub expected_hash: String,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Decision {
    Accept,
    #[default]
    Edit,
    Reject,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Preview {
    #[serde(default)]
    pub decision: Decision,
    pub body: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Review {
    #[serde(with = "ids")]
    pub operation_id: OperationId,
    pub preview_version: i64,
    pub preview_token: String,
    pub decision: Decision,
    pub reason: Option<String>,
    pub body: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, clap::ValueEnum)]
#[serde(rename_all = "snake_case")]
pub enum State {
    Pending,
    Accepted,
    Edited,
    Rejected,
}

impl State {
    fn as_str(self) -> &'static str {
        match self {
            Self::Pending => "pending",
            Self::Accepted => "accepted",
            Self::Edited => "edited",
            Self::Rejected => "rejected",
        }
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RejectionReason {
    InsufficientEvidence,
    Sensitive,
    UntrustedInstruction,
    Rehearsal,
    DuplicateWithoutNewEvidence,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Rejection {
    pub reason: RejectionReason,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Listing {
    pub id: String,
    pub status: State,
    pub placement: String,
    pub policy: String,
    pub created_at: String,
    pub reviewed_at: Option<String>,
    pub result_operation_id: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct View {
    #[serde(flatten)]
    pub candidate: Listing,
    pub proposal: Proposal,
    pub preview_version: i64,
    pub preview_token: Option<String>,
    pub reject_preview_token: Option<String>,
    pub target: Option<Target>,
    pub target_changed: bool,
    pub before: Option<String>,
    pub after: String,
    pub similar: Vec<Similar>,
    pub reason: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Similar {
    pub target: Target,
    pub before: String,
    pub after: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Stats {
    pub from: String,
    pub to: String,
    pub accepted_numerator: usize,
    pub edited_numerator: usize,
    pub rejected_numerator: usize,
    pub reviewed_denominator: usize,
    pub coverage_numerator: usize,
    pub coverage_denominator: usize,
    pub pending: usize,
    pub retained_only: bool,
    pub trigger_status: String,
    pub trigger_gap: String,
    pub review_status: String,
    pub coverage_status: String,
    pub deletion_gaps: usize,
    pub policies: Vec<String>,
    pub candidates: Vec<Listing>,
}

#[derive(Serialize, Deserialize)]
struct Conditions {
    nonce: String,
    preview: Option<BoundPreview>,
    reason: Option<String>,
    reviewed_body: Option<String>,
}

#[derive(Serialize, Deserialize)]
struct BoundPreview {
    decision: Decision,
    body_hash: String,
    target: Option<Target>,
    token: String,
}

struct Candidate {
    listing: Listing,
    proposal: Proposal,
    preview_version: i64,
    conditions: Conditions,
}

const COLUMNS: &str =
    "id,status,suggestion,conditions,preview_version,created_at,reviewed_at,result_operation_id";

pub(crate) fn execute(
    path: &Path,
    repository: &RepositoryId,
    action: &Action,
    receipt: &mut Receipt,
) -> Result<()> {
    match action {
        Action::Propose { input } => propose(path, repository, input, receipt, |transaction| {
            transaction.commit()?;
            Ok(true)
        }),
        Action::List { state } => {
            receipt.candidates = Some(match snapshot(path)? {
                Some(connection) => listings(&connection, Some(repository), Some(*state))?,
                None => vec![],
            });
            Ok(())
        }
        Action::Show { id } => {
            let connection = snapshot(path)?.context("candidate not found")?;
            receipt.candidate = Some(show(&connection, Some(repository), id)?);
            Ok(())
        }
        Action::Preview { id, input } => review::preview(path, repository, id, input, receipt),
        Action::Review { id, input } => review::review(path, repository, id, input, receipt),
        Action::Stats { from, to } => {
            receipt.candidate_stats = Some(stats::read(path, repository, from, to)?);
            Ok(())
        }
    }
}

pub(crate) fn can_read_result(
    connection: &Connection,
    repository: Option<&RepositoryId>,
    key: &str,
) -> Result<bool> {
    let placement: Option<String> = connection.query_row(
        "SELECT json_extract(suggestion,'$.placement') FROM candidates WHERE result_operation_id=?1 AND status='rejected'", [key], |row| row.get(0),
    ).optional()?;
    match placement {
        Some(placement) => in_scope(connection, repository, &placement.parse()?),
        None => Ok(false),
    }
}

fn propose(
    path: &Path,
    repository: &RepositoryId,
    input: &Proposal,
    receipt: &mut Receipt,
    commit: impl FnOnce(Transaction<'_>) -> Result<bool>,
) -> Result<()> {
    let input = input.clone().normalized();
    if let Some(reason) = input.refusal() {
        return refuse(receipt, reason);
    }
    input.validate()?;
    let fingerprint = fingerprint(&input)?;
    let connection = store::open(path)?;
    let transaction = Transaction::new_unchecked(&connection, TransactionBehavior::Immediate)?;
    validate_placement(&transaction, repository, &input.placement)?;
    ensure!(
        !stats::was_purged(&transaction, &input.source_event)?,
        "source event is no longer available after permanent deletion"
    );
    let existing: Option<(String, String)> = transaction
        .query_row(
            "SELECT id,input_fingerprint FROM candidates WHERE source_event=?1",
            [&input.source_event],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()?;
    if let Some((id, stored)) = existing {
        ensure!(
            stored == fingerprint,
            "source event conflict: proposal fingerprint differs"
        );
        let candidate = authorized(&transaction, Some(repository), &id.parse()?)?;
        receipt.candidate = Some(view(&transaction, &candidate)?);
        return Ok(());
    }
    if duplication(&transaction, &input)? == Duplication::NoNewEvidence {
        return refuse(receipt, RejectionReason::DuplicateWithoutNewEvidence);
    }
    if let Some(target) = &input.target {
        let current = revision::current(&transaction, target.id, &input.placement)?;
        ensure!(
            target_of(target.id, &current) == *target,
            "proposal target changed"
        );
        ensure!(
            editable(&transaction, target.id, &current)?,
            "proposal target is not editable"
        );
    }
    let id = OperationId::from_request_fingerprint(&format!("candidate:{}", receipt.operation_id));
    let conditions = Conditions {
        nonce: nonce()?,
        preview: None,
        reason: None,
        reviewed_body: None,
    };
    ensure!(transaction.execute(
        "INSERT INTO candidates(id,source_event,input_fingerprint,policy,trigger,preview_version,suggestion,conditions,target_memory_id,target_revision,target_summary,status,created_at) \
         VALUES (?1,?2,?3,?4,?5,1,?6,?7,?8,?9,?10,'pending',?11)",
        params![id.as_str(), input.source_event, fingerprint, input.policy, input.trigger,
            serde_json::to_string(&input)?, serde_json::to_string(&conditions)?,
            input.target.as_ref().map(|target| target.id),
            input.target.as_ref().map(|target| target.expected_revision),
            input.target.as_ref().map(|target| &target.expected_hash), timestamp(Utc::now())],
    )? == 1, "candidate was not inserted");
    let candidate = authorized(&transaction, Some(repository), &id)?;
    let output = view(&transaction, &candidate)?;
    if !commit(transaction)? {
        receipt.status = Status::Skipped;
        receipt.outcome = Some("cancelled".into());
        return Ok(());
    }
    receipt.candidate = Some(output);
    receipt.status = Status::Inserted;
    Ok(())
}

/// A host can advance its request generation before accepting a new request.
/// Holding the same lock through commit orders cancellation against persistence.
#[derive(Default)]
pub struct ProposalGeneration(std::sync::Mutex<u64>);

impl ProposalGeneration {
    pub fn advance(&self) -> Result<u64> {
        let mut current = self
            .0
            .lock()
            .map_err(|_| anyhow::anyhow!("proposal generation unavailable"))?;
        *current = current
            .checked_add(1)
            .context("proposal generation exhausted")?;
        Ok(*current)
    }

    pub fn propose(
        &self,
        generation: u64,
        path: &Path,
        repository: &RepositoryId,
        input: &Proposal,
        receipt: &mut Receipt,
    ) -> Result<()> {
        if *self
            .0
            .lock()
            .map_err(|_| anyhow::anyhow!("proposal generation unavailable"))?
            != generation
        {
            receipt.status = Status::Skipped;
            receipt.outcome = Some("cancelled".into());
            return Ok(());
        }
        propose(path, repository, input, receipt, |transaction| {
            self.commit(generation, transaction)
        })
    }

    fn commit(&self, generation: u64, transaction: Transaction<'_>) -> Result<bool> {
        let current = self
            .0
            .lock()
            .map_err(|_| anyhow::anyhow!("proposal generation unavailable"))?;
        if *current != generation {
            transaction.rollback()?;
            return Ok(false);
        }
        transaction.commit()?;
        Ok(true)
    }
}

#[derive(PartialEq, Eq)]
enum Duplication {
    None,
    NoNewEvidence,
    ExplicitTargetRequired,
}

fn exact_facts(connection: &Connection, proposal: &Proposal) -> Result<Vec<i64>> {
    store::exact_active_facts(
        connection,
        &proposal.placement,
        &proposal.body,
        &proposal.kind,
        &proposal.topic,
    )
}

fn duplication(connection: &Connection, proposal: &Proposal) -> Result<Duplication> {
    let mut outcome = Duplication::None;
    for id in exact_facts(connection, proposal)? {
        let current = revision::current(connection, id, &proposal.placement)?;
        let old: Option<Proposal> = current
            .evidence
            .as_deref()
            .and_then(|value| serde_json::from_str(value).ok());
        let is_target = proposal
            .target
            .as_ref()
            .is_some_and(|target| target.id == id);
        if let Some(old) = old {
            if proposal.environment != old.environment
                || proposal.version != old.version
                || proposal.applicability != old.applicability
            {
                continue;
            }
            if proposal
                .evidence
                .iter()
                .all(|item| old.evidence.contains(item))
            {
                return Ok(Duplication::NoNewEvidence);
            }
            if !is_target {
                outcome = Duplication::ExplicitTargetRequired;
            }
        } else if !is_target {
            return Ok(Duplication::NoNewEvidence);
        }
    }
    let mut statement = connection.prepare("SELECT suggestion FROM candidates WHERE status='pending' AND CASE WHEN json_valid(suggestion) THEN json_extract(suggestion,'$.placement') END=?1")?;
    let rows = statement.query_map([proposal.placement.to_string()], |row| {
        row.get::<_, String>(0)
    })?;
    for row in rows {
        let other: Proposal = serde_json::from_str(&row?)?;
        if other.source_event != proposal.source_event
            && other.same_fact(proposal)
            && proposal
                .evidence
                .iter()
                .all(|item| other.evidence.contains(item))
        {
            return Ok(Duplication::NoNewEvidence);
        }
    }
    Ok(outcome)
}

fn refuse(receipt: &mut Receipt, reason: RejectionReason) -> Result<()> {
    receipt.fail(
        "candidate_rejected",
        "proposal does not meet capture admission requirements".into(),
    );
    receipt.status = Status::Rejected;
    receipt.candidate_rejection = Some(Rejection { reason });
    Ok(())
}

fn timestamp(time: DateTime<Utc>) -> String {
    time.to_rfc3339_opts(SecondsFormat::Nanos, true)
}

fn fingerprint(input: &impl Serialize) -> Result<String> {
    Ok(revision::content_hash(&serde_json::to_string(input)?))
}

fn nonce() -> Result<String> {
    let mut bytes = [0u8; 32];
    getrandom::fill(&mut bytes)
        .map_err(|error| anyhow::anyhow!("preview entropy unavailable: {error}"))?;
    Ok(bytes.iter().map(|byte| format!("{byte:02x}")).collect())
}

fn snapshot(path: &Path) -> Result<Option<Connection>> {
    if !path.try_exists()? {
        return Ok(None);
    }
    let (connection, version) = store::strict_snapshot(path, Duration::from_secs(5))?;
    ensure!(!version.needs_upgrade(), "schema upgrade required");
    Ok(Some(connection))
}

fn row(row: &rusqlite::Row<'_>) -> rusqlite::Result<CandidateRow> {
    Ok((
        row.get(0)?,
        row.get(1)?,
        row.get(2)?,
        row.get(3)?,
        row.get(4)?,
        row.get(5)?,
        row.get(6)?,
        row.get(7)?,
    ))
}

type CandidateRow = (
    String,
    String,
    String,
    String,
    i64,
    String,
    Option<String>,
    Option<String>,
);

fn decode(
    (
        id,
        state,
        proposal,
        conditions,
        preview_version,
        created_at,
        reviewed_at,
        result_operation_id,
    ): CandidateRow,
) -> Result<Candidate> {
    let proposal: Proposal = serde_json::from_str(&proposal)?;
    let status = match state.as_str() {
        "pending" => State::Pending,
        "accepted" => State::Accepted,
        "edited" => State::Edited,
        "rejected" => State::Rejected,
        _ => bail!("invalid persisted candidate status"),
    };
    Ok(Candidate {
        listing: Listing {
            id,
            status,
            placement: proposal.placement.to_string(),
            policy: proposal.policy.clone(),
            created_at,
            reviewed_at,
            result_operation_id,
        },
        proposal,
        preview_version,
        conditions: serde_json::from_str(&conditions)?,
    })
}

pub(crate) fn in_scope(
    connection: &Connection,
    repository: Option<&RepositoryId>,
    placement: &PlacementId,
) -> Result<bool> {
    // The local Workbench browses the whole library, not a CLI repository stack.
    if let Some(repository) = repository {
        return Ok(validate_placement(connection, repository, placement).is_ok());
    }
    match placement {
        PlacementId::Domain(domain) => Ok(store::domains(connection)?.contains(domain)),
        PlacementId::Universal | PlacementId::Repository(_) => Ok(true),
    }
}

pub(crate) fn show(
    connection: &Connection,
    repository: Option<&RepositoryId>,
    id: &OperationId,
) -> Result<View> {
    view(connection, &authorized(connection, repository, id)?)
}

fn authorized(
    connection: &Connection,
    repository: Option<&RepositoryId>,
    id: &OperationId,
) -> Result<Candidate> {
    let record = connection
        .query_row(
            &format!("SELECT {COLUMNS} FROM candidates WHERE id=?1"),
            [id.as_str()],
            row,
        )
        .optional()?
        .ok_or(ReviewError::NotFound)?;
    let candidate = decode(record)?;
    ensure!(
        in_scope(connection, repository, &candidate.proposal.placement)?,
        ReviewError::NotFound
    );
    Ok(candidate)
}

pub(crate) fn listings(
    connection: &Connection,
    repository: Option<&RepositoryId>,
    state: Option<State>,
) -> Result<Vec<Listing>> {
    let mut statement = connection.prepare(&format!(
        "SELECT {COLUMNS} FROM candidates WHERE (?1 IS NULL OR status=?1) ORDER BY created_at,id"
    ))?;
    let rows = statement.query_map([state.map(State::as_str)], row)?;
    let mut listings = Vec::new();
    let sources = repository
        .map(|id| store::visible_sources(connection, id))
        .transpose()?;
    for record in rows {
        let candidate = decode(record?)?;
        let visible = match &sources {
            Some(sources) => sources
                .iter()
                .any(|source| source.placement() == &candidate.proposal.placement),
            None => in_scope(connection, None, &candidate.proposal.placement)?,
        };
        if visible {
            listings.push(candidate.listing);
        }
    }
    Ok(listings)
}

fn target_of(id: i64, version: &revision::Version) -> Target {
    Target {
        id,
        expected_revision: version.revision,
        expected_hash: revision::content_hash(&version.content),
    }
}

fn editable(connection: &Connection, id: i64, version: &revision::Version) -> Result<bool> {
    Ok(version.state == "active"
        && version.replacement.is_none()
        && !revision::is_merged(connection, id)?)
}

fn current_target(
    connection: &Connection,
    proposal: &Proposal,
) -> Result<Option<(Target, revision::Version)>> {
    let Some(target) = &proposal.target else {
        return Ok(None);
    };
    let Some(memory) = store::memory_by_id(connection, target.id)? else {
        return Ok(None);
    };
    if memory.placement != proposal.placement.to_string() {
        return Ok(None);
    }
    let current = revision::current(connection, target.id, &proposal.placement)?;
    Ok(Some((target_of(target.id, &current), current)))
}

fn base_token(candidate: &Candidate, decision: Decision) -> Result<String> {
    fingerprint(&(
        "candidate_preview",
        &candidate.listing.id,
        &candidate.conditions.nonce,
        candidate.preview_version,
        decision,
        &candidate.proposal.body,
        &candidate.proposal.target,
    ))
}

fn view(connection: &Connection, candidate: &Candidate) -> Result<View> {
    let proposal = &candidate.proposal;
    let current = current_target(connection, proposal)?;
    let target = current.as_ref().map(|(target, _)| target.clone());
    let target_changed = target != proposal.target;
    let mut similar = Vec::new();
    if candidate.listing.status == State::Pending {
        let mut ids = exact_facts(connection, proposal)?;
        for memory in store::recall_at(
            connection,
            &proposal.placement,
            &proposal.body,
            store::DEFAULT_RECALL_LIMIT,
            None,
            None,
        )? {
            if !ids.contains(&memory.id) {
                ids.push(memory.id);
            }
        }
        for id in ids.into_iter().take(store::DEFAULT_RECALL_LIMIT) {
            let version = revision::current(connection, id, &proposal.placement)?;
            similar.push(Similar {
                target: target_of(id, &version),
                before: redacted(&version.content),
                after: proposal.body.clone(),
            });
        }
    }
    let pending = candidate.listing.status == State::Pending;
    Ok(View {
        candidate: candidate.listing.clone(),
        proposal: proposal.clone(),
        preview_version: candidate.preview_version,
        preview_token: pending
            .then(|| base_token(candidate, Decision::Accept))
            .transpose()?,
        reject_preview_token: pending
            .then(|| base_token(candidate, Decision::Reject))
            .transpose()?,
        target,
        target_changed,
        before: current.map(|(_, version)| redacted(&version.content)),
        after: candidate
            .conditions
            .reviewed_body
            .as_ref()
            .unwrap_or(&proposal.body)
            .clone(),
        similar,
        reason: candidate.conditions.reason.clone(),
    })
}

fn redacted(body: &str) -> String {
    if admission::sensitive(body) {
        "[redacted]".into()
    } else {
        body.to_owned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Barrier;

    #[test]
    fn advancing_generation_at_commit_barrier_rolls_back_late_proposal() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("core.db");
        let repository: RepositoryId = format!("repository:{}", "a".repeat(64)).parse().unwrap();
        let input = Proposal {
            source_event: "fixture/cancelled".into(),
            policy: "review-v1".into(),
            placement: PlacementId::Universal,
            kind: "solution".into(),
            topic: "test".into(),
            body: "Do not enable in production.".into(),
            environment: "test".into(),
            evidence: vec![Evidence {
                kind: "test".into(),
                reference: "fixture/cancel".into(),
                result: "passed".into(),
            }],
            target: None,
            trigger: "verified_fix".into(),
            origin: "explicit_user_request".into(),
            applicability: "test only".into(),
            verified_at: "2026-12-28T00:00:00Z".into(),
            version: "0.11".into(),
        };
        let gate = ProposalGeneration::default();
        let old = gate.advance().unwrap();
        let barrier = Barrier::new(2);
        let mut receipt = Receipt::new("capture_propose");
        let next = std::thread::scope(|scope| {
            let worker = scope.spawn(|| {
                propose(&path, &repository, &input, &mut receipt, |transaction| {
                    barrier.wait();
                    barrier.wait();
                    gate.commit(old, transaction)
                })
                .unwrap();
            });
            barrier.wait();
            let next = gate.advance().unwrap();
            barrier.wait();
            worker.join().unwrap();
            next
        });
        assert_eq!(receipt.outcome.as_deref(), Some("cancelled"));
        let reader = snapshot(&path).unwrap().unwrap();
        for table in [
            "candidates",
            "memories",
            "activity_events",
            "mutation_results",
        ] {
            assert_eq!(
                reader
                    .query_row(&format!("SELECT count(*) FROM {table}"), [], |row| row
                        .get::<_, i64>(0))
                    .unwrap(),
                0
            );
        }
        drop(reader);
        gate.propose(old, &path, &repository, &input, &mut receipt)
            .unwrap();
        assert!(receipt.candidate.is_none());
        let mut current_receipt = Receipt::new("capture_propose");
        gate.propose(next, &path, &repository, &input, &mut current_receipt)
            .unwrap();
        assert_eq!(current_receipt.status, Status::Inserted);
    }
}
