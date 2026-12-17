# Architecture

What kurita is meant to be, what it will not be, and how it is meant to work with kausa. Status as
of 2026-12-17: **v0.1.0 was released on 2026-12-17; it only proposes.** `kurita run` wires the
parse of kausa's Incidents, the live reads,
the decision library, the record, the metrics, the log line and the leader election into one loop
([The loop](../reference/loop.md)), which has run against fake API servers and in the kind tests,
run by hand ([Run the end-to-end tests in kind](../how-to/run-the-kind-tests.md)); v0.1.0 ships
it, as the signed image `ghcr.io/fedeam/kurita` and the chart at
`oci://ghcr.io/fedeam/charts/kurita` ([0009](../adr/0009-releases.md)), and
[0008](../adr/0008-contract-with-kausa.md) was accepted on 2026-12-07. The
scope and positioning are decided in [0001. Remediate kausa's incidents in a separate controller
that proposes first, from a fixed table](../adr/0001-scope-and-positioning.md); where this page and
an ADR differ, the ADR holds. The rest of this page is the starting design, which later ADRs will
confirm or change. The map of the code is in [ARCHITECTURE.md](../../ARCHITECTURE.md).

## What kurita is

A companion to [kausa](https://github.com/fedeam/kausa), a Kubernetes controller that detects
failing workloads, groups their failures into incidents and reports them, and never changes a
workload. kurita is meant to act on kausa's incidents, in two steps:

- **v0.1, propose only.** Take an incident that kausa published, check the failure again on the
  live objects, and propose one remediation from a closed list for that kind of incident, or
  propose nothing and leave it to a person.
- **v0.2, apply two actions.** Apply a remediation itself, for two actions only, off by default
  and only for workloads that opt in. v0.2 happens only if v0.1, measured, meets the bars set for
  it beforehand.

The name comes from *curita*, a band-aid in Rioplatense Spanish
([0004. Name the project kurita, without a type prefix](../adr/0004-name-without-prefix.md)).

## What kurita is not

- **Not part of kausa.** Remediating inside kausa would break kausa's own scope: kausa never
  changes a workload and never remediates ([Why kurita is a separate
  project](why-a-separate-project.md)).
- **Not a general automation engine.** It does not run scripts, apply manifests or edit the
  objects that GitOps manages; for those it only proposes.
- **Not a judge of its own work.** Whether a remediation worked is checked by kausa, not by
  kurita.
- **Not tied to a model provider.** A language model, if one is used at all, is optional and
  served wherever the user wants.

## Commitments and the decisions still open

The design commitments in the [Security policy](../../SECURITY.md#design-commitments) are fixed:
they come from invariants the maintainer approved with the plan that created the repository. The
mechanisms for v0.1, which only proposes, are decided in [0006. Propose from a closed, typed catalog
checked again on live objects, and leave execution to a later ADR bounded by an admission
policy](../adr/0006-security-model-and-action-catalog.md): the threat model, the actions, their live
checks and the permissions. The decider is decided in [0007. Decide with the rules table alone in
v0.1, keep a model as an optional extension, and mark no action for
execution](../adr/0007-the-decider.md): the table did not meet the bars, so no action is marked for
execution and the execution ADR is not written in this round of work. The contract between kausa and
kurita was accepted on 2026-12-07 in [0008](../adr/0008-contract-with-kausa.md), together with
kausa's half, kausa's ADR 0028; execution is the subject of an ADR not written
as of 2026-11-24. Everything below that describes one of those is the starting design, to be
confirmed or changed by those ADRs.

## How it is meant to work with kausa

The full loop, as designed:

1. kausa detects an incident and publishes it.
2. kurita takes it, checks the failure again on the live objects, and proposes an action (or, in
   v0.2 and with opt-in, applies it).
3. kurita records what it did.
4. kausa checks the result on its own, with a condition per action (for example: the rollout
   finished; the same workload had no new eviction in a window), and reports through its webhook
   how the incident ended: resolved, not resolved, or closed with no action. kausa still never
   says a workload is healthy: it says which action there was and what it observed after.

**Starting design, accepted in [0008](../adr/0008-contract-with-kausa.md) on 2026-12-07:** the
coupling is through cluster resources, with no HTTP between the two controllers: kausa writes an
Incident, kurita records its outcome in a Remediation. What triggers an execution, or what goes out
through kausa's webhook, travels in a resource that only the two controllers can write (RBAC);
Kubernetes Events stay as signals for people, because anyone allowed to create Events can forge
one.

**Written, wired and released in v0.1.0:** step 2 starts from a strict parse of the Incident,
kurita's own
copy of kausa's schema: a field whose shape or bounds differ, a name that does not follow from the
`spec`, or a rule across fields that fails means the Incident is ignored whole and counted by a
reason from a closed list, with nothing of its `spec` logged ([Reading
incidents](../reference/reading-incidents.md)). Step 2's check on the live objects reads, for one
incident, only the objects its row of the table uses, with the `get` and `list` permissions of
[0006](../adr/0006-security-model-and-action-catalog.md) point 11, in the incident's namespace, each
request bounded in time and size, and finds whether a GitOps tool manages the target by walking its
owners ([Live reads](../reference/live-reads.md)). Every value read is typed before the decision
sees it.

The Remediation's schema, the mapping from a decision to its create body and the budget counted from
the listed Remediations exist as code that `kurita run` calls: [The Remediation
resource](../reference/remediation-resource.md) has the schema, its CEL rules, the writer's rules
and the ledger's. Its create is the claim: one Remediation per Incident, named after it, so two
replicas cannot both decide the same Incident. The proposal budget is counted from the records, by
the time the API server gave them, so a restart does not refill it. The body of the `Proposed` Event
that shows a proposal to a person is made from the Remediation's, and sent once its create answered:
one core Event per proposal, none for `none` or `needs-human`, with a fixed note per action and, for
`inspect`, a fixed read-only command; it is a notice, and the Remediation stays the source of truth
([The `Proposed` Event](../reference/proposed-event.md)).

**Decided in [0001](../adr/0001-scope-and-positioning.md):** a fixed table comes before any
model. Each kind of incident has its allowed actions and their preconditions, written
as tested rules. A model, if it is used, only chooses among the actions the table allows for that
incident, or chooses "do nothing, escalate"; it never writes an action.

**The actions that could execute in v0.2**, by kausa's detection ids, if the execution ADR
confirms the planned design of [0006](../adr/0006-security-model-and-action-catalog.md), which
also has the whole catalog of proposals:

| kausa detection | Candidate action |
|---|---|
| `D014` Rollout does not progress | Undo the rollout |
| `D001` Crash loop, right after a rollout | Undo the rollout |
| `D009` Pod evicted | Delete the evicted Pods |

As of 2026-11-24 none of them executes, in v0.2 or before: the rules table did not meet the bars
measured before execution, so v0.1 marks no action for execution and the execution ADR is not
written in this round of work ([0007](../adr/0007-the-decider.md), point 3). The table above is
the plan that a new measurement and that ADR would start from.

Everything else stays a proposal. Most detections get only a read-only command for a person
(`inspect`) or a request for a person (`needs-human`); `D002` to `D005` may also get an undo
proposed, but only once the contract with kausa (`0008`, accepted on 2026-12-07) carries what the
undo needs, and none before; and two get a change to manifests proposed: the image pull policy for
`D002` and the memory limit for `D003`.

## What has to exist first

- **In kausa:** the fact statement (kausa's ADR 0027, accepted on 2026-11-24); the
  machine-readable Incident and the report of a remediation, kausa's ADR 0028, accepted with
  0008 on 2026-12-07; and the
  close-of-incident report with its per-action check, a later kausa ADR.
- **In kurita:** the contract with kausa ([0008](../adr/0008-contract-with-kausa.md), accepted
  on 2026-12-07), with the Remediation that records what kurita proposed, designed together with
  kausa's half, with the
  typed data [0007](../adr/0007-the-decider.md) found missing; and, for execution, a new
  measurement on cases the table's author has not seen.
