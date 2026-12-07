//! The planner against scripted answers, on Tokio's paused clock: the order of a term's calls,
//! what each answer leads to, and what is counted and logged.

use std::cell::RefCell;
use std::io;
use std::time::Duration;

use serde_json::Value;

use super::{
    FIRST, Fake, Feed, NS, T0, incident, incidents, inspect, lines, messages, needs_human, parsed,
    record, record_name, time, unread, value,
};
use crate::decision::{LiveJob, ObjectName, PER_NAMESPACE_PER_HOUR, Read, Uid};
use crate::incidents::{NOT_INSTALLED, Reason};
use crate::live_reads::Reading;
use crate::metrics::{EventOutcome, FAMILIES, Metrics};
use crate::record_requests::{CreateAnswer, DeleteResult};
use crate::remediation::{CAP, DAY, HOUR, MAX_CLAIMED, MAX_LISTED, RetentionDays, SWEEP_BATCH};
use crate::run::term::{Gate, Work};
use crate::run::{LIST_RETRY, SWEEP_INTERVAL};
use crate::source::{Event, Ignore, State};

/// `--remediation-days` in these tests.
const DAYS: u16 = 30;

/// A term's parts and its run.
struct Setup {
    fake: Fake,
    gate: Gate,
    metrics: Metrics,
    out: RefCell<Vec<u8>>,
}

impl Setup {
    /// A term whose wall clock starts at `base`.
    fn new(base: u64) -> Setup {
        Setup {
            fake: Fake::new(base),
            gate: Gate::default(),
            metrics: Metrics::default(),
            out: RefCell::new(Vec::new()),
        }
    }

    /// Runs the term with `feed` as its source for `limit` of the paused clock: `None` when it
    /// was still running.
    async fn run(&self, feed: Feed, limit: Duration) -> Option<io::Result<()>> {
        let holds = self.fake.holds();
        let work = Work {
            api: &self.fake,
            term: &holds,
            gate: &self.gate,
            days: RetentionDays::new(DAYS).unwrap(),
            metrics: &self.metrics,
            out: &self.out,
        };
        let calls = self.fake.calls.clone();
        let start = move || {
            calls.borrow_mut().push("source".to_owned());
            feed
        };
        tokio::time::timeout(limit, work.run(start)).await.ok()
    }

    fn value(&self, series: &str) -> u64 {
        value(&self.metrics, series)
    }

    fn messages(&self) -> Vec<String> {
        messages(&self.out.borrow())
    }

    fn lines(&self) -> Vec<Value> {
        lines(&self.out.borrow())
    }
}

/// A minute after the Incidents were created: every one is decidable.
const NOW: u64 = T0 + 60;

const SECOND: Duration = Duration::from_secs(1);

fn decisions(setup: &Setup, action: &str) -> u64 {
    setup.value(&format!("kurita_decisions_total{{action=\"{action}\"}}"))
}

fn creates(setup: &Setup, result: &str) -> u64 {
    setup.value(&format!(
        "kurita_remediation_creates_total{{result=\"{result}\"}}"
    ))
}

fn events(setup: &Setup, result: &str) -> u64 {
    setup.value(&format!(
        "kurita_events_created_total{{result=\"{result}\"}}"
    ))
}

fn ignored(setup: &Setup, reason: &str) -> u64 {
    setup.value(&format!(
        "kurita_incidents_ignored_total{{reason=\"{reason}\"}}"
    ))
}

fn skipped(setup: &Setup, reason: &str) -> u64 {
    setup.value(&format!(
        "kurita_incidents_skipped_total{{reason=\"{reason}\"}}"
    ))
}

fn deleted(setup: &Setup, reason: &str) -> u64 {
    setup.value(&format!(
        "kurita_remediations_deleted_total{{reason=\"{reason}\"}}"
    ))
}

/// The Job is there and has not failed: `none{not-reproduced}`.
fn not_failed() -> Reading {
    let mut observations = unread();
    observations.job = Read::Found(LiveJob {
        uid: Uid::from_bytes([2; 16]),
        name: ObjectName::new("nightly").unwrap(),
        failed: false,
    });
    Reading {
        observations,
        managed_by: None,
    }
}

