//! The `Proposed` Event (0008 point 10): the body of the one core `v1` Event that shows a
//! proposal to a person, made from the body [`record`](super::record::record) returns.
//!
//! The Event is a notice, never the source of truth: anyone who can create Events in the
//! namespace can write one that looks like it (0006 point 8). It is created once, with a name
//! derived from the record's, and never patched; it has no series.
//!
//! Only a proposal gets one: an Event is made when the record's action spends the budget
//! ([`Action::spends_budget`]), so `inspect` and the acting ids get one, and `none` and
//! `needs-human` get none.
//!
//! The note is one fixed text per action, [`NOTES`], with [`NOTE_COMMON`] and, for `inspect`,
//! one of [`INSPECT_COMMANDS`], filled only with values parsed back into the types that validate
//! them: ids of closed lists, names, UIDs, bounded integers. No text from outside goes in.
//!
//! The fields, against Kubernetes v1.34.0 (commit `f28b4c9efbca5c5c0af716d9f2d5702667ee8a45`):
//! a create of a core `v1` Event runs only the legacy validation
//! (`pkg/apis/core/validation/events.go:41-47`), which, with no `eventTime`, checks only that
//! `involvedObject.namespace` equals the Event's namespace and that the namespace is a DNS-1123
//! subdomain (lines 143-157 and 189-191); the name only has to be a valid path segment
//! (`staging/src/k8s.io/apiserver/pkg/registry/rest/create.go:129-131`). The reference page,
//! `docs/reference/proposed-event.md`, cites the source of each field.
//!
//! Pure like the rest of the module: no I/O, no clock (the time is a parameter).

use serde_json::{Map, Value, json};

use crate::decision::{
    Bytes, ContainerName, Detection, InspectWhat, MAX_EVICTED_PODS, ManagedBy, Namespace,
    ObjectName, PreconditionId, Revision, TargetKind, Uid,
};

use super::context::{ApiVersion, Fingerprint, IncidentName, Kind, Target};
use super::record::{
    API_VERSION, Action, KIND, check, detection_id, inspect_what_id, managed_by_id,
    precondition_id, target_kind_id,
};
use super::time::Time;

/// The Event's `reason`.
pub const EVENT_REASON: &str = "Proposed";

/// The Event's `type`: a proposal is not a warning.
pub const EVENT_TYPE: &str = "Normal";

/// The Event's `source.component`, which `kubectl describe` shows as From.
pub const EVENT_COMPONENT: &str = "kurita";

/// What follows the record's name in the Event's name.
pub const EVENT_NAME_SUFFIX: &str = ".proposed";

/// The longest Event name: the longest record name, `kurita.` (7), 16 hexadecimal digits, `.`
/// and 10 digits, 34 characters, then [`EVENT_NAME_SUFFIX`].
pub const MAX_EVENT_NAME: usize = 34 + EVENT_NAME_SUFFIX.len();

/// The most bytes a note holds: the `NoteLengthLimit` of `events.k8s.io`
/// (`pkg/apis/core/validation/events.go:38`). The legacy validation of a core `v1` create does not
/// apply it; kurita keeps to it so the note fits either API.
pub const NOTE_BYTES: usize = 1024;

/// The name of each detection, as 0006 point 4's table gives it.
pub const DETECTION_NAMES: [(Detection, &str); 14] = [
    (Detection::D001, "Crash loop"),
    (Detection::D002, "Image cannot be pulled"),
    (Detection::D003, "Out of memory"),
    (Detection::D004, "Container cannot be created or started"),
    (Detection::D005, "Pod cannot be scheduled"),
    (Detection::D006, "Probe failures"),
    (Detection::D007, "Volume cannot be attached or mounted"),
    (Detection::D008, "Job failed"),
    (Detection::D009, "Pod evicted"),
    (Detection::D010, "Pod sandbox cannot be created"),
    (Detection::D011, "Workload cannot create Pods or Jobs"),
    (Detection::D012, "Volume claim cannot be provisioned"),
    (Detection::D013, "Autoscaler cannot get metrics"),
    (Detection::D014, "Rollout does not progress"),
];

