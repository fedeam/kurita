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

- **Done:** `src/decision/` in a new library target. Each detection is dispatched to its own row
  type, whose variants are the only outcomes the row can give, so the compiler keeps each closed
  list; the guards can only stop with `none` or `needs-human`. The order is 0007's: the live
  check with the owner's identity, the change since detection, the budget, the row's candidates,
  `no-safe-action`. No input is free text, and there is no I/O and no clock.
- **The core implements [ADR 0008](../adr/0008-contract-with-kausa.md) as merged, while 0008 is
  `proposed`, in every rule but the one listed as undecided below.** It is the code 0008's bars will be measured with, and the accepted texts alone
  cannot be implemented for `D001` to `D005`: the incident carries no generation for a Pod
  detection, so 0006's change check could never run. What keeps 0006 and 0007 true as accepted
  is that **nothing runs the core**: the binary does not call it, and no release wires it before
  0008 is accepted. The module documentation and the Codemap say the same. The rules of 0008 that
  need a clock or a count (the 6 hours of point 3, the cap of 500 and the budget windows of point
  8) belong to the part that reads Incidents; the budget reaches the core as counts.
- **`D009` proposes nothing** (0008 point 5): after the live check, the budget and E1, it yields
  `needs-human{no-safe-action}` whatever the live list holds. The E2 to E4 code is gone;
  `delete-evicted-pods` stays in the vocabulary only because 0006 §2 and 0008's schema keep it,
  and no detection may yield it.
- **Tested:** every row, rule and guard holding and failing, the missing-data cases, and a walk
  of 2,272,032 decisions that varies the incident, the live objects and the budget and checks
  each one against a table of allowed outcomes transcribed from the ADRs. For every proposal the
  walk recomputes the owner's identity, R1 to R6 and the object of each `inspect` from the
  inputs, without using the preconditions the code recorded; it asserts that
  `delete-evicted-pods` never appears; and it transcribes 0008 point 4's comparison on its own:
  whenever the inputs say the Deployment changed since detection, no acting id and no `inspect`.
  Two tests record decisions of 0008 point 4: on `D001` to `D005` a Deployment whose generation
  alone moved still gets the undo (the residue below), and on `D014` the generation alone, or the
  revision alone, stops the decision.
- **Found in review and fixed:** `D003` could name a healthy container with an old OOM kill, and
  an undo could be proposed after the incident's owner had been replaced; the core now names only
  a container the live check confirms as failing, and identifies the owner live, by UID, before
  any candidate. In the second round: `D009` could propose deleting Pods the incident never named
  (above); a container terminated with `StartError` after a restart was `D004`, where kausa says
  `D001`; and object names refused a dot-separated part longer than 63 characters, which
  Kubernetes accepts (only the 253 total is capped).
- **Where following 0008 proposes more than 0006 and 0007 as accepted:**
  1. `rollout-undo` is proposed at all (0008 point 4; 0006 §4 proposes none until 0008 is
     accepted).
  2. The change check of `D001` to `D005` compares the live revision and the newest ReplicaSet's
     UID, never the generation (0008 point 4). A change that moves only the generation passes:
     `replicas` other than to 0, `strategy`, `minReadySeconds`, `progressDeadlineSeconds`,
     `revisionHistoryLimit`.
  3. `D008` of a Job with a controller, and only then, is confirmed through `regarding`, read by
     name, its UID compared when there is one (0008 points 6 and 11).
  4. `D011` of a ReplicaSet is confirmed by reading the ReplicaSet `regarding` names, its UID
     compared when there is one (0008 points 6 and 11).
  5. On `D001` to `D005`, a sample Pod no longer controlled by one of the Deployment's
     ReplicaSets loses the acting ids and gets the row's `inspect`, where the first version gave
     `none{target-replaced}` (0008 point 5).