#[tokio::test(start_paused = true)]
async fn one_incident_runs_every_step_in_order() {
    let setup = Setup::new(NOW);
    setup.fake.read_takes.set(Duration::from_secs(3));
    assert!(
        setup
            .run(Feed::of(incidents([7])), SECOND * 5)
            .await
            .is_none()
    );
    let record = record_name(7);
    let event = setup.fake.event_bodies.borrow()[0]["metadata"]["name"]
        .as_str()
        .unwrap()
        .to_owned();
    assert_eq!(
        setup.fake.calls(),
        [
            "list".to_owned(),
            "source".to_owned(),
            format!("read {NS}/{record}"),
            "holds".to_owned(),
            format!("create {NS}/{record}"),
            "holds".to_owned(),
            format!("event {NS}/{event}"),
        ]
    );
    assert_eq!(decisions(&setup, "inspect"), 1);
    assert_eq!(creates(&setup, "created"), 1);
    assert_eq!(events(&setup, "created"), 1);
    assert_eq!(setup.value("kurita_ledger_ready"), 1);
    assert_eq!(setup.value("kurita_remediations_listed"), 1);
    // The Event is built from the body sent, at the time its create answered: after the reads'
    // 3 s, while the record's `proposedAt` is the Incident's `now`.
    let body = &setup.fake.bodies.borrow()[0];
    assert_eq!(body["spec"]["proposedAt"], time(NOW).to_string());
    assert_eq!(
        setup.fake.event_bodies.borrow()[0],
        crate::remediation::proposed_event(body, time(NOW + 3)).unwrap()
    );
    assert_eq!(
        setup.messages(),
        ["remediation create", "proposed event create"]
    );
}

#[tokio::test(start_paused = true)]
async fn the_source_starts_after_the_first_sweeps_deletes() {
    let setup = Setup::new(NOW);
    let old = NOW - u64::from(DAYS) * DAY;
    let items = vec![
        record("other", 1, old - 30, old, "inspect"),
        record("other", 2, old - 31, old - 1, "inspect"),
    ];
    let names: Vec<String> = items
        .iter()
        .map(|item| item["metadata"]["name"].as_str().unwrap().to_owned())
        .collect();
    setup.fake.list_once(items, true);
    assert!(setup.run(Feed::of(incidents([7])), SECOND).await.is_none());
    let calls = setup.fake.calls();
    assert_eq!(
        calls[..6],
        [
            "list".to_owned(),
            "holds".to_owned(),
            format!("delete other/{}", names[1]),
            "holds".to_owned(),
            format!("delete other/{}", names[0]),
            "source".to_owned(),
        ]
    );
    assert_eq!(calls[6], format!("read {NS}/{}", record_name(7)));
    assert_eq!(deleted(&setup, "retention-or-cap"), 2);
}

#[tokio::test(start_paused = true)]
async fn a_hundred_incidents_in_one_namespace_spend_the_hourly_budget() {
    let setup = Setup::new(NOW);
    assert!(
        setup
            .run(Feed::of(incidents(1..=100)), SECOND)
            .await
            .is_none()
    );
    let budget = u64::from(PER_NAMESPACE_PER_HOUR);
    assert_eq!(budget, 10);
    assert_eq!(decisions(&setup, "inspect"), budget);
    assert_eq!(decisions(&setup, "needs-human"), 100 - budget);
    assert_eq!(creates(&setup, "created"), 100);
    assert_eq!(events(&setup, "created"), budget);
    assert_eq!(setup.fake.count("read "), 100);
    assert_eq!(setup.fake.count("event "), 10);
    let bodies = setup.fake.bodies.borrow();
    for body in &bodies[..10] {
        assert_eq!(body["spec"]["action"], "inspect");
    }
    for body in &bodies[10..] {
        assert_eq!(body["spec"]["action"], "needs-human");
        assert_eq!(body["spec"]["reason"], "budget");
    }
}

