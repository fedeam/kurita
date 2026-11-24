//! The outcome: one id of the closed vocabulary of 0006 §2 with its typed parameters, the
//! preconditions with whether each held (§8), and `managed_by` (§6).
//!
//! Only [`decide`](super::decide) makes a [`Decision`]. Nothing here can say that an action is
//! executed or is a candidate for execution: [`Mode`] has one value, `proposed` (0007 point 3).

use super::ids::{Bytes, ContainerName, Namespace, ObjectName, Revision, Uid};
use super::incident::Detection;
use super::live::{Differs, ManagedBy};

/// Why nothing is proposed after the live check.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum NoneReason {
    /// The failure is not seen on the live objects.
    NotReproduced,
    /// The object is gone or has another UID.
    TargetReplaced,
}

/// Why kurita leaves the incident to a person. `policy-missing` is for the planned execution only
/// (0006 §2), so v0.1 has no such value.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum NeedsHumanReason {
    /// No candidate of the row holds.
    NoSafeAction,
    /// A `D014` Deployment with a controller `ownerReference`.
    ControllerOwned,
    /// The fingerprint's budget is spent.
    Cooldown,
    /// The namespace's or the cluster's budget is spent.
    Budget,
    /// The live object shows another detection's failure.
    LiveDiffers,
    /// A read the live check needs was denied or failed.
    Unreadable,
    /// The Deployment changed since the detection.
    ChangedSinceDetection,
    /// kurita cannot identify the object, or no typed field can confirm the failure.
    Unconfirmable,
}

/// What an `inspect` points a person to.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum InspectWhat {
    /// The previous container's logs.
    PreviousLogs,
    /// The Pod's Events.
    PodEvents,
    /// The node of the Pod named, which the command reads from the Pod's `spec.nodeName`; kurita
    /// names the Pod, never a Node.
    Node,
    /// The namespace's quotas.
    Quota,
    /// The claim's storage class.
    StorageClass,
    /// The metrics API.
    MetricsApi,
}

/// The kind of an object the outcome names.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum TargetKind {
    /// A Pod.
    Pod,
    /// A Job.
    Job,
    /// A ReplicaSet.
    ReplicaSet,
    /// A Deployment.
    Deployment,
    /// A PersistentVolumeClaim.
    PersistentVolumeClaim,
    /// A HorizontalPodAutoscaler.
    HorizontalPodAutoscaler,
}

/// An object the outcome names: its kind, namespace, name and UID, all read live.
#[derive(Clone, PartialEq, Eq, Hash, Debug)]
pub struct ObjectRef {
    /// The kind.
    pub kind: TargetKind,
    /// The namespace.
    pub namespace: Namespace,
    /// The name.
    pub name: ObjectName,
    /// The UID.
    pub uid: Uid,
}

/// A Pod named by a `delete-evicted-pods` proposal.
#[derive(Clone, PartialEq, Eq, Hash, Debug)]
pub struct PodRef {
    /// The name.
    pub name: ObjectName,
    /// The UID.
    pub uid: Uid,
}

/// `inspect`: one fixed read-only command for a person, per `what`.
#[derive(Clone, PartialEq, Eq, Hash, Debug)]
pub struct Inspect {
    /// What to look at.
    pub what: InspectWhat,
    /// The object the command is about.
    pub target: ObjectRef,
}

/// `rollout-undo`, proposed only.
#[derive(Clone, PartialEq, Eq, Hash, Debug)]
pub struct RolloutUndo {
    /// The Deployment.
    pub deployment: ObjectRef,
    /// The newest revision, read live (R3); at least 2.
    pub from_revision: Revision,
    /// The previous revision, read live (R4); below `from_revision`.
    pub to_revision: Revision,
    /// What differs between the two templates (R6).
    pub differs: Differs,
}

/// The most Pods one `delete-evicted-pods` names (E4).
pub const MAX_EVICTED_PODS: usize = 20;

/// `delete-evicted-pods`, proposed only.
#[derive(Clone, PartialEq, Eq, Hash, Debug)]
pub struct DeleteEvictedPods {
    /// The ReplicaSet that controls every Pod.
    pub owner: ObjectRef,
    /// The Pods, at most [`MAX_EVICTED_PODS`], the earliest failed first.
    pub pods: Vec<PodRef>,
}

/// `raise-memory-limit`: names the container and its current limit; the new value is a person's.
#[derive(Clone, PartialEq, Eq, Hash, Debug)]
pub struct RaiseMemoryLimit {
    /// The container.
    pub container: ContainerName,
    /// Its current memory limit.
    pub from: Bytes,
}

/// The only `imagePullPolicy` a `set-image-pull-policy` starts from.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum PullPolicyFrom {
    /// `Never`.
    Never,
}

/// `set-image-pull-policy`: names the container and its current policy; the new value is a
/// person's.
#[derive(Clone, PartialEq, Eq, Hash, Debug)]
pub struct SetImagePullPolicy {
    /// The container.
    pub container: ContainerName,
    /// Its current policy.
    pub from: PullPolicyFrom,
}

/// One id of the vocabulary, with its typed parameters.
#[derive(Clone, PartialEq, Eq, Hash, Debug)]
pub enum Outcome {
    /// `none`.
    None(NoneReason),
    /// `needs-human`.
    NeedsHuman(NeedsHumanReason),
    /// `inspect`.
    Inspect(Inspect),
    /// `rollout-undo`.
    RolloutUndo(RolloutUndo),
    /// `delete-evicted-pods`. The id exists because the record's schema keeps it (0008 point 2);
    /// no detection may yield it in v0.1 (0008 point 5), and no path of the decision makes it.
    DeleteEvictedPods(DeleteEvictedPods),
    /// `raise-memory-limit`.
    RaiseMemoryLimit(RaiseMemoryLimit),
    /// `set-image-pull-policy`.
    SetImagePullPolicy(SetImagePullPolicy),
}

