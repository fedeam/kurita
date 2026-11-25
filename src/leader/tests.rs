//! The drivers over a scripted [`LeaseApi`], on tokio's paused clock, so every time is exact; and
//! [`KubeLease`] against a fake API server (a function behind the Kubernetes client, no network,
//! no cluster). Ported from kausa's tests, at kurita's own timings. Every value is fake, and no
//! failure message prints a value read from a Lease.

use std::cell::RefCell;
use std::collections::VecDeque;
use std::convert::Infallible;
use std::ffi::OsStr;
use std::future::poll_fn;
use std::io;
use std::pin::Pin;
use std::rc::Rc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::task::{Context, Poll};

use bytes::Bytes;
use http_body::{Body as _, Frame, SizeHint};
use serde_json::json;
use tokio::time::sleep;

use super::pure::{release_body, renew_body};
use super::*;
use crate::cli::{RunConfig, parse_run};

const ME: &str = "kurita-7d9f8b6c5-x2x4z";
const OTHER: &str = "kurita-7d9f8b6c5-9wzzt";
const LEASE: &str = "\"lease\":\"kurita/kurita-leader\"";

fn config() -> RunConfig {
    parse_run(
        &["--leader-lease".into(), "kurita/kurita-leader".into()],
        Some(OsStr::new(ME)),
    )
    .unwrap()
}

fn secs(n: u64) -> Duration {
    Duration::from_secs(n)
}

/// A Lease as the API server returns it.
fn lease(version: &str, holder: Option<&str>) -> Vec<u8> {
    serde_json::to_vec(&json!({
        "apiVersion": "coordination.k8s.io/v1",
        "kind": "Lease",
        "metadata": {
            "name": "kurita-leader",
            "namespace": "kurita",
            "resourceVersion": version,
            "uid": "5f0c2f3e-0000-4000-8000-000000000001",
        },
        "spec": {
            "holderIdentity": holder,
            "leaseDurationSeconds": 30,
            "renewTime": "2026-11-25T10:00:00.000000Z",
        },
    }))
    .unwrap()
}

// ---------------------------------------------------------------------------------------------
// A scripted Lease API.

/// What one scripted call answers.
enum Answer {
    Lease(Vec<u8>),
    Error(LeaseError),
    /// Answers `then` after `delay`.
    After(Duration, Box<Answer>),
    /// Never answers.
    Hang,
}

fn held(version: &str, holder: Option<&str>) -> Answer {
    Answer::Lease(lease(version, holder))
}

impl Answer {
    async fn resolve(mut self) -> Result<Vec<u8>, LeaseError> {
        loop {
            match self {
                Answer::Lease(body) => return Ok(body),
                Answer::Error(error) => return Err(error),
                Answer::After(delay, then) => {
                    sleep(delay).await;
                    self = *then;
                }
                Answer::Hang => std::future::pending::<()>().await,
            }
        }
    }
}

type Script = Box<dyn Fn(usize) -> Answer>;

/// A Lease API whose `n`-th get and `n`-th patch answer what the scripts say. It records when
/// each call began and every patch body.
struct Scripted {
    get: Script,
    patch: Script,
    gets: RefCell<Vec<Instant>>,
    patches: RefCell<Vec<(Instant, Value)>>,
}

impl Scripted {
    fn new(
        get: impl Fn(usize) -> Answer + 'static,
        patch: impl Fn(usize) -> Answer + 'static,
    ) -> Self {
        Scripted {
            get: Box::new(get),
            patch: Box::new(patch),
            gets: RefCell::new(Vec::new()),
            patches: RefCell::new(Vec::new()),
        }
    }

    fn gets(&self) -> usize {
        self.gets.borrow().len()
    }

    fn patches(&self) -> Vec<(Instant, Value)> {
        self.patches.borrow().clone()
    }

    fn versions(&self) -> Vec<String> {
        self.patches()
            .iter()
            .map(|(_, body)| {
                body["metadata"]["resourceVersion"]
                    .as_str()
                    .unwrap()
                    .to_owned()
            })
            .collect()
    }
}

impl LeaseApi for Scripted {
    async fn get(&self) -> Result<Vec<u8>, LeaseError> {
        let n = {
            let mut gets = self.gets.borrow_mut();
            gets.push(Instant::now());
            gets.len() - 1
        };
        (self.get)(n).resolve().await
    }

    async fn patch(&self, body: &Value) -> Result<Vec<u8>, LeaseError> {
        let n = {
            let mut patches = self.patches.borrow_mut();
            patches.push((Instant::now(), body.clone()));
            patches.len() - 1
        };
        (self.patch)(n).resolve().await
    }
}

fn no_get(_: usize) -> Answer {
    panic!("no get expected")
}

fn no_patch(_: usize) -> Answer {
    panic!("no patch expected")
}

/// The log, shared with the election that writes it.
#[derive(Clone, Default)]
struct Log(Rc<RefCell<Vec<u8>>>);

impl Write for Log {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.0.borrow_mut().extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl Log {
    fn lines(&self) -> Vec<String> {
        let text = String::from_utf8(self.0.borrow().clone()).unwrap();
        text.lines().map(str::to_owned).collect()
    }

    /// The lines whose message is `msg`.
    fn with(&self, msg: &str) -> Vec<String> {
        let tag = format!("\"msg\":\"{msg}\"");
        self.lines()
            .into_iter()
            .filter(|l| l.contains(&tag))
            .collect()
    }
}

/// What one test runs: the election's parts, owned so it can borrow them.
struct Setup<A> {
    api: A,
    config: RunConfig,
    metrics: Metrics,
    log: Log,
}

impl<A: LeaseApi> Setup<A> {
    fn new(api: A) -> Self {
        Setup {
            api,
            config: config(),
            metrics: Metrics::default(),
            log: Log::default(),
        }
    }

    fn election(&self) -> Election<'_, A, Log> {
        Election::new(
            &self.api,
            self.config.leader_lease(),
            self.config.identity(),
            &self.metrics,
            self.log.clone(),
        )
    }

    /// The value of one series in `/metrics`.
    fn counter(&self, series: &str) -> u64 {
        let text = self.metrics.render();
        text.lines()
            .find_map(|line| line.strip_prefix(series)?.strip_prefix(' '))
            .unwrap()
            .parse()
            .unwrap()
    }
}

