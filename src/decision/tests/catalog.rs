//! Each row of 0006 §4, its live check and its candidates, holding and failing.

use super::*;

use ContainerState as S;
use NeedsHumanReason as H;
use NoneReason as N;

const NOT_REPRODUCED: Outcome = Outcome::None(N::NotReproduced);
const TARGET_REPLACED: Outcome = Outcome::None(N::TargetReplaced);
const UNREADABLE: Outcome = Outcome::NeedsHuman(H::Unreadable);
const UNCONFIRMABLE: Outcome = Outcome::NeedsHuman(H::Unconfirmable);
const LIVE_DIFFERS: Outcome = Outcome::NeedsHuman(H::LiveDiffers);
const NO_SAFE_ACTION: Outcome = Outcome::NeedsHuman(H::NoSafeAction);

/// A world for `detection` whose undo cannot hold (the Deployment is paused), so the row's next
/// candidate is what the decision returns.
fn without_undo(detection: Detection) -> World {
    let mut world = World::new(detection);
    world.deployment().paused = true;
    world
}

fn set_container(world: &mut World, edit: impl Fn(&mut LiveContainer)) {
    world.edit_pod(|pod| edit(&mut pod.containers[0]));
}

// The live check of the rows about a Pod.

#[test]
fn a_pod_detection_needs_the_sample_pod_read_again_with_its_uid() {
    for detection in POD_DETECTIONS {
        let mut world = World::new(detection);
        world.incident.sample = None;
        assert_eq!(
            world.outcome(),
            UNCONFIRMABLE,
            "{detection:?} without a sample"
        );

        let mut world = World::new(detection);
        world.live.pod = Read::Gone;
        assert_eq!(world.outcome(), TARGET_REPLACED, "{detection:?} gone");

        let mut world = World::new(detection);
        world.pod().uid = ELSEWHERE;
        assert_eq!(world.outcome(), TARGET_REPLACED, "{detection:?} replaced");

        let mut world = World::new(detection);
        world.live.pod = Read::Failed;
        assert_eq!(world.outcome(), UNREADABLE, "{detection:?} unreadable");

        let mut world = World::new(detection);
        world.set_pod(pod_showing(Detection::D014));
        let healthy = if detection == Detection::D006 {
            UNCONFIRMABLE
        } else {
            NOT_REPRODUCED
        };
        assert_eq!(world.outcome(), healthy, "{detection:?} healthy");
    }
}

#[test]
fn a_pod_showing_another_detection_differs_live() {
    for detection in POD_DETECTIONS {
        for other in POD_DETECTIONS {
            let mut world = World::new(detection);
            world.set_pod(pod_showing(other));
            let outcome = world.outcome();
            if other == detection
                || (matches!(detection, Detection::D007 | Detection::D010)
                    && matches!(other, Detection::D007 | Detection::D010))
            {
                assert_ne!(outcome, LIVE_DIFFERS, "{detection:?} as {other:?}");
            } else {
                assert_eq!(outcome, LIVE_DIFFERS, "{detection:?} as {other:?}");
            }
        }
    }
}

