# 0007. Decide with the rules table alone in v0.1, keep a model as an optional extension, and mark no action for execution

- Status: accepted
- Date: 2026-11-24
- Amends: [0006. Propose from a closed, typed catalog checked again on live objects, and leave
  execution to a later ADR bounded by an admission policy](0006-security-model-and-action-catalog.md),
  on the rows `D001`, `D004` and `D014` only (point 5); 0006 records it in `Update 2026-11-24`
  paragraphs at its end.

## Context

[0001. Remediate kausa's incidents in a separate controller that proposes first, from a fixed
table](0001-scope-and-positioning.md) fixes that the table alone is a complete decider, that a
model may only choose among the actions the table allows, and that whatever decides receives only
typed facts from kausa's allowlist (point 4). It leaves to this ADR the table alone or the table
and a model, which model, and what it receives, "from the measurement"; and it allows execution
only if v0.1 meets bars fixed before that measurement (point 5).
[0006. Security model and action catalog](0006-security-model-and-action-catalog.md) fixes the
vocabulary and the catalogue, and leaves open what a model receives (point 12).

The plan the maintainer approved on 2026-11-24 fixed four bars before anything was measured:

- **B1:** with the table alone, the chosen action matches the label in at least 90 % of the cases.
- **B2:** on the cases labelled "do not act", it proposes acting in at most 5 %.
- **B3:** a model enters v0.1 only if it beats the table alone by at least 5 points on B1 without
  worsening B2; otherwise v0.1 ships with rules and the model stays a documented extension.
- **B4:** the model runs in an arm64 container limited to 2 GiB; latency on the Raspberry Pi is at
  most 5 s per decision.

And their consequence: if B1 or B2 does not pass even with the table, v0.1 ships anyway, with no
action that is a candidate for execution, and the execution milestone (v0.2) is not done in this
round of work.

The measurement is in [Measurement of the decider against the labelled
cases](../research/2026-11-24-decider-measurement.md). In short:

- 104 labelled cases, 79 labelled as not acting and 25 as acting, written before the table by
  someone who saw only an earlier closed vocabulary; a prototype of the table, written afterwards
  by someone who saw the inputs without the labels; two small models choosing among the table's
  candidates.
- **The prototype follows an earlier draft of 0006,** not the merged text. The merged 0006 differs
  where it matters most here: it proposes no `rollout-undo` until `0008`, it has no `tune-probe`,
  `D006` gives `inspect{pod-events}` when a readiness probe exists and the container is not ready
  and `needs-human{unconfirmable}` otherwise, where the draft gave a probe change, and `D008` for a
  Job with a controller gives `needs-human{unconfirmable}` where the draft gave an `inspect`. So
  the numbers describe the draft's table, not v0.1 as decided.
- The labels use the earlier vocabulary, not 0006's ids. The bars are read at the "normalized"
  level, which compares object references by name and maps the table's `needs-human` reasons onto
  the labels' with a fixed dictionary. That level, and the "action" level, were added after the
  first strict run showed the two vocabularies; neither the table nor the labels changed after
  any result was seen. That order is the author's statement: the repository's history does not
  hold the strict-only run.

| | Table alone | With `d1-omni:600m-q8_0` | With `laya:421m-typed-decisions-bf16` |
|---|---|---|---|
| B1 normalized, label | 63/104 (60.6%) | 58/104 (55.8%) | 58/104 (55.8%) |
| B1 normalized, label or alternative | 72/104 (69.2%) | 63/104 (60.6%) | 64/104 (61.5%) |
| B2, acting on the 79 "do not act" cases | 8 (10.1%) | 3 (3.8%) | 2 (2.5%) |
| Costly errors (acts; neither label nor alternative does) | 5 | 3 | 2 |
| Latency, ms, laptop, over 63 calls | — | p50 2470, p95 4135, max 9892 | p50 28864, p95 34267, max 41145 |

## Alternatives considered

- **The table and a model in v0.1.** Rejected by B3: neither model raised B1 at the normalized
  level (point 2).
- **Change the table, or the labels, until the numbers pass, and measure again on the same
  cases.** Rejected: the misses were read to write this ADR, so any later number on these cases
  would measure the tuning, not the table (point 6).
- **Declare the labels right and rewrite the catalogue to match them,** or the opposite. Rejected:
  in most classes the two texts of 0006 support the table or allow more than one reading, and in
  some the input lacks the data to tell (point 4). Only the rows where the table acted and the
  label did not are changed, and only towards not acting (point 5).