const GET_ERRORS: &str = "kurita_lease_errors_total{call=\"get\"}";
const PATCH_ERRORS: &str = "kurita_lease_errors_total{call=\"patch\"}";
const TO_LEADER: &str = "kurita_leadership_changes_total{to=\"leader\"}";
const TO_STANDBY: &str = "kurita_leadership_changes_total{to=\"standby\"}";

fn stamp_at_epoch() -> Stamp {
    Stamp::new(Timestamp::UNIX_EPOCH).unwrap()
}

/// `body` with its times replaced by the epoch's, to compare with a template.
fn untimed(mut body: Value) -> Value {
    for key in ["acquireTime", "renewTime"] {
        if let Some(time) = body["spec"].get_mut(key) {
            assert!(time.is_string(), "{key}");
            *time = json!(stamp_at_epoch().as_str());
        }
    }
    body
}

/// Whether a log line has each `key` with the JSON `value`.
fn fields(line: &str, expected: &[(&str, &str)]) -> bool {
    expected
        .iter()
        .all(|(key, value)| line.contains(&format!("\"{key}\":{value}")))
}

fn me() -> ObjectName {
    config().identity().clone()
}

// ---------------------------------------------------------------------------------------------
// The term.

#[tokio::test(start_paused = true)]
async fn a_term_holds_until_its_end_and_a_closed_one_keeps_no_version() {
    let term = Term::closed();
    assert!(!term.holds());
    assert_eq!(term.version(), None);
    term.extend_to(Instant::now() + secs(20));
    term.set_version("30");
    assert!(term.holds());
    sleep(secs(19)).await;
    assert!(term.holds());
    sleep(secs(1)).await;
    assert!(!term.holds(), "a term ends on its own at its end");
    term.extend_to(Instant::now() + secs(20));
    term.close();
    assert!(!term.holds());
    assert_eq!(term.version(), None, "a closed term has nothing to release");
}

// ---------------------------------------------------------------------------------------------
// standby.

#[tokio::test(start_paused = true)]
async fn a_free_lease_is_acquired_at_the_first_read() {
    let start = Instant::now();
    let s = Setup::new(Scripted::new(
        |n| match n {
            0 => held("10", None),
            _ => panic!("one read"),
        },
        |n| match n {
            // Answered 3 s after it was sent: the term counts from the sending.
            0 => Answer::After(secs(3), Box::new(held("11", Some(ME)))),
            _ => panic!("one acquire"),
        },
    ));
    let term = Term::closed();
    let acquired = s.election().standby(&term).await.unwrap();
    assert_eq!(Instant::now(), start + secs(3));
    assert_eq!(acquired.version, "11", "the version the acquire returned");
    assert_eq!(acquired.sent, start);
    let patches = s.api.patches();
    assert_eq!(patches.len(), 1);
    assert_eq!(patches[0].0, start);
    assert_eq!(
        untimed(patches[0].1.clone()),
        pure::acquire_body("10", &me(), &stamp_at_epoch())
    );
    // The term holds from the return, the renew deadline after the acquire was sent.
    assert!(term.holds());
    assert_eq!(term.end.get(), start + RENEW_DEADLINE);
    assert_eq!(term.version().as_deref(), Some("11"));
    assert!(s.metrics.is_leading());
    assert_eq!(s.counter(TO_LEADER), 1);
    assert_eq!(s.counter(TO_STANDBY), 0);
    assert_eq!(s.log.with("leading").len(), 1);
    assert!(s.log.with("standby").is_empty(), "it never waited");
}

#[tokio::test(start_paused = true)]
async fn a_lease_that_names_this_replica_or_nobody_is_taken_at_once() {
    for holder in [Some(ME), Some(""), None] {
        let s = Setup::new(Scripted::new(
            move |_| held("10", holder),
            |_| held("11", Some(ME)),
        ));
        let start = Instant::now();
        s.election().standby(&Term::closed()).await.unwrap();
        assert_eq!(s.api.gets(), 1, "{holder:?}");
        assert_eq!(s.api.patches()[0].0, start, "{holder:?}");
    }
}

#[tokio::test(start_paused = true)]
async fn another_holder_is_taken_once_its_version_is_unchanged_for_the_lease_duration() {
    let start = Instant::now();
    let s = Setup::new(Scripted::new(
        |_| held("10", Some(OTHER)),
        |_| held("11", Some(ME)),
    ));
    let acquired = s.election().standby(&Term::closed()).await.unwrap();
    let patches = s.api.patches();
    assert_eq!(patches.len(), 1);
    // Read every retry period from the start; taken at the first read 30 s after the version was
    // first seen, never before.
    assert_eq!(patches[0].0, start + LEASE_DURATION);
    assert_eq!(acquired.sent, start + LEASE_DURATION);
    assert_eq!(s.api.gets(), 7);
    assert_eq!(
        untimed(patches[0].1.clone()),
        pure::acquire_body("10", &me(), &stamp_at_epoch())
    );
    assert!(s.metrics.is_ready(), "a standby that waited is ready");
    assert_eq!(s.log.with("standby").len(), 1, "announced once");
}

#[tokio::test(start_paused = true)]
async fn a_changing_holder_is_never_taken() {
    let s = Setup::new(Scripted::new(
        |n| Answer::Lease(lease(&format!("{}", 10 + n), Some(OTHER))),
        no_patch,
    ));
    let waited = timeout(secs(298), s.election().standby(&Term::closed())).await;
    assert!(waited.is_err(), "a Lease that is renewed is never taken");
    assert_eq!(s.api.gets(), 60);
    assert!(s.api.patches().is_empty());
    assert!(s.metrics.is_ready());
    assert!(!s.metrics.is_leading());
    assert_eq!(s.log.with("standby").len(), 1);
}

#[tokio::test(start_paused = true)]
async fn reads_are_never_closer_than_the_retry_period() {
    // A slow read and a hung acquire take 9 s; the next reads keep the period from the late one,
    // with no burst to catch up.
    let start = Instant::now();
    let s = Setup::new(Scripted::new(
        |n| match n {
            0 => Answer::After(secs(4), Box::new(held("10", None))),
            n => Answer::Lease(lease(&format!("{}", 20 + n), Some(OTHER))),
        },
        |n| match n {
            0 => Answer::Hang,
            _ => panic!("one acquire"),
        },
    ));
    let waited = timeout(secs(21), s.election().standby(&Term::closed())).await;
    assert!(waited.is_err());
    let times: Vec<Duration> = s.api.gets.borrow().iter().map(|at| *at - start).collect();
    assert_eq!(times, [secs(0), secs(9), secs(14), secs(19)]);
}

