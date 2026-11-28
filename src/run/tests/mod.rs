//! The loop's tests: the planner against scripted answers (`term`), and the driver against a fake
//! API server, with the election, the endpoint and the signals (`driver`).

mod driver;
mod term;

use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::future::{Future, pending};
use std::io;
use std::rc::Rc;
use std::time::Duration;

use serde_json::{Value, json};
use tokio::time::Instant;

use super::term::{Api, Hold, Incidents};
use crate::decision::{Listed, LiveJob, Namespace, ObjectName, Observations, Read, Uid};
use crate::incidents::{Parsed, parse};
use crate::live_reads::Reading;
use crate::metrics::{EventOutcome, Metrics};
use crate::record_requests::{CreateAnswer, DeleteResult, ListEnd};
use crate::remediation::{API_VERSION, Create, Deletion, Fingerprint, KIND, ListReader, Time};
use crate::source::{Event, Take};

/// The Incidents' namespace.
const NS: &str = "shop";

/// 2026-11-24T00:00:00Z: the Incidents' `creationTimestamp`.
const T0: u64 = 1_795_478_400;

/// The Incidents' `firstSeen`, two minutes before [`T0`].
const FIRST: u64 = T0 - 120;

fn time(seconds: u64) -> Time {
    Time::from_unix(seconds).unwrap()
}

fn uid_text(n: u8) -> String {
    Uid::from_bytes([n; 16]).to_string()
}

/// A `D008` Incident in [`NS`] of fingerprint `fp`, first seen at [`FIRST`], created at [`T0`]:
/// the Job `nightly`, UID 2.
fn incident(fp: u64) -> Value {
    let fingerprint = Fingerprint::from_u64(fp).to_string();
    json!({
        "apiVersion": "kausa.fedeam.com/v1alpha1",
        "kind": "Incident",
        "metadata": {
            "name": format!("kausa.{fingerprint}.{FIRST}"),
            "namespace": NS,
            "uid": Uid::from_bytes(fp.to_be_bytes().repeat(2).try_into().unwrap()).to_string(),
            "creationTimestamp": time(T0).to_string(),
        },
        "spec": {
            "detection": "D008",
            "fingerprint": fingerprint,
            "firstSeen": time(FIRST).to_string(),
            "settledAt": time(FIRST + 30).to_string(),
            "object": {"apiVersion": "batch/v1", "kind": "Job", "name": "nightly",
                "uid": uid_text(2)},
            "facts": {
                "reason": "BackoffLimitExceeded",
                "podsSeen": 0,
                "podsSeenIsMinimum": false,
                "podsNow": 0,
            },
            "missing": [],
        },
    })
}

/// The parse of [`incident`].
fn parsed(fp: u64) -> Parsed {
    parse(&incident(fp)).expect("a good Incident")
}

/// The record name of [`incident`]'s Remediation.
fn record_name(fp: u64) -> String {
    format!("kurita.{fp:016x}.{FIRST}")
}

/// A listed Remediation in `namespace` named for fingerprint `fp` and `first`, created at
/// `created`, with `action`, a UID and a `resourceVersion`.
fn record(namespace: &str, fp: u64, first: u64, created: u64, action: &str) -> Value {
    let mut uid = [0u8; 16];
    uid[..8].copy_from_slice(&fp.to_be_bytes());
    uid[8..].copy_from_slice(&created.to_be_bytes());
    json!({
        "apiVersion": API_VERSION,
        "kind": KIND,
        "metadata": {
            "name": format!("kurita.{fp:016x}.{first}"),
            "namespace": namespace,
            "uid": Uid::from_bytes(uid).to_string(),
            "resourceVersion": "12345",
            "creationTimestamp": time(created).to_string(),
        },
        "spec": {
            "incident": {"fingerprint": format!("{fp:016x}")},
            "action": action,
        },
    })
}

/// Every read failed: `needs-human`, which spends nothing.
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

/// The Job failed: `inspect{previous-logs}`, a proposal, within the budget.
fn inspect() -> Reading {
    let mut observations = unread();
    observations.job = Read::Found(LiveJob {
        uid: Uid::from_bytes([2; 16]),
        name: ObjectName::new("nightly").unwrap(),
        failed: true,
    });
    Reading {
        observations,
        managed_by: None,
    }
}

