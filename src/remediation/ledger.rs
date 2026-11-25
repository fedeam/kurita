//! The budget ledger (0008 points 3 and 8): the Remediations the holder of the Lease listed at the
//! start of its term, and its own creates and deletes since, as compact entries. From it come
//! the three counts of the proposal budget, the count the cap reads, the names already claimed,
//! and the sweep's selection.
//!
//! The holder decides one Incident at a time (0008 point 8). The types enforce it: a decision
//! starts with [`Ledger::reserve`], which borrows the ledger mutably until the create's result is
//! committed ([`Create::commit`]), and the decision recorded is the one [`Slot::decide`] makes
//! with the slot's own counts while the slot is held: no other value gives a [`Create`], so a
//! decision made from counts read earlier, or from another slot, cannot be recorded. [`Ledger`]
//! is not `Clone`, so one list's ledger gives one slot at a time. The record counts from the
//! moment [`Slot::decide`] returns its [`Create`], as an unknown result at the slot's `now`;
//! [`Create::commit`] replaces it with what the answer says, and a [`Create`] dropped or
//! forgotten keeps it.
//!
//! # Bounds
//!
//! A [`ListReader`] takes the list one item at a time, so the wiring can drop each page once
//! read; it keeps at most [`MAX_LISTED`] entries and [`SWEEP_BATCH`] candidates of the same
//! bound, whatever the list's length. While the count is 500 or more, nothing is created, so the
//! entries never number more than [`MAX_LISTED`]; the names claimed by others during the term
//! ([`CreateResult::AlreadyExists`]) number at most [`MAX_CLAIMED`], each counted at an entry's
//! size though smaller. [`ENTRY_BYTES`] bounds one entry or candidate, its heap included, so the
//! walk holds at most `(MAX_LISTED + SWEEP_BATCH) × ENTRY_BYTES` and the ledger at most
//! `(MAX_LISTED + MAX_CLAIMED) × ENTRY_BYTES`, each 2,500 × 1,024 = 2,560,000 bytes; the
//! entries move from the walk to the ledger, and the candidates go when the walk ends. A sweep
//! returns at most [`MAX_LISTED`] deletes of at most [`DELETION_BYTES`] each, 1,152,000 bytes,
//! and [`Ledger::sweep`] sorts at most as many borrowed candidates, at most 48 bytes each, 96,000
//! bytes. So the peak, with one walk or one ledger at a time, is the ledger while it sweeps:
//! 3,808,000 bytes, about 3.6 MiB, 0.18% of 2 GiB. The bound is computed, not measured. A page
//! of the list the wiring reads is not counted here.

use std::cmp::Reverse;
use std::collections::BTreeMap;
use std::fmt;

use serde_json::Value;

use crate::decision::{
    self, BudgetUse, Decision, Guards, Incident, ManagedBy, Namespace, ObjectName, Observations,
    Uid,
};

use super::context::{Fingerprint, RecordContext};
use super::record::{self, Action, Refused};
use super::time::{DAY, HOUR, SIX_HOURS, Time};

/// The count at which kurita creates no Remediation (0008 point 8).
pub const CAP: usize = 500;

/// The most items a list may hold for a ledger: four times the cap, so a list that others filled
/// past the cap still gives the counts, while the ledger's memory stays bounded.
pub const MAX_LISTED: usize = 2_000;

/// The most names claimed by others that one term remembers, each until its Incident is 6 hours
/// old: kausa creates at most 500 Incidents in any 6 hours per process (0008 point 1).
pub const MAX_CLAIMED: usize = 500;

/// The most deletes [`sweep_too_long`] selects in one pass, from a list too long for a ledger.
pub const SWEEP_BATCH: usize = 500;

/// The bytes one [`Deletion`] takes at most in the `Vec` a sweep returns: twice its inline size
/// (a `Vec` grown by doubling holds at most twice what it uses), plus a namespace of 63 bytes, a
/// name of 253 and a `resourceVersion` of 64, rounded up. A test pins it against `size_of`.
pub const DELETION_BYTES: usize = 576;

