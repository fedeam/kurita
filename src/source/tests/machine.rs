//! The machine alone, pure: every transition of a stream, the watch's events, the queue, and the
//! state of every stream together. Every instant is given; no runtime, no clock.

use std::time::Duration;

use serde_json::json;
use tokio::time::Instant;

use super::super::machine::{Machine, Queue, Request};
use super::*;

const S: Duration = Duration::from_secs(1);

/// A machine and the time it is told.
struct Run {
    machine: Machine,
    now: Instant,
}

fn list() -> Option<Request> {
    Some(Request::List { token: None })
}

fn next_page(token: &str) -> Option<Request> {
    Some(Request::List {
        token: Some(token.to_owned()),
    })
}

fn watch(rv: u64) -> Option<Request> {
    Some(Request::Watch {
        resource_version: rv.to_string(),
    })
}

impl Run {
    fn all() -> Run {
        Run::of(vec![None])
    }

    fn of(namespaces: Vec<Option<Namespace>>) -> Run {
        Run {
            machine: Machine::new(namespaces),
            now: Instant::now(),
        }
    }

    fn after(&mut self, by: Duration) -> &mut Run {
        self.now += by;
        self
    }

    /// The request stream 0 sends now, if any.
    fn ask(&mut self) -> Option<Request> {
        self.ask_of(0)
    }

    fn ask_of(&mut self, stream: usize) -> Option<Request> {
        self.machine.start(stream, self.now).map(|ask| ask.request)
    }

    fn answer(&mut self, status: u16) {
        self.answer_of(0, status);
    }

    fn answer_of(&mut self, stream: usize, status: u16) {
        assert!(self.machine.in_flight(stream).is_some());
        self.machine.answered(stream, status, self.now);
    }

    /// Feeds `bytes` to stream 0 as one frame, as the adapter does: until all is taken or the
    /// stream stops reading.
    fn body(&mut self, bytes: &[u8]) {
        self.body_of(0, bytes);
    }

    fn body_of(&mut self, stream: usize, bytes: &[u8]) {
        let mut rest = bytes;
        while !rest.is_empty() && self.machine.reading(stream) {
            let taken = self.machine.read(stream, rest, self.now);
            rest = &rest[taken..];
        }
    }

    fn end(&mut self) {
        self.machine.ended(0, self.now);
    }

    /// The notices waiting.
    fn notices(&mut self) -> Vec<Event> {
        std::iter::from_fn(|| self.machine.notice()).collect()
    }

    /// The Incidents waiting.
    fn incidents(&mut self) -> Vec<Parsed> {
        std::iter::from_fn(|| self.machine.incident()).collect()
    }

    /// A list of one page with `items` at `rv`: stream 0 watches from it.
    fn listed(&mut self, items: &[Value], rv: u64) {
        assert_eq!(self.ask(), list());
        self.answer(200);
        self.body(&page(items, None, Some(rv)));
        self.end();
    }

    /// A list, then the watch's answer: stream 0 reads its watch.
    fn watching(&mut self, rv: u64) {
        self.listed(&[], rv);
        assert_eq!(self.ask(), watch(rv));
        self.answer(200);
    }

    fn expire(&mut self) {
        let deadline = self.machine.deadline(0).expect("a deadline");
        self.now = self.now.max(deadline);
        self.machine.expired(0, self.now);
    }
}

// ---------------------------------------------------------------------------------------------
// The list.

#[test]
fn the_first_list_is_not_a_relist_and_ready_comes_after_its_last_page() {
    let mut run = Run::all();
    assert_eq!(run.ask(), list());
    assert_eq!(run.ask(), None, "sent once");
    run.answer(200);
    let first = incident(SHOP, 1, 10, 1);
    run.body(&page(std::slice::from_ref(&first), Some("abc"), Some(10)));
    run.end();
    assert_eq!(run.notices(), []);
    assert_eq!(run.ask(), next_page("abc"));
    run.answer(200);
    let second = incident(CART, 2, 11, 1);
    run.body(&page(std::slice::from_ref(&second), None, Some(20)));
    run.end();
    assert_eq!(run.notices(), [Event::State(State::Ready)]);
    assert_eq!(run.incidents(), [parsed(&first), parsed(&second)]);
    assert_eq!(run.ask(), watch(20));
}

#[test]
fn not_installed_waits_the_retry_interval_and_lists_again() {
    let mut run = Run::all();
    run.ask();
    run.answer(404);
    assert_eq!(run.notices(), [Event::State(State::NotInstalled)]);
    assert_eq!(run.machine.in_flight(0), None);
    run.after(RETRY_INTERVAL - S);
    assert_eq!(run.ask(), None, "nothing sent before the interval");
    run.after(S);
    assert_eq!(run.ask(), list());
    assert_eq!(run.notices(), [], "the list after a 404 is not a relist");
}

#[test]
fn forbidden_is_its_own_state_with_the_same_wait() {
    let mut run = Run::all();
    run.ask();
    run.answer(403);
    assert_eq!(run.notices(), [Event::State(State::Forbidden)]);
    run.after(RETRY_INTERVAL - S);
    assert_eq!(run.ask(), None);
    run.after(S);
    assert_eq!(run.ask(), list());
    assert_eq!(run.notices(), [], "the list after a 403 is not a relist");
}

