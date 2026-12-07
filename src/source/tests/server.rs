//! The adapter against a fake API server: a `tower::service_fn` behind
//! `Client::new(service, "default")`, as the record's tests build theirs, so no socket is opened.
//! tokio's clock is paused, so every wait and timeout is exact. Each script runs the source until
//! an instant and gives the events it returned and the requests the server saw, with their times;
//! every request is checked against the rules. The cancel tests run the same scripts with the
//! future of `next` dropped.

use std::collections::VecDeque;
use std::future::{Future, poll_fn};
use std::io;
use std::pin::{Pin, pin};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::task::{Context, Poll};
use std::time::Duration;

use bytes::Bytes;
use http_body::Frame;
use kube::Client;
use tokio::time::{Instant, Sleep, sleep, sleep_until, timeout_at};

use super::rules::{RULES, rule};
use super::*;
use crate::cli::Namespaces;

// ---------------------------------------------------------------------------------------------
// The fake API server.

/// A part of a response body: a write, a yield with nothing written, a pause of the server's, a
/// body that never goes on, a reset connection, or a byte that must never be read.
#[derive(Clone, Debug)]
pub(super) enum Part {
    Data(Bytes),
    Pause,
    Wait(Duration),
    Stall,
    Reset,
    Poison,
}

struct FakeBody {
    parts: VecDeque<Part>,
    sleep: Option<Pin<Box<Sleep>>>,
    /// Where the body logs when the client dropped it, from the start.
    closed: (Instant, Arc<Mutex<Vec<Duration>>>),
}

impl Drop for FakeBody {
    fn drop(&mut self) {
        let (start, closed) = &self.closed;
        if let Ok(mut closed) = closed.lock() {
            closed.push(Instant::now() - *start);
        }
    }
}

impl http_body::Body for FakeBody {
    type Data = Bytes;
    type Error = io::Error;

    fn poll_frame(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
    ) -> Poll<Option<Result<Frame<Bytes>, io::Error>>> {
        let this = self.get_mut();
        loop {
            return match this.parts.pop_front() {
                None => Poll::Ready(None),
                Some(Part::Data(bytes)) => Poll::Ready(Some(Ok(Frame::data(bytes)))),
                Some(Part::Pause) => {
                    cx.waker().wake_by_ref();
                    Poll::Pending
                }
                Some(Part::Wait(wait)) => {
                    let timer = this.sleep.get_or_insert_with(|| Box::pin(sleep(wait)));
                    if timer.as_mut().poll(cx).is_ready() {
                        this.sleep = None;
                        continue;
                    }
                    this.parts.push_front(Part::Wait(wait));
                    Poll::Pending
                }
                Some(Part::Stall) => {
                    this.parts.push_front(Part::Stall);
                    Poll::Pending
                }
                Some(Part::Reset) => Poll::Ready(Some(Err(io::ErrorKind::ConnectionReset.into()))),
                Some(Part::Poison) => panic!("a body that is not to be read was read"),
            };
        }
    }
}

/// The server's answer to one request.
#[derive(Clone, Debug)]
pub(super) enum Reply {
    Answer(u16, Vec<Part>),
    /// No answer, ever.
    Never,
    /// The connection is reset before an answer.
    Reset,
}

/// The answer to the `n`-th request, of this line.
type Replies = Arc<dyn Fn(usize, &str) -> Reply + Send + Sync>;

/// One request as the server saw it: when, from the start, and its method, path and query.
#[derive(Clone, PartialEq, Eq, Debug)]
pub(super) struct Seen {
    pub(super) at: Duration,
    pub(super) line: String,
}

/// The fake server: its client, the requests it saw, and when each answer's body was dropped.
type Fake = (Client, Arc<Mutex<Vec<Seen>>>, Arc<Mutex<Vec<Duration>>>);

