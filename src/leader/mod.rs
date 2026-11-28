//! The election of the one replica that proposes (0006 point 10), on one Lease, as kausa's (its
//! ADR 0019): a standby waits until this replica holds the Lease, a leader holds it while it
//! renews, and the term says, before every write, whether this replica may act. The decisions
//! are in [`pure`]; this module makes the calls, keeps the time, counts and logs. The loop of
//! `kurita run` ([`crate::run`]) runs it.
//!
//! The contract:
//!
//! - **Two calls, on one name.** `get`, and a JSON merge patch of `spec` with strict field
//!   validation under the `metadata.resourceVersion` last read ([`LeaseApi`]). The Lease is never
//!   created, updated, listed, watched or deleted: the chart installs it, and the Role allows
//!   `get` and `patch` on that one name. A missing Lease (`404`) and a refused call (`403`) each
//!   log their own fixed [`hint`].
//! - **Bounded.** Each call within [`CALL_TIMEOUT`], the release within [`RELEASE_TIMEOUT`];
//!   through the API server ([`KubeLease`]) each is one request, and the body of a `200` is read
//!   up to [`MAX_LEASE_BYTES`]. The body of any other status is never read: a failure is a closed
//!   word ([`LeaseError`]) with the status code at most.
//! - **Nothing read from the Lease is logged, sent or reused**, beyond its version, echoed as the
//!   next precondition, and its holder, compared with this replica's identity where it is parsed
//!   and never kept. Every line names the Lease by the flag's own checked value.
//! - **Monotonic time only.** A standby takes the Lease once it has seen its version unchanged
//!   for [`LEASE_DURATION`]; a leader acts until [`RENEW_DEADLINE`] after it *sent* its last good
//!   renewal. The times and the duration the Lease carries are written for other readers and
//!   never read.
//!
//! **The precondition.** A patch of the Lease carries its `resourceVersion` only, as 0008 point 3
//! says (and 0006's last update). That is what the precondition needs here: a merge patch with a
//! stale `metadata.resourceVersion` gets `409` (kausa's ADR 0019, line 39, checked in kind). As a
//! hypothesis, not checked against a cluster, a Lease deleted and installed again under the same
//! name has a new `resourceVersion`, which a patch built from the old one does not carry, so it
//! gets `409` too. A UID would add nothing a version does not already refuse while that holds, and
//! reading it would take a third field from the Lease.

pub mod pure;

#[cfg(test)]
mod tests;

use std::cell::{Cell, RefCell};
use std::future::Future;
use std::io::{self, Write};
use std::pin::pin;
use std::time::{Duration, SystemTime};

use k8s_openapi::jiff::Timestamp;
use kube::Client;
use kube::client::Body;
use kube::core::Request;
use kube::core::params::{GetParams, Patch, PatchParams, ValidationDirective};
use serde_json::Value;
use tokio::time::{Instant, MissedTickBehavior, interval, sleep_until, timeout};

use crate::cli::LeaderLease;
use crate::decision::ObjectName;
use crate::live_reads::LiveClient;
use crate::live_reads::api::read_capped;
use crate::log::{self, Field, Level};
use crate::metrics::{Counter, LeaseCall, Metrics, Role};
use crate::remediation::Time;
use pure::{AfterConflict, Observed, Stamp, Standby};
pub use pure::{
    CALL_TIMEOUT, LEASE_DURATION, RELEASE_TIMEOUT, RENEW_DEADLINE, RETRY_PERIOD, WRITE_BOUND,
};

/// How often a `lease error` that lasts is logged again; it is counted every time.
pub const LEASE_ERROR_PERIOD: Duration = Duration::from_secs(60);

/// The largest body of a `200` read from the Lease. What kurita and the chart write is a few
/// hundred bytes: a name, a holder of at most 253 bytes, two times and a number, and the Helm
/// labels and annotations. 64 KiB leaves two orders of magnitude for what else the API server
/// keeps (`managedFields`) and for labels added by hand, and a Lease larger than that is not one
/// this election can be on: whoever can grow it can already take it.
pub const MAX_LEASE_BYTES: usize = 64 * 1024;

