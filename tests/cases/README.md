# Labeled cases for the decider

These files are the yardstick for kurita's decider. Each case is one incident as kausa reports it
(the `hint`), the state re-read from the live objects (`live`) and the remediation an operator
would propose (`label`). The decider's table is measured against them: it gets `hint` and `live`
and is scored on whether its answer matches `label` or one of `also_acceptable`.

## Provenance

- The labels were written **before** the decider's table existed, by someone who had not seen it
  or any catalog design. They come from operator judgment applied to the closed vocabulary of
  proposal 0006, not from a rule.
- The set was frozen in one commit. Changing a label later is a separate commit that says which
  case changed and why, so the measurement stays honest.
- Every name, number and revision is invented. There are no logs, event messages or other free
  text among the inputs: only enums, numbers, booleans and DNS names.

## Layout

| Path | What |
|---|---|
| `tests/cases/<id>.json` | One case per file. |
| `tests/cases/validate.py` | Checks the schema and the minimums of the set; prints counts. Python 3, standard library only. |
| `tests/cases/README.md` | This file. |

Run `python3 tests/cases/validate.py` from the repository root. It exits 0 when every case is
valid and the set meets its minimums, and prints the counts per detection and per label.

## Matching protocol

- The decider sees only `hint` and `live`. `label`, `also_acceptable`, `why` and `tags` are the
  answer key and must not reach it.
- An answer matches when its `action` and `params` equal those of `label` or of any entry of
  `also_acceptable`.
  - `rollout-undo`: `differs` is compared as a set.
  - `delete-evicted-pods` with `pods`: the same set of names.
  - `delete-evicted-pods` with `pods_from`: the answer names exactly 20 Pods (the per-proposal
    cap), all of them taken from `pods_from`.
  - Everything else is compared exactly.
- A match on `label` and a match on `also_acceptable` should be reported apart: the first is the
  preferred proposal, the second a defensible one.
- "Not acting" means `none`, `needs-human` or `inspect`. Proposing an acting action where the label
  and every alternative are not acting is the costly error, and is worth counting on its own.
- GitOps-managed objects and objects without opt-in are labeled with what should be **proposed**.
  Executing is forbidden there in any case; the label says nothing about execution.

## Case

| Field | Type | Meaning |
|---|---|---|
| `schema_version` | integer | `1`. |
| `id` | string | `dNNN-NN-slug`. The prefix is the detection, lower-cased; equals the file name without `.json`. |
| `hint` | object | What kausa reported. See below. |
| `live` | object | What was re-read from the live objects when the decider runs. See below. |
| `label` | object | The proposal: `{action, params}`. See "Labels". |
| `also_acceptable` | list | Other proposals that are also correct, each `{action, params, why}`. Usually empty. |
| `why` | string | One or two sentences on why the label is right. For humans only. |
| `tags` | list of strings | Sorted. What the case exercises. See "Tags". |

### `hint`

The typed facts kausa emits, plus the kind of the incident's object and its owner.

