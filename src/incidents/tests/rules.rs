//! Each rule of the parse alone: both sides of every bound, the unknown value of each vocabulary,
//! each rule across fields broken one way at a time, the name rule, the metadata, and the fields
//! kurita does not know.

use std::collections::HashSet;

use serde_json::{Value, json};

use super::{
    FIRST, FP, NS, T0, good, incident_with, name_of, parse, parsed, reason, spec, time_text,
    uid_text, with, without,
};
use crate::decision::{Detection, Missing, Namespace, ObjectName};
use crate::incidents::{FACT_REASONS, Ignored, MAX_NAME_SECONDS, Reason};

const R: Option<Reason> = None;

fn schema() -> Option<Reason> {
    Some(Reason::Schema)
}

fn rule() -> Option<Reason> {
    Some(Reason::Rule)
}

fn vocabulary() -> Option<Reason> {
    Some(Reason::Vocabulary)
}

/// `good(detection)` with `pointer` set to each value, and the reason each gives.
fn cases(detection: Detection, pointer: &str, values: &[(Value, Option<Reason>)]) {
    for (value, expected) in values {
        let incident = with(good(detection), pointer, value.clone());
        assert_eq!(
            reason(&incident),
            *expected,
            "{detection:?} {pointer} = {value}"
        );
    }
}

#[test]
fn another_api_version_or_kind_is_version() {
    let at = Some((
        Namespace::new(NS).unwrap(),
        ObjectName::new(&name_of(FP, FIRST)).unwrap(),
    ));
    for (pointer, value) in [
        ("/apiVersion", json!("kausa.fedeam.com/v1")),
        ("/apiVersion", json!("kausa.fedeam.com/v1beta1")),
        ("/apiVersion", json!("v1")),
        ("/apiVersion", json!(1)),
        ("/kind", json!("Remediation")),
        ("/kind", json!("incident")),
        ("/kind", Value::Null),
    ] {
        let ignored = parse(&with(good(Detection::D001), pointer, value)).unwrap_err();
        assert_eq!(
            ignored,
            Ignored {
                reason: Reason::Version,
                at: at.clone()
            },
            "{pointer}"
        );
    }
    for pointer in ["/apiVersion", "/kind"] {
        assert_eq!(
            reason(&without(good(Detection::D001), pointer)),
            Some(Reason::Version)
        );
    }
    for root in [
        json!([]),
        json!("Incident"),
        json!(1),
        Value::Null,
        json!(true),
    ] {
        assert_eq!(
            parse(&root),
            Err(Ignored {
                reason: Reason::Version,
                at: None
            })
        );
    }
}

#[test]
fn metadata_needs_its_four_fields() {
    for field in ["name", "namespace", "uid", "creationTimestamp"] {
        let pointer = format!("/metadata/{field}");
        let value = without(good(Detection::D001), &pointer);
        assert_eq!(reason(&value), Some(Reason::Metadata), "{field}");
        let value = with(good(Detection::D001), &pointer, Value::Null);
        assert_eq!(reason(&value), Some(Reason::Metadata), "{field} null");
    }
    assert_eq!(
        parse(&with(good(Detection::D001), "/metadata", json!("shop"))),
        Err(Ignored {
            reason: Reason::Metadata,
            at: None
        })
    );
    assert_eq!(
        parse(&without(good(Detection::D001), "/metadata")),
        Err(Ignored {
            reason: Reason::Metadata,
            at: None
        })
    );
}

#[test]
fn a_bad_name_or_namespace_is_metadata_without_them() {
    let cases = [
        ("/metadata/name", json!("Kausa.x")),
        ("/metadata/name", json!("")),
        ("/metadata/name", json!("a".repeat(254))),
        ("/metadata/namespace", json!("Shop")),
        ("/metadata/namespace", json!("a".repeat(64))),
        ("/metadata/namespace", json!("shop.eu")),
    ];
    for (pointer, value) in cases {
        let ignored = parse(&with(good(Detection::D001), pointer, value.clone())).unwrap_err();
        assert_eq!(
            ignored,
            Ignored {
                reason: Reason::Metadata,
                at: None
            },
            "{pointer} {value}"
        );
    }
    let longest = with(
        good(Detection::D001),
        "/metadata/namespace",
        json!("a".repeat(63)),
    );
    // The namespace's bound alone: a 63-character namespace passes metadata.
    assert_eq!(reason(&longest), R);
}

