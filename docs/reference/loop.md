# The loop

What `kurita run` does from its start to its exit, as of 2026-11-28: the order of a term, every
wait, timeout and bound, what is never retried, the shutdown, what a dropped future leaves behind,
and which metric each event moves. The code is `src/run/`: the planner of one term
(`src/run/term.rs`) and the driver (`src/run/driver.rs`); its tests pin everything listed here
against scripted answers, a fake API server behind the client and, for the process, one on a
loopback port. v0.1.0, released on 2026-12-17, ships it;
[0008](../adr/0008-contract-with-kausa.md) was
accepted on 2026-12-07.

The loop decides nothing itself: the budget, the age, the caps, the claims and the actions are the
modules' it calls ([Remediation resource](remediation-resource.md),
[Leader election](leader-election.md), [The Incident source](incident-source.md),
[Live reads](live-reads.md)). It orders their calls, asks the term before each write, and is the
only code that counts and logs what a term does.

## One thread, one task

A `current_thread` tokio runtime runs one biased `select!`, in this order: the signal, the
election (a standby or the renewals of a term), the term's work, the endpoint's connections, and
the next connection to accept. kurita's own code spawns nothing, starts no thread and uses no
channel; its dependencies do, on the same runtime: kube-client's `tower::buffer::Buffer` spawns a
worker task fed by a channel, hyper-util runs its connections' tasks on the executor, and outside
a Pod a server named by a hostname is resolved with `spawn_blocking`. In a Pod the process runs
one runtime thread. One Incident is decided at a time, so no two decisions read the same counts
(0008 point 8).

## The start

1. SIGTERM and SIGINT are registered, before anything is read, so a signal during the start is
   handled by the loop and not by the default action.
