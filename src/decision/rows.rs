//! The rows of 0006 §4's catalog. Each row returns its own enum, whose variants are exactly the
//! candidates of that row, so a row cannot return an id the catalog does not list for its
//! detection: the closed list per detection is enforced by the types, and each enum converts into
//! an [`Outcome`] in one place.

use super::check;
use super::ids::{ObjectName, Uid};
use super::incident::{Detection, Incident};
use super::live::{
    ContainerState, LiveAutoscaler, LiveClaim, LiveDeployment, LiveJob, LivePod, LiveReplicaSet,
    Observations, PullPolicy, WaitingReason,
};
use super::outcome::{
    DeleteEvictedPods, Inspect, InspectWhat, NeedsHumanReason, ObjectRef, Outcome, Preconditions,
    PullPolicyFrom, RaiseMemoryLimit, RolloutUndo, SetImagePullPolicy, TargetKind,
};
use super::rules::{self, Rollout, UndoRule};

fn object(incident: &Incident, kind: TargetKind, name: &ObjectName, uid: Uid) -> ObjectRef {
    ObjectRef {
        kind,
        namespace: incident.namespace.clone(),
        name: name.clone(),
        uid,
    }
}

fn pod_ref(incident: &Incident, pod: &LivePod) -> ObjectRef {
    object(incident, TargetKind::Pod, &pod.name, pod.uid)
}

fn inspect(what: InspectWhat, target: ObjectRef) -> Outcome {
    Outcome::Inspect(Inspect { what, target })
}

/// `D001`: `rollout-undo` if R, R5 and R6; else `inspect{previous-logs}`.
pub(crate) enum RowD001 {
    Undo(RolloutUndo),
    PreviousLogs(ObjectRef),
}

/// `D002`: `rollout-undo` if R; `set-image-pull-policy`; else `inspect{pod-events}`.
pub(crate) enum RowD002 {
    Undo(RolloutUndo),
    SetImagePullPolicy(SetImagePullPolicy),
    PodEvents(ObjectRef),
}

/// `D003`: `rollout-undo` if R; `raise-memory-limit`; else `inspect{node}`.
pub(crate) enum RowD003 {
    Undo(RolloutUndo),
    RaiseMemoryLimit(RaiseMemoryLimit),
    Node(ObjectRef),
}

/// `D004` (R, R5 and R6) and `D005` (R): `rollout-undo`; else `inspect{pod-events}`.
pub(crate) enum RowUndoOrEvents {
    Undo(RolloutUndo),
    PodEvents(ObjectRef),
}

/// `D006` (its live check settles the `unconfirmable` case first) and `D007`:
/// `inspect{pod-events}`.
pub(crate) struct RowPodEvents(ObjectRef);

/// `D008`: `inspect{previous-logs}` on the Job.
pub(crate) struct RowD008(ObjectRef);

/// `D009`: `delete-evicted-pods` if E1 to E4; else `needs-human{no-safe-action}`.
pub(crate) enum RowD009 {
    DeleteEvictedPods(DeleteEvictedPods),
    NoSafeAction,
}

/// `D010`: `inspect{node}`.
pub(crate) struct RowD010(ObjectRef);

/// `D011`: `inspect{quota}` on the ReplicaSet with `ReplicaFailure`.
pub(crate) struct RowD011(ObjectRef);

/// `D012`: `inspect{storage-class}` on the claim.
pub(crate) struct RowD012(ObjectRef);

/// `D013`: `inspect{metrics-api}` on the autoscaler.
pub(crate) struct RowD013(ObjectRef);

/// `D014`: `rollout-undo` if R, R5 and R6; `needs-human{controller-owned}`; else
/// `needs-human{no-safe-action}`.
pub(crate) enum RowD014 {
    Undo(RolloutUndo),
    ControllerOwned,
    NoSafeAction,
}

impl From<RowD001> for Outcome {
    fn from(row: RowD001) -> Outcome {
        match row {
            RowD001::Undo(undo) => Outcome::RolloutUndo(undo),
            RowD001::PreviousLogs(pod) => inspect(InspectWhat::PreviousLogs, pod),
        }
    }
}