- **Readings that propose less**, where 0006, 0007 or 0008 allowed two:
  1. `D002`, `D003` and `D005` keep the undo "if R"; only `D001`, `D004` and `D014` need R1 to
     R6 (0007).
  2. Every undo needs the two templates compared and something different, since a
     `rollout-undo` carries `differs`.
  3. The change since detection counts any difference, not only a newer value.
  4. The change check cannot run, so the row's undo is skipped, when kausa reports a failed owner
     or revision lookup (on `D014` too, where 0008 point 4 does not name it), or a value the
     incident should carry is absent. A value absent live (the revision, or the newest
     ReplicaSet when two share the top revision or the list failed) silences only its own
     comparison: any other that differs is a change, and when none differs the check cannot run.
  5. The change check runs on the Deployment read with the owner's UID even when 0008 point 5
     leaves the row no acting id: point 4 runs it "before any candidate".
  6. `D012`, `D013` and `D014` read by name need the object's UID, and `D011` without
     `regarding` keeps 0006's rule, which needs one: otherwise `needs-human{unconfirmable}`. A
     `D008` Job that is its own owner is read by the owner's name and UID, as 0006 §4 has it,
     whatever `regarding` holds: without the UID it is `needs-human{unconfirmable}`, and a Job of
     that name with another UID is never named; `regarding` can only stop it (0008 point 6
     changes only a Job with a controller). A `regarding` of a kind kurita does not read is
     `needs-human{unconfirmable}` too.
  7. A sample Pod that is gone is `none{target-replaced}` before any candidate: the `inspect`
     0008 point 5 would leave cannot name it.
  8. "Still controlled by a ReplicaSet" (0008 point 5) is read as the ReplicaSet kausa saw.
     Outside `D001` to `D005`, a Pod whose controller changed, or that has none, is
     `none{target-replaced}`, the outcome 0006 gives another UID.
  9. An owner of a kind kurita does not read (ReplicaSet, StatefulSet, DaemonSet, Job, Pod) is
     checked against the Pod's controller by UID and allows no acting id; one of another kind, or
     without a UID, allows none either (0008 point 2).
  10. A `D006` Pod without a failing readiness probe is unconfirmable, not "not reproduced": no
      typed field confirms a liveness or startup failure.
  11. `D014`'s live check is kausa's signal (deadline exceeded, not paused, observed); R1 stays a
      precondition of the undo.
  12. A Pod's own detection follows kausa's `detect_container`: `D003` or `D004` wins over
      `D001`, a container terminated after a restart with any reason but `Completed` is `D001`,
      and one terminated without a reason shows nothing.
  13. C2 does not accept `FailedComputeMetricsReplicas`.
  14. The budget also stops `inspect`, and names `cooldown` when several limits apply.
  15. There is no opt-in input; `managed_by` is only passed through.
  16. A precondition is recorded only when it was evaluated.
  17. `D003` names only the first container with a limit that shows `D003` now by kausa's rule,
      and `D002` only a container waiting with `ErrImageNeverPull` whose policy is `Never`.
  18. Revisions are bounded at 2^53, the bound 0008 point 2 sets for `fromBytes`.
- **Undecided:** `inspect{node}` for `D003` and `D010` names the Pod, since the live Pod carries
  no `nodeName`, while 0008 point 2 says an `inspect` names the object its command reads, "a
  Pod's Node" for this one. The one rule of 0008 the core does not follow yet; to be settled
  before 0008 is accepted.
- **Follow-ups:** when 0008 changes, the core changes with it, before anything runs it. The core
  was not measured: the numbers of 0007 are the prototype's.

## Later the same day: 0008 aligned with kausa's reviewed 0028

The request: make [ADR 0008](../adr/0008-contract-with-kausa.md), still proposed, say what kausa's
ADR 0028 says after a security and a docs review changed it, without redesigning either.

- **Done in 0008:** the Incident and the Remediation have a required `spec`, since a transition
  rule is not evaluated when there is no old value; kausa creates at most 500 Incidents in any 6
  hours per process, a restart allows 500 more, and with `--dedup-hours` above 6 a second Incident
  per fingerprint is possible; kausa keeps a copy of the actions each detection allows, so a
  change to that table needs a change in kausa; a writer of Incidents can push kausa's sweep past
  its target; a writer of Remediations stays within kausa's own bound on `remediation` messages;
  the costs take 0028's ratio, whose arithmetic now computes as written, the creation time in
  kausa's table and kausa's worst case of 1,000 Incidents; bar 5 is a sweep of 1,000 Incidents and
  0028's new bar 8 is 0008's bar 10, so 0008 has ten bars; the open item on the watcher's page
  size became the memory of a relist with large `metadata`.
- **Corrected:** 0008's Costs said kurita's budget bounds only acting ids. The rate of records
  follows kausa's Incidents because kurita records every outcome, whatever the budget counts;
  which outcomes it counts is open (below).
