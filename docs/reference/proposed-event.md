# The `Proposed` Event

The core Event kurita writes after the create of a Remediation that proposes something, so
that a person who runs `kubectl describe` or `kubectl get events` sees the proposal, as of
2026-11-25. The design is [0008](../adr/0008-contract-with-kausa.md) point 10, with the fixed
command of each `inspect.what` that point 2 places in the reference; what a proposal shows is
[0006](../adr/0006-security-model-and-action-catalog.md) point 8. 0008 is `proposed`, not
accepted, and where this page and 0008 differ, 0008 holds.

The code is `src/remediation/event.rs`, part of the record's library: it makes the body of the
Event's create from the body of the Remediation's create, and sends nothing. `kurita run` sends
it once the Remediation's create answered `Created`, after asking the term again, and counts its
answer ([The loop](loop.md#the-order-of-a-term)); it is never sent again. When the shutdown has
begun, or the term was lost, between the `Created` answer and that second ask, the Event is not
sent, and the record stays with no Event: kurita keeps nothing across terms and reads no Events,
and the next term finds the record and writes nothing for it ([Dropped
futures](loop.md#dropped-futures)). The Remediation, not the Event, is the proposal of record. No
release ships the Event before 0008 is accepted.

## The functions

- `remediation::proposed_event(record, time)`: from the JSON body that `record` returns for a
  Remediation's create, and the `Time` the caller passes, the JSON body of the Event's create, or
  `None`. It reads no clock: `time` is the caller's, the time of the Remediation's successful
  create, the wall clock once that create answered, in the loop. The input is the body kurita sent,
  which the caller still holds when the create answers, not the object the API server stores: a
  Remediation read back from the API server, with its `uid`, `resourceVersion`, `managedFields` or
  `status`, gets no Event.
- `remediation::event_name(incident)`: the Event's name for the record of an Incident (below).

The function parses the record again, strictly, rather than trusting it: the keys at each level
are the record's and no others, every value parses back into the type that validates it, the
record's name is the one derived from `incident.name`, the fingerprint is the name's, and the
spec passes `check`, the Rust mirror of the schema's CEL rules
([The Remediation resource](remediation-resource.md)). A body that fails any of this gives
`None`. So every value in the Event is an id of a closed list, a name or UID the schema's
patterns validated, or a bounded integer; no text from the cluster or from kausa goes in.

## When there is one

Only for a proposal: when the record's action spends the budget (`Action::spends_budget`, the
rule of 0008 point 8), that is `inspect`, `rollout-undo`, `raise-memory-limit` and
`set-image-pull-policy`, and `delete-evicted-pods` were the schema to allow it for a detection.
`none` and `needs-human` records get no Event, for every reason.

The cost: a person who watches only Events does not see a `needs-human`, the budget's and the
cooldown's included. It is in the Remediation, which `kubectl get remediations` lists, with its
`reason`.

One more case gets no Event: an `inspect` whose `what` and `inspect.object.kind` are not one of
the seven pairs below. The schema admits any kind with every `what` but `node`; the decision core
makes only these pairs, so no command was written for the others, and the function gives `None`
rather than a note without one.

## The body

For the Deployment `web` in `shop`, fingerprint `0000000000000007`, first seen at
2026-11-24T00:00:00Z, an `inspect{node}` of its Pod `web-1`, at 2026-11-24T00:00:05Z:

```json
{
  "apiVersion": "v1",
  "kind": "Event",
  "metadata": {
    "name": "kurita.0000000000000007.1795478400.proposed",
    "namespace": "shop"
  },
  "involvedObject": {
    "apiVersion": "apps/v1",
    "kind": "Deployment",
    "name": "web",
    "namespace": "shop",
    "uid": "01010101-0101-0101-0101-010101010101"
  },
  "reason": "Proposed",
  "message": "Proposed, not run: inspect node of Pod uid 0a0a0a0a-0a0a-0a0a-0a0a-0a0a0a0a0a0a. ...",
  "type": "Normal",
  "source": {"component": "kurita"},
  "firstTimestamp": "2026-11-24T00:00:05Z",
  "lastTimestamp": "2026-11-24T00:00:05Z",
  "count": 1
}
```

It is a core `v1` Event (`/api/v1/namespaces/<namespace>/events`), not an `events.k8s.io/v1`
one: kurita's permission is `create` on core Events (0006 point 11). It is created once, never
patched, and has no series: the name is one per record, and a second create of it is answered
`409 AlreadyExists`.

The sources are Kubernetes v1.34.0, commit `f28b4c9efbca5c5c0af716d9f2d5702667ee8a45`
([the tree][k8s]), read for this page, not run; they are cited as `file:line`, with each file's
path under [Sources](#sources). A create through the core `v1` API runs only the legacy validation
(`events.go:41-47`), and with `eventTime` unset that checks only that
`involvedObject.namespace` equals the Event's namespace (`events.go:143-157`) and that
the namespace is a DNS-1123 subdomain (`events.go:189-191`). The strict checks of
`events.k8s.io` (`events.go:49-71`) do not apply.

- `apiVersion`, `kind`: `v1`, `Event`, the core type (`types.go:7440-7503`).
- `metadata.name`: the record's name, then `.proposed` (below). It must be a valid path segment
  (`create.go:129-131`), and a name or `generateName` is required (`objectmeta.go:166-172`).
- `metadata.namespace`: the record's namespace. It must equal the request's
  (`create.go:112-118`) and `involvedObject.namespace` (`events.go:143-157`).
- `involvedObject`: the record's `target` (`apiVersion`, `kind`, `name`, and `uid` when the target
  has one), with the record's namespace. An `ObjectReference` (`types.go:7308`); the Event's
  field is at `types.go:7447`.
- `reason`: `Proposed` (`types.go:7453`). The 128-character limit applies only with `eventTime`
  set (`events.go:181-183`).
- `message`: the note, below (`types.go:7458`).
- `type`: `Normal`, since a proposal is not a warning. `EventTypeNormal` (`types.go:7425`); the
  legacy validation does not check it.
- `source.component`: `kurita`, which `kubectl describe` shows as From. `EventSource`
  (`types.go:7413-7420`); `describe.go:4420-4423`.
- `firstTimestamp`, `lastTimestamp`: the `Time` the caller passes, both the same
  (`types.go:7466, 7470`). `kubectl describe` shows the age from `firstTimestamp` when
  `eventTime` is unset (`describe.go:4409-4412`).
- `count`: `1` (`types.go:7474`).

Left unset: `eventTime` (`types.go:7482`), which would make the legacy validation
require `reportingController`, `reportingInstance` and `action` (`events.go:158-187`);
`series` (`types.go:7486`); `action`, `related`, `reportingComponent` and
`reportingInstance` (`types.go:7490-7502`); `source.host`.

## The name

`<record name>.proposed`: the Remediation's name, `kurita.<fingerprint>.<firstSeenUnix>`, then
`.proposed`. The record's name is at most 34 characters (`kurita.`, 16 hexadecimal digits, `.`
and at most 10 digits), so the Event's is at most `43` (`MAX_EVENT_NAME`). It is a DNS-1123
subdomain, so a valid path segment, and it is one per record: two records never share an Event
name, and kurita never writes a second Event for one record.

The name can be predicted from the Incident's, so anyone who can create Events in the namespace
can create one with that name first. kurita's create is then answered `409 AlreadyExists`, kurita
does not patch, and the Event under that name is the other writer's, with its text. The record
is unaffected.

## The note

One line of printable ASCII, at most `1024` bytes (`NOTE_BYTES`): the `NoteLengthLimit` of
`events.k8s.io` (`events.go:38`), which the legacy validation of a core create does not
apply; kurita keeps to it so that the note fits either API. A note that would be longer is not
cut: the function gives `None`. No note can be: the longest of each action, at the schema's
largest values, is below the bound (a test computes them).

Each action has one fixed text, `NOTES`, and every note ends with the same text, `NOTE_COMMON`.
The placeholders are filled once, in one pass, only with:

- ids of closed lists: the action, `inspect.what`, the object's kind, the detection, the
  preconditions, `differs`, the decider, `managedBy`, `Never`;
- the detection's name, from a constant table copied from 0006 point 4 (`DETECTION_NAMES`);
- names and UIDs the schema's patterns validated, and integers it bounded;
- for `inspect`, the command below, filled with the record's namespace and `inspect.object`'s
  name and UID.

A list with no item says `none`; a record with no `managedBy` says `no marker found`. No note
says that anything is fixed: kausa checks the outcome (0006 point 8).

The texts below are the code's, word for word. Each is one line; a line that ends with ` \`
continues on the next, as in the code, and the space before the backslash is the space between
the two words.

The common part:

```text
Detection <detection> (<detection-name>), fingerprint <fingerprint>. Preconditions \
  passed: <passed>; failed: <failed>. Decider: <decider>. Managed by: <managed-by>. \
  Source of truth: the Remediation <record>.
```

### `inspect`

```text
Proposed, not run: inspect <what> of <object-kind> uid <object-uid>. <common> \
  To look, run: <command>
```

The command is last, so nothing follows what a person copies. Longest: 873 bytes, for `node`,
with a 63-character namespace, a 253-character Pod name and every precondition passed. Example,
for the body above:

```text
Proposed, not run: inspect node of Pod uid 0a0a0a0a-0a0a-0a0a-0a0a-0a0a0a0a0a0a. Detection \
  D003 (Out of memory), fingerprint 0000000000000007. Preconditions passed: none; failed: \
  none. Decider: table. Managed by: no marker found. Source of truth: the Remediation \
  kurita.0000000000000007.1795478400. To look, run: kubectl get -n 'shop' 'pod/web-1' -o \
  'jsonpath={.metadata.uid} {.spec.nodeName}' | { read -r u n; [ "$u" = \
  '0a0a0a0a-0a0a-0a0a-0a0a-0a0a0a0a0a0a' ] && [ -n "$n" ] && kubectl describe node "$n"; }
```

### `rollout-undo`

```text
Proposed, not run: rollout-undo of this Deployment from revision <from-revision> to \
  revision <to-revision>; the two Pod templates differ in: <differs>. <common>
```

"This Deployment" is `involvedObject`. Longest: 485 bytes. Example:

```text
Proposed, not run: rollout-undo of this Deployment from revision 3 to revision 2; the two \
  Pod templates differ in: image, env. Detection D001 (Crash loop), fingerprint \
  0000000000000007. Preconditions passed: R1, R2, R3, R4; failed: R5. Decider: table. Managed \
  by: argocd. Source of truth: the Remediation kurita.0000000000000007.1795478400.
```

### `delete-evicted-pods`

```text
Proposed, not run: delete-evicted-pods, <pod-count> evicted Pods of the ReplicaSet \
  <owner-name> (uid <owner-uid>), listed in the record. This cleans up and does not \
  address the cause. <common>
```

The Pods appear as a count; their names and UIDs are in the record. The schema allows this
action for no detection in v0.1 (0008 point 5), so no Event carries this note today; the text is
written and tested so that the change that allows it does not write one in a hurry. Longest: 725
bytes, with 20 Pods. Example:

```text
Proposed, not run: delete-evicted-pods, 2 evicted Pods of the ReplicaSet web-6d4f (uid \
  03030303-0303-0303-0303-030303030303), listed in the record. This cleans up and does not \
  address the cause. Detection D009 (Pod evicted), fingerprint 0000000000000007. \
  Preconditions passed: E1, E2, E3, E4; failed: none. Decider: table. Managed by: flux. \
  Source of truth: the Remediation kurita.0000000000000007.1795478400.
```

### `raise-memory-limit`

```text
Proposed, not run: raise-memory-limit of container <container> of this Deployment, \
  in the manifest; its limit is <from-bytes> bytes. <common>
```

It names the current limit, not a new one: the new value is a person's (0006 point 2). Longest:
448 bytes. Example:

```text
Proposed, not run: raise-memory-limit of container app of this Deployment, in the manifest; \
  its limit is 134217728 bytes. Detection D003 (Out of memory), fingerprint 0000000000000007. \
  Preconditions passed: none; failed: none. Decider: table. Managed by: unknown. Source of \
  truth: the Remediation kurita.0000000000000007.1795478400.
```

### `set-image-pull-policy`

```text
Proposed, not run: set-image-pull-policy of container <container> of this \
  Deployment, in the manifest, from <from>. <common>
```

Longest: 435 bytes. Example:

```text
Proposed, not run: set-image-pull-policy of container app of this Deployment, in the \
  manifest, from Never. Detection D002 (Image cannot be pulled), fingerprint \
  0000000000000007. Preconditions passed: none; failed: none. Decider: table. Managed by: no \
  marker found. Source of truth: the Remediation kurita.0000000000000007.1795478400.
```

### What 0006 point 8 lists, and where it is

- **The detection id and name:** the note, the id from the record, the name from
  `DETECTION_NAMES`.
- **The target's namespace, kind, name and UID:** `involvedObject`, with no UID when the target
  has none.
- **kausa's fingerprint:** the note.
- **The action id and its typed parameters:** the note, every parameter but
  `delete-evicted-pods`' Pods, which appear as a count.
- **That it is proposed:** `reason` and the note's first words.
- **The preconditions that passed or failed, by id:** the note.
- **Which v0.1 limit stopped a proposal:** not in any Event, since a stopped proposal is a
  `needs-human`, which gets none. It is the record's `reason`.
- **Which decider chose it, with a model's probability:** the note says `table`, the only decider
  of v0.1; there is no model, so no probability.
- **`managed_by`:** the note.
- **The `inspect` command:** the note's end.

## The commands

The fixed command of each `inspect.what`, for each kind of `inspect.object` the decision core
names with it: `inspect.object` is the object the command starts from (0008 point 2). Each only
reads, and every value goes inside single quotes: `<namespace>` is the record's namespace,
`<name>` and `<uid>` are `inspect.object`'s. The names and the namespace match DNS patterns (no
quote, blank, `$`, `;` or upper case), and none starts with `-`; a test fills each command with
the values of these patterns that look most like shell or flags and checks that each stays
inside its own word. The person who runs a command needs the permissions it reads with.

Only `pod-events` and `node` check the UID. The others select by name alone, so they read
whichever object of that name exists when they run, which may be a later one: the reader first
compares that object's `metadata.uid` with the UID in the note, and if they differ, the command
does not show the object the proposal is about.

`previous-logs`, of a Pod (`D001`): the logs of each container's previous run. By name, with
no UID check.

```sh
kubectl logs --previous --all-containers --ignore-errors -n '<namespace>' 'pod/<name>'
```

A container with nothing to show (an init container, or a sidecar that never restarted) gives a
line that starts with `error:`, and the logs of the other containers follow. The order of the
containers is `kubectl`'s, not fixed.

`previous-logs`, of a Job (`D008`): the logs of one of the Job's Pods, chosen by `kubectl`. By
the Job's name, with no UID check.

```sh
kubectl logs --all-containers --ignore-errors -n '<namespace>' 'job/<name>'
```

A container with nothing to show (an init container that failed, so the main container never
started) gives a line that starts with `error:`, and the logs of the other containers follow. The
order of the containers is `kubectl`'s, not fixed.

`pod-events`, of a Pod (`D002`, `D004` to `D007`): the Events about that Pod, by name and UID,
so a Pod of the same name created later is not mixed in. The API server can select Events by
`involvedObject.name` and `involvedObject.uid` (`strategy.go:113-133`).

```sh
kubectl get events -n '<namespace>' --field-selector \
  'involvedObject.name=<name>,involvedObject.uid=<uid>'
```

`node`, of a Pod (`D003`, `D010`): reads the Pod's UID and node in one `get`, and describes the
node only when the UID is the recorded one and the node is set, so a Pod of the same name that
replaced it gives no description. Describing a node needs read on Nodes, which kurita does not
have (0008 point 2).

```sh
kubectl get -n '<namespace>' 'pod/<name>' -o 'jsonpath={.metadata.uid} {.spec.nodeName}' \
  | { read -r u n; [ "$u" = '<uid>' ] && [ -n "$n" ] && kubectl describe node "$n"; }
```

`quota`, of a ReplicaSet (`D011`): the ReplicaSet, whose Events say why it cannot create Pods,
and the namespace's quotas. By name, with no UID check.

```sh
kubectl describe -n '<namespace>' 'replicaset/<name>'; \
  kubectl describe resourcequota -n '<namespace>'
```

`storage-class`, of a claim (`D012`): the claim, with its class and its Events. By name, with
no UID check.

```sh
kubectl describe -n '<namespace>' 'persistentvolumeclaim/<name>'
```

`metrics-api`, of an autoscaler (`D013`): the autoscaler, with its conditions and Events. By
name, with no UID check.

```sh
kubectl describe -n '<namespace>' 'horizontalpodautoscaler/<name>'
```

## A notice, not the source of truth

Anyone who can create Events in the namespace, which the built-in `edit` role can, can write an
Event that looks like this one, with any text and any `source.component`, under its name before
kurita (above) or under another. The source of truth is the Remediation. Among principals with
no wildcard or cluster-admin grant, 0008's point 7 decides that kurita's service account alone
gets write verbs on `remediations`. Who else can write them (cluster admins and holders of
wildcard roles, whoever can run Pods as that service account, impersonate it or mint tokens for
it, and whoever can update the CustomResourceDefinitions) is in 0008's
[trust statement](../adr/0008-contract-with-kausa.md#trust-statement). A person who acts on a
proposal reads it from the Remediation; nothing reads the Event back, kurita and kausa included.

A writer of Events can also put any command after "To look, run:". The genuine commands include
shell pipelines, and `node`'s is meant for a person who can read Nodes, so a forged command can look
like a genuine one and be read by someone with more permissions than its writer. This is what
such a writer can write; no forged command was run here. The Remediation does not hold the
command: each is fixed per pair of `inspect.what` and object kind in
[The commands](#the-commands), so a person builds the command from the record's `spec.inspect`
and that section, never from an Event.

## What a person sees, and does not

- `kubectl describe` of the target lists the Event with the target's other Events: kubectl
  selects them by the target's name, namespace, kind and, when the target has one, UID
  (`describe.go:5711-5741`, `event_expansion.go:188-203`). A target without a
  UID gives an Event without one, which that selection does not match: `kubectl get events` shows
  it, `kubectl describe` of the target does not.
- `kubectl get events` lists it with the namespace's other Events, the note in full
  (`printers.go:2136-2190`).
- Events are kept one hour by default (`kube-apiserver --event-ttl`, 0008's Context); the
  Remediation is kept `remediations.days` days.

## Seen in kind

Seen on 2026-11-28 by the kind tests ([Run the end-to-end tests in
kind](../how-to/run-the-kind-tests.md)): kind v0.33.0, node image `kindest/node:v1.36.4`, the
`kubectl` of the workstation (v1.37.1), each command run through `sh`. Not on the supported k3s
versions.

- **The Event:** kurita's create got `201`; a second create of the same name with kurita's token
  got `409`, a Status with `reason: AlreadyExists` and no cause. `kubectl describe` of the
  target Deployment and `kubectl get events` both showed it, `Normal`, reason `Proposed`.
- **`previous-logs` of a Job:** on a Job whose Pod's init container failed, the command exited
  `0` and printed the init container's log, with two lines that start with `error:`, one of
  them for the main container, which never started. Without `--ignore-errors`, the same command
  exited `1`.
- **`pod-events`:** exited `0` and listed the Pod's Events.
- **`node`:** as cluster-admin it exited `0` and described the node; as a service account bound
  to `view` in the namespace it read the Pod and was refused the node (`forbidden`, exit `1`);
  after the Pod was replaced by one of the same name, it described no node (exit `1`).
- **`quota`, `storage-class`, `metrics-api`:** each exited `0` on an object of its kind.

### What kind contradicts

These are reported, not changed: the commands are fixed by the code and by 0008 point 2.

- **`previous-logs` of a Pod does not show the crash on this node.** On a Pod with an init
  container that succeeded and a main container that crash-loops, after its first restart, the
  command exited `0` and printed no log of the crash: one line `unable to retrieve container
  logs for containerd://…` for the main container, and one line that starts with `error:` for
  the init container. `--previous` reads the container of `lastState`, which the node had
  already removed: its runtime kept only the latest exited container of the main one. The same
  command without `--previous` printed the crash. On this node the kubelet also reports a
  crash-looping container as `terminated` (reason `Error`) for the whole back-off, minutes,
  rather than `waiting` in `CrashLoopBackOff`; kurita's `D001` check takes both. Without
  `--ignore-errors` the command exited `1`.
- **`kubectl logs job/<name>` picked the running Pod.** On an indexed Job with one failed Pod
  and one running Pod, it printed the running Pod's log, not the failed one's: the page's
  "chosen by `kubectl`" holds, and it is not the Pod that failed.

## Not verified

- **The fields and the validation path** beyond the answers above, read in the Kubernetes source
  at v1.34.0.
- **The order of the containers** with `--all-containers`, read in kubectl v1.34.0 as a map's
  order, not defined: one run shows one order.
- **The k3s versions kurita supports** were not compared with v1.34.0 for these files.

## Sources

Kubernetes v1.34.0, commit `f28b4c9efbca5c5c0af716d9f2d5702667ee8a45`:

- `events.go`: `pkg/apis/core/validation/events.go`
- `create.go`: `staging/src/k8s.io/apiserver/pkg/registry/rest/create.go`
- `objectmeta.go`: `staging/src/k8s.io/apimachinery/pkg/api/validation/objectmeta.go`
- `types.go`: `staging/src/k8s.io/api/core/v1/types.go`
- `strategy.go`: `pkg/registry/core/event/strategy.go`
- `describe.go`: `staging/src/k8s.io/kubectl/pkg/describe/describe.go`
- `event_expansion.go`: `staging/src/k8s.io/client-go/kubernetes/typed/core/v1/event_expansion.go`
- `printers.go`: `pkg/printers/internalversion/printers.go`
- `logs.go`: `staging/src/k8s.io/kubectl/pkg/cmd/logs/logs.go`
- `logsforobject.go`: `staging/src/k8s.io/kubectl/pkg/polymorphichelpers/logsforobject.go`

[k8s]: https://github.com/kubernetes/kubernetes/tree/f28b4c9efbca5c5c0af716d9f2d5702667ee8a45