#[test]
fn d001_crash_loop_is_seen_as_kausa_sees_it() {
    let mut world = World::new(Detection::D001);
    set_container(&mut world, |c| {
        c.state = S::Terminated(TerminationReason::Other);
        c.restart_count = 1;
    });
    assert!(undone(&world.outcome()).is_some(), "terminated, restarted");

    set_container(&mut world, |c| c.restart_count = 0);
    assert_eq!(
        world.outcome(),
        NOT_REPRODUCED,
        "terminated, never restarted"
    );

    set_container(&mut world, |c| {
        c.state = S::Terminated(TerminationReason::Completed);
        c.restart_count = 4;
    });
    assert_eq!(world.outcome(), NOT_REPRODUCED, "completed");

    // kausa's `detect_container`: a restarted container terminated with any reason but
    // `Completed` is D001, `StartError` among them; one terminated without a reason is nothing.
    set_container(&mut world, |c| {
        c.state = S::Terminated(TerminationReason::StartError);
        c.restart_count = 1;
    });
    assert!(undone(&world.outcome()).is_some(), "StartError, restarted");
    set_container(&mut world, |c| {
        c.state = S::Terminated(TerminationReason::Absent)
    });
    assert_eq!(
        world.outcome(),
        NOT_REPRODUCED,
        "terminated without a reason"
    );

    let mut world = World::new(Detection::D001);
    world.edit_pod(|pod| pod.phase = PodPhase::Failed);
    assert_eq!(world.outcome(), NOT_REPRODUCED, "a failed Pod");

    let mut world = World::new(Detection::D001);
    set_container(&mut world, |c| {
        c.last_termination = Some(TerminationReason::OomKilled);
    });
    assert_eq!(world.outcome(), LIVE_DIFFERS, "OOMKilled is D003's");
    set_container(&mut world, |c| {
        c.last_termination = Some(TerminationReason::StartError);
    });
    assert_eq!(world.outcome(), LIVE_DIFFERS, "StartError is D004's");
}

#[test]
fn d001_proposes_an_undo_with_r5_and_r6_else_previous_logs() {
    let decision = World::new(Detection::D001).decide();
    assert_eq!(undone(decision.outcome()), Some((3, 2, image_only())));
    match decision.outcome() {
        Outcome::RolloutUndo(undo) => {
            assert_eq!(undo.deployment.uid, DEPLOYMENT);
            assert_eq!(undo.deployment.name.as_str(), "web");
            assert_eq!(undo.deployment.namespace.as_str(), "shop");
        }
        other => panic!("{other:?}"),
    }

    let world = without_undo(Detection::D001);
    assert_eq!(
        inspected(&world.outcome()),
        Some((InspectWhat::PreviousLogs, TargetKind::Pod, POD))
    );
}

#[test]
fn d002_is_seen_for_each_pull_reason() {
    for reason in [
        WaitingReason::ErrImagePull,
        WaitingReason::ImagePullBackOff,
        WaitingReason::InvalidImageName,
        WaitingReason::ErrImageNeverPull,
    ] {
        let mut world = without_undo(Detection::D002);
        set_container(&mut world, |c| c.state = S::Waiting(reason));
        assert_eq!(
            inspected(&world.outcome()),
            Some((InspectWhat::PodEvents, TargetKind::Pod, POD)),
            "{reason:?}"
        );
    }
    let mut world = World::new(Detection::D002);
    set_container(&mut world, |c| c.state = S::Waiting(WaitingReason::Other));
    assert_eq!(world.outcome(), NOT_REPRODUCED);
}

#[test]
fn d002_sets_the_pull_policy_only_for_never_and_err_image_never_pull() {
    let mut world = without_undo(Detection::D002);
    set_container(&mut world, |c| {
        c.state = S::Waiting(WaitingReason::ErrImageNeverPull);
        c.image_pull_policy = PullPolicy::Never;
    });
    match world.outcome() {
        Outcome::SetImagePullPolicy(set) => {
            assert_eq!(set.container.as_str(), "app");
            assert_eq!(set.from, PullPolicyFrom::Never);
        }
        other => panic!("{other:?}"),
    }

    set_container(&mut world, |c| {
        c.image_pull_policy = PullPolicy::IfNotPresent
    });
    assert_eq!(
        inspected(&world.outcome()).map(|(what, ..)| what),
        Some(InspectWhat::PodEvents),
        "another policy"
    );

    set_container(&mut world, |c| {
        c.state = S::Waiting(WaitingReason::ErrImagePull);
        c.image_pull_policy = PullPolicy::Never;
    });
    assert_eq!(
        inspected(&world.outcome()).map(|(what, ..)| what),
        Some(InspectWhat::PodEvents),
        "another reason"
    );
}

#[test]
fn d002_prefers_the_undo_when_r_holds() {
    let mut world = World::new(Detection::D002);
    set_container(&mut world, |c| {
        c.state = S::Waiting(WaitingReason::ErrImageNeverPull);
        c.image_pull_policy = PullPolicy::Never;
    });
    assert!(undone(&world.outcome()).is_some());
}

