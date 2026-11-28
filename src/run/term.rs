//! The planner of one term: the list, the sweeps and the decisions, in order, through [`Api`],
//! with the Incidents from [`Incidents`] and the term asked through [`Hold`]. It holds no client,
//! no socket and no kube type, reads the wall clock only through [`Api::now`], and is the only
//! code that counts and logs what a term does.

use std::cell::{Cell, RefCell};
use std::future::{Future, pending};
use std::io::{self, Write};
use std::iter;
use std::pin::pin;

use serde_json::Value;
use tokio::time::{Instant, sleep, sleep_until};

use super::{LIST_RETRY, STATE_LOG_INTERVAL, SWEEP_INTERVAL};
use crate::decision::Namespace;
use crate::incidents::{LogRate, NOT_INSTALLED, Parsed, Verdict};
use crate::leader::Term;
use crate::live_reads::Reading;
use crate::log::{self, Field, Level};
use crate::metrics::{Counter, CreateOutcome, Deleted, EventOutcome, Flag, Gauge, Metrics};
use crate::record_requests::{CreateAnswer, DeleteResult, ListEnd};
use crate::remediation::{
    Action, ContextError, Create, Deletion, Ledger, ListReader, MAX_LISTED, NoLedger, Refused,
    RetentionDays, Skip, Time, decidable, proposed_event, sweep_by_age,
};
use crate::source::{Event, Ignore, Source, State, Take};

/// The requests of a term and the wall clock, so that tests can script them. Nothing is
/// spawned, so the futures need not be `Send`.
pub(crate) trait Api {
    /// The wall clock: `now` of the list, of each Incident and of each sweep, and the time of
    /// each log line. An error when it is outside the years 1970 to 9999.
    fn now(&self) -> io::Result<Time>;
    /// The list of the Remediations into `reader`, each item also handed to `also`.
    fn list(
        &self,
        reader: ListReader,
        also: &mut dyn FnMut(&Value),
    ) -> impl Future<Output = ListEnd>;
    /// One delete, with both preconditions.
    fn delete(&self, deletion: &Deletion) -> impl Future<Output = DeleteResult>;
    /// The live reads of one Incident.
    fn read(&self, parsed: &Parsed) -> impl Future<Output = Reading>;
    /// One Remediation's create.
    fn create(&self, create: &Create<'_>) -> impl Future<Output = CreateAnswer>;
    /// One `Proposed` Event's create.
    fn create_event(
        &self,
        namespace: &Namespace,
        event: &Value,
    ) -> impl Future<Output = EventOutcome>;
}

/// The Incidents of a term: [`Source::next`].
pub(crate) trait Incidents {
    /// The next event; cancel safe.
    fn next(&mut self, take: Take) -> impl Future<Output = Event>;
}

impl Incidents for Source {
    fn next(&mut self, take: Take) -> impl Future<Output = Event> {
        Source::next(self, take)
    }
}

/// Whether this replica may write now: [`Term::holds`].
pub(crate) trait Hold {
    /// Whether the term holds.
    fn holds(&self) -> bool;
}

impl Hold for Term {
    fn holds(&self) -> bool {
        Term::holds(self)
    }
}

/// What the driver and the work share about the writes: whether the driver asked the work to
/// stop, and whether a write is in flight, which the driver does not drop at shutdown.
#[derive(Debug, Default)]
pub(crate) struct Gate {
    stopping: Cell<bool>,
    writing: Cell<bool>,
}

impl Gate {
    /// No write starts from now on.
    pub(crate) fn stop(&self) {
        self.stopping.set(true);
    }

    /// Whether [`Gate::stop`] was called.
    pub(crate) fn stopping(&self) -> bool {
        self.stopping.get()
    }

    /// Whether a write is in flight: sent, or about to be, and not yet answered.
    pub(crate) fn writing(&self) -> bool {
        self.writing.get()
    }
}

/// Marks a write in flight while it lives, so a write whose future is dropped is not one.
struct Writing<'g>(&'g Gate);

impl<'g> Writing<'g> {
    fn new(gate: &'g Gate) -> Writing<'g> {
        gate.writing.set(true);
        Writing(gate)
    }
}

impl Drop for Writing<'_> {
    fn drop(&mut self) {
        self.0.writing.set(false);
    }
}