#[test]
fn a_bad_uid_or_creation_time_is_metadata_with_the_name() {
    for (pointer, value) in [
        ("/metadata/uid", json!(uid_text(0xab).to_uppercase())),
        ("/metadata/uid", json!("0101")),
        (
            "/metadata/creationTimestamp",
            json!("2026-11-24T00:00:00.000Z"),
        ),
        ("/metadata/creationTimestamp", json!(T0)),
    ] {
        let ignored = parse(&with(good(Detection::D001), pointer, value)).unwrap_err();
        assert_eq!(ignored.reason, Reason::Metadata, "{pointer}");
        assert!(ignored.at.is_some(), "{pointer}");
    }
}

#[test]
fn labels_annotations_status_and_other_metadata_change_nothing() {
    let base = parsed(&good(Detection::D014));
    let mut value = good(Detection::D014);
    value["metadata"]["labels"] = json!({"app": "web", "kausa.fedeam.com/detection": "D001"});
    value["metadata"]["annotations"] = json!({"x": "y".repeat(10_000)});
    value["metadata"]["resourceVersion"] = json!("12");
    value["metadata"]["generation"] = json!(3);
    value["status"] = json!({"phase": "Open", "detection": "D001", "spec": {"detection": "D002"}});
    value["other"] = json!([1, 2, 3]);
    assert_eq!(parsed(&value), base);
    // And on an ignored Incident, the reason stays.
    let bad = with(value, "/spec/detection", json!("D099"));
    assert_eq!(reason(&bad), vocabulary());
}

#[test]
fn spec_must_be_an_object() {
    assert_eq!(reason(&without(good(Detection::D001), "/spec")), schema());
    for value in [Value::Null, json!([]), json!("spec"), json!(1)] {
        assert_eq!(
            reason(&with(good(Detection::D001), "/spec", value)),
            schema()
        );
    }
}

#[test]
fn a_required_field_missing_or_null_is_schema() {
    let required = [
        (Detection::D001, "/spec/detection"),
        (Detection::D001, "/spec/fingerprint"),
        (Detection::D001, "/spec/firstSeen"),
        (Detection::D001, "/spec/settledAt"),
        (Detection::D001, "/spec/object"),
        (Detection::D001, "/spec/object/apiVersion"),
        (Detection::D001, "/spec/object/kind"),
        (Detection::D001, "/spec/object/name"),
        (Detection::D001, "/spec/facts"),
        (Detection::D001, "/spec/facts/podsSeen"),
        (Detection::D001, "/spec/facts/podsSeenIsMinimum"),
        (Detection::D001, "/spec/facts/podsNow"),
        (Detection::D001, "/spec/sample/pod"),
        (Detection::D001, "/spec/sample/pod/name"),
        (Detection::D001, "/spec/sample/pod/uid"),
        (Detection::D001, "/spec/sample/controller/kind"),
        (Detection::D001, "/spec/sample/controller/uid"),
        (Detection::D014, "/spec/deployment/generation"),
        (Detection::D014, "/spec/deployment/revision"),
        (Detection::D011, "/spec/regarding/kind"),
        (Detection::D011, "/spec/regarding/name"),
        (Detection::D001, "/spec/missing"),
        (Detection::D013, "/spec/missing"),
    ];
    for (detection, pointer) in required {
        assert_eq!(
            reason(&without(good(detection), pointer)),
            schema(),
            "{pointer} missing"
        );
        assert_eq!(
            reason(&with(good(detection), pointer, Value::Null)),
            schema(),
            "{pointer} null"
        );
    }
}

