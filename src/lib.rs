//! kurita's library: the decision core, the reading of kausa's Incidents and the live reads that
//! feed it, and the record of its outcome.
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
//!
//! Nothing runs any of them: the binary does not call them, and no release wires them before
//! [0008](https://github.com/fedeam/kurita/blob/main/docs/adr/0008-contract-with-kausa.md) is
//! accepted.
//!
//! The core and the record implement 0008 as merged, while 0008 is `proposed`. Their input types
//! are what 0008 specifies, not what kausa sends today. The core was not measured: the numbers of
//! [0007](https://github.com/fedeam/kurita/blob/main/docs/adr/0007-the-decider.md) are the
//! prototype's.

pub mod decision;
pub mod incidents;
pub mod live_reads;
pub mod remediation;