#[tokio::test(start_paused = true)]
async fn an_unknown_create_spends_the_budget_and_sends_no_event() {
    let setup = Setup::new(NOW);
    setup
        .fake
        .creates
        .replace((0..10).map(|_| Some(CreateAnswer::Unknown)).collect());
    assert!(
        setup
            .run(Feed::of(incidents(1..=11)), SECOND)
            .await
            .is_none()
    );
    assert_eq!(creates(&setup, "unknown"), 10);
    assert_eq!(decisions(&setup, "inspect"), 10);
    // The eleventh finds the namespace's hour spent by the ten unknown results.
    assert_eq!(decisions(&setup, "needs-human"), 1);
    assert_eq!(setup.fake.bodies.borrow()[10]["spec"]["reason"], "budget");
    assert_eq!(setup.fake.count("event "), 0);
    assert_eq!(events(&setup, "created"), 0);
}

#[tokio::test(start_paused = true)]
async fn already_exists_claims_the_name_and_sends_no_event() {
    let setup = Setup::new(NOW);
    setup
        .fake
        .creates
        .replace([Some(CreateAnswer::AlreadyExists)].into());
    let mut feed = incidents([7]);
    feed.push(Event::Relisted);
    feed.extend(incidents([7]));
    assert!(setup.run(Feed::of(feed), SECOND).await.is_none());
    assert_eq!(creates(&setup, "exists"), 1);
    assert_eq!(setup.fake.count("event "), 0);
    assert_eq!(setup.fake.count("read "), 1);
    assert_eq!(setup.fake.count("create "), 1);
    assert_eq!(skipped(&setup, "claimed"), 1);
}

#[tokio::test(start_paused = true)]
async fn the_unknown_fields_of_every_incident_handed_over_are_counted() {
    let setup = Setup::new(NOW);
    let mut value = incident(7);
    value["spec"]["severity"] = Value::from("high");
    value["spec"]["facts"]["restarts"] = Value::from(3);
    let parsed = crate::incidents::parse(&value).expect("a good Incident");
    assert_eq!(parsed.skipped, 2);
    // The second is claimed and decides nothing: its fields are counted all the same.
    let feed = [
        Event::Incident(Box::new(parsed.clone())),
        Event::Relisted,
        Event::Incident(Box::new(parsed)),
    ];
    assert!(setup.run(Feed::of(feed), SECOND).await.is_none());
    assert_eq!(setup.fake.count("create "), 1);
    assert_eq!(skipped(&setup, "claimed"), 1);
    assert_eq!(setup.value("kurita_incident_fields_skipped_total"), 4);
}

#[tokio::test(start_paused = true)]
async fn a_created_record_without_a_proposal_sends_no_event() {
    for (reading, action) in [(needs_human(), "needs-human"), (not_failed(), "none")] {
        let setup = Setup::new(NOW);
        setup.fake.reading.replace(reading);
        assert!(setup.run(Feed::of(incidents([7])), SECOND).await.is_none());
        assert_eq!(decisions(&setup, action), 1, "{action}");
        assert_eq!(creates(&setup, "created"), 1, "{action}");
        assert_eq!(setup.fake.count("event "), 0, "{action}");
        assert_eq!(setup.fake.count("holds"), 1, "{action}");
    }
}

#[tokio::test(start_paused = true)]
async fn a_created_proposal_sends_exactly_one_event() {
    for outcome in [
        EventOutcome::Created,
        EventOutcome::Exists,
        EventOutcome::Failed,
    ] {
        let setup = Setup::new(NOW);
        setup.fake.events.replace([outcome].into());
        assert!(setup.run(Feed::of(incidents([7])), SECOND).await.is_none());
        assert_eq!(setup.fake.count("event "), 1);
        let id = match outcome {
            EventOutcome::Created => "created",
            EventOutcome::Exists => "exists",
            EventOutcome::Failed => "failed",
        };
        assert_eq!(events(&setup, id), 1);
        assert_eq!(setup.lines()[1]["result"], id);
    }
}

