//! The guards that run before a row's candidates, in 0007 point 1's order: the live check (0006
//! §5), the change since detection (§4), and the proposal budget (§9). Each either lets the
//! decision go on or stops it with a [`Stop`]: a `none` or a `needs-human`, never an action.

use super::ids::Uid;
use super::incident::{ControllerKind, Detection, Incident, ObjectKind, Regarding, RegardingKind};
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
/// table and "a container matches at most one detection"; its `detect_container` and
/// `detect_pod_container`). A container waiting in `CrashLoopBackOff` is `D003` when its last
/// termination is `OOMKilled`, `D004` when it is `StartError`, and `D001` otherwise. A container
/// terminated now is `D003` when killed for memory, and `D001` when it has restarted and ended
/// with any reason but `Completed`, `StartError` included; with no reason it shows nothing. No
/// container of a `Failed` Pod is `D001`.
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
        ContainerState::Terminated(T::Completed | T::Absent) => None,
        ContainerState::Terminated(T::StartError | T::Other) => {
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
/// Returns the Pod and the incident's [`Owner`]. A sample Pod that is gone, or read with another
/// UID, is `none{target-replaced}` before any candidate.
///
/// 0008 point 5: for `D001` to `D005`, a sample Pod that is gone or has another UID gives
/// `none{target-replaced}` before any candidate, since the next candidate would be an `inspect`
/// of that Pod; one that is there but no longer the Deployment's skips the acting candidates
/// ([`Owner::for_acting`]). The same stop applies to every Pod detection.
pub(crate) fn pod<'a>(
    incident: &Incident,
    live: &'a Observations,
    pre: &mut Preconditions,
) -> Result<(&'a LivePod, Owner<'a>), Stop> {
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

/// The incident's owner as the live check found it.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Owner<'a> {
    /// The incident's Deployment, read live with the owner's UID: what the change since detection
    /// compares (0008 point 4 runs it "before any candidate", whatever point 5 finds).
    pub(crate) deployment: Option<&'a LiveDeployment>,
    /// Whether the row may propose an acting id on that Deployment: `false` when 0008 point 5
    /// finds the sample Pod no longer the Deployment's (no acting id, the next candidate).
    pub(crate) acting: bool,
}

impl<'a> Owner<'a> {
    /// The Deployment the row's acting candidates may name, if any.
    pub(crate) fn for_acting(self) -> Option<&'a LiveDeployment> {
        self.deployment.filter(|_| self.acting)
    }
}

