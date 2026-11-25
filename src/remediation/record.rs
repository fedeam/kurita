//! The mapping from one [`Decision`] and its [`RecordContext`] to the body of the Remediation's
//! create (0008 point 2), and the Rust mirror of the schema's CEL rules.
//!
//! The body holds `apiVersion`, `kind`, `metadata.name`, `metadata.namespace` and `spec`, and
//! nothing else: no label, annotation or `ownerReference`. Every value in it is an id of a closed
//! list, a validated name, a UID, a bounded integer or a time; no field holds text. Before the
//! body is returned, [`check`] evaluates every CEL rule of the schema on it, so kurita never
//! sends a body the API server must refuse for a rule; the bounds of the schema hold by the
//! types of the core and of the context, and the one the types do not bound, the number of Pods,
//! is checked here.

use serde_json::{Map, Value, json};

use crate::decision::{
    Decider, Decision, Detection, InspectWhat, MAX_EVICTED_PODS, ManagedBy, Mode, NeedsHumanReason,
    NoneReason, ObjectKind, ObjectRef, Outcome, PreconditionId, PullPolicyFrom, TargetKind,
};

use super::context::{RecordContext, Target};

/// The Remediation's `apiVersion`.
pub const API_VERSION: &str = "kurita.fedeam.com/v1alpha1";

/// The Remediation's `kind`.
pub const KIND: &str = "Remediation";

/// A record's `action`: one id of 0006 §2's vocabulary.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Action {
    /// `none`.
    None,
    /// `needs-human`.
    NeedsHuman,
    /// `inspect`.
    Inspect,
    /// `rollout-undo`.
    RolloutUndo,
    /// `delete-evicted-pods`.
    DeleteEvictedPods,
    /// `raise-memory-limit`.
    RaiseMemoryLimit,
    /// `set-image-pull-policy`.
    SetImagePullPolicy,
}

impl Action {
    /// Every action, in the schema's order.
    pub const ALL: [Action; 7] = [
        Action::None,
        Action::NeedsHuman,
        Action::Inspect,
        Action::RolloutUndo,
        Action::DeleteEvictedPods,
        Action::RaiseMemoryLimit,
        Action::SetImagePullPolicy,
    ];

    /// The id the record carries.
    pub fn id(self) -> &'static str {
        match self {
            Action::None => "none",
            Action::NeedsHuman => "needs-human",
            Action::Inspect => "inspect",
            Action::RolloutUndo => "rollout-undo",
            Action::DeleteEvictedPods => "delete-evicted-pods",
            Action::RaiseMemoryLimit => "raise-memory-limit",
            Action::SetImagePullPolicy => "set-image-pull-policy",
        }
    }

    /// The action of an id, if it is one.
    pub fn parse(id: &str) -> Option<Action> {
        Action::ALL.into_iter().find(|a| a.id() == id)
    }

    /// The action of an outcome.
    pub fn of(outcome: &Outcome) -> Action {
        match outcome {
            Outcome::None(_) => Action::None,
            Outcome::NeedsHuman(_) => Action::NeedsHuman,
            Outcome::Inspect(_) => Action::Inspect,
            Outcome::RolloutUndo(_) => Action::RolloutUndo,
            Outcome::DeleteEvictedPods(_) => Action::DeleteEvictedPods,
            Outcome::RaiseMemoryLimit(_) => Action::RaiseMemoryLimit,
            Outcome::SetImagePullPolicy(_) => Action::SetImagePullPolicy,
        }
    }

    /// Whether a record with this action counts in the budget's windows (0008 point 8): `inspect`
    /// and the acting ids do, `none` and `needs-human` do not.
    pub fn spends_budget(self) -> bool {
        !matches!(self, Action::None | Action::NeedsHuman)
    }
}