#[test]
fn a_list_that_fails_is_failing_and_retried_after_the_interval() {
    let failures: [fn(&mut Run); 5] = [
        |run| run.answer(500),
        |run| run.answer(401),
        |run| run.answer(429),
        |run| run.expire(),
        |run| {
            run.answer(200);
            run.machine.broke(0, run.now);
        },
    ];
    for (n, fail) in failures.into_iter().enumerate() {
        let mut run = Run::all();
        run.ask();
        fail(&mut run);
        assert_eq!(run.notices(), [Event::State(State::Failing)], "{n}");
        run.after(RETRY_INTERVAL - S);
        assert_eq!(run.ask(), None, "{n}");
        run.after(S);
        assert_eq!(run.ask(), list(), "{n}");
    }
}

#[test]
fn a_timeout_counts_from_the_request_for_the_answer_and_its_body() {
    let mut run = Run::all();
    run.ask();
    assert_eq!(run.machine.deadline(0), Some(run.now + PAGE_TIMEOUT));
    run.after(PAGE_TIMEOUT - S);
    run.answer(200);
    assert_eq!(run.machine.deadline(0), Some(run.now + S));
}

#[test]
fn gone_on_a_continue_lists_again_after_the_restart_wait() {
    let mut run = Run::all();
    run.ask();
    run.answer(200);
    run.body(&page(&[], Some("abc"), Some(10)));
    run.end();
    assert_eq!(run.ask(), next_page("abc"));
    run.answer(410);
    assert_eq!(run.notices(), [], "not a failure");
    run.after(RESTART_WAIT - S);
    assert_eq!(run.ask(), None);
    run.after(S);
    assert_eq!(run.ask(), list());
    assert_eq!(run.notices(), [Event::Relisted]);
}

/// A list of `pages` pages, each but the last with a `continue` when `more` is false; every one
/// with a `continue` when it is true.
fn paged(run: &mut Run, pages: usize, more: bool) {
    for n in 1..=pages {
        let expected = match n {
            1 => list(),
            n => next_page(&format!("p{}", n - 1)),
        };
        assert_eq!(run.ask(), expected, "page {n}");
        run.answer(200);
        let token = (more || n < pages).then(|| format!("p{n}"));
        run.body(&page(&[], token.as_deref(), Some(10)));
        run.end();
    }
}

#[test]
fn a_list_of_as_many_pages_as_the_cap_ends_ready() {
    let mut run = Run::all();
    paged(&mut run, MAX_PAGES, false);
    assert_eq!(run.notices(), [Event::State(State::Ready)]);
    assert_eq!(run.ask(), watch(10));
}

#[test]
fn a_list_with_a_page_past_the_cap_fails_without_asking_it() {
    let mut run = Run::all();
    paged(&mut run, MAX_PAGES, true);
    assert_eq!(run.notices(), [Event::State(State::Failing)]);
    assert_eq!(run.ask(), None, "the page after the cap is not asked");
    run.after(RETRY_INTERVAL - S);
    assert_eq!(run.ask(), None);
    run.after(S);
    assert_eq!(run.ask(), list(), "a list from its first page");
}

#[test]
fn gone_on_the_first_page_is_a_failure() {
    let mut run = Run::all();
    run.ask();
    run.answer(410);
    assert_eq!(run.notices(), [Event::State(State::Failing)]);
}

#[test]
fn a_page_that_is_not_the_list_asked_for_fails_the_list() {
    let other = json!({"apiVersion": API_VERSION, "kind": "Incident",
        "metadata": {"namespace": CART, "name": "x"}});
    let eleven: Vec<Value> = (0..11).map(|n| incident(SHOP, n, n, 1)).collect();
    let bodies: Vec<Vec<u8>> = vec![
        b"[]".to_vec(),
        concat!(
            r#"{"apiVersion":"v1","kind":"IncidentList","#,
            r#""metadata":{"resourceVersion":"1"},"items":[]}"#
        )
        .into(),
        concat!(
            r#"{"apiVersion":"kausa.fedeam.com/v1alpha1","kind":"PodList","#,
            r#""metadata":{"resourceVersion":"1"}}"#
        )
        .into(),
        concat!(
            r#"{"apiVersion":"kausa.fedeam.com/v1alpha1","#,
            r#""metadata":{"resourceVersion":"1"}}"#
        )
        .into(),
        page(&[], None, None),
        concat!(
            r#"{"apiVersion":"kausa.fedeam.com/v1alpha1","kind":"IncidentList","#,
            r#""metadata":{"resourceVersion":"1x"}}"#
        )
        .into(),
        concat!(
            r#"{"apiVersion":"kausa.fedeam.com/v1alpha1","kind":"IncidentList","#,
            r#""metadata":{"continue":"a b"}}"#
        )
        .into(),
        concat!(
            r#"{"apiVersion":"kausa.fedeam.com/v1alpha1","kind":"IncidentList","#,
            r#""items":[{"a":}]}"#
        )
        .into(),
        page(&eleven, None, Some(1)),
        page(&[other], None, Some(1)),
    ];
    for (n, body) in bodies.iter().enumerate() {
        let mut run = Run::of(vec![Some(ns(SHOP))]);
        run.ask();
        run.answer(200);
        run.body(body);
        if run.machine.reading(0) {
            run.end();
        }
        assert_eq!(run.notices(), [Event::State(State::Failing)], "{n}");
        assert_eq!(run.ask(), None, "{n}");
    }
}

#[test]
fn across_namespaces_an_item_of_any_namespace_is_read() {
    let mut run = Run::all();
    run.listed(&[incident(SHOP, 1, 1, 1), incident(CART, 2, 2, 1)], 5);
    assert_eq!(run.incidents().len(), 2);
}

