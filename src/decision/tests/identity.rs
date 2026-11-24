//! The object an outcome is about is the one the incident names, confirmed live: the container
//! `raise-memory-limit` names is one failing now (0006 §4 row `D003`), and the incident's owner
//! and the sample Pod's controller are identified by UID before any candidate (0006 §5, "Another
//! UID": `none{target-replaced}`; a failed read: `needs-human{unreadable}`). On `D001` to `D005`,
//! a sample Pod no longer controlled by the Deployment's ReplicaSet loses the acting ids only
//! (0008 point 5), after the change since detection (0008 point 4).

use super::allowed::key;
use super::*;

const TARGET_REPLACED: &str = "none:target-replaced";
const UNREADABLE: &str = "needs-human:unreadable";

fn sidecar(state: ContainerState) -> LiveContainer {
    let mut c = container(state);
    c.name = ContainerName::new("sidecar").expect("a valid container name");
    c
}

/// A healthy running sidecar, ready, with a memory limit.
fn healthy_sidecar() -> LiveContainer {
    let mut c = sidecar(ContainerState::Running);
    c.ready = true;
    c.memory_limit = Some(bytes(64 << 20));
    c
}

/// A `D003` whose undo does not hold, so that the row's next candidate decides.
fn d003_without_undo() -> World {
    let mut world = World::new(Detection::D003);
    world.deployment().paused = true;
    world
}

fn raised(outcome: &Outcome) -> Option<(&str, u64)> {
    match outcome {
        Outcome::RaiseMemoryLimit(raise) => Some((raise.container.as_str(), raise.from.get())),
        _ => None,
    }
}

#[test]
fn d003_never_names_a_healthy_container_with_an_old_oom() {
    // The failing container has no limit; a healthy sidecar has an old OOMKilled and a limit.
    let mut world = d003_without_undo();
    world.edit_pod(|pod| {
        pod.containers[0].memory_limit = None;
        let mut c = healthy_sidecar();
        c.last_termination = Some(TerminationReason::OomKilled);
        pod.containers.push(c);
    });
    assert_eq!(key(&world.outcome()), "inspect:node");

    // The same sidecar first: still not named.
    world.edit_pod(|pod| pod.containers.reverse());
    assert_eq!(key(&world.outcome()), "inspect:node");

    // With a limit on the failing container, that container is named, with its own limit.
    world.edit_pod(|pod| {
        for c in &mut pod.containers {
            if c.name.as_str() == "app" {
                c.memory_limit = Some(bytes(128 << 20));
            }
        }
    });
    assert_eq!(raised(&world.outcome()), Some(("app", 128 << 20)));
}

#[test]
fn d003_never_names_a_container_that_never_ran_out_of_memory() {
    // A healthy sidecar that never ran out of memory, with a limit.
    let mut world = d003_without_undo();
    world.edit_pod(|pod| {
        pod.containers[0].memory_limit = None;
        pod.containers.push(healthy_sidecar());
    });
    assert_eq!(key(&world.outcome()), "inspect:node");

    // A sidecar in a crash loop that is not an OOM shows `D001`, not `D003`.
    let mut world = d003_without_undo();
    world.edit_pod(|pod| {
        pod.containers[0].memory_limit = None;
        let mut c = sidecar(ContainerState::Waiting(WaitingReason::CrashLoopBackOff));
        c.last_termination = Some(TerminationReason::Other);
        c.restart_count = 4;
        c.memory_limit = Some(bytes(64 << 20));
        pod.containers.push(c);
    });
    assert_eq!(key(&world.outcome()), "inspect:node");
}

#[test]
fn d003_names_the_first_failing_container_with_a_limit() {
    let mut world = d003_without_undo();
    world.edit_pod(|pod| {
        pod.containers[0].memory_limit = None;
        let mut c = sidecar(ContainerState::Terminated(TerminationReason::OomKilled));
        c.memory_limit = Some(bytes(256 << 20));
        pod.containers.push(c);
    });
    assert_eq!(raised(&world.outcome()), Some(("sidecar", 256 << 20)));
}

#[test]
fn d002_names_only_the_container_waiting_with_never_pull() {
    let mut world = World::new(Detection::D002);
    world.deployment().paused = true;
    world.edit_pod(|pod| {
        // A healthy sidecar with the `Never` policy first.
        let mut c = healthy_sidecar();
        c.image_pull_policy = PullPolicy::Never;
        pod.containers.insert(0, c);
    });
    assert_eq!(key(&world.outcome()), "inspect:pod-events");

    world.edit_pod(|pod| {
        pod.containers[1].state = ContainerState::Waiting(WaitingReason::ErrImageNeverPull);
        pod.containers[1].image_pull_policy = PullPolicy::Never;
    });
    match world.outcome() {
        Outcome::SetImagePullPolicy(set) => assert_eq!(set.container.as_str(), "app"),
        other => panic!("{other:?}"),
    }
}

