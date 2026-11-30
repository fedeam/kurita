//! The driver: the cluster's configuration and client, the endpoint's listener and the signals,
//! and the one `select!` that runs the election, the term's work and the endpoint's
//! connections. Nothing here is spawned; the client's own tasks run on the same runtime.

use std::cell::{Cell, RefCell};
use std::future::{Future, poll_fn};
use std::io::{self, Write};
use std::pin::{Pin, pin};
use std::process::ExitCode;
use std::task::Poll;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde_json::Value;
use tokio::net::{TcpListener, TcpStream};
use tokio::signal::unix::{SignalKind, signal};
use tokio::time::Instant;

use super::term::{Api, Gate, Incidents, Work};
use super::{ACCEPT_RETRY, MAX_CONNECTIONS};
use crate::cli::{LeaderLease, Namespaces, RunConfig};
use crate::decision::{Namespace, ObjectName};
use crate::incidents::Parsed;
use crate::leader::{Acquired, Election, KubeLease, LeaseApi, Lost, Term};
use crate::live_reads::{self, LiveClient, MarkerKey, Reading};
use crate::log::{self, Field, Level};
use crate::metrics::{self, EventOutcome, Flag, Gauge, Metrics};
use crate::record_requests::{CreateAnswer, DeleteResult, ListEnd, RecordClient};
use crate::remediation::{
    Create, Deletion, ListReader, RetentionDays, Time, clock_out_of_range, is_clock_out_of_range,
};
use crate::source::Source;

/// How the loop ended.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Exit {
    /// On a signal, the writes stopped and the Lease released: `0`.
    Stopped,
    /// The log could not be written or the wall clock is out of range: `1`.
    Failed,
}

impl Exit {
    fn code(self) -> ExitCode {
        match self {
            Exit::Stopped => ExitCode::SUCCESS,
            Exit::Failed => ExitCode::FAILURE,
        }
    }
}

/// Starts the loop: the signals first, so a SIGTERM during the start is not the default
/// action's; then the cluster's configuration and the client, the endpoint's address, and the
/// loop until a signal.
pub(crate) async fn main(config: &RunConfig) -> ExitCode {
    let (Ok(mut terminate), Ok(mut interrupt)) = (
        signal(SignalKind::terminate()),
        signal(SignalKind::interrupt()),
    ) else {
        return cannot_start("signals");
    };
    let Some(kube_config) = cluster_config().await else {
        return cannot_start("configuration");
    };
    let Ok(client) = live_reads::client(kube_config) else {
        return cannot_start("client");
    };
    let Ok(listener) = TcpListener::bind(config.metrics_address()).await else {
        return cannot_start("bind");
    };
    let metrics = Metrics::default();
    let lease = KubeLease::from_live(&client, config.leader_lease());
    let cluster = Cluster::new(
        &client,
        config.namespaces(),
        config.gitops_markers(),
        wall_clock,
    );
    let shutdown = async {
        tokio::select! {
            _ = terminate.recv() => {}
            _ = interrupt.recv() => {}
        }
    };
    let start = || Source::new(&client, config.namespaces());
    let parts = Parts {
        api: &cluster,
        lease_api: &lease,
        lease: config.leader_lease(),
        me: config.identity(),
        days: config.remediation_days(),
        metrics: &metrics,
        out: Stdout,
    };
    parts.serve(listener, shutdown, &start).await.code()
}

/// The cluster's configuration: in a Pod (`KUBERNETES_SERVICE_HOST` set), the service account's
/// (`KUBERNETES_SERVICE_HOST`, `KUBERNETES_SERVICE_PORT`, and the token, CA certificate and
/// namespace under `/var/run/secrets/kubernetes.io/serviceaccount/`); elsewhere the kubeconfig
/// of `KUBECONFIG` or `~/.kube/config`. Never `Config::infer`, which also applies kube's debug
/// overrides from the environment. A configuration that would not verify the server's
/// certificate (the kubeconfig's `insecure-skip-tls-verify`) is refused: `None`.
async fn cluster_config() -> Option<kube::Config> {
    let config = if std::env::var_os("KUBERNETES_SERVICE_HOST").is_some() {
        kube::Config::incluster().ok()
    } else {
        kube::Config::from_kubeconfig(&kube::config::KubeConfigOptions::default())
            .await
            .ok()
    };
    config.filter(|config| !config.accept_invalid_certs)
}