/// A record's `reason`, with `none` or `needs-human`.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Reason {
    /// `none{not-reproduced}`.
    NotReproduced,
    /// `none{target-replaced}`.
    TargetReplaced,
    /// `needs-human{no-safe-action}`.
    NoSafeAction,
    /// `needs-human{controller-owned}`.
    ControllerOwned,
    /// `needs-human{cooldown}`.
    Cooldown,
    /// `needs-human{budget}`.
    Budget,
    /// `needs-human{live-differs}`.
    LiveDiffers,
    /// `needs-human{unreadable}`.
    Unreadable,
    /// `needs-human{changed-since-detection}`.
    ChangedSinceDetection,
    /// `needs-human{unconfirmable}`.
    Unconfirmable,
}

impl Reason {
    /// Every reason, in the schema's order.
    pub const ALL: [Reason; 10] = [
        Reason::NotReproduced,
        Reason::TargetReplaced,
        Reason::NoSafeAction,
        Reason::ControllerOwned,
        Reason::Cooldown,
        Reason::Budget,
        Reason::LiveDiffers,
        Reason::Unreadable,
        Reason::ChangedSinceDetection,
        Reason::Unconfirmable,
    ];

    /// The id the record carries.
    pub fn id(self) -> &'static str {
        match self {
            Reason::NotReproduced => "not-reproduced",
            Reason::TargetReplaced => "target-replaced",
            Reason::NoSafeAction => "no-safe-action",
            Reason::ControllerOwned => "controller-owned",
            Reason::Cooldown => "cooldown",
            Reason::Budget => "budget",
            Reason::LiveDiffers => "live-differs",
            Reason::Unreadable => "unreadable",
            Reason::ChangedSinceDetection => "changed-since-detection",
            Reason::Unconfirmable => "unconfirmable",
        }
    }

    /// The reason of an outcome: `none` and `needs-human` have one, the others none.
    pub fn of(outcome: &Outcome) -> Option<Reason> {
        Some(match outcome {
            Outcome::None(NoneReason::NotReproduced) => Reason::NotReproduced,
            Outcome::None(NoneReason::TargetReplaced) => Reason::TargetReplaced,
            Outcome::NeedsHuman(reason) => match reason {
                NeedsHumanReason::NoSafeAction => Reason::NoSafeAction,
                NeedsHumanReason::ControllerOwned => Reason::ControllerOwned,
                NeedsHumanReason::Cooldown => Reason::Cooldown,
                NeedsHumanReason::Budget => Reason::Budget,
                NeedsHumanReason::LiveDiffers => Reason::LiveDiffers,
                NeedsHumanReason::Unreadable => Reason::Unreadable,
                NeedsHumanReason::ChangedSinceDetection => Reason::ChangedSinceDetection,
                NeedsHumanReason::Unconfirmable => Reason::Unconfirmable,
            },
            _ => return None,
        })
    }
}

/// A detection's id.
pub fn detection_id(detection: Detection) -> &'static str {
    match detection {
        Detection::D001 => "D001",
        Detection::D002 => "D002",
        Detection::D003 => "D003",
        Detection::D004 => "D004",
        Detection::D005 => "D005",
        Detection::D006 => "D006",
        Detection::D007 => "D007",
        Detection::D008 => "D008",
        Detection::D009 => "D009",
        Detection::D010 => "D010",
        Detection::D011 => "D011",
        Detection::D012 => "D012",
        Detection::D013 => "D013",
        Detection::D014 => "D014",
    }
}

/// An `inspect.what` id.
pub fn inspect_what_id(what: InspectWhat) -> &'static str {
    match what {
        InspectWhat::PreviousLogs => "previous-logs",
        InspectWhat::PodEvents => "pod-events",
        InspectWhat::Node => "node",
        InspectWhat::Quota => "quota",
        InspectWhat::StorageClass => "storage-class",
        InspectWhat::MetricsApi => "metrics-api",
    }
}