fn fake(start: Instant, replies: Replies) -> Fake {
    let seen = Arc::new(Mutex::new(Vec::new()));
    let log = Arc::clone(&seen);
    let closed = Arc::new(Mutex::new(Vec::new()));
    let dropped = Arc::clone(&closed);
    let count = AtomicUsize::new(0);
    let service = tower::service_fn(move |request: http::Request<kube::client::Body>| {
        let n = count.fetch_add(1, Ordering::SeqCst);
        let uri = request.uri();
        let line = match uri.query() {
            Some(query) => format!("{} {}?{query}", request.method(), uri.path()),
            None => format!("{} {}", request.method(), uri.path()),
        };
        let reply = replies(n, &line);
        let closed = (start, Arc::clone(&dropped));
        log.lock().unwrap().push(Seen {
            at: Instant::now() - start,
            line,
        });
        async move {
            match reply {
                Reply::Answer(status, parts) => Ok(http::Response::builder()
                    .status(status)
                    .body(FakeBody {
                        parts: parts.into(),
                        sleep: None,
                        closed,
                    })
                    .unwrap()),
                Reply::Never => std::future::pending().await,
                Reply::Reset => Err(io::Error::from(io::ErrorKind::ConnectionReset)),
            }
        }
    });
    (Client::new(service, "default"), seen, closed)
}

// ---------------------------------------------------------------------------------------------
// The scripts.

/// What the server answers, in what scope, and until when the source runs.
pub(super) struct Script {
    scope: Namespaces,
    replies: Replies,
    until: Duration,
    take: Take,
}

/// What a run gave: each event with its time from the start, each request the server saw, and
/// when each body was dropped while the source ran.
#[derive(PartialEq, Debug)]
pub(super) struct Outcome {
    pub(super) events: Vec<(Duration, Event)>,
    pub(super) seen: Vec<Seen>,
    pub(super) closed: Vec<Duration>,
}

/// How the loop polls [`Source::next`].
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Mode {
    /// Awaited to its end.
    Straight,
    /// A new future for every poll, dropped after it.
    DroppedEachPoll,
    /// In a `select!` beside a 1 s timer, which drops it whenever the timer wins.
    Selected,
}

/// Runs `script` and gives its outcome. Every request seen is checked against the rules.
pub(super) async fn run(script: &Script, mode: Mode) -> Outcome {
    let start = Instant::now();
    let (client, seen, closed) = fake(start, Arc::clone(&script.replies));
    let mut source = Source::from_client(client, &script.scope);
    let end = start + script.until;
    let take = script.take;
    let mut events = Vec::new();
    loop {
        let next = match mode {
            Mode::Straight => timeout_at(end, source.next(take)).await.ok(),
            Mode::DroppedEachPoll => {
                let polled = poll_fn(|cx| {
                    let next = pin!(source.next(take));
                    next.poll(cx)
                });
                timeout_at(end, polled).await.ok()
            }
            Mode::Selected => {
                let tick = sleep_until(end.min(Instant::now() + Duration::from_secs(1)));
                tokio::select! {
                    biased;
                    event = source.next(take) => Some(event),
                    () = tick => {
                        if Instant::now() < end {
                            continue;
                        }
                        None
                    }
                }
            }
        };
        let Some(event) = next else { break };
        events.push((Instant::now() - start, event));
    }
    let seen = seen.lock().unwrap().clone();
    for request in &seen {
        assert!(RULES.contains(&rule(&request.line)), "{}", request.line);
    }
    let closed = closed.lock().unwrap().clone();
    drop(source);
    Outcome {
        events,
        seen,
        closed,
    }
}

const ALL: &str = "/apis/kausa.fedeam.com/v1alpha1/incidents";

fn in_namespace(namespace: &str) -> String {
    format!("/apis/kausa.fedeam.com/v1alpha1/namespaces/{namespace}/incidents")
}

fn list_line(path: &str, token: Option<&str>) -> String {
    match token {
        Some(token) => format!("GET {path}?&limit=10&continue={token}"),
        None => format!("GET {path}?&limit=10"),
    }
}

fn watch_line(path: &str, rv: u64) -> String {
    format!(
        "GET {path}?&watch=true&timeoutSeconds=290&allowWatchBookmarks=true&resourceVersion={rv}"
    )
}

fn data(bytes: &[u8]) -> Part {
    Part::Data(Bytes::copy_from_slice(bytes))
}

fn ok(parts: Vec<Part>) -> Reply {
    Reply::Answer(200, parts)
}