2. The cluster's configuration: in a Pod (`KUBERNETES_SERVICE_HOST` set), the service account's;
   elsewhere the kubeconfig of `KUBECONFIG` or `~/.kube/config` ([What it reads](#what-it-reads)).
   A configuration that would not verify the server's certificate, a kubeconfig whose cluster
   sets `insecure-skip-tls-verify: true`, fails this step.
3. The client, built once with kube's retry layer off; every request below goes through it.
4. The endpoint's address, `--metrics-address`, bound.
5. A closed term, and a standby on the Lease.

A step that fails logs one `error` line, `kurita cannot start`, with `step`: `runtime`,
`signals`, `configuration`, `client` or `bind`, never the error's text, and exits `1`
([Command line](command-line.md#exit-status)). No request reaches the API server before step 5.

## The order of a term

When the standby takes the Lease, `/readyz` turns ready, the renewals start, and the term's work
runs beside them:

1. **The list.** The Remediations are listed into a fresh ledger, and each item read is also
   offered to the sweep by age.
   - A list that gives a ledger goes on to 2.
   - A list that gives none (incomplete, more than 2,000 records, or a record that cannot be
     ledgered) logs `no ledger`, decides nothing, sends its sweep's deletes (from a complete list
     of more than 2,000, the oldest past 6 hours first, then by age; from an incomplete one, by
     age only; the selection by age holds at most `MAX_LISTED`, 2,000), waits `LIST_RETRY`, and
     lists again.
2. **The sweep** of the ledger at the wall clock: the deletes it selects, by age or the oldest
   past 6 hours at the cap, one by one.
3. **The Incident source starts,** and `kurita_ledger_ready` turns 1. No Incident is read before
   the ledger exists.
4. **Then, until the term ends,** whichever comes first, in this order:
   - the next sweep, `SWEEP_INTERVAL` after the previous one ended, from the ledger and with no
     second list;
   - the source's state line again, while the source is not ready;
   - the source's next event: an Incident to decide, or a notice to count and log.

Each Incident, in this order, each step ending its turn when it says no:

1. The wall clock, read once.
2. The age: 6 hours old or more by its `creationTimestamp` is ignored (`too-old`).
3. The claim: a name the ledger already holds is skipped (`claimed`).
4. The context at that time: a fingerprint that differs is logged, not decided.
5. The slot: at the cap, or with 500 names claimed by others remembered, the Incident is ignored
   (`at-cap`) or skipped (`claimed-full`).
6. The live reads, within `INCIDENT_DEADLINE`.
7. The decision on what was read; a record that cannot be written is logged, not decided.
8. The term asked: if it no longer holds, or the shutdown began, the create is dropped unsent.
9. The create, within `WRITE_BOUND`; its answer committed to the ledger.
10. For a created proposal (`inspect` or an acting id) only: the `Proposed` Event, dated at the
    wall clock once the create answered, after the term is asked again, within `WRITE_BOUND`.
11. The gauges.

While a read, a write or a wait runs, the source is still polled for what is not an Incident, so
its streams keep reading into its queue and its notices are counted and logged.

When `hold` returns the Lease lost, the work is dropped where it is ([Dropped
futures](#dropped-futures)), the ledger with it, and the replica is a standby again. The next term
starts from step 1 with a fresh list.

## Waits, timeouts and bounds

| Name | Value | What it bounds | Source |
|---|---|---|---|
| `LEASE_DURATION` | 30 s | A standby takes a Lease it has seen unchanged this long | `src/leader/pure.rs`; 0006 point 10, kausa's ADR 0019 |
| `RENEW_DEADLINE` | 20 s | A term holds this long after its last good renewal was sent | `src/leader/pure.rs`; 0006 point 10 |
| `RETRY_PERIOD` | 5 s | A leader renews, and a standby reads, this often | `src/leader/pure.rs`; 0006 point 10 |
| `CALL_TIMEOUT` | 5 s | Each read or patch of the Lease | `src/leader/pure.rs` |
| `RELEASE_TIMEOUT` | 2 s | The one release at shutdown | `src/leader/pure.rs` |
| `WRITE_BOUND` | 10 s | Each create, delete and Event create; `RENEW_DEADLINE + WRITE_BOUND <= LEASE_DURATION` is checked when the crate compiles | `src/leader/pure.rs`, applied in `src/record_requests/` |
| `LEASE_ERROR_PERIOD` | 60 s | A lasting `lease error` is logged again at most this often | `src/leader/mod.rs` |
| `SHUTDOWN_BOUND` | 12 s | From the signal to the exit: `WRITE_BOUND + RELEASE_TIMEOUT` | `src/run/mod.rs` |
| `LIST_RETRY` | 60 s | The wait after a list that gave no ledger, before the next | `src/run/mod.rs`; 0008 point 9's 60 s |
| `SWEEP_INTERVAL` | 600 s | Between two sweeps of a term's ledger | `src/run/mod.rs`; a reading, 0008 is silent |
| `STATE_LOG_INTERVAL` | 60 s | A source not ready, a full queue, an Incident too large: logged again at most this often, with the count of the lines not logged | `src/run/mod.rs` |
| `MAX_CONNECTIONS` | 8 | Connections to the endpoint answered at once; past it, the oldest that has sent no request line is closed | `src/run/mod.rs` |
| `ACCEPT_RETRY` | 1 s | After an accept that failed (`EMFILE`, for one), the listener is left this long; the election, the work and the open connections go on | `src/run/mod.rs` |
| `IO_TIMEOUT` | 2 s | Reading a request line, and again writing the answer | `src/metrics/mod.rs`; 0008 point 12, as kausa's |
| `PAGE_LIMIT` | 5 | Remediations asked of one page | `src/record_requests/mod.rs`; 0008 point 8 |
| Remediations' `PAGE_TIMEOUT` | 10 s | One page of the Remediations' list | `src/record_requests/mod.rs`; 0008 point 8 |
| `MAX_LIST_RECORDS`, `MAX_LIST_PAGES` | 20,000; 4,032 | One list of the Remediations: at most about 11.2 hours, not bounded by the term but dropped with it | `src/record_requests/mod.rs`; 0008 point 8 |
| `MAX_LISTED`, `CAP`, `MAX_CLAIMED`, `SWEEP_BATCH` | 2,000; 500; 500; 500 | The ledger's records, the cap, the names claimed by others remembered, the deletes of one selection | `src/remediation/ledger.rs`; 0008 point 8 |
| The age | 6 hours | An Incident is decided while younger than this | `src/remediation/ledger.rs`; 0008 point 3 |
| `REQUEST_TIMEOUT` | 10 s | Each live read | `src/live_reads/mod.rs` |
| `INCIDENT_DEADLINE` | 30 s | All the live reads of one Incident | `src/live_reads/mod.rs` |
| The Incidents' `PAGE_TIMEOUT`, `HEAD_TIMEOUT` | 10 s | One page of the Incidents' list; a watch's answer before its body | `src/source/mod.rs` |
| `WATCH_TIMEOUT_SECONDS`, `WATCH_LIFETIME` | 290 s; 330 s | The watch's `timeoutSeconds`; a watch still open this long is dropped and sent again | `src/source/mod.rs`; 0008 point 1 |
| `RETRY_INTERVAL` | 60 s | The source's wait after `404`, `403` or a failed list | `src/source/mod.rs`; 0008 point 9 |
| `RESTART_WAIT` | 5 s | Before a watch restarts after one that failed, and before a list after `410` | `src/source/mod.rs` |
| `QUEUE_CAPACITY` | 1,000 | Incidents waiting to be decided | `src/source/mod.rs`; 0008, "Costs, computed" |
| `OVERFLOW_RELIST_INTERVAL`, `OVERFLOW_RELIST_BOUND` | 60 s; 300 s | The relists an overflow forces | `src/source/mod.rs` |

The budget's limits, 10 per namespace and 60 per cluster in an hour, are the decision's
(`src/decision/check.rs`, 0006 point 9), not the loop's.

## Never retried

Every request is sent once: the client's retry layer is off, and the loop sends nothing again in
the same term.

- **A create whose answer is not known** (a timeout, a reset, any other answer) counts as spent
  for the term (0008 point 8); its Incident is not decided again in it.
- **A `Proposed` Event that failed** is counted `failed` and not sent again.
- **A delete not answered `Deleted`** keeps its record counted; the next sweep of the term may
  select it again, and the next term's list counts it again.
- **A list that gave no ledger** is not resumed: the next is a new list, `LIST_RETRY` later.
- **The release at shutdown** is sent once; a failure is logged and the Lease expires.

## Shutdown

On SIGTERM or SIGINT, at any point after the start's step 1:

1. `stopping: no Incident is taken and no write starts` is logged; no write starts from then on.
2. The work is dropped at once when no write is in flight; otherwise the write ends, within
   `WRITE_BOUND`, and the work is dropped right after it, before any next write.
3. The renewals stop, and a patch of the Lease in flight (an acquire or a renewal) is dropped
   where it is. The term is closed, and one release is sent within `RELEASE_TIMEOUT` when this
   replica held the Lease. A standby takes a released Lease at its next read; when a dropped
   patch was applied, up to `LEASE_DURATION` later ([Dropped futures](#dropped-futures)).
4. The process exits `0`, within `SHUTDOWN_BOUND` of the signal.

A second signal changes nothing. The endpoint answers until the release starts, since the release
is awaited outside the `select!`; its open connections are dropped at the exit.

## Dropped futures

| Where it is dropped | What it can leave behind |
|---|---|
| The term lost, during the list, a live read or a wait | Nothing: none of them writes |
| The term lost, during a create or a delete | The request may have reached the API server and may commit; the next term's list counts what did |
| The term lost, during the `Proposed` Event | The Event may or may not exist; nothing counts it again |
| The term lost, anywhere | The ledger and the source are dropped; the next term lists both again. `kurita_ledger_ready` and `kurita_incident_source_ready` turn 0 and the Remediations' gauges 0 |
| The shutdown, with no write in flight | Nothing is in flight: the list, the reads and the waits are dropped |
| The shutdown, during a write | Not dropped: the write ends first |
| The shutdown, during an acquire or a renewal of the Lease | The patch may still be applied. An applied acquire: the local term is closed, so nothing is released, and the Lease waits `LEASE_DURATION`. An applied renewal: the release carries the old `resourceVersion` and gets `409`, and the Lease expires `LEASE_DURATION` after that renewal. Never two writers; the cost is a takeover up to 30 s late |
| The shutdown, or the term lost, after the create answered `Created` and before the `Proposed` Event is sent | The term is asked again before the Event, so it is not sent: the Remediation stays, with no Event. Nothing sends it later: kurita keeps nothing across terms and reads no Events, and the next term counts the record in its list and creates nothing for that Incident. The record is the proposal; the Event is only a notice of it |
| A create dropped unsent at step 8 | Nothing is sent; the ledger, which ends with the term, counts it as an unknown result |
| The log cannot be written, or the wall clock is out of range | Said on stderr, `error: cannot write the log: ` with the write's error, or `error: the wall clock is outside the years 1970 to 9999`; the process exits `1` with no release, and the Lease expires `LEASE_DURATION` after its last renewal |

Every write was sent while the term held, right after `Term::holds`, and is bounded by
`WRITE_BOUND`, so it ends by the time a standby may take a Lease it has seen unchanged
([Leader election](leader-election.md#timings)); dropping it when the term is lost only ends it
sooner, on kurita's side.

## Metrics per event

| Event | Metric |
|---|---|
| The Lease taken | `kurita_leadership_changes_total{to="leader"}`, `kurita_leader` 1, `/readyz` ready |
| The term lost | `kurita_leadership_changes_total{to="standby"}`, `kurita_leader` 0, `kurita_ledger_ready` 0, `kurita_incident_source_ready` 0, `kurita_remediations_listed` 0, `kurita_remediations_future` 0 |
| A failed call on the Lease | `kurita_lease_errors_total{call}` |
| A list that gave no ledger | `kurita_ledger_ready` 0, `kurita_remediations_listed` 0, `kurita_remediations_future` 0 |
| A list that gave one, after its sweep | `kurita_ledger_ready` 1 |
| A delete answered `Deleted` | `kurita_remediations_deleted_total{reason}`: `retention-or-cap` from a ledger's sweep, `retention` or `too-long` from a list that gave none |
| After a sweep or a decision | `kurita_remediations_listed`, `kurita_remediations_future` |
| An Incident too old, or at the cap | `kurita_incidents_ignored_total{reason="too-old"}`, `{reason="at-cap"}` |
| An Incident claimed, or the claimed names full | `kurita_incidents_skipped_total{reason="claimed"}`, `{reason="claimed-full"}` |
| A create sent | `kurita_decisions_total{action}` |
| A create answered | `kurita_remediation_creates_total{result}`: `created`, `exists`, `unknown` |
| A `Proposed` Event answered | `kurita_events_created_total{result}`: `created`, `exists`, `failed` |
| An Incident the source set aside | `kurita_incidents_ignored_total{reason}`, by the parse's reason or `too-large` |
| A relist, a watch restarted | `kurita_watch_relists_total`, `kurita_watch_restarts_total` |
| An Incident handed over, before its checks | `kurita_incident_fields_skipped_total`, by its count of unknown fields of `spec` |
| The source's state | `kurita_incident_source_ready`: 1 when ready |

A fingerprint that differs, a record that cannot be written and a create dropped unsent move no
metric; the first two are logged as `incident not decided`, with a `reason`. The log lines are
those of [Metrics and logs](metrics-and-logs.md#log-line); the loop's own are `kurita cannot
start`, `stopping: no Incident is taken and no write starts`, `no ledger: nothing is decided until
a list gives one`, `remediations swept`, `incident not decided`, `remediation create`, `proposed
event create`, `incident ignored`, `incident queue full: an Incident is read again by the next
list` and the source's state lines. A parse reason is paced by the Incident parse's own rate;
`too-large` and the full queue at most once a minute each, with the count of the lines not
logged.

## The endpoint

The endpoint's connections run in the same `select!` as the renewals, at most `MAX_CONNECTIONS` at
once. With every slot taken, the next is accepted in place of the oldest connection that has not
sent its request line, which is dropped and so closed: such a connection has written nothing, and
its slot's buffer is the new one's. Only when every slot's connection has sent its line does the
next wait in the listener's backlog until one ends. Each is bounded by twice `IO_TIMEOUT`, so a
slow client holds a slot, never the loop, and never delays a renewal; and clients that open
connections and send nothing cannot hold the probes past their timeout, since each new
connection, the probe's included, takes the slot of the oldest silent one at once. A
connection that fails before it is accepted is not answered, and the listener is left for
`ACCEPT_RETRY` before the next accept, so a lasting error such as `EMFILE` does not spin the thread.
`/readyz` answers `503` until this replica takes the Lease or a standby's read leaves it a standby,
then `200` (`ready` or `standby`); `/healthz` answers once the address is bound ([Metrics and
logs](metrics-and-logs.md#endpoint)).

## Requests and permissions

The loop sends only these requests, each to the configured API server. Two of its tests, one
across namespaces and one with `--namespace`, run it for 40 s and check every request they see
against the chart's rules in `tests/chart/rules.json`, by API group, resource and verb, and that
none reads a Secret ([Helm chart](helm-chart.md#each-request-its-rule)).

| Resource | Verbs | Why | Source |
|---|---|---|---|
| `leases` (`coordination.k8s.io`) | `get`, `patch` | The election, on the one Lease named | 0006 point 10 |
| `remediations` (`kurita.fedeam.com`) | `list`, `create`, `delete` | The ledger, the record, the retention | 0008 point 7 |
| `events` | `create` | The `Proposed` Event | 0008 point 10 |
| `incidents` (`kausa.fedeam.com`) | `list`, `watch` | The Incident source | 0008 point 7 |
| `pods` | `get` | The live reads | 0006 point 11 (its `Update 2026-11-28`: no `list`) |
| `deployments`, `jobs`, `persistentvolumeclaims`, `horizontalpodautoscalers` | `get` | The live reads | 0006 point 11 |
| `replicasets` | `get`, `list` | The live reads | 0006 point 11 |

## What it reads

- Its arguments and `POD_NAME` ([Command line](command-line.md)).
- In a Pod: `KUBERNETES_SERVICE_HOST`, `KUBERNETES_SERVICE_PORT` and the service account's token,
  CA certificate and namespace under `/var/run/secrets/kubernetes.io/serviceaccount/`; the token
  is read again from its file as it rotates.
- Outside a Pod: the kubeconfig of `KUBECONFIG` or `~/.kube/config`, the files and the exec plugin
  it names, and `HTTPS_PROXY` or `https_proxy`. A proxy makes the start fail at `client`: kube's
  proxy features are not compiled in. With no CA in the kubeconfig, kube-client verifies the
  server with the platform's verifier, which on Linux reads `SSL_CERT_FILE`, `SSL_CERT_DIR` and
  the system's certificate paths. In a Pod none of this applies.
- Never kube's `KUBE_RS_DEBUG_*` overrides, which only `Config::infer` applies; kurita does not
  call it.
- The wall clock, for the ages, the windows and the log's times; the monotonic clock, for every
  wait and timeout above.

## Seen in kind

The kind tests ([Run the end-to-end tests in kind](../how-to/run-the-kind-tests.md)) install the
chart and run the loop in a Pod. Seen on 2026-11-28, kind v0.33.0, node image
`kindest/node:v1.36.4`, in both scopes:

- **The start in a Pod:** with the service account's files and TLS to the API server, kurita
  took the Lease, listed the Remediations and the Incidents, and served `/readyz`. Before the
  Incident resource existed it was ready, its source gauge `0`, its list answered `404`, and it
  logged that the resource is not installed; applied after it, the source was ready within one
  `RETRY_INTERVAL` of 60 s (27 s and 29 s after the apply in the final run of each scope).
- **One term, end to end:** a `D001` Incident about a crash-looping Deployment gave one record,
  `inspect{previous-logs}` of the sample Pod, and one `Proposed` Event; the same Incident
  delivered again gave no request (`skipped{claimed}`); an Incident whose Pod or metadata carry
  hostile strings gave a record and nothing of those strings in the log, the record or an Event.
- **A handover between two replicas:** the leader's Pod deleted, the other took the Lease within
  the 40 s bound, in 1 to 2 s: the deleted Pod releases the Lease at shutdown. A leader that
  crashes or is cut off, with no release, was not tried.
- **The chart's rules against this table,** with `kubectl auth can-i`: every rule allowed, every
  row of the "Never" list refused ([Helm chart](helm-chart.md#checks)).

## Not verified

Everything else that needs a real API server:

- **The token's rotation:** no run lasted until the kubelet rotated the token.
- **That a write answered `429`, `503` or `504` is sent once** ([Never retried](#never-retried)):
  the kind tests could not make the API server give those answers to kurita's writes without a
  proxy of their own, so the audit log never held one to count. What holds it is the client
  built with kube's retry layer off, as the live reads' page describes
  ([Live reads](live-reads.md#bounds)).
- **What the previous holder still creates after a handover** (0008, "Not verified"): the kind
  tests delete the leader's Pod, they do not pause it while it decides. One measurement in kind,
  on 2026-11-30, paused it: no create after the new holder's list
  ([Leader election](leader-election.md#not-verified)).
- **How long the passes over a list of more than 2,000 take** in kind; the scripted tests pin one
  list each `LIST_RETRY`. Measured once, on 2026-11-30, for 2,501 records
  ([The Remediation resource](remediation-resource.md#not-verified)).
- **That a write cut by the loss of a term commits or not** as the table above says: a reading of
  the API server's behaviour.
- **A log pipe that blocks the only thread longer than `WRITE_BOUND`** while a request is half
  sent: the rest of that request could go out after the bound. No new write starts late, since
  `Term::holds` reads the clock before each; the kind tests are where this gets checked.
