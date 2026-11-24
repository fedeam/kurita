# Live reads

What the live reads of one incident request from the Kubernetes API, in which order, with which
bounds, and what each answer becomes for the decision core, as of 2026-11-24. The code is
`src/live_reads/`; its `tests` module pins every request listed here. **Nothing runs these reads
yet:** the binary does not call them, and no release wires them before
[0008](../adr/0008-contract-with-kausa.md) is accepted.

`live_reads::read` takes one typed incident, the names the incident carries (`Names`: the object,
the sample Pod, the object `regarding` names), a `kube::Client` and the extra GitOps marker keys.
It returns the core's `Observations` and the target's `managed_by`, and never fails: a read that
fails is `Failed` in the observations, and the core decides what that means
([0006](../adr/0006-security-model-and-action-catalog.md) point 5).

## Permissions

Only reads of [0006](../adr/0006-security-model-and-action-catalog.md) point 11, in the incident's
namespace:

| API group | Resource | Verbs used | Granted by 0006 §11 |
|---|---|---|---|
| `""` | `pods` | `get` | `get`, `list` |
| `apps` | `deployments` | `get` | `get` |
| `apps` | `replicasets` | `get`, `list` | `get`, `list` |
| `batch` | `jobs` | `get` | `get` |
| `""` | `persistentvolumeclaims` | `get` | `get` |
| `autoscaling` | `horizontalpodautoscalers` | `get` | `get` |

No `watch`, no Events, no write, no other resource: the module's `Resource` type lists these six
and nothing else. The `list` on `pods` that §11 grants is never needed: the only Pod rule R2 can
look for under the newest ReplicaSet is the sample Pod, and the core asks for R2 only when the
sample Pod is still under the controller kausa saw and that controller is the newest ReplicaSet,
so the sample Pod already read answers it. The test
`requests_stay_in_the_incident_namespace`, and `assert_permitted` on every request of every test,
check the verb, the resource, the namespace and the name of each request.

## The read plan

The reads of each detection, in order. Each line is made only when the ones above it found what
the core needs to go on: a read the core would not reach, because an earlier answer already
decides the outcome, is not made. "The owner" is the incident's object when it is a Deployment
with a UID; a read is "the owner" when it answers that UID.