impl From<RowD002> for Outcome {
    fn from(row: RowD002) -> Outcome {
        match row {
            RowD002::Undo(undo) => Outcome::RolloutUndo(undo),
            RowD002::SetImagePullPolicy(set) => Outcome::SetImagePullPolicy(set),
            RowD002::PodEvents(pod) => inspect(InspectWhat::PodEvents, pod),
        }
    }
}

impl From<RowD003> for Outcome {
    fn from(row: RowD003) -> Outcome {
        match row {
            RowD003::Undo(undo) => Outcome::RolloutUndo(undo),
            RowD003::RaiseMemoryLimit(raise) => Outcome::RaiseMemoryLimit(raise),
            RowD003::Node(pod) => inspect(InspectWhat::Node, pod),
        }
    }
}

impl From<RowUndoOrEvents> for Outcome {
    fn from(row: RowUndoOrEvents) -> Outcome {
        match row {
            RowUndoOrEvents::Undo(undo) => Outcome::RolloutUndo(undo),
            RowUndoOrEvents::PodEvents(pod) => inspect(InspectWhat::PodEvents, pod),
        }
    }
}

impl From<RowPodEvents> for Outcome {
    fn from(row: RowPodEvents) -> Outcome {
        inspect(InspectWhat::PodEvents, row.0)
    }
}

impl From<RowD008> for Outcome {
    fn from(row: RowD008) -> Outcome {
        inspect(InspectWhat::PreviousLogs, row.0)
    }
}

impl From<RowD009> for Outcome {
    fn from(row: RowD009) -> Outcome {
        match row {
            RowD009::DeleteEvictedPods(delete) => Outcome::DeleteEvictedPods(delete),
            RowD009::NoSafeAction => Outcome::NeedsHuman(NeedsHumanReason::NoSafeAction),
        }
    }
}

impl From<RowD010> for Outcome {
    fn from(row: RowD010) -> Outcome {
        inspect(InspectWhat::Node, row.0)
    }
}

impl From<RowD011> for Outcome {
    fn from(row: RowD011) -> Outcome {
        inspect(InspectWhat::Quota, row.0)
    }
}

impl From<RowD012> for Outcome {
    fn from(row: RowD012) -> Outcome {
        inspect(InspectWhat::StorageClass, row.0)
    }
}

impl From<RowD013> for Outcome {
    fn from(row: RowD013) -> Outcome {
        inspect(InspectWhat::MetricsApi, row.0)
    }
}

impl From<RowD014> for Outcome {
    fn from(row: RowD014) -> Outcome {
        match row {
            RowD014::Undo(undo) => Outcome::RolloutUndo(undo),
            RowD014::ControllerOwned => Outcome::NeedsHuman(NeedsHumanReason::ControllerOwned),
            RowD014::NoSafeAction => Outcome::NeedsHuman(NeedsHumanReason::NoSafeAction),
        }
    }
}

/// What a row of a Pod detection works on: the incident, the live data, the confirmed sample Pod,
/// the owner when it is a Deployment identified live by UID (`None` allows no acting candidate),
/// and the rollout when the change since detection found it unchanged (`None` skips the undo).
pub(crate) struct PodRow<'a, 'p> {
    pub(crate) incident: &'a Incident,
    pub(crate) live: &'a Observations,
    pub(crate) pod: &'a LivePod,
    pub(crate) owner: Option<&'a LiveDeployment>,
    pub(crate) rollout: Option<Rollout<'a>>,
    pub(crate) pre: &'p mut Preconditions,
}

impl PodRow<'_, '_> {
    fn undo(&mut self, rule: UndoRule) -> Option<RolloutUndo> {
        let rollout = self.rollout?;
        rules::undo(
            self.incident,
            self.live,
            &rollout,
            rule,
            Some(self.pod),
            self.pre,
        )
    }

    fn pod(&self) -> ObjectRef {
        pod_ref(self.incident, self.pod)
    }

    pub(crate) fn d001(mut self) -> RowD001 {
        match self.undo(UndoRule::Strict) {
            Some(undo) => RowD001::Undo(undo),
            None => RowD001::PreviousLogs(self.pod()),
        }
    }

