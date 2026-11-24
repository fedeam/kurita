//! kurita's library: the parts that do not talk to anything.
//!
//! Today it holds only [`decision`], the pure decision core of v0.1: from the typed facts of one
//! kausa incident, kurita's typed live observations and the proposal budget, it returns one
//! outcome of the closed vocabulary of
//! [0006](https://github.com/fedeam/kurita/blob/main/docs/adr/0006-security-model-and-action-catalog.md).
//! Nothing calls it yet: the binary still only prints its version.

pub mod decision;