/// The `kind` of an object the outcome names.
pub fn target_kind_id(kind: TargetKind) -> &'static str {
    match kind {
        TargetKind::Pod => "Pod",
        TargetKind::Job => "Job",
        TargetKind::ReplicaSet => "ReplicaSet",
        TargetKind::Deployment => "Deployment",
        TargetKind::PersistentVolumeClaim => "PersistentVolumeClaim",
        TargetKind::HorizontalPodAutoscaler => "HorizontalPodAutoscaler",
    }
}

/// A precondition's id.
pub fn precondition_id(id: PreconditionId) -> &'static str {
    match id {
        PreconditionId::R1 => "R1",
        PreconditionId::R2 => "R2",
        PreconditionId::R3 => "R3",
        PreconditionId::R4 => "R4",
        PreconditionId::R5 => "R5",
        PreconditionId::R6 => "R6",
        PreconditionId::E1 => "E1",
        PreconditionId::E2 => "E2",
        PreconditionId::E3 => "E3",
        PreconditionId::E4 => "E4",
        PreconditionId::C1 => "C1",
        PreconditionId::C2 => "C2",
    }
}

/// A `managedBy` id.
pub fn managed_by_id(managed_by: ManagedBy) -> &'static str {
    match managed_by {
        ManagedBy::Argocd => "argocd",
        ManagedBy::Flux => "flux",
        ManagedBy::Unknown => "unknown",
    }
}

/// The CEL rules of the schema's `spec`, in the schema's order (0008 point 2). [`Rule::cel`] is
/// the text the schema carries, and [`Rule::holds`] its Rust mirror on a `spec`.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Rule {
    /// The `spec` never changes. A create has no old value, so the mirror always holds it.
    Immutable,
    /// `inspect` is set exactly when the action is `inspect`.
    InspectBlock,
    /// `rolloutUndo` is set exactly when the action is `rollout-undo`.
    RolloutUndoBlock,
    /// `deleteEvictedPods` is set exactly when the action is `delete-evicted-pods`.
    DeleteEvictedPodsBlock,
    /// `raiseMemoryLimit` is set exactly when the action is `raise-memory-limit`.
    RaiseMemoryLimitBlock,
    /// `setImagePullPolicy` is set exactly when the action is `set-image-pull-policy`.
    SetImagePullPolicyBlock,
    /// `reason` only with `none` or `needs-human`.
    ReasonOnlyWithoutProposal,
    /// `none` with `not-reproduced` or `target-replaced`.
    NoneReason,
    /// `needs-human` with one of the other eight reasons.
    NeedsHumanReason,
    /// `rollout-undo` for `D001` to `D005` and `D014`.
    RolloutUndoDetections,
    /// `delete-evicted-pods` for no detection (0008 point 5).
    NoDeleteEvictedPods,
    /// `raise-memory-limit` for `D003`.
    RaiseMemoryLimitDetection,
    /// `set-image-pull-policy` for `D002`.
    SetImagePullPolicyDetection,
    /// `inspect.what` by detection.
    InspectWhatByDetection,
    /// `inspect{node}` names a Pod.
    NodeNamesAPod,
    /// `rolloutUndo.toRevision` below `fromRevision`.
    RevisionsDescend,
}

impl Rule {
    /// Every rule, in the schema's order.
    pub const ALL: [Rule; 16] = [
        Rule::Immutable,
        Rule::InspectBlock,
        Rule::RolloutUndoBlock,
        Rule::DeleteEvictedPodsBlock,
        Rule::RaiseMemoryLimitBlock,
        Rule::SetImagePullPolicyBlock,
        Rule::ReasonOnlyWithoutProposal,
        Rule::NoneReason,
        Rule::NeedsHumanReason,
        Rule::RolloutUndoDetections,
        Rule::NoDeleteEvictedPods,
        Rule::RaiseMemoryLimitDetection,
        Rule::SetImagePullPolicyDetection,
        Rule::InspectWhatByDetection,
        Rule::NodeNamesAPod,
        Rule::RevisionsDescend,
    ];

