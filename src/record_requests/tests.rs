//! The four requests against a fake API server: a `tower::service_fn` behind
//! `Client::new(service, "default")`, as the live reads' and the election's tests build theirs, so
//! no socket is opened. tokio's clock is paused, so every timeout is exact. Every request a test
//! sends is checked against the rules of 0006 point 11 and 0008 point 7 when its fake is dropped.

use std::collections::{BTreeSet, VecDeque};
use std::future::poll_fn;
use std::io;
use std::pin::Pin;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::task::{Context, Poll};

use bytes::Bytes;
use http_body::{Body as _, Frame, SizeHint};
use serde_json::json;
use tokio::time::Instant;

use super::*;
use crate::decision::{
    Detection, Incident, IncidentObject, Listed, Missing, ObjectKind, ObjectName, Observations,
    Read, Uid,
};
use crate::remediation::{
    ApiVersion, Fingerprint, IncidentName, Kind, MAX_LISTED, RecordContext, RetentionDays,
    SWEEP_BATCH, Target, Time, sweep_by_age,
};

const SHOP: &str = "shop";
const CART: &str = "cart";
const TOOLS: &str = "tools";

/// 2026-11-24T00:00:00Z.
const T0: u64 = 1_795_478_400;

const DAY: u64 = 86_400;

const CLAIM: Uid = Uid::from_bytes([30; 16]);

const INCIDENT: Uid = Uid::from_bytes([50; 16]);

/// The Incident's fingerprint.
const FP: u64 = 0xab;

const CLUSTER_LIST: &str = "/apis/kurita.fedeam.com/v1alpha1/remediations";

fn at(seconds: u64) -> Time {
    Time::from_unix(seconds).expect("a time before the year 10000")
}

fn ns(text: &str) -> Namespace {
    Namespace::new(text).expect("a valid namespace")
}

fn name(text: &str) -> ObjectName {
    ObjectName::new(text).expect("a valid object name")
}

fn namespaced_list(namespace: &str) -> String {
    format!("/apis/kurita.fedeam.com/v1alpha1/namespaces/{namespace}/remediations")
}

// ---------------------------------------------------------------------------------------------
// The fake API server.

/// A response body: chunks, one that never ends, one that claims a size, one that must never be
/// read, or one that breaks off, as a reset connection does.
#[derive(Clone)]
enum FakeBody {
    Chunks(VecDeque<Bytes>),
    Stall,
    Claims(u64),
    Poison,
    Broken,
}

impl http_body::Body for FakeBody {
    type Data = Bytes;
    type Error = io::Error;

    fn poll_frame(
        self: Pin<&mut Self>,
        _: &mut Context<'_>,
    ) -> Poll<Option<Result<Frame<Bytes>, io::Error>>> {
        match self.get_mut() {
            FakeBody::Chunks(chunks) => Poll::Ready(chunks.pop_front().map(|c| Ok(Frame::data(c)))),
            FakeBody::Stall => Poll::Pending,
            FakeBody::Claims(_) => panic!("a body larger than the cap was read"),
            FakeBody::Poison => panic!("a body that is not to be read was read"),
            FakeBody::Broken => Poll::Ready(Some(Err(io::ErrorKind::ConnectionReset.into()))),
        }
    }

    fn size_hint(&self) -> SizeHint {
        match self {
            FakeBody::Claims(size) => SizeHint::with_exact(*size),
            _ => SizeHint::default(),
        }
    }
}

#[derive(Clone)]
enum Reply {
    Body(u16, FakeBody),
    /// No answer, ever.
    Never,
    /// The connection is reset before an answer.
    Reset,
}

fn chunks(status: u16, parts: &[&[u8]]) -> Reply {
    Reply::Body(
        status,
        FakeBody::Chunks(parts.iter().map(|p| Bytes::copy_from_slice(p)).collect()),
    )
}

fn json_reply(status: u16, value: &Value) -> Reply {
    chunks(status, &[&serde_json::to_vec(value).unwrap()])
}

/// One request as the fake saw it.
#[derive(Clone, Debug, PartialEq)]
struct Seen {
    line: String,
    headers: Vec<(String, String)>,
    body: Vec<u8>,
}

/// What happened, in order: a request reaching the server, or an item reaching the caller.
#[derive(Clone, Debug, PartialEq)]
enum Step {
    Request(usize),
    Item(String),
}

struct Fake {
    client: RecordClient,
    seen: Arc<Mutex<Vec<Seen>>>,
    trace: Arc<Mutex<Vec<Step>>>,
}

impl Fake {
    fn seen(&self) -> Vec<Seen> {
        self.seen.lock().unwrap().clone()
    }

    fn lines(&self) -> Vec<String> {
        self.seen().into_iter().map(|seen| seen.line).collect()
    }

    /// An `also` that writes each item's name to the trace.
    fn tracer(&self) -> impl FnMut(&Value) + use<> {
        let trace = Arc::clone(&self.trace);
        move |item: &Value| {
            let name = item["metadata"]["name"].as_str().unwrap_or("").to_owned();
            trace.lock().unwrap().push(Step::Item(name));
        }
    }
}

impl Drop for Fake {
    /// Every request a test sent is checked against the rules. Not while the test is already
    /// failing, where a second panic would abort the test binary.
    fn drop(&mut self) {
        if !std::thread::panicking() {
            for seen in self.seen.lock().unwrap().iter() {
                assert!(RULES.contains(&rule(&seen.line)), "{}", seen.line);
            }
        }
    }
}

async fn collect(mut body: kube::client::Body) -> Vec<u8> {
    let mut out = Vec::new();
    while let Some(frame) = poll_fn(|cx| Pin::new(&mut body).poll_frame(cx)).await {
        if let Ok(data) = frame.unwrap().into_data() {
            out.extend_from_slice(&data);
        }
    }
    out
}

/// A fake API server: `reply(n)` answers its `n`-th request.
fn fake(reply: impl Fn(usize) -> Reply + Send + Sync + 'static) -> Fake {
    let seen = Arc::new(Mutex::new(Vec::new()));
    let trace = Arc::new(Mutex::new(Vec::new()));
    let (log, steps) = (Arc::clone(&seen), Arc::clone(&trace));
    let reply = Arc::new(reply);
    let count = Arc::new(AtomicUsize::new(0));
    let service = tower::service_fn(move |request: http::Request<kube::client::Body>| {
        let (log, steps, reply) = (Arc::clone(&log), Arc::clone(&steps), Arc::clone(&reply));
        let n = count.fetch_add(1, Ordering::SeqCst);
        async move {
            let line = match request.uri().query() {
                Some(query) => format!("{} {}?{query}", request.method(), request.uri().path()),
                None => format!("{} {}", request.method(), request.uri().path()),
            };
            let headers = request
                .headers()
                .iter()
                .map(|(k, v)| (k.as_str().to_owned(), v.to_str().unwrap().to_owned()))
                .collect();
            let body = collect(request.into_body()).await;
            log.lock().unwrap().push(Seen {
                line,
                headers,
                body,
            });
            steps.lock().unwrap().push(Step::Request(n));
            match reply(n) {
                Reply::Body(status, body) => {
                    Ok(http::Response::builder().status(status).body(body).unwrap())
                }
                Reply::Never => std::future::pending().await,
                Reply::Reset => Err(io::Error::from(io::ErrorKind::ConnectionReset)),
            }
        }
    });
    Fake {
        client: RecordClient::from_client(Client::new(service, "default")),
        seen,
        trace,
    }
}

