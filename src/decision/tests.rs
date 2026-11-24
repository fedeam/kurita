//! Unit tests of the decision core.
//!
//! [`World::new`] builds, for each detection, an incident and live observations on which the
//! row's first candidate holds; each test changes what it is about and checks the decision.
//! `allowed` holds the table of allowed outcomes, transcribed from 0006 §4 and 0007 point 5
//! independently of the implementation; `walk` checks every decision of a cartesian walk against
//! it.

use super::*;

mod allowed;
mod catalog;
mod guard_order;
mod identity;
mod preconditions;
mod walk;

pub(super) const DEPLOYMENT: Uid = Uid::from_bytes([1; 16]);
pub(super) const RS_NEW: Uid = Uid::from_bytes([2; 16]);
pub(super) const RS_OLD: Uid = Uid::from_bytes([3; 16]);
pub(super) const RS_TWIN: Uid = Uid::from_bytes([4; 16]);
pub(super) const RS_OTHER: Uid = Uid::from_bytes([5; 16]);
pub(super) const POD: Uid = Uid::from_bytes([10; 16]);
pub(super) const OTHER_POD: Uid = Uid::from_bytes([11; 16]);
pub(super) const JOB: Uid = Uid::from_bytes([20; 16]);
pub(super) const CLAIM: Uid = Uid::from_bytes([30; 16]);
pub(super) const AUTOSCALER: Uid = Uid::from_bytes([40; 16]);
pub(super) const ELSEWHERE: Uid = Uid::from_bytes([99; 16]);

/// The detections whose incident carries a sample Pod (0006 §4, the rows whose live check reads
/// a Pod), written out here rather than taken from the implementation.
pub(super) const POD_DETECTIONS: [Detection; 9] = [
    Detection::D001,
    Detection::D002,
    Detection::D003,
    Detection::D004,
    Detection::D005,
    Detection::D006,
    Detection::D007,
    Detection::D009,
    Detection::D010,
];

pub(super) fn is_pod_detection(detection: Detection) -> bool {
    POD_DETECTIONS.contains(&detection)
}

pub(super) fn name(text: &str) -> ObjectName {
    ObjectName::new(text).expect("a valid object name")
}

pub(super) fn revision(value: u64) -> Revision {
    Revision::new(value).expect("a valid revision")
}

pub(super) fn bytes(value: u64) -> Bytes {
    Bytes::new(value).expect("a valid size")
}

pub(super) fn container(state: ContainerState) -> LiveContainer {
    LiveContainer {
        name: ContainerName::new("app").expect("a valid container name"),
        state,
        last_termination: None,
        restart_count: 0,
        ready: false,
        has_readiness_probe: false,
        memory_limit: None,
        image_pull_policy: PullPolicy::IfNotPresent,
    }
}

/// The sample Pod, controlled by the newest ReplicaSet, showing `detection` now. For a detection
/// that is not about a Pod, a healthy running Pod.
pub(super) fn pod_showing(detection: Detection) -> LivePod {
    use ContainerState as S;
    let mut pod = LivePod {
        uid: POD,
        name: name("web-1"),
        controller: Some(PodController {
            kind: ControllerKind::ReplicaSet,
            uid: RS_NEW,
        }),
        phase: PodPhase::Running,
        evicted: false,
        rejected_at_admission: false,
        pod_scheduled: ConditionStatus::True,
        ready_to_start_containers: ConditionStatus::True,
        containers: Vec::new(),
    };
    let mut c = container(S::Running);
    c.ready = true;
    match detection {
        Detection::D001 => {
            c.state = S::Waiting(WaitingReason::CrashLoopBackOff);
            c.last_termination = Some(TerminationReason::Other);
            c.restart_count = 3;
            c.ready = false;
        }
        Detection::D002 => {
            pod.phase = PodPhase::Pending;
            c.state = S::Waiting(WaitingReason::ErrImagePull);
            c.ready = false;
        }
        Detection::D003 => {
            c.state = S::Waiting(WaitingReason::CrashLoopBackOff);
            c.last_termination = Some(TerminationReason::OomKilled);
            c.restart_count = 2;
            c.memory_limit = Some(bytes(128 << 20));
            c.ready = false;
        }
        Detection::D004 => {
            pod.phase = PodPhase::Pending;
            c.state = S::Waiting(WaitingReason::CreateContainerConfigError);
            c.ready = false;
        }
        Detection::D005 => {
            pod.phase = PodPhase::Pending;
            pod.pod_scheduled = ConditionStatus::False;
            pod.ready_to_start_containers = ConditionStatus::False;
            c.state = S::Waiting(WaitingReason::Other);
            c.ready = false;
        }
        Detection::D006 => {
            c.has_readiness_probe = true;
            c.ready = false;
        }
        Detection::D007 | Detection::D010 => {
            pod.phase = PodPhase::Pending;
            pod.ready_to_start_containers = ConditionStatus::False;
            c.state = S::Waiting(WaitingReason::Other);
            c.ready = false;
        }
        Detection::D009 => {
            pod.phase = PodPhase::Failed;
            pod.evicted = true;
            c.state = S::Terminated(TerminationReason::Other);
            c.ready = false;
        }
        Detection::D008 | Detection::D011 | Detection::D012 | Detection::D013 | Detection::D014 => {
        }
    }
    pod.containers.push(c);
    pod
}

