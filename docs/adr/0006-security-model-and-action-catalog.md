# 0006. Propose from a closed, typed catalog checked again on live objects, and leave execution to a later ADR bounded by an admission policy

- Status: accepted for v0.1, which only proposes. The execution design in "Planned design for
  execution" is not decided. The rows `D001`, `D004` and `D014` are amended by
  [0007](0007-the-decider.md) (the `Update 2026-11-24` paragraphs at the end). Points 1, 2, 4, 5,
  8, 9, 10 and 11 are amended by [0008](0008-contract-with-kausa.md), accepted on 2026-12-07
  (the last `Update 2026-11-24` paragraphs and the `Update 2026-12-07` line).
- Date: 2026-11-24
- Depends on, not decided here: `0007` (the decider); `0008` (the contract with kausa), designed
  together with a kausa ADR not written as of 2026-11-24; a later ADR for execution.

Citations of kausa are to commit
[`f245665`](https://github.com/fedeam/kausa/tree/f2456657fafdb6a134b775cd9af8b9ec34c91a03), its
`main` on 2026-11-24, as `file:line`. Upstream sources were read on 2026-11-24; links to source
code are to the commit read. A claim marked **hypothesis** was not verified and has an experiment
in [Experiments in kind](#experiments-in-kind).

## Context

**What kurita receives.** kausa detects fourteen kinds of failure (`D001` to `D014`,
`docs/reference/rules.md:57-70`) and keys an incident by namespace, top-level owner and detection
(`src/incident.rs:33-38`). It keeps typed facts per container (waiting and termination reasons,
restarts, requests and limits, pull policy, probes: `src/record.rs:471-508`), per Pod (phase,
reason, controller, failure time: `src/record.rs:248-276`) and per Deployment (generation,
revision, counts, the `Progressing` condition: `src/record.rs:770-792`). An incident lists its
Pods by name, up to 100, not by UID (`src/incident.rs:28,275`); its owner carries a UID
(`src/record.rs:220-225`). Its fingerprint hashes the detection, namespace, owner and normalized
message (`src/fingerprint.rs:62-71`). How kurita reads an incident is `0008`'s.

**What bounds this ADR.** The design commitments of the [Security policy](../../SECURITY.md#design-commitments),
in particular: no execution without opt-in (2), never on objects GitOps manages (3), a closed
list per kind of incident (4), only facts to the decider (5), an Event is not enough (9), and a
write permission bounded on the server (10). The scope is [0001. Remediate kausa's incidents in a
separate controller that proposes first, from a fixed table](0001-scope-and-positioning.md).

**Kubernetes facts that set the catalog's size:**

- **`kubectl rollout undo` is a client-side replace.** kubectl reads the ReplicaSets, refuses a
  paused Deployment, and sends a JSON patch that replaces `/spec/template` and the whole
  `/metadata/annotations` ([`rollback.go:126-127`](https://github.com/kubernetes/kubectl/blob/42c02a9ec899ff118c8014a659a56c2549988657/pkg/polymorphichelpers/rollback.go#L126-L127),
  [`rollback.go:205-219`](https://github.com/kubernetes/kubectl/blob/42c02a9ec899ff118c8014a659a56c2549988657/pkg/polymorphichelpers/rollback.go#L205-L219)).
  On the server, an undo cannot be told from "set any Pod template".
- **A ValidatingAdmissionPolicy sees only the request.** Its CEL variables are `object` (null on
  a DELETE), `oldObject` (null on a CREATE), `request`, `params`, `namespaceObject` and
  `authorizer`; the feature is stable since v1.30
  ([Validating Admission Policy](https://kubernetes.io/docs/reference/access-authn-authz/validating-admission-policy/#validation-expression)).
  It cannot read a ReplicaSet, so it cannot check that a new template is a previous revision.
  When several parameter objects match, the rules are evaluated for each and the results are
  ANDed ([same page](https://kubernetes.io/docs/reference/access-authn-authz/validating-admission-policy/#parameter-selector)),
  so a policy cannot express "equal to one of these revisions" either. `failurePolicy` defaults
  to `Fail`
  ([API reference](https://kubernetes.io/docs/reference/kubernetes-api/policy-resources/validating-admission-policy-v1/)).
- **A dry-run request runs admission,** and needs the same authorization as the real request
  ([API concepts, Dry-run](https://kubernetes.io/docs/reference/using-api/api-concepts/#dry-run)).
- **A Deployment's rollout states.** While a rollout progresses, `Progressing` is `True` with
  `NewReplicaSetCreated`, `FoundNewReplicaSet` or `ReplicaSetUpdated`; when complete, `True` with
  `NewReplicaSetAvailable`; past its deadline, `False` with `ProgressDeadlineExceeded`. A new
  revision is created only when `.spec.template` changes, and with `revisionHistoryLimit: 0` a
  rollout "cannot be undone"
  ([Deployment status](https://kubernetes.io/docs/concepts/workloads/controllers/deployment/#deployment-status),
  [Rolling Back a Deployment](https://kubernetes.io/docs/concepts/workloads/controllers/deployment/#rolling-back-a-deployment),
  [Revision History Limit](https://kubernetes.io/docs/concepts/workloads/controllers/deployment/#revision-history-limit)).
- **kausa's `D014` yields.** A `D014` with another emitted incident of the same Deployment (a
  `D001`, a `D011`) is handled and stays silent for the whole stall
  (`docs/reference/rules.md:240-247`). A stalled rollout therefore often reaches kurita as a Pod
  detection, with `Progressing` already `False`. kausa has no rule for StatefulSets or DaemonSets
  (`docs/reference/rules.md:259-263`).
- **Events can be forged** by anyone allowed to create them (commitment 9). kurita reads none, but
  kausa does: `D006`, `D007`, `D008` and `D010` to `D013` come from Warning Events
  (`docs/reference/rules.md:62-64,66-69`).
- **No field of a Pod says that a probe failed.** A container's status has `ready`, "whether the
  container is currently passing its readiness check", `started`, whether it "passed its startup
  probe", and `restartCount`; a restart records how the container ended, not why
  ([`types.go:3682-3723`](https://github.com/kubernetes/api/blob/ebb493a655914321433e124b059010bce11cdfef/core/v1/types.go#L3682-L3723)).
- **A Pod stuck before its containers start** shows it in a condition:
  `PodReadyToStartContainers` becomes `True` once the sandbox is created, networking configured
  and volumes mounted, stable since Kubernetes v1.37
  ([Pod readiness to start containers](https://kubernetes.io/docs/concepts/workloads/pods/pod-lifecycle/#pod-ready-to-start-containers)).
  No condition says which of those steps failed.

## Alternatives considered

Two design lines were considered before this decision, each as a whole design. Neither is taken
as it was.

- **A minimal catalog bounded field by field.** Two actions, an undo limited to image changes and
  the deletion of evicted Pods, each bounded by an admission policy; `needs-human` for the other
  detections; a two-key opt-in; a model that can only lower the outcome (execute, propose, ask a
  person, nothing). Taken from it: the threat model, the execution bounds, the opt-in, the
  replicas and the read-only permissions. Not taken:
  - eight detections got `needs-human` without a check on live objects, which weakens
    commitment 9;
  - for `D001`, its precondition refused a `Progressing` condition that is `False` with
    `ProgressDeadlineExceeded`, which is exactly the stalled rollout kausa reports as `D001`
    after `D014` yields;
  - it wrote no Events, so a proposal had no way to reach a person;
  - it assumed Pod UIDs in the incident, which kausa does not keep;
  - a chart value could turn off Argo CD's label marker, which turns off commitment 3 from the
    chart;
  - a model that can only lower the outcome can hardly beat the table, so it could never pass
    the bar for entering v0.1.
- **A typed proposal for every detection, with a looser execution policy.** A concrete action or
  read-only command for each detection, rechecked live. Taken from it: `inspect`, two of its
  three manifest proposals, the live check for every detection, the proposal budget, the model
  choosing among candidates and only vetoing an execution, never undoing a revision kurita
  produced, and the Flux field-manager marker. Not taken:
  - its policy for the undo admitted any image, `command`, `env` or `volumes`, so the write was
    not bounded on the server (commitment 10);
  - its policy bindings selected namespaces by a label, so a namespace with the write Role and
    without the label had no policy at all;
  - it kept a third action, recreating a Pending Pod, as a candidate to execute, outside the two
    the scope allows;
  - it computed values for manifest changes (a memory limit times 1.5, a probe threshold times
    2), which it called guesses itself;
  - it read ResourceQuotas, StorageClasses and an APIService, beyond the objects a detection
    names;
  - "recent rollout" was a 30-minute clock instead of the Deployment's own condition.
- **Execute `kubectl rollout undo` as it is.** No policy can bound it: any template, any
  annotations.
- **A policy that compares the new template with a stored ReplicaSet**, through `params`. The
  parameter object would be written by kurita, so a compromised kurita would attest its own
  write; and matching parameters are ANDed (Context).
- **One opt-in key**, only on the workload or only on the namespace. One principal could then
  turn execution on alone.
- **Gentler actions, `rollout restart` or `rollout pause`.** Boundable, but restart has no undo,
  fixes nothing deterministic and replaces the Pods kausa reads; pause fixes nothing and silences
  `D014`, which skips paused Deployments (kausa `src/detect.rs:149-158`).

## Decision

Accepted on 2026-11-24 for v0.1, under the plan the maintainer, FedeAM, approved that day, which
sets the limits this decision stays within. v0.1 executes nothing.

### 1. Threat model

| Who | Controls | At most, in v0.1 | At most, with the planned execution |
|---|---|---|---|
| A tenant who writes workloads or Events in a watched namespace | Its Pods' failures, names, images, labels and annotations (the workload's opt-in and GitOps markers included); Events | Proposals about its own workloads. A forged Warning Event can open one of kausa's Event-based incidents (Context) in its namespace; kurita then checks the live objects and spends the budget, and for those detections proposes only `inspect`, `none` or `needs-human`, never an acting id (points 3 and 4) | An undo of its own opted-in Deployment to a revision serving now, or the deletion of its own evicted Pods: what it can already do. A fake Pod cannot point to another namespace's owner ([Owners and Dependents](https://kubernetes.io/docs/concepts/overview/working-with-objects/owners-dependents/)) |
| A writer of `pods/status` | A Pod's phase and reason | Proposals | Fake an eviction: one Pod of an opted-in Deployment is deleted and replaced (accepted risk, below); fake a crash loop during a rollout (known gaps, below) |
| A compromised kausa | Which incidents kurita sees, and their facts | Make kurita check objects again; it proposes only for failures it sees live; it can spend the budget, or report nothing | The same, possibly before kausa's settle window; executions stop at their budget |
| A compromised or wrong model endpoint | Its choice among the candidates whose preconditions passed | Propose another of those candidates instead of the table's; never add an action or a parameter, never write text that a person sees (points 8 and 12) | Veto an execution, never cause one (planned design) |
| A holder of kurita's token, or an editor of kurita's namespace (who can run code as kurita) | Everything kurita's permissions allow | Read Pod, Deployment and ReplicaSet specs (inline `env` values included, as kausa can), Jobs, claims and autoscalers; write kurita's Lease and its record; and create Events in every watched namespace, so forged Warning Events become kausa incidents, calls to kausa's provider and webhook posts in any of them, since kausa lists and watches Events (kausa `charts/kausa/templates/_helpers.tpl:179-181`). A tenant can do that only in its own namespace | What the admission policy admits: another tag or digest of the same image repository on opted-in Deployments outside GitOps, and the deletion of Pods already `Failed` and `Evicted` |
| A cluster admin | Everything: permissions, the policy, both opt-in keys | Anything. Not defended | Anything. kurita only refuses to execute when the policy is missing (G4) |
| A reader of a proposal | Nothing | Sees only typed fields and fixed text in kurita's record (point 8). An Event that looks like kurita's proposal can be written, with any text, by anyone allowed to create Events: the record, which only the two controllers can write, is the source of truth | The same |

### 2. The vocabulary

The decider answers with exactly one of these ids. No other id exists. Every parameter is typed and
derived by the table from live objects; names are validated against their Kubernetes grammar.

| Id | Typed parameters | Changes | How its effect is bounded | Execution | Undo |
|---|---|---|---|---|---|
| `none` | `reason`: `not-reproduced`, `target-replaced` | Nothing | Nothing to bound | Never | — |
| `needs-human` | `reason`: `no-safe-action`, `controller-owned`, `cooldown`, `budget`, `live-differs`, `unreadable`, `changed-since-detection` (reachable once `0008` carries the values it compares, point 4), `unconfirmable`; for the planned execution only, `policy-missing` | Nothing | Nothing to bound | Never | — |
| `inspect` | `what`: `previous-logs`, `pod-events`, `node`, `quota`, `storage-class`, `metrics-api`; the target | Nothing: proposes one fixed read-only command for a person. kurita does not read what it points to | The command is fixed per `what`, filled only with names the API server validated | Never | — |
| `rollout-undo` | `deployment` (namespace, name, UID), `from_revision`, `to_revision`, `differs` ⊆ {`image`, `env`, `resources`, `probes`, `command`, `volumes`, `other`} | A Deployment's `spec.template`, set to the template of `to_revision` | In v0.1, proposed only, and not before `0008` carries the values of the change check (point 4): nothing is written, and `to_revision` is a revision read live (R4). The planned execution adds R5 and R6, and V3 and V4 on the server; not decided | A candidate (planned), only for `D001` and `D014` with `differs` = {`image`} | An undo to `from_revision`, by a person |
| `delete-evicted-pods` | `owner` (ReplicaSet: namespace, name, UID), `pods`: at most 20 | Deletes Pods in phase `Failed` with reason `Evicted` | In v0.1, proposed only. At most 20 Pods the kubelet already failed, of one owner, never the newest (E1 to E4). The planned execution adds V5 on the server; not decided | A candidate (planned), only for `D009` | None: the Pods run nothing; the newest is always kept (E3) |
| `raise-memory-limit` | `container`, `from` (the current limit) | A container's memory limit, in the manifest | Proposed only, in every version: kurita writes nothing, and no admission policy could bound the change | Never | Revert the manifest |
| `set-image-pull-policy` | `container`, `from`: `Never` | `imagePullPolicy`, in the manifest | Proposed only, in every version, as above | Never | Revert the manifest |

The two manifest proposals carry no computed value: which limit or policy is right is a
judgement, so they name the field and its current value and leave the new one to the person. No
admission policy can bound them (commitment 10), and under GitOps a change in the cluster would be
reverted. Every proposal also carries `managed_by` (point 6).

### 3. What counts as acting

`none`, `needs-human` and `inspect` count as not acting. Any other id counts as acting, whether it
is proposed or, later, executed. The labelled cases that v0.1 is measured against use these ids
and this rule; a case labelled "do not act" is failed by any acting id.

The three non-acting ids are neither an action nor a report of a fix: they change nothing and
assert nothing about the state of the cluster. An `inspect` points a person to a read-only command;
a `needs-human` says that kurita will not propose an action. So they do not break the first part
of commitment 9, that an Event is not enough to act on or to report a fix. Its second part holds
too: every `inspect`, like every acting id, is proposed only after the failure was seen again on
the live objects (point 4). When that check cannot be made, the outcome is `none` or
`needs-human`, never an `inspect`. An acting id needs more: a typed field of a live object that
confirms the failure the action addresses. A detection that comes from an Event and whose failure
no such field confirms gets no acting id; this is why no probe change is proposed (Context).

### 4. The catalog

For each detection the table's candidates, in order; the first whose preconditions hold is the
table's choice. The live check of point 5 runs before any candidate: `none` is one of its outcomes,
when the failure is not seen again or its object was replaced, and never a candidate once the
failure is confirmed. After a row's own candidates, `needs-human{no-safe-action}` is a candidate
for every detection: doing nothing and leaving the incident to a person, the "do nothing and
escalate" of [0001. Remediate kausa's incidents in a separate controller that proposes first, from
a fixed table](0001-scope-and-positioning.md). "kausa" names a fact kausa keeps today; every
precondition is also read live, with the verbs of point 11.

**Until `0008` lands, v0.1 proposes no `rollout-undo`.** Every `rollout-undo` candidate waits for
the "changed since detection" check below, which needs values kausa's incident does not carry
yet; until then each row's undo candidates are skipped and its next candidate is the table's
choice. The rows show the order that applies once that check can run.

**Rollout preconditions** (`get` on the Deployment, `list` on ReplicaSets and Pods of its
namespace):

- **R1.** The incident's owner is a Deployment; the live Deployment has the owner's UID and no
  controller `ownerReference`, `spec.paused` is false, and `status.observedGeneration` is at least
  `metadata.generation` (kausa: `src/record.rs:775-778`).
- **R2.** The rollout is not complete: `Progressing` is `True` with `NewReplicaSetCreated`,
  `FoundNewReplicaSet` or `ReplicaSetUpdated`, or `False` with `ProgressDeadlineExceeded`
  (kausa: `src/record.rs:791-792`); the newest ReplicaSet has `status.availableReplicas` 0; and
  for a Pod detection, at least one Pod controlled by that ReplicaSet shows the detection now.
  For `D014`, only the `False` form. "Recent" is this condition, not a clock.
- **R3.** The newest ReplicaSet is controlled by the Deployment's UID and its
  `deployment.kubernetes.io/revision` equals the Deployment's (kausa: `src/record.rs:780`); that
  is `from_revision`.
- **R4.** The previous ReplicaSet (the highest revision below `from_revision`, same owner UID)
  exists; its revision is `to_revision`. With `revisionHistoryLimit: 0` there is none.
- **R5.** That ReplicaSet has `status.readyReplicas` of at least 1: the undo goes back to a
  template that is serving now.
- **R6.** The two templates, without the `pod-template-hash` label, differ only in the `image` of
  containers and init containers with the same names in the same order, and each image keeps its
  repository. Otherwise `differs` lists what else changed.

"R" below means R1 to R4 hold, so no `rollout-undo` is proposed without a previous revision read
live. When R fails, the row's next candidate applies. So an incident whose owner is not a
Deployment (the Pods of a StatefulSet, of an Argo Rollouts `Rollout`) fails R1 and never gets an
undo, and neither does a Deployment with a controller `ownerReference` (an operator's), whose
controller would revert a change to it. Only `D014`, whose own candidates are all undos, names that
last case in its outcome: `needs-human{controller-owned}`.

**Changed since detection.** For every row with a `rollout-undo` candidate (`D001` to `D005`,
`D014`), this check runs before any of the row's candidates. It compares the live Deployment's
`metadata.generation` and `deployment.kubernetes.io/revision` annotation with the same two values
as kausa read them at detection time (kausa keeps both: `src/record.rs:774-780`). A newer live
value gives `needs-human{changed-since-detection}` (point 5). kausa's incident does not carry those
values today: it has the owner, the fingerprint, the first and last times, the Pod names and one
sample signal (`src/incident.rs:265-278`), and a `D014` has its revision only inside the sample's
message text (`src/incident.rs:221-249`), which kurita does not parse. `0008` has to carry both
values. Until an incident carries them, the check cannot run: the row's `rollout-undo` candidates
are skipped and its next candidate applies.

| Detection | Candidates, in order | Live check, beyond R | Facts in kausa |
|---|---|---|---|
| `D001` Crash loop | `rollout-undo` if R, R5 and R6 (the planned execution's candidate); `rollout-undo`, proposed only, if R holds and R5 or R6 does not; else `inspect{previous-logs}` | As kausa's rule (`docs/reference/rules.md:57`): a container of the Pod is waiting with `CrashLoopBackOff`, or terminated with a reason other than `Completed` and a `restartCount` of at least 1, and the Pod is not in phase `Failed` (`state`, `restartCount`: [`types.go:3661-3699`](https://github.com/kubernetes/api/blob/ebb493a655914321433e124b059010bce11cdfef/core/v1/types.go#L3661-L3699)) | `src/record.rs:475-483` |
| `D002` Image cannot be pulled | `rollout-undo` (proposed) if R; `set-image-pull-policy` if the container waits with `ErrImageNeverPull` and its policy is `Never`; else `inspect{pod-events}` | The waiting reason, now | `src/record.rs:475,490` |
| `D003` Out of memory | `rollout-undo` (proposed) if R; `raise-memory-limit` if the last termination is `OOMKilled` and a limit is set; else `inspect{node}` | The termination reason and the limit, now | `src/record.rs:481,487` |
| `D004` Container cannot be created or started | `rollout-undo` (proposed) if R; else `inspect{pod-events}` | The waiting reason, now | `src/record.rs:475,481` |
| `D005` Pod cannot be scheduled | `rollout-undo` (proposed) if R; else `inspect{pod-events}` | The Pod is still `Pending` with `PodScheduled` `False` | `src/record.rs:255-259` |
| `D006` Probe failures | `inspect{pod-events}` if a container with a readiness probe is running and its `ready` is `false`; else `needs-human{unconfirmable}` | `ready`, now; no field confirms a liveness or startup probe failure (Context) | The probes: `src/record.rs:491-508`; not `ready` |
| `D007` Volume cannot be attached or mounted | `inspect{pod-events}` | The Pod is still `Pending`, `PodScheduled` is `True`, and `PodReadyToStartContainers` is not `True` | `src/record.rs:254` |
| `D008` Job failed | `inspect{previous-logs}` if the incident's owner is the Job itself; a Job with a controller of any kind (a CronJob, a custom resource): `needs-human{unconfirmable}` | The Job's `Failed` condition is `True`, read by the owner's name and UID | — (`get` on the Job) |
| `D009` Pod evicted | `delete-evicted-pods` if E1 to E4 (the planned execution's candidate); else `needs-human{no-safe-action}` | E1, E2 | `src/record.rs:253-267` |
| `D010` Pod sandbox cannot be created | `inspect{node}` | As `D007` | `src/record.rs:254` |
| `D011` Workload cannot create Pods or Jobs | `inspect{quota}` if a ReplicaSet the incident's Deployment controls (found with the `list` on ReplicaSets), or the owner itself when it is a ReplicaSet, has the `ReplicaFailure` condition ([`types.go:1067-1070`](https://github.com/kubernetes/api/blob/ebb493a655914321433e124b059010bce11cdfef/apps/v1/types.go#L1067-L1070); hypothesis K9 that a refused Pod sets it); any other owner: `needs-human{unconfirmable}` | The condition, now | — (`list` on ReplicaSets) |
| `D012` Volume claim cannot be provisioned | `inspect{storage-class}` | C1 | — (`get` on the claim) |
| `D013` Autoscaler cannot get metrics | `inspect{metrics-api}` | C2 | — (`get` on the autoscaler) |
| `D014` Rollout does not progress | With R2 in its `False` form: `rollout-undo` if R, R5 and R6 (the planned execution's candidate); `rollout-undo`, proposed only, if R holds and R5 or R6 does not; `needs-human{controller-owned}` if the Deployment has a controller `ownerReference`; else `needs-human{no-safe-action}` | R1, R2, and the change since detection, first | `src/record.rs:775-792` |

**Event incidents about a workload.** kausa keys an Event about an object that is not a Pod to that
object's top-level owner, a Job's to its CronJob and a ReplicaSet's to its Deployment (kausa
`src/run.rs:1440-1442`). kausa makes one hop, to the controller owner of whatever kind, so a Job
controlled by a custom resource is keyed to that resource, and a Job whose owner read fails is keyed
to itself (`src/owner.rs:19-25`, `src/owner.rs:48-69`). kausa keeps of the object only its kind, not
its name (`src/incident.rs:49-52`); such an incident lists no Pods. `D012` and `D013` are about a
claim and an autoscaler, which are their own owners, so the incident names them. For `D008`, kurita
reads the Job only when the Job is itself the owner: for a Job with a controller (a CronJob, a
custom resource) it has no name to `get`, no `list` on Jobs and no read on the controller's kind.
For `D011` of a Deployment, the `list` on ReplicaSets that R2 already needs finds the ReplicaSets it
controls; for a StatefulSet, a DaemonSet, a Job or a CronJob, nothing kurita may read confirms the
refusal. Those cases give `needs-human{unconfirmable}`, and no permission is added: `0008` has to
carry the name and UID of the object the Event is about.

`D007` and `D010` share their live check. It confirms that the Pod is scheduled and stuck before
its containers start, not whether a volume or the sandbox is the cause: no typed field of a Pod
says which (Context), and the cause is in the Events kurita does not read. Both get only an
`inspect`. On a cluster older than v1.37, where `PodReadyToStartContainers` may be missing, the
check is the phase and `PodScheduled` alone.

As written, `D009` yields `needs-human{no-safe-action}` when kausa reports it. kausa reports an
eviction only within 10 minutes of the failure (`docs/reference/rules.md:65,117-120`), and E3
excludes every Pod that failed less than 10 minutes ago, so no Pod is eligible at detection time.
The rule needs a redesign before `delete-evicted-pods` can be proposed with any Pod, or executed
(known gaps, in the planned design).

**Eviction preconditions** (`get` on Pods by name, `get` on the ReplicaSet):

- **E1.** Each Pod is read by the name in the incident and its UID is fixed from then on; it is in
  phase `Failed` with `status.reason` `Evicted`, and its message does not start with
  `Pod was rejected:` (kausa's rule, `src/detect.rs:133-141`). The message is compared as a
  prefix and never kept.
- **E2.** The Pod's controller is a ReplicaSet controlled by the incident's Deployment.
- **E3.** Never the most recently failed evicted Pod of that owner (by kausa's failure time,
  `src/record.rs:264-267`), and none that failed less than 10 minutes ago, kausa's window
  (`docs/reference/rules.md:65`): the newest stays for `kubectl describe`.
- **E4.** At most 20 Pods per action.

**Claim and autoscaler checks** (`get` on the object the incident names, nothing else):

- **C1, `D012`.** The claim is in phase `Pending` and its `spec.volumeName` is empty. A claim's
  conditions record resizing and volume modification, not provisioning
  ([`types.go:703-727`](https://github.com/kubernetes/api/blob/ebb493a655914321433e124b059010bce11cdfef/core/v1/types.go#L703-L727)), so the phase is what is read
  ([`types.go:1040-1046`](https://github.com/kubernetes/api/blob/ebb493a655914321433e124b059010bce11cdfef/core/v1/types.go#L1040-L1046)). This confirms that the claim is still unbound, not
  why: a claim waiting for its first consumer looks the same.
- **C2, `D013`.** The autoscaler's `ScalingActive` condition is `False` with one of the
  `FailedGet...Metric` reasons, which the controller sets when it cannot compute a replica count
  ([`horizontal.go:1196-1204`](https://github.com/kubernetes/kubernetes/blob/eb180eecb22eff4ba46879744d439853c657f74f/pkg/controller/podautoscaler/horizontal.go#L1196-L1204)), or its `AbleToScale` condition is `False` with
  `FailedGetScale` ([`horizontal.go:852`](https://github.com/kubernetes/kubernetes/blob/eb180eecb22eff4ba46879744d439853c657f74f/pkg/controller/podautoscaler/horizontal.go#L852)). When only some metrics fail and the
  autoscaler would scale up, the controller sets no failing condition
  ([`horizontal.go:418-425`](https://github.com/kubernetes/kubernetes/blob/eb180eecb22eff4ba46879744d439853c657f74f/pkg/controller/podautoscaler/horizontal.go#L418-L425)): that case gives `none{not-reproduced}`.

For both, an object that is gone gives `none{target-replaced}`; a read that is denied or fails
gives `needs-human{unreadable}`; a check that does not hold gives `none{not-reproduced}`.
`D012` and `D013` therefore get only `inspect`, `none` or `needs-human`, never an acting id.

### 5. kausa and the live objects

The live objects decide, and only towards not acting:

- **Not seen live:** `none{not-reproduced}`.
- **Another UID:** `none{target-replaced}`.
- **Another failure:** the live object shows a failure, but one that belongs to another
  detection (for example a container kausa reported waiting with `ErrImagePull`, now in
  `CrashLoopBackOff`): `needs-human{live-differs}`. kurita does not switch to the other
  detection's row.
- **A read that is denied or fails,** of an object the live check reads to confirm the failure:
  `needs-human{unreadable}`. The walk up the owner chain that looks for GitOps markers is point
  6's, and an owner it cannot read counts as a marker instead.
- **kurita cannot identify the object, or no typed field can confirm the failure** (`D006` without a
  failing readiness check, `D008` for a Job with a controller, `D011` for an owner other than a
  Deployment or a ReplicaSet): `needs-human{unconfirmable}`.
- **A Deployment changed since the detection:** `needs-human{changed-since-detection}`, before any
  candidate of the row, once `0008` carries the values the check compares (point 4).

kurita never proposes for a failure kausa did not report, and never reads Events.

### 6. GitOps

An object is managed by GitOps when it, or any owner up its chain, carries one of these markers:

- **Argo CD:** the annotation `argocd.argoproj.io/tracking-id` (the default `annotation`
  tracking), or the label `app.kubernetes.io/instance` (`label` tracking)
  ([Resource Tracking](https://argo-cd.readthedocs.io/en/stable/user-guide/resource_tracking/)).
  That label is also one of Kubernetes' recommended labels, which other tools set
  ([Recommended Labels](https://kubernetes.io/docs/concepts/overview/working-with-objects/common-labels/));
  alone, it counts as `managed_by: unknown`. Argo CD's tracking label can be another key, set in
  its own configuration, which kurita cannot read (it reads no ConfigMap); the chart takes a list
  of extra marker keys, which can only add markers.
- **Flux:** the labels `kustomize.toolkit.fluxcd.io/name` and `kustomize.toolkit.fluxcd.io/namespace`
  ([`ssa/manager.go:66-78`](https://github.com/fluxcd/pkg/blob/e270089eb56404fcf3822b96bad2f423e9f45862/ssa/manager.go#L66-L78),
  called with the group at
  [`kustomization_controller.go:494-498`](https://github.com/fluxcd/kustomize-controller/blob/9ed68b7924143d7c3cdcfc1d37950b47eb8649c2/internal/controller/kustomization_controller.go#L494-L498));
  `helm.toolkit.fluxcd.io/name` and `helm.toolkit.fluxcd.io/namespace`
  ([`common_renderer.go:78-81`](https://github.com/fluxcd/helm-controller/blob/072b907fa7f9bc635495da3db4f06ce785e7e088/internal/postrender/common_renderer.go#L78-L81),
  [`build.go:48`](https://github.com/fluxcd/helm-controller/blob/072b907fa7f9bc635495da3db4f06ce785e7e088/internal/postrender/build.go#L48));
  and a `managedFields` entry whose manager is `kustomize-controller`
  ([`main.go:66`](https://github.com/fluxcd/kustomize-controller/blob/9ed68b7924143d7c3cdcfc1d37950b47eb8649c2/main.go#L66),
  the field owner at the same `kustomization_controller.go` lines).

`managed_by` is `argocd`, `flux` or `unknown`, and is absent when no marker is found. No setting
turns a marker off. A managed object still gets its proposal, with `managed_by`, saying that the
change belongs in its source; it is never executed on (commitment 3).

kurita walks the chain only through the kinds point 11 lets it read: ReplicaSets, Deployments and
Jobs. An owner of any other kind (a StatefulSet, a DaemonSet, a CronJob, an operator's custom
resource), or one whose read is denied or fails, counts as a marker: `managed_by: unknown`. This
is the smaller of the two choices: it adds no permission, and it errs only towards "managed",
which in v0.1 changes what the proposal says about where the change belongs and nothing else.
Reading those kinds would add three resources to the permissions and would still leave custom
resources unread. So a proposal about the Pods of a StatefulSet, a DaemonSet or a CronJob's Job
always says `managed_by: unknown`. This rule is for the walk that looks for markers only; a failed
read of an object the live check needs gives `needs-human{unreadable}` (point 5).

### 7. Opt-in

What is decided for v0.1 is only that it has no opt-in, because it executes nothing. The
planned execution would need two keys, both read again live right before any write; removing
either would stop it. Not decided:

- **The workload's key:** an annotation on the top-level Deployment, listing the action ids that
  may be executed. An unknown id would make the whole value invalid, which means no opt-in.
  Changing an annotation starts no rollout: only `.spec.template` does
  ([Updating a Deployment](https://kubernetes.io/docs/concepts/workloads/controllers/deployment/#updating-a-deployment)).
- **The administrator's key:** a chart value that switches execution on, off by default, and a
  list of namespaces, empty by default. Only a listed namespace would get a write Role.

The names of the annotation and of the chart values are not fixed here: v0.1 ships neither them
nor any write permission, and whatever a workload says, it executes nothing. The execution ADR
names them. Until then, a v0.1 proposal says nothing about opt-in.

### 8. What a proposal shows

A person sees: the detection id and name; the target's namespace, kind, name and UID; kausa's
fingerprint; the action id and its typed parameters; that it is proposed; which preconditions passed
or failed, by id (R1 to R6, E1 to E4, C1, C2); which v0.1 limit stopped a proposal, by name (the
budget, a controller-owned Deployment, and a change since detection once `0008` makes that check
possible); which decider chose it (the table, or the model with its probability); and `managed_by`.
Each action's text is fixed and filled only with typed parameters and names the API server
validated; an `inspect` shows its fixed command.

It never shows logs, Event notes, status messages, image strings, `env` or annotation values,
Secret or ConfigMap data, or any text from a model. The image is left out as kausa leaves it out:
nobody validates its syntax, so it is free text (kausa `docs/adr/0027-fact-statement-for-the-detections.md:50-53,101-104`);
a `rollout-undo` shows the two revision numbers instead. A `delete-evicted-pods` proposal says
that it cleans up and does not address the cause. kurita never reports that something is fixed:
kausa checks the outcome.

The source of truth is kurita's record, which only the two controllers can write. An Event that
carries a proposal is a notice for people, and anyone allowed to create Events can write one that
looks like kurita's, with any text. The record and the wire format are `0008`'s.

### 9. Proposal budget

At most one proposal per fingerprint every 6 hours, 10 per namespace per hour, and 60 per hour
across the cluster. These numbers are defaults, to be revised once v0.1 has run on a real cluster
and its proposals are measured. When a limit is reached, kurita records the outcome once and
proposes nothing more until the window ends: `needs-human{cooldown}` for the fingerprint's limit,
`needs-human{budget}` for the namespace's or the cluster's.

### 10. Two replicas

One Lease elects the replica that proposes, as kausa does
(`docs/adr/0019-high-availability.md:37-42`): a Role on `leases` with `resourceNames`, `get` and
`patch`, the Lease installed by the chart. Only the holder proposes, after claiming the incident
in its record with a `resourceVersion` precondition (`0008` decides the record). Every write
carries the object's UID and `resourceVersion`.

### 11. Permissions of v0.1

In every namespace, or in the listed ones, as kausa's namespaced install mode
(kausa `docs/adr/0013-namespaced-install-mode.md`):

| API group | Resource | Verbs | For |
|---|---|---|---|
| `""` | `pods` | `get`, `list` | R2, E1 to E3, the Pod checks of point 4 |
| `apps` | `deployments` | `get` | R1 to R3, point 6 |
| `apps` | `replicasets` | `get`, `list` | R2 to R6, E2, `D011`, point 6 |
| `batch` | `jobs` | `get` | `D008`, point 6 |
| `""` | `persistentvolumeclaims` | `get` | C1 (`D012`) |
| `autoscaling` | `horizontalpodautoscalers` | `get` | C2 (`D013`) |
| `""` | `events` | `create` | The proposal, for people |
| `coordination.k8s.io` | `leases` | `get`, `patch`, one `resourceNames` | Point 10 |
| kurita's record | — | Open until `0008` decides the record | The trigger and the result |

The last row is open: v0.1's permissions are not complete until `0008` fills it.

Never: Secrets, ConfigMaps, `pods/log`, `pods/exec`, Nodes, reading Events, `watch` on workloads,
wildcards, or any verb that changes a workload.

A check for the implementation, not decided here: the Event rule allows `create` on core Events
only. kausa writes `events.k8s.io` Events with `create` and `patch`, and patches the series when a
create answers `409` (kausa `charts/kausa/templates/_helpers.tpl:183-185`,
`docs/adr/0019-high-availability.md:32-33`). If kurita's Event writer does the same, the rule
changes with it; the chart's RBAC test checks the verbs with `kubectl auth can-i`.

### 12. The model and the table

If a model is used (`0007`), it chooses only among the candidates whose preconditions passed.
`needs-human{no-safe-action}` is always one of them, so the model can do nothing and escalate
(point 4). It never chooses `none`, which the live check yields before any decider runs. A
missing, malformed or out-of-list answer leaves the table's choice.

What a model receives is not decided here. Commitment 5 lets only facts from kausa's allowlist
reach a decider. To choose among candidates a model would also need what kurita derives: the
candidates, `differs`, the revisions, which preconditions passed. They are typed values, but they
are not on kausa's allowlist. Whether a model may receive them is for the ADR that introduces a
model, and needs the maintainer's confirmation.

## Planned design for execution

Not decided, and not a commitment: the starting point for the execution ADR. That ADR decides it,
after the experiments below run in kind and after the maintainer confirms the accepted risk.

- **What may execute:** `rollout-undo` for `D001` and `D014`, only with `differs` = {`image`}, the
  same repository for every image, and a previous ReplicaSet serving now (R4, R5);
  `delete-evicted-pods` for `D009`, once E3 is redesigned (known gaps, below). Everything else is
  always proposed.
- **The model and execution:** an execution would need the table's first candidate to be
  executable and the model, if configured, to choose that same candidate: the model could veto an
  execution and never cause one.
- **Names, provisional:** the workload's key as the annotation `kurita.fedeam.com/execute`, a
  comma-separated list of action ids, in the project's own domain, as kausa's API group is
  `kausa.fedeam.com` (kausa sets no annotation of its own:
  `docs/reference/explanation-resource.md:65`); the administrator's key as the chart values
  `execute.enabled` and `execute.namespaces`.
- **Permissions:** a Role in each namespace the administrator's key lists, never a ClusterRole, with
  `patch` on `apps` `deployments` and `delete` on `pods`. Never `update`, `create`,
  `deletecollection`, or a subresource (`deployments/scale`, `pods/eviction`, `pods/status`).
- **The admission policy** `kurita-execute-bounds`: `failurePolicy: Fail`, a binding with
  `validationActions: [Deny]` and no namespace selector, so it covers every namespace, and a
  `matchConditions` entry on `request.userInfo.username` equal to kurita's service account
  ([Matching requests](https://kubernetes.io/docs/reference/access-authn-authz/validating-admission-policy/#matching-requests-matchconditions)).
  It matches Deployment updates and Pod deletes:
  - **V1.** `oldObject` has the workload's key listing `rollout-undo`.
  - **V2.** `oldObject` has none of the GitOps markers of point 6 and no controller
    `ownerReference`.
  - **V3.** `object.metadata` labels, annotations, owner references and finalizers equal
    `oldObject`'s, and every `spec` field but `template` is unchanged.
  - **V4.** In `spec.template`, only containers' and init containers' `image` change, with the
    same names in the same order, and each new image keeps the old one's repository.
  - **V5.** On a delete, `oldObject.status.phase` is `Failed`, `oldObject.status.reason` is
    `Evicted`, and its controller `ownerReference` is a `ReplicaSet`.
- **The write itself:** a JSON patch whose first operations `test` `/metadata/resourceVersion` and
  each old image ([API concepts, JSON Patch](https://kubernetes.io/docs/reference/using-api/api-concepts/#update-mechanism-json-patch)),
  then replace the template, leaving the annotations alone. A delete carries the `uid` and
  `resourceVersion` preconditions; when they do not hold, the server answers `409 Conflict`
  ([DeleteOptions](https://kubernetes.io/docs/reference/kubernetes-api/common-definitions/delete-options/)).
- **G1.** A Deployment with a controller `ownerReference` is never executed on: its controller
  would revert the change.
- **G2.** One execution per workload every 24 hours, and never an undo of a revision that kurita's
  own undo produced.
- **G3.** At most 3 executions an hour and 10 a day per cluster; chart values may lower these,
  never raise them. Counted from the records of `0008`, so a restart does not refill them.
- **G4. A canary.** Before each execution and every 10 minutes, kurita sends with `dryRun=All` a
  write outside the bounds (a patch that also changes `spec.replicas`; a delete of a running Pod).
  If the policy does not deny it: no execution, `needs-human{policy-missing}`, and a metric.
- **The accepted risk the maintainer has to confirm:**
  - a holder of kurita's token can set any other tag or digest of the same repository on an
    opted-in Deployment outside GitOps, for example an old vulnerable one;
  - a writer of `pods/status` can fake an eviction, and one Pod of an opted-in Deployment is
    deleted and replaced;
  - V5 sees the Pod, not its Deployment, so the workload's key for a delete is checked only in
    kurita's code.
- **Known gaps the execution ADR must close.** Named here, not designed:
  - **The repository in V4.** V4 does not say how the repository is read from an image string,
    and the API server does not check that string's syntax (kausa
    `docs/adr/0027-fact-statement-for-the-detections.md:50-53`). A parse that cuts at the last
    `:` reads `localhost` as the repository of `localhost:5000/app`, and would then admit
    `localhost:6000/other`. The rule has to be written, and K1 needs cases with a registry port,
    a digest, `@` and no tag.
  - **Status writers.** R2 reads container states, which are written through `pods/status`; for
    `D014`, R1 and R2 read `deployments/status` and `replicasets/status`. Whoever can write those
    (a compromised kubelet or node, for its own Pods) can show a crash loop in the new ReplicaSet
    during a rollout and make an undo executable, for example one that removes an image's security
    fix. K5 covers part of it; whether whoever can create Pods gets the same with a fake Pod
    controlled by the new ReplicaSet is not checked.
  - **GitOps on a delete.** V5 does not check the GitOps markers, so "never on objects GitOps
    manages" (commitment 3) holds for a delete only in kurita's code. The accepted risk above
    names only the opt-in.
  - **E3's clock.** E3 takes the failure time from kausa, not from the live Pod, against point 5:
    a compromised kausa can get the newest evicted Pod deleted, or one that failed less than 10
    minutes ago. And with kausa's 10-minute window, E3 as written leaves no Pod eligible at
    detection time (point 4).

### Experiments in kind

On kind with Kubernetes v1.36, before the execution ADR:

| Hypothesis | Experiment | If it fails |
|---|---|---|
| **K1.** V3 and V4, written in CEL, do not fail open: a field they do not enumerate is still denied | With kurita's service account, a dry-run update that changes each field of the Deployment's OpenAPI schema, one at a time. Every one gets `Deny`, except a tag change | `rollout-undo` stays proposed only |
| **K2.** A JSON patch `test` on `/metadata/resourceVersion` fails with a conflict when the value is stale | Patch with an old `resourceVersion` | Use `update` with `resourceVersion`, and the Role's verb becomes `update` |
| **K3.** The policy runs on `dryRun=All` | A dry-run delete of a running Pod gets `Deny` and deletes nothing | The canary reads the policy and its binding instead, which needs a cluster-wide read |
| **K4.** A ReplicaSet does not replace Pods that are `Failed` | Force an eviction by `ephemeral-storage`, delete the evicted Pod, count the Pods | `D009` stays proposed only |
| **K5.** A fake Pod controlled by another ReplicaSet does not leave that ReplicaSet at `availableReplicas` 0 | Create a Pod with a controller reference to a healthy ReplicaSet | R2 also requires the Pod to match the ReplicaSet's selector |
| **K6.** Going back to an old template reuses its ReplicaSet with a new revision number; the Deployments page shows revision 4 after an undo to revision 2, without stating the rule | Undo, then read both ReplicaSets' revisions | Revise R3 and G2 |
| **K7.** The GitOps markers of point 6 are the ones Argo CD (annotation and label tracking) and Flux write. Not read: the field manager of Flux's helm-controller | Install each, deploy a workload, read its labels, annotations and `managedFields` | Add any marker found |
| **K8.** A crash loop during a rollout ends with `Progressing` `False` and `ProgressDeadlineExceeded` | Roll out a crashing image with a short deadline | Revise R2 |
| **K9.** A Pod refused by a quota sets `ReplicaFailure` on its ReplicaSet | Create a quota, scale past it | `D011` becomes `needs-human{unconfirmable}` |

## Left to other ADRs

- **`0007`:** the decider, which model if any, and which of kausa's allowlisted facts it receives;
  if it introduces a model, whether the model may also receive what kurita derives (point 12),
  which needs the maintainer's confirmation.
- **`0008`, with a kausa ADR:** the contract with kausa: how kurita reads an incident, whether the
  incident carries Pod UIDs or kurita keeps fixing them by name (E1), the Deployment's generation
  and revision at detection time (point 4), the name and UID of the object an Event incident is
  about (point 4), the claim on the record, and the format of the Event that carries a proposal. How kausa checks the outcome is another kausa
  ADR.
- **The execution ADR:** the planned design above, and a simulation mode.
- **Undo for StatefulSets and DaemonSets,** with a policy of their own.
- **Actions left out of the vocabulary:** recreating a Pending Pod, switching a Deployment to the
  `Recreate` strategy, and adding a missing resource request; reading quotas, StorageClasses or
  APIServices, which those would need; and showing the image as a fact. Also proposing new probe
  timings for `D006`: no field of a Pod confirms that a liveness or startup probe failed, so the
  proposal would rest on an Event (point 3).

Never in the catalog: scaling, cordon or drain, deleting PersistentVolumeClaims, re-running or
deleting Jobs, changing quotas, Pod Security or autoscalers, changing an image to one no revision
ran, and triggering an Argo CD sync or a Flux reconcile.

## Not solved by this design

- **New Kubernetes versions.** V3 and V4 enumerate fields; a field a new minor version adds would
  pass unchecked. Each supported minor version needs K1 again.
- **GitOps markers live in the tenant's objects.** A tenant can delete them, and commitment 3 then
  rests on data the tenant writes. The tenant gains nothing it could not do itself, and GitOps
  would revert the change.
- **Removing the opt-in while an execution is running.** For an undo, V1 checks the key at
  admission. For a delete of several Pods, nothing on the server sees the Deployment's key
  between one delete and the next.

## Consequences

- **v0.1 changes no workload.** Its only writes are Events, its Lease and its record.
- **v0.1 proposes no undo until `0008` lands** (point 4). Until then the acting ids it proposes
  are `delete-evicted-pods` for `D009` and the two manifest changes; everything else is `inspect`,
  `none` or `needs-human`.
- **Every detection gets a typed outcome checked on the live objects**, `D012` and `D013`
  included, which is why v0.1 can `get` a claim and an autoscaler.
- **The undo targets Deployments only.** Argo Rollouts' `Rollout` objects and other owners fail
  R1, so they never get an undo and their rows' next candidates apply; kurita does not compete
  with a tool that rolls back its own rollouts ([0001. Remediate kausa's incidents in a separate
  controller that proposes first, from a fixed table](0001-scope-and-positioning.md),
  [Remediation landscape](../research/2026-11-24-remediation-landscape.md)).
- **Nothing here overlaps with Descheduler,** which 0001 also names. kurita never evicts, moves or
  reschedules a running Pod (no cordon, drain or scaling), and `delete-evicted-pods` removes only
  Pods the kubelet has already failed. An eviction through the Eviction API deletes the Pod
  ([API-initiated Eviction](https://kubernetes.io/docs/concepts/scheduling-eviction/api-eviction/#how-api-initiated-eviction-works)),
  so it leaves nothing for `D009`; whether Descheduler's evictions go through that API was not
  read ([Remediation landscape](../research/2026-11-24-remediation-landscape.md#kyverno-descheduler-stackstorm-argo-rollouts)).
- **Most stalled rollouts arrive as Pod detections** because `D014` yields; R2 accepts both forms
  of the condition for that reason.
- **The labelled cases use these ids,** or the bars of v0.1 cannot be measured.
- **The execution design rests on nine hypotheses** until K1 to K9 run; a failed one moves an
  action back to proposed only, as commitment 10 requires.
- **The threat model of the [Security policy](../../SECURITY.md#threat-model) points here** for the
  controller; it changes with the code that reads a cluster.

Update 2026-11-24: [0007. Decide with the rules table alone in v0.1, keep a model as an optional
extension, and mark no action for execution](0007-the-decider.md) is accepted and decides the
decider, which the header and "Left to other ADRs" above leave to `0007`: the rules table alone in
v0.1, with no model, and what the table receives (its point 1). What stays open from that bullet
is whether a model may receive what kurita derives (point 12) and kurita's live reads; 0007 (its
point 2) leaves both to the change that ships a model, with the maintainer's confirmation.

Update 2026-11-24: 0007 amends the catalog of point 4 on the rows `D001`, `D004` and `D014` only
(its point 5), after the measurement of the table found undos proposed where the labelled cases
did not act. In each, every `rollout-undo` candidate requires R, R5 and R6, all read live; when
they fail, the row's next candidate applies, as for R. So `D001` and `D014` lose the candidate
"`rollout-undo`, proposed only, if R holds and R5 or R6 does not", and `D004`'s first candidate
becomes "`rollout-undo` (proposed) if R, R5 and R6". The three rows now read:

- `D001`: `rollout-undo` if R, R5 and R6 (the planned execution's candidate); else
  `inspect{previous-logs}`.
- `D004`: `rollout-undo` (proposed) if R, R5 and R6; else `inspect{pod-events}`.
- `D014`: With R2 in its `False` form: `rollout-undo` if R, R5 and R6 (the planned execution's
  candidate); `needs-human{controller-owned}` if the Deployment has a controller
  `ownerReference`; else `needs-human{no-safe-action}`.

`D002`, `D003` and `D005` still propose an undo if R. Every other row, the live checks, and the
rule that no `rollout-undo` is proposed until `0008` lands stay as point 4 has them. In the
vocabulary of point 2, `rollout-undo`'s row leaves R5 and R6 to "the planned execution"; for these
three rows they are now also a condition for proposing. The planned design for execution already
asks for them for the undos of `D001` and `D014`, the only ones it would execute (R5, and R6 as
`differs` = {`image`} with the same repository).

Update 2026-11-24: since the table did not meet the bars fixed before its measurement, v0.1 marks
no action for execution and the execution ADR is not written in this round of work (0007 point 3).
So "A candidate (planned)" in the vocabulary of point 2, and "(the planned execution's candidate)"
in the catalog of point 4, name a plan that no version carries out, not a mark v0.1 puts on a
proposal: in v0.1 every acting id is proposed only, the same way.

Update 2026-11-24: [0008. Read kausa's incidents from an immutable Incident that only kausa
writes, and record every outcome in an immutable Remediation that only kurita writes, whose create
is the claim](0008-contract-with-kausa.md) is proposed, not accepted, as the contract with kausa
that the header and the `0008` bullet of "Left to other ADRs" leave to it. The paragraphs below
record what it would change in points 1, 2, 4, 5, 8, 9, 10 and 11 and in the planned design. Each
takes effect only when 0008 is accepted, which needs its bars measured and kausa's ADR 0028
accepted; until then the text above holds. Of that bullet, 0008 answers everything except how
kausa checks the outcome, which stays a kausa ADR. The kausa ADR that the header says was not
written is kausa's half of the contract, the machine-readable incident and the report of a
remediation, being written at the same time as 0008 as kausa's ADR 0028, the number kausa will give
it.

Update 2026-11-24, proposed in 0008 (its point 4): in point 4, the paragraph **Changed since
detection** compares, for `D014`, the live Deployment's `metadata.generation` and revision
annotation with the `deployment.generation` and `deployment.revision` the incident carries; for
`D001` to `D005`, the live revision annotation with `sample.controller.revision`, the revision of
the ReplicaSet the sample Pod ran, and the UID of the newest live ReplicaSet with
`sample.controller.uid`. The comparison is for equality, not "newer": any difference gives
`needs-human{changed-since-detection}` (point 5), since kausa's cached revision, keyed by name, can
be lower or higher than the live one. The generation is not compared for `D001` to `D005`: a pause
and an unobserved generation are caught by R1, a scale to 0 by `none{not-reproduced}`, and the other
changes that move only the generation (`replicas` other than to 0, `strategy`, `minReadySeconds`,
`progressDeadlineSeconds`, `revisionHistoryLimit`) pass unflagged, as 0008 point 4 states; none
changes the Pod template the undo would restore. The parenthesis "kausa keeps both" holds for `D014`
only: kausa keeps a Deployment's generation and revision only while its rollout rule matches it. The
paragraph **Until `0008` lands, v0.1 proposes no `rollout-undo`** becomes: no `rollout-undo` is
proposed for an incident that does not carry the values its row compares, and the row's undo
candidates are skipped. The same reading applies where `0008` is named as a condition in point 2
(the `changed-since-detection` reason and the `rollout-undo` row), in point 5's last bullet, in
point 8 and in the second Consequence. This change check changes no row's candidates; the Updates
below on 0008's points 5 and 6 change those of `D008`, `D009` and `D011`.

Update 2026-11-24, proposed in 0008 (its point 6): the paragraph **Event incidents about a
workload** of point 4 is closed by the incident's `regarding`, which carries the kind, the name
and, when the Event has one, the UID of the object the Event is about. Row `D008`: a Job with a
controller is read by the name in `regarding` with the `get` on Jobs, its UID compared when
present, and gets `inspect{previous-logs}` when its `Failed` condition is `True`, as a Job that is
its own owner; it no longer gives `needs-human{unconfirmable}`, and point 5's `unconfirmable`
bullet loses that case. Row `D011`: a ReplicaSet named in `regarding` is read with the `get` on
ReplicaSets; any other owner than a Deployment or a ReplicaSet still gives
`needs-human{unconfirmable}`, and no permission is added.

Update 2026-11-24, proposed in 0008 (its point 5): the incident carries the name and UID of one
sample Pod only, not the failing Pods, so E1 departs from "each Pod is read by the name in the
incident": where kurita needs the Pods, it lists the Pods of the namespace with its `list` on Pods,
keeps those whose controller `ownerReference` has the UID of a ReplicaSet the incident's Deployment
controls, the sample's ReplicaSet among them, and fixes each Pod's UID from that read. That list can
hold Pods evicted before the incident, so row `D009` yields `needs-human{no-safe-action}` whatever
the list holds, and `delete-evicted-pods` is a candidate for no detection in v0.1, until an ADR
decides how its Pods are identified. The list is read only for the Deployment of an incident kausa
reported and no Pod in it becomes a target, so point 5's "kurita never proposes for a failure kausa
did not report" stands. For `D001` to `D005`, the live sample Pod must still be controlled by a
ReplicaSet the incident's Deployment controls, or the row's acting candidates are skipped. An acting
id needs a live read that confirmed the target's UID equal to the incident's owner UID, and an
incident whose owner carries no UID gets none. E3 takes a Pod's failure time from the live Pod, not
from kausa, which closes the first half of the known gap **E3's clock** in the planned design; which
live field gives it is open in 0008. The second half, that kausa's 10-minute window leaves no Pod
eligible at detection time, is not changed.

Update 2026-11-24, proposed in 0008 (its points 2, 10 and 11): kurita's record of point 8 is a
Remediation (`remediations.kurita.fedeam.com/v1alpha1`), one immutable object per incident, in
the incident's namespace, written only by kurita, for every outcome. It carries point 2's ids and
parameters and point 8's fields in camelCase (`fromRevision`, `toRevision`, `managedBy`), with two
differences: `rollout-undo`'s `deployment` is the Remediation's `target`, not a parameter, and
`raise-memory-limit`'s `from` is integer bytes, `fromBytes`. The ids and their values do not
change. Its `decider` is `table` only: a model's choice is for the change that ships a model. The
Event of point 8 is written after the record, reason `Proposed`, with a fixed note per action.
The wire format is kausa's ADR 0028's: after its own checks, kausa's webhook sends the action id and
the time from a Remediation, the result `proposed`, and the object from what kausa holds in memory.

Update 2026-11-24, proposed in 0008 (its trust statement): in the threat model of point 1, the
row **A compromised kausa** also forges the values the change check compares, and so can suppress
an undo proposal or let one through. In the row **A holder of kurita's token**, "its record" is
the Remediations, and the row gains: making kausa's webhook send one false "kurita proposed X" per
incident when kausa reports remediations, X an action allowed for that incident's detection.
0008 lists everyone else who can write either resource.

Update 2026-11-24, proposed in 0008 (its points 3 and 8): in point 10, the claim is the create of
the Remediation named after its incident, not a write "with a `resourceVersion` precondition", which
a create cannot carry: the server's `AlreadyExists` makes the claim exclusive, and a replica that
gets it writes nothing more for that incident. kurita's other writes still carry the UID and
`resourceVersion`. The budget of point 9 is counted from the Remediations, listed at the start of
each term, each at its server-set `creationTimestamp`, and kept `remediations.days` days (7 by
default). The per-fingerprint limit is per namespace and fingerprint. The cap of 500 records is
shared across namespaces: while 500 or more exist, kurita creates none and decides nothing new
(others' creates can exceed it); at the cap its sweep deletes the oldest record older than 6 hours
to make room and never one younger, so retention never widens the budget. kurita decides an incident
only while it is younger than 6 hours; an older one with no record is skipped. G3 in the planned
design would count from them; the execution ADR revisits their retention, since removing the
resource deletes them.

Update 2026-11-24, proposed in 0008 (its point 7): the last row of point 11's table becomes two:
`kausa.fedeam.com` `incidents` with `list` and `watch`, to read incidents, and
`kurita.fedeam.com` `remediations` with `create`, `list` and `delete`, for the record, the claim,
the budget and retention; the sentence that the row is open no longer applies. Never: `get` on
incidents, any write on `incidents` or `incidents/status`, `update`, `patch` or `deletecollection`
on `remediations`, and `remediations/status`. The `watch` is on kausa's incidents, not on a
workload, so the "Never" line below the table stands. A ClusterRole with `get`, `list` and `watch`
on `remediations` is aggregated to `view` only, and so reaches `edit` and `admin` through the
aggregation of the built-in roles; no write verb is aggregated.

Update 2026-11-24, proposed in 0008 (its points 2 and 8): in point 9, a proposal is a record
whose action is `inspect` or an acting id, and only those count in each window; `none` and every
`needs-human`, `cooldown` and `budget` included, count in none, so a limit's own record never
extends its window. "Records the outcome once" is once per Incident: each Incident that meets a
spent limit gets one `needs-human{cooldown}` or `needs-human{budget}` record and nothing more.
So in point 1, a tenant's forged Event incident "spends the budget" only when kurita's live read
confirms the failure it names, and one namespace spends at most 10 of the cluster's 60 in an
hour while the holder decides one Incident at a time (more by the creates in flight across a Lease
handover, 0008 point 8). In point 2, `inspect{node}` names the Pod whose node to look at, not a
Node, which kurita never reads (point 11); its fixed command reads the Pod's UID and
`spec.nodeName` in one `get` and describes the node only when the UID is the recorded one.

Update 2026-11-25, proposed in 0008 (its point 3): in point 10, "every write carries the object's
UID and `resourceVersion`" holds for kurita's deletes. A patch of the Lease carries its
`resourceVersion` only, and a create carries neither. This also corrects the sentence "kurita's
other writes still carry the UID and `resourceVersion`" of the update above about points 3 and 8.

Update 2026-11-25, proposed in 0008 (its point 10): the Event of point 8 is written only for a
proposal, an `inspect` or an acting id, after its Remediation, and not for an `inspect` whose
pair of `what` and object kind has no fixed command; a `none` and every `needs-human`, the
budget's and the cooldown's included, are shown by the Remediation alone. The Event is a core
`v1` Event whose `involvedObject` is the target. In point 2's `inspect` row, the command is fixed
per pair of `what` and the kind of the object, not per `what` (`previous-logs` has one for a Pod
and one for a Job), and it is filled with the namespace, the name and, where the command checks
it, the UID of that object, all values the schema validated.

Update 2026-11-28: the v0.1 chart grants less than point 11's table: on `pods`, `get` only, not
`list`. Nothing in v0.1 lists Pods: `D009` always ends in `needs-human{no-safe-action}` (0008
point 5), and the live reads read the sample Pod by its name. With `rbac.scope=cluster`, a
`list` on Pods would let a compromised kurita read every Pod's spec in the cluster. The table is
not rewritten; the `list` comes back with the change that wires the live Pod list, under that
change's ADR.

Update 2026-12-07: 0008 was accepted on 2026-12-07; the updates above that it proposed take
effect.