/// What a term reads and writes besides its ledger.
pub(crate) struct Work<'a, A, H, W> {
    /// The requests and the wall clock.
    pub(crate) api: &'a A,
    /// The term, asked right before each write.
    pub(crate) term: &'a H,
    /// Shared with the driver.
    pub(crate) gate: &'a Gate,
    /// `--remediation-days`.
    pub(crate) days: RetentionDays,
    /// The registry the work counts in.
    pub(crate) metrics: &'a Metrics,
    /// The log.
    pub(crate) out: &'a RefCell<W>,
}

/// The term's Incident source, once started, and what is logged about it.
struct Side<I> {
    source: Option<I>,
    rate: LogRate,
    /// The start of the term on the monotonic clock: [`LogRate`]'s `now` counts from it.
    origin: Instant,
    state: Option<State>,
    state_logged: Option<Instant>,
    too_large: Pace,
    overflow: Pace,
}

/// At most one line a minute, with the count of the others.
#[derive(Default)]
struct Pace {
    logged: Option<Instant>,
    unlogged: u64,
}

impl Pace {
    /// `Some(unlogged)` when a line is due now.
    fn admit(&mut self, now: Instant) -> Option<u64> {
        if self
            .logged
            .is_some_and(|at| now.duration_since(at) < STATE_LOG_INTERVAL)
        {
            self.unlogged = self.unlogged.saturating_add(1);
            return None;
        }
        self.logged = Some(now);
        Some(std::mem::take(&mut self.unlogged))
    }
}

impl<I> Side<I> {
    fn new() -> Side<I> {
        Side {
            source: None,
            rate: LogRate::new(),
            origin: Instant::now(),
            state: None,
            state_logged: None,
            too_large: Pace::default(),
            overflow: Pace::default(),
        }
    }

    /// When the state line is due again: every [`STATE_LOG_INTERVAL`] while it is not `Ready`.
    fn relog_at(&self) -> Option<Instant> {
        match (self.state, self.state_logged) {
            (Some(state), Some(at)) if state != State::Ready => Some(at + STATE_LOG_INTERVAL),
            _ => None,
        }
    }

    /// The monotonic clock as a [`Time`], for [`LogRate`]: seconds since the term began.
    fn monotonic(&self) -> Time {
        let seconds = self.origin.elapsed().as_secs();
        Time::from_unix(seconds).unwrap_or(Time::from_unix(0).expect("the epoch"))
    }
}

/// What woke a wait beside the source.
enum Woke<T> {
    Done(T),
    Relog,
    Event(Event),
}

/// What woke the term's main wait.
enum Step {
    Sweep,
    Relog,
    Event(Event),
}

/// The source's next event, or never when it has not started.
async fn next_or_pending<I: Incidents>(source: Option<&mut I>, take: Take) -> Event {
    match source {
        Some(source) => source.next(take).await,
        None => pending().await,
    }
}

/// Sleeps until `at`, or forever.
async fn sleep_opt(at: Option<Instant>) {
    match at {
        Some(at) => sleep_until(at).await,
        None => pending().await,
    }
}