pub(super) fn replica_set(uid: Uid, pod_name: &str, rev: u64, ready: u32) -> LiveReplicaSet {
    LiveReplicaSet {
        uid,
        name: name(pod_name),
        controller_uid: Some(DEPLOYMENT),
        revision: Some(revision(rev)),
        available_replicas: ready,
        ready_replicas: ready,
        replica_failure: false,
    }
}

pub(super) fn image_only() -> Differs {
    Differs {
        image: true,
        ..Differs::default()
    }
}

/// One incident, what kurita read live, and the guards.
#[derive(Clone, Debug)]
pub(super) struct World {
    pub(super) incident: Incident,
    pub(super) live: Observations,
    pub(super) guards: Guards,
}

impl World {
    /// A world where the first candidate of `detection`'s row holds.
    pub(super) fn new(detection: Detection) -> World {
        let (kind, uid) = match detection {
            Detection::D008 => (ObjectKind::Job, JOB),
            Detection::D012 => (ObjectKind::PersistentVolumeClaim, CLAIM),
            Detection::D013 => (ObjectKind::HorizontalPodAutoscaler, AUTOSCALER),
            _ => (ObjectKind::Deployment, DEPLOYMENT),
        };
        let pod_detection = is_pod_detection(detection);
        let incident = Incident {
            detection,
            namespace: Namespace::new("shop").expect("a valid namespace"),
            object: IncidentObject {
                kind,
                uid: Some(uid),
            },
            sample: pod_detection.then_some(Sample {
                pod_uid: POD,
                controller: Some(SampleController {
                    kind: ControllerKind::ReplicaSet,
                    uid: RS_NEW,
                    revision: Some(revision(3)),
                }),
            }),
            deployment: (detection == Detection::D014).then_some(DeploymentAtDetection {
                generation: 5,
                revision: revision(3),
            }),
            regarding: None,
            missing: Missing::default(),
        };
        let pod = pod_showing(detection);
        let mut newest = replica_set(RS_NEW, "web-new", 3, 0);
        newest.replica_failure = detection == Detection::D011;
        let pods = if pod_detection {
            vec![pod.clone()]
        } else {
            Vec::new()
        };
        let live = Observations {
            pod: if pod_detection {
                Read::Found(pod)
            } else {
                Read::Failed
            },
            deployment: Read::Found(LiveDeployment {
                uid: DEPLOYMENT,
                name: name("web"),
                controlled: false,
                paused: false,
                generation: 5,
                observed_generation: Some(5),
                revision: Some(revision(3)),
                progressing: if detection == Detection::D014 {
                    Progressing::FalseDeadlineExceeded
                } else {
                    Progressing::TrueRollingOut
                },
            }),
            replica_sets: Listed::Items(vec![newest.clone(), replica_set(RS_OLD, "web-old", 2, 2)]),
            replica_set: Read::Found(newest),
            pods: Listed::Items(pods),
            template_diffs: vec![TemplateDiff {
                newer: RS_NEW,
                older: RS_OLD,
                differs: image_only(),
                same_containers: true,
                same_repositories: true,
            }],
            job: Read::Found(LiveJob {
                uid: JOB,
                name: name("backup"),
                failed: true,
            }),
            claim: Read::Found(LiveClaim {
                uid: CLAIM,
                name: name("data"),
                phase: ClaimPhase::Pending,
                volume_name_empty: true,
            }),
            autoscaler: Read::Found(LiveAutoscaler {
                uid: AUTOSCALER,
                name: name("web"),
                scaling_active: (ConditionStatus::False, ScalingActiveReason::FailedGetMetric),
                able_to_scale: (ConditionStatus::True, AbleToScaleReason::Other),
            }),
        };
        World {
            incident,
            live,
            guards: Guards::default(),
        }
    }