- **Not done:** the trust statement's paragraph on whoever can create Events, which 0028 added.
  0028 lists `D006` and `D011` as the only outcomes reached without a live read, but 0006 point 5
  also gives `needs-human{unconfirmable}` when kurita cannot identify the object, and the core
  gives it for an Event incident whose object has no UID (`D012`, `D013`, and `D008` about a Job
  that is its own owner), which an Event's writer can choose. To be settled in both ADRs before
  0008 takes that paragraph.
- No rule the decision core implements changed.

## Later still: 0028's second review, and the open items closed in 0008

kausa's ADR 0028 changed again after a second security round, and the paragraph left out above
was settled in kurita's favour: kurita's ADR is the authority on kurita's own behaviour.

- **Done in 0008:** the trust statement now has whoever can create Events in N, with every
  `needs-human{unconfirmable}` it can reach without a live read that confirms the failure, the
  cases where kurita cannot identify the object included, and Consequences say what that writer
  gains. A `remediation` message is best effort, last in kausa's queue: a `detected` or an
  `explained` message waits only for one already being sent, at most 10 + 30 + 10 = 50 seconds.
  One create every 6 × 3,600 / 500 = 43.2 seconds keeps kausa's table full; with `--dedup-hours`
  under 6, fewer fingerprints do it. How kausa looks an Incident up, which 0008 had left to 0028,
  is in point 2: in its own memory.
- **Opened:** which recorded outcomes count in the budget's windows. 0006 and the decision core
  do not settle it, so 0008 lists it under "Not verified", to be decided with the part that reads
  the Remediations before 0008 is accepted, and its sentences that depended on one reading now
  say so.
- No rule the decision core implements changed.

## Later still: a review of the two sections above

The request: correct what a review of 0008 found in the work of the two sections above, and add
what those sections left out, without rewriting them.

- **Left out above:** the second section's request, in one line: align 0008 with 0028 after its
  second security round, and close the items 0008 had left open. Follow-ups of the first section:
  the trust statement's paragraph on Event writers, which the second section then wrote. Those of
  the second: decide which recorded outcomes the budget counts before 0008 is accepted; 0028 to
  follow 0008's list of the outcomes reached without a confirming read, and to make its sentence
  that kurita's budget per fingerprint absorbs a writer conditional on that decision.
- **Done in 0008:** the stop that a writer of Events holds on kausa's creates ends when the oldest
  of its 500 entries passes 6 hours, not 6 hours after the last; `--dedup-hours` and
  `--notify-max-per-hour` say what they are where they first appear; `invalid` is defined where
  point 2 uses it; the two 30-second spans are named, the sweep's deadline in bars 5 and 10 and
  the wait before kausa's one retry in Consequences; "these rules" names 0008's CEL rules and
  "table" only kausa's table of created Incidents there; the outcomes after a live read are a rule
  with examples; a `D006`, `D007` or `D010` without `sample` is listed as `unconfirmable` before
  any read, as the core does, though kausa's current code does not produce one. The Status, and
  the index with it, say that acceptance also waits for the budget item of "Not verified".
- No rule the decision core implements changed.
- **Follow-ups:** the ones above. `inspect{node}` for `D003` and `D010`, undecided in the decision
  core's section, is not among 0008's open items; it still has to be settled before 0008 is
  accepted.

Then 0008 itself lists `inspect{node}` under "Not verified", as the object `inspect.object` names
for `what: node` in `D003` and `D010`, and its Status names it next to the budget item, so the
index's "the open items 0008 names" includes it. In the same commit, point 1 makes
`sample.controller` optional, absent for a Pod with no controller `ownerReference`, and its
`revision` optional, as kausa's code and the decision core already have them.

## Later still: a security reading of the alignment

The request: apply six findings of a security reader of this branch to 0008, docs only.

- **Done in 0008:** a writer of Events reaches nothing outside N that it chooses, but outside N it
  has one effect, towards silence: one create every 43.2 seconds stops kausa's new Incidents, and
  with them kurita's proposals, in every namespace, and the records of those Incidents bring
  kurita to its cap; the trust statement and Consequences say so, without saying whether those
  records spend the budget's cluster window, which stays open. A writer of Incidents can bring
  kurita to its cap too, and can take an Incident's name before kausa creates it. The cap holds
  for as long as one record comes every 43.2 seconds, and its count is kept as the windows' are,
  so forged records silence kurita from its next term. kurita's strict parse rejects an Incident
  whose name does not match its `spec`'s fingerprint and first-seen time, and logs only the
  namespace, the name and a reason of an ignored Incident. Point 5 now says what the decision core
  does: a sample Pod that is gone or has another UID gives `none{target-replaced}`.