#[tokio::test(start_paused = true)]
async fn a_conflict_on_acquire_stays_standby() {
    let s = Setup::new(Scripted::new(
        |n| match n {
            0 => held("10", None),
            n => Answer::Lease(lease(&format!("{}", 20 + n), Some(OTHER))),
        },
        |n| match n {
            0 => Answer::Error(LeaseError::Conflict),
            _ => panic!("another replica won the Lease"),
        },
    ));
    let term = Term::closed();
    let waited = timeout(secs(60), s.election().standby(&term)).await;
    assert!(waited.is_err());
    assert_eq!(s.api.patches().len(), 1);
    assert!(
        s.metrics.is_ready(),
        "a conflict on acquire leaves a ready standby"
    );
    assert!(!s.metrics.is_leading());
    assert!(!term.holds());
    // A conflict is not an error.
    assert_eq!(s.counter(PATCH_ERRORS), 0);
    assert!(s.log.with("lease error").is_empty());
    assert_eq!(s.log.with("standby").len(), 1);
}

#[tokio::test(start_paused = true)]
async fn a_conflict_on_acquire_marks_the_standby_ready_by_itself() {
    // Every read after the conflict fails, and a failed read never marks the replica ready: only
    // the conflict can.
    let s = Setup::new(Scripted::new(
        |n| match n {
            0 => held("10", None),
            _ => Answer::Error(LeaseError::Other(Some(500))),
        },
        |n| match n {
            0 => Answer::Error(LeaseError::Conflict),
            _ => panic!("another replica won the Lease"),
        },
    ));
    let term = Term::closed();
    let waited = timeout(secs(28), s.election().standby(&term)).await;
    assert!(waited.is_err());
    assert_eq!(s.api.gets(), 6);
    assert_eq!(
        s.counter(GET_ERRORS),
        5,
        "every read after the first failed"
    );
    assert_eq!(s.api.patches().len(), 1);
    assert!(
        s.metrics.is_ready(),
        "the conflict on acquire left a ready standby"
    );
    assert!(!s.metrics.is_leading());
    assert!(!term.holds());
    assert_eq!(s.log.with("standby").len(), 1);
}

#[tokio::test(start_paused = true)]
async fn a_refused_read_is_counted_every_time_and_never_makes_the_replica_ready() {
    let s = Setup::new(Scripted::new(
        |_| Answer::Error(LeaseError::Forbidden),
        no_patch,
    ));
    let waited = timeout(secs(28), s.election().standby(&Term::closed())).await;
    assert!(waited.is_err());
    assert_eq!(s.api.gets(), 6);
    assert_eq!(s.counter(GET_ERRORS), 6);
    assert_eq!(s.counter(PATCH_ERRORS), 0);
    assert!(s.api.patches().is_empty());
    assert!(!s.metrics.is_ready(), "ready needs a successful read");
    let errors = s.log.with("lease error");
    assert_eq!(errors.len(), 1, "a lasting error is logged once a minute");
    assert!(
        fields(
            &errors[0],
            &[
                ("call", "\"get\""),
                ("error", "\"forbidden\""),
                ("status", "403")
            ]
        ),
        "{}",
        errors[0]
    );
    assert!(errors[0].contains(&format!(
        "\"hint\":\"{}\"",
        hint(LeaseError::Forbidden).unwrap()
    )));
}

#[tokio::test(start_paused = true)]
async fn a_missing_lease_is_never_created() {
    let s = Setup::new(Scripted::new(
        |_| Answer::Error(LeaseError::NotFound),
        no_patch,
    ));
    let waited = timeout(secs(118), s.election().standby(&Term::closed())).await;
    assert!(waited.is_err(), "with no Lease nobody leads");
    assert!(s.api.patches().is_empty());
    assert_eq!(s.counter(GET_ERRORS), s.api.gets() as u64);
    let errors = s.log.with("lease error");
    assert_eq!(errors.len(), 2, "at 0 and 60 s");
    for line in errors {
        assert!(line.contains(&format!(
            "\"hint\":\"{}\"",
            hint(LeaseError::NotFound).unwrap()
        )));
        assert!(fields(
            &line,
            &[("error", "\"not-found\""), ("status", "404")]
        ));
    }
}

#[tokio::test(start_paused = true)]
async fn a_read_that_is_no_usable_lease_is_an_error_of_its_call() {
    for (case, body) in [
        (
            "no version",
            br#"{"metadata":{},"spec":{"holderIdentity":null}}"#.to_vec(),
        ),
        // A free Lease, which would be taken at once if its version were used.
        ("version zero", lease("0", None)),
        ("not JSON", b"<html>".to_vec()),
        ("empty", Vec::new()),
    ] {
        let s = Setup::new(Scripted::new(
            move |_| Answer::Lease(body.clone()),
            no_patch,
        ));
        let waited = timeout(secs(28), s.election().standby(&Term::closed())).await;
        assert!(waited.is_err(), "{case}");
        assert!(
            s.api.patches().is_empty(),
            "{case}: never patched without a version"
        );
        assert_eq!(s.counter(GET_ERRORS), 6, "{case}");
        assert!(!s.metrics.is_ready(), "{case}");
        let errors = s.log.with("lease error");
        assert_eq!(
            errors.len(),
            1,
            "{case}: logged once a minute, not every read"
        );
        assert!(
            fields(&errors[0], &[("error", "\"other\""), ("status", "200")]),
            "{case}: {}",
            errors[0]
        );
    }
}