/// The two calls on the Lease, so that tests can script them. Nothing is spawned, so the futures
/// need not be `Send`. An answer is the Lease's JSON as the API server sent it, read by
/// [`pure::observe`] alone.
pub trait LeaseApi {
    /// Reads the Lease.
    fn get(&self) -> impl Future<Output = Result<Vec<u8>, LeaseError>>;
    /// Sends `body` as a JSON merge patch with strict field validation, and returns the Lease as
    /// written.
    fn patch(&self, body: &Value) -> impl Future<Output = Result<Vec<u8>, LeaseError>>;
}

/// A failed call on the Lease: a closed word, with the status code at most. The server's text is
/// never read: it can quote the stored Lease.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum LeaseError {
    /// `409`: the Lease was written since its version was read. Not counted as an error.
    Conflict,
    /// `404`: the Lease does not exist. kurita never creates it.
    NotFound,
    /// `403`.
    Forbidden,
    /// No whole answer within the call's bound.
    Timeout,
    /// Any other status, with its code; a `200` that is not a Lease kurita can patch (over
    /// [`MAX_LEASE_BYTES`], cut short, not JSON, no `resourceVersion`, an empty one or `"0"`), as
    /// `Some(200)`; and no answer at all (the connection failed), as `None`.
    Other(Option<u16>),
}

impl LeaseError {
    /// The error's word, logged as `error`.
    pub const fn id(self) -> &'static str {
        match self {
            LeaseError::Conflict => "conflict",
            LeaseError::NotFound => "not-found",
            LeaseError::Forbidden => "forbidden",
            LeaseError::Timeout => "timeout",
            LeaseError::Other(_) => "other",
        }
    }

    /// The status code, logged as `status`: the one of the answer, when there was one.
    pub const fn status(self) -> Option<u16> {
        match self {
            LeaseError::Conflict => Some(409),
            LeaseError::NotFound => Some(404),
            LeaseError::Forbidden => Some(403),
            LeaseError::Timeout => None,
            LeaseError::Other(status) => status,
        }
    }

    /// A status the election does not act on.
    fn of_status(status: u16) -> LeaseError {
        match status {
            409 => LeaseError::Conflict,
            404 => LeaseError::NotFound,
            403 => LeaseError::Forbidden,
            _ => LeaseError::Other(Some(status)),
        }
    }

    /// A `200` whose body is not a Lease kurita can patch.
    const UNUSABLE: LeaseError = LeaseError::Other(Some(200));
}

/// What to do about an error, logged beside it as `hint`: on `403` and `404` only.
pub fn hint(error: LeaseError) -> Option<&'static str> {
    match error {
        LeaseError::Forbidden => Some(
            "kurita needs get and patch on this Lease, and nothing else \
             (docs/reference/leader-election.md)",
        ),
        LeaseError::NotFound => Some(
            "kurita never creates this Lease: the chart installs it; run helm upgrade, or create \
             it once if your deploy tool skips Leases (Argo CD does)",
        ),
        _ => None,
    }
}

/// The Lease through the API server: each call one request on
/// `/apis/coordination.k8s.io/v1/namespaces/<namespace>/leases/<name>`, within [`CALL_TIMEOUT`],
/// reading the body of a `200` only, up to [`MAX_LEASE_BYTES`].
///
/// The client must be built without kube's retry layer (`Config::default_retry = false`), as the
/// live reads' is, so that one call is one request.
pub struct KubeLease {
    client: Client,
    path: String,
    name: String,
}

impl KubeLease {
    /// The Lease of `--leader-lease`, through `client`.
    pub fn new(client: Client, lease: &LeaderLease) -> KubeLease {
        KubeLease {
            client,
            path: format!(
                "/apis/coordination.k8s.io/v1/namespaces/{}/leases",
                lease.namespace().as_str()
            ),
            name: lease.name().as_str().to_owned(),
        }
    }

    /// The Lease of `--leader-lease`, through the client [`crate::live_reads::client`] built,
    /// whose retry layer is off: what `kurita run` uses.
    pub fn from_live(client: &LiveClient, lease: &LeaderLease) -> KubeLease {
        KubeLease::new(client.kube().clone(), lease)
    }