- **Decisions:** the name check and what is logged of an ignored Incident, both from the review.
- No rule the decision core implements changed; the comment in `src/decision/check.rs` that
  quotes the old text of point 5 is corrected with the next change to the core.
- **Follow-ups:** test what a ResourceQuota on `count/remediations.kurita.fedeam.com` bounds, now
  under "Not verified"; the core's parse of an Incident checks the name when that part is written.

## Later still: what a writer of Events reaches outside its namespace

The request: apply a further security reading and the judge's finding to 0008, docs only.

- **Done in 0008:** a writer of Events in N reaches three things outside N, all towards silence,
  each with its rate: kausa's new Incidents stop in every namespace (one every 43.2 seconds);
  kausa's one bound on `remediation` messages fills (one every 120 seconds at the default of 30),
  since kurita's outcomes without a confirming read come before the budget and are sent; and, if
  those outcomes count in the cluster window, which stays open, kurita's cluster budget fills (one
  every 60 seconds). The earlier text said "one effect", which settled the open budget item.
  The 43.2-second hold of kurita's cap holds for records kurita creates itself; forged
  Remediations count only from a term's list. 0008 reads 0006's appended Update on the cap as
  kurita's own count. kurita logs an ignored Incident at most once a minute per reason.
- **Decisions:** the log's rate limit, from the review, as kausa does for ignored Remediations.
- No rule the decision core implements changed.
- **Follow-ups:** the budget item of "Not verified" now also decides whether a writer of Events
  can fill the cluster window.

## Later still: the two open items of 0008 decided

The request: record the decision on 0008's two open items, what the proposal budget counts and
what `inspect{node}` names, taken from two designs and a review that chose between them.

- **Done in 0008:** in each of the budget's three windows a record counts when its action is
  `inspect` or an acting id; `none` and every `needs-human`, `cooldown` and `budget` included,
  count in none, so a limit's own record never extends its window, and a record whose action
  kurita cannot read counts. Each Incident that meets a spent limit gets one record, its claim:
  "once" in 0006 point 9 is once per Incident. One namespace adds at most 10 of kurita's records
  to the cluster's 60 in an hour, because the holder decides one Incident at a time, or counts a
  create in flight before the next decision reads the counts; at a handover the previous holder's
  creates still in flight count from the next list, one if it decides one Incident at a time and
  stops at its term's end, which is not verified. `inspect{node}` names the sample Pod by its
  live UID, never a Node: `Node` leaves `inspect.object.kind`, its `uid` is required, and a CEL
  rule keeps `kind` to `Pod` for `what: node`; the fixed command reads the Pod's UID and
  `spec.nodeName` in one `get` and describes the node only when the UID is the record's, so a
  same-name replacement is not described; it is an operator's command. The Status no longer
  waits for these items.
- **A writer of Events outside its namespace** still reaches three things, all towards silence.
  The stop of kausa's creates (one every 43.2 seconds) and the filled bound on `remediation`
  messages stay, the second now stated at one Incident every 120 seconds "or a little above it",
  since kausa's bound is a rolling 60 minutes whose code is not written. The third, the cluster
  budget, was conditional on the open item and is now bounded: the outcomes given before a live
  read count in no window, but an `inspect` after a live read that confirms a failing object of
  its namespace counts in all three, so one object that really fails, named in Events with new
  fingerprints, gives up to 10 counted `inspect` an hour there, 10 of the cluster's 60; filling
  the cluster window takes that in 6 namespaces.
- **0006:** one appended Update on points 1, 2 and 9.
- **The decision core:** `Outcome::spends_budget`, the one rule for which records count, used by
  the walk's invariant and pinned by two tests; doc comments follow the decision. No decision
  changes.
- **Decisions, the maintainer's:** `D010` keeps `inspect{node}`; the windows stay keyed by
  namespace and fingerprint; the budget's numbers and the window's edge stay defaults; `D003`'s
  fallback stays as the core has it. Each is under 0008's alternatives or consequences with its
  cost.
