# 2026-11-24 — Repository setup

## Request

Set up the kurita repository with kausa's standard, adapted, with a minimal binary so that the
checks have something to run on.

## What was done

- **The name was checked** against crates.io, Artifact Hub, npm, PyPI and GitHub
  ([Availability of the name kurita](../research/2026-11-24-name-availability.md)) and kept
  ([0004](../adr/0004-name-without-prefix.md)).
- **The repository was created** on GitHub (`fedeam/kurita`, private) and on the maintainer's Gitea
  instance, with the same two remotes as kausa, and a first commit with the licenses, the
  `.gitignore`, `.gitattributes`, `.editorconfig` and a short README.
- **The skeleton**, on the branch `chore/skeleton`:
  - A Rust crate with no dependencies whose binary prints its version or a short help
    ([Command line](../reference/command-line.md)), with unit tests, one of which keeps the copies
    in `LICENSES/` equal to `LICENSE-MIT` and `LICENSE-APACHE`.
  - `rust-toolchain.toml`, `deny.toml` and a `Dockerfile` with the `ci`, `build` and `runtime`
    targets, the same recipe as kausa's.
  - GitHub workflows `CI`, `PR title` and `Scorecard`, with actions pinned by commit SHA; a Gitea
    workflow for the arm64 CI; Dependabot, issue forms, a pull request template and release-note
    categories.
  - `AGENTS.md`, `CLAUDE.md`, `ARCHITECTURE.md` (the map of the code and its invariants),
    `CONTRIBUTING.md`, `SECURITY.md`, `CODE_OF_CONDUCT.md`, `CHANGELOG.md`, and these docs, with
    the starting design in [Architecture](../explanation/architecture.md).
  - The secret scan of the `ci` target fails when the build context has no git repository or no
    commit: gitleaks itself exits 0 after scanning nothing, as it did from a git worktree.

## Decisions