| Detection | Reads | Made when |
|---|---|---|
| `D001` to `D007`, `D009`, `D010` (Pod detections) | 1. `get pods/<sample Pod>` | The incident carries a sample Pod |
| | 2. `get deployments/<object>` | The Pod read has the sample's UID, the owner is a Deployment, and the row has `rollout-undo` (`D001` to `D005`) or the Pod is under the controller kausa saw |
| | 3. `list replicasets` | The Deployment read is the owner, and either the Pod's controller is a ReplicaSet (the owner check), or the change since detection needs the newest ReplicaSet: a `rollout-undo` row, the failure seen live, no missing-data flag, the sample's controller a ReplicaSet with a revision, and the live revision equal to it or absent |
| `D008` | `get jobs/<regarding>`, or `get jobs/<object>` | `regarding` names a Job; else the object is a Job with a UID |
| `D011` | 1. `get deployments/<object>` | The object is a Deployment with a UID |
| | 2. `get replicasets/<regarding>`, or `list replicasets` | The Deployment read is the owner, or the object is a ReplicaSet. `regarding` names a ReplicaSet: that one; no `regarding` and an object with a UID: the list, keeping the owner's ReplicaSets, or the object itself when it is a ReplicaSet; `regarding` of another kind: nothing more |
| `D012` | `get persistentvolumeclaims/<object>` | The object is a PersistentVolumeClaim with a UID |
| `D013` | `get horizontalpodautoscalers/<object>` | The object is a HorizontalPodAutoscaler with a UID |
| `D014` | 1. `get deployments/<object>` | The object is a Deployment with a UID |
| | 2. `list replicasets` | The Deployment read is the owner and is seen live (`Progressing` `False` with `ProgressDeadlineExceeded`, not paused, `observedGeneration` at least `generation`), no missing-data flag, and its generation and revision are those at detection |
| All | The GitOps walk: `get` of the owners not read yet, at most `MAX_WALK_READS` | The target was read (see [GitOps markers](#gitops-markers)) |

A `list replicasets` keeps only the ReplicaSets the owner controls (`D011` on a ReplicaSet: that
one), and computes the template comparison only when the core can use it: for `D014`, and for a
Pod detection whose live revision is the sample's and whose Pod is still under the controller
kausa saw. A name the plan needs and the incident does not carry is `Failed` with no request.

The `Observations` a detection never reads stay `Failed`; no row looks at them.

## Bounds

| Bound | Value | What it bounds |
|---|---|---|
| `PAGE_SIZE` | 10 objects | The `limit` of each list request |
| `MAX_PAGES` | 500 pages | The list requests of one list: 5000 objects; one more page is `Failed` |
| `MAX_PAGE_BYTES` | 32 MiB | One list page's body, read frame by frame and dropped past the cap |
| `MAX_OBJECT_BYTES` | 16 MiB | One `get`'s body |
| `MAX_CONTINUE_BYTES` | 4 KiB | The continue token sent back |
| `REQUEST_TIMEOUT` | 10 s | One request, from sending it to the last byte of its body |
| `INCIDENT_DEADLINE` | 30 s | All the requests of one incident: one that would start after it is not sent, one running at it is cut |
| `MAX_WALK_READS` | 4 | The owner reads of the GitOps walk |
| `MAX_OWNERS` | 8 | The owner references of one object the walk follows; more is `unknown` |
| `MAX_CONTAINERS` | 256 | The containers of one Pod, init containers included; more is malformed |

Nothing is retried. The timeout wraps the client's whole `send`, so a retry layer in the client
the caller passes would still end at it.

**Time.** One incident's reads take at most `INCIDENT_DEADLINE`, 30 s, plus the mapping of what
was already read. Each request takes at most 10 s, and less when the deadline comes first.

**Requests.** A namespace of N ReplicaSets costs ceil(N / 10) list requests, at least one, at most
500 (a namespace with more than 5000 ReplicaSets is unreadable: `Failed`). A namespace of N Pods
costs none: Pods are only read by name. The most requests one incident can send are 1 + 1 + 500 +
4 = 506 (a Pod detection), in practice fewer, since the deadline cuts them first.

## What each answer becomes

| Answer | `get` | `list` |
|---|---|---|
| `200` with the object asked for (kind, `apiVersion`, name and namespace), mapped | `Found` | `Items` with the kept objects |
| `404` | `Gone` | `Failed` |
| Any other status (`401`, `403`, `410`, `500`...) | `Failed` | `Failed` |
| A timeout, the deadline, a body past its cap, a transport error | `Failed` | `Failed` |
| Malformed: not JSON, trailing data, another object, a field the core needs missing or of the wrong shape | `Failed` | `Failed`, for the whole list |
| A page with more than `PAGE_SIZE` items, a continue token past its cap, more than `MAX_PAGES` pages | — | `Failed` |

The body of a status other than `200` is never read. Every string of an object becomes an enum, a
flag, a number or a validated name in `src/live_reads/map.rs`; nothing of the cluster's text is
kept, logged or put in an error (there are no errors). A string outside an enum's known values
maps to the enum's "other" value, never to a known one. `404` may also mean the API is not served
(an HPA without `autoscaling/v2`); the core reads it as gone.

## GitOps markers

`managed_by` ([0006](../adr/0006-security-model-and-action-catalog.md) point 6) comes from the
target and every owner up its chain, breadth first, through ReplicaSets, Deployments and Jobs
only. The target is what the plan read: the sample Pod, the Job, the claim, the autoscaler, the
ReplicaSet `D011` names (or the first kept one with `ReplicaFailure`), else the Deployment. An
object the plan already read is not read again.

| Marker | Counts as |
|---|---|
| Annotation `argocd.argoproj.io/tracking-id` | Argo CD |
| Label `app.kubernetes.io/instance` without the annotation above | `unknown` (Argo CD's label tracking, or any tool that sets the recommended label) |
| A label `kustomize.toolkit.fluxcd.io/name` or `/namespace`, `helm.toolkit.fluxcd.io/name` or `/namespace`, or a `managedFields` manager `kustomize-controller` | Flux |
| One of the extra marker keys, as a label or an annotation | `unknown` |
| An owner of another kind, an owner whose read is gone, fails or answers another UID, more than `MAX_OWNERS` owners, malformed metadata, more than `MAX_WALK_READS` reads | `unknown` |

Argo CD alone is `argocd`, Flux alone is `flux`; both, or `unknown` without a named tool, is
`unknown`; nothing is absent (`None`).

The walk starts only from a target the core establishes: the object read with every UID the
incident carries for it, as the core compares them. Anything else leaves the walk without a start,
and `managed_by` is `unknown`, never absent:

| Target | Established when |
|---|---|
| The sample Pod | It answers the sample's UID |
| The Deployment (Pod detections, `D011`, `D014`) | It answers the object's UID |
| The Job (`D008`) | It answers the object's UID when the Job is the object, and `regarding`'s UID when the incident carries one |
| The ReplicaSet `regarding` names (`D011`) | It answers `regarding`'s UID when there is one, the object's UID when the object is a ReplicaSet, and, under a Deployment object with a UID, its controller is that UID; a `regarding` of another kind establishes nothing |
| A ReplicaSet from the list (`D011`) | The list keeps it: the object itself, or one the Deployment's UID controls |
| The claim (`D012`), the autoscaler (`D013`) | It answers the object's UID |

A read that is gone or fails establishes nothing either; `D011` does not fall back to the
Deployment when the ReplicaSet `regarding` names is not established. The test
`the_walk_starts_only_from_the_incident_target` pins each row.

## Memory

A list is read one page at a time: the page's bytes, then its items deserialized one by one, each
mapped to the core's types and dropped before the next, then the page's bytes dropped before the
next page is requested. What stays is the kept ReplicaSets as typed values, what the walk needs of
each (its UID, three flags and up to eight owners), and at most two Pod templates for the
comparison.

Worst case of one incident, as arithmetic:

- the page's bytes: at most 32 MiB;
- the item being mapped, as a JSON value: its size times the expansion of a JSON value (H1, H2);
- the two templates the comparison keeps: each at most one item's value;
- the kept ReplicaSets: at most 5000 × (about 350 B for the typed value with a 253-byte name +
  about 2.5 KiB for eight owners with 253-byte names) ≈ 14 MiB; about 1 MiB for 5000 ordinary
  ones (one owner, short names);
- a `get`: at most 16 MiB of bytes and the object's value, dropped once mapped, before the next.

With H1 and H2 the three values come to at most 3 × 9 MiB × 16 ≈ 432 MiB, so one incident stays
under about 480 MiB, against about 1 MiB for a namespace of ordinary objects. Without H1, the
bound is the caps alone: three values of objects of up to 32 MiB of JSON.

**What a workload's writer controls.** Whoever can create ReplicaSets or Pods in a watched
namespace chooses their number and size, up to the API server's limits and quotas. That writer can
make the reads of an incident `Failed` (more than 5000 ReplicaSets, or pages slow enough to reach
the deadline), which the core turns into `needs-human{unreadable}`, and can make each page and
item as large as the server accepts. That writer cannot make kurita read more than the caps per
body, more than 500 pages, more than 4 owners, or longer than 30 s per incident, and cannot make a
read of another namespace, another resource or another verb. The expansion of one item's value is
bounded only by the item's size, that is by the server's limit (H1); concurrency across incidents
is the caller's, in a later part.

## Hypotheses

Not measured without a cluster; kind comes in a later part.

- **H1. An object's JSON is at most about 9 MiB.** etcd rejects a write over 1.5 MiB by default
  (`--max-request-bytes`), and the JSON the API server returns can be larger than the stored form:
  field names, and string escaping, up to six bytes per byte. Measure: in kind, create a
  ReplicaSet as large as the server accepts (environment variables or arguments), and record the
  size of its JSON in a `list` page and in a `get`.
- **H2. A JSON value takes 1 to 2 times its JSON for ordinary objects, and at most about 16 times
  for one built for it** (an array of empty strings costs 3 bytes of JSON and 32 bytes of value).
  Measure: a counting global allocator in a test that maps such objects, recording the peak; then
  in kind, a heap profile of the reads against a namespace of 5000 large ReplicaSets.
- **H3. A page of 10 ReplicaSets comes back in well under 60 ms**, so that 5000 ReplicaSets fit
  in the deadline. Measure: in kind, time a full list of 5000 ReplicaSets through the module.
- **H4. The API server ignores the empty query pair** in kube 4.2's list path (`?&limit=10`), as
  Go's query parser does. Measure: in kind, any list through the module.

## Choices the ADRs leave open

Made here, each pinned by a test:

- A target the core does not establish (another UID, gone, failed, not under the Deployment)
  ends the walk: `managed_by` is `unknown`. A target that was established is walked even when the
  core then stops.
- The walk follows every owner reference, not only the controller.
- A Pod without `imagePullPolicy` on a container, or with one the core does not know, is malformed;
  a memory limit of `0` is no limit, one over 2^53 bytes is malformed; a Pod with two controllers
  is malformed.
- One malformed item fails the whole list; `items: null` is an empty page.
- A malformed template leaves no comparison, as a tie of revisions does.
- The budget is not an input of the reads, so `D014`'s list can be read for an incident the budget
  then stops.