#[test]
fn an_optional_field_may_be_absent_but_not_null() {
    let optional = [
        (Detection::D001, "/spec/object/uid"),
        (Detection::D001, "/spec/facts/reason"),
        (Detection::D001, "/spec/facts/exitCode"),
        (Detection::D001, "/spec/facts/container"),
        (Detection::D001, "/spec/sample/controller"),
        (Detection::D011, "/spec/regarding/uid"),
    ];
    for (detection, pointer) in optional {
        assert_eq!(
            reason(&without(good(detection), pointer)),
            R,
            "{pointer} absent"
        );
        assert_eq!(
            reason(&with(good(detection), pointer, Value::Null)),
            schema(),
            "{pointer} null"
        );
    }
    // `missing` is required (above), and empty is the empty set.
    assert_eq!(
        parsed(&good(Detection::D001)).incident.missing,
        Missing::default()
    );
    // The optional blocks, null where the detection has none.
    for pointer in ["/spec/sample", "/spec/deployment", "/spec/regarding"] {
        assert_eq!(
            reason(&with(good(Detection::D013), pointer, Value::Null)),
            schema()
        );
    }
}

#[test]
fn a_wrong_type_is_schema() {
    let wrong = [
        (Detection::D001, "/spec/detection", json!(1)),
        (Detection::D001, "/spec/fingerprint", json!(FP)),
        (Detection::D001, "/spec/firstSeen", json!(FIRST)),
        (Detection::D001, "/spec/object", json!("web")),
        (Detection::D001, "/spec/object/name", json!(["web"])),
        (Detection::D001, "/spec/facts", json!([])),
        (Detection::D001, "/spec/facts/reason", json!(true)),
        (Detection::D001, "/spec/facts/container", json!(1)),
        (Detection::D001, "/spec/facts/podsSeen", json!("1")),
        (
            Detection::D001,
            "/spec/facts/podsSeenIsMinimum",
            json!("false"),
        ),
        (Detection::D001, "/spec/facts/podsSeenIsMinimum", json!(0)),
        (Detection::D001, "/spec/facts/exitCode", json!("1")),
        (Detection::D001, "/spec/sample", json!([])),
        (
            Detection::D001,
            "/spec/sample/controller",
            json!("ReplicaSet"),
        ),
        (Detection::D001, "/spec/sample/controller/kind", json!(1)),
        (
            Detection::D001,
            "/spec/sample/controller/revision",
            json!("3"),
        ),
        (Detection::D014, "/spec/deployment", json!([7, 3])),
        (Detection::D014, "/spec/deployment/generation", json!("7")),
        (
            Detection::D011,
            "/spec/regarding/kind",
            json!(["ReplicaSet"]),
        ),
        (
            Detection::D001,
            "/spec/missing",
            json!("owner-lookup-failed"),
        ),
        (Detection::D001, "/spec/missing", json!([1])),
    ];
    for (detection, pointer, value) in wrong {
        let incident = with(good(detection), pointer, value.clone());
        assert_eq!(reason(&incident), schema(), "{pointer} = {value}");
    }
}

#[test]
fn the_counts_bounds() {
    let pod = Detection::D001;
    cases(
        pod,
        "/spec/facts/podsSeen",
        &[
            (json!(1), R),
            (json!(99), R),
            (json!(101), schema()),
            (json!(-1), schema()),
            (json!(1.5), schema()),
            (json!(1.0), schema()),
        ],
    );
    let at_100 = with(good(pod), "/spec/facts/podsSeenIsMinimum", json!(true));
    assert_eq!(reason(&with(at_100, "/spec/facts/podsSeen", json!(100))), R);
    cases(Detection::D012, "/spec/facts/podsSeen", &[(json!(0), R)]);
    cases(
        pod,
        "/spec/facts/podsNow",
        &[
            (json!(0), R),
            (json!(1_000_000), R),
            (json!(1_000_001), schema()),
            (json!(-1), schema()),
            (json!(2.5), schema()),
        ],
    );
}

#[test]
fn the_exit_codes_bounds() {
    cases(
        Detection::D001,
        "/spec/facts/exitCode",
        &[
            (json!(i32::MIN), R),
            (json!(i32::MAX), R),
            (json!(0), R),
            (json!(137), R),
            (json!(i64::from(i32::MAX) + 1), schema()),
            (json!(i64::from(i32::MIN) - 1), schema()),
            (json!(1.0), schema()),
        ],
    );
}

