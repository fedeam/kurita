//! kurita's typed live observations of the objects involved, and the guard inputs.
//!
//! The part that reads the cluster fills these with the verbs of 0006 §11 and maps every string
//! it reads (a waiting reason, a condition's reason) to an enum, so that nothing here is text. A
//! read the caller did not make, or that was denied or failed, is [`Read::Failed`] or
//! [`Listed::Failed`]: the decision treats it as missing data.

use super::ids::{Bytes, ContainerName, ObjectName, Revision, Uid};
use super::incident::ControllerKind;

/// The result of reading one object by name.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Read<T> {
    /// The object as read.
    Found(T),
    /// The API server answered that it does not exist.
    Gone,
    /// The read was denied, failed, or was not made.
    Failed,
}

/// The result of a `list`.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Listed<T> {
    /// The objects listed.
    Items(Vec<T>),
    /// The list was denied, failed, or was not made.
    Failed,
}

/// A condition's `status`, or its absence.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum ConditionStatus {
    /// `True`.
    True,
    /// `False`.
    False,
    /// `Unknown`.
    Unknown,
    /// The condition is not there.
    Absent,
}

/// A Pod's `status.phase`.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum PodPhase {
    /// `Pending`.
    Pending,
    /// `Running`.
    Running,
    /// `Succeeded`.
    Succeeded,
    /// `Failed`.
    Failed,
    /// `Unknown`, or absent.
    Unknown,
}

/// A waiting container's reason.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum WaitingReason {
    /// `CrashLoopBackOff`.
    CrashLoopBackOff,
    /// `ErrImagePull`.
    ErrImagePull,
    /// `ImagePullBackOff`.
    ImagePullBackOff,
    /// `InvalidImageName`.
    InvalidImageName,
    /// `ErrImageNeverPull`.
    ErrImageNeverPull,
    /// `CreateContainerConfigError`.
    CreateContainerConfigError,
    /// `CreateContainerError`.
    CreateContainerError,
    /// `RunContainerError`.
    RunContainerError,
    /// Any other reason (`ContainerCreating`, `PodInitializing`, ...), or none.
    Other,
}

/// A terminated container's reason.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum TerminationReason {
    /// `Completed`.
    Completed,
    /// `OOMKilled`.
    OomKilled,
    /// `StartError`.
    StartError,
    /// Any other reason (`Error`, `ContainerCannotRun`, an empty one, ...).
    Other,
    /// No reason.
    Absent,
}

/// A container's current state.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum ContainerState {
    /// Waiting, with its reason.
    Waiting(WaitingReason),
    /// Running.
    Running,
    /// Terminated, with its reason.
    Terminated(TerminationReason),
    /// No state reported.
    Unknown,
}

/// A container's `imagePullPolicy`.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum PullPolicy {
    /// `Always`.
    Always,
    /// `IfNotPresent`.
    IfNotPresent,
    /// `Never`.
    Never,
}

/// One container of a live Pod: its status joined with the spec fields the rows read. Init
/// containers are included, in the Pod's order.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct LiveContainer {
    /// The name, for the manifest proposals.
    pub name: ContainerName,
    /// `state`.
    pub state: ContainerState,
    /// `lastState.terminated.reason`, when there is one.
    pub last_termination: Option<TerminationReason>,
    /// `restartCount`.
    pub restart_count: u32,
    /// `ready`.
    pub ready: bool,
    /// The spec has a readiness probe.
    pub has_readiness_probe: bool,
    /// The memory limit, when one is set.
    pub memory_limit: Option<Bytes>,
    /// `imagePullPolicy`.
    pub image_pull_policy: PullPolicy,
}

/// A Pod's controller `ownerReference`.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct PodController {
    /// Its kind.
    pub kind: ControllerKind,
    /// Its UID.
    pub uid: Uid,
}

