//! The tests of the Incident parse: by hand, each rule alone, randomized, with the rest of the
//! library, the log rate, and the bounds copied from kausa's ADR 0028.

mod hand;
mod library;
mod pins;
mod random;
mod rate;
mod rules;

use serde_json::{Value, json};

use super::{Ignored, Parsed, Reason, parse};
use crate::decision::{Detection, Uid};
use crate::remediation::{Fingerprint, Time};

/// The Incidents' namespace.
const NS: &str = "shop";

/// 2026-11-24T00:00:00Z: the Incidents' `creationTimestamp`.
const T0: u64 = 1_795_478_400;

/// The Incidents' `firstSeen`, two minutes before [`T0`].
const FIRST: u64 = T0 - 120;

/// The Incidents' fingerprint.
const FP: u64 = 0x0123_4567_89ab_cdef;

fn uid(n: u8) -> Uid {
    Uid::from_bytes([n; 16])
}

fn uid_text(n: u8) -> String {
    uid(n).to_string()
}

fn time(seconds: u64) -> Time {
    Time::from_unix(seconds).unwrap()
}

fn time_text(seconds: u64) -> String {
    time(seconds).to_string()
}

/// The name of an Incident of `fingerprint` first seen at `seconds`.
fn name_of(fingerprint: u64, seconds: u64) -> String {
    format!("kausa.{}.{seconds}", Fingerprint::from_u64(fingerprint))
}

/// The `facts.reason` kausa may write for `detection` (kausa's `src/fact.rs`, `fn reasons`).
fn fact_reason(detection: Detection) -> &'static str {
    use Detection as D;
    match detection {
        D::D001 => "CrashLoopBackOff",
        D::D002 => "ImagePullBackOff",
        D::D003 => "OOMKilled",
        D::D004 => "CreateContainerConfigError",
        D::D005 => "Unschedulable",
        D::D006 => "Unhealthy",
        D::D007 => "FailedMount",
        D::D008 => "BackoffLimitExceeded",
        D::D009 => "Evicted",
        D::D010 => "FailedCreatePodSandBox",
        D::D011 => "FailedCreate",
        D::D012 => "ProvisioningFailed",
        D::D013 => "FailedGetResourceMetric",
        D::D014 => "ProgressDeadlineExceeded",
    }
}

/// Whether `detection` carries a sample Pod.
fn has_pod(detection: Detection) -> bool {
    use Detection as D;
    !matches!(detection, D::D008 | D::D011 | D::D012 | D::D013 | D::D014)
}

/// The `spec` of a good Incident of `detection`.
fn spec(detection: Detection) -> Value {
    use Detection as D;
    let id = format!("{detection:?}");
    let pods_seen = u64::from(has_pod(detection));
    let mut spec = json!({
        "detection": id,
        "fingerprint": Fingerprint::from_u64(FP).to_string(),
        "firstSeen": time_text(FIRST),
        "settledAt": time_text(FIRST + 30),
        "object": {"apiVersion": "apps/v1", "kind": "Deployment", "name": "web",
            "uid": uid_text(2)},
        "facts": {
            "reason": fact_reason(detection),
            "podsSeen": pods_seen,
            "podsSeenIsMinimum": false,
            "podsNow": 3,
        },
        "missing": [],
    });
    if has_pod(detection) {
        spec["facts"]["container"] = json!("app");
        spec["sample"] = json!({
            "pod": {"name": "web-5d4f-x2", "uid": uid_text(3)},
            "controller": {"kind": "ReplicaSet", "uid": uid_text(4), "revision": 3},
        });
    }
    match detection {
        D::D001 => spec["facts"]["exitCode"] = json!(1),
        D::D008 => {
            spec["object"] = json!({"apiVersion": "batch/v1", "kind": "Job", "name": "nightly",
                "uid": uid_text(2)});
            spec["facts"]["podsNow"] = json!(0);
        }
        D::D011 => {
            spec["regarding"] =
                json!({"kind": "ReplicaSet", "name": "web-5d4f", "uid": uid_text(4)});
        }
        D::D012 => {
            spec["object"] = json!({"apiVersion": "v1", "kind": "PersistentVolumeClaim",
                "name": "data", "uid": uid_text(2)});
            spec["regarding"] = json!({"kind": "PersistentVolumeClaim", "name": "data",
                "uid": uid_text(2)});
            spec["facts"]["podsNow"] = json!(1);
        }
        D::D013 => {
            spec["object"] = json!({"apiVersion": "autoscaling/v2",
                "kind": "HorizontalPodAutoscaler", "name": "web", "uid": uid_text(2)});
        }
        D::D014 => spec["deployment"] = json!({"generation": 7, "revision": 3}),
        _ => {}
    }
    spec
}

/// An Incident with `spec`, named by its own fingerprint and `firstSeen`.
fn incident_with(spec: Value) -> Value {
    let fingerprint = spec["fingerprint"].as_str().map(str::to_owned);
    let first_seen = spec["firstSeen"].as_str().and_then(Time::parse);
    let name = match (fingerprint, first_seen) {
        (Some(fingerprint), Some(first_seen)) => {
            format!("kausa.{fingerprint}.{}", first_seen.unix())
        }
        _ => name_of(FP, FIRST),
    };
    json!({
        "apiVersion": "kausa.fedeam.com/v1alpha1",
        "kind": "Incident",
        "metadata": {
            "name": name,
            "namespace": NS,
            "uid": uid_text(1),
            "creationTimestamp": time_text(T0),
        },
        "spec": spec,
    })
}

/// A good Incident of `detection`.
fn good(detection: Detection) -> Value {
    incident_with(spec(detection))
}

/// `value` with the field at `pointer` set to `new`, its parent existing.
fn with(mut value: Value, pointer: &str, new: Value) -> Value {
    let (parent, key) = pointer.rsplit_once('/').unwrap();
    value
        .pointer_mut(parent)
        .and_then(Value::as_object_mut)
        .unwrap()
        .insert(key.to_owned(), new);
    value
}

/// `value` without the field at `pointer`.
fn without(mut value: Value, pointer: &str) -> Value {
    let (parent, key) = pointer.rsplit_once('/').unwrap();
    value
        .pointer_mut(parent)
        .and_then(Value::as_object_mut)
        .unwrap()
        .remove(key)
        .unwrap();
    value
}

/// The parse of a good one.
fn parsed(value: &Value) -> Parsed {
    match parse(value) {
        Ok(parsed) => parsed,
        Err(ignored) => panic!("ignored: {ignored:?}"),
    }
}

/// Why `value` is ignored, or `None` when it parses.
fn reason(value: &Value) -> Option<Reason> {
    parse(value).err().map(|Ignored { reason, .. }| reason)
}
