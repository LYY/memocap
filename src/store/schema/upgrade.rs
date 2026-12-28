use super::{
    baseline,
    lex::{self, Token},
    structure, validation,
};
use anyhow::{bail, ensure, Result};
use rusqlite::{Connection, Transaction};

pub(super) fn validate(connection: &Connection) -> Result<()> {
    validation::legacy(connection)?;
    let objects = structure::objects(connection)?;
    for object in &objects {
        ensure!(
            ![
                "memory_revisions",
                "memory_revisions_by_memory",
                "candidates",
                "mutation_results",
                "memory_links",
            ]
            .iter()
            .any(|name| object.name.eq_ignore_ascii_case(name)),
            "schema 2.4 object name is already occupied: {}",
            object.name
        );
        if (object.kind == "table" && object.name == "activity_events")
            || (object.kind == "index" && object.name == "activity_retention")
        {
            continue;
        }
        if object.name.eq_ignore_ascii_case("activity_events_v23") {
            bail!("schema migration table name is already occupied");
        }
        let references_activity = lex::tokens(&object.sql)?.iter().any(|token| match token {
            Token::Word(identifier) | Token::String(identifier) => {
                identifier.eq_ignore_ascii_case("activity_events")
            }
            Token::Symbol(_) => false,
        });
        ensure!(
            !(object.table.eq_ignore_ascii_case("activity_events")
                || references_activity
                || object.kind == "trigger"
                    && object.table.eq_ignore_ascii_case("schema_metadata")),
            "schema 2.3 migration dependency cannot be safely preserved: {}",
            object.name
        );
    }
    Ok(())
}

pub(super) fn apply(transaction: &Transaction<'_>) -> Result<()> {
    transaction.execute_batch(baseline::V24)?;
    transaction.execute_batch(
        "INSERT INTO memory_revisions(
            memory_id,revision,summary,content,kind,tags,topic_key,placement_kind,
            repository_id,domain_id,origin,applicability,evidence,verified_at,state,
            reason,created_at,updated_at,replacement_memory_id,operation_id
        ) SELECT id,1,'',content,kind,tags,topic_key,placement_kind,
            repository_id,domain_id,'legacy_baseline',NULL,NULL,NULL,'active','legacy_baseline',
            created_at,updated_at,NULL,NULL FROM memories;",
    )?;
    Ok(())
}