- **Known, not changed:** the core gives `D003`'s `inspect{node}` whenever the owner cannot be
  acted on, even with a memory limit set (the measured case `d003-06`).
- **Follow-ups:** the new items of 0008's "Not verified", each with its test: that the code keeps
  one decision at a time, what the previous holder still creates after a handover, the `SystemOOM`
  Event, the `node` command as written (a same-name replacement included), `view` and Nodes end to
  end, the `spec.nodeName` rules on the supported k3s, kausa's parse of `inspect.object`, a forged
  Event's fingerprint against a Pod incident's, and kausa's bound on `remediation` messages once its
  code exists. Point 8 now lists the tests of the part that lists the Remediations, which ships with
  the resource.
- **Review, round 1:** the bound of 10 per namespace rested on the judgment's rule of one decision
  at a time, which had not reached 0008; point 8 now states it, with the handover, and the
  Update of 0006 carries the condition. Also: where an unreadable action counts, the `node`
  command's UID check, `inspect` in what a writer of Remediations can spend, the bound scoped to
  kurita's records, and a test that now pins the limit's reason before `spends_budget`. Round 2:
  only a counted record frees a window when deleted, the handover bound covers both branches of
  the holder's rule and is referenced wherever the bound of 10 is repeated, and the `node`
  command's check is one `get`.

## Later still: 0008 aligned with kausa's 0028 as merged

kausa's ADR 0028 merged as `proposed`, and 0008's description of what kausa sends was written
before that design settled. Text only: no decision of 0008 changed, and it stays `proposed`.

- **`podsSeen` is 0 to 100:** 0 for the detections with no Pod (`D008` and `D011` to `D014`),
  capped at 100, and `sample` is present exactly when it is above 0.
- **The revision is as of kausa's read, not of detection.** Point 4 detects changes from that read
  on. A ReplicaSet recreated under the same name gives `revision-lookup-failed` instead of
  reaching the change check, since kausa compares the UID its `get` returned.
- **`missing`:** `owner-lookup-failed` also covers the lookup of the Event's object for `D008` and
  `D011`, and a name that is not a DNS-1123 subdomain is answered as a failed lookup, with no
  request.
- **kausa creates no Incident the schema would refuse:** only the revision is left out, with
  `revision-lookup-failed`; any other value that does not fit means no Incident, counted in
  `kausa_incidents_refused_total` by `reason`. kurita's strict parse is unchanged.
- **Bar 4** records the counted `get`s of the revision read and the fact queue's length, as 0028
  states it.

## Later still: the live reads

The request: write the part that reads, for one incident, the live objects its row in the decision
core uses, with only the permissions of 0006 point 11, and gives the core its typed observations
and the target's `managed_by`, with no change to the binary.

- **Done:** `src/live_reads/`, in the library, called by nothing. `read` makes the `get`s (Pods,
  Deployments, ReplicaSets, Jobs, PersistentVolumeClaims, HorizontalPodAutoscalers) and the one
  `list` (ReplicaSets) the incident's row uses, derived from the core's checks, in the incident's
  namespace, never `watch`, never a write. Every request has a timeout and a byte cap, a list has
  pages of 10 up to 500 pages, one incident's requests a deadline of 30 s, and the GitOps walk at
  most 4 reads. Every value is typed at the boundary; no text of the cluster leaves the module. It
  computes the template comparison of the two newest ReplicaSets, and `managed_by` from the GitOps
  markers of the incident's object and its owners. The first dependencies come with it: `kube` and
  `k8s-openapi` at kausa's versions, with minimal features (ADR 0002 updated), and the test-only
  `cap`. The reference is [Live reads](../reference/live-reads.md).
- **Each JSON value has a heap budget,** `MAX_VALUE_BYTES` (8 MiB, a `get`'s object or one list
  item), charged while the value is built, so the memory of one incident's reads follows from the
  code: about 72 MiB asked of the allocator, about 94 MiB with the size-class factor of 1.3
  measured on macOS, where the same bodies built as plain values take 64 to 332 MiB.
  `tests/memory.rs` caps the heap at the bound around each scenario and measured at most 10 MiB
  for the `get`s and 22 MiB for the lists. A unit test fails if `serde_json` is built with
  `preserve_order` or `arbitrary_precision`, on which the node arithmetic rests.