/// What reading the Incident found: `needs-human`.
fn needs_human() -> Reading {
    Reading {
        observations: unread(),
        managed_by: None,
    }
}

/// One list's answer: its items, read to the end or cut short.
#[derive(Clone)]
struct Listing {
    items: Vec<Value>,
    complete: bool,
}

/// The calls of a term, in order, as words: `list`, `delete <ns>/<name>`, `read <ns>/<record>`,
/// `create <ns>/<name>`, `event <ns>/<name>`, `holds`, `source`.
type Calls = Rc<RefCell<Vec<String>>>;

/// The term's requests, scripted. The wall clock is `base` plus the (paused) Tokio clock since
/// the fake was made.
struct Fake {
    calls: Calls,
    base: u64,
    origin: Instant,
    /// Each list's answer in turn; the last one again once they run out.
    lists: RefCell<VecDeque<Listing>>,
    /// Each delete's answer in turn; `Deleted` once they run out.
    deletes: RefCell<VecDeque<DeleteResult>>,
    reading: RefCell<Reading>,
    read_takes: Cell<Duration>,
    /// Each create's answer in turn; once they run out, `201` with the body sent, a UID, a
    /// `resourceVersion` and the wall clock's `creationTimestamp`.
    creates: RefCell<VecDeque<Option<CreateAnswer>>>,
    created: Cell<u64>,
    events: RefCell<VecDeque<EventOutcome>>,
    /// The term, closed by the call whose word starts with `close_on`.
    hold: Rc<Cell<bool>>,
    close_on: Cell<Option<&'static str>>,
    /// Bodies sent.
    bodies: RefCell<Vec<Value>>,
    event_bodies: RefCell<Vec<Value>>,
}

impl Fake {
    /// A fake whose wall clock starts at `base`, with an empty complete list and the inspect
    /// reading.
    fn new(base: u64) -> Fake {
        Fake {
            calls: Rc::new(RefCell::new(Vec::new())),
            base,
            origin: Instant::now(),
            lists: RefCell::new(VecDeque::from([Listing {
                items: Vec::new(),
                complete: true,
            }])),
            deletes: RefCell::new(VecDeque::new()),
            reading: RefCell::new(inspect()),
            read_takes: Cell::new(Duration::ZERO),
            creates: RefCell::new(VecDeque::new()),
            created: Cell::new(0),
            events: RefCell::new(VecDeque::new()),
            hold: Rc::new(Cell::new(true)),
            close_on: Cell::new(None),
            bodies: RefCell::new(Vec::new()),
            event_bodies: RefCell::new(Vec::new()),
        }
    }

    fn list_once(&self, items: Vec<Value>, complete: bool) {
        self.lists
            .replace(VecDeque::from([Listing { items, complete }]));
    }

    fn call(&self, word: String) {
        if self
            .close_on
            .get()
            .is_some_and(|prefix| word.starts_with(prefix))
        {
            self.hold.set(false);
        }
        self.calls.borrow_mut().push(word);
    }

    fn holds(&self) -> Holds {
        Holds {
            on: self.hold.clone(),
            calls: self.calls.clone(),
        }
    }

    fn calls(&self) -> Vec<String> {
        self.calls.borrow().clone()
    }

    fn count(&self, prefix: &str) -> usize {
        self.calls
            .borrow()
            .iter()
            .filter(|c| c.starts_with(prefix))
            .count()
    }
}

impl Api for Fake {
    fn now(&self) -> io::Result<Time> {
        Ok(time(self.base + self.origin.elapsed().as_secs()))
    }

    fn list(
        &self,
        mut reader: ListReader,
        also: &mut dyn FnMut(&Value),
    ) -> impl Future<Output = ListEnd> {
        self.call("list".to_owned());
        let listing = {
            let mut lists = self.lists.borrow_mut();
            if lists.len() > 1 {
                lists.pop_front().unwrap()
            } else {
                lists.front().cloned().unwrap()
            }
        };
        for item in &listing.items {
            reader.read(item);
            also(item);
        }
        let end = if listing.complete {
            ListEnd::Complete(reader.complete())
        } else {
            ListEnd::Incomplete(reader.incomplete())
        };
        async move { end }
    }

