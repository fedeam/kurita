//! The tests of the source: the byte scanners, the machine's every transition and its queue, all
//! pure; the adapter against a fake API server, with tokio's clock paused; the same scripts with
//! the future of `next` dropped after each poll and in a `select!`; and the permissions.

mod cancel;
mod machine;
mod rules;
mod scan;
mod server;

use serde_json::{Value, json};

use super::*;
use crate::decision::Uid;
use crate::remediation::{Fingerprint, Time};

const SHOP: &str = "shop";
const CART: &str = "cart";

/// 2026-11-24T00:00:00Z: the Incidents' `creationTimestamp`.
const T0: u64 = 1_795_478_400;

fn ns(text: &str) -> Namespace {
    Namespace::new(text).expect("a valid namespace")
}

fn time_text(seconds: u64) -> String {
    Time::from_unix(seconds).unwrap().to_string()
}

/// The name of the Incident of fingerprint `n`.
fn incident_name(n: u64) -> String {
    format!("kausa.{}.{}", Fingerprint::from_u64(n), T0 - 120)
}

/// A good Incident of D001 in `namespace`, of fingerprint `n`, at `resourceVersion` `rv`, with
/// `revision` as the sample's controller revision, a field the parse keeps, so that two reads of
/// one name differ.
fn incident(namespace: &str, n: u64, rv: u64, revision: u64) -> Value {
    json!({
        "apiVersion": API_VERSION,
        "kind": "Incident",
        "metadata": {
            "name": incident_name(n),
            "namespace": namespace,
            "uid": Uid::from_bytes([1; 16]).to_string(),
            "creationTimestamp": time_text(T0),
            "resourceVersion": rv.to_string(),
            "managedFields": [{"manager": "kausa", "operation": "Update"}],
        },
        "spec": {
            "detection": "D001",
            "fingerprint": Fingerprint::from_u64(n).to_string(),
            "firstSeen": time_text(T0 - 120),
            "settledAt": time_text(T0 - 90),
            "object": {"apiVersion": "apps/v1", "kind": "Deployment", "name": "web",
                "uid": Uid::from_bytes([2; 16]).to_string()},
            "facts": {
                "reason": "CrashLoopBackOff",
                "podsSeen": 1,
                "podsSeenIsMinimum": false,
                "podsNow": 3,
                "container": "app",
                "exitCode": 1,
            },
            "sample": {
                "pod": {"name": "web-5d4f-x2", "uid": Uid::from_bytes([3; 16]).to_string()},
                "controller": {"kind": "ReplicaSet", "uid": Uid::from_bytes([4; 16]).to_string(),
                    "revision": revision},
            },
            "missing": [],
        },
    })
}

/// A good Incident nested `depth` deep, by a chain of objects in
/// `metadata.managedFields[0].fieldsV1`, the fourth level of the Incident.
fn nested_incident(n: u64, rv: u64, depth: usize) -> Value {
    let mut chain = json!({});
    for _ in 5..depth {
        chain = json!({ "f:a": chain });
    }
    let mut value = incident(SHOP, n, rv, 1);
    value["metadata"]["managedFields"][0]["fieldsV1"] = chain;
    let bytes = serde_json::to_vec(&value).unwrap();
    assert_eq!(super::scan::nesting(&bytes), Some(depth));
    value
}

/// An Incident the parse ignores for its vocabulary: an unknown detection.
fn unknown_detection(namespace: &str, n: u64, rv: u64) -> Value {
    let mut value = incident(namespace, n, rv, 1);
    value["spec"]["detection"] = json!("D999");
    value
}

/// The parse of a good one.
fn parsed(value: &Value) -> Parsed {
    crate::incidents::parse(value).expect("a good Incident")
}

/// One page of a list of `items`, with `continue` and `resourceVersion` when given, and fields
/// the source does not read.
fn page(items: &[Value], token: Option<&str>, rv: Option<u64>) -> Vec<u8> {
    let mut metadata = json!({"remainingItemCount": 3});
    if let Some(token) = token {
        metadata["continue"] = json!(token);
    }
    if let Some(rv) = rv {
        metadata["resourceVersion"] = json!(rv.to_string());
    }
    serde_json::to_vec(&json!({
        "apiVersion": API_VERSION,
        "kind": LIST_KIND,
        "metadata": metadata,
        "items": items,
    }))
    .unwrap()
}

