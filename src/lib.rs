//! kurita's library: the parts that do not talk to anything.
//!
//! Today it holds only [`decision`], the pure decision core of v0.1: from the typed facts of one
//! kausa incident, kurita's typed live observations and the proposal budget, it returns one
//! outcome of the closed vocabulary of
//! [0006](https://github.com/fedeam/kurita/blob/main/docs/adr/0006-security-model-and-action-catalog.md).
//! Nothing runs it: the binary does not call it, and no release wires it before
//! [0008](https://github.com/fedeam/kurita/blob/main/docs/adr/0008-contract-with-kausa.md) is
//! accepted.
//!
//! It implements 0008 as merged, while 0008 is `proposed`, in every rule but one left undecided:
//! `inspect{node}` for `D003` and `D010` names the Pod, where 0008 point 2 says an `inspect` names
//! the object its command reads. Its input types are what 0008 point 1 specifies, not what kausa
//! sends today. The core was not measured: the numbers of
//! [0007](https://github.com/fedeam/kurita/blob/main/docs/adr/0007-the-decider.md) are the
//! prototype's.

pub mod decision;
