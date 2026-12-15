# Security policy

As of 2026-11-24 kurita changes nothing. v0.1 is meant only to propose remediations; applying one
comes in a later version, off by default and only for workloads that opt in. Its security will
then rest on what it may change, when, and on what evidence. This page covers supported
versions, how to report a vulnerability, what to expect, the threat model as of today and the
design commitments that every future change must keep.

## Supported versions

No version has been released. Until 1.0, only the latest release will receive security fixes.

## Reporting a vulnerability

Report it privately through GitHub private vulnerability reporting:
<https://github.com/fedeam/kurita/security/advisories/new>. It will be enabled when the repository
goes public; as of 2026-11-24 the repository is private.

Do not open a public issue, pull request or discussion for a vulnerability. Include the version
or commit, a minimal sanitized reproduction (manifests with invented values), what kurita did and
what you expected. If a real secret is involved, rotate it first; do not include it in the report.

## What to expect

kurita has a single maintainer working on it in spare time. The maintainer aims to acknowledge a
report within a week, to keep you informed while it is investigated, and to agree on a disclosure
date with you. There is no bug bounty and no guaranteed time to a fix.

## Threat model

**Status as of 2026-11-28: not released.** With no argument, `-V` or `-h` the binary prints
text and exits, reading nothing. `kurita run` runs the loop ([The loop](docs/reference/loop.md)):
the leader election on one Lease ([Leader election](docs/reference/leader-election.md)), the
list and watch of kausa's Incidents ([The Incident source](docs/reference/incident-source.md)),
their strict parse ([Reading incidents](docs/reference/reading-incidents.md)), the reads of one
incident's objects ([Live reads](docs/reference/live-reads.md)), the record of a decision and the
requests about it ([The Remediation resource](docs/reference/remediation-resource.md)), and the
`Proposed` Event ([The `Proposed` Event](docs/reference/proposed-event.md)). No release has
shipped it yet, though 0008 was accepted on 2026-12-07, and no image is published. The chart in
`charts/kurita` runs it and states the permissions v0.1 would request
([Helm chart](docs/reference/helm-chart.md#permissions)), but it has been installed only by the
end-to-end tests in kind, run by hand, in clusters they create and delete, so no lasting install
runs it; what `kurita run` would expose once installed is below the supply chain. The attack
surface today is the build and the supply chain:

- **Dependencies:** the Kubernetes client `kube` (its `client` feature, which also compiles in
  kube-client's kubeconfig reader with its exec-plugin authentication and tokio's runtime,
  network and signal parts, and its `rustls-tls` and `ring` features, as kausa's: TLS through
  rustls with ring, which verifies the server with the cluster's CA or the platform's roots, and
  a kubeconfig whose cluster sets `insecure-skip-tls-verify` fails the start at `configuration`,
  so the server is always verified; no OpenSSL and no aws-lc, which `tests/dependencies.rs`
  checks in `Cargo.lock`) with
  `k8s-openapi`, `tokio` (kurita asks only for `time`, `net`, `io-util`, `macros`, `rt` and
  `signal`, for the timeouts, the metrics endpoint, the leader election's race against its
  deadline, and the loop's one-thread runtime, its `select!` and its SIGTERM and SIGINT; kube
  already enabled `rt` and `signal`, so `Cargo.lock` did not change), `http`,
  `http-body`, `serde` and `serde_json` (also the record's and the Incident's JSON values), at the
  versions kausa uses; 169 crates besides kurita in `Cargo.lock` (its `[[package]]` entries), the
  test-only ones and the other platforms' included (`cap`, the memory test's heap counter, and
  the Windows and Android crates of the platform verifier among them). `deny.toml` admits crates
  only from crates.io, with permissive licenses (`ISC`, `BSD-3-Clause`, `Unicode-3.0` and
  `CDLA-Permissive-2.0` were added for some of them, each with its reason in the file) and no
  known advisory; `cargo audit` checks the RustSec database. The build downloads them from
  crates.io, checked against the checksums in `Cargo.lock`.
- **Build tools:** the CI image pins its base image by digest and checks cargo-deny, cargo-audit,
  gitleaks, helm and Prometheus (for `promtool`) against SHA-256 checksums (jq comes from
  Debian's signed packages), and the build stage of the image checks cargo-auditable the same
  way; GitHub
  Actions are pinned by commit SHA. The `CI` and `PR title` workflows get a read-only token or
  none; the Scorecard job also gets `security-events: write` and `id-token: write`, to upload its
  results to code scanning and publish them.
- **The release workflow** (`.github/workflows/release.yml`,
  [0009](docs/adr/0009-releases.md)) downloads syft, helm and cosign checked against SHA-256
  checksums. Its build, SBOM and packaging jobs get a read-only token, with no registry login and
  no OIDC token; only its publish job, which runs for a tag pushed on GitHub while the repository
  is public, gets `packages: write`, `id-token: write` and `attestations: write`, and only its
  release job gets `contents: write`. Signatures are cosign keyless, so no signing key or
  repository secret exists. On pull requests it rehearses the release and publishes nothing.
- **Secrets in the repository:** gitleaks scans the full history in CI.

What `kurita run` exposes, once the chart is installed:

- **What it reads from its host:** its arguments and `POD_NAME`; in a Pod,
  `KUBERNETES_SERVICE_HOST`, `KUBERNETES_SERVICE_PORT` and the service account's token, CA
  certificate and namespace under `/var/run/secrets/kubernetes.io/serviceaccount/`; outside a Pod,
  the kubeconfig of `KUBECONFIG` or `~/.kube/config`, the files and exec plugin it names,
  `HTTPS_PROXY` or `https_proxy` (a proxy makes the start fail: kube's proxy features are not
  compiled in), and, with no CA in the kubeconfig, what the platform's verifier reads: on Linux
  `SSL_CERT_FILE`, `SSL_CERT_DIR` and the system's certificate paths. In a Pod none of this
  applies. Never kube's `KUBE_RS_DEBUG_*` overrides, which only `Config::infer` applies and kurita
  does not call.
- **The token:** the service account's token, which kube-client holds in memory and reads again
  from its file as it rotates; it goes only to the configured API server, over TLS for an
  `https` URL. No log line, metric or error text carries it: a start that fails logs one fixed
  word for its step, never the error's text, which can quote a path or a kubeconfig.
- **The endpoint:** `/metrics`, `/healthz` and `/readyz` on `--metrics-address` (default
  `[::]:9090`), plain HTTP with no authentication, as kausa's. It serves counters and gauges whose
  labels come from fixed lists, never a namespace or a name; it reads at most 1,024 bytes of a
  request line within 2 seconds and writes within 2 seconds, at most 8 connections at once. With
  all 8 taken, a new connection is accepted in place of the oldest one that has not sent its
  request line yet, which is closed unanswered; only 8 connections that have all sent theirs
  make the next wait in the listener's backlog, each for at most 2 seconds more. So connections
  that send nothing, however many, cannot keep `/healthz` and `/readyz` from answering and get
  the container restarted by its liveness probe; a client whose own request line is slower than
  8 newer connections can be closed unanswered. A slow client never delays the Lease's renewal,
  which runs in the same `select!` ([Metrics and logs](docs/reference/metrics-and-logs.md)). Who can
  reach the port learns the counts, not the cluster's text; the chart's NetworkPolicy, off by
  default (`networkPolicy.enabled`), limits ingress to that port and egress to the API server
  ([Helm chart](docs/reference/helm-chart.md)).
- **The three writes, only while this replica holds the Lease and each right after
  `Term::holds`:** a Remediation's create in the Incident's namespace, a Remediation's delete with
  the UID and `resourceVersion` preconditions (the retention sweep), and the `Proposed` Event's
  create about the target; besides them only the leader election's patch of its own Lease. Each
  is one request within 10 seconds, sent once. No verb that changes a workload.

The threat model of the controller is decided for v0.1, which only proposes, in [0006. Propose
from a closed, typed catalog checked again on live objects, and leave execution to a later ADR
bounded by an admission policy](docs/adr/0006-security-model-and-action-catalog.md); it applies
from the first code that reads a cluster, the live reads. Execution is not decided.

The permissions of v0.1, in short (the exact rules are in 0006, point 11):

- **Reads,** with `get` or `list`: Pods, Deployments, ReplicaSets, Jobs, PersistentVolumeClaims
  and HorizontalPodAutoscalers, never with `watch`. The chart grants `get` only on Pods, since
  nothing in v0.1 lists them (0006, `Update 2026-11-28`).
  [0008](docs/adr/0008-contract-with-kausa.md), accepted on 2026-12-07, adds `list` and
  `watch` on kausa's incidents, never on a workload.
  The live reads use `get` on all six and `list` on ReplicaSets only, in the incident's
  namespace, each request with a timeout and a byte cap and sent once, and each JSON value built
  under a heap budget (`MAX_VALUE_BYTES`, 8 MiB). Sent once is enforced by the type: `read`,
  `RecordClient::new` for the requests about the record, `Source::new` for the list and the
  watch of the Incidents, and `KubeLease::from_live` for the Lease take a `LiveClient`, which
  outside `src/live_reads/` only `live_reads::client` builds, with kube's retry layer off
  ([Live reads](docs/reference/live-reads.md)); `kurita run` builds one and passes it to all
  four. Every request any test makes them send to a fake API server is checked against these
  permissions, the loop's own test among them.
- **Writes:** core Events (`create`), its own Lease, patched only by the leader election
  ([Leader election](docs/reference/leader-election.md)), and its record, whose rules are
  `0008`'s, accepted on 2026-12-07; the record's schema, the rules of its writer
  ([The Remediation resource](docs/reference/remediation-resource.md)) and the requests about it
  ([the table of the record's requests](docs/reference/remediation-resource.md#the-requests)) are
  what `kurita run` sends, which no release has shipped yet. No verb that changes a
  workload.
- **Never reads:** Secrets, ConfigMaps, `pods/log`, Nodes or Events.

## Design commitments

These are commitments of the design, not properties of code: `kurita run` exists, and no release
has shipped it yet, so nothing installed reads a cluster. They are fixed: they come
from invariants the maintainer approved with the plan that created the repository. For v0.1, which
only proposes, the mechanisms are decided in
[0006](docs/adr/0006-security-model-and-action-catalog.md) and, for the decider and what it
receives, in [0007](docs/adr/0007-the-decider.md), except the record that carries what kurita
proposes (`0008`). That record and the contract between kausa and kurita were accepted on 2026-12-07
in [0008](docs/adr/0008-contract-with-kausa.md), together with kausa's half, kausa's ADR 0028; the
mechanisms of execution are the subject of an
ADR not written as of 2026-11-24; whether a model may receive what kurita derives is left by 0007 to
the change that ships one. Each commitment will be backed by tests, and by end-to-end checks where
it can be, before the release that needs it. A change that weakens one is a security bug.

1. **kausa stays read-only.** kurita's needs never give kausa a permission to change workloads or
   to read Secrets or ConfigMaps; anything that acts lives in kurita.
2. **No execution without opt-in.** kurita applies nothing to a workload that has not opted in,
   and execution comes switched off.
3. **Never execute on objects managed by GitOps** (Argo CD, Flux): there kurita only proposes,
   because the change would be reverted or would fight the source of truth.
4. **A closed list of actions per kind of incident.** A model, if one is used, chooses from that
   list; it never invents an action.
5. **The decider receives only facts.** Only the fields on kausa's allowlist reach whatever
   decides: no logs and no free text of any origin.
6. **The model is optional,** served wherever the user wants; no provider is a dependency.
7. **No free text from kurita reaches kausa's webhook.** A remediation contributes only typed
   fields (action id, result, time, object), and nothing new is sent to a model.
8. **Hygiene:** English, `MIT OR Apache-2.0`, no secrets and no internal names in the repository,
   and commits under the GitHub noreply address.
9. **An Event is not enough to act on, or to report a fix.** Anyone allowed to create Events can
   forge one. Before proposing or executing, kurita checks the failure again on the live objects;
   and what triggers an execution, or goes out through kausa's webhook, travels in a resource
   that only the two controllers can write (RBAC).
   A writer of Events in a namespace can write one that looks like kurita's, with any command in
   it; the Remediation is the source of truth
   ([A notice, not the source of truth][notice]).
10. **The write permission is bounded on the server, not only in code.** If the shape of the
    change an action makes cannot be bounded by an admission policy, that action leaves the
    catalog.

## Secrets

`kurita run` holds one: the service account's token, or what the kubeconfig gives outside a Pod,
in memory only, read by the Kubernetes client and sent only to the API server; it reads no
Secret. Real credentials are never committed: the history is scanned by gitleaks, and fixtures
use invented values (the tests' kubeconfig has no user credentials).

[notice]: docs/reference/proposed-event.md#a-notice-not-the-source-of-truth