#[tokio::test(start_paused = true)]
async fn a_term_that_ends_during_the_reads_creates_nothing() {
    let setup = Setup::new(NOW);
    setup.fake.close_on.set(Some("read "));
    setup.fake.read_takes.set(Duration::from_secs(3));
    assert!(
        setup
            .run(Feed::of(incidents([7])), SECOND * 5)
            .await
            .is_none()
    );
    assert_eq!(setup.fake.count("read "), 1);
    assert_eq!(setup.fake.count("create "), 0);
    assert_eq!(setup.fake.calls().last().unwrap(), "holds");
    assert_eq!(decisions(&setup, "inspect"), 0);
}

#[tokio::test(start_paused = true)]
async fn a_term_that_ends_between_the_create_and_the_event_sends_no_event() {
    let setup = Setup::new(NOW);
    setup.fake.close_on.set(Some("create "));
    assert!(setup.run(Feed::of(incidents([7])), SECOND).await.is_none());
    assert_eq!(setup.fake.count("create "), 1);
    assert_eq!(setup.fake.count("event "), 0);
    // The create's answer is still committed and counted.
    assert_eq!(creates(&setup, "created"), 1);
    assert_eq!(setup.value("kurita_remediations_listed"), 1);
    assert_eq!(setup.fake.calls().last().unwrap(), "holds");
}

#[tokio::test(start_paused = true)]
async fn a_stop_during_the_reads_creates_nothing() {
    let setup = Setup::new(NOW);
    setup.fake.read_takes.set(Duration::from_secs(3));
    let run = setup.run(Feed::of(incidents([7, 8])), SECOND * 10);
    let stop = async {
        tokio::time::sleep(SECOND).await;
        setup.gate.stop();
    };
    let (result, ()) = tokio::join!(run, stop);
    assert!(matches!(result, Some(Ok(()))), "it returns once stopped");
    assert_eq!(setup.fake.count("read "), 1);
    assert_eq!(setup.fake.count("create "), 0);
}

#[tokio::test(start_paused = true)]
async fn at_the_cap_nothing_is_read_or_created() {
    let setup = Setup::new(NOW);
    let records = (0..CAP as u64)
        .map(|n| record("other", 1_000 + n, NOW - HOUR, NOW - 60, "needs-human"))
        .collect();
    setup.fake.list_once(records, true);
    assert!(setup.run(Feed::of(incidents([7])), SECOND).await.is_none());
    assert_eq!(ignored(&setup, "at-cap"), 1);
    assert_eq!(setup.fake.count("read "), 0);
    assert_eq!(setup.fake.count("create "), 0);
    assert_eq!(setup.fake.count("delete "), 0);
    assert_eq!(setup.value("kurita_remediations_listed"), CAP as u64);
}

#[tokio::test(start_paused = true)]
async fn a_too_old_incident_is_counted_and_not_read() {
    let setup = Setup::new(T0 + 6 * HOUR + 1);
    assert!(setup.run(Feed::of(incidents([7])), SECOND).await.is_none());
    assert_eq!(ignored(&setup, "too-old"), 1);
    assert_eq!(setup.fake.count("read "), 0);
    assert_eq!(setup.fake.count("create "), 0);
}

#[tokio::test(start_paused = true)]
async fn the_age_is_checked_before_the_claim() {
    let setup = Setup::new(T0 + 6 * HOUR + 1);
    // The Incident's Remediation is listed, so its name is claimed, and the Incident is too old:
    // the age is checked first, and the claim is not looked at.
    let listed = record(NS, 7, FIRST, T0 + 60, "inspect");
    assert_eq!(listed["metadata"]["name"], record_name(7));
    setup.fake.list_once(vec![listed], true);
    assert!(setup.run(Feed::of(incidents([7])), SECOND).await.is_none());
    assert_eq!(setup.fake.count("delete "), 0);
    assert_eq!(ignored(&setup, "too-old"), 1);
    assert_eq!(skipped(&setup, "claimed"), 0);
}

#[tokio::test(start_paused = true)]
async fn five_hundred_claimed_then_a_relist_read_and_create_nothing() {
    let setup = Setup::new(NOW);
    let mut feed = incidents(1..=500);
    feed.push(Event::Relisted);
    feed.extend(incidents(1..=500));
    assert!(setup.run(Feed::of(feed), SECOND).await.is_none());
    assert_eq!(setup.fake.count("read "), 500);
    assert_eq!(setup.fake.count("create "), 500);
    assert_eq!(skipped(&setup, "claimed"), 500);
    assert_eq!(setup.value("kurita_watch_relists_total"), 1);
}

