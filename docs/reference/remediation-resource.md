# The Remediation resource

The record kurita writes for every outcome, acting or not, and the rules of the part that writes
and counts it, as of 2026-12-07. The design is [0008. Read kausa's incidents from an immutable
Incident that only kausa writes, and record every outcome in an immutable Remediation that only
kurita writes, whose create is the claim](../adr/0008-contract-with-kausa.md), points 2, 3 and 8;
0008 was accepted on 2026-12-07, and where this page and 0008 differ, 0008 holds.

The code is two libraries that `kurita run` calls ([The loop](loop.md)): `src/remediation/`
makes the create body, checks it, counts the budget and selects what to delete, but sends no
request; `src/record_requests/` sends the list, create and delete requests and the `Proposed`
Event's create ([The requests](#the-requests)). No release has shipped them yet.
The schema is a file, `charts/kurita/files/remediation-schema.json`, that the chart's
CustomResourceDefinition includes as it is ([Helm chart](helm-chart.md), installed in kind).

## The resource

| | |
|---|---|
| Group, version, kind | `kurita.fedeam.com/v1alpha1`, `Remediation` (plural `remediations`) |
| Scope | Namespaced, in the Incident's namespace |
| Name | `kurita.<fingerprint>.<firstSeenUnix>`: the Incident's name with `kurita.` in place of `kausa.`, so one per Incident, once the parse has checked it against its `spec` ([Reading incidents](reading-incidents.md#the-name-rule)). No other source exists for it |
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
was `proposed` as of 2026-11-24, when it gave: `apiVersion` at most 253 with "a group/version
pattern", `kind` `^[A-Z][A-Za-z0-9]*$` at most 63, `name` a Name, `uid` an optional UID. It wrote
no `apiVersion` pattern; the one above is kurita's (an optional DNS-1123 subdomain group and `/`,
then a DNS-1035 label version). A test pins these bounds. Rechecked at 0028's acceptance, against
kausa at `dcd209a`: 0028 now words `apiVersion` as "a group and a version, or a version alone; the
version starts with a letter" (its lines 245-246), and kausa's schema has the same pattern,
character for character, and the same `maxLength` 253 (`charts/kausa/files/incident-schema.json`,
lines 105-106) as kurita's (`charts/kurita/files/remediation-schema.json`, lines 150-151). kausa's
check (`src/incident_resource.rs`, lines 379-391, with `src/owner.rs`, lines 46-56) and kurita's
(`src/remediation/context.rs`, lines 113-121 and 125-135) accept the same strings: a group of
non-empty dot-separated labels of lowercase letters, digits and `-`, neither starting nor ending
with `-`, then `/`; or none; then a version of the same characters that starts with a letter; at
most 253 in all. No mismatch.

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
| `inspect.what` by detection | One rule per `what`, below the table |
| `node` names a Pod | `!has(self.inspect) \|\| self.inspect.what != 'node' \|\| self.inspect.object.kind == 'Pod'` |
| Revisions descend | `!has(self.rolloutUndo) \|\| self.rolloutUndo.toRevision < self.rolloutUndo.fromRevision` |

`inspect.what` by detection: `previous-logs` for `D001` and `D008`; `pod-events` for `D002`, `D004`
to `D007`; `node` for `D003` and `D010`; `quota` for `D011`; `storage-class` for `D012`;
`metrics-api` for `D013`.

The exact texts and messages are in the schema file and in `Rule::cel` and `Rule::message`
(`src/remediation/record.rs`); a test keeps the two equal. `Rule::holds` is the Rust mirror of
each rule, and `check` runs them all: kurita never sends a body that the API server would reject
for a rule. An acting id needs the target's UID; that rule is kurita's, in the mapping, not in
CEL.

## The mapping