#[test]
fn a_page_over_its_cap_fails_the_list() {
    let mut run = Run::all();
    run.ask();
    run.answer(200);
    // A skipped value as long as the cap: nothing of it is held.
    let head = br#"{"kind":"IncidentList","x":""#;
    run.body(head);
    let chunk = vec![b'a'; 1 << 20];
    let mut left = MAX_PAGE_BYTES - head.len();
    while left > 0 {
        let size = left.min(chunk.len());
        run.body(&chunk[..size]);
        left -= size;
        assert!(run.machine.held(0) <= MAX_FIELD_BYTES);
    }
    assert!(run.machine.reading(0), "at the cap");
    run.body(b"a");
    assert!(!run.machine.reading(0));
    assert_eq!(run.notices(), [Event::State(State::Failing)]);
}

#[test]
fn an_item_over_the_cap_is_too_large_and_the_list_goes_on() {
    let mut run = Run::all();
    run.ask();
    run.answer(200);
    let big = json!({"metadata": {"name": "x"}, "pad": "z".repeat(MAX_LINE_BYTES)});
    let good = incident(SHOP, 1, 1, 1);
    let body = page(&[big, good.clone()], None, Some(3));
    for chunk in body.chunks(64 << 10) {
        run.body(chunk);
        assert!(run.machine.held(0) <= MAX_LINE_BYTES);
    }
    run.end();
    assert_eq!(
        run.notices(),
        [
            Event::Ignored {
                reason: Ignore::TooLarge,
                at: None
            },
            Event::State(State::Ready)
        ]
    );
    assert_eq!(run.incidents(), [parsed(&good)]);
}

#[test]
fn an_incident_at_the_depth_cap_is_handed_over_from_a_list_and_a_watch() {
    let mut run = Run::all();
    let listed = nested_incident(1, 5, MAX_DEPTH);
    run.listed(std::slice::from_ref(&listed), 10);
    assert_eq!(run.notices(), [Event::State(State::Ready)]);
    assert_eq!(run.ask(), watch(10));
    run.answer(200);
    let watched = nested_incident(2, 11, MAX_DEPTH);
    run.body(&line("ADDED", &watched));
    assert_eq!(run.incidents(), [parsed(&listed), parsed(&watched)]);
    assert!(run.machine.reading(0));
}

#[test]
fn an_item_nested_past_the_cap_is_too_large_and_the_list_goes_on() {
    for depth in [MAX_DEPTH + 1, 200] {
        let mut run = Run::all();
        let good = incident(SHOP, 2, 6, 1);
        run.listed(&[nested_incident(1, 5, depth), good.clone()], 10);
        assert_eq!(
            run.notices(),
            [
                Event::Ignored {
                    reason: Ignore::TooLarge,
                    at: None
                },
                Event::State(State::Ready)
            ],
            "{depth}"
        );
        assert_eq!(run.incidents(), [parsed(&good)], "{depth}");
        assert_eq!(run.ask(), watch(10), "{depth}");
    }
}