#[tokio::test(start_paused = true)]
async fn names_claimed_by_others_fill_up() {
    let setup = Setup::new(NOW);
    setup.fake.creates.replace(
        (0..MAX_CLAIMED)
            .map(|_| Some(CreateAnswer::AlreadyExists))
            .collect(),
    );
    let n = MAX_CLAIMED as u64 + 1;
    assert!(
        setup
            .run(Feed::of(incidents(1..=n)), SECOND)
            .await
            .is_none()
    );
    assert_eq!(creates(&setup, "exists"), MAX_CLAIMED as u64);
    assert_eq!(skipped(&setup, "claimed-full"), 1);
    assert_eq!(setup.fake.count("read "), MAX_CLAIMED);
}

/// `count` Remediations in `other`, seven hours old, the first ten of them past the retention.
fn many(count: u64) -> Vec<Value> {
    (0..count)
        .map(|n| {
            let created = if n < 10 {
                NOW - (u64::from(DAYS) * DAY) - n
            } else {
                NOW - 7 * HOUR - n
            };
            record("other", 10_000 + n, created - 30, created, "needs-human")
        })
        .collect()
}

#[tokio::test(start_paused = true)]
async fn a_list_over_two_thousand_decides_nothing_and_deletes_the_oldest() {
    let setup = Setup::new(NOW);
    setup.fake.list_once(many(MAX_LISTED as u64 + 1), true);
    let wait = LIST_RETRY - SECOND;
    assert!(setup.run(Feed::of(incidents([7])), wait).await.is_none());
    let calls = setup.fake.calls();
    assert_eq!(calls[0], "list");
    assert_eq!(setup.fake.count("list"), 1);
    assert_eq!(setup.fake.count("source"), 0);
    assert_eq!(setup.fake.count("read "), 0);
    assert_eq!(setup.fake.count("create "), 0);
    // Each delete is asked for right before it is sent.
    assert_eq!(setup.fake.count("delete "), SWEEP_BATCH);
    for pair in calls[1..].chunks(2) {
        assert_eq!(pair[0], "holds");
        assert!(pair[1].starts_with("delete other/"));
    }
    // The ten past the retention are among the oldest, and are not deleted twice.
    assert_eq!(deleted(&setup, "too-long"), SWEEP_BATCH as u64);
    assert_eq!(deleted(&setup, "retention"), 0);
    assert_eq!(setup.value("kurita_ledger_ready"), 0);
    let lines = setup.lines();
    assert_eq!(
        lines[0]["msg"],
        "no ledger: nothing is decided until a list gives one"
    );
    assert_eq!(lines[0]["reason"], "too-long");
    assert_eq!(lines[0]["retry_seconds"], 60);
    assert_eq!(lines[1]["msg"], "remediations swept");
    assert_eq!(lines[1]["deleted"], SWEEP_BATCH);
}

#[tokio::test(start_paused = true)]
async fn a_list_that_gives_no_ledger_is_listed_again_after_the_wait() {
    for complete in [true, false] {
        let setup = Setup::new(NOW);
        let items = if complete {
            many(MAX_LISTED as u64 + 1)
        } else {
            many(20)
        };
        setup.fake.lists.replace(
            [
                super::Listing { items, complete },
                super::Listing {
                    items: Vec::new(),
                    complete: true,
                },
            ]
            .into(),
        );
        let run = setup.run(Feed::of(incidents([7])), LIST_RETRY + SECOND);
        assert!(run.await.is_none());
        assert_eq!(setup.fake.count("list"), 2, "complete {complete}");
        assert_eq!(setup.fake.count("source"), 1);
        assert_eq!(setup.fake.count("create "), 1);
        assert_eq!(setup.value("kurita_ledger_ready"), 1);
    }
}

