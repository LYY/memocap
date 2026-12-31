use anyhow::{ensure, Context, Result};
use rusqlite::{params, Connection, OptionalExtension, Transaction, TransactionBehavior};
use serde::{Deserialize, Serialize};

use crate::scope::PlacementId;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ForgetPreview {
    pub digest: String,
    pub revision: i64,
    pub memory_id: i64,
    pub placement: String,
    pub content: String,
    pub revisions: usize,
    pub candidates: usize,
    pub operations: usize,
    pub references: usize,
    pub external_dependencies: usize,
    pub index: String,
    pub backups: String,
}

pub fn preview(connection: &Connection, id: i64, placement: &PlacementId) -> Result<ForgetPreview> {
    if !connection.is_autocommit() {
        return impact(connection, id, placement);
    }
    let transaction = connection.unchecked_transaction()?;
    let impact = impact(&transaction, id, placement)?;
    transaction.commit()?;
    Ok(impact)
}

// Each collection is ordered and contains complete persisted values (not just counts).
const MEMORY: &str = "SELECT json_array(id,content,kind,tags,created_at,updated_at,scope,topic_key,placement_kind,repository_id,domain_id,organized_at) FROM memories WHERE id=?1";
const REVISIONS: &str = "SELECT json_array(revision,summary,content,kind,tags,topic_key,placement_kind,repository_id,domain_id,origin,applicability,evidence,verified_at,state,reason,created_at,updated_at,replacement_memory_id,operation_id) FROM memory_revisions WHERE memory_id=?1 ORDER BY revision";
const PROVENANCE: &str = "SELECT json_array(memory_id,source_memory_id,source_placement_kind,source_repository_id,source_domain_id,action,operation_id,created_at,applicability_note) FROM memory_provenance WHERE memory_id=?1 OR source_memory_id=?1 ORDER BY memory_id";
const LINKS: &str = "SELECT json_array(source_memory_id,relation,target_memory_id) FROM memory_links WHERE source_memory_id=?1 OR target_memory_id=?1 ORDER BY source_memory_id,relation,target_memory_id";
const LEGACY: &str =
    "json_extract(mutation,'$.memory_id')=?1 OR json_extract(result_json,'$.memory_id')=?1";
const CANDIDATES: &str = "target_memory_id=?1 OR result_operation_id IN(SELECT operation_id FROM mutation_results WHERE result_memory_id=?1)";
const ACTIVITY: &str = "operation_id IN(SELECT operation_id FROM mutation_results WHERE result_memory_id=?1) OR EXISTS(SELECT 1 FROM json_tree(event_json) j WHERE j.atom=?1 AND (j.key='memory_id' OR j.path LIKE '%.%_ids'))";

pub(crate) fn impact(
    connection: &Connection,
    id: i64,
    placement: &PlacementId,
) -> Result<ForgetPreview> {
    let current = super::current(connection, id, placement)?;
    let read = |query: &str| -> Result<Vec<String>> {
        let mut stmt = connection.prepare(query)?;
        let values = stmt
            .query_map([id], |row| row.get(0))?
            .collect::<rusqlite::Result<_>>()?;
        Ok(values)
    };
    let memory = read(MEMORY)?;
    let revisions = read(REVISIONS)?;
    let candidates = read(&format!("SELECT json_array(id,source_event,input_fingerprint,policy,trigger,preview_version,suggestion,conditions,target_memory_id,target_revision,target_summary,status,created_at,reviewed_at,result_operation_id) FROM candidates WHERE {CANDIDATES} ORDER BY id"))?;
    let legacy = read(&format!("SELECT json_array(operation_id,repository_id,request_fingerprint,mutation,result_json,created_at) FROM operation_ledger WHERE {LEGACY} ORDER BY operation_id"))?;
    let results = read("SELECT json_array(operation_id,request_fingerprint,result_memory_id,result_revision,action,result_code,created_at) FROM mutation_results WHERE result_memory_id=?1 ORDER BY operation_id")?;
    let links = read(LINKS)?;
    let provenance = read(PROVENANCE)?;
    let events = read(&format!("SELECT json_array(sequence,operation_id,phase,category,started_at_ms,recorded_at,event_json) FROM activity_events WHERE {ACTIVITY} ORDER BY sequence"))?;
    let external_dependencies: i64 = connection.query_row(
        "SELECT (SELECT count(*) FROM memory_links WHERE target_memory_id=?1)
              + (SELECT count(*) FROM memory_provenance WHERE source_memory_id=?1 AND memory_id<>?1)",
        [id], |row| row.get(0),
    )?;
    let digest = super::content_hash(&serde_json::to_string(&(
        "forget-v1",
        id,
        placement.to_string(),
        &memory,
        &revisions,
        &candidates,
        &legacy,
        &results,
        &links,
        &provenance,
        &events,
    ))?);
    Ok(ForgetPreview {
        digest,
        revision: current.revision,
        memory_id: id,
        placement: placement.to_string(),
        content: current.content,
        revisions: revisions.len(),
        candidates: candidates.len(),
        operations: legacy.len() + results.len(),
        references: links.len() + provenance.len() + events.len(),
        external_dependencies: external_dependencies.try_into()?,
        index: "remove from live full-text search".into(),
        backups: "not erased; no media-level erasure".into(),
    })
}

