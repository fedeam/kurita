# The Remediation resource

The record kurita writes for every outcome, acting or not, and the rules of the part that writes
and counts it, as of 2026-11-24. The design is [0008. Read kausa's incidents from an immutable
Incident that only kausa writes, and record every outcome in an immutable Remediation that only
kurita writes, whose create is the claim](../adr/0008-contract-with-kausa.md), points 2, 3 and 8;
0008 is `proposed`, not accepted, and where this page and 0008 differ, 0008 holds.

**Nothing runs any of this.** The code is a library, `src/remediation/`, that the binary does not
call: it makes the create body, checks it, counts the budget and selects what to delete, but it
sends no request. The list, create and delete requests come with the wiring, which no release has
before 0008 is accepted. There is no chart yet: the schema is a file that the chart will include,
`charts/kurita/files/remediation-schema.json`; the CRD template comes with the chart.

## The resource

| | |
|---|---|
| Group, version, kind | `kurita.fedeam.com/v1alpha1`, `Remediation` (plural `remediations`) |
| Scope | Namespaced, in the Incident's namespace |
| Name | `kurita.<fingerprint>.<firstSeenUnix>`: the Incident's name with `kurita.` in place of `kausa.`, so one per Incident. No other source exists for it |
| `spec` | Required at the root; immutable |
| `status` | Declared with no properties: the execution ADR's place |
| Unknown fields | None kept: no `x-kubernetes-preserve-unknown-fields`, no `additionalProperties` |

The schema is written by hand, as kausa writes its Incident's, with no derive and no generator.
Every string is an enum, or a pattern with a `maxLength`; every enum's `maxLength` is the length
of its longest value. Every array has a `maxItems`. Every integer is `int64`, with a minimum and
a maximum of 2^53, the largest integer a JSON number carries exactly.

### The `spec`

| Field | Required | Type and bounds |
|---|---|---|
| `incident.name` | yes | `^kausa\.[0-9a-f]{16}\.[0-9]{1,10}$`, at most 33 |
| `incident.uid` | yes | UID |
| `incident.detection` | yes | `D001` to `D014` |
| `incident.fingerprint` | yes | `^[0-9a-f]{16}$`, 16 |
| `target.apiVersion` | yes | `^([a-z0-9]([-a-z0-9]*[a-z0-9])?(\.[a-z0-9]([-a-z0-9]*[a-z0-9])?)*/)?[a-z]([-a-z0-9]*[a-z0-9])?$`, at most 253 |
| `target.kind` | yes | `^[A-Z][A-Za-z0-9]*$`, at most 63 |
| `target.name` | yes | Name |
| `target.uid` | no | UID; absent when the Incident's `object` has none |
| `action` | yes | `none`, `needs-human`, `inspect`, `rollout-undo`, `delete-evicted-pods`, `raise-memory-limit`, `set-image-pull-policy` |
| `mode` | yes | `proposed` |
| `proposedAt` | yes | Time |
| `reason` | no | `not-reproduced`, `target-replaced`, `no-safe-action`, `controller-owned`, `cooldown`, `budget`, `live-differs`, `unreadable`, `changed-since-detection`, `unconfirmable` |
| `inspect` | no | `{what, object: {kind, name, uid}}`, all required |
| `inspect.what` | | `previous-logs`, `pod-events`, `node`, `quota`, `storage-class`, `metrics-api` |
| `inspect.object.kind` | | `Pod`, `Job`, `ReplicaSet`, `Deployment`, `PersistentVolumeClaim`, `HorizontalPodAutoscaler` |
| `rolloutUndo` | no | `{fromRevision: 2..2^53, toRevision: 1..2^53, differs}`, all required |
| `rolloutUndo.differs` | | A set of at most 7 of `image`, `env`, `resources`, `probes`, `command`, `volumes`, `other` |
| `deleteEvictedPods` | no | `{owner: {name, uid}, pods}`, all required; `pods` at most 20 of `{name, uid}` |
| `raiseMemoryLimit` | no | `{container: DNS label, fromBytes: 1..2^53}` |
| `setImagePullPolicy` | no | `{container: DNS label, from: Never}` |
| `preconditions` | yes | At most 12, a list keyed by `id` (`R1` to `R6`, `E1` to `E4`, `C1`, `C2`), each `{id, held: bool}` |
| `decider` | yes | `table` |
| `managedBy` | no | `argocd`, `flux`, `unknown`; absent when no marker is found |

