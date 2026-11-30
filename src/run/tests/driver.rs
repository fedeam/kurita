//! The driver against a fake API server: a `tower::service_fn` behind
//! `Client::new(service, "default")`, as the modules' tests build theirs, routed by method and
//! path and keeping the Lease's holder and version. The election, the term's work through the
//! real source, the live reads and the record's requests, and the endpoint on a loopback
//! listener all run in the one `select!` of [`Parts::serve`]. tokio's clock is paused, so every
//! wait is exact; the shutdown is a timer.

use std::convert::Infallible;
use std::ffi::OsStr;
use std::future::{Future, poll_fn};
use std::io::{self, Write};
use std::net::SocketAddr;
use std::pin::Pin;
use std::sync::{Arc, Mutex};
use std::task::{Context, Poll};

use bytes::Bytes;
use http_body::{Body as _, Frame};
use kube::Client;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::time::{Instant, sleep, sleep_until, timeout};

use super::*;
use crate::cli::{RunConfig, parse_run};
use crate::leader::KubeLease;
use crate::live_reads::LiveClient;
use crate::metrics::IO_TIMEOUT;
use crate::remediation::{clock_out_of_range, is_clock_out_of_range};
use crate::run::driver::{Cluster, Exit, Listen, Parts, failure_text};
use crate::run::{ACCEPT_RETRY, MAX_CONNECTIONS, SHUTDOWN_BOUND};
use crate::source::Source;

const ME: &str = "kurita-0";
const OTHER: &str = "kurita-1";
const LEASE: &str = "/apis/coordination.k8s.io/v1/namespaces/kurita/leases/kurita-leader";
const REMEDIATIONS: &str = "/apis/kurita.fedeam.com/v1alpha1/remediations";
const CREATE: &str = "/apis/kurita.fedeam.com/v1alpha1/namespaces/shop/remediations";
const INCIDENTS: &str = "/apis/kausa.fedeam.com/v1alpha1/incidents";
const INCIDENTS_IN_SHOP: &str = "/apis/kausa.fedeam.com/v1alpha1/namespaces/shop/incidents";
const EVENTS: &str = "/api/v1/namespaces/shop/events";
const JOB: &str = "/apis/batch/v1/namespaces/shop/jobs/nightly";

/// What no log line, record or Event may carry: planted in every field the loop does not check.
const HOSTILE: &str = "HOSTILE\n{\"level\":\"error\"}\u{1b}[2J";

fn secs(n: u64) -> Duration {
    Duration::from_secs(n)
}

fn config() -> RunConfig {
    parse_run(
        &["--leader-lease".into(), "kurita/kurita-leader".into()],
        Some(OsStr::new(ME)),
    )
    .unwrap()
}

/// The wall clock of every test: a minute after the Incidents were created.
fn wall() -> io::Result<Time> {
    Ok(time(T0 + 60))
}

// ---------------------------------------------------------------------------------------------
// The fake API server.

/// One request as the server saw it: when, from the start, its method, path and query, and its
/// body when it had one.
#[derive(Clone, Debug)]
struct Seen {
    at: Duration,
    line: String,
    body: Option<Value>,
}

/// What the server answers and what it saw.
struct State {
    start: Instant,
    seen: Vec<Seen>,
    /// The Lease's holder (`None` when it never had one) and its version.
    holder: Option<String>,
    version: u64,
    /// The status of every Lease read; `200` answers the Lease.
    lease_status: u16,
    /// The status of the Incidents' list; `200` answers [`State::incident`].
    incidents_status: u16,
    incident: Value,
    job: Value,
    /// How long the server takes to answer a create.
    create_takes: Duration,
}

/// A response body: all of it at once, or one that never ends (a watch with no event).
enum FakeBody {
    Full(Option<Bytes>),
    Stall,
}

impl http_body::Body for FakeBody {
    type Data = Bytes;
    type Error = io::Error;

    fn poll_frame(
        self: Pin<&mut Self>,
        _: &mut Context<'_>,
    ) -> Poll<Option<Result<Frame<Bytes>, io::Error>>> {
        match self.get_mut() {
            FakeBody::Full(bytes) => Poll::Ready(bytes.take().map(|b| Ok(Frame::data(b)))),
            FakeBody::Stall => Poll::Pending,
        }
    }
}

/// The server's answer: a status and a body, after a wait.
struct Answer {
    status: u16,
    body: FakeBody,
    after: Duration,
}

fn answer(status: u16, body: &Value) -> Answer {
    Answer {
        status,
        body: FakeBody::Full(Some(serde_json::to_vec(body).unwrap().into())),
        after: Duration::ZERO,
    }
}

fn empty(status: u16) -> Answer {
    Answer {
        status,
        body: FakeBody::Full(None),
        after: Duration::ZERO,
    }
}

#[derive(Clone)]
struct Server(Arc<Mutex<State>>);