- **Write the execution ADR anyway,** for the actions whose cases passed. Rejected: the consequence
  of failing B1 or B2 was fixed before the measurement, for the table as a whole.
- **Make the same change to `D002`, `D003` and `D005`,** whose undo candidates have the same form
  as `D004`'s. Not done: no costly error was measured on them, and their labels accept an undo as
  an alternative in some cases. Left open (Consequences).

## Decision

Accepted on 2026-11-24 for v0.1, under the plan the maintainer, FedeAM, approved that day, which
fixed the bars B1 to B4 and their consequence before the measurement, and sets the limits this
decision stays within.

1. **The decider of v0.1 is the deterministic rules table.** For each detection it runs 0006's
   guards in a fixed order (the live check and the change since detection of points 4 and 5, the
   proposal budget of point 9), then that detection's row of 0006's catalogue, as amended in
   point 5 below, and returns a list of candidates in 0006's closed vocabulary; the first is the
   decision. v0.1 has no model. The table decides from two inputs, both as 0006 defines them.
   kausa's typed facts select the row and name the objects to check; which facts the incident
   carries is `0008`'s. The guards and the preconditions are kurita's live checks (0006 points 4,
   5 and 11): typed fields of API objects, read again because commitment 9 of the [Security
   policy](../../SECURITY.md#design-commitments) requires it. No log and no free text of any origin
   is an input of the table: the one string a check reads, an evicted Pod's message in E1, is only
   compared with a fixed prefix and never kept. Commitment 5 and 0001 point 4 name only kausa's
   allowlist; reading them to exclude these live checks would contradict commitment 9, and making
   their wording say so is the maintainer's, not this ADR's.
2. **A model stays an optional, documented extension,** behind an endpoint the user points at; no
   model provider is a dependency of kurita. It may only choose among the candidates the table
   returns, as in 0006 point 12, receives only typed facts from kausa's allowlist, and never adds
   an action or a parameter; a missing, malformed or out-of-list answer leaves the table's choice.
   Whether it may also receive what kurita derives (the candidates, `differs`, the revisions) or
   kurita's live reads is not decided here: as 0006 point 12 says, it needs the maintainer's
   confirmation, in the change that ships the extension. In the measurement the models did
   receive the candidates and a typed state with kurita's live reads (the `live` part of the
   measurement's schema, among others `opt_in`, `gitops`, `recent_proposal_for_fingerprint`,
   `deployment.previous_replicaset_ready` and `deployment.template_diff`); that is how they were
   measured, not a permission. The table did not add the draft's standing `none` candidate, so a
   model was asked only where the row itself gave two or more candidates, 21 of the 104 cases, and
   was never offered `none`; each of those rows ends in a candidate that does not act. What the
   measurement showed:
   - **B3, not met by either model.** At the normalized level, `d1-omni:600m-q8_0` matched 63/104
     (60.6%) and `laya:421m-typed-decisions-bf16` 64/104 (61.5%), against 72/104 (69.2%) for the
     table alone; on the label alone, 58/104 (55.8%) each against 63/104 (60.6%). B2 improved:
     3 (3.8%) and 2 (2.5%) of the 79 "do not act" cases, against 8 (10.1%). Both avoided the
     costly undos of `d001-04` and `d004-06`, and `laya` also the `tune-probe` of `d006-01`. Of
     the 21 cases with more than one candidate, `d1-omni` chose differently from the table in 16
     (better in 5, worse in 11) and `laya` in 19 (better in 6, worse in 12, the same grade in 1).
     Neither changed its choice between the 3 repetitions. At the strict level both rose, from
     54/104 (51.9%) to 56/104 (53.8%) and 57/104 (54.8%); the bars are read at the normalized
     level.
   - **B4, not verified.** Both ran in an arm64 container limited to 2 GiB, on an Apple Silicon
     laptop, not on a Raspberry Pi. On the laptop, over 63 calls each, `d1-omni` took p50
     2470 ms, p95 4135 ms and max 9892 ms, and `laya` p50 28864 ms, p95 34267 ms and max
     41145 ms. B4's latency bar is set on the Raspberry Pi, where neither model was measured;
     these laptop numbers say nothing about it. `d1:2b`, `d3:2b` and `kev:0.8b-q8_0` did not run
     inside 2 GiB.