    async fn send(
        &self,
        request: Result<http::Request<Vec<u8>>, kube::core::request::Error>,
    ) -> Result<Vec<u8>, LeaseError> {
        // A request kube-core cannot build (it validates the name, already checked) is no answer.
        let request = request.map_err(|_| LeaseError::Other(None))?;
        let call = async {
            let response = self
                .client
                .send(request.map(Body::from))
                .await
                .map_err(|_| LeaseError::Other(None))?;
            match response.status().as_u16() {
                // The body of any other status is never read: it is the server's text.
                200 => read_capped(response.into_body(), MAX_LEASE_BYTES)
                    .await
                    .ok_or(LeaseError::UNUSABLE),
                status => Err(LeaseError::of_status(status)),
            }
        };
        bounded(CALL_TIMEOUT, call).await
    }
}

impl LeaseApi for KubeLease {
    async fn get(&self) -> Result<Vec<u8>, LeaseError> {
        self.send(Request::new(&self.path).get(&self.name, &GetParams::default()))
            .await
    }

    async fn patch(&self, body: &Value) -> Result<Vec<u8>, LeaseError> {
        let params = PatchParams {
            field_validation: Some(ValidationDirective::Strict),
            ..PatchParams::default()
        };
        self.send(Request::new(&self.path).patch(&self.name, &params, &Patch::Merge(body)))
            .await
    }
}

/// `call`, or [`LeaseError::Timeout`] once `limit` has passed (the call is dropped).
async fn bounded(
    limit: Duration,
    call: impl Future<Output = Result<Vec<u8>, LeaseError>>,
) -> Result<Vec<u8>, LeaseError> {
    timeout(limit, call)
        .await
        .unwrap_or(Err(LeaseError::Timeout))
}

/// The term: whether this replica may act now, asked before every write, and the version of the
/// Lease it last used, the precondition of the release. Closed whenever the term ends.
#[derive(Debug)]
pub struct Term {
    end: Cell<Instant>,
    version: RefCell<Option<String>>,
}

impl Term {
    /// A term that does not hold: a standby's, until it takes the Lease.
    pub fn closed() -> Term {
        Term {
            end: Cell::new(Instant::now()),
            version: RefCell::new(None),
        }
    }

    /// Whether this replica may act now. A term ends on its own at its end, with no timer.
    pub fn holds(&self) -> bool {
        Instant::now() < self.end.get()
    }

    /// Ends the term now and forgets its version.
    pub fn close(&self) {
        self.end.set(Instant::now());
        self.version.replace(None);
    }

    fn extend_to(&self, end: Instant) {
        self.end.set(end);
    }

    fn version(&self) -> Option<String> {
        self.version.borrow().clone()
    }

    fn set_version(&self, version: &str) {
        self.version.replace(Some(version.to_owned()));
    }
}

/// The Lease just taken: what [`Election::hold`] starts from.
#[derive(Debug)]
pub struct Acquired {
    /// The version the acquire returned: the precondition of the first renewal.
    version: String,
    /// When the acquire was sent: the term ends [`RENEW_DEADLINE`] after it.
    sent: Instant,
}

/// Why a leader stopped holding the Lease.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Lost {
    /// No renewal succeeded within [`RENEW_DEADLINE`] of the last good one: `not-renewed`.
    NotRenewed,
    /// After a conflict, the Lease named another holder, or none: `held-by-another`.
    HeldByAnother,
}

impl Lost {
    /// The reason's word, logged as `reason`.
    pub const fn id(self) -> &'static str {
        match self {
            Lost::NotRenewed => "not-renewed",
            Lost::HeldByAnother => "held-by-another",
        }
    }
}

/// The outcome of one renewal attempt.
enum Renewal {
    /// A renewal sent at `sent` was written; `version` is what it returned (`None`: keep the last,
    /// and let the next renewal's conflict read it).
    Renewed {
        version: Option<String>,
        sent: Instant,
    },
    /// Not renewed: counted and logged, or a second conflict. `version` is a newer one read after a
    /// conflict.
    Failed { version: Option<String> },
    /// After a conflict, the Lease names another holder, or none.
    HeldByAnother,
}