    pub(crate) fn d002(mut self) -> RowD002 {
        if let Some(undo) = self.undo(UndoRule::R) {
            return RowD002::Undo(undo);
        }
        // A container waiting with `ErrImageNeverPull` shows `D002` now: the waiting reason is
        // the row's live check, so the container named is one that is failing.
        let never = self.owner.and_then(|_| {
            self.pod.containers.iter().find(|c| {
                c.state == ContainerState::Waiting(WaitingReason::ErrImageNeverPull)
                    && c.image_pull_policy == PullPolicy::Never
            })
        });
        match never {
            Some(c) => RowD002::SetImagePullPolicy(SetImagePullPolicy {
                container: c.name.clone(),
                from: PullPolicyFrom::Never,
            }),
            None => RowD002::PodEvents(self.pod()),
        }
    }

    /// Reading: the container named is one the live check confirmed as showing `D003` now, by
    /// kausa's rule ([`check::container_detection`]): its last termination (the current state
    /// when it is terminated, else `lastState.terminated`) is `OOMKilled`. The first such container
    /// with a limit is named, with its live limit as `from` (0006 §4 row `D003`). A container
    /// that is not failing now is never named, whatever its last termination.
    pub(crate) fn d003(mut self) -> RowD003 {
        if let Some(undo) = self.undo(UndoRule::R) {
            return RowD003::Undo(undo);
        }
        let pod = self.pod;
        let oom = self.owner.and_then(|_| {
            pod.containers
                .iter()
                .filter(|c| check::container_detection(pod, c) == Some(Detection::D003))
                .find_map(|c| c.memory_limit.map(|limit| (c, limit)))
        });
        match oom {
            Some((c, from)) => RowD003::RaiseMemoryLimit(RaiseMemoryLimit {
                container: c.name.clone(),
                from,
            }),
            None => RowD003::Node(self.pod()),
        }
    }

    pub(crate) fn d004(mut self) -> RowUndoOrEvents {
        match self.undo(UndoRule::Strict) {
            Some(undo) => RowUndoOrEvents::Undo(undo),
            None => RowUndoOrEvents::PodEvents(self.pod()),
        }
    }

    pub(crate) fn d005(mut self) -> RowUndoOrEvents {
        match self.undo(UndoRule::R) {
            Some(undo) => RowUndoOrEvents::Undo(undo),
            None => RowUndoOrEvents::PodEvents(self.pod()),
        }
    }

    pub(crate) fn pod_events(self) -> RowPodEvents {
        RowPodEvents(self.pod())
    }

    pub(crate) fn d009(self) -> RowD009 {
        match rules::evicted(self.incident, self.live, self.pod, self.owner, self.pre) {
            Some(delete) => RowD009::DeleteEvictedPods(delete),
            None => RowD009::NoSafeAction,
        }
    }

    pub(crate) fn d010(self) -> RowD010 {
        RowD010(self.pod())
    }
}

pub(crate) fn d008(incident: &Incident, job: &LiveJob) -> RowD008 {
    RowD008(object(incident, TargetKind::Job, &job.name, job.uid))
}

pub(crate) fn d011(incident: &Incident, replica_set: &LiveReplicaSet) -> RowD011 {
    RowD011(object(
        incident,
        TargetKind::ReplicaSet,
        &replica_set.name,
        replica_set.uid,
    ))
}

pub(crate) fn d012(incident: &Incident, claim: &LiveClaim) -> RowD012 {
    RowD012(object(
        incident,
        TargetKind::PersistentVolumeClaim,
        &claim.name,
        claim.uid,
    ))
}

pub(crate) fn d013(incident: &Incident, autoscaler: &LiveAutoscaler) -> RowD013 {
    RowD013(object(
        incident,
        TargetKind::HorizontalPodAutoscaler,
        &autoscaler.name,
        autoscaler.uid,
    ))
}

/// `D014`'s row, after its live check and the change since detection.
pub(crate) fn d014(
    incident: &Incident,
    live: &Observations,
    deployment: &LiveDeployment,
    rollout: Option<Rollout<'_>>,
    pre: &mut Preconditions,
) -> RowD014 {
    let undo = rollout.and_then(|r| rules::undo(incident, live, &r, UndoRule::Strict, None, pre));
    match undo {
        Some(undo) => RowD014::Undo(undo),
        None if deployment.controlled => RowD014::ControllerOwned,
        None => RowD014::NoSafeAction,
    }
}
