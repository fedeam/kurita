//! The loop of `kurita run`: the election, one term's work, the Incident source, the endpoint
//! and the signals, in one task of kurita's own (docs/reference/loop.md).
//!
//! Two layers. The planner (`term`) is one term's work in order: the list into the ledger, the
//! sweeps and their deletes, and per Incident the reads, the decision, the create and the
//! `Proposed` Event, each write right after the term is asked. It does no I/O of its own and
//! reads no clock but through its `Api`, so its tests script every answer. The driver (`driver`)
//! owns the client, the listener and the signals, and runs the election, the work and the
//! endpoint's connections in one `select!` on a `current_thread` runtime. kurita's own code
//! spawns nothing, starts no thread and uses no channel; kube-client's buffer and hyper-util's
//! connections spawn tasks on that runtime, and outside a Pod a hostname is resolved with
//! `spawn_blocking`. One Incident is decided at a time.
//!
//! The loop is the only code that counts and logs what a term does; the modules it calls decide
//! the budget, the age, the caps, the claims and the actions, and retry nothing.

use std::process::ExitCode;
use std::time::Duration;

use crate::cli::RunConfig;
use crate::leader::{RELEASE_TIMEOUT, WRITE_BOUND};

mod driver;
mod term;
#[cfg(test)]
mod tests;

/// How long a term waits to list again after a list that gave no ledger: the source's own retry
/// interval, and 0008 point 9's for a missing resource.
pub const LIST_RETRY: Duration = Duration::from_secs(60);

/// How often a term sweeps its ledger again, without a second list (0008 point 8).
pub const SWEEP_INTERVAL: Duration = Duration::from_secs(600);

/// How many connections to the endpoint are answered at once. With every slot taken, the next is
/// accepted in place of the oldest that has sent no request line, which is closed; only when all
/// have sent theirs does it wait in the listener's backlog until one ends. Each holds at most a
/// 1 KiB buffer and one rendering for twice [`crate::metrics::IO_TIMEOUT`].
pub const MAX_CONNECTIONS: usize = 8;

/// How long the endpoint stops accepting after an accept that failed, such as `EMFILE` when the
/// process is out of file descriptors, so that a lasting error does not spin the one thread. The
/// election, the work and the connections already accepted go on meanwhile.
pub const ACCEPT_RETRY: Duration = Duration::from_secs(1);

/// How often a line is logged again about a state that lasts: the source not ready, a queue
/// overflow, Incidents too large to read.
pub const STATE_LOG_INTERVAL: Duration = Duration::from_secs(60);

/// The longest a shutdown takes from the signal: a write in flight ends within [`WRITE_BOUND`],
/// then the release within [`RELEASE_TIMEOUT`].
pub const SHUTDOWN_BOUND: Duration = WRITE_BOUND.saturating_add(RELEASE_TIMEOUT);

/// Runs `kurita run` with `config` until SIGTERM or SIGINT, on a `current_thread` runtime.
/// `0` after a shutdown on a signal, the Lease released when this replica held it; `1` when the
/// loop could not start (no cluster configuration, no client, the endpoint's address not bound,
/// the signals not registered) or its log could not be written.
pub fn run(config: &RunConfig) -> ExitCode {
    match tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
    {
        Ok(runtime) => runtime.block_on(driver::main(config)),
        Err(_) => driver::cannot_start("runtime"),
    }
}
