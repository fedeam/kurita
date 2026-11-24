# Remediation landscape

Who remediates Kubernetes incidents and which open "typed decision" models exist, as surveyed on
2026-11-24, before the decision in
[0001. Remediate kausa's incidents in a separate controller that proposes first, from a fixed
table](../adr/0001-scope-and-positioning.md).
Every datum was read on 2026-11-24.

This page states facts and flags gaps. It does not recommend a design; the decision and its
reasons are in the ADR.

## Question

1. Who remediates Kubernetes incidents today, and how: what they do, how they decide, which
   safeguards they ship, how mature they are?
2. Which open "typed decision" models (a model that picks among given options in one forward pass
   and returns a probability per option) exist, and which can be measured on a Mac with Ollama?

## Method

- GitHub data (license, stars, last push, releases, advisories, READMEs, repository docs) through
  `gh api` on 2026-11-24. A 404 is reported as a 404.
- Vendor documentation and press pages: the projects' pages and documentation, read on
  2026-11-24. Where a datum comes only from a project's own README or site it is marked
  **[vendor]**. Where a third party confirms it, it is marked **[3rd]**.
- Ollama release notes (GitHub releases API) for decision-model support.
- Hugging Face public API for model licenses and base models (metadata only).
- Nothing was run: no model was downloaded or executed, no cluster touched. Every performance
  claim below is therefore a claim by whoever published it.
- External content was treated as data. One instruction-like item was found: the
  `NandhaKishorM/laya` README opens with a promotional block for a commercial hosted proxy. It
  was ignored.
- No user or project data was sent to any external service.
- Stars and `pushed_at` are a snapshot on 2026-11-24 and change daily.