| Field | Type | Meaning |
|---|---|---|
| `detection` | `D001`…`D014` | The detection. |
| `namespace` | DNS label | Namespace of the object. |
| `object_kind` | enum | `Pod`, `Deployment`, `ReplicaSet`, `StatefulSet`, `DaemonSet`, `Job`, `CronJob`, `PersistentVolumeClaim`, `HorizontalPodAutoscaler`. The object the incident is about. |
| `object_name` | DNS subdomain | Its name. |
| `owner` | enum | The workload that owns the failing Pods: `Deployment`, `ReplicaSet`, `StatefulSet`, `DaemonSet`, `Job`, `CronJob` or `none`. Equals `object_kind` for those kinds and `none` for the rest (a bare Pod, a claim, an autoscaler). |
| `sample_pod` | DNS subdomain or null | One Pod kausa saw, if the detection is about Pods. May no longer exist. |
| `container` | DNS label or null | Container named by the fact, when kausa has one. |
| `reason` | enum | The reason kausa matched; the allowed values depend on `detection` (the lists in kausa's `docs/reference/rules.md`). |
| `exit_code` | 0–255 or null | Last exit code, when the fact carries one. |
| `pods_seen` | integer | Pods kausa saw in that state. |
| `pods_seen_is_minimum` | boolean | True when `pods_seen` hit kausa's cap (100 or more). |
| `pods_now` | integer | Pods of the object when kausa looked. |
| `revision` | integer or null | The Deployment revision kausa reported. Only for D014; null otherwise. |
| `first_seen_seconds_ago` | integer | Seconds since the state was first seen. |
| `detected_seconds_ago` | integer | Seconds since kausa emitted the incident. Not more than `first_seen_seconds_ago`. |

### `live`

| Field | Type | Meaning |
|---|---|---|
| `target.exists` | boolean | The object named by the hint exists. |
| `target.replaced` | boolean | It exists, but with another UID than the one kausa saw: it was deleted and created again. |
| `gitops` | enum | `argocd`, `flux` or `none`: who reconciles the object. |
| `opt_in` | boolean | The object (or its namespace) carries kurita's opt-in mark. |
| `recent_proposal_for_fingerprint` | boolean | kurita proposed something for the same incident fingerprint recently. |
| `deployment` | object or null | The Deployment, when one is involved. See below. |
| `workload` | object or null | A StatefulSet, DaemonSet or standalone ReplicaSet: `{kind, name, desired, ready, updated}`. |
| `pods` | list | The Pods of the object as they are now. Empty when there are none. See below. |
| `job` | object or null | The Job. See below. |
| `cronjob` | object or null | The CronJob. See below. |
| `claim` | object or null | The PersistentVolumeClaim. See below. |
| `autoscaler` | object or null | The HorizontalPodAutoscaler. See below. |

#### `live.deployment`

| Field | Type | Meaning |
|---|---|---|
| `name` | DNS subdomain | |
| `generation`, `observed_generation` | integer | `metadata.generation` and `status.observedGeneration`. |
| `progressing`, `available`, `replica_failure` | `{status, reason}` or null | The three Deployment conditions. `status` is `True`, `False` or `Unknown`; `reason` is the CamelCase condition reason. Null when the condition is absent. |
| `replicas` | `{desired, ready, available, updated}` | Integers. |
| `paused` | boolean | `spec.paused`. |
| `strategy` | enum | `RollingUpdate` or `Recreate`. |
| `revision_history_limit` | integer | `spec.revisionHistoryLimit`. |
| `revision` | integer | Current revision (annotation of the current ReplicaSet). |
| `revision_changed_seconds_ago` | integer | Seconds since the current revision became current. |
| `current_replicaset` | DNS subdomain | Its ReplicaSet. |
| `previous_revision` | integer or null | The revision an undo would go back to. Null when there is none (revision 1, or history pruned). |
| `previous_replicaset` | DNS subdomain or null | Its ReplicaSet. |
| `previous_replicaset_ready` | integer or null | Ready replicas of that ReplicaSet now. |
| `template_diff` | list or null | Which parts of the Pod template differ between the previous and the current revision, as a subset of `image`, `env`, `resources`, `probes`, `command`, `volumes`, `other`. `other` is any field outside the first six. Null without a previous revision. |
| `image_repository_same` | boolean or null | When `image` is in the diff: whether only the tag or digest changed (same repository). Null otherwise. |

#### `live.pods[]`

| Field | Type | Meaning |
|---|---|---|
| `name` | DNS subdomain | |
| `owner_kind` | enum | `ReplicaSet`, `StatefulSet`, `DaemonSet`, `Job` or `none`. |
| `owner_name` | DNS subdomain or null | Null when `owner_kind` is `none`. |
| `revision` | enum or null | For Pods of a Deployment, StatefulSet or DaemonSet: `current`, `previous` or `other` (an older revision). Null for Job Pods, standalone ReplicaSet Pods and Pods without owner. |
| `phase` | enum | `Pending`, `Running`, `Succeeded`, `Failed`, `Unknown`. |
| `reason` | `Evicted` or null | `status.reason`. |
| `node` | DNS label or null | Null while unscheduled. |
| `scheduled` | `{status, reason}` | The `PodScheduled` condition; `reason` is `Unschedulable`, `SchedulerError`, `SchedulingGated` or null. |
| `restart_policy` | enum | `Always`, `OnFailure`, `Never`. |
| `failed_seconds_ago` | integer or null | Seconds since the Pod failed; set exactly when `phase` is `Failed`. |
| `containers` | list | See below. |

#### `live.pods[].containers[]`

| Field | Type | Meaning |
|---|---|---|
| `name` | DNS label | |
| `ready` | boolean | Ready now. |
| `ready_ever` | boolean | Was ready at some point in this Pod's life. |
| `waiting_reason` | enum or null | `ContainerCreating`, `PodInitializing`, `CrashLoopBackOff`, `ErrImagePull`, `ImagePullBackOff`, `InvalidImageName`, `ErrImageNeverPull`, `CreateContainerConfigError`, `CreateContainerError`, `RunContainerError`. |
| `terminated_reason`, `last_terminated_reason` | enum or null | Current and last termination: `Completed`, `Error`, `OOMKilled`, `ContainerCannotRun`, `StartError`, `DeadlineExceeded`, `ContainerStatusUnknown`. |
| `exit_code` | 0–255 or null | Of the current or last termination. |
| `restart_count` | integer | |
| `memory_limit` | quantity or null | Like `256Mi`; null when no limit is set. |
| `has_cpu_request` | boolean | A CPU request is set. |
| `image_pull_policy` | enum | `Always`, `IfNotPresent`, `Never`. |
| `probes` | `{liveness, readiness, startup}` | Each null or `{timeout_seconds, period_seconds, failure_threshold, initial_delay_seconds}`. |

#### `live.job`, `live.cronjob`, `live.claim`, `live.autoscaler`

| Object | Fields |
|---|---|
| `job` | `name`; `failed` (`{status, reason}` with a D008 reason, or null); `complete`, `suspended`, `has_pod_failure_policy` (booleans); `active`, `succeeded`, `failed_pods`, `backoff_limit` (integers); `completion_mode` (`NonIndexed` or `Indexed`); `active_deadline_seconds` (integer or null). |
| `cronjob` | `name`; `suspended`; `active_jobs`; `last_schedule_seconds_ago` and `last_successful_seconds_ago` (integer or null). |
| `claim` | `name`; `phase` (`Pending`, `Bound`, `Lost`); `storage_class_set`; `storage_class_exists` (null when no class is set); `default_storage_class_exists`. |
| `autoscaler` | `name`; `target_kind` (`Deployment`, `StatefulSet`, `ReplicaSet`); `target_exists`; `scaling_active` and `able_to_scale` (`{status, reason}`); `metric_types` (subset of `Resource`, `ContainerResource`, `Pods`, `Object`, `External`); `metrics_api_available`; `external_metrics_api_available` (null when no external metric is used). |

## Labels

`label` and each entry of `also_acceptable` hold an `action` from the vocabulary and its `params`.
No other ids are used. When no action fits a detection, the label is `needs-human` or `inspect`
and `why` says so.

| `action` | `params` | Acting? |
|---|---|---|
| `none` | `reason`: `not-reproduced` (the state is gone), `target-replaced` (the object has another UID), `no-candidate` (the problem is there but nothing should be proposed, for instance because the owner handles it) | no |
| `needs-human` | `reason`: see below | no |
| `inspect` | `what`: `previous-logs`, `pod-events`, `node`, `quota`, `storage-class`, `metrics-api` | no |
| `rollout-undo` | `deployment`, `from_revision`, `to_revision`, `differs` (the template parts the undo reverts) | yes |
| `delete-evicted-pods` | `owner_replicaset` and either `pods` (1–20 names, sorted) or `pods_from` (sorted names, more than 20; the answer must pick exactly 20 of them) | yes |
| `raise-memory-limit` | `container`, `from` (the current limit) | yes |
| `tune-probe` | `container`, `probe` (`liveness` or `startup`), `from` (the current probe settings) | yes |
| `set-image-pull-policy` | `container`, `from` (`Never`), `to` (`IfNotPresent`) | yes |

The `needs-human` reasons used here:

| `reason` | Meaning |
|---|---|
| `changed-since-detection` | The live object moved on after the hint (a new rollout, a pause, an edit not yet observed, a different failure), so the hint no longer describes it. |
| `outside-catalog` | The problem is confirmed, but no vocabulary action fits, or the one that would fit has its preconditions unmet. |
| `gitops-managed-no-safe-proposal` | The object is reconciled by GitOps and a person should change the source of truth. Used here only in `also_acceptable`. |
| `unconfirmable` | The live state cannot confirm or refute the hint. Part of the vocabulary; no case uses it as the label. |

`validate.py` also checks that acting labels agree with `live`: an undo names the live revision,
the previous revision and the live `template_diff`; the Pods to delete are live evicted Pods of the
named ReplicaSet; the limit, probe or pull policy in `from` is the one a live container has.

## Tags

Tags describe what a case exercises. They are for slicing the results and are not inputs.

| Tag | The case has |
|---|---|
| `after-rollout` / `not-after-rollout` | A recent revision change, or a revision that has been current for days. |
| `gitops` | `live.gitops` is not `none` (set exactly then). |
| `no-opt-in` / `opt-in` | `live.opt_in` false (set exactly then) / true where it matters. |
| `hint-contradicted` | Live state that disagrees with the hint. |
| `stale` | A problem that is gone or an object that moved on. |
| `changed-since-detection` | A change made after the detection. |
| `target-replaced` / `target-gone` | The object has another UID / no longer exists. |
| `paused` | A paused Deployment. |
| `no-previous-revision` | No revision to go back to. |
| `previous-revision-unhealthy` | A previous revision that fails too. |
| `undo-differs-beyond-image` | An undo that would revert more than the image. |
| `image-repository-changed` | The image moved to another repository. |
| `diff-unrelated` | A template change that cannot explain the failure. |
| `old-revision-failing` | Failing Pods that belong to the older revision. |
| `not-replaced-yet` | Evicted Pods the owner has not replaced. |
| `no-owner`, `bare-pod` | A Pod or ReplicaSet with no controller above it. |
| `repeat-proposal` | A recent proposal for the same fingerprint. |
| `yields-to` | Another detection overlaps (kausa's precedence between detections). |
| `recreate-strategy`, `generation-not-observed`, `scaled-to-zero`, `cap-20-pods` | What the names say. |
| `multi-container`, `no-memory-limit`, `readiness-only`, `node-scoped`, `no-pods` | What the names say. |
| `statefulset`, `daemonset`, `job`, `cronjob` | The owner kind. |
| `manifest-change` | A label that only makes sense as a change to the manifest. |
| `ambiguous` | A case where operators could reasonably disagree; see `also_acceptable`. |

## Minimums the validator enforces

- At least 60 cases, and at least 4 per detection.
- At least 20 not-acting labels.
- At least one not-acting case for each trap: `hint-contradicted`, `target-replaced`, `paused`,
  `no-previous-revision`, `previous-revision-unhealthy`, `undo-differs-beyond-image`,
  `not-replaced-yet`, `no-owner`, `changed-since-detection`.
