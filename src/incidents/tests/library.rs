//! The parse with the rest of the library: the record's context and name, the ledger's slot, and
//! the live reads' plan.

use std::sync::{Arc, Mutex};

use serde_json::Value;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};

use super::random::{Rng, random_incident};
use super::{FIRST, FP, T0, good, parsed, time};
use crate::decision::{Detection, Listed, Observations, Read};
use crate::incidents::Parsed;
use crate::remediation::{Ledger, Listing, Refused};

#[test]
fn the_identity_gives_the_records_context_and_name() {
    for detection in Detection::ALL {
        let parsed = parsed(&good(detection));
        let context = parsed.identity.context(time(T0 + 10)).unwrap();
        // 0008 point 2: the record is named `kurita.<fingerprint>.<firstSeenUnix>`.
        assert_eq!(
            context.record_name().as_str(),
            format!("kurita.{FP:016x}.{FIRST}")
        );
        assert_eq!(context.incident(), parsed.identity.name());
        assert_eq!(context.incident_uid(), parsed.identity.uid());
        assert_eq!(context.namespace(), &parsed.incident.namespace);
        assert_eq!(context.target(), parsed.identity.target());
        assert_eq!(context.target().object_kind(), parsed.incident.object.kind);
    }
}

/// Every read failed: what the core decides from does not matter here, only what `decide`
/// compares before it.
fn unread() -> Observations {
    Observations {
        pod: Read::Failed,
        deployment: Read::Failed,
        replica_sets: Listed::Failed,
        replica_set: Read::Failed,
        pods: Listed::Failed,
        template_diffs: Vec::new(),
        job: Read::Failed,
        claim: Read::Failed,
        autoscaler: Read::Failed,
    }
}

/// `decide` through a slot of an empty ledger, with the parse's own context.
fn decide(parsed: &Parsed) -> Result<(), Refused> {
    let now = time(T0 + 10);
    let context = parsed.identity.context(now).unwrap();
    let mut ledger = Ledger::from_list(Listing::Complete(&[] as &[Value]), now).unwrap();
    let slot = ledger
        .reserve(&context, parsed.identity.created(), now)
        .unwrap();
    slot.decide(&parsed.incident, &unread(), None).map(|_| ())
}

#[test]
fn the_slot_never_refuses_a_parsed_incident_for_its_namespace_or_target() {
    let mut checked = Vec::new();
    for detection in Detection::ALL {
        checked.push(parsed(&good(detection)));
    }
    let mut rng = Rng(7);
    for _ in 0..2_000 {
        let detection = Detection::ALL[rng.below(14) as usize];
        let value = random_incident(&mut rng, detection, T0);
        checked.push(parsed(&value));
    }
    for parsed in &checked {
        let result = decide(parsed);
        assert!(
            !matches!(
                result,
                Err(Refused::NamespaceDiffers | Refused::TargetDiffers)
            ),
            "{:?}: {result:?}",
            parsed.incident.detection
        );
    }
}

/// Serves `404` to every request on a loopback port, recording each request's target, and
/// returns the live reads' client for it. Must run inside the runtime.
fn recording_client(targets: Arc<Mutex<Vec<String>>>) -> crate::live_reads::LiveClient {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let address = listener.local_addr().unwrap();
    tokio::spawn(async move {
        let listener = TcpListener::from_std(listener).unwrap();
        while let Ok((socket, _)) = listener.accept().await {
            tokio::spawn(answer(socket, Arc::clone(&targets)));
        }
    });
    let config = kube::Config::new(format!("http://{address}").parse().unwrap());
    crate::live_reads::client(config).unwrap()
}

/// Answers the `GET`s of one connection, HTTP/1.1 with keep-alive, each with an empty `404`.
async fn answer(mut socket: TcpStream, targets: Arc<Mutex<Vec<String>>>) {
    let mut buffer = Vec::new();
    let mut chunk = [0u8; 4096];
    loop {
        while let Some(end) = buffer.windows(4).position(|w| w == b"\r\n\r\n") {
            let head = String::from_utf8_lossy(&buffer[..end]).into_owned();
            buffer.drain(..end + 4);
            let target = head.split(' ').nth(1).unwrap_or("").to_owned();
            targets.lock().unwrap().push(target);
            let reply = "HTTP/1.1 404 Not Found\r\ncontent-length: 0\r\n\r\n";
            if socket.write_all(reply.as_bytes()).await.is_err() {
                return;
            }
        }
        match socket.read(&mut chunk).await {
            Ok(0) | Err(_) => return,
            Ok(n) => buffer.extend_from_slice(&chunk[..n]),
        }
    }
}

/// The first request the plan makes for `good(detection)` when everything is `404`.
fn first_read(detection: Detection) -> &'static str {
    use Detection as D;
    match detection {
        D::D001 | D::D002 | D::D003 | D::D004 | D::D005 | D::D006 | D::D007 | D::D009 | D::D010 => {
            "/api/v1/namespaces/shop/pods/web-5d4f-x2"
        }
        D::D008 => "/apis/batch/v1/namespaces/shop/jobs/nightly",
        D::D011 | D::D014 => "/apis/apps/v1/namespaces/shop/deployments/web",
        D::D012 => "/api/v1/namespaces/shop/persistentvolumeclaims/data",
        D::D013 => "/apis/autoscaling/v2/namespaces/shop/horizontalpodautoscalers/web",
    }
}

#[tokio::test]
async fn the_live_reads_plan_takes_the_parse_for_every_detection() {
    let targets = Arc::new(Mutex::new(Vec::new()));
    let client = recording_client(Arc::clone(&targets));
    for detection in Detection::ALL {
        let parsed = parsed(&good(detection));
        // Every name the plan can need is there: a sample has its Pod's name, a regarding its.
        assert_eq!(
            parsed.names.sample_pod.is_some(),
            parsed.incident.sample.is_some()
        );
        assert_eq!(
            parsed.names.regarding.is_some(),
            parsed.incident.regarding.is_some()
        );
        targets.lock().unwrap().clear();
        crate::live_reads::read(&client, &parsed.incident, &parsed.names, &[]).await;
        let made = targets.lock().unwrap().clone();
        let first = made.first().map(|t| t.split('?').next().unwrap_or(""));
        assert_eq!(
            first,
            Some(first_read(detection)),
            "{detection:?}: {made:?}"
        );
        for target in &made {
            assert!(
                target.contains("/namespaces/shop/"),
                "{detection:?}: {target}"
            );
        }
    }
}

#[tokio::test]
async fn the_regarding_name_reaches_the_plan() {
    // D011 whose object is the ReplicaSet itself: the first read is by the regarding's name.
    let targets = Arc::new(Mutex::new(Vec::new()));
    let client = recording_client(Arc::clone(&targets));
    let mut spec = super::spec(Detection::D011);
    spec["object"] = serde_json::json!({"apiVersion": "apps/v1", "kind": "ReplicaSet",
        "name": "web-5d4f", "uid": super::uid_text(4)});
    spec["missing"] = serde_json::json!(["owner-lookup-failed"]);
    let parsed = parsed(&super::incident_with(spec));
    crate::live_reads::read(&client, &parsed.incident, &parsed.names, &[]).await;
    let made = targets.lock().unwrap().clone();
    let first = made.first().map(|t| t.split('?').next().unwrap_or(""));
    assert_eq!(
        first,
        Some("/apis/apps/v1/namespaces/shop/replicasets/web-5d4f"),
        "{made:?}"
    );
}
