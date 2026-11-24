//! The preconditions of 0006 §4 that a row's candidates need: R1 to R6 for `rollout-undo`, E2 to
//! E4 for `delete-evicted-pods`. E1, C1 and C2 are part of the live check ([`check`](super::check)).
//! Every precondition is evaluated on live data only and recorded with whether it held.

use super::check::shows;
use super::incident::{ControllerKind, Detection, Incident, ObjectKind};
use super::live::{
    Listed, LiveDeployment, LivePod, LiveReplicaSet, Observations, Progressing, Read,
};
use super::outcome::{
    DeleteEvictedPods, MAX_EVICTED_PODS, ObjectRef, PodRef, PreconditionId, Preconditions,
    RolloutUndo, TargetKind,
};

/// E3's window, kausa's: no Pod that failed less than 10 minutes ago (0006 §4, E3).
pub const RECENT_EVICTION_SECONDS: u64 = 600;

/// The incident's Deployment, read live, with its newest and previous ReplicaSets.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Rollout<'a> {
    pub(crate) deployment: &'a LiveDeployment,
    /// The ReplicaSet with the highest revision among those the Deployment controls; `None` when
    /// the list failed, none has a revision, or two share the highest.
    pub(crate) newest: Option<&'a LiveReplicaSet>,
    /// The ReplicaSet with the highest revision below the newest's (R4), by the same rule.
    pub(crate) previous: Option<&'a LiveReplicaSet>,
}

/// The ReplicaSet with the unique highest revision.
///
/// Reading: 0006 §4 assumes one newest and one previous ReplicaSet. Two with the same revision are
/// not a state the Deployment controller makes; kurita cannot tell which one is meant, so it names
/// neither, and R2 to R6 fail (the reading that proposes less).
fn unique_highest<'a>(
    replica_sets: impl Iterator<Item = &'a LiveReplicaSet>,
) -> Option<&'a LiveReplicaSet> {
    let mut best: Option<&LiveReplicaSet> = None;
    let mut tied = false;
    for rs in replica_sets {
        let Some(revision) = rs.revision else {
            continue;
        };
        match best.and_then(|b| b.revision) {
            Some(top) if revision < top => {}
            Some(top) if revision == top => tied = true,
            _ => {
                best = Some(rs);
                tied = false;
            }
        }
    }
    if tied { None } else { best }
}

/// The incident's Deployment and its ReplicaSets, when the incident's owner is a Deployment with a
/// UID and the live Deployment has that UID. `None` otherwise: no undo can be evaluated.
pub(crate) fn rollout<'a>(incident: &Incident, live: &'a Observations) -> Option<Rollout<'a>> {
    if incident.object.kind != ObjectKind::Deployment {
        return None;
    }
    let uid = incident.object.uid?;
    let Read::Found(deployment) = &live.deployment else {
        return None;
    };
    if deployment.uid != uid {
        return None;
    }
    let (newest, previous) = match &live.replica_sets {
        Listed::Items(replica_sets) => {
            let owned = || {
                replica_sets
                    .iter()
                    .filter(|rs| rs.controller_uid == Some(deployment.uid))
            };
            let newest = unique_highest(owned());
            let previous = newest
                .and_then(|n| n.revision)
                .and_then(|top| unique_highest(owned().filter(|rs| rs.revision < Some(top))));
            (newest, previous)
        }
        Listed::Failed => (None, None),
    };
    Some(Rollout {
        deployment,
        newest,
        previous,
    })
}

/// Which preconditions an undo of the row needs.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum UndoRule {
    /// R1 to R6: `D001`, `D004` and `D014` (0007 point 5).
    Strict,
    /// R1 to R4, "if R": `D002`, `D003` and `D005`, as 0006 §4 writes them; 0007 point 5 amends
    /// only the other three rows.
    R,
}

/// Evaluates R1 to R4, and R5 and R6 for a strict row, records each, and returns the undo when
/// the row's rule holds.
///
/// `failing` is the live sample Pod of a Pod detection (`None` for `D014`); with the Pods listed by
/// the newest ReplicaSet's UID it is where R2 looks for a Pod that shows the detection now.
///
/// Reading: an undo needs `differs`, and a template comparison that shows nothing changed has
/// nothing to undo, so a row "if R" also needs the newest and previous templates compared, with
/// at least one field different. 0006 §2 requires `differs` on every `rollout-undo`.
pub(crate) fn undo(
    incident: &Incident,
    live: &Observations,
    rollout: &Rollout<'_>,
    rule: UndoRule,
    failing: Option<&LivePod>,
    pre: &mut Preconditions,
) -> Option<RolloutUndo> {
    let detection = incident.detection;
    let deployment = rollout.deployment;
    let newest = rollout.newest;
    let previous = rollout.previous;

    let r1 = !deployment.controlled
        && !deployment.paused
        && deployment
            .observed_generation
            .is_some_and(|observed| observed >= deployment.generation);

    let progressing = match detection {
        Detection::D014 => deployment.progressing == Progressing::FalseDeadlineExceeded,
        _ => matches!(
            deployment.progressing,
            Progressing::TrueRollingOut | Progressing::FalseDeadlineExceeded
        ),
    };
    let r2 = progressing
        && newest.is_some_and(|n| {
            n.available_replicas == 0
                && (!detection.is_about_a_pod() || shows_under(live, failing, n, detection))
        });

    let r3 = newest.is_some_and(|n| n.revision.is_some() && n.revision == deployment.revision);
    let r4 = previous.is_some();
    let r = [
        pre.record(PreconditionId::R1, r1),
        pre.record(PreconditionId::R2, r2),
        pre.record(PreconditionId::R3, r3),
        pre.record(PreconditionId::R4, r4),
    ]
    .iter()
    .all(|&held| held);

    let (newest, previous) = (newest?, previous?);
    let diff = live
        .template_diffs
        .iter()
        .find(|d| d.newer == newest.uid && d.older == previous.uid);
    let holds = match rule {
        UndoRule::Strict => {
            let r5 = pre.record(PreconditionId::R5, previous.ready_replicas >= 1);
            let r6 = pre.record(
                PreconditionId::R6,
                diff.is_some_and(|d| {
                    d.differs.is_image_only() && d.same_containers && d.same_repositories
                }),
            );
            r && r5 && r6
        }
        UndoRule::R => r && diff.is_some_and(|d| !d.differs.is_empty()),
    };
    if !holds {
        return None;
    }
    Some(RolloutUndo {
        deployment: ObjectRef {
            kind: TargetKind::Deployment,
            namespace: incident.namespace.clone(),
            name: deployment.name.clone(),
            uid: deployment.uid,
        },
        from_revision: newest.revision?,
        to_revision: previous.revision?,
        differs: diff?.differs,
    })
}

