use super::*;
use std::collections::BTreeSet;

const GAP: &str = "candidate_purge:";

pub(super) fn read(path: &Path, repository: &RepositoryId, from: &str, to: &str) -> Result<Stats> {
    read_snapshot(snapshot(path)?.as_ref(), Some(repository), from, to)
}

pub(crate) fn read_snapshot(
    connection: Option<&Connection>,
    repository: Option<&RepositoryId>,
    from: &str,
    to: &str,
) -> Result<Stats> {
    let from = admission::time(from)?;
    let to = admission::time(to)?;
    ensure!(from < to, "capture statistics require from < to");
    let in_window = |value: &str| -> Result<bool> {
        let time = admission::time(value)?;
        Ok(from <= time && time < to)
    };
    let mut output = Stats {
        from: timestamp(from),
        to: timestamp(to),
        accepted_numerator: 0,
        edited_numerator: 0,
        rejected_numerator: 0,
        reviewed_denominator: 0,
        coverage_numerator: 0,
        coverage_denominator: 0,
        pending: 0,
        retained_only: true,
        trigger_status: "unknown".into(),
        trigger_gap: "no complete population of eligible trigger events".into(),
        review_status: "unknown".into(),
        coverage_status: "unknown".into(),
        deletion_gaps: 0,
        policies: Vec::new(),
        candidates: Vec::new(),
    };
    if let Some(connection) = connection {
        let mut policies = BTreeSet::new();
        for candidate in listings(connection, repository, None)? {
            if !in_window(&candidate.created_at)? {
                continue;
            }
            match candidate.status {
                State::Accepted => output.accepted_numerator += 1,
                State::Edited => output.edited_numerator += 1,
                State::Rejected => output.rejected_numerator += 1,
                State::Pending => output.pending += 1,
            }
            policies.insert(candidate.policy.clone());
            output.candidates.push(candidate);
        }
        output.policies = policies.into_iter().collect();
        output.reviewed_denominator =
            output.accepted_numerator + output.edited_numerator + output.rejected_numerator;
        output.coverage_denominator = output.candidates.len();
        output.coverage_numerator = output.reviewed_denominator;
        if output.reviewed_denominator > 0 {
            output.review_status = "known".into();
        }
        if output.coverage_denominator > 0 {
            output.coverage_status = "known".into();
        }
        let mut statement = connection.prepare(
            "SELECT action,created_at FROM mutation_results WHERE action GLOB 'candidate_purge:*'",
        )?;
        let gaps = statement.query_map([], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
        })?;
        for gap in gaps {
            let (action, created) = gap?;
            let placement = action
                .strip_prefix(GAP)
                .context("invalid capture gap")?
                .parse()?;
            if in_scope(connection, repository, &placement)?
                && (created.is_empty() || in_window(&created)?)
            {
                output.deletion_gaps += 1;
            }
        }
    }
    Ok(output)
}

fn purge_key(source_event: &str) -> OperationId {
    OperationId::from_request_fingerprint(&format!("candidate_purge:{source_event}"))
}

pub(super) fn was_purged(connection: &Connection, source_event: &str) -> Result<bool> {
    Ok(connection.query_row("SELECT EXISTS(SELECT 1 FROM mutation_results WHERE operation_id=?1 AND action GLOB 'candidate_purge:*')", [purge_key(source_event).as_str()], |row| row.get(0))?)
}

pub(crate) fn mark_purged(
    connection: &Connection,
    select: &str,
    memory: i64,
    placement: &PlacementId,
) -> Result<()> {
    let mut statement = connection.prepare(select)?;
    let candidates = statement.query_map([memory], |row| {
        Ok((
            row.get::<_, String>(0)?,
            row.get::<_, String>(1)?,
            row.get::<_, Option<String>>(2)?,
        ))
    })?;
    for candidate in candidates {
        let (source_event, created_at, original_placement) = candidate?;
        let created_at = admission::time(&created_at)
            .map(timestamp)
            .unwrap_or_default();
        let placement = original_placement.unwrap_or_else(|| placement.to_string());
        let key = purge_key(&source_event);
        // Keep only an opaque source-event deduplication marker and the cohort boundary.
        ensure!(connection.execute(
            "INSERT INTO mutation_results(operation_id,request_fingerprint,action,result_code,created_at) VALUES (?1,?1,?2,'committed',?3)",
            params![key.as_str(), format!("{GAP}{placement}"), created_at],
        )? == 1, "candidate purge marker was not recorded");
    }
    Ok(())
}
