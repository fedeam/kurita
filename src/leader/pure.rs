//! The pure part of the election: what kurita takes from a stored, untrusted Lease, when a
//! standby may take it, what a leader does after a conflict, when a term ends, and the bodies of
//! the three merge patches. No I/O and no clock of its own: every instant and time comes in.

use std::fmt;
use std::time::Duration;

use k8s_openapi::apimachinery::pkg::apis::meta::v1::MicroTime;
use k8s_openapi::jiff::Timestamp;
use serde::de::{self, DeserializeSeed, Deserializer, IgnoredAny, MapAccess, Visitor};
use serde_json::{Value, json};
use tokio::time::Instant;

use crate::decision::ObjectName;

/// A standby takes the Lease once it has seen it unchanged this long (kausa's ADR 0019, lines
/// 62-70, which kurita's 0006 point 10 adopts).
pub const LEASE_DURATION: Duration = Duration::from_secs(30);
/// A leader acts until this long after it *sent* its last good renewal (or the acquire).
pub const RENEW_DEADLINE: Duration = Duration::from_secs(20);
/// A leader renews, and a standby reads, this often.
pub const RETRY_PERIOD: Duration = Duration::from_secs(5);
/// The bound of each call on the Lease.
pub const CALL_TIMEOUT: Duration = Duration::from_secs(5);
/// The bound of the one release at shutdown.
pub const RELEASE_TIMEOUT: Duration = Duration::from_secs(2);
/// The longest one of kurita's writes inside a term may run: a Remediation create, a Remediation
/// delete or an Event create. The parts that write bound each of them by it.
pub const WRITE_BOUND: Duration = Duration::from_secs(10);

// A write started within a term (before `sent + RENEW_DEADLINE`) ends by `sent + LEASE_DURATION`,
// no later than a standby may take a Lease it has seen unchanged that long (kausa's ADR 0019, line
// 198). It does not cover the take at once of a Lease that names no holder (`standby` below): if
// someone empties the holder, or deletes the Lease and installs it again, a standby takes it while
// the old leader's term still holds, until that leader's next renewal gets the conflict and reads
// once, at most `sent + RENEW_DEADLINE`. kausa's election has the same rule. 0008 point 3 bounds
// the harm: the create is the claim, so the worst is a duplicate read or a refused create.
const _: () =
    assert!(RENEW_DEADLINE.as_nanos() + WRITE_BOUND.as_nanos() <= LEASE_DURATION.as_nanos());

/// Who a stored Lease names, compared byte for byte with this replica's identity where it is
/// read: the holder's text is never kept.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Holder {
    /// No `spec`, no `holderIdentity`, `null`, or `""` (a released Lease).
    Free,
    /// Exactly this replica's identity.
    Me,
    /// Any other text.
    Other,
}

/// What kurita takes from a stored, untrusted Lease: its version and who it names. Nothing else
/// of it is read.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Observed {
    /// `metadata.resourceVersion`, compared and echoed as the next patch's precondition.
    pub version: String,
    /// `spec.holderIdentity`, compared.
    pub holder: Holder,
}

/// The version and holder of a Lease's JSON, or `None` when it is not a Lease kurita can patch:
/// not one JSON object, no `metadata.resourceVersion` string, an empty one or `"0"`, a
/// `holderIdentity` that is not a string, or one of these four keys twice. Every other field is
/// skipped unparsed, whatever its type or size: a number the parser could not hold fails nothing.
///
/// An empty precondition would make the next patch unconditional. So, as a hypothesis, would
/// `"0"`: the API server reads a version of 0 in an update as no precondition, on a resource that
/// allows unconditional updates. That was read in the API server's source, not run, and no API
/// server stores version 0, so refusing it costs nothing.
pub fn observe(body: &[u8], me: &ObjectName) -> Option<Observed> {
    let mut deserializer = serde_json::Deserializer::from_slice(body);
    let (version, holder) = LeaseSeed(me.as_str()).deserialize(&mut deserializer).ok()?;
    deserializer.end().ok()?;
    let version = version.filter(|v| !v.is_empty() && v != "0")?;
    Some(Observed { version, holder })
}

/// When this replica first saw the current version, on its own monotonic clock.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Seen {
    /// The version.
    pub version: String,
    /// When it was first read.
    pub since: Instant,
}

/// The observation after reading `observed` at `now`: `previous` kept while the version is the
/// same, a new one from `now` when it changed (the Lease was written: it is alive again).
pub fn seen(previous: Option<Seen>, observed: &Observed, now: Instant) -> Seen {
    match previous {
        Some(previous) if previous.version == observed.version => previous,
        _ => Seen {
            version: observed.version.clone(),
            since: now,
        },
    }
}

