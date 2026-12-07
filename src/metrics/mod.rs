//! kurita's own metrics, rendered in the Prometheus text format, and the endpoint that serves
//! them with `/healthz` and `/readyz` (ADR 0008 point 12, accepted; the names are fixed in
//! [Metrics and logs](https://github.com/fedeam/kurita/blob/main/docs/reference/metrics-and-logs.md)).
//!
//! Every family is in one fixed table, [`FAMILIES`], with its help; a labelled family's values
//! are a closed list in the table, and every series is rendered from the start, at 0 until
//! counted. No label takes a value from the cluster: a series is named only through
//! [`Counter`], [`Flag`] and [`Gauge`], whose label values are `&'static str` constants of those
//! lists, so a namespace, a name or any text read from an object has no way in.
//!
//! [`Metrics`] is not `Sync`, as kausa's: the loop that owns it, [`crate::run`], runs on one
//! thread. Nothing here opens a socket: [`answer`] answers one connection its caller accepted,
//! and the loop is that caller.

use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::io;
use std::time::Duration;

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;

use crate::incidents::{Reason, SKIPPED_FIELDS_METRIC};
use crate::remediation::{Action, CreateResult, Skip};

/// Whether a family only goes up or is set.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    /// `counter`: only goes up.
    Counter,
    /// `gauge`: set to its current value.
    Gauge,
}

impl Kind {
    /// The word of the `# TYPE` line.
    pub const fn id(self) -> &'static str {
        match self {
            Kind::Counter => "counter",
            Kind::Gauge => "gauge",
        }
    }
}

/// A family's one label and its closed list of values.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Label {
    /// The label's name.
    pub name: &'static str,
    /// Every value it takes, in the order rendered.
    pub values: &'static [&'static str],
}

/// One metric family.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Family {
    /// The metric's name.
    pub name: &'static str,
    /// Its `# HELP` text.
    pub help: &'static str,
    /// Counter or gauge.
    pub kind: Kind,
    /// Its label, or `None` for one series.
    pub label: Option<Label>,
}

/// The reasons of `kurita_incidents_ignored_total`: an Incident set aside with no decision. The
/// ledger's two (ADR 0008 points 3 and 8), the parse's six in [`Reason::ALL`]'s order (point 1),
/// and the source's `too-large`, a watch line or a list item over 4 MiB, over the heap budget of
/// one JSON value, or nested past the source's `MAX_DEPTH`.
pub const IGNORED_REASONS: &[&str] = &[
    "too-old",
    "at-cap",
    "version",
    "metadata",
    "schema",
    "vocabulary",
    "name",
    "rule",
    "too-large",
];

/// The record's action ids (`src/remediation/record.rs`), in the schema's order: the values of
/// `kurita_decisions_total`. A test keeps it equal to [`Action::ALL`].
pub const ACTION_IDS: [&str; 7] = [
    "none",
    "needs-human",
    "inspect",
    "rollout-undo",
    "delete-evicted-pods",
    "raise-memory-limit",
    "set-image-pull-policy",
];

