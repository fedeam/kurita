# ARCHITECTURE.md — kurita

A map of the code for whoever changes it, person or coding agent: where each part lives and the
invariants no change may break. What kurita is meant to be, and the starting design, are in
[Architecture](docs/explanation/architecture.md); the decisions are in [`docs/adr/`](docs/adr/);
how to work in this repository is in [AGENTS.md](AGENTS.md).

Status as of 2026-11-28: not released. The binary prints its version or a short help, or runs
`kurita run`, the loop that wires the library: the leader election on one Lease and, while this
replica holds it, one term's list of the Remediations, its sweeps, and for each of kausa's Incidents
the live reads, the decision, the Remediation's create and the `Proposed` Event, one Incident at a
time ([The loop](docs/reference/loop.md)). The library holds the decision core, the parse of kausa's
Incidents and the live reads that feed it, and the record of the core's outcome (the Remediation's
body, the budget ledger, the sweep's selection and the `Proposed` Event's body): the core, the parse
and the record implement [ADR 0008](docs/adr/0008-contract-with-kausa.md) as merged, accepted on
2026-12-07 ([Reading incidents](docs/reference/reading-incidents.md)), and the live reads make, for
one incident, the `get` and `list` requests its row uses ([Live
reads](docs/reference/live-reads.md)). It also holds what kurita exposes about itself: the arguments
of `kurita run`, the metrics and their endpoint, and the log line ([Metrics and
logs](docs/reference/metrics-and-logs.md)), and the election of the one replica that proposes, on
one Lease ([Leader election](docs/reference/leader-election.md)), and the requests kurita sends
about its record and its Event ([The Remediation
resource](docs/reference/remediation-resource.md#the-requests)), and the source of kausa's
Incidents, a paged list and a watch into a bounded queue ([The Incident
source](docs/reference/incident-source.md)). `kurita run` wires them, and the chart in
`charts/kurita` runs it: CI lints and renders the chart with no cluster, but it has never been
installed and no image is published ([Helm chart](docs/reference/helm-chart.md)). No release
has shipped `kurita run` yet; 0008 was accepted on 2026-12-07.

## Codemap

| File | What it does | Change it when |
|---|---|---|
| `src/main.rs` | The command line (no argument, `-V`/`--version`, `-h`/`--help`, and `run` with its arguments and `POD_NAME`, read only then, which runs the loop; anything else is a usage error, status `2`), the help with `RUN_HELP`, the write to stdout that treats a closed pipe as success, and the unit tests, among them the one that keeps `LICENSES/` equal to the root license files | A command or option is added or changed ([Command line](docs/reference/command-line.md)) |
| `src/lib.rs` | The library target that holds the decision core, the parse of Incidents, the live reads, the record, the arguments of `run`, the metrics, the log, the leader election, the requests about the record, the source of Incidents, and the loop of `kurita run` that wires them. No release has wired or shipped these modules yet (ADR 0008 was accepted on 2026-12-07) | A module is added to the library |
| `src/decision/mod.rs` | `decide`: one incident, its live observations and the guards to one `Decision`, in the order of ADR 0007 point 1 (live check, change since detection, budget, the row's candidates, `no-safe-action`), every rule as ADR 0008 (accepted) states it; the public re-exports. Its documentation says which rules of 0008 need a clock or a count and belong to the part that reads Incidents | The order of the guards or the dispatch of a detection changes (an ADR first) |
| `src/decision/ids.rs` | The validated identifiers and numbers the core carries: UID, namespace, object and container names, revision, byte size | A new kind of identifier or bound is needed |
| `src/decision/incident.rs` | The typed facts of one kausa incident: detection, owner, sample Pod, Deployment at detection, `regarding`, the missing-data flags. These types are what ADR 0008 point 1 (accepted on 2026-12-07) specifies, not what kausa sends today; the core was not measured (the numbers of [0007](docs/adr/0007-the-decider.md) are the prototype's) | 0008 changes the `Incident` spec |
| `src/decision/live.rs` | The typed live observations (Pod, Deployment, ReplicaSets, the ReplicaSet a `regarding` names, Pods, template comparisons, Job, claim, autoscaler) and the guard inputs (budget used, `managed_by`) | A row reads a new live field |
| `src/decision/outcome.rs` | The closed vocabulary of ADR 0006 §2 as types: `Outcome`, its parameters, `Mode` (proposed only), `Decider` (table only), the preconditions and whether each held, and `Outcome::spends_budget`, the one rule for which records count in the budget's windows (`inspect` and acting ids, 0008 point 8). `delete-evicted-pods` stays in the vocabulary, a candidate for no detection (0008 point 5) | The vocabulary changes (an ADR first) |
| `src/decision/check.rs` | The live check of each detection (ADR 0006 §5 and 0008 points 5 and 6, with E1, C1 and C2), the incident's owner and the sample Pod's controller identified by UID, the change since detection (0008 point 4) and the proposal budget (0006 §9), with their readings | A live check, the owner's identification, the change check or the budget changes |
| `src/decision/rules.rs` | R1 to R6 for `rollout-undo` (ADR 0006 §4, 0007 point 5), each recorded with whether it held. E2 to E4 are never evaluated: no row proposes `delete-evicted-pods` | A precondition changes (an ADR first) |
| `src/decision/rows.rs` | The candidates of each catalogue row in order, as one type per row whose variants are the only outcomes it can give | A row's candidates change (an ADR first) |
| `src/decision/tests.rs`, `src/decision/tests/` | The unit tests: each row, rule and guard holding and failing, the missing-data cases, and the identification of the owner, and the walk of every detection checked against the allowed table in `src/decision/tests/allowed.rs`, transcribed from the ADRs, with its invariants recomputed from the inputs and the change since detection transcribed from 0008 point 4 on its own | Any of the above changes; `src/decision/tests/allowed.rs` only when an ADR changes the catalogue |
| `src/incidents/mod.rs`, `src/incidents/parse.rs`, `src/incidents/vocabulary.rs`, `src/incidents/rate.rs` | The reading of kausa's Incidents (ADR 0008 point 1, accepted): `parse`, one Incident's JSON value to the core's `Incident`, the live reads' `Names` and the record's `Identity` (whose `context` gives the `RecordContext`), or an `Ignored` with a `Reason` of a closed list and the namespace and name only when both are names; the bounds as named constants and the vocabularies as closed tables copied from kausa's ADR 0028 point 2 and kausa's `src/fact.rs`; the names of the counters and the log; `LogRate`, one log line a minute per reason ([Reading incidents](docs/reference/reading-incidents.md)) | kausa's Incident or 0008 point 1 changes (the reference page in the same change) |
| `src/incidents/tests.rs`, `src/incidents/tests/` | The parse by hand for each detection, each rule alone, the name rule, the unknown fields, randomized with an in-tree SplitMix64, with the record's context, the ledger's slot and the live reads' plan, the log rate, and every bound copied from kausa pinned in `src/incidents/tests/pins.rs` | Any of the above changes; the pins only when kausa's 0028 or its fact list changes |
| `src/live_reads/mod.rs` | `LiveClient` and `client`: the client `read` takes, which outside the module only `client` builds, from a `Config`, with kube's retry layer off. `read`: one incident, its names, that client and the extra GitOps marker keys to the core's `Observations` and `managed_by`. The read plan per detection, derived from the core's checks, and the bounds (page size, byte caps, the heap budget of each JSON value `MAX_VALUE_BYTES`, timeout, deadline, walk length) | A row of the core reads a new object, or a bound changes ([Live reads](docs/reference/live-reads.md) in the same change) |
| `src/live_reads/api.rs` | The requests: `get` and paginated `list` on the six resources of ADR 0006 §11 only, in the incident's namespace, with the timeout, the deadline and the byte caps; a list page deserialized item by item; each JSON value built under its heap budget; no body read but a `200`'s | A resource or a verb is added (an ADR first) |
| `src/live_reads/map.rs` | Each object's JSON to the core's typed values, field by field: every string to an enum, a flag, a number or a validated name | The core's live types change |
| `src/live_reads/template.rs` | The comparison of the newest and the previous ReplicaSets' Pod templates, while the list is read; only the typed `TemplateDiff` leaves | The core's `TemplateDiff` changes |
| `src/live_reads/gitops.rs` | `managed_by` (ADR 0006 §6): the markers of the target and its owners, through ReplicaSets, Deployments and Jobs only, with a bounded walk | A marker or the walk changes (an ADR first) |
| `src/live_reads/tests.rs` | The request-level tests against a fake API service (no network but one loopback test of kube's retry layer): the read plan of every detection, checked request by request and against the core with every read made, the permissions of every request, the pagination, the timeouts, the deadline and the failures | Any of the above changes |
| `tests/dependencies.rs` | Reads `Cargo.lock`: TLS through rustls with ring, no OpenSSL and no aws-lc | kube's TLS features change |
| `tests/memory.rs` | The memory bound of the live reads ([Live reads](docs/reference/live-reads.md), Memory): a counting global allocator caps the heap at the stated bound while the reads map the shapes that expand most, at the caps | A cap, the value budget or what the reads keep changes |
| `src/remediation/mod.rs` | The record of a decision (ADR 0008 points 2, 3 and 8, accepted): the public re-exports, the body of the `Proposed` Event's create among them, and the writer's rules ([The Remediation resource](docs/reference/remediation-resource.md)) | A rule of the record changes (0008 first) |
| `src/remediation/context.rs` | `RecordContext`: what the record needs and the `Decision` does not carry (the Incident's name, UID and fingerprint, the namespace, the target, `proposedAt`), each validated; the record's name derived from the Incident's; `Target::object_kind`, the library's one mapping from an `apiVersion` and `kind` to the core's `ObjectKind` | kausa's Incident or 0008 point 2 changes |
| `src/remediation/record.rs` | The mapping, reached only through `Slot::decide`: a decision and its context to the create body, or a closed `Refused`; the CEL rules of the schema as `Rule`, with their texts and `check`, their Rust mirror | The schema or the vocabulary changes (an ADR first) |
| `src/remediation/ledger.rs` | `ListReader`, which walks one list item by item so the loop can read it page by page; `Ledger`: the budget's three counts from that list and kurita's own creates and deletes, the cap, the claimed names, the bounds and memory arithmetic, `reserve`/`Slot`/`Create` (one decision at a time, by borrowing; the slot runs the core's `decide` with its own counts), and the sweep's selection, from a ledger or from a list too long for one | A counting, cap or retention rule changes (0008 first) |
| `src/remediation/event.rs` | `proposed_event`: a record's create body and a time to the body of the `Proposed` core Event's create (0008 point 10), or none for `none`, `needs-human`, an `inspect` whose pair has no fixed command, and a body that is not one `record` returns; the Event's name, the note's bound and the fixed texts as constant tables (`NOTES`, `NOTE_COMMON`, `INSPECT_COMMANDS`, `DETECTION_NAMES`) ([The `Proposed` Event](docs/reference/proposed-event.md)) | A note, a command or a field of the Event changes (the reference page in the same change) |
| `src/remediation/time.rs` | `Time`: UTC `YYYY-MM-DDTHH:MM:SSZ` with `std` only, and the windows in seconds | Never, unless the format changes |
| `src/remediation/tests.rs`, `src/remediation/tests/` | The ledger's cases of 0008 point 8, the schema read from its file and walked, the mapping against a hand-written allowed table in `src/remediation/tests/mapping.rs`, the `Proposed` Event's bodies written by hand, its text tables pinned and compared with the reference page, and randomized checks with an in-tree SplitMix64 | Any of the above changes; the allowed table only when an ADR changes the catalogue |
| `src/cli/mod.rs` | `parse_run`: the arguments of `kurita run` and `POD_NAME` to a `RunConfig` (the Lease, this replica's identity, the namespaces, `remediations.days`, the extra GitOps marker keys, the metrics address), each validated with its bound, or one `UsageError` with a fixed text and the argument cut and escaped by `shown`; the flags and their defaults, each from an ADR point (0008 point 12); `RUN_HELP`, the options in the binary's help. The binary routes `run` here, then to the loop | A flag, a bound or a default changes (an ADR first; [Metrics and logs](docs/reference/metrics-and-logs.md) in the same change) |
| `src/cli/tests.rs` | Every usage error with its exact text, every flag at its bounds, the defaults, hostile arguments (invalid UTF-8, 10,000 bytes, every character that is not ASCII graphic or space escaped) | Any of the above changes |
| `src/metrics/mod.rs` | The registry: the families in their order, each label's closed list, typed `Counter`, `Flag` and `Gauge` whose label values are constants (no value from the cluster can name a series), `Metrics` and its rendering in the Prometheus text format with every series at 0 from the start; `answer` and `respond`, the `/metrics`, `/healthz` and `/readyz` endpoint over one `TcpStream`, within 1,024 bytes and 2 seconds each way. Not `Sync`; the caller bounds concurrent connections | A metric, a label value or the endpoint changes (0008 point 12 first, and [Metrics and logs](docs/reference/metrics-and-logs.md)) |
| `src/metrics/tests.rs`, `tests/golden/metrics.prom` | The golden file of the whole exposition, every series at 0, the order, escaping, each counter and gauge, `respond` for every path and method, and the connection cases over a loopback listener (a line in pieces, a client that never ends the line, an oversized line) | Any of the above changes; the golden file only with the registry |
| `src/log.rs` | `format` and `line`: one JSON object per line, `ts`, `level`, `msg`, then the fields by key, written in one write; a `Field` is a number, a fixed word or a validated namespace or name, and no constructor takes other text; the tests, the forging one among them | The log line's shape or a kind of field changes (0008 point 12 first) |
| `src/leader/mod.rs` | `Election`: `standby`, `hold` (the deadline raced first against the renewals) and `release`; `Term`, whose `holds` is asked before every write; `LeaseApi`, the two calls, and `KubeLease`, built by `from_live` from the live reads' `LiveClient`, each one request within `CALL_TIMEOUT` and `MAX_LEASE_BYTES` that never reads a failure's body; `LeaseError`, closed words, and the fixed `hint` of a `403` and a `404`; the metrics it sets and the lines it logs, each naming the Lease by the flag's value. Never creates, updates, lists, watches or deletes the Lease | A timing, a call, a metric or a line changes ([Leader election](docs/reference/leader-election.md) in the same change) |
| `src/leader/pure.rs` | The pure part: the timings, with `RENEW_DEADLINE + WRITE_BOUND <= LEASE_DURATION` checked when the crate compiles; `observe`, the version and holder of a stored, untrusted Lease, and nothing else of it; when a standby takes the Lease, what a leader does after a conflict, when a term ends; the acquire, renew and release merge-patch bodies. No I/O, no clock | A rule of the election changes (0006 point 10 or kausa's ADR 0019 first) |
| `src/leader/tests.rs`, `src/leader/pure/tests.rs` | kausa's cases ported, hostile Leases, the bodies byte for byte, the drivers on paused time, and both requests against a fake API server, a function behind the Kubernetes client with no socket (method, path, headers, body, every status, the cap, the timeout, hostile text kept out of the log) | Any of the above changes |
| `src/record_requests/mod.rs` | `RecordClient`, the requests about the record (0008 points 3, 7 and 8): the list of Remediations page by page into a `ListReader` (`ListEnd`), a Remediation's create with strict field validation (`CreateAnswer`, for `Create::commit`), its delete with both preconditions (`DeleteResult`, of which only `Deleted` reaches `Ledger::deleted`), and the `Proposed` Event's create (`EventOutcome`). Each one request within `WRITE_BOUND` or `PAGE_TIMEOUT`; a body read only under its cap, a `200` page's, a `201`'s or a `409`'s, whose `reason` alone tells `AlreadyExists` apart; the bounds (`PAGE_LIMIT`, `MAX_LIST_PAGES`, `MAX_STATUS_BYTES`) and `PLURAL`. No state, no metric, no log line | A request, a bound or an answer's meaning changes ([The Remediation resource](docs/reference/remediation-resource.md#the-requests) in the same change; 0008 first for a verb) |
| `src/record_requests/project.rs` | An object reduced where it is parsed to the seven fields the ledger reads, each a string or nothing, the last key winning as in a JSON value | The ledger reads another field |
| `src/record_requests/tests.rs` | The four requests against a fake API server, a function behind the Kubernetes client with no socket: each request byte for byte in both scopes, every status, timeouts, resets, caps, pages fed in order, the page bound, the projection against the ledger, hostile answers kept out of every returned value, and every request checked against 0006 point 11 and 0008 point 7 | Any of the above changes |
| `src/source/mod.rs` | The source of kausa's Incidents (ADR 0008 points 1, 7 and 9, accepted): the bounds as named constants, each with its source and its arithmetic checked when the crate compiles; `Event`, `Ignore`, `State` and `Take`, the closed values the loop gets ([The Incident source](docs/reference/incident-source.md)) | A bound, an event or a state changes (the reference page in the same change) |
| `src/source/client.rs` | `Source`, built from a `LiveClient` only: `next`, the one call of the loop, cancel safe, whose future holds nothing; per stream, the request in flight, its body, the frame being read and the timer, kept in the `Source`; `request`, the list's and the watch's request, the only two it builds. Spawns nothing, counts nothing, logs nothing | A request or how a body is read changes (0008 point 7 first for a verb) |
| `src/source/machine.rs` | The pure state machine of each stream: the phases, the four states, every answer, event, end, failure and deadline, the waits, the restarts and relists; the page and its items read under their caps; the queue of 1,000, one entry per name, and the relist an overflow forces. No I/O; time is passed in | A transition, a wait or the queue changes |
| `src/source/scan.rs` | The byte scanners: watch lines reassembled across frames and a line over the cap skipped to its newline without being kept; a list page cut into its items and its own fields, each under its cap | The framing of a body changes |
| `src/source/tests/` | The pure tests of every transition, the queue and the scanners (a body and a page split at every byte); the scripts against a fake API server on paused time; the same scripts with the future dropped after each poll and in a `select!`; the permissions against 0006 point 11 and 0008 point 7; the constants and the queue's weight | Any of the above changes |
| `src/run/mod.rs` | `run`, the loop of `kurita run` on a `current_thread` runtime, and its bounds as named constants, each with its source (`LIST_RETRY`, `SWEEP_INTERVAL`, `MAX_CONNECTIONS`, `ACCEPT_RETRY`, `STATE_LOG_INTERVAL`, `SHUTDOWN_BOUND`) ([The loop](docs/reference/loop.md)) | A bound changes (the reference page in the same change) |
| `src/run/term.rs` | The planner of one term, through its `Api`, `Incidents` and `Hold` traits: the list until one gives the ledger, the sweeps and their deletes, and per Incident the age, the claim, the slot, the reads, the decision, the create and the Event, each write right after `holds`; the source read beside every wait; `Gate`, the stop and the write in flight it shares with the driver. The only code that counts and logs what a term does. No I/O but through `Api`, no clock but `Api::now` and Tokio's | The order of a term, a metric or a line changes (an ADR first for a rule) |
| `src/run/driver.rs` | The cluster's configuration (in a Pod, the service account's; elsewhere the kubeconfig), the client, the endpoint's listener, the signals, `Cluster`, the `Api` over `RecordClient` and `live_reads::read`, and `Parts::serve`, the one `select!` of the election, the work and at most 8 connections; the shutdown: no write starts, the one in flight ends, the Lease is released. Spawns nothing | A step of the start, the election's use or the shutdown changes |
| `src/run/tests/` | The planner against a scripted `Api` and source on paused time (the order of a term, every outcome, the caps, the claims, the budget, a term lost or stopped at each step, hostile fields); the driver against a fake API server (every request checked against 0006 point 11 and 0008 point 7 and sent once, the standby, the takeover, the loss, the signal during a create, the endpoint's ninth silent connection and a probe under a flood of them, beside the renewals, a log that fails) | Any of the above changes |
| `tests/run.rs` | The binary's `kurita run` as a process against a loopback fake API server, by a kubeconfig: the Lease taken, the SIGTERM, the release and the exit `0` within the bound; a usage error exits `2`, an address in use exits `1` at `bind` and a kubeconfig with `insecure-skip-tls-verify` exits `1` at `configuration`, each with no request | The command line, the start or the shutdown changes |
| `charts/kurita/files/remediation-schema.json` | The Remediation's hand-written structural schema, with its CEL rules; the chart's CustomResourceDefinition includes it as it is | With `src/remediation/record.rs`, and the tests that pin both |
| `charts/kurita/` | The Helm chart, installed only by the kind tests and with no published image: `values.yaml`, `templates/_helpers.tpl` (`kurita.rules`, the one list of rules both scopes render, and `kurita.validate`, every value's check), the RBAC, the Lease and its Role, the CustomResourceDefinition and its reader, the Deployment with the container's arguments ([Helm chart](docs/reference/helm-chart.md)) | A permission (an ADR first), a value or an argument changes, with `tests/chart/render.sh` and the reference page |
| `tests/chart/render.sh` | The chart's check, with helm and jq only and no cluster: the exact objects, rules, arguments and refusals of every render in the matrix, the Never list, and the schema against its file | With the chart; an expected rule only when an ADR changes the permissions |
| `tests/chart.rs`, `tests/chart/args.json` | The arguments `tests/chart/render.sh` renders for each configuration it tests, kept in `args.json`, each parsed by `kurita::cli::parse_run`; the chart's Remediation rule and CustomResourceDefinition pinned to `record_requests::PLURAL` and the group and version of `remediation::API_VERSION`, and its Incident rule to the source's | The chart's arguments, a flag or a bound changes (`render.sh` checks `args.json` against the render), or the group or plural changes |
| `Cargo.toml`, `Cargo.lock` | The crate: its dependencies, each with its reason (the Kubernetes client and what the live reads use of it; `serde_json` also for the record's and the Incident's JSON values and the log line; tokio's `net` and `io-util` for the metrics endpoint, its `macros` for the leader's deadline race and the loop's `select!`, and its `rt` and `signal` for the loop's runtime and its SIGTERM and SIGINT; k8s-openapi's `MicroTime` for the Lease's times), `publish = false`, `unsafe_code = "forbid"`, the release profile | A dependency is added (with its reason in the pull request) |
| `rust-toolchain.toml` | The Rust release, with clippy and rustfmt; the `Dockerfile`'s `rust` image names the same release | Dependabot moves both together |
| `deny.toml` | The dependency policy: licenses, advisories, bans, sources (crates.io only) | A dependency brings a new license or source (with its reason) |
| `clippy.toml` | The methods clippy refuses: the three leaks that would make run-time text `&'static str` | Another way to make such text appears (with its reason) |
| `Dockerfile` | Target `ci`: every check (helm and jq for the chart's), in the order of [Verification (same as CI)](AGENTS.md#verification-same-as-ci); target `build`: the static musl binary, with `musl-gcc` for the C and assembly of the dependencies; target `runtime`: the non-root distroless image | A check, a pinned tool or the image changes |
| `.dockerignore` | The allowlist of what the build context carries, `.git` included for the secret scan, and `charts/` for the chart's checks and the schema the tests read | The build needs a new file |
| `.github/workflows/` | `ci.yml` (the `ci` target and the image, per pull request), `pr-title.yml` (the Conventional Commits title), `scorecard.yml` (OpenSSF Scorecard, once public) | CI changes |
| `.gitea/workflows/ci.yml` | The same `ci` target and the arm64 image on Gitea Actions, for `main` after each sync and weekly | CI changes |
| `LICENSE-MIT`, `LICENSE-APACHE`, `LICENSES/` | The two licenses, and their copies under SPDX names | Never, except to fix a copy |
| `proto/` | A measurement prototype, not the product, in Python: the rules table measured for [0007](docs/adr/0007-the-decider.md), which follows an earlier draft of ADR 0006 (`proto/decider/`), and the evaluator that grades a decider against the cases (`proto/measure/`). Nothing in the build reads it | Only comments and READMEs: the measured table stays as it was measured ([Measurement of the decider](docs/research/2026-11-24-decider-measurement.md)) |
| `tests/cases/` | The 104 labelled cases of that measurement, frozen, and `validate.py`, which checks their form. Nothing in the build reads them | Never: the cases are spent (0007 point 6); a new measurement uses a new set |

## Invariants

A change that breaks one of these is wrong even if every test passes. Changing one needs an
accepted ADR. The design commitments in the [Security policy](SECURITY.md#design-commitments)
join this list as the code that keeps each one lands.

1. **The binary reads only how to reach the API server, and talks only to it and to its own
   endpoint's clients.** With no argument, `-V` or `-h` it reads nothing and connects to nothing.
   `kurita run` reads its arguments and `POD_NAME`, then the cluster's configuration and nothing
   else: in a Pod (`KUBERNETES_SERVICE_HOST` set), `KUBERNETES_SERVICE_HOST`,
   `KUBERNETES_SERVICE_PORT` and the service account's `token`, `ca.crt` and `namespace` under
   `/var/run/secrets/kubernetes.io/serviceaccount/`; elsewhere the kubeconfig that `KUBECONFIG` or
   `~/.kube/config` names, what that kubeconfig points to (its certificate files, its token file,
   an exec plugin) and `HTTPS_PROXY`, which kube-client reads there. Never `Config::infer`, which
   also reads kube's debug overrides, never a Secret, a ConfigMap, `pods/log`, a Node or an Event.
   It connects to the configured API server only, and listens on `--metrics-address`. What it
   reads and writes there is what [0006. Propose from a closed, typed catalog checked again on
   live objects, and leave execution to a later ADR bounded by an admission
   policy](docs/adr/0006-security-model-and-action-catalog.md) point 11 and 0008 point 7 grant;
   no release has shipped it yet (0008 was accepted on 2026-12-07).
2. **No `unsafe` code** (`unsafe_code = "forbid"` in `Cargo.toml`).
3. **Every dependency passes `deny.toml`**, and comes from crates.io, built with `--locked`.
4. **The checks that run no crate code come first** in the `ci` target (secret scan, formatting,
   dependency policy, advisories), then clippy, then the tests: crate code could tamper with any
   tool that runs after it.
5. **The secret scan fails when it has nothing to scan**: the `ci` target needs a readable git
   repository with at least one commit in the build context.
6. **The decision core is pure and closed:** `src/decision/` does no I/O, reads no clock and takes
   no free text, and each row returns only the outcomes its row's type lists. No row returns
   `delete-evicted-pods`, and no release has wired or shipped the core yet (ADR 0008 was accepted
   on 2026-12-07).
7. **The live reads only read, only what 0006 §11 grants, and only in the incident's namespace:**
   `get` and `list` on the six resources of `src/live_reads/api.rs`, never `watch`, never a write.
   Every request has a timeout and a byte cap, every JSON value a heap budget, one incident's
   requests a deadline, a list a number of pages, the GitOps walk a number of reads; the module
   sends each request once, and so does every caller of the client: `read`, `RecordClient::new`
   in `src/record_requests/`, `Source::new` in `src/source/` and `KubeLease::from_live` in
   `src/leader/` take a `LiveClient`, which outside `src/live_reads/` only `live_reads::client`
   builds, with kube's retry layer off, and `kurita run` builds one and passes it to all four. No
   text of the cluster leaves `src/live_reads/`: only the core's typed values.
8. **What the build downloads is pinned:** images by digest, Actions by commit SHA, downloaded
   tools by version and SHA-256, crates by version and checksum in `Cargo.lock`. Only the Debian
   packages of the images, the RustSec advisory database and the crates.io index are fetched
   live.
9. **The record is pure, and only the loop calls it:** `src/remediation/` does no I/O, reads no
   clock (`now` is a parameter) and puts no free text in any value or error; it never makes a
   body that fails a CEL rule of the schema. Only `src/run/` sends what it makes, each write
   right after the term holds, and no release has wired or shipped it yet (ADR 0008 was accepted
   on 2026-12-07).
   The `Proposed` Event is made only from a record's body that parses back and passes the CEL
   mirror, only for an action that spends the budget, with a note of fixed text filled with
   validated values, one line of ASCII within `NOTE_BYTES`, and `inspect` commands that only
   read, every value single-quoted.
10. **The reading of Incidents is pure:** `src/incidents/` does no
    I/O, reads no clock (`now` is a parameter) and puts no free text in any value or error: an
    ignored Incident gives only a reason of a closed list and, when both are names, its namespace
    and name. It reads no label or annotation, of `metadata` only `name`, `namespace`, `uid` and
    `creationTimestamp`, and maps `object` to the core's kind only through `Target::object_kind`.
    No release has wired or shipped it yet (ADR 0008 was accepted on 2026-12-07).
