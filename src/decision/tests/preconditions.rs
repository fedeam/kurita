//! Each precondition of 0006 §4, holding and failing, and what it records.

use super::*;

use PreconditionId as P;

/// What `D001` proposes when its undo does not hold.
fn previous_logs() -> Option<(InspectWhat, TargetKind, Uid)> {
    Some((InspectWhat::PreviousLogs, TargetKind::Pod, POD))
}

fn held(world: &World, id: PreconditionId) -> Option<bool> {
    world.decide().preconditions().held(id)
}

/// Checks that `world` (a `D001`) gives no undo, and that `id` was evaluated and failed.
fn fails(world: &World, id: PreconditionId, why: &str) {
    let decision = world.decide();
    assert_eq!(inspected(decision.outcome()), previous_logs(), "{why}");
    assert_eq!(decision.preconditions().held(id), Some(false), "{why}");
}

// R1 to R6, for `rollout-undo`.

#[test]
fn r1_needs_an_unowned_unpaused_and_observed_deployment() {
    let base = World::new(Detection::D001);
    assert_eq!(held(&base, P::R1), Some(true));

    let mut world = base.clone();
    world.deployment().controlled = true;
    fails(&world, P::R1, "controlled");
    let mut world = base.clone();
    world.deployment().paused = true;
    fails(&world, P::R1, "paused");
    let mut world = base.clone();
    world.deployment().observed_generation = Some(4);
    fails(&world, P::R1, "not observed yet");
    let mut world = base.clone();
    world.deployment().observed_generation = None;
    fails(&world, P::R1, "never observed");
    let mut world = base;
    world.deployment().observed_generation = Some(6);
    assert_eq!(held(&world, P::R1), Some(true), "observed past it");
}

#[test]
fn r2_needs_a_rollout_whose_newest_replica_set_has_nothing_available() {
    let base = World::new(Detection::D001);
    assert_eq!(held(&base, P::R2), Some(true));

    for progressing in [Progressing::Other, Progressing::Absent] {
        let mut world = base.clone();
        world.deployment().progressing = progressing;
        fails(&world, P::R2, "not rolling out");
    }
    let mut world = base.clone();
    world.deployment().progressing = Progressing::FalseDeadlineExceeded;
    assert_eq!(held(&world, P::R2), Some(true), "deadline exceeded");

    let mut world = base.clone();
    world.replica_set(RS_NEW).available_replicas = 1;
    fails(&world, P::R2, "a Pod is available");
}

/// R2's last part, a Pod of the newest ReplicaSet showing the detection, is met by the sample Pod
/// whenever R2 is evaluated: the live check confirmed that the Pod shows it and is controlled by
/// the ReplicaSet kausa saw, and the change since detection that this ReplicaSet is the newest.
/// A sample Pod of another ReplicaSet stops the decision before R2.
#[test]
fn r2_a_sample_pod_of_another_replica_set_never_reaches_r2() {
    let mut world = World::new(Detection::D001);
    world.edit_pod(|pod| {
        pod.controller = Some(PodController {
            kind: ControllerKind::ReplicaSet,
            uid: RS_OLD,
        });
    });
    let decision = world.decide();
    assert_eq!(decision.outcome(), &none(NoneReason::TargetReplaced));
    assert_eq!(evaluated(&decision), Vec::new());

    // kausa saw the previous ReplicaSet's Pod: the newest is another, a change since detection.
    if let Some(sample) = &mut world.incident.sample {
        sample.controller = Some(SampleController {
            kind: ControllerKind::ReplicaSet,
            uid: RS_OLD,
            revision: Some(revision(3)),
        });
    }
    let decision = world.decide();
    assert_eq!(
        decision.outcome(),
        &human(NeedsHumanReason::ChangedSinceDetection)
    );
    assert_eq!(evaluated(&decision), Vec::new());
}

#[test]
fn r3_needs_the_newest_replica_set_to_be_the_deployments_revision() {
    let mut world = World::new(Detection::D001);
    world.deployment().revision = Some(revision(4));
    if let Some(sample) = &mut world.incident.sample {
        sample.controller = sample.controller.map(|c| SampleController {
            revision: Some(revision(4)),
            ..c
        });
    }
    fails(
        &world,
        P::R3,
        "the Deployment is at a revision no ReplicaSet has",
    );
}

