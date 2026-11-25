//! The memory of one incident's live reads, measured against the bound that
//! `docs/reference/live-reads.md` (Memory) derives from the caps: a fake API server answers with
//! the shapes that expand most when parsed, at the caps, and the heap the reads take above what was
//! allocated before them must stay under the stated bound.
//!
//! The heap is counted by a counting allocator, in this test binary only. Each scenario runs under
//! a limit of its bound above the heap before it: an allocation past it fails, and that aborts the
//! binary, so a scenario that needs more than its bound fails the test (its name is printed before
//! it runs). The allocator counts the bytes asked for, and a reallocation by its difference only:
//! the bound itself counts the old and the new buffer while one grows.
//!
//! A control first checks that the shapes are hostile: the same body parsed as a plain
//! `serde_json::Value` takes more than the bound of a `get`.
//!
//! No cluster, and no network but loopback: the server answers on a loopback port, through the
//! client the module builds (`live_reads::client`), the only one `read` takes. Every value is
//! fake.

use std::alloc::System;
use std::collections::HashMap;
use std::sync::Arc;

use bytes::Bytes;
use cap::Cap;
use kurita::decision::{
    DeploymentAtDetection, Detection, Incident, IncidentObject, Listed, Missing, Namespace,
    ObjectKind, ObjectName, Read, Revision, Sample, Uid,
};
use kurita::live_reads::{
    LiveClient, MAX_OBJECT_BYTES, MAX_PAGE_BYTES, MAX_PAGES, MAX_VALUE_BYTES, Names, PAGE_SIZE,
    Reading, read,
};
use serde_json::{Value, json};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};

#[global_allocator]
static HEAP: Cap<System> = Cap::new(System, usize::MAX);

const MIB: usize = 1 << 20;

/// What one `get` holds at most (live-reads.md, Memory): the body, the parser's scratch while it
/// grows (three times the body), and the value.
const GET_BOUND: usize = 4 * MAX_OBJECT_BYTES + MAX_VALUE_BYTES;
/// What the ReplicaSets and the walk's facts kept from a list of `MAX_PAGES × PAGE_SIZE` objects
/// take at most (live-reads.md, Memory).
const KEPT_BOUND: usize = 16 * MIB;
/// What one incident's reads hold at most: a list page, its scratch, the item being mapped and
/// the two templates kept, and what the list keeps.
const INCIDENT_BOUND: usize = 4 * MAX_PAGE_BYTES + 3 * MAX_VALUE_BYTES + KEPT_BOUND;
/// The requests' own allocations (paths, headers, the client's queue), not in the bound.
const SLACK: usize = MIB;

const NS: &str = "shop";
const DEPLOY: u64 = 4;
const POD: u64 = 1;

fn uid_text(n: u64) -> String {
    format!("00000000-0000-0000-0000-{n:012x}")
}

fn uid(n: u64) -> Uid {
    Uid::parse(&uid_text(n)).unwrap()
}

fn name(text: &str) -> ObjectName {
    ObjectName::new(text).unwrap()
}

/// `count` copies of `item`, comma separated.
fn repeated(item: &str, count: usize) -> String {
    let mut out = String::with_capacity(count * (item.len() + 1));
    for i in 0..count {
        if i > 0 {
            out.push(',');
        }
        out.push_str(item);
    }
    out
}

/// A Pod named `web-abc` whose first container's `env` is `entries`, an array of the shape given,
/// as many as fit in `MAX_OBJECT_BYTES`.
fn hostile_pod(entry: &str) -> Bytes {
    let head = format!(
        r#"{{"apiVersion":"v1","kind":"Pod","metadata":{{"name":"web-abc","namespace":"{NS}","uid":"{}"}},"spec":{{"containers":[{{"name":"app","image":"registry.example.com/app:1","env":["#,
        uid_text(POD)
    );
    let tail = "]}]}}";
    let count = (MAX_OBJECT_BYTES - head.len() - tail.len()) / (entry.len() + 1);
    Bytes::from(format!("{head}{}{tail}", repeated(entry, count)))
}