    /// The rule's CEL text, as the schema carries it.
    pub fn cel(self) -> &'static str {
        match self {
            Rule::Immutable => "self == oldSelf",
            Rule::InspectBlock => "has(self.inspect) == (self.action == 'inspect')",
            Rule::RolloutUndoBlock => "has(self.rolloutUndo) == (self.action == 'rollout-undo')",
            Rule::DeleteEvictedPodsBlock => {
                "has(self.deleteEvictedPods) == (self.action == 'delete-evicted-pods')"
            }
            Rule::RaiseMemoryLimitBlock => {
                "has(self.raiseMemoryLimit) == (self.action == 'raise-memory-limit')"
            }
            Rule::SetImagePullPolicyBlock => {
                "has(self.setImagePullPolicy) == (self.action == 'set-image-pull-policy')"
            }
            Rule::ReasonOnlyWithoutProposal => {
                "!has(self.reason) || self.action in ['none', 'needs-human']"
            }
            Rule::NoneReason => {
                "self.action != 'none' || (has(self.reason) && self.reason in \
                 ['not-reproduced', 'target-replaced'])"
            }
            Rule::NeedsHumanReason => {
                "self.action != 'needs-human' || (has(self.reason) && !(self.reason in \
                 ['not-reproduced', 'target-replaced']))"
            }
            Rule::RolloutUndoDetections => {
                "self.action != 'rollout-undo' || self.incident.detection in \
                 ['D001', 'D002', 'D003', 'D004', 'D005', 'D014']"
            }
            Rule::NoDeleteEvictedPods => "self.action != 'delete-evicted-pods'",
            Rule::RaiseMemoryLimitDetection => {
                "self.action != 'raise-memory-limit' || self.incident.detection == 'D003'"
            }
            Rule::SetImagePullPolicyDetection => {
                "self.action != 'set-image-pull-policy' || self.incident.detection == 'D002'"
            }
            Rule::InspectWhatByDetection => {
                "!has(self.inspect) \
                 || (self.inspect.what == 'previous-logs' \
                 && self.incident.detection in ['D001', 'D008']) \
                 || (self.inspect.what == 'pod-events' \
                 && self.incident.detection in ['D002', 'D004', 'D005', 'D006', 'D007']) \
                 || (self.inspect.what == 'node' && self.incident.detection in ['D003', 'D010']) \
                 || (self.inspect.what == 'quota' && self.incident.detection == 'D011') \
                 || (self.inspect.what == 'storage-class' && self.incident.detection == 'D012') \
                 || (self.inspect.what == 'metrics-api' && self.incident.detection == 'D013')"
            }
            Rule::NodeNamesAPod => {
                "!has(self.inspect) || self.inspect.what != 'node' \
                 || self.inspect.object.kind == 'Pod'"
            }
            Rule::RevisionsDescend => {
                "!has(self.rolloutUndo) \
                 || self.rolloutUndo.toRevision < self.rolloutUndo.fromRevision"
            }
        }
    }

    /// The message the API server returns when the rule fails.
    pub fn message(self) -> &'static str {
        match self {
            Rule::Immutable => "spec is immutable",
            Rule::InspectBlock => "inspect is set exactly when action is inspect",
            Rule::RolloutUndoBlock => "rolloutUndo is set exactly when action is rollout-undo",
            Rule::DeleteEvictedPodsBlock => {
                "deleteEvictedPods is set exactly when action is delete-evicted-pods"
            }
            Rule::RaiseMemoryLimitBlock => {
                "raiseMemoryLimit is set exactly when action is raise-memory-limit"
            }
            Rule::SetImagePullPolicyBlock => {
                "setImagePullPolicy is set exactly when action is set-image-pull-policy"
            }
            Rule::ReasonOnlyWithoutProposal => "reason is set only with none or needs-human",
            Rule::NoneReason => "none needs reason not-reproduced or target-replaced",
            Rule::NeedsHumanReason => {
                "needs-human needs a reason other than not-reproduced and target-replaced"
            }
            Rule::RolloutUndoDetections => "rollout-undo is allowed for D001 to D005 and D014",
            Rule::NoDeleteEvictedPods => "delete-evicted-pods is allowed for no detection",
            Rule::RaiseMemoryLimitDetection => "raise-memory-limit is allowed for D003 only",
            Rule::SetImagePullPolicyDetection => "set-image-pull-policy is allowed for D002 only",
            Rule::InspectWhatByDetection => "inspect.what is not allowed for this detection",
            Rule::NodeNamesAPod => "inspect node names a Pod",
            Rule::RevisionsDescend => "rolloutUndo.toRevision is below fromRevision",
        }
    }

    /// The rule's Rust mirror, evaluated on a `spec` as CEL would evaluate it on a create: a
    /// missing field is absent for `has`, and an absent value never satisfies a comparison.
    pub fn holds(self, spec: &Value) -> bool {
        fn text<'v>(value: &'v Value, key: &str) -> Option<&'v str> {
            value.get(key).and_then(Value::as_str)
        }
        let action = text(spec, "action");
        let detection = spec.get("incident").and_then(|i| text(i, "detection"));
        let reason = text(spec, "reason");
        let has = |key: &str| spec.get(key).is_some();
        let is = |id: &str| action == Some(id);
        let detection_in = |ids: &[&str]| detection.is_some_and(|d| ids.contains(&d));
        let inspect = spec.get("inspect");
        let what = inspect.and_then(|i| text(i, "what"));
        match self {
            Rule::Immutable => true,
            Rule::InspectBlock => has("inspect") == is("inspect"),
            Rule::RolloutUndoBlock => has("rolloutUndo") == is("rollout-undo"),
            Rule::DeleteEvictedPodsBlock => has("deleteEvictedPods") == is("delete-evicted-pods"),
            Rule::RaiseMemoryLimitBlock => has("raiseMemoryLimit") == is("raise-memory-limit"),
            Rule::SetImagePullPolicyBlock => {
                has("setImagePullPolicy") == is("set-image-pull-policy")
            }
            Rule::ReasonOnlyWithoutProposal => !has("reason") || is("none") || is("needs-human"),
            Rule::NoneReason => {
                !is("none") || matches!(reason, Some("not-reproduced" | "target-replaced"))
            }
            Rule::NeedsHumanReason => {
                !is("needs-human")
                    || reason.is_some_and(|r| !matches!(r, "not-reproduced" | "target-replaced"))
            }
            Rule::RolloutUndoDetections => {
                !is("rollout-undo")
                    || detection_in(&["D001", "D002", "D003", "D004", "D005", "D014"])
            }
            Rule::NoDeleteEvictedPods => !is("delete-evicted-pods"),
            Rule::RaiseMemoryLimitDetection => !is("raise-memory-limit") || detection_in(&["D003"]),
            Rule::SetImagePullPolicyDetection => {
                !is("set-image-pull-policy") || detection_in(&["D002"])
            }
            Rule::InspectWhatByDetection => match (inspect, what) {
                (None, _) => true,
                (Some(_), Some("previous-logs")) => detection_in(&["D001", "D008"]),
                (Some(_), Some("pod-events")) => {
                    detection_in(&["D002", "D004", "D005", "D006", "D007"])
                }
                (Some(_), Some("node")) => detection_in(&["D003", "D010"]),
                (Some(_), Some("quota")) => detection_in(&["D011"]),
                (Some(_), Some("storage-class")) => detection_in(&["D012"]),
                (Some(_), Some("metrics-api")) => detection_in(&["D013"]),
                (Some(_), _) => false,
            },
            Rule::NodeNamesAPod => match inspect {
                None => true,
                Some(i) => {
                    what != Some("node")
                        || i.get("object").and_then(|o| text(o, "kind")) == Some("Pod")
                }
            },
            Rule::RevisionsDescend => match spec.get("rolloutUndo") {
                None => true,
                Some(undo) => {
                    let revision = |key: &str| undo.get(key).and_then(Value::as_u64);
                    matches!(
                        (revision("fromRevision"), revision("toRevision")),
                        (Some(from), Some(to)) if to < from
                    )
                }
            },
        }
    }
}

