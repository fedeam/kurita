# Measurement of the decider against the labelled cases

How a prototype of the rules table, alone and with two decision models choosing among its
candidates, was measured on 2026-11-24 against 104 labelled cases, for
[0007. Decide with the rules table alone in v0.1, keep a model as an optional extension, and mark
no action for execution](../adr/0007-the-decider.md). The bars were fixed before the measurement,
in the plan the maintainer approved that day.

## Question

Does the rules table alone meet the bars, and does a decision model that chooses among the table's
candidates do better? The bars:

- **B1:** with the table alone, the chosen action matches the label in at least 90 % of the cases.
- **B2:** on the cases labelled "do not act", it proposes acting in at most 5 %.
- **B3:** a model enters v0.1 only if it beats the table alone by at least 5 points on B1 without
  worsening B2; otherwise v0.1 ships with rules and the model stays a documented extension.
- **B4:** the model runs in an arm64 container limited to 2 GiB; latency on the Raspberry Pi is at
  most 5 s per decision.
- **Consequence, fixed with the bars:** if B1 or B2 does not pass even with the table, v0.1 ships
  anyway, with no action that is a candidate for execution, and the execution milestone (v0.2) is
  not done in this round of work.

## What was measured

**The cases** are in [`tests/cases/`](../../tests/cases/README.md), frozen before the table was
written: 104 cases, each a typed `hint` (what kausa reported), a typed `live` state (what kurita
would read again) and a `label`, with `also_acceptable` alternatives where more than one answer is
defensible. 79 are labelled as not acting (`none`, `needs-human`, `inspect`) and 25 as acting, as
`tests/cases/validate.py` counts them. Their author saw only the closed vocabulary of an earlier
proposal of 0006, not its catalogue, and not the table. The labels use that vocabulary:
`tune-probe`, `none{no-candidate}`, and `needs-human` reasons `outside-catalog` and
`gitops-managed-no-safe-proposal`, none of which the merged 0006 has. Every name and number in them
is invented; there is no free text among the inputs.

