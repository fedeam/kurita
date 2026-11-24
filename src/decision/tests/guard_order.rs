//! The order of 0007 point 1: the live check, the change since detection, the budget, the row's
//! candidates, `no-safe-action`; and the missing data that skips an undo (0006 §4, "Until `0008`
//! lands").

use super::allowed::key;
use super::*;

use NeedsHumanReason as H;
use PreconditionId as P;

/// The rows with a `rollout-undo` candidate (0006 §4), written out here.
const UNDO_ROWS: [Detection; 6] = [
    Detection::D001,
    Detection::D002,
    Detection::D003,
    Detection::D004,
    Detection::D005,
    Detection::D014,
];

/// What each undo row of [`World::new`] proposes when its undo is skipped: the row's next
/// candidate (0006 §4).
fn next_candidate(detection: Detection) -> &'static str {
    match detection {
        Detection::D001 => "inspect:previous-logs",
        Detection::D003 => "raise-memory-limit",
        Detection::D014 => "needs-human:no-safe-action",
        _ => "inspect:pod-events",
    }
}

/// Makes the read the live check of `detection` needs fail.
fn unreadable(world: &mut World) {
    match world.incident.detection {
        Detection::D008 => world.live.job = Read::Failed,
        Detection::D011 => world.live.replica_sets = Listed::Failed,
        Detection::D012 => world.live.claim = Read::Failed,
        Detection::D013 => world.live.autoscaler = Read::Failed,
        Detection::D014 => world.live.deployment = Read::Failed,
        _ => world.live.pod = Read::Failed,
    }
}

/// Moves the live Deployment to revision 4: a change since detection on every undo row.
fn changed(world: &mut World) {
    world.edit_deployment(|d| d.revision = Some(revision(4)));
}

fn exhausted() -> BudgetUse {
    BudgetUse {
        fingerprint_last_6h: PER_FINGERPRINT_PER_6H,
        namespace_last_hour: PER_NAMESPACE_PER_HOUR,
        cluster_last_hour: PER_CLUSTER_PER_HOUR,
    }
}

fn no_rule_evaluated(decision: &Decision) -> bool {
    [
        P::R1,
        P::R2,
        P::R3,
        P::R4,
        P::R5,
        P::R6,
        P::E2,
        P::E3,
        P::E4,
    ]
    .iter()
    .all(|&id| decision.preconditions().held(id).is_none())
}

#[test]
fn the_live_check_comes_before_the_change_and_the_budget() {
    for detection in Detection::ALL {
        let mut world = World::new(detection);
        unreadable(&mut world);
        changed(&mut world);
        world.guards.budget = exhausted();
        let decision = world.decide();
        assert_eq!(decision.outcome(), &human(H::Unreadable), "{detection:?}");
        assert!(no_rule_evaluated(&decision), "{detection:?}");
    }
}

#[test]
fn the_change_comes_before_the_budget_and_the_candidates() {
    for detection in UNDO_ROWS {
        let mut world = World::new(detection);
        changed(&mut world);
        world.guards.budget = exhausted();
        let decision = world.decide();
        assert_eq!(
            decision.outcome(),
            &human(H::ChangedSinceDetection),
            "{detection:?}"
        );
        assert!(no_rule_evaluated(&decision), "{detection:?}");
    }
}

#[test]
fn the_change_is_checked_only_on_the_undo_rows() {
    for detection in Detection::ALL {
        if UNDO_ROWS.contains(&detection) {
            continue;
        }
        let mut world = World::new(detection);
        let base = world.outcome();
        changed(&mut world);
        world.edit_deployment(|d| d.generation = 9);
        assert_eq!(world.outcome(), base, "{detection:?}");
    }
}

#[test]
fn the_budget_comes_before_the_candidates_on_every_row() {
    for detection in Detection::ALL {
        let mut world = World::new(detection);
        world.guards.budget = exhausted();
        let decision = world.decide();
        assert_eq!(decision.outcome(), &human(H::Cooldown), "{detection:?}");
        assert!(no_rule_evaluated(&decision), "{detection:?}");
    }
}