/// Every family, in the order rendered: the counters, then the gauges.
pub const FAMILIES: [Family; 16] = [
    Family {
        name: "kurita_incidents_ignored_total",
        help: "Incidents set aside without a decision, by `reason`.",
        kind: Kind::Counter,
        label: Some(Label {
            name: "reason",
            values: IGNORED_REASONS,
        }),
    },
    Family {
        name: "kurita_incidents_skipped_total",
        help: "Incidents not decided this time, by `reason` (claimed: its Remediation is \
               already claimed; claimed-full: the names claimed by others are full).",
        kind: Kind::Counter,
        label: Some(Label {
            name: "reason",
            values: Skipped::VALUES,
        }),
    },
    Family {
        name: "kurita_decisions_total",
        help: "Incidents decided, by the record's `action`.",
        kind: Kind::Counter,
        label: Some(Label {
            name: "action",
            values: &ACTION_IDS,
        }),
    },
    Family {
        name: "kurita_remediation_creates_total",
        help: "Creates of a Remediation, by `result` (created; exists: AlreadyExists, claimed \
               by another writer; unknown: a timeout, a reset or any other answer).",
        kind: Kind::Counter,
        label: Some(Label {
            name: "result",
            values: CreateOutcome::VALUES,
        }),
    },
    Family {
        name: "kurita_remediations_deleted_total",
        help: "Remediations deleted by the sweep, by `reason` (retention-or-cap: from the \
               whole list; retention: from a partial list; too-long: from a list over 2000).",
        kind: Kind::Counter,
        label: Some(Label {
            name: "reason",
            values: Deleted::VALUES,
        }),
    },
    Family {
        name: "kurita_events_created_total",
        help: "Creates of the Proposed Event, by `result` (created, exists, failed).",
        kind: Kind::Counter,
        label: Some(Label {
            name: "result",
            values: EventOutcome::VALUES,
        }),
    },
    Family {
        name: "kurita_leadership_changes_total",
        help: "Times this process became leader or stepped down to standby, by `to` (leader, \
               standby).",
        kind: Kind::Counter,
        label: Some(Label {
            name: "to",
            values: Role::VALUES,
        }),
    },
    Family {
        name: "kurita_lease_errors_total",
        help: "Failed calls on the Lease, by `call` (get, patch); conflicts are not errors.",
        kind: Kind::Counter,
        label: Some(Label {
            name: "call",
            values: LeaseCall::VALUES,
        }),
    },
    Family {
        name: "kurita_watch_relists_total",
        help: "Lists of the Incidents after the first of a term.",
        kind: Kind::Counter,
        label: None,
    },
    Family {
        name: "kurita_watch_restarts_total",
        help: "Watches of the Incidents started again after one failed.",
        kind: Kind::Counter,
        label: None,
    },
    Family {
        name: "kurita_incident_fields_skipped_total",
        help: "Fields of an Incident's spec kurita does not know, skipped by the parse.",
        kind: Kind::Counter,
        label: None,
    },
    Family {
        name: "kurita_leader",
        help: "1 while this process holds the Lease and acts, 0 on standby.",
        kind: Kind::Gauge,
        label: None,
    },
    Family {
        name: "kurita_incident_source_ready",
        help: "1 while kausa's Incident resource is installed and listed, else 0.",
        kind: Kind::Gauge,
        label: None,
    },
    Family {
        name: "kurita_ledger_ready",
        help: "1 while this term's list of the Remediations gave a ledger, else 0.",
        kind: Kind::Gauge,
        label: None,
    },
    Family {
        name: "kurita_remediations_listed",
        help: "The count the cap reads: the listed Remediations, plus kurita's creates, minus \
               its deletes.",
        kind: Kind::Gauge,
        label: None,
    },
    Family {
        name: "kurita_remediations_future",
        help: "Listed Remediations dated after the list was made: clock skew.",
        kind: Kind::Gauge,
        label: None,
    },
];

/// A reason of `kurita_incidents_ignored_total`: one of [`IGNORED_REASONS`].
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Ignored(&'static str);

impl Ignored {
    /// `too-old`: 6 hours old or more (ADR 0008 point 3).
    pub const TOO_OLD: Ignored = Ignored("too-old");
    /// `at-cap`: kurita's count of Remediations is 500 or more (ADR 0008 point 8).
    pub const AT_CAP: Ignored = Ignored("at-cap");
    /// `too-large`: an Incident, a watch line or a list item, over the source's cap, skipped
    /// without being parsed.
    pub const TOO_LARGE: Ignored = Ignored("too-large");

    /// The reason of the parse's [`Reason`]: its label (ADR 0008 point 1).
    pub const fn of_parse(reason: Reason) -> Ignored {
        match reason {
            Reason::Version => Ignored("version"),
            Reason::Metadata => Ignored("metadata"),
            Reason::Schema => Ignored("schema"),
            Reason::Vocabulary => Ignored("vocabulary"),
            Reason::Name => Ignored("name"),
            Reason::Rule => Ignored("rule"),
        }
    }

    /// The reason of that id, if it is one of [`IGNORED_REASONS`]: the value is the list's own.
    pub fn named(id: &str) -> Option<Ignored> {
        IGNORED_REASONS
            .iter()
            .find(|r| **r == id)
            .map(|r| Ignored(r))
    }

    /// The label value.
    pub const fn id(self) -> &'static str {
        self.0
    }
}

/// A reason of `kurita_incidents_skipped_total`.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Skipped {
    /// [`Skip::Claimed`].
    Claimed,
    /// [`Skip::ClaimedFull`].
    ClaimedFull,
}

/// A result of `kurita_remediation_creates_total`.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum CreateOutcome {
    /// [`CreateResult::Created`].
    Created,
    /// [`CreateResult::AlreadyExists`].
    Exists,
    /// [`CreateResult::Unknown`].
    Unknown,
}