/// A start that failed: one `error` line with the step's word, and `1`. Nothing of the error's
/// text is logged: it can quote a path or a kubeconfig.
pub(crate) fn cannot_start(step: &'static str) -> ExitCode {
    let written = wall_clock().and_then(|now| {
        log::line(
            &mut Stdout,
            now,
            Level::Error,
            "kurita cannot start",
            &[Field::word("step", step)],
        )
    });
    if let Err(error) = written {
        failed(&error);
    }
    ExitCode::FAILURE
}

/// The log could not be written, or the wall clock is out of range: said on stderr, the only
/// place left.
fn failed(error: &io::Error) -> Exit {
    // If stderr itself cannot be written there is nowhere left to report it.
    let _ = writeln!(io::stderr().lock(), "{}", failure_text(error));
    Exit::Failed
}

/// The stderr line of [`failed`]: a fixed text for the wall clock, else the write's error.
pub(crate) fn failure_text(error: &io::Error) -> String {
    if is_clock_out_of_range(error) {
        "error: the wall clock is outside the years 1970 to 9999".to_owned()
    } else {
        format!("error: cannot write the log: {error}")
    }
}

/// The wall clock in whole seconds, or an error outside the years 1970 to 9999.
pub(crate) fn wall_clock() -> io::Result<Time> {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .ok()
        .and_then(|since| Time::from_unix(since.as_secs()))
        .ok_or_else(clock_out_of_range)
}

/// The log's writer: standard output, one line per write.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Stdout;

impl Write for Stdout {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        io::stdout().lock().write(buf)
    }

    fn write_all(&mut self, buf: &[u8]) -> io::Result<()> {
        io::stdout().lock().write_all(buf)
    }

    fn flush(&mut self) -> io::Result<()> {
        io::stdout().lock().flush()
    }
}

/// The term's requests through the client [`live_reads::client`] built.
pub(crate) struct Cluster<'a> {
    client: &'a LiveClient,
    records: RecordClient,
    scope: &'a Namespaces,
    markers: &'a [MarkerKey],
    wall: fn() -> io::Result<Time>,
}

impl<'a> Cluster<'a> {
    pub(crate) fn new(
        client: &'a LiveClient,
        scope: &'a Namespaces,
        markers: &'a [MarkerKey],
        wall: fn() -> io::Result<Time>,
    ) -> Cluster<'a> {
        Cluster {
            client,
            records: RecordClient::new(client),
            scope,
            markers,
            wall,
        }
    }
}

impl Api for Cluster<'_> {
    fn now(&self) -> io::Result<Time> {
        (self.wall)()
    }

    fn list(
        &self,
        reader: ListReader,
        also: &mut dyn FnMut(&Value),
    ) -> impl Future<Output = ListEnd> {
        self.records.list(self.scope, reader, also)
    }

    fn delete(&self, deletion: &Deletion) -> impl Future<Output = DeleteResult> {
        self.records.delete(deletion)
    }

    fn read(&self, parsed: &Parsed) -> impl Future<Output = Reading> {
        live_reads::read(self.client, &parsed.incident, &parsed.names, self.markers)
    }

    fn create(&self, create: &Create<'_>) -> impl Future<Output = CreateAnswer> {
        self.records.create(create)
    }

    fn create_event(
        &self,
        namespace: &Namespace,
        event: &Value,
    ) -> impl Future<Output = EventOutcome> {
        self.records.create_event(namespace, event)
    }
}

/// Where the endpoint's connections come from: the bound listener, or a test's.
pub(crate) trait Listen {
    /// The next connection, or the error of an accept that failed.
    fn accept(&self) -> impl Future<Output = io::Result<TcpStream>>;
}

impl Listen for TcpListener {
    async fn accept(&self) -> io::Result<TcpStream> {
        TcpListener::accept(self).await.map(|(stream, _)| stream)
    }
}

impl<T: Listen> Listen for &T {
    fn accept(&self) -> impl Future<Output = io::Result<TcpStream>> {
        (**self).accept()
    }
}

type Boxed<'a, T> = Pin<Box<dyn Future<Output = T> + 'a>>;