/// The fixed command of each `inspect.what`, for each kind of `inspect.object` the decision core
/// names with it (0008 point 2: the object the command starts from). Each is read-only, and every
/// value goes inside single quotes: `<namespace>` is the record's namespace, `<name>` and `<uid>`
/// are `inspect.object`'s. The reference page shows the same text.
pub const INSPECT_COMMANDS: [(InspectWhat, TargetKind, &str); 7] = [
    (
        InspectWhat::PreviousLogs,
        TargetKind::Pod,
        "kubectl logs --previous --all-containers --ignore-errors -n '<namespace>' 'pod/<name>'",
    ),
    (
        InspectWhat::PreviousLogs,
        TargetKind::Job,
        "kubectl logs --all-containers --ignore-errors -n '<namespace>' 'job/<name>'",
    ),
    (
        InspectWhat::PodEvents,
        TargetKind::Pod,
        "kubectl get events -n '<namespace>' \
         --field-selector 'involvedObject.name=<name>,involvedObject.uid=<uid>'",
    ),
    (
        InspectWhat::Node,
        TargetKind::Pod,
        "kubectl get -n '<namespace>' 'pod/<name>' \
         -o 'jsonpath={.metadata.uid} {.spec.nodeName}' | { read -r u n; \
         [ \"$u\" = '<uid>' ] && [ -n \"$n\" ] && kubectl describe node \"$n\"; }",
    ),
    (
        InspectWhat::Quota,
        TargetKind::ReplicaSet,
        "kubectl describe -n '<namespace>' 'replicaset/<name>'; \
         kubectl describe resourcequota -n '<namespace>'",
    ),
    (
        InspectWhat::StorageClass,
        TargetKind::PersistentVolumeClaim,
        "kubectl describe -n '<namespace>' 'persistentvolumeclaim/<name>'",
    ),
    (
        InspectWhat::MetricsApi,
        TargetKind::HorizontalPodAutoscaler,
        "kubectl describe -n '<namespace>' 'horizontalpodautoscaler/<name>'",
    ),
];

/// The part of every note after the action's own: the detection, the fingerprint, the
/// preconditions by id, the decider, `managedBy` and the record.
pub const NOTE_COMMON: &str = "Detection <detection> (<detection-name>), fingerprint \
     <fingerprint>. Preconditions passed: <passed>; failed: <failed>. Decider: <decider>. \
     Managed by: <managed-by>. Source of truth: the Remediation <record>.";

/// The note of each action that gets an Event. `<common>` is [`NOTE_COMMON`]; an `inspect` ends
/// with its command, so nothing follows what a person copies.
pub const NOTES: [(Action, &str); 5] = [
    (
        Action::Inspect,
        "Proposed, not run: inspect <what> of <object-kind> uid <object-uid>. <common> \
         To look, run: <command>",
    ),
    (
        Action::RolloutUndo,
        "Proposed, not run: rollout-undo of this Deployment from revision <from-revision> to \
         revision <to-revision>; the two Pod templates differ in: <differs>. <common>",
    ),
    (
        Action::DeleteEvictedPods,
        "Proposed, not run: delete-evicted-pods, <pod-count> evicted Pods of the ReplicaSet \
         <owner-name> (uid <owner-uid>), listed in the record. This cleans up and does not \
         address the cause. <common>",
    ),
    (
        Action::RaiseMemoryLimit,
        "Proposed, not run: raise-memory-limit of container <container> of this Deployment, \
         in the manifest; its limit is <from-bytes> bytes. <common>",
    ),
    (
        Action::SetImagePullPolicy,
        "Proposed, not run: set-image-pull-policy of container <container> of this \
         Deployment, in the manifest, from <from>. <common>",
    ),
];

/// What `<passed>`, `<failed>` and `<differs>` say for an empty list.
const EMPTY_LIST: &str = "none";

/// What `<managed-by>` says when the record has no `managedBy` (0008 point 2: absent when no
/// marker is found).
const NO_MARKER: &str = "no marker found";

const MANAGERS: [ManagedBy; 3] = [ManagedBy::Argocd, ManagedBy::Flux, ManagedBy::Unknown];

/// `rolloutUndo.differs`' ids, in the order the record writes them.
const DIFFERS: [&str; 7] = [
    "image",
    "env",
    "resources",
    "probes",
    "command",
    "volumes",
    "other",
];

/// The Event's name for the record of `incident`: the record's name, then
/// [`EVENT_NAME_SUFFIX`]. A DNS-1123 subdomain of at most [`MAX_EVENT_NAME`] characters, one per
/// record, so a second create of it gets `409 AlreadyExists`.
pub fn event_name(incident: &IncidentName) -> String {
    format!("{}{EVENT_NAME_SUFFIX}", incident.record_name().as_str())
}