impl Outcome {
    /// Whether the id counts as acting (0006 §3): anything but `none`, `needs-human` and
    /// `inspect`, even though v0.1 only proposes it.
    pub fn is_acting(&self) -> bool {
        !matches!(
            self,
            Outcome::None(_) | Outcome::NeedsHuman(_) | Outcome::Inspect(_)
        )
    }

    /// Whether the record counts in the budget's windows (0008 point 8): a proposal, that is
    /// `inspect` or an acting id. `none` and every `needs-human`, `cooldown` and `budget`
    /// included, count in none, so a record that reports a limit never extends it.
    pub fn spends_budget(&self) -> bool {
        self.is_acting() || matches!(self, Outcome::Inspect(_))
    }
}

/// How an outcome is recorded. v0.1 has only `proposed`.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Mode {
    /// Proposed to a person; nothing is changed.
    Proposed,
}

/// What chose the outcome. v0.1 has only the table (0007 point 1).
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Decider {
    /// The rules table.
    Table,
}

/// A v0.1 limit that stopped a proposal, by name (0006 §8).
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Limit {
    /// The proposal budget, of the fingerprint, the namespace or the cluster.
    Budget,
    /// A Deployment with a controller `ownerReference`.
    ControllerOwned,
    /// A change since the detection.
    ChangedSinceDetection,
}

/// The ids of the preconditions (0006 §4).
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug)]
pub enum PreconditionId {
    /// The owner is a ready-to-compare Deployment.
    R1,
    /// The rollout is not complete.
    R2,
    /// The newest ReplicaSet is the Deployment's revision.
    R3,
    /// A previous ReplicaSet exists.
    R4,
    /// The previous ReplicaSet is serving.
    R5,
    /// Only the image differs, with the same repository.
    R6,
    /// The Pod is evicted, not rejected: `D009`'s live check.
    E1,
    /// The Pod's ReplicaSet is the incident's Deployment's. Never evaluated in v0.1.
    E2,
    /// Neither the newest nor a recent eviction. Never evaluated in v0.1.
    E3,
    /// At most 20 Pods. Never evaluated in v0.1.
    E4,
    /// The claim is unbound.
    C1,
    /// The autoscaler cannot get metrics or the scale.
    C2,
}

impl PreconditionId {
    /// Every precondition, in order.
    pub const ALL: [PreconditionId; 12] = [
        PreconditionId::R1,
        PreconditionId::R2,
        PreconditionId::R3,
        PreconditionId::R4,
        PreconditionId::R5,
        PreconditionId::R6,
        PreconditionId::E1,
        PreconditionId::E2,
        PreconditionId::E3,
        PreconditionId::E4,
        PreconditionId::C1,
        PreconditionId::C2,
    ];
}

/// The preconditions the decision evaluated, each with whether it held; at most 12.
#[derive(Clone, Copy, PartialEq, Eq, Default, Debug)]
pub struct Preconditions([Option<bool>; 12]);

impl Preconditions {
    pub(crate) fn record(&mut self, id: PreconditionId, held: bool) -> bool {
        self.0[id as usize] = Some(held);
        held
    }

    /// Whether `id` held, or `None` when it was not evaluated.
    pub fn held(&self, id: PreconditionId) -> Option<bool> {
        self.0[id as usize]
    }

    /// The evaluated preconditions, in id order.
    pub fn iter(&self) -> impl Iterator<Item = (PreconditionId, bool)> + '_ {
        PreconditionId::ALL
            .iter()
            .filter_map(|&id| self.held(id).map(|held| (id, held)))
    }
}

/// What the decision returns for one incident.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Decision {
    pub(crate) detection: Detection,
    pub(crate) outcome: Outcome,
    pub(crate) preconditions: Preconditions,
    pub(crate) managed_by: Option<ManagedBy>,
}

impl Decision {
    /// The incident's detection.
    pub fn detection(&self) -> Detection {
        self.detection
    }

    /// The outcome.
    pub fn outcome(&self) -> &Outcome {
        &self.outcome
    }

    /// The preconditions evaluated, with whether each held.
    pub fn preconditions(&self) -> &Preconditions {
        &self.preconditions
    }

    /// The GitOps tool that manages the target, as the guard input said (0006 §6). Informational
    /// in v0.1: the proposal says that the change belongs in its source.
    pub fn managed_by(&self) -> Option<ManagedBy> {
        self.managed_by
    }

    /// Always `proposed`.
    pub fn mode(&self) -> Mode {
        Mode::Proposed
    }

    /// Always the table.
    pub fn decider(&self) -> Decider {
        Decider::Table
    }

    /// The v0.1 limit that stopped a proposal, if one did.
    pub fn limit(&self) -> Option<Limit> {
        match self.outcome {
            Outcome::NeedsHuman(NeedsHumanReason::Cooldown | NeedsHumanReason::Budget) => {
                Some(Limit::Budget)
            }
            Outcome::NeedsHuman(NeedsHumanReason::ControllerOwned) => Some(Limit::ControllerOwned),
            Outcome::NeedsHuman(NeedsHumanReason::ChangedSinceDetection) => {
                Some(Limit::ChangedSinceDetection)
            }
            _ => None,
        }
    }
}