impl CreateOutcome {
    /// The outcome of the ledger's create result.
    pub fn of(result: &CreateResult<'_>) -> CreateOutcome {
        match result {
            CreateResult::Created(_) => CreateOutcome::Created,
            CreateResult::AlreadyExists => CreateOutcome::Exists,
            CreateResult::Unknown => CreateOutcome::Unknown,
        }
    }
}

/// A reason of `kurita_remediations_deleted_total`: which of the ledger's three selections chose
/// the record (`src/remediation/ledger.rs`). The whole view's does not say whether a record went
/// for its age or for the cap, so neither does this.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Deleted {
    /// `retention-or-cap`: `Ledger::sweep`, from the whole view: its age, or the cap.
    RetentionOrCap,
    /// `retention`: `sweep_by_age`, from a partial view: its age only.
    Retention,
    /// `too-long`: `sweep_too_long`, from a complete list of more than 2,000 items: the oldest.
    TooLong,
}

/// A result of `kurita_events_created_total`.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum EventOutcome {
    /// Created.
    Created,
    /// `AlreadyExists`.
    Exists,
    /// Any other answer, or none.
    Failed,
}

/// A value of `kurita_leadership_changes_total`'s `to`.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Role {
    /// Became leader.
    Leader,
    /// Stepped down to standby.
    Standby,
}

/// A value of `kurita_lease_errors_total`'s `call`.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum LeaseCall {
    /// The `get` of the Lease.
    Get,
    /// The `patch` of the Lease.
    Patch,
}

/// The closed label enums: each value's id, and every id in order.
macro_rules! closed {
    ($($ty:ident { $($variant:ident => $id:literal),+ $(,)? })+) => {$(
        impl $ty {
            /// Every value, in the order rendered.
            pub const ALL: &'static [$ty] = &[$($ty::$variant),+];
            /// Their ids, in the same order.
            pub const VALUES: &'static [&'static str] = &[$($id),+];

            /// The label value.
            pub const fn id(self) -> &'static str {
                match self {
                    $($ty::$variant => $id),+
                }
            }
        }
    )+};
}

closed! {
    Skipped { Claimed => "claimed", ClaimedFull => "claimed-full" }
    CreateOutcome { Created => "created", Exists => "exists", Unknown => "unknown" }
    Deleted {
        RetentionOrCap => "retention-or-cap",
        Retention => "retention",
        TooLong => "too-long",
    }
    EventOutcome { Created => "created", Exists => "exists", Failed => "failed" }
    Role { Leader => "leader", Standby => "standby" }
    LeaseCall { Get => "get", Patch => "patch" }
}

/// A counter's series.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Counter {
    /// `kurita_incidents_ignored_total`.
    IncidentsIgnored(Ignored),
    /// `kurita_incidents_skipped_total`.
    IncidentsSkipped(Skipped),
    /// `kurita_decisions_total`.
    Decisions(Action),
    /// `kurita_remediation_creates_total`.
    RemediationCreates(CreateOutcome),
    /// `kurita_remediations_deleted_total`.
    RemediationsDeleted(Deleted),
    /// `kurita_events_created_total`.
    EventsCreated(EventOutcome),
    /// `kurita_leadership_changes_total`.
    LeadershipChanges(Role),
    /// `kurita_lease_errors_total`.
    LeaseErrors(LeaseCall),
    /// `kurita_watch_relists_total`.
    WatchRelists,
    /// `kurita_watch_restarts_total`.
    WatchRestarts,
    /// `kurita_incident_fields_skipped_total` (ADR 0008 point 1).
    IncidentFieldsSkipped,
}

impl Counter {
    /// The counter of an Incident the ledger gives no create: [`Skip::TooOld`] and
    /// [`Skip::AtCap`] are ignored (ADR 0008 points 3 and 8), the others skipped.
    pub fn of_skip(skip: Skip) -> Counter {
        match skip {
            Skip::TooOld => Counter::IncidentsIgnored(Ignored::TOO_OLD),
            Skip::AtCap => Counter::IncidentsIgnored(Ignored::AT_CAP),
            Skip::Claimed => Counter::IncidentsSkipped(Skipped::Claimed),
            Skip::ClaimedFull => Counter::IncidentsSkipped(Skipped::ClaimedFull),
        }
    }