/// The longest `resourceVersion` kept: it is opaque, and the API server writes a decimal number.
pub const MAX_RESOURCE_VERSION: usize = 64;

/// The bytes one entry takes at most, its key, its value, its heap and the map's share of its
/// nodes included: three times the size of the key and the value (a node of the map is at least
/// 5 of 11 full, and the internal nodes add less than half a leaf), plus a namespace of 63
/// bytes, a name of 253 and a `resourceVersion` of 64, each rounded up. A test pins it against
/// `size_of`.
pub const ENTRY_BYTES: usize = 1_024;

/// A record's `metadata.resourceVersion`: non-empty, at most [`MAX_RESOURCE_VERSION`] ASCII
/// graphic characters.
#[derive(Clone, PartialEq, Eq, Hash, Debug)]
pub struct ResourceVersion(String);

impl ResourceVersion {
    /// Validates a `resourceVersion`.
    pub fn new(text: &str) -> Option<ResourceVersion> {
        let ok = !text.is_empty()
            && text.len() <= MAX_RESOURCE_VERSION
            && text.bytes().all(|c| c.is_ascii_graphic());
        ok.then(|| ResourceVersion(text.to_owned()))
    }

    /// The text.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for ResourceVersion {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// One list of Remediations, as the wiring read it.
#[derive(Clone, Debug)]
pub enum Listing<I> {
    /// Every page was read: the items.
    Complete(I),
    /// A page failed, or the list was cut short.
    Incomplete,
}

/// Why there is no ledger, so nothing is decided this term.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum NoLedger {
    /// The list is incomplete.
    Incomplete,
    /// The list holds more than [`MAX_LISTED`] items.
    TooLong,
    /// An item has no valid `metadata.namespace`.
    Namespace,
    /// An item has no valid `metadata.name`.
    Name,
    /// An item has no valid `metadata.creationTimestamp`.
    CreationTimestamp,
    /// Two items have the same namespace and name.
    Duplicate,
}

/// One record, compact.
#[derive(Clone, PartialEq, Eq, Debug)]
struct Entry {
    /// `metadata.creationTimestamp`; for kurita's own create this term, the later of it and the
    /// slot's `now`, or `now` when the response gave none.
    created: Time,
    /// Whether it counts in the budget's windows.
    spends: bool,
    /// `spec.incident.fingerprint`, when it can be read.
    fingerprint: Option<Fingerprint>,
    /// `metadata.uid`, for the delete's precondition.
    uid: Option<Uid>,
    /// `metadata.resourceVersion`, for the delete's precondition.
    resource_version: Option<ResourceVersion>,
}

/// A record's namespace and name, ordered by their text: the ids of the core have no order of
/// their own, and a `HashMap` would seed itself from the operating system.
#[derive(Clone, PartialEq, Eq, Debug)]
struct Key(Namespace, ObjectName);

impl Key {
    fn text(&self) -> (&str, &str) {
        (self.0.as_str(), self.1.as_str())
    }
}

impl Ord for Key {
    fn cmp(&self, other: &Key) -> std::cmp::Ordering {
        self.text().cmp(&other.text())
    }
}

impl PartialOrd for Key {
    fn partial_cmp(&self, other: &Key) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}

fn text<'v>(value: &'v Value, path: &[&str]) -> Option<&'v str> {
    path.iter()
        .try_fold(value, |v, key| v.get(key))
        .and_then(Value::as_str)
}