    pub(super) fn decide(&self) -> Decision {
        decide(&self.incident, &self.live, &self.guards)
    }

    pub(super) fn outcome(&self) -> Outcome {
        self.decide().outcome().clone()
    }

    pub(super) fn pod(&mut self) -> &mut LivePod {
        match &mut self.live.pod {
            Read::Found(pod) => pod,
            other => panic!("no live Pod: {other:?}"),
        }
    }

    /// Sets the sample Pod, in `pod` and in the listed Pods.
    pub(super) fn set_pod(&mut self, pod: LivePod) {
        if let Listed::Items(pods) = &mut self.live.pods {
            pods.retain(|p| p.uid != pod.uid);
            pods.insert(0, pod.clone());
        }
        self.live.pod = Read::Found(pod);
    }

    /// Changes the sample Pod, in `pod` and in the listed Pods.
    pub(super) fn edit_pod(&mut self, edit: impl Fn(&mut LivePod)) {
        if let Read::Found(pod) = &mut self.live.pod {
            edit(pod);
        }
        if let Listed::Items(pods) = &mut self.live.pods {
            pods.iter_mut().filter(|p| p.uid == POD).for_each(&edit);
        }
    }

    pub(super) fn deployment(&mut self) -> &mut LiveDeployment {
        match &mut self.live.deployment {
            Read::Found(deployment) => deployment,
            other => panic!("no live Deployment: {other:?}"),
        }
    }

    /// Changes the live Deployment, if one was read.
    pub(super) fn edit_deployment(&mut self, edit: impl FnOnce(&mut LiveDeployment)) {
        if let Read::Found(deployment) = &mut self.live.deployment {
            edit(deployment);
        }
    }

    /// Changes the listed ReplicaSets, if they were listed.
    pub(super) fn edit_replica_sets(&mut self, edit: impl FnOnce(&mut Vec<LiveReplicaSet>)) {
        if let Listed::Items(replica_sets) = &mut self.live.replica_sets {
            edit(replica_sets);
        }
    }

    pub(super) fn replica_sets(&mut self) -> &mut Vec<LiveReplicaSet> {
        match &mut self.live.replica_sets {
            Listed::Items(replica_sets) => replica_sets,
            Listed::Failed => panic!("the ReplicaSets were not listed"),
        }
    }

    pub(super) fn replica_set(&mut self, uid: Uid) -> &mut LiveReplicaSet {
        self.replica_sets()
            .iter_mut()
            .find(|rs| rs.uid == uid)
            .expect("the ReplicaSet is listed")
    }

    pub(super) fn listed_pods(&mut self) -> &mut Vec<LivePod> {
        match &mut self.live.pods {
            Listed::Items(pods) => pods,
            Listed::Failed => panic!("the Pods were not listed"),
        }
    }

    pub(super) fn diff(&mut self) -> &mut TemplateDiff {
        self.live
            .template_diffs
            .first_mut()
            .expect("a template comparison")
    }
}

/// The outcome of `none{reason}`.
pub(super) fn none(reason: NoneReason) -> Outcome {
    Outcome::None(reason)
}

/// The outcome of `needs-human{reason}`.
pub(super) fn human(reason: NeedsHumanReason) -> Outcome {
    Outcome::NeedsHuman(reason)
}

