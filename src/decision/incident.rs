//! The typed facts of one kausa incident that the decision uses.
//!
//! A subset of the `Incident` spec of 0008 point 1, not what kausa sends today; change it when
//! 0008 changes the `Incident` spec. The detection selects the row, and the other facts name
//! the objects to check and carry the values of the change since detection. The fingerprint, the
//! times, the counts and the container name are not here: the decision does not use them, and the
//! part that writes the record takes them from the incident itself. No field holds text.

use super::ids::{Namespace, Revision, Uid};

/// kausa's detections (kausa `docs/reference/rules.md`).
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug)]
pub enum Detection {
    /// Crash loop.
    D001,
    /// Image cannot be pulled.
    D002,
    /// Out of memory.
    D003,
    /// Container cannot be created or started.
    D004,
    /// Pod cannot be scheduled.
    D005,
    /// Probe failures.
    D006,
    /// Volume cannot be attached or mounted.
    D007,
    /// Job failed.
    D008,
    /// Pod evicted.
    D009,
    /// Pod sandbox cannot be created.
    D010,
    /// Workload cannot create Pods or Jobs.
    D011,
    /// Volume claim cannot be provisioned.
    D012,
    /// Autoscaler cannot get metrics.
    D013,
    /// Rollout does not progress.
    D014,
}

impl Detection {
    /// Every detection, in order.
    pub const ALL: [Detection; 14] = [
        Detection::D001,
        Detection::D002,
        Detection::D003,
        Detection::D004,
        Detection::D005,
        Detection::D006,
        Detection::D007,
        Detection::D008,
        Detection::D009,
        Detection::D010,
        Detection::D011,
        Detection::D012,
        Detection::D013,
        Detection::D014,
    ];

    /// The detections whose live check reads a Pod.
    pub(crate) fn is_about_a_pod(self) -> bool {
        matches!(
            self,
            Detection::D001
                | Detection::D002
                | Detection::D003
                | Detection::D004
                | Detection::D005
                | Detection::D006
                | Detection::D007
                | Detection::D009
                | Detection::D010
        )
    }

    /// The rows with a `rollout-undo` candidate, where the change since detection runs before
    /// any candidate (0008 point 4).
    pub(crate) fn has_rollout_undo(self) -> bool {
        matches!(
            self,
            Detection::D001
                | Detection::D002
                | Detection::D003
                | Detection::D004
                | Detection::D005
                | Detection::D014
        )
    }
}

/// The kind of the incident's object, kausa's top-level owner. The part that parses the incident
/// maps `apiVersion` and `kind` to this enum; any other pair is [`ObjectKind::Other`].
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum ObjectKind {
    /// `apps/v1` Deployment.
    Deployment,
    /// `apps/v1` ReplicaSet with no controller kausa could follow.
    ReplicaSet,
    /// `apps/v1` StatefulSet.
    StatefulSet,
    /// `apps/v1` DaemonSet.
    DaemonSet,
    /// `batch/v1` Job.
    Job,
    /// `batch/v1` CronJob.
    CronJob,
    /// `v1` Pod, its own owner.
    Pod,
    /// `v1` PersistentVolumeClaim.
    PersistentVolumeClaim,
    /// `autoscaling/v2` HorizontalPodAutoscaler.
    HorizontalPodAutoscaler,
    /// Anything else, a custom resource among them.
    Other,
}

/// The incident's object: kausa's top-level owner. Its name is what the part that reads the
/// cluster uses to find it; the decision needs only its kind and UID.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct IncidentObject {
    /// The kind.
    pub kind: ObjectKind,
    /// The UID, optional in the `Incident` spec.
    pub uid: Option<Uid>,
}

/// The kind of the sample Pod's controller, as kausa read it.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum ControllerKind {
    /// A ReplicaSet.
    ReplicaSet,
    /// A Job.
    Job,
    /// A StatefulSet.
    StatefulSet,
    /// A DaemonSet.
    DaemonSet,
    /// Anything else.
    Other,
}

/// The sample Pod's controller at detection time.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct SampleController {
    /// Its kind.
    pub kind: ControllerKind,
    /// Its UID.
    pub uid: Uid,
    /// Its revision, for a ReplicaSet only.
    pub revision: Option<Revision>,
}

/// One Pod kausa saw failing, and its controller.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Sample {
    /// The Pod's UID.
    pub pod_uid: Uid,
    /// The Pod's controller, when kausa found one.
    pub controller: Option<SampleController>,
}

/// The Deployment's generation and revision when kausa detected a `D014`.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct DeploymentAtDetection {
    /// `metadata.generation`, at least 1.
    pub generation: u64,
    /// The `deployment.kubernetes.io/revision` annotation.
    pub revision: Revision,
}

/// The kind of the object an Event incident is about.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum RegardingKind {
    /// A Job.
    Job,
    /// A ReplicaSet.
    ReplicaSet,
    /// A StatefulSet.
    StatefulSet,
    /// A DaemonSet.
    DaemonSet,
    /// A CronJob.
    CronJob,
    /// A PersistentVolumeClaim.
    PersistentVolumeClaim,
    /// A HorizontalPodAutoscaler.
    HorizontalPodAutoscaler,
}

/// The object an Event incident is about, when it is not a Pod (0008 point 6). Its name is what
/// the part that reads the cluster uses to read it (`Observations::job` for a Job,
/// `Observations::replica_set` for a ReplicaSet); the decision needs only its kind and UID.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Regarding {
    /// Its kind.
    pub kind: RegardingKind,
    /// Its UID, when the Event has one; compared when present (0008 point 11).
    pub uid: Option<Uid>,
}

/// What kausa could not look up when it detected the incident.
#[derive(Clone, Copy, PartialEq, Eq, Default, Debug)]
pub struct Missing {
    /// The walk up the owners failed.
    pub owner_lookup_failed: bool,
    /// The ReplicaSet's revision could not be read.
    pub revision_lookup_failed: bool,
}

/// The facts of one incident that the decision uses.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Incident {
    /// The detection: it selects the row.
    pub detection: Detection,
    /// The namespace, from the incident's metadata.
    pub namespace: Namespace,
    /// The top-level owner.
    pub object: IncidentObject,
    /// One Pod kausa saw failing, for the detections about Pods.
    pub sample: Option<Sample>,
    /// The Deployment's generation and revision at detection time, for `D014` only.
    pub deployment: Option<DeploymentAtDetection>,
    /// The object an Event incident is about.
    pub regarding: Option<Regarding>,
    /// What kausa could not look up.
    pub missing: Missing,
}
