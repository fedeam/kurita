# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

## [0.1.0] - 2026-12-17

The first release. `kurita run` proposes Remediations for kausa's Incidents and applies nothing;
a signed image for linux/amd64 and linux/arm64, and the Helm chart.

### Added

- The `ci` image pins `promtool`, the release kausa pins, and runs `promtool check metrics` on
  `tests/golden/metrics.prom`.
- Repository skeleton: a binary that printed only its version until `kurita run` (below), the CI
  checks in the `Dockerfile`, the community files and the first decision records.
- The decider of v0.1, decided in [ADR 0007](docs/adr/0007-the-decider.md): the rules table
  alone, with no model and no action marked for execution, after a measurement against 104
  labelled cases (`tests/cases/`, with the prototype and evaluator in `proto/`).
- The decision core, a library that `kurita run` (below) runs: one pure function from a typed
  incident, typed live observations and the guards to one proposed outcome of the closed vocabulary
  of [ADR 0006](docs/adr/0006-security-model-and-action-catalog.md), in the order of [ADR
  0007](docs/adr/0007-the-decider.md), with every rule as 0008 (accepted on 2026-12-07) states it.
- ADR 0008 decides its two open items: a record counts in the proposal budget's windows only when
  its action is `inspect` or an acting id (`Outcome::spends_budget`), so a limit's own
  `needs-human` record never extends its window, and `inspect{node}` names the sample Pod, never
  a Node.
- The live reads, a library that `kurita run` (below) runs: for one incident, the `get` and `list`
  requests its row in the decision core uses, with only the permissions of ADR 0006 point 11, in the
  incident's namespace, each with a timeout and a byte cap, lists paginated, and every value typed
  before the core sees it; the template comparison of the newest ReplicaSets; and `managed_by` from
  the GitOps markers of the target and its owners ([Live reads](docs/reference/live-reads.md)). The
  repository's first dependencies come with them: the Kubernetes client `kube`, at kausa's versions.
- A heap budget for each JSON value the live reads build (`MAX_VALUE_BYTES`, 8 MiB, a `get`'s object
  or one list item), so one incident's reads ask the allocator for at most about 72 MiB whatever the
  cluster sends; `tests/memory.rs` pins the bound with the test-only dependency `cap`, a counting
  allocator.
- `live_reads::client`, the only way outside the module to build the `LiveClient` the live reads
  take: from a `kube::Config`, with kube's retry layer off, so that each request is sent once,
  enforced by the type.
- The record of a decision, a library that `kurita run` (below) runs: the Remediation's hand-written
  schema with its CEL rules (`charts/kurita/files/remediation-schema.json`), the mapping from a
  decision to its create body with a Rust mirror of those rules, the budget ledger counted from the
  listed Remediations with the cap of 500, and the sweep's selection ([The Remediation
  resource](docs/reference/remediation-resource.md)). Its JSON values use `serde_json`, already a
  dependency of the live reads; it adds none.
- ADR 0008 point 8 states four rules the record's ledger follows, each with its cost: a complete
  list of more than 2,000 Remediations gives no counts, so kurita decides nothing and deletes at
  most 500 records older than 6 hours a pass, younger than `remediations.days` included; at most
  500 names claimed by others are kept per term; kurita's own create counts at the later of its
  `creationTimestamp` and kurita's clock within the term; and a create whose answer is not known,
  or is a refusal, spends for the term.
- What kurita exposes about itself, libraries that `kurita run` (below) runs, decided in the new
  point 12 of [ADR 0008](docs/adr/0008-contract-with-kausa.md): the arguments of `kurita run` and
  `POD_NAME`, parsed with their bounds (`src/cli/`); the metrics registry with every series at 0
  from the start, labels from closed lists only, and a golden file of the exposition
  (`src/metrics/`); the `/metrics`, `/healthz` and `/readyz` endpoint, answered by hand over a TCP
  stream within 1,024 bytes and 2 seconds; and the JSON log line, whose fields are numbers, fixed
  words or validated names (`src/log.rs`) ([Metrics and logs](docs/reference/metrics-and-logs.md)).
  kurita asks tokio for `net` and `io-util`, for the endpoint; no crate is added.