`Time` is `^\d{4}-\d{2}-\d{2}T\d{2}:\d{2}:\d{2}Z$`, at most 20; `UID` is
`^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$`, 36; `Name` is a DNS-1123
subdomain, at most 253; a DNS label is at most 63. Every object a parameter names is in the
Remediation's own namespace.

`target` takes the bounds of kausa's Incident `object`, as 0008 defers to them. kausa's ADR 0028
is `proposed` as of 2026-11-24 and gives: `apiVersion` at most 253 with "a group/version
pattern", `kind` `^[A-Z][A-Za-z0-9]*$` at most 63, `name` a Name, `uid` an optional UID. It
writes no `apiVersion` pattern; the one above is kurita's (an optional DNS-1123 subdomain group
and `/`, then a DNS-1035 label version). A test pins these bounds; recheck them when 0028 is
accepted.

### The CEL rules

All on `spec`, in this order, over enums and integers only:

| Rule | CEL |
|---|---|
| Immutable | `self == oldSelf` |
| One block per action (five rules, one per block) | `has(self.inspect) == (self.action == 'inspect')`, and the same for `rolloutUndo`, `deleteEvictedPods`, `raiseMemoryLimit` and `setImagePullPolicy` |
| `reason` only without a proposal | `!has(self.reason) \|\| self.action in ['none', 'needs-human']` |
| `none`'s reasons | `self.action != 'none' \|\| (has(self.reason) && self.reason in ['not-reproduced', 'target-replaced'])` |
| `needs-human`'s reasons | `self.action != 'needs-human' \|\| (has(self.reason) && !(self.reason in ['not-reproduced', 'target-replaced']))` |
| `rollout-undo` by detection | `self.action != 'rollout-undo' \|\| self.incident.detection in ['D001', 'D002', 'D003', 'D004', 'D005', 'D014']` |
| No `delete-evicted-pods` | `self.action != 'delete-evicted-pods'` |
| `raise-memory-limit` by detection | `self.action != 'raise-memory-limit' \|\| self.incident.detection == 'D003'` |
| `set-image-pull-policy` by detection | `self.action != 'set-image-pull-policy' \|\| self.incident.detection == 'D002'` |
| `inspect.what` by detection | `previous-logs` for `D001` and `D008`; `pod-events` for `D002`, `D004` to `D007`; `node` for `D003` and `D010`; `quota` for `D011`; `storage-class` for `D012`; `metrics-api` for `D013` |
| `node` names a Pod | `!has(self.inspect) \|\| self.inspect.what != 'node' \|\| self.inspect.object.kind == 'Pod'` |
| Revisions descend | `!has(self.rolloutUndo) \|\| self.rolloutUndo.toRevision < self.rolloutUndo.fromRevision` |

The exact texts and messages are in the schema file and in `Rule::cel` and `Rule::message`
(`src/remediation/record.rs`); a test keeps the two equal. `Rule::holds` is the Rust mirror of
each rule, and `check` runs them all: kurita never sends a body that the API server would reject
for a rule. An acting id needs the target's UID; that rule is kurita's, in the mapping, not in
CEL.

## The mapping