/// Where the election is.
enum Phase<'a> {
    Standby(Boxed<'a, io::Result<Acquired>>),
    Hold(Boxed<'a, io::Result<Lost>>),
}

enum Elected {
    Acquired(io::Result<Acquired>),
    Lost(io::Result<Lost>),
}

/// What woke the loop.
enum Woke {
    Signal,
    Election(Elected),
    /// The work returned, or, once stopping, was dropped with no write in flight (`None`).
    Work(Option<io::Result<()>>),
    Served,
    /// The wait after a failed accept ended.
    AcceptAgain,
    Accepted(io::Result<TcpStream>),
}

/// What the loop runs with, so that tests can give it a fake API server, a scripted Incident
/// source and a log buffer.
pub(crate) struct Parts<'a, A, L, W> {
    pub(crate) api: &'a A,
    pub(crate) lease_api: &'a L,
    pub(crate) lease: &'a LeaderLease,
    pub(crate) me: &'a ObjectName,
    pub(crate) days: RetentionDays,
    pub(crate) metrics: &'a Metrics,
    pub(crate) out: W,
}

impl<A: Api, L: LeaseApi, W: Write + Clone> Parts<'_, A, L, W> {
    /// The loop, until `shutdown` resolves: a standby until the Lease is taken, then the term's
    /// work beside the renewals, back to a standby when the term is lost, and the endpoint on
    /// `listener` throughout, at most [`MAX_CONNECTIONS`] at once. With every slot taken, a new
    /// connection is still accepted while one of them has sent no request line: the oldest such
    /// one is closed to make room, so connections that send nothing cannot keep the probes
    /// waiting. After an accept that failed, the listener is left for [`ACCEPT_RETRY`] while the
    /// rest goes on.
    ///
    /// On `shutdown`, no Incident is taken and no write starts; a write in flight ends within its
    /// bound, then the Lease is released and the loop returns [`Exit::Stopped`].
    pub(crate) async fn serve<I: Incidents>(
        self,
        listener: impl Listen,
        shutdown: impl Future<Output = ()>,
        start: &dyn Fn() -> I,
    ) -> Exit {
        let term = Term::closed();
        let gate = Gate::default();
        let election = Election::new(
            self.lease_api,
            self.lease,
            self.me,
            self.metrics,
            self.out.clone(),
        );
        let out = RefCell::new(self.out);
        let work = Work {
            api: self.api,
            term: &term,
            gate: &gate,
            days: self.days,
            metrics: self.metrics,
            out: &out,
        };
        let mut phase = Some(Phase::Standby(Box::pin(election.standby(&term))));
        let mut running: Option<Boxed<'_, io::Result<()>>> = None;
        // Per slot: whether its connection has sent its request line, and when it was accepted,
        // as a count of accepts.
        let has_line: [Cell<bool>; MAX_CONNECTIONS] = std::array::from_fn(|_| Cell::new(false));
        let mut accepted_at = [0_u64; MAX_CONNECTIONS];
        let mut accepts = 0_u64;
        let mut conns: [Option<Boxed<'_, ()>>; MAX_CONNECTIONS] = std::array::from_fn(|_| None);
        let mut shutdown = pin!(shutdown);
        let mut accept_wait = pin!(tokio::time::sleep(Duration::ZERO));
        let mut accept_waits = false;
        loop {
            if gate.stopping() && running.is_none() {
                // The renewals stop before the release, which closes the term first.
                drop(phase.take());
                return match election.release(&term).await {
                    Ok(()) => Exit::Stopped,
                    Err(error) => failed(&error),
                };
            }
            let room = free_slot(&conns, &has_line, &accepted_at).is_some();
            let woke = tokio::select! {
                biased;
                () = &mut shutdown, if !gate.stopping() => Woke::Signal,
                elected = poll_phase(&mut phase) => Woke::Election(elected),
                done = poll_work(&mut running, &gate) => Woke::Work(done),
                () = poll_conns(&mut conns) => Woke::Served,
                () = &mut accept_wait, if accept_waits => Woke::AcceptAgain,
                accepted = listener.accept(), if room && !accept_waits => Woke::Accepted(accepted),
            };
            match woke {
                Woke::Signal => {
                    gate.stop();
                    if let Err(error) = work.log(
                        Level::Info,
                        "stopping: no Incident is taken and no write starts",
                        &[],
                    ) {
                        return failed(&error);
                    }
                }
                Woke::Election(Elected::Acquired(Ok(acquired))) => {
                    // A replica that takes the Lease at its first read was never a standby.
                    self.metrics.set_ready();
                    phase = Some(Phase::Hold(Box::pin(election.hold(acquired, &term))));
                    running = Some(Box::pin(work.run(start)));
                }
                Woke::Election(Elected::Lost(Ok(_))) => {
                    // The work's futures are dropped where they are (docs/reference/loop.md).
                    running = None;
                    self.metrics.set_flag(Flag::LedgerReady, false);
                    self.metrics.set_flag(Flag::IncidentSourceReady, false);
                    self.metrics.set_gauge(Gauge::RemediationsListed, 0);
                    self.metrics.set_gauge(Gauge::RemediationsFuture, 0);
                    phase = Some(Phase::Standby(Box::pin(election.standby(&term))));
                }
                Woke::Election(Elected::Acquired(Err(error)) | Elected::Lost(Err(error))) => {
                    return failed(&error);
                }
                Woke::Work(Some(Err(error))) => return failed(&error),
                Woke::Work(Some(Ok(())) | None) => running = None,
                Woke::Served => {}
                Woke::AcceptAgain => accept_waits = false,
                Woke::Accepted(Ok(stream)) => {
                    if let Some(i) = free_slot(&conns, &has_line, &accepted_at) {
                        // A connection still in the slot has written nothing: dropping it closes
                        // it before the new one takes its buffer.
                        conns[i] = None;
                        has_line[i].set(false);
                        accepts += 1;
                        accepted_at[i] = accepts;
                        conns[i] = Some(Box::pin(metrics::answer(
                            stream,
                            self.metrics,
                            &has_line[i],
                        )));
                    }
                }
                // Nothing to answer. A lasting error (`EMFILE`) would fail every accept at once:
                // the listener is left alone for a while, not polled again straight away.
                Woke::Accepted(Err(_)) => {
                    accept_wait.as_mut().reset(Instant::now() + ACCEPT_RETRY);
                    accept_waits = true;
                }
            }
        }
    }
}

