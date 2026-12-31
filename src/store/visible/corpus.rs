use anyhow::Result;
use rusqlite::{params, Connection, Params};

use crate::scope::PlacementId;

use super::{
    super::{memory_from_row, placement_parts, Memory},
    query::CURRENT_STATE,
};

pub(in crate::store) struct LexicalCorpus(Connection);

impl LexicalCorpus {
    pub(in crate::store) fn active_at(
        source: &Connection,
        placement: &PlacementId,
        kind: &str,
    ) -> Result<Self> {
        let (placement_kind, repository_id, domain_id) = placement_parts(placement);
        Self::active(
            source,
            "m.placement_kind = ?1 AND m.repository_id IS ?2 AND m.domain_id IS ?3
             AND (?4 = '' OR m.kind = ?4)",
            params![placement_kind, repository_id, domain_id, kind],
        )
    }

    pub(in crate::store) fn active(
        source: &Connection,
        eligible: &str,
        bindings: impl Params,
    ) -> Result<Self> {
        // FTS5's BM25 statistics cover the whole index, not just MATCH results
        // surviving a WHERE clause. Keep the exact corpus on a separate connection,
        // so even a query_only source snapshot is never written to.
        let mut scratch = Connection::open_in_memory()?;
        scratch.execute_batch(
            "PRAGMA temp_store = MEMORY;
             CREATE TABLE memories (
                id INTEGER PRIMARY KEY, content TEXT, kind TEXT, tags TEXT,
                created_at TEXT, updated_at TEXT, scope TEXT, topic_key TEXT,
                placement_kind TEXT, repository_id TEXT, domain_id TEXT
             );
             CREATE VIRTUAL TABLE memories_fts USING fts5(
                content, tags, content='memories', content_rowid='id'
             );",
        )?;
        let transaction = scratch.transaction()?;
        {
            let mut select = source.prepare(&format!(
                "SELECT m.id, m.content, m.kind, m.tags, m.created_at, m.updated_at, m.scope,
                        m.topic_key, m.placement_kind, m.repository_id, m.domain_id
                 FROM memories m WHERE ({eligible}) AND {CURRENT_STATE} = 'active'"
            ))?;
            let mut rows = select.query(bindings)?;
            let mut insert = transaction.prepare(
                "INSERT INTO memories VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)",
            )?;
            while let Some(row) = rows.next()? {
                insert.execute(params![
                    row.get::<_, i64>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)?,
                    row.get::<_, String>(3)?,
                    row.get::<_, String>(4)?,
                    row.get::<_, String>(5)?,
                    row.get::<_, String>(6)?,
                    row.get::<_, String>(7)?,
                    row.get::<_, String>(8)?,
                    row.get::<_, Option<String>>(9)?,
                    row.get::<_, Option<String>>(10)?,
                ])?;
            }
        }
        transaction.execute(
            "INSERT INTO memories_fts(rowid, content, tags) SELECT id, content, tags FROM memories",
            [],
        )?;
        transaction.commit()?;
        Ok(Self(scratch))
    }

    pub(super) fn connection(&self) -> &Connection {
        &self.0
    }

    pub(in crate::store) fn ranked(
        &self,
        query: &str,
        limit: i64,
        preferred_scope: Option<&str>,
    ) -> Result<Vec<Memory>> {
        let mut statement = self.0.prepare(
            "SELECT m.id, m.content, m.kind, m.tags, m.created_at, m.updated_at, m.scope,
                    m.topic_key, m.placement_kind, m.repository_id, m.domain_id
             FROM memories_fts JOIN memories m ON m.id = memories_fts.rowid
             WHERE memories_fts MATCH ?1
             ORDER BY (m.scope IS ?3) DESC, bm25(memories_fts), m.created_at DESC, m.id DESC
             LIMIT ?2",
        )?;
        let rows = statement.query_map(params![query, limit, preferred_scope], memory_from_row)?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }
}