#[tokio::test(start_paused = true)]
async fn an_acquire_answered_without_a_version_is_an_error_and_the_next_read_retakes() {
    for (case, answer) in [
        ("no version", br#"{"metadata":{}}"#.to_vec()),
        ("version zero", lease("0", Some(ME))),
    ] {
        let s = Setup::new(Scripted::new(
            |_| held("10", None),
            move |n| match n {
                0 => Answer::Lease(answer.clone()),
                _ => held("12", Some(ME)),
            },
        ));
        let start = Instant::now();
        let acquired = s.election().standby(&Term::closed()).await.unwrap();
        assert_eq!(acquired.version, "12", "{case}");
        assert_eq!(acquired.sent, start + RETRY_PERIOD, "{case}");
        assert_eq!(s.api.versions(), ["10", "10"], "{case}");
        assert_eq!(s.counter(PATCH_ERRORS), 1, "{case}");
        assert_eq!(s.log.with("lease error").len(), 1, "{case}");
    }
}

#[tokio::test(start_paused = true)]
async fn lease_errors_are_logged_when_they_start_change_or_once_a_minute() {
    // Reads every 5 s: refused for a minute and a half, then missing, then a Lease another
    // replica renews, then refused again.
    let s = Setup::new(Scripted::new(
        |n| match n {
            0..=18 => Answer::Error(LeaseError::Forbidden),
            19..=20 => Answer::Error(LeaseError::NotFound),
            21 => Answer::Error(LeaseError::Timeout),
            22 => Answer::Lease(lease("40", Some(OTHER))),
            _ => Answer::Error(LeaseError::Timeout),
        },
        no_patch,
    ));
    let waited = timeout(secs(118), s.election().standby(&Term::closed())).await;
    assert!(waited.is_err());
    assert_eq!(s.api.gets(), 24);
    // Every one is counted, logged or not; the read that succeeded is not.
    assert_eq!(s.counter(GET_ERRORS), 23);
    let words: Vec<String> = s
        .log
        .with("lease error")
        .iter()
        .map(|line| {
            let after = line.split("\"error\":\"").nth(1).unwrap();
            after.split('"').next().unwrap().to_owned()
        })
        .collect();
    // At 0 s it starts; at 60 s it still lasts; at 95 s another error; at 105 s another; at
    // 115 s the same word, logged because the read of 110 s ended the error.
    assert_eq!(
        words,
        ["forbidden", "forbidden", "not-found", "timeout", "timeout"]
    );
    assert_eq!(LEASE_ERROR_PERIOD, secs(60));
}

// ---------------------------------------------------------------------------------------------
// hold.

fn acquired(version: &str) -> Acquired {
    Acquired {
        version: version.into(),
        sent: Instant::now(),
    }
}

#[tokio::test(start_paused = true)]
async fn renewals_every_retry_period_extend_the_term() {
    let start = Instant::now();
    let s = Setup::new(Scripted::new(no_get, |n| {
        Answer::Lease(lease(&format!("{}", 100 + n), Some(ME)))
    }));
    let term = Term::closed();
    let held = timeout(secs(52), s.election().hold(acquired("30"), &term)).await;
    assert!(held.is_err(), "renewed, it holds past its first deadline");
    let patches = s.api.patches();
    let times: Vec<Duration> = patches
        .iter()
        .map(|(at, _)| at.duration_since(start))
        .collect();
    assert_eq!(times, (1..=10).map(|n| secs(5 * n)).collect::<Vec<_>>());
    // Each renewal carries the version the previous one returned.
    assert_eq!(
        s.api.versions(),
        [
            "30", "100", "101", "102", "103", "104", "105", "106", "107", "108"
        ]
    );
    assert_eq!(
        untimed(patches[0].1.clone()),
        renew_body("30", &me(), &stamp_at_epoch())
    );
    // The term ends the renew deadline after the last good renewal was sent.
    assert!(term.holds());
    assert_eq!(term.end.get(), start + secs(50) + RENEW_DEADLINE);
    assert_eq!(term.version().as_deref(), Some("109"));
    assert_eq!(s.counter(PATCH_ERRORS), 0);
    assert!(s.log.lines().is_empty(), "a good renewal logs nothing");
}

#[tokio::test(start_paused = true)]
async fn a_term_counts_from_when_a_renewal_was_sent() {
    let start = Instant::now();
    let s = Setup::new(Scripted::new(no_get, |n| {
        Answer::After(secs(2), Box::new(held(&format!("{}", 100 + n), Some(ME))))
    }));
    let term = Term::closed();
    let held = timeout(secs(8), s.election().hold(acquired("30"), &term)).await;
    assert!(held.is_err());
    // Sent at 5 s, answered at 7 s: the term ends 20 s after 5 s.
    assert_eq!(term.end.get(), start + secs(5) + RENEW_DEADLINE);
}

#[tokio::test(start_paused = true)]
async fn hold_counts_from_when_the_acquire_was_sent() {
    // The acquire was sent 3 s before `hold` starts, as when it answered late.
    let start = Instant::now();
    sleep(secs(3)).await;
    let s = Setup::new(Scripted::new(no_get, |_| Answer::Hang));
    let term = Term::closed();
    let acquired = Acquired {
        version: "30".into(),
        sent: start,
    };
    let election = s.election();
    let mut holding = pin!(election.hold(acquired, &term));
    assert!(timeout(Duration::ZERO, holding.as_mut()).await.is_err());
    assert_eq!(
        term.end.get(),
        start + RENEW_DEADLINE,
        "the term ends the renew deadline after the acquire was sent"
    );
    assert_eq!(holding.await.unwrap(), Lost::NotRenewed);
    assert_eq!(Instant::now(), start + RENEW_DEADLINE);
    let times: Vec<Duration> = s
        .api
        .patches()
        .iter()
        .map(|(at, _)| at.duration_since(start))
        .collect();
    // The first renewal is due the retry period after the acquire was sent, not after `hold`
    // started.
    assert_eq!(times, [RETRY_PERIOD, secs(10), secs(15)]);
}

#[tokio::test(start_paused = true)]
async fn the_renewal_after_a_conflict_counts_from_when_it_was_sent() {
    let start = Instant::now();
    let s = Setup::new(Scripted::new(
        |n| match n {
            // The read after the conflict takes 1 s.
            0 => Answer::After(secs(1), Box::new(held("40", Some(ME)))),
            _ => panic!("one read after the conflict"),
        },
        |n| match n {
            0 => Answer::Error(LeaseError::Conflict),
            // The renewal with the version read is sent at 6 s and answers at 8 s.
            1 => Answer::After(secs(2), Box::new(held("41", Some(ME)))),
            _ => Answer::Hang,
        },
    ));
    let term = Term::closed();
    let held = timeout(secs(9), s.election().hold(acquired("30"), &term)).await;
    assert!(held.is_err());
    let times: Vec<Duration> = s
        .api
        .patches()
        .iter()
        .map(|(at, _)| at.duration_since(start))
        .collect();
    assert_eq!(times, [secs(5), secs(6)]);
    assert_eq!(s.api.versions(), ["30", "40"]);
    // Sent at 6 s, answered at 8 s: the term ends 20 s after 6 s.
    assert_eq!(term.end.get(), start + secs(6) + RENEW_DEADLINE);
    assert_eq!(term.version().as_deref(), Some("41"));
}

#[tokio::test(start_paused = true)]
async fn a_renewal_answered_without_a_version_renewed_and_keeps_the_last() {
    let start = Instant::now();
    let s = Setup::new(Scripted::new(no_get, |n| match n {
        0 => Answer::Lease(br#"{"metadata":{},"spec":{}}"#.to_vec()),
        _ => held("31", Some(ME)),
    }));
    let term = Term::closed();
    let held = timeout(secs(11), s.election().hold(acquired("30"), &term)).await;
    assert!(held.is_err());
    assert_eq!(s.api.versions(), ["30", "30"]);
    assert_eq!(term.end.get(), start + secs(10) + RENEW_DEADLINE);
    assert_eq!(s.counter(PATCH_ERRORS), 0);
}

#[tokio::test(start_paused = true)]
async fn a_renewal_answered_with_version_zero_renewed_and_the_next_conflict_reads_the_version() {
    let start = Instant::now();
    let s = Setup::new(Scripted::new(
        |n| match n {
            0 => held("40", Some(ME)),
            _ => panic!("one read after the conflict"),
        },
        |n| match n {
            0 => held("0", Some(ME)),
            1 => Answer::Error(LeaseError::Conflict),
            _ => held("41", Some(ME)),
        },
    ));
    let term = Term::closed();
    let held = timeout(secs(11), s.election().hold(acquired("30"), &term)).await;
    assert!(held.is_err());
    // `"0"` is never sent: the next renewal keeps the last version, gets the conflict, and the
    // read after it gives the version.
    assert_eq!(s.api.versions(), ["30", "30", "40"]);
    assert_eq!(term.version().as_deref(), Some("41"));
    assert_eq!(term.end.get(), start + secs(10) + RENEW_DEADLINE);
    assert_eq!(s.counter(PATCH_ERRORS), 0);
    assert_eq!(s.counter(GET_ERRORS), 0);
}

#[tokio::test(start_paused = true)]
async fn a_second_conflict_keeps_the_version_read_for_the_next_renewal() {
    let start = Instant::now();
    let s = Setup::new(Scripted::new(
        |n| match n {
            0 => held("40", Some(ME)),
            _ => panic!("one read"),
        },
        |n| match n {
            0 | 1 => Answer::Error(LeaseError::Conflict),
            _ => held("41", Some(ME)),
        },
    ));
    let term = Term::closed();
    let held = timeout(secs(11), s.election().hold(acquired("30"), &term)).await;
    assert!(held.is_err());
    assert_eq!(s.api.versions(), ["30", "40", "40"]);
    assert_eq!(term.version().as_deref(), Some("41"));
    assert_eq!(term.end.get(), start + secs(10) + RENEW_DEADLINE);
}

#[tokio::test(start_paused = true)]
async fn a_hung_renewal_steps_down_at_the_deadline() {
    let start = Instant::now();
    let s = Setup::new(Scripted::new(no_get, |_| Answer::Hang));
    s.metrics.set_leading(true);
    let term = Term::closed();
    let lost = s.election().hold(acquired("30"), &term).await.unwrap();
    assert_eq!(lost, Lost::NotRenewed);
    assert_eq!(
        Instant::now(),
        start + RENEW_DEADLINE,
        "at the deadline, not later"
    );
    assert!(!term.holds());
    assert_eq!(term.version(), None);
    // Renewals at 5, 10 and 15 s, each given up at its call timeout.
    let times: Vec<Duration> = s
        .api
        .patches()
        .iter()
        .map(|(at, _)| at.duration_since(start))
        .collect();
    assert_eq!(times, [secs(5), secs(10), secs(15)]);
    assert_eq!(
        s.counter(PATCH_ERRORS),
        2,
        "the third was cut by the deadline"
    );
    assert!(!s.metrics.is_leading());
    assert_eq!(s.counter(TO_STANDBY), 1);
    let lost = s.log.with("leadership lost");
    assert_eq!(lost.len(), 1);
    assert!(lost[0].contains("\"level\":\"warn\""));
    assert!(lost[0].ends_with(&format!("{LEASE},\"reason\":\"not-renewed\"}}")));
}

#[tokio::test(start_paused = true)]
async fn a_renewal_that_answers_at_the_deadline_loses_to_it() {
    // The deadline is raced first: a renewal written at the very instant the term ends does not
    // extend it. Without the bias, half of these would.
    for _ in 0..16 {
        let start = Instant::now();
        let s = Setup::new(Scripted::new(no_get, |n| match n {
            2 => Answer::After(secs(5), Box::new(held("31", Some(ME)))),
            _ => Answer::Error(LeaseError::Other(Some(500))),
        }));
        let term = Term::closed();
        let lost = s.election().hold(acquired("30"), &term).await.unwrap();
        assert_eq!(lost, Lost::NotRenewed);
        assert_eq!(Instant::now(), start + RENEW_DEADLINE);
        assert!(!term.holds());
    }
}

#[tokio::test(start_paused = true)]
async fn failing_renewals_are_counted_and_end_hold_by_the_deadline() {
    for (case, error) in [
        ("refused", LeaseError::Forbidden),
        ("missing", LeaseError::NotFound),
        ("server", LeaseError::Other(Some(500))),
        ("timeout", LeaseError::Timeout),
    ] {
        let start = Instant::now();
        let s = Setup::new(Scripted::new(no_get, move |_| Answer::Error(error)));
        let term = Term::closed();
        let lost = s.election().hold(acquired("30"), &term).await.unwrap();
        assert_eq!(lost, Lost::NotRenewed, "{case}");
        assert_eq!(Instant::now(), start + RENEW_DEADLINE, "{case}");
        // Renewals at 5, 10 and 15 s; the one due at 20 s is never sent: the deadline is first.
        assert_eq!(s.api.patches().len(), 3, "{case}");
        assert_eq!(s.counter(PATCH_ERRORS), 3, "{case}");
        assert_eq!(s.counter(GET_ERRORS), 0, "{case}");
        assert_eq!(s.log.with("lease error").len(), 1, "{case}");
    }
}

#[tokio::test(start_paused = true)]
async fn a_conflict_still_naming_this_replica_renews_with_the_new_version() {
    let start = Instant::now();
    let s = Setup::new(Scripted::new(
        |n| match n {
            0 => held("40", Some(ME)),
            _ => panic!("one read after the conflict"),
        },
        |n| match n {
            0 => Answer::Error(LeaseError::Conflict),
            n => Answer::Lease(lease(&format!("{}", 40 + n), Some(ME))),
        },
    ));
    let term = Term::closed();
    let held = timeout(secs(12), s.election().hold(acquired("30"), &term)).await;
    assert!(held.is_err());
    // The conflict at 5 s, the read, the renewal with the version read, then the next one
    // with the version it returned.
    assert_eq!(s.api.versions(), ["30", "40", "41"]);
    let times: Vec<Duration> = s
        .api
        .patches()
        .iter()
        .map(|(at, _)| at.duration_since(start))
        .collect();
    assert_eq!(times, [secs(5), secs(5), secs(10)]);
    assert_eq!(term.end.get(), start + secs(10) + RENEW_DEADLINE);
    assert_eq!(s.counter(PATCH_ERRORS), 0);
    assert_eq!(s.counter(GET_ERRORS), 0);
}

#[tokio::test(start_paused = true)]
async fn another_holder_or_none_ends_hold_at_once() {
    for holder in [Some(OTHER), Some(""), None] {
        let start = Instant::now();
        let s = Setup::new(Scripted::new(
            move |n| match n {
                0 => held("40", holder),
                _ => panic!("one read after the conflict"),
            },
            |n| match n {
                0 => Answer::Error(LeaseError::Conflict),
                _ => panic!("no renewal of a Lease held by another"),
            },
        ));
        s.metrics.set_leading(true);
        let term = Term::closed();
        let lost = s.election().hold(acquired("30"), &term).await.unwrap();
        assert_eq!(lost, Lost::HeldByAnother, "{holder:?}");
        assert_eq!(Instant::now(), start + RETRY_PERIOD, "{holder:?}");
        assert!(!term.holds(), "{holder:?}");
        assert_eq!(term.version(), None, "{holder:?}");
        assert!(!s.metrics.is_leading(), "{holder:?}");
        assert_eq!(s.counter(TO_STANDBY), 1, "{holder:?}");
        let lost = s.log.with("leadership lost");
        assert!(
            lost[0].ends_with("\"reason\":\"held-by-another\"}"),
            "{holder:?}"
        );
    }
}

/// A log that cannot be written.
struct Broken;

impl Write for Broken {
    fn write(&mut self, _: &[u8]) -> io::Result<usize> {
        Err(io::Error::other("the log is gone"))
    }

    fn flush(&mut self) -> io::Result<()> {
        Err(io::Error::other("the log is gone"))
    }
}

impl<A: LeaseApi> Setup<A> {
    fn broken_election(&self) -> Election<'_, A, Broken> {
        Election::new(
            &self.api,
            self.config.leader_lease(),
            self.config.identity(),
            &self.metrics,
            Broken,
        )
    }
}

#[tokio::test(start_paused = true)]
async fn a_failed_leading_line_leaves_the_term_extended_and_counted() {
    let start = Instant::now();
    let s = Setup::new(Scripted::new(
        |_| held("10", None),
        |n| match n {
            0 => held("11", Some(ME)),
            _ => panic!("one acquire"),
        },
    ));
    let term = Term::closed();
    assert!(s.broken_election().standby(&term).await.is_err());
    // Left as it is: it ends by its own clock, and the caller stops writing.
    assert!(term.holds());
    assert_eq!(term.end.get(), start + RENEW_DEADLINE);
    assert_eq!(term.version().as_deref(), Some("11"));
    assert!(s.metrics.is_leading());
    assert_eq!(s.counter(TO_LEADER), 1);
}

#[tokio::test(start_paused = true)]
async fn a_failed_leadership_lost_line_leaves_the_loss_counted_and_the_gauge_cleared() {
    for (case, lost) in [
        ("held by another", Lost::HeldByAnother),
        ("not renewed", Lost::NotRenewed),
    ] {
        // Nothing is logged before the loss: a conflict is no error, and for `NotRenewed` every
        // renewal gets one while every read still names this replica, until the term ends.
        let s = Setup::new(Scripted::new(
            move |n| match (lost, n) {
                (Lost::HeldByAnother, 0) => held("40", Some(OTHER)),
                (Lost::HeldByAnother, _) => panic!("one read after the conflict"),
                (Lost::NotRenewed, n) => held(&(40 + n).to_string(), Some(ME)),
            },
            move |n| match (lost, n) {
                (Lost::HeldByAnother, 0) => Answer::Error(LeaseError::Conflict),
                (Lost::HeldByAnother, _) => panic!("no renewal of a Lease held by another"),
                (Lost::NotRenewed, _) => Answer::Error(LeaseError::Conflict),
            },
        ));
        s.metrics.set_leading(true);
        let term = Term::closed();
        let start = Instant::now();
        let held = s.broken_election().hold(acquired("30"), &term).await;
        assert!(held.is_err(), "{case}");
        let at = match lost {
            Lost::HeldByAnother => start + RETRY_PERIOD,
            Lost::NotRenewed => start + RENEW_DEADLINE,
        };
        assert_eq!(Instant::now(), at, "{case}");
        assert!(!term.holds(), "{case}");
        assert!(!s.metrics.is_leading(), "{case}");
        assert_eq!(s.counter(TO_STANDBY), 1, "{case}");
    }
}

#[tokio::test(start_paused = true)]
async fn the_term_keeps_the_version_to_release_with_while_it_holds() {
    let s = Setup::new(Scripted::new(
        |n| match n {
            0 => held("40", Some(OTHER)),
            _ => panic!("one read after a conflict"),
        },
        |n| match n {
            0 => held("31", Some(ME)),
            1 => Answer::Error(LeaseError::Conflict),
            _ => panic!("no renewal of a Lease held by another"),
        },
    ));
    let term = Term::closed();
    let election = s.election();
    let mut holding = pin!(election.hold(acquired("30"), &term));
    assert!(timeout(secs(2), holding.as_mut()).await.is_err());
    assert_eq!(
        term.version().as_deref(),
        Some("30"),
        "before the first renewal"
    );
    assert!(timeout(secs(5), holding.as_mut()).await.is_err());
    assert_eq!(
        term.version().as_deref(),
        Some("31"),
        "the version it returned"
    );
    assert_eq!(holding.await.unwrap(), Lost::HeldByAnother);
    assert_eq!(term.version(), None);
}

// ---------------------------------------------------------------------------------------------
// release.

/// A term that holds, as `hold` leaves it, with `version`.
fn holding(version: &str) -> Term {
    let term = Term::closed();
    term.extend_to(Instant::now() + RENEW_DEADLINE);
    term.set_version(version);
    term
}

#[tokio::test(start_paused = true)]
async fn release_sends_one_release_body_with_the_terms_version() {
    let s = Setup::new(Scripted::new(no_get, |n| match n {
        0 => held("31", Some("")),
        _ => panic!("one release"),
    }));
    s.metrics.set_leading(true);
    let term = holding("30");
    s.election().release(&term).await.unwrap();
    let patches = s.api.patches();
    assert_eq!(patches.len(), 1);
    assert_eq!(
        untimed(patches[0].1.clone()),
        release_body("30", &stamp_at_epoch())
    );
    assert!(!term.holds(), "nothing writes after the release");
    assert!(!s.metrics.is_leading());
    assert_eq!(s.log.with("lease released").len(), 1);
    assert_eq!(s.counter(PATCH_ERRORS), 0);
}

#[tokio::test(start_paused = true)]
async fn a_failed_or_hung_release_is_tried_once_within_its_timeout() {
    for (case, answer, word, counted) in [
        (
            "conflict",
            (|| Answer::Error(LeaseError::Conflict)) as fn() -> Answer,
            "conflict",
            0,
        ),
        (
            "refused",
            || Answer::Error(LeaseError::Forbidden),
            "forbidden",
            1,
        ),
        ("hung", || Answer::Hang, "timeout", 1),
        (
            "slow",
            || Answer::After(secs(3), Box::new(held("31", Some("")))),
            "timeout",
            1,
        ),
    ] {
        let start = Instant::now();
        let s = Setup::new(Scripted::new(no_get, move |_| answer()));
        let term = holding("30");
        let election = s.election();
        let mut releasing = pin!(election.release(&term));
        match timeout(Duration::ZERO, releasing.as_mut()).await {
            Ok(released) => {
                assert!(!matches!(case, "hung" | "slow"), "{case}");
                released.unwrap();
            }
            Err(_) => {
                // While the patch is in flight nothing may write: the term closed before it.
                assert!(matches!(case, "hung" | "slow"), "{case}");
                assert!(!term.holds(), "{case}");
                assert!(!s.metrics.is_leading(), "{case}");
                releasing.await.unwrap();
            }
        }
        assert!(Instant::now() <= start + RELEASE_TIMEOUT, "{case}");
        assert_eq!(s.api.patches().len(), 1, "{case}");
        assert!(!term.holds(), "{case}");
        let failed = s.log.with("lease release failed");
        assert_eq!(failed.len(), 1, "{case}");
        assert!(
            failed[0].contains(&format!("\"error\":\"{word}\"")),
            "{case}"
        );
        assert_eq!(s.counter(PATCH_ERRORS), counted, "{case}");
    }
}

#[tokio::test(start_paused = true)]
async fn a_term_that_does_not_hold_releases_nothing() {
    let s = Setup::new(Scripted::new(no_get, no_patch));
    s.election().release(&Term::closed()).await.unwrap();
    let ended = holding("30");
    sleep(RENEW_DEADLINE).await;
    s.election().release(&ended).await.unwrap();
    assert!(s.log.lines().is_empty());
}

// ---------------------------------------------------------------------------------------------
// The words.

#[test]
fn errors_are_closed_words_with_the_status_at_most() {
    for (error, word, status) in [
        (LeaseError::Conflict, "conflict", Some(409)),
        (LeaseError::NotFound, "not-found", Some(404)),
        (LeaseError::Forbidden, "forbidden", Some(403)),
        (LeaseError::Timeout, "timeout", None),
        (LeaseError::Other(Some(500)), "other", Some(500)),
        (LeaseError::Other(None), "other", None),
    ] {
        assert_eq!((error.id(), error.status()), (word, status), "{error:?}");
    }
    for status in [409, 404, 403] {
        assert_eq!(LeaseError::of_status(status).status(), Some(status));
    }
    assert_eq!(LeaseError::of_status(422), LeaseError::Other(Some(422)));
    assert_eq!(Lost::NotRenewed.id(), "not-renewed");
    assert_eq!(Lost::HeldByAnother.id(), "held-by-another");
}

#[test]
fn a_refusal_and_a_missing_lease_say_what_to_do() {
    assert_eq!(
        hint(LeaseError::Forbidden),
        Some(
            "kurita needs get and patch on this Lease, and nothing else \
             (docs/reference/leader-election.md)"
        )
    );
    assert_eq!(
        hint(LeaseError::NotFound),
        Some(
            "kurita never creates this Lease: the chart installs it; run helm upgrade, or \
             create it once if your deploy tool skips Leases (Argo CD does)"
        )
    );
    for error in [
        LeaseError::Conflict,
        LeaseError::Timeout,
        LeaseError::Other(Some(500)),
        LeaseError::Other(None),
    ] {
        assert_eq!(hint(error), None, "{error:?}");
    }
}

#[test]
fn the_cap_and_the_error_period() {
    assert_eq!(MAX_LEASE_BYTES, 65_536);
    assert_eq!(LEASE_ERROR_PERIOD, secs(60));
}

// ---------------------------------------------------------------------------------------------
// KubeLease, against a fake API server.

/// A response body: chunks, one that never ends, one that claims a size, or one that must never
/// be read.
enum FakeBody {
    Chunks(VecDeque<Bytes>),
    Stall,
    Claims(u64),
    Poison,
}

impl http_body::Body for FakeBody {
    type Data = Bytes;
    type Error = Infallible;

    fn poll_frame(
        self: Pin<&mut Self>,
        _: &mut Context<'_>,
    ) -> Poll<Option<Result<Frame<Bytes>, Infallible>>> {
        match self.get_mut() {
            FakeBody::Chunks(chunks) => Poll::Ready(chunks.pop_front().map(|c| Ok(Frame::data(c)))),
            FakeBody::Stall => Poll::Pending,
            FakeBody::Claims(_) => panic!("a body larger than the cap was read"),
            FakeBody::Poison => panic!("the body of a response that is not 200 was read"),
        }
    }

    fn size_hint(&self) -> SizeHint {
        match self {
            FakeBody::Claims(size) => SizeHint::with_exact(*size),
            _ => SizeHint::default(),
        }
    }
}

enum Reply {
    Body(u16, FakeBody),
    Never,
}

fn chunks(status: u16, parts: &[&[u8]]) -> Reply {
    Reply::Body(
        status,
        FakeBody::Chunks(parts.iter().map(|p| Bytes::copy_from_slice(p)).collect()),
    )
}

/// One request as the fake saw it.
#[derive(Clone, Debug, PartialEq)]
struct Seen {
    line: String,
    headers: Vec<(String, String)>,
    body: Vec<u8>,
}

struct Fake {
    lease: KubeLease,
    seen: Arc<Mutex<Vec<Seen>>>,
}

const PATH: &str = "/apis/coordination.k8s.io/v1/namespaces/kurita/leases/kurita-leader";

impl Fake {
    /// Every request, each checked to be a `get` or a `patch` of the one Lease.
    fn seen(&self) -> Vec<Seen> {
        let seen = self.seen.lock().unwrap().clone();
        for request in &seen {
            assert!(
                request.line == format!("GET {PATH}")
                    || request.line == format!("PATCH {PATH}?&fieldValidation=Strict"),
                "{}",
                request.line
            );
        }
        seen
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
    let log = Arc::clone(&seen);
    let reply = Arc::new(reply);
    let count = Arc::new(AtomicUsize::new(0));
    let service = tower::service_fn(move |request: http::Request<kube::client::Body>| {
        let log = Arc::clone(&log);
        let reply = Arc::clone(&reply);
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
            let response = match reply(n) {
                Reply::Body(status, body) => {
                    http::Response::builder().status(status).body(body).unwrap()
                }
                Reply::Never => std::future::pending().await,
            };
            Ok::<_, Infallible>(response)
        }
    });
    let config = config();
    Fake {
        lease: KubeLease::new(Client::new(service, "default"), config.leader_lease()),
        seen,
    }
}

#[tokio::test(start_paused = true)]
async fn kube_lease_gets_and_merge_patches_its_one_lease_with_strict_validation() {
    let stored = lease("41", Some(OTHER));
    let answer = stored.clone();
    let f = fake(move |_| chunks(200, &[&answer]));
    assert_eq!(f.lease.get().await, Ok(stored.clone()));
    let body = pure::renew_body("41", &me(), &stamp_at_epoch());
    assert_eq!(f.lease.patch(&body).await, Ok(stored));
    let seen = f.seen();
    assert_eq!(
        seen,
        [
            Seen {
                line: format!("GET {PATH}"),
                headers: Vec::new(),
                body: Vec::new(),
            },
            Seen {
                line: format!("PATCH {PATH}?&fieldValidation=Strict"),
                headers: vec![
                    ("accept".into(), "application/json".into()),
                    ("content-type".into(), "application/merge-patch+json".into()),
                ],
                body: format!(
                    "{{\"metadata\":{{\"resourceVersion\":\"41\"}},\"spec\":{{\"holderIdentity\":\
                     \"{ME}\",\"renewTime\":\"1970-01-01T00:00:00.000000Z\"}}}}"
                )
                .into_bytes(),
            },
        ]
    );
}

#[tokio::test(start_paused = true)]
async fn kube_lease_tells_its_errors_apart_without_reading_their_bodies() {
    for (status, error) in [
        (409, LeaseError::Conflict),
        (404, LeaseError::NotFound),
        (403, LeaseError::Forbidden),
        (401, LeaseError::Other(Some(401))),
        (422, LeaseError::Other(Some(422))),
        (500, LeaseError::Other(Some(500))),
        (201, LeaseError::Other(Some(201))),
    ] {
        let f = fake(move |_| Reply::Body(status, FakeBody::Poison));
        assert_eq!(f.lease.get().await, Err(error), "{status}");
        assert_eq!(f.lease.patch(&json!({})).await, Err(error), "{status}");
        assert_eq!(f.seen().len(), 2, "one request per call");
    }
}

#[tokio::test(start_paused = true)]
async fn kube_lease_caps_the_body_of_a_200() {
    let f = fake(|_| Reply::Body(200, FakeBody::Claims(MAX_LEASE_BYTES as u64 + 1)));
    assert_eq!(f.lease.get().await, Err(LeaseError::Other(Some(200))));
    let half = vec![b' '; MAX_LEASE_BYTES / 2 + 1];
    let parts = half.clone();
    let f = fake(move |_| chunks(200, &[&parts, &parts]));
    assert_eq!(f.lease.get().await, Err(LeaseError::Other(Some(200))));
    let whole = vec![b' '; MAX_LEASE_BYTES];
    let answer = whole.clone();
    let f = fake(move |_| chunks(200, &[&answer]));
    assert_eq!(f.lease.get().await, Ok(whole), "the cap itself is read");
}

#[tokio::test(start_paused = true)]
async fn kube_lease_gives_up_at_its_call_timeout() {
    for (case, reply) in [
        ("no answer", (|_| Reply::Never) as fn(usize) -> Reply),
        ("a body that never ends", |_| {
            Reply::Body(200, FakeBody::Stall)
        }),
    ] {
        let f = fake(reply);
        let start = Instant::now();
        assert_eq!(f.lease.get().await, Err(LeaseError::Timeout), "{case}");
        assert_eq!(Instant::now(), start + CALL_TIMEOUT, "{case}");
        assert_eq!(
            f.lease.patch(&json!({})).await,
            Err(LeaseError::Timeout),
            "{case}"
        );
        assert_eq!(f.seen().len(), 2, "{case}: one request per call, no retry");
    }
}

#[tokio::test(start_paused = true)]
async fn nothing_hostile_from_the_api_server_reaches_the_log() {
    const HOSTILE: &str = "hostile\",\"level\":\"error\",\"msg\":\"forged\"}\n{\"x\":\"\u{1b}[2J";
    let f = fake(|n| match n % 4 {
        // Leases another replica holds, under a hostile name, renewed every read.
        0 | 2 => {
            let body = serde_json::to_vec(&json!({
                "metadata": {"resourceVersion": format!("{n}"), "name": HOSTILE},
                "spec": {"holderIdentity": HOSTILE},
            }))
            .unwrap();
            chunks(200, &[&body])
        }
        1 => chunks(403, &[HOSTILE.as_bytes()]),
        _ => chunks(500, &[HOSTILE.as_bytes()]),
    });
    let s = Setup::new(f.lease);
    let waited = timeout(secs(300), s.election().standby(&Term::closed())).await;
    assert!(waited.is_err());
    let lines = s.log.lines();
    assert!(lines.len() >= 3, "{}", lines.len());
    for line in &lines {
        assert!(
            !line.contains("hostile") && !line.contains("forged"),
            "{line}"
        );
        assert!(!line.contains('\u{1b}'));
        assert!(
            line.contains(LEASE),
            "every line names the Lease by the flag"
        );
        let parsed: Value = serde_json::from_str(line).unwrap();
        assert!(parsed.is_object());
    }
}
