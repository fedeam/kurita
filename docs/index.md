# kurita — proposes, and later applies, remediations for the incidents kausa detects

kurita is a planned companion to [kausa](https://github.com/fedeam/kausa), the read-only Kubernetes
controller that detects failing workloads: it is meant to take the incidents kausa publishes, check
them again on the live objects, and propose one remediation from a closed list (v0.1), and later
apply two of them, off by default and only for workloads that opt in (v0.2).

Status as of 2026-12-21: **in development; v0.1.0 was released on 2026-12-21 and only
proposes.** The repository holds a binary whose
`kurita run` wires the modules into one loop ([The loop](reference/loop.md)): the leader election
on one Lease, the list of the Remediations, the source of Incidents (a paged list and a watch)
and their parse, the live reads, the decision library, the record and its `Proposed` Event, the
metrics with their endpoint and the log line. With it, a Helm chart that runs it, which CI
checks with no cluster (`helm lint --strict` in each scope and `tests/chart/render.sh`) ([Helm
chart](reference/helm-chart.md)), and end-to-end tests that install the chart in kind with
kausa's Incident resource and hand-made Incidents, run by hand only, not by CI ([Run the
end-to-end tests in kind](how-to/run-the-kind-tests.md)); the CI checks, the
community files and the first ADRs (scope, language and license, English, the name, the
publication checklist, the security model, the
decider). The scope and positioning are decided ([0001](adr/0001-scope-and-positioning.md)), after a
survey of existing remediation tools and decision models, and so are the threat model and the action
catalog of v0.1, which only proposes ([0006](adr/0006-security-model-and-action-catalog.md));
execution has a planned design, not decided. The decider of v0.1 is the rules table alone, and since
it did not meet the bars measured against labelled cases, no action is marked for execution
([0007](adr/0007-the-decider.md)). The contract with kausa was accepted on 2026-12-07
([0008](adr/0008-contract-with-kausa.md)), together with kausa's half, the machine-readable incident
that kurita reads, kausa's ADR 0028, once their bars were measured. Pending: the
execution ADR with the experiments in kind it depends on (K1 to K9 in 0006), not in this round of
work.

## Key facts