impl<A: Api, H: Hold, W: Write> Work<'_, A, H, W> {
    /// One term, from its list. Returns once [`Gate::stop`] is called; the driver drops the
    /// future instead whenever no write is in flight. `start` gives the Incident source, once a
    /// list gave the ledger. An `Err` is a log line that could not be written or a wall clock out
    /// of range.
    pub(crate) async fn run<I: Incidents>(&self, start: impl FnOnce() -> I) -> io::Result<()> {
        let mut side = Side::new();
        let Some(mut ledger) = self.ledger(&mut side).await? else {
            return Ok(());
        };
        let now = self.api.now()?;
        self.sweep(&mut ledger, &mut side, now).await?;
        self.metrics.set_flag(Flag::LedgerReady, true);
        side.source = Some(start());
        let mut next_sweep = Instant::now() + SWEEP_INTERVAL;
        loop {
            if self.gate.stopping() {
                return Ok(());
            }
            let step = tokio::select! {
                biased;
                () = sleep_until(next_sweep) => Step::Sweep,
                () = sleep_opt(side.relog_at()) => Step::Relog,
                event = next_or_pending(side.source.as_mut(), Take::All) => Step::Event(event),
            };
            match step {
                Step::Sweep => {
                    let now = self.api.now()?;
                    self.sweep(&mut ledger, &mut side, now).await?;
                    next_sweep = Instant::now() + SWEEP_INTERVAL;
                }
                Step::Relog => self.relog(&mut side)?,
                Step::Event(Event::Incident(parsed)) => {
                    let skipped = u64::try_from(parsed.skipped).unwrap_or(u64::MAX);
                    self.metrics.add(Counter::IncidentFieldsSkipped, skipped);
                    self.decide(&mut ledger, &mut side, &parsed).await?;
                }
                Step::Event(event) => self.notice(&mut side, event)?,
            }
        }
    }

    /// Lists until a list gives the ledger: a list that gives none decides nothing, sends its
    /// sweep's deletes, and is listed again [`LIST_RETRY`] later. `None` once stopping.
    async fn ledger<I: Incidents>(&self, side: &mut Side<I>) -> io::Result<Option<Ledger>> {
        loop {
            if self.gate.stopping() {
                return Ok(None);
            }
            let now = self.api.now()?;
            let mut by_age: Vec<Deletion> = Vec::new();
            let mut also = |item: &Value| {
                if by_age.len() < MAX_LISTED {
                    by_age.extend(sweep_by_age(iter::once(item), self.days, now));
                }
            };
            let end = self
                .alongside(side, self.api.list(ListReader::new(now), &mut also))
                .await?;
            match end {
                ListEnd::Complete(Ok(ledger)) => return Ok(Some(ledger)),
                ListEnd::Complete(Err(unledgered)) => {
                    self.no_ledger(unledgered.why)?;
                    let too_long = unledgered.sweep;
                    by_age.retain(|d| {
                        !too_long
                            .iter()
                            .any(|t| t.namespace == d.namespace && t.name == d.name)
                    });
                    self.delete_all(None, side, &too_long, Deleted::TooLong)
                        .await?;
                    self.delete_all(None, side, &by_age, Deleted::Retention)
                        .await?;
                }
                ListEnd::Incomplete(why) => {
                    self.no_ledger(why)?;
                    self.delete_all(None, side, &by_age, Deleted::Retention)
                        .await?;
                }
            }
            if self.gate.stopping() {
                return Ok(None);
            }
            self.alongside(side, sleep(LIST_RETRY)).await?;
        }
    }

    fn no_ledger(&self, why: NoLedger) -> io::Result<()> {
        self.metrics.set_flag(Flag::LedgerReady, false);
        self.metrics.set_gauge(Gauge::RemediationsListed, 0);
        self.metrics.set_gauge(Gauge::RemediationsFuture, 0);
        self.log(
            Level::Warn,
            "no ledger: nothing is decided until a list gives one",
            &[
                Field::word("reason", no_ledger_id(why)),
                Field::number("retry_seconds", LIST_RETRY.as_secs()),
            ],
        )
    }

    /// The ledger's sweep at `now`, its deletes, and the gauges.
    async fn sweep<I: Incidents>(
        &self,
        ledger: &mut Ledger,
        side: &mut Side<I>,
        now: Time,
    ) -> io::Result<()> {
        let deletions = ledger.sweep(self.days, now);
        self.delete_all(Some(ledger), side, &deletions, Deleted::RetentionOrCap)
            .await?;
        self.gauges(ledger);
        Ok(())
    }

    /// Sends `deletions` one by one, each right after the term is asked, and stops at the first
    /// the term refuses. Only a delete answered `Deleted` is counted and reaches the ledger.
    async fn delete_all<I: Incidents>(
        &self,
        mut ledger: Option<&mut Ledger>,
        side: &mut Side<I>,
        deletions: &[Deletion],
        reason: Deleted,
    ) -> io::Result<()> {
        if deletions.is_empty() {
            return Ok(());
        }
        let (mut deleted, mut kept) = (0u64, 0u64);
        for deletion in deletions {
            if !self.may_write() {
                break;
            }
            let result = self.write(side, self.api.delete(deletion)).await?;
            if result == DeleteResult::Deleted {
                deleted += 1;
                self.metrics.inc(Counter::RemediationsDeleted(reason));
                if let Some(ledger) = ledger.as_deref_mut() {
                    ledger.deleted(deletion);
                }
            } else {
                kept += 1;
            }
        }
        self.log(
            Level::Info,
            "remediations swept",
            &[
                Field::word("reason", deleted_id(reason)),
                Field::number("selected", deletions.len() as u64),
                Field::number("deleted", deleted),
                Field::number("not_deleted", kept),
            ],
        )
    }

    /// One Incident: the age, the claim, the slot, the reads, the decision, the create and, for
    /// a created proposal, its Event. `now` is read once, before the age; the Event's time is the
    /// wall clock once its Remediation's create answered `Created`.
    async fn decide<I: Incidents>(
        &self,
        ledger: &mut Ledger,
        side: &mut Side<I>,
        parsed: &Parsed,
    ) -> io::Result<()> {
        let now = self.api.now()?;
        let identity = &parsed.identity;
        let namespace = identity.namespace();
        let record_name = identity.name().record_name();
        if !decidable(identity.created(), now) {
            self.metrics.inc(Counter::of_skip(Skip::TooOld));
            return Ok(());
        }
        if ledger.is_claimed(namespace, record_name) {
            self.metrics.inc(Counter::of_skip(Skip::Claimed));
            return Ok(());
        }
        let context = match identity.context(now) {
            Ok(context) => context,
            Err(error) => {
                return self.log(
                    Level::Warn,
                    "incident not decided",
                    &[
                        Field::namespace("namespace", namespace),
                        Field::name("name", record_name),
                        Field::word("reason", context_error_id(error)),
                    ],
                );
            }
        };
        let slot = match ledger.reserve(&context, identity.created(), now) {
            Ok(slot) => slot,
            Err(skip) => {
                self.metrics.inc(Counter::of_skip(skip));
                return Ok(());
            }
        };
        let reading = self.alongside(side, self.api.read(parsed)).await?;
        let create = match slot.decide(&parsed.incident, &reading.observations, reading.managed_by)
        {
            Ok(create) => create,
            Err(refused) => {
                return self.log(
                    Level::Warn,
                    "incident not decided",
                    &[
                        Field::namespace("namespace", namespace),
                        Field::name("name", record_name),
                        Field::word("reason", refused_id(refused)),
                    ],
                );
            }
        };
        if !self.may_write() {
            // The create is dropped unsent; the ledger, which ends with the term, counts it as
            // an unknown result.
            return Ok(());
        }
        let action = Action::of(create.decision().outcome());
        self.metrics.inc(Counter::Decisions(action));
        let body = create.body().clone();
        let answer = self.write(side, self.api.create(&create)).await?;
        let result = answer.result();
        let outcome = CreateOutcome::of(&result);
        create.commit(result);
        self.metrics.inc(Counter::RemediationCreates(outcome));
        self.log(
            Level::Info,
            "remediation create",
            &[
                Field::namespace("namespace", namespace),
                Field::name("name", record_name),
                Field::word("action", action.id()),
                Field::word("result", create_outcome_id(outcome)),
            ],
        )?;
        if matches!(answer, CreateAnswer::Created(_))
            && action.spends_budget()
            && let Some(event) = proposed_event(&body, self.api.now()?)
            && self.may_write()
        {
            let outcome = self
                .write(side, self.api.create_event(namespace, &event))
                .await?;
            self.metrics.inc(Counter::EventsCreated(outcome));
            self.log(
                Level::Info,
                "proposed event create",
                &[
                    Field::namespace("namespace", namespace),
                    Field::name("name", record_name),
                    Field::word("result", event_outcome_id(outcome)),
                ],
            )?;
        }
        self.gauges(ledger);
        Ok(())
    }

    /// What the source says besides an Incident to decide.
    fn notice<I>(&self, side: &mut Side<I>, event: Event) -> io::Result<()> {
        match event {
            // Only `Take::All` gives one, and the caller decides it.
            Event::Incident(_) => Ok(()),
            Event::Ignored { reason, at } => {
                let metric = reason.metric();
                self.metrics.inc(Counter::IncidentsIgnored(metric));
                let unlogged = match reason {
                    Ignore::Parse(why) => match side.rate.admit(why, side.monotonic()) {
                        Verdict::Log { unlogged } => Some(unlogged),
                        Verdict::Count => None,
                    },
                    Ignore::TooLarge => side.too_large.admit(Instant::now()),
                };
                let Some(unlogged) = unlogged else {
                    return Ok(());
                };
                let mut fields = vec![
                    Field::word("reason", metric.id()),
                    Field::number("unlogged", unlogged),
                ];
                if let Some((namespace, name)) = &at {
                    fields.push(Field::namespace("namespace", namespace));
                    fields.push(Field::name("name", name));
                }
                self.log(Level::Warn, "incident ignored", &fields)
            }
            Event::Relisted => {
                self.metrics.inc(Counter::WatchRelists);
                Ok(())
            }
            Event::Restarted => {
                self.metrics.inc(Counter::WatchRestarts);
                Ok(())
            }
            Event::Overflow => match side.overflow.admit(Instant::now()) {
                Some(unlogged) => self.log(
                    Level::Warn,
                    "incident queue full: an Incident is read again by the next list",
                    &[Field::number("unlogged", unlogged)],
                ),
                None => Ok(()),
            },
            Event::State(state) => {
                self.metrics
                    .set_flag(Flag::IncidentSourceReady, state == State::Ready);
                if side.state == Some(state) {
                    return Ok(());
                }
                side.state = Some(state);
                side.state_logged = Some(Instant::now());
                self.state_line(state)
            }
        }
    }

    /// The state line again, while the source is not ready.
    fn relog<I>(&self, side: &mut Side<I>) -> io::Result<()> {
        side.state_logged = Some(Instant::now());
        match side.state {
            Some(state) => self.state_line(state),
            None => Ok(()),
        }
    }

    fn state_line(&self, state: State) -> io::Result<()> {
        match state {
            State::Ready => self.log(Level::Info, "incident source ready", &[]),
            State::NotInstalled => self.log(Level::Warn, NOT_INSTALLED, &[]),
            State::Forbidden => self.log(
                Level::Warn,
                "kausa's Incidents cannot be read: the list or the watch is forbidden",
                &[],
            ),
            State::Failing => self.log(
                Level::Warn,
                "kausa's Incidents cannot be read: the list or the watch is failing",
                &[],
            ),
        }
    }

    fn gauges(&self, ledger: &Ledger) {
        self.metrics
            .set_gauge(Gauge::RemediationsListed, ledger.count());
        self.metrics
            .set_gauge(Gauge::RemediationsFuture, ledger.future_dated());
    }

    /// Whether a write may start: not stopping, and the term holds.
    fn may_write(&self) -> bool {
        !self.gate.stopping() && self.term.holds()
    }

    /// One write, marked in flight for the driver, beside the source.
    async fn write<T, I: Incidents>(
        &self,
        side: &mut Side<I>,
        write: impl Future<Output = T>,
    ) -> io::Result<T> {
        let _writing = Writing::new(self.gate);
        self.alongside(side, write).await
    }

    /// Runs `work` while the source is polled for what is not an Incident, so its streams are
    /// read into the queue and their events counted and logged.
    async fn alongside<T, I: Incidents>(
        &self,
        side: &mut Side<I>,
        work: impl Future<Output = T>,
    ) -> io::Result<T> {
        let mut work = pin!(work);
        loop {
            let woke = tokio::select! {
                biased;
                out = &mut work => Woke::Done(out),
                () = sleep_opt(side.relog_at()) => Woke::Relog,
                event = next_or_pending(side.source.as_mut(), Take::NoIncident) => {
                    Woke::Event(event)
                }
            };
            match woke {
                Woke::Done(out) => return Ok(out),
                Woke::Relog => self.relog(side)?,
                Woke::Event(event) => self.notice(side, event)?,
            }
        }
    }

    /// One log line, at the wall clock's time.
    pub(crate) fn log(&self, level: Level, msg: &'static str, fields: &[Field]) -> io::Result<()> {
        let time = self.api.now()?;
        log::line(&mut *self.out.borrow_mut(), time, level, msg, fields)
    }
}