/// The `inspect` a decision returned: what, and the target's kind and UID.
pub(super) fn inspected(outcome: &Outcome) -> Option<(InspectWhat, TargetKind, Uid)> {
    match outcome {
        Outcome::Inspect(inspect) => Some((inspect.what, inspect.target.kind, inspect.target.uid)),
        _ => None,
    }
}

/// The `rollout-undo` a decision returned: from, to, and what differs.
pub(super) fn undone(outcome: &Outcome) -> Option<(u64, u64, Differs)> {
    match outcome {
        Outcome::RolloutUndo(undo) => Some((
            undo.from_revision.get(),
            undo.to_revision.get(),
            undo.differs,
        )),
        _ => None,
    }
}

/// The preconditions a decision evaluated, as `(id, held)` pairs.
pub(super) fn evaluated(decision: &Decision) -> Vec<(PreconditionId, bool)> {
    decision.preconditions().iter().collect()
}

#[test]
fn every_base_world_reaches_its_rows_first_candidate() {
    use InspectWhat as W;
    use TargetKind as K;
    for detection in Detection::ALL {
        let outcome = World::new(detection).outcome();
        match detection {
            Detection::D001
            | Detection::D002
            | Detection::D003
            | Detection::D004
            | Detection::D005
            | Detection::D014 => {
                assert_eq!(
                    undone(&outcome),
                    Some((3, 2, image_only())),
                    "{detection:?}"
                );
            }
            // 0008 point 5: D009 proposes nothing, whatever the live list holds.
            Detection::D009 => {
                assert_eq!(outcome, human(NeedsHumanReason::NoSafeAction), "D009");
            }
            _ => {
                let expected = match detection {
                    Detection::D008 => (W::PreviousLogs, K::Job, JOB),
                    Detection::D010 => (W::Node, K::Pod, POD),
                    Detection::D011 => (W::Quota, K::ReplicaSet, RS_NEW),
                    Detection::D012 => (W::StorageClass, K::PersistentVolumeClaim, CLAIM),
                    Detection::D013 => (W::MetricsApi, K::HorizontalPodAutoscaler, AUTOSCALER),
                    _ => (W::PodEvents, K::Pod, POD),
                };
                assert_eq!(inspected(&outcome), Some(expected), "{detection:?}");
            }
        }
    }
}

#[test]
fn a_decision_is_proposed_by_the_table_and_carries_managed_by() {
    for managed_by in [
        None,
        Some(ManagedBy::Argocd),
        Some(ManagedBy::Flux),
        Some(ManagedBy::Unknown),
    ] {
        let mut world = World::new(Detection::D001);
        world.guards.managed_by = managed_by;
        let decision = world.decide();
        assert_eq!(decision.detection(), Detection::D001);
        assert_eq!(decision.mode(), Mode::Proposed);
        assert_eq!(decision.decider(), Decider::Table);
        assert_eq!(decision.managed_by(), managed_by);
        assert!(decision.outcome().is_acting());
        assert_eq!(decision.limit(), None);
    }
}

#[test]
fn the_same_inputs_give_the_same_decision() {
    for detection in Detection::ALL {
        let world = World::new(detection);
        assert_eq!(world.decide(), world.decide(), "{detection:?}");
    }
}

#[test]
fn acting_is_any_id_but_none_needs_human_and_inspect() {
    assert!(!none(NoneReason::NotReproduced).is_acting());
    assert!(!human(NeedsHumanReason::NoSafeAction).is_acting());
    let inspect = World::new(Detection::D006).outcome();
    assert!(inspected(&inspect).is_some());
    assert!(!inspect.is_acting());
    assert!(World::new(Detection::D001).outcome().is_acting());
    assert!(!World::new(Detection::D009).outcome().is_acting());
    let mut world = World::new(Detection::D002);
    world.deployment().paused = true;
    world.edit_pod(|pod| {
        pod.containers[0].state = ContainerState::Waiting(WaitingReason::ErrImageNeverPull);
        pod.containers[0].image_pull_policy = PullPolicy::Never;
    });
    assert!(matches!(
        world.outcome(),
        Outcome::SetImagePullPolicy(SetImagePullPolicy {
            from: PullPolicyFrom::Never,
            ..
        })
    ));
    assert!(world.outcome().is_acting());
}

