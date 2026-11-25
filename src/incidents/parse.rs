//! The strict parse of one Incident (0008 point 1), against kurita's copy of its schema (kausa's
//! ADR 0028, point 2).
//!
//! The order is fixed, so the reason of an Incident with several faults is too: `apiVersion` and
//! `kind`, then `metadata`, then each field of `spec` in the schema's order, then the name rule,
//! then the rules across fields. Each field is read by name, never in the order of the keys.

use serde_json::{Map, Value};

use super::vocabulary::{
    CONTROLLER_KINDS, DETECTIONS, FACT_REASONS, MISSING_CODES, MissingCode, REGARDING_KINDS, lookup,
};
use super::{
    API_VERSION, KIND, MAX_GENERATION, MAX_MISSING, MAX_NAME_SECONDS, MAX_PODS_NOW, MAX_PODS_SEEN,
};
use crate::decision::{
    ContainerName, ControllerKind, DeploymentAtDetection, Detection, Incident, IncidentObject,
    Missing, Namespace, ObjectKind, ObjectName, Regarding, RegardingKind, Revision, Sample,
    SampleController, Uid,
};
use crate::live_reads::Names;
use crate::remediation::{
    ApiVersion, ContextError, Fingerprint, IncidentName, Kind, RecordContext, Target, Time,
};

/// Why an Incident is ignored: the label values of
/// [`IGNORED_METRIC`](super::IGNORED_METRIC)'s `reason`.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Reason {
    /// Not an object of `apiVersion` [`API_VERSION`] and `kind` [`KIND`].
    Version,
    /// `metadata` without a valid `name`, `namespace`, `uid` or `creationTimestamp`.
    Metadata,
    /// A field of `spec` missing, of another type, or outside its bound.
    Schema,
    /// A value outside a closed vocabulary: an unknown detection, reason, kind or code.
    Vocabulary,
    /// The name is not `kausa.<fingerprint>.<firstSeenUnix>` of the Incident's own `spec`, or
    /// `firstSeen` is past [`MAX_NAME_SECONDS`].
    Name,
    /// A rule across fields does not hold.
    Rule,
}

impl Reason {
    /// Every reason, in the parse's order.
    pub const ALL: [Reason; 6] = [
        Reason::Version,
        Reason::Metadata,
        Reason::Schema,
        Reason::Vocabulary,
        Reason::Name,
        Reason::Rule,
    ];

    /// The counter's label value.
    pub fn label(self) -> &'static str {
        match self {
            Reason::Version => "version",
            Reason::Metadata => "metadata",
            Reason::Schema => "schema",
            Reason::Vocabulary => "vocabulary",
            Reason::Name => "name",
            Reason::Rule => "rule",
        }
    }
}

/// An ignored Incident: the reason, and what the log line may print of it.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Ignored {
    /// Why.
    pub reason: Reason,
    /// Its `metadata.namespace` and `metadata.name`, only when both are names. Nothing of `spec`.
    pub at: Option<(Namespace, ObjectName)>,
}

/// What the record of an Incident needs besides the decision, from the same parse.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Identity {
    name: IncidentName,
    uid: Uid,
    namespace: Namespace,
    first_seen: Time,
    created: Time,
    target: Target,
}

impl Identity {
    /// The Incident's name, which the name rule checked against its `spec`.
    pub fn name(&self) -> &IncidentName {
        &self.name
    }

    /// `metadata.uid`.
    pub fn uid(&self) -> Uid {
        self.uid
    }

    /// `spec.fingerprint`, the one the name carries.
    pub fn fingerprint(&self) -> Fingerprint {
        self.name.fingerprint()
    }

    /// `metadata.namespace`, the only source of the namespace.
    pub fn namespace(&self) -> &Namespace {
        &self.namespace
    }

    /// `spec.firstSeen`.
    pub fn first_seen(&self) -> Time {
        self.first_seen
    }

    /// `metadata.creationTimestamp`, which the 6-hour rule reads (0008 point 3).
    pub fn created(&self) -> Time {
        self.created
    }

    /// `spec.object`, the record's target.
    pub fn target(&self) -> &Target {
        &self.target
    }

    /// The record's context for a decision at `proposed_at`. It is never
    /// [`ContextError::FingerprintDiffers`]: the fingerprint is the one of the name.
    pub fn context(&self, proposed_at: Time) -> Result<RecordContext, ContextError> {
        RecordContext::new(
            self.name.clone(),
            self.uid,
            self.fingerprint(),
            self.namespace.clone(),
            self.target.clone(),
            proposed_at,
        )
    }
}

/// A good Incident.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Parsed {
    /// What the core decides with.
    pub incident: Incident,
    /// The names the live reads look the Incident's objects up by.
    pub names: Names,
    /// What the record needs.
    pub identity: Identity,
    /// How many fields of `spec`, at any level, kurita does not know and skipped.
    pub skipped: usize,
}

