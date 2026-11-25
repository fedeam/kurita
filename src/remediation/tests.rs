//! Unit tests of the record.
//!
//! [`World::new`] builds, for each detection, an Incident and live observations on which the
//! row's first candidate holds, as the decision core's own tests do; [`consistent`] gives the
//! context that agrees with it. `schema` reads the schema file; `mapping` holds a table of the
//! allowed records written by hand; `ledger` covers 0008 point 8's cases; `random` walks seeded
//! inputs.

use serde_json::{Value, json};

use super::record::record;
use super::*;
use crate::decision::{
    AbleToScaleReason, BudgetUse, ClaimPhase, ConditionStatus, ContainerName, ContainerState,
    ControllerKind, Decision, DeploymentAtDetection, Detection, Differs, Guards, Incident,
    IncidentObject, Listed, LiveAutoscaler, LiveClaim, LiveContainer, LiveDeployment, LiveJob,
    LivePod, LiveReplicaSet, Missing, Namespace, ObjectKind, ObjectName, Observations,
    PodController, PodPhase, Progressing, PullPolicy, Read, Revision, Sample, SampleController,
    ScalingActiveReason, TemplateDiff, TerminationReason, Uid, WaitingReason, decide,
};

mod event;
mod ledger;
mod mapping;
mod random;
mod schema;

pub(super) const DEPLOYMENT: Uid = Uid::from_bytes([1; 16]);
pub(super) const RS_NEW: Uid = Uid::from_bytes([2; 16]);
pub(super) const RS_OLD: Uid = Uid::from_bytes([3; 16]);
pub(super) const POD: Uid = Uid::from_bytes([10; 16]);
pub(super) const JOB: Uid = Uid::from_bytes([20; 16]);
pub(super) const CLAIM: Uid = Uid::from_bytes([30; 16]);
pub(super) const AUTOSCALER: Uid = Uid::from_bytes([40; 16]);
pub(super) const INCIDENT: Uid = Uid::from_bytes([50; 16]);
pub(super) const ELSEWHERE: Uid = Uid::from_bytes([99; 16]);

/// 2026-11-24T00:00:00Z.
pub(super) const T0: u64 = 1_795_478_400;

pub(super) fn at(seconds: u64) -> Time {
    Time::from_unix(seconds).expect("a time before the year 10000")
}

pub(super) fn ns(text: &str) -> Namespace {
    Namespace::new(text).expect("a valid namespace")
}

pub(super) fn name(text: &str) -> ObjectName {
    ObjectName::new(text).expect("a valid object name")
}

pub(super) fn revision(value: u64) -> Revision {
    Revision::new(value).expect("a valid revision")
}

/// The detections whose Incident carries a sample Pod.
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