/// The incident's owner, identified live from the sample Pod, before any candidate.
///
/// - `D001` to `D005` with a Deployment owner that has a UID (0008 point 5): the Deployment is read
///   live with that UID; another UID or gone is `none{target-replaced}` (0008 point 2), a failed
///   read `needs-human{unreadable}` (0008 point 11). The row may act on it only when the sample
///   Pod is still controlled by a ReplicaSet, listed live, that the Deployment controls.
/// - Any other case: the live Pod's controller must be the one kausa saw (`sample.controller`,
///   kind and UID), when the incident carries it. A Deployment owner with a UID is read live as
///   above, and the Pod must be controlled by a ReplicaSet, listed live, that it controls. A Pod
///   owner must be the sample Pod itself; a ReplicaSet, StatefulSet, DaemonSet or Job owner must
///   be the Pod's controller, by UID. kurita reads none of these kinds, so the row may not act
///   (0008 point 2: an acting id needs a live read of the target's UID).
/// - An owner of any other kind, or without a UID, cannot be identified: no acting id (0008 point
///   2).
///
/// Readings:
/// - "Still controlled by a ReplicaSet" (0008 point 5) is read as the ReplicaSet kausa saw, when
///   the incident carries `sample.controller`: a Pod now controlled by another one gives `None`.
/// - Outside point 5, which 0008 does not cover, a Pod whose controller changed, or that has none
///   any more (orphaned, or released by a label change), is no longer the incident's object's:
///   `none{target-replaced}`, the outcome 0006 §5 gives another UID and §4 an object that is gone.
fn owner<'a>(
    incident: &Incident,
    live: &'a Observations,
    pod: &LivePod,
) -> Result<Owner<'a>, Stop> {
    const NONE: Owner<'static> = Owner {
        deployment: None,
        acting: false,
    };
    let as_seen = incident
        .sample
        .and_then(|s| s.controller)
        .is_none_or(|seen| {
            pod.controller
                .is_some_and(|c| c.kind == seen.kind && c.uid == seen.uid)
        });
    if incident.detection.has_rollout_undo()
        && incident.object.kind == ObjectKind::Deployment
        && let Some(uid) = incident.object.uid
    {
        let deployment = by_uid(&live.deployment, uid, |d| d.uid)?;
        let controlled = controlled_by_deployment(live, pod, uid)?;
        return Ok(Owner {
            deployment: Some(deployment),
            acting: controlled && as_seen,
        });
    }
    if !as_seen {
        return Err(TARGET_REPLACED);
    }
    let Some(uid) = incident.object.uid else {
        return Ok(NONE);
    };
    let controller = match incident.object.kind {
        ObjectKind::Deployment => {
            let deployment = by_uid(&live.deployment, uid, |d| d.uid)?;
            return if controlled_by_deployment(live, pod, uid)? {
                Ok(Owner {
                    deployment: Some(deployment),
                    acting: true,
                })
            } else {
                Err(TARGET_REPLACED)
            };
        }
        ObjectKind::Pod => {
            return if pod.uid == uid {
                Ok(NONE)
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
        | ObjectKind::Other => return Ok(NONE),
    };
    if pod
        .controller
        .is_some_and(|c| c.kind == controller && c.uid == uid)
    {
        Ok(NONE)
    } else {
        Err(TARGET_REPLACED)
    }
}

/// Whether the Pod's controller is a ReplicaSet, listed live, that the Deployment's UID controls.
/// A failed list cannot tell: `needs-human{unreadable}`.
fn controlled_by_deployment(
    live: &Observations,
    pod: &LivePod,
    deployment: Uid,
) -> Result<bool, Stop> {
    let Some(controller) = pod
        .controller
        .filter(|c| c.kind == ControllerKind::ReplicaSet)
    else {
        return Ok(false);
    };
    let Listed::Items(replica_sets) = &live.replica_sets else {
        return Err(UNREADABLE);
    };
    Ok(replica_sets
        .iter()
        .any(|rs| rs.uid == controller.uid && rs.controller_uid == Some(deployment)))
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
/// Reading: the object's UID is optional in the `Incident` spec (0008 point 1). Without it, the
/// object read by name cannot be told from a replacement, so kurita cannot identify it:
/// `needs-human{unconfirmable}` (0006 §5), the closest listed reason, rather than a guess. For
/// `D014`, 0008 point 2 would skip the acting candidates and apply the next one, a `needs-human`
/// too; the live check cannot run first, so the reason is `unconfirmable`.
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

/// An object read by a name the incident gave, checked against each UID the incident carries for
/// it (0008 points 6 and 11: "compares the UID when there is one"). Another UID or gone is
/// `none{target-replaced}`; a failed read is `needs-human{unreadable}`.
fn by_name<T>(
    read: &Read<T>,
    uids: [Option<Uid>; 2],
    uid_of: impl Fn(&T) -> Uid,
) -> Result<&T, Stop> {
    match read {
        Read::Found(object) if uids.iter().flatten().all(|&uid| uid == uid_of(object)) => {
            Ok(object)
        }
        Read::Found(_) | Read::Gone => Err(TARGET_REPLACED),
        Read::Failed => Err(UNREADABLE),
    }
}

/// `D008`: the Job's `Failed` condition (0006 §4, 0008 point 6).
///
/// - A Job that is its own owner (the incident's object is the Job) is read by the owner's name
///   and UID, as 0006 §4 has it: without the object's UID it is `needs-human{unconfirmable}`,
///   whatever `regarding` holds, and a Job of that name with another UID is never named.
/// - A Job with a controller (a CronJob's, a custom resource's) is the one `regarding` names, read
///   by its name ([`by_name`]), its UID compared when there is one (0008 points 6 and 11).
///   Without `regarding` it cannot be identified: `needs-human{unconfirmable}`.
/// - A `regarding` of another kind is `needs-human{unconfirmable}`.
///
/// Readings:
/// - 0008 point 6 changes only `D008` with a controller, so for a Job that is its own owner
///   `regarding` unlocks nothing: it can only stop the decision, by naming another kind or
///   another UID.
/// - 0008 point 6 compares the UID "when there is one", so a Job with a controller named without
///   a UID is read by name alone and gets its `inspect`. 0008 point 2's UID rule is for acting
///   ids, and the row has none.
pub(crate) fn job<'a>(incident: &Incident, live: &'a Observations) -> Result<&'a LiveJob, Stop> {
    let regarding = match incident.regarding {
        Some(r) if r.kind != RegardingKind::Job => return Err(UNCONFIRMABLE),
        regarding => regarding.and_then(|r| r.uid),
    };
    let job = if incident.object.kind == ObjectKind::Job {
        let Some(uid) = incident.object.uid else {
            return Err(UNCONFIRMABLE);
        };
        by_name(&live.job, [Some(uid), regarding], |j| j.uid)?
    } else if incident.regarding.is_some() {
        by_name(&live.job, [regarding, None], |j| j.uid)?
    } else {
        return Err(UNCONFIRMABLE);
    };
    if job.failed {
        Ok(job)
    } else {
        Err(NOT_REPRODUCED)
    }
}