/// The body of the `Proposed` Event's create for `record`, a body [`record`](super::record::record)
/// returns, with `time` as its `firstTimestamp` and `lastTimestamp`; or `None`: no Event for a
/// record whose action does not spend the budget (`none`, `needs-human`), and none for a body
/// `record` does not make, one that fails [`check`] or whose values do not parse. An `inspect`
/// whose `what` and `inspect.object.kind` are not a pair of [`INSPECT_COMMANDS`] gets none
/// either: the schema admits any kind with every `what` but `node`, and the decision core makes
/// only those pairs, so no command was written for the others.
///
/// The input is the body kurita sent, which the caller still holds when the create answers, not
/// the object the API server stores: the root must hold exactly `apiVersion`, `kind`, `metadata`
/// and `spec`, and `metadata` exactly `name` and `namespace`. So a Remediation read back from the
/// API server, with its `uid`, `resourceVersion`, `managedFields` or `status`, gets no Event.
pub fn proposed_event(record: &Value, time: Time) -> Option<Value> {
    check(record.get("spec")?).ok()?;
    event_body(record, time)
}

/// [`proposed_event`] without [`check`], so a test can show the note of `delete-evicted-pods`,
/// which the mirror refuses for every detection.
pub(super) fn event_body(record: &Value, time: Time) -> Option<Value> {
    exactly(record, &["apiVersion", "kind", "metadata", "spec"], &[])?;
    if text(record, "apiVersion")? != API_VERSION || text(record, "kind")? != KIND {
        return None;
    }
    let metadata = &record["metadata"];
    exactly(metadata, &["name", "namespace"], &[])?;
    let namespace = Namespace::new(text(metadata, "namespace")?)?;
    let spec = &record["spec"];
    exactly(
        spec,
        &[
            "incident",
            "target",
            "action",
            "mode",
            "proposedAt",
            "preconditions",
            "decider",
        ],
        &[
            "reason",
            "inspect",
            "rolloutUndo",
            "deleteEvictedPods",
            "raiseMemoryLimit",
            "setImagePullPolicy",
            "managedBy",
        ],
    )?;
    let action = Action::parse(text(spec, "action")?)?;
    if !action.spends_budget() || spec.get("reason").is_some() {
        return None;
    }

    let incident = &spec["incident"];
    exactly(incident, &["name", "uid", "detection", "fingerprint"], &[])?;
    let incident_name = IncidentName::parse(text(incident, "name")?)?;
    Uid::parse(text(incident, "uid")?)?;
    let detection_text = text(incident, "detection")?;
    let detection = Detection::ALL
        .into_iter()
        .find(|d| detection_id(*d) == detection_text)?;
    let fingerprint = Fingerprint::parse(text(incident, "fingerprint")?)?;
    let record_name = incident_name.record_name();
    if fingerprint != incident_name.fingerprint() || text(metadata, "name")? != record_name.as_str()
    {
        return None;
    }
    let target = parse_target(&spec["target"])?;
    if text(spec, "mode")? != "proposed" || text(spec, "decider")? != "table" {
        return None;
    }
    Time::parse(text(spec, "proposedAt")?)?;
    let managed_by = match spec.get("managedBy") {
        None => NO_MARKER,
        Some(value) => {
            let id = value.as_str()?;
            managed_by_id(MANAGERS.into_iter().find(|m| managed_by_id(*m) == id)?)
        }
    };
    let (passed, failed) = parse_preconditions(&spec["preconditions"])?;
    let detection_name = DETECTION_NAMES
        .into_iter()
        .find(|(d, _)| *d == detection)?
        .1;

    let common = fill(
        NOTE_COMMON,
        &[
            ("detection", detection_id(detection).to_owned()),
            ("detection-name", detection_name.to_owned()),
            ("fingerprint", fingerprint.to_string()),
            ("passed", passed),
            ("failed", failed),
            ("decider", "table".to_owned()),
            ("managed-by", managed_by.to_owned()),
            ("record", record_name.as_str().to_owned()),
        ],
    )?;
    let mut values = action_values(action, spec, &namespace, &target)?;
    values.push(("common", common));
    let template = NOTES.into_iter().find(|(a, _)| *a == action)?.1;
    let note = fill(template, &values)?;
    // Not reachable: the longest note of each action, at the schema's largest values, is below
    // the bound (`the_longest_note_of_each_action_fits`). Kept so that a longer text added later
    // gives no Event rather than a note past the bound.
    if note.len() > NOTE_BYTES {
        return None;
    }

    let mut involved = Map::new();
    involved.insert("apiVersion".into(), target.api_version.as_str().into());
    involved.insert("kind".into(), target.kind.as_str().into());
    involved.insert("name".into(), target.name.as_str().into());
    involved.insert("namespace".into(), namespace.as_str().into());
    if let Some(uid) = target.uid {
        involved.insert("uid".into(), uid.to_string().into());
    }
    let time = time.to_string();
    Some(json!({
        "apiVersion": "v1",
        "kind": "Event",
        "metadata": {
            "name": event_name(&incident_name),
            "namespace": namespace.as_str(),
        },
        "involvedObject": Value::Object(involved),
        "reason": EVENT_REASON,
        "message": note,
        "type": EVENT_TYPE,
        "source": {"component": EVENT_COMPONENT},
        "firstTimestamp": time,
        "lastTimestamp": time,
        "count": 1,
    }))
}

