//! The record of a decision: the Remediation of
//! [ADR 0008](https://github.com/fedeam/kurita/blob/main/docs/adr/0008-contract-with-kausa.md)
//! point 2, the budget ledger of points 3 and 8, and the sweep's selection of point 8.
//!
//! Pure like the decision core: no I/O, no clock (`now` is always a parameter), and no free text
//! in any value or error. The loop of `kurita run` ([`crate::run`]) calls it, and sends its list,
//! create and delete through [`crate::record_requests`]; no release ships it before 0008 is
//! accepted.
//!
//! - [`RecordContext`] holds what the record needs and the [`Decision`](crate::decision::Decision)
//!   does not carry: the Incident's name, UID and fingerprint, the namespace, the target and
//!   `proposedAt`, each validated by its constructor. The record's name is derived from the
//!   Incident's.
//! - The mapping turns a decision and its context into the create body, or into a closed
//!   [`Refused`]; [`check`] is the Rust mirror of the schema's CEL rules, kept in
//!   `charts/kurita/files/remediation-schema.json`. The mapping is reached only through a
//!   [`Slot`], so every body comes with the ledger's count of it.
//! - [`ListReader`] walks the list made at the start of a term one item at a time, so the
//!   wiring can read it page by page, and gives the [`Ledger`] or, from a list too long for one,
//!   the sweep's selection ([`Unledgered`]).
//! - [`Ledger`] counts the budget's three windows from that list and kurita's own creates and
//!   deletes, feeds the cap, remembers the claimed names, and selects
//!   what the sweep deletes. A decision borrows it from [`Ledger::reserve`] until its create's
//!   result is committed, and [`Slot::decide`] runs the core's `decide` with the slot's own
//!   counts, so the holder decides one Incident at a time and no decision spends room another
//!   already spent.
//! - [`proposed_event`] makes, from a record's body, the body of the one core Event that shows a
//!   proposal to a person (0008 point 10), or none for `none` and `needs-human`.
//!
//! The writer's rules (the reference page lists them): kurita creates only the name derived from
//! the Incident's, only while its count is below [`CAP`]; decides only Incidents younger than 6
//! hours ([`decidable`]); skips a claimed name without a create; writes nothing more after
//! `AlreadyExists`; deletes only what [`Ledger::sweep`], [`sweep_too_long`] or [`sweep_by_age`]
//! selects, with the UID and `resourceVersion` preconditions; and never updates, patches, deletes a
//! collection, writes `/status` or gets a Remediation. Nothing here names a Secret or a ConfigMap,
//! and no mode but `proposed` exists.

mod context;
mod event;
mod ledger;
mod record;
mod time;

#[cfg(test)]
mod tests;

pub use context::{
    ApiVersion, ContextError, Fingerprint, IncidentName, Kind, MAX_API_VERSION, MAX_KIND,
    RecordContext, Target,
};
pub use event::{
    DETECTION_NAMES, EVENT_COMPONENT, EVENT_NAME_SUFFIX, EVENT_REASON, EVENT_TYPE,
    INSPECT_COMMANDS, MAX_EVENT_NAME, NOTE_BYTES, NOTE_COMMON, NOTES, event_name, proposed_event,
};
pub use ledger::{
    CAP, Create, CreateResult, DELETION_BYTES, Deletion, ENTRY_BYTES, Ledger, ListReader, Listing,
    MAX_CLAIMED, MAX_LISTED, MAX_RESOURCE_VERSION, NoLedger, ResourceVersion, RetentionDays,
    SWEEP_BATCH, Skip, Slot, Unledgered, decidable, sweep_by_age, sweep_too_long,
};
pub use record::{API_VERSION, Action, KIND, Reason, Refused, Rule, check};
pub use time::{DAY, HOUR, SIX_HOURS, Time, clock_out_of_range, is_clock_out_of_range};
