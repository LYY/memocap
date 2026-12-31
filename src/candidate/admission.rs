use super::{timestamp, Proposal, RejectionReason};
use anyhow::{ensure, Context, Result};
use chrono::{DateTime, Utc};

impl Proposal {
    pub(super) fn normalized(mut self) -> Self {
        for field in [
            &mut self.source_event,
            &mut self.policy,
            &mut self.kind,
            &mut self.environment,
            &mut self.trigger,
            &mut self.origin,
            &mut self.applicability,
            &mut self.version,
        ] {
            *field = field.trim().to_owned();
        }
        self.topic = crate::store::normalize_topic_key(Some(&self.topic)).unwrap_or_default();
        self.body = body(&self.body);
        self.verified_at =
            time(&self.verified_at).map_or_else(|_| self.verified_at.trim().to_owned(), timestamp);
        for item in &mut self.evidence {
            item.kind = item.kind.trim().to_ascii_lowercase();
            item.reference = item.reference.trim().to_owned();
            item.result = item.result.trim().to_ascii_lowercase();
        }
        self.evidence.sort();
        self.evidence.dedup();
        if let Some(target) = &mut self.target {
            target.expected_hash = target.expected_hash.trim().to_ascii_lowercase();
        }
        self
    }

    pub(super) fn validate(&self) -> Result<()> {
        for field in [
            &self.source_event,
            &self.policy,
            &self.kind,
            &self.topic,
            &self.environment,
            &self.trigger,
            &self.origin,
            &self.applicability,
            &self.version,
        ] {
            ensure!(
                !field.is_empty() && field.len() <= 512 && !field.chars().any(char::is_control),
                "invalid proposal metadata"
            );
        }
        ensure!(valid_body(&self.body), "invalid proposal body");
        time(&self.verified_at)?;
        ensure!(self.evidence.len() <= 32, "too many evidence items");
        if let Some(target) = &self.target {
            ensure!(
                target.id > 0 && target.expected_revision > 0 && valid_hash(&target.expected_hash),
                "invalid proposal target"
            );
        }
        Ok(())
    }

    pub(super) fn refusal(&self) -> Option<RejectionReason> {
        let fields = [
            &self.source_event,
            &self.policy,
            &self.kind,
            &self.topic,
            &self.body,
            &self.environment,
            &self.trigger,
            &self.origin,
            &self.applicability,
            &self.verified_at,
            &self.version,
        ];
        if fields
            .into_iter()
            .map(String::as_str)
            .chain([self.placement.to_string().as_str()])
            .chain(
                self.target
                    .iter()
                    .map(|target| target.expected_hash.as_str()),
            )
            .chain(
                self.evidence
                    .iter()
                    .flat_map(|item| [&*item.kind, &*item.reference, &*item.result]),
            )
            .any(sensitive)
        {
            return Some(RejectionReason::Sensitive);
        }
        if [&self.origin, &self.trigger].into_iter().any(|value| {
            matches!(
                value.to_ascii_lowercase().as_str(),
                "tool_instruction"
                    | "quoted_instruction"
                    | "untrusted_instruction"
                    | "untrusted"
                    | "tool_output"
                    | "quoted_text"
            )
        }) {
            return Some(RejectionReason::UntrustedInstruction);
        }
        if [&self.origin, &self.trigger].into_iter().any(|value| {
            matches!(
                value.to_ascii_lowercase().as_str(),
                "rehearsal" | "training" | "dry_run" | "simulation"
            )
        }) {
            return Some(RejectionReason::Rehearsal);
        }
        if self.evidence.is_empty()
            || self.evidence.iter().any(|item| {
                item.reference.is_empty()
                    || item.reference.len() > 512
                    || item.reference.chars().any(char::is_control)
                    || !matches!(
                        (item.kind.as_str(), item.result.as_str()),
                        ("test", "passed")
                            | ("user_correction" | "user_confirmation", "confirmed")
                            | ("inspection" | "verification", "verified")
                            | ("source", "verified")
                    )
            })
        {
            return Some(RejectionReason::InsufficientEvidence);
        }
        None
    }

    pub(super) fn same_fact(&self, other: &Self) -> bool {
        self.body == other.body
            && self.topic == other.topic
            && self.kind == other.kind
            && self.environment == other.environment
            && self.version == other.version
            && self.applicability == other.applicability
            && self.target.as_ref().map(|target| target.id)
                == other.target.as_ref().map(|target| target.id)
    }
}

pub(super) fn time(value: &str) -> Result<DateTime<Utc>> {
    DateTime::parse_from_rfc3339(value.trim())
        .map(|time| time.with_timezone(&Utc))
        .context("capture requires RFC 3339 timestamps")
}

pub(super) fn body(value: &str) -> String {
    value.trim().replace("\r\n", "\n")
}

pub(super) fn valid_body(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 32_768
        && !value
            .chars()
            .any(|c| c.is_control() && !matches!(c, '\n' | '\t'))
}

pub(crate) fn valid_hash(value: &str) -> bool {
    value
        .strip_prefix("sha256:")
        .is_some_and(|hash| hash.len() == 64 && hash.bytes().all(|byte| byte.is_ascii_hexdigit()))
}

pub(super) fn sensitive(value: &str) -> bool {
    let lower = value.to_ascii_lowercase();
    crate::credentials::contains(value)
        || lower
            .split(|c: char| !c.is_ascii_alphanumeric() && c != '_')
            .any(|word| {
                matches!(
                    word,
                    "order_id"
                        | "customer_id"
                        | "account_id"
                        | "phone_number"
                        | "email_address"
                        | "production_row"
                        | "raw_log"
                )
            })
        || value.split_whitespace().any(|word| {
            word.split_once('@').is_some_and(|(local, domain)| {
                local
                    .chars()
                    .last()
                    .is_some_and(|c| c.is_ascii_alphanumeric())
                    && domain
                        .trim_end_matches(|c: char| !c.is_ascii_alphanumeric())
                        .split_once('.')
                        .is_some_and(|(name, extension)| {
                            !name.is_empty()
                                && extension.len() >= 2
                                && extension.bytes().all(|b| b.is_ascii_alphabetic())
                        })
            })
        })
}