/// The parts of a listed item, read leniently: only the server-set namespace, name and
/// `creationTimestamp` are required.
fn entry(item: &Value) -> Result<(Key, Entry), NoLedger> {
    let namespace = text(item, &["metadata", "namespace"])
        .and_then(Namespace::new)
        .ok_or(NoLedger::Namespace)?;
    let name = text(item, &["metadata", "name"])
        .and_then(ObjectName::new)
        .ok_or(NoLedger::Name)?;
    let created = text(item, &["metadata", "creationTimestamp"])
        .and_then(Time::parse)
        .ok_or(NoLedger::CreationTimestamp)?;
    // 0008 point 8: an action that cannot be read or is not known counts.
    let spends = text(item, &["spec", "action"])
        .and_then(Action::parse)
        .is_none_or(Action::spends_budget);
    let entry = Entry {
        created,
        spends,
        fingerprint: text(item, &["spec", "incident", "fingerprint"]).and_then(Fingerprint::parse),
        uid: text(item, &["metadata", "uid"]).and_then(Uid::parse),
        resource_version: text(item, &["metadata", "resourceVersion"])
            .and_then(ResourceVersion::new),
    };
    Ok((Key(namespace, name), entry))
}

/// Whether a record created at `created` counts at `now` in a window of `window` seconds: while
/// it is younger than the window, and always when it is dated after `now`.
fn within(created: Time, now: Time, window: u64) -> bool {
    now.since(created).is_none_or(|age| age < window)
}

/// Whether an Incident created at `incident_created` may be decided at `now`: while it is younger
/// than 6 hours by its `creationTimestamp` (0008 point 3). One dated after `now` is younger.
pub fn decidable(incident_created: Time, now: Time) -> bool {
    within(incident_created, now, SIX_HOURS)
}

/// The days a record is kept, `remediations.days`: at least 1 (0008 point 8).
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug)]
pub struct RetentionDays(u16);

impl RetentionDays {
    /// Validates `remediations.days`.
    pub fn new(days: u16) -> Option<RetentionDays> {
        (days >= 1).then_some(RetentionDays(days))
    }

    /// The days.
    pub fn get(self) -> u16 {
        self.0
    }

    fn seconds(self) -> u64 {
        u64::from(self.0) * DAY
    }
}

/// One delete the sweep selects, with both preconditions.
#[derive(Clone, PartialEq, Eq, Hash, Debug)]
pub struct Deletion {
    /// The record's namespace.
    pub namespace: Namespace,
    /// The record's name.
    pub name: ObjectName,
    /// The UID precondition.
    pub uid: Uid,
    /// The `resourceVersion` precondition.
    pub resource_version: ResourceVersion,
}

/// Why an Incident gets no create now.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Skip {
    /// Its Remediation's name is already claimed: listed, created or found to exist this term.
    Claimed,
    /// The Incident is 6 hours old or more (0008 point 3).
    TooOld,
    /// The count is [`CAP`] or more (0008 point 8).
    AtCap,
    /// [`MAX_CLAIMED`] names claimed by others are remembered for Incidents still younger than 6
    /// hours.
    ClaimedFull,
}

/// The result of a Remediation's create.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum CreateResult<'v> {
    /// Created: the object the API server returned.
    Created(&'v Value),
    /// `AlreadyExists`: claimed by another writer.
    AlreadyExists,
    /// Unknown: a timeout, a reset, any other answer.
    Unknown,
}

/// The ledger of one term. Not `Clone`: a copy would give a second slot over the same counts.
#[derive(Debug)]
pub struct Ledger {
    entries: BTreeMap<Key, Entry>,
    /// Names found to exist this term, with their Incident's `creationTimestamp`.
    claimed: BTreeMap<Key, Time>,
    listed_at: Time,
}

impl Ledger {
    /// The ledger of one complete list made at `now`, the start of the term: a [`ListReader`]
    /// over every item.
    pub fn from_list<'v, I>(listing: Listing<I>, now: Time) -> Result<Ledger, NoLedger>
    where
        I: IntoIterator<Item = &'v Value>,
    {
        let Listing::Complete(items) = listing else {
            return Err(NoLedger::Incomplete);
        };
        let mut reader = ListReader::new(now);
        for item in items {
            reader.read(item);
        }
        reader.complete().map_err(|unledgered| unledgered.why)
    }

    /// The count the cap reads: the listed records, plus kurita's creates, minus its deletes.
    pub fn count(&self) -> usize {
        self.entries.len()
    }