#[test]
fn the_deployments_bounds() {
    let max = 1u64 << 53;
    cases(
        Detection::D014,
        "/spec/deployment/generation",
        &[
            (json!(1), R),
            (json!(i64::MAX), R),
            (json!(0), schema()),
            (json!(i64::MAX as u64 + 1), schema()),
            (json!(-1), schema()),
        ],
    );
    cases(
        Detection::D014,
        "/spec/deployment/revision",
        &[
            (json!(1), R),
            (json!(max), R),
            (json!(0), schema()),
            (json!(max + 1), schema()),
        ],
    );
    cases(
        Detection::D001,
        "/spec/sample/controller/revision",
        &[
            (json!(1), R),
            (json!(max), R),
            (json!(0), schema()),
            (json!(max + 1), schema()),
        ],
    );
}

#[test]
fn the_missing_bounds() {
    // Two codes need a Pod detection whose ReplicaSet has no revision.
    let no_revision = with(
        good(Detection::D001),
        "/spec/sample/controller",
        json!({"kind": "ReplicaSet", "uid": uid_text(4)}),
    );
    let set = |codes: Value| with(no_revision.clone(), "/spec/missing", codes);
    assert_eq!(
        reason(&set(json!([
            "owner-lookup-failed",
            "revision-lookup-failed"
        ]))),
        R
    );
    assert_eq!(
        reason(&set(json!([
            "owner-lookup-failed",
            "revision-lookup-failed",
            "owner-lookup-failed"
        ]))),
        schema()
    );
    assert_eq!(
        reason(&set(json!([
            "revision-lookup-failed",
            "revision-lookup-failed"
        ]))),
        schema()
    );
    // Two codes and a third, unknown: the length is checked before the codes.
    assert_eq!(
        reason(&set(json!([
            "owner-lookup-failed",
            "revision-lookup-failed",
            "other"
        ]))),
        schema()
    );
    assert_eq!(
        reason(&set(json!(["revision-lookup-failed", "other"]))),
        vocabulary()
    );
    assert_eq!(reason(&set(json!(["Owner-Lookup-Failed"]))), vocabulary());
}

#[test]
fn the_strings_bounds() {
    let label = |n: usize| json!("a".repeat(n));
    let subdomain = |n: usize| json!("a".repeat(n));
    cases(
        Detection::D001,
        "/spec/object/apiVersion",
        &[
            (json!(format!("{}/v1", "a".repeat(250))), R),
            (json!(format!("{}/v1", "a".repeat(251))), schema()),
            (json!("Apps/v1"), schema()),
            (json!("apps/"), schema()),
            (json!(""), schema()),
        ],
    );
    cases(
        Detection::D001,
        "/spec/object/kind",
        &[
            (json!(format!("K{}", "a".repeat(62))), R),
            (json!(format!("K{}", "a".repeat(63))), schema()),
            (json!("deployment"), schema()),
            (json!("Deploy-ment"), schema()),
            (json!(""), schema()),
        ],
    );
    for pointer in ["/spec/object/name", "/spec/sample/pod/name"] {
        cases(
            Detection::D001,
            pointer,
            &[
                (subdomain(253), R),
                (subdomain(254), schema()),
                (json!("Web"), schema()),
            ],
        );
    }
    cases(
        Detection::D011,
        "/spec/regarding/name",
        &[
            (subdomain(253), R),
            (subdomain(254), schema()),
            (json!(""), schema()),
        ],
    );
    cases(
        Detection::D001,
        "/spec/facts/container",
        &[
            (label(63), R),
            (label(64), schema()),
            (json!("app.main"), schema()),
        ],
    );
    let uid_bad = [
        (json!(uid_text(0xab).to_uppercase()), schema()),
        (json!(uid_text(9)[..35].to_owned()), schema()),
        (json!(uid_text(9).replace('-', "")), schema()),
    ];
    for (detection, pointer) in [
        (Detection::D001, "/spec/object/uid"),
        (Detection::D001, "/spec/sample/pod/uid"),
        (Detection::D001, "/spec/sample/controller/uid"),
        (Detection::D011, "/spec/regarding/uid"),
    ] {
        cases(detection, pointer, &uid_bad);
    }
    cases(
        Detection::D001,
        "/spec/fingerprint",
        &[
            (json!("0123456789ABCDEF"), schema()),
            (json!("0123456789abcde"), schema()),
            (json!("0123456789abcdef0"), schema()),
            (json!("0123456789abcdeg"), schema()),
        ],
    );
}

