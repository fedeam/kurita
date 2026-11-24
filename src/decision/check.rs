//! The guards that run before a row's candidates, in 0007 point 1's order: the live check (0006
//! §5), the change since detection (§4), and the proposal budget (§9). Each either lets the
//! decision go on or stops it with a [`Stop`]: a `none` or a `needs-human`, never an action.

use super::ids::Uid;
use super::incident::{ControllerKind, Detection, Incident, ObjectKind, RegardingKind};
use super::live::{
    AbleToScaleReason, BudgetUse, ClaimPhase, ConditionStatus, ContainerState, Listed,
    LiveAutoscaler, LiveClaim, LiveContainer, LiveDeployment, LiveJob, LivePod, LiveReplicaSet,
    Observations, PodPhase, Progressing, Read, ScalingActiveReason, TerminationReason,
    WaitingReason,
};
use super::outcome::{NeedsHumanReason, NoneReason, Outcome, PreconditionId, Preconditions};
use super::rules::Rollout;

/// The fingerprint's budget: proposals per 6 hours (0006 §9).
pub const PER_FINGERPRINT_PER_6H: u32 = 1;
/// The namespace's budget: proposals per hour (0006 §9).
pub const PER_NAMESPACE_PER_HOUR: u32 = 10;
/// The cluster's budget: proposals per hour (0006 §9).
pub const PER_CLUSTER_PER_HOUR: u32 = 60;

/// A guard's outcome. Its type has no action: a guard can only stop the decision.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Stop {
    None(NoneReason),
    NeedsHuman(GuardReason),
}

/// The `needs-human` reasons a guard gives. `no-safe-action` and `controller-owned` are rows'.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum GuardReason {
    LiveDiffers,
    Unreadable,
    Unconfirmable,
    ChangedSinceDetection,
    Cooldown,
    Budget,
}

impl From<Stop> for Outcome {
    fn from(stop: Stop) -> Outcome {
        match stop {
            Stop::None(reason) => Outcome::None(reason),
            Stop::NeedsHuman(reason) => Outcome::NeedsHuman(match reason {
                GuardReason::LiveDiffers => NeedsHumanReason::LiveDiffers,
                GuardReason::Unreadable => NeedsHumanReason::Unreadable,
                GuardReason::Unconfirmable => NeedsHumanReason::Unconfirmable,
                GuardReason::ChangedSinceDetection => NeedsHumanReason::ChangedSinceDetection,
                GuardReason::Cooldown => NeedsHumanReason::Cooldown,
                GuardReason::Budget => NeedsHumanReason::Budget,
            }),
        }
    }
}

const NOT_REPRODUCED: Stop = Stop::None(NoneReason::NotReproduced);
const TARGET_REPLACED: Stop = Stop::None(NoneReason::TargetReplaced);
const UNREADABLE: Stop = Stop::NeedsHuman(GuardReason::Unreadable);
const UNCONFIRMABLE: Stop = Stop::NeedsHuman(GuardReason::Unconfirmable);

/// The detection a container shows now, by kausa's rule (kausa `docs/reference/rules.md`, the
/// table and "a container matches at most one detection"): `D003` takes precedence over `D001`
/// when the last termination is `OOMKilled`, and `D004` when it is `StartError`.
pub(crate) fn container_detection(pod: &LivePod, container: &LiveContainer) -> Option<Detection> {
    use TerminationReason as T;
    use WaitingReason as W;
    let not_failed = pod.phase != PodPhase::Failed;
    match container.state {
        ContainerState::Waiting(W::CrashLoopBackOff) => match container.last_termination {
            Some(T::OomKilled) => Some(Detection::D003),
            Some(T::StartError) => Some(Detection::D004),
            _ => not_failed.then_some(Detection::D001),
        },
        ContainerState::Waiting(
            W::ErrImagePull | W::ImagePullBackOff | W::InvalidImageName | W::ErrImageNeverPull,
        ) => Some(Detection::D002),
        ContainerState::Waiting(
            W::CreateContainerConfigError | W::CreateContainerError | W::RunContainerError,
        ) => Some(Detection::D004),
        ContainerState::Terminated(T::OomKilled) => Some(Detection::D003),
        ContainerState::Terminated(T::Completed) => None,
        ContainerState::Terminated(T::StartError) => {
            (container.restart_count >= 1 && not_failed).then_some(Detection::D004)
        }
        ContainerState::Terminated(T::Other) => {
            (container.restart_count >= 1 && not_failed).then_some(Detection::D001)
        }
        ContainerState::Waiting(W::Other) | ContainerState::Running | ContainerState::Unknown => {
            None
        }
    }
}