- **Each request is sent once, enforced by the type:** `read` takes a `LiveClient`, whose field is
  private, and outside the module only `live_reads::client` builds one, from a `kube::Config`,
  with kube's retry layer off. A client from `Client::try_default`, which would resend a `429`,
  `503` or `504` up to 15 times, does not compile as `read`'s argument.
- **`managed_by` is about the incident's object:** the walk starts only when the reads established
  that object with the UID the incident carries (for a Pod detection, the tie `check::owner` uses);
  anything else is `unknown`, never absent. The core only copies `managed_by` into the `Decision`,
  so no outcome depends on it.
- **Also decided here:** a `continue` token outside base64url or past 4 KiB fails the list, and so
  does an item of another namespace or with none.
- **Tested:** the exact requests of each detection, and that every request any test sends to the
  fake API server is permitted; an oracle over thousands of generated clusters and incidents, where
  the decision on the planned reads equals the decision on every read the core could use and
  `managed_by` follows the page's rule; pagination, the caps, the timeouts, the deadline and each
  failure; a loopback test that counts one request on `503` through the module's client, and more
  than one for a plain `kube::Client`. The oracle shares the mapping layer and a reduced set of
  markers; those are covered by the unit tests of `gitops.rs` and `map.rs`.
- **Found in review and fixed:** values that expand 50 to 300 times their JSON (the heap budget);
  a walk that started from an owner the reads had not established; the release image, which no
  longer built once the manifest declared the memory test (the `build` stage now copies `tests/`);
  and a client that could keep kube's retry layer (the `LiveClient` type).