/// An answer whose body must not be read.
fn refused(status: u16) -> Reply {
    Reply::Answer(status, vec![Part::Poison])
}

/// A watch that stays open and silent.
fn open() -> Reply {
    ok(vec![Part::Stall])
}

fn seconds(n: u64) -> Duration {
    Duration::from_secs(n)
}

/// A script that answers its requests in order; any request past them gets a watch that stays
/// open, which the expected requests then show.
fn in_order(scope: Namespaces, until: u64, replies: Vec<Reply>) -> Script {
    Script {
        scope,
        replies: Arc::new(move |n, _| replies.get(n).cloned().unwrap_or_else(open)),
        until: seconds(until),
        take: Take::All,
    }
}

fn seen(requests: &[(u64, String)]) -> Vec<Seen> {
    requests
        .iter()
        .map(|(at, line)| Seen {
            at: seconds(*at),
            line: line.clone(),
        })
        .collect()
}

fn events(events: Vec<(u64, Event)>) -> Vec<(Duration, Event)> {
    events
        .into_iter()
        .map(|(at, event)| (seconds(at), event))
        .collect()
}

/// A body cut into writes of `size` bytes, with a yield between two.
fn writes(bytes: &[u8], size: usize) -> Vec<Part> {
    bytes
        .chunks(size)
        .flat_map(|chunk| [data(chunk), Part::Pause])
        .collect()
}

fn paged_across_namespaces() -> Script {
    let first = page(&[incident(SHOP, 1, 5, 1)], Some("abc"), Some(10));
    let second = page(&[incident(CART, 2, 6, 1)], None, Some(20));
    in_order(
        Namespaces::All,
        100,
        vec![
            ok(writes(&first, 100)),
            ok(writes(&second, 7)),
            ok(vec![
                data(&line("ADDED", &incident(SHOP, 3, 21, 1))),
                Part::Wait(seconds(10)),
                data(&bookmark(30)),
                Part::Stall,
            ]),
        ],
    )
}

fn in_each_listed_namespace() -> Script {
    Script {
        scope: Namespaces::Listed(vec![ns(SHOP), ns(CART)]),
        replies: Arc::new(|_, line| {
            if line == list_line(&in_namespace(SHOP), None) {
                ok(vec![data(&page(&[incident(SHOP, 1, 5, 1)], None, Some(7)))])
            } else if line == list_line(&in_namespace(CART), None) {
                ok(vec![
                    Part::Wait(seconds(2)),
                    data(&page(&[incident(CART, 2, 6, 1)], None, Some(9))),
                ])
            } else {
                open()
            }
        }),
        until: seconds(100),
        take: Take::All,
    }
}

fn a_watch_in_several_writes() -> Script {
    let a = line("ADDED", &incident(SHOP, 1, 21, 1));
    let b = line("MODIFIED", &incident(SHOP, 2, 22, 1));
    let (a1, a2) = a.split_at(a.len() / 2);
    let mut rest = a2.to_vec();
    rest.extend_from_slice(&b[..3]);
    in_order(
        Namespaces::All,
        100,
        vec![
            ok(vec![data(&page(&[], None, Some(20)))]),
            ok(vec![
                data(a1),
                Part::Wait(seconds(5)),
                data(&rest),
                Part::Pause,
                Part::Wait(seconds(3)),
                data(&b[3..]),
                Part::Stall,
            ]),
        ],
    )
}

fn the_server_closing_the_watch() -> Script {
    in_order(
        Namespaces::All,
        320,
        vec![
            ok(vec![data(&page(&[], None, Some(20)))]),
            // Closed early, after a bookmark: a restart from the bookmark.
            ok(vec![data(&bookmark(30)), Part::Wait(seconds(20))]),
            // Closed when the server's timeout is due: the renewal, from the last bookmark.
            ok(vec![Part::Wait(seconds(285)), data(&bookmark(40))]),
        ],
    )
}

fn a_reset_watch() -> Script {
    in_order(
        Namespaces::All,
        100,
        vec![
            ok(vec![data(&page(&[], None, Some(20)))]),
            ok(vec![
                data(&line("ADDED", &incident(SHOP, 1, 21, 1))),
                data(&line("DELETED", &incident(SHOP, 2, 22, 1))),
                Part::Reset,
            ]),
        ],
    )
}

