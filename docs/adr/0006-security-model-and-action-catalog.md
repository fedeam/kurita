# 0006. Propose from a closed, typed catalog checked again on live objects, and leave execution to a later ADR bounded by an admission policy

- Status: accepted for v0.1, which only proposes. The execution design in "Planned design for
  execution" is not decided.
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
- **Events can be forged** by anyone allowed to create them (commitment 9). kurita reads none.

## Alternatives considered

Two design lines were worked out in full before this decision. Neither is taken as it was.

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
  read-only command for each detection, rechecked live. Taken from it: `inspect`, three manifest
  proposals, the live check for every detection, the proposal budget, the model choosing among
  candidates and only vetoing an execution, never undoing a revision kurita produced, and the
  Flux field-manager marker. Not taken:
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
| A tenant who writes workloads or Events in a watched namespace | Its Pods' failures, names, images, labels and annotations (the workload's opt-in and GitOps markers included); Events | Proposals about its own workloads; a forged Event changes nothing, since kurita reads none | An undo of its own opted-in Deployment to a revision serving now, or the deletion of its own evicted Pods: what it can already do. A fake Pod cannot point to another namespace's owner ([Owners and Dependents](https://kubernetes.io/docs/concepts/overview/working-with-objects/owners-dependents/)) |
| A writer of `pods/status` | A Pod's phase and reason | Proposals | Fake an eviction: one Pod of an opted-in Deployment is deleted and replaced (accepted risk, below) |
| A compromised kausa | Which incidents kurita sees, and their facts | Make kurita check objects again; it proposes only for failures it sees live; it can spend the budget, or report nothing | The same, possibly before kausa's settle window; executions stop at their budget |
| A compromised or wrong model endpoint | Its choice among the candidates | Reorder what is proposed; never add an action or a parameter, never write text that a person sees | Veto an execution, never cause one (point 12) |
| A holder of kurita's token, or an editor of kurita's namespace (who can run code as kurita) | Everything kurita's permissions allow | Read Pod, Deployment and ReplicaSet specs (inline `env` values included, as kausa can), Jobs, claims and autoscalers; write Events, kurita's Lease and its record | What the admission policy admits: another tag or digest of the same image repository on opted-in Deployments outside GitOps, and the deletion of Pods already `Failed` and `Evicted` |
| A cluster admin | Everything: permissions, the policy, both opt-in keys | Anything. Not defended | Anything. kurita only refuses to execute when the policy is missing (G6) |
| A reader of a proposal | Nothing | Sees only typed fields and fixed text (point 8) | The same |

### 2. The vocabulary

The decider answers with exactly one of these ids. No other id exists. Every parameter is typed and
derived by the table from live objects; names are validated against their Kubernetes grammar.

| Id | Typed parameters | Changes | Execution | Undo |
|---|---|---|---|---|
| `none` | `reason`: `not-reproduced`, `target-replaced`, `no-candidate` | Nothing | Never | — |
| `needs-human` | `reason`: `no-safe-action`, `not-opted-in`, `gitops-managed` (with `managed_by`: `argocd`, `flux`, `unknown`), `controller-owned`, `cooldown`, `budget`, `live-differs`, `unreadable`, `policy-missing`, `precondition-failed` (with the failed precondition ids), `changed-since-detection`, `unconfirmable` | Nothing | Never | — |
| `inspect` | `what`: `previous-logs`, `pod-events`, `node`, `quota`, `storage-class`, `metrics-api`; the target | Nothing: proposes one fixed read-only command for a person. kurita does not read what it points to | Never | — |
| `rollout-undo` | `deployment` (namespace, name, UID), `from_revision`, `to_revision`, `differs` ⊆ {`image`, `env`, `resources`, `probes`, `command`, `volumes`, `other`} | A Deployment's `spec.template`, set to the template of `to_revision` | A candidate (planned), only for `D001` and `D014` with `differs` = {`image`} | An undo to `from_revision`, by a person |
| `delete-evicted-pods` | `owner` (ReplicaSet: namespace, name, UID), `pods`: at most 20 | Deletes Pods in phase `Failed` with reason `Evicted` | A candidate (planned), only for `D009` | None: the Pods run nothing; the newest is always kept (E3) |
| `raise-memory-limit` | `container`, `from` (the current limit) | A container's memory limit, in the manifest | Never | Revert the manifest |
| `tune-probe` | `container`, `probe`: `liveness` or `startup`, `from` (its current timing fields) | One probe, in the manifest | Never | Revert the manifest |
| `set-image-pull-policy` | `container`, `Never` → `IfNotPresent` | `imagePullPolicy`, in the manifest | Never | Revert the manifest |