pub fn confirm(
    connection: &Connection,
    id: i64,
    placement: &PlacementId,
    expected_revision: i64,
    digest: &str,
    operation_id: &str,
) -> Result<bool> {
    confirm_authorized(
        connection,
        None,
        id,
        placement,
        expected_revision,
        digest,
        operation_id,
    )
}

pub(crate) fn confirm_authorized(
    connection: &Connection,
    repository: Option<&crate::scope::RepositoryId>,
    id: i64,
    placement: &PlacementId,
    expected_revision: i64,
    digest: &str,
    operation_id: &str,
) -> Result<bool> {
    ensure!(
        id > 0 && expected_revision > 0,
        "positive memory ID and expected revision are required"
    );
    ensure!(
        !operation_id.trim().is_empty() && !crate::credentials::contains(operation_id),
        "invalid operation ID"
    );
    let transaction = Transaction::new_unchecked(connection, TransactionBehavior::Immediate)?;
    if let Some(repository) = repository {
        crate::operation::validate_placement(&transaction, repository, placement)?;
    }
    super::reject_legacy_operation_id(&transaction, operation_id)?;
    let fingerprint = super::content_hash(&serde_json::to_string(&(
        "forget",
        id,
        placement.to_string(),
        expected_revision,
        digest,
    ))?);
    let stored: Option<String> = transaction
        .query_row(
            "SELECT request_fingerprint FROM mutation_results WHERE operation_id=?1",
            [operation_id],
            |row| row.get(0),
        )
        .optional()?;
    if let Some(stored) = stored {
        ensure!(
            stored == fingerprint,
            "operation ID conflict: request fingerprint differs"
        );
        transaction.commit()?;
        return Ok(true);
    }
    let preview = impact(&transaction, id, placement)?;
    ensure!(
        preview.digest == digest && preview.revision == expected_revision,
        "forget preview is stale; request a new preview"
    );
    ensure!(
        preview.external_dependencies == 0,
        "resolve external dependencies before permanent deletion"
    );
    transaction.execute(
        &format!("DELETE FROM activity_events WHERE {ACTIVITY}"),
        [id],
    )?;
    crate::candidate::mark_purged(&transaction, &format!("SELECT source_event,created_at,CASE WHEN json_valid(suggestion) THEN json_extract(suggestion,'$.placement') END FROM candidates WHERE {CANDIDATES}"), id, placement)?;
    transaction.execute(&format!("DELETE FROM candidates WHERE {CANDIDATES}"), [id])?;
    let now = chrono::Utc::now().to_rfc3339();
    transaction.execute(&format!("INSERT INTO mutation_results(operation_id,request_fingerprint,action,result_code,created_at)
        SELECT operation_id,request_fingerprint,'forgotten_transfer','committed',?2 FROM operation_ledger WHERE {LEGACY}
        ON CONFLICT(operation_id) DO NOTHING"), params![id, now])?;
    transaction.execute(
        &format!("DELETE FROM operation_ledger WHERE {LEGACY}"),
        [id],
    )?;
    transaction.execute("UPDATE mutation_results SET result_memory_id=NULL,result_revision=NULL WHERE result_memory_id=?1", [id])?;
    ensure!(
        transaction.execute("DELETE FROM memories WHERE id=?1", [id])? == 1,
        "memory was not deleted"
    );
    ensure!(transaction.execute("INSERT INTO mutation_results(operation_id,request_fingerprint,action,result_code,created_at) VALUES (?1,?2,?3,'committed',?4)", params![operation_id, fingerprint, format!("forget:{id}:{placement}"), now])? == 1, "forget result was not recorded");
    transaction.commit().context("commit permanent deletion")?;
    Ok(false)
}

pub(crate) fn next_memory_id(connection: &Connection) -> Result<i64> {
    let highest: i64 = connection.query_row("SELECT MAX(COALESCE((SELECT MAX(id) FROM memories),0),COALESCE((SELECT MAX(CAST(substr(action,8,instr(substr(action,8),':')-1) AS INTEGER)) FROM mutation_results WHERE action LIKE 'forget:%'),0))", [], |row| row.get(0))?;
    highest.checked_add(1).context("memory ID exhausted")
}