/// 0008 point 8: a record counts in the budget's windows when its action is `inspect` or an
/// acting id; `none` and every `needs-human`, `cooldown` and `budget` included, count in none.
#[test]
fn spends_budget_is_inspect_or_an_acting_id() {
    use NeedsHumanReason as H;
    for reason in [NoneReason::NotReproduced, NoneReason::TargetReplaced] {
        assert!(!none(reason).spends_budget(), "{reason:?}");
    }
    for reason in [
        H::NoSafeAction,
        H::ControllerOwned,
        H::Cooldown,
        H::Budget,
        H::LiveDiffers,
        H::Unreadable,
        H::ChangedSinceDetection,
        H::Unconfirmable,
    ] {
        assert!(!human(reason).spends_budget(), "{reason:?}");
    }

    let Outcome::Inspect(inspect) = World::new(Detection::D006).outcome() else {
        panic!("D006's base world gives an inspect");
    };
    for what in [
        InspectWhat::PreviousLogs,
        InspectWhat::PodEvents,
        InspectWhat::Node,
        InspectWhat::Quota,
        InspectWhat::StorageClass,
        InspectWhat::MetricsApi,
    ] {
        let outcome = Outcome::Inspect(Inspect {
            what,
            ..inspect.clone()
        });
        assert!(outcome.spends_budget(), "{what:?}");
    }

    let undo = World::new(Detection::D001).outcome();
    assert!(matches!(undo, Outcome::RolloutUndo(_)));
    let mut world = World::new(Detection::D002);
    world.deployment().paused = true;
    world.edit_pod(|pod| {
        pod.containers[0].state = ContainerState::Waiting(WaitingReason::ErrImageNeverPull);
        pod.containers[0].image_pull_policy = PullPolicy::Never;
    });
    let pull_policy = world.outcome();
    assert!(matches!(pull_policy, Outcome::SetImagePullPolicy(_)));
    let raise = Outcome::RaiseMemoryLimit(RaiseMemoryLimit {
        container: ContainerName::new("app").expect("a valid container name"),
        from: bytes(512 * 1024 * 1024),
    });
    let evicted = Outcome::DeleteEvictedPods(DeleteEvictedPods {
        owner: inspect.target.clone(),
        pods: Vec::new(),
    });
    for outcome in [undo, pull_policy, raise, evicted] {
        assert!(outcome.is_acting(), "{outcome:?}");
        assert!(outcome.spends_budget(), "{outcome:?}");
    }
}

#[test]
fn the_limit_names_the_v0_1_limit_that_stopped_a_proposal() {
    let mut world = World::new(Detection::D014);
    world.guards.budget.fingerprint_last_6h = 1;
    assert_eq!(world.decide().limit(), Some(Limit::Budget));
    world.guards.budget = BudgetUse {
        cluster_last_hour: 60,
        ..BudgetUse::default()
    };
    assert_eq!(world.decide().limit(), Some(Limit::Budget));
    world.guards.budget = BudgetUse::default();
    world.deployment().controlled = true;
    assert_eq!(world.decide().limit(), Some(Limit::ControllerOwned));
    let mut world = World::new(Detection::D014);
    world.deployment().generation = 6;
    world.deployment().observed_generation = Some(6);
    assert_eq!(world.decide().limit(), Some(Limit::ChangedSinceDetection));
    assert_eq!(World::new(Detection::D009).decide().limit(), None);
}

#[test]
fn preconditions_list_only_what_was_evaluated_in_id_order() {
    let decision = World::new(Detection::D001).decide();
    let ids: Vec<PreconditionId> = evaluated(&decision).iter().map(|&(id, _)| id).collect();
    assert_eq!(
        ids,
        vec![
            PreconditionId::R1,
            PreconditionId::R2,
            PreconditionId::R3,
            PreconditionId::R4,
            PreconditionId::R5,
            PreconditionId::R6,
        ]
    );
    assert_eq!(decision.preconditions().held(PreconditionId::E1), None);
    let decision = World::new(Detection::D007).decide();
    assert_eq!(evaluated(&decision), Vec::new());
    assert_eq!(PreconditionId::ALL.len(), 12);
}
