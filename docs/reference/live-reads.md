# Live reads

What the live reads of one incident request from the Kubernetes API, in which order, with which
bounds, and what each answer becomes for the decision core, as of 2026-12-07. The code is
`src/live_reads/`; its `tests` module pins every request listed here. `kurita run` makes them
for each Incident it decides, within the loop's order ([The loop](loop.md#the-order-of-a-term));
v0.1.0, released on 2026-12-17, ships them; [0008](../adr/0008-contract-with-kausa.md) was
accepted on 2026-12-07.

`live_reads::read` takes one typed incident, the names the incident carries (`Names`: the object,
the sample Pod, the object `regarding` names, which the Incident parse gives:
[Reading incidents](reading-incidents.md)), a `LiveClient` built by `live_reads::client` and the
extra GitOps marker keys.
It returns the core's `Observations` and the target's `managed_by`, and never fails: a read that
fails is `Failed` in the observations, and the core decides what that means
([0006](../adr/0006-security-model-and-action-catalog.md) point 5).

Two sections are provisional, not reference: the
[Choices the ADRs leave open](#choices-the-adrs-leave-open) were to be settled when
[0008](../adr/0008-contract-with-kausa.md) was accepted, which it was on 2026-12-07, and the
[Hypotheses](#hypotheses) by the measurement of v0.1 in kind.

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
and nothing else. The `list` on `pods` that §11 grants is never needed, and the chart does not
grant it (0006, `Update 2026-11-28`): the only Pod rule R2 can look for under the newest
ReplicaSet is the sample Pod, and the core asks for R2 only when the sample Pod is still under the
controller kausa saw and that controller is the newest ReplicaSet, so the sample Pod already read
answers it. The test
`requests_stay_in_the_incident_namespace`, and `assert_permitted` on every request any test sends
to the fake API server (when the test reads the requests and when the fake is dropped), check the
verb, the resource, the namespace and the name of each request.

The requests kurita sends about its own record, the Remediation, and the `Proposed` Event (a
list, two creates and a delete) are in the table of
[The Remediation resource](remediation-resource.md#the-requests); with the ones above, the list
and the watch of kausa's Incidents ([The Incident source](incident-source.md#the-requests)) and
the leader election's on its Lease ([Leader election](leader-election.md)), they are every request
of v0.1.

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
| `D008` | `get jobs/<regarding>`, or `get jobs/<object>` | `regarding` names a Job; else the object is a Job with a UID. Nothing when the object is a Job without a UID, even if `regarding` names a Job, nor when `regarding` is of another kind |
| `D011` | 1. `get deployments/<object>` | The object is a Deployment with a UID |
| | 2. `get replicasets/<regarding>`, or `list replicasets` | The object is a Deployment or a ReplicaSet, and the Deployment read, when made, is the owner. `regarding` names a ReplicaSet: that one, also when the object is a Deployment without a UID (no Deployment read then); no `regarding` and an object with a UID: the list, keeping the owner's ReplicaSets, or the object itself when it is a ReplicaSet; `regarding` of another kind: nothing more |
| `D012` | `get persistentvolumeclaims/<object>` | The object is a PersistentVolumeClaim with a UID |
| `D013` | `get horizontalpodautoscalers/<object>` | The object is a HorizontalPodAutoscaler with a UID |
| `D014` | 1. `get deployments/<object>` | The object is a Deployment with a UID |
| | 2. `list replicasets` | The Deployment read is the owner and is seen live (`Progressing` `False` with `ProgressDeadlineExceeded`, not paused, `observedGeneration` at least `generation`), no missing-data flag, and its generation and revision are those at detection |
| All | The GitOps walk: `get` of the owners not read yet, at most `MAX_WALK_READS` | The reads established the incident's object (see [GitOps markers](#gitops-markers)) |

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
| `MAX_PAGE_BYTES` | 8 MiB | One list page's body, read frame by frame and dropped past the cap: ten objects of about 800 KiB, or two at `MAX_OBJECT_BYTES` |
| `MAX_OBJECT_BYTES` | 4 MiB | One `get`'s body: etcd's default limit of 1.5 MiB per object, with room for the field names the JSON adds (H1) |
| `MAX_VALUE_BYTES` | 8 MiB | The heap the JSON value of one object (a `get`'s, or one list item's) may take, counted while it is built; past it the value is not built and the read fails |
| `MAX_CONTINUE_BYTES` | 4 KiB | The continue token sent back, which must also be base64url (`A-Z`, `a-z`, `0-9`, `-`, `_`, `=`), the form the API server writes: it goes into the request's URL, which kube's trace layer records |
| `REQUEST_TIMEOUT` | 10 s | One request, from sending it to the last byte of its body |
| `INCIDENT_DEADLINE` | 30 s | All the requests of one incident: one that would start after it is not sent, one running at it is cut |
| `MAX_WALK_READS` | 4 | The owner reads of the GitOps walk |
| `MAX_OWNERS` | 8 | The owner references of one object the walk follows; more is `unknown` |
| `MAX_CONTAINERS` | 256 | The containers of one Pod, init containers included; more is malformed |

The module sends each request once. **The client must be built without kube's retry layer**
(`Config::default_retry = false`): kube's constructors (`Client::try_default`,
`Client::try_from(Config)`) keep the default, `true`, which adds a layer that resends a `429`,
`503` or `504` up to 15 times, honouring `Retry-After`. The timeout wraps the client's whole
`send`, so such a layer would still end at it, but each request of the module could then be up to
16 HTTP requests, against an API server that is already throttling. A `Client` does not show
whether the layer is there, so `read` does not take one: it takes a `LiveClient`, whose field is
private, and outside the module only `live_reads::client(Config)` builds one, with the layer off.
The requirement is enforced by the type: a client from `Client::try_default` does not compile as
`read`'s argument. The test `the_module_client_sends_one_request_per_read` builds a client from a
default `Config` through that function, against a loopback server that answers `503`, and counts
one request; the control, a plain `kube::Client` from `Client::try_from` that sends its request
without `read`, sends more than one.

**Time.** One incident's reads take at most `INCIDENT_DEADLINE`, 30 s, plus the mapping of what
was already read. Each request takes at most 10 s, and less when the deadline comes first.

**Requests.** A namespace of N ReplicaSets costs ceil(N / 10) list requests, at least one, at most
500 (a namespace with more than 5000 ReplicaSets is unreadable: `Failed`). A namespace of N Pods
costs none: Pods are only read by name. The most requests one incident can send are 1 + 1 + 500 +
4 = 506 (a Pod detection), in practice fewer, since the deadline cuts them first; as many HTTP
requests with the client the caller must pass (above).

## What each answer becomes

| Answer | `get` | `list` |
|---|---|---|
| `200` with the object asked for (kind, `apiVersion`, name and namespace), mapped | `Found` | `Items` with the kept objects |
| `404` | `Gone` | `Failed` |
| Any other status (`401`, `403`, `410`, `500`...) | `Failed` | `Failed` |
| A timeout, the deadline, a body past its cap, a transport error | `Failed` | `Failed` |
| Malformed: not JSON, trailing data, another object, a field the core needs missing or of the wrong shape | `Failed` | `Failed`, for the whole list |
| A value past `MAX_VALUE_BYTES` (the object, or one item) | `Failed` | `Failed`, for the whole list |
| A page with more than `PAGE_SIZE` items, an item of another namespace or with none, a continue token past its cap or outside its alphabet, more than `MAX_PAGES` pages | — | `Failed` |

The body of a status other than `200` is never read. Every string of an object becomes an enum, a
flag, a number or a validated name in `src/live_reads/map.rs`; nothing of the cluster's text is
kept, logged or put in an error (there are no errors). A string outside an enum's known values
maps to the enum's "other" value, never to a known one. `404` may also mean the API is not served
(an HPA without `autoscaling/v2`); the core reads it as gone.

## GitOps markers

`managed_by` ([0006](../adr/0006-security-model-and-action-catalog.md) point 6) comes from the
target and every owner up its chain, breadth first, through ReplicaSets, Deployments and Jobs
only. The target is what the plan read: the sample Pod, the Job, the claim, the autoscaler; for
`D011`, the ReplicaSet `regarding` names, or without `regarding` the first kept ReplicaSet with
`ReplicaFailure`, else the object itself when it is a ReplicaSet the list kept, else the
Deployment. An object the plan already read is not read again.

| Marker | Counts as |
|---|---|
| Annotation `argocd.argoproj.io/tracking-id` | Argo CD |
| Label `app.kubernetes.io/instance` without the annotation above | `unknown` (Argo CD's label tracking, or any tool that sets the recommended label) |
| A label `kustomize.toolkit.fluxcd.io/name` or `/namespace`, `helm.toolkit.fluxcd.io/name` or `/namespace`, or a `managedFields` manager `kustomize-controller` | Flux |
| One of the extra marker keys, as a label or an annotation | `unknown` |
| An owner of another kind, an owner whose read is gone, fails or answers another UID, more than `MAX_OWNERS` owners, malformed metadata, more than `MAX_WALK_READS` reads | `unknown` |

Argo CD alone is `argocd`, Flux alone is `flux`; both, or `unknown` without a named tool, is
`unknown`; nothing is absent (`None`).

`managed_by` is about the incident's object. One rule, for every target: **the walk starts only
when the reads established the incident's object, found with every UID the incident carries for
it, as the core compares them**. Anything else leaves the walk without a start, and `managed_by`
is `unknown`, never absent: a read that is gone, fails or answers another UID, an object without
a UID, or a Pod that the reads do not tie to the object. The target is then established when:

| Target | Established when |
|---|---|
| The sample Pod (Pod detections) | It answers the sample's UID, its controller is the one kausa saw (when the incident carries it), and the object, with the incident's UID, is the Pod itself, the Pod's controller (a ReplicaSet, StatefulSet, DaemonSet or Job, compared by kind and UID, unread), or a Deployment that answers its UID and controls, in the list, the ReplicaSet that controls the Pod; an object without a UID, or of another kind, establishes nothing (`check::owner`) |
| The Deployment (`D011`, `D014`) | It answers the object's UID |
| The Job (`D008`) | It answers the object's UID when the Job is the object, and `regarding`'s UID when the incident carries one |
| The ReplicaSet `regarding` names (`D011`) | It answers `regarding`'s UID when there is one, the object's UID when the object is a ReplicaSet, and, under a Deployment object with a UID, its controller is that UID; a `regarding` of another kind establishes nothing |
| A ReplicaSet from the list (`D011`) | The list keeps it: the object itself, or one the Deployment's UID controls |
| The claim (`D012`), the autoscaler (`D013`) | It answers the object's UID |

`D011` does not fall back to the Deployment when the ReplicaSet `regarding` names is not
established, and a Pod detection does not walk from the Pod when the Deployment is not, nor read
the Deployment a second time. The tests `the_walk_starts_only_from_the_incident_target` and
`a_deployment_not_established_leaves_managed_by_unknown` pin each row, and the oracle
`the_planned_reads_decide_as_all_the_reads` recomputes `managed_by` from this table and the
markers above on thousands of generated clusters, with owner chains, failures and malformed
objects.

## Memory

The worst memory of one incident's reads follows from the code alone: from the caps on the wire
and from the budget each JSON value is built under, whatever the server sends and whatever shape a
workload's writer gives an object.

**What is held.** A body is read frame by frame into a buffer that doubles but never past the cap:
at most the cap, and less than twice the cap while it grows (the old buffer and the new one). The
JSON parser's scratch for escaped strings holds at most one string, shorter than the body: at most
twice the body, three times while it grows. Each value, a `get`'s object or one list item, is built
under a budget of `MAX_VALUE_BYTES` that charges what the value asks of the heap: a string its
bytes, a key its bytes, an array its buffer (the old and the new one while it grows), an object one
B-tree node of 728 bytes for its first entry and 146 bytes for each further one (a node other than
the root holds at least five entries, since the map only grows). A value that would pass the budget
is not built: its read fails. A list is read one page at a time: the page's bytes, then its items
one by one, each mapped to the core's types and dropped before the next, then the page dropped
before the next page is requested. What stays across pages is the kept ReplicaSets as typed values,
what the walk needs of each (its UID, three flags and up to eight owners), and at most two Pod
templates for the comparison, each moved out of its item.

With O = `MAX_OBJECT_BYTES` = 4 MiB, P = `MAX_PAGE_BYTES` = 8 MiB, V = `MAX_VALUE_BYTES` = 8 MiB:

- **A `get`:** the body, the scratch and the value: O + 3O + V = 4O + V = **24 MiB**, dropped once
  mapped, before the next request.
- **The kept ReplicaSets, K:** an estimate, not a cap: no budget enforces it. It follows from what
  bounds each kept ReplicaSet: at most `MAX_PAGES` × `PAGE_SIZE` = 5000 of them, names of at most
  253 bytes (the core's name types reject longer ones), at most eight owners. Each takes about
  350 B for the typed value with a 253-byte name and about 2.5 KiB for eight owners with 253-byte
  names: 5000 × 2910 B ≈ 14.6 MB, **about 14 MiB**. The bound counts **16 MiB**, for the growth of
  the vectors and the map. Measured: 13.29 MiB for 5000 ReplicaSets with eight 253-byte owners
  each; about 1 MiB for 5000 ordinary ones (one owner, short names).
- **A list page:** the page, the scratch, the item being built and the two templates kept:
  P + 3P + V + 2V + K = 4P + 3V + K = 32 + 24 + 16 = **72 MiB**.
- **After the list:** the comparison of the two templates, after the page is dropped (2V and a
  vector of at most V), and the walk's `get`s with K kept: K + 4O + V = 40 MiB at most.

So one incident's reads ask the allocator for at most about **72 MiB**, against about 1 MiB for a
namespace of ordinary objects. The allocator gives more than it is asked: its size classes round
each request up. Measured on macOS (16-byte smallest class) on 2026-11-24, what it gave over what
was asked was at most 1.29, for the list whose templates hold 1-byte strings, and 1.15 for the
worst `get`. With that factor the heap of one incident's reads is at most about 72 × 1.3 ≈
**94 MiB**. Fragmentation, the frame hyper has in flight and the runtime come on top.

`tests/memory.rs` pins it: a counting global allocator, in that test binary only, caps the heap at
the bound plus 1 MiB around each scenario, so passing the bound aborts the test. The scenarios are
the shapes that expand most at the caps (`env` entries of `{"name":"a"}` and `{"a":0}`, arrays of
`[]` and of `""`, an annotation that is all escapes), a list whose two templates are near the
budget, an item past the budget (the list fails), and 5000 ReplicaSets with eight 253-byte owners
each, served on a loopback port through the client of `live_reads::client`. Measured on 2026-11-24
(debug build), as the process's highest heap less the heap at the scenario's start, an upper bound
(the high-water mark never resets, so each figure also covers the scenarios before it, and the test
labels it cumulative; hyper's buffers are in it): at most 10 MiB for the `get`s against 24 MiB, and
22 MiB for the lists against 72 MiB. The same bodies built as a plain `serde_json::Value` take 64 to
332 MiB, which the test prints as its control.

**Not measured: the factor of the image's allocator.** The release binary is linked against musl,
whose allocator (mallocng) has its own size classes. From those classes, the real heap of one value
is estimated at up to 1.18 times `MAX_VALUE_BYTES` with musl, and 1.27 with glibc: relative to the
budget, not the factor above. Real over requested reaches about 1.32 on glibc for arrays of 1-byte
strings, whose real heap is still under the budget. The bound does not change; neither estimate is
measured. Measure: run `tests/memory.rs` built for the musl target (in a stage of the `Dockerfile`
with the `build` stage's toolchain; the `ci` stage's tests run on glibc), or run the release binary
in kind, and record the process's resident memory next to the heap the test counts, for each
scenario.

**What a workload's writer controls.** Whoever can create ReplicaSets or Pods in a watched
namespace chooses their number, size and shape, up to the API server's limits and quotas. That
writer can make the reads of an incident `Failed` (more than 5000 ReplicaSets, an object past a
cap or a value past its budget, or pages slow enough to reach the deadline), which the core turns
into `needs-human{unreadable}`. That writer cannot make kurita hold more than the bound above,
read more than 500 pages or 4 owners, or read longer than 30 s per incident, and cannot make a
read of another namespace, another resource or another verb. Concurrency across incidents is the
caller's, in a later part.

## Seen in kind

- **The empty query pair** in kube 4.2's list path (`?&limit=10`), H4 until 2026-11-28: the API
  server ignores it, as Go's query parser does. In kind (v0.33.0, node image
  `kindest/node:v1.36.4`), `replicasets?&limit=10` with kurita's token got `200`, and so did
  kurita's own lists of Incidents and Remediations, which start with the same pair ([Run the
  end-to-end tests in kind](../how-to/run-the-kind-tests.md)).

## Hypotheses

H1 and H2 are not measured in a cluster yet, and the kind tests do not cover them; H3 was measured
in kind on 2026-11-30. None of them bears on the memory
bound above, which follows from the code; each decides only whether an object is read or `Failed`,
or how long a read takes.

- **H1. An object's JSON is at most 4 MiB, and a page of ten ordinary ReplicaSets at most 8 MiB.**
  etcd rejects a write over 1.5 MiB by default (`--max-request-bytes`), and the JSON the API
  server returns can be larger than the stored form: the field names, and string escaping. If it
  is false, a larger object, or a page of ten objects of more than about 800 KiB, fails its read.
  Measure: in kind, create a ReplicaSet as large as the server accepts (environment variables or
  arguments), and record the size of its JSON in a `list` page and in a `get`. Not a ReplicaSet,
  but a sign: in kind, the largest Remediation the API server accepted read 1,570,444 bytes in a
  `get` ([Remediation resource](remediation-resource.md#seen-in-kind)); a Remediation is stored
  as JSON, a ReplicaSet as protobuf, whose JSON can be larger than what is stored.
- **H2. The value of an ordinary object takes a few times its JSON, well under `MAX_VALUE_BYTES`.**
  The budget stops values built to expand (50 to 80 times their JSON); an ordinary object of
  1.5 MiB that expanded as much would fail its read too. Measure: `tests/memory.rs`'s counting
  allocator over objects exported from kind (Deployments, ReplicaSets and Pods of ordinary charts,
  with fake values), recording each value's budget used against its JSON size.
- **H3. A page of 10 ReplicaSets comes back in well under 60 ms**, so that 5000 ReplicaSets fit
  in the deadline. Measured in kind on 2026-11-30: a list of 5,000 ReplicaSets took 500 pages in
  0.628 s, per page a median of 0.40 ms and at most 2.66 ms
  ([Measurement of v0.1 in kind and on three Raspberry Pi 4](../research/2026-11-30-v0.1-measurement.md)).
  Not measured on k3s.

## Choices the ADRs leave open

Made here, each pinned by a test:

- An incident's object the reads do not establish (another UID, gone, failed, no UID, a Pod not
  tied to it) leaves the walk without a start: `managed_by` is `unknown`. A target that was
  established is walked even when a later check of the core stops.
- The walk follows every owner reference, not only the controller.
- A Pod without `imagePullPolicy` on a container, or with one the core does not know, is malformed;
  a memory limit of `0` is no limit, one over 2^53 bytes is malformed; a Pod with two controllers
  is malformed.
- One malformed item fails the whole list; `items: null` is an empty page.
- A malformed template leaves no comparison, as a tie of revisions does.
- The budget is not an input of the reads, so `D014`'s list can be read for an incident the budget
  then stops.