/// What a standby does after a read.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Standby {
    /// Send the acquire patch.
    Take,
    /// Read again after the retry period.
    Wait,
}

/// Whether a standby takes the Lease: when it is free, when it names this replica, or when its
/// version has not changed for [`LEASE_DURATION`]. A `seen` of another version says nothing about
/// `observed`, so it never makes a held Lease free. The times the Lease carries are never read.
pub fn standby(observed: &Observed, seen: &Seen, now: Instant) -> Standby {
    let free = matches!(observed.holder, Holder::Free | Holder::Me);
    let expired = seen.version == observed.version
        && now.saturating_duration_since(seen.since) >= LEASE_DURATION;
    if free || expired {
        Standby::Take
    } else {
        Standby::Wait
    }
}

/// What a leader does after a renewal got `409 Conflict` and it read the Lease once.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum AfterConflict {
    /// Still named (a label change moved the version): renew once with this version.
    RenewWith(String),
    /// Another holder, or none: step down.
    HeldByAnother,
}

/// The decision after a conflict: renew only while the Lease still names this replica.
pub fn after_conflict(observed: &Observed) -> AfterConflict {
    match observed.holder {
        Holder::Me => AfterConflict::RenewWith(observed.version.clone()),
        Holder::Free | Holder::Other => AfterConflict::HeldByAnother,
    }
}

/// When a term ends: [`RENEW_DEADLINE`] after the last good renewal, or the acquire, was *sent*.
pub fn term_end(sent: Instant) -> Instant {
    sent + RENEW_DEADLINE
}

/// A wall-clock time as the Lease's `MicroTime` fields hold it: RFC 3339 in UTC with exactly six
/// fractional digits, made by k8s-openapi's `MicroTime`, the type of those fields.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Stamp(String);

impl Stamp {
    /// `now`, cut to microseconds; `None` if `MicroTime` cannot write it.
    pub fn new(now: Timestamp) -> Option<Stamp> {
        match serde_json::to_value(MicroTime(now)) {
            Ok(Value::String(text)) => Some(Stamp(text)),
            _ => None,
        }
    }

    /// The text.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// The `leaseDurationSeconds` an acquire writes, for other readers only: kurita never reads it.
const WRITTEN_LEASE_SECONDS: u64 = LEASE_DURATION.as_secs();

/// The merge patch that takes the Lease at `version`. Never create-shaped: no name, no labels.
/// `leaseTransitions` is not written, so the stored count stays as it is (kurita reads nothing
/// else of the Lease to count with).
pub fn acquire_body(version: &str, me: &ObjectName, now: &Stamp) -> Value {
    json!({
        "metadata": {"resourceVersion": version},
        "spec": {
            "holderIdentity": me.as_str(),
            "leaseDurationSeconds": WRITTEN_LEASE_SECONDS,
            "acquireTime": now.as_str(),
            "renewTime": now.as_str(),
        },
    })
}

/// The merge patch that renews the Lease at `version`.
pub fn renew_body(version: &str, me: &ObjectName, now: &Stamp) -> Value {
    json!({
        "metadata": {"resourceVersion": version},
        "spec": {"holderIdentity": me.as_str(), "renewTime": now.as_str()},
    })
}

/// The merge patch that releases the Lease at `version` at shutdown: no holder, and a one-second
/// duration for other readers (kurita's own standby never reads it).
pub fn release_body(version: &str, now: &Stamp) -> Value {
    json!({
        "metadata": {"resourceVersion": version},
        "spec": {"holderIdentity": "", "leaseDurationSeconds": 1, "renewTime": now.as_str()},
    })
}

/// The keys of a Lease that [`observe`] reads; every other key is skipped.
enum Key {
    Metadata,
    Spec,
    ResourceVersion,
    HolderIdentity,
    Other,
}

impl<'de> de::Deserialize<'de> for Key {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct V;
        impl Visitor<'_> for V {
            type Value = Key;
            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("a key")
            }
            fn visit_str<E: de::Error>(self, key: &str) -> Result<Key, E> {
                Ok(match key {
                    "metadata" => Key::Metadata,
                    "spec" => Key::Spec,
                    "resourceVersion" => Key::ResourceVersion,
                    "holderIdentity" => Key::HolderIdentity,
                    _ => Key::Other,
                })
            }
        }
        deserializer.deserialize_str(V)
    }
}

fn twice<E: de::Error>() -> E {
    E::custom("a key twice")
}

/// The whole Lease: `metadata` and `spec`, each once; the rest skipped.
struct LeaseSeed<'m>(&'m str);