3. **B1 and B2 are not met by the table.** With the table alone, 63/104 (60.6%) match the label
   and 72/104 (69.2%) the label or an alternative, against 90 %; it acts in 8 (10.1%) of the 79
   "do not act" cases, against 5 %. As fixed beforehand: v0.1 marks no action as a candidate for
   execution, so the "A candidate (planned)" of 0006's vocabulary and its planned design for
   execution stay a plan; the execution ADR is not written in this round of work. v0.1 still
   ships, proposing only, as 0001 point 5 and 0006 already say.
4. **The disagreements, by class.** The table misses 32 cases at the normalized level. For each
   class, what the two texts of 0006 (the draft the table followed, and the merged one) support:

   | Class | Cases | What the texts support |
   |---|---|---|
   | Undo when the revision diff holds more than the image | `d001-04`, `d004-06`, `d014-06` (costly) | The table follows both texts: `D001` and `D014` propose an undo, not for execution, when only R6 (R5 in the draft) fails, and `D004` proposes one if R. The labels disagree with the catalogue. The diff is typed and read live. Point 5 |
   | Undo to a previous revision that is not ready | `d014-05` (costly) | The table follows both texts, as above, when the previous ReplicaSet has no ready replica. "Never ready", the label's reason, is a history the input lacks; the live `readyReplicas` is typed. Point 5 |
   | Changed since detection | `d001-05`, `d009-09`, `d014-09` (the table says changed); `d014-03` paused, `d014-11` generation not observed (the label says changed) | One reading among several, and the input lacks the data. Without the generation and revision at detection time, the table compared a revision or a clock. The merged 0006 compares the generation and the revision, only on rows with an undo (`D001` to `D005`, `D014`, not `D009`), and skips the check until `0008` carries them |
   | `D009` where E3 leaves no Pod | `d009-01`, `d009-02`, `d009-05`, `d009-06`, `d009-07` | The table follows both texts; the merged one says so in words: with kausa's window, no Pod is eligible at detection time. The labels disagree. `d009-06`'s `none{no-candidate}` is not a merged id |
   | `D011` for owners that are not Deployments | `d011-02` CronJob, `d011-03` StatefulSet, `d011-05` DaemonSet; `d011-06` standalone ReplicaSet | The first three follow both texts (`needs-human{unconfirmable}`); the labels disagree. For `d011-06` the merged text reads the condition on a ReplicaSet owner, the input does not carry it: the input lacks the data |
   | `D014` without a previous revision | `d014-04`, `d014-14` | The table follows the texts, which do not act (the draft's `precondition-failed`, the merged `no-safe-action`). The label's `inspect` is in no `D014` row of either text |
   | A repeated proposal | `d014-08` | The table follows both texts' proposal budget (`budget`; the merged text says `cooldown` for a fingerprint). The label asks for the same undo again |
   | `D006` | `d006-01` (costly), `d006-06` | The table follows the draft's `tune-probe`. The merged 0006 already removes it: `D006` gives `inspect{pod-events}` or `needs-human{unconfirmable}`, never an acting id. `d006-06`'s undo is in no `D006` row of either text |
   | `D008` | `d008-02`, `d008-03`, `d008-04`, `d008-05` | `d008-02` and `-03`: the table's `inspect{previous-logs}` follows both texts; the labels disagree. `d008-04`: `raise-memory-limit` is not in the row. `d008-05`, a CronJob's Job: the table's `unconfirmable` is a reading of the table's own, not in the draft's `D008` row, and agrees with the merged text; the label's `not-reproduced` needs the Job's name, which the input lacks |
   | `D010`: which `inspect` | `d010-01`, `d010-04` | Both texts give `inspect{node}`; the labels say `pod-events` |
   | Others | `d001-11`, `d012-06`, `d013-02` | `d001-11`, paused: R1 fails and the row's next candidate is `inspect{previous-logs}` in both texts; the label disagrees. `d012-06`, claim deleted: the table's `target-replaced` and the label's `not-reproduced` are both readings of point 5. `d013-02`, `FailedGetScale`: the merged C2 gives `inspect{metrics-api}`; the label disagrees |

   Neither the labels nor the table are declared right beyond this: one person wrote the labels,
   against an earlier vocabulary, and no second labeller was measured.
5. **Where the table acted and the label did not, v0.1 does not act** unless the precondition is
   confirmed on typed, live data:
   - **`tune-probe` (`d006-01`):** already so in the merged 0006, which has no such id and makes
     `D006` non-acting (points 2 to 4, and "Left to other ADRs").
   - **`rollout-undo` (`d001-04`, `d004-06`, `d014-05`, `d014-06`):** in v0.1 the merged 0006
     already proposes no undo until `0008` carries the generation and revision at detection time
     (point 4, "Until `0008` lands"). After that its rows would still propose these undos. This
     ADR amends 0006 on the rows `D001`, `D004` and `D014` only: there, every `rollout-undo`
     candidate requires R, R5 and R6, all read live; the candidate "`rollout-undo`, proposed only,
     if R holds and R5 or R6 does not" is removed from `D001` and `D014`, and `D004`'s
     "`rollout-undo` (proposed) if R" becomes "if R, R5 and R6". When they fail, the row's next
     candidate applies, as 0006 says for R. Every other row, and the rule that no undo is proposed
     until `0008`, stay as 0006 has them.
6. **The 104 cases are spent.** Their misses were read and the classes above were drawn from them.
   Any later claim about the table's accuracy, or about a model's, needs cases that the table's
   author has not seen.
7. **To `0008`, the contract with kausa:** the typed data the measurement found missing, for
   `0008` to decide which of it an incident can carry as typed facts; free text stays out (0001
   point 4).
   - From the case author: the cause that only an Event's message carries; quota usage; the ready
     history of the previous revision; the memory limit of the previous revision; the probe type
     of an `Unhealthy` Event; the claim's Events; what `other` covers in the revision diff.
   - From the table's author: UIDs of the owner, the ReplicaSets and the Pods; the generation at
     detection time; and the data behind the cool-down, a missing policy, the opt-in and the GitOps
     reasons. The Deployment's `ownerReference`, the newest ReplicaSet's `availableReplicas`, the
     claim's `volumeName` and a failed read are kurita's own live reads (0006 points 4, 5 and 11),
     missing only from the measurement's schema; the next cases' schema carries them.

## Consequences

- **v0.1 proposes only, from the table,** with no model and no action marked for execution. Its
  numbers on these cases are those of the draft's table; how the merged 0006, or this amendment,
  scores was not measured.
- **The amendment trades acting misses for non-acting ones.** Where R5 or R6 fails, `D001` and
  `D004` fall back to their `inspect` and `D014` to `needs-human`. `d014-10`, a `Recreate`
  Deployment whose label accepts the undo although the previous ReplicaSet has no ready replica,
  loses it: R5 does not tell that strategy apart.
- **`D002`, `D003` and `D005` keep "`rollout-undo` (proposed) if R",** and with it the undos the
  table proposed on `d002-04` and `d005-05`, labelled `inspect`, which count in B2 although their
  labels accept the undo as an alternative. Whether those rows need R5 and R6 too is not decided.
- **The next set of cases uses 0006's ids,** as 0006 point 3 says the labelled cases do; this set
  uses an earlier vocabulary, which is why the normalized level was needed.
- **Execution waits for a new measurement** that meets the bars, on unseen cases, and for its own
  ADR (0001 point 5).
- **A model can be tried again** with the extension's endpoint, against unseen cases; until then
  the documentation reports the numbers above, not a recommendation of any model.
- **`0008` inherits point 7's list,** on top of what 0006 already leaves to it.

Update 2026-12-15: the shipped decider, written to 0008, was run against the same 104 cases by
`tests/cases.rs` ([Measurement of v0.1's decider against the labelled
cases](../research/2026-12-15-v0.1-against-the-cases.md)). No case carries the values at
detection that 0008 point 4 needs before an undo; read as absent, which proposes less, they make
the decider skip every undo. It then matches the label in 53/104 (51.0%) at the normalized level,
59/104 (56.7%) with the alternatives, acts in none of the 79 "do not act" cases, with no costly
error, and proposes the labelled `rollout-undo` or `delete-evicted-pods` in 0 of 17. Reading the
sample's revision from the live Pod instead, which proposes more, and leaving `D014` unmapped
gives 54/104 on the label, 61/104 with the alternatives, 2 of 79 and 7 of 17. The cases are spent
(point 6): this records how v0.1 reads them and decides nothing; v0.1 still marks no action for
execution.