/// A fake that answers one request with `reply`, and fails the test on a second.
fn once(reply: Reply) -> Fake {
    let reply = Mutex::new(Some(reply));
    fake(move |_| reply.lock().unwrap().take().expect("a request sent twice"))
}

// ---------------------------------------------------------------------------------------------
// The rules.

/// The rules of 0006 point 11 (`""`, `events`: `create`) and 0008 point 7 (`kurita.fedeam.com`,
/// `remediations`: `create`, `list`, `delete`) for these two resources, as (group, resource,
/// verb). 0008 point 7 never grants `get`, `update`, `patch` or `deletecollection` on
/// `remediations`, nor `remediations/status`; no rule allows reading an Event.
const RULES: [(&str, &str, &str); 4] = [
    ("", "events", "create"),
    ("kurita.fedeam.com", "remediations", "create"),
    ("kurita.fedeam.com", "remediations", "list"),
    ("kurita.fedeam.com", "remediations", "delete"),
];

/// The rule a request line needs, as the API server's authorizer reads it: the group from the
/// path, the resource (with its subresource), and the verb from the method, `list` or `watch` for
/// a `GET` of a collection and `deletecollection` for its `DELETE`. Each namespace and name is
/// checked to be a valid one, and the query to be one the rules allow.
fn rule(line: &str) -> (&'static str, &'static str, &'static str) {
    let (method, rest) = line.split_once(' ').unwrap();
    let (path, query) = rest.split_once('?').unwrap_or((rest, ""));
    let (group, rest) = if let Some(rest) = path.strip_prefix("/api/v1/") {
        ("", rest)
    } else if let Some(rest) = path.strip_prefix("/apis/kurita.fedeam.com/v1alpha1/") {
        ("kurita.fedeam.com", rest)
    } else {
        panic!("another group or version: {line}");
    };
    let rest = match rest.strip_prefix("namespaces/") {
        Some(rest) => {
            let (namespace, rest) = rest.split_once('/').expect("a resource");
            assert!(Namespace::new(namespace).is_some(), "{line}");
            rest
        }
        None => rest,
    };
    let mut parts = rest.split('/');
    let resource = match parts.next().unwrap() {
        "events" => "events",
        "remediations" => "remediations",
        other => panic!("another resource {other}: {line}"),
    };
    let object = parts.next();
    assert_eq!(parts.next(), None, "a subresource: {line}");
    if let Some(object) = object {
        assert!(ObjectName::new(object).is_some(), "{line}");
    }
    let pairs: Vec<&str> = query.split('&').filter(|pair| !pair.is_empty()).collect();
    let verb = match (method, object) {
        ("GET", None) => {
            assert!(
                !pairs.iter().any(|pair| pair.starts_with("watch")),
                "{line}"
            );
            assert!(pairs.contains(&"limit=5"), "{line}");
            for pair in &pairs {
                assert!(
                    *pair == "limit=5" || pair.starts_with("continue="),
                    "{line}"
                );
            }
            "list"
        }
        ("POST", None) => {
            assert_eq!(pairs, ["fieldValidation=Strict"], "{line}");
            "create"
        }
        ("DELETE", Some(_)) => {
            assert_eq!(pairs, [""; 0], "{line}");
            "delete"
        }
        _ => panic!("a verb no rule allows: {line}"),
    };
    (group, resource, verb)
}

// ---------------------------------------------------------------------------------------------
// Records.

/// A listed Remediation as the API server returns it, with fields the ledger does not read.
fn item(namespace: &str, n: u64, created: Time) -> Value {
    json!({
        "apiVersion": API_VERSION,
        "kind": KIND,
        "metadata": {
            "name": format!("kurita.{n:016x}.{}", created.unix()),
            "namespace": namespace,
            "uid": Uid::from_bytes(uid_bytes(namespace, n)).to_string(),
            "resourceVersion": format!("{}", 1000 + n),
            "creationTimestamp": created.to_string(),
            "generation": 1,
            "managedFields": [{"manager": "kurita", "operation": "Update"}],
        },
        "spec": {
            "incident": {
                "name": format!("kausa.{n:016x}.{T0}"),
                "fingerprint": format!("{n:016x}"),
            },
            "action": "inspect",
            "reason": "checked",
        },
    })
}

fn uid_bytes(namespace: &str, n: u64) -> [u8; 16] {
    let mut bytes = [0u8; 16];
    bytes[..8].copy_from_slice(&n.to_be_bytes());
    bytes[8] = namespace.len() as u8;
    bytes
}

/// What [`item`] leaves for the ledger.
fn projected(item: &Value) -> Value {
    json!({
        "metadata": {
            "name": item["metadata"]["name"],
            "namespace": item["metadata"]["namespace"],
            "uid": item["metadata"]["uid"],
            "resourceVersion": item["metadata"]["resourceVersion"],
            "creationTimestamp": item["metadata"]["creationTimestamp"],
        },
        "spec": {
            "incident": {"fingerprint": item["spec"]["incident"]["fingerprint"]},
            "action": item["spec"]["action"],
        },
    })
}

/// One page of a list, with the next token.
fn page(items: &[Value], token: Option<&str>) -> Vec<u8> {
    serde_json::to_vec(&json!({
        "apiVersion": API_VERSION,
        "kind": "RemediationList",
        "metadata": {"resourceVersion": "4242", "continue": token.unwrap_or("")},
        "items": items,
    }))
    .unwrap()
}

/// `count` records in `namespace`, a day old at `now`.
fn records(namespace: &str, first: u64, count: u64, now: Time) -> Vec<Value> {
    (first..first + count)
        .map(|n| item(namespace, n, at(now.unix() - DAY)))
        .collect()
}

/// The pages of `items`, [`PAGE_LIMIT`] at a time, with tokens `{tag}{n}`.
fn pages(items: &[Value], tag: &str) -> Vec<Vec<u8>> {
    let count = items.len().div_ceil(PAGE_LIMIT).max(1);
    (0..count)
        .map(|n| {
            let end = ((n + 1) * PAGE_LIMIT).min(items.len());
            let token = (n + 1 < count).then(|| format!("{tag}{}", n + 1));
            page(&items[(n * PAGE_LIMIT).min(end)..end], token.as_deref())
        })
        .collect()
}

/// A fake serving `pages` in order, and failing the test past their end.
fn serving(pages: Vec<Vec<u8>>) -> Fake {
    fake(move |n| chunks(200, &[pages.get(n).expect("a request past the last page")]))
}

/// The list's result the ledger gives over `items` read whole.
fn whole(items: &[Value], now: Time) -> Result<Ledger, Unledgered> {
    let mut reader = ListReader::new(now);
    for item in items {
        reader.read(item);
    }
    reader.complete()
}

fn complete(end: ListEnd) -> Result<Ledger, Unledgered> {
    match end {
        ListEnd::Complete(result) => result,
        ListEnd::Incomplete(why) => panic!("incomplete: {why:?}"),
    }
}

fn is_incomplete(end: &ListEnd) -> bool {
    matches!(end, ListEnd::Incomplete(NoLedger::Incomplete))
}

