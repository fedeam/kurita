# Leader election

How the one replica that proposes is elected, on one Lease, as of 2026-12-07:
[0006](../adr/0006-security-model-and-action-catalog.md) point 10 adopts kausa's election
(kausa's ADR 0019), and kurita's follows it. The code is `src/leader/`; its tests pin everything
listed here. `kurita run` runs it ([The loop](loop.md)); v0.1.0, released on 2026-12-17, ships
it; [0008](../adr/0008-contract-with-kausa.md) was accepted on 2026-12-07.

## The Lease

One `coordination.k8s.io/v1` Lease, named by `--leader-lease <NAMESPACE>/<NAME>`
([Metrics and logs](metrics-and-logs.md#kurita-run)). This replica's identity on it is
`POD_NAME`, checked as an object name when the arguments are parsed, and compared byte for byte
with the Lease's `spec.holderIdentity`.

- **The chart installs the Lease; kurita never creates it.** A missing Lease is logged with a hint
  and read again every retry period, never created.
- **kurita reads two fields of it:** `metadata.resourceVersion` and `spec.holderIdentity`. Every
  other key is skipped and nothing of it kept, at any depth. A body of a `200` larger than 64 KiB
  (`MAX_LEASE_BYTES`) or cut short is an error of its call, as a failed request is; so is one
  that is not JSON or has no `resourceVersion`, an empty one or `"0"`, but for a renewal's
  answer: that renewal was written, and the next renewal's conflict reads the version. An empty
  version, as a precondition, would make the next patch unconditional, and so, as a hypothesis
  below, would `"0"`; neither is ever sent.
- **What it writes,** as JSON merge patches of `spec` under the `metadata.resourceVersion` last
  read, so one writer wins each version and the others get `409 Conflict`:

| Patch | When | `spec` fields written |
|---|---|---|
| Acquire | A standby takes the Lease | `holderIdentity`, `leaseDurationSeconds` (30), `acquireTime`, `renewTime` |
| Renew | A leader, every retry period | `holderIdentity`, `renewTime` |
| Release | Once, at shutdown, while the term holds | `holderIdentity` (`""`), `leaseDurationSeconds` (1), `renewTime` |

The times are the wall clock, in the `MicroTime` format, and `leaseDurationSeconds` is written for
other readers: kurita never reads any of them, so neither clock skew nor an edited value moves an
expiry. `leaseTransitions` is not written.

**The precondition.** A patch of the Lease carries the `resourceVersion` only, as
[0008](../adr/0008-contract-with-kausa.md) point 3 says (0006's last update records it). A merge
patch with a stale one gets `409` (kausa's ADR 0019, checked in kind on 2026-10-29); a Lease
deleted and installed again has a new one, so a patch built from the old one gets `409` too, as
seen in kind ([below](#seen-in-kind)). The UID would add nothing the version does not refuse
already, and reading it would take a third field from the Lease.

## Permissions

One Role in the Lease's namespace, on `leases` (`coordination.k8s.io`) with `resourceNames` set
to the Lease's name, and two verbs:

- `get`, the standby's reads and the read after a conflict;
- `patch`, the acquire, the renewals and the release.

Nothing else: no `create`, `update`, `list`, `watch` or `delete`, on this name or any other. A
`403` is logged with the hint `kurita needs get and patch on this Lease, and nothing else
(docs/reference/leader-election.md)`; a `404` with `kurita never creates this Lease: the chart
installs it; run helm upgrade, or create it once if your deploy tool skips Leases (Argo CD does)`.

## Timings

Constants, not flags, kausa's values (its ADR 0019, lines 62-70):

| Constant | Value | Meaning |
|---|---|---|
| `LEASE_DURATION` | 30 s | A standby takes the Lease once it has seen its `resourceVersion` unchanged this long |
| `RENEW_DEADLINE` | 20 s | A leader acts until this long after it *sent* its last good renewal (or the acquire) |
| `RETRY_PERIOD` | 5 s | A leader renews, and a standby reads, this often |
| `CALL_TIMEOUT` | 5 s | Each call on the Lease |
| `RELEASE_TIMEOUT` | 2 s | The one release at shutdown |
| `WRITE_BOUND` | 10 s | The longest one of kurita's writes inside a term may run |
| `LEASE_ERROR_PERIOD` | 60 s | How often a lasting error is logged again |

`RENEW_DEADLINE + WRITE_BOUND <= LEASE_DURATION` is checked when the crate compiles: a write started
inside a term ends no later than a standby may take a Lease it has seen unchanged for
`LEASE_DURATION` (kausa's ADR 0019, line 198). The parts that write bound each write by
`WRITE_BOUND`, and ask `Term::holds` before each one.

It does not cover the take at once, below: if someone empties `holderIdentity`, or deletes the
Lease and installs it again, a standby takes it at its next read while the old leader's term still
holds, until that leader's next renewal gets the conflict and reads once, at most `RENEW_DEADLINE`
after its last good renewal was sent. kausa's election has the same rule. 0008 point 3 bounds the
harm: the create is the claim, so the worst is a duplicate read or a refused create. It is listed
under the limits, below.

Only the monotonic clock decides:

- **A standby** reads at once and then every retry period (never closer: a slow read delays the
  next). It takes the Lease when `holderIdentity` is empty or absent, is its own, or when the same
  `resourceVersion` has been seen for `LEASE_DURATION`. A conflict on its acquire leaves it a
  standby. An acquire answered `200` with a body that cannot be used is an error of its call,
  though the patch was written: the Lease names this replica, which takes it again at its next
  read, as its own.
- **A leader** renews every retry period from the start of the previous attempt. Its term ends
  `RENEW_DEADLINE` after the last good renewal was sent; the deadline is raced first, so a call
  that hangs never delays the step-down. After a conflict it reads once: if the Lease still names
  it (a label change moved the version), it renews once with the version read; if it names
  another holder, or none, the term ends at once.
- **At shutdown,** once the writes have stopped, the term is closed first and one release is sent
  within `RELEASE_TIMEOUT`, so a standby can take the Lease at its next read instead of after
  `LEASE_DURATION`.

A crashed or partitioned leader is replaced within 40 s of its last renewal (`LEASE_DURATION + 2 ×
RETRY_PERIOD`), a drained one in about one retry period, through the release. Not 35 s: the
standby reads the clock after each read returns, so the read that ends `LEASE_DURATION` can fall
just short of it and the take waits one more read. kausa measured 35.14 s for the same rule and
corrected its bound to 40 s (its ADR 0019, update of 2026-10-29).

## Metrics, `/readyz` and the log

The metrics are those of [Metrics and logs](metrics-and-logs.md), as 0008 point 12 names them:

- `kurita_leader`: 1 from a successful acquire until the term ends or the release; 0 otherwise.
- `kurita_leadership_changes_total{to}`: `leader` on each acquire, `standby` on each loss. A
  release at shutdown is not counted.
- `kurita_lease_errors_total{call}`: every failed `get` or `patch`, the release's included: a
  refusal, a missing Lease, a timeout, another status, a request that failed or a body that
  cannot be used, but for a renewal's answer, which was written and is not counted. A conflict is
  how the election works and is not counted.

`/readyz` answers `standby` once a standby's read has left it a standby (a wait, or a conflict on
its acquire), and `ready` while it is ready and holds the Lease. A refused or failed read never
makes the replica ready. The election does not mark a replica ready when it takes the Lease at its
first read: the loop does, on every acquire, its own start being done by then.

Every line names the Lease by the flag's value, `"lease":"<namespace>/<name>"`, and carries
nothing read from the Lease:

| `msg` | Level | Fields |
|---|---|---|
| `standby` | `info` | None: once per wait, at the first read that leaves it a standby |
| `leading` | `info` | None |
| `leadership lost` | `warn` | `reason`: `not-renewed` or `held-by-another` |
| `lease error` | `warn` | `call` (`get`, `patch`); `error` (`forbidden`, `not-found`, `timeout`, `other`); `status`, when there was one; `hint`, for `forbidden` and `not-found` |
| `lease released` | `info` | None |
| `lease release failed` | `warn` | `error` (`conflict` too); `status`, when there was one |

A lasting `lease error` is logged when it starts, when it changes, and at most once a minute
while it lasts; it is counted every time, and a success of the same call ends it. The body of an
answer other than `200` is never read, so no text the API server sends reaches the log.

## Requests

Through the API server (`KubeLease`), each call is one request, sent once: the client must be
built with kube's retry layer off (`default_retry = false`). Each request has `CALL_TIMEOUT` (the
release, `RELEASE_TIMEOUT`), and the body of a `200` is read up to `MAX_LEASE_BYTES`, frame by
frame, as the live reads do.

- `GET /apis/coordination.k8s.io/v1/namespaces/<namespace>/leases/<name>`, with no body.
- `PATCH` of the same path with `?&fieldValidation=Strict`, `content-type:
  application/merge-patch+json`, `accept: application/json`, and one of the three bodies above.

The tests check the method, path, headers and body of both requests against a fake API server (a
function behind the Kubernetes client, with no socket), every status, the cap, the timeout, and
that hostile text in a Lease or an answer never reaches the log.

## How the loop runs it

The loop (`src/run/driver.rs`, [The loop](loop.md)) calls it in this order:

1. A closed term (`Term::closed()`); `kurita_leader` starts at 0.
2. `Election::standby(&term)`, until it returns the Lease taken.
3. `Election::hold(acquired, &term)`, while the replica acts; `Term::holds()` before every write.
4. Back to 2 when `hold` returns why it lost the Lease.
5. At shutdown: stop the writes, drop the standby or the renewals, then
   `Election::release(&term)`.

`standby` and `hold` return an `Err` only when the log cannot be written or the wall clock is out
of range. The term is then left as it is and ends by its own clock; the caller stops writing. The
change is counted and `kurita_leader` set before each line is written, so a failed line never
leaves them behind the term.

## Seen in kind

Seen on 2026-11-28 by the kind tests ([Run the end-to-end tests in
kind](../how-to/run-the-kind-tests.md)): kind v0.33.0, node image `kindest/node:v1.36.4`, the
chart installed with two replicas, in each `rbac.scope`. Not on the supported k3s versions.

- **One leader:** exactly one replica answered `/readyz` with `ready`, the other `standby`, both
  `200`.
- **`helm upgrade` with no change** kept `holderIdentity` and both Pods.
- **The leader's Pod deleted** (the drained case: the Pod gets its termination signal): the other
  replica held the Lease 1 to 2 s later, within the 40 s bound. The crashed or partitioned case,
  with no release, was not tried.
- **A Lease deleted and installed again,** a hypothesis until then: its `resourceVersion` was
  higher than the old one's (1456, then 1476 in one run), the leader's next renewal got `409`,
  and a replica led the new Lease. The audit log tied that `409` to the replica that held the
  Lease before the delete, by its Pod's address. kurita's patches of the Lease got `200` otherwise.
- **The Role:** kurita's service account can `get` and `patch` its Lease and no other
  (`kubectl auth can-i`).

## Hypotheses

- **A `resourceVersion` of `"0"` is no precondition:** the API server reads a version of 0 in an
  update as unconditional, on a resource that allows unconditional updates, so a patch carrying
  it could overwrite whatever is stored. Read in the API server's source, not run; no API server
  stores version 0, so kurita refuses it, as it refuses an empty one, at no cost.
- **The API server does not apply a request after the client gave up,** and a paused machine's
  monotonic clock advances, as kausa's ADR 0019 states for its own election. There is no fencing.

## Limits

- **Two replicas can both hold a term, for at most `RENEW_DEADLINE`,** when the Lease is taken at
  once: whoever can patch or delete that Lease can empty its `holderIdentity`, or delete it and
  install it again, and a standby takes it at its next read while the old leader's term holds
  until its next renewal's conflict and one read. The compile-time bound does not cover it;
  0008 point 3 bounds the harm to a duplicate read or a refused create.

## Not verified

- **The handover of a crashed or partitioned leader** within 40 s: the kind tests try only a
  deleted Pod, which releases the Lease. One measurement in kind, on 2026-11-30, paused the
  holder with `SIGSTOP`, which releases nothing: the other replica held the Lease 39.23 s after
  the pause, 0.77 s inside the bound
  ([Measurement of v0.1 in kind and on three Raspberry Pi 4](../research/2026-11-30-v0.1-measurement.md)).
  A crash and a network partition were not tried.
- **What the previous holder still creates after a handover** (0008 point 8): in that one
  measurement, 5 of 30 creates were the paused holder's, none after the new holder's list, and no
  answer was `409`. Not repeated, and not on k3s.
- **The supported k3s versions:** the kind tests run one Kubernetes version.