impl Server {
    /// A server whose Lease is free, with one Incident (fingerprint 1) and its failed Job.
    fn new() -> Server {
        Server(Arc::new(Mutex::new(State {
            start: Instant::now(),
            seen: Vec::new(),
            holder: None,
            version: 1,
            lease_status: 200,
            incidents_status: 200,
            incident: incident(1),
            job: json!({
                "apiVersion": "batch/v1",
                "kind": "Job",
                "metadata": {"name": "nightly", "namespace": NS, "uid": uid_text(2)},
                "status": {"conditions": [
                    {"type": "Failed", "status": "True", "reason": "BackoffLimitExceeded"},
                ]},
            }),
            create_takes: Duration::ZERO,
        })))
    }

    fn with(self, change: impl FnOnce(&mut State)) -> Server {
        change(&mut self.0.lock().unwrap());
        self
    }

    fn seen(&self) -> Vec<Seen> {
        self.0.lock().unwrap().seen.clone()
    }

    fn lines(&self) -> Vec<String> {
        self.seen().into_iter().map(|seen| seen.line).collect()
    }

    fn client(&self) -> LiveClient {
        let server = self.clone();
        let service = tower::service_fn(move |request: http::Request<kube::client::Body>| {
            let server = server.clone();
            async move {
                let method = request.method().to_string();
                let uri = request.uri().clone();
                let line = match uri.query() {
                    Some(query) => format!("{method} {}?{query}", uri.path()),
                    None => format!("{method} {}", uri.path()),
                };
                let bytes = collect(request.into_body()).await;
                let body = (!bytes.is_empty()).then(|| serde_json::from_slice(&bytes).unwrap());
                let reply = server.route(&method, uri.path(), uri.query(), body.as_ref());
                {
                    let mut state = server.0.lock().unwrap();
                    let at = Instant::now() - state.start;
                    state.seen.push(Seen { at, line, body });
                }
                sleep(reply.after).await;
                let response = http::Response::builder()
                    .status(reply.status)
                    .body(reply.body)
                    .unwrap();
                Ok::<_, Infallible>(response)
            }
        });
        LiveClient::from_client(Client::new(service, "default"))
    }

    fn lease(state: &State) -> Value {
        json!({
            "apiVersion": "coordination.k8s.io/v1",
            "kind": "Lease",
            "metadata": {
                "name": "kurita-leader",
                "namespace": "kurita",
                "resourceVersion": state.version.to_string(),
                "uid": uid_text(9),
                "annotations": {"note": HOSTILE},
            },
            "spec": {
                "holderIdentity": state.holder,
                "leaseDurationSeconds": 30,
                "renewTime": "2026-11-24T00:00:00.000000Z",
            },
        })
    }