#[test]
fn r4_needs_a_previous_replica_set_and_r5_r6_are_then_not_evaluated() {
    let mut world = World::new(Detection::D001);
    world.replica_sets().retain(|rs| rs.uid != RS_OLD);
    fails(&world, P::R4, "no previous");
    assert_eq!(held(&world, P::R5), None);
    assert_eq!(held(&world, P::R6), None);

    let mut world = World::new(Detection::D001);
    world.replica_set(RS_OLD).revision = None;
    fails(&world, P::R4, "a previous without a revision");

    let mut world = World::new(Detection::D001);
    world.replica_set(RS_OLD).controller_uid = Some(ELSEWHERE);
    fails(&world, P::R4, "the previous is another owner's");

    let mut world = World::new(Detection::D001);
    world
        .replica_sets()
        .push(replica_set(RS_TWIN, "web-twin", 2, 2));
    fails(&world, P::R4, "two previous ReplicaSets share a revision");
}

#[test]
fn the_previous_is_the_highest_revision_below_the_newest() {
    let mut world = World::new(Detection::D001);
    world
        .replica_sets()
        .push(replica_set(RS_TWIN, "web-older", 1, 2));
    let mut other = replica_set(RS_OTHER, "api", 9, 2);
    other.controller_uid = Some(ELSEWHERE);
    world.replica_sets().push(other);
    assert_eq!(undone(&world.outcome()), Some((3, 2, image_only())));
}

#[test]
fn r5_needs_a_ready_pod_in_the_previous_replica_set() {
    let mut world = World::new(Detection::D001);
    world.replica_set(RS_OLD).ready_replicas = 0;
    fails(&world, P::R5, "nothing ready");
    world.replica_set(RS_OLD).ready_replicas = 1;
    assert!(undone(&world.outcome()).is_some());
}

#[test]
fn r6_needs_only_the_image_to_differ_in_the_same_repositories_and_containers() {
    let base = World::new(Detection::D001);
    assert_eq!(held(&base, P::R6), Some(true));

    let mut world = base.clone();
    world.diff().differs.env = true;
    fails(&world, P::R6, "env too");
    let mut world = base.clone();
    world.diff().differs = Differs {
        command: true,
        ..Differs::default()
    };
    fails(&world, P::R6, "command only");
    let mut world = base.clone();
    world.diff().differs = Differs::default();
    fails(&world, P::R6, "nothing differs");
    let mut world = base.clone();
    world.diff().same_containers = false;
    fails(&world, P::R6, "other containers");
    let mut world = base.clone();
    world.diff().same_repositories = false;
    fails(&world, P::R6, "another repository");
    let mut world = base.clone();
    world.live.template_diffs.clear();
    fails(&world, P::R6, "not compared");
    let mut world = base;
    world.diff().older = RS_TWIN;
    fails(&world, P::R6, "another pair compared");
}

#[test]
fn rows_if_r_undo_whatever_differs_but_not_when_nothing_does() {
    for (detection, next) in [
        (Detection::D002, InspectWhat::PodEvents),
        (Detection::D003, InspectWhat::Node),
        (Detection::D005, InspectWhat::PodEvents),
    ] {
        let mut world = World::new(detection);
        world.diff().differs.env = true;
        world.diff().same_repositories = false;
        world.replica_set(RS_OLD).ready_replicas = 0;
        let changed = Differs {
            image: true,
            env: true,
            ..Differs::default()
        };
        let decision = world.decide();
        assert_eq!(
            undone(decision.outcome()),
            Some((3, 2, changed)),
            "{detection:?}"
        );
        assert_eq!(
            evaluated(&decision),
            vec![(P::R1, true), (P::R2, true), (P::R3, true), (P::R4, true)],
            "{detection:?} evaluates R only"
        );

        world.diff().differs = Differs::default();
        if detection == Detection::D003 {
            world.edit_pod(|pod| pod.containers[0].memory_limit = None);
        }
        assert_eq!(
            inspected(&world.outcome()).map(|(what, ..)| what),
            Some(next),
            "{detection:?} with nothing to undo"
        );
        world.live.template_diffs.clear();
        assert_eq!(
            inspected(&world.outcome()).map(|(what, ..)| what),
            Some(next),
            "{detection:?} not compared"
        );
    }
}

// E1 to E4, for `delete-evicted-pods`. E1 is in the catalogue (`D009`'s live check).

fn deleted(world: &World) -> Option<Vec<Uid>> {
    match world.outcome() {
        Outcome::DeleteEvictedPods(delete) => Some(delete.pods.iter().map(|p| p.uid).collect()),
        _ => None,
    }
}

fn no_delete(world: &World, id: PreconditionId, why: &str) {
    let decision = world.decide();
    assert_eq!(
        decision.outcome(),
        &human(NeedsHumanReason::NoSafeAction),
        "{why}"
    );
    assert_eq!(decision.preconditions().held(id), Some(false), "{why}");
}