/// A named change to a world, with the outcome it gives on the detections about a Pod without a
/// `rollout-undo` candidate, then on `D001` to `D005`.
type Edit = (&'static str, &'static str, &'static str, fn(&mut World));

/// On `D001` to `D005`: the row's first candidate that acts on nothing (0008 point 5).
const FIRST_INSPECT: &str = "the row's first inspect";
/// On `D001` to `D005`: the Deployment's newest ReplicaSet is no longer the one kausa saw.
const CHANGED: &str = "needs-human:changed-since-detection";

/// The row's first candidate that acts on nothing.
fn first_inspect(detection: Detection) -> &'static str {
    match detection {
        Detection::D001 => "inspect:previous-logs",
        Detection::D003 => "inspect:node",
        _ => "inspect:pod-events",
    }
}

/// The identity cases of the owner and of the sample Pod's controller.
const IDENTITY: [Edit; 12] = [
    (
        "the Deployment has another UID",
        TARGET_REPLACED,
        TARGET_REPLACED,
        |w| {
            w.edit_deployment(|d| d.uid = ELSEWHERE);
        },
    ),
    (
        "the Deployment was replaced and adopted the ReplicaSets",
        TARGET_REPLACED,
        TARGET_REPLACED,
        |w| {
            w.edit_deployment(|d| d.uid = ELSEWHERE);
            w.edit_replica_sets(|sets| {
                sets.iter_mut()
                    .for_each(|rs| rs.controller_uid = Some(ELSEWHERE));
            });
        },
    ),
    (
        "the Deployment is gone",
        TARGET_REPLACED,
        TARGET_REPLACED,
        |w| {
            w.live.deployment = Read::Gone;
        },
    ),
    (
        "the Deployment is unreadable",
        UNREADABLE,
        UNREADABLE,
        |w| {
            w.live.deployment = Read::Failed;
        },
    ),
    (
        "the ReplicaSets are unreadable",
        UNREADABLE,
        UNREADABLE,
        |w| {
            w.live.replica_sets = Listed::Failed;
        },
    ),
    (
        "the Pod's ReplicaSet is another Deployment's",
        TARGET_REPLACED,
        CHANGED,
        |w| {
            w.edit_replica_sets(|sets| {
                sets.iter_mut()
                    .filter(|rs| rs.uid == RS_NEW)
                    .for_each(|rs| rs.controller_uid = Some(ELSEWHERE));
            });
        },
    ),
    (
        "the Pod's ReplicaSet is not listed",
        TARGET_REPLACED,
        CHANGED,
        |w| {
            w.edit_replica_sets(|sets| sets.retain(|rs| rs.uid != RS_NEW));
        },
    ),
    (
        "the Pod's controller changed",
        TARGET_REPLACED,
        FIRST_INSPECT,
        |w| {
            w.edit_pod(|pod| {
                pod.controller = Some(PodController {
                    kind: ControllerKind::ReplicaSet,
                    uid: RS_OLD,
                });
            });
        },
    ),
    (
        "the Pod's controller changed, kausa saw none",
        TARGET_REPLACED,
        FIRST_INSPECT,
        |w| {
            if let Some(sample) = &mut w.incident.sample {
                sample.controller = None;
            }
            w.edit_pod(|pod| {
                pod.controller = Some(PodController {
                    kind: ControllerKind::ReplicaSet,
                    uid: RS_OTHER,
                });
            });
        },
    ),
    ("the Pod is orphaned", TARGET_REPLACED, FIRST_INSPECT, |w| {
        w.edit_pod(|pod| pod.controller = None);
    }),
    (
        "the Pod is orphaned, kausa saw no controller",
        TARGET_REPLACED,
        FIRST_INSPECT,
        |w| {
            if let Some(sample) = &mut w.incident.sample {
                sample.controller = None;
            }
            w.edit_pod(|pod| pod.controller = None);
        },
    ),
    (
        "kausa saw a controller of another kind",
        TARGET_REPLACED,
        FIRST_INSPECT,
        |w| {
            if let Some(sample) = &mut w.incident.sample {
                sample.controller = sample.controller.map(|c| SampleController {
                    kind: ControllerKind::Job,
                    ..c
                });
            }
        },
    ),
];

#[test]
fn the_owner_and_the_pods_controller_are_identified_before_any_candidate() {
    for detection in POD_DETECTIONS {
        for (label, other_rows, undo_rows, edit) in IDENTITY {
            let undo_row = matches!(
                detection,
                Detection::D001
                    | Detection::D002
                    | Detection::D003
                    | Detection::D004
                    | Detection::D005
            );
            let expected = match undo_rows {
                _ if !undo_row => other_rows,
                FIRST_INSPECT => first_inspect(detection),
                _ => undo_rows,
            };
            let mut world = World::new(detection);
            if detection == Detection::D002 {
                // An acting second candidate, were the undo skipped.
                world.edit_pod(|pod| {
                    pod.containers[0].state =
                        ContainerState::Waiting(WaitingReason::ErrImageNeverPull);
                    pod.containers[0].image_pull_policy = PullPolicy::Never;
                });
            }
            edit(&mut world);
            let decision = world.decide();
            assert_eq!(key(decision.outcome()), expected, "{detection:?}: {label}");
            assert_eq!(evaluated(&decision), Vec::new(), "{detection:?}: {label}");
        }
    }
}