`record(decision, context)` makes the create body from a `Decision` and a `RecordContext`, or
returns a closed `Refused`. The context holds what the decision does not carry: the Incident's
name, its UID, its fingerprint (equal to the one the name carries, or the context is not made),
the namespace, the target and `proposedAt`. The body holds `apiVersion`, `kind`,
`metadata.name`, `metadata.namespace` and `spec`, nothing else. `mode` is always `proposed` and
`decider` always `table`; the preconditions are written in the order the decision recorded them.

| `Refused` | When |
|---|---|
| `NamespaceDiffers` | An object the outcome names is in another namespace than the record's |
| `TargetDiffers` | The outcome names the target with another UID or name, or an acting id is about an object that is not the target Deployment |
| `TargetWithoutUid` | An acting id for a target with no UID |
| `OutOfBounds` | A value past a bound that the types do not enforce, such as more than 20 Pods |
| `Rule(rule)` | The `spec` fails one of the CEL rules above |

On `Refused`, nothing is written and nothing is claimed. A test walks random decisions of every
detection with a context consistent with the Incident: every one maps, and none is refused.

`proposedAt` is kurita's clock when it decided, not clamped. Times are UTC
`YYYY-MM-DDTHH:MM:SSZ`, formatted and parsed with the standard library only, from 1970 to the end
of 9999.

## The writer's rules

- Create only the name derived from the Incident's, and only while the count is below 500.
- Decide only an Incident younger than 6 hours by its `creationTimestamp` (`decidable`); one dated
  after `now` is younger.
- Skip a name already claimed this term, without a create.
- On `AlreadyExists`, write nothing more for that Incident.
- Delete only what the sweep selects, with the UID and `resourceVersion` preconditions, and only
  for retention.
- Never `update`, `patch`, `deletecollection`, `get` or `/status` on Remediations; no Secret and
  no ConfigMap; no execution and no mode but `proposed`.

The types enforce the order of one decision: `Ledger::reserve` checks the claim, the age and the
cap and returns a `Slot` that borrows the ledger mutably; the slot gives the budget for the
decision and turns it into a `Create`, which holds the ledger until `Create::commit` records the
result. So no second decision reads the counts while a create is in flight. A `Create` dropped
without a result counts as an unknown result.

## The ledger

`Ledger::from_list` reads one complete list of Remediations, made at the start of the holder's
term, into compact entries: the namespace, name and `creationTimestamp`, which the API server
sets, are required; the action, fingerprint, UID and `resourceVersion` are read leniently. During
the term the ledger adds kurita's own creates and removes its own deletes.

`budget_for(namespace, fingerprint, now)` gives the three counts the decision core checks:

| Window | Counts the records | Limit (0006 point 9) |
|---|---|---|
| Fingerprint, 6 hours | In the namespace, with that fingerprint | 1 |
| Namespace, 1 hour | In the namespace | 10 |
| Cluster, 1 hour | Anywhere | 60 |

- A record counts at its `creationTimestamp`, never at its `proposedAt`, while it is younger than
  the window: one exactly 1 or 6 hours old has dropped out.
- It counts only when its `action` is `inspect` or an acting id. `none` and every `needs-human`,
  `cooldown` and `budget` included, count in no window, so a record that reports a limit never
  extends it.
- An `action` that cannot be read or is not known counts, in the namespace's and the cluster's
  windows, and in the fingerprint's when `spec.incident.fingerprint` can be read.
- The fingerprint's window is keyed by the namespace and the fingerprint, never the fingerprint
  alone.

The count the cap reads is the listed records plus kurita's creates minus its deletes. While it
is 500 or more, `reserve` returns `AtCap` and nothing is created.

### The create's three results

| Result | The ledger |
|---|---|
| Created | An entry at the server's `creationTimestamp`, with the UID and `resourceVersion` it returned |
| `AlreadyExists` | The name is claimed and the record is not counted this term |
| Unknown (a timeout, a reset) | An entry at `now`, counted when the decision spends; the Incident is decided for the term, and the next term's list corrects the count |

### Bounds and memory