impl<'de> DeserializeSeed<'de> for LeaseSeed<'_> {
    type Value = (Option<String>, Holder);

    fn deserialize<D: Deserializer<'de>>(self, deserializer: D) -> Result<Self::Value, D::Error> {
        deserializer.deserialize_map(self)
    }
}

impl<'de> Visitor<'de> for LeaseSeed<'_> {
    type Value = (Option<String>, Holder);

    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("a Lease")
    }

    fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
        let (mut version, mut holder) = (None, None);
        while let Some(key) = map.next_key::<Key>()? {
            match key {
                Key::Metadata if version.is_none() => {
                    version = Some(map.next_value_seed(MetadataSeed)?);
                }
                Key::Spec if holder.is_none() => {
                    holder = Some(map.next_value_seed(SpecSeed(self.0))?)
                }
                Key::Metadata | Key::Spec => return Err(twice()),
                Key::ResourceVersion | Key::HolderIdentity | Key::Other => {
                    map.next_value::<IgnoredAny>()?;
                }
            }
        }
        Ok((version.flatten(), holder.unwrap_or(Holder::Free)))
    }
}

/// `metadata`: `resourceVersion`, a string, once; the rest skipped.
struct MetadataSeed;

impl<'de> DeserializeSeed<'de> for MetadataSeed {
    type Value = Option<String>;

    fn deserialize<D: Deserializer<'de>>(self, deserializer: D) -> Result<Self::Value, D::Error> {
        deserializer.deserialize_map(self)
    }
}

impl<'de> Visitor<'de> for MetadataSeed {
    type Value = Option<String>;

    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("a Lease's metadata")
    }

    fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
        let mut version = None;
        while let Some(key) = map.next_key::<Key>()? {
            match key {
                Key::ResourceVersion if version.is_none() => {
                    version = Some(map.next_value::<String>()?);
                }
                Key::ResourceVersion => return Err(twice()),
                _ => {
                    map.next_value::<IgnoredAny>()?;
                }
            }
        }
        Ok(version)
    }
}

/// `spec`: `null`, or an object whose `holderIdentity`, `null` or a string, is read once and
/// compared where it is; the rest skipped.
struct SpecSeed<'m>(&'m str);

impl<'de> DeserializeSeed<'de> for SpecSeed<'_> {
    type Value = Holder;

    fn deserialize<D: Deserializer<'de>>(self, deserializer: D) -> Result<Holder, D::Error> {
        deserializer.deserialize_option(self)
    }
}

impl<'de> Visitor<'de> for SpecSeed<'_> {
    type Value = Holder;

    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("a Lease's spec")
    }

    fn visit_none<E: de::Error>(self) -> Result<Holder, E> {
        Ok(Holder::Free)
    }

    fn visit_unit<E: de::Error>(self) -> Result<Holder, E> {
        Ok(Holder::Free)
    }

    fn visit_some<D: Deserializer<'de>>(self, deserializer: D) -> Result<Holder, D::Error> {
        deserializer.deserialize_map(self)
    }

    fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Holder, A::Error> {
        let mut holder = None;
        while let Some(key) = map.next_key::<Key>()? {
            match key {
                Key::HolderIdentity if holder.is_none() => {
                    holder = Some(map.next_value_seed(HolderSeed(self.0))?);
                }
                Key::HolderIdentity => return Err(twice()),
                _ => {
                    map.next_value::<IgnoredAny>()?;
                }
            }
        }
        Ok(holder.unwrap_or(Holder::Free))
    }
}

/// `holderIdentity`: `null` or a string, compared with this replica's identity and dropped.
struct HolderSeed<'m>(&'m str);

impl<'de> DeserializeSeed<'de> for HolderSeed<'_> {
    type Value = Holder;

    fn deserialize<D: Deserializer<'de>>(self, deserializer: D) -> Result<Holder, D::Error> {
        deserializer.deserialize_option(self)
    }
}

impl<'de> Visitor<'de> for HolderSeed<'_> {
    type Value = Holder;

    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("a holder")
    }

    fn visit_none<E: de::Error>(self) -> Result<Holder, E> {
        Ok(Holder::Free)
    }

    fn visit_unit<E: de::Error>(self) -> Result<Holder, E> {
        Ok(Holder::Free)
    }

    fn visit_some<D: Deserializer<'de>>(self, deserializer: D) -> Result<Holder, D::Error> {
        deserializer.deserialize_str(self)
    }

    fn visit_str<E: de::Error>(self, holder: &str) -> Result<Holder, E> {
        Ok(if holder.is_empty() {
            Holder::Free
        } else if holder == self.0 {
            Holder::Me
        } else {
            Holder::Other
        })
    }
}

#[cfg(test)]
mod tests;