type Object = Map<String, Value>;
type Step<T> = Result<T, Reason>;

const SPEC: &[&str] = &[
    "detection",
    "fingerprint",
    "firstSeen",
    "settledAt",
    "object",
    "facts",
    "sample",
    "deployment",
    "regarding",
    "missing",
];
const OBJECT: &[&str] = &["apiVersion", "kind", "name", "uid"];
const FACTS: &[&str] = &[
    "reason",
    "exitCode",
    "container",
    "podsSeen",
    "podsSeenIsMinimum",
    "podsNow",
];
const SAMPLE: &[&str] = &["pod", "controller"];
const POD: &[&str] = &["name", "uid"];
const CONTROLLER: &[&str] = &["kind", "uid", "revision"];
const DEPLOYMENT: &[&str] = &["generation", "revision"];
const REGARDING: &[&str] = &["kind", "name", "uid"];

/// Parses one Incident. Reads only `apiVersion`, `kind`, `metadata.name`, `metadata.namespace`,
/// `metadata.uid`, `metadata.creationTimestamp` and `spec`; keeps nothing of `value`.
pub fn parse(value: &Value) -> Result<Parsed, Ignored> {
    let Some(root) = value.as_object() else {
        return Err(Ignored {
            reason: Reason::Version,
            at: None,
        });
    };
    let metadata = root.get("metadata").and_then(Value::as_object);
    let meta = |key: &str| metadata.and_then(|m| m.get(key)).and_then(Value::as_str);
    let namespace = meta("namespace").and_then(Namespace::new);
    let name = meta("name").and_then(ObjectName::new);
    let at = namespace.clone().zip(name.clone());
    let ignored = |reason| Ignored {
        reason,
        at: at.clone(),
    };
    let text = |key: &str| root.get(key).and_then(Value::as_str);
    if text("apiVersion") != Some(API_VERSION) || text("kind") != Some(KIND) {
        return Err(ignored(Reason::Version));
    }
    let uid = meta("uid").and_then(Uid::parse);
    let created = meta("creationTimestamp").and_then(Time::parse);
    let (Some(namespace), Some(name), Some(uid), Some(created)) = (namespace, name, uid, created)
    else {
        return Err(ignored(Reason::Metadata));
    };
    let spec = root
        .get("spec")
        .ok_or(Reason::Schema)
        .and_then(Spec::read)
        .map_err(ignored)?;
    let incident_name =
        named(&name, spec.fingerprint, spec.first_seen).ok_or_else(|| ignored(Reason::Name))?;
    spec.rules().map_err(ignored)?;
    let target = spec.target;
    let (sample_pod, sample) = spec.sample.unzip();
    let (regarding_name, regarding) = spec.regarding.unzip();
    Ok(Parsed {
        incident: Incident {
            detection: spec.detection,
            namespace: namespace.clone(),
            object: IncidentObject {
                kind: target.object_kind(),
                uid: target.uid,
            },
            sample,
            deployment: spec.deployment,
            regarding,
            missing: spec.missing,
        },
        names: Names {
            object: target.name.clone(),
            sample_pod,
            regarding: regarding_name,
        },
        identity: Identity {
            name: incident_name,
            uid,
            namespace,
            first_seen: spec.first_seen,
            created,
            target,
        },
        skipped: spec.skipped,
    })
}

/// The name rule (0008 point 1): `name` is `kausa.<fingerprint>.<firstSeenUnix>`, the seconds
/// in decimal with no leading zero, at most [`MAX_NAME_SECONDS`].
fn named(name: &ObjectName, fingerprint: Fingerprint, first_seen: Time) -> Option<IncidentName> {
    let seconds = first_seen.unix();
    if seconds > MAX_NAME_SECONDS || name.as_str() != format!("kausa.{fingerprint}.{seconds}") {
        return None;
    }
    IncidentName::parse(name.as_str())
}

/// The fields of `spec` the rules and the result use, each already within its bound.
struct Spec {
    detection: Detection,
    fingerprint: Fingerprint,
    first_seen: Time,
    target: Target,
    pods_seen: u64,
    pods_seen_is_minimum: bool,
    sample: Option<(ObjectName, Sample)>,
    deployment: Option<DeploymentAtDetection>,
    regarding: Option<(ObjectName, Regarding)>,
    missing: Missing,
    skipped: usize,
}