#[test]
fn an_item_that_is_not_json_still_fails_the_list() {
    let mut run = Run::all();
    run.ask();
    run.answer(200);
    let mut body = br#"{"kind":"IncidentList","apiVersion":""#.to_vec();
    body.extend(API_VERSION.as_bytes());
    body.extend(br#"","metadata":{"resourceVersion":"10"},"items":[{"a" 1}]}"#);
    run.body(&body);
    run.end();
    assert_eq!(run.notices(), [Event::State(State::Failing)]);
}

#[test]
fn an_item_over_the_heap_budget_is_too_large() {
    let mut run = Run::all();
    run.listed(&[over_budget()], 3);
    assert_eq!(
        run.notices(),
        [
            Event::Ignored {
                reason: Ignore::TooLarge,
                at: None
            },
            Event::State(State::Ready)
        ]
    );
}

/// An object under [`MAX_LINE_BYTES`] whose JSON value is over the heap budget: many small
/// objects, each a B-tree node.
fn over_budget() -> Value {
    let small: Vec<Value> = (0..20_000).map(|_| json!({"a": 0})).collect();
    let value = json!({"apiVersion": API_VERSION, "kind": "Incident", "spec": small});
    assert!(serde_json::to_vec(&value).unwrap().len() < MAX_LINE_BYTES);
    value
}

#[test]
fn an_ignored_item_is_reported_with_its_name() {
    let mut run = Run::all();
    run.listed(&[unknown_detection(SHOP, 1, 1)], 3);
    let notices = run.notices();
    let Event::Ignored {
        reason: Ignore::Parse(crate::incidents::Reason::Vocabulary),
        at: Some((namespace, name)),
    } = &notices[0]
    else {
        panic!("{notices:?}");
    };
    assert_eq!(
        (namespace.as_str(), name.as_str()),
        (SHOP, incident_name(1).as_str())
    );
}

// ---------------------------------------------------------------------------------------------
// The watch.

#[test]
fn added_and_modified_are_handed_over_and_move_the_resource_version() {
    let mut run = Run::all();
    run.watching(10);
    let first = incident(SHOP, 1, 11, 1);
    let second = incident(SHOP, 2, 12, 1);
    run.body(&line("ADDED", &first));
    run.body(&line("MODIFIED", &second));
    assert_eq!(run.incidents(), [parsed(&first), parsed(&second)]);
    run.machine.broke(0, run.now);
    run.after(RESTART_WAIT);
    assert_eq!(run.ask(), watch(12));
}

#[test]
fn deleted_is_not_handed_over_but_moves_the_resource_version() {
    let mut run = Run::all();
    run.watching(10);
    run.notices();
    run.body(&line("DELETED", &incident(SHOP, 1, 15, 1)));
    assert_eq!(run.incidents(), []);
    assert_eq!(run.notices(), []);
    run.machine.broke(0, run.now);
    run.after(RESTART_WAIT);
    assert_eq!(run.ask(), watch(15));
}

#[test]
fn a_bookmark_only_moves_the_resource_version() {
    let mut run = Run::all();
    run.watching(10);
    run.notices();
    run.body(&bookmark(30));
    assert_eq!(run.incidents(), []);
    assert_eq!(run.notices(), []);
    run.machine.broke(0, run.now);
    run.after(RESTART_WAIT);
    assert_eq!(run.ask(), watch(30));
}

#[test]
fn an_object_without_a_valid_resource_version_keeps_the_last() {
    let mut run = Run::all();
    run.watching(10);
    let mut odd = incident(SHOP, 1, 1, 1);
    odd["metadata"]["resourceVersion"] = json!("12a");
    run.body(&line("ADDED", &odd));
    assert_eq!(run.incidents().len(), 1);
    run.machine.broke(0, run.now);
    run.after(RESTART_WAIT);
    assert_eq!(run.ask(), watch(10));
}

#[test]
fn gone_in_the_watch_lists_again_after_the_restart_wait() {
    let mut run = Run::all();
    run.watching(10);
    run.notices();
    run.body(&expired());
    assert!(!run.machine.reading(0));
    run.after(RESTART_WAIT - S);
    assert_eq!(run.ask(), None);
    run.after(S);
    assert_eq!(run.ask(), list());
    assert_eq!(run.notices(), [Event::Relisted]);
}

/// The lines that end a watch, and restart it from the last `resourceVersion`.
fn bad_lines() -> Vec<Vec<u8>> {
    let status = json!({"kind": "Status", "code": 500, "reason": "InternalError"});
    vec![
        line("ERROR", &status),
        line("ERROR", &json!({"kind": "Status", "code": "410"})),
        line("SOMETHING", &incident(SHOP, 1, 50, 1)),
        line("ADDED", &json!("not an object")),
        br#"{"type":"ADDED"}"#.iter().chain(b"\n").copied().collect(),
        b"[1,2]\n".to_vec(),
        b"null\n".to_vec(),
        b"\n".to_vec(),
        b"{\"type\":\"ADDED\",\"object\":{}}{}\n".to_vec(),
        b"{\"type\":\"ADDED\",\"object\":\n".to_vec(),
        b"\xff\xfe\n".to_vec(),
        "[".repeat(1_000)
            .into_bytes()
            .into_iter()
            .chain(*b"\n")
            .collect(),
        line(
            "BOOKMARK",
            &json!({"metadata": {"resourceVersion": "none"}}),
        ),
    ]
}

#[test]
fn any_other_line_ends_the_watch_and_restarts_it_from_the_last_resource_version() {
    for (n, bad) in bad_lines().iter().enumerate() {
        let mut run = Run::all();
        run.watching(10);
        run.notices();
        run.body(&bookmark(20));
        run.body(bad);
        assert!(!run.machine.reading(0), "{n}");
        assert_eq!(run.incidents(), [], "{n}");
        run.after(RESTART_WAIT - S);
        assert_eq!(run.ask(), None, "{n}");
        run.after(S);
        assert_eq!(run.ask(), watch(20), "{n}");
        assert_eq!(run.notices(), [Event::Restarted], "{n}");
    }
}

#[test]
fn a_restart_that_fails_before_any_event_relists_after_the_interval() {
    let mut run = Run::all();
    run.watching(10);
    run.notices();
    run.body(&bad_lines()[0]);
    run.after(RESTART_WAIT);
    assert_eq!(run.ask(), watch(10));
    run.answer(200);
    run.body(&bad_lines()[0]);
    assert_eq!(
        run.notices(),
        [Event::Restarted, Event::State(State::Failing)]
    );
    run.after(RETRY_INTERVAL - S);
    assert_eq!(run.ask(), None);
    run.after(S);
    assert_eq!(run.ask(), list());
    assert_eq!(run.notices(), [Event::Relisted]);
}

#[test]
fn a_restart_whose_answer_fails_relists_too() {
    let mut run = Run::all();
    run.watching(10);
    run.notices();
    run.machine.broke(0, run.now);
    run.after(RESTART_WAIT);
    assert_eq!(run.ask(), watch(10));
    run.answer(500);
    assert_eq!(
        run.notices(),
        [Event::Restarted, Event::State(State::Failing)]
    );
}

#[test]
fn a_restart_that_read_an_event_restarts_again() {
    let mut run = Run::all();
    run.watching(10);
    run.notices();
    run.machine.broke(0, run.now);
    run.after(RESTART_WAIT);
    assert_eq!(run.ask(), watch(10));
    run.answer(200);
    run.body(&bookmark(11));
    run.machine.broke(0, run.now);
    run.after(RESTART_WAIT);
    assert_eq!(run.ask(), watch(11));
    assert_eq!(run.notices(), [Event::Restarted, Event::Restarted]);
}

#[test]
fn the_server_s_own_end_renews_the_watch_at_once() {
    let mut run = Run::all();
    run.watching(10);
    run.notices();
    run.body(&bookmark(12));
    run.after(RENEWAL_AFTER);
    run.end();
    assert_eq!(run.ask(), watch(12));
    assert_eq!(run.notices(), [], "a renewal is not a restart");
}

#[test]
fn a_renewal_counts_from_the_request_not_from_its_answer() {
    let mut run = Run::all();
    run.listed(&[], 10);
    run.notices();
    assert_eq!(run.ask(), watch(10));
    // The answer is read 15 s after the request; the server ends the watch 290 s after it.
    run.after(15 * S);
    run.answer(200);
    run.after(275 * S);
    run.end();
    assert_eq!(run.ask(), watch(10), "at once");
    assert_eq!(run.notices(), [], "a renewal is not a restart");
}

#[test]
fn an_early_end_or_an_end_mid_line_restarts() {
    for (wait, tail) in [
        (RENEWAL_AFTER - S, &b""[..]),
        (RENEWAL_AFTER, b"{\"type\":"),
    ] {
        let mut run = Run::all();
        run.watching(10);
        run.notices();
        run.body(tail);
        run.after(wait);
        run.end();
        assert_eq!(run.ask(), None);
        run.after(RESTART_WAIT);
        assert_eq!(run.ask(), watch(10));
        assert_eq!(run.notices(), [Event::Restarted]);
        // The new watch reads from a clean line: nothing of the old one's is kept.
        run.answer(200);
        let good = incident(SHOP, 1, 11, 1);
        run.body(&line("ADDED", &good));
        assert_eq!(run.incidents(), [parsed(&good)]);
        assert!(run.machine.reading(0));
    }
}

#[test]
fn a_list_cut_mid_page_lists_again_from_a_clean_page() {
    let mut run = Run::all();
    run.ask();
    run.answer(200);
    let body = page(&[incident(SHOP, 1, 1, 1)], None, Some(5));
    run.body(&body[..body.len() / 2]);
    run.machine.broke(0, run.now);
    assert_eq!(run.notices(), [Event::State(State::Failing)]);
    run.after(RETRY_INTERVAL);
    run.listed(&[incident(SHOP, 2, 2, 1)], 6);
    assert_eq!(run.notices(), [Event::Relisted, Event::State(State::Ready)]);
    assert_eq!(run.incidents(), [parsed(&incident(SHOP, 2, 2, 1))]);
}

/// `bytes` fed in 64 KiB frames, the stream's buffers together never over one piece's cap.
fn fed_within_one_cap(run: &mut Run, bytes: &[u8]) {
    for chunk in bytes.chunks(64 << 10) {
        run.body(chunk);
        assert!(run.machine.held(0) <= MAX_LINE_BYTES);
    }
}

/// The first `len` bytes of a watch line, with no newline.
fn line_head(len: usize) -> Vec<u8> {
    let mut bytes = br#"{"type":"ADDED","object":{"pad":""#.to_vec();
    bytes.resize(len, b'z');
    bytes
}

/// The first `len` bytes of a page whose first item is a long one.
fn page_head(len: usize) -> Vec<u8> {
    let mut bytes = br#"{"kind":"IncidentList","items":[{"pad":""#.to_vec();
    bytes.resize(len, b'z');
    bytes
}

#[test]
fn a_watch_cut_in_a_long_line_then_a_list_with_a_long_item_hold_one_cap() {
    let mut run = Run::all();
    run.watching(10);
    run.machine.broke(0, run.now);
    run.after(RESTART_WAIT);
    assert_eq!(run.ask(), watch(10));
    run.answer(200);
    // The restart is cut before any event, inside a line at the cap: the stream lists.
    fed_within_one_cap(&mut run, &line_head(MAX_LINE_BYTES));
    assert_eq!(run.machine.held(0), MAX_LINE_BYTES);
    run.machine.broke(0, run.now);
    run.after(RETRY_INTERVAL);
    assert_eq!(run.ask(), list());
    assert_eq!(
        run.machine.held(0),
        0,
        "the line is dropped when the list starts"
    );
    run.answer(200);
    fed_within_one_cap(&mut run, &page_head(MAX_LINE_BYTES));
    assert!(run.machine.reading(0));
}

#[test]
fn a_list_with_a_long_item_then_a_watch_cut_in_a_long_line_hold_one_cap() {
    let mut run = Run::all();
    run.ask();
    run.answer(200);
    // A page cut inside an item near the cap, then a whole list, then its watch.
    fed_within_one_cap(&mut run, &page_head(MAX_LINE_BYTES));
    run.machine.broke(0, run.now);
    run.after(RETRY_INTERVAL);
    assert_eq!(run.ask(), list());
    assert_eq!(
        run.machine.held(0),
        0,
        "the item is dropped when the list starts"
    );
    run.answer(200);
    run.body(&page(&[], None, Some(10)));
    run.end();
    assert_eq!(run.ask(), watch(10));
    run.answer(200);
    fed_within_one_cap(&mut run, &line_head(MAX_LINE_BYTES));
    assert_eq!(run.machine.held(0), MAX_LINE_BYTES);
    run.machine.broke(0, run.now);
    run.after(RESTART_WAIT);
    assert_eq!(run.ask(), watch(10));
    assert_eq!(
        run.machine.held(0),
        0,
        "the line is dropped when the watch starts"
    );
}

#[test]
fn a_watch_open_past_its_lifetime_is_renewed_however_it_is_fed() {
    let mut run = Run::all();
    run.watching(10);
    run.notices();
    let sent = run.now;
    assert_eq!(run.machine.deadline(0), Some(sent + WATCH_LIFETIME));
    // A byte now and then does not move the bound: it runs from the request.
    run.after(300 * S);
    run.body(&bookmark(11));
    run.body(b"{\"type\":");
    assert_eq!(run.machine.deadline(0), Some(sent + WATCH_LIFETIME));
    run.after(WATCH_LIFETIME - 300 * S);
    run.expire();
    assert!(!run.machine.reading(0));
    assert_eq!(run.machine.held(0), 0, "the partial line is dropped");
    assert_eq!(
        run.ask(),
        watch(11),
        "at once, from the last resourceVersion"
    );
    assert_eq!(run.notices(), [], "not a restart");
    run.answer(200);
    run.body(&bookmark(12));
    run.after(RENEWAL_AFTER);
    run.end();
    assert_eq!(run.ask(), watch(12), "the next watch reads its own lines");
    assert_eq!(run.notices(), []);
}

#[test]
fn a_silent_watch_is_renewed_at_its_lifetime() {
    let mut run = Run::all();
    run.watching(10);
    run.notices();
    run.after(WATCH_LIFETIME - S);
    assert_eq!(run.ask(), None);
    run.after(S);
    run.expire();
    assert_eq!(run.ask(), watch(10));
    assert_eq!(run.notices(), []);
}

#[test]
fn the_watch_s_answer() {
    let cases = [
        (404, Some(State::NotInstalled), RETRY_INTERVAL, list(), None),
        (403, Some(State::Forbidden), RETRY_INTERVAL, list(), None),
        (410, None, RESTART_WAIT, list(), Some(Event::Relisted)),
        (500, None, RESTART_WAIT, watch(10), Some(Event::Restarted)),
        (429, None, RESTART_WAIT, watch(10), Some(Event::Restarted)),
    ];
    for (status, state, wait, then, event) in cases {
        let mut run = Run::all();
        run.listed(&[], 10);
        run.notices();
        assert_eq!(run.ask(), watch(10));
        assert_eq!(run.machine.deadline(0), Some(run.now + HEAD_TIMEOUT));
        run.answer(status);
        assert_eq!(
            run.notices(),
            state.map(Event::State).into_iter().collect::<Vec<_>>(),
            "{status}"
        );
        run.after(wait - S);
        assert_eq!(run.ask(), None, "{status}");
        run.after(S);
        assert_eq!(run.ask(), then, "{status}");
        assert_eq!(
            run.notices(),
            event.into_iter().collect::<Vec<_>>(),
            "{status}"
        );
    }
}

#[test]
fn not_installed_is_reached_from_any_state() {
    let mut run = Run::all();
    run.watching(10);
    assert_eq!(run.notices(), [Event::State(State::Ready)]);
    run.machine.broke(0, run.now);
    run.after(RESTART_WAIT);
    run.ask();
    run.answer(403);
    assert_eq!(
        run.notices(),
        [Event::Restarted, Event::State(State::Forbidden)]
    );
    run.after(RETRY_INTERVAL);
    run.ask();
    run.answer(404);
    assert_eq!(run.notices(), [Event::State(State::NotInstalled)]);
}

#[test]
fn a_watch_line_over_the_cap_is_too_large_and_the_next_one_is_read() {
    let mut run = Run::all();
    run.watching(10);
    run.notices();
    let big = json!({"metadata": {"name": "x"}, "pad": "z".repeat(MAX_LINE_BYTES)});
    let good = incident(SHOP, 1, 11, 1);
    let mut body = line("ADDED", &big);
    body.extend(line("ADDED", &good));
    for chunk in body.chunks(100_000) {
        run.body(chunk);
        assert!(run.machine.held(0) <= MAX_LINE_BYTES);
    }
    assert_eq!(
        run.notices(),
        [Event::Ignored {
            reason: Ignore::TooLarge,
            at: None
        }]
    );
    assert_eq!(run.incidents(), [parsed(&good)]);
    assert!(run.machine.reading(0));
}

#[test]
fn a_watch_line_nested_past_the_cap_is_too_large_and_the_watch_goes_on() {
    for depth in [MAX_DEPTH + 1, 200] {
        let mut run = Run::all();
        run.watching(10);
        run.notices();
        run.body(&line("ADDED", &nested_incident(1, 11, depth)));
        assert_eq!(
            run.notices(),
            [Event::Ignored {
                reason: Ignore::TooLarge,
                at: None
            }],
            "{depth}"
        );
        assert!(run.machine.reading(0), "{depth}: no restart");
        let good = incident(SHOP, 2, 12, 1);
        run.body(&line("ADDED", &good));
        assert_eq!(run.incidents(), [parsed(&good)], "{depth}");
        // As any line too large, it does not move the resourceVersion.
        let mut run = Run::all();
        run.watching(10);
        run.notices();
        run.body(&line("ADDED", &nested_incident(1, 11, depth)));
        run.machine.broke(0, run.now);
        run.after(RESTART_WAIT);
        assert_eq!(run.ask(), watch(10), "{depth}");
    }
}

#[test]
fn a_watch_line_over_the_heap_budget_is_too_large() {
    let mut run = Run::all();
    run.watching(10);
    run.notices();
    run.body(&line("ADDED", &over_budget()));
    assert_eq!(
        run.notices(),
        [Event::Ignored {
            reason: Ignore::TooLarge,
            at: None
        }]
    );
    assert!(run.machine.reading(0));
}

#[test]
fn in_a_namespace_an_object_of_another_ends_the_watch() {
    let mut run = Run::of(vec![Some(ns(SHOP))]);
    run.watching(10);
    run.notices();
    run.body(&line("ADDED", &incident(CART, 1, 11, 1)));
    assert!(!run.machine.reading(0));
    assert_eq!(run.incidents(), []);
}

#[test]
fn an_ignored_watch_event_is_reported_and_the_watch_goes_on() {
    let mut run = Run::all();
    run.watching(10);
    run.notices();
    run.body(&line("ADDED", &unknown_detection(SHOP, 1, 11)));
    assert!(matches!(
        run.notices()[..],
        [Event::Ignored {
            reason: Ignore::Parse(_),
            at: Some(_)
        }]
    ));
    assert!(run.machine.reading(0));
}

// ---------------------------------------------------------------------------------------------
// The queue.

#[test]
fn the_queue_keeps_its_order_and_replaces_in_place() {
    let mut queue = Queue::default();
    let (a, b, c) = (
        incident(SHOP, 1, 1, 1),
        incident(SHOP, 2, 2, 1),
        incident(CART, 1, 3, 1),
    );
    for value in [&a, &b, &c] {
        assert!(queue.offer(parsed(value)));
    }
    let newer = incident(SHOP, 1, 4, 2);
    assert_ne!(parsed(&newer), parsed(&a));
    assert!(queue.offer(parsed(&newer)));
    assert_eq!(queue.len(), 3);
    assert_eq!(
        queue.pop(),
        Some(parsed(&newer)),
        "the newer read, in the older one's turn"
    );
    assert_eq!(queue.pop(), Some(parsed(&b)));
    assert_eq!(
        queue.pop(),
        Some(parsed(&c)),
        "same name, another namespace"
    );
    assert_eq!(queue.pop(), None);
}

#[test]
fn a_full_queue_drops_a_new_name_but_replaces_a_waiting_one() {
    let mut queue = Queue::default();
    for n in 0..QUEUE_CAPACITY as u64 {
        assert!(queue.offer(parsed(&incident(SHOP, n, n, 1))));
    }
    assert!(!queue.offer(parsed(&incident(SHOP, 5_000, 1, 1))));
    assert!(queue.offer(parsed(&incident(SHOP, 7, 1, 9))));
    assert_eq!(queue.len(), QUEUE_CAPACITY);
}

#[test]
fn an_incident_read_twice_while_it_waits_is_handed_over_once() {
    let mut run = Run::all();
    let first = incident(SHOP, 1, 5, 1);
    run.listed(std::slice::from_ref(&first), 5);
    assert_eq!(run.ask(), watch(5));
    run.answer(200);
    run.body(&line("ADDED", &first));
    let newer = incident(SHOP, 1, 6, 3);
    run.body(&line("MODIFIED", &newer));
    assert_eq!(run.incidents(), [parsed(&newer)]);
}

#[test]
fn an_overflow_is_reported_and_forces_one_relist_once_the_queue_is_empty() {
    let mut run = Run::of(vec![Some(ns(SHOP)), Some(ns(CART))]);
    for stream in 0..2 {
        assert_eq!(run.ask_of(stream), list());
        run.answer_of(stream, 200);
        run.body_of(stream, &page(&[], None, Some(10)));
        run.machine.ended(stream, run.now);
        assert_eq!(run.ask_of(stream), watch(10));
        run.answer_of(stream, 200);
    }
    assert_eq!(run.notices(), [Event::State(State::Ready)]);
    for n in 0..=QUEUE_CAPACITY as u64 {
        run.body_of(0, &line("ADDED", &incident(SHOP, n, n + 11, 1)));
    }
    assert_eq!(run.notices(), [Event::Overflow]);
    assert_eq!(run.machine.queued(), QUEUE_CAPACITY);
    run.machine.tick(run.now);
    assert!(
        run.machine.reading(0),
        "not while the queue holds an Incident"
    );
    for _ in 0..QUEUE_CAPACITY {
        run.machine.incident();
    }
    run.machine.tick(run.now);
    assert!(
        !run.machine.reading(0) && !run.machine.reading(1),
        "every stream lists"
    );
    assert_eq!(run.ask_of(0), list());
    assert_eq!(run.ask_of(1), list());
    assert_eq!(run.notices(), [Event::Relisted, Event::Relisted]);
    // A second overflow at once: no relist before the interval.
    for stream in 0..2 {
        run.answer_of(stream, 200);
        run.body_of(stream, &page(&[], None, Some(20)));
        run.machine.ended(stream, run.now);
        run.ask_of(stream);
        run.answer_of(stream, 200);
    }
    for n in 0..=QUEUE_CAPACITY as u64 {
        run.body_of(1, &line("ADDED", &incident(CART, n, n + 21, 1)));
    }
    for _ in 0..QUEUE_CAPACITY {
        run.machine.incident();
    }
    assert_eq!(run.notices(), [Event::Overflow]);
    run.after(OVERFLOW_RELIST_INTERVAL - S);
    run.machine.tick(run.now);
    assert!(run.machine.reading(1), "not before the interval");
    run.after(S);
    run.machine.tick(run.now);
    assert!(!run.machine.reading(1));
}

#[test]
fn a_forced_relist_leaves_a_stream_waiting_for_its_retry() {
    let mut run = Run::of(vec![Some(ns(SHOP)), Some(ns(CART))]);
    run.ask_of(1);
    run.answer_of(1, 404);
    run.listed(&[], 10);
    run.ask();
    run.answer(200);
    for n in 0..=QUEUE_CAPACITY as u64 {
        run.body(&line("ADDED", &incident(SHOP, n, n + 11, 1)));
    }
    for _ in 0..QUEUE_CAPACITY {
        run.machine.incident();
    }
    run.notices();
    run.machine.tick(run.now);
    assert_eq!(run.ask_of(0), list());
    assert_eq!(run.ask_of(1), None, "still waits for its retry");
    assert_eq!(run.machine.owing(), 1, "its list is still owed");
    assert_eq!(run.machine.force_at(), None, "and not forced");
    run.after(RETRY_INTERVAL - S);
    run.machine.tick(run.now);
    assert_eq!(run.ask_of(1), None, "not made to list early");
    run.after(S);
    assert_eq!(run.ask_of(1), list());
    assert_eq!(run.machine.owing(), 0, "the overflow is settled");
}

/// Feeds stream `stream`, watching, Incidents of new names until one is dropped.
fn overflow(run: &mut Run, stream: usize, namespace: &str) {
    for n in 0..=QUEUE_CAPACITY as u64 {
        run.body_of(stream, &line("ADDED", &incident(namespace, n, n + 11, 1)));
    }
    assert!(run.notices().contains(&Event::Overflow));
    assert_eq!(run.machine.queued(), QUEUE_CAPACITY);
}

#[test]
fn a_queue_that_never_empties_still_forces_the_relist_at_the_bound() {
    let mut run = Run::all();
    run.watching(10);
    run.notices();
    run.machine.tick(run.now + OVERFLOW_RELIST_BOUND);
    assert!(run.machine.reading(0), "no relist without a drop");
    assert_eq!(run.machine.force_at(), None);
    overflow(&mut run, 0, SHOP);
    let dropped = run.now;
    // The loop takes one Incident every 10 s and the writer adds one: never empty.
    let mut n = 10_000;
    while run.now + 10 * S < dropped + OVERFLOW_RELIST_BOUND {
        run.after(10 * S);
        run.machine.incident();
        run.body(&line("ADDED", &incident(SHOP, n, n, 1)));
        n += 1;
        run.machine.tick(run.now);
        assert!(run.machine.reading(0), "not before the bound");
    }
    assert_eq!(
        run.machine.force_at(),
        Some(dropped + OVERFLOW_RELIST_BOUND)
    );
    run.now = dropped + OVERFLOW_RELIST_BOUND - S;
    run.machine.tick(run.now);
    assert!(run.machine.reading(0));
    run.after(S);
    run.machine.tick(run.now);
    assert!(!run.machine.reading(0));
    assert!(run.machine.queued() > 0);
    assert_eq!(run.ask(), list());
    assert_eq!(run.notices(), [Event::Relisted]);
    assert_eq!(run.machine.owing(), 0);
}

/// A failed list, then the retry list of `stream`, read up to the page after `pages` full pages
/// of new names: the items of the 101st page and on are dropped. That page is asked.
fn a_retry_list_paged(run: &mut Run, stream: usize, pages: u64) {
    assert_eq!(run.ask_of(stream), list());
    run.answer_of(stream, 500);
    run.after(RETRY_INTERVAL);
    assert_eq!(run.ask_of(stream), list());
    for p in 0..pages {
        run.answer_of(stream, 200);
        let items: Vec<Value> = (0..10)
            .map(|i| incident(SHOP, 10 * p + i, 10 * p + i + 1, 1))
            .collect();
        let token = format!("p{p}");
        run.body_of(stream, &page(&items, Some(&token), Some(5)));
        run.machine.ended(stream, run.now);
        assert_eq!(run.ask_of(stream), next_page(&token));
    }
}

#[test]
fn a_failing_stream_whose_retry_list_overflowed_lists_again_from_its_first_page() {
    let mut run = Run::all();
    a_retry_list_paged(&mut run, 0, 101);
    assert!(run.notices().contains(&Event::Overflow));
    for _ in 0..QUEUE_CAPACITY {
        run.machine.incident();
    }
    run.machine.tick(run.now);
    assert_eq!(run.machine.in_flight(0), None, "the page asked is dropped");
    assert_eq!(run.ask(), list(), "a list from its first page");
    assert_eq!(run.notices(), [Event::Relisted]);
    assert_eq!(run.machine.owing(), 0);
}

#[test]
fn a_failing_stream_paging_its_retry_lists_again_when_another_fills_the_queue() {
    let mut run = Run::of(vec![Some(ns(SHOP)), Some(ns(CART))]);
    assert_eq!(run.ask_of(1), list());
    run.answer_of(1, 200);
    run.body_of(1, &page(&[], None, Some(10)));
    run.machine.ended(1, run.now);
    a_retry_list_paged(&mut run, 0, 2);
    assert_eq!(run.ask_of(1), watch(10));
    run.answer_of(1, 200);
    run.notices();
    overflow(&mut run, 1, CART);
    for _ in 0..QUEUE_CAPACITY {
        run.machine.incident();
    }
    run.machine.tick(run.now);
    assert_eq!(
        run.ask_of(0),
        list(),
        "its retry list began before the drop"
    );
    assert_eq!(run.ask_of(1), list());
    assert_eq!(run.notices(), [Event::Relisted, Event::Relisted]);
    assert_eq!(run.machine.owing(), 0);
}

// ---------------------------------------------------------------------------------------------
// Every stream together.

#[test]
fn the_state_of_every_stream_together() {
    let mut run = Run::of(vec![Some(ns(SHOP)), Some(ns(CART))]);
    run.ask_of(0);
    run.ask_of(1);
    run.answer_of(0, 200);
    run.body_of(0, &page(&[], None, Some(1)));
    run.machine.ended(0, run.now);
    assert_eq!(run.notices(), [], "not ready while a stream starts");
    run.answer_of(1, 500);
    assert_eq!(run.notices(), [Event::State(State::Failing)]);
    run.after(RETRY_INTERVAL);
    run.ask_of(1);
    run.answer_of(1, 403);
    assert_eq!(
        run.notices(),
        [Event::Relisted, Event::State(State::Forbidden)]
    );
    run.ask_of(0);
    run.answer_of(0, 404);
    assert_eq!(run.notices(), [Event::State(State::NotInstalled)]);
    run.after(RETRY_INTERVAL);
    for stream in 0..2 {
        run.ask_of(stream);
        run.answer_of(stream, 200);
        run.body_of(stream, &page(&[], None, Some(2)));
        run.machine.ended(stream, run.now);
    }
    assert_eq!(
        run.notices(),
        [Event::State(State::Forbidden), Event::State(State::Ready)],
        "the lists after a 404 and a 403 are not relists"
    );
}
