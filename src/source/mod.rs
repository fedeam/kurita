//! The source of kausa's Incidents: a list of `incidents.kausa.fedeam.com`, page by page, then a
//! watch from the list's `resourceVersion`, kept going, and every Incident read through
//! [`parse`](crate::incidents::parse) into a bounded queue (0008 points 1, 7 and 9). The loop
//! of `kurita run` ([`crate::run`]) runs it once per term.
//!
//! The contract:
//!
//! - **Two requests, and no other:** `list` and `watch` of `incidents` of `kausa.fedeam.com`,
//!   never `get`. Across namespaces, one stream; in listed namespaces, one per namespace, at most
//!   [`MAX_STREAMS`]. Every path is built from [`API_VERSION`], [`PLURAL`] and checked names.
//! - **Each request sent once,** through a [`LiveClient`], whose retry layer is off; a stream
//!   that fails waits before it sends again ([`RESTART_WAIT`], [`RETRY_INTERVAL`]).
//! - **A byte cap on everything held:** a list page is read item by item, each item up to
//!   [`MAX_LINE_BYTES`], and the page up to [`MAX_PAGE_BYTES`]; a watch line up to
//!   [`MAX_LINE_BYTES`], a longer one skipped to its newline without being kept; each JSON value
//!   built under the live reads' heap budget. A stream holds at most one line's cap. The body of
//!   an answer other than `200` is never read.
//! - **A closed event for each thing that happened** ([`Event`]); the source counts nothing, logs
//!   nothing and decides nothing about age, caps or claims.
//! - **Cancel safety:** [`Source::next`] keeps nothing in its future. Every byte read and every
//!   change of state lives in the [`Source`]; a dropped call loses nothing and repeats nothing.
//!
//! The rules of each stream are on the reference page, `docs/reference/incident-source.md`.

mod client;
mod machine;
mod scan;

#[cfg(test)]
mod tests;

use std::time::Duration;

pub use client::Source;

use crate::cli::MAX_NAMESPACES;
use crate::decision::{Namespace, ObjectName};
use crate::incidents::{API_VERSION, Parsed, Reason};
use crate::live_reads::{LiveClient, MAX_OBJECT_BYTES, REQUEST_TIMEOUT};

/// The Incident's plural, the resource of its paths and of the rules (0008 point 7). With
/// [`API_VERSION`], the one place a path of the source comes from.
pub const PLURAL: &str = "incidents";

/// The `kind` of a list of Incidents.
pub const LIST_KIND: &str = "IncidentList";

/// The streams of one source: one per listed namespace, as many as kurita's arguments take.
pub const MAX_STREAMS: usize = MAX_NAMESPACES;

/// The items asked of one page (`limit`): the live reads' page size.
pub const PAGE_SIZE: usize = crate::live_reads::PAGE_SIZE;

/// The pages one list reads, at most: the live reads' cap, 500 pages of [`PAGE_SIZE`], so 5,000
/// Incidents in one stream's list. The page after the last is not asked: the list fails.
pub const MAX_PAGES: usize = crate::live_reads::MAX_PAGES;

/// The largest Incident the API server can hold: about 1.5 MiB, etcd's default limit on one
/// request (`--max-request-bytes`, 1,572,864 bytes), as the record's requests bound a record.
pub const MAX_INCIDENT_BYTES: usize = 1_572_864;

/// The longest `resourceVersion` the source sends back: the decimal digits of a `u64`.
pub const MAX_RESOURCE_VERSION_BYTES: usize = 20;

/// The bytes the API server adds to a stored object when it serves it: its
/// `,"resourceVersion":""` and the digits, 21 + 20 = 41.
pub const SERVED_FIELD_BYTES: usize = 21 + MAX_RESOURCE_VERSION_BYTES;

/// The bytes a watch event adds around its object, its newline included:
/// `{"type":"MODIFIED","object":` and `}` and `\n`, 30 bytes, the longest of its types.
pub const EVENT_WRAPPER_BYTES: usize = 30;

/// The longest watch line, and the longest item of a page, kept: the live reads' cap on one
/// object, 4 MiB. Any Incident the API server holds fits, served and with its event around it:
/// 1,572,864 + 41 + 30 = 1,572,935 bytes, under 4,194,304. A longer one is not kept: it is
/// skipped to its end and reported as [`Ignore::TooLarge`].
pub const MAX_LINE_BYTES: usize = MAX_OBJECT_BYTES;

const _: () =
    assert!(MAX_INCIDENT_BYTES + SERVED_FIELD_BYTES + EVENT_WRAPPER_BYTES <= MAX_LINE_BYTES);

/// The bytes one page may take, read, not held: [`PAGE_SIZE`] items at [`MAX_LINE_BYTES`] each
/// and one more for the list's own fields, 44 MiB. Bounding the volume read, not the memory (a
/// page holds one item at a time), it is high enough that no page of Incidents the API server
/// can hold is cut.
pub const MAX_PAGE_BYTES: usize = (PAGE_SIZE + 1) * MAX_LINE_BYTES;

/// The deepest an Incident may nest its arrays and objects, its own braces the first level; a
/// watch line nests one level more, its event's. A deeper one is a size: skipped alone and reported
/// as [`Ignore::TooLarge`], the list or the watch going on. The JSON reader stops at 128 levels,
/// so everything at the cap is read; the depth is counted over the bytes, never read from an error.
pub const MAX_DEPTH: usize = 64;

const _: () = assert!(MAX_DEPTH + 1 < 128);

/// The longest of the list's own fields kept to be checked: its `kind`, `apiVersion` or
/// `metadata`, whose `continue` is at most 4 KiB (the live reads' `MAX_CONTINUE_BYTES`).
pub const MAX_FIELD_BYTES: usize = 16 << 10;

