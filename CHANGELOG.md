# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

### Added

- Repository skeleton: a binary that prints its version, the CI checks in the `Dockerfile`, the
  community files and the first decision records. Nothing is released.
- The decider of v0.1, decided in [ADR 0007](docs/adr/0007-the-decider.md): the rules table
  alone, with no model and no action marked for execution, after a measurement against 104
  labelled cases (`tests/cases/`, with the prototype and evaluator in `proto/`).
- The decision core, as a library nothing runs before
  [ADR 0008](docs/adr/0008-contract-with-kausa.md) is accepted: one pure function from a typed
  incident, typed live observations and the guards to one proposed outcome of the closed
  vocabulary of [ADR 0006](docs/adr/0006-security-model-and-action-catalog.md), in the order of
  [ADR 0007](docs/adr/0007-the-decider.md), with every rule as 0008 (proposed) states it.
- ADR 0008 decides its two open items: a record counts in the proposal budget's windows only when
  its action is `inspect` or an acting id (`Outcome::spends_budget`), so a limit's own
  `needs-human` record never extends its window, and `inspect{node}` names the sample Pod, never
  a Node.
- The live reads, as a library nothing runs before ADR 0008 is accepted: for one incident, the
  `get` and `list` requests its row in the decision core uses, with only the permissions of ADR
  0006 point 11, in the incident's namespace, each with a timeout and a byte cap, lists paginated,
  and every value typed before the core sees it; the template comparison of the newest
  ReplicaSets; and `managed_by` from the GitOps markers of the target and its owners
  ([Live reads](docs/reference/live-reads.md)). The repository's first dependencies come with
  them: the Kubernetes client `kube`, at kausa's versions.
- A heap budget for each JSON value the live reads build (`MAX_VALUE_BYTES`, 8 MiB, a `get`'s object
  or one list item), so one incident's reads ask the allocator for at most about 72 MiB whatever the
  cluster sends; `tests/memory.rs` pins the bound with the test-only dependency `cap`, a counting
  allocator.
- `live_reads::client`, the only way outside the module to build the `LiveClient` the live reads
  take: from a `kube::Config`, with kube's retry layer off, so that each request is sent once,
  enforced by the type.
- The record of a decision, as a library nothing runs before
  [ADR 0008](docs/adr/0008-contract-with-kausa.md) is accepted: the Remediation's hand-written
  schema with its CEL rules (`charts/kurita/files/remediation-schema.json`), the mapping from a
  decision to its create body with a Rust mirror of those rules, the budget ledger counted from
  the listed Remediations with the cap of 500, and the sweep's selection
  ([The Remediation resource](docs/reference/remediation-resource.md)). Its JSON values use
  `serde_json`, already a dependency of the live reads; it adds none.
- ADR 0008 point 8 states four rules the record's ledger follows, each with its cost: a complete
  list of more than 2,000 Remediations gives no counts, so kurita decides nothing and deletes at
  most 500 records older than 6 hours a pass, younger than `remediations.days` included; at most
  500 names claimed by others are kept per term; kurita's own create counts at the later of its
  `creationTimestamp` and kurita's clock within the term; and a create whose answer is not known,
  or is a refusal, spends for the term.
- What kurita exposes about itself, as libraries nothing runs before
  [ADR 0008](docs/adr/0008-contract-with-kausa.md) is accepted, decided in its new point 12: the
  arguments of `kurita run` and `POD_NAME`, parsed with their bounds (`src/cli/`); the metrics
  registry with every series at 0 from the start, labels from closed lists only, and a golden file
  of the exposition (`src/metrics/`); the `/metrics`, `/healthz` and `/readyz` endpoint, answered
  by hand over a TCP stream within 1,024 bytes and 2 seconds; and the JSON log line, whose fields
  are numbers, fixed words or validated names (`src/log.rs`)
  ([Metrics and logs](docs/reference/metrics-and-logs.md)). The binary does not change. kurita
  asks tokio for `net` and `io-util`, for the endpoint; no crate is added.
- `clippy.toml`, which refuses `Box::leak`, `String::leak` and `Vec::leak`, the safe ways to turn
  text made at run time into the `&'static str` of a log field's word.
- The leader election of [ADR 0006](docs/adr/0006-security-model-and-action-catalog.md) point 10,
  as a library nothing runs before [ADR 0008](docs/adr/0008-contract-with-kausa.md) is accepted:
  kausa's election on one Lease the chart installs, with `get` and a merge patch under its
  `resourceVersion` only, each call one request with a timeout and a byte cap; kausa's timings as
  constants, `RENEW_DEADLINE + WRITE_BOUND <= LEASE_DURATION` checked at compile time; a standby,
  a leader whose deadline is raced first, the release at shutdown, and the term asked before every
  write; and its metrics and log lines ([Leader election](docs/reference/leader-election.md)). The
  binary does not change. kurita asks tokio for `macros` too; no crate is added.

### Changed

- ADR 0008 point 8 bounds `remediations.days` at 65,535, the most the ledger's count of days holds.