fn not_installed() -> Script {
    in_order(
        Namespaces::All,
        100,
        vec![refused(404), ok(vec![data(&page(&[], None, Some(5)))])],
    )
}

fn refused_and_failed() -> Script {
    in_order(
        Namespaces::All,
        260,
        vec![
            refused(403),
            refused(500),
            Reply::Reset,
            Reply::Never,
            ok(vec![data(&page(&[], None, Some(5)))]),
        ],
    )
}

fn gone() -> Script {
    in_order(
        Namespaces::All,
        100,
        vec![
            ok(vec![data(&page(&[], Some("t1"), Some(10)))]),
            refused(410),
            ok(vec![data(&page(&[], None, Some(11)))]),
            // The rest of the frame after the `410` is never read, nor fed to the next list.
            ok(vec![
                data(&[expired(), line("ADDED", &incident(SHOP, 1, 13, 1))].concat()),
                Part::Poison,
            ]),
            ok(vec![data(&page(&[], None, Some(12)))]),
        ],
    )
}

fn a_failed_restart() -> Script {
    let error = line(
        "ERROR",
        &serde_json::json!({"kind": "Status", "code": 500, "reason": "InternalError"}),
    );
    in_order(
        Namespaces::All,
        100,
        vec![
            ok(vec![data(&page(&[], None, Some(20)))]),
            ok(vec![data(&error), Part::Poison]),
            refused(500),
            ok(vec![data(&page(&[], None, Some(21)))]),
        ],
    )
}

fn a_silent_watch() -> Script {
    in_order(
        Namespaces::All,
        340,
        vec![ok(vec![data(&page(&[], None, Some(20)))])],
    )
}

/// A watch fed one byte every 300 s, never a whole line.
fn a_watch_fed_a_byte_now_and_then() -> Script {
    let mut parts = Vec::new();
    for _ in 0..4 {
        parts.extend([data(b"{"), Part::Wait(seconds(300))]);
    }
    in_order(
        Namespaces::All,
        700,
        vec![ok(vec![data(&page(&[], None, Some(20)))]), ok(parts)],
    )
}

/// A list of 101 full pages while a decision runs: the last page's Incidents are dropped, and
/// the queue never empties.
fn an_overflow_while_deciding() -> Script {
    let mut replies: Vec<Reply> = (0..101_u64)
        .map(|p| {
            let items: Vec<Value> = (0..10)
                .map(|i| incident(SHOP, 10 * p + i, 10 * p + i + 1, 1))
                .collect();
            let token = (p < 100).then(|| format!("p{p}"));
            ok(vec![data(&page(&items, token.as_deref(), Some(2_000)))])
        })
        .collect();
    replies.push(open());
    replies.push(ok(vec![data(&page(&[], None, Some(2_000)))]));
    let mut script = in_order(Namespaces::All, 310, replies);
    script.take = Take::NoIncident;
    script
}

fn a_line_over_the_cap() -> Script {
    let big = serde_json::json!({"metadata": {"name": "x"}, "pad": "z".repeat(MAX_LINE_BYTES)});
    let mut body = line("ADDED", &big);
    body.extend(line("ADDED", &incident(SHOP, 1, 21, 1)));
    let mut parts: Vec<Part> = body.chunks(64 << 10).map(data).collect();
    parts.push(Part::Stall);
    in_order(
        Namespaces::All,
        100,
        vec![ok(vec![data(&page(&[], None, Some(20)))]), ok(parts)],
    )
}

fn no_incident_while_deciding() -> Script {
    let mut script = in_order(
        Namespaces::All,
        100,
        vec![ok(vec![data(&page(
            &[incident(SHOP, 1, 5, 1), incident(SHOP, 2, 6, 1)],
            None,
            Some(20),
        ))])],
    );
    script.take = Take::NoIncident;
    script
}

