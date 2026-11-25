//! One good Incident of each detection, written by hand, with the parse written by hand.

use serde_json::json;

use super::{FIRST, FP, NS, T0, good, incident_with, name_of, parsed, spec, uid, uid_text, with};
use crate::decision::{
    ControllerKind, DeploymentAtDetection, Detection, Incident, IncidentObject, Missing, Namespace,
    ObjectKind, ObjectName, Regarding, RegardingKind, Revision, Sample, SampleController,
};
use crate::live_reads::Names;
use crate::remediation::{ApiVersion, Fingerprint, Kind, Target, Time};

fn name(text: &str) -> ObjectName {
    ObjectName::new(text).unwrap()
}

fn target(api_version: &str, kind: &str, object: &str) -> Target {
    Target {
        api_version: ApiVersion::parse(api_version).unwrap(),
        kind: Kind::parse(kind).unwrap(),
        name: name(object),
        uid: Some(uid(2)),
    }
}

/// The sample of every Pod detection.
fn sample() -> Sample {
    Sample {
        pod_uid: uid(3),
        controller: Some(SampleController {
            kind: ControllerKind::ReplicaSet,
            uid: uid(4),
            revision: Revision::new(3),
        }),
    }
}

/// What the parse of `good(detection)` is: the core's Incident, the names and the target.
fn expected(detection: Detection) -> (Incident, Names, Target) {
    use Detection as D;
    let deployment = target("apps/v1", "Deployment", "web");
    let mut incident = Incident {
        detection,
        namespace: Namespace::new(NS).unwrap(),
        object: IncidentObject {
            kind: ObjectKind::Deployment,
            uid: Some(uid(2)),
        },
        sample: None,
        deployment: None,
        regarding: None,
        missing: Missing::default(),
    };
    let mut names = Names {
        object: name("web"),
        sample_pod: None,
        regarding: None,
    };
    let target = match detection {
        D::D001 | D::D002 | D::D003 | D::D004 | D::D005 | D::D006 | D::D007 | D::D009 | D::D010 => {
            incident.sample = Some(sample());
            names.sample_pod = Some(name("web-5d4f-x2"));
            deployment
        }
        D::D008 => {
            incident.object.kind = ObjectKind::Job;
            names.object = name("nightly");
            target("batch/v1", "Job", "nightly")
        }
        D::D011 => {
            incident.regarding = Some(Regarding {
                kind: RegardingKind::ReplicaSet,
                uid: Some(uid(4)),
            });
            names.regarding = Some(name("web-5d4f"));
            deployment
        }
        D::D012 => {
            incident.object.kind = ObjectKind::PersistentVolumeClaim;
            incident.regarding = Some(Regarding {
                kind: RegardingKind::PersistentVolumeClaim,
                uid: Some(uid(2)),
            });
            names.object = name("data");
            names.regarding = Some(name("data"));
            target("v1", "PersistentVolumeClaim", "data")
        }
        D::D013 => {
            incident.object.kind = ObjectKind::HorizontalPodAutoscaler;
            target("autoscaling/v2", "HorizontalPodAutoscaler", "web")
        }
        D::D014 => {
            incident.deployment = Some(DeploymentAtDetection {
                generation: 7,
                revision: Revision::new(3).unwrap(),
            });
            deployment
        }
    };
    (incident, names, target)
}

#[test]
fn a_good_incident_of_each_detection() {
    for detection in Detection::ALL {
        let parsed = parsed(&good(detection));
        let (incident, names, target) = expected(detection);
        assert_eq!(parsed.incident, incident, "{detection:?}");
        assert_eq!(parsed.names, names, "{detection:?}");
        assert_eq!(parsed.skipped, 0, "{detection:?}");
        let identity = &parsed.identity;
        assert_eq!(identity.name().as_str(), name_of(FP, FIRST));
        assert_eq!(identity.uid(), uid(1));
        assert_eq!(identity.fingerprint(), Fingerprint::from_u64(FP));
        assert_eq!(identity.namespace().as_str(), NS);
        assert_eq!(identity.first_seen(), Time::from_unix(FIRST).unwrap());
        assert_eq!(identity.created(), Time::from_unix(T0).unwrap());
        assert_eq!(identity.target(), &target, "{detection:?}");
    }
}

#[test]
fn an_owner_lookup_failed_event_names_its_object_twice() {
    // D008: the Job the Event names is the object.
    let mut d008 = spec(Detection::D008);
    d008["regarding"] = json!({"kind": "Job", "name": "nightly", "uid": uid_text(2)});
    d008["missing"] = json!(["owner-lookup-failed"]);
    let got = parsed(&incident_with(d008));
    assert!(got.incident.missing.owner_lookup_failed);
    assert_eq!(
        got.incident.regarding,
        Some(Regarding {
            kind: RegardingKind::Job,
            uid: Some(uid(2)),
        })
    );
    assert_eq!(got.names.regarding, Some(name("nightly")));

    // D011: the ReplicaSet the Event names is the object, without its Deployment.
    let mut d011 = spec(Detection::D011);
    d011["object"] = json!({"apiVersion": "apps/v1", "kind": "ReplicaSet", "name": "web-5d4f",
        "uid": uid_text(4)});
    d011["missing"] = json!(["owner-lookup-failed"]);
    let got = parsed(&incident_with(d011));
    assert_eq!(got.incident.object.kind, ObjectKind::ReplicaSet);
    assert_eq!(got.incident.object.uid, Some(uid(4)));
    assert_eq!(got.names.object, name("web-5d4f"));
    assert_eq!(got.names.regarding, Some(name("web-5d4f")));
}

#[test]
fn a_pod_detection_that_missed_both_lookups() {
    let value = with(
        with(
            good(Detection::D001),
            "/spec/sample/controller",
            json!({"kind": "ReplicaSet", "uid": uid_text(4)}),
        ),
        "/spec/missing",
        json!(["revision-lookup-failed", "owner-lookup-failed"]),
    );
    let parsed = parsed(&value);
    assert_eq!(
        parsed.incident.missing,
        Missing {
            owner_lookup_failed: true,
            revision_lookup_failed: true,
        }
    );
    let controller = parsed.incident.sample.and_then(|s| s.controller).unwrap();
    assert_eq!(controller.revision, None);
}

#[test]
fn a_pod_detection_at_the_count_bound() {
    let value = with(
        with(good(Detection::D003), "/spec/facts/podsSeen", json!(100)),
        "/spec/facts/podsSeenIsMinimum",
        json!(true),
    );
    assert_eq!(parsed(&value).incident, expected(Detection::D003).0);
}

#[test]
fn an_object_and_a_regarding_without_uid() {
    let mut d011 = spec(Detection::D011);
    d011["object"].as_object_mut().unwrap().remove("uid");
    d011["regarding"].as_object_mut().unwrap().remove("uid");
    let parsed = parsed(&incident_with(d011));
    assert_eq!(parsed.incident.object.uid, None);
    assert_eq!(parsed.incident.regarding.and_then(|r| r.uid), None);
    assert_eq!(parsed.identity.target().uid, None);
}

#[test]
fn an_object_of_another_group_is_other() {
    let value = with(
        good(Detection::D001),
        "/spec/object",
        json!({"apiVersion": "example.com/v1", "kind": "Widget", "name": "w", "uid": uid_text(2)}),
    );
    let parsed = parsed(&value);
    assert_eq!(parsed.incident.object.kind, ObjectKind::Other);
    assert_eq!(parsed.identity.target().kind.as_str(), "Widget");
}