#[tokio::test(start_paused = true)]
async fn an_incomplete_list_decides_nothing_and_deletes_by_age_only() {
    let setup = Setup::new(NOW);
    setup.fake.list_once(many(20), false);
    let wait = LIST_RETRY - SECOND;
    assert!(setup.run(Feed::of(incidents([7])), wait).await.is_none());
    assert_eq!(setup.fake.count("list"), 1);
    assert_eq!(setup.fake.count("source"), 0);
    assert_eq!(setup.fake.count("read "), 0);
    assert_eq!(setup.fake.count("delete "), 10);
    assert_eq!(deleted(&setup, "retention"), 10);
    assert_eq!(setup.value("kurita_ledger_ready"), 0);
    assert_eq!(setup.lines()[0]["reason"], "incomplete");
    // A new term lists at once, then again after the wait.
    assert!(setup.run(Feed::of([]), LIST_RETRY + SECOND).await.is_none());
    assert_eq!(setup.fake.count("list"), 3);
}

#[tokio::test(start_paused = true)]
async fn an_incomplete_list_deletes_at_most_two_thousand_by_age() {
    let setup = Setup::new(NOW);
    let old = NOW - u64::from(DAYS) * DAY;
    let items: Vec<Value> = (0..MAX_LISTED as u64 + 5)
        .map(|n| record("other", 20_000 + n, old - 30 - n, old - n, "needs-human"))
        .collect();
    let first: Vec<String> = items[..MAX_LISTED]
        .iter()
        .map(|item| {
            format!(
                "delete other/{}",
                item["metadata"]["name"].as_str().unwrap()
            )
        })
        .collect();
    setup.fake.list_once(items, false);
    let wait = LIST_RETRY - SECOND;
    assert!(setup.run(Feed::of([]), wait).await.is_none());
    // Every item is past the retention; the first 2,000 read are selected, the rest are not.
    let deletes: Vec<String> = setup
        .fake
        .calls()
        .into_iter()
        .filter(|call| call.starts_with("delete "))
        .collect();
    assert_eq!(deletes, first);
    assert_eq!(deleted(&setup, "retention"), MAX_LISTED as u64);
    let swept = &setup.lines()[1];
    assert_eq!(swept["msg"], "remediations swept");
    assert_eq!(swept["selected"], MAX_LISTED);
}

#[tokio::test(start_paused = true)]
async fn a_delete_not_answered_deleted_leaves_the_ledger() {
    for (answer, left) in [
        (DeleteResult::Deleted, 1),
        (DeleteResult::PreconditionFailed, 2),
        (DeleteResult::NotFound, 2),
    ] {
        let setup = Setup::new(NOW);
        let old = NOW - u64::from(DAYS) * DAY;
        setup.fake.list_once(
            vec![
                record("other", 1, old - 30, old, "inspect"),
                record("other", 2, NOW - 90, NOW - 60, "needs-human"),
            ],
            true,
        );
        setup.fake.deletes.replace([answer].into());
        assert!(setup.run(Feed::of([]), SECOND).await.is_none());
        assert_eq!(setup.fake.count("delete "), 1);
        assert_eq!(
            setup.value("kurita_remediations_listed"),
            left,
            "{answer:?}"
        );
        let counted = u64::from(answer == DeleteResult::Deleted);
        assert_eq!(deleted(&setup, "retention-or-cap"), counted);
        assert_eq!(setup.lines()[0]["not_deleted"], 1 - counted);
    }
}

#[tokio::test(start_paused = true)]
async fn the_ledger_is_swept_every_ten_minutes_without_a_second_list() {
    let setup = Setup::new(NOW);
    // Past the retention five minutes into the term.
    let created = NOW - u64::from(DAYS) * DAY + 300;
    setup.fake.list_once(
        vec![record("other", 1, created - 30, created, "inspect")],
        true,
    );
    let limit = SWEEP_INTERVAL * 2 + SECOND;
    assert!(setup.run(Feed::of([]), limit).await.is_none());
    assert_eq!(setup.fake.count("list"), 1);
    assert_eq!(setup.fake.count("delete "), 1);
    assert_eq!(deleted(&setup, "retention-or-cap"), 1);
    assert_eq!(setup.value("kurita_remediations_listed"), 0);
}

