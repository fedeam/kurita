//! What the record needs that the decision does not carry: the Incident's identity, the target,
//! the namespace and the time. Each value is validated by its constructor, against the bound the
//! schema gives it, so a [`RecordContext`] holds nothing the schema would refuse.

use std::fmt;

use crate::decision::{Namespace, ObjectKind, ObjectName, Uid};

use super::time::Time;

/// An incident's fingerprint: 16 lowercase hexadecimal digits (`^[0-9a-f]{16}$`).
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug)]
pub struct Fingerprint(u64);

impl Fingerprint {
    /// Parses exactly 16 lowercase hexadecimal digits.
    pub fn parse(text: &str) -> Option<Fingerprint> {
        let b = text.as_bytes();
        if b.len() != 16 {
            return None;
        }
        b.iter()
            .try_fold(0u64, |value, &c| {
                let digit = match c {
                    b'0'..=b'9' => c - b'0',
                    b'a'..=b'f' => c - b'a' + 10,
                    _ => return None,
                };
                Some((value << 4) | u64::from(digit))
            })
            .map(Fingerprint)
    }

    /// The fingerprint whose 16 digits are `value` in hexadecimal.
    pub const fn from_u64(value: u64) -> Fingerprint {
        Fingerprint(value)
    }
}

impl fmt::Display for Fingerprint {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:016x}", self.0)
    }
}

/// An Incident's name, `kausa.<fingerprint>.<firstSeenUnix>`
/// (`^kausa\.[0-9a-f]{16}\.[0-9]{1,10}$`, kausa's ADR 0028 and 0008 points 1 and 2), and the
/// name of its Remediation, derived from it: `kurita.` in place of `kausa.`. There is no other
/// source for a Remediation's name.
#[derive(Clone, PartialEq, Eq, Hash, Debug)]
pub struct IncidentName {
    name: ObjectName,
    record: ObjectName,
    fingerprint: Fingerprint,
}

/// The prefix of an Incident's name.
const INCIDENT_PREFIX: &str = "kausa.";

/// The prefix of a Remediation's name.
const RECORD_PREFIX: &str = "kurita.";

impl IncidentName {
    /// Parses an Incident's name.
    pub fn parse(text: &str) -> Option<IncidentName> {
        let rest = text.strip_prefix(INCIDENT_PREFIX)?;
        let (fingerprint, first_seen) = rest.split_once('.')?;
        let fingerprint = Fingerprint::parse(fingerprint)?;
        if first_seen.is_empty()
            || first_seen.len() > 10
            || !first_seen.bytes().all(|c| c.is_ascii_digit())
        {
            return None;
        }
        Some(IncidentName {
            name: ObjectName::new(text)?,
            record: ObjectName::new(&format!("{RECORD_PREFIX}{rest}"))?,
            fingerprint,
        })
    }

    /// The Incident's name.
    pub fn as_str(&self) -> &str {
        self.name.as_str()
    }

    /// The fingerprint the name carries.
    pub fn fingerprint(&self) -> Fingerprint {
        self.fingerprint
    }

    /// The name of the Incident's Remediation.
    pub fn record_name(&self) -> &ObjectName {
        &self.record
    }
}

/// The longest `apiVersion`, as kausa's Incident `object` bounds it (kausa's ADR 0028).
pub const MAX_API_VERSION: usize = 253;

/// The longest `kind`, as kausa's Incident `object` bounds it (kausa's ADR 0028).
pub const MAX_KIND: usize = 63;

/// An object's `apiVersion`: an optional DNS-1123 subdomain group and `/`, then a version that
/// is a DNS-1035 label, at most [`MAX_API_VERSION`] characters. kausa's ADR 0028 says "a
/// group/version pattern" without writing one; this is kurita's, the schema's pattern, in two
/// parts: the optional group and `/`,
/// `^([a-z0-9]([-a-z0-9]*[a-z0-9])?(\.[a-z0-9]([-a-z0-9]*[a-z0-9])?)*/)?`, then the version,
/// `[a-z]([-a-z0-9]*[a-z0-9])?$`.
#[derive(Clone, PartialEq, Eq, Hash, Debug)]
pub struct ApiVersion(String);

fn is_label(text: &str, first_is_letter: bool) -> bool {
    let b = text.as_bytes();
    !b.is_empty()
        && b.iter()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || *c == b'-')
        && b[0] != b'-'
        && (!first_is_letter || b[0].is_ascii_lowercase())
        && b[b.len() - 1] != b'-'
}

impl ApiVersion {
    /// Parses an `apiVersion`.
    pub fn parse(text: &str) -> Option<ApiVersion> {
        if text.len() > MAX_API_VERSION {
            return None;
        }
        let (group, version) = match text.split_once('/') {
            Some((group, version)) => (Some(group), version),
            None => (None, text),
        };
        let group_ok = group.is_none_or(|g| g.split('.').all(|label| is_label(label, false)));
        (group_ok && is_label(version, true)).then(|| ApiVersion(text.to_owned()))
    }