The three manifest proposals carry no computed value: which limit or threshold is right is a
judgement, so they name the field and its current value and leave the new one to the person. No
admission policy can bound them (commitment 10), and under GitOps a change in the cluster would be
reverted. They are proposed in every version.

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
`needs-human`, never an `inspect`.

### 4. The catalog

For each detection the table's candidates, in order; the first whose preconditions hold is the
table's choice. `none` is a candidate for every detection. "kausa" names a fact kausa keeps today;
every precondition is also read live, with the verbs of point 11.

**Rollout preconditions** (`get` on the Deployment, `list` on ReplicaSets and Pods of its
namespace):

- **R1.** The live Deployment has the incident's owner UID, `spec.paused` is false, and
  `status.observedGeneration` is at least `metadata.generation` (kausa: `src/record.rs:775-778`).
- **R2.** The rollout is not complete: `Progressing` is `True` with `NewReplicaSetCreated`,
  `FoundNewReplicaSet` or `ReplicaSetUpdated`, or `False` with `ProgressDeadlineExceeded`
  (kausa: `src/record.rs:791-792`); the newest ReplicaSet has `status.availableReplicas` 0; and
  for a Pod detection, at least one Pod controlled by that ReplicaSet shows the detection now.
  For `D014`, only the `False` form. "Recent" is this condition, not a clock.
- **R3.** The newest ReplicaSet is controlled by the Deployment's UID and its
  `deployment.kubernetes.io/revision` equals the Deployment's (kausa: `src/record.rs:780`); that
  is `from_revision`.
- **R4.** The previous ReplicaSet (the highest revision below `from_revision`, same owner UID)
  exists and has `status.readyReplicas` of at least 1: the undo goes back to a template that is
  serving now. With `revisionHistoryLimit: 0` there is none.
- **R5.** The two templates, without the `pod-template-hash` label, differ only in the `image` of
  containers and init containers with the same names in the same order, and each image keeps its
  repository. Otherwise `differs` lists what else changed.

"R" below means R1 to R3 hold. A Deployment owned by another controller (an operator) is
`needs-human{controller-owned}` (G3); an owner that is not a Deployment is
`needs-human{no-safe-action}`.