#[test]
fn the_base_d009_records_e1_to_e4_held() {
    let decision = World::new(Detection::D009).decide();
    assert_eq!(
        evaluated(&decision),
        vec![(P::E1, true), (P::E2, true), (P::E3, true), (P::E4, true)]
    );
}

/// E2 holds whenever the live check identified a Deployment owner, which already needs the Pod's
/// ReplicaSet controlled by its UID (the identity cases are in `identity`); it fails for an owner
/// kurita cannot identify as a Deployment.
#[test]
fn e2_needs_the_owner_identified_as_a_deployment() {
    let mut world = World::new(Detection::D009);
    world.incident.object.kind = ObjectKind::Other;
    no_delete(&world, P::E2, "the owner is not a Deployment");
    assert_eq!(held(&world, P::E1), Some(true));

    let mut world = World::new(Detection::D009);
    world.incident.object.uid = None;
    no_delete(&world, P::E2, "the owner has no UID");

    let mut world = World::new(Detection::D009);
    world.incident.object.kind = ObjectKind::ReplicaSet;
    world.incident.object.uid = Some(RS_NEW);
    no_delete(&world, P::E2, "the owner is the ReplicaSet");
    assert_eq!(held(&world, P::E3), Some(false));
    assert_eq!(held(&world, P::E4), None);
}

#[test]
fn e3_excludes_the_latest_the_recent_and_the_undated() {
    let mut world = World::new(Detection::D009);
    world.listed_pods().retain(|p| p.uid == POD);
    no_delete(&world, P::E3, "only the sample Pod");
    assert_eq!(held(&world, P::E4), Some(true), "E4 is evaluated");

    let mut world = World::new(Detection::D009);
    world.listed_pods().retain(|p| p.uid != EVICTED_2H);
    world
        .listed_pods()
        .push(evicted(EVICTED_2H, "web-3", 3_600));
    world.edit_pod(|pod| pod.failed_at = Some(NOW - 3_600));
    no_delete(&world, P::E3, "all tied at the latest time");

    let mut world = World::new(Detection::D009);
    world.listed_pods().push(evicted(RS_TWIN, "web-4", 599));
    world.listed_pods().push(evicted(RS_OTHER, "web-5", 600));
    assert_eq!(
        deleted(&world),
        Some(vec![EVICTED_2H, EVICTED_1H, RS_OTHER]),
        "within 10 minutes"
    );

    let mut world = World::new(Detection::D009);
    let mut soon = evicted(RS_TWIN, "web-4", 0);
    soon.failed_at = Some(NOW + 10);
    let mut later = evicted(RS_OTHER, "web-5", 0);
    later.failed_at = Some(NOW + 20);
    world.listed_pods().extend([soon, later]);
    assert_eq!(
        deleted(&world),
        Some(vec![EVICTED_2H, EVICTED_1H]),
        "after the observations"
    );

    let mut world = World::new(Detection::D009);
    let mut undated = evicted(RS_TWIN, "web-4", 0);
    undated.failed_at = None;
    world.listed_pods().push(undated);
    assert_eq!(
        deleted(&world),
        Some(vec![EVICTED_2H, EVICTED_1H]),
        "no failure time"
    );
}

#[test]
fn e3_takes_only_evicted_pods_of_the_same_replica_set() {
    let mut world = World::new(Detection::D009);
    let mut rejected = evicted(RS_TWIN, "web-4", 7_200);
    rejected.rejected_at_admission = true;
    let mut running = evicted(RS_OTHER, "web-5", 7_200);
    running.phase = PodPhase::Running;
    let mut elsewhere = evicted(ELSEWHERE, "web-6", 7_200);
    elsewhere.controller = Some(PodController {
        kind: ControllerKind::ReplicaSet,
        uid: RS_OLD,
    });
    world.listed_pods().extend([rejected, running, elsewhere]);
    assert_eq!(deleted(&world), Some(vec![EVICTED_2H, EVICTED_1H]));

    world
        .listed_pods()
        .retain(|p| p.uid == POD || p.uid == ELSEWHERE);
    no_delete(&world, P::E3, "only another ReplicaSet's Pods");

    let mut world = World::new(Detection::D009);
    world.live.pods = Listed::Failed;
    no_delete(&world, P::E3, "the Pods are unreadable");
    assert_eq!(held(&world, P::E2), Some(true));
    assert_eq!(held(&world, P::E4), None);
}