| Bound | Value | Why |
|---|---|---|
| Items in a list | 2,000 (`MAX_LISTED`) | Four times the cap: a list that others filled past the cap still gives the counts |
| Names claimed by others, per term | 500 (`MAX_CLAIMED`) | kausa creates at most 500 Incidents in any 6 hours per process; a claimed name is kept until its Incident is 6 hours old. Past it, `reserve` returns `ClaimedFull` |
| One entry | 1,024 bytes (`ENTRY_BYTES`) | Three times the key and value (a node of the map is at least 5 of 11 full, and the internal nodes add less than half a leaf), plus a namespace of 63 bytes, a name of 253 and a `resourceVersion` of 64, rounded up |

The entries never number more than 2,000: a longer list gives no ledger, and while the count is
500 or more nothing is created. So the ledger holds at most (2,000 + 500) × 1,024 = 2,560,000
bytes, about 2.4 MiB, 0.12% of 2 GiB. The bound is computed, not measured; a test pins one
entry's size against `ENTRY_BYTES`. The list the wiring reads to build the ledger is not counted
here.

### When there is no ledger

A list that is incomplete, longer than 2,000 items, or with an item that lacks its namespace,
name or `creationTimestamp`, or two items of the same name, gives no ledger (`NoLedger`): nothing
is decided this term.

## The sweep

`Ledger::sweep(days, now)` selects, from the whole view, each with its UID and `resourceVersion`:

1. every record `remediations.days` old or more (at least 1 day);
2. then, while what is left is 500 or more, the oldest records more than 6 hours old, until 499
   are left, room for one create.

It never selects a record younger than 6 hours, one exactly 6 hours old, or one dated after
`now`, and only records whose UID and `resourceVersion` are known. Ties of age are broken by
namespace and name, so the selection does not depend on the list's order.

`sweep_by_age(items, days, now)` is the sweep from a list that gave no ledger: only the items
`remediations.days` old or more that carry their namespace, name, `creationTimestamp`, UID and
`resourceVersion`, at most 2,000. Never "the oldest", which needs the whole view.

## Readings taken

0008 leaves these open; the code reads them so:

- A create whose result is unknown counts as spending, at `now`, and the Incident is decided for
  the term. The next term's list corrects it.
- `AlreadyExists`: the Incident is claimed and the record is not counted this term, as 0008 says
  of "Records that others create … during a term".
- A list that is incomplete, or an item without its server-set `metadata.namespace`, `name` or
  `creationTimestamp`, gives no ledger: nothing is decided this term. A record dated after `now`
  (clock skew) counts in every window and is never swept.
- A list longer than 2,000 items gives no ledger and no decisions; from such a view the sweep
  selects only by age.
- `proposedAt` is kurita's clock, not clamped.
- At the cap, the sweep frees room for one create (down to 499), where 0008 says "the oldest
  record". With more than 500 records, that is more than one.
- An unknown result of a `needs-human` create does not spend: such a record counts in no window
  whatever its result.
- The names claimed by others are bounded at 500 per term (`ClaimedFull` past it), a bound 0008
  does not state.

## Not verified

- **The CEL rules on an API server.** The tests pin their texts and check the Rust mirror, not
  CEL's evaluation; that waits for the chart's test in kind, which applies the CRD and creates a
  Remediation that breaks each rule.
- **The patterns.** The tests check that every string has one, and the mapping writes only
  values that the constructors validated, but no test runs the schema's regular expressions; the
  same test in kind would.
- **Structural pruning and the CRD itself.** The CRD template comes with the chart.
- **The memory bound.** Computed from the sizes of the types, not measured on a running process.
- **kausa's half.** The bounds of `target` follow kausa's ADR 0028, `proposed`.
- **The `ci` image.** The `.dockerignore` line that brings `charts/` into the build context was
  not checked by building the `ci` target.

Not in this page yet: the fixed command of each `inspect.what`, which 0008 point 2 places here.
No code writes or runs one; it comes with the code that shows a proposal to a person.