#[test]
fn the_budget_names_cooldown_first_and_each_threshold_is_inclusive() {
    let cases = [
        ((0, 0, 0), None),
        ((1, 0, 0), Some(H::Cooldown)),
        ((0, 9, 0), None),
        ((0, 10, 0), Some(H::Budget)),
        ((0, 0, 59), None),
        ((0, 0, 60), Some(H::Budget)),
        ((0, 9, 59), None),
        ((1, 10, 0), Some(H::Cooldown)),
        ((1, 0, 60), Some(H::Cooldown)),
        ((0, 10, 60), Some(H::Budget)),
        ((u32::MAX, u32::MAX, u32::MAX), Some(H::Cooldown)),
    ];
    for detection in Detection::ALL {
        let base = World::new(detection).outcome();
        for ((fingerprint, namespace, cluster), stop) in cases {
            let mut world = World::new(detection);
            world.guards.budget = BudgetUse {
                fingerprint_last_6h: fingerprint,
                namespace_last_hour: namespace,
                cluster_last_hour: cluster,
            };
            let expected = stop.map_or_else(|| base.clone(), human);
            assert_eq!(
                world.outcome(),
                expected,
                "{detection:?} {fingerprint} {namespace} {cluster}"
            );
        }
    }
}

#[test]
fn the_live_check_records_e1_c1_and_c2_before_the_budget_stops() {
    for (detection, id) in [
        (Detection::D009, P::E1),
        (Detection::D012, P::C1),
        (Detection::D013, P::C2),
    ] {
        let mut world = World::new(detection);
        world.guards.budget = exhausted();
        assert_eq!(
            evaluated(&world.decide()),
            vec![(id, true)],
            "{detection:?}"
        );
    }
}

#[test]
fn the_first_candidate_that_holds_is_the_outcome() {
    let mut world = World::new(Detection::D002);
    world.edit_pod(|pod| {
        pod.containers[0].state = ContainerState::Waiting(WaitingReason::ErrImageNeverPull);
        pod.containers[0].image_pull_policy = PullPolicy::Never;
    });
    assert_eq!(key(&world.outcome()), "rollout-undo", "D002");
    world.deployment().paused = true;
    assert_eq!(key(&world.outcome()), "set-image-pull-policy", "D002");

    let mut world = World::new(Detection::D003);
    assert_eq!(key(&world.outcome()), "rollout-undo", "D003");
    world.deployment().paused = true;
    assert_eq!(key(&world.outcome()), "raise-memory-limit", "D003");
    world.edit_pod(|pod| pod.containers[0].memory_limit = None);
    assert_eq!(key(&world.outcome()), "inspect:node", "D003");
}

// The change since detection.

#[test]
fn a_new_revision_or_newest_replica_set_is_a_change() {
    let changes: [Edit; 3] = [
        ("a newer revision", changed),
        ("an older revision", |w| {
            w.edit_deployment(|d| d.revision = Some(revision(2)));
        }),
        ("another newest ReplicaSet", |w| {
            w.edit_replica_sets(|rs| rs.push(replica_set(RS_TWIN, "web-next", 4, 0)));
        }),
    ];
    for detection in UNDO_ROWS {
        if detection == Detection::D014 {
            continue;
        }
        for (label, change) in changes {
            let mut world = World::new(detection);
            change(&mut world);
            assert_eq!(
                world.outcome(),
                human(H::ChangedSinceDetection),
                "{detection:?}: {label}"
            );
        }
    }
}

#[test]
fn d014_compares_the_generation_and_the_revision() {
    let mut world = World::new(Detection::D014);
    changed(&mut world);
    assert_eq!(world.outcome(), human(H::ChangedSinceDetection), "revision");

    let mut world = World::new(Detection::D014);
    world.deployment().generation = 6;
    world.deployment().observed_generation = Some(6);
    assert_eq!(
        world.outcome(),
        human(H::ChangedSinceDetection),
        "generation"
    );

    // A newer ReplicaSet is not compared on D014; the undo then fails R3.
    let mut world = World::new(Detection::D014);
    world
        .replica_sets()
        .push(replica_set(RS_TWIN, "web-next", 4, 0));
    let decision = world.decide();
    assert_eq!(decision.outcome(), &human(H::NoSafeAction));
    assert_eq!(decision.preconditions().held(P::R3), Some(false));
}