fn old_evictions(count: u8) -> Vec<LivePod> {
    (0..count)
        .map(|i| {
            evicted(
                Uid::from_bytes([100 + i; 16]),
                &format!("old-{i}"),
                1_000 + 10 * u64::from(i),
            )
        })
        .collect()
}

#[test]
fn e4_allows_at_most_20_pods_oldest_first() {
    let mut world = World::new(Detection::D009);
    world.listed_pods().retain(|p| p.uid == POD);
    world.listed_pods().extend(old_evictions(20));
    let expected: Vec<Uid> = (0..20u8)
        .rev()
        .map(|i| Uid::from_bytes([100 + i; 16]))
        .collect();
    assert_eq!(deleted(&world), Some(expected));
    assert_eq!(MAX_EVICTED_PODS, 20);

    let mut world = World::new(Detection::D009);
    world.listed_pods().retain(|p| p.uid == POD);
    world.listed_pods().extend(old_evictions(21));
    no_delete(&world, P::E4, "21 Pods");
}

#[test]
fn e4_orders_pods_failed_at_the_same_time_by_uid() {
    let mut world = World::new(Detection::D009);
    world.listed_pods().retain(|p| p.uid == POD);
    world.listed_pods().push(evicted(RS_OTHER, "web-5", 3_600));
    world.listed_pods().push(evicted(RS_TWIN, "web-4", 3_600));
    assert_eq!(deleted(&world), Some(vec![RS_TWIN, RS_OTHER]));
}

#[test]
fn the_deletion_names_the_owner_replica_set_and_each_pod() {
    match World::new(Detection::D009).outcome() {
        Outcome::DeleteEvictedPods(delete) => {
            assert_eq!(delete.owner.name.as_str(), "web-new");
            assert_eq!(delete.owner.namespace.as_str(), "shop");
            let names: Vec<&str> = delete.pods.iter().map(|p| p.name.as_str()).collect();
            assert_eq!(names, vec!["web-3", "web-2"]);
        }
        other => panic!("{other:?}"),
    }
}

// C1 and C2.

fn set_claim(world: &mut World, phase: ClaimPhase, volume_name_empty: bool) {
    world.live.claim = Read::Found(LiveClaim {
        uid: CLAIM,
        name: name("data"),
        phase,
        volume_name_empty,
    });
}

#[test]
fn c1_needs_a_pending_claim_without_a_volume() {
    for (phase, empty) in [
        (ClaimPhase::Bound, true),
        (ClaimPhase::Bound, false),
        (ClaimPhase::Other, true),
        (ClaimPhase::Pending, false),
    ] {
        let mut world = World::new(Detection::D012);
        set_claim(&mut world, phase, empty);
        let decision = world.decide();
        assert_eq!(
            decision.outcome(),
            &none(NoneReason::NotReproduced),
            "{phase:?} {empty}"
        );
        assert_eq!(evaluated(&decision), vec![(P::C1, false)]);
    }
}

fn set_autoscaler(
    world: &mut World,
    scaling_active: (ConditionStatus, ScalingActiveReason),
    able_to_scale: (ConditionStatus, AbleToScaleReason),
) {
    world.live.autoscaler = Read::Found(LiveAutoscaler {
        uid: AUTOSCALER,
        name: name("web"),
        scaling_active,
        able_to_scale,
    });
}

#[test]
fn c2_needs_a_failed_metric_or_a_failed_scale() {
    use AbleToScaleReason as A;
    use ConditionStatus as C;
    use ScalingActiveReason as S;
    let cases = [
        ((C::False, S::FailedGetMetric), (C::True, A::Other), true),
        ((C::True, S::Other), (C::False, A::FailedGetScale), true),
        (
            (C::False, S::FailedGetMetric),
            (C::False, A::FailedGetScale),
            true,
        ),
        ((C::False, S::Other), (C::True, A::Other), false),
        ((C::Unknown, S::FailedGetMetric), (C::True, A::Other), false),
        ((C::True, S::FailedGetMetric), (C::True, A::Other), false),
        ((C::Absent, S::Other), (C::False, A::Other), false),
        ((C::True, S::Other), (C::Unknown, A::FailedGetScale), false),
    ];
    for (scaling_active, able_to_scale, holds) in cases {
        let mut world = World::new(Detection::D013);
        set_autoscaler(&mut world, scaling_active, able_to_scale);
        let decision = world.decide();
        assert_eq!(
            evaluated(&decision),
            vec![(P::C2, holds)],
            "{scaling_active:?} {able_to_scale:?}"
        );
        assert_eq!(
            inspected(decision.outcome()).is_some(),
            holds,
            "{scaling_active:?} {able_to_scale:?}"
        );
    }
}