/// One watch line.
fn line(kind: &str, object: &Value) -> Vec<u8> {
    let mut bytes = serde_json::to_vec(&json!({"type": kind, "object": object})).unwrap();
    bytes.push(b'\n');
    bytes
}

/// A bookmark at `rv`.
fn bookmark(rv: u64) -> Vec<u8> {
    line(
        "BOOKMARK",
        &json!({"apiVersion": API_VERSION, "kind": "Incident",
            "metadata": {"resourceVersion": rv.to_string()}}),
    )
}

/// The `ERROR` event of a `410`.
fn expired() -> Vec<u8> {
    line(
        "ERROR",
        &json!({"kind": "Status", "apiVersion": "v1", "status": "Failure",
            "message": "too old resource version", "reason": "Expired", "code": 410}),
    )
}

/// The event of an Incident handed over.
fn handed(value: &Value) -> Event {
    Event::Incident(Box::new(parsed(value)))
}

#[test]
fn the_constants_and_their_arithmetic() {
    assert_eq!(LIST_KIND, format!("{}List", crate::incidents::KIND));
    assert_eq!(MAX_STREAMS, 32);
    assert_eq!(PAGE_SIZE, 10);
    assert_eq!(MAX_PAGES, 500);
    assert_eq!(MAX_LINE_BYTES, 4 << 20);
    assert_eq!(MAX_PAGE_BYTES, 44 << 20);
    assert_eq!(
        br#"{"type":"MODIFIED","object":"#.len() + b"}\n".len(),
        EVENT_WRAPPER_BYTES
    );
    assert_eq!(u64::MAX.to_string().len(), MAX_RESOURCE_VERSION_BYTES);
    assert_eq!(
        br#","resourceVersion":"""#.len() + MAX_RESOURCE_VERSION_BYTES,
        SERVED_FIELD_BYTES
    );
    assert_eq!(
        MAX_INCIDENT_BYTES + SERVED_FIELD_BYTES + EVENT_WRAPPER_BYTES,
        1_572_935
    );
    assert_eq!(RENEWAL_AFTER.as_secs(), 280);
    assert_eq!(WATCH_LIFETIME.as_secs(), 330);
    assert_eq!(RETRY_INTERVAL.as_secs(), 60);
    assert_eq!(RESTART_WAIT.as_secs(), 5);
    assert_eq!(MAX_ENTRY_TEXT_BYTES, 1_960);
}

/// Everything at the depth cap is read: arrays and objects nested as deep as a watch line may.
#[test]
fn the_json_reader_reads_everything_at_the_depth_cap() {
    for (open, close) in [("[", "]"), ("{\"a\":", "}")] {
        let mut text = open.repeat(MAX_DEPTH + 1);
        text.push_str(if open == "[" { "" } else { "{}" });
        text.push_str(&close.repeat(MAX_DEPTH + 1));
        assert!(super::machine::value(text.as_bytes()).is_ok(), "{open}");
    }
    let mut over = "[".repeat(129);
    over.push_str(&"]".repeat(129));
    assert_eq!(
        super::machine::value(over.as_bytes()),
        Err(false),
        "past the reader's own limit: why the source counts the depth"
    );
}

/// One queued entry's weight: the value, and at most [`MAX_ENTRY_TEXT_BYTES`] of text on the
/// heap; a thousand of them, under 3 MiB.
#[test]
fn the_weight_of_the_queue() {
    let entry = size_of::<Parsed>();
    assert_eq!(
        entry, 432,
        "pin the size, and the weight on the reference page, together"
    );
    let weight = QUEUE_CAPACITY * (entry + MAX_ENTRY_TEXT_BYTES);
    assert_eq!(weight, 2_392_000);
    assert!(weight < 3 << 20);
}

#[test]
fn the_ignored_reasons_are_the_metrics() {
    let mut labels: Vec<&str> = crate::incidents::Reason::ALL
        .into_iter()
        .map(|reason| Ignore::Parse(reason).metric())
        .chain([Ignore::TooLarge.metric()])
        .map(|reason| reason.id())
        .collect();
    labels.sort_unstable();
    let mut listed: Vec<&str> = crate::metrics::IGNORED_REASONS
        .iter()
        .copied()
        .filter(|reason| !matches!(*reason, "too-old" | "at-cap"))
        .collect();
    listed.sort_unstable();
    assert_eq!(labels, listed);
}