    /// The records dated after the list's `now`: clock skew, counted in every window.
    pub fn future_dated(&self) -> usize {
        self.entries
            .values()
            .filter(|e| e.created > self.listed_at)
            .count()
    }

    /// The three counts of the budget for an Incident of `namespace` and `fingerprint` at `now`,
    /// for reading: only [`Slot::decide`] records a decision, and it reads the counts itself.
    pub fn budget_for(
        &self,
        namespace: &Namespace,
        fingerprint: Fingerprint,
        now: Time,
    ) -> BudgetUse {
        let mut budget = BudgetUse::default();
        for (Key(ns, _), e) in self.entries.iter().filter(|(_, e)| e.spends) {
            let last_hour = within(e.created, now, HOUR);
            let here = ns == namespace;
            budget.cluster_last_hour += u32::from(last_hour);
            budget.namespace_last_hour += u32::from(here && last_hour);
            budget.fingerprint_last_6h += u32::from(
                here && e.fingerprint == Some(fingerprint) && within(e.created, now, SIX_HOURS),
            );
        }
        budget
    }

    /// Whether the record's name is claimed this term.
    pub fn is_claimed(&self, namespace: &Namespace, name: &ObjectName) -> bool {
        let key = Key(namespace.clone(), name.clone());
        self.entries.contains_key(&key) || self.claimed.contains_key(&key)
    }

    /// Starts the decision of one Incident, created at `incident_created`, at `now`: skips it
    /// when its name is claimed, when it is too old, or when the cap is reached. Otherwise the
    /// returned [`Slot`] holds the ledger until the create's result is committed.
    pub fn reserve<'a>(
        &'a mut self,
        context: &'a RecordContext,
        incident_created: Time,
        now: Time,
    ) -> Result<Slot<'a>, Skip> {
        self.claimed.retain(|_, created| decidable(*created, now));
        if self.is_claimed(context.namespace(), context.record_name()) {
            return Err(Skip::Claimed);
        }
        if !decidable(incident_created, now) {
            return Err(Skip::TooOld);
        }
        if self.count() >= CAP {
            return Err(Skip::AtCap);
        }
        if self.claimed.len() >= MAX_CLAIMED {
            return Err(Skip::ClaimedFull);
        }
        Ok(Slot {
            ledger: self,
            context,
            incident_created,
            now,
        })
    }

    /// Records a delete the API server accepted: the entry goes when its UID is the deleted one.
    pub fn deleted(&mut self, deletion: &Deletion) {
        let key = Key(deletion.namespace.clone(), deletion.name.clone());
        if self.entries.get(&key).and_then(|e| e.uid) == Some(deletion.uid) {
            self.entries.remove(&key);
        }
    }

    /// The sweep's selection at `now` (0008 point 8), from the whole view: every record
    /// `remediations.days` old or more; then, while what is left is [`CAP`] or more, the oldest
    /// records more than 6 hours old, until [`CAP`] − 1 are left, room for one create. Never a
    /// record younger than 6 hours or dated after `now`, and only records whose UID and
    /// `resourceVersion` are known.
    pub fn sweep(&self, days: RetentionDays, now: Time) -> Vec<Deletion> {
        let mut candidates: Vec<(u64, &Key, &Entry)> = self
            .entries
            .iter()
            .filter_map(|(key, e)| Some((now.since(e.created)?, key, e)))
            .filter(|(age, _, e)| {
                *age > SIX_HOURS && e.uid.is_some() && e.resource_version.is_some()
            })
            .collect();
        // The oldest first; ties by namespace and name, so the selection is the same in any order.
        candidates.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(b.1)));
        let aged = candidates
            .iter()
            .take_while(|(age, _, _)| *age >= days.seconds())
            .count();
        let left = self.count() - aged;
        let evicted = if left >= CAP {
            (left - (CAP - 1)).min(candidates.len() - aged)
        } else {
            0
        };
        candidates
            .into_iter()
            .take(aged + evicted)
            .filter_map(|(_, Key(namespace, name), e)| {
                Some(Deletion {
                    namespace: namespace.clone(),
                    name: name.clone(),
                    uid: e.uid?,
                    resource_version: e.resource_version.clone()?,
                })
            })
            .collect()
    }
}

