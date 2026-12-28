use anyhow::{Context, Result};
use rusqlite::{params, Connection};

use crate::{
    revision::LifecycleState,
    scope::{PlacementId, RepositoryId},
};

use super::{sqlite_limit, Memory};

pub(super) mod corpus;
mod discovery;
mod lexical;
mod query;
pub use discovery::recall_discovery;
pub(crate) use query::{listed_memories, listed_memories_page, memory_in_state, CURRENT_STATE};
mod recall;
mod shadow;

pub(crate) use recall::{budget_targeted_memories, budget_targeted_memories_strict};
pub use recall::{
    merge_recalled, recall_targets, recall_visible_with_options, MatchMode, RecallApplicability,
    RecallOptions, RecallTarget, TargetRecall, TargetedMemory,
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VisibleSource {
    placement: PlacementId,
}

impl VisibleSource {
    pub fn placement(&self) -> &PlacementId {
        &self.placement
    }
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct ShadowCause {
    pub source_order: usize,
    pub placement: String,
    pub topic_key: String,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Visibility {
    Visible,
    Shadowed(ShadowCause),
}

impl Visibility {
    fn is_visible(&self) -> bool {
        matches!(self, Self::Visible)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct InventoryMemory {
    pub memory: Memory,
    pub source_order: usize,
    pub visibility: Visibility,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct PlacementCount {
    pub placement: String,
    pub source_order: usize,
    pub addressable_count: i64,
    pub effective_count: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct VisibleStackStatus {
    pub schema_version: String,
    pub placements: Vec<PlacementCount>,
    pub addressable_total: i64,
    pub effective_total: i64,
}

pub fn visible_sources(
    connection: &Connection,
    repository: &RepositoryId,
) -> Result<Vec<VisibleSource>> {
    let domains = super::attached_domains(connection, repository)?;
    let mut sources = Vec::with_capacity(domains.len() + 2);
    sources.push(single_visible_source(PlacementId::Repository(
        repository.clone(),
    )));
    sources.extend(
        domains
            .into_iter()
            .map(PlacementId::Domain)
            .map(single_visible_source),
    );
    sources.push(single_visible_source(PlacementId::Universal));
    Ok(sources)
}

#[must_use]
pub fn single_visible_source(placement: PlacementId) -> VisibleSource {
    VisibleSource { placement }
}

pub fn recall_visible(
    connection: &Connection,
    sources: &[VisibleSource],
    query: &str,
    limit: usize,
    kind: Option<&str>,
    max_chars: Option<usize>,
) -> Result<Vec<InventoryMemory>> {
    recall_visible_with_options(
        connection,
        sources,
        RecallOptions {
            query,
            limit,
            kind,
            max_chars,
            match_mode: MatchMode::All,
        },
    )
}

pub fn list_inventory(
    connection: &Connection,
    sources: &[VisibleSource],
    limit: usize,
) -> Result<Vec<InventoryMemory>> {
    sqlite_limit(limit)?;
    let mut inventory = visible_inventory(connection, sources)?;
    inventory.truncate(limit);
    Ok(inventory)
}

pub fn visible_inventory(
    connection: &Connection,
    sources: &[VisibleSource],
) -> Result<Vec<InventoryMemory>> {
    list_all_inventory(connection, sources)
}

pub fn visible_status(
    connection: &Connection,
    sources: &[VisibleSource],
) -> Result<VisibleStackStatus> {
    let inventory = visible_inventory(connection, sources)?;
    let mut count = connection.prepare(
        "SELECT count(*) FROM memories WHERE placement_kind=?1 AND repository_id IS ?2 AND domain_id IS ?3"
    )?;
    let mut placements = Vec::with_capacity(sources.len());
    for (source_order, source) in sources.iter().enumerate() {
        let (kind, repository, domain) = super::placement_parts(source.placement());
        let addressable_count =
            count.query_row(params![kind, repository, domain], |row| row.get(0))?;
        let effective_count = i64::try_from(
            inventory
                .iter()
                .filter(|entry| entry.source_order == source_order && entry.visibility.is_visible())
                .count(),
        )
        .context("visible stack count exceeds SQLite range")?;
        placements.push(PlacementCount {
            placement: source.placement().to_string(),
            source_order,
            addressable_count,
            effective_count,
        });
    }
    let addressable_total = placements.iter().map(|p| p.addressable_count).sum();
    let effective_total = placements.iter().map(|p| p.effective_count).sum();
    let schema_version = connection.query_row(
        "SELECT major || '.' || minor FROM schema_metadata WHERE singleton = 1",
        [],
        |row| row.get(0),
    )?;
    Ok(VisibleStackStatus {
        schema_version,
        placements,
        addressable_total,
        effective_total,
    })
}

fn recall_inventory(
    connection: &Connection,
    sources: &[VisibleSource],
    options: RecallOptions<'_>,
) -> Result<Vec<InventoryMemory>> {
    let prepared = recall::fts_query(options.query, options.match_mode);
    if prepared.is_empty() {
        return Ok(Vec::new());
    }
    let kind = options
        .kind
        .map(str::trim)
        .filter(|value| !value.is_empty());
    let topics = shadow::shadow_topics(connection, sources)?;
    let mut inventory = Vec::new();
    for (source_order, source) in sources.iter().enumerate() {
        let corpus =
            corpus::LexicalCorpus::active_at(connection, source.placement(), kind.unwrap_or(""))?;
        for memory in corpus.ranked(&prepared, -1, None)? {
            inventory.push(InventoryMemory {
                visibility: shadow::visibility_for(source, &memory.topic_key, &topics),
                memory,
                source_order,
            });
        }
    }
    Ok(inventory)
}

fn list_all_inventory(
    connection: &Connection,
    sources: &[VisibleSource],
) -> Result<Vec<InventoryMemory>> {
    let topics = shadow::shadow_topics(connection, sources)?;
    let mut inventory = Vec::new();
    for (source_order, source) in sources.iter().enumerate() {
        for memory in listed_memories(connection, source.placement(), LifecycleState::Active)? {
            inventory.push(InventoryMemory {
                visibility: shadow::visibility_for(source, &memory.topic_key, &topics),
                memory,
                source_order,
            });
        }
    }
    Ok(inventory)
}

fn take_char_budget(
    memories: Vec<InventoryMemory>,
    max_chars: Option<usize>,
) -> Vec<InventoryMemory> {
    let Some(max_chars) = max_chars else {
        return memories;
    };
    let mut total = 0usize;
    let mut output = Vec::new();
    for memory in memories {
        let length = memory.memory.content.chars().count();
        if !output.is_empty() && total.saturating_add(length) > max_chars {
            break;
        }
        total = total.saturating_add(length);
        output.push(memory);
    }
    output
}