/// A Pod with one annotation whose value is escaped all along: the parser unescapes it into its
/// scratch before the value is built.
fn escaped_pod() -> Bytes {
    let head = format!(
        r#"{{"apiVersion":"v1","kind":"Pod","metadata":{{"name":"web-abc","namespace":"{NS}","uid":"{}","annotations":{{"note":""#,
        uid_text(POD)
    );
    let tail = r#""}}}"#;
    let count = (MAX_OBJECT_BYTES - head.len() - tail.len()) / 2;
    Bytes::from(format!("{head}{}{tail}", "\\\"".repeat(count)))
}

fn deployment() -> Bytes {
    Bytes::from(
        json!({
            "apiVersion": "apps/v1", "kind": "Deployment",
            "metadata": {"name": "web", "namespace": NS, "uid": uid_text(DEPLOY), "generation": 3,
                "annotations": {"deployment.kubernetes.io/revision": "2"}},
            "spec": {"replicas": 2},
            "status": {"observedGeneration": 3, "conditions": [
                {"type": "Progressing", "status": "False", "reason": "ProgressDeadlineExceeded"}]}
        })
        .to_string(),
    )
}

/// A ReplicaSet under the Deployment, with `owners` more owner references of the longest names,
/// and a template whose containers' `env` is `env`. It is a list item, so it has no `kind` and no
/// `apiVersion`, as a real API server sends the items of a typed list.
fn replica_set(n: u64, revision: u64, owners: usize, env: &str) -> String {
    let mut references = vec![
        json!({"apiVersion": "apps/v1", "kind": "Deployment", "name": "web",
        "uid": uid_text(DEPLOY), "controller": true}),
    ];
    for i in 0..owners {
        let long = format!("{i}{}", "a".repeat(252));
        references.push(
            json!({"apiVersion": "batch/v1", "kind": "Job", "name": long,
            "uid": uid_text(1 << 40 | n << 8 | i as u64)}),
        );
    }
    let object = json!({
        "metadata": {"name": format!("web-{n}"), "namespace": NS, "uid": uid_text(n),
            "ownerReferences": references,
            "annotations": {"deployment.kubernetes.io/revision": revision.to_string()}},
        "spec": {"replicas": 1, "template": {"spec": {"containers": [
            {"name": "app", "image": "registry.example.com/app:1", "env": []}]}}},
        "status": {"availableReplicas": 0, "readyReplicas": 0}
    })
    .to_string();
    object.replacen(r#""env":[]"#, &format!(r#""env":[{env}]"#), 1)
}

/// A list page of `items`, with the token of the next page, and an ignored key of `pad` escaped
/// bytes that the parser unescapes into its scratch.
fn page(items: &[String], next: Option<usize>, pad: usize) -> Bytes {
    let token = next.map_or_else(|| "null".to_owned(), |n| format!("\"p{n}\""));
    Bytes::from(format!(
        r#"{{"{}":0,"apiVersion":"apps/v1","kind":"ReplicaSetList","metadata":{{"continue":{token}}},"items":[{}]}}"#,
        "\\\"".repeat(pad / 2),
        items.join(",")
    ))
}

/// The answers of the fake server, by path and `continue` token.
#[derive(Default)]
struct Server {
    gets: HashMap<String, Bytes>,
    pages: Vec<Bytes>,
}

impl Server {
    /// The body for a request target (path and query), or `None` for a `404`.
    fn body(&self, target: &str) -> Option<Bytes> {
        let (path, query) = target.split_once('?').unwrap_or((target, ""));
        let page = query
            .split('&')
            .find_map(|pair| pair.strip_prefix("continue=p"))
            .map_or(Some(0), |n| n.parse::<usize>().ok());
        if path.ends_with("/replicasets") {
            page.and_then(|n| self.pages.get(n).cloned())
        } else {
            self.gets.get(path).cloned()
        }
    }
}

/// Serves `server` on a loopback port and returns the module's client for it. Must run inside the
/// runtime, which runs the server's tasks while it runs the reads.
fn client(server: Server) -> LiveClient {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let address = listener.local_addr().unwrap();
    let server = Arc::new(server);
    tokio::spawn(async move {
        let listener = TcpListener::from_std(listener).unwrap();
        while let Ok((socket, _)) = listener.accept().await {
            tokio::spawn(answer(socket, Arc::clone(&server)));
        }
    });
    let config = kube::Config::new(format!("http://{address}").parse().unwrap());
    kurita::live_reads::client(config).unwrap()
}

/// Answers the requests of one connection, HTTP/1.1 with keep-alive: the reads send only `GET`s,
/// without a body. The bodies are built before the scenario and written from where they are.
async fn answer(mut socket: TcpStream, server: Arc<Server>) {
    let mut buffer = Vec::new();
    let mut chunk = [0u8; 4096];
    loop {
        while let Some(end) = buffer.windows(4).position(|w| w == b"\r\n\r\n") {
            let head = String::from_utf8_lossy(&buffer[..end]).into_owned();
            buffer.drain(..end + 4);
            let target = head.split(' ').nth(1).unwrap_or("");
            let (status, body) = match server.body(target) {
                Some(body) => ("200 OK", body),
                None => ("404 Not Found", Bytes::new()),
            };
            let header = format!(
                "HTTP/1.1 {status}\r\ncontent-type: application/json\r\ncontent-length: {}\r\n\r\n",
                body.len()
            );
            if socket.write_all(header.as_bytes()).await.is_err()
                || socket.write_all(&body).await.is_err()
            {
                return;
            }
        }
        match socket.read(&mut chunk).await {
            Ok(0) | Err(_) => return,
            Ok(n) => buffer.extend_from_slice(&chunk[..n]),
        }
    }
}

fn incident(detection: Detection) -> Incident {
    Incident {
        detection,
        namespace: Namespace::new(NS).unwrap(),
        object: IncidentObject {
            kind: ObjectKind::Deployment,
            uid: Some(uid(DEPLOY)),
        },
        sample: Some(Sample {
            pod_uid: uid(POD),
            controller: None,
        }),
        deployment: Some(DeploymentAtDetection {
            generation: 3,
            revision: Revision::new(2).unwrap(),
        }),
        regarding: None,
        missing: Missing::default(),
    }
}

/// Runs one incident's reads with the heap limited to `bound` above what it is before them.
fn within(
    runtime: &tokio::runtime::Runtime,
    label: &str,
    bound: usize,
    client: &LiveClient,
    incident: &Incident,
) -> Reading {
    let names = Names {
        object: name("web"),
        sample_pod: Some(name("web-abc")),
        regarding: None,
    };
    eprintln!("{label}: at most {} MiB", bound / MIB);
    let before = HEAP.allocated();
    HEAP.set_limit(before + bound + SLACK).unwrap();
    let reading = runtime.block_on(read(client, incident, &names, &[]));
    HEAP.set_limit(usize::MAX).unwrap();
    // `cap` keeps one high-water mark for the whole process and never resets it, so this is the
    // highest heap of this scenario and of every one before it: an upper bound of this one's.
    let peak = HEAP.max_allocated().saturating_sub(before);
    eprintln!(
        "{label}: highest heap, cumulative over the scenarios so far, {} MiB above its start",
        peak / MIB
    );
    reading
}

fn main() {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_time()
        .enable_io()
        .build()
        .unwrap();
    let _entered = runtime.enter();
    let pod_path = format!("/api/v1/namespaces/{NS}/pods/web-abc");
    let deployment_path = format!("/apis/apps/v1/namespaces/{NS}/deployments/web");

    // The gets: the Pod of the incident, in each hostile shape, and an escaped one.
    let shapes = [r#"{"name":"a"}"#, r#"{"a":0}"#, "[]", r#""""#];
    let mut gets = Vec::new();
    for shape in shapes {
        let body = hostile_pod(shape);
        let server = Server {
            gets: HashMap::from([(pod_path.clone(), body.clone())]),
            ..Server::default()
        };
        gets.push((shape, body, client(server)));
    }
    let escaped = client(Server {
        gets: HashMap::from([(pod_path.clone(), escaped_pod())]),
        ..Server::default()
    });

    // A list whose first page carries the two templates the reads keep, each as close to the
    // value budget as the shape allows, and a padding key that fills the page's scratch.
    let near = repeated(r#"{"name":"a"}"#, 8000);
    let templates = vec![replica_set(100, 2, 0, &near), replica_set(101, 1, 0, &near)];
    let used = templates.iter().map(String::len).sum::<usize>();
    let near_list = client(Server {
        gets: HashMap::from([(deployment_path.clone(), deployment())]),
        pages: vec![page(&templates, None, MAX_PAGE_BYTES - used - 1024)],
    });

    // A list whose one item is past the value budget.
    let past = repeated(r#"{"a":0}"#, (MAX_PAGE_BYTES - 4096) / 8);
    let past_list = client(Server {
        gets: HashMap::from([(deployment_path.clone(), deployment())]),
        pages: vec![page(&[replica_set(100, 2, 0, &past)], None, 0)],
    });

    // The longest list: `MAX_PAGES × PAGE_SIZE` ReplicaSets under the Deployment, each with the
    // most owners the walk keeps, of the longest names.
    let mut pages = Vec::new();
    for p in 0..MAX_PAGES {
        let items: Vec<String> = (0..PAGE_SIZE)
            .map(|i| replica_set(1000 + (p * PAGE_SIZE + i) as u64, 1, 7, ""))
            .collect();
        let next = (p + 1 < MAX_PAGES).then_some(p + 1);
        pages.push(page(&items, next, 0));
    }
    let long_list = client(Server {
        gets: HashMap::from([(deployment_path.clone(), deployment())]),
        pages,
    });

    for (shape, _, client) in &gets {
        let reading = within(
            &runtime,
            &format!("get, env of {shape}"),
            GET_BOUND,
            client,
            &incident(Detection::D001),
        );
        assert_eq!(reading.observations.pod, Read::Failed, "{shape}");
    }
    within(
        &runtime,
        "get, an escaped annotation",
        GET_BOUND,
        &escaped,
        &incident(Detection::D001),
    );

    let reading = within(
        &runtime,
        "list, two templates near the budget",
        INCIDENT_BOUND,
        &near_list,
        &incident(Detection::D014),
    );
    assert!(matches!(&reading.observations.replica_sets, Listed::Items(items) if items.len() == 2));
    assert_eq!(reading.observations.template_diffs.len(), 1);

    let reading = within(
        &runtime,
        "list, an item past the budget",
        INCIDENT_BOUND,
        &past_list,
        &incident(Detection::D014),
    );
    assert_eq!(reading.observations.replica_sets, Listed::Failed);

    let reading = within(
        &runtime,
        "list, the most ReplicaSets with the most owners",
        INCIDENT_BOUND,
        &long_list,
        &incident(Detection::D014),
    );
    assert!(
        matches!(&reading.observations.replica_sets, Listed::Items(items) if items.len() == MAX_PAGES * PAGE_SIZE)
    );

    // The control, last: the same bodies parsed whole as a plain value take more than a `get`
    // may, so the scenarios above measure the budget and not a shape that happens to be small.
    for (shape, body, _) in &gets {
        let before = HEAP.allocated();
        let value: Value = serde_json::from_slice(body).unwrap();
        let taken = HEAP.allocated() - before;
        drop(value);
        eprintln!(
            "control, env of {shape}: a plain value takes {} MiB",
            taken / MIB
        );
        assert!(taken > GET_BOUND, "{shape}: {taken}");
    }
}
