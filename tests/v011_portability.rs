use std::collections::{BTreeMap, BTreeSet};

use memocap::{
    revision::{self, RevisionRequest},
    scope::PlacementId,
    store::{self, RememberOptions},
};
use rusqlite::{params, Connection, OptionalExtension};

const UNIVERSAL: PlacementId = PlacementId::Universal;

#[derive(Clone, Debug, PartialEq, Eq)]
struct SourceItem {
    source_key: &'static str,
    logical_id: &'static str,
    content: &'static str,
    kind: &'static str,
    tags: &'static str,
    applicability: Option<&'static str>,
    evidence: Option<&'static str>,
    relation: Option<(&'static str, &'static str)>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Bundle {
    format_version: u32,
    source_version: &'static str,
    items: Vec<SourceItem>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct ImportedItem {
    source_key: String,
    logical_id: String,
    content: String,
    kind: String,
    tags: String,
    applicability: Option<String>,
    evidence: Option<String>,
    relation: Option<(String, String)>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum PreviewKind {
    New,
    Existing,
    Conflict,
    Skip(&'static str),
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct PreviewRow {
    source_key: String,
    fingerprint: String,
    kind: PreviewKind,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct BatchLedger {
    batch_id: &'static str,
    bundle_version: u32,
    source_version: &'static str,
    entries: BTreeMap<String, LedgerEntry>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct LedgerEntry {
    logical_id: String,
    memory_id: i64,
    revision: i64,
    fingerprint: String,
    content: String,
    operation_id: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct LogicalIdMap {
    by_logical_id: BTreeMap<String, i64>,
}

type MemorySnapshotRow = (
    i64,
    String,
    String,
    String,
    String,
    String,
    String,
    Option<String>,
    Option<String>,
);

type RevisionSnapshotRow = (
    i64,
    i64,
    String,
    String,
    String,
    String,
    String,
    Option<String>,
    Option<String>,
    String,
    Option<i64>,
);

#[derive(Clone, Debug, PartialEq, Eq)]
struct LogicalSnapshot {
    memories: Vec<MemorySnapshotRow>,
    revisions: Vec<RevisionSnapshotRow>,
    links: Vec<(i64, String, i64)>,
}

impl LogicalIdMap {
    fn insert(&mut self, logical_id: &str, memory_id: i64) {
        assert!(self
            .by_logical_id
            .insert(logical_id.to_owned(), memory_id)
            .is_none());
    }

    fn get(&self, logical_id: &str) -> Option<i64> {
        self.by_logical_id.get(logical_id).copied()
    }
}

fn source_bundle() -> Bundle {
    Bundle {
        format_version: 1,
        source_version: "synthetic-source-2026-12-28",
        items: vec![
            SourceItem {
                source_key: "pref/editor",
                logical_id: "logical-pref-editor",
                content: "Use explicit Rust tests for portability rehearsals.",
                kind: "preference",
                tags: "portable,testing",
                applicability: Some("universal; applies to local test work"),
                evidence: Some("synthetic-source:pref/editor"),
                relation: None,
            },
            SourceItem {
                source_key: "knowledge/revision",
                logical_id: "logical-revision",
                content: "A revision must preserve the memory ID and record evidence.",
                kind: "knowledge",
                tags: "portable,revision",
                applicability: Some("schema=2.4"),
                evidence: Some("synthetic-source:knowledge/revision"),
                relation: Some(("references", "logical-pref-editor")),
            },
            SourceItem {
                source_key: "progress/task",
                logical_id: "logical-progress",
                content: "Task 5 portability rehearsal is independently reviewable.",
                kind: "progress",
                tags: "portable,task",
                applicability: None,
                evidence: Some("synthetic-source:progress/task"),
                relation: Some(("task_association", "logical-revision")),
            },
            SourceItem {
                source_key: "secret/key",
                logical_id: "logical-secret",
                content: "api_key = sk-live-synthetic-secret",
                kind: "note",
                tags: "secret",
                applicability: None,
                evidence: Some("synthetic-source:secret/key"),
                relation: None,
            },
            SourceItem {
                source_key: "telemetry/event",
                logical_id: "logical-telemetry",
                content: "telemetry event payload from the old host",
                kind: "telemetry",
                tags: "host-event",
                applicability: None,
                evidence: Some("synthetic-source:telemetry/event"),
                relation: None,
            },
            SourceItem {
                source_key: "path/absolute",
                logical_id: "logical-path",
                content: "/Users/alice/private/project/memory.db",
                kind: "context",
                tags: "path",
                applicability: None,
                evidence: Some("synthetic-source:path/absolute"),
                relation: None,
            },
            SourceItem {
                source_key: "session/raw",
                logical_id: "logical-session",
                content: "raw session transcript: user said keep this private",
                kind: "session",
                tags: "raw-session",
                applicability: None,
                evidence: Some("synthetic-source:session/raw"),
                relation: None,
            },
            SourceItem {
                source_key: "host/config",
                logical_id: "logical-host-config",
                content: "host configuration: model=internal-secret",
                kind: "host-config",
                tags: "host",
                applicability: None,
                evidence: Some("synthetic-source:host/config"),
                relation: None,
            },
        ],
    }
}

fn isolated_store() -> (tempfile::TempDir, Connection) {
    let directory = tempfile::tempdir().expect("synthetic store directory");
    let connection = store::open(&directory.path().join("memory.db")).expect("open store");
    (directory, connection)
}

fn fingerprint(item: &ImportedItem) -> String {
    format!(
        "{}|{}|{}|{}|{}",
        item.content,
        item.kind,
        item.tags,
        item.applicability.as_deref().unwrap_or(""),
        item.evidence.as_deref().unwrap_or("")
    )
}

fn synthetic_item(item: &SourceItem) -> ImportedItem {
    ImportedItem {
        source_key: item.source_key.to_owned(),
        logical_id: item.logical_id.to_owned(),
        content: item.content.to_owned(),
        kind: item.kind.to_owned(),
        tags: item.tags.to_owned(),
        applicability: item.applicability.map(str::to_owned),
        evidence: item.evidence.map(str::to_owned),
        relation: item
            .relation
            .map(|(relation, target)| (relation.to_owned(), target.to_owned())),
    }
}

fn is_secret(value: &str) -> bool {
    value.contains("api_key") || value.contains("sk-live") || value.contains("internal-secret")
}

fn is_excluded(item: &ImportedItem) -> Option<&'static str> {
    if is_secret(&item.content) || is_secret(&item.tags) || item.kind == "host-config" {
        return Some("sensitive");
    }
    if item.kind == "telemetry" {
        return Some("telemetry");
    }
    if item.content.starts_with('/') {
        return Some("absolute_path");
    }
    if item.kind == "session" {
        return Some("raw_session");
    }
    None
}

fn accepted_items(bundle: &Bundle) -> Vec<ImportedItem> {
    bundle
        .items
        .iter()
        .map(synthetic_item)
        .filter(|item| is_excluded(item).is_none())
        .collect()
}

fn preview(connection: &Connection, bundle: &Bundle) -> Vec<PreviewRow> {
    let mut seen_keys = BTreeSet::new();
    let mut seen_fingerprints = BTreeSet::new();
    let mut rows = Vec::new();
    for item in bundle.items.iter().map(synthetic_item) {
        let kind = if let Some(reason) = is_excluded(&item) {
            PreviewKind::Skip(reason)
        } else if !seen_keys.insert(item.source_key.clone()) {
            PreviewKind::Skip("duplicate_source_key")
        } else if !seen_fingerprints.insert(fingerprint(&item)) {
            PreviewKind::Skip("duplicate_content")
        } else {
            let existing: Option<(String, String, Option<String>, Option<String>)> = connection
                .query_row(
                    "SELECT m.content, m.tags, r.applicability, r.evidence
                     FROM memories AS m
                     JOIN memory_revisions AS r ON r.memory_id=m.id
                     WHERE m.topic_key=?1 AND r.revision=(
                         SELECT MAX(revision) FROM memory_revisions WHERE memory_id=m.id
                     )",
                    [&item.source_key],
                    |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
                )
                .optional()
                .expect("preview lookup");
            match existing {
                None => PreviewKind::New,
                Some((content, tags, applicability, evidence))
                    if content == item.content
                        && tags == item.tags
                        && applicability == item.applicability
                        && evidence == item.evidence =>
                {
                    PreviewKind::Existing
                }
                Some(_) => PreviewKind::Conflict,
            }
        };
        let fingerprint = match kind {
            PreviewKind::Skip(reason) if is_excluded(&item).is_some() => {
                format!("filtered:{}:{reason}", item.source_key)
            }
            _ => fingerprint(&item),
        };
        rows.push(PreviewRow {
            source_key: item.source_key,
            fingerprint,
            kind,
        });
    }
    rows
}

fn memory_id_for_source(connection: &Connection, source_key: &str) -> Option<i64> {
    connection
        .query_row(
            "SELECT id FROM memories WHERE topic_key=?1",
            [source_key],
            |row| row.get(0),
        )
        .optional()
        .expect("find imported source key")
}

fn validate_references(bundle: &Bundle, rows: &[PreviewRow]) -> Result<(), String> {
    let mut available = BTreeSet::new();
    for (source, row) in bundle.items.iter().zip(rows) {
        if !matches!(row.kind, PreviewKind::Skip(_)) {
            available.insert(source.logical_id);
        }
    }
    for (source, row) in bundle.items.iter().zip(rows) {
        if matches!(row.kind, PreviewKind::Skip(_)) {
            continue;
        }
        if let Some((relation, target)) = source.relation {
            if !available.contains(target)
                || (relation == "supersedes_to" && target == source.logical_id)
            {
                return Err(format!(
                    "cannot confirm {relation} from {} to unavailable logical ID {target}",
                    source.logical_id
                ));
            }
        }
    }
    Ok(())
}

fn record_bundle_conditions(
    connection: &Connection,
    memory_id: i64,
    item: &ImportedItem,
) -> Result<(), String> {
    let changed = connection
        .execute(
            "UPDATE memory_revisions
             SET applicability=?1, evidence=?2
             WHERE memory_id=?3 AND revision=1",
            params![item.applicability, item.evidence, memory_id],
        )
        .map_err(|error| error.to_string())?;
    if changed != 1 {
        return Err(format!(
            "bundle conditions did not update memory {memory_id}"
        ));
    }
    Ok(())
}

fn confirm_import(
    connection: &Connection,
    bundle: &Bundle,
    batch_id: &'static str,
) -> Result<(BatchLedger, LogicalIdMap), String> {
    let rows = preview(connection, bundle);
    validate_references(bundle, &rows)?;
    let supersessions: Vec<_> = bundle
        .items
        .iter()
        .zip(&rows)
        .filter_map(|(item, row)| match (item.relation, &row.kind) {
            (Some(("supersedes_to", target)), PreviewKind::New) => Some((item.logical_id, target)),
            _ => None,
        })
        .collect();
    if rows
        .iter()
        .any(|row| matches!(row.kind, PreviewKind::Conflict))
    {
        return Err("source or destination changed after preview".to_owned());
    }
    let transaction =
        rusqlite::Transaction::new_unchecked(connection, rusqlite::TransactionBehavior::Immediate)
            .map_err(|error| error.to_string())?;
    let mut ledger = BatchLedger {
        batch_id,
        bundle_version: bundle.format_version,
        source_version: bundle.source_version,
        entries: BTreeMap::new(),
    };
    let mut mapping = LogicalIdMap {
        by_logical_id: BTreeMap::new(),
    };
    for (source, row) in bundle.items.iter().zip(rows) {
        let item = synthetic_item(source);
        if matches!(row.kind, PreviewKind::Skip(_)) {
            continue;
        }
        let id = match row.kind {
            PreviewKind::New => {
                let id = store::remember_at(
                    &transaction,
                    &UNIVERSAL,
                    &item.content,
                    &item.kind,
                    &item.tags,
                    RememberOptions {
                        topic_key: Some(&item.source_key),
                        force: true,
                        overwrite_id: None,
                    },
                )
                .map_err(|error| error.to_string())?;
                record_bundle_conditions(&transaction, id, &item)?;
                id
            }
            PreviewKind::Existing => memory_id_for_source(&transaction, &item.source_key)
                .ok_or_else(|| format!("existing source key disappeared: {}", item.source_key))?,
            PreviewKind::Conflict | PreviewKind::Skip(_) => unreachable!(),
        };
        let operation_id = format!(
            "portability-{batch_id}-{}",
            item.source_key.replace('/', "-")
        );
        let item_fingerprint = fingerprint(&item);
        let memory = store::memory_by_id(&transaction, id)
            .map_err(|error| error.to_string())?
            .ok_or_else(|| format!("confirmed memory disappeared: {id}"))?;
        assert_eq!(memory.id, id);
        assert_eq!(memory.topic_key, item.source_key);
        mapping.insert(&item.logical_id, id);
        if matches!(row.kind, PreviewKind::New) {
            ledger.entries.insert(
                item.source_key.clone(),
                LedgerEntry {
                    logical_id: item.logical_id.clone(),
                    memory_id: id,
                    revision: 1,
                    fingerprint: item_fingerprint,
                    content: item.content,
                    operation_id,
                },
            );
        }
    }
    for source in bundle.items.iter().filter(|source| {
        source
            .relation
            .is_some_and(|(relation, _)| relation != "supersedes_to")
            && mapping.get(source.logical_id).is_some()
    }) {
        let (relation, target) = source.relation.expect("relation checked above");
        let source_id = mapping
            .get(source.logical_id)
            .ok_or_else(|| format!("source mapping missing: {}", source.logical_id))?;
        let target_id = mapping
            .get(target)
            .ok_or_else(|| format!("target mapping missing: {target}"))?;
        transaction
            .execute(
                "INSERT OR IGNORE INTO memory_links(source_memory_id,relation,target_memory_id)
                 VALUES (?1,?2,?3)",
                params![source_id, relation, target_id],
            )
            .map_err(|error| error.to_string())?;
    }
    transaction.commit().map_err(|error| error.to_string())?;
    for (source, target) in supersessions {
        let mut request = RevisionRequest::supersede(
            mapping.get(source).expect("validated source"),
            UNIVERSAL,
            1,
            &format!("portability-{batch_id}-replace-{source}"),
            mapping.get(target).expect("validated target"),
        );
        request.target_revision = Some(1);
        revision::revise(connection, &request).map_err(|error| error.to_string())?;
    }
    Ok((ledger, mapping))
}

fn import_confirmed(
    connection: &Connection,
    bundle: &Bundle,
    batch_id: &'static str,
) -> (BatchLedger, LogicalIdMap) {
    confirm_import(connection, bundle, batch_id).expect("confirmed import")
}

fn rows_in(connection: &Connection, table: &str) -> i64 {
    connection
        .query_row(&format!("SELECT count(*) FROM {table}"), [], |row| {
            row.get(0)
        })
        .expect("count rows")
}

fn logical_snapshot(connection: &Connection) -> LogicalSnapshot {
    let memories = connection
        .prepare(
            "SELECT id,content,kind,tags,scope,topic_key,placement_kind,
                    repository_id,domain_id
             FROM memories ORDER BY id",
        )
        .expect("prepare logical memory snapshot")
        .query_map([], |row| {
            Ok((
                row.get(0)?,
                row.get(1)?,
                row.get(2)?,
                row.get(3)?,
                row.get(4)?,
                row.get(5)?,
                row.get(6)?,
                row.get(7)?,
                row.get(8)?,
            ))
        })
        .expect("query logical memory snapshot")
        .collect::<rusqlite::Result<_>>()
        .expect("collect logical memory snapshot");
    let revisions = connection
        .prepare(
            "SELECT memory_id,revision,content,kind,tags,topic_key,origin,
                    applicability,evidence,state,replacement_memory_id
             FROM memory_revisions ORDER BY memory_id,revision",
        )
        .expect("prepare logical revision snapshot")
        .query_map([], |row| {
            Ok((
                row.get(0)?,
                row.get(1)?,
                row.get(2)?,
                row.get(3)?,
                row.get(4)?,
                row.get(5)?,
                row.get(6)?,
                row.get(7)?,
                row.get(8)?,
                row.get(9)?,
                row.get(10)?,
            ))
        })
        .expect("query logical revision snapshot")
        .collect::<rusqlite::Result<_>>()
        .expect("collect logical revision snapshot");
    let links = connection
        .prepare(
            "SELECT source_memory_id,relation,target_memory_id
             FROM memory_links ORDER BY source_memory_id,relation,target_memory_id",
        )
        .expect("prepare logical link snapshot")
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))
        .expect("query logical link snapshot")
        .collect::<rusqlite::Result<_>>()
        .expect("collect logical link snapshot");
    LogicalSnapshot {
        memories,
        revisions,
        links,
    }
}

fn assert_bundle_readback(directory: &tempfile::TempDir, bundle: &Bundle, mapping: &LogicalIdMap) {
    let readonly = store::open_readonly(&directory.path().join("memory.db"))
        .expect("open imported store read-only");
    for item in accepted_items(bundle) {
        let id = mapping
            .get(&item.logical_id)
            .expect("logical ID was remapped");
        let memory = store::memory_by_id(&readonly, id)
            .expect("read imported memory from read-only connection")
            .expect("imported memory exists in read-only connection");
        assert_eq!(memory.id, id);
        assert_eq!(memory.content, item.content);
        assert_eq!(memory.kind, item.kind);
        assert_eq!(memory.tags, item.tags);
        assert_eq!(memory.topic_key, item.source_key);
        assert_eq!(memory.placement, UNIVERSAL.to_string());

        let current = revision::current(&readonly, id, &UNIVERSAL)
            .expect("read imported current revision from read-only connection");
        assert_eq!(current.revision, 1);
        assert_eq!(current.content, item.content);
        assert_eq!(current.applicability, item.applicability);
        assert_eq!(current.evidence, item.evidence);
    }
}

#[test]
fn portability_preview_filters_sensitive_data_and_does_not_write() {
    let (_directory, connection) = isolated_store();
    let before_memories = rows_in(&connection, "memories");
    let before_revisions = rows_in(&connection, "memory_revisions");
    let bundle = source_bundle();

    let rows = preview(&connection, &bundle);

    assert_eq!(rows.len(), 8);
    assert_eq!(
        rows.iter()
            .filter(|row| matches!(row.kind, PreviewKind::New))
            .count(),
        3
    );
    assert_eq!(
        rows.iter()
            .filter(|row| matches!(row.kind, PreviewKind::Skip(_)))
            .count(),
        5
    );
    assert!(rows
        .iter()
        .any(|row| matches!(row.kind, PreviewKind::Skip("sensitive"))));
    assert!(rows
        .iter()
        .any(|row| matches!(row.kind, PreviewKind::Skip("telemetry"))));
    assert!(rows
        .iter()
        .any(|row| matches!(row.kind, PreviewKind::Skip("absolute_path"))));
    assert!(rows
        .iter()
        .any(|row| matches!(row.kind, PreviewKind::Skip("raw_session"))));
    assert_eq!(rows_in(&connection, "memories"), before_memories);
    assert_eq!(rows_in(&connection, "memory_revisions"), before_revisions);
    assert!(!rows.iter().any(|row| row.fingerprint.contains("sk-live")));
    assert!(!rows
        .iter()
        .any(|row| row.fingerprint.contains("/Users/alice")));
}

#[test]
fn portability_import_is_versioned_deduplicated_and_replays_as_zero_delta() {
    let (directory, connection) = isolated_store();
    let bundle = source_bundle();
    let (ledger, mapping) = import_confirmed(&connection, &bundle, "batch-a");

    assert_eq!(ledger.batch_id, "batch-a");
    assert_eq!(ledger.bundle_version, 1);
    assert_eq!(ledger.source_version, bundle.source_version);
    assert_eq!(ledger.entries.len(), 3);
    assert_eq!(mapping.by_logical_id.len(), 3);
    assert_eq!(rows_in(&connection, "memories"), 3);
    assert_eq!(rows_in(&connection, "memory_revisions"), 3);
    assert_bundle_readback(&directory, &bundle, &mapping);

    let before_replay = logical_snapshot(&connection);
    let (replay_ledger, replay_mapping) = import_confirmed(&connection, &bundle, "batch-a");
    assert!(replay_ledger.entries.is_empty());
    assert_eq!(replay_mapping, mapping);
    assert_eq!(logical_snapshot(&connection), before_replay);

    let replay = preview(&connection, &bundle);
    assert_eq!(
        replay
            .iter()
            .filter(|row| matches!(row.kind, PreviewKind::Existing))
            .count(),
        3
    );
    assert_eq!(
        replay
            .iter()
            .filter(|row| matches!(row.kind, PreviewKind::New))
            .count(),
        0
    );
    assert_eq!(rows_in(&connection, "memories"), 3);
    assert_eq!(rows_in(&connection, "memory_revisions"), 3);
}

#[test]
fn portability_changed_source_and_edited_destination_are_conflicts() {
    let (_directory, connection) = isolated_store();
    let bundle = source_bundle();
    let (ledger, _) = import_confirmed(&connection, &bundle, "batch-conflict");
    let entry = ledger.entries.get("pref/editor").expect("ledger entry");

    let mut changed = source_bundle();
    changed.items[0].content = "Changed at the source; never overwrite an import.";
    let changed_rows = preview(&connection, &changed);
    assert!(changed_rows.iter().any(|row| {
        row.source_key == "pref/editor" && matches!(row.kind, PreviewKind::Conflict)
    }));
    assert_eq!(
        store::memory_by_id(&connection, entry.memory_id)
            .expect("read unchanged import")
            .expect("import remains")
            .content,
        entry.content
    );

    revision::revise(
        &connection,
        &RevisionRequest::edit(
            entry.memory_id,
            UNIVERSAL,
            1,
            "portability-edit-pref",
            "Edited after import; rollback must not overwrite this.",
        ),
    )
    .expect("edit imported memory");
    assert!(revision::current(&connection, entry.memory_id, &UNIVERSAL)
        .expect("read edited import")
        .content
        .starts_with("Edited after import"));
    assert_eq!(rows_in(&connection, "memory_revisions"), 4);

    let before_confirm = logical_snapshot(&connection);
    assert!(confirm_import(&connection, &changed, "batch-conflict").is_err());
    assert_eq!(logical_snapshot(&connection), before_confirm);

    let mut edited_bundle = source_bundle();
    edited_bundle.items[0].content = "Edited destination no longer matches source.";
    assert!(confirm_import(&connection, &edited_bundle, "batch-edited").is_err());
    assert_eq!(logical_snapshot(&connection), before_confirm);
}

#[test]
fn portability_rejects_dangling_and_filtered_references_before_any_write() {
    let (_directory, connection) = isolated_store();
    let mut dangling = source_bundle();
    dangling.items[1].relation = Some(("references", "missing-logical-id"));
    let before_dangling = logical_snapshot(&connection);
    let error =
        confirm_import(&connection, &dangling, "batch-dangling").expect_err("dangling link");
    assert!(error.contains("missing-logical-id"));
    assert_eq!(logical_snapshot(&connection), before_dangling);

    let mut filtered = source_bundle();
    filtered.items[1].relation = Some(("references", "logical-secret"));
    let before_filtered = logical_snapshot(&connection);
    let error =
        confirm_import(&connection, &filtered, "batch-filtered").expect_err("filtered link");
    assert!(error.contains("logical-secret"));
    assert_eq!(logical_snapshot(&connection), before_filtered);
    assert_eq!(rows_in(&connection, "memory_links"), 0);
}

#[test]
fn portability_supersede_uses_production_revision_and_preserves_task_link() {
    let (directory, connection) = isolated_store();
    let mut bundle = source_bundle();
    bundle.items[1].relation = Some(("supersedes_to", "logical-pref-editor"));
    let (_, mapping) = import_confirmed(&connection, &bundle, "batch-supersede");
    let old_id = mapping
        .get("logical-revision")
        .expect("old revision memory");
    let task_id = mapping.get("logical-progress").expect("task memory");
    let replacement_id = mapping
        .get("logical-pref-editor")
        .expect("replacement memory");
    let before_replay = logical_snapshot(&connection);
    let (replay, replay_mapping) = import_confirmed(&connection, &bundle, "batch-supersede");
    assert!(replay.entries.is_empty());
    assert_eq!(replay_mapping, mapping);
    assert_eq!(logical_snapshot(&connection), before_replay);
    let connection = store::open_readonly(&directory.path().join("memory.db"))
        .expect("read destination independently");

    let old = revision::current(&connection, old_id, &UNIVERSAL).expect("read superseded source");
    assert_eq!(old.state, "superseded");
    assert_eq!(old.replacement, Some(replacement_id));
    assert_eq!(
        connection
            .query_row(
                "SELECT relation FROM memory_links
                 WHERE source_memory_id=?1 AND target_memory_id=?2",
                params![old_id, replacement_id],
                |row| row.get::<_, String>(0),
            )
            .expect("read supersede link"),
        "supersedes_to"
    );
    assert_eq!(
        connection
            .query_row(
                "SELECT target_memory_id FROM memory_links
                 WHERE source_memory_id=?1 AND relation='task_association'",
                [task_id],
                |row| row.get::<_, i64>(0),
            )
            .expect("read task association"),
        old_id
    );
}

#[test]
fn portability_rollback_archives_only_unchanged_additions_and_records_conflicts() {
    let (_directory, connection) = isolated_store();
    let bundle = source_bundle();
    let (ledger, _) = import_confirmed(&connection, &bundle, "batch-rollback");
    let edited = ledger.entries.get("pref/editor").expect("edited entry");
    revision::revise(
        &connection,
        &RevisionRequest::edit(
            edited.memory_id,
            UNIVERSAL,
            1,
            "portability-edit-before-rollback",
            "edited after import",
        ),
    )
    .expect("edit before rollback");

    let mut archived = Vec::new();
    let mut conflicts = Vec::new();
    for entry in ledger.entries.values() {
        let current =
            revision::current(&connection, entry.memory_id, &UNIVERSAL).expect("rollback read");
        if current.revision == entry.revision && current.content == entry.content {
            revision::revise(
                &connection,
                &RevisionRequest::archive(
                    entry.memory_id,
                    UNIVERSAL,
                    entry.revision,
                    &entry.operation_id,
                ),
            )
            .expect("archive unchanged import");
            archived.push(entry.logical_id.clone());
        } else {
            conflicts.push(entry.logical_id.clone());
        }
    }

    assert_eq!(archived.len(), 2);
    assert_eq!(conflicts, vec!["logical-pref-editor"]);
    assert_eq!(
        revision::current(
            &connection,
            ledger.entries["knowledge/revision"].memory_id,
            &UNIVERSAL
        )
        .expect("archived current")
        .state,
        "archived"
    );
    assert_eq!(
        revision::current(&connection, edited.memory_id, &UNIVERSAL)
            .expect("edited current")
            .content,
        "edited after import"
    );
}

#[test]
fn portability_empty_destination_remaps_ids_and_rebuilds_only_valid_links() {
    let (_source_directory, source) = isolated_store();
    let bundle = source_bundle();
    store::remember_at(
        &source,
        &UNIVERSAL,
        "unrelated source memory shifts logical IDs",
        "fixture",
        "synthetic",
        RememberOptions {
            topic_key: Some("fixture/source-seed"),
            force: true,
            overwrite_id: None,
        },
    )
    .expect("seed source ID allocation");
    let (source_ledger, source_map) = import_confirmed(&source, &bundle, "batch-source");
    assert_ne!(source_map.get("logical-pref-editor"), Some(1));

    let (_destination_directory, destination) = isolated_store();
    let (destination_ledger, destination_map) =
        import_confirmed(&destination, &bundle, "batch-destination");
    assert_eq!(destination_ledger.entries.len(), 3);
    assert_eq!(destination_map.by_logical_id.len(), 3);
    assert_eq!(rows_in(&destination, "memories"), 3);

    let revision_id = destination_map
        .get("logical-revision")
        .expect("mapped revision");
    let preference_id = destination_map
        .get("logical-pref-editor")
        .expect("mapped preference");
    let progress_id = destination_map
        .get("logical-progress")
        .expect("mapped progress");
    assert_eq!(
        destination_map.by_logical_id["logical-revision"],
        revision_id
    );
    assert_eq!(
        destination_map.by_logical_id["logical-pref-editor"],
        preference_id
    );
    assert_eq!(
        destination_map.by_logical_id["logical-progress"],
        progress_id
    );
    assert!(destination_map.by_logical_id.values().all(|id| *id > 0));
    assert_ne!(
        source_ledger.entries["knowledge/revision"].memory_id, revision_id,
        "the destination intentionally uses a distinct ID allocation"
    );

    assert_eq!(rows_in(&destination, "memory_links"), 2);
    let links: Vec<(i64, String, i64)> = destination
        .prepare("SELECT source_memory_id, relation, target_memory_id FROM memory_links")
        .expect("prepare links")
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))
        .expect("read links")
        .collect::<rusqlite::Result<_>>()
        .expect("collect links");
    assert_eq!(
        links,
        vec![
            (revision_id, "references".to_owned(), preference_id),
            (progress_id, "task_association".to_owned(), revision_id),
        ]
    );

    let dangling = ("logical-progress", "references", "missing-logical-id");
    assert!(destination_map.get(dangling.2).is_none());
    assert!(destination
        .execute(
            "INSERT INTO memory_links(source_memory_id,relation,target_memory_id) VALUES (?1,?2,?3)",
            params![progress_id, dangling.1, 999_999_i64],
        )
        .is_err());
}

#[test]
fn portability_repository_remap_requires_explicit_approval() {
    let source_directory = tempfile::tempdir().expect("source repository fixture directory");
    let source_path = source_directory.path().join("source-repository.db");
    let source = store::open(&source_path).expect("open source repository fixture");
    let destination_directory =
        tempfile::tempdir().expect("destination repository fixture directory");
    let destination_path = destination_directory
        .path()
        .join("destination-repository.db");
    let destination = store::open(&destination_path).expect("open destination repository fixture");
    let source_placement =
        "repository:aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"
            .parse::<PlacementId>()
            .expect("source repository placement");
    let destination_placement =
        "repository:bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb"
            .parse::<PlacementId>()
            .expect("destination repository placement");

    let source_id = store::remember_at(
        &source,
        &source_placement,
        "repository-scoped memory from the synthetic source",
        "knowledge",
        "portable",
        RememberOptions {
            topic_key: Some("repository/source-item"),
            force: true,
            overwrite_id: None,
        },
    )
    .expect("write source repository fixture");

    let remap = |connection: &Connection,
                 source_placement: &PlacementId,
                 destination_placement: &PlacementId,
                 approval: Option<(&PlacementId, &PlacementId)>|
     -> Result<i64, String> {
        if approval != Some((source_placement, destination_placement)) {
            return Err("repository remap requires explicit source-to-destination approval".into());
        }
        store::remember_at(
            connection,
            destination_placement,
            "repository-scoped memory from the synthetic source",
            "knowledge",
            "portable",
            RememberOptions {
                topic_key: Some("repository/source-item"),
                force: true,
                overwrite_id: None,
            },
        )
        .map_err(|error| error.to_string())
    };

    let unapproved = remap(
        &destination,
        &source_placement,
        &destination_placement,
        None,
    );
    assert!(
        unapproved.is_err(),
        "unapproved repository remap must refuse"
    );
    assert_eq!(rows_in(&destination, "memories"), 0);
    assert_eq!(rows_in(&destination, "memory_revisions"), 0);

    let imported_id = remap(
        &destination,
        &source_placement,
        &destination_placement,
        Some((&source_placement, &destination_placement)),
    )
    .expect("approved repository remap");
    assert_eq!(imported_id, 1);

    let destination_readonly =
        store::open_readonly(&destination_path).expect("open destination read-only connection");
    let imported = store::memory_by_id(&destination_readonly, imported_id)
        .expect("read approved remap from read-only connection")
        .expect("approved memory exists");
    assert_eq!(imported.placement, destination_placement.to_string());
    assert_eq!(
        imported.content,
        "repository-scoped memory from the synthetic source"
    );
    assert_eq!(
        revision::current(&destination_readonly, imported_id, &destination_placement)
            .expect("destination placement is readable")
            .content,
        imported.content
    );
    assert!(
        revision::current(&destination_readonly, imported_id, &source_placement).is_err(),
        "source placement must not be readable in the destination store"
    );
    assert!(store::memory_by_id(&source, source_id)
        .expect("read source fixture")
        .is_some());
}

#[test]
fn portability_duplicate_source_key_and_content_fingerprint_are_skipped() {
    let (_directory, connection) = isolated_store();
    let mut bundle = source_bundle();
    bundle.items.push(bundle.items[0].clone());
    bundle.items.push(SourceItem {
        source_key: "pref/editor-copy",
        logical_id: "logical-pref-editor-copy",
        content: "Use explicit Rust tests for portability rehearsals.",
        kind: "preference",
        tags: "portable,testing",
        applicability: Some("universal; applies to local test work"),
        evidence: Some("synthetic-source:pref/editor"),
        relation: None,
    });

    let rows = preview(&connection, &bundle);
    assert!(rows
        .iter()
        .any(|row| row.source_key == "pref/editor" && matches!(row.kind, PreviewKind::New)));
    assert!(rows.iter().any(|row| {
        row.source_key == "pref/editor"
            && matches!(row.kind, PreviewKind::Skip("duplicate_source_key"))
    }));
    assert!(rows.iter().any(|row| {
        row.source_key == "pref/editor-copy"
            && matches!(row.kind, PreviewKind::Skip("duplicate_content"))
    }));
}