/// Whether a live Pod shows the failure of a detection about Pods now: the "Live check" column
/// of 0006 §4. `false` for the detections that are not about a Pod.
pub(crate) fn shows(pod: &LivePod, detection: Detection) -> bool {
    match detection {
        Detection::D001 | Detection::D002 | Detection::D003 | Detection::D004 => pod
            .containers
            .iter()
            .any(|c| container_detection(pod, c) == Some(detection)),
        Detection::D005 => {
            pod.phase == PodPhase::Pending && pod.pod_scheduled == ConditionStatus::False
        }
        // Only a readiness failure has a typed field: `ready` of a running container.
        Detection::D006 => {
            pod.phase != PodPhase::Failed
                && pod.containers.iter().any(|c| {
                    c.has_readiness_probe && c.state == ContainerState::Running && !c.ready
                })
        }
        // A missing `PodReadyToStartContainers` (before v1.37) is "not True": the check is then
        // the phase and `PodScheduled` alone (0006 §4).
        Detection::D007 | Detection::D010 => {
            pod.phase == PodPhase::Pending
                && pod.pod_scheduled == ConditionStatus::True
                && pod.ready_to_start_containers != ConditionStatus::True
        }
        // E1.
        Detection::D009 => {
            pod.phase == PodPhase::Failed && pod.evicted && !pod.rejected_at_admission
        }
        Detection::D008 | Detection::D011 | Detection::D012 | Detection::D013 | Detection::D014 => {
            false
        }
    }
}

/// The live check of a detection about a Pod (0006 §5): the incident's sample Pod read again by
/// its UID, then the incident's owner identified live ([`owner`]), then the failure.
///
/// Returns the Pod and the owner when it is a Deployment confirmed by UID; `None` for an owner that
/// kurita cannot read, which allows no acting candidate.
pub(crate) fn pod<'a>(
    incident: &Incident,
    live: &'a Observations,
    pre: &mut Preconditions,
) -> Result<(&'a LivePod, Option<&'a LiveDeployment>), Stop> {
    let detection = incident.detection;
    // Without a sample, kurita cannot identify the Pod (0006 §5, "cannot identify the object").
    let Some(sample) = incident.sample else {
        return Err(UNCONFIRMABLE);
    };
    let pod = match &live.pod {
        Read::Found(pod) => pod,
        // Reading: a Pod that is gone was replaced, as 0006 §4 says of a gone claim or
        // autoscaler. Both readings, `target-replaced` and `not-reproduced`, are `none`.
        Read::Gone => return Err(TARGET_REPLACED),
        Read::Failed => return Err(UNREADABLE),
    };
    if pod.uid != sample.pod_uid {
        return Err(TARGET_REPLACED);
    }
    let owner = owner(incident, live, pod)?;
    let seen = shows(pod, detection);
    if detection == Detection::D009 {
        pre.record(PreconditionId::E1, seen);
    }
    if seen {
        return Ok((pod, owner));
    }
    let other = Detection::ALL
        .iter()
        .any(|&d| d != detection && d.is_about_a_pod() && shows(pod, d));
    if other {
        Err(Stop::NeedsHuman(GuardReason::LiveDiffers))
    } else if detection == Detection::D006 {
        // No typed field confirms a liveness or startup probe failure: a Pod without a failing
        // readiness check is unconfirmable, not "not reproduced" (0006 §4 row D006, §5).
        Err(UNCONFIRMABLE)
    } else {
        Err(NOT_REPRODUCED)
    }
}