/// The sweep's selection from a partial view, a list that gave no ledger: only the items
/// `remediations.days` old or more that carry their namespace, name, `creationTimestamp`, UID
/// and `resourceVersion`, at most [`MAX_LISTED`]. Never "the oldest", which needs the whole view.
/// It looks at each item alone, so the wiring can call it on each page and stop at
/// [`MAX_LISTED`] in all.
pub fn sweep_by_age<'v, I>(items: I, days: RetentionDays, now: Time) -> Vec<Deletion>
where
    I: IntoIterator<Item = &'v Value>,
{
    items
        .into_iter()
        .filter_map(|item| {
            let (Key(namespace, name), e) = entry(item).ok()?;
            let old = now.since(e.created)? >= days.seconds();
            old.then_some(Deletion {
                namespace,
                name,
                uid: e.uid?,
                resource_version: e.resource_version?,
            })
        })
        .take(MAX_LISTED)
        .collect()
}

/// The sweep's selection from a complete list of more than [`MAX_LISTED`] items, which gives no
/// ledger: a [`ListReader`] over every item, and its [`Unledgered::sweep`]. Nothing from an
/// incomplete list, which is not the whole view, or from a list of [`MAX_LISTED`] items or fewer,
/// whose ledger sweeps.
pub fn sweep_too_long<'v, I>(listing: Listing<I>, now: Time) -> Vec<Deletion>
where
    I: IntoIterator<Item = &'v Value>,
{
    let Listing::Complete(items) = listing else {
        return Vec::new();
    };
    let mut reader = ListReader::new(now);
    for item in items {
        reader.read(item);
    }
    reader
        .complete()
        .map_or_else(|unledgered| unledgered.sweep, |_| Vec::new())
}

/// One walk of a list of Remediations made at `now`, fed one item at a time, so the wiring can
/// read the list page by page and drop each page once read. It keeps at most [`MAX_LISTED`]
/// entries and [`SWEEP_BATCH`] candidates, whatever the list's length, and gives either the
/// ledger or, without one, the long list's selection.
#[derive(Debug)]
pub struct ListReader {
    now: Time,
    /// The items read, counted whether or not they can be read.
    listed: usize,
    /// The entries while the list can still give a ledger; emptied at the first reason not to.
    entries: BTreeMap<Key, Entry>,
    /// The first reason the list gives no ledger, in the list's order.
    failure: Option<NoLedger>,
    /// The oldest records more than 6 hours old, at most [`SWEEP_BATCH`]; oldest first, ties by
    /// namespace and name, as in [`Ledger::sweep`].
    oldest: BTreeMap<(Reverse<u64>, Key), (Uid, ResourceVersion)>,
}

/// A complete list that gives no ledger: why, and what the sweep may delete from it.
#[derive(Debug, PartialEq)]
pub struct Unledgered {
    /// The first reason, in the list's order.
    pub why: NoLedger,
    /// When the list holds more than [`MAX_LISTED`] items (0008 point 8: at the cap, the oldest
    /// records more than 6 hours old go): the oldest records more than 6 hours old, at most
    /// [`SWEEP_BATCH`], by the guards of [`Ledger::sweep`]: never one 6 hours old or younger,
    /// never one dated after `now`, and only those whose UID and `resourceVersion` are known; an
    /// item that cannot be read is never selected and still counts in the list's length.
    /// Otherwise empty.
    pub sweep: Vec<Deletion>,
}

impl ListReader {
    /// A walk of a list made at `now`, the start of the term.
    pub fn new(now: Time) -> ListReader {
        ListReader {
            now,
            listed: 0,
            entries: BTreeMap::new(),
            failure: None,
            oldest: BTreeMap::new(),
        }
    }