#[tokio::test(start_paused = true)]
async fn a_source_not_installed_is_logged_once_a_minute() {
    let setup = Setup::new(NOW);
    let feed = Feed::of([Event::State(State::NotInstalled)]);
    let limit = Duration::from_secs(150);
    assert!(setup.run(feed, limit).await.is_none());
    let messages = setup.messages();
    assert_eq!(messages, [NOT_INSTALLED; 3], "at 0, 60 and 120 seconds");
    assert_eq!(setup.value("kurita_incident_source_ready"), 0);
    assert_eq!(setup.value("kurita_ledger_ready"), 1);
}

#[tokio::test(start_paused = true)]
async fn the_source_states_set_the_gauge_and_log_each_change() {
    let setup = Setup::new(NOW);
    let feed = Feed::of([
        Event::State(State::Forbidden),
        Event::State(State::Forbidden),
        Event::State(State::Failing),
        Event::State(State::Ready),
        Event::State(State::Ready),
    ]);
    assert!(setup.run(feed, Duration::from_secs(600)).await.is_none());
    assert_eq!(
        setup.messages(),
        [
            "kausa's Incidents cannot be read: the list or the watch is forbidden",
            "kausa's Incidents cannot be read: the list or the watch is failing",
            "incident source ready",
        ]
    );
    assert_eq!(setup.value("kurita_incident_source_ready"), 1);
}

#[tokio::test(start_paused = true)]
async fn the_source_events_are_counted_and_logged_at_their_rates() {
    let setup = Setup::new(NOW);
    let at = || {
        Some((
            crate::decision::Namespace::new(NS).unwrap(),
            ObjectName::new("kausa.bad").unwrap(),
        ))
    };
    let feed = Feed::of([
        Event::Ignored {
            reason: Ignore::Parse(Reason::Rule),
            at: at(),
        },
        Event::Ignored {
            reason: Ignore::Parse(Reason::Rule),
            at: at(),
        },
        Event::Ignored {
            reason: Ignore::TooLarge,
            at: None,
        },
        Event::Ignored {
            reason: Ignore::TooLarge,
            at: None,
        },
        Event::Relisted,
        Event::Restarted,
        Event::Overflow,
        Event::Overflow,
    ]);
    assert!(setup.run(feed, SECOND).await.is_none());
    assert_eq!(ignored(&setup, "rule"), 2);
    assert_eq!(ignored(&setup, "too-large"), 2);
    assert_eq!(setup.value("kurita_watch_relists_total"), 1);
    assert_eq!(setup.value("kurita_watch_restarts_total"), 1);
    let lines = setup.lines();
    assert_eq!(lines.len(), 3, "one line per reason a minute");
    assert_eq!(lines[0]["msg"], "incident ignored");
    assert_eq!(lines[0]["reason"], "rule");
    assert_eq!(lines[0]["namespace"], NS);
    assert_eq!(lines[0]["name"], "kausa.bad");
    assert_eq!(lines[1]["reason"], "too-large");
    assert!(lines[1].get("namespace").is_none());
    assert_eq!(
        lines[2]["msg"],
        "incident queue full: an Incident is read again by the next list"
    );
}

#[tokio::test(start_paused = true)]
async fn the_source_is_read_while_an_incident_is_decided() {
    let setup = Setup::new(NOW);
    setup.fake.read_takes.set(Duration::from_secs(5));
    let mut feed = incidents([7]);
    feed.extend([Event::Relisted, Event::State(State::Ready)]);
    feed.extend(incidents([8]));
    let run = setup.run(Feed::of(feed), Duration::from_secs(2));
    assert!(run.await.is_none());
    // Mid-read of the first Incident: the events behind it are already counted, the second
    // Incident waits.
    assert_eq!(setup.fake.count("read "), 1);
    assert_eq!(setup.value("kurita_watch_relists_total"), 1);
    assert_eq!(setup.value("kurita_incident_source_ready"), 1);
}

#[test]
fn the_incident_fixture_is_a_good_d008() {
    let parsed = parsed(7);
    assert_eq!(
        parsed.identity.name().record_name().as_str(),
        record_name(7)
    );
    assert_eq!(incident(7)["spec"]["firstSeen"], time(FIRST).to_string());
    let _ = inspect();
}