#[test]
fn d003_is_seen_on_the_current_or_last_termination() {
    let mut world = without_undo(Detection::D003);
    set_container(&mut world, |c| {
        c.state = S::Terminated(TerminationReason::OomKilled);
        c.last_termination = None;
        c.restart_count = 0;
    });
    assert!(matches!(world.outcome(), Outcome::RaiseMemoryLimit(_)));

    set_container(&mut world, |c| {
        c.state = S::Running;
        c.last_termination = Some(TerminationReason::OomKilled);
    });
    assert_eq!(world.outcome(), NOT_REPRODUCED, "running again");
}

#[test]
fn d003_raises_the_memory_limit_only_when_one_is_set_else_inspects_the_node() {
    let world = without_undo(Detection::D003);
    match world.outcome() {
        Outcome::RaiseMemoryLimit(raise) => {
            assert_eq!(raise.container.as_str(), "app");
            assert_eq!(raise.from, bytes(128 << 20));
        }
        other => panic!("{other:?}"),
    }

    let mut world = without_undo(Detection::D003);
    set_container(&mut world, |c| c.memory_limit = None);
    assert_eq!(
        inspected(&world.outcome()),
        Some((InspectWhat::Node, TargetKind::Pod, POD))
    );

    let mut world = World::new(Detection::D003);
    assert!(undone(&world.outcome()).is_some(), "the undo comes first");
    world.diff().differs.resources = true;
    assert!(
        undone(&world.outcome()).is_some(),
        "D003 needs R only, not R6"
    );
}

#[test]
fn d004_is_seen_for_each_creation_reason_and_a_crash_loop_after_start_error() {
    for reason in [
        WaitingReason::CreateContainerConfigError,
        WaitingReason::CreateContainerError,
        WaitingReason::RunContainerError,
    ] {
        let mut world = without_undo(Detection::D004);
        set_container(&mut world, |c| c.state = S::Waiting(reason));
        assert_eq!(
            inspected(&world.outcome()),
            Some((InspectWhat::PodEvents, TargetKind::Pod, POD)),
            "{reason:?}"
        );
    }
    let mut world = without_undo(Detection::D004);
    set_container(&mut world, |c| {
        c.state = S::Waiting(WaitingReason::CrashLoopBackOff);
        c.last_termination = Some(TerminationReason::StartError);
    });
    assert!(
        inspected(&world.outcome()).is_some(),
        "crash loop after StartError"
    );

    // Terminated with `StartError` is not D004's in kausa: restarted, it is D001's; never
    // restarted, it is no detection.
    set_container(&mut world, |c| {
        c.state = S::Terminated(TerminationReason::StartError);
        c.restart_count = 1;
    });
    assert_eq!(world.outcome(), LIVE_DIFFERS, "StartError, restarted");

    set_container(&mut world, |c| c.restart_count = 0);
    assert_eq!(
        world.outcome(),
        NOT_REPRODUCED,
        "StartError, never restarted"
    );
}

#[test]
fn d004_needs_r5_and_r6_for_an_undo() {
    assert!(undone(&World::new(Detection::D004).outcome()).is_some());
    let mut world = World::new(Detection::D004);
    world.replica_set(RS_OLD).ready_replicas = 0;
    assert_eq!(
        inspected(&world.outcome()).map(|(what, ..)| what),
        Some(InspectWhat::PodEvents)
    );
    let mut world = World::new(Detection::D004);
    world.diff().differs.env = true;
    assert_eq!(
        inspected(&world.outcome()).map(|(what, ..)| what),
        Some(InspectWhat::PodEvents)
    );
}

#[test]
fn d005_is_seen_while_pending_and_unscheduled() {
    assert!(undone(&World::new(Detection::D005).outcome()).is_some());
    let world = without_undo(Detection::D005);
    assert_eq!(
        inspected(&world.outcome()),
        Some((InspectWhat::PodEvents, TargetKind::Pod, POD))
    );
    let mut world = World::new(Detection::D005);
    world.edit_pod(|pod| pod.pod_scheduled = ConditionStatus::Unknown);
    assert_eq!(world.outcome(), NOT_REPRODUCED);
    let mut world = World::new(Detection::D005);
    world.edit_pod(|pod| pod.phase = PodPhase::Running);
    assert_eq!(world.outcome(), NOT_REPRODUCED);
}

