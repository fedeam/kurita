# Security policy

kurita is meant to change a Kubernetes cluster on behalf of its users, so its security will rest on
what it may change, when, and on what evidence. This page covers supported versions, how to report
a vulnerability, what to expect, the threat model as of today and the design commitments that
every future change must keep.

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

**Status as of 2026-11-24: nothing runs yet.** The binary prints its version or a short help and
exits; it reads no file, no environment variable and no cluster, opens no connection and writes
nothing but that text. There is no chart, no image is published and no permission is requested.
The attack surface today is the build and the supply chain:

- **Dependencies:** none. `deny.toml` admits crates only from crates.io, with permissive licenses
  and no known advisory; `cargo audit` checks the RustSec database.
- **Build tools:** the CI image pins its base image by digest and checks cargo-deny, cargo-audit
  and gitleaks against SHA-256 checksums; GitHub Actions are pinned by commit SHA and get
  read-only tokens.
- **Secrets in the repository:** gitleaks scans the full history in CI.

The threat model of the controller will be written with the ADR of its security model and action
catalog, before any code that reads or changes a cluster.

## Design commitments

These are commitments of the design, not properties of code: there is no code yet. Each one will
be backed by tests, and by end-to-end checks where it can be, before the release that needs it. A
change that weakens one is a security bug.

1. **kausa stays read-only.** kurita's needs never give kausa a permission to change workloads or
   to read Secrets or ConfigMaps; anything that acts lives in kurita.
2. **No execution without opt-in.** kurita applies nothing to a workload that has not opted in,
   and execution comes switched off.
3. **Never execute on objects managed by GitOps** (Argo CD, Flux): there kurita only proposes,
   because the change would be reverted or would fight the source of truth.
4. **A closed list of actions per kind of incident.** A model, if one is used, chooses from that
   list; it never invents an action.
5. **The decider receives only facts.** Only the fields on kausa's allowlist reach whatever
   decides: no logs and no free text written by workloads.
6. **The model is optional,** served wherever the user wants; no provider is a dependency.
7. **No free text from kurita reaches kausa's webhook.** A remediation contributes only typed
   fields (action id, result, time, object), and nothing new is sent to a model.
8. **The first deployment to a real cluster is propose-only.** Running kurita for real starts in
   the mode where it proposes and executes nothing.
9. **Hygiene:** English, `MIT OR Apache-2.0`, no secrets and no internal names in the repository,
   and commits under the GitHub noreply address.
10. **An Event is not enough to act on, or to report a fix.** Anyone allowed to create Events can
    forge one. Before proposing or executing, kurita checks the failure again on the live objects;
    and what triggers an execution, or goes out through kausa's webhook, travels in a resource
    that only the two controllers can write (RBAC).
11. **The write permission is bounded on the server, not only in code.** If the shape of the
    change an action makes cannot be bounded by an admission policy, that action leaves the
    catalog.

## Secrets

kurita holds none and needs none today. Real credentials are never committed: the history is
scanned by gitleaks, and fixtures use invented values.
