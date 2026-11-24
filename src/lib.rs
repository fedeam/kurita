//! kurita's library: the parts that do not talk to anything.
//!
//! It holds two pure modules. [`decision`] is the decision core of v0.1: from the typed facts of
//! one kausa incident, kurita's typed live observations and the proposal budget, it returns one
//! outcome of the closed vocabulary of
//! [0006](https://github.com/fedeam/kurita/blob/main/docs/adr/0006-security-model-and-action-catalog.md).
//! [`remediation`] is the record of that outcome: the Remediation's create body, the budget
//! ledger counted from the listed Remediations, and the sweep's selection. Nothing runs either:
//! the binary does not call them, and no release wires them before
//! [0008](https://github.com/fedeam/kurita/blob/main/docs/adr/0008-contract-with-kausa.md) is
//! accepted.
//!
//! They implement 0008 as merged, while 0008 is `proposed`. Their input types are what 0008
//! specifies, not what kausa sends today. The core was not measured: the numbers of
//! [0007](https://github.com/fedeam/kurita/blob/main/docs/adr/0007-the-decider.md) are the
//! prototype's.

pub mod decision;
pub mod remediation;