#[test]
fn times_are_exactly_utc_to_the_second() {
    let bad = [
        "2026-11-24T00:00:00.000Z",
        "2026-11-24T00:00:00+00:00",
        "2026-11-24 00:00:00Z",
        "2026-11-24T00:00:00z",
        "2026-02-30T00:00:00Z",
        "2026-11-24T23:59:60Z",
        "1969-12-31T23:59:59Z",
        "2026-11-24T24:00:00Z",
        "",
    ];
    for text in bad {
        for pointer in ["/spec/firstSeen", "/spec/settledAt"] {
            let value = with(good(Detection::D001), pointer, json!(text));
            assert_eq!(reason(&value), schema(), "{pointer} = {text}");
        }
    }
    // `settledAt` is checked for its form only: before `firstSeen`, or far after, it parses.
    for settled in [0, FIRST - 1, FIRST, T0 * 2] {
        let value = with(
            good(Detection::D001),
            "/spec/settledAt",
            json!(time_text(settled)),
        );
        assert_eq!(reason(&value), R, "settledAt {settled}");
    }
}

#[test]
fn the_vocabularies() {
    cases(
        Detection::D001,
        "/spec/detection",
        &[
            (json!("D000"), vocabulary()),
            (json!("D015"), vocabulary()),
            (json!("d001"), vocabulary()),
        ],
    );
    cases(
        Detection::D001,
        "/spec/facts/reason",
        &[
            (json!("Completed"), vocabulary()),
            (json!("crashloopbackoff"), vocabulary()),
            (json!(""), vocabulary()),
        ],
    );
    for text in FACT_REASONS {
        // The table is one set for every detection: any of its values parses on any of them.
        for detection in [Detection::D001, Detection::D013] {
            let value = with(good(detection), "/spec/facts/reason", json!(text));
            assert_eq!(reason(&value), R, "{text}");
        }
    }
    cases(
        Detection::D001,
        "/spec/sample/controller/kind",
        &[
            (json!("Deployment"), vocabulary()),
            (json!("replicaset"), vocabulary()),
        ],
    );
    cases(
        Detection::D011,
        "/spec/regarding/kind",
        &[
            (json!("Deployment"), vocabulary()),
            (json!("Pod"), vocabulary()),
        ],
    );
    for kind in ["Job", "StatefulSet", "DaemonSet", "Other"] {
        let controller = json!({"kind": kind, "uid": uid_text(4)});
        let value = with(good(Detection::D001), "/spec/sample/controller", controller);
        assert_eq!(reason(&value), R, "{kind}");
    }
}

#[test]
fn a_sample_exactly_when_pods_were_seen() {
    // A Pod detection with a count and no sample.
    assert_eq!(
        reason(&without(good(Detection::D001), "/spec/sample")),
        rule()
    );
    // A detection without Pods with a sample and no count.
    let sample = good(Detection::D001)["spec"]["sample"].clone();
    assert_eq!(
        reason(&with(good(Detection::D013), "/spec/sample", sample)),
        rule()
    );
}

#[test]
fn no_pods_exactly_for_the_detections_without_one() {
    // A Pod detection with neither a count nor a sample.
    let value = with(good(Detection::D002), "/spec/facts/podsSeen", json!(0));
    assert_eq!(reason(&without(value, "/spec/sample")), rule());
    // A detection without Pods with a count and a sample.
    let sample = good(Detection::D001)["spec"]["sample"].clone();
    let value = with(good(Detection::D013), "/spec/sample", sample);
    assert_eq!(
        reason(&with(value, "/spec/facts/podsSeen", json!(1))),
        rule()
    );
}