/// A named change to a world.
type Edit = (&'static str, fn(&mut World));

/// Missing data for the change since detection, on the undo rows about a Pod.
const MISSING_ON_POD_ROWS: [Edit; 11] = [
    ("the owner lookup failed", |w| {
        w.incident.missing.owner_lookup_failed = true;
    }),
    ("the revision lookup failed", |w| {
        w.incident.missing.revision_lookup_failed = true;
    }),
    ("no sample controller", |w| {
        if let Some(sample) = &mut w.incident.sample {
            sample.controller = None;
        }
    }),
    ("a sample controller of another kind", |w| {
        if let Some(sample) = &mut w.incident.sample {
            sample.controller = sample.controller.map(|c| SampleController {
                kind: ControllerKind::Job,
                ..c
            });
        }
    }),
    ("no sample revision", |w| {
        if let Some(sample) = &mut w.incident.sample {
            sample.controller = sample.controller.map(|c| SampleController {
                revision: None,
                ..c
            });
        }
    }),
    ("no live revision", |w| {
        w.edit_deployment(|d| d.revision = None);
    }),
    ("the Deployment unreadable", |w| {
        w.live.deployment = Read::Failed
    }),
    ("the ReplicaSets unreadable", |w| {
        w.live.replica_sets = Listed::Failed;
    }),
    ("two newest ReplicaSets", |w| {
        w.edit_replica_sets(|rs| rs.push(replica_set(RS_TWIN, "web-twin", 3, 0)));
    }),
    ("an owner without a UID", |w| w.incident.object.uid = None),
    ("a Deployment with another UID", |w| {
        w.edit_deployment(|d| d.uid = ELSEWHERE);
    }),
];

#[test]
fn missing_data_skips_the_undo_and_never_reports_a_change() {
    for detection in UNDO_ROWS {
        if detection == Detection::D014 {
            continue;
        }
        for (label, missing) in MISSING_ON_POD_ROWS {
            let mut world = World::new(detection);
            changed(&mut world);
            missing(&mut world);
            let decision = world.decide();
            assert_eq!(
                key(decision.outcome()),
                next_candidate(detection),
                "{detection:?}: {label}"
            );
            assert!(no_rule_evaluated(&decision), "{detection:?}: {label}");
        }
    }
}

#[test]
fn an_owner_of_another_kind_skips_the_undo() {
    for detection in UNDO_ROWS {
        if detection == Detection::D014 {
            continue;
        }
        for kind in [
            ObjectKind::ReplicaSet,
            ObjectKind::StatefulSet,
            ObjectKind::Other,
        ] {
            let mut world = World::new(detection);
            world.incident.object.kind = kind;
            let decision = world.decide();
            assert_eq!(
                key(decision.outcome()),
                next_candidate(detection),
                "{detection:?}: {kind:?}"
            );
            assert!(no_rule_evaluated(&decision), "{detection:?}: {kind:?}");
        }
    }
}

/// Missing data for the change since detection, on `D014`.
const MISSING_ON_D014: [Edit; 4] = [
    ("the owner lookup failed", |w| {
        w.incident.missing.owner_lookup_failed = true;
    }),
    ("the revision lookup failed", |w| {
        w.incident.missing.revision_lookup_failed = true;
    }),
    ("no live revision", |w| {
        w.edit_deployment(|d| d.revision = None);
    }),
    ("no Deployment at detection", |w| {
        w.incident.deployment = None
    }),
];

#[test]
fn missing_data_on_d014_leaves_controller_owned_or_no_safe_action() {
    for (label, missing) in MISSING_ON_D014 {
        let mut world = World::new(Detection::D014);
        missing(&mut world);
        world.deployment().generation = 6;
        world.deployment().observed_generation = Some(6);
        let decision = world.decide();
        assert_eq!(decision.outcome(), &human(H::NoSafeAction), "{label}");
        assert!(no_rule_evaluated(&decision), "{label}");

        world.deployment().controlled = true;
        assert_eq!(world.outcome(), human(H::ControllerOwned), "{label}");
    }

    let mut world = World::new(Detection::D014);
    world.live.replica_sets = Listed::Failed;
    let decision = world.decide();
    assert_eq!(
        decision.outcome(),
        &human(H::NoSafeAction),
        "no ReplicaSets"
    );
    assert_eq!(decision.preconditions().held(P::R2), Some(false));
    assert_eq!(decision.preconditions().held(P::R4), Some(false));
}