    fn delete(&self, deletion: &Deletion) -> impl Future<Output = DeleteResult> {
        self.call(format!(
            "delete {}/{}",
            deletion.namespace.as_str(),
            deletion.name.as_str()
        ));
        let result = self
            .deletes
            .borrow_mut()
            .pop_front()
            .unwrap_or(DeleteResult::Deleted);
        async move { result }
    }

    fn read(&self, parsed: &Parsed) -> impl Future<Output = Reading> {
        let identity = &parsed.identity;
        self.call(format!(
            "read {}/{}",
            identity.namespace().as_str(),
            identity.name().record_name().as_str()
        ));
        let reading = self.reading.borrow().clone();
        let takes = self.read_takes.get();
        async move {
            tokio::time::sleep(takes).await;
            reading
        }
    }

    fn create(&self, create: &Create<'_>) -> impl Future<Output = CreateAnswer> {
        let body = create.body().clone();
        self.call(format!(
            "create {}/{}",
            body["metadata"]["namespace"].as_str().unwrap(),
            body["metadata"]["name"].as_str().unwrap()
        ));
        self.bodies.borrow_mut().push(body.clone());
        let answer = self.creates.borrow_mut().pop_front().flatten();
        let answer = answer.unwrap_or_else(|| {
            let n = self.created.get() + 1;
            self.created.set(n);
            let mut object = body;
            object["metadata"]["uid"] = json!(Uid::from_bytes([n as u8; 16]).to_string());
            object["metadata"]["resourceVersion"] = json!(n.to_string());
            object["metadata"]["creationTimestamp"] = json!(self.now().unwrap().to_string());
            CreateAnswer::Created(object)
        });
        async move { answer }
    }

    fn create_event(
        &self,
        namespace: &Namespace,
        event: &Value,
    ) -> impl Future<Output = EventOutcome> {
        self.call(format!(
            "event {}/{}",
            namespace.as_str(),
            event["metadata"]["name"].as_str().unwrap()
        ));
        self.event_bodies.borrow_mut().push(event.clone());
        let outcome = self
            .events
            .borrow_mut()
            .pop_front()
            .unwrap_or(EventOutcome::Created);
        async move { outcome }
    }
}

/// The term, asked: recorded as `holds`.
struct Holds {
    on: Rc<Cell<bool>>,
    calls: Calls,
}

impl Hold for Holds {
    fn holds(&self) -> bool {
        self.calls.borrow_mut().push("holds".to_owned());
        self.on.get()
    }
}

/// The Incident source, scripted: its events in order, then nothing. While a decision runs
/// (`Take::NoIncident`), an Incident at the front waits.
struct Feed(VecDeque<Event>);

impl Feed {
    fn of(events: impl IntoIterator<Item = Event>) -> Feed {
        Feed(events.into_iter().collect())
    }
}

impl Incidents for Feed {
    fn next(&mut self, take: Take) -> impl Future<Output = Event> {
        let queue = &mut self.0;
        async move {
            let held = matches!(
                (queue.front(), take),
                (None, _) | (Some(Event::Incident(_)), Take::NoIncident)
            );
            if !held && let Some(event) = queue.pop_front() {
                return event;
            }
            pending().await
        }
    }
}

/// The Incident events of fingerprints `fps`.
fn incidents(fps: impl IntoIterator<Item = u64>) -> Vec<Event> {
    fps.into_iter()
        .map(|fp| Event::Incident(Box::new(parsed(fp))))
        .collect()
}

/// One series' value in the exposition, such as `kurita_decisions_total{action="inspect"}`.
fn value(metrics: &Metrics, series: &str) -> u64 {
    let rendered = metrics.render();
    let line = rendered
        .lines()
        .find(|line| {
            line.rsplit_once(' ')
                .is_some_and(|(name, _)| name == series)
        })
        .unwrap_or_else(|| panic!("no series {series}"));
    line.rsplit_once(' ').unwrap().1.parse().unwrap()
}

/// The log's lines, each one JSON object.
fn lines(out: &[u8]) -> Vec<Value> {
    std::str::from_utf8(out)
        .unwrap()
        .lines()
        .map(|line| serde_json::from_str(line).expect("one JSON object per line"))
        .collect()
}

/// The log's messages, in order.
fn messages(out: &[u8]) -> Vec<String> {
    lines(out)
        .iter()
        .map(|line| line["msg"].as_str().unwrap().to_owned())
        .collect()
}