#[test]
fn an_owner_of_a_kind_kurita_does_not_read_is_identified_by_the_pods_controller() {
    for detection in POD_DETECTIONS {
        for (kind, controller) in [
            (ObjectKind::ReplicaSet, ControllerKind::ReplicaSet),
            (ObjectKind::StatefulSet, ControllerKind::StatefulSet),
            (ObjectKind::DaemonSet, ControllerKind::DaemonSet),
            (ObjectKind::Job, ControllerKind::Job),
        ] {
            let mut world = World::new(detection);
            world.incident.object.kind = kind;
            if let Some(sample) = &mut world.incident.sample {
                sample.controller = None;
            }
            world.edit_pod(|pod| {
                pod.controller = Some(PodController {
                    kind: controller,
                    uid: RS_OTHER,
                });
            });
            // The owner's UID is the Deployment's, not the Pod's controller's.
            assert_eq!(
                key(&world.outcome()),
                TARGET_REPLACED,
                "{detection:?}: {kind:?}"
            );
            // The owner is the Pod's controller: confirmed, and no candidate acts.
            world.incident.object.uid = Some(RS_OTHER);
            let outcome = world.outcome();
            assert!(!outcome.is_acting(), "{detection:?}: {kind:?}: {outcome:?}");
            assert_ne!(key(&outcome), TARGET_REPLACED, "{detection:?}: {kind:?}");
        }

        // A Pod that is its own owner.
        let mut world = World::new(detection);
        world.incident.object.kind = ObjectKind::Pod;
        world.incident.object.uid = Some(ELSEWHERE);
        assert_eq!(key(&world.outcome()), TARGET_REPLACED, "{detection:?}: Pod");
        world.incident.object.uid = Some(POD);
        assert!(!world.outcome().is_acting(), "{detection:?}: Pod");
    }
}

#[test]
fn no_acting_candidate_without_an_owner_identified_as_a_deployment() {
    for edit in [
        (|w: &mut World| w.incident.object.uid = None) as fn(&mut World),
        |w| w.incident.object.kind = ObjectKind::CronJob,
        |w| w.incident.object.kind = ObjectKind::Other,
    ] {
        let mut world = World::new(Detection::D002);
        world.edit_pod(|pod| {
            pod.containers[0].state = ContainerState::Waiting(WaitingReason::ErrImageNeverPull);
            pod.containers[0].image_pull_policy = PullPolicy::Never;
        });
        edit(&mut world);
        assert_eq!(key(&world.outcome()), "inspect:pod-events");

        let mut world = World::new(Detection::D003);
        edit(&mut world);
        assert_eq!(key(&world.outcome()), "inspect:node");

        let mut world = World::new(Detection::D009);
        edit(&mut world);
        assert_eq!(key(&world.outcome()), "needs-human:no-safe-action");
    }
}

/// A Deployment deleted and created again with the same name adopts the old ReplicaSets, which
/// then carry the new UID as their controller's; the revisions are the same. No undo, and no
/// candidate, may be about it.
#[test]
fn a_replaced_deployment_that_adopted_the_replica_sets_gets_no_undo() {
    let adopt = |w: &mut World| {
        w.edit_deployment(|d| d.uid = ELSEWHERE);
        w.edit_replica_sets(|sets| {
            sets.iter_mut()
                .for_each(|rs| rs.controller_uid = Some(ELSEWHERE));
        });
    };
    for detection in Detection::ALL {
        let mut world = World::new(detection);
        adopt(&mut world);
        let outcome = world.outcome();
        assert!(undone(&outcome).is_none(), "{detection:?}: {outcome:?}");
        if matches!(
            detection,
            Detection::D008 | Detection::D012 | Detection::D013
        ) {
            continue;
        }
        assert_eq!(key(&outcome), TARGET_REPLACED, "{detection:?}");
    }
}

#[test]
fn d011_reads_a_deployment_owner_by_its_uid() {
    for (label, expected, edit) in [
        (
            "another UID",
            TARGET_REPLACED,
            (|w: &mut World| w.edit_deployment(|d| d.uid = ELSEWHERE)) as fn(&mut World),
        ),
        ("gone", TARGET_REPLACED, |w| w.live.deployment = Read::Gone),
        ("unreadable", UNREADABLE, |w| {
            w.live.deployment = Read::Failed
        }),
    ] {
        let mut world = World::new(Detection::D011);
        edit(&mut world);
        assert_eq!(key(&world.outcome()), expected, "{label}");
    }
    // A ReplicaSet owner is found in the list by its UID, with no Deployment read.
    let mut world = World::new(Detection::D011);
    world.incident.object.kind = ObjectKind::ReplicaSet;
    world.incident.object.uid = Some(RS_NEW);
    world.live.deployment = Read::Failed;
    assert_eq!(key(&world.outcome()), "inspect:quota");
}