/// The election of this replica on one Lease: the calls, this replica's identity, the metrics
/// it sets and the log it writes. Its three drivers are [`Election::standby`],
/// [`Election::hold`] and [`Election::release`]; each returns an error only when the log cannot
/// be written or the wall clock is outside the years 1970 to 9999.
pub struct Election<'a, A, W> {
    api: &'a A,
    lease: &'a LeaderLease,
    me: &'a ObjectName,
    metrics: &'a Metrics,
    out: RefCell<W>,
    /// Per call (`get`, `patch`), the error last logged and when.
    logged: RefCell<[Option<(LeaseError, Instant)>; 2]>,
}

impl<'a, A: LeaseApi, W: Write> Election<'a, A, W> {
    /// The election on `lease` (the flag's), as `me` (`POD_NAME`, checked), through `api`,
    /// setting `metrics` and logging to `out`.
    pub fn new(
        api: &'a A,
        lease: &'a LeaderLease,
        me: &'a ObjectName,
        metrics: &'a Metrics,
        out: W,
    ) -> Self {
        Election {
            api,
            lease,
            me,
            metrics,
            out: RefCell::new(out),
            logged: RefCell::new([None, None]),
        }
    }

    /// Waits as a standby until this replica holds the Lease: reads it at once and then every
    /// [`RETRY_PERIOD`], and sends the acquire patch when the Lease is free, names this replica,
    /// or is unchanged for [`LEASE_DURATION`]. The first read that leaves it a standby (a wait,
    /// or a conflict on its acquire) marks it ready and logs `standby`, once per call. A missing
    /// Lease is never created. On success, extends `term`, counts the change and sets
    /// `kurita_leader`, then logs `leading`: the term holds from the return, [`RENEW_DEADLINE`]
    /// after the acquire was sent.
    ///
    /// An `Err` (the log could not be written, or the wall clock is out of range) leaves `term` as
    /// it is: closed, or, when only the `leading` line failed, extended and counted, ending by its
    /// own clock. The caller stops writing.
    pub async fn standby(&self, term: &Term) -> io::Result<Acquired> {
        let mut announced = false;
        let mut seen: Option<pure::Seen> = None;
        let mut reads = interval(RETRY_PERIOD);
        reads.set_missed_tick_behavior(MissedTickBehavior::Delay);
        loop {
            reads.tick().await;
            let Some(observed) = self.get().await? else {
                continue;
            };
            let now = Instant::now();
            let current = pure::seen(seen.take(), &observed, now);
            let decision = pure::standby(&observed, &current, now);
            seen = Some(current);
            if decision == Standby::Take {
                let sent = Instant::now();
                let body = pure::acquire_body(&observed.version, self.me, &stamp()?);
                match self.acquire(&body).await? {
                    Ok(written) => {
                        term.extend_to(pure::term_end(sent));
                        term.set_version(&written.version);
                        self.metrics.inc(Counter::LeadershipChanges(Role::Leader));
                        self.metrics.set_leading(true);
                        self.line(Level::Info, "leading", &[])?;
                        return Ok(Acquired {
                            version: written.version,
                            sent,
                        });
                    }
                    // Another replica won this version.
                    Err(LeaseError::Conflict) => {}
                    // Counted and logged: read again.
                    Err(_) => continue,
                }
            }
            self.metrics.set_ready();
            if !announced {
                announced = true;
                self.line(Level::Info, "standby", &[])?;
            }
        }
    }

