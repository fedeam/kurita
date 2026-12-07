# Why kurita is a separate project

Why remediation lives in its own controller instead of inside kausa. The short answer: kausa's
value rests on never changing a workload, and remediation is changing workloads. The decision is
[0001. Remediate kausa's incidents in a separate controller that proposes first, from a fixed
table](../adr/0001-scope-and-positioning.md).

## What kausa promises

[kausa](https://github.com/fedeam/kausa) is a read-only controller. Two of its accepted decisions
make that a promise rather than a detail:

- kausa's ADR 0001 (scope and positioning) defines it as a small, read-only controller: it
  changes no workload and never remediates.
- kausa's ADR 0026 (facts before the model) keeps it that way while it grows: kausa reports
  incidents as facts, with or without a model, and still changes no workload.

Its permissions, its threat model and its users' trust are built on that. A cluster administrator
can install kausa knowing that it never changes a workload and never reads Secrets or ConfigMaps.
It writes only its own Events and, when the options that enable them are on, its own objects
(its Explanation objects, and the `spec` of its one Lease). It sends a redacted context only to
the model endpoint it is configured with and, if notifications are on, each new explanation only
to the one webhook it is configured with ([kausa — a tiny Kubernetes controller that explains
failing workloads with an LLM](https://github.com/fedeam/kausa/blob/main/docs/index.md), and
kausa's [Security policy](https://github.com/fedeam/kausa/blob/main/SECURITY.md)).

## Why not add remediation to kausa

Remediating inside kausa would break both decisions. It would also change what installing kausa
means: every user would get a controller with write permission on workloads, whether they want
remediation or not, and every flaw in kausa's handling of untrusted text would become a flaw in
something that acts.

A separate controller keeps the two promises apart:

- **kausa stays read-only** and keeps its permissions. Users who only want the explanation install
  only kausa.
- **kurita carries the write permission**, opt-in per workload, off by default, bounded on the
  server, and never on objects managed by GitOps ([Security policy](../../SECURITY.md)).
- **The fixer does not grade itself.** kausa, which did not act, checks whether the action worked
  and reports it.

## The cost

Two controllers have to agree on a contract: how kausa publishes an incident in a form a machine
can trust, and how kurita records what it did. Events cannot carry that, because anyone allowed to
create Events can forge one; the contract has to travel in a resource that only the two
controllers can write. That contract is designed in ADRs of both projects, kurita's 0008 and
kausa's 0028, accepted together on 2026-12-07
([Architecture](architecture.md#what-has-to-exist-first)).