/// The mirror of the schema's CEL rules: the first rule a `spec` fails, if any.
pub fn check(spec: &Value) -> Result<(), Rule> {
    match Rule::ALL.into_iter().find(|rule| !rule.holds(spec)) {
        Some(rule) => Err(rule),
        None => Ok(()),
    }
}

/// Why no body is made: nothing is written and nothing is claimed.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Refused {
    /// The Incident, or an object the outcome names, is in another namespace than the record's.
    NamespaceDiffers,
    /// The Incident's object has another kind or UID than the target, the outcome names the
    /// target with another UID or name, or an acting id is about an object that is not the
    /// target Deployment.
    TargetDiffers,
    /// An acting id for a target with no UID (0008 point 2).
    TargetWithoutUid,
    /// A value past a bound of the schema that the types do not enforce.
    OutOfBounds,
    /// The `spec` fails a CEL rule of the schema.
    Rule(Rule),
}

fn in_namespace(object: &ObjectRef, context: &RecordContext) -> Result<(), Refused> {
    if object.namespace == *context.namespace() {
        Ok(())
    } else {
        Err(Refused::NamespaceDiffers)
    }
}

/// The target of an acting id is the Deployment the core identified live by the Incident's
/// `object.uid` (0008 points 2 and 5): it must carry a UID and be a Deployment.
fn acting_target(target: &Target) -> Result<(), Refused> {
    if target.uid.is_none() {
        return Err(Refused::TargetWithoutUid);
    }
    if target.object_kind() != ObjectKind::Deployment {
        return Err(Refused::TargetDiffers);
    }
    Ok(())
}

