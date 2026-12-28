use anyhow::Result;
use rusqlite::{params, Connection};

use super::{corpus::LexicalCorpus, lexical, recall::fts_query, RecallOptions, TargetedMemory};
use crate::discovery::Discovery;

const DISCOVERY_SCOPE: &str = "(?1 IS NULL OR CASE m.placement_kind
    WHEN 'repository' THEN m.repository_id
    WHEN 'domain' THEN 'domain:' || m.domain_id
    WHEN 'universal' THEN 'universal' END IN (SELECT value FROM json_each(?1)))
    AND (?2 = '' OR m.kind = ?2)";

pub fn recall_discovery(
    connection: &Connection,
    discovery: &Discovery,
    options: RecallOptions<'_>,
) -> Result<Vec<TargetedMemory>> {
    let prepared = fts_query(options.query, options.match_mode);
    if prepared.is_empty() {
        return Ok(vec![]);
    }
    let origins = match discovery {
        Discovery::Library => None,
        Discovery::Origins { placements } => Some(serde_json::to_string(placements)?),
    };
    let kind = options.kind.map(str::trim).unwrap_or("");
    let corpus = LexicalCorpus::active(connection, DISCOVERY_SCOPE, params![origins, kind])?;
    let expanded = lexical::expand_query(corpus.connection(), options, prepared)?;
    Ok(corpus
        .ranked(&expanded, -1, None)?
        .into_iter()
        .map(|memory| TargetedMemory {
            memory,
            applicability: vec![],
        })
        .collect())
}