    /// Reads the list's next item.
    pub fn read(&mut self, item: &Value) {
        self.listed = self.listed.saturating_add(1);
        if self.failure.is_none() && self.listed > MAX_LISTED {
            self.fail(NoLedger::TooLong);
        }
        let (key, e) = match entry(item) {
            Ok(read) => read,
            Err(why) => {
                self.fail(why);
                return;
            }
        };
        self.candidate(&key, &e);
        if self.failure.is_none() && self.entries.insert(key, e).is_some() {
            self.fail(NoLedger::Duplicate);
        }
    }

    /// The list was read to its end: the ledger, or why there is none and the long list's
    /// selection.
    pub fn complete(self) -> Result<Ledger, Unledgered> {
        let Some(why) = self.failure else {
            return Ok(Ledger {
                entries: self.entries,
                claimed: BTreeMap::new(),
                listed_at: self.now,
            });
        };
        let sweep = if self.listed > MAX_LISTED {
            self.oldest
                .into_iter()
                .map(
                    |((_, Key(namespace, name)), (uid, resource_version))| Deletion {
                        namespace,
                        name,
                        uid,
                        resource_version,
                    },
                )
                .collect()
        } else {
            Vec::new()
        };
        Err(Unledgered { why, sweep })
    }

    /// A page failed, or the list was cut short: no ledger and nothing to sweep from it.
    pub fn incomplete(self) -> NoLedger {
        NoLedger::Incomplete
    }

    fn fail(&mut self, why: NoLedger) {
        if self.failure.is_none() {
            self.failure = Some(why);
            self.entries = BTreeMap::new();
        }
    }

    fn candidate(&mut self, key: &Key, e: &Entry) {
        let (Some(age), Some(uid), Some(resource_version)) =
            (self.now.since(e.created), e.uid, &e.resource_version)
        else {
            return;
        };
        if age <= SIX_HOURS {
            return;
        }
        let candidate = (Reverse(age), key.clone());
        if self.oldest.len() >= SWEEP_BATCH {
            if self
                .oldest
                .last_key_value()
                .is_some_and(|(youngest, _)| candidate >= *youngest)
            {
                return;
            }
            self.oldest.pop_last();
        }
        self.oldest
            .insert(candidate, (uid, resource_version.clone()));
    }
}

/// One Incident being decided: the counts it reads stay as they are until its create's result
/// is committed.
#[derive(Debug)]
pub struct Slot<'a> {
    ledger: &'a mut Ledger,
    context: &'a RecordContext,
    incident_created: Time,
    now: Time,
}

impl<'a> Slot<'a> {
    /// Decides `incident` with the core's [`decide`](crate::decision::decide), the counts read
    /// from this slot's ledger at its `now` and `managed_by`, and maps the decision to its create.
    /// This is the only way to a [`Create`]: a recorded decision always read the counts of the
    /// slot it is recorded through. On [`Refused`], nothing is written and nothing is claimed:
    /// [`Refused::NamespaceDiffers`] when the Incident's namespace is not the context's,
    /// [`Refused::TargetDiffers`] when its `object.kind` is not the target's
    /// [`Target::object_kind`](super::Target::object_kind) or its `object.uid` is not the
    /// target's `uid` (two absent UIDs are equal), and the mapping's refusals. That is all it
    /// compares: the core's [`Incident`] carries no name by design, so that the target's name is
    /// the Incident's object's is the caller's to hold, when it builds the context.
    pub fn decide(
        self,
        incident: &Incident,
        live: &Observations,
        managed_by: Option<ManagedBy>,
    ) -> Result<Create<'a>, Refused> {
        if incident.namespace != *self.context.namespace() {
            return Err(Refused::NamespaceDiffers);
        }
        let target = self.context.target();
        if incident.object.kind != target.object_kind() || incident.object.uid != target.uid {
            return Err(Refused::TargetDiffers);
        }
        let guards = Guards {
            budget: self.ledger.budget_for(
                self.context.namespace(),
                self.context.fingerprint(),
                self.now,
            ),
            managed_by,
        };
        let decision = decision::decide(incident, live, &guards);
        let body = record::record(&decision, self.context)?;
        let spends = decision.outcome().spends_budget();
        // The record counts from here, as an unknown result at `now`, whatever the caller then
        // does with the create: commit, drop or forget.
        self.ledger.entries.insert(
            Key(
                self.context.namespace().clone(),
                self.context.record_name().clone(),
            ),
            Entry {
                created: self.now,
                spends,
                fingerprint: Some(self.context.fingerprint()),
                uid: None,
                resource_version: None,
            },
        );
        Ok(Create {
            ledger: self.ledger,
            context: self.context,
            pending: Pending {
                body,
                spends,
                decision,
                incident_created: self.incident_created,
                now: self.now,
            },
        })
    }
}