/// Whether the outcome and the context agree on every object the outcome names.
fn agree(outcome: &Outcome, context: &RecordContext) -> Result<(), Refused> {
    let target = context.target();
    match outcome {
        Outcome::None(_) | Outcome::NeedsHuman(_) => Ok(()),
        Outcome::Inspect(inspect) => {
            let object = &inspect.target;
            in_namespace(object, context)?;
            let same_object =
                target.kind.as_str() == target_kind_id(object.kind) && target.name == object.name;
            if same_object && target.uid.is_some_and(|uid| uid != object.uid) {
                return Err(Refused::TargetDiffers);
            }
            Ok(())
        }
        Outcome::RolloutUndo(undo) => {
            in_namespace(&undo.deployment, context)?;
            acting_target(target)?;
            if target.uid != Some(undo.deployment.uid) || target.name != undo.deployment.name {
                return Err(Refused::TargetDiffers);
            }
            Ok(())
        }
        Outcome::DeleteEvictedPods(delete) => {
            in_namespace(&delete.owner, context)?;
            acting_target(target)?;
            if delete.pods.len() > MAX_EVICTED_PODS {
                return Err(Refused::OutOfBounds);
            }
            Ok(())
        }
        Outcome::RaiseMemoryLimit(_) | Outcome::SetImagePullPolicy(_) => acting_target(target),
    }
}

