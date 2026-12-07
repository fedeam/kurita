//! kurita's library: the decision core, the reading of kausa's Incidents and their source, the
//! live reads that feed it, the record of its outcome and the requests about it, what kurita
//! exposes about itself, and the election of the replica that proposes.
//!
//! - [`decision`], the pure decision core of v0.1: from the typed facts of one kausa incident,
//!   kurita's typed live observations and the proposal budget, it returns one outcome of the
//!   closed vocabulary of
//!   [0006](https://github.com/fedeam/kurita/blob/main/docs/adr/0006-security-model-and-action-catalog.md).
//!   It does no I/O.
//! - [`incidents`], the strict parse of one of kausa's Incidents into the core's typed incident,
//!   the names the live reads need and the record's identity, or a reason from a closed list to
//!   ignore it; and the rate at which ignored Incidents are logged. It is pure like the core: no
//!   I/O, no clock.
//! - [`live_reads`], the reads of one incident through a Kubernetes client: only the `get` and
//!   `list` requests the incident's row in the core uses, in the incident's namespace, each mapped
//!   to the core's types at the boundary, and the GitOps markers of the target's owners.
//! - [`remediation`], the record of the core's outcome: the Remediation's create body, the budget
//!   ledger counted from the listed Remediations, the sweep's selection, and the body of the
//!   `Proposed` Event that shows a proposal to a person. It is pure like the core: no I/O, no
//!   clock.
//! - [`cli`], the arguments of `kurita run` and `POD_NAME`, each validated with its bound, or one
//!   usage error with a fixed text.
//! - [`metrics`], the registry, whose label values come from closed lists only, its rendering in
//!   the Prometheus text format, and the `/metrics`, `/healthz` and `/readyz` endpoint over one
//!   TCP stream that the caller accepted.
//! - [`log`], one JSON object per line, whose fields are numbers, fixed words or validated names.
//! - [`leader`], the election of the one replica that proposes, on one Lease, as kausa's: a
//!   standby, a leader that renews, the release at shutdown, and the term asked before every
//!   write, with `get` and a merge patch of that Lease only.
//! - [`record_requests`], the requests about the record: the list of Remediations page by page
//!   into the ledger's reader, a Remediation's create and its delete with both preconditions, and
//!   the `Proposed` Event's create, each sent once with a timeout and a byte cap, each answer a
//!   closed value.
//! - [`source`], the source of kausa's Incidents: a list page by page, then a watch from its
//!   `resourceVersion`, of `incidents` only, each Incident through [`incidents::parse`] into a
//!   bounded queue, and one cancel-safe call that hands the loop closed events. It counts nothing
//!   and logs nothing.
//! - [`run`], the loop of `kurita run` that wires them: the election, one term's list, sweep and
//!   decisions, the Incident source, the endpoint and the signals, in one task of its own on a
//!   `current_thread` runtime.
//!
//! The binary runs [`run`] for `kurita run`. No release has wired or shipped these modules yet;
//! [0008](https://github.com/fedeam/kurita/blob/main/docs/adr/0008-contract-with-kausa.md) was
//! accepted on 2026-12-07.
//!
//! The core and the record implement 0008 as merged, accepted on 2026-12-07. Their input types
//! are what 0008 specifies, not what kausa sends today. The core was not measured: the numbers of
//! [0007](https://github.com/fedeam/kurita/blob/main/docs/adr/0007-the-decider.md) are the
//! prototype's.

pub mod cli;
pub mod decision;
pub mod incidents;
pub mod leader;
pub mod live_reads;
pub mod log;
pub mod metrics;
pub mod record_requests;
pub mod remediation;
pub mod run;
pub mod source;