#[derive(Debug)]
struct Pending {
    body: Value,
    spends: bool,
    decision: Decision,
    incident_created: Time,
    now: Time,
}

/// A create to send, with the ledger held until its result is committed. Its record is already
/// counted, as an unknown result at the slot's `now`: [`Create::commit`] replaces that entry with
/// what the answer says, and a create dropped or forgotten keeps it.
#[derive(Debug)]
pub struct Create<'a> {
    ledger: &'a mut Ledger,
    context: &'a RecordContext,
    pending: Pending,
}

impl Create<'_> {
    /// The body to send.
    pub fn body(&self) -> &Value {
        &self.pending.body
    }

    /// The decision the slot made, which the body records.
    pub fn decision(&self) -> &Decision {
        &self.pending.decision
    }

    /// Commits the create's result: replaces the entry of unknown result that [`Slot::decide`]
    /// counted with what the answer says.
    pub fn commit(self, result: CreateResult<'_>) {
        let pending = &self.pending;
        let key = Key(
            self.context.namespace().clone(),
            self.context.record_name().clone(),
        );
        let entry = |created, uid, resource_version| Entry {
            created,
            spends: pending.spends,
            fingerprint: Some(self.context.fingerprint()),
            uid,
            resource_version,
        };
        match result {
            CreateResult::Created(object) => {
                // Never before the slot's `now`: an answer dated earlier, by a lying server or a
                // clock behind kurita's, would count for less and be swept young.
                let created = text(object, &["metadata", "creationTimestamp"])
                    .and_then(Time::parse)
                    .map_or(pending.now, |created| created.max(pending.now));
                let uid = text(object, &["metadata", "uid"]).and_then(Uid::parse);
                let resource_version =
                    text(object, &["metadata", "resourceVersion"]).and_then(ResourceVersion::new);
                let entry = entry(created, uid, resource_version);
                self.ledger.entries.insert(key, entry);
            }
            // The entry counted at `now` stays.
            CreateResult::Unknown => {}
            CreateResult::AlreadyExists => {
                self.ledger.entries.remove(&key);
                self.ledger.claimed.insert(key, pending.incident_created);
            }
        }
    }
}

/// The names in the ledger, for the tests.
#[cfg(test)]
impl Ledger {
    pub(super) fn names(&self) -> std::collections::BTreeSet<(String, String)> {
        self.entries
            .keys()
            .chain(self.claimed.keys())
            .map(|key| (key.0.as_str().to_owned(), key.1.as_str().to_owned()))
            .collect()
    }

    pub(super) fn entry_size() -> (usize, usize) {
        (size_of::<Key>(), size_of::<Entry>())
    }

    /// The inline size of one of [`sweep_too_long`]'s candidates, its key and its value.
    pub(super) fn candidate_size() -> (usize, usize) {
        (
            size_of::<(Reverse<u64>, Key)>(),
            size_of::<(Uid, ResourceVersion)>(),
        )
    }

    /// The inline size of one of [`Ledger::sweep`]'s candidates, which borrow the entry.
    pub(super) fn sweep_candidate_size() -> usize {
        size_of::<(u64, &Key, &Entry)>()
    }
}

#[cfg(test)]
impl ListReader {
    /// The entries and the candidates the walk holds.
    pub(super) fn held(&self) -> (usize, usize) {
        (self.entries.len(), self.oldest.len())
    }
}