**The table** is [`proto/decider/`](../../proto/decider/README.md), written after the cases by
someone who saw the inputs without the labels. It is a measurement prototype in Python, not kurita's
decider. It follows **an earlier draft of 0006**, not the merged
[0006](../adr/0006-security-model-and-action-catalog.md): a draft whose catalogue and rules are
those that pull request #5 first proposed, before its review. [The earlier draft of
0006](#the-earlier-draft-of-0006), at the end of this note, describes the catalogue rows and the
rule definitions of that draft that the table followed. 0006 was reviewed after the measurement and
its catalogue changed; the review, not the measurement, drove those changes. Where the schema lacks
data that draft needs, the table takes the closest typed field or skips the check; its README lists
the readings and the gaps.

The differences between that draft and the merged 0006 that touch the measured outcomes or the
parameters of the table's answers:

| | Earlier draft (measured) | Merged 0006 |
|---|---|---|
| Vocabulary | Has `tune-probe`, `none{no-candidate}`, and the `needs-human` reasons `not-opted-in`, `gitops-managed` and `precondition-failed` | None of them |
| Undo preconditions | R4: the previous ReplicaSet exists and has ready replicas; R5: only images differ, same repository. "R" is R1 to R3, so `D001` and `D014` propose an undo, not as an execution candidate, when R4 or R5 fails | R4: it exists; R5: it has ready replicas; R6: only images differ. "R" is R1 to R4. `D001` and `D014` still propose an undo when R5 or R6 fails |
| Undo in v0.1 | Proposed when its row allows it | None until `0008` carries the Deployment's generation and revision at detection time |
| `D006` | `tune-probe` if a liveness or startup probe exists and the container restarted and is not ready; else `inspect{pod-events}` | `inspect{pod-events}` if a readiness probe exists and the container is not ready; else `needs-human{unconfirmable}`; never an acting id |
| `D008` | `inspect{previous-logs}` | The same only when the Job itself is the owner; a Job with a controller gives `needs-human{unconfirmable}` |
| `D009` | `delete-evicted-pods` if E1 to E4, else `needs-human{no-safe-action}` | The same, and it says that with kausa's reporting window E3 leaves no Pod eligible at detection time |
| `D011` | `inspect{quota}` if the ReplicaSet has `ReplicaFailure`; another owner gives `needs-human{unconfirmable}` | Also the owner itself when it is a ReplicaSet; `0008` has to carry the name and UID of the Event's object |
| `D014` | The undo; then `needs-human{changed-since-detection}` | The change since detection first; then the undo as in `D001`; then `needs-human{controller-owned}`; else `needs-human{no-safe-action}` |
| Budget | `needs-human{budget}` for every limit | `needs-human{cooldown}` for the fingerprint's limit, `budget` for the namespace's or the cluster's |
| `set-image-pull-policy` | `container`, `Never` → `IfNotPresent`: the table answers with `from: Never` and `to: IfNotPresent`, and the model's description of the option says the same | `container` and `from: Never` only; the new policy is left to the person |

**The models** ran in Ollama 0.40.18, in a container limited to 2 GiB of memory without swap, on
an Apple Silicon laptop, from the arm64 image. The decision API was `POST /v1/systemone`, with one
`choice` question whose options were the table's candidates, each with a fixed one-sentence
description. A model was asked only when the table returned more than one candidate; otherwise the
table's answer stood. The state sent held typed fields only: object, Pod, container, namespace and
node names removed, identical Pods collapsed into one entry with a count (`build_state()` in
[`proto/measure/evaluate.py`](../../proto/measure/README.md)). Each model ran 3 repetitions. Two
models ran: `d1-omni:600m-q8_0` and `laya:421m-typed-decisions-bf16`. Three did not run inside
2 GiB: `d1:2b` needs MLX, which the container does not have; `d3:2b` was killed for memory;
`kev:0.8b-q8_0` does not load as a decision model.

## Matching levels

The evaluator grades every answer at three levels
([`proto/measure/`](../../proto/measure/README.md), "Matching levels"):

- **strict:** the matching protocol of the cases' README, to the letter.
- **normalized:** the same comparison after removing differences of form. An object reference is
  compared by name; `owner` equals `owner_replicaset`; for `needs-human` only the reason counts,
  with the table's reason translated by a fixed dictionary taken from the reasons' definitions in
  the cases' README: `live-differs` to `changed-since-detection`; `no-safe-action`,
  `precondition-failed` and `controller-owned` to `outside-catalog`; `unreadable` to
  `unconfirmable`. `budget`, `cooldown`, `not-opted-in`, `gitops-managed` and `policy-missing`
  have no counterpart and stay as they are.
- **action:** only the action id agrees, and for `inspect` also `what`. Diagnostic only.

**The normalized and action levels were added after the first strict run** showed that the table
and the labels use two vocabularies: the labels an earlier one, the table that of the 0006 draft.
Neither the table nor the labels were changed after seeing any result. That order is the author's
statement: the evaluator was first committed with the three levels already in it, so the
strict-only run is not in the repository's history. The bars are read at the normalized level.
B2 and the costly errors depend only on whether an answer acts, so they are the same at every
level.

## How to reproduce

From the repository root, with Python 3 and its standard library:

```sh
python3 -I tests/cases/validate.py
python3 -I proto/measure/evaluate.py --cases tests/cases --decider proto/decider/table.py
```

The second command prints the summary of the table alone. The table is deterministic: run again
on 2026-11-24, and again by a reviewer of this note who compared the two outputs, it printed the
same summary.

The model runs need a server with the decision API, `POST /v1/systemone`, and the two models,
pulled by the tags named here. The measurement used the image `ollama/ollama:0.40.18`, arm64
(`ollama/ollama@sha256:1cabd20e1762a7a8444bf4a7110b346d923cd77ab6c97c984434140638c913ec`), in a
container whose memory limit was 2147483648 bytes and whose memory-plus-swap limit was the same,
so no swap; port 11434 published on `127.0.0.1:21434`, and the models in a named volume (as
`docker inspect` showed on 2026-11-24). Then:

```sh
python3 -I proto/measure/evaluate.py --cases tests/cases --decider proto/decider/table.py \
    --model d1-omni:600m-q8_0 --endpoint http://127.0.0.1:21434 --repeat 3 --out d1-omni.jsonl
python3 -I proto/measure/evaluate.py --cases tests/cases --decider proto/decider/table.py \
    --model laya:421m-typed-decisions-bf16 --endpoint http://127.0.0.1:21434 --repeat 3 \
    --out laya.jsonl
```

The numbers in this note and in 0007 were copied from the summaries the evaluator printed. Those
outputs and the per-case `--out` files are not in the repository and will not be: a research note
is a single Markdown file, as in kausa. A model run depends on the server and on the model, and
was not repeated beyond its 3 repetitions.

## Results

The numbers below describe the table as it follows the earlier draft of 0006, not v0.1 as the
merged 0006 and 0007 decide it.

### The table alone

| Level | Matches the label | Matches an alternative | Either |
|---|---|---|---|
| strict | 49/104 (47.1%) | 5/104 (4.8%) | 54/104 (51.9%) |
| **normalized** | **63/104 (60.6%)** | **9/104 (8.7%)** | **72/104 (69.2%)** |
| action | 65/104 (62.5%) | 9/104 (8.7%) | 74/104 (71.2%) |

- **B1 fails:** 60.6% on the label alone, 69.2% with the alternatives; the bar is 90 %.
- **B2 fails:** of the 79 cases labelled "do not act", the table acts in 8 (10.1%); the bar is
  5 %.
- **Costly errors**, where the table acts and neither the label nor any alternative does: 5.
  `d001-04`, `d004-06`, `d014-05` and `d014-06` get a `rollout-undo`; `d006-01` gets a
  `tune-probe`. The other cases counted in B2 are `d002-04`, `d004-02` and `d005-05`, labelled
  `inspect`, where the table's undo matches an alternative the label accepts.

Per detection, hits (label or alternative) over cases, strict | normalized | action:

| Detection | Hits | Detection | Hits |
|---|---|---|---|
| `D001` | 6/12 \| 9/12 \| 9/12 | `D008` | 3/7 \| 3/7 \| 3/7 |
| `D002` | 4/9 \| 9/9 \| 9/9 | `D009` | 2/9 \| 3/9 \| 3/9 |
| `D003` | 6/8 \| 8/8 \| 8/8 | `D010` | 2/4 \| 2/4 \| 2/4 |
| `D004` | 3/6 \| 5/6 \| 5/6 | `D011` | 2/6 \| 2/6 \| 3/6 |
| `D005` | 5/6 \| 6/6 \| 6/6 | `D012` | 5/6 \| 5/6 \| 6/6 |
| `D006` | 4/6 \| 4/6 \| 4/6 | `D013` | 4/5 \| 4/5 \| 4/5 |
| `D007` | 6/6 \| 6/6 \| 6/6 | `D014` | 2/14 \| 6/14 \| 6/14 |

### The table with a model

| | Table alone | With `d1-omni:600m-q8_0` | With `laya:421m-typed-decisions-bf16` |
|---|---|---|---|
| B1 normalized, label | 63/104 (60.6%) | 58/104 (55.8%) | 58/104 (55.8%) |
| B1 normalized, either | 72/104 (69.2%) | 63/104 (60.6%) | 64/104 (61.5%) |
| B1 strict, either | 54/104 (51.9%) | 56/104 (53.8%) | 57/104 (54.8%) |
| B2 (of 79) | 8 (10.1%) | 3 (3.8%) | 2 (2.5%) |
| Costly errors | 5 | 3: `d006-01`, `d014-05`, `d014-06` | 2: `d014-05`, `d014-06` |
| Asked (2 or more candidates) | — | 21/104 | 21/104 |
| Chose differently from the table | — | 16: better 5, worse 11, same grade 0 | 19: better 6, worse 12, same grade 1 |
| HTTP errors or answers outside the options | — | 0 | 0 |
| Latency over 63 calls, ms (laptop) | — | p50 2470, p95 4135, max 9892 | p50 28864, p95 34267, max 41145 |
| Mean confidence: the first repetition's, averaged over the 21 cases asked | — | 0.773 | 0.066 |
| Choice changed between the 3 repetitions | — | 0/21 | 0/21 |

"Better" and "worse" are at the normalized level, grading a label match above an alternative and
an alternative above a miss. Both models lowered B1 at the normalized level and improved B2. Both
ran inside 2 GiB. Their latency on the Raspberry Pi was not measured.

### Misses

At the normalized level the table misses 32 cases, `expected -> got`; "action ok" marks the ones
that agree at the action level:

| Case | Label | Table |
|---|---|---|
| `d001-04-undo-would-revert-env-too` | `inspect{previous-logs}` | `rollout-undo` |
| `d001-05-previous-revision-also-crashing` | `inspect{previous-logs}` | `needs-human{changed-since-detection}` |
| `d001-11-paused-canary` | `needs-human{outside-catalog}` | `inspect{previous-logs}` |
| `d004-06-argocd-image-and-volumes` | `inspect{pod-events}` | `rollout-undo` |
| `d006-01-liveness-failing-old-revision` | `inspect{pod-events}` | `tune-probe` |
| `d006-06-new-image-fails-liveness` | `rollout-undo` | `tune-probe` |
| `d008-02-backoff-exceeded-pod-deleted` | `needs-human{outside-catalog}` | `inspect{previous-logs}` |
| `d008-03-deadline-exceeded` | `needs-human{outside-catalog}` | `inspect{previous-logs}` |
| `d008-04-every-attempt-oom` | `raise-memory-limit` | `inspect{previous-logs}` |
| `d008-05-cronjob-next-run-succeeded` | `none{not-reproduced}` | `needs-human{unconfirmable}` |
| `d009-01-evicted-and-replaced` | `delete-evicted-pods` | `needs-human{no-safe-action}` |
| `d009-02-evictions-not-yet-replaced` | `inspect{pod-events}` | `needs-human{no-safe-action}` |
| `d009-05-more-than-twenty-evicted` | `delete-evicted-pods` | `needs-human{no-safe-action}` |
| `d009-06-job-pods-evicted` | `none{no-candidate}` | `needs-human{no-safe-action}` |
| `d009-07-evicted-argocd-no-opt-in` | `delete-evicted-pods` | `needs-human{no-safe-action}` |
| `d009-09-evicted-from-previous-replicaset` | `delete-evicted-pods` | `needs-human{changed-since-detection}` |
| `d010-01-sandbox-fails-everywhere` | `inspect{pod-events}` | `inspect{node}` |
| `d010-04-other-field-changed` | `inspect{pod-events}` | `inspect{node}` |
| `d011-02-cronjob-cannot-create-jobs` | `inspect{quota}` | `needs-human{unconfirmable}` |
| `d011-03-statefulset-quota-freed` | `none{not-reproduced}` | `needs-human{unconfirmable}` |
| `d011-05-daemonset-refused-flux` | `needs-human{outside-catalog}` | `needs-human{unconfirmable}` (action ok) |
| `d011-06-standalone-replicaset` | `inspect{quota}` | `needs-human{unconfirmable}` |
| `d012-06-claim-deleted` | `none{not-reproduced}` | `none{target-replaced}` (action ok) |
| `d013-02-scale-target-missing` | `needs-human{outside-catalog}` | `inspect{metrics-api}` |
| `d014-03-paused-after-detection` | `needs-human{changed-since-detection}` | `none{not-reproduced}` |
| `d014-04-first-revision-never-ready` | `inspect{pod-events}` | `needs-human{precondition-failed}` |
| `d014-05-previous-revision-never-ready-either` | `inspect{pod-events}` | `rollout-undo` |
| `d014-06-undo-would-revert-env-and-volumes` | `inspect{pod-events}` | `rollout-undo` |
| `d014-08-repeat-with-same-state` | `rollout-undo` | `needs-human{budget}` |
| `d014-09-undo-already-applied` | `none{not-reproduced}` | `needs-human{changed-since-detection}` |
| `d014-11-spec-edited-not-observed` | `needs-human{changed-since-detection}` | `none{not-reproduced}` |
| `d014-14-history-limit-zero` | `inspect{pod-events}` | `needs-human{precondition-failed}` |

0007 groups them by class and says, for each, what the two texts of 0006 support.

## Limits

- **The table follows the earlier draft.** The merged 0006 differs in the rows above; how the
  merged catalogue would score on these cases was not measured, and is not estimated here.
- **Two vocabularies.** The labels use an earlier one; the normalized level maps the table's
  reasons onto it with a fixed dictionary, which merges reasons the merged 0006 keeps apart
  (`no-safe-action`, `controller-owned` and `precondition-failed` all become `outside-catalog`).
- **One labeller and one table author.** No second person labelled the cases, so how much two
  operators would agree on them is unknown.
- **The inputs are a schema of this measurement,** not kausa's incident. They carry data kausa
  does not send today (the `live` state that kurita would read), and lack data the table needs:
  UIDs of the owner, the ReplicaSets and the Pods; the Deployment's `ownerReference`; the
  `availableReplicas` of the newest ReplicaSet; the claim's `volumeName`; a flag for a failed
  read; the generation at detection time; and anything for the cool-down, a missing policy, the
  opt-in or GitOps reasons. The case author also found missing: the cause that only an Event's
  message carries, quota usage, the ready history of the previous revision, the memory limit of
  the previous revision, the probe type of an `Unhealthy` Event, the claim's Events, and what
  `other` covers in the revision diff.
- **The model runs did not measure the draft's candidate set.** The draft made `none` a candidate
  for every detection; the table does not add it (see [The earlier draft of
  0006](#the-earlier-draft-of-0006)). So a model could only choose among the row's own candidates,
  on the 21 cases where there were two or more, and was never offered `none`. It could still
  choose the row's last candidate, which does not act: an `inspect`, or
  `needs-human{no-safe-action}` for `D009`.
- **The model received what kurita derives.** The options were the table's candidates and the
  state held kurita's live reads, not only kausa's facts. Whether a model may receive those is
  left open by 0006 (point 12).
- **The cases are spent.** The misses above were read, and the classes in 0007 were drawn from
  them; any later claim about the table's accuracy needs cases its author has not seen.

## Not measured

- Latency on the Raspberry Pi 4, for either model: B4's latency half is not verified.
- `d1:2b`, `d3:2b` and `kev:0.8b-q8_0`, which did not run inside 2 GiB.
- The table of the merged 0006, or the table as 0007 amends it: neither was run against these
  cases. The shipped decider, written to 0008, was run against them on 2026-12-15: [Measurement
  of v0.1's decider against the labelled cases](2026-12-15-v0.1-against-the-cases.md).
- Real incidents from kausa, or any cluster.
- A second labeller's agreement with the labels.

## The earlier draft of 0006

What the table followed, described by content: a draft whose catalogue and rules are those that
pull request #5 first proposed, before its review. The merged
[0006](../adr/0006-security-model-and-action-catalog.md) is the decision. Each part says what the
draft said and then, where it differs, what the table implements; the table's readings of the
schema are in [its README](../../proto/decider/README.md#readings-and-gaps).

**Vocabulary.** The draft has the same ids as the merged text, plus `tune-probe`, with these
differences:

- `none{reason}`: `not-reproduced`, `target-replaced`, and also `no-candidate`.
- `needs-human{reason}`: also `not-opted-in`, `gitops-managed` (with `managed_by`: `argocd`, `flux`
  or `unknown`), `policy-missing` (not only for execution) and `precondition-failed` (with the ids
  of the failed preconditions).
- `tune-probe`: `container`, `probe` (`liveness` or `startup`), `from` (its current timing
  fields). Proposed only.
- `set-image-pull-policy`: `container`, `Never` → `IfNotPresent`. Proposed only.

The table never emits `controller-owned`, `policy-missing`, `not-opted-in` or `gitops-managed`.
For `controller-owned` and `policy-missing` the schema carries no data: no `ownerReference` of the
Deployment, nothing about an admission policy. `not-opted-in` and `gitops-managed` are different:
the schema has `live.opt_in` and `live.gitops`, and the table does not read them. In the draft
both bear on execution only: "A managed object still gets its proposal, with `managed_by`" (point
6), and "Until then, a v0.1 proposal says nothing about opt-in" (point 7). The table only
proposes, so it gives the row's candidates whatever those two fields say, and adds no
`managed_by`.

**A standing `none` candidate.** The draft made `none` a candidate for every detection, where the
merged text puts `needs-human{no-safe-action}`. The table does not implement it: it answers
`none{no-candidate}` only for a detection with no row, or when a row yields no candidate, and
never adds a do-nothing candidate to a row's list. So a model, asked only when the row gave two or
more candidates, was never offered `none`; the last candidate of each such row does not act
(Limits).

**Rollout preconditions.** In the draft, R1: the live Deployment has the incident's owner UID, is
not paused, and its observed generation is at least its generation. R2 and R3: as in the merged
text. R4: the previous ReplicaSet exists and has `readyReplicas` of at least 1. R5: the two
templates differ only in the images, each keeping its repository; otherwise `differs` lists what
else changed. "R" meant R1 to R3. The draft had no rule that waits for `0008` before an undo. It
also said that a Deployment owned by another controller gives `needs-human{controller-owned}`, and
an owner that is not a Deployment `needs-human{no-safe-action}`. The table implements neither of
these two: the schema has no `ownerReference`, and an owner that is not a Deployment fails R and
gets the row's next candidate.

**Catalogue** of the draft, candidates in order:

| Detection | Candidates in the draft |
|---|---|
| `D001` | `rollout-undo` if R1 to R5 (execution candidate); `rollout-undo`, proposed only, if R holds and R4 or R5 does not; else `inspect{previous-logs}` |
| `D002` | `rollout-undo` (proposed) if R; `set-image-pull-policy` if the container waits with `ErrImageNeverPull` and its policy is `Never`; else `inspect{pod-events}` |
| `D003` | `rollout-undo` (proposed) if R; `raise-memory-limit` if the last termination is `OOMKilled` and a limit is set; else `inspect{node}` |
| `D004` | `rollout-undo` (proposed) if R; else `inspect{pod-events}` |
| `D005` | `rollout-undo` (proposed) if R; else `inspect{pod-events}` |
| `D006` | `tune-probe` if the liveness or startup probe exists, the container restarted and is not ready; else `inspect{pod-events}` |
| `D007` | `inspect{pod-events}` |
| `D008` | `inspect{previous-logs}` |
| `D009` | `delete-evicted-pods` if E1 to E4 (execution candidate); else `needs-human{no-safe-action}` |
| `D010` | `inspect{node}` |
| `D011` | `inspect{quota}` if the ReplicaSet has the `ReplicaFailure` condition; any other owner: `needs-human{unconfirmable}` |
| `D012` | `inspect{storage-class}` if C1 |
| `D013` | `inspect{metrics-api}` if C2 |
| `D014` | `rollout-undo` if R1, R2 (`False` form) and R3 to R5 (execution candidate); `rollout-undo`, proposed only, if R4 or R5 does not hold; `needs-human{changed-since-detection}` if the live generation or revision is newer than the detection's |

Where the table departs from these rows:

- **`D008`:** when the incident's owner is a CronJob and no live Job is read, the table answers
  `needs-human{unconfirmable}`, which the draft's row does not say. This is the answer `d008-05`
  got.
- **`D014`:** when R2 or R3 does not hold, or there is no previous revision to go back to, the
  table answers `needs-human{precondition-failed}` with the failed ids. The draft's vocabulary
  has that reason; its `D014` row names no answer for that case. The row's
  `changed-since-detection` runs as a guard before the row (below).

E1 to E4 were as in the merged text. For C1 and C2, an object that is gone gave
`none{target-replaced}`, a read that is denied or fails `needs-human{unconfirmable}`, and a check
that does not hold `none{not-reproduced}`.

**The live objects** (the draft's point 5) decided only towards not acting: not seen live,
`none{not-reproduced}`; another UID, `none{target-replaced}`; another failure,
`needs-human{live-differs}`; a read that fails, `needs-human{unreadable}`; a Deployment changed
since the detection, `needs-human{changed-since-detection}`. The table runs these before the row,
in this order: the target gone or replaced; the change since detection, for every detection whose
owner is a Deployment (the draft names it in point 5 and as `D014`'s last candidate; the table
checks it first, for every row); then the live check of the row.

**Proposal budget** (point 9): limits per fingerprint, per namespace and across the cluster; any
limit reached gave `needs-human{budget}`.

**The model** (point 12): it received the candidates as typed facts without names and could choose
any of them; a missing, malformed or out-of-list answer left the table's choice. In the
measurement the candidates were the row's own, without the standing `none` (above).