/// A live Pod.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct LivePod {
    /// `metadata.uid`.
    pub uid: Uid,
    /// `metadata.name`, carried to the outcome only.
    pub name: ObjectName,
    /// The controller `ownerReference`, if any.
    pub controller: Option<PodController>,
    /// `status.phase`.
    pub phase: PodPhase,
    /// `status.reason` is `Evicted`.
    pub evicted: bool,
    /// `status.message` starts with `Pod was rejected:`. The reader compares the prefix and keeps
    /// nothing else of the message (0006 §4, E1).
    pub rejected_at_admission: bool,
    /// The `PodScheduled` condition.
    pub pod_scheduled: ConditionStatus,
    /// The `PodReadyToStartContainers` condition (may be absent before Kubernetes v1.37).
    pub ready_to_start_containers: ConditionStatus,
    /// The containers, init containers included.
    pub containers: Vec<LiveContainer>,
}

/// A Deployment's `Progressing` condition, by status and reason.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Progressing {
    /// `True` with `NewReplicaSetCreated`, `FoundNewReplicaSet` or `ReplicaSetUpdated`.
    TrueRollingOut,
    /// `False` with `ProgressDeadlineExceeded`.
    FalseDeadlineExceeded,
    /// Any other status or reason (`True` with `NewReplicaSetAvailable`, for example).
    Other,
    /// The condition is not there.
    Absent,
}

/// A live Deployment.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct LiveDeployment {
    /// `metadata.uid`.
    pub uid: Uid,
    /// `metadata.name`, carried to the outcome only.
    pub name: ObjectName,
    /// It has a controller `ownerReference` (an operator's).
    pub controlled: bool,
    /// `spec.paused`.
    pub paused: bool,
    /// `metadata.generation`.
    pub generation: u64,
    /// `status.observedGeneration`, when present.
    pub observed_generation: Option<u64>,
    /// The `deployment.kubernetes.io/revision` annotation, when present and an integer.
    pub revision: Option<Revision>,
    /// The `Progressing` condition.
    pub progressing: Progressing,
}

/// A live ReplicaSet.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct LiveReplicaSet {
    /// `metadata.uid`.
    pub uid: Uid,
    /// `metadata.name`, carried to the outcome only.
    pub name: ObjectName,
    /// The UID of its controller `ownerReference`, if any.
    pub controller_uid: Option<Uid>,
    /// The `deployment.kubernetes.io/revision` annotation, when present and an integer.
    pub revision: Option<Revision>,
    /// `status.availableReplicas`.
    pub available_replicas: u32,
    /// `status.readyReplicas`.
    pub ready_replicas: u32,
    /// The `ReplicaFailure` condition is `True`.
    pub replica_failure: bool,
}

/// The fields in which two Pod templates differ (`differs` of 0006 §2).
#[derive(Clone, Copy, PartialEq, Eq, Hash, Default, Debug)]
pub struct Differs {
    /// A container's `image`.
    pub image: bool,
    /// `env` or `envFrom`.
    pub env: bool,
    /// `resources`.
    pub resources: bool,
    /// A probe.
    pub probes: bool,
    /// `command` or `args`.
    pub command: bool,
    /// `volumes` or `volumeMounts`.
    pub volumes: bool,
    /// Anything else.
    pub other: bool,
}

impl Differs {
    /// Nothing differs.
    pub fn is_empty(self) -> bool {
        self == Differs::default()
    }

    /// Only the image differs.
    pub fn is_image_only(self) -> bool {
        self == Differs {
            image: true,
            ..Differs::default()
        }
    }
}

/// The comparison of two ReplicaSets' Pod templates, without the `pod-template-hash` label, made
/// by the part that reads them.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct TemplateDiff {
    /// The UID of the ReplicaSet with the higher revision.
    pub newer: Uid,
    /// The UID of the ReplicaSet with the lower revision.
    pub older: Uid,
    /// What differs.
    pub differs: Differs,
    /// Containers and init containers have the same names in the same order.
    pub same_containers: bool,
    /// Each image keeps its repository.
    pub same_repositories: bool,
}

/// A live Job.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct LiveJob {
    /// `metadata.uid`.
    pub uid: Uid,
    /// `metadata.name`, carried to the outcome only.
    pub name: ObjectName,
    /// The `Failed` condition is `True`.
    pub failed: bool,
}

/// A claim's `status.phase`.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum ClaimPhase {
    /// `Pending`.
    Pending,
    /// `Bound`.
    Bound,
    /// `Lost`, or absent.
    Other,
}