/// Every family and the test that shows the event that moves it.
const FAMILY_EVENTS: [(&str, &str); 16] = [
    (
        "kurita_incidents_ignored_total",
        "term::the_source_events_are_counted_and_logged_at_their_rates, \
         term::a_too_old_incident_is_counted_and_not_read, \
         term::at_the_cap_nothing_is_read_or_created",
    ),
    (
        "kurita_incidents_skipped_total",
        "term::five_hundred_claimed_then_a_relist_read_and_create_nothing, \
         term::names_claimed_by_others_fill_up",
    ),
    (
        "kurita_decisions_total",
        "term::a_hundred_incidents_in_one_namespace_spend_the_hourly_budget",
    ),
    (
        "kurita_remediation_creates_total",
        "term::an_unknown_create_spends_the_budget_and_sends_no_event, \
         term::already_exists_claims_the_name_and_sends_no_event",
    ),
    (
        "kurita_remediations_deleted_total",
        "term::a_delete_not_answered_deleted_leaves_the_ledger, \
         term::a_list_over_two_thousand_decides_nothing_and_deletes_the_oldest, \
         term::an_incomplete_list_decides_nothing_and_deletes_by_age_only",
    ),
    (
        "kurita_events_created_total",
        "term::a_created_proposal_sends_exactly_one_event",
    ),
    (
        "kurita_leadership_changes_total",
        "driver::a_standby_sends_only_lease_reads_and_takes_over",
    ),
    (
        "kurita_lease_errors_total",
        "driver::a_failed_lease_read_is_counted_and_not_ready",
    ),
    (
        "kurita_watch_relists_total",
        "term::the_source_events_are_counted_and_logged_at_their_rates",
    ),
    (
        "kurita_watch_restarts_total",
        "term::the_source_events_are_counted_and_logged_at_their_rates",
    ),
    (
        "kurita_incident_fields_skipped_total",
        "term::the_unknown_fields_of_every_incident_handed_over_are_counted",
    ),
    (
        "kurita_leader",
        "driver::from_start_to_the_first_remediation_in_order",
    ),
    (
        "kurita_incident_source_ready",
        "term::the_source_states_set_the_gauge_and_log_each_change",
    ),
    (
        "kurita_ledger_ready",
        "term::a_list_over_two_thousand_decides_nothing_and_deletes_the_oldest",
    ),
    (
        "kurita_remediations_listed",
        "term::a_delete_not_answered_deleted_leaves_the_ledger",
    ),
    (
        "kurita_remediations_future",
        "term::a_listed_record_dated_after_the_list_is_counted",
    ),
];

#[test]
fn every_family_has_its_event_and_test() {
    let named: Vec<&str> = FAMILY_EVENTS.iter().map(|(family, _)| *family).collect();
    let families: Vec<&str> = FAMILIES.iter().map(|family| family.name).collect();
    assert_eq!(named, families);
    let sources = [include_str!("term.rs"), include_str!("driver.rs")];
    for (family, tests) in FAMILY_EVENTS {
        for test in tests.split(", ") {
            let (file, name) = test.split_once("::").unwrap();
            let source = if file == "term" {
                sources[0]
            } else {
                sources[1]
            };
            assert!(
                source.contains(&format!("async fn {name}()"))
                    || source.contains(&format!("fn {name}()")),
                "{family}: no test {test}"
            );
            assert!(
                source.contains(family.trim_end_matches("_total"))
                    || source.contains(&family["kurita_".len()..]),
                "{family}: {file} never reads it"
            );
        }
    }
}

#[tokio::test(start_paused = true)]
async fn a_listed_record_dated_after_the_list_is_counted() {
    let setup = Setup::new(NOW);
    setup.fake.list_once(
        vec![record("other", 1, NOW + 60, NOW + 600, "needs-human")],
        true,
    );
    assert!(setup.run(Feed::of([]), SECOND).await.is_none());
    assert_eq!(setup.value("kurita_remediations_future"), 1);
    assert_eq!(setup.fake.count("delete "), 0);
}