/// The election's current future.
fn poll_phase<'p, 'a>(phase: &'p mut Option<Phase<'a>>) -> impl Future<Output = Elected> + 'p {
    poll_fn(move |cx| match phase {
        Some(Phase::Standby(standby)) => standby.as_mut().poll(cx).map(Elected::Acquired),
        Some(Phase::Hold(hold)) => hold.as_mut().poll(cx).map(Elected::Lost),
        None => Poll::Pending,
    })
}

/// The term's work; once stopping, `None` as soon as no write is in flight.
fn poll_work<'p, 'a>(
    running: &'p mut Option<Boxed<'a, io::Result<()>>>,
    gate: &'p Gate,
) -> impl Future<Output = Option<io::Result<()>>> + 'p {
    poll_fn(move |cx| {
        let Some(work) = running else {
            return Poll::Pending;
        };
        if gate.stopping() && !gate.writing() {
            return Poll::Ready(None);
        }
        match work.as_mut().poll(cx) {
            Poll::Ready(done) => Poll::Ready(Some(done)),
            Poll::Pending if gate.stopping() && !gate.writing() => Poll::Ready(None),
            Poll::Pending => Poll::Pending,
        }
    })
}

/// The slot for the next connection: an empty one, else the one holding the oldest connection
/// that has sent no request line, else none.
fn free_slot(
    conns: &[Option<Boxed<'_, ()>>],
    has_line: &[Cell<bool>],
    accepted_at: &[u64],
) -> Option<usize> {
    if let Some(i) = conns.iter().position(Option::is_none) {
        return Some(i);
    }
    (0..conns.len())
        .filter(|&i| !has_line[i].get())
        .min_by_key(|&i| accepted_at[i])
}

/// The endpoint's connections: ready when one ended, so its slot is free again.
fn poll_conns<'p, 'a>(conns: &'p mut [Option<Boxed<'a, ()>>]) -> impl Future<Output = ()> + 'p {
    poll_fn(move |cx| {
        let mut ended = false;
        for slot in conns.iter_mut() {
            if let Some(conn) = slot
                && conn.as_mut().poll(cx).is_ready()
            {
                *slot = None;
                ended = true;
            }
        }
        if ended {
            Poll::Ready(())
        } else {
            Poll::Pending
        }
    })
}