impl Spec {
    fn read(value: &Value) -> Step<Spec> {
        let mut skipped = 0;
        let spec = fields(value, SPEC, &mut skipped)?;
        let detection = closed(required(spec, "detection")?, &DETECTIONS)?;
        let fingerprint = checked(required(spec, "fingerprint")?, Fingerprint::parse)?;
        let first_seen = checked(required(spec, "firstSeen")?, Time::parse)?;
        // Checked for its form only: no rule compares it with `firstSeen`.
        checked(required(spec, "settledAt")?, Time::parse)?;
        let target = object(required(spec, "object")?, &mut skipped)?;
        let (pods_seen, pods_seen_is_minimum) = facts(required(spec, "facts")?, &mut skipped)?;
        let sample = optional(spec, "sample", |v| sample(v, &mut skipped))?;
        let deployment = optional(spec, "deployment", |v| deployment(v, &mut skipped))?;
        let regarding = optional(spec, "regarding", |v| regarding(v, &mut skipped))?;
        // Reading: an absent `missing` is the empty set.
        let missing = optional(spec, "missing", missing)?.unwrap_or_default();
        Ok(Spec {
            detection,
            fingerprint,
            first_seen,
            target,
            pods_seen,
            pods_seen_is_minimum,
            sample,
            deployment,
            regarding,
            missing,
            skipped,
        })
    }

    /// The rules across fields, each from 0008 point 1 or kausa's ADR 0028 point 2 or 3.
    fn rules(&self) -> Step<()> {
        use Detection as D;
        let no_pod = matches!(
            self.detection,
            D::D008 | D::D011 | D::D012 | D::D013 | D::D014
        );
        let event_lookup = matches!(self.detection, D::D008 | D::D011);
        let controller = self.sample.as_ref().and_then(|(_, s)| s.controller);
        let replica_set = controller.filter(|c| c.kind == ControllerKind::ReplicaSet);
        let owner_failed = self.missing.owner_lookup_failed;
        let holds = [
            // `sample` present exactly when `podsSeen` is above 0.
            self.sample.is_some() == (self.pods_seen > 0),
            // `podsSeen` is 0 exactly for `D008` and `D011` to `D014`.
            (self.pods_seen == 0) == no_pod,
            // `podsSeenIsMinimum` is true exactly when the count is 100.
            self.pods_seen_is_minimum == (self.pods_seen == MAX_PODS_SEEN),
            // `deployment` present exactly for `D014`.
            self.deployment.is_some() == (self.detection == D::D014),
            // A `revision` only with a ReplicaSet.
            controller.is_none_or(|c| c.revision.is_none() || c.kind == ControllerKind::ReplicaSet),
            // `revision-lookup-failed` exactly when a ReplicaSet controller has no `revision`.
            self.missing.revision_lookup_failed
                == replica_set.is_some_and(|c| c.revision.is_none()),
            // A `sample` or a `regarding`, never both.
            !(self.sample.is_some() && self.regarding.is_some()),
            // `owner-lookup-failed` only where an owner lookup is made: the sample Pod's, and the
            // Event's object for `D008` and `D011`.
            !owner_failed || !no_pod || event_lookup,
            // After the latter, `object` and `regarding` name the same Job or ReplicaSet.
            !(owner_failed && event_lookup) || self.object_is_regarding(),
        ];
        if holds.iter().all(|&h| h) {
            Ok(())
        } else {
            Err(Reason::Rule)
        }
    }

    /// Whether `object` and `regarding` name the same Job or ReplicaSet: kind, name and UID.
    fn object_is_regarding(&self) -> bool {
        let Some((name, regarding)) = &self.regarding else {
            return false;
        };
        let same_kind = matches!(
            (regarding.kind, self.target.object_kind()),
            (RegardingKind::Job, ObjectKind::Job)
                | (RegardingKind::ReplicaSet, ObjectKind::ReplicaSet)
        );
        same_kind && *name == self.target.name && regarding.uid == self.target.uid
    }
}

/// `value` as an object, with the count of its keys not in `known` added to `skipped`.
fn fields<'v>(value: &'v Value, known: &[&str], skipped: &mut usize) -> Step<&'v Object> {
    let object = value.as_object().ok_or(Reason::Schema)?;
    *skipped += object
        .keys()
        .filter(|key| !known.contains(&key.as_str()))
        .count();
    Ok(object)
}

fn required<'v>(object: &'v Object, key: &str) -> Step<&'v Value> {
    object.get(key).ok_or(Reason::Schema)
}

fn optional<'v, T>(
    object: &'v Object,
    key: &str,
    read: impl FnOnce(&'v Value) -> Step<T>,
) -> Step<Option<T>> {
    object.get(key).map(read).transpose()
}

/// A string that `check` accepts; anything else is [`Reason::Schema`].
fn checked<T>(value: &Value, check: impl FnOnce(&str) -> Option<T>) -> Step<T> {
    value.as_str().and_then(check).ok_or(Reason::Schema)
}