| Detection | Candidates, in order | Live check, beyond R | Facts in kausa |
|---|---|---|---|
| `D001` Crash loop | `rollout-undo` if R1 to R5 (execution candidate); `rollout-undo`, proposed only, if R holds and R4 or R5 does not; else `inspect{previous-logs}` | A container of the Pod is in `CrashLoopBackOff` or restarted | `src/record.rs:475-483` |
| `D002` Image cannot be pulled | `rollout-undo` (proposed) if R; `set-image-pull-policy` if the container waits with `ErrImageNeverPull` and its policy is `Never`; else `inspect{pod-events}` | The waiting reason, now | `src/record.rs:475,490` |
| `D003` Out of memory | `rollout-undo` (proposed) if R; `raise-memory-limit` if the last termination is `OOMKilled` and a limit is set; else `inspect{node}` | The termination reason and the limit, now | `src/record.rs:481,487` |
| `D004` Container cannot be created or started | `rollout-undo` (proposed) if R; else `inspect{pod-events}` | The waiting reason, now | `src/record.rs:475,481` |
| `D005` Pod cannot be scheduled | `rollout-undo` (proposed) if R; else `inspect{pod-events}` | The Pod is still `Pending` with `PodScheduled` `False` | `src/record.rs:255-259` |
| `D006` Probe failures | `tune-probe` if the liveness or startup probe exists, the container restarted and is not ready; else `inspect{pod-events}` | Restarts and readiness, now | `src/record.rs:491-508` |
| `D007` Volume cannot be attached or mounted | `inspect{pod-events}` | The Pod is still `Pending` | `src/record.rs:254` |
| `D008` Job failed | `inspect{previous-logs}` | The Job's `Failed` condition is `True` | — (`get` on the Job) |
| `D009` Pod evicted | `delete-evicted-pods` if E1 to E4 (execution candidate); else `needs-human{no-safe-action}` | E1, E2 | `src/record.rs:253-267` |
| `D010` Pod sandbox cannot be created | `inspect{node}` | The Pod is still `Pending` | `src/record.rs:254` |
| `D011` Workload cannot create Pods or Jobs | `inspect{quota}` if the ReplicaSet has the `ReplicaFailure` condition ([`types.go:1067-1070`](https://github.com/kubernetes/api/blob/ebb493a655914321433e124b059010bce11cdfef/apps/v1/types.go#L1067-L1070); hypothesis K9 that a refused Pod sets it); any other owner: `needs-human{unconfirmable}` | The condition, now | — |
| `D012` Volume claim cannot be provisioned | `inspect{storage-class}` | C1 | — (`get` on the claim) |
| `D013` Autoscaler cannot get metrics | `inspect{metrics-api}` | C2 | — (`get` on the autoscaler) |
| `D014` Rollout does not progress | `rollout-undo` if R1, R2 (`False` form) and R3 to R5 (execution candidate); `rollout-undo`, proposed only, if R4 or R5 does not hold; `needs-human{changed-since-detection}` if the live generation or revision is newer than the detection's | R1, R2 | `src/record.rs:775-792` |

**Eviction preconditions** (`get` on Pods by name, `get` on the ReplicaSet):

- **E1.** Each Pod is read by the name in the incident and its UID is fixed from then on; it is in
  phase `Failed` with `status.reason` `Evicted`, and its message does not start with
  `Pod was rejected:` (kausa's rule, `src/detect.rs:133-141`). The message is compared as a
  prefix and never kept.
- **E2.** The Pod's controller is a ReplicaSet controlled by the incident's Deployment.
- **E3.** Never the most recently failed evicted Pod of that owner (by kausa's failure time,
  `src/record.rs:264-267`), and none that failed less than 10 minutes ago, kausa's window
  (`docs/reference/rules.md:66`): the newest stays for `kubectl describe`.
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
gives `needs-human{unconfirmable}`; a check that does not hold gives `none{not-reproduced}`.
Either way they give only `inspect` or nothing, never an acting id.

### 5. kausa and the live objects

The live objects decide, and only towards not acting. Not seen live: `none{not-reproduced}`.
Another UID: `none{target-replaced}`. Another failure: `needs-human{live-differs}`. A read that
fails: `needs-human{unreadable}`. A Deployment changed since the detection:
`needs-human{changed-since-detection}`. kurita never proposes for a failure kausa did not report,
and never reads Events.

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

No setting turns a marker off. A managed object still gets its proposal, with `managed_by`, saying
that the change belongs in its source; it is never executed on (commitment 3).

### 7. Opt-in

Execution needs two keys, both read again live right before any write. Removing either stops
execution.

- **The workload's key:** an annotation on the top-level Deployment, listing the action ids that
  may be executed. An unknown id makes the whole value invalid, which means no opt-in. Changing an
  annotation starts no rollout: only `.spec.template` does
  ([Updating a Deployment](https://kubernetes.io/docs/concepts/workloads/controllers/deployment/#updating-a-deployment)).
- **The administrator's key:** a chart value that switches execution on, off by default, and a
  list of namespaces, empty by default. Only a listed namespace would get a write Role.

The names of the annotation and of the chart values are not fixed here: v0.1 ships neither them
nor any write permission, and whatever a workload says, it executes nothing. The execution ADR
names them. Until then, a v0.1 proposal says nothing about opt-in.

### 8. What a proposal shows

A person sees: the detection id and name; the target's namespace, kind, name and UID; kausa's
fingerprint; the action id and its typed parameters; that it is proposed; which preconditions and
guards passed or failed, by id; which decider chose it (the table, or the model with its
probability); and `managed_by`. Each action's text is fixed and filled only
with typed parameters and names the API server validated; an `inspect` shows its fixed command.

It never shows logs, Event notes, status messages, image strings, `env` or annotation values,
Secret or ConfigMap data, or any text from a model. The image is left out as kausa leaves it out:
nobody validates its syntax, so it is free text (kausa `docs/adr/0027-fact-statement-for-the-detections.md:50-53,101-104`);
a `rollout-undo` shows the two revision numbers instead. A `delete-evicted-pods` proposal says
that it cleans up and does not address the cause. kurita never reports that something is fixed:
kausa checks the outcome. The wire format is `0008`'s.

### 9. Proposal budget

At most one proposal per fingerprint every 6 hours, 10 per namespace per hour, and 60 per hour
across the cluster. These numbers are defaults, to be revised once v0.1 has run on a real cluster
and its proposals are measured. When a limit is reached, kurita records `needs-human{budget}`
once and proposes nothing more until the window ends.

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
| `apps` | `deployments` | `get`, `list` | R1 to R3, points 6 and 7 |
| `apps` | `replicasets` | `get`, `list` | R2 to R5, E2, `D011` |
| `batch` | `jobs` | `get` | `D008` |
| `""` | `persistentvolumeclaims` | `get` | C1 (`D012`) |
| `autoscaling` | `horizontalpodautoscalers` | `get` | C2 (`D013`) |
| `""` | `events` | `create` | The proposal, for people |
| `coordination.k8s.io` | `leases` | `get`, `patch`, one `resourceNames` | Point 10 |
| kurita's record | — | As `0008` decides | The trigger and the result |

Never: Secrets, ConfigMaps, `pods/log`, `pods/exec`, Nodes, reading Events, `watch` on workloads,
wildcards, or any verb that changes a workload.

### 12. The model and the table

If a model is used (`0007`), it receives the candidates as typed facts without names, and may
choose any of them to propose. A missing, malformed or out-of-list answer leaves the table's
choice. In any version, an execution needs the table's first candidate to be executable and the
model, if configured, to choose that same candidate: the model can veto an execution and never
cause one.

## Planned design for execution

Not decided, and not a commitment: the starting point for the execution ADR. That ADR decides it,
after the experiments below run in kind and after the maintainer confirms the accepted risk.

- **What may execute:** `rollout-undo` for `D001` and `D014`, only with `differs` = {`image`}, the
  same repository for every image, and a previous ReplicaSet serving now (R4);
  `delete-evicted-pods` for `D009`. Everything else is always proposed.
- **Names, provisional:** the workload's key as the annotation `kurita.fedeam.com/execute`, a
  comma-separated list of action ids, following kausa's annotation domain; the administrator's
  key as the chart values `execute.enabled` and `execute.namespaces`.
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
- **G3.** A Deployment with a controller `ownerReference` is never executed on: its controller
  would revert the change.
- **G4.** One execution per workload every 24 hours, and never an undo of a revision that kurita's
  own undo produced.
- **G5.** At most 3 executions an hour and 10 a day per cluster; chart values may lower these,
  never raise them. Counted from the records of `0008`, so a restart does not refill them.
- **G6. A canary.** Before each execution and every 10 minutes, kurita sends with `dryRun=All` a
  write outside the bounds (a patch that also changes `spec.replicas`; a delete of a running Pod).
  If the policy does not deny it: no execution, `needs-human{policy-missing}`, and a metric.
- **The accepted risk the maintainer has to confirm:**
  - a holder of kurita's token can set any other tag or digest of the same repository on an
    opted-in Deployment outside GitOps, for example an old vulnerable one;
  - a writer of `pods/status` can fake an eviction, and one Pod of an opted-in Deployment is
    deleted and replaced;
  - V5 sees the Pod, not its Deployment, so the workload's key for a delete is checked only in
    kurita's code.

### Experiments in kind

On kind with Kubernetes v1.36, before the execution ADR:

| Hypothesis | Experiment | If it fails |
|---|---|---|
| **K1.** V3 and V4, written in CEL, do not fail open: a field they do not enumerate is still denied | With kurita's service account, a dry-run update that changes each field of the Deployment's OpenAPI schema, one at a time. Every one gets `Deny`, except a tag change | `rollout-undo` stays proposed only |
| **K2.** A JSON patch `test` on `/metadata/resourceVersion` fails with a conflict when the value is stale | Patch with an old `resourceVersion` | Use `update` with `resourceVersion`, and the Role's verb becomes `update` |
| **K3.** The policy runs on `dryRun=All` | A dry-run delete of a running Pod gets `Deny` and deletes nothing | The canary reads the policy and its binding instead, which needs a cluster-wide read |
| **K4.** A ReplicaSet does not replace Pods that are `Failed` | Force an eviction by `ephemeral-storage`, delete the evicted Pod, count the Pods | `D009` stays proposed only |
| **K5.** A fake Pod controlled by another ReplicaSet does not leave that ReplicaSet at `availableReplicas` 0 | Create a Pod with a controller reference to a healthy ReplicaSet | R2 also requires the Pod to match the ReplicaSet's selector |
| **K6.** Going back to an old template reuses its ReplicaSet with a new revision number; the Deployments page shows revision 4 after an undo to revision 2, without stating the rule | Undo, then read both ReplicaSets' revisions | Revise R3 and G4 |
| **K7.** The GitOps markers of point 6 are the ones Argo CD (annotation and label tracking) and Flux write. Not read: the field manager of Flux's helm-controller | Install each, deploy a workload, read its labels, annotations and `managedFields` | Add any marker found |
| **K8.** A crash loop during a rollout ends with `Progressing` `False` and `ProgressDeadlineExceeded` | Roll out a crashing image with a short deadline | Revise R2 |
| **K9.** A Pod refused by a quota sets `ReplicaFailure` on its ReplicaSet | Create a quota, scale past it | `D011` becomes `needs-human{unconfirmable}` |

## Left to other ADRs

- **`0007`:** the decider, which model if any, and which of kausa's allowlisted facts it receives.
- **`0008`, with a kausa ADR:** the contract with kausa: how kurita reads an incident, whether the
  incident carries Pod UIDs or kurita keeps fixing them by name (E1), the claim on the record, and
  the format of the Event that carries a proposal. How kausa checks the outcome is another kausa
  ADR.
- **The execution ADR:** the planned design above, and a simulation mode.
- **Undo for StatefulSets and DaemonSets,** with a policy of their own.
- **Actions left out of the vocabulary:** recreating a Pending Pod, switching a Deployment to the
  `Recreate` strategy, and adding a missing resource request; reading quotas, StorageClasses or
  APIServices, which those would need; and showing the image as a fact.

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
- **Every detection gets a typed outcome checked on the live objects**, `D012` and `D013`
  included, which is why v0.1 can `get` a claim and an autoscaler.
- **The undo targets Deployments only.** Argo Rollouts' `Rollout` objects and other controllers
  get `needs-human{no-safe-action}`, so kurita does not compete with a tool that rolls back its
  own rollouts ([0001](0001-scope-and-positioning.md)).
- **Most stalled rollouts arrive as Pod detections** because `D014` yields; R2 accepts both forms
  of the condition for that reason.
- **The labelled cases use these ids,** or the bars of v0.1 cannot be measured.
- **The execution design rests on nine hypotheses** until K1 to K9 run; a failed one moves an
  action back to proposed only, as commitment 10 requires.
- **The threat model of the [Security policy](../../SECURITY.md#threat-model) points here** for the
  controller; it changes with the code that reads a cluster.
