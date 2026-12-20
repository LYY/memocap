//! Membership is shared by filters, aggregates and drilldown. Only successful
//! recalls are eligible for empty/truncated; missing evidence is not false.
use super::{ActivityDetail, ActivityError, ActivityEvent, Result, StoredActivity};
use crate::activity::{RecallStatus, WriteStatus};
use serde::Serialize;
use std::collections::HashMap;

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Membership {
    Outside,
    Unknown,
    Known(bool),
}
#[derive(Clone, Copy, PartialEq)]
pub(super) enum Metric {
    Success,
    Empty,
    Truncated,
    Failed,
    Skipped,
    Write(WriteStatus),
    RecallLatency,
    WriteLatency,
}
use Membership::*;
use Metric::*;
const METRICS: &[(&str, Metric)] = &[
    ("recall_success", Success),
    ("recall_empty", Empty),
    ("recall_truncated", Truncated),
    ("recall_failed", Failed),
    ("recall_skipped", Skipped),
    ("write_inserted", Write(WriteStatus::Inserted)),
    ("write_updated", Write(WriteStatus::Updated)),
    ("write_deleted", Write(WriteStatus::Deleted)),
    ("write_failed", Write(WriteStatus::Failed)),
    ("write_rejected", Write(WriteStatus::Rejected)),
    ("write_outcome_unknown", Write(WriteStatus::OutcomeUnknown)),
    ("recall_latency", RecallLatency),
    ("write_latency", WriteLatency),
];
impl Metric {
    pub(super) fn parse(key: &str) -> Result<Self> {
        METRICS
            .iter()
            .find(|(k, _)| *k == key)
            .map(|(_, m)| *m)
            .ok_or_else(|| ActivityError::InvalidInput("invalid metric".into()))
    }
    pub(super) fn member(self, e: &ActivityEvent) -> Membership {
        match &e.detail {
            ActivityDetail::Recall(r) => {
                let success = matches!(r.status, RecallStatus::Ok | RecallStatus::Empty);
                match self {
                    Success => Known(success),
                    Failed => Known(r.status == RecallStatus::Failed),
                    Skipped => Known(r.status == RecallStatus::Skipped),
                    Empty if success => {
                        let empty = r.returned_ids.is_empty();
                        if empty == (r.status == RecallStatus::Empty) {
                            Known(empty)
                        } else {
                            Unknown
                        }
                    }
                    Truncated if success => {
                        e.receipt.as_ref().map_or(Unknown, |r| Known(r.truncated))
                    }
                    RecallLatency if success => Known(true),
                    Empty | Truncated | RecallLatency | Write(_) | WriteLatency => Outside,
                }
            }
            ActivityDetail::Write(w) => match self {
                Write(status) => Known(status == w.status),
                WriteLatency
                    if matches!(
                        w.status,
                        WriteStatus::Inserted | WriteStatus::Updated | WriteStatus::Deleted
                    ) =>
                {
                    Known(true)
                }
                WriteLatency | Success | Empty | Truncated | Failed | Skipped | RecallLatency => {
                    Outside
                }
            },
            ActivityDetail::CaptureReview(_)
            | ActivityDetail::InjectionPrepared(_)
            | ActivityDetail::InjectionObserved(_) => Outside,
        }
    }
}
#[derive(Debug, Clone, Serialize, Default)]
pub struct Category {
    pub count: usize,
    pub min_ms: Option<i64>,
    pub max_ms: Option<i64>,
}
#[derive(Debug, Clone, Serialize)]
pub struct Latency {
    pub n: usize,
    pub p50_ms: Option<u64>,
    pub p95_ms: Option<u64>,
}
impl Latency {
    fn new(mut values: Vec<u64>) -> Self {
        values.sort_unstable();
        let n = values.len();
        let rank = |percent: usize| {
            (n * percent)
                .div_ceil(100)
                .checked_sub(1)
                .map(|i| values[i])
        };
        Self {
            n,
            p50_ms: rank(50),
            p95_ms: rank(95),
        }
    }
}
#[derive(Debug, Clone, Serialize, Default)]
pub struct MetricValue {
    pub numerator: usize,
    pub denominator: usize,
    pub eligible_count: usize,
    pub unknown_count: usize,
    pub value: Option<f64>,
    pub coverage: Option<f64>,
}

#[derive(Debug, Clone, Serialize)]
pub struct Aggregate {
    pub per_category: HashMap<&'static str, Category>,
    pub per_phase: HashMap<&'static str, HashMap<String, usize>>,
    pub metrics: HashMap<&'static str, MetricValue>,
    pub latency: HashMap<&'static str, Latency>,
}
pub(super) struct Observation {
    pub stored: StoredActivity,
    pub started: i64,
    pub status: String,
}
impl Aggregate {
    pub(super) fn collect<'a>(rows: impl Iterator<Item = &'a Observation>) -> Self {
        let mut per_category = HashMap::from([
            ("read", Category::default()),
            ("write", Category::default()),
        ]);
        let mut per_phase: HashMap<_, HashMap<String, usize>> = HashMap::new();
        let mut metrics: HashMap<_, _> = METRICS
            .iter()
            .map(|(name, _)| (*name, MetricValue::default()))
            .collect();
        let mut recall = Vec::new();
        let mut write = Vec::new();
        for row in rows {
            let e = &row.stored.event;
            let c = per_category.entry(e.detail.category()).or_default();
            c.count += 1;
            c.min_ms = Some(c.min_ms.map_or(row.started, |v| v.min(row.started)));
            c.max_ms = Some(c.max_ms.map_or(row.started, |v| v.max(row.started)));
            *per_phase
                .entry(e.detail.phase())
                .or_default()
                .entry(row.status.clone())
                .or_default() += 1;
            for &(name, m) in METRICS {
                let v = metrics.entry(name).or_default();
                match m.member(e) {
                    Outside => continue,
                    Unknown => v.unknown_count += 1,
                    Known(hit) => {
                        v.denominator += 1;
                        v.numerator += usize::from(hit);
                        if m == RecallLatency {
                            recall.push(e.elapsed_ms)
                        }
                        if m == WriteLatency {
                            write.push(e.elapsed_ms)
                        }
                    }
                }
                v.eligible_count += 1;
            }
        }
        for &(name, m) in METRICS {
            let v = metrics.entry(name).or_default();
            if matches!(m, Empty | Truncated) {
                v.value = ratio(v.numerator, v.denominator)
            }
            v.coverage = ratio(v.denominator, v.eligible_count);
        }
        Self {
            per_category,
            per_phase,
            metrics,
            latency: HashMap::from([
                ("recall", Latency::new(recall)),
                ("write", Latency::new(write)),
            ]),
        }
    }
}
fn ratio(n: usize, d: usize) -> Option<f64> {
    (d != 0).then(|| n as f64 / d as f64)
}