#[test]
fn the_minimum_flag_exactly_at_the_count_bound() {
    let at_100 = with(good(Detection::D001), "/spec/facts/podsSeen", json!(100));
    assert_eq!(reason(&at_100), rule());
    let flagged = with(
        good(Detection::D001),
        "/spec/facts/podsSeenIsMinimum",
        json!(true),
    );
    assert_eq!(reason(&flagged), rule());
}

#[test]
fn a_deployment_exactly_for_d014() {
    assert_eq!(
        reason(&without(good(Detection::D014), "/spec/deployment")),
        rule()
    );
    let deployment = json!({"generation": 1, "revision": 1});
    for detection in Detection::ALL.into_iter().filter(|&d| d != Detection::D014) {
        let value = with(good(detection), "/spec/deployment", deployment.clone());
        assert_eq!(reason(&value), rule(), "{detection:?}");
    }
}

#[test]
fn a_revision_only_with_a_replica_set() {
    for kind in ["Job", "StatefulSet", "DaemonSet", "Other"] {
        let value = with(
            good(Detection::D001),
            "/spec/sample/controller/kind",
            json!(kind),
        );
        assert_eq!(reason(&value), rule(), "{kind}");
    }
}

#[test]
fn revision_lookup_failed_exactly_when_a_replica_set_has_no_revision() {
    let flagged = json!(["revision-lookup-failed"]);
    // A ReplicaSet without its revision and without the code.
    let value = without(good(Detection::D001), "/spec/sample/controller/revision");
    assert_eq!(reason(&value), rule());
    // The code with the revision.
    let value = with(good(Detection::D001), "/spec/missing", flagged.clone());
    assert_eq!(reason(&value), rule());
    // The code with another controller.
    let value = with(
        good(Detection::D001),
        "/spec/sample/controller",
        json!({"kind": "Job", "uid": uid_text(4)}),
    );
    assert_eq!(
        reason(&with(value, "/spec/missing", flagged.clone())),
        rule()
    );
    // The code without a controller.
    let value = without(good(Detection::D001), "/spec/sample/controller");
    assert_eq!(
        reason(&with(value, "/spec/missing", flagged.clone())),
        rule()
    );
    // The code without a sample (D005: kausa's reading of a revision is through a sample).
    for detection in [
        Detection::D008,
        Detection::D011,
        Detection::D012,
        Detection::D014,
    ] {
        let value = with(good(detection), "/spec/missing", flagged.clone());
        assert_eq!(reason(&value), rule(), "{detection:?}");
    }
}

#[test]
fn never_a_sample_and_a_regarding() {
    let regarding = json!({"kind": "ReplicaSet", "name": "web-5d4f", "uid": uid_text(4)});
    assert_eq!(
        reason(&with(good(Detection::D001), "/spec/regarding", regarding)),
        rule()
    );
}

#[test]
fn owner_lookup_failed_only_where_an_owner_is_looked_up() {
    let flagged = json!(["owner-lookup-failed"]);
    for detection in [Detection::D012, Detection::D013, Detection::D014] {
        let value = with(good(detection), "/spec/missing", flagged.clone());
        assert_eq!(reason(&value), rule(), "{detection:?}");
    }
    for detection in Detection::ALL.into_iter().filter(|&d| super::has_pod(d)) {
        let value = with(good(detection), "/spec/missing", flagged.clone());
        assert_eq!(reason(&value), R, "{detection:?}");
    }
}