#[test]
fn d006_inspects_only_a_failing_readiness_probe() {
    assert_eq!(
        inspected(&World::new(Detection::D006).outcome()),
        Some((InspectWhat::PodEvents, TargetKind::Pod, POD))
    );
    let mut world = World::new(Detection::D006);
    set_container(&mut world, |c| c.has_readiness_probe = false);
    assert_eq!(world.outcome(), UNCONFIRMABLE, "no readiness probe");

    let mut world = World::new(Detection::D006);
    set_container(&mut world, |c| c.ready = true);
    assert_eq!(world.outcome(), UNCONFIRMABLE, "ready");

    let mut world = World::new(Detection::D006);
    set_container(&mut world, |c| c.state = S::Waiting(WaitingReason::Other));
    assert_eq!(world.outcome(), UNCONFIRMABLE, "not running");
}

#[test]
fn d007_and_d010_are_seen_while_scheduled_and_not_ready_to_start() {
    for (detection, what) in [
        (Detection::D007, InspectWhat::PodEvents),
        (Detection::D010, InspectWhat::Node),
    ] {
        for ready in [
            ConditionStatus::False,
            ConditionStatus::Unknown,
            ConditionStatus::Absent,
        ] {
            let mut world = World::new(detection);
            world.edit_pod(|pod| pod.ready_to_start_containers = ready);
            assert_eq!(
                inspected(&world.outcome()),
                Some((what, TargetKind::Pod, POD)),
                "{detection:?} {ready:?}"
            );
        }
        let mut world = World::new(detection);
        world.edit_pod(|pod| pod.ready_to_start_containers = ConditionStatus::True);
        assert_eq!(world.outcome(), NOT_REPRODUCED, "{detection:?}");
        let mut world = World::new(detection);
        world.edit_pod(|pod| pod.phase = PodPhase::Running);
        assert_eq!(world.outcome(), NOT_REPRODUCED, "{detection:?}");
    }
}

#[test]
fn d009_is_seen_on_an_evicted_pod_that_was_not_rejected() {
    let mut world = World::new(Detection::D009);
    world.edit_pod(|pod| pod.rejected_at_admission = true);
    let decision = world.decide();
    assert_eq!(decision.outcome(), &NOT_REPRODUCED);
    assert_eq!(
        decision.preconditions().held(PreconditionId::E1),
        Some(false)
    );

    let mut world = World::new(Detection::D009);
    world.edit_pod(|pod| pod.evicted = false);
    assert_eq!(world.outcome(), NOT_REPRODUCED);
}

// The rows not about a Pod.

#[test]
fn d008_without_regarding_reads_only_a_job_that_is_its_own_owner() {
    assert_eq!(
        inspected(&World::new(Detection::D008).outcome()),
        Some((InspectWhat::PreviousLogs, TargetKind::Job, JOB))
    );
    for kind in [
        ObjectKind::CronJob,
        ObjectKind::Other,
        ObjectKind::Deployment,
    ] {
        let mut world = World::new(Detection::D008);
        world.incident.object.kind = kind;
        assert_eq!(world.outcome(), UNCONFIRMABLE, "{kind:?}");
    }
    let mut world = World::new(Detection::D008);
    world.incident.object.uid = None;
    assert_eq!(world.outcome(), UNCONFIRMABLE, "no UID");

    let mut world = World::new(Detection::D008);
    world.live.job = Read::Gone;
    assert_eq!(world.outcome(), TARGET_REPLACED);
    let mut world = World::new(Detection::D008);
    world.incident.object.uid = Some(ELSEWHERE);
    assert_eq!(world.outcome(), TARGET_REPLACED);
    let mut world = World::new(Detection::D008);
    world.live.job = Read::Failed;
    assert_eq!(world.outcome(), UNREADABLE);
    let mut world = World::new(Detection::D008);
    world.live.job = Read::Found(LiveJob {
        uid: JOB,
        name: name("backup"),
        failed: false,
    });
    assert_eq!(world.outcome(), NOT_REPRODUCED);
}