/// The Incident, live reads and context of one record: a claim of `shop` stuck pending (`D012`),
/// with every live read failed, which the decision core turns into a record of its own.
struct Decided {
    incident: Incident,
    live: Observations,
    context: RecordContext,
}

impl Decided {
    fn new() -> Decided {
        Decided {
            incident: Incident {
                detection: Detection::D012,
                namespace: ns(SHOP),
                object: IncidentObject {
                    kind: ObjectKind::PersistentVolumeClaim,
                    uid: Some(CLAIM),
                },
                sample: None,
                deployment: None,
                regarding: None,
                missing: Missing {
                    owner_lookup_failed: false,
                    revision_lookup_failed: false,
                },
            },
            live: Observations {
                pod: Read::Failed,
                deployment: Read::Failed,
                replica_sets: Listed::Failed,
                replica_set: Read::Failed,
                pods: Listed::Failed,
                template_diffs: Vec::new(),
                job: Read::Failed,
                claim: Read::Failed,
                autoscaler: Read::Failed,
            },
            context: RecordContext::new(
                IncidentName::parse(&format!("kausa.{FP:016x}.{T0}")).unwrap(),
                INCIDENT,
                Fingerprint::from_u64(FP),
                ns(SHOP),
                Target {
                    api_version: ApiVersion::parse("v1").unwrap(),
                    kind: Kind::parse("PersistentVolumeClaim").unwrap(),
                    name: name("data"),
                    uid: Some(CLAIM),
                },
                at(T0 + 60),
            )
            .unwrap(),
        }
    }

    /// The create, through an empty ledger.
    fn create<'a>(&'a self, ledger: &'a mut Ledger) -> Create<'a> {
        ledger
            .reserve(&self.context, at(T0), at(T0 + 60))
            .expect("a slot")
            .decide(&self.incident, &self.live, None)
            .expect("a record")
    }
}

fn empty_ledger() -> Ledger {
    ListReader::new(at(T0 + 60)).complete().expect("a ledger")
}

/// The object the API server returns for a create of `body`, with fields the ledger does not
/// read.
fn created(body: &Value) -> Value {
    let mut object = body.clone();
    object["metadata"]["creationTimestamp"] = json!("2026-11-24T00:01:01Z");
    object["metadata"]["uid"] = json!(Uid::from_bytes([77; 16]).to_string());
    object["metadata"]["resourceVersion"] = json!("777");
    object["metadata"]["generation"] = json!(1);
    object["metadata"]["managedFields"] = json!([{"manager": "kurita"}]);
    object
}

/// A create sent to a fake that answers `reply`: the answer and what the fake saw.
async fn create_with(reply: Reply) -> (CreateAnswer, Vec<Seen>) {
    let f = once(reply);
    let decided = Decided::new();
    let mut ledger = empty_ledger();
    let create = decided.create(&mut ledger);
    let answer = f.client.create(&create).await;
    (answer, f.seen())
}

fn deletion() -> Deletion {
    Deletion {
        namespace: ns(SHOP),
        name: name("kurita.00000000000000ab.1795478460"),
        uid: Uid::from_bytes([77; 16]),
        resource_version: crate::remediation::ResourceVersion::new("777").unwrap(),
    }
}

fn event() -> Value {
    json!({
        "apiVersion": "v1",
        "kind": "Event",
        "metadata": {"name": "kurita.00000000000000ab.1795478460", "namespace": SHOP},
        "reason": "Proposed",
    })
}

/// A Status as the API server writes it for `reason`.
fn status(reason: &str) -> Vec<u8> {
    serde_json::to_vec(&json!({
        "kind": "Status",
        "apiVersion": "v1",
        "metadata": {},
        "status": "Failure",
        "message": "remediations.kurita.fedeam.com \"kurita.00000000000000ab.1795478460\" exists",
        "reason": reason,
        "details": {"name": "x", "group": "kurita.fedeam.com", "kind": "remediations"},
        "code": 409,
    }))
    .unwrap()
}

