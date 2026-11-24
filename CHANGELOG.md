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
- The record of a decision, as a library nothing runs before
  [ADR 0008](docs/adr/0008-contract-with-kausa.md) is accepted: the Remediation's hand-written
  schema with its CEL rules (`charts/kurita/files/remediation-schema.json`), the mapping from a
  decision to its create body with a Rust mirror of those rules, the budget ledger counted from
  the listed Remediations with the cap of 500, and the sweep's selection
  ([The Remediation resource](docs/reference/remediation-resource.md)). The first dependency,
  `serde_json`, for its JSON values.