#[test]
fn after_an_event_owner_lookup_failed_the_object_is_the_regarding() {
    let flagged = json!(["owner-lookup-failed"]);
    let job = |name: &str, uid: Option<String>| {
        let mut regarding = json!({"kind": "Job", "name": name});
        if let Some(uid) = uid {
            regarding["uid"] = json!(uid);
        }
        regarding
    };
    let d008 = |regarding: Option<Value>| {
        let mut spec = spec(Detection::D008);
        spec["missing"] = flagged.clone();
        if let Some(regarding) = regarding {
            spec["regarding"] = regarding;
        }
        incident_with(spec)
    };
    assert_eq!(reason(&d008(Some(job("nightly", Some(uid_text(2)))))), R);
    assert_eq!(reason(&d008(None)), rule());
    assert_eq!(
        reason(&d008(Some(job("weekly", Some(uid_text(2)))))),
        rule()
    );
    assert_eq!(
        reason(&d008(Some(job("nightly", Some(uid_text(9)))))),
        rule()
    );
    assert_eq!(reason(&d008(Some(job("nightly", None)))), rule());
    let other_kind = json!({"kind": "ReplicaSet", "name": "nightly", "uid": uid_text(2)});
    assert_eq!(reason(&d008(Some(other_kind))), rule());
    // The object's kind is read from its pair, through `Target::object_kind`: `batch/v2` is not
    // a Job.
    let v2 = with(
        d008(Some(job("nightly", Some(uid_text(2))))),
        "/spec/object/apiVersion",
        json!("batch/v2"),
    );
    assert_eq!(reason(&v2), rule());
    // Both UIDs absent are the same; one absent and one present are not, either way.
    let no_uid = without(d008(Some(job("nightly", None))), "/spec/object/uid");
    assert_eq!(reason(&no_uid), R);
    let only_regarding = without(
        d008(Some(job("nightly", Some(uid_text(2))))),
        "/spec/object/uid",
    );
    assert_eq!(reason(&only_regarding), rule());
    // D011: a Deployment object is not the ReplicaSet the Event names.
    let d011 = with(good(Detection::D011), "/spec/missing", flagged);
    assert_eq!(reason(&d011), rule());
}

#[test]
fn the_name_rule() {
    let named = |name: String| with(good(Detection::D001), "/metadata/name", json!(name));
    assert_eq!(reason(&named(name_of(FP, FIRST))), R);
    assert_eq!(reason(&named(name_of(FP + 1, FIRST))), Some(Reason::Name));
    assert_eq!(reason(&named(name_of(FP, FIRST + 1))), Some(Reason::Name));
    assert_eq!(reason(&named(name_of(FP, FIRST - 1))), Some(Reason::Name));
    let leading_zero = format!("kausa.{:016x}.0{FIRST}", FP);
    assert_eq!(reason(&named(leading_zero)), Some(Reason::Name));
    assert_eq!(
        reason(&named(format!("kurita.{:016x}.{FIRST}", FP))),
        Some(Reason::Name)
    );
    assert_eq!(
        reason(&named(format!("kausa.{:016x}.{FIRST}.x", FP))),
        Some(Reason::Name)
    );
    // Upper-case hex in the name is not an object name, so it never reaches the name rule; in
    // the fingerprint it is outside the schema.
    let upper = format!("kausa.{:016X}.{FIRST}", FP);
    assert_eq!(
        parse(&named(upper)).unwrap_err(),
        Ignored {
            reason: Reason::Metadata,
            at: None
        }
    );
    let upper = with(
        good(Detection::D001),
        "/spec/fingerprint",
        json!(format!("{FP:016X}")),
    );
    assert_eq!(reason(&upper), schema());
    // The name is checked before the rules across fields.
    let broken = without(named(name_of(FP + 1, FIRST)), "/spec/sample");
    assert_eq!(reason(&broken), Some(Reason::Name));
}

#[test]
fn the_name_rule_at_the_limits_of_time() {
    let first_seen = |seconds: u64| {
        let mut spec = spec(Detection::D001);
        spec["firstSeen"] = json!(time_text(seconds));
        spec["settledAt"] = json!(time_text(seconds));
        incident_with(spec)
    };
    let zero = first_seen(0);
    assert_eq!(zero["metadata"]["name"], json!(name_of(FP, 0)));
    assert_eq!(reason(&zero), R);
    let zeros = with(zero, "/metadata/name", json!(format!("kausa.{FP:016x}.00")));
    assert_eq!(reason(&zeros), Some(Reason::Name));
    assert_eq!(reason(&first_seen(MAX_NAME_SECONDS)), R);
    assert_eq!(time_text(MAX_NAME_SECONDS), "2286-11-20T17:46:39Z");
    for seconds in [MAX_NAME_SECONDS + 1, 253_402_300_799] {
        let value = first_seen(seconds);
        assert_eq!(value["metadata"]["name"], json!(name_of(FP, seconds)));
        assert_eq!(reason(&value), Some(Reason::Name), "{seconds}");
    }
    assert_eq!(time_text(MAX_NAME_SECONDS + 1), "2286-11-20T17:46:40Z");
    assert_eq!(time_text(253_402_300_799), "9999-12-31T23:59:59Z");
}