    /// The family's name and the label value.
    fn series(self) -> (&'static str, Option<&'static str>) {
        match self {
            Counter::IncidentsIgnored(r) => ("kurita_incidents_ignored_total", Some(r.id())),
            Counter::IncidentsSkipped(r) => ("kurita_incidents_skipped_total", Some(r.id())),
            Counter::Decisions(a) => ("kurita_decisions_total", Some(a.id())),
            Counter::RemediationCreates(r) => ("kurita_remediation_creates_total", Some(r.id())),
            Counter::RemediationsDeleted(r) => ("kurita_remediations_deleted_total", Some(r.id())),
            Counter::EventsCreated(r) => ("kurita_events_created_total", Some(r.id())),
            Counter::LeadershipChanges(r) => ("kurita_leadership_changes_total", Some(r.id())),
            Counter::LeaseErrors(c) => ("kurita_lease_errors_total", Some(c.id())),
            Counter::WatchRelists => ("kurita_watch_relists_total", None),
            Counter::WatchRestarts => ("kurita_watch_restarts_total", None),
            Counter::IncidentFieldsSkipped => (SKIPPED_FIELDS_METRIC, None),
        }
    }
}

/// A gauge that is 0 or 1.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Flag {
    /// `kurita_incident_source_ready` (ADR 0008 point 9).
    IncidentSourceReady,
    /// `kurita_ledger_ready`.
    LedgerReady,
}

impl Flag {
    fn name(self) -> &'static str {
        match self {
            Flag::IncidentSourceReady => "kurita_incident_source_ready",
            Flag::LedgerReady => "kurita_ledger_ready",
        }
    }
}

/// A gauge that holds a count.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Gauge {
    /// `kurita_remediations_listed`: `Ledger::count`.
    RemediationsListed,
    /// `kurita_remediations_future`: `Ledger::future_dated`.
    RemediationsFuture,
}

impl Gauge {
    fn name(self) -> &'static str {
        match self {
            Gauge::RemediationsListed => "kurita_remediations_listed",
            Gauge::RemediationsFuture => "kurita_remediations_future",
        }
    }
}

/// The name of the gauge rendered from [`Metrics::is_leading`].
const LEADER: &str = "kurita_leader";

/// The registry. Every series of [`FAMILIES`] is rendered, at 0 until counted or set.
#[derive(Debug, Default)]
pub struct Metrics {
    /// Counters and gauges by family name and label value; a missing series is 0.
    series: RefCell<BTreeMap<(&'static str, Option<&'static str>), u64>>,
    /// Set by the loop once it serves; never cleared.
    ready: Cell<bool>,
    /// Whether this process holds the Lease and acts. kurita always runs with a Lease, so it
    /// starts as a standby.
    leading: Cell<bool>,
}

impl Metrics {
    /// Adds one to a counter.
    pub fn inc(&self, counter: Counter) {
        self.add(counter, 1);
    }

    /// Adds `by` to a counter, saturating.
    pub fn add(&self, counter: Counter, by: u64) {
        let mut series = self.series.borrow_mut();
        let value = series.entry(counter.series()).or_default();
        *value = value.saturating_add(by);
    }

    /// Sets a 0-or-1 gauge.
    pub fn set_flag(&self, flag: Flag, on: bool) {
        self.series
            .borrow_mut()
            .insert((flag.name(), None), u64::from(on));
    }

    /// Sets a count gauge.
    pub fn set_gauge(&self, gauge: Gauge, value: usize) {
        let value = u64::try_from(value).unwrap_or(u64::MAX);
        self.series.borrow_mut().insert((gauge.name(), None), value);
    }

    /// Marks the process ready: `/readyz` answers `ready` or `standby` from then on.
    pub fn set_ready(&self) {
        self.ready.set(true);
    }

    /// Whether [`Metrics::set_ready`] was called.
    pub fn is_ready(&self) -> bool {
        self.ready.get()
    }

    /// Sets whether this process holds the Lease: `kurita_leader`, and `/readyz`'s word.
    pub fn set_leading(&self, leading: bool) {
        self.leading.set(leading);
    }

    /// Whether this process holds the Lease.
    pub fn is_leading(&self) -> bool {
        self.leading.get()
    }

    /// The whole exposition: [`FAMILIES`] in order, each label's values in the list's order.
    pub fn render(&self) -> String {
        let series = self.series.borrow();
        let mut out = String::new();
        for family in FAMILIES {
            let _ = writeln!(out, "# HELP {} {}", family.name, escape_help(family.help));
            let _ = writeln!(out, "# TYPE {} {}", family.name, family.kind.id());
            let Some(label) = family.label else {
                let value = if family.name == LEADER {
                    u64::from(self.is_leading())
                } else {
                    series.get(&(family.name, None)).copied().unwrap_or(0)
                };
                let _ = writeln!(out, "{} {value}", family.name);
                continue;
            };
            for id in label.values {
                let value = series.get(&(family.name, Some(*id))).copied().unwrap_or(0);
                let _ = writeln!(
                    out,
                    "{}{{{}=\"{}\"}} {value}",
                    family.name,
                    label.name,
                    escape(id)
                );
            }
        }
        out
    }
}