/// A string of `table`: another string is [`Reason::Vocabulary`], another type
/// [`Reason::Schema`].
fn closed<T: Copy>(value: &Value, table: &[(&str, T)]) -> Step<T> {
    let text = value.as_str().ok_or(Reason::Schema)?;
    lookup(table, text).ok_or(Reason::Vocabulary)
}

/// A JSON integer in `low..=high`.
fn whole(value: &Value, low: u64, high: u64) -> Step<u64> {
    value
        .as_u64()
        .filter(|n| (low..=high).contains(n))
        .ok_or(Reason::Schema)
}

fn revision(value: &Value) -> Step<Revision> {
    value.as_u64().and_then(Revision::new).ok_or(Reason::Schema)
}

fn uid(value: &Value) -> Step<Uid> {
    checked(value, Uid::parse)
}

fn object(value: &Value, skipped: &mut usize) -> Step<Target> {
    let object = fields(value, OBJECT, skipped)?;
    Ok(Target {
        api_version: checked(required(object, "apiVersion")?, ApiVersion::parse)?,
        kind: checked(required(object, "kind")?, Kind::parse)?,
        name: checked(required(object, "name")?, ObjectName::new)?,
        uid: optional(object, "uid", uid)?,
    })
}

/// `facts`, checked in full; only `podsSeen` and `podsSeenIsMinimum` are kept, for the rules.
fn facts(value: &Value, skipped: &mut usize) -> Step<(u64, bool)> {
    let facts = fields(value, FACTS, skipped)?;
    optional(facts, "reason", |v| {
        let text = v.as_str().ok_or(Reason::Schema)?;
        FACT_REASONS
            .contains(&text)
            .then_some(())
            .ok_or(Reason::Vocabulary)
    })?;
    optional(facts, "exitCode", |v| {
        v.as_i64()
            .and_then(|n| i32::try_from(n).ok())
            .ok_or(Reason::Schema)
    })?;
    optional(facts, "container", |v| checked(v, ContainerName::new))?;
    let pods_seen = whole(required(facts, "podsSeen")?, 0, MAX_PODS_SEEN)?;
    let minimum = required(facts, "podsSeenIsMinimum")?
        .as_bool()
        .ok_or(Reason::Schema)?;
    whole(required(facts, "podsNow")?, 0, MAX_PODS_NOW)?;
    Ok((pods_seen, minimum))
}

fn sample(value: &Value, skipped: &mut usize) -> Step<(ObjectName, Sample)> {
    let sample = fields(value, SAMPLE, skipped)?;
    let pod = fields(required(sample, "pod")?, POD, skipped)?;
    let name = checked(required(pod, "name")?, ObjectName::new)?;
    let pod_uid = uid(required(pod, "uid")?)?;
    let controller = optional(sample, "controller", |v| {
        let controller = fields(v, CONTROLLER, skipped)?;
        Ok(SampleController {
            kind: closed(required(controller, "kind")?, &CONTROLLER_KINDS)?,
            uid: uid(required(controller, "uid")?)?,
            revision: optional(controller, "revision", revision)?,
        })
    })?;
    Ok((
        name,
        Sample {
            pod_uid,
            controller,
        },
    ))
}

fn deployment(value: &Value, skipped: &mut usize) -> Step<DeploymentAtDetection> {
    let deployment = fields(value, DEPLOYMENT, skipped)?;
    Ok(DeploymentAtDetection {
        generation: whole(required(deployment, "generation")?, 1, MAX_GENERATION)?,
        revision: revision(required(deployment, "revision")?)?,
    })
}

fn regarding(value: &Value, skipped: &mut usize) -> Step<(ObjectName, Regarding)> {
    let regarding = fields(value, REGARDING, skipped)?;
    let kind = closed(required(regarding, "kind")?, &REGARDING_KINDS)?;
    let name = checked(required(regarding, "name")?, ObjectName::new)?;
    let uid = optional(regarding, "uid", uid)?;
    Ok((name, Regarding { kind, uid }))
}

/// `missing`: a set of at most [`MAX_MISSING`] codes.
fn missing(value: &Value) -> Step<Missing> {
    let codes = value.as_array().ok_or(Reason::Schema)?;
    if codes.len() > MAX_MISSING {
        return Err(Reason::Schema);
    }
    let mut missing = Missing::default();
    for code in codes {
        let flag = match closed(code, &MISSING_CODES)? {
            MissingCode::OwnerLookupFailed => &mut missing.owner_lookup_failed,
            MissingCode::RevisionLookupFailed => &mut missing.revision_lookup_failed,
        };
        // A set: a code twice is refused, as the schema's `listType: set` does.
        if *flag {
            return Err(Reason::Schema);
        }
        *flag = true;
    }
    Ok(missing)
}
