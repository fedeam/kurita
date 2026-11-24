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
/// A sample Pod of another ReplicaSet allows no acting id (0008 point 5): the row's `inspect`,
/// and R2 is never evaluated.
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
    assert_eq!(
        inspected(decision.outcome()),
        Some((InspectWhat::PreviousLogs, TargetKind::Pod, POD))
    );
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

// E1 to E4. E1 is `D009`'s live check (in the catalogue too); E2 to E4 were the preconditions of
// `delete-evicted-pods`, which 0008 point 5 makes a candidate for no detection: they are never
// evaluated, and `D009` gives `needs-human{no-safe-action}` whatever the live list holds.

/// An evicted Pod of the newest ReplicaSet, under another UID and name.
fn evicted(uid: Uid, pod_name: &str) -> LivePod {
    let mut pod = pod_showing(Detection::D009);
    pod.uid = uid;
    pod.name = name(pod_name);
    pod
}

fn no_safe_action_with_only_e1(world: &World, why: &str) {
    let decision = world.decide();
    assert_eq!(
        decision.outcome(),
        &human(NeedsHumanReason::NoSafeAction),
        "{why}"
    );
    assert_eq!(evaluated(&decision), vec![(P::E1, true)], "{why}");
}

#[test]
fn d009_proposes_nothing_whatever_the_live_list_holds() {
    let world = World::new(Detection::D009);
    no_safe_action_with_only_e1(&world, "the sample Pod alone");

    let mut world = World::new(Detection::D009);
    let old: Vec<LivePod> = (0..21u8)
        .map(|i| evicted(Uid::from_bytes([100 + i; 16]), &format!("old-{i}")))
        .collect();
    world.listed_pods().extend(old);
    no_safe_action_with_only_e1(&world, "21 more evicted Pods of the same ReplicaSet");

    let mut world = World::new(Detection::D009);
    world.listed_pods().push(evicted(OTHER_POD, "web-2"));
    no_safe_action_with_only_e1(&world, "one more evicted Pod");

    let mut world = World::new(Detection::D009);
    world.live.pods = Listed::Failed;
    no_safe_action_with_only_e1(&world, "the Pods are unreadable");

    let mut world = World::new(Detection::D009);
    world.incident.object.kind = ObjectKind::ReplicaSet;
    world.incident.object.uid = Some(RS_NEW);
    no_safe_action_with_only_e1(&world, "the owner is the ReplicaSet");

    let mut world = World::new(Detection::D009);
    world.incident.object.uid = None;
    no_safe_action_with_only_e1(&world, "the owner has no UID");
}

#[test]
fn d009_stops_at_the_guards_before_its_row() {
    let mut world = World::new(Detection::D009);
    world.guards.budget.fingerprint_last_6h = 1;
    assert_eq!(world.outcome(), human(NeedsHumanReason::Cooldown));
    assert_eq!(held(&world, P::E1), Some(true));

    let mut world = World::new(Detection::D009);
    world.edit_pod(|pod| pod.evicted = false);
    assert_eq!(world.outcome(), none(NoneReason::NotReproduced));
    assert_eq!(held(&world, P::E1), Some(false));
    for id in [P::E2, P::E3, P::E4] {
        assert_eq!(held(&world, id), None, "{id:?}");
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
