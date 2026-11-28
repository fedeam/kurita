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

**Status as of 2026-11-25: nothing runs yet.** The binary prints its version or a short help and
exits; it reads no file, no environment variable and no cluster, opens no connection and writes
nothing but that text. The library holds the strict parse of one of kausa's Incidents
([Reading incidents](docs/reference/reading-incidents.md)), the source that lists and watches
them ([The Incident source](docs/reference/incident-source.md)), the code that reads one
incident's objects from a cluster ([Live reads](docs/reference/live-reads.md)), the record of a
decision and the requests about it ([The Remediation
resource](docs/reference/remediation-resource.md)), the body of the `Proposed` Event ([The
`Proposed` Event](docs/reference/proposed-event.md)) and the leader election on one Lease
([Leader election](docs/reference/leader-election.md)), but the binary calls none of them. There
is no chart, no image is published and no permission is requested. The attack surface today is
the build and the supply chain:

- **Dependencies:** the Kubernetes client `kube` (its `client` feature, which also compiles in
  kube-client's kubeconfig reader with its exec-plugin authentication and tokio's runtime,
  network and signal parts, and its `rustls-tls` and `ring` features, as kausa's: TLS through
  rustls with ring, which verifies the server with the cluster's CA or the platform's roots; no
  OpenSSL and no aws-lc, which `tests/dependencies.rs` checks in `Cargo.lock`) with
  `k8s-openapi`, `tokio` (kurita asks only for `time`, `net`, `io-util` and `macros`, for the
  timeouts, the metrics endpoint and the leader election's race against its deadline), `http`,
  `http-body`, `serde` and `serde_json` (also the record's and the Incident's JSON values), at the
  versions kausa uses; 169 crates besides kurita in `Cargo.lock` (its `[[package]]` entries), the
  test-only ones and the other platforms' included (`cap`, the memory test's heap counter, and
  the Windows and Android crates of the platform verifier among them). `deny.toml` admits crates
  only from crates.io, with permissive licenses (`ISC`, `BSD-3-Clause`, `Unicode-3.0` and
  `CDLA-Permissive-2.0` were added for some of them, each with its reason in the file) and no
  known advisory; `cargo audit` checks the RustSec database. The build downloads them from
  crates.io, checked against the checksums in `Cargo.lock`.
- **Build tools:** the CI image pins its base image by digest and checks cargo-deny, cargo-audit
  and gitleaks against SHA-256 checksums; GitHub Actions are pinned by commit SHA. The `CI` and
  `PR title` workflows get a read-only token or none; the Scorecard job also gets
  `security-events: write` and `id-token: write`, to upload its results to code scanning and
  publish them.
- **Secrets in the repository:** gitleaks scans the full history in CI.

The threat model of the controller is decided for v0.1, which only proposes, in [0006. Propose
from a closed, typed catalog checked again on live objects, and leave execution to a later ADR
bounded by an admission policy](docs/adr/0006-security-model-and-action-catalog.md); it applies
from the first code that reads a cluster, the live reads. Execution is not decided.

The permissions of v0.1, in short (the exact rules are in 0006, point 11):

- **Reads,** with `get` or `list`: Pods, Deployments, ReplicaSets, Jobs, PersistentVolumeClaims
  and HorizontalPodAutoscalers, never with `watch`. [0008](docs/adr/0008-contract-with-kausa.md),
  proposed and not accepted, adds `list` and `watch` on kausa's incidents, never on a workload.
  The live reads use `get` on all six and `list` on ReplicaSets only, in the incident's
  namespace, each request with a timeout and a byte cap and sent once, and each JSON value built
  under a heap budget (`MAX_VALUE_BYTES`, 8 MiB). Sent once is enforced by the type: `read`,
  `RecordClient::new` for the requests about the record, and `Source::new` for the list and the
  watch of the Incidents take a `LiveClient`, which outside `src/live_reads/` only
  `live_reads::client` builds, with kube's retry layer off
  ([Live reads](docs/reference/live-reads.md)). Every request any test makes them send to a fake
  API server is checked against these permissions.
- **Writes:** core Events (`create`), its own Lease, patched only by the leader election
  ([Leader election](docs/reference/leader-election.md)), and its record, whose rules wait for
  `0008`, proposed and not accepted; the record's schema and the rules of its writer are written as
  code that nothing runs ([The Remediation resource](docs/reference/remediation-resource.md)), and
  so are the requests about it ([the table of the record's
  requests](docs/reference/remediation-resource.md#the-requests)). No verb that changes a workload.
- **Never reads:** Secrets, ConfigMaps, `pods/log`, Nodes or Events.

## Design commitments

These are commitments of the design, not properties of code: a decision library, the parse of
kausa's Incidents and the live reads that feed it, and the library of its record exist, which the
binary does not call, so nothing running reads a cluster. They are fixed: they come from
invariants the maintainer approved with
the plan that created the repository. For v0.1, which only proposes, the mechanisms are decided in
[0006](docs/adr/0006-security-model-and-action-catalog.md) and, for the decider and what it
receives, in [0007](docs/adr/0007-the-decider.md), except the record that carries what kurita
proposes (`0008`). That record and the contract between kausa and kurita are proposed, not
accepted, in [0008](docs/adr/0008-contract-with-kausa.md), with kausa's half being written at the
same time as kausa's ADR 0028, the number kausa will give it; the mechanisms
of execution are the subject of an ADR not written as of 2026-11-24; whether a model may receive
what kurita derives is left by 0007 to the change that ships one.
Each commitment will be backed by tests, and by end-to-end checks where it can be, before the
release that needs it. A change that weakens one is a security bug.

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

kurita holds none and needs none today. Real credentials are never committed: the history is
scanned by gitleaks, and fixtures use invented values.

[notice]: docs/reference/proposed-event.md#a-notice-not-the-source-of-truth