/// 0008 point 6: `D008` of a Job with a controller reads the Job `regarding` names, and compares
/// the UID when there is one: it gets its `inspect` too.
#[test]
fn d008_with_regarding_reads_the_job_it_names() {
    let job = |uid| Regarding {
        kind: RegardingKind::Job,
        uid,
    };
    let expected = Some((InspectWhat::PreviousLogs, TargetKind::Job, JOB));
    for kind in [
        ObjectKind::CronJob,
        ObjectKind::Other,
        ObjectKind::Deployment,
    ] {
        let mut world = World::new(Detection::D008);
        world.incident.object.kind = kind;
        world.incident.regarding = Some(job(Some(JOB)));
        assert_eq!(inspected(&world.outcome()), expected, "{kind:?}");
        world.incident.object.uid = None;
        world.incident.regarding = Some(job(None));
        assert_eq!(inspected(&world.outcome()), expected, "{kind:?}, no UID");
    }
    let mut world = World::new(Detection::D008);
    world.incident.regarding = Some(job(Some(JOB)));
    assert_eq!(inspected(&world.outcome()), expected, "its own owner");

    let mut world = World::new(Detection::D008);
    world.incident.object.kind = ObjectKind::CronJob;
    world.incident.regarding = Some(job(Some(ELSEWHERE)));
    assert_eq!(
        world.outcome(),
        TARGET_REPLACED,
        "regarding has another UID"
    );

    let mut world = World::new(Detection::D008);
    world.incident.regarding = Some(job(Some(JOB)));
    world.incident.object.uid = Some(ELSEWHERE);
    assert_eq!(
        world.outcome(),
        TARGET_REPLACED,
        "the Job owner has another UID"
    );

    let mut world = World::new(Detection::D008);
    world.incident.object.kind = ObjectKind::CronJob;
    world.incident.regarding = Some(job(Some(JOB)));
    world.live.job = Read::Gone;
    assert_eq!(world.outcome(), TARGET_REPLACED, "gone");
    world.live.job = Read::Failed;
    assert_eq!(world.outcome(), UNREADABLE, "unreadable");

    let mut world = World::new(Detection::D008);
    world.incident.regarding = Some(job(Some(JOB)));
    if let Read::Found(live) = &mut world.live.job {
        live.failed = false;
    }
    assert_eq!(world.outcome(), NOT_REPRODUCED);

    for kind in [
        RegardingKind::ReplicaSet,
        RegardingKind::StatefulSet,
        RegardingKind::DaemonSet,
        RegardingKind::CronJob,
        RegardingKind::PersistentVolumeClaim,
        RegardingKind::HorizontalPodAutoscaler,
    ] {
        let mut world = World::new(Detection::D008);
        world.incident.regarding = Some(Regarding {
            kind,
            uid: Some(JOB),
        });
        assert_eq!(world.outcome(), UNCONFIRMABLE, "regarding a {kind:?}");
    }
}