    fn route(&self, method: &str, path: &str, query: Option<&str>, body: Option<&Value>) -> Answer {
        let mut state = self.0.lock().unwrap();
        let watch = query.is_some_and(|q| q.contains("watch=true"));
        match (method, path) {
            ("GET", LEASE) if state.lease_status != 200 => empty(state.lease_status),
            ("GET", LEASE) => answer(200, &Server::lease(&state)),
            ("PATCH", LEASE) => {
                let body = body.unwrap();
                if body["metadata"]["resourceVersion"] != json!(state.version.to_string()) {
                    return empty(409);
                }
                state.holder = body["spec"]["holderIdentity"].as_str().map(str::to_owned);
                state.version += 1;
                answer(200, &Server::lease(&state))
            }
            // The list across namespaces, or in the one listed: the create's path.
            ("GET", REMEDIATIONS | CREATE) => answer(
                200,
                &json!({
                    "apiVersion": API_VERSION,
                    "kind": "RemediationList",
                    "metadata": {"resourceVersion": "4242", "continue": ""},
                    "items": [],
                }),
            ),
            ("POST", CREATE) => {
                let mut object = body.unwrap().clone();
                object["metadata"]["uid"] = json!(uid_text(7));
                object["metadata"]["resourceVersion"] = json!("4243");
                object["metadata"]["creationTimestamp"] = json!(time(T0 + 60).to_string());
                object["metadata"]["annotations"] = json!({"note": HOSTILE});
                Answer {
                    after: state.create_takes,
                    ..answer(201, &object)
                }
            }
            ("POST", EVENTS) => {
                let mut object = body.unwrap().clone();
                object["metadata"]["uid"] = json!(uid_text(8));
                object["note"] = json!(HOSTILE);
                answer(201, &object)
            }
            ("GET", INCIDENTS | INCIDENTS_IN_SHOP) if state.incidents_status != 200 => {
                empty(state.incidents_status)
            }
            ("GET", INCIDENTS | INCIDENTS_IN_SHOP) if watch => Answer {
                status: 200,
                body: FakeBody::Stall,
                after: Duration::ZERO,
            },
            ("GET", INCIDENTS | INCIDENTS_IN_SHOP) => answer(
                200,
                &json!({
                    "apiVersion": "kausa.fedeam.com/v1alpha1",
                    "kind": "IncidentList",
                    "metadata": {"resourceVersion": "100"},
                    "items": [state.incident],
                }),
            ),
            ("GET", JOB) => answer(200, &state.job),
            _ => empty(404),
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

// ---------------------------------------------------------------------------------------------
// The loop.

/// The log: a buffer, or a writer that always fails.
#[derive(Clone, Default)]
struct Log {
    bytes: Rc<RefCell<Vec<u8>>>,
    failing: bool,
}

impl Write for Log {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        if self.failing {
            return Err(io::Error::other("the log is full"));
        }
        self.bytes.borrow_mut().extend_from_slice(buf);
        Ok(buf.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl Log {
    fn text(&self) -> String {
        String::from_utf8(self.bytes.borrow().clone()).unwrap()
    }

    fn messages(&self) -> Vec<String> {
        messages(&self.bytes.borrow())
    }
}

/// Runs the loop against `server` until the shutdown at `stop`, beside `script`, which gets the
/// endpoint's address; returns how the loop ended and when, from the start.
async fn drive<F: Future<Output = ()>>(
    server: &Server,
    stop: Duration,
    log: &Log,
    metrics: &Metrics,
    script: impl FnOnce(SocketAddr) -> F,
) -> (Exit, Duration) {
    drive_in(server, config(), stop, log, metrics, script).await
}

/// [`drive`] with `config` in place of [`config`].
async fn drive_in<F: Future<Output = ()>>(
    server: &Server,
    config: RunConfig,
    stop: Duration,
    log: &Log,
    metrics: &Metrics,
    script: impl FnOnce(SocketAddr) -> F,
) -> (Exit, Duration) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    drive_on(
        server,
        config,
        listener,
        stop,
        log,
        metrics,
        script(address),
    )
    .await
}

/// [`drive_in`] with the endpoint's connections from `listener`, beside `script`.
async fn drive_on(
    server: &Server,
    config: RunConfig,
    listener: impl Listen,
    stop: Duration,
    log: &Log,
    metrics: &Metrics,
    script: impl Future<Output = ()>,
) -> (Exit, Duration) {
    let begin = Instant::now();
    let client = server.client();
    let lease = KubeLease::from_live(&client, config.leader_lease());
    let cluster = Cluster::new(&client, config.namespaces(), config.gitops_markers(), wall);
    let start = || Source::new(&client, config.namespaces());
    let parts = Parts {
        api: &cluster,
        lease_api: &lease,
        lease: config.leader_lease(),
        me: config.identity(),
        days: config.remediation_days(),
        metrics,
        out: log.clone(),
    };
    let serve = async {
        let exit = parts
            .serve(listener, sleep_until(begin + stop), &start)
            .await;
        (exit, Instant::now() - begin)
    };
    let limit = stop + SHUTDOWN_BOUND + secs(60);
    let (ended, ()) = tokio::join!(timeout(limit, serve), script);
    ended.expect("the loop ends after its shutdown")
}

/// Runs `work` with the clock held: a future that is always ready keeps the runtime from going
/// idle, so the paused clock does not jump to the next timer while `work` waits on the loopback
/// socket. Each of its yields still polls the socket's events.
async fn held<T>(work: impl Future<Output = T>) -> T {
    let spin = async {
        loop {
            tokio::task::yield_now().await;
        }
    };
    tokio::select! {
        biased;
        value = work => value,
        () = spin => unreachable!("the spin never ends"),
    }
}

/// Sends `GET path` to the endpoint, the request line only, and returns the status line and the
/// body, with the clock held.
async fn get(address: SocketAddr, path: &str) -> (String, String) {
    held(async {
        let mut stream = TcpStream::connect(address).await.unwrap();
        stream
            .write_all(format!("GET {path} HTTP/1.1\r\n").as_bytes())
            .await
            .unwrap();
        let mut response = String::new();
        stream.read_to_string(&mut response).await.unwrap();
        let (head, body) = response.split_once("\r\n\r\n").unwrap();
        let status = head.lines().next().unwrap().to_owned();
        (status, body.to_owned())
    })
    .await
}

/// Sleeps until `at` from `begin`.
async fn at(begin: Instant, at: Duration) {
    sleep_until(begin + at).await;
}

fn lease_get() -> String {
    format!("GET {LEASE}")
}

fn lease_patch() -> String {
    format!("PATCH {LEASE}?&fieldValidation=Strict")
}

// ---------------------------------------------------------------------------------------------
// The tests.

/// The lines from the start through the first Remediation and its Event, all at once.
fn first_remediation() -> Vec<String> {
    vec![
        lease_get(),
        lease_patch(),
        format!("GET {REMEDIATIONS}?&limit=5"),
        format!("GET {INCIDENTS}?&limit=10"),
        format!("GET {JOB}"),
        format!(
            "GET {INCIDENTS}?&watch=true&timeoutSeconds=290&allowWatchBookmarks=true\
             &resourceVersion=100"
        ),
        format!("POST {CREATE}?fieldValidation=Strict"),
        format!("POST {EVENTS}?fieldValidation=Strict"),
    ]
}

#[tokio::test(start_paused = true)]
async fn from_start_to_the_first_remediation_in_order() {
    let server = Server::new();
    let log = Log::default();
    let metrics = &Metrics::default();
    let begin = Instant::now();
    let (exit, ended) = drive(&server, secs(7), &log, metrics, |_| async {
        at(begin, secs(1)).await;
        assert_eq!(value(metrics, "kurita_leader"), 1);
    })
    .await;
    assert_eq!((exit, ended), (Exit::Stopped, secs(7)));
    let seen = server.seen();
    let mut expected = first_remediation();
    expected.extend([lease_patch(), lease_patch()]);
    assert_eq!(server.lines(), expected);
    let times: Vec<Duration> = seen.iter().map(|s| s.at).collect();
    assert_eq!(times[..8], [Duration::ZERO; 8]);
    assert_eq!(
        times[8..],
        [secs(5), secs(7)],
        "a renewal, then the release"
    );
    let release = seen.last().unwrap().body.as_ref().unwrap();
    assert_eq!(release["spec"]["holderIdentity"], "");
    assert_eq!(release["metadata"]["resourceVersion"], "3");
    let record = seen[6].body.as_ref().unwrap();
    assert_eq!(record["metadata"]["name"], record_name(1));
    assert_eq!(record["spec"]["action"], "inspect");
    assert_eq!(value(metrics, "kurita_leader"), 0);
    assert_eq!(
        value(metrics, "kurita_decisions_total{action=\"inspect\"}"),
        1
    );
    assert_eq!(
        log.messages(),
        [
            "leading",
            "incident source ready",
            "remediation create",
            "proposed event create",
            "stopping: no Incident is taken and no write starts",
            "lease released",
        ]
    );
}

#[tokio::test(start_paused = true)]
async fn a_standby_sends_only_lease_reads_and_takes_over() {
    let server = Server::new().with(|state| state.holder = Some(OTHER.to_owned()));
    let log = Log::default();
    let metrics = &Metrics::default();
    let begin = Instant::now();
    let (exit, _) = drive(&server, secs(32), &log, metrics, |address| async move {
        at(begin, secs(1)).await;
        assert_eq!(
            get(address, "/readyz").await,
            ("HTTP/1.1 200 OK".to_owned(), "standby\n".to_owned())
        );
        assert_eq!(value(metrics, "kurita_leader"), 0);
        assert_eq!(
            value(metrics, "kurita_leadership_changes_total{to=\"leader\"}"),
            0
        );
        at(begin, secs(31)).await;
        assert_eq!(
            get(address, "/readyz").await,
            ("HTTP/1.1 200 OK".to_owned(), "ready\n".to_owned())
        );
    })
    .await;
    assert_eq!(exit, Exit::Stopped);
    let seen = server.seen();
    let acquire = seen.iter().position(|s| s.line == lease_patch()).unwrap();
    let reads: Vec<(Duration, &str)> = seen[..acquire]
        .iter()
        .map(|s| (s.at, s.line.as_str()))
        .collect();
    let expected: Vec<(Duration, String)> = (0..=6).map(|n| (secs(5 * n), lease_get())).collect();
    assert_eq!(
        reads,
        expected
            .iter()
            .map(|(at, line)| (*at, line.as_str()))
            .collect::<Vec<_>>(),
        "a standby only reads the Lease, every five seconds, until it is unchanged for 30"
    );
    assert_eq!(seen[acquire].at, secs(30));
    assert_eq!(
        server.lines()[acquire - 1..acquire + 7],
        first_remediation()[..]
    );
    assert_eq!(
        value(metrics, "kurita_leadership_changes_total{to=\"leader\"}"),
        1
    );
    assert_eq!(log.messages()[..2], ["standby", "leading"]);
}

#[tokio::test(start_paused = true)]
async fn a_failed_lease_read_is_counted_and_not_ready() {
    let server = Server::new().with(|state| state.lease_status = 500);
    let log = Log::default();
    let metrics = &Metrics::default();
    let begin = Instant::now();
    let (exit, ended) = drive(&server, secs(12), &log, metrics, |address| async move {
        at(begin, secs(1)).await;
        assert_eq!(value(metrics, "kurita_lease_errors_total{call=\"get\"}"), 1);
        assert_eq!(
            get(address, "/readyz").await,
            (
                "HTTP/1.1 503 Service Unavailable".to_owned(),
                "starting\n".to_owned()
            )
        );
    })
    .await;
    assert_eq!((exit, ended), (Exit::Stopped, secs(12)));
    assert_eq!(server.lines(), [lease_get(), lease_get(), lease_get()]);
    assert_eq!(value(metrics, "kurita_lease_errors_total{call=\"get\"}"), 3);
    assert_eq!(value(metrics, "kurita_leader"), 0);
    assert!(!metrics.is_ready(), "no Lease was read");
}

/// The rules the chart grants kurita's ServiceAccount: the fixture `tests/chart/render.sh`
/// compares the chart's render with (docs/reference/helm-chart.md, Each request, its rule).
const RULES: &str = include_str!("../../../tests/chart/rules.json");

/// Every API group, resource and verb of [`RULES`]: the ClusterRole's or each Role's rules, and
/// the Lease's.
fn permitted() -> Vec<(String, String, String)> {
    let rules: Value = serde_json::from_str(RULES).unwrap();
    let text = |value: &Value| value.as_str().unwrap().to_owned();
    let list = |rule: &Value, key: &str| rule[key].as_array().unwrap().clone();
    let mut out = Vec::new();
    for rule in rules["kurita"]
        .as_array()
        .unwrap()
        .iter()
        .chain([&rules["lease"]])
    {
        for group in list(rule, "apiGroups") {
            for resource in list(rule, "resources") {
                for verb in list(rule, "verbs") {
                    out.push((text(&group), text(&resource), text(&verb)));
                }
            }
        }
    }
    out
}

/// A request line as RBAC names it.
#[derive(Debug)]
struct Asked {
    /// The namespace of the path, `None` for a path across namespaces.
    namespace: Option<String>,
    group: String,
    resource: String,
    verb: &'static str,
}

impl Asked {
    fn of(line: &str) -> Asked {
        let (method, rest) = line.split_once(' ').unwrap();
        let (path, query) = rest.split_once('?').unwrap_or((rest, ""));
        let segments: Vec<&str> = path.split('/').filter(|s| !s.is_empty()).collect();
        // `/api/v1/…` (the core group, `""`) or `/apis/<group>/<version>/…`, then
        // `namespaces/<ns>/` when namespaced.
        let (group, mut rest) = match segments[0] {
            "api" => ("", &segments[2..]),
            _ => (segments[1], &segments[3..]),
        };
        let mut namespace = None;
        if rest.first() == Some(&"namespaces") && rest.len() > 2 {
            namespace = Some(rest[1].to_owned());
            rest = &rest[2..];
        }
        let named = rest.len() > 1;
        let verb = match (method, named) {
            ("GET", true) => "get",
            ("GET", false) if query.contains("watch=true") => "watch",
            ("GET", false) => "list",
            ("POST", false) => "create",
            ("PATCH", true) => "patch",
            ("DELETE", true) => "delete",
            _ => panic!("an unexpected request: {line}"),
        };
        Asked {
            namespace,
            group: group.to_owned(),
            resource: rest[0].to_owned(),
            verb,
        }
    }

    fn is_permitted(&self) -> bool {
        let asked = (
            self.group.clone(),
            self.resource.clone(),
            self.verb.to_owned(),
        );
        permitted().contains(&asked)
    }
}

#[test]
fn a_request_is_matched_on_its_group_too() {
    assert!(Asked::of(&format!("POST {EVENTS}?fieldValidation=Strict")).is_permitted());
    // The same Event through `events.k8s.io`: the chart grants the core group's only.
    let moved = "POST /apis/events.k8s.io/v1/namespaces/shop/events?fieldValidation=Strict";
    assert!(!Asked::of(moved).is_permitted());
    assert_eq!(
        permitted().len(),
        15,
        "the fixture's rules: {:?}",
        permitted()
    );
}

#[tokio::test(start_paused = true)]
async fn every_request_is_permitted_and_none_is_sent_twice() {
    let server = Server::new();
    let log = Log::default();
    let metrics = &Metrics::default();
    let (exit, _) = drive(&server, secs(40), &log, metrics, |_| async {}).await;
    assert_eq!(exit, Exit::Stopped);
    let lines = server.lines();
    for line in &lines {
        let asked = Asked::of(line);
        assert!(
            asked.is_permitted(),
            "{asked:?} is not in the chart's rules: {line}"
        );
        assert!(!line.contains("secrets"), "nothing reads a Secret");
    }
    let others: Vec<&String> = lines.iter().filter(|l| !l.contains(LEASE)).collect();
    let mut unique = others.clone();
    unique.sort();
    unique.dedup();
    assert_eq!(unique.len(), others.len(), "sent twice: {others:?}");
    let renewals = lines.iter().filter(|l| **l == lease_patch()).count();
    assert_eq!(
        renewals,
        1 + 7 + 1,
        "the acquire, a renewal every 5 s before the stop at 40 s, the release"
    );
}

/// With `--namespace`, the chart grants the rules in a Role per listed namespace and the Lease's in
/// the release namespace: every request names one of those namespaces, and a Role's rule grants it.
#[tokio::test(start_paused = true)]
async fn every_request_of_a_namespaced_loop_is_in_a_listed_namespace_and_permitted() {
    let server = Server::new();
    let log = Log::default();
    let metrics = &Metrics::default();
    let config = parse_run(
        &[
            "--leader-lease".into(),
            "kurita/kurita-leader".into(),
            "--namespace".into(),
            NS.into(),
        ],
        Some(OsStr::new(ME)),
    )
    .unwrap();
    let (exit, _) = drive_in(&server, config, secs(40), &log, metrics, |_| async {}).await;
    assert_eq!(exit, Exit::Stopped);
    let lines = server.lines();
    for line in &lines {
        let asked = Asked::of(line);
        let namespace = if asked.resource == "leases" {
            "kurita"
        } else {
            NS
        };
        assert_eq!(asked.namespace.as_deref(), Some(namespace), "{line}");
        assert!(
            asked.is_permitted(),
            "{asked:?} is not in the chart's rules: {line}"
        );
    }
    // The term's work ran in the namespace: both lists, the create and the Event.
    for start in [
        format!("GET {CREATE}?"),
        format!("GET {INCIDENTS_IN_SHOP}?"),
        format!("GET {INCIDENTS_IN_SHOP}?&watch=true"),
        format!("POST {CREATE}?"),
        format!("POST {EVENTS}?"),
    ] {
        assert!(
            lines.iter().any(|l| l.starts_with(&start)),
            "no {start}: {lines:?}"
        );
    }
}

#[tokio::test(start_paused = true)]
async fn a_signal_during_a_create_completes_it_then_releases() {
    let server = Server::new().with(|state| state.create_takes = secs(3));
    let log = Log::default();
    let metrics = &Metrics::default();
    let (exit, ended) = drive(&server, secs(1), &log, metrics, |_| async {}).await;
    assert_eq!((exit, ended), (Exit::Stopped, secs(3)));
    assert!(ended <= secs(1) + SHUTDOWN_BOUND);
    let mut expected = first_remediation();
    expected.pop();
    expected.push(lease_patch());
    assert_eq!(
        server.lines(),
        expected,
        "no Event after the stop, then the release"
    );
    let release = server.seen().last().unwrap().clone();
    assert_eq!(release.at, secs(3));
    assert_eq!(release.body.unwrap()["spec"]["holderIdentity"], "");
    assert_eq!(
        log.messages(),
        [
            "leading",
            "incident source ready",
            "stopping: no Incident is taken and no write starts",
            "remediation create",
            "lease released",
        ]
    );
    assert_eq!(
        value(
            metrics,
            "kurita_remediation_creates_total{result=\"created\"}"
        ),
        1
    );
}

#[tokio::test(start_paused = true)]
async fn a_log_that_cannot_be_written_ends_the_loop() {
    let server = Server::new();
    let log = Log {
        failing: true,
        ..Log::default()
    };
    let metrics = &Metrics::default();
    let (exit, ended) = drive(&server, secs(30), &log, metrics, |_| async {}).await;
    assert_eq!((exit, ended), (Exit::Failed, Duration::ZERO));
    assert_eq!(
        server.lines(),
        [lease_get(), lease_patch()],
        "the election's line failed: nothing more is sent, not even the release"
    );
}

#[test]
fn a_wall_clock_out_of_range_has_its_own_stderr_line() {
    assert_eq!(
        failure_text(&clock_out_of_range()),
        "error: the wall clock is outside the years 1970 to 9999"
    );
    assert_eq!(
        failure_text(&io::Error::other("the log is full")),
        "error: cannot write the log: the log is full"
    );
    // The same text, made apart, is still a failed write: only the clock's own error is the
    // clock's.
    let lookalike = io::Error::other("the wall clock is outside the years 1970 to 9999");
    assert!(!is_clock_out_of_range(&lookalike));
}

#[tokio::test(start_paused = true)]
async fn hostile_fields_reach_no_log_line_record_or_event() {
    let server = Server::new().with(|state| {
        state.incident["metadata"]["annotations"] = json!({"note": HOSTILE});
        state.incident["metadata"]["labels"] = json!({"app": "x", "note": "HOSTILE"});
        state.job["metadata"]["annotations"] = json!({"note": HOSTILE});
        state.job["status"]["conditions"][0]["message"] = json!(HOSTILE);
    });
    let log = Log::default();
    let metrics = &Metrics::default();
    let (exit, _) = drive(&server, secs(7), &log, metrics, |_| async {}).await;
    assert_eq!(exit, Exit::Stopped);
    assert_eq!(server.lines()[..8], first_remediation()[..]);
    assert!(!log.text().contains("HOSTILE"), "{}", log.text());
    for seen in server.seen() {
        let body = seen.body.map(|b| b.to_string()).unwrap_or_default();
        assert!(!body.contains("HOSTILE"), "{body}");
    }
}

/// Polls each of `open` after each 10 ms step of the clock until every one is closed, and
/// returns, per stream, when it was closed (from `begin`) and what it read. Panics past `limit`.
async fn watch_closed(
    open: &[TcpStream],
    begin: Instant,
    limit: Duration,
) -> Vec<(Duration, Vec<u8>)> {
    let step = Duration::from_millis(10);
    let mut closed: Vec<Option<(Duration, Vec<u8>)>> = vec![None; open.len()];
    let mut read: Vec<Vec<u8>> = vec![Vec::new(); open.len()];
    while closed.iter().any(Option::is_none) {
        tokio::time::advance(step).await;
        for _ in 0..4 {
            tokio::task::yield_now().await;
        }
        for ((stream, closed), read) in open.iter().zip(&mut closed).zip(&mut read) {
            let mut buffer = [0u8; 256];
            loop {
                match stream.try_read(&mut buffer) {
                    _ if closed.is_some() => break,
                    Ok(0) => *closed = Some((Instant::now() - begin, std::mem::take(read))),
                    Ok(n) => read.extend_from_slice(&buffer[..n]),
                    Err(error) if error.kind() == io::ErrorKind::WouldBlock => break,
                    Err(error) => panic!("{error}"),
                }
            }
        }
        assert!(Instant::now() - begin < limit, "closed: {closed:?}");
    }
    closed.into_iter().flatten().collect()
}

/// The Lease's patches, by when they were sent.
fn patches(server: &Server) -> Vec<Duration> {
    server
        .seen()
        .iter()
        .filter(|s| s.line == lease_patch())
        .map(|s| s.at)
        .collect()
}

#[tokio::test(start_paused = true)]
async fn a_ninth_silent_connection_closes_the_oldest_and_none_delays_a_renewal() {
    let server = Server::new();
    let log = Log::default();
    let metrics = &Metrics::default();
    let begin = Instant::now();
    let (exit, _) = drive(&server, secs(16), &log, metrics, |address| {
        held(async move {
            let mut open = Vec::new();
            for _ in 0..=MAX_CONNECTIONS {
                open.push(TcpStream::connect(address).await.unwrap());
            }
            let closed = watch_closed(&open, begin, secs(10)).await;
            assert!(
                closed.iter().all(|(_, read)| read.is_empty()),
                "an answer to no request"
            );
            let at: Vec<Duration> = closed.into_iter().map(|(at, _)| at).collect();
            let within = |at: Duration, from: Duration| {
                at >= from && at <= from + 5 * Duration::from_millis(10)
            };
            assert!(
                within(at[0], Duration::ZERO),
                "the oldest silent one is closed when the ninth comes: {at:?}"
            );
            assert!(
                at[1..].iter().all(|at| within(*at, IO_TIMEOUT)),
                "the other eight are closed after the read's limit: {at:?}"
            );
        })
    })
    .await;
    assert_eq!(exit, Exit::Stopped);
    assert_eq!(
        patches(&server),
        [Duration::ZERO, secs(5), secs(10), secs(15), secs(16)]
    );
    assert!(!log.messages().contains(&"leadership lost".to_owned()));
}

#[tokio::test(start_paused = true)]
async fn a_probe_is_answered_while_silent_connections_flood_the_endpoint() {
    // The chart's liveness probe gives up after 3 seconds (charts/kurita, timeoutSeconds).
    let probe_timeout = secs(3);
    let server = Server::new();
    let log = Log::default();
    let metrics = &Metrics::default();
    let begin = Instant::now();
    let (exit, _) = drive(&server, secs(16), &log, metrics, |address| {
        held(async move {
            // Twice as many silent connections as slots, then the probe behind them, then as
            // many silent ones again: with the slots answered in turn, the probe would wait two
            // read limits, 4 seconds.
            let mut open = Vec::new();
            for _ in 0..2 * MAX_CONNECTIONS {
                open.push(TcpStream::connect(address).await.unwrap());
            }
            let mut probe = TcpStream::connect(address).await.unwrap();
            probe.write_all(b"GET /healthz HTTP/1.1\r\n").await.unwrap();
            open.insert(0, probe);
            for _ in 0..2 * MAX_CONNECTIONS {
                open.push(TcpStream::connect(address).await.unwrap());
            }
            let closed = watch_closed(&open, begin, secs(10)).await;
            let (at, answer) = &closed[0];
            let answer = String::from_utf8_lossy(answer);
            assert!(answer.starts_with("HTTP/1.1 200 OK\r\n"), "{answer}");
            assert!(answer.ends_with("\r\n\r\nok\n"), "{answer}");
            assert!(*at < probe_timeout, "the probe was answered after {at:?}");
            assert!(
                closed[1..].iter().all(|(_, read)| read.is_empty()),
                "an answer to no request"
            );
        })
    })
    .await;
    assert_eq!(exit, Exit::Stopped);
    assert_eq!(
        patches(&server),
        [Duration::ZERO, secs(5), secs(10), secs(15), secs(16)]
    );
    assert!(!log.messages().contains(&"leadership lost".to_owned()));
}

/// A listener whose every accept fails, as on `EMFILE`, keeping when each was polled. After
/// [`Failing::TRIES`] it never answers again, so a loop that does not wait cannot spin forever.
struct Failing {
    begin: Instant,
    polled: RefCell<Vec<Duration>>,
}

impl Failing {
    const TRIES: usize = 20;

    fn new() -> Failing {
        Failing {
            begin: Instant::now(),
            polled: RefCell::new(Vec::new()),
        }
    }
}

impl Listen for Failing {
    // `select!` builds the future even while its branch is off: what counts is its first poll.
    async fn accept(&self) -> io::Result<TcpStream> {
        let tries = {
            let mut polled = self.polled.borrow_mut();
            polled.push(Instant::now() - self.begin);
            polled.len()
        };
        if tries <= Failing::TRIES {
            Err(io::Error::from_raw_os_error(24))
        } else {
            std::future::pending().await
        }
    }
}

#[tokio::test(start_paused = true)]
async fn a_failing_accept_waits_and_delays_nothing_else() {
    let server = Server::new();
    let log = Log::default();
    let metrics = &Metrics::default();
    let failing = Failing::new();
    let (exit, ended) = drive_on(&server, config(), &failing, secs(7), &log, metrics, async {
    })
    .await;
    assert_eq!((exit, ended), (Exit::Stopped, secs(7)));
    assert_eq!(ACCEPT_RETRY, secs(1));
    let polled = failing.polled.borrow();
    // One accept a second, the last before the shutdown at 7 s.
    assert_eq!(polled[..7], (0..7).map(secs).collect::<Vec<_>>());
    assert!(polled.windows(2).all(|w| w[1] - w[0] >= ACCEPT_RETRY));
    // The election and the work went on through the failed accepts: the first Remediation at
    // once, a renewal at 5 s and the release at the shutdown.
    let mut expected = first_remediation();
    expected.extend([lease_patch(), lease_patch()]);
    assert_eq!(server.lines(), expected);
    let times: Vec<Duration> = server.seen().iter().map(|s| s.at).collect();
    assert_eq!(times[8..], [secs(5), secs(7)]);
}

#[tokio::test(start_paused = true)]
async fn readyz_is_ready_when_kausa_is_not_installed() {
    let server = Server::new().with(|state| state.incidents_status = 404);
    let log = Log::default();
    let metrics = &Metrics::default();
    let begin = Instant::now();
    let (exit, _) = drive(&server, secs(7), &log, metrics, |address| async move {
        at(begin, secs(1)).await;
        assert_eq!(
            get(address, "/readyz").await,
            ("HTTP/1.1 200 OK".to_owned(), "ready\n".to_owned())
        );
        let (status, body) = get(address, "/metrics").await;
        assert_eq!(status, "HTTP/1.1 200 OK");
        assert!(
            body.contains("\nkurita_incident_source_ready 0\n"),
            "{body}"
        );
        assert!(body.contains("\nkurita_ledger_ready 1\n"), "{body}");
    })
    .await;
    assert_eq!(exit, Exit::Stopped);
    assert!(server.lines().iter().all(|l| !l.contains("/jobs/")));
}

#[tokio::test(start_paused = true)]
async fn a_lost_term_drops_the_work_and_goes_back_to_standby() {
    let server = Server::new().with(|state| state.create_takes = secs(60));
    let log = Log::default();
    let metrics = &Metrics::default();
    let begin = Instant::now();
    let taken = server.clone();
    let (exit, ended) = drive(&server, secs(20), &log, metrics, |_| async move {
        at(begin, secs(3)).await;
        let mut state = taken.0.lock().unwrap();
        state.holder = Some(OTHER.to_owned());
        state.version += 1;
    })
    .await;
    assert_eq!((exit, ended), (Exit::Stopped, secs(20)));
    let after: Vec<(Duration, String)> = server
        .seen()
        .into_iter()
        .skip(7)
        .map(|s| (s.at, s.line))
        .collect();
    assert_eq!(
        after,
        [
            (secs(5), lease_patch()),
            (secs(5), lease_get()),
            (secs(5), lease_get()),
            (secs(10), lease_get()),
            (secs(15), lease_get()),
        ],
        "a conflict, the read that names another holder, then a standby's reads: no write and \
         no release"
    );
    assert_eq!(
        value(metrics, "kurita_leadership_changes_total{to=\"standby\"}"),
        1
    );
    assert_eq!(value(metrics, "kurita_leader"), 0);
    assert_eq!(value(metrics, "kurita_ledger_ready"), 0);
    assert_eq!(value(metrics, "kurita_incident_source_ready"), 0);
    assert!(log.messages().contains(&"leadership lost".to_owned()));
    assert!(!log.messages().contains(&"remediation create".to_owned()));
}