    /// Holds the Lease: renews every [`RETRY_PERIOD`] and extends `term` after each good
    /// renewal. The deadline, [`RENEW_DEADLINE`] after the last good renewal was sent, is raced
    /// first against the renewals, so a hung call never delays the step-down. Returns when the
    /// term ends unrenewed or the Lease names another holder; either way `term` is closed first,
    /// then the change counted and `kurita_leader` cleared, and `leadership lost` logged last.
    ///
    /// An `Err` (the log could not be written, or the wall clock is out of range) leaves `term` as
    /// it is: while it holds, it ends by its own clock, [`RENEW_DEADLINE`] after the last good
    /// renewal was sent; when the failed line was `leadership lost`, it is already closed, the
    /// change counted and `kurita_leader` cleared. The caller stops writing.
    pub async fn hold(&self, acquired: Acquired, term: &Term) -> io::Result<Lost> {
        let mut version = acquired.version;
        let mut next = acquired.sent + RETRY_PERIOD;
        let end = pure::term_end(acquired.sent);
        term.extend_to(end);
        term.set_version(&version);
        let mut deadline = pin!(sleep_until(end));
        let lost = loop {
            let (renewal, began) = tokio::select! {
                biased;
                () = &mut deadline => {
                    term.close();
                    break Lost::NotRenewed;
                }
                result = self.renew(&version, next) => result?,
            };
            next = began + RETRY_PERIOD;
            match renewal {
                Renewal::Renewed {
                    version: written,
                    sent,
                } => {
                    if let Some(written) = written {
                        version = written;
                        term.set_version(&version);
                    }
                    let end = pure::term_end(sent);
                    term.extend_to(end);
                    deadline.as_mut().reset(end);
                }
                Renewal::Failed { version: read } => {
                    if let Some(read) = read {
                        version = read;
                        term.set_version(&version);
                    }
                }
                Renewal::HeldByAnother => {
                    term.close();
                    break Lost::HeldByAnother;
                }
            }
        };
        self.metrics.inc(Counter::LeadershipChanges(Role::Standby));
        self.metrics.set_leading(false);
        self.line(
            Level::Warn,
            "leadership lost",
            &[Field::word("reason", lost.id())],
        )?;
        Ok(lost)
    }

    /// Releases the Lease at shutdown, once the writes have stopped, while `term` holds: closes
    /// `term` first, so nothing writes after it, clears `kurita_leader`, and sends one release
    /// patch with the term's version within [`RELEASE_TIMEOUT`], logged as `lease released` or
    /// `lease release failed` (and counted, but for a conflict). Nothing when the term does not
    /// hold.
    pub async fn release(&self, term: &Term) -> io::Result<()> {
        if !term.holds() {
            return Ok(());
        }
        let Some(version) = term.version() else {
            return Ok(());
        };
        term.close();
        self.metrics.set_leading(false);
        let body = pure::release_body(&version, &stamp()?);
        match bounded(RELEASE_TIMEOUT, self.api.patch(&body)).await {
            Ok(_) => self.line(Level::Info, "lease released", &[]),
            Err(error) => {
                if error != LeaseError::Conflict {
                    self.metrics.inc(Counter::LeaseErrors(LeaseCall::Patch));
                }
                let mut fields = vec![Field::word("error", error.id())];
                if let Some(status) = error.status() {
                    fields.push(Field::number("status", u64::from(status)));
                }
                self.line(Level::Warn, "lease release failed", &fields)
            }
        }
    }

    /// One renewal attempt, begun at `at`: the renew patch with `version`; after a conflict, one
    /// read and, while the Lease still names this replica (a label change moved the version), one
    /// more renew patch with the version read. Returns the outcome and when the attempt began.
    async fn renew(&self, version: &str, at: Instant) -> io::Result<(Renewal, Instant)> {
        sleep_until(at).await;
        let began = Instant::now();
        let body = pure::renew_body(version, self.me, &stamp()?);
        let renewal = match self.renew_patch(&body).await? {
            Ok(written) => Renewal::Renewed {
                version: written,
                sent: began,
            },
            Err(LeaseError::Conflict) => self.after_conflict().await?,
            Err(_) => Renewal::Failed { version: None },
        };
        Ok((renewal, began))
    }

    /// The read after a renewal's conflict, and the one renewal it may allow.
    async fn after_conflict(&self) -> io::Result<Renewal> {
        let Some(observed) = self.get().await? else {
            return Ok(Renewal::Failed { version: None });
        };
        let version = match pure::after_conflict(&observed) {
            AfterConflict::HeldByAnother => return Ok(Renewal::HeldByAnother),
            AfterConflict::RenewWith(version) => version,
        };
        let sent = Instant::now();
        let body = pure::renew_body(&version, self.me, &stamp()?);
        Ok(match self.renew_patch(&body).await? {
            Ok(written) => Renewal::Renewed {
                version: written,
                sent,
            },
            Err(_) => Renewal::Failed {
                version: Some(version),
            },
        })
    }