/// A live PersistentVolumeClaim.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct LiveClaim {
    /// `metadata.uid`.
    pub uid: Uid,
    /// `metadata.name`, carried to the outcome only.
    pub name: ObjectName,
    /// `status.phase`.
    pub phase: ClaimPhase,
    /// `spec.volumeName` is empty or absent.
    pub volume_name_empty: bool,
}

/// The reason of an autoscaler's `ScalingActive` condition.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum ScalingActiveReason {
    /// One of `FailedGetResourceMetric`, `FailedGetContainerResourceMetric`,
    /// `FailedGetPodsMetric`, `FailedGetObjectMetric`, `FailedGetExternalMetric`.
    FailedGetMetric,
    /// Any other reason.
    Other,
}

/// The reason of an autoscaler's `AbleToScale` condition.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum AbleToScaleReason {
    /// `FailedGetScale`.
    FailedGetScale,
    /// Any other reason.
    Other,
}

/// A live HorizontalPodAutoscaler.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct LiveAutoscaler {
    /// `metadata.uid`.
    pub uid: Uid,
    /// `metadata.name`, carried to the outcome only.
    pub name: ObjectName,
    /// The `ScalingActive` condition's status and reason.
    pub scaling_active: (ConditionStatus, ScalingActiveReason),
    /// The `AbleToScale` condition's status and reason.
    pub able_to_scale: (ConditionStatus, AbleToScaleReason),
}

/// Everything kurita read live for one incident. Each detection uses only some fields; the others
/// are ignored, and are [`Read::Failed`] or [`Listed::Failed`] when the caller did not read them.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Observations {
    /// The incident's sample Pod, read by name.
    pub pod: Read<LivePod>,
    /// The incident's Deployment.
    pub deployment: Read<LiveDeployment>,
    /// The ReplicaSets of the namespace.
    pub replica_sets: Listed<LiveReplicaSet>,
    /// The ReplicaSet an Event incident's `regarding` names, read by that name (`D011`).
    pub replica_set: Read<LiveReplicaSet>,
    /// The Pods listed by their controller's UID (R2).
    pub pods: Listed<LivePod>,
    /// Template comparisons between ReplicaSets, keyed by their UIDs.
    pub template_diffs: Vec<TemplateDiff>,
    /// The incident's Job: the one `regarding` names when the incident carries it, else the
    /// incident's object (`D008`).
    pub job: Read<LiveJob>,
    /// The incident's claim.
    pub claim: Read<LiveClaim>,
    /// The incident's autoscaler.
    pub autoscaler: Read<LiveAutoscaler>,
}

/// Which GitOps tool manages the target (0006 §6), found by the walk up the owner chain.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum ManagedBy {
    /// Argo CD.
    Argocd,
    /// Flux.
    Flux,
    /// A marker that names no tool, or an owner the walk could not read.
    Unknown,
}

/// The proposals already recorded in each window of the budget (0006 §9), counted by the part
/// that reads the Remediations: each record at its `metadata.creationTimestamp`, never at its
/// `proposedAt` (0008 point 8).
///
/// Only records for which [`Outcome::spends_budget`](super::Outcome::spends_budget) holds are
/// counted: for a listed record, an `action` other than `none` and `needs-human`, and a record
/// whose `action` cannot be read or is not known counts (0008 point 8).
#[derive(Clone, Copy, PartialEq, Eq, Default, Debug)]
pub struct BudgetUse {
    /// For this incident's namespace and fingerprint together, in the last 6 hours (0008 point 8:
    /// never by the fingerprint alone).
    pub fingerprint_last_6h: u32,
    /// In this namespace, in the last hour.
    pub namespace_last_hour: u32,
    /// In the cluster, in the last hour.
    pub cluster_last_hour: u32,
}

/// The guard inputs. There is no opt-in: v0.1 executes nothing and has none (0006 §7).
#[derive(Clone, Copy, PartialEq, Eq, Default, Debug)]
pub struct Guards {
    /// The proposal budget already used.
    pub budget: BudgetUse,
    /// The GitOps tool that manages the target, absent when no marker was found.
    pub managed_by: Option<ManagedBy>,
}