The mapping makes the create body from a `Decision` and a `RecordContext`, or returns a closed
`Refused`. It is not exported: only `Slot::decide` reaches it, with the decision the slot has just
made (see the writer's rules). The context holds what the decision does not carry: the Incident's
name, its UID, its fingerprint (equal to the one the name carries, or the context is not made),
the namespace, the target and `proposedAt`. The body holds `apiVersion`, `kind`,
`metadata.name`, `metadata.namespace` and `spec`, nothing else. `mode` is always `proposed` and
`decider` always `table`; the preconditions are written in the order the decision recorded them.

| `Refused` | When |
|---|---|
| `NamespaceDiffers` | The Incident, or an object the outcome names, is in another namespace than the record's |
| `TargetDiffers` | The Incident's object has another kind (by `Target::object_kind`) or UID than the target, the outcome names the target with another UID or name, or an acting id is about an object that is not the target Deployment |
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

The types enforce the order of one decision. `Ledger::reserve` checks the claim, the age, the cap
and the claimed names, and returns a `Slot` that borrows the ledger mutably.
`Slot::decide(incident, live, managed_by)` reads the slot's own counts, runs the decision core's
`decide` with them, and maps the result; it returns a `Create`, which holds the ledger until
`Create::commit` records the result, and whose `decision()` is the one recorded. No other call
gives a `Create`: no method takes a `Decision` made elsewhere, and the mapping is not exported. So
a decision made from counts read earlier (`Ledger::budget_for`, which stays for reading) or under
another slot cannot be recorded, and no second decision reads the counts while a create is in
flight. `Ledger` is not `Clone`, so one ledger gives one slot at a time.

The record counts from the moment `Slot::decide` returns its `Create`: the ledger holds it as an
unknown result at the slot's `now`, and `commit` replaces that entry with what the answer says
(below). Whatever the caller does with the `Create`, commit, drop or `std::mem::forget`, which
runs no code, the room is spent. A `Create` never committed costs, when its decision spends, a
slot of the namespace's and the cluster's hour and of the fingerprint's 6 hours, and, whatever
its decision, an entry in the cap's count until the next term's list, which counts the record by
its `creationTimestamp` if it was created and not at all if it was not.

`Slot::decide` also refuses, with `NamespaceDiffers` or `TargetDiffers`, an Incident whose
namespace is not the context's, whose object's kind is not the target's, or whose object's UID is
not the target's (two absent UIDs are equal). The target's kind comes from its `apiVersion` and
`kind` together, by `Target::object_kind`, the library's one mapping to the core's `ObjectKind`:
`apps/v1` Deployment, ReplicaSet, StatefulSet and DaemonSet, `batch/v1` Job and CronJob, `v1` Pod
and PersistentVolumeClaim, `autoscaling/v2` HorizontalPodAutoscaler, and `Other` for any other
pair. It compares nothing else: the core's `Incident` carries no name, so that the target's name
is the Incident's object's is the caller's to hold.

What the types do not enforce: two walks of the same list (`ListReader` or `Ledger::from_list`)
give two independent ledgers, each with its own slot, as a clone would. The loop builds one
ledger per term, after it holds the Lease, and decides only through it.

## The ledger

A `ListReader` walks one list of Remediations, made at the start of the holder's term, one item
at a time (`read`), so the loop can read the list page by page and drop each page once read;
the pages come from the network, so the walk is fed, not an iterator over the whole list. When
the last page is read, `complete` gives the `Ledger` or, without one, `Unledgered`: why
(`NoLedger`) and the sweep's selection from a list too long (below). When a page fails or the
list stops early, `incomplete` gives `NoLedger::Incomplete`. `Ledger::from_list` and
`sweep_too_long` are the same walk over a list held whole. The walk reads items into compact
entries: the namespace, name and `creationTimestamp`, which the API server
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
| Created | An entry at the later of the server's `creationTimestamp` and the slot's `now`, with the UID and `resourceVersion` it returned |
| `AlreadyExists` | The entry is removed, the name is claimed, and the record is not counted this term |
| Unknown: any answer but a create or `AlreadyExists`, a refusal (403, 404, 422) or no answer (a timeout, a reset) included, or no commit | The entry counted since `Slot::decide`, at `now`, which spends when the decision spends; the Incident is decided for the term, and the next term's list corrects the count |

`Unknown` is everything that is not a create or an `AlreadyExists`, as `CreateResult::Unknown` says:
a refusal too, such as a 403 from a missing permission or from a ResourceQuota on Remediations that
is full in the namespace (seen in kind, [below](#seen-in-kind)), a 404 from a resource not installed
or a 422 from a record the schema refuses. Such a create spends for the term although no record
exists: in the windows when its decision spends, and in the cap's count whatever its decision. The
next term's list corrects it: a refused create left no record to count, and one answered with a
timeout counts by its `creationTimestamp` if it was created (0008 point 8).

An answer dated before `now` (a server whose clock is behind kurita's, or one that lies) would
otherwise free the budget early and let the sweep take the record young; at the later of the two,
the record spends at least as long as by the server's clock. After a restart the list rules, by
`creationTimestamp`, as 0008 says.

### Bounds and memory

| Bound | Value | Why |
|---|---|---|
| Items in a list | 2,000 (`MAX_LISTED`) | Four times the cap: a list that others filled past the cap still gives the counts |
| Names claimed by others, per term | 500 (`MAX_CLAIMED`) | kausa's bound on Incidents, below |
| One entry | 1,024 bytes (`ENTRY_BYTES`) | The sizes of the types, below |
| Deletes from a list too long for a ledger, per pass | 500 (`SWEEP_BATCH`) | The cap's size: passes bring the count back under it |
| One delete a sweep returns | 576 bytes (`DELETION_BYTES`) | The sizes of the types, below |

- `MAX_CLAIMED`: kausa creates at most 500 Incidents in any 6 hours per process, and a claimed
  name is kept until its Incident is 6 hours old. Past it, `reserve` returns `ClaimedFull`.
- `ENTRY_BYTES`: three times the key and value (a node of the map is at least 5 of 11 full, and
  the internal nodes add less than half a leaf), plus a namespace of 63 bytes, a name of 253 and a
  `resourceVersion` of 64, rounded up. A candidate of the long list's selection holds the same
  strings and fits the same bound.
- `DELETION_BYTES`: twice a `Deletion`'s inline size of 88 bytes (a `Vec` grown by doubling
  holds at most twice what it uses), plus the same strings, rounded up.

The entries never number more than 2,000: a longer list gives no ledger, and while the count is
500 or more nothing is created, a create counted from `Slot::decide` included. So:

| Part | At most | Bytes |
|---|---|---|
| The walk (`ListReader`) | 2,000 entries and 500 candidates | 2,560,000 |
| The ledger | 2,000 entries and 500 claimed names, counted at an entry's size though smaller | 2,560,000 |
| What `Ledger::sweep` returns | 2,000 deletes, one per entry | 1,152,000 |
| `Ledger::sweep`'s sorted candidates, borrowed | 2,000 of 48 bytes | 96,000 |
| What a list that gives no ledger returns | 500 from `sweep_too_long` and 2,000 from `sweep_by_age` | 1,440,000 |

The walk's entries move to the ledger and its candidates go when it ends, and one ledger lives at
a time. The peak is the ledger while it sweeps: 2,560,000 + 1,152,000 + 96,000 = 3,808,000 bytes,
about 3.6 MiB, 0.18% of 2 GiB. A walk that also gathers `sweep_by_age`'s selection page by page,
for a list that turns out to give no ledger, holds at most 2,560,000 + 1,152,000 = 3,712,000, and
a list that gave none at most 512,000 + 1,440,000. The bound is computed, not measured; a test
pins one entry's, one candidate's and one delete's size against `ENTRY_BYTES` and
`DELETION_BYTES`, and the totals. One page of the list the loop reads is not counted here (see
"Not verified").

### When there is no ledger

A list that is incomplete, longer than 2,000 items, or with an item that lacks its namespace,
name or `creationTimestamp`, or two items of the same name, gives no ledger (`NoLedger`): nothing
is decided in that pass. A complete list longer than 2,000 items still gives the sweep's
selection (`Unledgered::sweep`, or `sweep_too_long`, below), so that passes bring the count back
under the cap. The next pass lists again and builds the term's ledger from that list: one ledger
per term means one at a time, not one attempt per term.

## The sweep

`Ledger::sweep(days, now)` selects, from the whole view, each with its UID and `resourceVersion`:

1. every record `remediations.days` old or more (at least 1 day);
2. then, while what is left is 500 or more, the oldest records more than 6 hours old, until 499
   are left, room for one create.

It never selects a record younger than 6 hours, one exactly 6 hours old, or one dated after
`now`, and only records whose UID and `resourceVersion` are known. Ties of age are broken by
namespace and name, so the selection does not depend on the list's order.

`sweep_too_long(listing, now)`, the same as a `ListReader`'s `Unledgered::sweep`, is the sweep
from a complete list of more than 2,000 items, which gives no ledger: the oldest records more
than 6 hours old, at most 500 (`SWEEP_BATCH`), by the same guards and the same order. It
selects nothing from an incomplete list, which is not the whole view, or from a list of 2,000
items or fewer, whose ledger sweeps. It counts an item it cannot read in the list's length and
never selects it.

`sweep_by_age(items, days, now)` is the sweep from any list that gave no ledger: only the items
`remediations.days` old or more that carry their namespace, name, `creationTimestamp`, UID and
`resourceVersion`, at most 2,000. Never "the oldest", which needs the whole view. From a list too
long, it and `sweep_too_long` can select the same record; the second delete finds it gone. It
looks at each item alone, so the loop can call it on each page and stop at 2,000 in all; a test
checks that page by page it selects what it selects from the whole list.

## The requests

The requests kurita sends about its record and the `Proposed` Event, from `src/record_requests/`
(`RecordClient`), which `kurita run` sends ([The loop](loop.md)).
With the live reads' requests ([Live reads](live-reads.md#permissions)), the list and the watch of
kausa's Incidents ([The Incident source](incident-source.md#the-requests)) and the leader
election's ([Leader election](leader-election.md)), these are every request of v0.1. The list's and
the delete's paths are as kube 4.2 writes them. The list's query starts with an empty pair
(`?&limit=5`); the delete's URL ends in an empty query, a `?` with no pair after it. An API
server in kind took both ([Seen in kind](#seen-in-kind)).
Each is sent once, never retried, and the type holds it: `RecordClient::new` takes a
`LiveClient`, which only `live_reads::client` builds, with kube's retry layer off. Each path is
built from `API_VERSION`, `PLURAL` (`remediations`), checked names and constants. They keep
nothing between calls, count nothing and log nothing; each returns a closed value for the loop
to count.

| Request | Verb and path | Timeout | Body read, and its cap | What each answer means |
|---|---|---|---|---|
| The list, cluster scope | `GET /apis/kurita.fedeam.com/v1alpha1/remediations?&limit=5[&continue=…]` | 10 s a page (`PAGE_TIMEOUT`), to the last byte | A `200`'s, 8 MiB (`MAX_PAGE_BYTES`); no other | `200`, a `RemediationList` of `kurita.fedeam.com/v1alpha1` with at most 5 items and a valid `continue`: its items go to `ListReader::read`, then the next page or, with no `continue`, `complete`. A page that takes the items handed on past 20,000 (`MAX_LIST_RECORDS`) is read whole and is the last: `incomplete`. Anything else, `410` (a refused `continue`) and every other status, a timeout, a reset, a body over the cap or that does not parse included: `incomplete`, and no further request |
| The list, namespaced scope | The same under `/namespaces/<ns>/`, one list per listed namespace, in order, into the same reader | The same | The same | The same, the record bound counted across namespaces; an item of another namespace, or of none, makes the list incomplete, and so does a listed scope with no namespace, with no request |
| A Remediation's create | `POST /apis/kurita.fedeam.com/v1alpha1/namespaces/<ns>/remediations?fieldValidation=Strict`, body `Create::body()`, `content-type: application/json` | 10 s (`WRITE_BOUND`, the leader election's) | A `201`'s, 4 MiB (`MAX_OBJECT_BYTES`); a `409`'s, 4 KiB (`MAX_STATUS_BYTES`); no other | `201` with one JSON object within the cap: `Created`, with only the fields the ledger reads. `409` whose Status has `reason: AlreadyExists`: `AlreadyExists`. Anything else, a `409` with another reason or none and a `201` over the cap or that is not one object included: `Unknown` |
| A Remediation's delete | `DELETE /apis/kurita.fedeam.com/v1alpha1/namespaces/<ns>/remediations/<name>?`, body `{"preconditions":{"resourceVersion":…,"uid":…}}` | 10 s (`WRITE_BOUND`) | None | `200` or `202`: `Deleted`, the one the loop passes to `Ledger::deleted`; on a record with a finalizer a `200` leaves the object in place ([Seen in kind](#seen-in-kind)). `404`: `NotFound`. `409`: `PreconditionFailed`. No answer in time: `Timeout`. Any other status: `Other` with its code. A request that could not be built or sent, or a connection that failed: `Other` with no code |
| The `Proposed` Event's create | `POST /api/v1/namespaces/<ns>/events?fieldValidation=Strict`, body the Event the caller built, `content-type: application/json` | 10 s (`WRITE_BOUND`) | A `409`'s, 4 KiB; no other, not even a `201`'s | `201`: `created`. `409` whose Status has `reason: AlreadyExists`: `exists`. Anything else: `failed`. The three words of `kurita_events_created_total` |

The bounds:

| Bound | Value | Why |
|---|---|---|
| `MAX_RECORD_BYTES` | 1,572,864 bytes | The largest Remediation the API server holds: etcd's default limit on one request (`--max-request-bytes`), the object's bound above. A datastore that stores larger objects makes it larger ("Not verified") |
| `PAGE_LIMIT` | 5 items | The most records of `MAX_RECORD_BYTES` whole in one page's cap, with 64 KiB for the list's own fields; six do not fit. Both are checked when the crate compiles |
| `MAX_PAGE_BYTES` | 8 MiB | The live reads' page cap, shared |
| `PAGE_TIMEOUT` | 10 s | The live reads' `REQUEST_TIMEOUT`, shared |
| `MAX_LIST_RECORDS` | 20,000 | 0008 point 8's longest worked example, which `sweep_too_long` brings to 2,000 in 36 passes. The list counts the items it hands on: the page that takes it past the bound is the last asked for, and the list is incomplete |
| `MAX_LIST_PAGES` | 4,032 pages | `MAX_LIST_RECORDS` in full pages, and one more per namespace (at most 32) for each one's last: the backstop against short pages. At the bound the list stops, with no further request, and is incomplete |
| `WRITE_BOUND` | 10 s | The leader election's bound on one write, shared |
| `MAX_OBJECT_BYTES` | 4 MiB | The live reads' cap on one object, shared |
| `MAX_STATUS_BYTES` | 4 KiB | A Status of a few hundred bytes, read only to compare its `reason` |

- **A list is never restarted and a page never retried.** The items of the pages before a failed
  one, and of the failed page up to where it failed, have reached `ListReader::read` and the
  caller's function (the sweep by age, page by page); `incomplete` then gives no ledger.
- **A list of more than 20,000 records** ends after the page that passes the record bound,
  incomplete: no ledger, no `sweep_too_long`, and only the sweep by age, from the records read,
  the first in the list's order (see "What a writer of Remediations can stop"). A full list takes
  at most 4,032 pages of 10 s, 40,320 s, about 11.2 hours. The loop does not bound it by time:
  the list is dropped when the term ends ([The loop](loop.md#dropped-futures)).
- **A listed scope with no namespace** ends incomplete, with no request: nothing read gives no
  ledger. Only `RunConfig` checks that a list names at least one namespace, and `Namespaces` can
  be built without it.
- **The `409` of a create** is told apart by its Status's `reason` alone: the body is read up to
  4 KiB, parsed as one JSON object, and its last `reason` compared with `AlreadyExists`
  (`kube::core::response::reason::ALREADY_EXISTS`); nothing else of it is kept or returned. The
  API server answers a create of a taken name with that reason, and a create it refuses for a
  conflict elsewhere, a ResourceQuota's update among them, with `Conflict`, also `409`
  ([Not verified](#not-verified)).
- **What the caller passes to the Event's create** is the Event built from the record body kurita
  sent (`Create::body`), after its create answered `Created`; never one built from a Remediation
  read back, whose server-set fields the Event's builder refuses.
- **What reaches a returned value:** of every answer, only the created object's ledger fields
  (`CreateAnswer::Created`); a status code reaches `DeleteResult::Other`. The tests check that no
  other text of an answer does, a hostile one included.
- **The order the loop calls them in** ([The loop](loop.md#the-order-of-a-term)): at the start
  of a term, holding the Lease, `list` with a new `ListReader`, then `Ledger::sweep`. For each
  Incident: `decidable`, `Ledger::is_claimed`, the context, `Ledger::reserve`, the live reads,
  `Slot::decide`, `Term::holds`, `create`, then `Create::commit` with `CreateAnswer::result`;
  only on `Created` and for a proposal, the Event built from `Create::body` at the wall clock,
  `Term::holds` and `create_event`. For the sweep, for each `Deletion`:
  `Term::holds`, `delete`, and `Ledger::deleted` only on `Deleted`, since during a term the ledger
  counts the list and kurita's own deletes, and others' count from the next term's list (0008
  point 8): a `NotFound`, a `PreconditionFailed` or an unknown answer keeps the record counted,
  towards not proposing.

## What a writer of Remediations can stop

A principal that can create Remediations in one namespace N (0008's trust statement lists who) can
make kurita stop deciding, in every namespace, in three ways. kausa still notifies in each.

| Stop | What the writer does | What kurita stops doing | For how long |
|---|---|---|---|
| The cap of 500 (`AtCap`) | Holds 500 records, any namespace's counted, in a term's list | Creating, so claiming and deciding, everywhere | See below |
| A list over 2,000 (`TooLong`) | Holds more than 2,000 records | Deciding anything in that pass | See below |
| 500 claimed names (`ClaimedFull`) | Creates first the Remediations of 500 Incidents kurita reaches in one term | Deciding any other Incident in that term | See below |

- **The cap:** from each start of a term whose list holds 500 records younger than 6 hours, until
  enough of them pass 6 hours for the sweep to free a slot (0008 point 8). Records created later
  in a term count from the next term's list only; one every 43.2 seconds holds the cap across
  terms for as long as the writer goes on.
- **A list over 2,000:** until its records pass 6 hours, and then for the passes that
  `sweep_too_long` needs to bring the list to 2,000 or fewer, 500 a pass, after which the cap's
  case applies. A list of L items needs ⌈(L − 2,000) / 500⌉ passes before a ledger exists: 1 at
  2,001, 6 at 5,000, 36 at 20,000. So the silence is 6 hours plus those passes times the interval
  between passes, and L has no bound but a ResourceQuota (below). Those passes delete records of
  any namespace younger than `remediations.days`: with the eviction at the cap, the only deletes
  of such records (0008 point 8). A writer that keeps more than 2,000 records younger than 6
  hours, one every 10.8 seconds, holds it for as long as it goes on. A pass that gives no ledger
  lists again 60 s (`LIST_RETRY`) after its deletes ([The loop](loop.md)).
- **A list over 20,000,** a case of the one above: it ends at its record bound, incomplete
  ([The requests](#the-requests)): no `sweep_too_long`, only the sweep by age, at most 2,000
  records `remediations.days` old or more a pass, from the records read. Those are the first in
  the list's order, by namespace and then by name (etcd's key order, not checked here; in a
  listed scope, the namespaces in the order given), and the records after them are never seen.
  So the silence lasts until enough of those first records reach that age (a day at least, 7 by
  default) and are deleted to bring the list to 20,000, and then as for a list over 2,000; it
  deletes no record younger than `remediations.days`. A writer of Remediations in a namespace
  kurita reads that keeps young records at the head of that order holds it for as long as it goes
  on, whatever older records lie after them.
- **A datastore with larger objects:** pages of 5 fit in 8 MiB only for records within etcd's
  default limit. Where the datastore stores larger ones (another backend, or etcd with a raised
  limit), a page of five can go over the cap; then every list ends incomplete, and kurita stays
  silent until someone else deletes those records ("Not verified").
- **500 claimed names:** the create of each of those Incidents answers `AlreadyExists`, so kurita
  proposes nothing for them; past 500, `reserve` returns `ClaimedFull` until the oldest claimed
  Incident is 6 hours old, which frees its name, or the term ends: the next term's list holds those
  records as listed, and the cap's case applies (0008 point 8). It needs 500 Incidents in a term,
  as many as kausa creates in 6 hours; but 0008 bounds no writer of Incidents, so a principal that
  writes Incidents and Remediations in a namespace fills the 500 claimed names in minutes.

A ResourceQuota on `count/remediations.kurita.fedeam.com` in N, an option of the operator's that
kurita does not install, bounds how many records N holds, kurita's own creates there included. So
it bounds what a writer in N alone adds towards the first two stops; the cap and the list's length
count every namespace, so it bounds neither by itself (0008's trust statement). In kind the quota
bounded kurita's own creates ([Seen in kind](#seen-in-kind)); a create by another principal was
not tried.

## Readings taken

0008 point 8 states these, with their costs:

- A create whose result is unknown, a refusal included, counts as spending, at `now`, and the
  Incident is decided for the term. The next term's list corrects it.
- kurita's own create counts at the later of the answer's `creationTimestamp` and the slot's
  `now`, within the term; the next term's list counts it by `creationTimestamp`.
- A list longer than 2,000 items gives no ledger and no decisions in that pass; from such a view,
  if complete, the sweep selects the oldest records older than 6 hours, at most 500 a pass. So the
  silence lasts until they pass 6 hours and then ⌈(L − 2,000) / 500⌉ passes more ("What a writer
  of Remediations can stop", above).
- The names claimed by others are bounded at 500 per term (`ClaimedFull` past it).

0008 leaves these open; the code reads them so:

- `AlreadyExists`: the Incident is claimed and the record is not counted this term, as 0008 says
  of "Records that others create … during a term". It is a `409` whose Status's `reason` is
  `AlreadyExists`; a `409` with another reason or none is `Unknown`.
- Only a delete answered `200` or `202` is kurita's own delete within the term; any other answer
  keeps the record counted until the next term's list.
- A list is read in pages of 5; past 20,000 records handed on, after the page that passes them,
  or past 4,032 pages, it is incomplete. A listed scope with no namespace is incomplete, with no
  request.
- Both creates ask for strict field validation (`fieldValidation=Strict`), the Event's too: a
  field the server does not know refuses the create (`Unknown`, or `failed` for the Event) rather
  than being dropped from what is stored.
- A list that is incomplete, or an item without its server-set `metadata.namespace`, `name` or
  `creationTimestamp`, gives no ledger: nothing is decided this term. A record dated after `now`
  (clock skew) counts in every window and is never swept.
- `proposedAt` is kurita's clock, not clamped.
- At the cap, the sweep frees room for one create (down to 499), where 0008 says "the oldest
  record". With more than 500 records, that is more than one.
- An unknown result of a `needs-human` create does not spend: such a record counts in no window
  whatever its result.

## Seen in kind

Seen on 2026-11-28 by the kind tests ([Run the end-to-end tests in
kind](../how-to/run-the-kind-tests.md)): kind v0.33.0, node image `kindest/node:v1.36.4`, the
chart installed, each request sent with a token of kurita's service account. Not on the
supported k3s versions.

- **The CustomResourceDefinition, its CEL rules and its patterns.** The chart applied it. The
  schema has 16 CEL rules: 15 checked at create and `spec is immutable`. Twenty creates that
  each break one of the 15 got `422`, a Status with `reason: Invalid` and one cause,
  `FieldValueInvalid`, carrying that rule's message: one case for each rule, and the rule on
  `inspect.what` five more times, one for each other `what` on the D001 record. A change of
  `spec` got the message `spec is immutable`. A value that breaks a `pattern` got the same
  answer. A test in Rust still pins every pattern against its mirror, both ways.
- **Structural pruning.** A create with an unknown field got `201`, the field dropped. With
  `fieldValidation=Strict` the same create got `400`, `reason: BadRequest`, with no `details`
  and no cause: not the `422` of a schema refusal.
- **The answers of the requests.** A create: `201`. A create of a taken name: `409`,
  `reason: AlreadyExists`, no cause. A delete with a stale `resourceVersion`, and one with
  another UID: `409`, `reason: Conflict`. A delete carried out: `200` with a Status, and the
  object gone. A create past a ResourceQuota on `count/remediations.kurita.fedeam.com`: `403`,
  `reason: Forbidden`, with kurita's token and to kurita itself, which counted it `unknown`,
  logged `result: unknown` and sent no Event, as the table above says. No `409` with
  `reason: Conflict` from a quota was seen.
- **A `200` to a delete may leave the record.** On a Remediation with a finalizer, the delete
  got `200` with the Remediation itself in the body, not a Status, and the object stayed, with a
  `deletionTimestamp`.
- **The forms of the URLs.** `?&limit=5` in a namespace of 6 records got `200`, 5 items and a
  `continue` token, then the sixth; across all namespaces, `200` and 5 items. kurita's own list
  was `/apis/kurita.fedeam.com/v1alpha1/remediations?&limit=5`. The delete's empty query: the
  audit log records the delete's URI ending with `?`, and the delete was carried out.
- **The page the loop holds.** The largest Remediation the API server accepted, its labels
  grown in steps of 25 until etcd refused the write: a request of 1,587,323 bytes, read back as
  1,570,444 bytes by a `get`, `managedFields` included. A page of five such records,
  `?limit=5`, was 7,852,351 bytes: under the 8 MiB cap (8,388,608), by about 6%. Labels are
  one way to fill a record, not every way: strings the JSON escapes were not tried.

## Not verified

- **The memory bound.** Computed from the sizes of the types, not measured on a running process.
- **kausa's half.** The bounds of `target` were rechecked against kausa's ADR 0028 as accepted,
  and its schema and code, at `dcd209a` ([The `spec`](#the-spec)); the check was read, not run
  against kausa's binary.
- **The clocks.** The ledger compares kurita's `now` with the API server's `creationTimestamp`s.
  A kurita clock ahead of the server's makes listed records look older: they leave the windows
  early, so the budget allows more than 0006 point 9 by up to the skew, the sweep can select a
  record before it is 6 hours old by the server's clock, and an Incident stops being decidable
  early. A clock behind makes them look younger: they count longer and are swept later, an
  Incident stays decidable past 6 hours by up to the skew, and a record dated after `now` counts
  in every window and is never swept until `now` passes it. kurita's own creates within a term
  are on the safe side either way (above). The library takes `now` as an argument: the loop
  gives it the wall clock, read once per list, per sweep and per Incident, and checks no skew
  against the API server.
- **The page the loop holds, on k3s.** A `ListReader` takes one item at a time, and the list's
  request reads one page of at most 5 items under a cap of 8 MiB, each item reduced to the
  ledger's fields where it is parsed ([The requests](#the-requests)); the memory above excludes
  that page. The page of 5 rests on the datastore's limit on one object: in kind, with etcd's
  default, five of the largest records came to 7,852,351 bytes ([Seen in kind](#seen-in-kind)),
  but from a datastore that stores larger objects, a page of five could pass 8 MiB, and every
  list would then be incomplete, from which nothing is swept but by age. Measure: on the
  supported k3s with its default datastore, create five Remediations as large as the server
  accepts, and record whether their page passes 8 MiB.
- **A `202` to a delete,** which kurita takes as carried out: no delete in kind got one.
- **A `409` with `reason: Conflict` to a create,** as from a ResourceQuota's update that
  conflicts: kurita counts it `unknown`, not `AlreadyExists`. In kind a create past a full quota
  got `403`, and no `409` `Conflict` was provoked.
- **What a record left by its finalizer costs** (seen in kind, above): the ledger counts one
  fewer for the rest of the term while the object stays, and each next term's list counts it and
  its sweep deletes it again. Not run through kurita's loop.
- **The interval between passes** while the list is over 2,000: the loop lists again 60 s
  (`LIST_RETRY`) after a pass's deletes, so the silence of "What a writer of Remediations can
  stop" lasts that plus each list and its deletes, a pass; tested with scripted answers, and
  measured once in kind, on 2026-11-30, with 2,501 records 7 hours old: 2 passes, 60.005 s and
  60.003 s from a pass's last delete to the next list, and 122.8 s from the first list to the
  Incident's record
  ([Measurement of v0.1 in kind and on three Raspberry Pi 4](../research/2026-11-30-v0.1-measurement.md)).
  Not measured: a longer list (0008's example of 20,000 takes 36 passes), or one with records
  younger than 6 hours.
- **The context of a decision that names no object.** For `none`, `needs-human`,
  `raise-memory-limit` and `set-image-pull-policy` the `Decision` carries neither namespace nor
  object, so the mapping cannot tell a context built for another Incident; it asks only for an
  `apps/v1` Deployment with a UID. `Slot::decide` compares the Incident's namespace, its object's
  kind and its object's UID with the context's; the core's `Incident` carries no name or
  fingerprint to compare, and with no UID on either side only the namespace and the kind are
  compared. The loop builds the context from the Incident it decides.
- **One ledger per term.** Nothing stops a caller from building two ledgers from one list (see
  the writer's rules); the loop builds one per term, after it holds the Lease, and drops it with
  the term.
- **A record dated far in the future.** It counts in every window for ever and is never swept.
  Only an API server that lies, or one whose clock is far ahead, can produce it; `future_dated`
  gives how many the ledger holds.
- **The `ci` image.** The `.dockerignore` line that brings `charts/` into the build context was
  not checked by building the `ci` target.

The fixed command of each `inspect.what`, which 0008 point 2 places in the reference, is in
[The `Proposed` Event](proposed-event.md#the-commands), with the Event that shows it to a person.
