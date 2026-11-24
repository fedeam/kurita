//! kurita's library: the decision core and the live reads that feed it.
//!
//! - [`decision`], the pure decision core of v0.1: from the typed facts of one kausa incident,
//!   kurita's typed live observations and the proposal budget, it returns one outcome of the
//!   closed vocabulary of
//!   [0006](https://github.com/fedeam/kurita/blob/main/docs/adr/0006-security-model-and-action-catalog.md).
//!   It does no I/O.
//! - [`live_reads`], the reads of one incident through a Kubernetes client: only the `get` and
//!   `list` requests the incident's row in the core uses, in the incident's namespace, each mapped
//!   to the core's types at the boundary, and the GitOps markers of the target's owners.
//!
//! Nothing runs either: the binary does not call them, and no release wires them before
//! [0008](https://github.com/fedeam/kurita/blob/main/docs/adr/0008-contract-with-kausa.md) is
//! accepted.
//!
//! The core implements 0008 as merged, while 0008 is `proposed`. Its input types are what 0008
//! point 1 specifies, not what kausa sends today. The core was not measured: the numbers of
//! [0007](https://github.com/fedeam/kurita/blob/main/docs/adr/0007-the-decider.md) are the
//! prototype's.

pub mod decision;
pub mod live_reads;