/// The word of a list that gave no ledger.
pub(crate) fn no_ledger_id(why: NoLedger) -> &'static str {
    match why {
        NoLedger::Incomplete => "incomplete",
        NoLedger::TooLong => "too-long",
        NoLedger::Namespace => "namespace",
        NoLedger::Name => "name",
        NoLedger::CreationTimestamp => "creation-timestamp",
        NoLedger::Duplicate => "duplicate",
    }
}

/// The word of a refused record.
pub(crate) fn refused_id(refused: Refused) -> &'static str {
    match refused {
        Refused::NamespaceDiffers => "namespace-differs",
        Refused::TargetDiffers => "target-differs",
        Refused::TargetWithoutUid => "target-without-uid",
        Refused::OutOfBounds => "out-of-bounds",
        Refused::Rule(_) => "rule",
    }
}

fn context_error_id(error: ContextError) -> &'static str {
    match error {
        ContextError::FingerprintDiffers => "fingerprint-differs",
    }
}

fn deleted_id(reason: Deleted) -> &'static str {
    match reason {
        Deleted::RetentionOrCap => "retention-or-cap",
        Deleted::Retention => "retention",
        Deleted::TooLong => "too-long",
    }
}

fn create_outcome_id(outcome: CreateOutcome) -> &'static str {
    match outcome {
        CreateOutcome::Created => "created",
        CreateOutcome::Exists => "exists",
        CreateOutcome::Unknown => "unknown",
    }
}

fn event_outcome_id(outcome: EventOutcome) -> &'static str {
    match outcome {
        EventOutcome::Created => "created",
        EventOutcome::Exists => "exists",
        EventOutcome::Failed => "failed",
    }
}