    /// One bounded read of the Lease: what it names, or `None` once the error is counted and
    /// logged.
    async fn get(&self) -> io::Result<Option<Observed>> {
        let answer = bounded(CALL_TIMEOUT, self.api.get()).await;
        let observed =
            answer.and_then(|body| pure::observe(&body, self.me).ok_or(LeaseError::UNUSABLE));
        Ok(self.outcome(LeaseCall::Get, observed)?.ok())
    }

    /// One bounded acquire patch: the Lease as written, which must carry a version, or the error,
    /// counted and logged.
    async fn acquire(&self, body: &Value) -> io::Result<Result<Observed, LeaseError>> {
        let answer = bounded(CALL_TIMEOUT, self.api.patch(body)).await;
        let written =
            answer.and_then(|body| pure::observe(&body, self.me).ok_or(LeaseError::UNUSABLE));
        self.outcome(LeaseCall::Patch, written)
    }

    /// One bounded renew patch: the version it returned, if any, or the error, counted and
    /// logged. A renewal written whose answer carries no version still renewed: the next
    /// renewal's conflict reads the version.
    async fn renew_patch(&self, body: &Value) -> io::Result<Result<Option<String>, LeaseError>> {
        let answer = bounded(CALL_TIMEOUT, self.api.patch(body)).await;
        let written = self.outcome(LeaseCall::Patch, answer)?;
        Ok(written.map(|body| pure::observe(&body, self.me).map(|o| o.version)))
    }

    /// Counts and logs a failed call, at most once per [`LEASE_ERROR_PERIOD`] while it is the
    /// same error, and passes the result on. A success ends a lasting error of the same call, so
    /// the next one is logged at once.
    fn outcome<T>(
        &self,
        call: LeaseCall,
        result: Result<T, LeaseError>,
    ) -> io::Result<Result<T, LeaseError>> {
        let slot = match call {
            LeaseCall::Get => 0,
            LeaseCall::Patch => 1,
        };
        let error = match result {
            Ok(value) => {
                self.logged.borrow_mut()[slot] = None;
                return Ok(Ok(value));
            }
            Err(error) => error,
        };
        // A conflict is how the election works: neither counted nor logged.
        if error == LeaseError::Conflict {
            return Ok(Err(error));
        }
        self.metrics.inc(Counter::LeaseErrors(call));
        let now = Instant::now();
        let log = {
            let mut logged = self.logged.borrow_mut();
            match logged[slot] {
                Some((last, at))
                    if last == error && now.duration_since(at) < LEASE_ERROR_PERIOD =>
                {
                    false
                }
                _ => {
                    logged[slot] = Some((error, now));
                    true
                }
            }
        };
        if log {
            let mut fields = vec![
                Field::word("call", call.id()),
                Field::word("error", error.id()),
            ];
            if let Some(status) = error.status() {
                fields.push(Field::number("status", u64::from(status)));
            }
            if let Some(hint) = hint(error) {
                fields.push(Field::word("hint", hint));
            }
            self.line(Level::Warn, "lease error", &fields)?;
        }
        Ok(Err(error))
    }

    /// Writes one line, naming the Lease by the flag's value.
    fn line(&self, level: Level, msg: &'static str, fields: &[Field]) -> io::Result<()> {
        let mut all = vec![Field::lease("lease", self.lease)];
        all.extend_from_slice(fields);
        log::line(&mut *self.out.borrow_mut(), log_time()?, level, msg, &all)
    }
}

/// The wall clock's time for a log line, in whole seconds.
fn log_time() -> io::Result<Time> {
    SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .ok()
        .and_then(|since| Time::from_unix(since.as_secs()))
        .ok_or_else(out_of_range)
}

/// The wall clock's time for the Lease's `renewTime` and `acquireTime`.
fn stamp() -> io::Result<Stamp> {
    Timestamp::try_from(SystemTime::now())
        .ok()
        .and_then(Stamp::new)
        .ok_or_else(out_of_range)
}

fn out_of_range() -> io::Error {
    io::Error::other("the wall clock is outside the years 1970 to 9999")
}
