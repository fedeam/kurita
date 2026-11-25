# Leader election

How the one replica that proposes is elected, on one Lease, as of 2026-11-25:
[0006](../adr/0006-security-model-and-action-catalog.md) point 10 adopts kausa's election
(kausa's ADR 0019), and kurita's follows it. The code is `src/leader/`; its tests pin everything
listed here. **Nothing runs the election yet:** the binary does not call it, and no release wires
it before [0008](../adr/0008-contract-with-kausa.md) is accepted.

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

**The preconditions.** 0006 point 10 says every write carries the object's UID and
`resourceVersion`. A patch of the Lease carries the `resourceVersion` only. A merge patch with a
stale one gets `409` (kausa's ADR 0019, checked in kind on 2026-10-29); a Lease deleted and
installed again has a new one, so a patch built from the old one gets `409` too. The UID would add
nothing the version does not refuse already, and reading it would take a third field from the
Lease. The words of 0006 point 10 do not hold for the Lease; that the version of a recreated Lease
always differs is a hypothesis, below.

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
inside a term ends no later than a standby may take the Lease (kausa's ADR 0019, line 198). The
parts that write bound each write by `WRITE_BOUND`, and ask `Term::holds` before each one.

Only the monotonic clock decides:

- **A standby** reads at once and then every retry period (never closer: a slow read delays the
  next). It takes the Lease when `holderIdentity` is empty or absent, is its own, or when the same
  `resourceVersion` has been seen for `LEASE_DURATION`. A conflict on its acquire leaves it a
  standby.
- **A leader** renews every retry period from the start of the previous attempt. Its term ends
  `RENEW_DEADLINE` after the last good renewal was sent; the deadline is raced first, so a call
  that hangs never delays the step-down. After a conflict it reads once: if the Lease still names
  it (a label change moved the version), it renews once with the version read; if it names
  another holder, or none, the term ends at once.
- **At shutdown,** once the writes have stopped, the term is closed first and one release is sent
  within `RELEASE_TIMEOUT`, so a standby can take the Lease at its next read instead of after
  `LEASE_DURATION`.

A crashed or partitioned leader is replaced within 35 s of its last renewal (`LEASE_DURATION +
RETRY_PERIOD`), a drained one in about one retry period, through the release.

## Metrics, `/readyz` and the log

The metrics are those of [Metrics and logs](metrics-and-logs.md), as 0008 point 12 names them:

- `kurita_leader`: 1 from a successful acquire until the term ends or the release; 0 otherwise.
- `kurita_leadership_changes_total{to}`: `leader` on each acquire, `standby` on each loss. A
  release at shutdown is not counted.
- `kurita_lease_errors_total{call}`: every failed `get` or `patch`, the release's included: a
  refusal, a missing Lease, a timeout, another status, a request that failed or a body that
  cannot be used. A conflict is how the election works and is not counted.

`/readyz` answers `standby` once a standby's read has left it a standby (a wait, or a conflict on
its acquire), and `ready` while it is ready and holds the Lease. A refused or failed read never
makes the replica ready. The election does not mark a replica ready when it takes the Lease at its
first read: the loop that runs it does, once its own start is done.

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

The tests check the method, path, headers and body of both requests against a fake API server
on loopback, every status, the cap, the timeout, and that hostile text in a Lease or an answer
never reaches the log.

## How the loop runs it

The loop that will run the election, not written yet, calls it in this order:

1. A closed term (`Term::closed()`); `kurita_leader` starts at 0.
2. `Election::standby(&term)`, until it returns the Lease taken.
3. `Election::hold(acquired, &term)`, while the replica acts; `Term::holds()` before every write.
4. Back to 2 when `hold` returns why it lost the Lease.
5. At shutdown: stop the writes, then `Election::release(&term)`.

`standby` and `hold` return an `Err` only when the log cannot be written or the wall clock is out
of range. The term is then left as it is and ends by its own clock; the caller stops writing. The
change is counted and `kurita_leader` set before each line is written, so a failed line never
leaves them behind the term.

## Hypotheses

- **A Lease deleted and installed again has a new `resourceVersion`,** different from every one
  the old Lease had, so a patch built from the old one gets `409`. It rests on the API server's
  versions coming from one counter for all objects; not checked against a cluster here.
- **A `resourceVersion` of `"0"` is no precondition:** the API server reads a version of 0 in an
  update as unconditional, on a resource that allows unconditional updates, so a patch carrying
  it could overwrite whatever is stored. Read in the API server's source, not run; no API server
  stores version 0, so kurita refuses it, as it refuses an empty one, at no cost.
- **The API server does not apply a request after the client gave up,** and a paused machine's
  monotonic clock advances, as kausa's ADR 0019 states for its own election. There is no fencing.

## Not verified

- **Nothing here ran against a cluster.** The requests are checked against a fake API server, and
  the Role's behavior with `resourceNames` is kausa's measurement in kind, not kurita's.
- **The chart that installs the Lease and the Role does not exist yet.**
