# 0001. Remediate kausa's incidents in a separate controller that proposes first, from a fixed table

- Status: accepted
- Date: 2026-11-24

## Context

**kausa as of 2026-11-24** (v0.6.3). [kausa](https://github.com/fedeam/kausa) is a Kubernetes
controller that detects fourteen kinds of workload failure (`D001` to `D014`, kausa's
`docs/reference/rules.md`), groups the failures of one workload into one incident and reports it.
Three of its decisions bound what a companion may ask of it:

- kausa's ADR 0001 puts remediation out of scope: "no remediation, no patches, no restarts, no
  exec". Its permissions never include Secrets or ConfigMaps, in any verb (kausa's
  `docs/reference/permissions.md`, "Never granted").
- kausa's ADR 0026, accepted on 2026-11-19, keeps "kausa never acts on the cluster", and adds that
  a fact statement carries no free text from a status message, an event note or a log line, and
  that kausa never says that something is healthy. "Acting" there means changing workloads: kausa
  does write its own Events and, when the options that enable them are on, its own objects; it
  sends a redacted context to the model endpoint it is configured with, and each new explanation
  to its one webhook
  ([Why kurita is a separate project](../explanation/why-a-separate-project.md#what-kausa-promises)).
- Without a model, kausa only logs incidents (kausa's ADR 0026, Context). The `Detected` Event that
  would report each incident as facts, with or without a model, is kausa's ADR 0027, proposed and
  not implemented on 2026-11-24. kausa has no report of how an incident ended: none of its ADRs,
  0001 to 0027, decides one.

**What the maintainer asked for** (FedeAM, 2026-11-24): a companion project that takes the
incidents kausa detects and reports, solves them if it can, and hands the result back, so that
kausa can report whether the incident was resolved. Jev, or an open-source equivalent, was named
as a possible decider.

**What the survey found** ([Remediation landscape](../research/2026-11-24-remediation-landscape.md),
2026-11-24; nothing in it was run):

- Remediation in Kubernetes exists, open and proprietary. Kubernaut and HolmesGPT let a language
  model choose or compose actions, and so does kagent, from the tools the user attaches; the
  k8sgpt operator documents remediation, but its actions and how it picks them were not
  confirmed. Kyverno, Descheduler, StackStorm and Argo Rollouts execute from rules, fixed
  strategies or metric analysis, and Robusta's playbooks run an action from a trigger. Komodor's
  announcement, as the press reports it, says its service remediates; what Datadog Bits AI
  executes was not confirmed.
- The safeguards kurita plans are not new one by one: approval objects or approval of every
  mutating call (Kubernaut, HolmesGPT, kagent), a confidence threshold and dry-run (Kubernaut),
  RBAC without cluster-admin (HolmesGPT), GitOps awareness (Kubernaut's labels, HolmesGPT's
  pull-request-based fixes). Kubernaut's chart ships no default approval policy and its `dryRun`
  defaults to `false`.
- Text that the cluster controls has already steered a remediator: prompt injection in the k8sgpt
  operator was a high-severity advisory (GHSA-rp7v-4384-hfrp, fixed in 0.4.32). kausa measured the
  same risk on its own explanations: in the measurement of kausa's ADR 0025, 9 of 12 answers gave
  the cause a log line told the model to give (kausa's ADR 0026, Context).
- Jev is a hosted API. Its site lists an input price, $42 per billion input tokens; its limits
  and whether it can be self-hosted were not found.
  Open decision models served by Ollama exist, but every benchmark found is run by its own
  authors, and their memory and latency on arm64 CPUs are unknown.
- Deciding from rules is not new: Robusta's playbooks run an action when a trigger, such as an
  alert or a Kubernetes event, fires, and StackStorm runs workflows from rules its operators
  write. Not found is something narrower: a remediator whose only input is another tool's
  deterministic incident record, with a fixed set of detection kinds, and whose primary decider
  is a table from each kind to a closed list of actions that ships with the project. Whether
  Robusta or StackStorm ship such a table for some detector was not checked. The survey was
  bounded, so this is an absence in what was read, not proof that none exists.

Update 2026-12-17: the survey repeated before publication
([Remediation landscape, repeated on
2026-12-17](../research/2026-12-17-remediation-landscape.md)) found one project close to that
combination, created on 2026-09-02 and missed on 2026-11-24:
[nvsentinel-capi-remediator](https://github.com/petasus-ai/nvsentinel-capi-remediator) reads
NVSentinel's records and maps each recommended action, with a table it ships, to Replace, Restart
or Report. It remediates GPU nodes through Cluster API, not workloads, and it executes, dry-run by
default. KubeResolve ships a table from cause categories to workload actions, but its input is its
own diagnosis of alerts. Neither takes another tool's workload incidents as its only input. The
decision stands; the README names both.

## Alternatives considered

- **Remediate inside kausa.** It would break kausa's ADRs 0001 and 0026, give every kausa install
  write permission on workloads whether its users want remediation or not, and turn every flaw in
  kausa's handling of untrusted text into a flaw in something that acts
  ([Why kurita is a separate project](../explanation/why-a-separate-project.md)). Rejected by the
  maintainer on 2026-11-24.
- **Use an existing remediator and feed it kausa's incidents.** Kubernaut, HolmesGPT and kagent
  decide with a language model, which this project keeps optional; Kubernaut ships no default
  approval policy; Robusta's approval and GitOps behaviour could not be confirmed, and neither
  could the k8sgpt operator's list of actions. Any of them would still need a contract with kausa
  that does not exist yet, so the integration work remains and the decider would not be the one
  wanted.
- **A decision model as the decider**, with Jev or an open equivalent choosing the action. Jev is
  hosted and not known to be self-hostable; the open models have no independent benchmark and no
  known arm64 footprint. Rejected as the starting point, not ruled out: a model can still be added
  behind the table (point 4 below).
- **Execute from the first version.** Nothing about kurita's proposals has been measured yet;
  acting before that would put the first measurement on users' workloads. Rejected for v0.1.

## Decision

kurita is a separate project, a companion to kausa, with the scope below. The maintainer, FedeAM,
accepted this on 2026-11-24, after the survey, under the plan they approved that day, which sets
the limits this decision stays within.

1. **What kurita is.** A Kubernetes controller that takes the incidents kausa publishes, checks the
   failure again on the live objects, and proposes one remediation from a closed list for that
   kind of incident, or proposes nothing and leaves the incident to a person. Later, and only for
   workloads that opt in, it applies actions from that list.
2. **The division of work with kausa:**

   | | kausa | kurita |
   |---|---|---|
   | Detect | Detects and publishes the incident | Detects nothing on its own: acts only on an incident kausa published |
   | Check | Reports facts, never that something is healthy | Checks the failure again on the live objects before proposing or applying |
   | Act | Changes no workload: writes only its own Events and objects, never reads Secrets or ConfigMaps | Proposes; applies only later, off by default, with opt-in, from the closed list |
   | Result | Checks on its own whether the action worked, and reports how the incident ended | Records what it did; never judges its own action |

   The one that fixes does not grade itself: kausa, which did not act, observes the result and
   reports which action there was and what it saw after, still without saying that a workload is
   healthy.
3. **A separate project, not a feature of kausa.** kausa keeps its scope, its permissions and its
   threat model; users who only want reports install only kausa. Everything that writes to a
   workload lives in kurita.
4. **A fixed table before any model.** Each kind of incident has its allowed actions and their
   preconditions, as tested rules, and the table alone is a complete decider. A model is
   optional: if one is used, it only chooses among the actions the table allows for that incident,
   or chooses to do nothing and escalate; it never writes an action, and no model provider is a
   dependency. Whatever decides, table or model, receives only typed facts from kausa's
   allowlist: no logs and no free text. This limit is fixed here; `0007` decides the rest.
5. **v0.1 proposes only.** It applies nothing, to any workload. Applying actions comes in a later
   version, with its own ADR, off by default, per workload opt-in, never on objects managed by
   GitOps (Argo CD, Flux), and only if v0.1, measured against labelled cases written before the
   table, meets bars fixed before that measurement.
6. **Positioning.** Mapping a trigger to an action is not new: Robusta's playbooks run an action
   from a trigger, and StackStorm runs workflows from rules its operators write. kurita's place is
   the narrower combination the survey did not find: an external, deterministic incident record with
   a fixed set of detection kinds (kausa's) as the only input, and a table from each kind to a
   closed list of actions, shipped with the project, as the primary decider. The survey did not
   check whether Robusta or StackStorm ship such a table for some detector. Its other commitments
   (propose first, execution off by default and opt-in, never on GitOps-managed objects, the result
   checked by another controller) are design choices, not claims of novelty: the survey did not
   check the other projects for all of them.

To be decided in later ADRs, not here:

- the security model, the permissions and the catalog of actions, in `0006`;
- the decider: the table alone, or the table and an optional model, which model, and which of
  kausa's allowlisted facts it receives (point 4 fixes that it receives nothing else), in `0007`,
  from the measurement;
- the contract with kausa: how kurita reads an incident and records what it did, in `0008`,
  designed together with a kausa ADR;
- applying actions, in an ADR of its own, after v0.1.

Out of scope:

- Detecting failures: kausa does that; kurita does not watch for failures of its own.
- A general automation engine: no scripts, no arbitrary manifests, no actions outside the closed
  list.
- Changing objects that GitOps manages: there kurita only proposes.
- Judging whether its own action worked.
- Running without kausa.
- A hosted service, a dashboard or a chat interface.

## Consequences

- **kurita depends on what kausa does not have yet:** an incident a machine can read without a
  model (kausa's ADR 0027, proposed), the contract of `0008`, and a report of how an incident
  ended with a check per action. Each is a kausa ADR of its own; the last one has to keep kausa's
  ADR 0026, which forbids saying that something is healthy. Until they exist, kurita has nothing
  to read.
- **Its users can only be kausa's users.** Expected adoption is low; this is an expectation, not a
  measurement.
- **The positioning rests on an absence in a bounded survey,** dated 2026-11-24. The survey is
  repeated before the repository goes public
  ([0005. Make the repository public, and cut the first release, only after a
  checklist](0005-publication-checklist.md)).
  If a project that does the same is found, the README says so.
- **Some actions overlap with tools users may already run.** Argo Rollouts aborts or rolls back
  its own rollouts from metric analysis, and Descheduler evicts Pods by fixed strategies; for
  those workloads kurita's proposal may add nothing. The catalog of `0006` takes this into
  account.
- **The table must be good on its own,** since it is the decider whether or not a model is added;
  its quality is what the measurement of v0.1 checks.
- [Architecture](../explanation/architecture.md) is the starting design; where it and this ADR differ, this
  ADR holds.