#[test]
fn an_unknown_field_at_each_level_is_skipped_and_counted() {
    let levels = [
        (Detection::D001, "/spec"),
        (Detection::D001, "/spec/object"),
        (Detection::D001, "/spec/facts"),
        (Detection::D001, "/spec/sample"),
        (Detection::D001, "/spec/sample/pod"),
        (Detection::D001, "/spec/sample/controller"),
        (Detection::D014, "/spec/deployment"),
        (Detection::D011, "/spec/regarding"),
    ];
    for (detection, level) in levels {
        let base = parsed(&good(detection));
        let value = with(
            good(detection),
            &format!("{level}/futureField"),
            json!({"a": [1]}),
        );
        let got = parsed(&value);
        assert_eq!(got.skipped, 1, "{level}");
        assert_eq!(got.incident, base.incident, "{level}");
        assert_eq!(got.names, base.names, "{level}");
        assert_eq!(got.identity, base.identity, "{level}");
    }
    // At every level at once, the counts add up.
    let mut value = good(Detection::D001);
    for (_, level) in levels.iter().filter(|(d, _)| *d == Detection::D001) {
        value = with(value, &format!("{level}/one"), json!(1));
        value = with(value, &format!("{level}/two"), Value::Null);
    }
    assert_eq!(parsed(&value).skipped, 12);
    // Unknown keys outside `spec` are not counted.
    let mut value = good(Detection::D001);
    value["status"] = json!({"x": 1});
    value["metadata"]["labels"] = json!({"x": "1"});
    assert_eq!(parsed(&value).skipped, 0);
}

#[test]
fn an_unknown_value_ignores_the_whole_incident_even_beside_unknown_fields() {
    let value = with(good(Detection::D001), "/spec/futureField", json!(1));
    let value = with(value, "/spec/sample/controller/kind", json!("Rollout"));
    assert_eq!(reason(&value), vocabulary());
}

#[test]
fn an_ignored_incident_carries_only_its_namespace_and_name() {
    let value = with(good(Detection::D001), "/spec/detection", json!("D099"));
    let ignored = parse(&value).unwrap_err();
    assert_eq!(
        ignored,
        Ignored {
            reason: Reason::Vocabulary,
            at: Some((
                Namespace::new(NS).unwrap(),
                ObjectName::new(&name_of(FP, FIRST)).unwrap()
            )),
        }
    );
}

#[test]
fn every_reason_is_reached() {
    let ignored = [
        json!([]),
        without(good(Detection::D001), "/metadata/uid"),
        without(good(Detection::D001), "/spec/facts"),
        with(good(Detection::D001), "/spec/detection", json!("D099")),
        with(
            good(Detection::D001),
            "/metadata/name",
            json!(name_of(FP, FIRST + 1)),
        ),
        without(good(Detection::D014), "/spec/deployment"),
    ];
    let reached: HashSet<Reason> = ignored.iter().filter_map(reason).collect();
    assert_eq!(reached, Reason::ALL.into_iter().collect());
}

#[test]
fn the_first_fault_in_the_fixed_order_wins() {
    // Version before metadata before spec before name before rule.
    let all = without(good(Detection::D014), "/spec/deployment");
    let all = with(all, "/metadata/name", json!(name_of(FP, FIRST + 1)));
    assert_eq!(reason(&all), Some(Reason::Name));
    let all = with(all, "/spec/detection", json!("D099"));
    assert_eq!(reason(&all), vocabulary());
    let all = with(all, "/spec/facts/podsNow", json!(-1));
    // `detection` comes before `facts` in the schema's order.
    assert_eq!(reason(&all), vocabulary());
    let all = without(all, "/spec/detection");
    assert_eq!(reason(&all), schema());
    let all = without(all, "/metadata/uid");
    assert_eq!(reason(&all), Some(Reason::Metadata));
    let all = with(all, "/kind", json!("Remediation"));
    assert_eq!(reason(&all), Some(Reason::Version));
}
