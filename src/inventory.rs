use crate::{scope::PlacementId, store};
use anyhow::Result;
use rusqlite::Connection;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PlacementInventory {
    pub placement: String,
    pub count: i64,
    pub recommendable_count: i64,
    pub states: LifecycleCounts,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct LifecycleCounts {
    pub active: i64,
    pub needs_review: i64,
    pub superseded: i64,
    pub invalid: i64,
    pub archived: i64,
}

pub fn placements(connection: &Connection) -> Result<Vec<PlacementInventory>> {
    let state = store::CURRENT_STATE;
    let mut statement = connection.prepare(&format!(
        "WITH current AS (
           SELECT CASE m.placement_kind WHEN 'repository' THEN m.repository_id
                   WHEN 'domain' THEN 'domain:' || m.domain_id WHEN 'universal' THEN 'universal' END AS placement,
                  m.id, {state} AS state FROM memories m
         ), placements AS (
           SELECT placement FROM current WHERE placement LIKE 'repository:%'
           UNION SELECT repository_id FROM repository_domain_attachments
           UNION SELECT 'domain:' || domain_id FROM domains
           UNION SELECT 'universal'
         )
         SELECT p.placement, count(c.id), count(*) FILTER (WHERE c.state='active'),
                count(*) FILTER (WHERE c.state='needs_review'), count(*) FILTER (WHERE c.state='superseded'),
                count(*) FILTER (WHERE c.state='invalid'), count(*) FILTER (WHERE c.state='archived')
           FROM placements p LEFT JOIN current c ON c.placement=p.placement
          GROUP BY p.placement ORDER BY p.placement"
    ))?;
    let rows = statement.query_map([], |row| {
        let active = row.get(2)?;
        Ok(PlacementInventory {
            placement: row.get(0)?,
            count: row.get(1)?,
            recommendable_count: active,
            states: LifecycleCounts {
                active,
                needs_review: row.get(3)?,
                superseded: row.get(4)?,
                invalid: row.get(5)?,
                archived: row.get(6)?,
            },
        })
    })?;
    rows.collect::<rusqlite::Result<Vec<_>>>()
        .map_err(Into::into)
}

pub fn exact(
    connection: &Connection,
    placement: &PlacementId,
) -> Result<Vec<store::InventoryMemory>> {
    if let PlacementId::Domain(domain) = placement {
        anyhow::ensure!(
            store::domains(connection)?.contains(domain),
            "domain {domain} does not exist"
        );
    }
    store::visible_inventory(
        connection,
        &[store::single_visible_source(placement.clone())],
    )
}