/// A script by its name.
pub(super) type Named = (&'static str, fn() -> Script);

/// Every script, for the cancel tests.
pub(super) const SCRIPTS: [Named; 14] = [
    ("paged across namespaces", paged_across_namespaces),
    ("in each listed namespace", in_each_listed_namespace),
    ("a watch in several writes", a_watch_in_several_writes),
    ("the server closing the watch", the_server_closing_the_watch),
    ("a reset watch", a_reset_watch),
    ("not installed", not_installed),
    ("refused and failed", refused_and_failed),
    ("gone", gone),
    ("a failed restart", a_failed_restart),
    ("a silent watch", a_silent_watch),
    (
        "a watch fed a byte now and then",
        a_watch_fed_a_byte_now_and_then,
    ),
    ("a line over the cap", a_line_over_the_cap),
    ("no incident while deciding", no_incident_while_deciding),
    ("an overflow while deciding", an_overflow_while_deciding),
];

// ---------------------------------------------------------------------------------------------
// The tests.

#[tokio::test(start_paused = true)]
async fn across_namespaces_the_list_is_paged_then_watched_from_its_resource_version() {
    let outcome = run(&paged_across_namespaces(), Mode::Straight).await;
    assert_eq!(
        outcome.seen,
        seen(&[
            (0, list_line(ALL, None)),
            (0, list_line(ALL, Some("abc"))),
            (0, watch_line(ALL, 20)),
        ])
    );
    assert_eq!(
        outcome.events,
        events(vec![
            (0, handed(&incident(SHOP, 1, 5, 1))),
            // Read in seven-byte writes: handed over while the rest of its page is read.
            (0, handed(&incident(CART, 2, 6, 1))),
            (0, Event::State(State::Ready)),
            (0, handed(&incident(SHOP, 3, 21, 1))),
        ])
    );
}

#[tokio::test(start_paused = true)]
async fn in_listed_namespaces_one_stream_each() {
    let outcome = run(&in_each_listed_namespace(), Mode::Straight).await;
    assert_eq!(
        outcome.seen,
        seen(&[
            (0, list_line(&in_namespace(SHOP), None)),
            (0, list_line(&in_namespace(CART), None)),
            (0, watch_line(&in_namespace(SHOP), 7)),
            (2, watch_line(&in_namespace(CART), 9)),
        ])
    );
    assert_eq!(
        outcome.events,
        events(vec![
            (0, handed(&incident(SHOP, 1, 5, 1))),
            (2, Event::State(State::Ready)),
            (2, handed(&incident(CART, 2, 6, 1))),
        ])
    );
}

#[tokio::test(start_paused = true)]
async fn a_line_written_in_several_writes_is_read_whole() {
    let outcome = run(&a_watch_in_several_writes(), Mode::Straight).await;
    assert_eq!(
        outcome.events,
        events(vec![
            (0, Event::State(State::Ready)),
            (5, handed(&incident(SHOP, 1, 21, 1))),
            (8, handed(&incident(SHOP, 2, 22, 1))),
        ])
    );
    assert_eq!(outcome.seen.len(), 2);
}

#[tokio::test(start_paused = true)]
async fn the_server_closing_the_watch_restarts_or_renews_it_from_the_last_resource_version() {
    let outcome = run(&the_server_closing_the_watch(), Mode::Straight).await;
    assert_eq!(
        outcome.seen,
        seen(&[
            (0, list_line(ALL, None)),
            (0, watch_line(ALL, 20)),
            (25, watch_line(ALL, 30)),
            (310, watch_line(ALL, 40)),
        ])
    );
    assert_eq!(
        outcome.events,
        events(vec![
            (0, Event::State(State::Ready)),
            (25, Event::Restarted)
        ])
    );
}

#[tokio::test(start_paused = true)]
async fn a_reset_watch_restarts_from_its_last_event() {
    let outcome = run(&a_reset_watch(), Mode::Straight).await;
    assert_eq!(
        outcome.seen,
        seen(&[
            (0, list_line(ALL, None)),
            (0, watch_line(ALL, 20)),
            (5, watch_line(ALL, 22)),
        ])
    );
    assert_eq!(
        outcome.events,
        events(vec![
            (0, Event::State(State::Ready)),
            (0, handed(&incident(SHOP, 1, 21, 1))),
            (5, Event::Restarted),
        ])
    );
}

#[tokio::test(start_paused = true)]
async fn not_installed_sends_nothing_for_the_retry_interval_then_one_list() {
    let outcome = run(&not_installed(), Mode::Straight).await;
    assert_eq!(
        outcome.seen,
        seen(&[
            (0, list_line(ALL, None)),
            (60, list_line(ALL, None)),
            (60, watch_line(ALL, 5)),
        ])
    );
    assert_eq!(
        outcome.events,
        events(vec![
            (0, Event::State(State::NotInstalled)),
            (60, Event::State(State::Ready)),
        ])
    );
}

#[tokio::test(start_paused = true)]
async fn forbidden_an_error_a_reset_and_a_timeout_each_wait_the_retry_interval() {
    let outcome = run(&refused_and_failed(), Mode::Straight).await;
    assert_eq!(
        outcome.seen,
        seen(&[
            (0, list_line(ALL, None)),
            (60, list_line(ALL, None)),
            (120, list_line(ALL, None)),
            (180, list_line(ALL, None)),
            (250, list_line(ALL, None)),
            (250, watch_line(ALL, 5)),
        ])
    );
    assert_eq!(
        outcome.events,
        events(vec![
            (0, Event::State(State::Forbidden)),
            (60, Event::State(State::Failing)),
            (120, Event::Relisted),
            (180, Event::Relisted),
            (250, Event::Relisted),
            (250, Event::State(State::Ready)),
        ])
    );
}

#[tokio::test(start_paused = true)]
async fn gone_on_a_continue_or_in_the_watch_lists_again() {
    let outcome = run(&gone(), Mode::Straight).await;
    assert_eq!(
        outcome.seen,
        seen(&[
            (0, list_line(ALL, None)),
            (0, list_line(ALL, Some("t1"))),
            (5, list_line(ALL, None)),
            (5, watch_line(ALL, 11)),
            (10, list_line(ALL, None)),
            (10, watch_line(ALL, 12)),
        ])
    );
    assert_eq!(
        outcome.events,
        events(vec![
            (5, Event::Relisted),
            (5, Event::State(State::Ready)),
            (10, Event::Relisted),
        ])
    );
    // Each body is let go once read to its end, the watch's at its `410`, not at the next list.
    assert_eq!(outcome.closed, [0, 0, 5, 5, 10].map(seconds));
}

#[tokio::test(start_paused = true)]
async fn a_restart_that_fails_at_once_relists_after_the_retry_interval() {
    let outcome = run(&a_failed_restart(), Mode::Straight).await;
    assert_eq!(
        outcome.seen,
        seen(&[
            (0, list_line(ALL, None)),
            (0, watch_line(ALL, 20)),
            (5, watch_line(ALL, 20)),
            (65, list_line(ALL, None)),
            (65, watch_line(ALL, 21)),
        ])
    );
    assert_eq!(
        outcome.events,
        events(vec![
            (0, Event::State(State::Ready)),
            (5, Event::Restarted),
            (5, Event::State(State::Failing)),
            (65, Event::Relisted),
            (65, Event::State(State::Ready)),
        ])
    );
}

#[tokio::test(start_paused = true)]
async fn a_renewal_counts_from_the_request_when_its_answer_is_read_late() {
    let script = in_order(
        Namespaces::All,
        300,
        vec![
            ok(vec![data(&page(
                &[incident(SHOP, 1, 5, 1)],
                None,
                Some(20),
            ))]),
            // The server ends the watch 290 s after its request, read 15 s after it.
            ok(vec![Part::Wait(seconds(275))]),
        ],
    );
    let start = Instant::now();
    let (client, log, _) = fake(start, Arc::clone(&script.replies));
    let mut source = Source::from_client(client, &script.scope);
    assert_eq!(source.next(Take::All).await, Event::State(State::Ready));
    // The watch is sent, and its answer not yet read, when the Incident is handed over.
    assert_eq!(
        source.next(Take::All).await,
        handed(&incident(SHOP, 1, 5, 1))
    );
    // The loop decides for 15 s, and only then reads the answer.
    sleep(seconds(15)).await;
    let rest = timeout_at(start + script.until, source.next(Take::All)).await;
    assert_eq!(rest.ok(), None, "a renewal, not a restart");
    assert_eq!(
        *log.lock().unwrap(),
        seen(&[
            (0, list_line(ALL, None)),
            (0, watch_line(ALL, 20)),
            (290, watch_line(ALL, 20)),
        ])
    );
}

#[tokio::test(start_paused = true)]
async fn a_silent_watch_is_renewed_at_its_lifetime() {
    let outcome = run(&a_silent_watch(), Mode::Straight).await;
    assert_eq!(
        outcome.seen,
        seen(&[
            (0, list_line(ALL, None)),
            (0, watch_line(ALL, 20)),
            (330, watch_line(ALL, 20)),
        ])
    );
    assert_eq!(
        outcome.events,
        events(vec![(0, Event::State(State::Ready))])
    );
}

#[tokio::test(start_paused = true)]
async fn a_watch_fed_a_byte_every_300_s_is_renewed_at_its_lifetime() {
    let outcome = run(&a_watch_fed_a_byte_now_and_then(), Mode::Straight).await;
    assert_eq!(
        outcome.seen,
        seen(&[
            (0, list_line(ALL, None)),
            (0, watch_line(ALL, 20)),
            (330, watch_line(ALL, 20)),
            (660, watch_line(ALL, 20)),
        ])
    );
    assert_eq!(
        outcome.events,
        events(vec![(0, Event::State(State::Ready))])
    );
}

#[tokio::test(start_paused = true)]
async fn a_watch_line_over_the_cap_is_reported_and_the_next_is_read() {
    let outcome = run(&a_line_over_the_cap(), Mode::Straight).await;
    assert_eq!(
        outcome.events,
        events(vec![
            (0, Event::State(State::Ready)),
            (
                0,
                Event::Ignored {
                    reason: Ignore::TooLarge,
                    at: None
                }
            ),
            (0, handed(&incident(SHOP, 1, 21, 1))),
        ])
    );
    assert_eq!(outcome.seen.len(), 2);
}

#[tokio::test(start_paused = true)]
async fn an_overflow_while_the_queue_never_empties_relists_at_the_bound() {
    let outcome = run(&an_overflow_while_deciding(), Mode::Straight).await;
    let mut expected: Vec<(u64, Event)> = vec![(0, Event::Overflow); 10];
    expected.push((0, Event::State(State::Ready)));
    expected.push((300, Event::Relisted));
    assert_eq!(outcome.events, events(expected));
    let mut lines: Vec<(u64, String)> = vec![(0, list_line(ALL, None))];
    lines.extend((0..100).map(|p| (0, list_line(ALL, Some(&format!("p{p}"))))));
    lines.push((0, watch_line(ALL, 2_000)));
    lines.push((300, list_line(ALL, None)));
    lines.push((300, watch_line(ALL, 2_000)));
    assert_eq!(outcome.seen, seen(&lines));
}

#[tokio::test(start_paused = true)]
async fn while_a_decision_runs_the_incidents_wait_in_the_queue() {
    let outcome = run(&no_incident_while_deciding(), Mode::Straight).await;
    assert_eq!(
        outcome.events,
        events(vec![(0, Event::State(State::Ready))])
    );
    assert_eq!(
        outcome.seen,
        seen(&[(0, list_line(ALL, None)), (0, watch_line(ALL, 20))])
    );
}

#[tokio::test(start_paused = true)]
async fn the_source_spawns_nothing() {
    let tasks = || {
        tokio::runtime::Handle::current()
            .metrics()
            .num_alive_tasks()
    };
    let script = paged_across_namespaces();
    let start = Instant::now();
    // The client's buffer worker, which kube spawns when the client is built.
    let (client, _, _) = fake(start, Arc::clone(&script.replies));
    let with_client = tasks();
    let mut source = Source::from_client(client, &script.scope);
    let mut events = 0;
    while timeout_at(start + script.until, source.next(Take::All))
        .await
        .is_ok()
    {
        events += 1;
        assert_eq!(tasks(), with_client);
    }
    assert_eq!(events, 4);
    assert_eq!(tasks(), with_client);
}