- **What it is:** a Rust project, one static binary for linux/amd64 and linux/arm64. The
  `Dockerfile` builds a minimal non-root image of it. A tag publishes the image and the chart,
  signed, through the release workflow ([0009](adr/0009-releases.md)), which rehearses on pull
  requests: v0.1.0 published `ghcr.io/fedeam/kurita` and `oci://ghcr.io/fedeam/charts/kurita` on
  2026-12-21, and its [release notes](https://github.com/fedeam/kurita/releases/tag/v0.1.0) carry
  the commands to install and verify them. A Helm chart in
  `charts/kurita`, checked in CI with no cluster, and installed by the kind tests, run by hand
  ([Helm chart](reference/helm-chart.md)).
- **URL:** none: kurita is meant to run in its users' clusters.
- **Repository:** [`fedeam/kurita`](https://github.com/fedeam/kurita) on GitHub, public from
  2026-12-17. A private copy on the maintainer's Gitea instance runs the arm64 CI.
- **Contributions:** on GitHub, through pull requests, squash-merged, with a Conventional Commits
  title ([Contributing to kurita](../CONTRIBUTING.md)). The maintainer may delegate the merge.
- **Maintainer:** FedeAM (GitHub: `fedeam`).
- **License:** `MIT OR Apache-2.0` ([`LICENSE-MIT`](../LICENSE-MIT),
  [`LICENSE-APACHE`](../LICENSE-APACHE)).
- **CI:** `docker build --target ci .` on two forges. GitHub Actions checks every pull request on
  linux/amd64 and linux/arm64; Gitea Actions (linux/arm64) checks
  `main` after each sync and once a week.
- **Dependency updates:** Dependabot on GitHub, weekly, for Cargo, GitHub Actions, and the `rust`
  image together with `rust-toolchain.toml`. By hand: the six tools pinned by `ARG` in the
  `Dockerfile` (cargo-deny, cargo-audit, gitleaks, helm, Prometheus, for `promtool`, and
  cargo-auditable), the tools the release workflow downloads (syft, helm and cosign) and the
  digest of the distroless image of its `runtime` target.
- **Changelog:** [`CHANGELOG.md`](../CHANGELOG.md), in the Keep a Changelog format.
- **Deploy:** none from this repository.
- **Secrets:** none needed to build or test. CI uses the automatic job token.
- **Language:** everything in the repository is in English.

## How to run it

```sh
cargo run --locked -- --version
cargo run --locked -- --help
helm lint --strict charts/kurita --set rbac.scope=cluster
helm lint --strict charts/kurita --set rbac.scope=namespaced --set 'rbac.namespaces={team-a}'
tests/chart/render.sh
docker build --target ci .
```

`--help` lists the options of `kurita run`, the loop, which needs a cluster and `POD_NAME`. The
chart's two checks need `helm` and `jq`, and no cluster ([Helm
chart](reference/helm-chart.md#checks)). [Run the end-to-end tests in
kind](how-to/run-the-kind-tests.md) installs the chart in a kind cluster and checks what kurita
reads, decides and writes; it needs Docker and kind, and takes minutes. [Run the
measurements](how-to/run-the-measurements.md) measures kurita for 0008's bars in kind, or on
another cluster for the modes that allow it, one measurement a run.
[Install kurita with Helm](how-to/install-with-helm.md) installs the released chart and verifies
the release.
[Set up a development environment and run the checks](how-to/develop.md) has the full list and the
tools; [Command line](reference/command-line.md) lists every argument and exit status.

## Start here

- [Architecture](explanation/architecture.md): what kurita is meant to be and how it would work
  with kausa.
- [ARCHITECTURE.md](../ARCHITECTURE.md): the map of the code and its invariants.
- [Reading incidents](reference/reading-incidents.md): how kurita parses one of kausa's
  Incidents, each field's bound and source, the rules across fields, and why one is ignored.
- [The Incident source](reference/incident-source.md): how kurita lists and watches kausa's
  Incidents, its two requests, their bounds, the states of a stream, the events the loop gets and
  the queue.
- [Live reads](reference/live-reads.md): what kurita reads from the cluster for one
  incident, with which permissions and bounds.
- [The Remediation resource](reference/remediation-resource.md): the record kurita writes for
  every outcome, its schema and CEL rules, how the proposal budget is counted from it, and the
  requests kurita sends about it and its Event.
- [The `Proposed` Event](reference/proposed-event.md): the Event that shows a proposal to a
  person, its fields and their sources, its name, each note, and the fixed `inspect` commands.
- [Metrics and logs](reference/metrics-and-logs.md): what kurita exposes about itself, its
  metrics, their endpoint, the log line and the arguments of `kurita run`.
- [The loop](reference/loop.md): what `kurita run` does, the order of a term, every wait, timeout
  and bound, what is never retried, the shutdown, and which metric each event moves.
- [Leader election](reference/leader-election.md): how the one replica that proposes is
  elected on one Lease, its timings, its two permissions, its metrics and `/readyz`.
- [Helm chart](reference/helm-chart.md): the chart's values, objects and permissions, each rule
  against the request it allows, the memory limit against the stated bounds, what an uninstall
  deletes, and what is not checked yet.
- [Why kurita is a separate project](explanation/why-a-separate-project.md): why remediation does
  not live inside kausa.
- [Security policy](../SECURITY.md): reporting, the threat model today, and the design
  commitments.
- ADRs: [0001. Remediate kausa's incidents in a separate controller that proposes first, from a
  fixed table](adr/0001-scope-and-positioning.md),
  [0002. Write kurita in Rust and license it MIT OR Apache-2.0](adr/0002-rust-and-dual-license.md),
  [0003. Write everything in English](adr/0003-english-only.md),
  [0004. Name the project kurita, without a type prefix](adr/0004-name-without-prefix.md),
  [0005. Make the repository public, and cut the first release, only after a
  checklist](adr/0005-publication-checklist.md),
  [0006. Propose from a closed, typed catalog checked again on live objects, and leave execution to
  a later ADR bounded by an admission policy](adr/0006-security-model-and-action-catalog.md),
  [0007. Decide with the rules table alone in v0.1, keep a model as an optional extension, and
  mark no action for execution](adr/0007-the-decider.md),
  [0008. Read kausa's incidents from an immutable Incident that only kausa writes, and record every
  outcome in an immutable Remediation that only kurita writes, whose create is the
  claim](adr/0008-contract-with-kausa.md) (accepted on 2026-12-07),
  [0009. Release from a tag through one workflow that rehearses on pull requests and publishes only
  from its publish job](adr/0009-releases.md).
- Research: [Remediation landscape](research/2026-11-24-remediation-landscape.md),
  [Remediation landscape, repeated on
  2026-12-17](research/2026-12-17-remediation-landscape.md),
  [Availability of the name kurita](research/2026-11-24-name-availability.md),
  [Measurement of the decider against the labelled
  cases](research/2026-11-24-decider-measurement.md),
  [Measurement of v0.1 in kind and on three Raspberry Pi
  4](research/2026-11-30-v0.1-measurement.md),
  [Measurement of v0.1's decider against the labelled
  cases](research/2026-12-15-v0.1-against-the-cases.md).
- [2026-11-24 — Repository setup](journal/2026-11-24-repository-setup.md): what was set up first
  and what is pending.
- [2026-11-25 — The Incident reader, metrics, election, requests, source, Event and Helm
  chart](journal/2026-11-25-reading-incidents-review.md): what the review of the Incident
  parse found, and what was decided; the arguments of `kurita run`, the metrics, their endpoint,
  the log line, the leader election, the requests about the record, the source of Incidents, the
  `Proposed` Event, and the chart of v0.1 with its render test.
- [2026-11-28 — The loop of `kurita run`](journal/2026-11-28-the-loop.md): the loop that wires
  the modules, what it decided where no ADR speaks, the chart merged into it, and the end-to-end
  tests in kind with what they saw.
- [2026-11-30 — The measurement harness](journal/2026-11-30-measurement-harness.md): the scripts
  that measure kurita for 0008's bars, what ran in kind and what did not.
- [2026-12-15 — v0.1's decider against the labelled
  cases](journal/2026-12-15-v0.1-against-the-cases.md): the run of the shipped decider against
  the 104 cases, B1, B2 and E1, recorded only; and ADR 0009's release workflow, rehearsed.
- [2026-12-17 — The repository goes public](journal/2026-12-17-publication.md): the checklist of
  ADR 0005 before and after the change, the ruleset on `main`, and the first Scorecard result.
- [2026-12-21 — v0.1.0, the first release](journal/2026-12-21-release-v0.1.0.md): the last steps
  of ADR 0005, the tag, and the logged-out verification of the image, the chart and the SBOMs.