- [0002. Write kurita in Rust and license it MIT OR Apache-2.0](../adr/0002-rust-and-dual-license.md).
- [0003. Write everything in English](../adr/0003-english-only.md).
- [0004. Name the project kurita, without a type prefix](../adr/0004-name-without-prefix.md).
- `0001`, scope and positioning, is left for after the survey of existing tools.
- **Deliberate differences from kausa,** none of them an ADR because each is temporary or a
  consequence of what does not exist yet:
  - No chart, no alerting rules and no metrics, so the CI image has no `helm` and no `promtool`,
    and the `ci` target has no `helm lint` or `promtool` steps. They come back with the v0.1
    chart.
  - No release, so no `cargo-auditable` in the `build` stage and no release workflow; no end-to-end
    test in kind and no fuzzing, so no `e2e` or `cflite` workflow and no `fuzz/` crate.
  - The image's default argument is `--version`, since there is no `run` command.
  - While the repository is private, the GitHub arm64 jobs and the Scorecard job are skipped by a
    condition on the repository's visibility; they run unchanged once it is public.
  - The maintainer may delegate the merge of pull requests ([Contributing to
    kurita](../../CONTRIBUTING.md#issues-and-pull-requests)); in kausa only the maintainer merges.
  - The `deny.toml` license allowlist has only `Apache-2.0` and `MIT`, because there are no
    dependencies yet.

## Follow-ups

- Outside the repository, before CI can run: the Gitea repository's Actions variable
  `REPO_CLONE_URL` and a runner with the `native` label; on GitHub, the labels the repository
  files use that a new repository lacks: `dependencies` (Dependabot), `needs-triage` (the issue
  forms, beside GitHub's default `bug`), and `security`, `catalog` and `ci` (the categories of
  `.github/release.yml`). As of
  2026-11-24 the private repository's plan offers no branch ruleset, so no check is required.
- On GitHub the maintainer set the repository's merges as in kausa: squash only, the squash
  commit built from the pull request title and description, and the branch deleted on merge. The
  command that checks it is in [AGENTS.md](../../AGENTS.md#remotes-merges-and-ci).
- Hypothesis to check on the first pull request: that GitHub runs the amd64 jobs of a private
  repository within the account's included minutes.
- The survey, the labelled cases and the ADRs for scope, the security model and the decider.

## Later the same day: scope and publication

The request: record the survey of existing tools, decide the scope, and write down how the
repository becomes public.

- **The survey** of who remediates Kubernetes incidents and which open decision models exist:
  [Remediation landscape](../research/2026-11-24-remediation-landscape.md). Nothing in it was run.
- **Decided:** [0001. Remediate kausa's incidents in a separate controller that proposes first,
  from a fixed table](../adr/0001-scope-and-positioning.md) and [0005. Make the repository public,
  and cut the first release, only after a checklist](../adr/0005-publication-checklist.md). The
  security model and catalog, the decider and the contract with kausa are left to `0006`, `0007`
  and `0008`.
- **Found while writing 0005:** kausa's ADR 0006 says its ruleset on `main` has no bypass; the
  ruleset GitHub returns on 2026-11-24 has the admin role in `pull_request` mode. 0005 gives kurita
  the same bypass and describes it as it is. kausa's ADR is not changed from here.
- **Aligned with 0001:** the README, `AGENTS.md`, `CONTRIBUTING.md` and the Architecture page no
  longer say that `0001` is not decided or that no ADR covers the design; [Why kurita is a
  separate project](../explanation/why-a-separate-project.md) says that kausa changes no workload
  rather than that it never acts, since kausa writes its own Events and objects.
- **Follow-ups:** step 12 of 0005 prints three labels outside its list. `accessibility` and
  `docker` are in English (Dependabot set `docker` on its pull request for the `rust` group).
  `plan-complemento` is the maintainer's temporary label for tracking the work that creates the
  repository: it keeps its English description until that work ends, and is deleted then, not at
  publication. Dependabot alerts were enabled on this day (step 15). Still to do before
  publication: require actions pinned by SHA in the repository's Actions settings, which print
  `sha_pinning_required` `false` today (step 13).

## Later the same day: the security model

The request: decide the threat model and the action catalog, and write down how execution would be
bounded without deciding it.

- **Decided:** [0006. Propose from a closed, typed catalog checked again on live objects, and leave
  execution to a later ADR bounded by an admission policy](../adr/0006-security-model-and-action-catalog.md),
  for v0.1, which only proposes: the threat model, the vocabulary of ids, the catalog for `D001` to
  `D014`, the GitOps markers, the proposal budget, the replicas and the read-only permissions.
- **Not decided:** execution. 0006 records a planned design (a Role per namespace and an admission
  policy) and nine hypotheses to run in kind before an execution ADR can decide it.
- **Found while writing 0006:** kausa keeps an incident's Pods by name, not by UID, and its `D014`
  yields to a Pod incident of the same Deployment, so a stalled rollout usually arrives as a Pod
  detection. Both shaped the preconditions; the first is left to `0008`.
- **Aligned with 0006:** the [Security policy](../../SECURITY.md#threat-model),
  [ARCHITECTURE.md](../../ARCHITECTURE.md) and the [Architecture](../explanation/architecture.md)
  page no longer say that the security model ADR is not written. No design commitment changed.
- **After a review of 0006:** no probe change is proposed, because no field of a Pod confirms a
  liveness or startup probe failure, and an acting id needs that; no undo is proposed without a
  previous revision read live; `D009` yields `needs-human` until E3 is redesigned, since kausa
  reports an eviction only within the 10 minutes E3 excludes; the opt-in and the model's veto
  moved to the planned design; what a model may receive beyond kausa's allowlist is left open,
  for the maintainer to confirm; the planned design lists its known gaps. The README, the
  security policy (which now summarizes the v0.1 permissions), the
  [Architecture](../explanation/architecture.md) page and the documentation index follow.
- **After a second review:** `none` is an outcome of the live check, and the "do nothing and
  escalate" candidate is `needs-human{no-safe-action}`; the "changed since detection" check runs
  first, and needs the Deployment's generation and revision at detection time, which kausa's
  incident does not carry yet, so `0008` has to, and v0.1 proposes no undo until then; an Event
  incident about a Job with a controller (a CronJob or a custom resource), a StatefulSet or a
  DaemonSet cannot be confirmed with v0.1's permissions and yields `needs-human{unconfirmable}`; the
  crash-loop check is as strict as kausa's rule. `AGENTS.md` follows.

## Later the same day: the decider

The request: measure the rules table against labelled cases written before it, with bars fixed
beforehand, and decide the decider.

- **Decided:** [0007. Decide with the rules table alone in v0.1, keep a model as an optional
  extension, and mark no action for execution](../adr/0007-the-decider.md). The table did not meet
  B1 or B2, and neither model met B3, so v0.1 has no model and no action marked for execution, and
  the execution ADR is not written in this round. 0007 amends 0006's rows `D001`, `D004` and
  `D014` only: an undo needs R5 and R6 too.
- **Measured:** [Measurement of the decider against the labelled
  cases](../research/2026-11-24-decider-measurement.md), with the cases in `tests/cases/`, a
  prototype of the table in `proto/decider/` and the evaluator in `proto/measure/`.
- **Found while measuring:** the prototype followed an earlier draft of 0006, and the labels an
  earlier vocabulary than 0006's ids, so the normalized level was added after the first run;
  neither the table nor the labels changed after it. The 104 cases are now spent. The typed data
  they found missing goes to `0008`.
- **Not decided:** whether a model may receive what kurita derives (0006 point 12), and whether
  `D002`, `D003` and `D005` need R5 and R6 too.
- **Follow-ups of the first session, closed here:** the labelled cases and the decider ADR are
  `tests/cases/` and 0007. In the same change, 0006 records 0007's amendment in `Update
  2026-11-24` paragraphs, and the README, `AGENTS.md`, the Security policy, the architecture page,
  `ARCHITECTURE.md` and the changelog name 0007 where they said the decider had no ADR.

## Later the same day: the contract with kausa

The request: write kurita's half of the contract with kausa, as decided after a review of two
complete designs, without redesigning it. kausa's half, its ADR 0028, is written at the same time
in kausa.

- **Proposed, not accepted:** [0008. Read kausa's incidents from an immutable Incident that only
  kausa writes, and record every outcome in an immutable Remediation that only kurita writes,
  whose create is the claim](../adr/0008-contract-with-kausa.md). Acceptance needs its bars
  measured on the Raspberry Pi cluster and in kind, and kausa's ADR 0028 accepted. 0006 records
  what 0008 would change in `Update 2026-11-24` paragraphs, each in effect only on acceptance; the
  README, `AGENTS.md`, the Security policy, the Architecture page and the documentation index say
  that the contract is proposed in 0008.
- **Decided by the maintainer before writing:** kausa's webhook `v2` is amended before its first
  release, so the remediation message is `v2`; and the change check of 0006 point 4 compares the
  ReplicaSet's revision and UID for `D001` to `D005`, and the generation and revision for `D014`.
- **Found while writing 0008:**
  - 0006 point 4 says "kausa keeps both" the generation and the revision of a Deployment; kausa
    keeps them only while its rollout rule (`D014`) matches, so for `D001` to `D005` they come
    from the sample Pod's ReplicaSet instead.
  - kausa's ADR 0027 is `proposed` on kausa's `main`; the change that accepts it, with the
    figures 0008's costs start from (1,336 bytes an entry, 1.30 MiB a full queue), was not merged
    that day. The text of 0027's points 3 and 10 still has its prototype's 1,583 bytes an entry,
    not the 1,336 pinned by kausa's test; 0008 uses 1,336.
  - The resident memory of a full fact queue with incidents on comes out at about 1.82 to 1.88
    MiB, computed from the prototype's ratio of measured to computed memory, under kausa's 2 MiB
    bar.
  - Editors of kausa's namespace can read its webhook Secret and post to the receiver directly.
    It is true without this contract, and 0008's trust statement says so.
- **Not changed:** 0007, whose point 7 list 0008 answers in its point 11; and the CHANGELOG,
  since nothing a user can notice changed. The Architecture page's "What has to exist first" was
  left at first and corrected in review: the machine-readable Incident is kausa's ADR 0028, not
  0027, and the record of a remediation is kurita's Remediation, not a kausa item.
- **Changed in review,** each towards proposing less, refining the chosen design:
  - **The cap of 500 records is shared across namespaces.** As first written, the sweep evicted
    the oldest past the cap, so a tenant with about 600 incidents could push out another
    namespace's records still inside the 6-hour window, and the next term would rebuild the budget
    without them. A first fix, a rule read at the start of a term, could be defeated by deleting
    a single record, and was replaced in the second round: the sweep never deletes a record
    younger than 6 hours, and while 500 records exist kurita creates none. Retention can no longer
    widen the budget; the cost, 500 young records silencing kurita until the oldest passes 6 hours,
    is stated in 0008.
  - **The trust statement names what a writer of Remediations does outside its namespace:** forged
    records spend the next term's cluster budget, and, until the second round changed the sweep,
    could push genuine records out through the cap. The budget counts a record at its server-set
    `creationTimestamp`, not at `proposedAt`, which a writer sets.
  - **kurita decides an Incident only while it is younger than 6 hours,** because a claim can live
    less than its Incident (7 days against kausa's up to 30, or the cap), and an old Incident with
    no record would be decided again after a restart. What remains, one more decision for each
    record deleted while its Incident is younger than 6 hours, is in the trust statement.
  - **The reader roles:** the first text said no verb was aggregated to `edit` or `admin`, which is
    false, since the built-in `view` aggregates to `edit` and `edit` to `admin`. Only read verbs
    reach them, and the `can-i` test checks the three roles.
  - **The change check compares for equality,** not "newer". kausa's owner cache is keyed by name,
    not UID, so after a delete and a recreate the cached revision can be higher than the live one,
    and the first text's claim that a stale value only pushes towards not proposing was false.
  - **Figures stated with too much certainty:** the Event latency is computed from measured
    totals; the bound on kausa's watch of remediations follows kausa's rate of Incidents, not
    kurita's budget; and that a metadata `get` gives the ReplicaSet's revision is hedged in the
    Context, as it already was under "Not verified".
  - **Decided in review:** the per-fingerprint window is keyed by namespace and fingerprint, since
    kausa's fingerprint is not cryptographic and hashes Event text; kausa reports a Remediation
    only for an Incident of the same namespace, which kurita relies on; the list at the start of
    a term skips Incidents already claimed, with a bar counting the creates after a relist; and an
    acting id needs the target's UID confirmed live, and for `D001` to `D005` a sample Pod still
    controlled by one of the Deployment's ReplicaSets.
- **Changed in the second round of review:**
  - **`delete-evicted-pods` is a candidate for no detection in v0.1,** and `D009` yields
    `needs-human{no-safe-action}` whatever the live list holds. The Incident carries a sample Pod,
    not the failing Pods, so 0008 departs from 0006 E1 and lists the Pods live; a live list holds
    Pods evicted before the incident, which could satisfy E3, so the first text's "`D009` still
    yields `needs-human{no-safe-action}`" did not follow without the rule.
  - **The residue of not comparing the generation for `D001` to `D005`** is stated: a scale other
    than to 0, and changes of `strategy`, `minReadySeconds`, `progressDeadlineSeconds` or
    `revisionHistoryLimit`, pass unflagged; none changes the Pod template the undo restores. The
    first text said the revision erred only towards not acting.
  - **The CEL rules bound `needs-human`'s reasons too,** which the first text left open to
    `not-reproduced` and `target-replaced`.
  - **Smaller corrections:** kausa's ADR 0028 is described as being written, not as an existing
    proposal; the 1.80 MiB of kausa's prototype is for the queue and the table of notified
    fingerprints together, in kind and on the Raspberry Pis, which did not measure the queue
    alone, so the upper ratio errs high; the
    rejected 3 MiB bar is in Alternatives; bar 8 is pass or fail and bar 6 is observational; how
    kausa looks its Incident up is left to its ADR.
- **Changed in the third round of review:**
  - **The deletion bound is complete:** a record deleted within the last hour also frees a slot in
    its namespace's and the cluster's hourly windows, so deleting up to 60 lets the next term
    propose up to 60 more in that hour.
  - **The sweep makes room at the cap,** 500 or more records, by deleting the oldest record older
    than 6 hours; "past the cap" read as more than 500.
  - **Where the 1.80 MiB was measured:** in kind and on the Raspberry Pis, for the queue and the
    table together; the Pis did not measure the queue alone.
- **Follow-ups:** the nine bars of 0008, the items it lists as not verified (the metadata read of
  a ReplicaSet's annotations, the watcher's page size, the `/status` behaviour, the CEL cost, and
  which live field gives E3 its time), and then the reference pages, the chart and the code.

## Later the same day: the decision core

The request: write the pure decision core of v0.1, a library that takes the typed facts of one
incident, kurita's typed live observations and the proposal budget, and returns one outcome of
0006's closed vocabulary, with nothing that reads a cluster and no change to the binary.

- **Done:** `src/decision/` in a new library target that the binary does not call. Each
  detection is dispatched to its own row type, whose variants are the only outcomes the row can
  give, so the compiler keeps each closed list; the guards can only stop with `none` or
  `needs-human`. The order is 0007's: the live check with the owner's identity, the change since
  detection, the budget, the row's candidates, `no-safe-action`. No input is free text, and
  there is no I/O and no clock. The input types are what ADR 0008 (proposed) specifies, not what
  kausa sends today.
- **Tested:** every row, rule and guard holding and failing, the missing-data cases, and a walk
  of 2,163,840 decisions that varies the incident, the live objects and the budget and checks
  each one against a table of allowed outcomes transcribed from the ADRs. For every proposal the
  walk recomputes the owner's identity, R1 to R6, E2 to E4 and the change since detection from
  the inputs, without using the preconditions the code recorded.
- **Found in review and fixed:** `D003` could name a healthy container with an old OOM kill, and
  an undo could be proposed after the incident's owner had been replaced. The core now names only
  a container the live check confirms as failing, and identifies the owner live, by UID, before
  any candidate. The walk now varies those cases.
- **Readings**, where 0006 or 0007 allowed two, the one that proposes less:
  1. `D002`, `D003` and `D005` keep the undo "if R"; only `D001`, `D004` and `D014` need R1 to
     R6 (0007).
  2. Every undo needs the two templates compared and something different, since a
     `rollout-undo` carries `differs`.
  3. The change since detection counts any difference, not only a newer value.
  4. The change check cannot run, so the row's undo is skipped, when kausa reports a failed owner
     or revision lookup, or a value to compare is absent. Two ReplicaSets sharing the top
     revision name no newest one, so the undo is skipped too.
  5. An object read by name (`D008`, `D012`, `D013`, `D014`) or a `regarding` without a UID is
     `needs-human{unconfirmable}`. A Pod that is gone is `none{target-replaced}`.
  6. A `D006` Pod without a failing readiness probe is unconfirmable, not "not reproduced": no
     typed field confirms a liveness or startup failure.
  7. `D008` reads only a Job that is its own owner; `regarding` does not unlock it while ADR 0008
     is proposed.
  8. On `D011`, `regarding` narrows the check to the one ReplicaSet it names; of another kind, or
     without a UID, it is unconfirmable.
  9. `D014`'s live check is kausa's signal (deadline exceeded, not paused, observed); R1 stays a
     precondition of the undo.
  10. A Pod's own detection follows kausa's precedence: `D003` or `D004` wins over `D001`.
  11. E2 needs the Pod's ReplicaSet listed and controlled by the incident's Deployment. E3 takes
      the Pods listed by that ReplicaSet's UID, where E1 says "by name", and leaves out every Pod
      tied at the latest time, Pods without a failure time, Pods newer than 600 s and future
      times. E4 fails above 20 Pods rather than trimming the list, which is sorted by failure
      time, then UID.
  12. C2 does not accept `FailedComputeMetricsReplicas`.
  13. The budget also stops `inspect`, and names `cooldown` when several limits apply.
  14. There is no opt-in input; `managed_by` is only passed through.
  15. A precondition is recorded only when it was evaluated.
  16. `D003` names only the first container with a limit that shows `D003` now by kausa's rule,
      and `D002` only a container waiting with `ErrImageNeverPull` whose policy is `Never`.
  17. On every Pod detection the live Pod's controller must be the one kausa saw: a Pod whose
      controller changed, or that has none, is `none{target-replaced}`, the outcome 0006 gives
      another UID. A Deployment owner is read by its UID, and the Pod's ReplicaSet must be listed
      and controlled by that UID; another UID or gone is `none{target-replaced}`, a failed read
      `needs-human{unreadable}`. `D011` reads a Deployment owner the same way.
  18. An owner of a kind kurita does not read, or without a UID, allows no acting candidate: the
      undo is skipped and only an `inspect` remains.
- **Follow-ups:** until ADR 0008 is accepted, the core keeps the reading that proposes less on
  `D008` with a controller and on E1's "by name"; when 0008 changes the `Incident` spec, the input
  types change with it. The core was not measured: the numbers of 0007 are the prototype's. The
  walk checks proposals only, so a change check that stopped comparing the newest ReplicaSet is
  caught by the targeted tests, not by the walk.