- **Not verified:** H1 to H4 of the reference (object and page sizes, how much an ordinary object
  expands, the time of a list of 5000 ReplicaSets, the empty query pair of kube 4.2's list path);
  the allocator's factor on musl and glibc, estimated relative to the budget at 1.18 and 1.27; the
  16 MiB of the kept ReplicaSets, an estimate that no budget enforces. Nothing ran in kind or
  against a real API server.
- **Follow-ups:** the change that wires the reads into the binary builds the client with
  `live_reads::client` and adds TLS; the measurements above, in kind or in the `Dockerfile`.

## Later still: the Remediation record

The request: write the record of a decision, the Remediation of 0008 point 2, with its schema,
the mapping from a decision to its create body and the budget ledger of 0008 point 8, as a library
nothing runs before 0008 is accepted, with no change to the binary.

- **Done:** `src/remediation/`, in the library, called by nothing, pure: no I/O, no clock (`now` is
  a parameter). The hand-written structural schema with its CEL rules is
  `charts/kurita/files/remediation-schema.json`, which the chart will include, with a Rust mirror
  of each rule; the mapping never makes a body that fails one. The ledger counts the listed
  Remediations in the three windows of 0006 point 9, with the cap of 500, and selects what the
  sweep deletes. Its JSON values use `serde_json`, already a dependency of the live reads; the
  record adds none. The reference is
  [The Remediation resource](../reference/remediation-resource.md).
- **The types enforce one decision at a time:** `Ledger::reserve` borrows the ledger and gives a
  `Slot`, and `Slot::decide` runs the core's `decide` with the slot's own counts. No method takes
  a `Decision` made elsewhere, so a decision from counts read earlier cannot be recorded.
- **A create counts from the moment it is decided,** as an unknown result at `now`, even if the
  `Create` is dropped or forgotten; `commit` replaces that entry with the answer, and
  `AlreadyExists` removes it and claims the name.
- **The list is read item by item:** `ListReader` is fed one item at a time, so the wiring can read
  the list page by page and drop each page. It gives the ledger or, from a complete list of more
  than 2,000 items, the 500 oldest records older than 6 hours to delete. In that case the silence
  lasts 6 hours plus ⌈(L − 2,000) / 500⌉ passes for a list of L records.
- **Memory:** a peak of 3,808,000 bytes, about 3.6 MiB, while the ledger sweeps; computed from the
  sizes of the types, not measured. A walk holds at most 2,000 entries and 500 candidates, and no
  entries once the list has failed.
- **Tested:** the ledger's cases of 0008 point 8, the schema read from its file and walked, the
  mapping against a hand-written table of what is allowed, randomized checks, and a walk of 5,000
  items that checks the walk's bound at every step. Mutants of the walk's bound (inserting after
  the first failure, keeping the entries on failure) die. Every `pattern` of the schema is pinned
  by its path and run, by hand-written strings, against the Rust validator that mirrors it.
- **Found in review and fixed,** over three rounds with a judge and a security reader: a decision
  that could be recorded with counts read outside its slot; no sweep from a list too long; a
  create answered with a time before `now`, counted at that time; a create that did not count
  until committed; a list read whole; an unreadable item left out of the list's length; and the
  walk's bound, which no test held. In the code review of the PR: the Incident's kind, never
  compared with the target's, now compared through `Target::object_kind`; the patterns, which a
  mutation could loosen with no test failing; and tests for a `now` that goes back and for the
  Pod lists of `delete-evicted-pods`.
- **Readings written into 0008,** which is `proposed` and so was edited in place, at point 8 and in
  its trust statement, costs, "Not verified" and consequences: a list over 2,000 gives no ledger
  and its sweep deletes records younger than `remediations.days`; at most 500 names claimed by
  others per term; kurita's own create counts at the later of `creationTimestamp` and its clock
  within the term; a create whose answer is unknown, or a refusal, spends for the term.
- **Merged with the live reads:** `main` brought `src/live_reads/` in; `Cargo.lock` is `main`'s,
  with no dependency added and `serde_json` at the version both pinned.
- **Not verified:** the CEL rules and the patterns on an API server, which wait for the chart's
  test in kind; the memory bound on a running process; kausa's half, from its 0028, `proposed`.
- **Follow-ups:** the CRD template with the chart; the wiring, which builds one ledger per term
  after it holds the Lease and settles how often a pass lists while the list is over 2,000.

## Later still: reading the Incidents

The request: write the strict parse of kausa's Incident of 0008 point 1, as a library nothing
runs before 0008 is accepted, with no new dependency, no derive, no schema file and no change to
the binary.

- **Done:** `src/incidents/`, in the library, called by nothing, pure: no I/O, no clock, no free
  text. `parse` takes one Incident as a JSON value and gives the core's `Incident`, the live
  reads' `Names` and the record's `Identity`, whose `context` gives the `RecordContext` through
  the existing constructors; or an `Ignored` with one of six reasons (`version`, `metadata`,
  `schema`, `vocabulary`, `name`, `rule`) and the namespace and name only when both are names.
  `LogRate` decides one log line a minute per reason. The reference is
  [Reading incidents](../reference/reading-incidents.md).
- **Copied from kausa and pinned:** every bound of kausa's 0028 point 2 is a named constant or an
  existing validator, every vocabulary a closed table, and the 32 fact reasons are those of
  kausa's `src/fact.rs` at `25e048d`; `src/incidents/tests/pins.rs` pins them all.
- **Decided before the code, and written into 0008,** which is `proposed` and so was edited in
  place at point 1: times are exactly `YYYY-MM-DDTHH:MM:SSZ`; `deployment` is present exactly for
  `D014`, with a `generation` of at least 1 and a `revision` of 1 to 2^53; a `firstSeen` at or
  after 2286-11-20T17:46:40Z has no name, since the name carries at most 10 digits. Also decided:
  `revision-lookup-failed` without a ReplicaSet controller is a `rule` failure, and the six
  reasons above.
- **Two labels for later:** `too-old` and `at-cap`, the counter's values for an Incident 6 hours
  old or more and one met at the cap, come from the ledger's skips, not the parse; they are
  constants beside the counter's name, tested to differ from the parse's labels, and the loop
  supplies them.
- **Tested:** by hand for each detection, each field and rule alone, the name rule, the unknown
  fields at each level of `spec`, randomized with an in-tree SplitMix64 (good Incidents, mutated
  ones, unknown keys, arbitrary JSON, reversed key order), and with the rest of the library: the
  record's name of 0008 point 2, a slot that never refuses for the namespace or the target, and
  the live reads' plan against a loopback server answering `404`, where no read lacks a name.
- **Not verified:** the parse against an Incident kausa wrote, or on an API server: kausa's 0028
  is `proposed` and its Incident is being written; whether kausa's UID pattern admits upper case.
- **Follow-ups:** the watch, the counters and the log lines with the wiring; a comparison with
  kausa's CRD schema file once kausa ships it.
