//! The order of 0007 point 1: the live check, the change since detection, the budget, the row's
//! candidates, `no-safe-action`; and the missing data that skips an undo (0006 §4, "Until `0008`
//! lands"; ADR 0008 (accepted): only values the incident does not carry skip it).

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

/// 0008 point 8: the record of a spent limit, `cooldown` or `budget`, never counts in the windows
/// it reports.
#[test]
fn a_limit_never_spends_the_budget() {
    let namespace_spent = BudgetUse {
        fingerprint_last_6h: 0,
        ..exhausted()
    };
    for detection in Detection::ALL {
        for (budget, reason) in [(exhausted(), H::Cooldown), (namespace_spent, H::Budget)] {
            let mut world = World::new(detection);
            world.guards.budget = budget;
            let decision = world.decide();
            assert_eq!(decision.outcome(), &human(reason), "{detection:?}");
            assert!(!decision.outcome().spends_budget(), "{detection:?}");
        }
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

/// 0008 point 4: on `D014` the generation alone stops the decision, and so does the revision alone.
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

/// Missing data for the change since detection, on the undo rows about a Pod: values the incident
/// does not carry, or a live value that cannot be compared. The owner is still identified live.
/// The last two are live values: the comparison they leave out is silent, the other still made.
const MISSING_ON_POD_ROWS: [Edit; 6] = [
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
    ("two newest ReplicaSets", |w| {
        w.edit_replica_sets(|rs| rs.push(replica_set(RS_TWIN, "web-twin", 3, 0)));
    }),
];

#[test]
fn missing_data_skips_the_undo_and_never_reports_a_change() {
    for detection in UNDO_ROWS {
        if detection == Detection::D014 {
            continue;
        }
        for (label, missing) in MISSING_ON_POD_ROWS {
            for revision_moved in [false, true] {
                let mut world = World::new(detection);
                if revision_moved {
                    changed(&mut world);
                }
                missing(&mut world);
                // The live revision still compared shows the change (0008 point 4: any
                // difference); every other missing value skips the undo.
                let expected = if revision_moved && label == "two newest ReplicaSets" {
                    "needs-human:changed-since-detection"
                } else {
                    next_candidate(detection)
                };
                let decision = world.decide();
                assert_eq!(
                    key(decision.outcome()),
                    expected,
                    "{detection:?}: {label}, revision moved: {revision_moved}"
                );
                assert!(no_rule_evaluated(&decision), "{detection:?}: {label}");
            }
        }
    }
}

/// A comparison that can be made and differs is a change, whatever value is missing for the
/// other: the newest ReplicaSet unknown while the revision moved, or the live revision absent
/// while the newest ReplicaSet is another.
#[test]
fn a_value_missing_live_never_hides_a_difference_in_the_other() {
    for detection in UNDO_ROWS {
        if detection == Detection::D014 {
            continue;
        }
        let mut world = World::new(detection);
        changed(&mut world);
        world.live.replica_sets = Listed::Items(Vec::new());
        assert_eq!(
            world.outcome(),
            human(H::ChangedSinceDetection),
            "{detection:?}: no newest ReplicaSet"
        );

        let mut world = World::new(detection);
        world.edit_deployment(|d| d.revision = None);
        world.edit_replica_sets(|rs| rs.push(replica_set(RS_TWIN, "web-next", 4, 0)));
        assert_eq!(
            world.outcome(),
            human(H::ChangedSinceDetection),
            "{detection:?}: no live revision"
        );
    }
}

/// 0008 point 4 compares no generation on `D001` to `D005`: a change that moves only the
/// generation, the residue point 4 names (`replicas` other than to 0, `strategy`,
/// `minReadySeconds`, `progressDeadlineSeconds`, `revisionHistoryLimit`), leaves the revision and
/// the newest ReplicaSet as kausa saw them, and the undo is still proposed.
#[test]
fn the_generation_alone_never_stops_an_undo_about_a_pod() {
    for detection in UNDO_ROWS {
        if detection == Detection::D014 {
            continue;
        }
        let mut world = World::new(detection);
        world.edit_deployment(|d| {
            d.generation = 6;
            d.observed_generation = Some(6);
        });
        assert_eq!(key(&world.outcome()), "rollout-undo", "{detection:?}");
    }
}

/// What each undo row about a Pod proposes when its owner allows no acting candidate: the first
/// of its candidates that acts on nothing.
fn first_inspect(detection: Detection) -> &'static str {
    match detection {
        Detection::D001 => "inspect:previous-logs",
        Detection::D003 => "inspect:node",
        _ => "inspect:pod-events",
    }
}

/// Makes the incident's owner `kind`, with the identity the live Pod's controller confirms when
/// kurita can check it: a ReplicaSet or a StatefulSet that controls the Pod.
fn owned_by(world: &mut World, kind: ObjectKind) {
    world.incident.object.kind = kind;
    let controller = match kind {
        ObjectKind::ReplicaSet => ControllerKind::ReplicaSet,
        ObjectKind::StatefulSet => ControllerKind::StatefulSet,
        _ => return,
    };
    world.incident.object.uid = Some(RS_NEW);
    world.edit_pod(|pod| {
        pod.controller = Some(PodController {
            kind: controller,
            uid: RS_NEW,
        });
    });
    if let Some(sample) = &mut world.incident.sample {
        sample.controller = sample.controller.map(|c| SampleController {
            kind: controller,
            ..c
        });
    }
}

#[test]
fn an_owner_kurita_cannot_read_skips_the_undo_and_allows_no_acting_candidate() {
    for detection in UNDO_ROWS {
        if detection == Detection::D014 {
            continue;
        }
        for kind in [
            ObjectKind::ReplicaSet,
            ObjectKind::StatefulSet,
            ObjectKind::CronJob,
            ObjectKind::Other,
        ] {
            let mut world = World::new(detection);
            owned_by(&mut world, kind);
            let decision = world.decide();
            assert_eq!(
                key(decision.outcome()),
                first_inspect(detection),
                "{detection:?}: {kind:?}"
            );
            assert!(no_rule_evaluated(&decision), "{detection:?}: {kind:?}");
        }
        let mut world = World::new(detection);
        world.incident.object.uid = None;
        let decision = world.decide();
        assert_eq!(
            key(decision.outcome()),
            first_inspect(detection),
            "{detection:?}: an owner without a UID"
        );
        assert!(no_rule_evaluated(&decision), "{detection:?}: no UID");
    }
}

/// Missing data for the change since detection, on `D014`. The first, second and fourth are the
/// incident's: the check cannot run whatever the live values are. The third is a live value: the
/// generation is still compared.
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
        let decision = world.decide();
        assert_eq!(decision.outcome(), &human(H::NoSafeAction), "{label}");
        assert!(no_rule_evaluated(&decision), "{label}");

        world.deployment().controlled = true;
        assert_eq!(world.outcome(), human(H::ControllerOwned), "{label}");

        // The generation moved: the incident's missing values still skip the undo; without a live
        // revision, the generation compared shows the change.
        world.deployment().controlled = false;
        world.deployment().generation = 6;
        world.deployment().observed_generation = Some(6);
        let expected = if label == "no live revision" {
            H::ChangedSinceDetection
        } else {
            H::NoSafeAction
        };
        assert_eq!(
            world.outcome(),
            human(expected),
            "{label}: generation moved"
        );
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
