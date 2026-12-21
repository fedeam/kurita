# Remediation landscape, repeated on 2026-12-17

Who remediates Kubernetes incidents and which open "typed decision" models exist, surveyed again on
2026-12-17 with the questions and method of
[Remediation landscape](2026-11-24-remediation-landscape.md) (2026-11-24), as step 16 of
[0005. Make the repository public, and cut the first release, only after a
checklist](../adr/0005-publication-checklist.md) requires, because the positioning in
[0001. Remediate kausa's incidents in a separate controller that proposes first, from a fixed
table](../adr/0001-scope-and-positioning.md) rests on it.
Every datum below was read on 2026-12-17 unless the text says it was not re-read.

This page states facts and flags gaps. It does not recommend a design, and it does not change
0001; what the README says about the result is decided outside this note.

## Changes since 2026-11-24

- **Two projects found that come close to kurita's narrow combination**, both missed by the
  2026-11-24 survey although both existed then:
  - [`petasus-ai/nvsentinel-capi-remediator`](https://github.com/petasus-ai/nvsentinel-capi-remediator)
    (Apache-2.0, created 2026-09-02, v0.3.1 on 2026-12-08, 0 stars) reads another tool's
    records (NVSentinel's `ExternalRemediationRequest` objects or node conditions) and decides
    with a table, shipped with defaults, from NVSentinel's closed set of recommended actions to a
    closed list of decisions (Replace, Restart, Report). It acts on GPU nodes through Cluster API
    `Machine`s, not on workloads. Details under
    [Projects close to kurita's combination](#projects-close-to-kuritas-combination).
  - [`silasfrancis/kube-resolve`](https://github.com/silasfrancis/kube-resolve) (KubeResolve,
    MIT, created 2026-10-20, v1.0.0 on 2026-12-03, 0 stars) decides with a shipped policy file
    that maps eight cause categories to three actions (restart, scale, rollback) or none. Its
    input is Alertmanager alerts from alert rules it ships, and the cause category comes from its
    own rule-based diagnosis over pods, events, logs and metrics, with an optional model as
    advisor. It executes, with restart automatic by default.
- **Robusta 0.56.0** (2026-11-30): "The runner is read-only by default"; actions that change the
  cluster must be enabled explicitly, and several legacy actions were removed. Two high-severity
  repository advisories were published on 2026-12-10 (GHSA-ppw9-wfjq-76g4, fixed in 0.55.0;
  GHSA-69rv-pvw8-m2q8, fixed in 0.56.0). The default playbooks in the chart's `values.yaml` run
  only enrichers and investigators, no mutating action.
- **HolmesGPT:** CVE-2026-63473 is now verified against a primary source: repository advisory
  GHSA-6m4w-cmhp-f95f, critical, published 2026-07-26. Releases 0.48.0 (2026-11-26) and 0.49.0
  (2026-11-30); 0.49.0 makes the HTTP API require an API key by default in Helm installs.
- **The k8sgpt operator's remediation** was read this time (it was a gap on 2026-11-24): alpha,
  the model proposes one container image replacement, a policy gate admits single-path patches,
  and there is no approval or proposal-only mode. The document dates from 2026-08-13, so this is a
  closed gap, not a change in the project.
- **Datadog Bits AI:** a primary documentation page was read: one-click actions under a
  guardrail, autonomous remediation in Preview; how the action is chosen is not stated.
- **Other releases:** kagent v1.0.2 (2026-12-11) and v1.1.0 pre-releases, with its approval fix
  pull request #3655 merged on 2026-12-08; Argo Rollouts v1.11.0 (2026-12-09). Kubernaut,
  k8sgpt, Kyverno, Descheduler and StackStorm have no new release.
- **Ollama** v0.40.18 to v0.40.23 (2026-11-24 to 2026-12-14). v0.40.23 adds three decision
  models: `nemotron-3.5-decision` (8B, NVIDIA), `clef-2` (built on Qwen4-35B-A3B, Cloudflare)
  and `d3.1-nano` (2.2B, Semantic Router Labs).

## Question

1. Who remediates Kubernetes incidents today, and how: what they do, how they decide, which
   safeguards they ship, how mature they are? In particular, is there a project whose input is
   another tool's deterministic incident record and whose decider is a shipped table from
   incident kinds to a closed list of actions?
2. Which open "typed decision" models (a model that picks among given options in one forward pass
   and returns a probability per option) exist, and which can be measured on a Mac with Ollama?

## Method

- GitHub data (license, stars, last push, releases, repository security advisories, commits,
  READMEs, repository docs) through `gh api` on 2026-12-17. A 404 is reported as a 404.
- New projects: `gh search repos` for repositories created on or after 2026-11-24 with the
  queries "kubernetes remediation", "kubernetes auto-remediation", "kubernetes self-healing",
  "k8s remediation", "kubernetes incident remediation", "remediation operator kubernetes",
  "kubernetes autoremediation", "alertmanager remediation", "kubernetes runbook automation",
  "kubernetes remediation controller" and "kausa"; repositories updated since 2026-11-24 under
  the topics `auto-remediation`, `self-healing` with `kubernetes`, `remediation` with
  `kubernetes`, `kubernetes-remediation` and `aiops` with `kubernetes`; a code search for kausa's
  API group outside kausa's own repositories (no hit); one web search. Search hits were filtered
  by description; only the projects named below had their README read.
- Vendor documentation and press pages, read on 2026-12-17. A datum that comes only from a
  project's own README, docs or site is marked **[vendor]**; one a third party confirms is
  marked **[3rd]**.
- Ollama release notes (GitHub releases API) for decision-model support.
- Nothing was run: no model was downloaded or executed, no cluster touched, no project
  installed. Every behaviour below is what its authors wrote.
- External content was treated as data. No instruction-like item was acted on. Two items seen
  in it are not repeated here: a chat-workspace member ID in KubeResolve's sample policy, and a
  customer cluster name in a Kubescape pull request.
- No user or project data was sent to any external service; only public searches and reads.
- Stars and `pushed_at` are a snapshot on 2026-12-17 and change daily.

Known limitations: the search is by keywords and topics, so a project that uses neither is missed;
the two close projects above were found by topic and by web search, not by the 2026-11-24
queries. Kubernaut's documentation site was read through its `latest/` path, which labels itself
"an older version" and shows v1.5. The Kyverno documentation was not re-read.

## Who remediates in Kubernetes

### Comparison table

| Project | License | Proposes / executes | Decides how | Main safeguards | Maturity (2026-12-17) |
|---|---|---|---|---|---|
| Kubernaut | Apache-2.0 | Proposes and executes | LLM picks a workflow from a catalog | Rego approval policy (none shipped), confidence threshold 0.8, `dryRun` (default `false`), approval expiry 15 min | v1.5.7 (2026-08-16); tags to v1.6.0-rc30; 38 stars |
| k8sgpt operator | Apache-2.0 | Executes (alpha, off unless enabled) | LLM proposes one image replacement | Resource allowlist, single-path policy gate, server dry-run, no approval mode | operator v0.2.29 (2026-08-13); k8sgpt v0.4.41 (2026-10-21) |
| Robusta | MIT | Runs playbook actions | Playbooks (trigger → action) plus HolmesGPT | Runner read-only by default since 0.56.0; mutating RBAC opt-in | 0.56.0 (2026-11-30) |
| HolmesGPT | Apache-2.0 | Investigates; mutations via approved `kubectl` | LLM agent loop with toolsets | Human approval for mutating calls, API key by default since 0.49.0 | 0.49.0 (2026-11-30); operator mode alpha |
| kagent | Apache-2.0 | Executes tools the user wires in | LLM agents (CRD-defined) | Human-in-the-loop approval of tool calls | v1.0.2 (2026-12-11); v1.1.0-beta2 (2026-12-14) |
| Datadog Bits AI | Proprietary SaaS | Proposes; executes under a guardrail | Not stated | Guardrails per action and resource; autonomous mode in Preview | Not verified beyond docs |
| Komodor | Proprietary SaaS | Executes ("self-healing") | Not described | "Human-in-the-loop option", "guardrails" (press) | Announced Nov 2025 (press) |
| Kyverno | Apache-2.0 | Executes (policy engine) | Declarative rules | `mutateExisting` scoped by policy | v1.20.0 (2026-11-12) |
| Descheduler | Apache-2.0 | Executes (evicts pods) | Fixed strategies | Policy config | chart 0.37.0 (2026-10-04) |
| StackStorm | Apache-2.0 | Executes | Rules and workflows | Rules authored by operators | v3.9.0 (2026-01-12) |
| Argo Rollouts | Apache-2.0 | Executes rollback/abort | Metric analysis | Analysis templates | v1.11.0 (2026-12-09) |
| nvsentinel-capi-remediator | Apache-2.0 | Executes (dry-run by default) | Shipped table: NVSentinel's recommended action → Replace / Restart / Report | Dry-run default, control-plane Machines never, opt-out annotation | v0.3.1 (2026-12-08); 0 stars |
| KubeResolve | MIT | Executes; scale and rollback need approval | Shipped policy: cause category → action | Allowlist of workloads, cooldowns, attempt limits, kill switch, dry-run (off in the sample) | v1.0.0 (2026-12-03); 0 stars |

Sources: GitHub repository, release and advisory API calls, one set per project
([Sources](#sources), S1 and S2).

### Kubernaut

`github.com/jordigilh/kubernaut`: Apache-2.0, 38 stars (37 on 2026-11-24), last push 2026-12-17.
The latest release is still v1.5.7 (2026-08-16); the newest tags are `v1.6.0-rc26` to
`v1.6.0-rc30`. The commits since 2026-11-24 are audit, console, test and dependency work; none of
their subject lines names a change to how a workflow is chosen. No repository security advisory
is published. `kubernaut-ai/kubernaut` still returns 404.

The trust-ladder page (v1.4 docs) was re-read **[vendor]** and says what the 2026-11-24 note
quoted: levels 1 (observe, dry-run) to 4 (automate), level 2 (per-workflow dry-run) "planned for
v1.5"; the Helm chart ships no default approval policy; `dryRun` defaults to `false`; confidence
threshold 0.8; an approval request expires after 15 minutes. The `latest/` docs show "What's New
in v1.5" under a banner that calls them an older version; whether level 2 shipped was not found.

### k8sgpt and its operator

k8sgpt: Apache-2.0, 8,395 stars, v0.4.41 (2026-10-21), no new release. The operator: Apache-2.0,
494 stars, v0.2.29 (2026-08-13), last push 2026-12-15.

The operator's `AUTO_REMEDIATION.md` (last changed 2026-08-13) was read this time **[vendor]**.
It says "Status: Alpha. Auto remediation is experimental". When enabled in a `K8sGPT` resource
with an allowlist of resource kinds, an analyzer finding with an exact target creates a
`Mutation` proposal; before execution the operator fetches the target again and admits only a
patch with one changed path, unchanged UID and resource version, dry-run by the API server first.
The only built-in remediation class is "exactly one container or init-container image
replacement"; the model backend "is asked only for an existing container name and a replacement
image". The document lists as not provided: "A human-approval or proposal-only mode", a complete
audit, re-analysis proving the finding is resolved, other remediation classes, and rollback.
So the decider is a language model, bounded by a policy gate.

The advisories re-read through the API are GHSA-rp7v-4384-hfrp ("Prompt Injection in k8sGPT's
k8sGPT-Operator", high, repository record published 2026-04-14, global record 2026-04-24, fixed
in 0.4.32, empty CVE field) and GHSA-85rg-8m6h-825p (high, 2024-06-13). **[3rd]**: GitHub
Advisory Database. No new advisory.

### Robusta

MIT, 3,147 stars, 0.56.0 (2026-11-30; 0.56.0-alpha on 2026-11-26). The 0.56.0 release notes
**[vendor]** call it "an important security update" and list as breaking changes: "The runner is
read-only by default. Actions that change your cluster, such as deleting pods or draining nodes,
must be enabled explicitly"; "Several legacy actions and features have been removed or are
disabled by default"; KRR scans now run from a CronJob. The chart's `values.yaml` has opt-in
flags `enablePodDelete`, `enableJobDelete`, `enableNodeEdit` and `enablePodEvict`, all `false`,
and an empty `commandActions` list.

Its default playbooks (`builtinPlaybooks` and `platformPlaybooks` in the same file) map Prometheus
alerts and Kubernetes resource events to enrichers and to `pod_issue_investigator`; none of them
runs a mutating action. This answers half of a 2026-11-24 gap: Robusta ships a trigger → action
table, but its default actions report, they do not remediate.

Two repository advisories, published 2026-12-10 **[vendor]** (repository advisories; neither is
in the global GitHub Advisory Database, whose API returned 404 for both):

- GHSA-ppw9-wfjq-76g4, high, "Injection through action parameters in scan and kubectl
  actions": parameters of `krr_scan`, `popeye_scan`, `kubectl_describe` and others reached a
  shell, `kubectl` or a pod specification without enough validation. Vulnerable up to 0.54.0,
  patched in 0.55.0.
- GHSA-69rv-pvw8-m2q8, high, "In-cluster endpoint allows privilege escalation to the runner's
  service account": any workload able to reach the runner's Service could run runner actions
  through `/api/trigger`. Vulnerable up to 0.55.0, patched in 0.56.0.

The documented approval flow of the remediation docs page was not re-read.

### HolmesGPT

Apache-2.0, 4,155 stars, 0.48.0 (2026-11-26) and 0.49.0 (2026-11-30). 0.49.0's release notes
**[vendor]**: "The Holmes HTTP API now requires an API key by default (Helm installs)". The
repository's `kubernetes-remediation-mcp.md` (last changed 2026-12-16) still says that write
actions ("restart / scale / drain / patch") go through `run_kubectl_command` with human
approval, that read-only and diagnostic tools are auto-approved, and that "the split is fixed".
The operator page (`docs/operator/index.md`) still marks the operator as "alpha and subject to
breaking changes", `apiVersion: holmesgpt.dev/v1alpha1`, and still suggests the GitHub
integration so Holmes "can open PRs to fix the problems it finds".

CVE-2026-63473 is verified: repository advisory GHSA-6m4w-cmhp-f95f, critical, published
2026-07-26, "Unauthenticated remote command execution in /api/chat via Host header auth bypass
and forged tool approval" **[vendor]**. Its record lists versions `>= 0.27.0, < 0.32.0` as
vulnerable and 0.34.0 as patched; the text says the auth bypass was fixed in 0.32.0 (2026-06-11)
and the forged approval, through signed approval tickets, in 0.34.0 (2026-06-28). The global
Advisory Database API returned 404 for it.

### kagent

Apache-2.0, 4,750 stars. v1.0.2 (2026-12-11, backports: a UI nginx bump, gRPC for
bring-your-own agents, request headers kept out of stored session state); pre-releases
v1.1.0-alpha1 (2026-12-07), v1.1.0-beta1 (2026-12-11) and v1.1.0-beta2 (2026-12-14, per-harness
CPU and memory limits). The approval model is unchanged in what was read. Issue #3244
(second approval request in a sub-agent run never surfaced) is still open; its fix pull
request #3655 was merged on 2026-12-08. Issue #3329 ("Lighter Roles for watched namespaces") is still
open. No repository security advisory is published.

### Datadog Bits AI

Proprietary SaaS. The documentation page "Bits Remediation" was read **[vendor]**. It describes
three modes for infrastructure actions: manual recommendations, one-click actions approved in the
investigation or from Slack, which Bits can run only when "a guardrail covers the action and the
resource it targets", and "Autonomous remediation (Preview)", where under an Allow guardrail Bits
"takes the action on its own, without waiting for human approval". Examples given are rolling
back a deployment and a `kubectl patch`; the list of actions is in Datadog's Action Catalog,
which was not read. The page does not say how the action is chosen.

### Komodor

Proprietary SaaS. The Help Net Security article of 2025-11-05 (**[3rd]** reporting a vendor
announcement) was re-read and says the same: Klaudia AI can "automatically detect, investigate,
and remediate issues, with or without a human in the loop", targets "pod crashes,
misconfigurations, and failed rollouts", offers "Autonomous self-healing with a human-in-the-loop
option" and guardrails "based on pre-defined levels". Nothing on licensing or on how approval
works. `komodorio/komodor-agent` still returns 404.

### Kyverno, Descheduler, StackStorm, Argo Rollouts

Executors without a language model. Kyverno: Apache-2.0, 8,459 stars, v1.20.0 (2026-11-12), no
new release and no repository advisory published since 2026-11-24. The repository lists 60
published advisories; the 2026-11-24 note did not mention them. Two of those published on
2026-10-21 concern the feature named there: GHSA-jcw5-3wcg-fqx5 and GHSA-f96w-622v-rqpq,
critical, cross-namespace writes through `NamespacedMutatingPolicy` mutate-existing.
Descheduler: Apache-2.0, 5,599 stars, chart 0.37.0 (2026-10-04), last push 2026-12-11. StackStorm:
Apache-2.0, 6,577 stars, v3.9.0 (2026-01-12), last push 2026-12-08; its two repository advisories
are from 2022. Argo Rollouts: Apache-2.0, 3,658 stars, v1.11.0 (2026-12-09), whose notes list
controller fixes (for example "patch ReplicaSet scale and ephemeral metadata instead of Update")
and no change to how it decides. READMEs and docs of these four were not re-read.

### Projects close to kurita's combination

The combination 0001 claims was not found on 2026-11-24 is: a remediator whose only input is
another tool's deterministic incident record, with a fixed set of detection kinds, and whose
primary decider is a table from each kind to a closed list of actions that ships with the
project. Two projects found this time match parts of it. Both READMEs and docs are **[vendor]**;
no third-party description of either was found, and neither was run.

**nvsentinel-capi-remediator** (`petasus-ai/nvsentinel-capi-remediator`, Apache-2.0, 0 stars,
created 2026-09-02, last push 2026-12-16; v0.3.0 on 2026-11-02, v0.3.1 on 2026-12-08). It
"Turns NVSentinel GPU fault signals into Cluster API Machine remediation". It runs in a Cluster
API management cluster, reads NVSentinel's `ExternalRemediationRequest` objects, or node
conditions where NVSentinel only detects, and "maps NVSentinel's recommended action to a
decision: Replace, Restart or Report". The table ships with defaults (`docs/configuration.md`,
"Decisions"): `REPLACE_VM` → Replace; `RESTART_VM`, `RESTART_BM` → Restart; `NONE`,
`COMPONENT_RESET`, `CONTACT_SUPPORT`, `RUN_FIELDDIAG`, `RUN_DCGMEUD`, `CUSTOM`, `UNKNOWN` and any
other action → Report. A flag or chart value replaces entries; a decision must be `report`,
`restart` or `replace`, or the operator stops at startup. It acts by setting Cluster API's
`cluster.x-k8s.io/remediate-machine` annotation, so the MachineHealthChecks carry out the
remediation. Safeguards: "Dry-run mode is the default"; control-plane Machines are never
remediated; Machines being deleted, paused or annotated `cluster.x-k8s.io/skip-remediation` are
not marked; every action leaves an Event on the Machine. It needs read access to Secrets in every
namespace of the management cluster (the kubeconfig Secrets). Its README says "The operator is
young".

Against the combination: its input is another tool's deterministic record, and its decider is a
shipped table to a closed list. The differences are what it acts on (GPU nodes, through
Cluster API Machines, not workloads), the table's key (the upstream tool's recommended action,
not a detection kind), and that it executes rather than proposes. Whether it checks the fault
again on live objects before acting was not read.

**KubeResolve** (`silasfrancis/kube-resolve`, MIT, 0 stars, created 2026-10-20, last push
2026-12-15, v1.0.0 on 2026-12-03). A set of n8n workflows with PostgreSQL, run outside the cluster,
that "takes an alert from Prometheus and Alertmanager, turns it into one deduplicated incident,
collects read-only evidence", optionally asks a model (Gemini) for a diagnosis, and "lets a policy
you wrote decide". It ships the Prometheus alert rules for its detections (crash loops, image pull
failures, OOM kills, pending pods and PVCs, unavailable Deployments, high CPU, node problems) and a
policy file, `policies/kube-resolve/policy.yaml`, with `category_actions`: `app_error` → restart,
`deployment` → rollback, `cpu` → scale, and `memory`, `config`, `storage`, `scheduling`, `unknown` →
none (notify only). The category comes from a deterministic "hints" record its diagnosis step
derives from pods, events, logs, rollout history and metrics; the model's category can only add a
block, and only at high confidence. Safeguards: an allowlist of workloads, cooldowns, attempt
limits, a kill switch, approval in Slack for scale and rollback, and a verify step. In the shipped
sample policy `dry_run.enabled` is `false` and restart is `mode: auto`.

Against the combination: its decider is a shipped table from a fixed set of categories to a
closed list of actions. The differences are its input (Alertmanager alerts from rules it ships,
plus its own reads of logs and metrics, not only another tool's incident record), the table's
key (a cause category its own diagnosis assigns, not the detector's kind) and that it executes,
one action without approval by default.

### Other projects found

Read from their READMEs only (**[vendor]**), all with 0 to 2 stars unless noted:

- Created since 2026-11-24: `Ramneek-kalra/selfheal-k8s` (MIT, 2026-12-13; models triage and
  plan, deterministic guardrails after them, dry-run by default); `HarShaL-deVopS-MLops/
  k8s-ai-self-healing-agent` (MIT, 2026-12-03; own detection, LLM diagnosis, "a static,
  human-written allowlist" in code decides); `adityasingh307/kubeheal-auto-remediation` (MIT,
  2026-11-30; two Alertmanager alerts of its own demo app, each handled by a fixed action);
  `NaveenGP2005/KubePulse` (no license, 2026-12-14; correlated incidents on Kafka, an LLM writes
  the fix, deterministic guardrails, pull requests to a GitOps repository); `mekanik-sh/mekanik`
  (Apache-2.0, 2026-12-14; GPU node checks and repair, own detection, beta).
- Older, not in the 2026-11-24 note: `lenaxia/k8s-mechanic` (Apache-2.0, 60 stars, 2026-02-21; own
  detection, an in-cluster coding agent opens pull requests); `mjy-26/incident-auto-remediation`
  (MIT, 2026-10-06; Alertmanager webhooks, the action is named per alert rule in an `action`
  annotation the user writes, allowlist `restart_pod`, `scale_deployment`, dry-run by default);
  `gerardrecinto/rollout-guard` (MIT, 2026-07-10; a command-line tool, user-written rules from
  metric thresholds and log patterns to a closed set `rollback`, `restart`, `scale`, `escalate`,
  dry-run by default); `medik8s/node-healthcheck-operator` (Apache-2.0, 164 stars, 2021, v5.8.0 on
  2026-12-10; checks node conditions "against the criteria and thresholds defined in NodeHealthCheck
  (NHC) custom resources", remediation by other Medik8s operators); `NVIDIA/NVSentinel` (Apache-2.0,
  467 stars, v1.36.0 on 2026-12-14; detects GPU faults itself, cordons, drains and remediates);
  `kubescape/operator` (Apache-2.0; its remediation actions `annotate`, `quarantine`, `revert` and,
  since pull request #410 merged on 2026-09-08, `patch`, are commanded by the Kubescape backend or
  command line; not read further).
- Platforms with a language model as decider, not read beyond their descriptions:
  `ongridio/ongrid` (AGPL-3.0, 1,346 stars), `nudgebee/nudgebee` (522 stars, license
  `NOASSERTION`), `Arvo-AI/aurora` (Apache-2.0, 490 stars).

None of these has another tool's incident record as its only input together with a shipped table
from detection kinds to actions.

## Decision models

### Jev (TypeSafe AI, "System One")

The TypeSafe AI home page (**[vendor]**) still lists "$42 Per Billion input tokens"; no output
price, no rate limits and no statement on self-hosting were found on it. The openrouter.ai Jev
page and Ollama's v0.35.0 note on the Jev wire format were not re-read.

### Candidates table

| Project | Code license | Stars (2026-11-24 → 2026-12-17) | Last push | Latest release |
|---|---|---|---|---|
| allebee/jevk5 | Apache-2.0 | 170 → 174 | 2026-09-28 | none (404) |
| manjunathshiva/opendecider | Apache-2.0 | 42 → 47 | 2026-12-16 | v0.9.0 (2026-10-17) |
| Mapika/decider | Apache-2.0 | 1,034 → 1,046 | 2026-10-20 | none (404) |
| ikermoel/open-alternative-jev | Apache-2.0 | 82 → 83 | 2026-09-25 | none (404) |
| alanhuangyoo/OpenJev | Apache-2.0 | 73 → 76 | 2026-10-09 | v0.2.0 (2026-10-06) |

Metadata re-read through the API; the READMEs were not re-read, so the columns "what it is" and
"serving path" of the 2026-11-24 note stand as read then. OpenDecider has a repository advisory,
GHSA-cgpr-8qcg-vx24 (medium, published 2026-10-03: special-token text in an input could change
its decisions), which the 2026-11-24 note did not mention. OpenJev's last push is 2026-10-09, not
the 2026-10-06 the earlier table implied by its release date.

### Models Ollama serves natively

Ollama releases since 2026-11-24 (**[3rd]** relative to the model publishers; the Ollama
project's own statements): v0.40.18 (2026-11-24), v0.40.19 (2026-11-26) and v0.40.21
(2026-12-04) are runtime and model updates; v0.40.20 (2026-11-28) and v0.40.22 (2026-12-05) add
non-decision models. v0.40.23 (2026-12-14) adds:

- `nemotron-3.5-decision`, "NVIDIA's first open decision model", 8B, "a 7.2 GB download";
- `clef-2`, Cloudflare, "a multimodal decision model built on Qwen4-35B-A3B", default tag
  "a 35 GB download", "supported on Apple silicon in this release";
- `d3.1-nano`, Semantic Router Labs, "a 2.2B decision model", "a 2.6 GB download".

The earlier releases listed on 2026-11-24 (v0.35.0 to v0.40.15) were not re-read. Open issues
on the endpoint: #18714, #18760 and #19734 are still open; a search for "systemone" now returns
27 issues (38 reported on 2026-11-24; the counts are not comparable, and no issue was found
closed), 4 of them opened since 2026-11-24, among them #20254 (whether decision models honor
`OLLAMA_NUM_PARALLEL`) and #19949 (`autotrust` decision models ignore yes/no criteria). Model
licenses of the new library entries were not read.

### Benchmarks and who measured them

JevBench (`fstandhartinger/jevbench`, MIT, 369 stars, last push 2026-10-15; it has a release,
v1.4.2 on 2026-09-24, which the 2026-11-24 note did not mention) and Decision Index
(`apolinario/decision-index`, MIT, 132 stars, last push 2026-10-20, no release). Metadata
re-read; READMEs not re-read. No independent replication of any benchmark was found in this
pass either; the search for one was not repeated beyond the repository metadata.

## What this means for kurita (facts only)

- **The narrow combination of 0001.** Two projects now match parts of it. nvsentinel-capi-
  remediator matches the input (another tool's deterministic record) and the decider (a shipped
  table to a closed list of decisions), on GPU nodes through Cluster API rather than workloads,
  keyed by the upstream tool's recommended action. KubeResolve matches the decider (a shipped
  table from a fixed set of categories to a closed list of actions) for workloads, with its own
  alert rules and diagnosis as input. Neither was found to take another tool's workload incident
  record as its only input and map its detection kinds to workload actions. This is a bounded
  keyword and topic search, not proof.
- **Execution off by default** now appears in more places: Robusta's runner since 0.56.0,
  nvsentinel-capi-remediator's dry-run default, and dry-run defaults in several small projects;
  Kubernaut's `dryRun` still defaults to `false`, and KubeResolve's sample policy has dry-run off.
- **Documented failure modes since 2026-11-24:** two high-severity Robusta advisories about
  callers reaching runner actions with the runner's permissions; HolmesGPT's forged-approval
  advisory confirmed as critical (fixed in 0.34.0, before 2026-11-24); kagent's approval
  edge case fixed in a merged pull request; the k8sgpt operator has no approval mode by its own
  documentation.
- **Measurable on a Mac with Ollama**, adding to the 2026-11-24 list (by the release notes, not
  run): `nemotron-3.5-decision` 8B, `clef-2` (35 GB default tag, Apple silicon) and `d3.1-nano`
  2.2B. `d3.1-nano` is another 2B-class entry; arm64 CPU-only feasibility is still a hypothesis.

## Not found or unverified

1. Whether nvsentinel-capi-remediator checks a fault again on live objects before acting, and
   how it behaves in practice; nothing was run, and no third party describes it.
2. Whether KubeResolve, or any project found, has users; both close projects have 0 stars.
3. Whether StackStorm or its packs ship a table from some detector's kinds to remediation
   actions (still not checked). Robusta's default playbooks were checked: they do not remediate.
4. Kubernaut: whether per-workflow dry-run (level 2) shipped, and v1.6.0's changes (only
   release candidates exist).
5. Datadog Bits AI: how the action is chosen, and its Action Catalog's Kubernetes actions.
6. Komodor's approval mechanics and licensing.
7. Jev: output price, rate limits, self-hosting; the openrouter.ai page was not re-read.
8. An independent benchmark of any open decision model.
9. Weights licenses of the candidate models and of the new Ollama library entries.
10. arm64 CPU memory and latency of any decision model.
11. Kyverno's current `mutateExisting` docs and Descheduler's PDB behaviour (not re-read).
12. The READMEs of the decision-model candidates, JevBench and Decision Index, and Ollama
    releases v0.35.0 to v0.40.15, were not re-read; their text in the 2026-11-24 note is as read
    then.
13. Searches outside GitHub were limited to one web search; projects hosted elsewhere, or not
    using the keywords and topics listed under [Method](#method), may be missed.
14. kausa's own competitive landscape note was not compared with this one.

## Sources

All read on 2026-12-17.

- S1. GitHub API (`gh api repos/<owner>/<repo>`, `/releases`, `/releases/latest`, `/commits`,
  `/tags`, `/readme`, `/contents/...`): jordigilh/kubernaut, k8sgpt-ai/k8sgpt,
  k8sgpt-ai/k8sgpt-operator (`AUTO_REMEDIATION.md`), robusta-dev/robusta (release 0.56.0,
  `helm/robusta/values.yaml`), HolmesGPT/holmesgpt (releases 0.48.0, 0.49.0,
  `docs/data-sources/builtin-toolsets/kubernetes-remediation-mcp.md`, `docs/operator/index.md`),
  kagent-dev/kagent (releases v1.0.2, v1.1.0-beta2), kyverno/kyverno,
  kubernetes-sigs/descheduler, StackStorm/st2, argoproj/argo-rollouts (release v1.11.0),
  petasus-ai/nvsentinel-capi-remediator (README, `docs/configuration.md`),
  silasfrancis/kube-resolve (README, `policies/kube-resolve/policy.yaml`, `docs/system.md`),
  allebee/jevk5, manjunathshiva/opendecider, Mapika/decider, ikermoel/open-alternative-jev,
  alanhuangyoo/OpenJev, fstandhartinger/jevbench, apolinario/decision-index, and the projects
  under [Other projects found](#other-projects-found). 404: kubernaut-ai/kubernaut,
  komodorio/komodor-agent; `/releases/latest` 404 for jevk5, decider, open-alternative-jev and
  decision-index.
- S2. Repository security advisories (`/security-advisories`) of the projects in S1, and the
  global records <https://github.com/advisories/GHSA-rp7v-4384-hfrp> and
  <https://github.com/advisories/GHSA-85rg-8m6h-825p>. Repository advisory pages:
  <https://github.com/HolmesGPT/holmesgpt/security/advisories/GHSA-6m4w-cmhp-f95f>,
  <https://github.com/robusta-dev/robusta/security/advisories/GHSA-ppw9-wfjq-76g4>,
  <https://github.com/robusta-dev/robusta/security/advisories/GHSA-69rv-pvw8-m2q8>.
- S3. <https://jordigilh.github.io/kubernaut-docs/v1.4/user-guide/trust-ladder/> and
  <https://jordigilh.github.io/kubernaut-docs/latest/>.
- S4. <https://github.com/kagent-dev/kagent/issues/3244>, `/issues/3329`, `/pull/3655`.
- S5. <https://www.helpnetsecurity.com/2025/11/05/komodor-platform-self-healing-and-cost-optimization-capabilities/>
- S6. <https://docs.datadoghq.com/bits_ai/bits_remediation/>
- S7. <https://github.com/ollama/ollama/releases> (v0.40.18 to v0.40.23) and issues #18714,
  #18760, #19734, #19949, #20254.
- S8. <https://typesafe.ai> (Jev).
- S9. <https://github.com/petasus-ai/nvsentinel-capi-remediator> and
  <https://github.com/silasfrancis/kube-resolve>.
- S10. GitHub repository and code search (`gh search repos`, `gh search code`) with the queries
  and topics under [Method](#method), and one web search for remediation controllers with a
  closed action list.
