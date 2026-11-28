//! The reading of kausa's Incidents: the strict parse of
//! [ADR 0008](https://github.com/fedeam/kurita/blob/main/docs/adr/0008-contract-with-kausa.md)
//! point 1, from one Incident as a watch or a list delivers it to what kurita decides with.
//!
//! Pure like the decision core: no I/O, no clock (`now` is always a parameter), and no free text
//! in any value or error. The Incident source ([`crate::source`]) calls it on every Incident it
//! reads, in the loop of `kurita run`; no release ships it before 0008 is accepted.
//!
//! - [`parse`] is kurita's own copy of the Incident's schema (kausa's ADR 0028, point 2): every
//!   bound a named constant, every vocabulary a closed table. A good Incident gives a [`Parsed`]:
//!   the core's [`Incident`](crate::decision::Incident), the names the live reads look its objects
//!   up by ([`Names`](crate::live_reads::Names)), the [`Identity`] the record needs, and how many
//!   fields of `spec` kurita does not know and skipped. Any other gives an [`Ignored`], with a
//!   reason from a closed list and, when both are names, the namespace and the name.
//! - [`Identity::context`] gives the [`RecordContext`](crate::remediation::RecordContext) of the
//!   Incident for a `proposedAt`, so the record's name, namespace and target follow from the same
//!   parse as the core's Incident.
//! - [`LogRate`] says which ignored Incidents are logged: at most one a minute per reason, the
//!   others counted.
//!
//! The parse copies only bounded values and keeps nothing of the JSON value. It reads no label
//! and no annotation, and of `metadata` only `name`, `namespace`, `uid` and `creationTimestamp`.
//! The reference page is `docs/reference/reading-incidents.md`.

mod parse;
mod rate;
mod vocabulary;

#[cfg(test)]
mod tests;

pub use parse::{Identity, Ignored, Parsed, Reason, parse};
pub use rate::{LOG_INTERVAL, LogRate, Verdict};
pub use vocabulary::FACT_REASONS;

/// The Incident's `apiVersion` (kausa's ADR 0028, point 1).
pub const API_VERSION: &str = "kausa.fedeam.com/v1alpha1";

/// The Incident's `kind` (kausa's ADR 0028, point 1).
pub const KIND: &str = "Incident";

/// The counter of ignored Incidents, with the label `reason` (0008 point 1).
pub const IGNORED_METRIC: &str = "kurita_incidents_ignored_total";

/// The `reason` of [`IGNORED_METRIC`] for an Incident 6 hours old or more with no Remediation
/// (0008 point 3). The ledger's [`Skip::TooOld`](crate::remediation::Skip::TooOld) gives it, not
/// the parse: the loop that wires the two counts it.
pub const TOO_OLD_LABEL: &str = "too-old";

/// The `reason` of [`IGNORED_METRIC`] for an Incident met while kurita's count of Remediations is
/// at the cap (0008 point 8). The ledger's [`Skip::AtCap`](crate::remediation::Skip::AtCap) gives
/// it, not the parse: the loop that wires the two counts it.
pub const AT_CAP_LABEL: &str = "at-cap";

/// The counter of the fields of `spec` kurita does not know, skipped by the parse (0008 point 1:
/// "a field kurita does not know is skipped and counted").
pub const SKIPPED_FIELDS_METRIC: &str = "kurita_incident_fields_skipped_total";

/// The gauge that is 0 while the Incident resource is not installed (0008 point 9).
pub const SOURCE_READY_METRIC: &str = "kurita_incident_source_ready";

/// The log line while the Incident resource is not installed (0008 point 9).
pub const NOT_INSTALLED: &str =
    "kausa's Incident resource is not installed: install kausa with incidents.enabled=true";

/// The highest `facts.podsSeen` (kausa's ADR 0028, point 2: `0..100`).
pub const MAX_PODS_SEEN: u64 = 100;

/// The highest `facts.podsNow` (kausa's ADR 0028, point 2: `0..1000000`).
pub const MAX_PODS_NOW: u64 = 1_000_000;

/// The most codes `missing` holds (kausa's ADR 0028, point 2: "at most 2").
pub const MAX_MISSING: usize = 2;

/// The highest `deployment.generation`, an `int64` of at least 1 (kausa's ADR 0028, point 2).
pub const MAX_GENERATION: u64 = i64::MAX as u64;

/// The highest `firstSeen` in Unix seconds that an Incident's name can carry: 10 digits, the
/// pattern of [`IncidentName`](crate::remediation::IncidentName) (0008 points 1 and 2). It is
/// 2286-11-20T17:46:39Z; a later `firstSeen` is ignored with [`Reason::Name`].
pub const MAX_NAME_SECONDS: u64 = 9_999_999_999;