/// A Job that is its own owner is read by the owner's name and UID (0006 §4); 0008 point 6 changes
/// only a Job with a controller, so `regarding` unlocks nothing: without the object's UID it is
/// unconfirmable, and a Job of that name with another UID is never named.
#[test]
fn d008_of_a_job_that_is_its_own_owner_needs_the_owners_uid_whatever_regarding_holds() {
    let job = |uid| Regarding {
        kind: RegardingKind::Job,
        uid,
    };
    let mut world = World::new(Detection::D008);
    world.incident.object.uid = None;
    assert_eq!(world.outcome(), UNCONFIRMABLE, "no regarding");
    world.incident.regarding = Some(job(None));
    assert_eq!(world.outcome(), UNCONFIRMABLE, "regarding without a UID");
    world.incident.regarding = Some(job(Some(JOB)));
    assert_eq!(world.outcome(), UNCONFIRMABLE, "regarding with a UID");

    // A Job of the same name, created again with another UID.
    for regarding in [None, Some(job(None)), Some(job(Some(JOB)))] {
        for object_uid in [None, Some(JOB)] {
            let mut world = World::new(Detection::D008);
            world.incident.object.uid = object_uid;
            world.incident.regarding = regarding;
            if let Read::Found(live) = &mut world.live.job {
                live.uid = ELSEWHERE;
            }
            let outcome = world.outcome();
            assert!(
                inspected(&outcome).is_none() && !outcome.is_acting(),
                "{regarding:?}, {object_uid:?}: {outcome:?}"
            );
        }
    }
    // With the owner's UID and a `regarding` without one, the Job is read by the owner's UID.
    let mut world = World::new(Detection::D008);
    world.incident.regarding = Some(job(None));
    assert_eq!(
        inspected(&world.outcome()),
        Some((InspectWhat::PreviousLogs, TargetKind::Job, JOB))
    );
    if let Read::Found(live) = &mut world.live.job {
        live.uid = ELSEWHERE;
    }
    assert_eq!(world.outcome(), TARGET_REPLACED);
}

#[test]
fn d011_inspects_quota_for_a_replica_set_with_replica_failure() {
    assert_eq!(
        inspected(&World::new(Detection::D011).outcome()),
        Some((InspectWhat::Quota, TargetKind::ReplicaSet, RS_NEW))
    );

    let mut world = World::new(Detection::D011);
    world.replica_set(RS_NEW).replica_failure = false;
    world.replica_set(RS_OLD).replica_failure = true;
    assert_eq!(
        inspected(&world.outcome()).map(|(_, _, uid)| uid),
        Some(RS_OLD),
        "any ReplicaSet the Deployment controls"
    );

    let mut world = World::new(Detection::D011);
    world.replica_set(RS_NEW).controller_uid = Some(ELSEWHERE);
    assert_eq!(world.outcome(), NOT_REPRODUCED, "another owner's");

    let mut world = World::new(Detection::D011);
    world.replica_set(RS_NEW).replica_failure = false;
    assert_eq!(world.outcome(), NOT_REPRODUCED);

    let mut world = World::new(Detection::D011);
    world.live.replica_sets = Listed::Failed;
    assert_eq!(world.outcome(), UNREADABLE);
}

#[test]
fn d011_on_a_replica_set_owner_reads_that_replica_set() {
    let mut world = World::new(Detection::D011);
    world.incident.object = IncidentObject {
        kind: ObjectKind::ReplicaSet,
        uid: Some(RS_NEW),
    };
    assert_eq!(
        inspected(&world.outcome()).map(|(_, _, uid)| uid),
        Some(RS_NEW)
    );
    world.incident.object.uid = Some(RS_OLD);
    assert_eq!(world.outcome(), NOT_REPRODUCED, "the owner has no failure");
    world.incident.object.uid = Some(ELSEWHERE);
    assert_eq!(world.outcome(), TARGET_REPLACED, "the owner is gone");
}

#[test]
fn d011_of_any_other_owner_is_unconfirmable() {
    for kind in [
        ObjectKind::StatefulSet,
        ObjectKind::DaemonSet,
        ObjectKind::Job,
        ObjectKind::CronJob,
        ObjectKind::Other,
    ] {
        let mut world = World::new(Detection::D011);
        world.incident.object.kind = kind;
        assert_eq!(world.outcome(), UNCONFIRMABLE, "{kind:?}");
    }
    let mut world = World::new(Detection::D011);
    world.incident.object.uid = None;
    assert_eq!(world.outcome(), UNCONFIRMABLE, "no UID");
}