/// The incident's owner, identified live from the sample Pod, before any candidate (0006 §5,
/// "Another UID": `none{target-replaced}`; a failed read: `needs-human{unreadable}`).
///
/// - The live Pod's controller must be the one kausa saw (`sample.controller`, kind and UID),
///   when the incident carries it.
/// - A Deployment owner with a UID must be read live with that UID, and the Pod must be controlled
///   by a ReplicaSet, listed live, that the Deployment's UID controls. It is then returned: only
///   such an owner allows an acting candidate.
/// - A Pod owner must be the sample Pod itself; a ReplicaSet, StatefulSet, DaemonSet or Job owner
///   must be the Pod's controller, by UID. kurita reads none of these kinds, so they allow no
///   acting candidate.
/// - An owner of any other kind, or without a UID, cannot be identified: no acting candidate, and
///   the row's candidates that act on nothing (an `inspect`) still apply.
///
/// Reading: a Pod whose controller changed, or that has none any more (orphaned, or released by
/// a label change), is no longer the incident's object's: `none{target-replaced}`, the outcome
/// 0006 §5 gives another UID and §4 gives an object that is gone. A Deployment read live with
/// another UID, or gone, is the same case.
fn owner<'a>(
    incident: &Incident,
    live: &'a Observations,
    pod: &LivePod,
) -> Result<Option<&'a LiveDeployment>, Stop> {
    if let Some(seen) = incident.sample.and_then(|s| s.controller) {
        let same = pod
            .controller
            .is_some_and(|c| c.kind == seen.kind && c.uid == seen.uid);
        if !same {
            return Err(TARGET_REPLACED);
        }
    }
    let Some(uid) = incident.object.uid else {
        return Ok(None);
    };
    let controller = match incident.object.kind {
        ObjectKind::Deployment => return deployment_of(live, pod, uid).map(Some),
        ObjectKind::Pod => {
            return if pod.uid == uid {
                Ok(None)
            } else {
                Err(TARGET_REPLACED)
            };
        }
        ObjectKind::ReplicaSet => ControllerKind::ReplicaSet,
        ObjectKind::StatefulSet => ControllerKind::StatefulSet,
        ObjectKind::DaemonSet => ControllerKind::DaemonSet,
        ObjectKind::Job => ControllerKind::Job,
        ObjectKind::CronJob
        | ObjectKind::PersistentVolumeClaim
        | ObjectKind::HorizontalPodAutoscaler
        | ObjectKind::Other => return Ok(None),
    };
    if pod
        .controller
        .is_some_and(|c| c.kind == controller && c.uid == uid)
    {
        Ok(None)
    } else {
        Err(TARGET_REPLACED)
    }
}

/// The incident's Deployment, read live with the owner's UID, and the Pod controlled by one of
/// its ReplicaSets.
fn deployment_of<'a>(
    live: &'a Observations,
    pod: &LivePod,
    uid: Uid,
) -> Result<&'a LiveDeployment, Stop> {
    let deployment = by_uid(&live.deployment, uid, |d| d.uid)?;
    let Some(controller) = pod
        .controller
        .filter(|c| c.kind == ControllerKind::ReplicaSet)
    else {
        return Err(TARGET_REPLACED);
    };
    let Listed::Items(replica_sets) = &live.replica_sets else {
        return Err(UNREADABLE);
    };
    let controlled = replica_sets
        .iter()
        .any(|rs| rs.uid == controller.uid && rs.controller_uid == Some(uid));
    if controlled {
        Ok(deployment)
    } else {
        Err(TARGET_REPLACED)
    }
}

/// An object read by name, checked against the UID it must have.
fn by_uid<T>(read: &Read<T>, uid: Uid, uid_of: impl Fn(&T) -> Uid) -> Result<&T, Stop> {
    match read {
        Read::Found(object) if uid_of(object) == uid => Ok(object),
        Read::Found(_) | Read::Gone => Err(TARGET_REPLACED),
        Read::Failed => Err(UNREADABLE),
    }
}

/// Finds the incident's object among what was read, by kind and UID.
///
/// Reading: ADR 0008 (proposed) makes the object's UID optional in the `Incident` spec. Without
/// it, the object read by name cannot be told from a replacement, so kurita cannot identify it:
/// `needs-human{unconfirmable}` (0006 §5), the closest listed reason, rather than a guess.
fn identify<'a, T>(
    incident: &Incident,
    kind: ObjectKind,
    read: &'a Read<T>,
    uid_of: impl Fn(&T) -> Uid,
) -> Result<&'a T, Stop> {
    if incident.object.kind != kind {
        return Err(UNCONFIRMABLE);
    }
    let Some(uid) = incident.object.uid else {
        return Err(UNCONFIRMABLE);
    };
    by_uid(read, uid, uid_of)
}

