//! Read-side activity workbench and explicitly confirmed activity cleanup.

mod metrics;
use super::{
    decode_redacted, ActivityDetail, ActivityError, ActivityEvent, ActivityStore, Result,
    StoredActivity,
};
use chrono::{DateTime, Utc};
pub use metrics::{Aggregate, MetricValue};
use metrics::{Membership, Metric, Observation};
use rusqlite::{params, Connection, TransactionBehavior};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    collections::HashMap,
    path::Path,
    sync::{Arc, Mutex},
    time::Duration,
};

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct WorkbenchQuery {
    pub from: Option<String>,
    pub to: Option<String>,
    pub as_of: Option<String>,
    pub phase: Option<String>,
    pub status: Option<String>,
    pub repository: Option<String>,
    pub operation_id: Option<String>,
    pub metric: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct ActivitySummary {
    pub sequence: String,
    pub operation_id: String,
    pub phase: String,
    pub started_at: String,
    pub recorded_at: String,
    pub status: String,
    pub counts: HashMap<String, usize>,
    pub repository_ids: Vec<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct Snapshot {
    pub from: Option<String>,
    pub to: Option<String>,
    pub as_of: String,
    pub filters: WorkbenchQuery,
    pub revision: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct ActivityList {
    pub snapshot: Snapshot,
    pub items: Vec<ActivitySummary>,
    pub total: usize,
    pub coverage: Coverage,
}

#[derive(Debug, Clone, Serialize, Default)]
pub struct Coverage {
    pub visible_rows: usize,
    pub retention_read_limit: usize,
    pub retention_write_limit: usize,
    pub notes: Vec<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct Analytics {
    pub snapshot: Snapshot,
    #[serde(flatten)]
    pub aggregate: Aggregate,
    pub coverage: Coverage,
}

#[derive(Debug, Clone, Serialize)]
pub struct Drilldown {
    pub snapshot: Snapshot,
    pub metric: String,
    pub role: String,
    pub items: Vec<ActivitySummary>,
}

#[derive(Debug, Clone, Serialize)]
pub struct CleanupPreview {
    pub preview_id: String,
    pub from: String,
    pub to: String,
    pub count: usize,
    pub visible_count: usize,
    pub fingerprint: String,
    pub expires_at: String,
    pub remaining: usize,
    pub aggregate_before: Aggregate,
    pub aggregate_after: Aggregate,
}

#[derive(Debug, Clone, Serialize)]
pub struct CleanupResult {
    pub deleted: usize,
    pub readback_count: Option<usize>,
    pub readback_unknown: bool,
}

#[derive(Clone)]
pub struct CleanupRegistry {
    inner: Arc<Mutex<HashMap<String, PendingCleanup>>>,
    clock: Arc<dyn Fn() -> i64 + Send + Sync>,
}
struct PendingCleanup {
    id: String,
    identity: FileIdentity,
    // Keep the inode allocated without holding a read transaction or closing a raw POSIX fd.
    _pin: Connection,
    from: i64,
    to: i64,
    fingerprint: String,
    expires_at: i64,
}
impl CleanupRegistry {
    pub fn new() -> Self {
        Self::with_clock(|| Utc::now().timestamp_millis())
    }
    pub fn with_clock<F: Fn() -> i64 + Send + Sync + 'static>(clock: F) -> Self {
        Self {
            inner: Default::default(),
            clock: Arc::new(clock),
        }
    }
    fn register(&self, page: &str, pending: PendingCleanup) -> Result<()> {
        let mut pages = self.inner.lock().map_err(|_| ActivityError::Busy)?;
        let now = (self.clock)();
        pages.retain(|_, p| p.expires_at > now);
        if pending.expires_at <= now {
            return Err(ActivityError::Conflict);
        }
        if (pages.len() >= 32 && !pages.contains_key(page))
            || pages.values().any(|p| p.id == pending.id)
        {
            return Err(ActivityError::Busy);
        }
        pages.insert(page.into(), pending);
        Ok(())
    }
    fn take(&self, page: &str, id: &str) -> Result<PendingCleanup> {
        let mut pages = self.inner.lock().map_err(|_| ActivityError::Busy)?;
        if pages.get(page).is_none_or(|p| p.id != id) {
            return Err(ActivityError::Conflict);
        }
        pages.remove(page).ok_or(ActivityError::Conflict)
    }
    pub fn cancel(&self, page: &str, id: &str) -> Result<()> {
        let pending = self.take(page, id)?;
        if (self.clock)() >= pending.expires_at {
            return Err(ActivityError::Conflict);
        }
        Ok(())
    }
}
impl Default for CleanupRegistry {
    fn default() -> Self {
        Self::new()
    }
}
fn timestamp(value: &str) -> Result<i64> {
    super::validation::timestamp(value)
}
fn utc(ms: i64) -> Result<String> {
    DateTime::<Utc>::from_timestamp_millis(ms)
        .map(|t| t.to_rfc3339_opts(chrono::SecondsFormat::Millis, true))
        .ok_or_else(|| ActivityError::InvalidInput("invalid timestamp".into()))
}
const RETENTION_MS: i64 = 30 * 86400000;

impl ActivityStore {
    // Preserve an existing strict snapshot. A writer handle must never serve a workbench read directly.
    fn strict_reader(&self) -> Result<Option<Self>> {
        if !self.connection.is_autocommit() {
            return Ok(None);
        }
        let reader = Self::open_readonly(self.path())?;
        if reader.identity != self.identity {
            return Err(ActivityError::Conflict);
        }
        Ok(Some(reader))
    }
}
struct Selection {
    snapshot: Snapshot,
    rows: Vec<Observation>,
}
impl Selection {
    fn coverage(&self) -> Coverage {
        Coverage{visible_rows:self.rows.len(),retention_read_limit:10000,retention_write_limit:1000,notes:vec!["Retention, expiry, cleanup and recording failures may leave gaps; event loss and historical retries are unknown.".into()]}
    }
}
fn select(store: &ActivityStore, q: &WorkbenchQuery) -> Result<Selection> {
    let from = q.from.as_deref().map(timestamp).transpose()?;
    let to = q.to.as_deref().map(timestamp).transpose()?;
    if from.zip(to).is_some_and(|(a, b)| a >= b) {
        return Err(ActivityError::InvalidInput("from must precede to".into()));
    }
    let now = q
        .as_of
        .as_deref()
        .map(timestamp)
        .transpose()?
        .unwrap_or_else(|| Utc::now().timestamp_millis());
    let metric = q.metric.as_deref().map(Metric::parse).transpose()?;
    let filters = WorkbenchQuery {
        from: from.map(utc).transpose()?,
        to: to.map(utc).transpose()?,
        as_of: Some(utc(now)?),
        ..q.clone()
    };
    let mut hash = Sha256::new();
    let mut rows = Vec::new();
    let reader = store.strict_reader()?;
    for raw in read_rows(
        &reader.as_ref().unwrap_or(store).connection,
        from,
        to,
        Some(now - RETENTION_MS),
    )? {
        let row = raw.decode()?;
        if q.phase.as_ref().is_some_and(|s| s != &raw.phase)
            || q.operation_id
                .as_ref()
                .is_some_and(|id| id != &raw.operation_id)
            || q.status.as_ref().is_some_and(|s| s != &row.status)
            || q.repository.as_ref().is_some_and(|id| {
                !row.stored
                    .event
                    .context
                    .repository_ids
                    .iter()
                    .any(|r| r.as_str() == id)
            })
            || metric.is_some_and(|m| m.member(&row.stored.event) != Membership::Known(true))
        {
            continue;
        }
        raw.hash(&mut hash);
        rows.push(row);
    }
    Ok(Selection {
        snapshot: Snapshot {
            from: filters.from.clone(),
            to: filters.to.clone(),
            as_of: utc(now)?,
            filters,
            revision: format!("{:x}", hash.finalize()),
        },
        rows,
    })
}
pub fn list(store: &ActivityStore, query: &WorkbenchQuery) -> Result<ActivityList> {
    let selection = select(store, query)?;
    Ok(ActivityList {
        coverage: selection.coverage(),
        snapshot: selection.snapshot,
        total: selection.rows.len(),
        items: selection.rows.iter().map(summary).collect(),
    })
}
pub fn analytics(store: &ActivityStore, query: &WorkbenchQuery) -> Result<Analytics> {
    let selection = select(store, query)?;
    Ok(Analytics {
        coverage: selection.coverage(),
        snapshot: selection.snapshot,
        aggregate: Aggregate::collect(selection.rows.iter()),
    })
}
#[derive(Debug)]
pub enum DrilldownError {
    Activity(ActivityError),
    SnapshotChanged(Box<Snapshot>),
}
impl From<ActivityError> for DrilldownError {
    fn from(e: ActivityError) -> Self {
        Self::Activity(e)
    }
}
#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
enum Role {
    Numerator,
    Denominator,
    Unknown,
}
pub fn drilldown(
    store: &ActivityStore,
    query: &WorkbenchQuery,
    metric: &str,
    role: &str,
    expected_revision: &str,
) -> std::result::Result<Drilldown, DrilldownError> {
    let m = Metric::parse(metric)?;
    let requested: Role = serde_json::from_value(role.into())
        .map_err(|_| ActivityError::InvalidInput("invalid role".into()))?;
    if query.as_of.is_none() || expected_revision.is_empty() {
        return Err(ActivityError::InvalidInput("as_of and revision required".into()).into());
    }
    let selection = select(store, query)?;
    if selection.snapshot.revision != expected_revision {
        return Err(DrilldownError::SnapshotChanged(Box::new(
            selection.snapshot,
        )));
    }
    let items = selection
        .rows
        .iter()
        .filter(|row| {
            let member = m.member(&row.stored.event);
            match requested {
                Role::Numerator => member == Membership::Known(true),
                Role::Denominator => matches!(member, Membership::Known(_)),
                Role::Unknown => member == Membership::Unknown,
            }
        })
        .map(summary)
        .collect();
    Ok(Drilldown {
        snapshot: selection.snapshot,
        metric: metric.into(),
        role: role.into(),
        items,
    })
}
/// Web boundary only. StoredActivity remains the numeric CLI wire format.
#[derive(Debug)]
pub struct WebActivity(StoredActivity);
impl Serialize for WebActivity {
    fn serialize<S: serde::Serializer>(
        &self,
        serializer: S,
    ) -> std::result::Result<S::Ok, S::Error> {
        let mut value = serde_json::to_value(&self.0).map_err(serde::ser::Error::custom)?;
        stringify_ids(&mut value, "");
        value.serialize(serializer)
    }
}
fn stringify_ids(value: &mut serde_json::Value, key: &str) {
    use serde_json::Value;
    match value {
        Value::Object(obj) => {
            for (k, v) in obj {
                stringify_ids(v, k)
            }
        }
        Value::Array(arr) => {
            for v in arr {
                stringify_ids(v, key)
            }
        }
        Value::Number(n) if key == "id" || key.ends_with("_id") || key.ends_with("_ids") => {
            *value = Value::String(n.to_string())
        }
        _ => {}
    }
}
pub fn show(
    store: &ActivityStore,
    operation_id: &str,
    query: &WorkbenchQuery,
) -> Result<Vec<WebActivity>> {
    if query.phase.as_deref().is_none_or(str::is_empty) {
        return Err(ActivityError::InvalidInput("phase required".into()));
    }
    let q = WorkbenchQuery {
        operation_id: Some(operation_id.into()),
        ..query.clone()
    };
    Ok(select(store, &q)?
        .rows
        .into_iter()
        .map(|row| WebActivity(row.stored))
        .collect())
}
pub fn preview_cleanup(
    store: &ActivityStore,
    registry: &CleanupRegistry,
    page: &str,
    from: &str,
    to: &str,
) -> Result<CleanupPreview> {
    let from_ms = timestamp(from)?;
    let to_ms = timestamp(to)?;
    if from_ms >= to_ms {
        return Err(ActivityError::InvalidInput("from must precede to".into()));
    }
    let reader = store.strict_reader()?;
    let source = reader.as_ref().unwrap_or(store);
    let now = (registry.clock)();
    let expires = now.checked_add(300000).ok_or(ActivityError::Conflict)?;
    let expires_at = utc(expires)?;
    let rows = read_rows(&source.connection, None, None, None)?;
    let total = rows.len();
    let mut selected = Vec::new();
    let mut visible = Vec::new();
    let range = from_ms..to_ms;
    for raw in rows {
        let chosen = range.contains(&raw.started_at_ms);
        let retained =
            raw.category == "write" || raw.started_at_ms >= now.saturating_sub(RETENTION_MS);
        if retained || chosen {
            let row = raw.decode()?;
            if retained {
                visible.push(row)
            }
        }
        if chosen {
            selected.push(raw)
        }
    }
    let aggregate_before = Aggregate::collect(visible.iter());
    let visible_before = visible.len();
    visible.retain(|row| !range.contains(&row.started));
    let visible_count = visible_before - visible.len();
    let aggregate_after = Aggregate::collect(visible.iter());
    let fingerprint = fingerprint_rows(&mut selected);
    let mut bytes = [0; 32];
    getrandom::fill(&mut bytes).map_err(|_| ActivityError::Busy)?;
    let id = format!("{:x}", Sha256::digest(bytes));
    let identity = store.file_identity()?;
    let pin = Connection::open_with_flags(
        &identity.path,
        rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY | rusqlite::OpenFlags::SQLITE_OPEN_NOFOLLOW,
    )?;
    identity.check(&pin)?;
    registry.register(
        page,
        PendingCleanup {
            id: id.clone(),
            identity,
            _pin: pin,
            from: from_ms,
            to: to_ms,
            fingerprint: fingerprint.clone(),
            expires_at: expires,
        },
    )?;
    Ok(CleanupPreview {
        preview_id: id,
        from: utc(from_ms)?,
        to: utc(to_ms)?,
        count: selected.len(),
        visible_count,
        remaining: total - selected.len(),
        fingerprint,
        expires_at,
        aggregate_before,
        aggregate_after,
    })
}

pub fn confirm_cleanup(
    store: &ActivityStore,
    registry: &CleanupRegistry,
    page: &str,
    preview_id: &str,
    from: &str,
    to: &str,
    confirmation: bool,
) -> Result<CleanupResult> {
    if !confirmation {
        return Err(ActivityError::InvalidInput(
            "explicit confirmation required".into(),
        ));
    }
    let pending = registry.take(page, preview_id)?;
    if pending.from != timestamp(from)? || pending.to != timestamp(to)? {
        return Err(ActivityError::Conflict);
    }
    let deleted = pending.commit(store, registry)?;
    Ok(pending.readback(deleted))
}
impl PendingCleanup {
    fn commit(&self, store: &ActivityStore, registry: &CleanupRegistry) -> Result<usize> {
        if store.file_identity()? != self.identity {
            return Err(ActivityError::Conflict);
        }
        // Keep the file pin, but don't block our own commit in rollback-journal mode.
        store.release_read_snapshot()?;
        let mut connection = crate::store::schema::open_existing_writable(
            &self.identity.path,
            Duration::from_millis(100),
        )
        .map_err(super::schema::core_error)?;
        let tx = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
        self.identity.check(&tx)?;
        crate::store::schema::validate_existing_transaction(&tx)
            .map_err(super::schema::core_error)?;
        let mut rows = read_rows(&tx, Some(self.from), Some(self.to), None)?;
        if fingerprint_rows(&mut rows) != self.fingerprint || (registry.clock)() >= self.expires_at
        {
            return Err(ActivityError::Conflict);
        }
        self.identity.check(&tx)?;
        let deleted = tx.execute(
            "DELETE FROM activity_events WHERE started_at_ms>=?1 AND started_at_ms<?2",
            params![self.from, self.to],
        )?;
        if deleted != rows.len() {
            return Err(ActivityError::Conflict);
        }
        self.identity.check(&tx)?;
        tx.commit()?;
        Ok(deleted)
    }
    fn readback(self, deleted: usize) -> CleanupResult {
        let remaining = ActivityStore::open_readonly(&self.identity.path).and_then(|s| {
            self.identity.check(&s.connection)?;
            Ok(s.connection
                .query_row("SELECT count(*) FROM activity_events", [], |row| {
                    row.get::<_, usize>(0)
                })?)
        });
        let readback_unknown = remaining.is_err();
        CleanupResult {
            deleted,
            readback_unknown,
            readback_count: remaining.ok(),
        }
    }
}
#[derive(Clone)]
struct ActivityRow {
    sequence: i64,
    operation_id: String,
    phase: String,
    category: String,
    started_at_ms: i64,
    recorded_at: String,
    event_json: String,
}
impl ActivityRow {
    fn decode(&self) -> Result<Observation> {
        let corrupt =
            || ActivityError::Corrupt(format!("invalid event at sequence {}", self.sequence));
        let stored = decode_redacted(self.sequence, &self.recorded_at, &self.event_json)
            .map_err(|_| corrupt())?;
        let e = &stored.event;
        if e.operation_id.as_str() != self.operation_id
            || e.detail.phase() != self.phase
            || e.detail.category() != self.category
            || timestamp(&e.started_at).map_err(|_| corrupt())? != self.started_at_ms
            || timestamp(&self.recorded_at).is_err()
        {
            return Err(corrupt());
        }
        let status = match &e.detail {
            ActivityDetail::Recall(r) => serde_json::to_value(r.status),
            ActivityDetail::Write(w) => serde_json::to_value(w.status),
            ActivityDetail::CaptureReview(c) => serde_json::to_value(c.status),
            ActivityDetail::InjectionPrepared(i) | ActivityDetail::InjectionObserved(i) => {
                serde_json::to_value(i.status)
            }
        }?;
        Ok(Observation {
            stored,
            started: self.started_at_ms,
            status: status.as_str().ok_or_else(corrupt)?.into(),
        })
    }
    fn hash(&self, h: &mut Sha256) {
        for field in [
            &self.sequence.to_string(),
            &self.operation_id,
            &self.phase,
            &self.category,
            &self.started_at_ms.to_string(),
            &self.recorded_at,
            &self.event_json,
        ] {
            h.update((field.len() as u64).to_be_bytes());
            h.update(field.as_bytes());
        }
    }
}
fn read_rows(
    c: &Connection,
    from: Option<i64>,
    to: Option<i64>,
    cutoff: Option<i64>,
) -> Result<Vec<ActivityRow>> {
    let mut stmt=c.prepare("SELECT sequence,operation_id,phase,category,started_at_ms,recorded_at,event_json FROM activity_events WHERE (?1 IS NULL OR started_at_ms>=?1) AND (?2 IS NULL OR started_at_ms<?2) AND (?3 IS NULL OR category='write' OR started_at_ms>=?3) ORDER BY started_at_ms DESC,sequence DESC")?;
    let rows = stmt
        .query_map(params![from, to, cutoff], |r| {
            Ok(ActivityRow {
                sequence: r.get(0)?,
                operation_id: r.get(1)?,
                phase: r.get(2)?,
                category: r.get(3)?,
                started_at_ms: r.get(4)?,
                recorded_at: r.get(5)?,
                event_json: r.get(6)?,
            })
        })?
        .collect::<rusqlite::Result<_>>()?;
    Ok(rows)
}
fn summary(row: &Observation) -> ActivitySummary {
    let e = &row.stored.event;
    let counts = match &e.detail {
        ActivityDetail::Recall(r) => HashMap::from([
            ("matched_ids".into(), r.matched_ids.len()),
            ("returned_ids".into(), r.returned_ids.len()),
        ]),
        ActivityDetail::Write(w) => HashMap::from([("memory_ids".into(), w.memory_ids.len())]),
        ActivityDetail::CaptureReview(c) => {
            HashMap::from([("memory_ids".into(), c.memory_ids.len())])
        }
        ActivityDetail::InjectionPrepared(i) | ActivityDetail::InjectionObserved(i) => {
            HashMap::from([("injected_ids".into(), i.injected_ids.len())])
        }
    };
    ActivitySummary {
        sequence: row.stored.event_id.to_string(),
        operation_id: e.operation_id.to_string(),
        phase: e.detail.phase().into(),
        started_at: e.started_at.clone(),
        recorded_at: row.stored.recorded_at.clone(),
        status: row.status.clone(),
        counts,
        repository_ids: e
            .context
            .repository_ids
            .iter()
            .map(ToString::to_string)
            .collect(),
    }
}
fn fingerprint_rows(rows: &mut [ActivityRow]) -> String {
    rows.sort_unstable_by_key(|r| r.sequence);
    let mut hash = Sha256::new();
    for r in rows {
        r.hash(&mut hash)
    }
    format!("{:x}", hash.finalize())
}
#[derive(Clone, PartialEq, Eq)]
pub(super) struct FileIdentity {
    path: std::path::PathBuf,
    device: u64,
    inode: u64,
}
impl FileIdentity {
    pub(super) fn at(path: &Path) -> Result<Self> {
        use std::os::unix::fs::MetadataExt;
        let meta = path.symlink_metadata()?;
        if !meta.is_file() {
            return Err(ActivityError::Conflict);
        }
        Ok(Self {
            path: path.canonicalize()?,
            device: meta.dev(),
            inode: meta.ino(),
        })
    }
    fn check(&self, c: &Connection) -> Result<()> {
        let path = c.path().ok_or(ActivityError::Conflict)?;
        if Path::new(path) != self.path || Self::at(&self.path)? != *self {
            return Err(ActivityError::Conflict);
        }
        Ok(())
    }
}
impl ActivityStore {
    fn file_identity(&self) -> Result<FileIdentity> {
        let current = FileIdentity::at(self.path())?;
        if self.identity != current {
            return Err(ActivityError::Conflict);
        }
        current.check(&self.connection)?;
        Ok(current)
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn unavailable_after_commit_is_unknown_and_never_replayed() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("db");
        let s = ActivityStore::open(&path).unwrap();
        let r = CleanupRegistry::new();
        let from = "2000-01-01T00:00:00Z";
        let to = "2999-01-01T00:00:00Z";
        let raw = serde_json::json!({"operation_id":crate::scope::OperationId::from_request_fingerprint("one").to_string(),"started_at":from,"elapsed_ms":1,"context":super::super::ActivityContext::default(),"detail":{"phase":"write","metadata":{"action":"remember","status":"inserted","memory_ids":[1],"placements":[]}}});
        s.connection
            .execute(
                "INSERT INTO activity_events VALUES(1,?1,'write','write',946684800000,?2,?3)",
                params![raw["operation_id"].as_str().unwrap(), from, raw.to_string()],
            )
            .unwrap();
        let p = preview_cleanup(&s, &r, "a", from, to).unwrap();
        let pending = r.take("a", &p.preview_id).unwrap();
        let deleted = pending.commit(&s, &r).unwrap();
        drop(s);
        let moved = dir.path().join("offline");
        std::fs::rename(&path, &moved).unwrap();
        let result = pending.readback(deleted);
        assert!(result.readback_unknown);
        assert_eq!((result.deleted, result.readback_count), (1, None));
        assert!(!path.exists());
        std::fs::rename(&moved, &path).unwrap();
        let s = ActivityStore::open_readonly(&path).unwrap();
        assert!(s.list(&Default::default()).unwrap().is_empty());
        assert!(matches!(
            confirm_cleanup(&s, &r, "a", &p.preview_id, from, to, true),
            Err(ActivityError::Conflict)
        ));
    }
}