/// 0008 point 6: the ReplicaSet `regarding` names is read by its name, its UID compared when
/// there is one; under a Deployment owner with a UID, it must be that Deployment's.
#[test]
fn d011_regarding_reads_the_replica_set_it_names() {
    let replica_set = |uid| {
        Some(Regarding {
            kind: RegardingKind::ReplicaSet,
            uid,
        })
    };
    let mut world = World::new(Detection::D011);
    world.incident.regarding = replica_set(Some(RS_NEW));
    let expected = Some((InspectWhat::Quota, TargetKind::ReplicaSet, RS_NEW));
    assert_eq!(inspected(&world.outcome()), expected);
    world.live.replica_sets = Listed::Failed;
    assert_eq!(
        inspected(&world.outcome()),
        expected,
        "the list is not read"
    );

    let mut world = World::new(Detection::D011);
    world.incident.regarding = replica_set(None);
    assert_eq!(inspected(&world.outcome()), expected, "no regarding UID");
    world.incident.object.uid = None;
    assert_eq!(
        inspected(&world.outcome()),
        expected,
        "no UID at all: read by name"
    );

    let mut world = World::new(Detection::D011);
    world.incident.regarding = replica_set(Some(RS_OLD));
    assert_eq!(world.outcome(), TARGET_REPLACED, "read with another UID");
    let old = world.replica_set(RS_OLD).clone();
    world.live.replica_set = Read::Found(old);
    assert_eq!(
        world.outcome(),
        NOT_REPRODUCED,
        "named, without the failure"
    );

    let mut world = World::new(Detection::D011);
    world.incident.regarding = replica_set(Some(RS_NEW));
    if let Read::Found(rs) = &mut world.live.replica_set {
        rs.controller_uid = Some(ELSEWHERE);
    }
    assert_eq!(
        world.outcome(),
        TARGET_REPLACED,
        "another Deployment's ReplicaSet"
    );

    let mut world = World::new(Detection::D011);
    world.incident.regarding = replica_set(Some(RS_NEW));
    world.live.replica_set = Read::Gone;
    assert_eq!(world.outcome(), TARGET_REPLACED, "gone");
    world.live.replica_set = Read::Failed;
    assert_eq!(world.outcome(), UNREADABLE, "unreadable");

    let mut world = World::new(Detection::D011);
    world.incident.regarding = replica_set(Some(RS_NEW));
    world.live.deployment = Read::Failed;
    assert_eq!(
        world.outcome(),
        UNREADABLE,
        "the Deployment owner unreadable"
    );
    world.live.deployment = Read::Gone;
    assert_eq!(
        world.outcome(),
        TARGET_REPLACED,
        "the Deployment owner gone"
    );

    let mut world = World::new(Detection::D011);
    world.incident.object = IncidentObject {
        kind: ObjectKind::ReplicaSet,
        uid: Some(RS_NEW),
    };
    world.incident.regarding = replica_set(None);
    assert_eq!(inspected(&world.outcome()), expected, "a ReplicaSet owner");
    world.incident.object.uid = Some(ELSEWHERE);
    assert_eq!(
        world.outcome(),
        TARGET_REPLACED,
        "the ReplicaSet owner has another UID"
    );

    let mut world = World::new(Detection::D011);
    world.incident.object.kind = ObjectKind::StatefulSet;
    world.incident.regarding = replica_set(Some(RS_NEW));
    assert_eq!(
        world.outcome(),
        UNCONFIRMABLE,
        "an owner kurita does not read"
    );

    for kind in [
        RegardingKind::Job,
        RegardingKind::StatefulSet,
        RegardingKind::DaemonSet,
        RegardingKind::CronJob,
    ] {
        let mut world = World::new(Detection::D011);
        world.incident.regarding = Some(Regarding {
            kind,
            uid: Some(RS_NEW),
        });
        assert_eq!(world.outcome(), UNCONFIRMABLE, "regarding a {kind:?}");
    }
}

#[test]
fn d012_inspects_the_storage_class_while_c1_holds() {
    let decision = World::new(Detection::D012).decide();
    assert_eq!(
        inspected(decision.outcome()),
        Some((
            InspectWhat::StorageClass,
            TargetKind::PersistentVolumeClaim,
            CLAIM
        ))
    );
    assert_eq!(evaluated(&decision), vec![(PreconditionId::C1, true)]);

    let mut world = World::new(Detection::D012);
    world.live.claim = Read::Gone;
    assert_eq!(world.outcome(), TARGET_REPLACED);
    world.live.claim = Read::Failed;
    assert_eq!(world.outcome(), UNREADABLE);
    let mut world = World::new(Detection::D012);
    world.incident.object.kind = ObjectKind::Deployment;
    assert_eq!(world.outcome(), UNCONFIRMABLE);
}

