//! The exhaustive walk: every detection, against the cartesian product of variations of the live
//! target, the incident's facts, the rollout, the row's own fields and the guards. Every decision
//! must be in [`allowed`]'s table for its detection, keep the invariants of 0006 and 0007, and
//! the walk must reach every allowed outcome except the ones listed as unreachable.

use std::collections::BTreeSet;

use super::allowed::{UNDO_NEEDS_R5_R6, allowed, inspect_target, key};
use super::*;

type Variation = (&'static str, fn(&mut World));

/// Gives the object the detection's live check reads another UID (for `D011`, makes the owner a
/// ReplicaSet with that UID).
fn target_uid(world: &mut World, uid: Uid) {
    match world.incident.detection {
        Detection::D008 => {
            if let Read::Found(job) = &mut world.live.job {
                job.uid = uid;
            }
        }
        Detection::D011 => {
            world.incident.object.kind = ObjectKind::ReplicaSet;
            world.incident.object.uid = Some(uid);
        }
        Detection::D012 => {
            if let Read::Found(claim) = &mut world.live.claim {
                claim.uid = uid;
            }
        }
        Detection::D013 => {
            if let Read::Found(autoscaler) = &mut world.live.autoscaler {
                autoscaler.uid = uid;
            }
        }
        Detection::D014 => world.edit_deployment(|d| d.uid = uid),
        _ => world.edit_pod(move |pod| pod.uid = uid),
    }
}

/// The live target: as it is, gone, replaced, unreadable, healthy, showing another detection,
/// unidentified, or of another kind.
const TARGET: [Variation; 8] = [
    ("target as built", |_| {}),
    ("target gone", |w| match w.incident.detection {
        Detection::D008 => w.live.job = Read::Gone,
        Detection::D011 => target_uid(w, ELSEWHERE),
        Detection::D012 => w.live.claim = Read::Gone,
        Detection::D013 => w.live.autoscaler = Read::Gone,
        Detection::D014 => w.live.deployment = Read::Gone,
        _ => w.live.pod = Read::Gone,
    }),
    ("target replaced", |w| target_uid(w, ELSEWHERE)),
    ("target unreadable", |w| match w.incident.detection {
        Detection::D008 => w.live.job = Read::Failed,
        Detection::D011 => w.live.replica_sets = Listed::Failed,
        Detection::D012 => w.live.claim = Read::Failed,
        Detection::D013 => w.live.autoscaler = Read::Failed,
        Detection::D014 => w.live.deployment = Read::Failed,
        _ => w.live.pod = Read::Failed,
    }),
    ("failure not seen", |w| match w.incident.detection {
        Detection::D008 => {
            if let Read::Found(job) = &mut w.live.job {
                job.failed = false;
            }
        }
        Detection::D011 => w.edit_replica_sets(|sets| {
            sets.iter_mut().for_each(|rs| rs.replica_failure = false);
        }),
        Detection::D012 => {
            if let Read::Found(claim) = &mut w.live.claim {
                claim.phase = ClaimPhase::Bound;
                claim.volume_name_empty = false;
            }
        }
        Detection::D013 => {
            if let Read::Found(autoscaler) = &mut w.live.autoscaler {
                autoscaler.scaling_active = (ConditionStatus::True, ScalingActiveReason::Other);
                autoscaler.able_to_scale = (ConditionStatus::True, AbleToScaleReason::Other);
            }
        }
        Detection::D014 => w.edit_deployment(|d| d.progressing = Progressing::Other),
        _ => w.set_pod(pod_showing(Detection::D014)),
    }),
    ("another detection", |w| {
        let detection = w.incident.detection;
        if is_pod_detection(detection) {
            let other = if detection == Detection::D001 {
                Detection::D005
            } else {
                Detection::D001
            };
            w.set_pod(pod_showing(other));
        }
    }),
    ("object without a UID", |w| w.incident.object.uid = None),
    ("object of another kind", |w| {
        w.incident.object.kind = ObjectKind::StatefulSet;
    }),
];

/// The incident's facts beyond the object.
const FACTS: [Variation; 6] = [
    ("facts as built", |_| {}),
    ("no sample", |w| w.incident.sample = None),
    ("owner lookup failed", |w| {
        w.incident.missing.owner_lookup_failed = true;
    }),
    ("revision changed", |w| {
        if let Some(at) = &mut w.incident.deployment {
            at.revision = revision(2);
        }
        if let Some(Sample {
            controller: Some(controller),
            ..
        }) = &mut w.incident.sample
        {
            controller.revision = Some(revision(2));
        }
    }),
    ("newest ReplicaSet or generation changed", |w| {
        if let Some(at) = &mut w.incident.deployment {
            at.generation = 4;
        }
        if let Some(Sample {
            controller: Some(controller),
            ..
        }) = &mut w.incident.sample
        {
            controller.uid = RS_OLD;
        }
    }),
    ("no values to compare", |w| {
        w.incident.deployment = None;
        if let Some(sample) = &mut w.incident.sample {
            sample.controller = None;
        }
    }),
];

/// The Deployment and its ReplicaSets.
const ROLLOUT: [Variation; 12] = [
    ("rollout as built", |_| {}),
    ("controlled by an operator", |w| {
        w.edit_deployment(|d| d.controlled = true);
    }),
    ("paused", |w| w.edit_deployment(|d| d.paused = true)),
    ("newest available", |w| {
        w.edit_replica_sets(|sets| {
            sets.iter_mut()
                .filter(|rs| rs.uid == RS_NEW)
                .for_each(|rs| rs.available_replicas = 1);
        });
    }),
    ("no previous ReplicaSet", |w| {
        w.edit_replica_sets(|sets| sets.retain(|rs| rs.uid != RS_OLD));
    }),
    ("previous not ready", |w| {
        w.edit_replica_sets(|sets| {
            sets.iter_mut()
                .filter(|rs| rs.uid == RS_OLD)
                .for_each(|rs| rs.ready_replicas = 0);
        });
    }),
    ("env differs too", |w| w.diff().differs.env = true),
    ("templates not compared", |w| w.live.template_diffs.clear()),
    ("templates equal", |w| w.diff().differs = Differs::default()),
    ("ReplicaSets unreadable", |w| {
        w.live.replica_sets = Listed::Failed;
    }),
    ("two newest", |w| {
        w.edit_replica_sets(|sets| sets.push(replica_set(RS_TWIN, "web-twin", 3, 0)));
    }),
    ("Deployment unreadable", |w| {
        if w.incident.detection != Detection::D014 {
            w.live.deployment = Read::Failed;
        }
    }),
];

/// The fields only one row reads.
const ROW: [Variation; 10] = [
    ("row as built", |_| {}),
    ("never pull", |w| {
        w.edit_pod(|pod| {
            pod.phase = PodPhase::Pending;
            pod.containers[0].state = ContainerState::Waiting(WaitingReason::ErrImageNeverPull);
            pod.containers[0].image_pull_policy = PullPolicy::Never;
        });
    }),
    ("no memory limit", |w| {
        w.edit_pod(|pod| pod.containers[0].memory_limit = None);
    }),
    ("terminated by OOM", |w| {
        w.edit_pod(|pod| {
            pod.containers[0].state = ContainerState::Terminated(TerminationReason::OomKilled);
            pod.containers[0].last_termination = None;
        });
    }),
    ("no readiness probe", |w| {
        w.edit_pod(|pod| pod.containers[0].has_readiness_probe = false);
    }),
    ("only the newest eviction", |w| {
        if let Listed::Items(pods) = &mut w.live.pods {
            pods.retain(|p| p.uid == POD);
        }
    }),
    ("21 old evictions", |w| {
        if let Listed::Items(pods) = &mut w.live.pods {
            for i in 0..21u8 {
                let uid = Uid::from_bytes([100 + i; 16]);
                pods.push(evicted(uid, &format!("old-{i}"), 3_600));
            }
        }
    }),
    ("Pod of another ReplicaSet", |w| {
        w.edit_pod(|pod| {
            if let Some(controller) = &mut pod.controller {
                controller.uid = RS_OTHER;
            }
        });
    }),
    ("regarding the previous ReplicaSet", |w| {
        w.incident.regarding = Some(Regarding {
            kind: RegardingKind::ReplicaSet,
            uid: Some(RS_OLD),
        });
    }),
    ("unable to scale", |w| {
        if let Read::Found(autoscaler) = &mut w.live.autoscaler {
            autoscaler.scaling_active = (ConditionStatus::True, ScalingActiveReason::Other);
            autoscaler.able_to_scale = (ConditionStatus::False, AbleToScaleReason::FailedGetScale);
        }
    }),
];

/// The guards.
const GUARDS: [Variation; 4] = [
    ("no budget used", |_| {}),
    ("managed by Argo CD", |w| {
        w.guards.managed_by = Some(ManagedBy::Argocd);
    }),
    ("fingerprint in cooldown", |w| {
        w.guards.budget.fingerprint_last_6h = 1;
        w.guards.managed_by = Some(ManagedBy::Flux);
    }),
    ("namespace budget spent", |w| {
        w.guards.budget.namespace_last_hour = 10;
    }),
];

/// The allowed outcomes the walk cannot reach, with why. Every row whose last candidate is an
/// `inspect`, which always holds once the live check confirmed the failure, never gets to
/// `no-safe-action`. `D006` never gets to `none{not-reproduced}`: only a readiness failure has a
/// typed field, so a Pod that does not show one is `unconfirmable` (the reading in `check::pod`).
const UNREACHABLE: [(Detection, &str); 13] = [
    (Detection::D006, "none:not-reproduced"),
    (Detection::D001, "needs-human:no-safe-action"),
    (Detection::D002, "needs-human:no-safe-action"),
    (Detection::D003, "needs-human:no-safe-action"),
    (Detection::D004, "needs-human:no-safe-action"),
    (Detection::D005, "needs-human:no-safe-action"),
    (Detection::D006, "needs-human:no-safe-action"),
    (Detection::D007, "needs-human:no-safe-action"),
    (Detection::D008, "needs-human:no-safe-action"),
    (Detection::D010, "needs-human:no-safe-action"),
    (Detection::D011, "needs-human:no-safe-action"),
    (Detection::D012, "needs-human:no-safe-action"),
    (Detection::D013, "needs-human:no-safe-action"),
];

/// The target variations under which the failure cannot be confirmed now: facts alone never
/// suffice, so no `inspect` and no acting id (0006 §3).
const UNCONFIRMED: [&str; 4] = [
    "target gone",
    "target replaced",
    "target unreadable",
    "failure not seen",
];

/// The invariants every decision keeps, beyond the table.
fn check_invariants(world: &World, decision: &Decision, path: &str) {
    let detection = world.incident.detection;
    let outcome = decision.outcome();
    assert_eq!(decision.detection(), detection, "{path}");
    assert_eq!(decision.mode(), Mode::Proposed, "{path}");
    assert_eq!(decision.decider(), Decider::Table, "{path}");
    assert_eq!(decision.managed_by(), world.guards.managed_by, "{path}");
    let proposes = outcome.is_acting() || matches!(outcome, Outcome::Inspect(_));
    if proposes {
        assert_eq!(
            world.guards.budget,
            BudgetUse::default(),
            "{path}: over budget"
        );
    }
    let held = |id| decision.preconditions().held(id) == Some(true);
    match outcome {
        Outcome::RolloutUndo(undo) => {
            assert!(undo.to_revision < undo.from_revision, "{path}");
            assert!(undo.from_revision.get() >= 2, "{path}");
            assert!(!undo.differs.is_empty(), "{path}");
            assert_eq!(undo.deployment.kind, TargetKind::Deployment, "{path}");
            assert_eq!(
                Some(undo.deployment.uid),
                world.incident.object.uid,
                "{path}"
            );
            let r = [
                PreconditionId::R1,
                PreconditionId::R2,
                PreconditionId::R3,
                PreconditionId::R4,
            ];
            assert!(r.into_iter().all(held), "{path}: R");
            if UNDO_NEEDS_R5_R6.contains(&detection) {
                assert!(
                    held(PreconditionId::R5) && held(PreconditionId::R6),
                    "{path}"
                );
                assert_eq!(undo.differs, image_only(), "{path}");
            }
        }
        Outcome::DeleteEvictedPods(delete) => {
            assert!(!delete.pods.is_empty(), "{path}");
            assert!(delete.pods.len() <= MAX_EVICTED_PODS, "{path}");
            assert!(
                delete.pods.iter().all(|p| p.uid != POD),
                "{path}: the newest"
            );
            assert_eq!(delete.owner.kind, TargetKind::ReplicaSet, "{path}");
            let e = [
                PreconditionId::E1,
                PreconditionId::E2,
                PreconditionId::E3,
                PreconditionId::E4,
            ];
            assert!(e.into_iter().all(held), "{path}: E");
        }
        Outcome::Inspect(inspect) => {
            assert_eq!(inspect.target.kind, inspect_target(detection), "{path}");
        }
        Outcome::RaiseMemoryLimit(_) | Outcome::SetImagePullPolicy(_) => {}
        Outcome::None(_) | Outcome::NeedsHuman(_) => {}
    }
}

#[test]
fn every_decision_of_the_walk_is_allowed_for_its_detection() {
    let mut decisions = 0usize;
    for detection in Detection::ALL {
        let allowed = allowed(detection);
        let mut reached = BTreeSet::new();
        for target in TARGET {
            for facts in FACTS {
                for rollout in ROLLOUT {
                    for row in ROW {
                        for guards in GUARDS {
                            let mut world = World::new(detection);
                            // The target last, so that no other variation shows the failure
                            // again after "failure not seen".
                            for (_, edit) in [facts, rollout, row, guards, target] {
                                edit(&mut world);
                            }
                            let decision = world.decide();
                            let path = format!(
                                "{detection:?} / {} / {} / {} / {} / {}",
                                target.0, facts.0, rollout.0, row.0, guards.0
                            );
                            let id = key(decision.outcome());
                            assert!(allowed.contains(&id), "{path}: {id} is not allowed");
                            check_invariants(&world, &decision, &path);
                            if UNCONFIRMED.contains(&target.0) {
                                let outcome = decision.outcome();
                                assert!(
                                    !outcome.is_acting() && inspected(outcome).is_none(),
                                    "{path}: proposed without the failure seen live"
                                );
                            }
                            reached.insert(id);
                            decisions += 1;
                        }
                    }
                }
            }
        }
        let expected: BTreeSet<&str> = allowed
            .iter()
            .copied()
            .filter(|id| !UNREACHABLE.contains(&(detection, *id)))
            .collect();
        assert_eq!(reached, expected, "{detection:?}: reached outcomes");
    }
    assert_eq!(
        decisions,
        Detection::ALL.len()
            * TARGET.len()
            * FACTS.len()
            * ROLLOUT.len()
            * ROW.len()
            * GUARDS.len()
    );
}

#[test]
fn the_unreachable_list_names_only_allowed_outcomes() {
    for (detection, id) in UNREACHABLE {
        assert!(allowed(detection).contains(&id), "{detection:?}: {id}");
    }
}