/// The record's `spec`, before the mirror.
/// The `spec` of the record of `decision`, before any check: [`record`] maps it only when the
/// decision and the context agree, and creates it only when it passes [`check`].
pub(super) fn spec(decision: &Decision, context: &RecordContext) -> Value {
    let outcome = decision.outcome();
    let target = context.target();
    let mut target_json = Map::new();
    target_json.insert("apiVersion".into(), target.api_version.as_str().into());
    target_json.insert("kind".into(), target.kind.as_str().into());
    target_json.insert("name".into(), target.name.as_str().into());
    if let Some(uid) = target.uid {
        target_json.insert("uid".into(), uid.to_string().into());
    }
    let mut spec = Map::new();
    spec.insert(
        "incident".into(),
        json!({
            "name": context.incident().as_str(),
            "uid": context.incident_uid().to_string(),
            "detection": detection_id(decision.detection()),
            "fingerprint": context.fingerprint().to_string(),
        }),
    );
    spec.insert("target".into(), Value::Object(target_json));
    spec.insert("action".into(), Action::of(outcome).id().into());
    let mode = match decision.mode() {
        Mode::Proposed => "proposed",
    };
    spec.insert("mode".into(), mode.into());
    spec.insert(
        "proposedAt".into(),
        context.proposed_at().to_string().into(),
    );
    if let Some(reason) = Reason::of(outcome) {
        spec.insert("reason".into(), reason.id().into());
    }
    match outcome {
        Outcome::None(_) | Outcome::NeedsHuman(_) => {}
        Outcome::Inspect(inspect) => {
            spec.insert(
                "inspect".into(),
                json!({
                    "what": inspect_what_id(inspect.what),
                    "object": {
                        "kind": target_kind_id(inspect.target.kind),
                        "name": inspect.target.name.as_str(),
                        "uid": inspect.target.uid.to_string(),
                    },
                }),
            );
        }
        Outcome::RolloutUndo(undo) => {
            let d = undo.differs;
            let differs: Vec<&str> = [
                (d.image, "image"),
                (d.env, "env"),
                (d.resources, "resources"),
                (d.probes, "probes"),
                (d.command, "command"),
                (d.volumes, "volumes"),
                (d.other, "other"),
            ]
            .into_iter()
            .filter_map(|(set, id)| set.then_some(id))
            .collect();
            spec.insert(
                "rolloutUndo".into(),
                json!({
                    "fromRevision": undo.from_revision.get(),
                    "toRevision": undo.to_revision.get(),
                    "differs": differs,
                }),
            );
        }
        Outcome::DeleteEvictedPods(delete) => {
            let pods: Vec<Value> = delete
                .pods
                .iter()
                .map(|p| json!({"name": p.name.as_str(), "uid": p.uid.to_string()}))
                .collect();
            spec.insert(
                "deleteEvictedPods".into(),
                json!({
                    "owner": {
                        "name": delete.owner.name.as_str(),
                        "uid": delete.owner.uid.to_string(),
                    },
                    "pods": pods,
                }),
            );
        }
        Outcome::RaiseMemoryLimit(raise) => {
            spec.insert(
                "raiseMemoryLimit".into(),
                json!({"container": raise.container.as_str(), "fromBytes": raise.from.get()}),
            );
        }
        Outcome::SetImagePullPolicy(set) => {
            let from = match set.from {
                PullPolicyFrom::Never => "Never",
            };
            spec.insert(
                "setImagePullPolicy".into(),
                json!({"container": set.container.as_str(), "from": from}),
            );
        }
    }
    let preconditions: Vec<Value> = decision
        .preconditions()
        .iter()
        .map(|(id, held)| json!({"id": precondition_id(id), "held": held}))
        .collect();
    spec.insert("preconditions".into(), preconditions.into());
    let decider = match decision.decider() {
        Decider::Table => "table",
    };
    spec.insert("decider".into(), decider.into());
    if let Some(managed_by) = decision.managed_by() {
        spec.insert("managedBy".into(), managed_by_id(managed_by).into());
    }
    Value::Object(spec)
}

/// The body of the Remediation's create for `decision`, or why there is none.
pub fn record(decision: &Decision, context: &RecordContext) -> Result<Value, Refused> {
    agree(decision.outcome(), context)?;
    let spec = spec(decision, context);
    check(&spec).map_err(Refused::Rule)?;
    Ok(json!({
        "apiVersion": API_VERSION,
        "kind": KIND,
        "metadata": {
            "name": context.record_name().as_str(),
            "namespace": context.namespace().as_str(),
        },
        "spec": spec,
    }))
}