#[test]
fn d013_inspects_the_metrics_api_while_c2_holds() {
    let decision = World::new(Detection::D013).decide();
    assert_eq!(
        inspected(decision.outcome()),
        Some((
            InspectWhat::MetricsApi,
            TargetKind::HorizontalPodAutoscaler,
            AUTOSCALER
        ))
    );
    assert_eq!(evaluated(&decision), vec![(PreconditionId::C2, true)]);

    let mut world = World::new(Detection::D013);
    world.live.autoscaler = Read::Gone;
    assert_eq!(world.outcome(), TARGET_REPLACED);
    world.live.autoscaler = Read::Failed;
    assert_eq!(world.outcome(), UNREADABLE);
    let mut world = World::new(Detection::D013);
    world.incident.object.uid = None;
    assert_eq!(world.outcome(), UNCONFIRMABLE);
}

#[test]
fn d014_is_seen_while_the_progress_deadline_is_exceeded() {
    for progressing in [
        Progressing::TrueRollingOut,
        Progressing::Other,
        Progressing::Absent,
    ] {
        let mut world = World::new(Detection::D014);
        world.deployment().progressing = progressing;
        assert_eq!(world.outcome(), NOT_REPRODUCED, "{progressing:?}");
    }
    let mut world = World::new(Detection::D014);
    world.deployment().paused = true;
    assert_eq!(world.outcome(), NOT_REPRODUCED, "paused");
    let mut world = World::new(Detection::D014);
    world.deployment().observed_generation = Some(4);
    assert_eq!(world.outcome(), NOT_REPRODUCED, "not observed yet");
    world.deployment().observed_generation = None;
    assert_eq!(world.outcome(), NOT_REPRODUCED, "never observed");

    let mut world = World::new(Detection::D014);
    world.live.deployment = Read::Gone;
    assert_eq!(world.outcome(), TARGET_REPLACED);
    world.live.deployment = Read::Failed;
    assert_eq!(world.outcome(), UNREADABLE);
    let mut world = World::new(Detection::D014);
    world.deployment().uid = ELSEWHERE;
    assert_eq!(world.outcome(), TARGET_REPLACED);
    let mut world = World::new(Detection::D014);
    world.incident.object.uid = None;
    assert_eq!(world.outcome(), UNCONFIRMABLE);
    world.incident.object = IncidentObject {
        kind: ObjectKind::StatefulSet,
        uid: Some(DEPLOYMENT),
    };
    assert_eq!(world.outcome(), UNCONFIRMABLE);
}

#[test]
fn d014_undoes_else_names_the_controller_else_needs_a_person() {
    let decision = World::new(Detection::D014).decide();
    assert_eq!(undone(decision.outcome()), Some((3, 2, image_only())));
    assert!(
        evaluated(&decision).iter().all(|&(_, held)| held),
        "R1 to R6 hold"
    );

    let mut world = World::new(Detection::D014);
    world.deployment().controlled = true;
    let decision = world.decide();
    assert_eq!(decision.outcome(), &human(H::ControllerOwned));
    assert_eq!(
        decision.preconditions().held(PreconditionId::R1),
        Some(false)
    );

    let mut world = World::new(Detection::D014);
    world.replica_set(RS_OLD).ready_replicas = 0;
    assert_eq!(world.outcome(), NO_SAFE_ACTION, "R5 fails");
    world.deployment().controlled = true;
    assert_eq!(
        world.outcome(),
        human(H::ControllerOwned),
        "controlled, whatever else fails"
    );

    let mut world = World::new(Detection::D014);
    world.diff().same_repositories = false;
    assert_eq!(world.outcome(), NO_SAFE_ACTION, "R6 fails");
}