/// The values of the action's own placeholders, each parsed into the type that validates it.
fn action_values(
    action: Action,
    spec: &Value,
    namespace: &Namespace,
    target: &Target,
) -> Option<Vec<(&'static str, String)>> {
    // An acting id is about the target Deployment, with its UID (0008 points 2 and 5), as
    // `record` requires: a target of another kind, or one without a UID, gets no Event.
    let deployment = target.api_version.as_str() == "apps/v1"
        && target.kind.as_str() == "Deployment"
        && target.uid.is_some();
    match action {
        Action::None | Action::NeedsHuman => None,
        Action::Inspect => {
            let inspect = &spec["inspect"];
            exactly(inspect, &["what", "object"], &[])?;
            let object = &inspect["object"];
            exactly(object, &["kind", "name", "uid"], &[])?;
            let what_text = text(inspect, "what")?;
            let kind_text = text(object, "kind")?;
            let (what, kind, command) = INSPECT_COMMANDS.into_iter().find(|(w, k, _)| {
                inspect_what_id(*w) == what_text && target_kind_id(*k) == kind_text
            })?;
            let name = ObjectName::new(text(object, "name")?)?;
            let uid = Uid::parse(text(object, "uid")?)?;
            // `record` refuses an object of the target's kind and name with another UID than the
            // target's (`TargetDiffers`), and the schema has no rule for it: the note would name
            // one UID and `involvedObject` carry the other.
            let same_object = target.kind.as_str() == kind_text && target.name == name;
            if same_object && target.uid.is_some_and(|target_uid| target_uid != uid) {
                return None;
            }
            let command = fill(
                command,
                &[
                    ("namespace", namespace.as_str().to_owned()),
                    ("name", name.as_str().to_owned()),
                    ("uid", uid.to_string()),
                ],
            )?;
            Some(vec![
                ("what", inspect_what_id(what).to_owned()),
                ("object-kind", target_kind_id(kind).to_owned()),
                ("object-uid", uid.to_string()),
                ("command", command),
            ])
        }
        Action::RolloutUndo if deployment => {
            let undo = &spec["rolloutUndo"];
            exactly(undo, &["fromRevision", "toRevision", "differs"], &[])?;
            let from = Revision::new(undo["fromRevision"].as_u64()?)?;
            let to = Revision::new(undo["toRevision"].as_u64()?)?;
            if to >= from {
                return None;
            }
            let mut ids = Vec::new();
            let mut next = 0;
            for item in undo["differs"].as_array()? {
                let item = item.as_str()?;
                let at = DIFFERS.iter().position(|id| *id == item)?;
                if at < next {
                    return None;
                }
                next = at + 1;
                ids.push(DIFFERS[at]);
            }
            Some(vec![
                ("from-revision", from.get().to_string()),
                ("to-revision", to.get().to_string()),
                ("differs", list(&ids)),
            ])
        }
        Action::DeleteEvictedPods if deployment => {
            let delete = &spec["deleteEvictedPods"];
            exactly(delete, &["owner", "pods"], &[])?;
            let (owner_name, owner_uid) = name_and_uid(&delete["owner"])?;
            let pods = delete["pods"].as_array()?;
            if pods.len() > MAX_EVICTED_PODS {
                return None;
            }
            for pod in pods {
                name_and_uid(pod)?;
            }
            Some(vec![
                ("pod-count", pods.len().to_string()),
                ("owner-name", owner_name.as_str().to_owned()),
                ("owner-uid", owner_uid.to_string()),
            ])
        }
        Action::RaiseMemoryLimit if deployment => {
            let raise = &spec["raiseMemoryLimit"];
            exactly(raise, &["container", "fromBytes"], &[])?;
            let container = ContainerName::new(text(raise, "container")?)?;
            let from = Bytes::new(raise["fromBytes"].as_u64()?)?;
            Some(vec![
                ("container", container.as_str().to_owned()),
                ("from-bytes", from.get().to_string()),
            ])
        }
        Action::SetImagePullPolicy if deployment => {
            let set = &spec["setImagePullPolicy"];
            exactly(set, &["container", "from"], &[])?;
            let container = ContainerName::new(text(set, "container")?)?;
            if text(set, "from")? != "Never" {
                return None;
            }
            Some(vec![
                ("container", container.as_str().to_owned()),
                ("from", "Never".to_owned()),
            ])
        }
        Action::RolloutUndo
        | Action::DeleteEvictedPods
        | Action::RaiseMemoryLimit
        | Action::SetImagePullPolicy => None,
    }
}