- `clippy.toml`, which refuses `Box::leak`, `String::leak` and `Vec::leak`, the safe ways to turn
  text made at run time into the `&'static str` of a log field's word.
- The leader election of [ADR 0006](docs/adr/0006-security-model-and-action-catalog.md) point 10, a
  library that `kurita run` (below) runs: kausa's election on one Lease the chart installs, with
  `get` and a merge patch under its `resourceVersion` only, each call one request with a timeout and
  a byte cap; kausa's timings as constants, `RENEW_DEADLINE + WRITE_BOUND <= LEASE_DURATION` checked
  at compile time; a standby, a leader whose deadline is raced first, the release at shutdown, and
  the term asked before every write; and its metrics and log lines ([Leader
  election](docs/reference/leader-election.md)). kurita asks tokio for `macros` too; no crate is
  added.
- The requests about the record, a library that `kurita run` (below) runs (`src/record_requests/`):
  the list of Remediations in pages of 5 under the live reads' page cap, each item reduced to the
  ledger's fields and handed to its reader, incomplete after the page that takes it past 20,000
  records or past 4,032 pages, and with no request for a listed scope with no namespace; a
  Remediation's create with strict field validation; its delete with the UID and `resourceVersion`
  preconditions; and the `Proposed` Event's create. Each is one request within the leader election's
  write bound or the page timeout, sent once because `RecordClient::new` takes the live reads'
  `LiveClient`, reads a body only under a cap, and returns a closed value; a `409` is
  `AlreadyExists` only when its Status's `reason` says so ([The Remediation
  resource](docs/reference/remediation-resource.md#the-requests)). No crate is added.
- The reading of kausa's Incidents, a library that `kurita run` (below) runs: a strict parse of one
  Incident into the decision core's incident, the names the live reads need and the record's
  context, or a reason from a closed list to ignore it, with every bound and vocabulary of kausa's
  ADR 0028 copied and pinned, the name rule, the rules across fields and the count of unknown
  fields; and the rate of one log line a minute per reason ([Reading
  incidents](docs/reference/reading-incidents.md)). It adds no dependency.
- ADR 0008 point 1 states the exact form of the Incident's times, that `deployment` is present
  exactly for `D014` with its bounds, and that a `firstSeen` at or after 2286-11-20T17:46:40Z
  gives no name.
- After a review of the Incident reader: `missing` is required, as in kausa's implementation of its
  ADR 0028, not merged yet, and an Incident without it is ignored with `schema`. ADR 0008 point 1
  says why `metadata.uid` and `metadata.creationTimestamp` are required, that kausa creates no
  `D014` Incident without the generation and that kausa's refusals have three reasons; points 4 and
  11 agree that `deployment` is present exactly for `D014`.
- The source of kausa's Incidents, a library that `kurita run` (below) runs (`src/source/`): `list`
  and `watch` of `incidents` only, one stream across the cluster or one per listed namespace; the
  list in pages of 10 read item by item, at most 500 pages a list, then a watch with bookmarks from
  its `resourceVersion`, renewed at its timeout or 330 s after its request and restarted from the
  last one after a failure; every line or item under a cap of 4 MiB and 64 levels of nesting, a
  larger or deeper one reported as `too-large` and the list or the watch going on; `404` and `403`
  retried after 60 s and not counted as relists, `410` relisted; each Incident through the parse
  into a queue of 1,000, one entry per name, after whose overflow every stream lists again from its
  first page, once the queue is empty or within 300 s, at most once a minute; and one cancel-safe
  `Source::next` that hands the loop closed events and spawns nothing ([The Incident
  source](docs/reference/incident-source.md)). It counts nothing and logs nothing. No crate is
  added.
- `kurita_incidents_ignored_total` gets the parse's six reasons and the source's `too-large`.
- The `Proposed` Event, a library that `kurita run` (below) runs: from a Remediation's create body,
  the body of one core `v1` Event about the target, only for a proposal (`inspect` or an acting id),
  with a name derived from the record's, a fixed note per action within 1024 bytes and, for
  `inspect`, a fixed read-only command with every value single-quoted ([The `Proposed`
  Event](docs/reference/proposed-event.md)). It adds no dependency.
- ADR 0008 point 10 says the Event is a core `v1` Event whose `involvedObject` is the target, and
  that `none` and `needs-human` get none, with the cost: a person who watches only Events does not
  see a `needs-human`.
- `kurita run`, the loop that wires the modules (`src/run/`)
  ([ADR 0008](docs/adr/0008-contract-with-kausa.md) was accepted on 2026-12-07): in one task of its
  own on a `current_thread` runtime, it handles SIGTERM and SIGINT, reads the in-cluster
  configuration or a kubeconfig, builds one client, serves `/metrics`, `/healthz` and `/readyz`, and
  runs the election; each term lists the Remediations into the ledger, sweeps it every 10 minutes,
  starts the Incident source and decides each Incident in order (age, claim, cap, reads, core,
  create, then the `Proposed` Event once the create answered `Created`), asking the term before
  every write, so a shutdown or a lost term between the two writes leaves the record with no Event.
  At a signal no Incident is taken and no write starts, a write already sent ends within 10 s, and
  the Lease is released within 2 s, all within 12 s. Every wait and bound is in [The
  loop](docs/reference/loop.md), the arguments and exit statuses in [Command
  line](docs/reference/command-line.md). `KubeLease::from_live` builds the election's client from
  the live reads' `LiveClient`, so the Lease's calls too are sent once. `tests/run.rs` runs the
  binary against a fake API server on a loopback port; the term and the driver are tested against
  scripted answers. Two driver tests, one across namespaces and one with `--namespace`, check every
  request of a 40 s run against the chart's rules in `tests/chart/rules.json`, by API group,
  resource and verb; `tests/chart/render.sh` compares the chart with the same file.
- The Helm chart of v0.1 in `charts/kurita`, which runs `kurita run`, is installed only by the kind
  tests and has no published image: the Remediation CustomResourceDefinition with its schema file
  and its reader ClusterRole aggregated to `view`, the Lease and its Role, the permissions of ADR
  0006 point 11 and ADR 0008 point 7 in a required `rbac.scope` (`cluster` or `namespaced`), the
  Deployment, a metrics Service, a PodDisruptionBudget with two replicas and an optional
  NetworkPolicy, with every value checked when it renders
  ([Helm chart](docs/reference/helm-chart.md)). On Pods it grants `get` only, less than ADR 0006
  point 11, since nothing in v0.1 lists them; `tests/chart/render.sh` fails on `list` or `watch`
  on Pods. The Pod sets `enableServiceLinks: false`: kurita reads no Service's variables.
  `tests/chart/render.sh` checks the render, and the `ci` target installs helm and jq and runs
  `helm lint --strict` in both scopes and that script. `tests/chart.rs` parses the arguments the
  chart renders, kept in `tests/chart/args.json`, with `kurita run`'s parser, and pins the chart's
  Remediation and Incident rules and its CustomResourceDefinition to the binary's group and plural.
  Its memory limit, `256Mi`, is a placeholder: the worst case the docs state fits it with
  `rbac.scope=cluster`, and may not fit it with 32 listed namespaces (no measurement yet).
- End-to-end tests in kind, run by hand (`tests/e2e/run.sh`,
  [Run the end-to-end tests in kind](docs/how-to/run-the-kind-tests.md)): kurita's image built
  from the checkout and its chart installed in a kind cluster the script creates and deletes,
  once per `rbac.scope`, with a copy of kausa's Incident CustomResourceDefinition
  (`tests/e2e/incident-crd.yaml`, never edited) and hand-made Incidents. They check the chart's
  permissions with `kubectl auth can-i`, the reader ClusterRole, a proposal end to end with its
  `Proposed` Event, the GitOps marker, a forged Event, hostile strings, a ResourceQuota, the
  answers of kurita's writes, the seven `inspect` commands, the metrics endpoint against a client
  that never reads, the Lease's handover, the largest Remediation and two release names, and
  print what each saw. The `e2e` workflow runs them in both scopes, started by hand only.
- Measurement scripts, test tooling run by hand (`tests/bench/`, [Run the
  measurements](docs/how-to/run-the-measurements.md)): `measure-crd.sh` for bars 6 and 7 of
  [0008](docs/adr/0008-contract-with-kausa.md), and `measure.sh` with one mode for each of bars
  4, 8 and 9 and for the open items (a relist of Incidents of about 1.5 MiB, the handover with
  a paused holder, 2,501 Remediations, 5,000 ReplicaSets, the decision latency), in a kind
  cluster of their own or, for some modes, a context named with `--not-kind`. Every mode has run in
  kind, none on k3s: bars 8 and 9 pass there, bar 4 on kurita's side, and the 2,501 records take
  the 2 passes 0008 expects ([Measurement of v0.1 in
  kind](docs/research/2026-11-30-v0.1-measurement.md)).
- End-to-end tests with kausa, test tooling run by hand (`tests/e2e/with-kausa.sh`, [Run the
  end-to-end tests in kind](docs/how-to/run-the-kind-tests.md#with-kausa)): kausa installed from
  its chart and image, given by path and name, with its Incidents, the report of remediations and
  its own webhook receiver, then kurita as `run.sh` installs it. They fail if the Incident schema
  of kausa's chart differs from `tests/e2e/incident-crd.yaml`, and check who can write and read
  what, a crash loop from kausa's Incident to its `remediation` message, the same failure again,
  and a Remediation written by hand. A `bar10` mode for bar 10 of
  [0008](docs/adr/0008-contract-with-kausa.md). The checks passed in kind in both scopes against
  kausa at `62cfcce`, and `bar10` with its defaults passed in kind in 7,573 s; its checks read
  each phase's count before kausa's hourly sweep can run.
- The end-to-end tests with kausa run against kausa's release v0.7.0 (`fef1e3a`), whose Incident
  schema is the same as at `62cfcce`; `tests/e2e/incident-crd.yaml` is its render, with only the
  version labels changed. They turn on `incidents.reportEnd` and check kausa's end report of its
  [ADR 0029](https://github.com/fedeam/kausa/blob/v0.7.0/docs/adr/0029-incident-end-report.md):
  a Deployment held in `ErrImageNeverPull` (`D002`), kurita's `set-image-pull-policy` proposal,
  the policy changed by hand and an `outcome` message with the record's action and the result
  `observed`, then the image fixed and a `closed` message on the `state` basis with the record's
  action and time. kausa's times are compared with the API server's record of each change, and a
  step of the cluster's clock fails the run by name. Both scopes passed in kind.
- `tests/cases.rs` runs the shipped decider against the 104 labelled cases and grades it as
  `proto/measure/evaluate.py` grades the prototype, in four runs that read the values at
  detection no case carries, with their counts pinned and no bar asserted: [Measurement of
  v0.1's decider against the labelled cases](docs/research/2026-12-15-v0.1-against-the-cases.md).
  In the run that proposes less, B1 is not met, B2 is, and E1, recorded only, is 0 of 17.
- The release workflow (`.github/workflows/release.yml`, ADR 0009): a `vX.Y.Z` tag publishes a
  signed multi-architecture image, the chart as a signed OCI artifact and an attested SBOM per
  architecture; pull requests rehearse it without publishing.
- The repository is public (ADR 0005). CI and the release build on linux/arm64 as well, and a
  ruleset on `main` requires the five checks.

### Changed

- The minimum Kubernetes is now 1.33, with `kube` 5.3.0 and `k8s-openapi` 0.29.0 (`v1_33`).
- `kube` gets its `rustls-tls` and `ring` features, as kausa's, so a client can reach an API
  server over HTTPS: rustls with ring, no OpenSSL and no aws-lc (`tests/dependencies.rs` checks
  `Cargo.lock`). 38 crates enter the lock; `deny.toml` allows `ISC` and `CDLA-Permissive-2.0`
  for them, the same entries as kausa's.
- tokio gets its `rt` and `signal` features, for the loop's runtime on the current thread and its
  SIGTERM and SIGINT; `Cargo.lock` does not change.
- `kurita run` is no longer a usage error, and the help no longer says that nothing is proposed.
- ADR 0008 point 8 says how often a pass lists (60 s after a pass with no counts ends its deletes;
  once a term otherwise, with a sweep every 10 minutes) and that the loop bounds no list by time
  but drops one still going when the term ends; point 9 says that without the Incident resource
  kurita creates nothing and still lists and sweeps its Remediations; "Not verified" says the
  loop's tests check the pace of the passes against scripted answers only.
- ADR 0008 point 8 bounds `remediations.days` at 65,535, the most the ledger's count of days holds.
- ADR 0008 says that `AlreadyExists` is a `409` whose `reason` is `AlreadyExists` (any other `409`
  is an answer not known), that only a delete answered `200` or `202` counts as kurita's own, and
  that a list of more than 20,000 Remediations is incomplete, with its cost: one list's time
  (4,032 pages of 10 s, about 11.2 hours), and a silence held by young records at the head of the
  list's order, since the sweep by age sees only the records read. It names as not verified that a
  delete answered `200` can leave a record with a finalizer, and that a page of five passes the
  page's cap, which rests on the datastore's limit on one object.
- ADR 0008 point 1 says how kurita reads the Incidents (a paged list of at most 500 pages, a
  watch of at most 330 s, a queue of 1,000 whose dropped Incidents every stream's next list reads
  again, within 300 s) and that a line or item over 4 MiB, over the heap budget of one JSON value
  or nested past 64 levels is `too-large`; point 12 names the reasons the parse and the source
  add; "Not verified" gives the computed memory of kurita's list and watch in place of "no
  figure", and names `limit` and `continue` on a custom resource and a deeply nested Incident.
- ADR 0008 was accepted on 2026-12-07, together with kausa's ADR 0028, the other half of the
  contract, with its bars measured as its closing Update records: bar 1 as amended, bars 2 and 3 on
  kausa's unit tests, bar 6 observational. Condition 1 is amended to kausa's wording: kausa's idle
  anonymous memory within the spread of its previous release, the growth of its resident code
  recorded, not bounded, and the `can-i` matrix unchanged from kausa's after its ADR 0027. Bar 4
  counts 500 Incident creates and 524 refusals, as the table of 500 lets kausa make.
- The image's binary embeds its crate list (cargo-auditable).

### Security

- The endpoint of `kurita run` no longer lets connections that send nothing starve its probes:
  with its 8 slots taken, a new connection takes the slot of the oldest one that has not sent its
  request line, which is closed. Before, the next connections waited in the listener's backlog
  until a slot was free, up to 2 seconds for each silent connection ahead, so a Pod that reached
  port 9090 and kept opening silent connections made the liveness probe fail and the kubelet
  restart the container, the leader included
  ([The loop](docs/reference/loop.md#the-endpoint)).
- `kube` 4.2.1, for RUSTSEC-2026-0600: with a cluster CA configured, the `openssl-tls` connector
  of `kube-client` 4.2.0 also trusted OpenSSL's default CA store. kurita builds `kube` without
  `openssl-tls`, so it never had that connector; the only source change between the two releases
  is in it.
- `serde_json` 1.0.157, for RUSTSEC-2026-0649 and RUSTSEC-2026-0650: a `RawValue` deserialized
  from a `Map` skipped validation, and a crafted `"$serde_json::private::RawValue"` key let a
  `Value` bypass the nesting limit of 128. Both go through `RawValue`; kurita builds `serde_json`
  without its `raw_value` feature. `pin-project-lite` 0.2.19, because 0.2.17 was yanked.

[0.1.0]: https://github.com/fedeam/kurita/releases/tag/v0.1.0