/// How long one page may take, its answer and its body: the live reads' [`REQUEST_TIMEOUT`].
pub const PAGE_TIMEOUT: Duration = REQUEST_TIMEOUT;

/// How long the answer to a watch may take, before its body: the live reads' timeout.
pub const HEAD_TIMEOUT: Duration = REQUEST_TIMEOUT;

/// The watch's `timeoutSeconds`: the API server ends it after this, and the stream sends the
/// next from the last `resourceVersion`. kube's own default for a watch, under the 295 s of
/// `WatchParams`' bound.
pub const WATCH_TIMEOUT_SECONDS: u32 = 290;

/// A watch that ends cleanly this long after its request was sent is the server's own end, a
/// renewal, not a failure: [`WATCH_TIMEOUT_SECONDS`] less 10 s of slack for the time the request
/// took to reach the server.
pub const RENEWAL_AFTER: Duration = Duration::from_secs(WATCH_TIMEOUT_SECONDS as u64 - 10);

/// A watch still open this long after its request was sent is dropped by the source, and the
/// next one sent at once, as after the server's own end: the server ends every watch within
/// [`WATCH_TIMEOUT_SECONDS`] of its request, so 40 s past that. It bounds a watch fed a byte now
/// and then as well as a silent one, since no byte of a watch comes before its request.
pub const WATCH_LIFETIME: Duration = Duration::from_secs(WATCH_TIMEOUT_SECONDS as u64 + 40);

/// The wait after the resource is not installed (`404`, 0008 point 9), after `403`, and after a
/// list that failed, before the next list.
pub const RETRY_INTERVAL: Duration = Duration::from_secs(60);

/// The wait before a watch restarts after one that failed, and before a list after `410`.
pub const RESTART_WAIT: Duration = Duration::from_secs(5);

/// The Incidents waiting to be decided, at most: kausa's worst case between two of its sweeps,
/// 1,000 Incidents (0008, "Costs, computed"), so that one list of them fits whole. 0008 does not
/// bound the queue itself.
pub const QUEUE_CAPACITY: usize = 1_000;

/// The shortest time between two relists forced by an overflow.
pub const OVERFLOW_RELIST_INTERVAL: Duration = RETRY_INTERVAL;

/// After an Incident is dropped from a full queue, every stream starts a list from its first page,
/// so that the dropped one is read again: the streams that still owe one are made to list once
/// the queue is empty, or this long after the oldest drop not yet settled if it is not empty by
/// then, and never sooner than [`OVERFLOW_RELIST_INTERVAL`] after the last forced relist.
pub const OVERFLOW_RELIST_BOUND: Duration = Duration::from_secs(300);

/// The rounds over every stream one poll of [`Source::next`] makes before it yields.
pub const STEPS_PER_POLL: usize = 64;

/// The heap text of one queued Incident, at most: two namespaces of 63 bytes (the Incident's and
/// the identity's) and the target's `kind` of 63, and seven names of 253 (the three the live
/// reads look up, the Incident's own and its record's, the target's `apiVersion` and name):
/// 3 × 63 + 7 × 253 = 1,960 bytes. With `size_of::<Parsed>()`, 432 bytes, one entry weighs
/// 2,392 bytes, and a full queue 2,392,000; a test pins both.
pub const MAX_ENTRY_TEXT_BYTES: usize = 3 * 63 + 7 * 253;

/// What the source tells the loop.
#[derive(Clone, PartialEq, Debug)]
pub enum Event {
    /// An Incident to decide, read and parsed; the newest read of its name.
    Incident(Box<Parsed>),
    /// An Incident ignored: by the parse, or too large to read.
    Ignored {
        reason: Ignore,
        /// Its namespace and name, when the parse read both. Never for [`Ignore::TooLarge`].
        at: Option<(Namespace, ObjectName)>,
    },
    /// A stream lists again from its first page: after `410`, a failed restart, a failed list, or
    /// an overflow. Not a stream's first list, nor the list after a wait for `404` or `403`.
    Relisted,
    /// A stream's watch restarts from its last `resourceVersion`, after one that failed.
    Restarted,
    /// A good Incident was dropped: the queue was full. Every stream lists again from its first
    /// page after it, within [`OVERFLOW_RELIST_BOUND`], and that list reads it again.
    Overflow,
    /// The state of the source changed.
    State(State),
}

/// Why an Incident read was not handed over.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Ignore {
    /// One of the parse's reasons.
    Parse(Reason),
    /// Longer than [`MAX_LINE_BYTES`], over the heap budget of its JSON value, or nested deeper
    /// than [`MAX_DEPTH`].
    TooLarge,
}

impl Ignore {
    /// Its reason of `kurita_incidents_ignored_total`.
    pub const fn metric(self) -> crate::metrics::Ignored {
        match self {
            Ignore::Parse(reason) => crate::metrics::Ignored::of_parse(reason),
            Ignore::TooLarge => crate::metrics::Ignored::TOO_LARGE,
        }
    }
}

/// The state of the source, every stream together.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum State {
    /// Every stream has listed and is watching.
    Ready,
    /// A stream got `404`: kausa's resource is not installed (0008 point 9).
    NotInstalled,
    /// A stream got `403`, and none `404`.
    Forbidden,
    /// A stream's list failed, or its watch failed twice in a row, and none got `404` or `403`.
    Failing,
}

/// What [`Source::next`] may return.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Take {
    /// Any event, an Incident among them.
    All,
    /// Any event but an Incident: while a decision runs, the streams are read and the queue
    /// fills, and only what is not an Incident comes out.
    NoIncident,
}