/// `D011`: the `ReplicaFailure` condition on a ReplicaSet (0006 §4, 0008 point 6).
///
/// - The incident's object must be a Deployment or a ReplicaSet; any other owner is
///   `needs-human{unconfirmable}`. A Deployment owner with a UID is read live with it first, as
///   for a Pod detection ([`owner`]).
/// - When `regarding` names a ReplicaSet, that ReplicaSet is read by its name ([`by_name`]), with
///   `regarding`'s UID and, for a ReplicaSet owner, the owner's UID. With a Deployment owner that
///   has a UID, the ReplicaSet's controller must be that UID, else `none{target-replaced}`.
/// - A `regarding` of another kind (a StatefulSet, a DaemonSet, a Job, a CronJob) is
///   `needs-human{unconfirmable}` (0008 point 6).
/// - Without `regarding`, 0006 §4's rule as written: the owner's UID is needed, and the
///   ReplicaSet is the owner itself or one the Deployment's UID controls, from the live list.
///
/// Reading: as for `D008`, a ReplicaSet that `regarding` names without a UID, under an owner
/// without one, is read by name alone and gets its `inspect`.
pub(crate) fn replica_failure<'a>(
    incident: &Incident,
    live: &'a Observations,
) -> Result<&'a LiveReplicaSet, Stop> {
    let kind = incident.object.kind;
    if !matches!(kind, ObjectKind::Deployment | ObjectKind::ReplicaSet) {
        return Err(UNCONFIRMABLE);
    }
    let owner = incident.object.uid;
    if kind == ObjectKind::Deployment
        && let Some(uid) = owner
    {
        by_uid(&live.deployment, uid, |d| d.uid)?;
    }
    let replica_set = match incident.regarding {
        Some(Regarding {
            kind: RegardingKind::ReplicaSet,
            uid,
        }) => {
            let own = owner.filter(|_| kind == ObjectKind::ReplicaSet);
            let replica_set = by_name(&live.replica_set, [uid, own], |rs| rs.uid)?;
            let controlled = match (kind, owner) {
                (ObjectKind::Deployment, Some(deployment)) => {
                    replica_set.controller_uid == Some(deployment)
                }
                _ => true,
            };
            if !controlled {
                return Err(TARGET_REPLACED);
            }
            replica_set
        }
        Some(_) => return Err(UNCONFIRMABLE),
        None => {
            let Some(owner) = owner else {
                return Err(UNCONFIRMABLE);
            };
            let Listed::Items(replica_sets) = &live.replica_sets else {
                return Err(UNREADABLE);
            };
            if kind == ObjectKind::ReplicaSet && !replica_sets.iter().any(|rs| rs.uid == owner) {
                return Err(TARGET_REPLACED);
            }
            return replica_sets
                .iter()
                .filter(|rs| match kind {
                    ObjectKind::ReplicaSet => rs.uid == owner,
                    _ => rs.controller_uid == Some(owner),
                })
                .find(|rs| rs.replica_failure)
                .ok_or(NOT_REPRODUCED);
        }
    };
    if replica_set.replica_failure {
        Ok(replica_set)
    } else {
        Err(NOT_REPRODUCED)
    }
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
    /// The check cannot run: the row's undo candidates are skipped and its next candidate
    /// applies (0008 point 4).
    CannotRun,
}