/// `D008`: the Job's `Failed` condition, read by the owner's name and UID.
///
/// Reading: only a Job that is its own owner is read. 0006 §4 gives `needs-human{unconfirmable}`
/// for a Job with a controller of any kind; ADR 0008 (proposed) would read the Job that
/// `regarding` names, but it is not accepted, so `regarding` changes nothing here: the reading that
/// proposes less.
pub(crate) fn job<'a>(incident: &Incident, live: &'a Observations) -> Result<&'a LiveJob, Stop> {
    let job = identify(incident, ObjectKind::Job, &live.job, |j| j.uid)?;
    if job.failed {
        Ok(job)
    } else {
        Err(NOT_REPRODUCED)
    }
}

/// `D011`: the `ReplicaFailure` condition on a ReplicaSet the incident's Deployment controls, or
/// on the owner itself when it is a ReplicaSet (0006 §4). Any other owner is unconfirmable.
///
/// Readings: a Deployment owner is read live with its UID first, as for a Pod detection
/// ([`owner`]): another UID or gone is `none{target-replaced}`. When the incident carries
/// `regarding` (ADR 0008 (proposed): the object an Event incident is about), only the ReplicaSet
/// it names, by UID, counts; a `regarding` of another kind, or without a UID, is unconfirmable.
/// Without `regarding`, 0006's rule applies as written.
pub(crate) fn replica_failure<'a>(
    incident: &Incident,
    live: &'a Observations,
) -> Result<&'a LiveReplicaSet, Stop> {
    let kind = incident.object.kind;
    if !matches!(kind, ObjectKind::Deployment | ObjectKind::ReplicaSet) {
        return Err(UNCONFIRMABLE);
    }
    let Some(owner) = incident.object.uid else {
        return Err(UNCONFIRMABLE);
    };
    if kind == ObjectKind::Deployment {
        by_uid(&live.deployment, owner, |d| d.uid)?;
    }
    let only = match incident.regarding {
        None => None,
        Some(regarding) => match (regarding.kind, regarding.uid) {
            (RegardingKind::ReplicaSet, Some(uid)) => Some(uid),
            _ => return Err(UNCONFIRMABLE),
        },
    };
    let Listed::Items(replica_sets) = &live.replica_sets else {
        return Err(UNREADABLE);
    };
    if kind == ObjectKind::ReplicaSet && !replica_sets.iter().any(|rs| rs.uid == owner) {
        return Err(TARGET_REPLACED);
    }
    replica_sets
        .iter()
        .filter(|rs| match kind {
            ObjectKind::ReplicaSet => rs.uid == owner,
            _ => rs.controller_uid == Some(owner),
        })
        .filter(|rs| only.is_none_or(|uid| rs.uid == uid))
        .find(|rs| rs.replica_failure)
        .ok_or(NOT_REPRODUCED)
}

/// `D012`, C1: the claim is `Pending` and its `spec.volumeName` is empty.
pub(crate) fn claim<'a>(
    incident: &Incident,
    live: &'a Observations,
    pre: &mut Preconditions,
) -> Result<&'a LiveClaim, Stop> {
    let claim = identify(
        incident,
        ObjectKind::PersistentVolumeClaim,
        &live.claim,
        |c| c.uid,
    )?;
    let c1 = claim.phase == ClaimPhase::Pending && claim.volume_name_empty;
    if pre.record(PreconditionId::C1, c1) {
        Ok(claim)
    } else {
        Err(NOT_REPRODUCED)
    }
}

/// `D013`, C2: `ScalingActive` `False` with a `FailedGet...Metric` reason, or `AbleToScale`
/// `False` with `FailedGetScale`.
///
/// Reading: `FailedComputeMetricsReplicas`, which kausa also detects, is not a
/// `FailedGet...Metric` reason, so it does not satisfy C2 (0006 §4, C2, as written).
pub(crate) fn autoscaler<'a>(
    incident: &Incident,
    live: &'a Observations,
    pre: &mut Preconditions,
) -> Result<&'a LiveAutoscaler, Stop> {
    let autoscaler = identify(
        incident,
        ObjectKind::HorizontalPodAutoscaler,
        &live.autoscaler,
        |a| a.uid,
    )?;
    let c2 = autoscaler.scaling_active
        == (ConditionStatus::False, ScalingActiveReason::FailedGetMetric)
        || autoscaler.able_to_scale == (ConditionStatus::False, AbleToScaleReason::FailedGetScale);
    if pre.record(PreconditionId::C2, c2) {
        Ok(autoscaler)
    } else {
        Err(NOT_REPRODUCED)
    }
}