/// `409` answers that are `AlreadyExists`, and those that are not.
fn conflicts() -> (Vec<Reply>, Vec<(&'static str, Reply)>) {
    let mut padded = status("AlreadyExists");
    padded.resize(MAX_STATUS_BYTES, b' ');
    let mut over = status("AlreadyExists");
    over.resize(MAX_STATUS_BYTES + 1, b' ');
    let already = vec![
        chunks(409, &[&status("AlreadyExists")]),
        chunks(409, &[br#"{"reason":"Conflict","reason":"AlreadyExists"}"#]),
        chunks(409, &[br#"{"rea\u0073on":"AlreadyExists"}"#]),
        chunks(409, &[&padded[..10], &padded[10..]]),
    ];
    let not = vec![
        ("Conflict", chunks(409, &[&status("Conflict")])),
        ("no body", chunks(409, &[])),
        ("over the cap", chunks(409, &[&over])),
        (
            "claimed over the cap",
            Reply::Body(409, FakeBody::Claims(MAX_STATUS_BYTES as u64 + 1)),
        ),
        (
            "last reason wins",
            chunks(409, &[br#"{"reason":"AlreadyExists","reason":"Conflict"}"#]),
        ),
        ("a space", chunks(409, &[br#"{"reason":"AlreadyExists "}"#])),
        ("case", chunks(409, &[br#"{"reason":"alreadyexists"}"#])),
        (
            "an array",
            chunks(409, &[br#"{"reason":["AlreadyExists"]}"#]),
        ),
        ("null", chunks(409, &[br#"{"reason":null}"#])),
        (
            "nested",
            chunks(409, &[br#"{"details":{"reason":"AlreadyExists"}}"#]),
        ),
        (
            "in the message",
            chunks(409, &[br#"{"message":"AlreadyExists"}"#]),
        ),
        (
            "trailing",
            chunks(409, &[br#"{"reason":"AlreadyExists"} {}"#]),
        ),
        ("cut", chunks(409, &[br#"{"reason":"AlreadyExists""#])),
        ("a string", chunks(409, &[br#""AlreadyExists""#])),
        (
            "not UTF-8",
            chunks(409, &[b"{\"reason\":\"AlreadyExists\xff\"}"]),
        ),
        ("no answer to its body", Reply::Body(409, FakeBody::Stall)),
        ("broken", Reply::Body(409, FakeBody::Broken)),
    ];
    (already, not)
}

/// The statuses no request reads the body of, besides those a test maps itself.
const OTHERS: [u16; 9] = [200, 202, 401, 403, 404, 410, 422, 429, 500];

// ---------------------------------------------------------------------------------------------
// The list.

#[tokio::test(start_paused = true)]
async fn a_cluster_list_asks_for_pages_with_limit_and_continue_and_feeds_them_in_order() {
    let now = at(T0 + DAY);
    let items = [records(SHOP, 1, 6, now), records(CART, 7, 6, now)].concat();
    let f = serving(pages(&items, "t"));
    let mut seen_items = Vec::new();
    let end = f
        .client
        .list(&Namespaces::All, ListReader::new(now), |item| {
            seen_items.push(item.clone())
        })
        .await;
    assert_eq!(
        format!("{:?}", complete(end)),
        format!("{:?}", whole(&items, now))
    );
    assert_eq!(seen_items, items.iter().map(projected).collect::<Vec<_>>());
    let request = |query: &str| Seen {
        line: format!("GET {CLUSTER_LIST}?&limit=5{query}"),
        headers: Vec::new(),
        body: Vec::new(),
    };
    assert_eq!(
        f.seen(),
        [
            request(""),
            request("&continue=t1"),
            request("&continue=t2")
        ]
    );
}

#[tokio::test(start_paused = true)]
async fn a_namespaced_list_reads_each_namespace_into_the_same_reader() {
    let now = at(T0 + DAY);
    let shop = records(SHOP, 1, 7, now);
    let cart = records(CART, 20, 3, now);
    let served = [pages(&shop, "s"), pages(&cart, "c")].concat();
    let f = serving(served);
    let scope = Namespaces::Listed(vec![ns(SHOP), ns(CART)]);
    let end = f.client.list(&scope, ListReader::new(now), |_| {}).await;
    let all = [shop, cart].concat();
    let ledger = complete(end).expect("a ledger");
    assert_eq!(ledger.count(), 10);
    assert_eq!(
        format!("{ledger:?}"),
        format!("{:?}", whole(&all, now).unwrap())
    );
    assert_eq!(
        f.lines(),
        [
            format!("GET {}?&limit=5", namespaced_list(SHOP)),
            format!("GET {}?&limit=5&continue=s1", namespaced_list(SHOP)),
            format!("GET {}?&limit=5", namespaced_list(CART)),
        ]
    );
}

#[tokio::test(start_paused = true)]
async fn an_empty_list_gives_an_empty_ledger() {
    let now = at(T0);
    for items in [json!([]), json!(null)] {
        let body = serde_json::to_vec(&json!({
            "apiVersion": API_VERSION,
            "kind": "RemediationList",
            "metadata": {"resourceVersion": "1"},
            "items": items,
        }))
        .unwrap();
        let f = once(chunks(200, &[&body]));
        let end = f
            .client
            .list(&Namespaces::All, ListReader::new(now), |_| {})
            .await;
        assert_eq!(complete(end).expect("a ledger").count(), 0);
    }
}

/// Answers to the second page that end the list incomplete, each with the items of that page
/// handed on before it failed: an item is handed on as soon as it is read, and a failure after it
/// (trailing bytes, a sixth item, a bad token after `items`) comes later.
fn failed_pages() -> Vec<(String, Reply, usize)> {
    let now = at(T0 + DAY);
    let one = || page(&records(SHOP, 9, 1, now), None);
    let mut failed: Vec<(String, Reply, usize)> = vec![
        (
            "a refused continue".into(),
            chunks(410, &[&status("Expired")]),
            0,
        ),
        (
            "over the cap".into(),
            Reply::Body(200, FakeBody::Claims(MAX_PAGE_BYTES as u64 + 1)),
            0,
        ),
        ("not JSON".into(), chunks(200, &[b"<html>"]), 0),
        ("cut".into(), chunks(200, &[&one()[..40]]), 0),
        ("trailing".into(), chunks(200, &[&one(), b"{}"]), 1),
        (
            "another kind".into(),
            json_reply(
                200,
                &json!({"apiVersion": API_VERSION, "kind": "IncidentList"}),
            ),
            0,
        ),
        (
            "another version".into(),
            json_reply(
                200,
                &json!({"apiVersion": "kurita.fedeam.com/v1", "kind": "RemediationList"}),
            ),
            0,
        ),
        (
            "no kind".into(),
            json_reply(200, &json!({"apiVersion": API_VERSION})),
            0,
        ),
        (
            "items twice".into(),
            chunks(
                200,
                &[format!(
                    concat!(
                        r#"{{"apiVersion":"{}","kind":"RemediationList","#,
                        r#""items":[],"items":[]}}"#
                    ),
                    API_VERSION
                )
                .as_bytes()],
            ),
            0,
        ),
        (
            "more items than asked".into(),
            chunks(
                200,
                &[&page(&records(SHOP, 9, PAGE_LIMIT as u64 + 1, now), None)],
            ),
            PAGE_LIMIT,
        ),
        (
            "an item that is not an object".into(),
            json_reply(
                200,
                &json!({"apiVersion": API_VERSION, "kind": "RemediationList", "items": [1]}),
            ),
            0,
        ),
        (
            "a token outside its alphabet".into(),
            chunks(200, &[&page(&records(SHOP, 9, 1, now), Some("a b"))]),
            1,
        ),
        ("no answer".into(), Reply::Never, 0),
        (
            "a body that never ends".into(),
            Reply::Body(200, FakeBody::Stall),
            0,
        ),
        ("a reset".into(), Reply::Reset, 0),
        (
            "a body broken off".into(),
            Reply::Body(200, FakeBody::Broken),
            0,
        ),
    ];
    let mut half = one();
    half.resize(MAX_PAGE_BYTES / 2 + 1, b' ');
    failed.push((
        "over the cap in chunks".into(),
        chunks(200, &[&half, &half]),
        0,
    ));
    for status in [201, 202, 401, 403, 404, 422, 429, 500, 503] {
        failed.push((
            format!("{status}"),
            Reply::Body(status, FakeBody::Poison),
            0,
        ));
    }
    failed
}

#[tokio::test(start_paused = true)]
async fn a_page_that_fails_ends_the_list_incomplete_with_no_further_request() {
    let now = at(T0 + DAY);
    let first = records(SHOP, 1, 5, now);
    for (case, reply, read) in failed_pages() {
        let page_one = page(&first, Some("t1"));
        let reply = Mutex::new(Some(reply));
        let f = fake(move |n| match n {
            0 => chunks(200, &[&page_one]),
            1 => reply.lock().unwrap().take().unwrap(),
            _ => panic!("a request after a failed page"),
        });
        let mut handed = 0;
        let start = Instant::now();
        let end = f
            .client
            .list(&Namespaces::All, ListReader::new(now), |_| handed += 1)
            .await;
        assert!(is_incomplete(&end), "{case}: {end:?}");
        assert_eq!(f.seen().len(), 2, "{case}");
        assert_eq!(handed, 5 + read, "{case}");
        let waited = if matches!(case.as_str(), "no answer" | "a body that never ends") {
            PAGE_TIMEOUT
        } else {
            Duration::ZERO
        };
        assert_eq!(Instant::now(), start + waited, "{case}");
    }
}

#[tokio::test(start_paused = true)]
async fn a_listed_scope_with_no_namespace_is_incomplete_with_no_request() {
    let f = fake(|_| panic!("a request for no namespace"));
    let end = f
        .client
        .list(
            &Namespaces::Listed(Vec::new()),
            ListReader::new(at(T0)),
            |_| {},
        )
        .await;
    assert!(is_incomplete(&end), "{end:?}");
    assert_eq!(f.seen().len(), 0);
}

#[tokio::test(start_paused = true)]
async fn a_namespaced_list_whose_second_namespace_fails_is_incomplete() {
    let now = at(T0 + DAY);
    let shop = page(&records(SHOP, 1, 2, now), None);
    let f = fake(move |n| match n {
        0 => chunks(200, &[&shop]),
        1 => Reply::Body(403, FakeBody::Poison),
        _ => panic!("a request after a failed page"),
    });
    let scope = Namespaces::Listed(vec![ns(SHOP), ns(CART), ns(TOOLS)]);
    let end = f.client.list(&scope, ListReader::new(now), |_| {}).await;
    assert!(is_incomplete(&end), "{end:?}");
    assert_eq!(
        f.lines(),
        [
            format!("GET {}?&limit=5", namespaced_list(SHOP)),
            format!("GET {}?&limit=5", namespaced_list(CART)),
        ]
    );
}

#[tokio::test(start_paused = true)]
async fn an_item_of_another_namespace_ends_a_namespaced_list_incomplete() {
    let now = at(T0 + DAY);
    let mut items = records(SHOP, 1, 2, now);
    items.push(item(CART, 3, at(now.unix() - DAY)));
    let f = once(chunks(200, &[&page(&items, None)]));
    let scope = Namespaces::Listed(vec![ns(SHOP)]);
    let end = f.client.list(&scope, ListReader::new(now), |_| {}).await;
    assert!(is_incomplete(&end), "{end:?}");
    // In the cluster scope the same page is a list across namespaces.
    let f = once(chunks(200, &[&page(&items, None)]));
    let end = f
        .client
        .list(&Namespaces::All, ListReader::new(now), |_| {})
        .await;
    assert_eq!(complete(end).expect("a ledger").count(), 3);
}

#[tokio::test(start_paused = true)]
async fn an_item_with_no_namespace_ends_a_namespaced_list_incomplete() {
    let now = at(T0 + DAY);
    let mut items = records(SHOP, 1, 2, now);
    let mut bare = item(SHOP, 3, at(now.unix() - DAY));
    bare["metadata"]
        .as_object_mut()
        .unwrap()
        .remove("namespace");
    items.push(bare);
    let f = once(chunks(200, &[&page(&items, None)]));
    let scope = Namespaces::Listed(vec![ns(SHOP)]);
    let end = f.client.list(&scope, ListReader::new(now), |_| {}).await;
    assert!(is_incomplete(&end), "{end:?}");
}

#[tokio::test(start_paused = true)]
async fn the_page_bound_ends_the_list_incomplete_with_no_further_request() {
    // A server that always has more: the list stops at the bound, in either scope.
    for (scope, last) in [
        (Namespaces::All, None),
        // The first namespace ends after three pages; the second never ends.
        (Namespaces::Listed(vec![ns(SHOP), ns(CART)]), Some(2)),
    ] {
        let f = fake(move |n| {
            let token = (Some(n) != last).then(|| format!("p{n}"));
            chunks(200, &[&page(&[], token.as_deref())])
        });
        let end = f.client.list(&scope, ListReader::new(at(T0)), |_| {}).await;
        assert!(is_incomplete(&end), "{end:?}");
        let lines = f.lines();
        assert_eq!(lines.len(), MAX_LIST_PAGES);
        assert_eq!(
            BTreeSet::from_iter(&lines).len(),
            lines.len(),
            "nothing sent twice"
        );
    }
    assert_eq!(MAX_LIST_PAGES, 4_032);
}

#[tokio::test(start_paused = true)]
async fn a_list_of_exactly_the_page_bound_is_complete() {
    let f = fake(|n| {
        let token = (n + 1 < MAX_LIST_PAGES).then(|| format!("p{n}"));
        chunks(200, &[&page(&[], token.as_deref())])
    });
    let end = f
        .client
        .list(&Namespaces::All, ListReader::new(at(T0)), |_| {})
        .await;
    assert_eq!(complete(end).expect("a ledger").count(), 0);
    assert_eq!(f.seen().len(), MAX_LIST_PAGES);
}

#[tokio::test(start_paused = true)]
async fn a_list_of_exactly_the_record_bound_is_complete() {
    let now = at(T0 + DAY);
    let half = MAX_LIST_RECORDS as u64 / 2;
    let (shop, cart) = (
        records(SHOP, 1, half, now),
        records(CART, half + 1, half, now),
    );
    let all = [shop.clone(), cart.clone()].concat();
    for (scope, served) in [
        (Namespaces::All, pages(&all, "t")),
        (
            Namespaces::Listed(vec![ns(SHOP), ns(CART)]),
            [pages(&shop, "s"), pages(&cart, "c")].concat(),
        ),
    ] {
        let f = serving(served);
        let mut handed = 0;
        let end = f
            .client
            .list(&scope, ListReader::new(now), |_| handed += 1)
            .await;
        assert_eq!(handed, MAX_LIST_RECORDS);
        assert_eq!(complete(end).unwrap_err(), whole(&all, now).unwrap_err());
        assert_eq!(f.seen().len(), MAX_LIST_RECORDS / PAGE_LIMIT);
    }
}

#[tokio::test(start_paused = true)]
async fn a_list_past_the_record_bound_is_incomplete_with_no_further_request() {
    let now = at(T0 + DAY);
    let bound = MAX_LIST_RECORDS as u64;
    // The cluster scope: one record past the bound in the last page, or a server with more.
    for extra in [1, 10] {
        let f = serving(pages(&records(SHOP, 1, bound + extra, now), "t"));
        let mut handed = 0;
        let end = f
            .client
            .list(&Namespaces::All, ListReader::new(now), |_| handed += 1)
            .await;
        assert!(is_incomplete(&end), "{extra}: {end:?}");
        // The full pages, then the page that passed the bound, read whole; nothing after it.
        assert_eq!(f.seen().len(), MAX_LIST_RECORDS / PAGE_LIMIT + 1, "{extra}");
        assert_eq!(handed, MAX_LIST_RECORDS + (extra as usize).min(PAGE_LIMIT));
    }
    // The listed scope: the bound counts across namespaces, and the third is never asked for.
    let half = bound / 2;
    let shop = records(SHOP, 1, half, now);
    let cart = records(CART, half + 1, half + 1, now);
    let f = serving([pages(&shop, "s"), pages(&cart, "c")].concat());
    let scope = Namespaces::Listed(vec![ns(SHOP), ns(CART), ns(TOOLS)]);
    let mut handed = 0;
    let end = f
        .client
        .list(&scope, ListReader::new(now), |_| handed += 1)
        .await;
    assert!(is_incomplete(&end), "{end:?}");
    assert_eq!(handed, MAX_LIST_RECORDS + 1);
    let lines = f.lines();
    assert_eq!(lines.len(), MAX_LIST_RECORDS / PAGE_LIMIT + 1);
    assert!(!lines.iter().any(|line| line.contains(TOOLS)));
}

#[tokio::test(start_paused = true)]
async fn a_list_longer_than_the_ledger_reads_is_read_to_its_end_page_by_page() {
    let now = at(T0 + 2 * DAY);
    let items = records(SHOP, 1, MAX_LISTED as u64 + 5, now);
    let served = pages(&items, "t");
    assert_eq!(served.len(), 401);
    let f = serving(served);
    let mut kept = Vec::new();
    let mut trace = f.tracer();
    let end = f
        .client
        .list(&Namespaces::All, ListReader::new(now), |item| {
            trace(item);
            // Page by page, stopping at 2,000 in all, as `sweep_by_age`'s documentation says.
            if kept.len() < MAX_LISTED {
                kept.extend(sweep_by_age([item], RetentionDays::new(1).unwrap(), now));
            }
        })
        .await;
    // The ledger's answer over the whole list: too long, and the oldest to sweep.
    let result = complete(end);
    assert_eq!(
        result.as_ref().err().map(|u| u.why),
        Some(NoLedger::TooLong)
    );
    assert_eq!(
        result.as_ref().err().map(|u| u.sweep.len()),
        Some(SWEEP_BATCH)
    );
    assert_eq!(result.unwrap_err(), whole(&items, now).unwrap_err());
    // The sweep by age, page by page, selects what it selects over the whole list.
    assert_eq!(
        kept,
        sweep_by_age(&items, RetentionDays::new(1).unwrap(), now)
    );
    // One request per page, each sent once and only after the page before was handed over.
    let lines = f.lines();
    assert_eq!(lines.len(), 401);
    assert_eq!(lines[0], format!("GET {CLUSTER_LIST}?&limit=5"));
    for (n, line) in lines.iter().enumerate().skip(1) {
        assert_eq!(*line, format!("GET {CLUSTER_LIST}?&limit=5&continue=t{n}"));
    }
    let mut expected = Vec::new();
    for (n, chunk) in items.chunks(PAGE_LIMIT).enumerate() {
        expected.push(Step::Request(n));
        for item in chunk {
            let name = item["metadata"]["name"].as_str().unwrap().to_owned();
            expected.push(Step::Item(name));
        }
    }
    assert_eq!(*f.trace.lock().unwrap(), expected);
}

#[test]
fn the_projection_gives_the_ledger_what_the_object_gives() {
    let now = at(T0 + 2 * DAY);
    let valid = serde_json::to_string(&item(SHOP, 1, at(T0))).unwrap();
    let created = at(T0).to_string();
    let uid = Uid::from_bytes([1; 16]).to_string();
    let meta = format!(
        concat!(
            r#""namespace":"shop","name":"kurita.0000000000000002.{T0}","#,
            r#""creationTimestamp":"{created}","uid":"{uid}","resourceVersion":"5""#
        ),
        T0 = T0,
        created = created,
        uid = uid
    );
    let spec = r#""action":"inspect","incident":{"fingerprint":"0000000000000002"}"#;
    let raws = [
        valid,
        format!(r#"{{"metadata":{{{meta}}},"spec":{{{spec}}}}}"#),
        // An object on the path given twice: the last one wins, whole.
        format!(r#"{{"metadata":{{{meta}}},"metadata":{{"namespace":"shop"}},"spec":{{{spec}}}}}"#),
        format!(r#"{{"metadata":{{"name":"x"}},"metadata":{{{meta}}},"spec":{{{spec}}}}}"#),
        format!(r#"{{"metadata":{{{meta}}},"spec":{{{spec}}},"spec":{{"action":"none"}}}}"#),
        format!(r#"{{"metadata":{{{meta}}},"metadata":3,"spec":{{{spec}}}}}"#),
        format!(r#"{{"metadata":{{{meta}}},"spec":[{{{spec}}}]}}"#),
        format!(r#"{{"metadata":{{{meta}}},"spec":{{"action":"inspect","incident":"x"}}}}"#),
        format!(
            concat!(
                r#"{{"metadata":{{{meta}}},"#,
                r#""spec":{{"incident":{{"fingerprint":"0000000000000002"}},"#,
                r#""incident":{{"name":"y"}},"action":"inspect"}}}}"#
            ),
            meta = meta
        ),
        // A leaf given twice, or not a string.
        format!(
            r#"{{"metadata":{{{meta},"name":"kurita.0000000000000003.{T0}"}},"spec":{{{spec}}}}}"#
        ),
        format!(r#"{{"metadata":{{{meta},"uid":5,"resourceVersion":null}},"spec":{{{spec}}}}}"#),
        // A number and a bool whose text would be valid: still nothing.
        format!(r#"{{"metadata":{{{meta},"resourceVersion":5}},"spec":{{{spec}}}}}"#),
        format!(r#"{{"metadata":{{{meta},"resourceVersion":true}},"spec":{{{spec}}}}}"#),
        format!(r#"{{"metadata":{{{meta},"creationTimestamp":{{"a":1}}}},"spec":{{{spec}}}}}"#),
        format!(r#"{{"metadata":{{{meta},"namespace":["shop"]}},"spec":{{{spec}}}}}"#),
        format!(
            r#"{{"metadata":{{{meta}}},"spec":{{"action":7,"incident":{{"fingerprint":2}}}}}}"#
        ),
        // The same names elsewhere, and keys written with escapes.
        format!(
            concat!(
                r#"{{"status":{{"metadata":{{"name":"z"}}}},"#,
                r#""spec":{{"metadata":{{"namespace":"q"}},{spec}}},"metadata":{{{meta}}}}}"#
            ),
            spec = spec,
            meta = meta
        ),
        format!(r#"{{"met\u0061data":{{{meta},"n\u0061me":"kurita.0000000000000004.{T0}"}}}}"#),
        r#"{"metadata":{"labels":{"a":"b"},"annotations":{"name":"x"}},"items":[{}]}"#.to_owned(),
        "{}".to_owned(),
    ];
    let days = RetentionDays::new(1).unwrap();
    for raw in &raws {
        let whole: Value = serde_json::from_str(raw).unwrap();
        let fields = Fields::parse(raw.as_bytes()).expect("an object");
        let part = fields.into_value();
        // The list's ledger.
        let (mut a, mut b) = (ListReader::new(now), ListReader::new(now));
        a.read(&whole);
        b.read(&part);
        assert_eq!(
            format!("{:?}", a.complete()),
            format!("{:?}", b.complete()),
            "{raw}"
        );
        // The sweep by age.
        assert_eq!(
            sweep_by_age([&whole], days, now),
            sweep_by_age([&part], days, now),
            "{raw}"
        );
        // A create's commit.
        let decided = Decided::new();
        let (mut a, mut b) = (empty_ledger(), empty_ledger());
        decided.create(&mut a).commit(CreateResult::Created(&whole));
        decided.create(&mut b).commit(CreateResult::Created(&part));
        assert_eq!(format!("{a:?}"), format!("{b:?}"), "{raw}");
    }
    // The projection keeps those paths only.
    let full = item(SHOP, 1, at(T0));
    let bytes = serde_json::to_vec(&full).unwrap();
    assert_eq!(
        Fields::parse(&bytes).unwrap().into_value(),
        projected(&full)
    );
    // And only one object.
    for raw in ["[]", "1", "\"x\"", "{} {}", "{", "null"] {
        assert_eq!(Fields::parse(raw.as_bytes()), None, "{raw}");
    }
}

// ---------------------------------------------------------------------------------------------
// The create.

#[tokio::test(start_paused = true)]
async fn the_create_posts_the_body_once_in_its_namespace_with_strict_validation() {
    let decided = Decided::new();
    let mut ledger = empty_ledger();
    let create = decided.create(&mut ledger);
    let body = create.body().clone();
    let object = created(&body);
    let f = once(json_reply(201, &object));
    let answer = f.client.create(&create).await;
    let expected = json!({
        "metadata": {
            "name": body["metadata"]["name"],
            "namespace": SHOP,
            "creationTimestamp": "2026-11-24T00:01:01Z",
            "uid": Uid::from_bytes([77; 16]).to_string(),
            "resourceVersion": "777",
        },
        "spec": {
            "action": body["spec"]["action"],
            "incident": {"fingerprint": format!("{FP:016x}")},
        },
    });
    assert_eq!(answer, CreateAnswer::Created(expected));
    assert_eq!(
        f.seen(),
        [Seen {
            line: format!("POST {}?fieldValidation=Strict", namespaced_list(SHOP)),
            headers: vec![("content-type".into(), "application/json".into())],
            body: serde_json::to_vec(&body).unwrap(),
        }]
    );
    // The answer commits as the object itself would.
    let mut whole = empty_ledger();
    decided
        .create(&mut whole)
        .commit(CreateResult::Created(&object));
    create.commit(answer.result());
    assert_eq!(format!("{ledger:?}"), format!("{whole:?}"));
}

#[tokio::test(start_paused = true)]
async fn a_create_answered_409_already_exists_is_already_exists() {
    let (already, _) = conflicts();
    for reply in already {
        let (answer, seen) = create_with(reply).await;
        assert_eq!(answer, CreateAnswer::AlreadyExists);
        assert_eq!(answer.result(), CreateResult::AlreadyExists);
        assert_eq!(seen.len(), 1);
    }
}

#[tokio::test(start_paused = true)]
async fn any_other_answer_to_a_create_is_unknown() {
    let (_, not) = conflicts();
    let mut cases: Vec<(String, Reply)> = not
        .into_iter()
        .map(|(case, reply)| (format!("409 {case}"), reply))
        .collect();
    for status in OTHERS.into_iter().chain([503]) {
        cases.push((format!("{status}"), Reply::Body(status, FakeBody::Poison)));
    }
    let mut over = serde_json::to_vec(&json!({"metadata": {}})).unwrap();
    over.resize(MAX_OBJECT_BYTES / 2 + 1, b' ');
    cases.extend([
        (
            "201 over the cap".to_owned(),
            Reply::Body(201, FakeBody::Claims(MAX_OBJECT_BYTES as u64 + 1)),
        ),
        (
            "201 over the cap in chunks".to_owned(),
            chunks(201, &[&over, &over]),
        ),
        ("201 not JSON".to_owned(), chunks(201, &[b"created"])),
        ("201 an array".to_owned(), chunks(201, &[b"[{}]"])),
        ("201 trailing".to_owned(), chunks(201, &[b"{} {}"])),
        ("201 broken".to_owned(), Reply::Body(201, FakeBody::Broken)),
        ("a reset".to_owned(), Reply::Reset),
    ]);
    for (case, reply) in cases {
        let start = Instant::now();
        let (answer, seen) = create_with(reply).await;
        assert_eq!(answer, CreateAnswer::Unknown, "{case}");
        assert_eq!(answer.result(), CreateResult::Unknown, "{case}");
        assert_eq!(seen.len(), 1, "{case}");
        let waited = if case == "409 no answer to its body" {
            WRITE_BOUND
        } else {
            Duration::ZERO
        };
        assert_eq!(Instant::now(), start + waited, "{case}");
    }
}

#[tokio::test(start_paused = true)]
async fn a_create_gives_up_at_the_write_bound() {
    for reply in [Reply::Never, Reply::Body(201, FakeBody::Stall)] {
        let start = Instant::now();
        let (answer, seen) = create_with(reply).await;
        assert_eq!(answer, CreateAnswer::Unknown);
        assert_eq!(Instant::now(), start + WRITE_BOUND);
        assert_eq!(seen.len(), 1, "no retry");
    }
}

/// The client's type keeps kube's retry layer out; this pins that the module itself resends
/// nothing either: a `504`, which that layer would resend, is one request and `Unknown`.
#[tokio::test(start_paused = true)]
async fn a_create_answered_504_is_sent_once_and_is_unknown() {
    let (answer, seen) = create_with(Reply::Body(504, FakeBody::Poison)).await;
    assert_eq!(answer, CreateAnswer::Unknown);
    assert_eq!(seen.len(), 1, "no retry");
}

#[tokio::test(start_paused = true)]
async fn the_cap_of_a_created_object_is_read_whole() {
    let decided = Decided::new();
    let mut ledger = empty_ledger();
    let create = decided.create(&mut ledger);
    let mut object = serde_json::to_vec(&created(create.body())).unwrap();
    object.resize(MAX_OBJECT_BYTES, b' ');
    let f = once(chunks(201, &[&object]));
    let answer = f.client.create(&create).await;
    assert!(matches!(answer, CreateAnswer::Created(_)), "{answer:?}");
}

// ---------------------------------------------------------------------------------------------
// The delete.

#[tokio::test(start_paused = true)]
async fn the_delete_carries_both_preconditions_and_nothing_else() {
    let f = once(Reply::Body(200, FakeBody::Poison));
    assert_eq!(f.client.delete(&deletion()).await, DeleteResult::Deleted);
    assert_eq!(
        f.seen(),
        [Seen {
            line: format!(
                "DELETE {}/kurita.00000000000000ab.1795478460?",
                namespaced_list(SHOP)
            ),
            headers: vec![("content-type".into(), "application/json".into())],
            body: format!(
                "{{\"preconditions\":{{\"resourceVersion\":\"777\",\"uid\":\"{}\"}}}}",
                Uid::from_bytes([77; 16])
            )
            .into_bytes(),
        }]
    );
}

#[tokio::test(start_paused = true)]
async fn every_answer_to_a_delete_maps_to_its_result_without_reading_a_body() {
    let mut cases = vec![
        (Reply::Body(200, FakeBody::Poison), DeleteResult::Deleted),
        (Reply::Body(202, FakeBody::Poison), DeleteResult::Deleted),
        (Reply::Body(404, FakeBody::Poison), DeleteResult::NotFound),
        (
            Reply::Body(409, FakeBody::Poison),
            DeleteResult::PreconditionFailed,
        ),
        (Reply::Reset, DeleteResult::Other(None)),
    ];
    for status in [201, 401, 403, 410, 422, 429, 500, 503] {
        cases.push((
            Reply::Body(status, FakeBody::Poison),
            DeleteResult::Other(Some(status)),
        ));
    }
    for (reply, result) in cases {
        let f = once(reply);
        let start = Instant::now();
        assert_eq!(f.client.delete(&deletion()).await, result);
        assert_eq!(Instant::now(), start);
        assert_eq!(f.seen().len(), 1);
    }
}

#[tokio::test(start_paused = true)]
async fn a_delete_gives_up_at_the_write_bound() {
    let f = once(Reply::Never);
    let start = Instant::now();
    assert_eq!(f.client.delete(&deletion()).await, DeleteResult::Timeout);
    assert_eq!(Instant::now(), start + WRITE_BOUND);
    assert_eq!(f.seen().len(), 1, "no retry");
}

// ---------------------------------------------------------------------------------------------
// The Event's create.

#[tokio::test(start_paused = true)]
async fn the_event_is_posted_once_in_its_namespace_with_strict_validation() {
    let f = once(Reply::Body(201, FakeBody::Poison));
    assert_eq!(
        f.client.create_event(&ns(SHOP), &event()).await,
        EventOutcome::Created
    );
    assert_eq!(
        f.seen(),
        [Seen {
            line: "POST /api/v1/namespaces/shop/events?fieldValidation=Strict".into(),
            headers: vec![("content-type".into(), "application/json".into())],
            body: serde_json::to_vec(&event()).unwrap(),
        }]
    );
}

#[tokio::test(start_paused = true)]
async fn every_answer_to_an_events_create_maps_to_one_of_the_metrics_words() {
    let (already, not) = conflicts();
    let mut cases: Vec<(String, Reply, EventOutcome)> = already
        .into_iter()
        .map(|reply| ("409 AlreadyExists".to_owned(), reply, EventOutcome::Exists))
        .collect();
    for (case, reply) in not {
        cases.push((format!("409 {case}"), reply, EventOutcome::Failed));
    }
    for status in OTHERS.into_iter().chain([503]) {
        cases.push((
            format!("{status}"),
            Reply::Body(status, FakeBody::Poison),
            EventOutcome::Failed,
        ));
    }
    cases.push(("a reset".into(), Reply::Reset, EventOutcome::Failed));
    cases.push(("no answer".into(), Reply::Never, EventOutcome::Failed));
    for (case, reply, outcome) in cases {
        let f = once(reply);
        let start = Instant::now();
        assert_eq!(
            f.client.create_event(&ns(CART), &event()).await,
            outcome,
            "{case}"
        );
        let waited = if matches!(case.as_str(), "no answer" | "409 no answer to its body") {
            WRITE_BOUND
        } else {
            Duration::ZERO
        };
        assert_eq!(Instant::now(), start + waited, "{case}");
        assert_eq!(f.seen().len(), 1, "{case}");
    }
}

// ---------------------------------------------------------------------------------------------
// Across the requests.

#[tokio::test(start_paused = true)]
async fn every_request_the_module_sends_is_one_the_rules_name() {
    let now = at(T0 + DAY);
    let mut sent = BTreeSet::new();
    // The list, in both scopes and over several pages.
    for scope in [
        Namespaces::All,
        Namespaces::Listed(vec![ns(SHOP), ns(CART)]),
    ] {
        let items = records(SHOP, 1, 6, now);
        let f = fake(move |n| chunks(200, &[&pages(&items, "t")[n % 2]]));
        f.client.list(&scope, ListReader::new(now), |_| {}).await;
        sent.extend(f.lines());
    }
    // The three writes, each answered every way.
    let (already, not) = conflicts();
    let mut replies: Vec<Reply> = already
        .into_iter()
        .chain(not.into_iter().map(|(_, reply)| reply))
        .collect();
    replies.extend(OTHERS.map(|status| Reply::Body(status, FakeBody::Poison)));
    replies.extend([Reply::Reset, Reply::Never, json_reply(201, &json!({}))]);
    for reply in replies {
        let (_, seen) = create_with(reply.clone()).await;
        sent.extend(seen.into_iter().map(|seen| seen.line));
        let f = once(reply.clone());
        f.client.delete(&deletion()).await;
        sent.extend(f.lines());
        let f = once(reply);
        f.client.create_event(&ns(SHOP), &event()).await;
        sent.extend(f.lines());
    }
    let rules: BTreeSet<_> = sent.iter().map(|line| rule(line)).collect();
    assert_eq!(rules, BTreeSet::from(RULES));
    let methods: BTreeSet<_> = sent
        .iter()
        .map(|line| line.split_once(' ').unwrap().0)
        .collect();
    assert_eq!(methods, BTreeSet::from(["DELETE", "GET", "POST"]));
}

#[test]
fn the_rules_refuse_what_0008_never_grants() {
    let record = format!(
        "{}/kurita.00000000000000ab.1795478460",
        namespaced_list(SHOP)
    );
    for line in [
        format!("GET {record}"),
        format!("PUT {record}"),
        format!("PATCH {record}"),
        format!("DELETE {}", namespaced_list(SHOP)),
        format!("GET {record}/status"),
        format!("PATCH {record}/status"),
        format!("GET {CLUSTER_LIST}?watch=true&limit=5"),
        "GET /api/v1/namespaces/shop/events?&limit=5".to_owned(),
        "GET /apis/kausa.fedeam.com/v1alpha1/incidents?&limit=5".to_owned(),
    ] {
        let refused = std::panic::catch_unwind(|| rule(&line))
            .map(|rule| !RULES.contains(&rule))
            .unwrap_or(true);
        assert!(refused, "{line}");
    }
}

#[tokio::test(start_paused = true)]
async fn no_text_of_an_answer_reaches_a_returned_value_but_the_created_object() {
    const HOSTILE: &str = "hostile\",\"level\":\"error\",\"msg\":\"forged\"}\n\u{1b}[2J";
    let now = at(T0 + DAY);
    let mut items = records(SHOP, 1, 3, now);
    for item in &mut items {
        item["metadata"]["annotations"] = json!({ "note": HOSTILE });
        item["metadata"]["labels"] = json!({ HOSTILE: HOSTILE });
        item["spec"]["reason"] = json!(HOSTILE);
        item["status"] = json!({ "message": HOSTILE });
    }
    let hostile_status = serde_json::to_vec(&json!({
        "kind": "Status",
        "message": HOSTILE,
        "reason": "Conflict",
        "details": {"name": HOSTILE},
    }))
    .unwrap();
    let mut returned = Vec::new();
    // The list's items and its end.
    let f = serving(pages(&items, "t"));
    let end = f
        .client
        .list(&Namespaces::All, ListReader::new(now), |item| {
            returned.push(format!("{item:?}"))
        })
        .await;
    returned.push(format!("{end:?}"));
    let f = once(chunks(410, &[HOSTILE.as_bytes()]));
    let end = f
        .client
        .list(&Namespaces::All, ListReader::new(now), |_| {})
        .await;
    returned.push(format!("{end:?}"));
    // The writes, answered with the hostile text.
    for reply in [
        chunks(409, &[&hostile_status]),
        chunks(403, &[HOSTILE.as_bytes()]),
        chunks(500, &[HOSTILE.as_bytes()]),
    ] {
        returned.push(format!("{:?}", create_with(reply.clone()).await.0));
        let f = once(reply.clone());
        returned.push(format!("{:?}", f.client.delete(&deletion()).await));
        let f = once(reply);
        returned.push(format!(
            "{:?}",
            f.client.create_event(&ns(SHOP), &event()).await
        ));
    }
    // A created object with hostile text outside the fields the ledger reads.
    let decided = Decided::new();
    let mut ledger = empty_ledger();
    let create = decided.create(&mut ledger);
    let mut object = created(create.body());
    object["metadata"]["annotations"] = json!({ "note": HOSTILE });
    object["status"] = json!(HOSTILE);
    object["spec"]["reason"] = json!(HOSTILE);
    let f = once(json_reply(201, &object));
    returned.push(format!("{:?}", f.client.create(&create).await));
    assert!(returned.len() > 10);
    for value in &returned {
        assert!(
            !value.contains("hostile") && !value.contains("forged"),
            "{value}"
        );
        assert!(!value.contains('\u{1b}'), "{value}");
    }
}

#[test]
fn the_bounds_follow_from_the_records_bounds() {
    assert_eq!(MAX_RECORD_BYTES, 1_572_864);
    assert_eq!(PAGE_LIMIT, 5);
    assert_eq!(MAX_PAGE_BYTES / MAX_RECORD_BYTES, PAGE_LIMIT);
    assert_eq!(PAGE_TIMEOUT, Duration::from_secs(10));
    assert_eq!(MAX_LIST_RECORDS, 20_000);
    assert_eq!(MAX_STATUS_BYTES, 4_096);
    assert_eq!(WRITE_BOUND, Duration::from_secs(10));
    assert_eq!(PLURAL, "remediations");
    assert_eq!(API_VERSION, "kurita.fedeam.com/v1alpha1");
}
