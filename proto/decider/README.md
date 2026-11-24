# Decider rules table (prototype)

A prototype of the decider's rules table, written only to measure it. It follows **an earlier draft
of ADR 0006** (security model and action catalog), whose catalogue and rules are those first
proposed in pull request #5, not the merged ADR: given what the detector reported (`hint`) and what
was read again from the cluster (`live`), it returns that draft's catalog actions in order. The
[measurement note](../../docs/research/2026-11-24-decider-measurement.md) lists how the draft
differs from the merged ADR and describes the draft in its last section. It is not the decider, it
acts on nothing and it is not wired into anything.

## Interface

```python
from table import candidates

candidates(hint: dict, live: dict) -> list[dict]
# [{"action": <id>, "params": {...}}, ...]
```

- The first entry is the table's decision. The others are the remaining actions of that
  detection's closed list that pass the guards.
- Ids and params are the draft's vocabulary (point 2): `none{reason}`, `needs-human{reason}`,
  `inspect{what}`, `rollout-undo{deployment, from_revision, to_revision, differs}`,
  `delete-evicted-pods{owner, pods}`, `raise-memory-limit{container, from}`,
  `tune-probe{container, probe, from}`, `set-image-pull-policy{container, from, to}`. The merged
  ADR has no `tune-probe`, no `none{no-candidate}` and no `needs-human` reasons `not-opted-in`,
  `gitops-managed` or `precondition-failed`, and its `set-image-pull-policy` carries only
  `container` and `from`: the table's `to: "IfNotPresent"` follows the draft.
- Params of acting actions come from `live`: revisions, `differs` from `template_diff`, `from`
  from the current value.
- The list is never empty and has no duplicates. Standard library only; no files, no network.

`hint` and `live` follow the measurement's case schema.

## Self-check

```sh
python3 -I proto/decider/selfcheck.py <directory of case inputs>
```

It checks shape only (vocabulary ids, param types, a non-empty list, no duplicates, the same
answer on two runs, inputs not modified), not correctness. It exits 0 or 1.

## ADR rule to schema field

The rules and points are the draft's. Its R4 is the merged ADR's R4 and R5 together (the previous
ReplicaSet exists and has ready Pods), its R5 is the merged R6 (only images differ), and its "R"
is R1 to R3, where the merged "R" is R1 to R4.

| ADR 0006 draft rule | Schema field(s) |
|---|---|
| Point 5: target gone or another UID → `none{target-replaced}` | `live.target.exists`, `live.target.replaced` |
| Point 5: changed since detection → `needs-human{changed-since-detection}` | `hint.revision` vs `live.deployment.revision`; otherwise `live.deployment.revision_changed_seconds_ago` vs `hint.detected_seconds_ago` |
| Point 5: not seen live → `none{not-reproduced}`; another failure → `needs-human{live-differs}` | `live.pods[].phase/reason/scheduled`, `containers[].waiting_reason/terminated_reason/last_terminated_reason/restart_count/ready` |
| Point 9: proposal budget → `needs-human{budget}` | `live.recent_proposal_for_fingerprint` |
| R1: not paused, generation observed | `live.deployment.paused`, `generation`, `observed_generation` |
| R2: rollout not complete, newest ReplicaSet without available Pods, a Pod of it shows the detection | `live.deployment.progressing`, `live.pods[].revision == "current"` and readiness |
| R3: newest ReplicaSet is the Deployment's revision | `live.deployment.current_replicaset`, `revision` |
| R4: previous ReplicaSet exists with ready Pods | `live.deployment.previous_revision`, `previous_replicaset_ready` |
| R5: only images differ, same repository | `live.deployment.template_diff`, `image_repository_same` |
| `rollout-undo` params | `live.deployment.name`, `revision`, `previous_revision`, `template_diff`; namespace from `hint.namespace` |
| D002 `set-image-pull-policy` | `containers[].waiting_reason == "ErrImageNeverPull"`, `image_pull_policy` |
| D003 `raise-memory-limit` | `containers[].last_terminated_reason`/`terminated_reason == "OOMKilled"`, `memory_limit` |
| D006 `tune-probe` | `containers[].probes.liveness/startup`, `restart_count`, `ready`, `ready_ever` |
| D008 live check: Job failed | `live.job.failed` |
| E1 to E4 (`delete-evicted-pods`) | `live.pods[].phase/reason`, `owner_kind/owner_name`, `failed_seconds_ago`; owner kind from `hint.owner` |
| D011: ReplicaSet with ReplicaFailure | `live.deployment.replica_failure` (only for a Deployment owner) |
| C1 (D012): claim still Pending | `live.claim.phase` |
| C2 (D013): metric or scale read failing | `live.autoscaler.scaling_active`, `able_to_scale` |

## Readings and gaps

Where the draft needs data the schema lacks (UIDs, ReplicaSet-level conditions, the claim's volume
name, an unreadable flag), the table uses the closest typed field or skips the check. The main
ones are noted in comments in `table.py`. Where the table departs from the draft:

- **No standing `none` candidate.** The draft makes `none` a candidate for every detection. The
  table answers `none{no-candidate}` only for a detection with no row or a row that yields
  nothing, and never adds it to a row's list; so a decision model, asked only when a row gives
  two or more candidates, is never offered `none`. It can still choose the row's last candidate,
  which does not act.
- **`D008` with a CronJob owner and no live Job:** `needs-human{unconfirmable}`. The draft's
  `D008` row has only `inspect{previous-logs}`.
- **Changed since detection** runs as a guard before every row whose owner is a Deployment; the
  draft names it in point 5 and as `D014`'s last candidate.
- **Not emitted:** `needs-human` with `controller-owned` or `policy-missing`, for lack of data in
  the schema; nor `not-opted-in` or `gitops-managed`: the schema has `live.opt_in` and
  `live.gitops`, but the table does not read them, since in the draft both bear on execution only
  and a proposal is made either way (with `managed_by` for a managed object, which the table does
  not add). An owner that is not a Deployment fails R and
  gets the row's next candidate, not the draft's `needs-human{no-safe-action}`.