/// The change since detection, for the rows with a `rollout-undo` candidate (0008 point 4):
/// `D014` compares the live Deployment's generation and revision with the incident's
/// `deployment`; `D001` to `D005` compare the live Deployment's revision with
/// `sample.controller.revision`, and the newest live ReplicaSet's UID with `sample.controller.uid`,
/// never the generation. Any difference is a change (0008 point 4: "the comparison is for
/// equality"). When the incident does not carry the values, or `missing` names a failed lookup,
/// the check cannot run (0008 point 4).
///
/// So for `D001` to `D005` a change that moves only the generation passes: of `replicas` other
/// than to 0, `strategy`, `minReadySeconds`, `progressDeadlineSeconds` or `revisionHistoryLimit`
/// (0008 point 4 names them; 0006's generation check stopped them).
///
/// The check runs on the Deployment the live check read with the owner's UID, whether or not
/// 0008 point 5 lets the row act on it: point 4 runs it "before any candidate".
///
/// Readings:
/// - A value kurita compares that is absent or unread live (the Deployment, its revision, the
///   newest ReplicaSet) is a value the check does not have. Any comparison it can make that
///   differs is a change; when none differs and one cannot be made, the check cannot run, as for
///   a value the incident does not carry. This is the reading that proposes less: a difference
///   is never hidden by a value that is missing elsewhere.
/// - 0008 point 4 names `missing`'s failed lookups for `D001` to `D005`; kurita skips the undo on
///   `D014` too when `missing` names one, the reading that proposes less (the undo is never
///   proposed on values kausa could not look up).
pub(crate) fn change_since_detection(incident: &Incident, rollout: Option<&Rollout<'_>>) -> Change {
    if incident.missing.owner_lookup_failed || incident.missing.revision_lookup_failed {
        return Change::CannotRun;
    }
    let Some(rollout) = rollout else {
        return Change::CannotRun;
    };
    let live_revision = rollout.deployment.revision;
    // Each comparison: `Some(differs)`, or `None` when a value is missing.
    let compared: [Option<bool>; 2] = if incident.detection == Detection::D014 {
        let Some(at) = incident.deployment else {
            return Change::CannotRun;
        };
        [
            Some(rollout.deployment.generation != at.generation),
            live_revision.map(|live| live != at.revision),
        ]
    } else {
        let Some((uid, Some(revision))) = incident
            .sample
            .and_then(|s| s.controller)
            .filter(|c| c.kind == ControllerKind::ReplicaSet)
            .map(|c| (c.uid, c.revision))
        else {
            return Change::CannotRun;
        };
        [
            live_revision.map(|live| live != revision),
            rollout.newest.map(|newest| newest.uid != uid),
        ]
    };
    if compared.contains(&Some(true)) {
        Change::Changed
    } else if compared.contains(&None) {
        Change::CannotRun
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