Known limitations of the method: the kyverno.io docs request was redirected (HTTP 301) to a
versioned docs site (`release-1-18-0`), so the Kyverno `mutateExisting` text read is from an older
release than the current v1.20.0. Several documentation pages returned 404 (see
[Not found or unverified](#not-found-or-unverified)).

## Who remediates in Kubernetes

### Comparison table

| Project | License | Proposes / executes | Decides how | Main safeguards | Maturity (2026-11-24) |
|---|---|---|---|---|---|
| Kubernaut | Apache-2.0 | Proposes and executes | LLM picks a workflow from a catalog (OCI images with a schema), label-ranked | Rego approval policy, approval request CRD, confidence threshold 0.8, `dryRun` flag, approval expiry 15 min | Latest release v1.5.7 (2026-08-16); 37 stars; docs versions v1.1 to v1.4 |
| k8sgpt | Apache-2.0 | Diagnoses; operator can auto-remediate (see [k8sgpt](#k8sgpt)) | LLM explains analyzer output | Not confirmed; see the advisory under [k8sgpt](#k8sgpt) | v0.4.41 (2026-10-21); operator v0.2.29 (2026-08-13) |
| Robusta | MIT | Proposes; has remediation actions | Playbooks (trigger → action) plus HolmesGPT | Playbook scoping; approval behaviour not confirmed | 0.55.0 (2026-11-21) |
| HolmesGPT | Apache-2.0 | Investigates; mutations only via approved `kubectl` | LLM agent loop with toolsets | Human approval for mutating commands, read-only tools auto-approved, scoped RBAC | 0.47.0 (2026-11-22); operator mode alpha |
| kagent | Apache-2.0 | Executes tools the user wires in | LLM agents (CRD-defined) | Human-in-the-loop approval of tool calls | v1.0.1 (2026-11-12) |
| Datadog Bits AI | Proprietary SaaS | Not confirmed | Not confirmed | Not confirmed from a primary page | Not verified |
| Komodor | Proprietary SaaS | Executes ("self-healing") | Not described | "Human-in-the-loop option", "guardrails" (press) | Announced Nov 2025 (press) |
| Kyverno | Apache-2.0 | Executes (policy engine) | Declarative rules | `mutateExisting` scoped by policy | v1.20.0 (2026-11-12) |
| Descheduler | Apache-2.0 | Executes (evicts pods) | Fixed strategies | Policy config, PDB-respecting (see [the non-LLM executors](#kyverno-descheduler-stackstorm-argo-rollouts)) | chart 0.37.0 (2026-10-04) |
| StackStorm | Apache-2.0 | Executes | Rules and workflows | Rules authored by operators | v3.9.0 (2026-01-12) |
| Argo Rollouts | Apache-2.0 | Executes rollback/abort | Metric analysis | Analysis templates | v1.10.2 (2026-11-04) |

Sources: GitHub repository and release API calls, one per project ([Sources](#sources), S1).

### Kubernaut

Source: `github.com/jordigilh/kubernaut` (Apache-2.0, 37 stars, last push 2026-11-24, latest
release v1.5.7 on 2026-08-16; the push is newer than the release) and its docs at
`jordigilh.github.io/kubernaut-docs`. The repository `kubernaut-ai/kubernaut` returned 404. All
behaviour below is **[vendor]**: no third-party verification was found.

It proposes and executes. The decision is made by an LLM that selects a workflow from a catalog;
workflows are OCI images carrying a `workflow-schema.yaml`, stored in a DataStorage service,
label-ranked, with the LLM driving the final choice. Detected labels include whether the target is
GitOps-managed and which tool (`argocd` or `flux`), and the LLM is told when a target is
GitOps-managed. Approval is a Rego policy in a ConfigMap; if it requires approval, a request object
is created. Default confidence threshold 0.8. Approval requests expire after 15 minutes by default.
The docs state "The Helm chart does not ship a default policy", so the default execution behaviour
is unspecified. A `dryRun` option stops the pipeline after AI analysis; default `false`.
Per-workflow dry-run is listed as planned for v1.5. The trust-ladder page defines levels 1 to 4
(dry-run to auto-execute).

### k8sgpt

License Apache-2.0, 8,349 stars, v0.4.41 (2026-10-21). The operator `k8sgpt-operator` is v0.2.29
(2026-08-13). The command-line tool's primary job is to analyse and explain. The operator README
documents a remediation capability **[vendor]**; it was not run for this survey, and its action
list was not confirmed.

Advisory GHSA-rp7v-4384-hfrp (**[3rd]**: GitHub Advisory Database, read through the API): "Prompt
Injection in k8sGPT's k8sGPT-Operator", severity high, published 2026-04-14 (the global listing
shows 2026-04-24), package `github.com/k8sgpt-ai/k8sgpt` vulnerable below 0.4.32, fixed in 0.4.32.
The CVE field was empty in the API response. A second advisory, GHSA-85rg-8m6h-825p (high,
2024-06-13, "Vulnerabilities with the k8sGPT v0.3.29"), is also listed. The web page of the first
advisory returned 404 when fetched; the API record was used instead. The advisory text read is a
summary; the exploit chain was not verified.

### Robusta

MIT, 3,142 stars, 0.55.0 (2026-11-21). Remediation is a playbook model: a trigger (an alert, a
Kubernetes event) runs an action. The action list was read from the source tree **[vendor, source
code]**; it includes pod and workload actions. The Robusta docs page on remediation came back empty
when fetched, so the documented approval flow is unconfirmed. Robusta embeds HolmesGPT for
investigation.

### HolmesGPT

Apache-2.0, 3,975 stars, 0.47.0 (2026-11-22). From the repository docs
`kubernetes-remediation-mcp.md` **[vendor]**: all mutating actions go through a
`run_kubectl_command` tool that requires human approval; read-only tools are auto-approved; the
ClusterRole has no cluster-admin and no Secrets access; a NetworkPolicy is shipped. Operator mode
(`HealthCheck`, `ScheduledHealthCheck`, `TriggeredHealthCheck` CRDs,
`apiVersion: holmesgpt.dev/v1alpha1`) is stated in the docs as "alpha ... subject to breaking
changes", and each check triggers at least one LLM call. In operator mode the docs recommend
connecting a GitHub integration so Holmes "can open PRs to fix the problems it finds", that is,
pull-request-based remediation. The page `holmesgpt.dev/operator/` returned 404; the repository
copy of the docs was read instead. A forged-approval issue, CVE-2026-63473, was seen cited in an
earlier pass of this survey and was not verified again against a primary source on 2026-11-24, so
it is listed under [Not found or unverified](#not-found-or-unverified).

### kagent

Apache-2.0, 4,515 stars, v1.0.1 (2026-11-12; v1.0.0 on 2026-11-09; a v0.10.x line is also still
releasing, latest v0.10.7 on 2026-11-23). Repository created 2025-01-21. It is a framework for
agents defined as CRDs with tools; whether anything is remediated depends on the tools the user
attaches. It supports human-in-the-loop approval of tool calls (`approval_required_tools` /
`requireApproval`, **[vendor]**). Open issues on the project tracker show approval edge cases:
#3244 "Sub-agent HITL: a second approval request in the same sub-agent run is never surfaced"
(open), with an open fix pull request #3655 (checked through GitHub search on 2026-11-24). Issue
#3329 "Lighter Roles for watched namespaces" (open, 2026-10-23) concerns RBAC breadth.

### Datadog Bits AI

Proprietary SaaS. A Datadog page was read during the survey; it is **[vendor]**. Which Kubernetes
actions it executes, and under what approval, could not be confirmed from a primary page. Treated
as unverified ([Not found or unverified](#not-found-or-unverified)).

### Komodor

Proprietary SaaS. Help Net Security (2025-11-05, **[3rd]** reporting a vendor announcement)
quotes: Klaudia AI "monitors workloads, detects anomalies, and remediates issues in alignment with
enterprise policies", targets "pod crashes, misconfigurations, and failed rollouts", with
"Autonomous self-healing with a human-in-the-loop option" and "guardrails ... based on pre-defined
levels". The article does not say how approval works and does not mention licensing. The
`komodorio/komodor-agent` repository returned 404.

### Kyverno, Descheduler, StackStorm, Argo Rollouts

These are executors without a language model. Kyverno (Apache-2.0, v1.20.0) can mutate existing
resources with `mutateExisting` policies (docs read from the older release site noted under
[Method](#method)). Descheduler (Apache-2.0, chart 0.37.0, last push 2026-11-18) evicts pods by
fixed strategies. StackStorm (Apache-2.0, v3.9.0, 2026-01-12) runs rule-triggered workflows. Argo
Rollouts (Apache-2.0, v1.10.2) aborts or rolls back a rollout from metric analysis. Their READMEs
and docs are **[vendor]**. Descheduler's eviction and PDB behaviour was not read; the table cell
is from the README only.

## Decision models

### Jev (TypeSafe AI, "System One")

Jev is a hosted API from TypeSafe AI (`typesafe.ai`) with a `POST /v1/systemone` wire format: a
`state` plus named `questions` of type choice, score, or yes/no ("noul"), returning
probabilities. Ollama's release notes describe its own endpoint as "based on TypeSafe's Jev API"
(**[3rd]**, Ollama v0.35.0, 2026-09-28). The openrouter.ai Jev page returned 404. Price: the
TypeSafe AI home page lists "$42 Per Billion input tokens" (**[vendor]**, S11, read again on
2026-11-24); an earlier pass of this survey missed it. No output price is given on that page.
Rate limits and whether Jev can be self-hosted: not found
([Not found or unverified](#not-found-or-unverified)).

### Candidates table

| Project | Code license | What it is | Serving path | Activity |
|---|---|---|---|---|
| allebee/jevk5 | Apache-2.0 | Jev-style readout over a GGUF base | `llama-server` documented | 170 stars, last push 2026-09-28, no releases |
| manjunathshiva/opendecider | Apache-2.0 | Jev-compatible server and client | Ollama via its client (builds the prompt, reads `top_logprobs`) | 42 stars, v0.9.0 (2026-10-17), push 2026-11-18 |
| Mapika/decider | Apache-2.0 | Decision toolkit with a Jev-compatible API | README says GGUF in Ollama gives a text model, not decisions | 1,034 stars, last push 2026-10-20, no releases |
| ikermoel/open-alternative-jev | Apache-2.0 | Notes/spec, no server | None | 82 stars, push 2026-09-25 |
| alanhuangyoo/OpenJev | Apache-2.0 | Jev-compatible implementation | Not confirmed | 73 stars, v0.2.0 (2026-10-06) |

All rows are **[vendor]** (README only). Weights licenses are per base model and were not
systematically checked ([Not found or unverified](#not-found-or-unverified)).

### Models Ollama serves natively

Ollama's GitHub release notes (**[3rd]** relative to the candidate repositories; they are the
Ollama project's own statements) show native decision-model support:

- v0.35.0 (2026-09-28): `/v1/systemone`, models Nimble (Bespoke Labs) and Tev1 (Together AI).
- v0.35.1 (2026-09-29): Clef 27B and Clef Flash 9B (Cloudflare), multimodal.
- v0.40.0 (2026-09-25 per the API timestamp, listed after v0.35.x): decision models on MLX (Apple
  silicon) for Nimble, tev1, clef, clef-flash. The tag order does not match the numbering of
  v0.35.x; the dates are reported as returned.
- v0.40.4 (2026-10-12): `ollama run <model> --ask "..."`, Kev models on MLX, llama.cpp updated
  "with native decision model support".
- v0.40.5 (2026-10-14): `clef:cloud` and `clef-flash:cloud` (cloud-hosted, not local).
- v0.40.7 (2026-10-18): `pplx-decider`, 27B, from Perplexity, fine-tuned from Qwen3.8-27B.
- v0.40.11 (2026-10-24): `d3`, sizes 2B, 4B, 9B, 27B (vLLM Semantic Router).
- v0.40.12 (2026-10-27): `d1:2b` (Liquid AI, LFM3) and `d1-omni`.
- v0.40.15 (2026-11-03): `autotrust-jev`, sizes 9b, 35b, 27b-vl.

Open Ollama issues on the same endpoint (search on 2026-11-24, 38 issue hits for "systemone"):
#18714 Bongard model support; #18760 per-type temperatures for `/v1/systemone`; #19734 PPLX Decider
v1.3 on MLX. The release notes show the sample request and response shape; nothing was run for
this note. The v0.35.0, v0.40.11 and v0.40.12 notes were read a second time, independently,
through the GitHub API on 2026-11-24, and say what is quoted here. Model licenses of these library
entries were not read.

### Benchmarks and who measured them

- JevBench (`fstandhartinger/jevbench`, MIT, 352 stars, last push 2026-10-15): by "Benchmark
  Heaven", stated as independent of TypeSafe AI. Measures typed-decision accuracy, calibration,
  latency and cost; 95 systems on its board, 91 ranked. The README states its own limitations:
  "sealed inputs prevent complete independent reruns; hosted endpoint versions can be opaque", and
  latency of self-hosted endpoints is "adjusted x2 (+0.15 s on our own servers)" as an
  assumption. Sealed set: 308 items kept private. So the benchmark is run by its authors, not
  reproducible by a third party in full. **[vendor]**
- Decision Index (`apolinario/decision-index`, MIT, 102 stars, push 2026-10-20): self-run.
  **[vendor]**
- `typed-decisions` dataset (LocalLLaMA) with a Jev-versus-Laya harness by pavanjava/Antz AI:
  self-run. **[vendor]**
- No independent replication of any of these was found.

Also read: the laya, laya-mlx, strands-decider and SemIf READMEs; their details are not repeated
because they are not in the list this survey set out to cover.

## What this means for kurita (facts only)

- **The gap.** Among the open projects read, Kubernaut and HolmesGPT let a model choose or
  compose actions, and so does kagent, from the tools the user attaches; the k8sgpt operator
  documents remediation, but its actions and how it picks them were not confirmed. Deciding from
  rules is not new either: Robusta's playbooks run an action when a trigger, such as an alert or
  a Kubernetes event, fires, and StackStorm runs workflows from rules that its operators write
  (Kyverno, Descheduler and Argo Rollouts act from policies, fixed strategies or metric
  analysis). What was not found is narrower: a remediator whose only input is another tool's
  deterministic incident record, with a fixed set of detection kinds, and whose primary decider
  is a table from each kind to a closed list of actions that ships with the project. Whether
  Robusta or StackStorm ship such a table for some detector was not checked. This is an absence
  in a limited survey, not proof.
- **Safeguards that appear repeatedly:** human approval objects or approval of every mutating
  call (Kubernaut, HolmesGPT, kagent); a confidence threshold (Kubernaut 0.8); dry-run (Kubernaut,
  default `false`, so execution is not dry by default); scoped RBAC without cluster-admin
  (HolmesGPT); GitOps-aware behaviour (Kubernaut labels; HolmesGPT pull-request-based fixes); Rego
  policies (Kubernaut). Execution off by default is not stated as the default for Kubernaut (no
  shipped policy).
- **Documented failure modes:** prompt injection through cluster-controlled text led to a
  high-severity advisory in k8sgpt's operator (fixed in 0.4.32); kagent has open approval
  edge-case issues; HolmesGPT's operator is alpha.
- **Measurable on a Mac with Ollama** (by Ollama's own release notes, not run for this note):
  `d1:2b`, `d3` (2B to 27B), Nimble, Tev1, Clef Flash 9B, Clef 27B, `pplx-decider` 27B,
  `autotrust-jev` 9b/27b-vl/35b through the native `/v1/systemone` endpoint, with an MLX runner on
  Apple silicon. Memory needs were not measured.
- **Not measurable through Ollama alone:** the third-party Jev-compatible projects whose README
  says a GGUF served by Ollama returns text (decider), or that need `llama-server` (jevk5).
  OpenDecider's client path through Ollama's `top_logprobs` is documented but was not executed.
- **Not measurable at all locally:** Jev itself (hosted API, self-hosting not stated) and the
  `*:cloud` Ollama variants (run in Ollama's cloud).
- **arm64 CPU-only feasibility** (for nodes such as a Raspberry Pi): no source found. Only the
  2B-size entries (`d1:2b`, `d3` 2B) are plausible by size; this is a hypothesis, not a
  measurement.

## Not found or unverified

1. Jev: output price, rate limits, self-hosting. The openrouter.ai page returned 404.
2. HolmesGPT CVE-2026-63473 (forged tool approval): seen cited, not verified against a primary
   source on 2026-11-24.
3. Datadog Bits AI: actions and approval model; no primary page confirmed.
4. Robusta's approval and GitOps behaviour (docs page empty); Komodor's approval mechanics;
   Kubernaut's GitOps execution behaviour beyond labels. All lack third-party verification.
5. The k8sgpt operator's remediation action list and defaults.
6. An independent benchmark of any open decision model. Every benchmark found is run by its
   authors.
7. Weights licenses and exact base models of the candidate models, and the Ollama library's
   license text.
8. arm64 CPU memory and latency of any decision model.
9. Whether OpenDecider's Ollama path and OpenJev's serving path work as documented (not run).
10. Descheduler's PDB behaviour and Kyverno's `mutateExisting` details from the current release
    (the docs read were from a 1.18 site).
11. kausa's own competitive landscape note
    ([Competitive landscape](https://github.com/fedeam/kausa/blob/main/docs/research/2026-10-23-competitive-landscape.md),
    2026-10-23) was not compared with this one.
12. The GHSA-rp7v-4384-hfrp web page returned 404; the advisory text was read through the API
    only. The CVE id was empty.

## Sources

All read on 2026-11-24.

- S1. GitHub API (`gh api repos/<owner>/<repo>`, `/releases/latest`): jordigilh/kubernaut,
  k8sgpt-ai/k8sgpt, k8sgpt-ai/k8sgpt-operator, robusta-dev/robusta, HolmesGPT/holmesgpt,
  kagent-dev/kagent, kyverno/kyverno, kubernetes-sigs/descheduler, StackStorm/st2,
  argoproj/argo-rollouts, allebee/jevk5, manjunathshiva/opendecider, Mapika/decider,
  ikermoel/open-alternative-jev, alanhuangyoo/OpenJev, fstandhartinger/jevbench,
  apolinario/decision-index. Releases not found (404 on `/releases/latest`): jevk5, decider,
  open-alternative-jev.
- S2. <https://github.com/advisories/GHSA-rp7v-4384-hfrp> and
  <https://github.com/advisories/GHSA-85rg-8m6h-825p> (API records).
- S3. <https://jordigilh.github.io/kubernaut-docs/v1.4/user-guide/trust-ladder/> and
  <https://jordigilh.github.io/kubernaut-docs/v1.1/getting-started/aiops-landscape> (search result
  summaries).
- S4. <https://github.com/HolmesGPT/holmesgpt> (`docs/operator/index.md`;
  `kubernetes-remediation-mcp.md`).
- S5. <https://github.com/kagent-dev/kagent/issues/3244>, `/3329`, `/3655`.
- S6. <https://www.helpnetsecurity.com/2025/11/05/komodor-platform-self-healing-and-cost-optimization-capabilities/>
- S7. <https://github.com/ollama/ollama/releases> (tags v0.35.0, v0.35.1, v0.40.0, v0.40.4,
  v0.40.5, v0.40.7, v0.40.11, v0.40.12, v0.40.15) and issues #18714, #18760, #19734.
- S8. <https://github.com/fstandhartinger/jevbench> (README, docs METHOD).
- S9. <https://github.com/apolinario/decision-index>
- S10. Kyverno docs (redirected release site); the Descheduler, StackStorm and Argo Rollouts
  READMEs.
- S11. <https://typesafe.ai> (Jev); the openrouter.ai Jev page (404).