/// `D014`: the live Deployment still shows kausa's signal: `Progressing` `False` with
/// `ProgressDeadlineExceeded`, not paused, `observedGeneration` at least `generation`.
///
/// Reading: 0006 §4 names "R1, R2" as `D014`'s live check, but R1 also fails for a Deployment
/// with a controller `ownerReference`, which the row answers with `controller-owned`, a candidate
/// after the live check. So the live check is the failure itself (kausa's `D014` signal, the
/// parts of R1 and R2 that describe it); R1 to R6 are then evaluated for the row's undo.
pub(crate) fn deployment<'a>(
    incident: &Incident,
    live: &'a Observations,
) -> Result<&'a LiveDeployment, Stop> {
    let deployment = identify(incident, ObjectKind::Deployment, &live.deployment, |d| {
        d.uid
    })?;
    let seen = deployment.progressing == Progressing::FalseDeadlineExceeded
        && !deployment.paused
        && deployment
            .observed_generation
            .is_some_and(|observed| observed >= deployment.generation);
    if seen {
        Ok(deployment)
    } else {
        Err(NOT_REPRODUCED)
    }
}

/// The result of the change since detection.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Change {
    /// The values compared are equal: undo candidates may be evaluated.
    Unchanged,
    /// A live value differs: `needs-human{changed-since-detection}` before any candidate.
    Changed,
    /// The check cannot run: the row's undo candidates are skipped (0006 §4, "Until `0008`
    /// lands"; ADR 0008 (proposed), the change check).
    CannotRun,
}

/// The change since detection, for the rows with a `rollout-undo` candidate (ADR 0008 (proposed),
/// the change check): `D014` compares the live Deployment's generation and revision with the
/// incident's `deployment`; `D001` to `D005` compare the live Deployment's revision with
/// `sample.controller.revision`, and the newest live ReplicaSet with `sample.controller.uid`.
///
/// Readings: any difference counts, not only a newer value (0006 §4 says "a newer live value";
/// an older one cannot happen to the same UID, and treating it as a change proposes less). When
/// kausa reports a failed owner or revision lookup, or any value compared is absent or unread
/// (the live Deployment, its revision, the newest ReplicaSet), the check cannot run.
pub(crate) fn change_since_detection(incident: &Incident, rollout: Option<&Rollout<'_>>) -> Change {
    if incident.missing.owner_lookup_failed || incident.missing.revision_lookup_failed {
        return Change::CannotRun;
    }
    let Some(rollout) = rollout else {
        return Change::CannotRun;
    };
    let Some(live_revision) = rollout.deployment.revision else {
        return Change::CannotRun;
    };
    let changed = if incident.detection == Detection::D014 {
        let Some(at) = incident.deployment else {
            return Change::CannotRun;
        };
        rollout.deployment.generation != at.generation || live_revision != at.revision
    } else {
        let Some(controller) = incident
            .sample
            .and_then(|s| s.controller)
            .filter(|c| c.kind == ControllerKind::ReplicaSet)
        else {
            return Change::CannotRun;
        };
        let Some(revision) = controller.revision else {
            return Change::CannotRun;
        };
        let Some(newest) = rollout.newest else {
            return Change::CannotRun;
        };
        live_revision != revision || newest.uid != controller.uid
    };
    if changed {
        Change::Changed
    } else {
        Change::Unchanged
    }
}

/// The proposal budget (0006 §9): the fingerprint's limit gives `cooldown`, the namespace's or the
/// cluster's gives `budget`. When both apply, the fingerprint's is named.
pub(crate) fn budget(used: BudgetUse) -> Result<(), Stop> {
    if used.fingerprint_last_6h >= PER_FINGERPRINT_PER_6H {
        Err(Stop::NeedsHuman(GuardReason::Cooldown))
    } else if used.namespace_last_hour >= PER_NAMESPACE_PER_HOUR
        || used.cluster_last_hour >= PER_CLUSTER_PER_HOUR
    {
        Err(Stop::NeedsHuman(GuardReason::Budget))
    } else {
        Ok(())
    }
}