/// Whether a Pod controlled by `replica_set` shows the detection now: the sample Pod, or one of
/// the Pods listed by their controller's UID (R2).
fn shows_under(
    live: &Observations,
    failing: Option<&LivePod>,
    replica_set: &LiveReplicaSet,
    detection: Detection,
) -> bool {
    let listed = match &live.pods {
        Listed::Items(pods) => pods.as_slice(),
        Listed::Failed => &[],
    };
    failing
        .into_iter()
        .chain(listed)
        .any(|pod| controlled_by(pod, replica_set) && shows(pod, detection))
}

fn controlled_by(pod: &LivePod, replica_set: &LiveReplicaSet) -> bool {
    pod.controller
        .is_some_and(|c| c.kind == ControllerKind::ReplicaSet && c.uid == replica_set.uid)
}

/// E2 to E4 for a `D009` whose live check (E1) held, recorded; the proposal when all three hold.
///
/// Readings:
/// - E2 needs the incident's owner to be a Deployment with a UID, and the sample Pod's controller
///   to be a ReplicaSet, read live, that the Deployment controls. An unreadable list fails E2.
/// - E3 looks at the Pods listed by that ReplicaSet's UID that pass E1. Every Pod tied with the
///   latest failure time is excluded, and so is every Pod with no failure time, or one less than
///   10 minutes before the observations (a time after them included). An unreadable list fails E3.
/// - E4 fails when more than 20 Pods remain; kurita does not pick 20 of them (0006 §4: "at most 20
///   Pods per action" bounds the action, it does not choose).
pub(crate) fn evicted(
    incident: &Incident,
    live: &Observations,
    pod: &LivePod,
    pre: &mut Preconditions,
) -> Option<DeleteEvictedPods> {
    let owner = pod
        .controller
        .filter(|c| c.kind == ControllerKind::ReplicaSet)
        .and_then(|c| match &live.replica_sets {
            Listed::Items(replica_sets) => replica_sets.iter().find(|rs| rs.uid == c.uid),
            Listed::Failed => None,
        });
    let deployment = (incident.object.kind == ObjectKind::Deployment)
        .then_some(incident.object.uid)
        .flatten();
    let owner = owner.filter(|rs| deployment.is_some() && rs.controller_uid == deployment);
    let e2 = pre.record(PreconditionId::E2, owner.is_some());

    let eligible: Option<Vec<&LivePod>> = match (&live.pods, owner) {
        (Listed::Items(pods), Some(owner)) => {
            let evicted: Vec<(&LivePod, u64)> = pods
                .iter()
                .filter(|p| controlled_by(p, owner) && shows(p, Detection::D009))
                .filter_map(|p| p.failed_at.map(|t| (p, t)))
                .collect();
            let latest = evicted.iter().map(|&(_, t)| t).max();
            let mut eligible: Vec<(&LivePod, u64)> = evicted
                .into_iter()
                .filter(|&(_, t)| Some(t) != latest)
                .filter(|&(_, t)| {
                    live.observed_at
                        .checked_sub(t)
                        .is_some_and(|age| age >= RECENT_EVICTION_SECONDS)
                })
                .collect();
            eligible.sort_by_key(|&(p, t)| (t, p.uid));
            Some(eligible.into_iter().map(|(p, _)| p).collect())
        }
        _ => None,
    };
    let e3 = pre.record(
        PreconditionId::E3,
        eligible.as_ref().is_some_and(|e| !e.is_empty()),
    );
    let pods = eligible?;
    let e4 = pre.record(PreconditionId::E4, pods.len() <= MAX_EVICTED_PODS);
    if !(e2 && e3 && e4) {
        return None;
    }
    let owner = owner?;
    Some(DeleteEvictedPods {
        owner: ObjectRef {
            kind: TargetKind::ReplicaSet,
            namespace: incident.namespace.clone(),
            name: owner.name.clone(),
            uid: owner.uid,
        },
        pods: pods
            .into_iter()
            .map(|p| PodRef {
                name: p.name.clone(),
                uid: p.uid,
            })
            .collect(),
    })
}