    /// The text.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// An object's `kind`: `^[A-Z][A-Za-z0-9]*$`, at most [`MAX_KIND`] characters (kausa's ADR
/// 0028).
#[derive(Clone, PartialEq, Eq, Hash, Debug)]
pub struct Kind(String);

impl Kind {
    /// Parses a `kind`.
    pub fn parse(text: &str) -> Option<Kind> {
        let b = text.as_bytes();
        let ok = !b.is_empty()
            && b.len() <= MAX_KIND
            && b[0].is_ascii_uppercase()
            && b.iter().all(u8::is_ascii_alphanumeric);
        ok.then(|| Kind(text.to_owned()))
    }

    /// The text.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// The record's `target`: the Incident's `object`, the same type (0008 point 2).
#[derive(Clone, PartialEq, Eq, Hash, Debug)]
pub struct Target {
    /// Its `apiVersion`.
    pub api_version: ApiVersion,
    /// Its `kind`.
    pub kind: Kind,
    /// Its name.
    pub name: ObjectName,
    /// Its UID, when the Incident carries one: an Event incident's owner may have none.
    pub uid: Option<Uid>,
}

impl Target {
    /// The core's kind of the target, from its `apiVersion` and `kind` together: `apps/v1`
    /// Deployment, ReplicaSet, StatefulSet and DaemonSet; `batch/v1` Job and CronJob; `v1` Pod
    /// and PersistentVolumeClaim; `autoscaling/v2` HorizontalPodAutoscaler; any other pair,
    /// a kind of another group or version among them, is [`ObjectKind::Other`]. This is the
    /// library's one mapping from the pair to [`ObjectKind`].
    pub fn object_kind(&self) -> ObjectKind {
        match (self.api_version.as_str(), self.kind.as_str()) {
            ("apps/v1", "Deployment") => ObjectKind::Deployment,
            ("apps/v1", "ReplicaSet") => ObjectKind::ReplicaSet,
            ("apps/v1", "StatefulSet") => ObjectKind::StatefulSet,
            ("apps/v1", "DaemonSet") => ObjectKind::DaemonSet,
            ("batch/v1", "Job") => ObjectKind::Job,
            ("batch/v1", "CronJob") => ObjectKind::CronJob,
            ("v1", "Pod") => ObjectKind::Pod,
            ("v1", "PersistentVolumeClaim") => ObjectKind::PersistentVolumeClaim,
            ("autoscaling/v2", "HorizontalPodAutoscaler") => ObjectKind::HorizontalPodAutoscaler,
            _ => ObjectKind::Other,
        }
    }
}

/// Why a [`RecordContext`] cannot be made.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum ContextError {
    /// The Incident's name carries another fingerprint than its `spec.fingerprint`.
    FingerprintDiffers,
}

/// What the record of one Incident needs besides the [`Decision`](crate::decision::Decision).
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct RecordContext {
    incident: IncidentName,
    incident_uid: Uid,
    fingerprint: Fingerprint,
    namespace: Namespace,
    target: Target,
    proposed_at: Time,
}

impl RecordContext {
    /// The context of one Incident: its name, the UID the API server gave it, its
    /// `spec.fingerprint`, its `metadata.namespace` (the record's namespace), its `object` (the
    /// record's target), and `proposedAt`, kurita's clock when it decided, not clamped.
    pub fn new(
        incident: IncidentName,
        incident_uid: Uid,
        fingerprint: Fingerprint,
        namespace: Namespace,
        target: Target,
        proposed_at: Time,
    ) -> Result<RecordContext, ContextError> {
        if incident.fingerprint() != fingerprint {
            return Err(ContextError::FingerprintDiffers);
        }
        Ok(RecordContext {
            incident,
            incident_uid,
            fingerprint,
            namespace,
            target,
            proposed_at,
        })
    }

    /// The Incident's name.
    pub fn incident(&self) -> &IncidentName {
        &self.incident
    }

    /// The Incident's UID.
    pub fn incident_uid(&self) -> Uid {
        self.incident_uid
    }

    /// The Incident's fingerprint.
    pub fn fingerprint(&self) -> Fingerprint {
        self.fingerprint
    }

    /// The Incident's namespace, which is the record's.
    pub fn namespace(&self) -> &Namespace {
        &self.namespace
    }

    /// The record's target.
    pub fn target(&self) -> &Target {
        &self.target
    }

    /// `proposedAt`.
    pub fn proposed_at(&self) -> Time {
        self.proposed_at
    }

    /// The record's name, derived from the Incident's.
    pub fn record_name(&self) -> &ObjectName {
        self.incident.record_name()
    }
}