fn container(state: ContainerState) -> LiveContainer {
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

/// The sample Pod, controlled by the newest ReplicaSet, showing `detection` now.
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
            c.memory_limit = crate::decision::Bytes::new(128 << 20);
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

fn replica_set(uid: Uid, rs_name: &str, rev: u64, ready: u32) -> LiveReplicaSet {
    LiveReplicaSet {
        uid,
        name: name(rs_name),
        controller_uid: Some(DEPLOYMENT),
        revision: Some(revision(rev)),
        available_replicas: ready,
        ready_replicas: ready,
        replica_failure: false,
    }
}

/// One Incident, what kurita read live, and the guards.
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
        let pod_detection = POD_DETECTIONS.contains(&detection);
        let incident = Incident {
            detection,
            namespace: ns("shop"),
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
        let live = Observations {
            pod: if pod_detection {
                Read::Found(pod.clone())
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
            pods: Listed::Items(if pod_detection { vec![pod] } else { Vec::new() }),
            template_diffs: vec![TemplateDiff {
                newer: RS_NEW,
                older: RS_OLD,
                differs: Differs {
                    image: true,
                    ..Differs::default()
                },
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

    /// The same world with the budget `budget`.
    pub(super) fn with_budget(&self, budget: BudgetUse) -> World {
        let mut world = self.clone();
        world.guards.budget = budget;
        world
    }
}

/// The Incident's name for `fingerprint`, first seen at T0.
pub(super) fn incident_name(fingerprint: u64) -> IncidentName {
    IncidentName::parse(&format!("kausa.{fingerprint:016x}.{T0}")).expect("a valid name")
}

/// A target.
pub(super) fn target(api_version: &str, kind: &str, object: &str, uid: Option<Uid>) -> Target {
    Target {
        api_version: ApiVersion::parse(api_version).expect("a valid apiVersion"),
        kind: Kind::parse(kind).expect("a valid kind"),
        name: name(object),
        uid,
    }
}

/// Every kind of the core, each with an `apiVersion` and `kind` that [`Target::object_kind`] maps
/// to it: for [`ObjectKind::Other`], a custom resource.
pub(super) const KINDS: [(ObjectKind, &str, &str); 10] = [
    (ObjectKind::Deployment, "apps/v1", "Deployment"),
    (ObjectKind::ReplicaSet, "apps/v1", "ReplicaSet"),
    (ObjectKind::StatefulSet, "apps/v1", "StatefulSet"),
    (ObjectKind::DaemonSet, "apps/v1", "DaemonSet"),
    (ObjectKind::Job, "batch/v1", "Job"),
    (ObjectKind::CronJob, "batch/v1", "CronJob"),
    (ObjectKind::Pod, "v1", "Pod"),
    (
        ObjectKind::PersistentVolumeClaim,
        "v1",
        "PersistentVolumeClaim",
    ),
    (
        ObjectKind::HorizontalPodAutoscaler,
        "autoscaling/v2",
        "HorizontalPodAutoscaler",
    ),
    (ObjectKind::Other, "example.com/v1", "Widget"),
];

/// The target that agrees with `incident`: an object of its kind, the one [`World::new`] names
/// where it names one, with the Incident's UID.
pub(super) fn consistent_target(incident: &Incident) -> Target {
    let object = match incident.object.kind {
        ObjectKind::Job => "backup",
        ObjectKind::PersistentVolumeClaim => "data",
        _ => "web",
    };
    let (_, api_version, kind) = KINDS
        .into_iter()
        .find(|(k, _, _)| *k == incident.object.kind)
        .expect("every kind is listed");
    target(api_version, kind, object, incident.object.uid)
}

/// The context that agrees with `incident`, for `fingerprint`, proposed at `proposed_at`.
pub(super) fn consistent(
    incident: &Incident,
    fingerprint: u64,
    proposed_at: Time,
) -> RecordContext {
    context_with(
        incident.namespace.clone(),
        consistent_target(incident),
        fingerprint,
        proposed_at,
    )
}

pub(super) fn context_with(
    namespace: Namespace,
    target: Target,
    fingerprint: u64,
    proposed_at: Time,
) -> RecordContext {
    RecordContext::new(
        incident_name(fingerprint),
        INCIDENT,
        Fingerprint::from_u64(fingerprint),
        namespace,
        target,
        proposed_at,
    )
    .expect("a consistent context")
}

/// A listed Remediation, as the API server returns it.
pub(super) fn item(namespace: &str, fingerprint: u64, action: &str, created: Time) -> Value {
    json!({
        "apiVersion": API_VERSION,
        "kind": KIND,
        "metadata": {
            "name": format!("kurita.{fingerprint:016x}.{}", created.unix()),
            "namespace": namespace,
            "uid": Uid::from_bytes(uid_bytes(namespace, fingerprint, created)).to_string(),
            "resourceVersion": "12345",
            "creationTimestamp": created.to_string(),
        },
        "spec": {
            "incident": {"fingerprint": format!("{fingerprint:016x}")},
            "action": action,
        },
    })
}

/// A UID derived from the item's identity, so that different items have different UIDs.
fn uid_bytes(namespace: &str, fingerprint: u64, created: Time) -> [u8; 16] {
    let mut bytes = [0u8; 16];
    bytes[..8].copy_from_slice(&fingerprint.to_be_bytes());
    bytes[8..12].copy_from_slice(&(created.unix() as u32).to_be_bytes());
    let hash = namespace
        .bytes()
        .fold(0u32, |h, c| h.wrapping_mul(31).wrapping_add(u32::from(c)));
    bytes[12..].copy_from_slice(&hash.to_be_bytes());
    bytes
}

/// The ledger of `items`, listed at `now`.
pub(super) fn ledger_of(items: &[Value], now: Time) -> Ledger {
    Ledger::from_list(Listing::Complete(items), now).expect("a ledger")
}

#[test]
fn time_formats_and_parses_known_dates() {
    for (unix, text) in [
        (0, "1970-01-01T00:00:00Z"),
        (951_827_696, "2000-02-29T12:34:56Z"),
        (1_735_689_599, "2024-12-31T23:59:59Z"),
        (T0, "2026-11-24T00:00:00Z"),
        (253_402_300_799, "9999-12-31T23:59:59Z"),
    ] {
        assert_eq!(at(unix).to_string(), text);
        assert_eq!(Time::parse(text), Some(at(unix)), "{text}");
    }
    assert_eq!(Time::from_unix(253_402_300_800), None);
}

#[test]
fn time_refuses_what_is_not_the_api_servers_form() {
    for text in [
        "",
        "2026-11-24T00:00:00",
        "2026-11-24T00:00:00.5Z",
        "2026-11-24T00:00:00+00:00",
        "2026-11-24 00:00:00Z",
        "2026-11-24t00:00:00Z",
        "2026-11-24T00:00:00z",
        "1969-12-31T23:59:59Z",
        "2026-13-01T00:00:00Z",
        "2026-00-01T00:00:00Z",
        "2026-02-29T00:00:00Z",
        "1900-02-29T00:00:00Z",
        "2026-04-31T00:00:00Z",
        "2026-11-00T00:00:00Z",
        "2026-11-24T24:00:00Z",
        "2026-11-24T00:60:00Z",
        "2026-11-24T00:00:60Z",
        "+026-11-24T00:00:00Z",
        "2026-1a-24T00:00:00Z",
        "２026-11-24T00:00:00Z",
    ] {
        assert_eq!(Time::parse(text), None, "{text}");
    }
}

#[test]
fn the_record_name_is_derived_from_the_incidents() {
    let incident = IncidentName::parse("kausa.00000000000000ff.1795478400").expect("valid");
    assert_eq!(
        incident.record_name().as_str(),
        "kurita.00000000000000ff.1795478400"
    );
    assert_eq!(incident.fingerprint(), Fingerprint::from_u64(0xff));
    for text in [
        "kausa.00000000000000ff.",
        "kausa.00000000000000ff.12345678901",
        "kausa.00000000000000FF.1",
        "kausa.00000000000000f.1",
        "kausa.00000000000000fff.1",
        "kausa.00000000000000ff.1a",
        "kausa.00000000000000ff.-1",
        "kurita.00000000000000ff.1",
        "kausa.00000000000000ff",
        "Kausa.00000000000000ff.1",
        "kausa.00000000000000ff.1.2",
    ] {
        assert_eq!(IncidentName::parse(text), None, "{text}");
    }
}

#[test]
fn a_context_whose_fingerprint_differs_from_the_names_is_refused() {
    let world = World::new(Detection::D001);
    let result = RecordContext::new(
        incident_name(1),
        INCIDENT,
        Fingerprint::from_u64(2),
        ns("shop"),
        consistent_target(&world.incident),
        at(T0),
    );
    assert_eq!(result, Err(ContextError::FingerprintDiffers));
}

#[test]
fn the_targets_values_are_validated() {
    for text in [
        "apps/v1",
        "v1",
        "batch/v1",
        "autoscaling/v2",
        "a.b-c.d/v1beta1",
    ] {
        assert!(ApiVersion::parse(text).is_some(), "{text}");
    }
    let long_group = format!("{}/v1", "a".repeat(251));
    for text in [
        "",
        "/v1",
        "apps/",
        "Apps/v1",
        "apps/V1",
        "apps/1v",
        "apps//v1",
        "apps/v1/x",
        "-apps/v1",
        "apps-/v1",
        "apps..io/v1",
        "apps/v1-",
        long_group.as_str(),
    ] {
        assert_eq!(ApiVersion::parse(text), None, "{text}");
    }
    assert!(ApiVersion::parse(&format!("{}/v", "a".repeat(251))).is_some());
    for text in ["Deployment", "A", "Pod2"] {
        assert!(Kind::parse(text).is_some(), "{text}");
    }
    for text in ["", "deployment", "2Pod", "Pod-x", "Pód", &"A".repeat(64)] {
        assert_eq!(Kind::parse(text), None, "{text}");
    }
    assert!(Kind::parse(&"A".repeat(63)).is_some());
    for text in ["0123456789abcdef", "ffffffffffffffff"] {
        assert_eq!(
            Fingerprint::parse(text).map(|f| f.to_string()),
            Some(text.to_owned())
        );
    }
    for text in [
        "",
        "0123456789ABCDEF",
        "0123456789abcde",
        "0123456789abcdef0",
        "g123456789abcdef",
    ] {
        assert_eq!(Fingerprint::parse(text), None, "{text}");
    }
}