/// A label value escaped for the text format: `\`, `"` and the line feed.
pub fn escape(value: &str) -> String {
    value
        .replace('\\', "\\\\")
        .replace('"', "\\\"")
        .replace('\n', "\\n")
}

/// A help text escaped for the text format: `\` and the line feed.
fn escape_help(help: &str) -> String {
    help.replace('\\', "\\\\").replace('\n', "\\n")
}

/// The longest request line read: more is not read, and the line is answered as cut.
pub const MAX_REQUEST_LINE: usize = 1024;

/// The limit to read the request line, and again to write the answer.
pub const IO_TIMEOUT: Duration = Duration::from_secs(2);

/// Answers one connection, as kausa's: reads at most [`MAX_REQUEST_LINE`] bytes, up to the first
/// line end, within [`IO_TIMEOUT`]; sets `has_line` once it has them; answers from the first line
/// through [`respond`], with `connection: close`, within [`IO_TIMEOUT`] again; and closes. A
/// client that sends no line in time gets nothing. Nothing past the path is parsed.
///
/// The caller accepts the connections and must bound how many it answers at once: each holds
/// the stream, a 1 KiB buffer and one rendering for up to twice [`IO_TIMEOUT`]. While `has_line`
/// is false the future has written nothing, so dropping it only closes a connection that has
/// sent no request yet.
pub async fn answer(mut stream: TcpStream, metrics: &Metrics, has_line: &Cell<bool>) {
    let mut buffer = [0u8; MAX_REQUEST_LINE];
    let read = tokio::time::timeout(IO_TIMEOUT, request_line(&mut stream, &mut buffer)).await;
    let Ok(Ok(n)) = read else {
        return;
    };
    has_line.set(true);
    let request = String::from_utf8_lossy(&buffer[..n]);
    let first = request.lines().next().unwrap_or_default();
    let (status, content_type, body) = respond(first, metrics);
    let response = format!(
        "HTTP/1.1 {status}\r\ncontent-type: {content_type}\r\ncontent-length: {}\r\n\
         connection: close\r\n\r\n{body}",
        body.len()
    );
    let _ = tokio::time::timeout(IO_TIMEOUT, stream.write_all(response.as_bytes())).await;
    let _ = stream.shutdown().await;
}

/// Reads until a line end, the end of the stream or a full buffer.
async fn request_line(stream: &mut TcpStream, buffer: &mut [u8]) -> io::Result<usize> {
    let mut filled = 0;
    while filled < buffer.len() {
        let n = stream.read(&mut buffer[filled..]).await?;
        filled += n;
        if n == 0 || buffer[filled - n..filled].contains(&b'\n') {
            break;
        }
    }
    Ok(filled)
}

/// The status, content type and body for a request line: `GET` of `/metrics`, `/healthz` or
/// `/readyz` (a query is dropped), `404` for another path, `405` for another method. `/readyz`
/// is `ready` when ready and leading, `standby` when ready only, and `503 starting` before.
pub fn respond(request_line: &str, metrics: &Metrics) -> (&'static str, &'static str, String) {
    let mut parts = request_line.split_whitespace();
    let (method, path) = (
        parts.next().unwrap_or_default(),
        parts.next().unwrap_or_default(),
    );
    let path = path.split('?').next().unwrap_or_default();
    match (method, path) {
        ("GET", "/metrics") => ("200 OK", "text/plain; version=0.0.4", metrics.render()),
        ("GET", "/healthz") => ("200 OK", "text/plain", "ok\n".into()),
        ("GET", "/readyz") if metrics.is_ready() && metrics.is_leading() => {
            ("200 OK", "text/plain", "ready\n".into())
        }
        ("GET", "/readyz") if metrics.is_ready() => ("200 OK", "text/plain", "standby\n".into()),
        ("GET", "/readyz") => ("503 Service Unavailable", "text/plain", "starting\n".into()),
        ("GET", _) => ("404 Not Found", "text/plain", "not found\n".into()),
        _ => (
            "405 Method Not Allowed",
            "text/plain",
            "method not allowed\n".into(),
        ),
    }
}

#[cfg(test)]
mod tests;