fn parse_target(value: &Value) -> Option<Target> {
    exactly(value, &["apiVersion", "kind", "name"], &["uid"])?;
    let uid = match value.get("uid") {
        None => None,
        Some(uid) => Some(Uid::parse(uid.as_str()?)?),
    };
    Some(Target {
        api_version: ApiVersion::parse(text(value, "apiVersion")?)?,
        kind: Kind::parse(text(value, "kind")?)?,
        name: ObjectName::new(text(value, "name")?)?,
        uid,
    })
}

/// The ids of the preconditions that passed and of those that failed, each a list for the note.
/// The record writes each id at most once, in [`PreconditionId::ALL`]'s order; any other list is
/// refused.
fn parse_preconditions(value: &Value) -> Option<(String, String)> {
    let mut passed = Vec::new();
    let mut failed = Vec::new();
    let mut next = 0;
    for item in value.as_array()? {
        exactly(item, &["id", "held"], &[])?;
        let id = text(item, "id")?;
        let at = PreconditionId::ALL
            .iter()
            .position(|p| precondition_id(*p) == id)?;
        if at < next {
            return None;
        }
        next = at + 1;
        let id = precondition_id(PreconditionId::ALL[at]);
        if item["held"].as_bool()? {
            passed.push(id);
        } else {
            failed.push(id);
        }
    }
    Some((list(&passed), list(&failed)))
}

fn name_and_uid(value: &Value) -> Option<(ObjectName, Uid)> {
    exactly(value, &["name", "uid"], &[])?;
    Some((
        ObjectName::new(text(value, "name")?)?,
        Uid::parse(text(value, "uid")?)?,
    ))
}

fn list(ids: &[&str]) -> String {
    if ids.is_empty() {
        EMPTY_LIST.to_owned()
    } else {
        ids.join(", ")
    }
}

fn text<'v>(value: &'v Value, key: &str) -> Option<&'v str> {
    value.get(key)?.as_str()
}

/// `Some` when `value` is an object with every key of `required` and no key outside `required`
/// and `optional`.
fn exactly(value: &Value, required: &[&str], optional: &[&str]) -> Option<()> {
    let map = value.as_object()?;
    let known = map
        .keys()
        .all(|key| required.contains(&key.as_str()) || optional.contains(&key.as_str()));
    let present = required.iter().all(|key| map.contains_key(*key));
    (known && present).then_some(())
}

/// `template` with each `<key>` replaced by its value, in one pass: a value is never read again
/// for a placeholder. `None` for a key with no value or a `<` with no `>`.
pub(super) fn fill(template: &str, values: &[(&str, String)]) -> Option<String> {
    let mut out = String::with_capacity(template.len());
    let mut rest = template;
    while let Some(start) = rest.find('<') {
        out.push_str(&rest[..start]);
        let after = &rest[start + 1..];
        let end = after.find('>')?;
        let key = &after[..end];
        let (_, value) = values.iter().find(|(k, _)| *k == key)?;
        out.push_str(value);
        rest = &after[end + 1..];
    }
    out.push_str(rest);
    Some(out)
}
