# 0008. Read kausa's incidents from an immutable Incident that only kausa writes, and record every outcome in an immutable Remediation that only kurita writes, whose create is the claim

- Status: accepted on 2026-12-07 with its bars measured as the closing `Update 2026-12-07` records:
  bar 1 as amended, bars 2 and 3 on kausa's unit tests, bar 6 observational; together with kausa's
  ADR 0028, the other half of this contract. Until then [0006. Propose from a closed, typed catalog
  checked again on live objects, and leave execution to a later ADR bounded by an admission
  policy](0006-security-model-and-action-catalog.md) and [0007](0007-the-decider.md) held as
  written.
- Date: 2026-11-24
- Amends: [0006. Propose from a closed, typed catalog checked again on live
  objects, and leave execution to a later ADR bounded by an admission
  policy](0006-security-model-and-action-catalog.md), on points 1, 2, 4, 5, 8, 9, 10 and 11
  (the change check, the rule that no undo is proposed until `0008`, the `D008` and `D011` rows,
  E1 and E3, the record, the budget, the claim and the open row of the permissions); 0006
  records it in `Update 2026-11-24` paragraphs at its end.

kausa is cited by its ADR numbers and sections ([kausa](https://github.com/fedeam/kausa)). Its ADR
0028, the machine-readable incident and the report of a remediation, is written at the same time
as this one and decides kausa's half; where this ADR restates that half, it is so that kurita's
half can be read alone, and kausa's ADR 0028 holds. Every figure of memory, size, writes and
latency below is **computed, not measured**, unless it says measured.

## Context

**What 0006 and 0007 leave to this ADR.** 0006 leaves to `0008` how kurita reads an incident,
whether the incident carries Pod UIDs (E1), the Deployment's generation and revision at detection
time (point 4), the name and UID of the object an Event incident is about (point 4), the record
and the claim on it (points 8 and 10), the last row of the permissions (point 11), and the format
of the Event that carries a proposal. Until then v0.1 proposes no `rollout-undo` (0006 point 4,
"Until `0008` lands"), and an Event incident about a Job with a controller, or about a workload
other than a Deployment or a ReplicaSet, gives `needs-human{unconfirmable}`. 0007 (its point 7)
adds the typed data its measurement found missing, for this ADR to decide which of it an incident
can carry as typed facts.

**What kausa holds, as of 2026-11-24** (kausa's source on that day):

- A Deployment's `metadata.generation` and revision are held only while kausa's rollout rule
  (`D014`) matches it. For `D001` to `D005` nothing about the Deployment is held, so "kausa keeps
  both" in 0006 point 4 is true for `D014` only.
- An incident lists its Pods by name, up to 100; its owner carries a UID. The owner of a Pod
  incident is reached through a metadata `get` on the Pod's ReplicaSet, cached, which is where
  this ADR expects the ReplicaSet's revision to be read; whether a metadata `get` returns that
  annotation is not verified ("Not verified").
- An Event incident keeps the kind of the object the Event is about, not its name, and the object's
  UID may be empty, since whoever writes the Event chooses it.
- kausa's ADR 0027, the fact statement, is `proposed` on kausa's `main` as of 2026-11-24. The
  change that implements it, not merged that day, accepts it in an `Update 2026-11-24` paragraph,
  which says that an entry of its fact queue of 1024 (its §3) is 1,336 bytes and a full queue
  1,368,064 bytes (1.30 MiB), pinned by a unit test, against the bar of its §10 that a full queue
  adds at most 2 MiB; and that within the webhook's `v2` (its §5), not yet released, a value of
  `type` may be added, and a receiver must ignore a message whose `type` it does not know.

**Why not an Event.** kausa already writes a `Detected` Event per settled incident (kausa's ADR
0027, §2), but anyone who can create Events can forge one, and the built-in `edit` role can create
Events in its namespace; Events are kept one hour by default (`kube-apiserver --event-ttl`); and
kurita reads none (0006 point 5). Commitment 9 of the
[Security policy](../../SECURITY.md#design-commitments) asks for a resource that only the two
controllers can write.

**How the design was reached.** Two complete designs were written against the same brief and fixed
limits, and a review chose between them point by point, checking each one's claims against
kausa's source, kurita's ADRs and the Kubernetes documentation and source. The design below is the
result; "Alternatives considered" lists what was rejected and why. Two points the review left to
the maintainer are decided: `v2` is amended before its first release so that `type: remediation`
is `v2`, and the change check of 0006 point 4 compares the ReplicaSet's revision and UID for
`D001` to `D005` (point 4 below). The two items this ADR then left open, which records count in
the budget's windows (point 8) and which object `inspect.object` names for `what: node` (point 2),
were decided the same way, by two designs and a review; the maintainer's choices on them are
under "Alternatives considered" and "Consequences".

## Alternatives considered

- **The `Detected` Event as the carrier.** Forgeable by every Event creator, `edit` included; kept
  one hour by default; kurita reads no Events and would need `list` and `watch` on them, which 0006
  point 11 rules out.
- **One mutable Incident per fingerprint, with kurita's record in its `status`.** It needs `patch`
  and `watch` on incidents for kausa; the values at detection time move under the record that
  cites them; and the object kausa would report is read back from a record that its writers can
  change. Rejected for the separate, immutable Remediation of point 2.
- **The result of kausa's later outcome check written into `Remediation.status`.** Two writers on
  one object, and kausa gains a write on another project's resource. kausa's outcome check
  attaches to `Incident.status` instead (kausa's ADR 0028).
- **An `ownerReference` from each Remediation to its Incident.** kausa's retention would delete
  kurita's records through the garbage collector, and the planned G3 counts executions from them
  (0006, "Planned design for execution").
- **Cluster-scoped resources, or one central namespace.** They need a ClusterRole, which kausa's
  namespaced install mode avoids; tenants lose `view` on their own incidents; an `ownerReference`
  cannot cross namespaces.
- **A third chart that ships both resources.** An install dependency between the projects. Each
  chart ships the resource its controller writes.
- **A table of every Deployment's generation and revision, kept by kausa.** It closes the change
  check for `D001` to `D005` exactly, at a cost in kausa's memory proportional to the cluster.
  Neither it nor the ReplicaSet revision of point 4 gives a forger less or a controller fewer
  permissions, so the cost decided, and the changes the revision misses are accepted as point 4
  states them. Kept as the execution ADR's fallback, keyed by R2's
  `Progressing` reasons.
- **A bar that lets a full fact queue add up to 3 MiB.** It would loosen kausa's ADR 0027 §10,
  which allows 2 MiB, to fit a design whose queue did not meet it. The queue was trimmed instead
  (the costs below), and the bar of 2 MiB stays; if it fails after the trims, the maintainer
  decides (Conditions of acceptance).
- **Carrying the incident's Pods with their UIDs.** Up to 100 Pods at about 293 bytes each (a
  name of at most 253 bytes, a 24-byte string header and a 16-byte binary UID): 29,300 bytes an
  entry, and 29,300 × 1024 = 30,003,200 bytes, about 28.6 MiB, for a full fact queue, far past
  kausa's 2 MiB bar. kurita lists the Pods live (point 5).
- **A `probe` field taken from the text of an `Unhealthy` Event.** An enum derived from text that
  whoever writes the Event chooses, and no row of 0006's catalog consumes it (`D006` reads `ready`
  live).
- **The memory limit as a quantity string.** The pattern proposed for it rejected valid quantities
  (`512Ki`) and accepted invalid ones (`1ki`). Integer bytes instead (point 2).
- **kausa reporting any valid Remediation.** It would send data read back from a writable
  resource, against kausa's rule that nothing read back leaves, and after a restart it could not
  tell which records it had already sent without a write. kausa reports only for Incidents it
  created in its own process (kausa's ADR 0028).
- **`get` on incidents for kurita.** Not needed: kurita reads incidents from its watch.
- **A new webhook version `v3` for the remediation message.** `v2` is not released, so its
  compatibility text is amended instead (kausa's ADR 0027 and 0028).
- **ConfigMaps, or annotations on workloads.** kausa reads no ConfigMap and writes no workload
  (commitment 1).
- **Every record counts in the budget's windows, or every record but `none`** (point 8). A writer
  of Events in N forges Event incidents whose `object` has no UID, which kurita records as
  `needs-human{unconfirmable}` before it reads anything; 60 of them an hour, under kausa's 83.3,
  would spend the cluster's 60 from one namespace with no failing object, and once the cluster
  window is full every further record is a counted `needs-human{budget}`, so a cluster with 60
  Incidents an hour never drains it.
- **The limit records count themselves.** A fingerprint that recurs within every 6 hours would
  get a counted `cooldown` each time and never a second proposal, against 0006 point 9's "until
  the window ends"; a namespace with 11 Incidents an hour would never see its window drain.
- **Only acting ids count.** `D006` to `D008` and `D010` to `D013` propose only `inspect`, so
  the namespace and cluster limits would never stop a proposal for them, and 0006's threat model,
  where a forged Event incident gets `inspect` and spends the budget, would never hold.
- **A counter of Incidents met by a spent limit, and no record for them.** An Incident with no
  record is not claimed (point 3), so the next term decides it again, possibly after the window
  ends; the limit would not be shown by name for it; and the forged `unconfirmable` records,
  made before the budget, take the same slots of the cap anyway.
- **Keying the per-fingerprint window by the target's UID as well** (point 8). It would make one
  failing object worth one counted proposal in N, where a writer of Events now gets 10 an hour
  from one object with new fingerprints; it changes the key, and a forged Event names any object
  anyway. The windows stay keyed by namespace and fingerprint.
- **Measuring the numbers 1, 10 and 60 and the window's half-open edge before accepting this.**
  They stay 0006 point 9's defaults and are measured after v0.1 runs.
- **Naming the Node in `inspect.object` for `what: node`, from the live Pod's `spec.nodeName`**
  (point 2). It needs a new field read from the Pod and a target with no UID, since kurita reads
  no Node, where every other object a record names is read live by UID; it needs a conditional
  CEL rule; and it keeps the node's name in a record that `view` in N reads for
  `remediations.days` days, after the Pod is gone, for no gain: the command finds the node from
  the Pod. kurita names the Pod.
- **`get` on Nodes for kurita.** A new permission, which 0006 point 11 lists under "Never", that
  nothing kurita decides needs.
- **A node fact on the Incident.** kausa's ADR 0028 holds no node in an Incident.
- **Naming the Deployment for `what: node`.** A Deployment has Pods on many nodes; the command
  could not pick the one that failed. The sample Pod is the one the live check confirmed.
- **`inspect{pod-events}` for `D010`, as for `D007`,** which two of `D010`'s measured cases prefer.
  It takes an Update to 0006 point 4 and a change to kausa's ADR 0028 text, and perhaps its copy
  of the actions each detection allows; until kausa follows, kausa may count `D010` records as
  `invalid`; and the decision core's `D010` row and four tests change. `D010` keeps
  `inspect{node}`.
- **`inspect{pod-events}` or `inspect{previous-logs}` for `D003` when an OOM-killed container has
  a memory limit but the owner cannot be acted on.** It takes a change to the decision core's
  `D003` row with its tests, and a reading of 0006 point 4's "else `inspect{node}`", perhaps by
  an Update; it is separate from this contract. `D003`'s fallback stays as the core has it
  (Consequences).

## Decision

Proposed on 2026-11-24. v0.1 still only proposes: nothing here decides execution, adds a write
to a workload, or gives a model anything new.

### 1. Reading incidents

kurita watches `incidents.kausa.fedeam.com/v1alpha1`, across the cluster or in each listed
namespace, and has no `get` on them. An Incident is one immutable object per occurrence, in the
workload's namespace, named `kausa.<fingerprint>.<firstSeenUnix>`, and deleted by kausa's
retention (kausa's ADR 0028). kausa creates one at most once per fingerprint per `--dedup-hours`
(kausa's flag for how many hours it treats the same fingerprint coming back as the same incident:
6 by default, and `0` turns that off, so every occurrence counts), and at most 500 in any 6 hours
per process: while its table of the Incidents it created holds 500 entries younger than 6 hours,
it creates none. With `--dedup-hours` above 6, that table can drop an entry older than 6 hours to
make room, and then a second Incident for the fingerprint inside the `--dedup-hours` window is
possible. The Incident's `spec` is required at the root of the schema and immutable, as point 2
has it for the Remediation; as kurita reads it:

- `detection` (`D001` to `D014`), `fingerprint` (16 hexadecimal characters), `firstSeen` and
  `settledAt` (times in UTC to the second, exactly `YYYY-MM-DDTHH:MM:SSZ`: a real date from
  1970, no leap second, no fraction and no other offset).
- `object`: `apiVersion`, `kind`, `name` and an optional `uid`: the incident's top-level owner.
- `facts`: kausa's fact vocabulary (kausa's ADR 0027, §5): `reason` from kausa's closed list,
  `exitCode`, `container`, `podsSeen` (0 to 100), `podsSeenIsMinimum`, `podsNow`. `podsSeen` is 0
  for the detections whose incident has no Pod (`D008` and `D011` to `D014`) and is capped at 100;
  100 with `podsSeenIsMinimum` means "at least 100".
- `sample`, optional, present exactly when `podsSeen` is above 0: `pod` (`name`, `uid`) and an
  optional `controller` (`kind`, one of `ReplicaSet`, `Job`, `StatefulSet`, `DaemonSet`, `Other`;
  `uid`; and, for a ReplicaSet only, an optional `revision`), the `controller` absent for a Pod
  with no controller `ownerReference`.
- `deployment`, present exactly for `D014`: `generation` (at least 1) and `revision` (1 to
  2^53) at detection time. kausa creates no `D014` Incident without the generation.
- `regarding`, for an Event incident about something other than a Pod: `kind` (`Job`,
  `ReplicaSet`, `StatefulSet`, `DaemonSet`, `CronJob`, `PersistentVolumeClaim`,
  `HorizontalPodAutoscaler`), `name`, and an optional `uid`.
- `missing`, required and empty when no lookup failed: at most `owner-lookup-failed` and
  `revision-lookup-failed`. `owner-lookup-failed` covers the owner lookup of the sample Pod and, for
  `D008` and `D011`, the lookup of the Event's object; after the latter, `object` and `regarding`
  name the same Job or ReplicaSet. A name that is not a DNS-1123 subdomain of at most 253 characters
  is answered as a failed lookup, with no request: for the owner, `owner-lookup-failed`, but
  `object` then holds the name that does not fit, so the next paragraph's rule creates no Incident;
  for the revision's ReplicaSet, `revision-lookup-failed`, and the Incident is created. The revision
  is left out with `revision-lookup-failed` when kausa's read fails or finds another UID than the
  Pod's `ownerReference`, or the annotation is absent or not a whole number in 1 to 2^53.

kausa never sends a create the schema would refuse (kausa's ADR 0028, point 2): a value that does
not fit is never sent. Only `sample.controller.revision` is left out, with
`revision-lookup-failed`. Every other value read from the cluster, required or optional (`object`'s
`apiVersion`, `kind`, `name` and `uid`, `sample.controller.uid`, `regarding`'s `kind`, `name` and
`uid`, `deployment.revision`, `firstSeen`), that does not fit means no Incident: `missing` has no
code for it, and leaving a UID out would say the object has none. The occurrence is counted and
logged with the reason `schema` (this ADR takes kausa's proposed `kausa_incidents_refused_total`,
with the label `reason`: `table-full`, `schema`, and `starting` for a create that arrives before
kausa's sweep at start ended, three values in kausa's implementation of its ADR 0028, not merged
yet).

kurita parses each Incident strictly against its own copy of that schema. An Incident with an
unknown detection, a field whose shape or bounds differ, or another version is ignored whole and
counted in a counter by reason (this ADR proposes the name `kurita_incidents_ignored_total`; the
reference page fixes it with the code); a field kurita does not know is skipped and counted, so that
kausa can add fields within `v1alpha1`. The parse also checks `metadata.name` against the `spec`: an
Incident not named `kausa.<fingerprint>.<firstSeenUnix>` of its own `fingerprint` and `firstSeen` in
Unix seconds (`firstSeen` in the exact form above, its seconds in at most 10 digits: a `firstSeen`
at or after 2286-11-20T17:46:40Z has no name) is ignored and counted in the same way, so the
Remediation's name of point 2 follows from either. So is an Incident without `metadata.uid`, which
the Remediation carries as `incident.uid` and kausa compares before it reports (point 2), or without
`metadata.creationTimestamp`, from which point 3 measures kurita's 6 hours. Of an ignored Incident
kurita logs the namespace and the name, which the API server validated as names, and the reason from
a closed list; nothing of its `spec`. It logs at most once a minute per reason, and counts the
others of that minute without logging them, as kausa does for ignored Remediations (kausa's ADR
0028): a writer of Incidents can make as many as it likes, and a relist evaluates each again. The
namespace is taken from `metadata.namespace` only: the `spec` has no namespace. kurita reads no
label or annotation of an Incident, since the schema does not bound them.

kurita reads them by a list in pages of 10 and a watch from the list's `resourceVersion`, one
stream across the cluster or one per listed namespace, and holds the Incidents waiting to be
decided in one queue of at most 1,000, kausa's worst case between two sweeps (the costs below),
one entry per name. While the queue is full, an Incident of a new name is dropped, and the loop is
told, which logs it. After a drop, every stream starts a list from its first page, and that relist,
which bar 4 counts, reads the dropped Incident again: a list whose first page was asked before the
drop does not count, and a stream that waits for its retry list keeps its wait. The streams that
still owe one are made to list once the queue is empty, or 300 seconds after the oldest drop not
yet settled if the queue is not empty by then, and never sooner than a minute after the last
forced relist. Bar 4's 1024 creates in a row overflow it only if kurita decides them more slowly
than they come. One list reads at most 500 pages, 5,000 Incidents: a scope holding more shows as
failing, which kausa's own Incidents do not reach (kausa's ADR 0028, point 4: at most 1,000
after a sweep that completes, until the next). The API server ends a watch within 290 seconds;
one still open 330 seconds after its request is dropped by kurita and sent again from its last
`resourceVersion`. A watch line or a list item over 4 MiB, over the heap budget of one JSON value,
or nested deeper than 64 levels is ignored as `too-large`. The reference page "The Incident
source" fixes the bounds, the waits and the states with the code.

### 2. The Remediation resource

kurita records every outcome, acting or not, in `remediations.kurita.fedeam.com/v1alpha1`:
namespaced, in the Incident's namespace, named `kurita.<fingerprint>.<firstSeenUnix>` after its
Incident, so one per Incident. kurita's chart ships the resource, as kausa's ships the Incident.
The `status` subresource is declared and empty: it is the execution ADR's place. No
`ownerReference` points across the two kinds. Nobody patches either resource in this contract.

The `spec`, structural and with no field kept unknown (a sketch; the reference page comes with
the code):

```yaml
spec:                      # required; CEL: self == oldSelf
  incident:                # the Incident this records
    name: ^kausa\.[0-9a-f]{16}\.[0-9]{1,10}$
    uid: UID
    detection: D001..D014
    fingerprint: ^[0-9a-f]{16}$
  target: ObjectRef        # equal to the Incident's object
  action: none | needs-human | inspect | rollout-undo | delete-evicted-pods
          | raise-memory-limit | set-image-pull-policy
  mode: proposed
  proposedAt: Time
  reason: not-reproduced | target-replaced | no-safe-action | controller-owned | cooldown
          | budget | live-differs | unreadable | changed-since-detection | unconfirmable
  inspect:
    what: previous-logs | pod-events | node | quota | storage-class | metrics-api
    object: {kind: Pod | Job | ReplicaSet | Deployment | PersistentVolumeClaim
                   | HorizontalPodAutoscaler, name: Name, uid: UID}
  rolloutUndo: {fromRevision: int64 >= 2, toRevision: int64 >= 1,
                differs: set of at most 7 of image | env | resources | probes | command
                         | volumes | other}
  deleteEvictedPods: {owner: {name: Name, uid: UID}, pods: at most 20 of {name, uid}}
  raiseMemoryLimit: {container: DNS label, fromBytes: int64 1..2^53}
  setImagePullPolicy: {container: DNS label, from: Never}
  preconditions: at most 12, a list keyed by id (R1..R6, E1..E4, C1, C2), each {id, held: bool}
  decider: table
  managedBy: argocd | flux | unknown   # optional, absent when no marker is found
```

`Time` is the pattern `^\d{4}-\d{2}-\d{2}T\d{2}:\d{2}:\d{2}Z$` with at most 20 characters; `UID`
a UID pattern of 36 characters; `Name` a DNS-1123 subdomain of at most 253; `ObjectRef` the same
type as the Incident's `object`. Every string is an enum, or a pattern with a maximum length, and
a test walks the schema to check it. kurita's own `reason` ids for the planned execution
(`policy-missing`) and a model's choice in `decider` are additions for the ADRs that bring them.

The CEL rules, all over enums:

- `self == oldSelf` on `spec`, which is required at the root of the schema: it blocks any change
  of the `spec`, for every writer. The `spec` must be required: a transition rule is not
  evaluated when there is no old value, so without it an object created with no `spec` could be
  given one later.
- One parameter block, the one that matches `action`, and none for `none` and `needs-human`.
- `reason` only with `none` or `needs-human`; with `none` only `not-reproduced` or
  `target-replaced`; with `needs-human` only the other eight, never `not-reproduced` or
  `target-replaced`.
- The actions each detection allows, as 0006 point 4: `rollout-undo` for `D001` to `D005` and
  `D014`; `delete-evicted-pods` for no detection in v0.1 (point 5); `raise-memory-limit` for `D003`;
  `set-image-pull-policy` for `D002`.
- `inspect.what` by detection: `previous-logs` for `D001` and `D008`; `pod-events` for `D002`,
  `D004`, `D005`, `D006` and `D007`; `node` for `D003` and `D010`, whose `inspect.object.kind` is
  `Pod`; `quota` for `D011`;
  `storage-class` for `D012`; `metrics-api` for `D013`.
- `rolloutUndo.toRevision` below `fromRevision`.

kausa keeps a copy of the actions each detection allows in its source, equal to these rules and
to `inspect.what` by detection: `none` and `needs-human` for every detection, `inspect` for every
detection but `D009` and `D014`, and the acting ids as above. It checks each Remediation against
that copy before it sends anything (kausa's ADR 0028). So a change to these rules, a new action
id or an existing id for one more detection, needs a change in kausa too; until kausa makes it,
kausa counts the record and sends nothing: as `unknown-action` for an action id it does not know
(point 9), and as `invalid` for one it knows but its copy does not allow for that detection.
kausa's ADR 0028 ("Reporting a remediation") also counts as `invalid` a record that fails its
strict parse or whose `incident.detection` or `incident.fingerprint` differs from kausa's.

`target` is always the Incident's `object`. An acting id (0006 point 3) is recorded only when a
live read confirmed the target's UID equal to the Incident's `object.uid`; another UID gives
`none{target-replaced}` (0006 point 5), and an Incident whose `object` carries no UID gets no
acting id: the row's acting candidates are skipped and its next candidate applies. For
`rollout-undo` the target is the Deployment, which 0006
point 2 lists as the parameter `deployment`: there is no `rolloutUndo.deployment`. An `inspect`
names in `inspect.object` the object its command starts from, identified live by UID, which may
differ from the target (the Job of a CronJob's incident, the sample Pod of a Deployment's). For
`what: node` it is that Pod, never a Node: kurita reads no Node (0006 point 11), and the fixed
command reads the Pod's `spec.nodeName`, which the API server does not let change once set, and
describes that node, so the person who runs it needs read on Nodes. The command reads the Pod's
`metadata.uid` and `spec.nodeName` in one `get`, compares that UID with the recorded `uid`, and
describes no node when they differ, so a replacement between two reads cannot pass the check: the
record is kept `remediations.days` days, and a Pod of the same name, a StatefulSet's for one, can
replace the Pod named in that time. The command's text is the reference page's, written with the
code. No node name is written by kurita or sent by kausa. The other parameters are 0006 point
2's, in the resource's camelCase;
`raise-memory-limit`'s `from` is the limit in integer bytes, `fromBytes`; the namespace of every
parameter is the Remediation's own. kausa's webhook sends, after its checks, the action id, the
result `proposed`, the time and the object, as the Security policy's commitment 7 lists them: the
action id and the time come from the Remediation, the object and the detection from what kausa
holds in memory, never read back from the Remediation (kausa's ADR 0028). The message is best
effort, last in kausa's notification queue: kausa takes it only when no `detected` and no
`explained` message is queued, so under load it goes out late or is dropped. What kurita proposed
stays in the Remediation and in kurita's `Proposed` Event (point 10) either way.

kausa reports a Remediation only for an Incident of the same namespace: it looks the Incident up by
the name derived from the Remediation's (`kausa.` in place of `kurita.`) in the Remediation's own
namespace, in its own memory: the table of point 1, which keeps every Incident kausa created in
this process until it is 6 hours old, kurita's whole window to decide one (point 3). It reads no
Incident, and compares the UID the server gave its Incident with `incident.uid`; a Remediation
whose Incident is not in the table, is in another namespace or has another UID is never reported
(`incident-unknown`). kurita relies on this, so a writer of Remediations in a namespace cannot
make kausa report about another namespace's incident; kausa's ADR 0028 records it.

### 3. The claim is the create

The replica that holds the Lease of 0006 point 10 decides an Incident, then creates its
Remediation with the name of point 2. That create is the claim and the record in one write. If
the server answers `AlreadyExists`, the Incident is already claimed and kurita writes nothing more
for it, no Event included. `AlreadyExists` is a `409` whose Status has `reason: AlreadyExists`,
the reason the API server gives a create of a name taken; a `409` with another reason, such as
`Conflict` from a ResourceQuota's update, or none, claims nothing and is an answer not known
(point 8). kurita reads that one field of the `409`'s body, under a small cap, and nothing else
of it. This replaces 0006 point 10's claim "with a `resourceVersion`
precondition": a create cannot carry one. kurita's deletes, for retention (point 8), carry the
UID and `resourceVersion` preconditions. A patch of the Lease, by the election, carries
`metadata.resourceVersion` only, the precondition the election needs: a merge patch with a stale
version gets `409` (kausa's ADR 0019, checked in kind), so one writer wins each version, and the
UID would refuse nothing more while the version of a Lease deleted and installed again differs
from every one the old Lease had, which is not verified (below). A create carries neither: the
Remediation's exclusion is the server's `AlreadyExists`, and the `Proposed` Event (point 10) is
written only after that create succeeded.

kurita decides an Incident only while it is younger than 6 hours, the longest window of 0006
point 9, by the Incident's `metadata.creationTimestamp`, which the API server sets and no writer
can. An older Incident with no Remediation is skipped without a create and counted in point 1's
counter with its own reason. The cost: a kurita that was down for longer proposes nothing for the
incidents it missed; if the failure persists, kausa detects it again after its `--dedup-hours`
and creates a new Incident, if its table of created Incidents has room (point 1).

kurita does not send a create per old Incident after a relist or a restart. During a term it
remembers the Incidents it decided, one whose create's answer is not known or is a refusal
included (point 8); at the start of a term, the list of Remediations of point 8
gives the Incidents already claimed, and kurita skips them without a create. What remains is
deletion: for each Remediation that a principal deletes (the trust statement lists who can) while
its Incident still exists and is younger than 6 hours, the next term decides that Incident once
more; a later Incident of the same namespace and fingerprint inside the window is counted
without the deleted record; and, for a counted record (point 8) deleted within the last hour, the
namespace and cluster windows of that hour count one record fewer, for any fingerprint in any
namespace. kurita's own sweep never causes this (point 8).

### 4. Changed since detection

For every row with a `rollout-undo` candidate (0006 point 4), before any candidate:

- **`D014`** compares the live Deployment's `metadata.generation` and
  `deployment.kubernetes.io/revision` with the Incident's `deployment.generation` and
  `deployment.revision`.
- **`D001` to `D005`** compare the live Deployment's revision annotation with
  `sample.controller.revision`, the revision of the ReplicaSet the sample Pod ran, and the UID of
  the newest live ReplicaSet with `sample.controller.uid`. The generation is not compared. A
  pause and an unobserved generation are caught live by R1, and a scale to 0 by
  `none{not-reproduced}`. The other changes that move only the generation pass unflagged where
  0006's generation check stopped them: a change of `replicas` other than to 0, of `strategy`, of
  `minReadySeconds`, of `progressDeadlineSeconds` or of `revisionHistoryLimit`. None of them
  changes the Pod template the undo would restore, which R6 compares live. Three bear on a row's
  rule only through status that the rule reads live: `progressDeadlineSeconds` through R2's
  `Progressing` condition, `minReadySeconds` through R2's `availableReplicas`, and
  `revisionHistoryLimit` through whether R4 finds the previous ReplicaSet. A scale and a change
  of `strategy` change how many Pods the undo would replace and how, not what it restores. The
  residue is accepted against the memory a table of every Deployment would cost (Alternatives
  considered).
- The comparison is for equality: any difference, in the revision, in the newest ReplicaSet's
  UID, or in the generation for `D014`, gives `needs-human{changed-since-detection}`, as 0006
  point 5 has it.
- **When an Incident does not carry these values** (no `sample.controller` of kind `ReplicaSet`
  with a revision, or `missing` names a failed lookup, for `D001` to `D005`), the row's undo
  candidates are skipped and its next candidate applies. A `D014` Incident without `deployment`
  never reaches the comparison: point 1's parse ignores it with the reason `rule`, and the
  decision's own check for it stays as a defence.

kausa reads the ReplicaSet's revision in its fact slot, just before the create, through its cached
owner lookup: at most one metadata `get` per create attempted (kausa's ADR 0028, point 3). The
lookup keeps an entry 600 seconds and keys it by the hop, the namespace and the name, not by the
UID (kausa's source as of 2026-11-24). The value is as of kausa's read, which can come after
detection, so this point detects changes from that read on, not from detection (0028, point 3).
kausa compares the UID its `get` returned with the one in the Pod's `ownerReference`: a ReplicaSet
deleted and recreated under the same name, or a Pod whose reference pairs a name with another's
UID, gives `revision-lookup-failed` in `missing`, and no revision is sent. What remains is the same
ReplicaSet's staleness. Its revision changes only when a rollback reuses it, which gives it a
revision higher than any other of its Deployment's, so a cached value is lower than the live one,
as long as a ReplicaSet's revision only grows and a Deployment's is never lower than any of its
ReplicaSets' ("Not verified"). Because the comparison is for equality, that difference gives
`changed-since-detection`, towards not proposing, and a missed proposal needs a revision that
changed in the 600 seconds before kausa's read.

Reading at the read, not at detection, can also let the comparison pass: a rollback onto the
sample's ReplicaSet between the tick and the read gives it the Deployment's highest revision, the
Incident carries it, and the comparison passes where a value from detection would have stopped it.
A writer of Deployments in the namespace can get this, and what it gets is an undo proposal of
that rollback, made only if kurita's live reads confirm the failure and executed by nobody in v0.1
(kausa's ADR 0028, point 3). Whether the rows reach that proposal is under "Not verified".

With this check, 0006's rule that no `rollout-undo` is proposed "until `0008` lands" becomes: no
`rollout-undo` is proposed for an Incident that does not carry the values its row compares.

### 5. The Pods are listed live

The Incident does not name the failing Pods: it carries one sample Pod, since carrying up to 100
Pods with their UIDs would break kausa's memory bar (Alternatives considered). So this point
departs from 0006 E1, which reads each Pod by the name in the incident and fixes its UID from
then on. Where kurita needs the Pods, it lists the Pods of the namespace with its existing `list`
on Pods and keeps those whose controller `ownerReference` has the UID of a ReplicaSet the
incident's Deployment controls, the sample's ReplicaSet among them, fixing each Pod's UID from
its own read. The sample Pod's name and UID come from kausa.

A live list is wider than the incident: kausa does not delete evicted Pods, so Pods evicted
before this incident are in it too, and could satisfy E3. So, explicitly: **`D009` yields
`needs-human{no-safe-action}` whatever the live list holds, and `delete-evicted-pods` is a
candidate for no detection in v0.1**, until an ADR decides how its Pods are identified. This
keeps what 0006 has today. It squares with 0006 point 5's "kurita never proposes for a failure
kausa did not report": the list is read only for the Deployment of an incident kausa reported,
and no Pod in it becomes a target. E3 would take a Pod's failure time from live data, not from
kausa; which live field gives it is open ("Not verified").

v0.1's chart does not grant `list` on Pods, because nothing in v0.1 lists them: `D009` always ends
in `needs-human{no-safe-action}`, and the sample Pod is read by its name (below). The `list` comes
back with the change that wires the live Pod list, under that change's ADR (0006, `Update
2026-11-28`).

For `D001` to `D005`, the live sample Pod is read by its name. If it is gone, or read with
another UID, the outcome is `none{target-replaced}` before any candidate, as 0006 point 5 has for
a replaced target: the next candidate would be an `inspect` of that Pod, which cannot be named
once it is gone. If it is there with its UID but no longer controlled by a ReplicaSet the
incident's Deployment controls, no acting id is recorded: the row's acting candidates are skipped
and its next candidate applies.

### 6. Event incidents about a workload

`regarding` carries the name, and the UID when the Event has one, of the object an Event incident
is about. So:

- **`D008` with a controller** (a CronJob's Job, a custom resource's) becomes confirmable: kurita
  reads the Job named in `regarding` with its existing `get` on Jobs, compares the UID when there
  is one, and checks the `Failed` condition, as for a Job that is its own owner.
- **`D011` of a ReplicaSet** is read by name with the existing `get` on ReplicaSets.
- **`D011` of any other owner** (a StatefulSet, a DaemonSet, a Job, a CronJob) stays
  `needs-human{unconfirmable}`: `regarding` names it, but nothing kurita may read confirms the
  refusal, and no permission is added.

When kausa's lookup of the Event's object failed (`missing` names `owner-lookup-failed`), `object`
and `regarding` name the same Job or ReplicaSet.

### 7. Permissions

The open row of 0006 point 11 becomes two rules, in every namespace or in the listed ones:

- **`kausa.fedeam.com`, `incidents`:** `list` and `watch`, for point 1.
- **`kurita.fedeam.com`, `remediations`:** `create`, for points 2 and 3; `list`, for point 8;
  `delete`, for retention.

- **Pods:** v0.1's chart grants `get` only, not the `list` of 0006 point 11 (point 5).

- **Never:** `get` on incidents; any write on `incidents` or `incidents/status`; `update`,
  `patch` or `deletecollection` on `remediations`; `remediations/status`, until the execution ADR.
- **Reader role:** kurita's chart ships a ClusterRole with `get`, `list` and `watch` on
  `remediations`, labelled to aggregate to `view` only. kausa's chart does the same for
  `incidents`. The built-in `view` role carries the label that aggregates it to `edit`, and `edit`
  the one that aggregates it to `admin`, so those three read verbs reach `view`, `edit` and
  `admin`. Only read verbs are aggregated; no write verb on either resource is.
- The chart's test in kind checks both rows, and what each must refuse, with `kubectl auth can-i`,
  `--subresource=status` included; and, for a subject bound to `view`, to `edit` and to `admin`,
  that each can `get`, `list` and `watch` both resources and can do nothing else to them.

kausa's side (kausa's ADR 0028): `create`, `list` and `delete` on `incidents` when incidents are
enabled, `list` and `watch` on `remediations` only when it reports them, and never `get`, `watch`,
`patch`, `update` or `deletecollection` on incidents, nor `incidents/status` until its outcome
check adds `patch` there.

### 8. Budget and retention

The proposal budget of 0006 point 9 is counted from the Remediations; in each of its three
windows a record counts when it is a proposal: its `action` is `inspect` or an acting id. `none`
and every `needs-human` count in none of them, `cooldown` and `budget` included, so a record that
reports a limit never extends it. A record whose `action` kurita cannot read or does not know
counts in its namespace's window and the cluster's, and in its fingerprint's when its
`spec.incident.fingerprint` can be read. Each Incident that meets a spent limit gets its own
`needs-human{cooldown}` or `needs-human{budget}` record, which is its claim (point 3), and nothing
more: "once" in 0006 point 9 is once per Incident. The budget bounds what kurita shows people as
proposals; kausa's bound on `remediation` messages bounds the messages, and kausa's create gate,
its table and this point's cap bound the work. Within a term, one namespace adds at most 10 of
kurita's records to the cluster's 60 in any hour, since its eleventh is `needs-human{budget}`,
under the holder's rule below. A record counts while it is younger than the window (a default).
Its per-fingerprint window is keyed by the namespace and the fingerprint, never by the fingerprint
alone: kausa's fingerprint is not cryptographic and, for an Event incident, hashes text that the
Event's writer chooses. A record counts at its `metadata.creationTimestamp`, which the API server
sets, never at its `proposedAt`, which any writer of Remediations sets. The holder of the Lease
lists the Remediations at the start of its term, so a restart or a failover does not refill a
window; during the term it counts from that list and its own creates and deletes. Its own delete
is one the server answers as carried out (`200` or `202`); a delete answered `404` (the record is
gone, deleted by someone else), `409` (its precondition failed) or not at all keeps the record
counted until the next term's list, towards not proposing. A `200` may not mean the record is
gone: on a record with a finalizer, which a writer of Remediations can add, the API server
answers `200` and the object stays, with a `deletionTimestamp` (a reading of the API server's
behaviour, "Not verified"); the ledger then counts one fewer for the rest of the term while the
object stays, and each next term's list counts it and its sweep deletes it again. The holder
decides one Incident at a time, or counts a create in flight before the next decision reads the
counts, so no two decisions read the same counts. Records that others create or delete during a
term count from the next term's list. So do the creates of the previous holder that land after
the new holder's list, and for that term the counts can be short by them: by the creates the
previous holder had in flight, one if it decides one Incident at a time, provided it sends no
create once its term has ended, which rests on the Lease's timings and is not verified ("Not
verified").

Within a term, kurita counts its own create from the moment it decides, before the answer. A
record it created counts at the later of its `creationTimestamp` and kurita's clock at the
decision; from the next term's list, at its `creationTimestamp`. An answer dated before kurita's
clock, from a server whose clock is behind or one that lies, would otherwise leave the windows
early and be swept young. The cost: within the term such a record counts longer than by the
server's clock, by the difference, towards not proposing. A create whose answer is not known (a
timeout, a reset) or is anything but a create or `AlreadyExists`, a refusal included (403, 404,
422), counts as spent for the term: at kurita's clock at the decision, in the windows when its
`action` is a proposal, and in the cap's count whatever its `action`; its Incident is decided for
the term and not retried in it. The next term's list corrects it: the record counts at its
`creationTimestamp` if it was created, and not at all if it was not. The cost: refused creates,
from a missing permission, a record the schema refuses or a ResourceQuota on Remediations that a
writer of them filled in the Incident's namespace (the trust statement; "Not verified"), spend the
term's budget and fill its count towards the cap with no record written, until the next term's
list.

The part that lists the Remediations, written with the code, is tested on these rules: `none`
and `needs-human` records, every reason, count in no window; an `inspect` record counts in all
three; ten `needs-human{budget}` records in N leave N's count at 0; a `cooldown` record every hour
after a proposal at t leaves the fingerprint's count at 0 at t + 6 hours; the same fingerprint in
another namespace does not count; a record exactly 1 or 6 hours old drops out; a record whose
`action` cannot be read or is not known counts; 100 confirmable Incidents in N in one hour give 10
`inspect` and 90 `needs-human{budget}`, and a cluster count of 10; deleting `none` or
`needs-human` records leaves the counts unchanged.

The records are kept by age, `remediations.days` days (default 7, at least 1, since the budget's
windows are 6 hours and less and G3's is a day, and at most 65,535, the most the ledger's count of
days holds), and capped at 500. The cap is on what kurita
creates: while its count of Remediations is 500 or more, kurita creates none, so it claims and
decides nothing new; the Incident is skipped and counted in point 1's counter with its own reason,
and is decided later only if a slot frees while it is still younger than 6 hours. kurita keeps
that count as it keeps the windows': from the list at the start of its term and its own creates
and deletes, so records others create during a term count towards the cap from the next term's
list (kurita has no `watch` on `remediations`, point 7). For the same reason this ADR reads
0006's appended Update, "while 500 or more exist, kurita creates none", as "while kurita's count
is 500 or more": kurita cannot see others' creates before its next list. kurita's sweep
never deletes a record younger than 6 hours by `creationTimestamp`, the longest budget window: at
the cap (500 or more records), it deletes the oldest record older than 6 hours to make room, and the
age limit, at least a day, never reaches inside the window. The cap is shared across namespaces, as
kausa's ADR 0014 says of its own: it protects the datastore, not fairness.

So eviction and retention never remove a record that a budget window still counts, and neither can
widen the budget, whatever the count is and whoever filled the cap. The cost: 500 records younger
than 6 hours, from one tenant's volume of incidents or forged, silence kurita across the cluster
until the oldest of them passes 6 hours; kausa still notifies. For the records kurita creates
itself, whoever wrote or caused their Incidents, one more every 21,600 / 500 = 43.2 seconds holds
the cap for as long as they come, since the sweep deletes no record younger than 6 hours. Forged
records count from a term's list only: they silence kurita from each start of a term whose list
holds 500 records younger than 6 hours until enough of them pass 6 hours for the sweep to free a
slot, and the ones forged later in that term do not count before the next. A forged record cannot
push a genuine one out of a window. The resource is part of kurita's chart, so turning
it off or uninstalling deletes the records; the execution ADR revisits retention for that reason,
since G3 would count from them.

kurita holds at most 2,000 records of the list, four times the cap. A complete list of more than
2,000 Remediations gives no counts: kurita decides nothing in that pass, and its sweep deletes
the oldest records more than 6 hours old, at most 500, in whatever namespace they are and whatever
`remediations.days` says; the next pass lists again. With the eviction at the cap above, it is
the only delete of a record younger than `remediations.days`; neither deletes one 6 hours old or
younger, so neither widens the budget. Whoever writes Remediations can cause it, in all
namespaces together; kurita's own creates stop at the cap. The cost: kurita decides nothing
across the cluster until the records pass 6 hours and then for ⌈(L − 2,000) / 500⌉ passes more,
for a list of L records: 1 at 2,001, 6 at 5,000, 36 at 20,000; then the cap's case above
applies. L has no bound but a ResourceQuota in each namespace, which the operator sets and
kurita's chart does not. A writer that keeps more than 2,000 records younger than 6 hours, one
every 21,600 / 2,000 = 10.8 seconds, holds it for as long as it goes on. A pass that gives no counts
lists again 60 seconds after its sweep's deletes end; a pass that gives them lists no more in that
term, and sweeps every 10 minutes ([The loop](../reference/loop.md)). kausa still notifies.

kurita reads the list in pages of 5 records, the most records of etcd's default 1.5 MiB that fit in
a page's cap of 8 MiB, each page sent once with a timeout of 10 seconds. It reads at most 20,000
records of one list, counted as it reads them: the page that takes it past 20,000 is the last it
asks for. A bound of 4,032 pages, 20,000 records in full pages and one page more per listed
namespace, stops a list of short pages. So one list takes at most 4,032 pages of 10 seconds, about
11.2 hours; the loop bounds no list by time, and drops one still going when the term ends. A page
that fails, is refused (`410` for an expired `continue` among them) or does not parse, the record
bound, or the page bound, makes the list incomplete: no counts, no decisions in that pass, and no
sweep but by age (at most 2,000 records `remediations.days` old or more, from the records read),
which never deletes a record younger than `remediations.days`. kurita never restarts a list within a
pass. The sweep by age sees only the records read: the first ones in the list's order, by namespace
and then by name (the order of etcd's keys, not checked here; in a listed scope, in the order of the
namespaces given). So for a list of more than 20,000 records the silence lasts until enough of those
first records are `remediations.days` old and deleted to bring the list to 20,000, and then as
above. A writer of Remediations in a namespace kurita reads (the trust statement) that keeps young
records at the head of that order holds it for as long as it goes on, whatever older records lie
after them. The page of 5 rests on the datastore's limit on one object: a datastore that stores
larger objects (another backend, or etcd with a raised limit) can hold records of which a page of
five goes over 8 MiB, and then every list ends incomplete and kurita stays silent until someone else
deletes those records ("Not verified"). The reference page fixes these bounds with the code.

Within a term kurita remembers each name it finds taken (`AlreadyExists`, point 3) until its
Incident is 6 hours old, and at most 500 of them, as many Incidents as kausa creates in 6 hours
(kausa's ADR 0028). With 500 remembered, it decides no other Incident in that term. Whoever
creates first the Remediations of 500 Incidents kurita reaches in one term fills it: kausa alone
creates that many in 6 hours, but this contract bounds no writer of Incidents, so a principal that
writes Incidents and Remediations in a namespace fills it in minutes. The cost: kurita decides
nothing across the cluster until the oldest of those Incidents is 6 hours old, which frees one
name, or the term ends; the next term's list holds those 500 records, and the cap's case above
applies. kausa still notifies.

### 9. Without kausa, and out of step

- **No Incident resource installed:** kurita logs `kausa's Incident resource is not installed:
  install kausa with incidents.enabled=true`, sets a gauge to 0 (this ADR proposes the name
  `kurita_incident_source_ready`; the reference page fixes it with the code), retries every 60
  seconds, and creates nothing; it still lists its Remediations and sweeps them (point 8).
- **kausa with its defaults** creates no Incident, so kurita proposes nothing; kausa behaves as
  before this contract.
- **Within `v1alpha1` changes are additive only;** each side parses strictly and counts what it
  ignores (point 1).
- **An action id kausa does not know** is counted by kausa as `unknown-action` and not sent, so
  kurita can ship a new id without breaking kausa; kausa sends it only once a kausa change adds it
  to its copy of the actions each detection allows (point 2).
- **After a kausa restart or failover,** kausa does not report Remediations of Incidents it created
  before (`incident-unknown`), the new process may create 500 Incidents more (point 1), and it may
  create a second Incident for the same fingerprint; kurita's per-fingerprint budget absorbs it
  (`needs-human{cooldown}`) when the first Incident's record counts in that window, and otherwise
  kurita decides the second like any other Incident (point 8: it counts when its action is
  `inspect` or an acting id).

### 10. The `Proposed` Event

After a successful create whose action spends the budget (`inspect` or an acting id, the rule of
point 8), kurita writes one core `v1` Event whose `involvedObject` is the target, reason
`Proposed`, with a fixed note per action filled only with values the schema of point 2 validated;
an `inspect`'s note ends with its fixed command. Only a proposal gets one: a `none` or
`needs-human` record gets no Event. One proposal gets none either: an `inspect` whose pair of
`what` and object kind is not one of the seven with a fixed command, which the schema admits with
every `what` but `node`. No command was written for such a pair, since the decision core makes only
the seven; a pair added to the core comes with its command, and a test over the core's random
worlds fails when a pair the core makes has none. The cost: a person who watches only Events does
not see a `needs-human`, the budget's included; it is only in the Remediation. The Event is
created once under a name derived from the record's, never patched, with no series. It is a
notice for people, never the source of truth: anyone who can create Events can write one that
looks like it (0006 point 8), under its name before kurita included, with any command (the trust
statement). Its fields, name, notes and commands are in
[The `Proposed` Event](../reference/proposed-event.md).

### 11. Who supplies each item

- **The Deployment's generation and revision at detection:** kausa, `deployment`, exactly for
  `D014`, from the record kausa holds while the rule matches.
- **The revision the failing Pods run:** kausa, `sample.controller.revision`, from its metadata
  `get` on the ReplicaSet, as of kausa's read and not of detection, from an entry at most 600
  seconds old (point 4; kausa's ADR 0028, point 3). For `D001` to `D005`, with
  `sample.controller.uid`, the change check's values.
- **The name and UID of an Event incident's object:** kausa, `regarding`. The UID is optional;
  kurita compares it when present (point 6).
- **The owner's UID:** kausa, `object.uid`, already held.
- **The Pods' UIDs:** the sample Pod's from kausa, the others from kurita's live list (point 5).
- **The cause found only in an Event's message:** not carried. Free text; `inspect{pod-events}`
  points a person to it.
- **Quota usage:** not carried. Neither side reads ResourceQuotas; `inspect{quota}`.
- **The ready history of the previous revision:** not carried. Nobody records it; R5 reads the
  previous ReplicaSet's `readyReplicas` now.
- **The memory limit of the previous revision:** kurita, live, from the previous ReplicaSet's
  template, with the `list` on ReplicaSets.
- **The probe type of an `Unhealthy` Event:** not carried; dropped (Alternatives considered).
- **A claim's Events:** not carried. Free text, and kurita reads no Events;
  `inspect{storage-class}`.
- **A Deployment's controller `ownerReference`:** kurita, live (R1).
- **The newest ReplicaSet's `availableReplicas`:** kurita, live (R2).
- **A claim's `volumeName`:** kurita, live (C1).
- **A failed read:** kausa's own lookups in `missing`; a read of kurita's own that fails gives
  `needs-human{unreadable}` (0006 point 5).

**`other` in `differs`** is every field of `spec.template` outside `image`, `env`, `resources`,
`probes`, `command` and `volumes`, with the `pod-template-hash` label excepted. It appears only as
that enum value.

### 12. What kurita exposes about itself

kurita serves `/metrics` (the Prometheus text format), `/healthz` (`ok`) and `/readyz` (`ready`
while it holds the Lease, `standby` while it does not, `503 starting` before it is ready) on one
address, by `GET` only: the request line, of at most 1,024 bytes, within 2 seconds, and the
answer within 2 seconds. The reference page "Metrics and logs" fixes the names below with the code:

- `kurita_incidents_ignored_total{reason}`: point 1's counter, with point 3's `too-old` and point
  8's `at-cap`; the parse adds its own six reasons (`version`, `metadata`, `schema`,
  `vocabulary`, `name`, `rule`), and the reading of the Incidents `too-large` (point 1).
- `kurita_incidents_skipped_total{reason}`: no create because the name is `claimed`
  (`AlreadyExists`, point 3), or `claimed-full`, the 500 names claimed by others that a term
  remembers (point 8).
- `kurita_decisions_total{action}`: the decisions, by the record's action id.
- `kurita_remediation_creates_total{result}`: `created`, `exists` or `unknown` (points 3 and 8).
- `kurita_remediations_deleted_total{reason}`: the sweep's deletes, by the selection that chose
  them, `retention-or-cap` from the whole list, `retention` from a partial one, `too-long` from a
  list over 2,000 (point 8).
- `kurita_events_created_total{result}`: the `Proposed` Events, `created`, `exists` or `failed`
  (point 10).
- `kurita_leader`, `kurita_leadership_changes_total{to}`, `kurita_lease_errors_total{call}`: the
  Lease, as kausa's.
- `kurita_watch_relists_total`, `kurita_watch_restarts_total`: bar 4's relists and restarts.
- `kurita_incident_fields_skipped_total`: point 1's count of the unknown fields of `spec`, summed
  over the Incidents the source hands over.
- `kurita_incident_source_ready` (point 9), `kurita_ledger_ready` (the term's list gave a ledger,
  point 8), `kurita_remediations_listed` (the cap's count) and `kurita_remediations_future`
  (records dated after the list, point 8).

No label takes a value from the cluster: every label value is from a fixed list. The log is one
JSON object per line, as kausa's, whose message is a fixed text and whose fields are numbers,
fixed words, or a namespace or name the API server validated; no other value read from the
cluster is logged.

`kurita run` takes `--leader-lease <NAMESPACE>/<NAME>`, required, with `POD_NAME` as the
identity (0006 point 10); `--namespace`, repeatable, none for every namespace (0006 point 11);
`--remediation-days`, `remediations.days` (point 8); `--gitops-marker`, repeatable, the extra
marker keys (0006 point 6); and `--metrics-address`, this point's address, `[::]:9090` by default.

### Trust statement

"Among principals with no wildcard or cluster-admin grant, the charts give write verbs on
`incidents` only to kausa's service account and on `remediations` only to kurita's."

The others who can write either resource in a namespace N:

- cluster admins, and holders of roles with `*` resources or verbs, or with `*/status`;
- holders of cluster-admin, or of a wildcard role, through a RoleBinding in N;
- anyone who can run Pods as either service account, impersonate it, or mint tokens for it, which
  includes `edit` in that controller's namespace;
- whoever can update the CustomResourceDefinitions.

The schema bounds the `spec` for every writer. It does not bound `metadata`, a delete followed by
a new create, or a create with any valid `spec`.

- **A writer of Incidents can:** make kurita check the live objects again, in N only; spend
  kurita's proposal budget, by every `inspect` or acting id it makes kurita record (point 8),
  which takes an object whose failure kurita's live read confirms;
  suppress an undo proposal, or let one through, by forging the revisions of point 4; push
  kausa's sweep past its target of 500, so that it deletes older Incidents of every namespace,
  younger than 6 hours included (kausa's ADR 0028); bring kurita to its cap of 500 Remediations
  younger than 6 hours with Incidents that nothing in this contract bounds for that writer, since
  kurita decides and records each one, which silences kurita across the cluster for as long as it
  goes on (point 8); take first, with a name that matches its `spec` (point 1), the name of an
  Incident kausa is about to create, whose create then fails, is logged and counted, and is not
  retried (kausa's ADR 0028); and make kausa send nothing about it, since kausa reports only from
  what it holds in memory. kausa's ADR 0028 says a ResourceQuota on
  `count/incidents.kausa.fedeam.com` in a namespace bounds what that namespace can hold, against
  writers of Incidents, and does not bound kausa's table.
- **A writer of Remediations in N can:** make kausa send one false "kurita proposed X", where X is
  an action id allowed for a real incident kausa detected in N, at most once per Incident and
  within kausa's bound on `remediation` messages: at most the value of `--notify-max-per-hour`
  (kausa's flag for how many `detected` messages may start in any 60 minutes, 30 by default)
  start in any 60 minutes, counted apart from the `detected` ones (kausa's ADR 0028), a bound no
  `detected` or `explained` message shares; take kurita's claim first, so that kurita's create
  answers `AlreadyExists` and kurita proposes nothing for that Incident, unable to tell that the
  record is not its own; and, outside N:
  - create 60 valid records with `inspect` or acting ids, which kurita cannot tell from its own,
    and so spend
    the cluster's budget of 60 an hour for kurita's next term, for up to an hour after their
    `creationTimestamp`, which the writer cannot set; this only moves kurita towards not
    proposing;
  - fill the cap of 500 with records younger than 6 hours, which silences kurita across the
    cluster from each start of a term whose list holds them (point 8) until enough of them pass
    6 hours for the sweep to free a slot; records it creates later in a term count only from the
    next term, so one create every 43.2 seconds does not hold the cap within a term, again
    towards not proposing; a forged record does not push a genuine one out, since the sweep
    deletes no record younger than 6 hours. A ResourceQuota on
    `count/remediations.kurita.fedeam.com` in N would bound how many records N holds, kurita's
    own creates there included, but not the cap or the list's length, which count every
    namespace (not verified);
  - with the writers of other namespaces, or alone where no quota bounds N, keep more than 2,000
    records in the list, which gives kurita no counts: it decides nothing in any namespace, and
    each pass deletes the oldest records more than 6 hours old, at most 500, of any namespace and
    younger than `remediations.days` included, for 6 hours and ⌈(L − 2,000) / 500⌉ passes more
    for a list of L records (point 8); one record every 10.8 seconds holds it, again towards not
    proposing; past 20,000 records the list is incomplete, and the silence lasts until enough of
    the first 20,000 in the list's order reach `remediations.days` to bring it back to 20,000, so
    young records kept at the head of that order hold it for as long as they are kept (point 8);
  - with Incidents to match, which a writer of Incidents makes, create first the records of 500
    Incidents kurita reaches in one term, which fills kurita's memory of names others claimed:
    kurita decides no other Incident in any namespace until the oldest of those Incidents is 6
    hours old or the term ends, and the next term's list brings the cap (point 8);
  - delete Remediations: for each deleted record whose Incident still exists and is younger than 6
    hours, kurita's next term decides that Incident once more, and a later Incident of the same
    namespace and fingerprint inside the window is counted without the deleted record (point 3).
    Whatever its Incident, a counted record (point 8) deleted within the last hour also leaves the
    namespace and cluster windows of that hour counting one record fewer, for any fingerprint in
    any namespace: so deleting up to 60 counted records made within the last hour lets the next
    term propose up to 60 more in that hour, above the cluster limit. It is the one case here
    that can make kurita propose more than 0006 point 9 allows, in any of its windows. Whoever can
    delete a namespace does the same for that namespace's records, and its Incidents go with
    them.

**Whoever can create Events in N**, which the built-in `edit` role in N can, writes no Incident but
chooses, through kausa, what some of kausa's Incidents in N say (kausa's ADR 0028): the
fingerprint of an Event incident, as many as it likes; for `D008`, `D011`, `D012` and `D013`, the
`object`, existing or not, with any UID or none, except that for a Job or a ReplicaSet with an
owner the `object` is that owner as kausa reads it; and for `D006`, `D007` and `D010`, which
owner kausa holds for a Pod of N it has seen.

- **What that achieves:** Incidents in N with those objects. Each makes kurita record an outcome,
  which spends kurita's budget for its namespace and fingerprint, and the cluster's, only when it
  is an `inspect`, that is when the live read confirmed a failing object of N: one such object,
  named with its UID in Events with new fingerprints, is enough to spend N's 10 an hour, and N
  adds at most 10 an hour to the cluster's 60 while kurita decides one Incident at a time (more by
  the creates in flight across a Lease handover, point 8). Each also takes a place in kausa's
  table of created Incidents (point 1). 500 of them in 6 hours stop new Incidents in every namespace
  until the oldest of them passes 6 hours, and for as long as the writer goes on: one create
  every 6 × 3,600 / 500 = 43.2 seconds holds the stop. The records
  kurita makes of those Incidents also bring it to its cap of 500 (point 8) for as long. With
  `--dedup-hours` at 6 or more each of those creates takes a new fingerprint; with less, fewer
  fingerprints do, down to one fingerprint that recurs when `--dedup-hours` is set to `0`.
- **And a sent `remediation` message** "kurita proposed needs-human" about an object the writer
  chose in N, for the outcomes kurita gives without a live read that confirms the failure. Those
  are `needs-human{unconfirmable}` (0006 point 5): `D006` when the live Pod has no container with
  a readiness probe that is running and not ready (0006 point 4, its row); `D011` whose `object`
  is neither a Deployment nor a ReplicaSet, or whose `regarding` names another kind (point 6);
  and whenever kurita cannot identify the object, which it decides before reading anything: a
  `D012` or `D013` whose `object` has no UID or is not of the kind the row reads; a `D008` whose
  `object` is the Job itself with no UID, whose `regarding` is not a Job, or which has no
  `regarding` under another owner; a `D011` with no `regarding` whose owner has no UID; and a
  `D006`, `D007` or `D010` without `sample`. That last case is true of kurita's core, but not
  reachable from kausa as far as its current code shows: kausa builds an incident from a Pod's
  Event only for a Pod it has seen, so it always has the Pod to sample.
- **Every other outcome comes after a live read of the object.** Among them: `none{not-reproduced}`
  for an object that does not fail, which kausa does not send; `none{target-replaced}` for a forged
  UID; `needs-human{live-differs}` for a Pod that fails in another way, a failure the read
  confirms; `needs-human{unreadable}` for a read that fails; and, once the read confirms the
  failure, `needs-human{cooldown}` or `needs-human{budget}` and the row's own outcomes, such as
  `inspect`.
- **And a forged command:** it can create an Event under the name of the `Proposed` Event before
  kurita does, since the name follows from the Incident's (point 10), or another Event with
  `source.component: kurita`, and write any command after "To look, run:". The genuine commands
  include shell pipelines, and `node`'s is meant for a person who can read Nodes, so a forged
  command can look like a genuine one and be read by someone with more permissions than its writer.
  This is what such a writer can write; no forged command was run here. The record does not hold
  the command. What bounds it: the Remediation is the source of truth (point 10), and each command
  is fixed per pair of `inspect.what` and object kind on
  [The `Proposed` Event](../reference/proposed-event.md#the-commands), so a person builds the
  command from the record's `spec.inspect` and that page, never from an Event.
- **What it chooses, and what it reaches:** every object it chooses, and every "kurita proposed
  needs-human" it gets sent, is in N; an Event alone never yields an acting id, since kurita
  records one only after a live read confirms the target's UID (point 2). Outside N it reaches
  the following, all towards silence; kausa still writes its Events and posts its `detected`
  messages:
  1. kausa's new Incidents, and with them kurita's proposals, stop in every namespace for as
     long as it makes kausa create one Incident every 43.2 seconds (above).
  2. kausa's bound on `remediation` messages fills. It is one bound for the process, with no
     share per namespace (kausa's ADR 0028). The outcomes kurita gives without a live read that
     confirms the failure come before the budget, and kausa sends each, so 30 such Incidents an
     hour at the default, one every 3,600 / 30 = 120 seconds, keep kausa from sending a
     `remediation` message about kurita's proposals in any namespace at that rate or a little
     above it (kausa's bound is a rolling 60 minutes: "Not verified"). The outcome stays in the
     Remediation, and, when it is a proposal (`inspect` or an acting id), in the `Proposed` Event
     too (point 10); a `needs-human` is in the Remediation only.
  3. kurita's cluster budget of 60 an hour, at most 10 of it from N. The outcomes kurita gives
     before a live read are `needs-human` and count in no window (point 8), so they do not fill
     it. An `inspect` kurita gives after its live read confirmed a failing object of N counts in
     all three windows, the cluster's included: with one object of N that really fails (its own,
     with `edit`), the writer picks a new fingerprint per Event, which sidesteps the
     per-fingerprint window, and gets up to 10 counted `inspect` an hour in N, 10 of the
     cluster's 60; N's eleventh is `needs-human{budget}`, since kurita decides one Incident at a
     time (more by the creates in flight across a Lease handover, point 8). Filling the cluster
     window, so that genuine incidents of every namespace get `needs-human{budget}`, takes that in
     6 namespaces.

  It is bounded by kausa's create gate and table (point 1) and by kausa's bound on `remediation`
  messages.

**Already true before this contract, and out of its scope:** editors of kausa's namespace can read
the webhook's Secret and post anything to the receiver directly; and anyone who can create Events
can make kausa detect a forged Event incident and post its `detected` message (kausa's ADR 0027).
What this contract adds to that is the paragraph above.

Checked in the Kubernetes documentation and source while this was designed: `edit` can create
Events; `edit` can impersonate service accounts and create their tokens; a `*/status` rule reaches
the `status` subresource of every resource, and a rule on `incidents` alone does not. Checked in
the source only, not on a cluster: a write through `/status` cannot change `metadata` or `spec`,
and rules at the root of a CRD's schema run on `/status` writes.

### Costs, computed

Where a figure is an estimate carried from the design review and not derived here, it says so;
bar 2, 3 or 6 measures it.

- **kausa's fact queue, incidents off:** +8 bytes an entry, 8 KiB full. The extra data sits
  behind one optional pointer, 8 bytes on a 64-bit target: 8 × 1024 = 8,192 bytes.
- **kausa's fact queue, incidents on, worst case:** about +320 bytes an entry, an estimate carried
  from the design review (dominated by a `regarding` name of up to 253 bytes; the UIDs kept as 16
  binary bytes), not derived field by field here; bar 2 measures it. Then (1,336 + 320) × 1024 =
  1,695,744 bytes = 1.617 MiB computed, and about 1.82 to 1.92 MiB resident, at the ratio of
  measured to computed in kausa's prototype of its ADR 0027. The queue computed there is
  1,583 × 1024 = 1,620,992 bytes = 1.5459 MiB (1.546 to three places). In kind the resident memory
  grew by 1.74 MiB for the queue alone, a ratio of 1.74 / 1.5459 = 1.126; the control group's
  anonymous memory grew by 1.80, 1.80 and 1.84 MiB for the queue and the table of notified
  fingerprints together, and the highest reading gives 1.84 / 1.5459 = 1.190. So
  1.617 × 1.126 = 1.82 MiB and 1.617 × 1.190 = 1.92 MiB, under the bar of 2 MiB by 0.08 MiB at the
  highest reading, which counts the table (40 KiB computed) as if it were the queue's and so errs
  high. The bar is not raised. On the Raspberry Pis the prototype did not measure the queue alone.
- **kausa's table of created Incidents:** about 48 bytes an entry without reporting and at most
  about 750 bytes with it, estimates carried from the design review, not derived here; bar 3
  measures them. Then 500 × 48 = 24,000 bytes, about 23 KiB, and 500 × 750 = 375,000 bytes,
  0.36 MiB. The rule that keeps every entry younger than 6 hours (point 1) keeps a creation time
  in each, a monotonic instant of 16 bytes on a 64-bit Linux target; whether the review's
  estimates count it is not known, so at most 500 × 16 = 8,000 bytes more: 383,000 bytes,
  0.37 MiB, with the report. Bar 3 measures the whole entry.
- **Writes per incident:** kausa +1 create and +1 delete; kurita +1 create and +1 delete, besides
  0006's Event (points 1 to 3 and 8). **Writes per change of an object:** 0; neither resource is
  patched.
- **Stored objects:** an Incident at most about 2.5 KB (a `spec` of about 1.5 KB at the longest
  names, plus metadata) and a Remediation at most about 7 KB, estimates carried from the design
  review; bar 6 measures them with `managedFields`. Of the 7 KB, 20 evicted Pods at about 310 bytes
  each in JSON (a name of 253, a UID of 36 and 21 of keys and punctuation) make 6,200 bytes. At
  500 of each: 500 × 2.5 KB = 1.25 MB of Incidents and 500 × 7 KB = 3.5 MB of Remediations. At
  kausa's worst case between two of its sweeps, 1,000 Incidents (kausa's ADR 0028: the cap of 500
  is its sweep's target, and a process creates at most 500 between two sweeps): 1,000 × 2.5 KB =
  2.5 MB; each kausa start whose sweep does not complete can add 500 × 2.5 KB = 1.25 MB more,
  until one does.
- **Watches:** kurita 1 on incidents, or 1 per listed namespace; kausa 1 on remediations. kurita's
  share of the events on kausa's watch is one create and one delete per Incident kausa creates,
  for every outcome, so it follows kausa's rate of Incidents, which kausa's create gate (one per
  fingerprint per `--dedup-hours`) and its table (at most 500 creates in any 6 hours per process,
  point 1) bound, not kurita's budget: kurita records every outcome (point 2), a `needs-human`
  for the budget included. Writes to remediations by anyone else are not bounded by this ADR.
- **kurita's silence, from the Remediations others write** (point 8): at the cap, until the
  oldest of 500 records younger than 6 hours passes 6 hours, held across terms by one record
  every 21,600 / 500 = 43.2 seconds; from a list of L records over 2,000, 6 hours and
  ⌈(L − 2,000) / 500⌉ passes more: ⌈1 / 500⌉ = 1 at 2,001, 3,000 / 500 = 6 at 5,000 and
  18,000 / 500 = 36 at 20,000, held by one record every 21,600 / 2,000 = 10.8 seconds; past
  20,000, until enough of the records read, the first in the list's order, are
  `remediations.days` old for the sweep by age, at most 2,000 a pass, to bring the list to
  20,000, then as at 20,000, held by young records kept at the head of that order whatever older
  ones lie after them; with 500 names claimed in a term, until the oldest of their Incidents is 6
  hours old or the term ends.
- **One list's time** (point 8): at most 4,032 pages of 10 seconds, 40,320 seconds, about 11.2
  hours; the loop bounds no list by time, and drops one still going when the term ends.
- **kurita's silence from a datastore with larger objects** (point 8): pages of 5 fit in 8 MiB
  for records within etcd's default limit of 1.5 MiB; where the datastore stores larger ones,
  every list holding five of them in a page ends incomplete, until someone else deletes them.
- **Write latency, for reference:** 7.7 to 21 ms a write, **computed** from Event totals, not
  measured for these resources: 1024 `Detected` Events took 7,906 to 21,487 ms in all on three
  Raspberry Pi 4 Model B (kausa's research for its ADR 0027), and 7,906 / 1024 = 7.7 ms and
  21,487 / 1024 = 21.0 ms. The slowest run patched existing Events rather than creating them.

### Conditions of acceptance

Measured on three Raspberry Pi 4 Model B (8 GB, k3s, about 100 Pods) and in kind with 10,000 Pods,
before this ADR and kausa's ADR 0028 are accepted:

1. With incidents off: kausa's idle anonymous (dirty) memory within the run-to-run spread of its
   previous release, and the growth of its resident code recorded against that release, not
   bounded; and the `kubectl auth can-i` matrix unchanged from that of kausa's `main` after its
   ADR 0027 (kausa's commit `4b85369`). Against the previous release, v0.6.3, the only difference
   is 0027's rule (its point 7: `create` and `patch` on `events.k8s.io` `events` in the watched
   namespaces).

   Amended on 2026-12-07, after kausa's kind run: the condition read "With incidents off: kausa's
   idle memory within the run-to-run spread of its previous release, and the `kubectl auth can-i`
   matrix unchanged." In kind, every run of kausa with incidents off sat above v0.6.3's range of
   resident memory, and a probe put the whole growth in the code mapped from its larger binary and
   none in its dirty memory: in a spread of about 100 KiB, no change that adds code could pass. The
   `can-i` half named no baseline, and v0.6.3's matrix predates 0027's rule. kausa's ADR 0028,
   condition 1, has the numbers.
2. A full fact queue at the longest names adds at most 2 MiB (kausa's ADR 0027, §10, unchanged).
3. kausa's table of created Incidents at 500 entries is at most 0.5 MiB.
4. 1,024 failing workloads; 500 Incident creates, then 524 answered `refused{table-full}`, and
   their 1,024 `Detected` Events in a row: no watch error, relist or restart in kausa or kurita;
   the drain time recorded against the 7.9 to 21.5 seconds of Events alone, with the `get`s of
   kausa's read of the revision counted and the time they held the slot, and the fact queue's
   length recorded while they ran.
5. A sweep of 1,000 Incidents, kausa's worst case between two sweeps (kausa's ADR 0028), deletes
   the 500 beyond the cap within the sweep's 30-second deadline and causes no relist.
6. The stored sizes of both resources, `managedFields` included, on k3s with its default
   datastore, recorded against the estimates of 2.5 KB and 7 KB above. Observational: it does not
   condition acceptance by itself, and a size over the estimate amends the costs.
7. Both CustomResourceDefinitions are accepted within the CEL cost budget on the oldest supported
   k3s.
8. In kind, after a forced relist of kurita's watch with 500 claimed Incidents, kurita sends no
   create request on `remediations`: passes if the count is 0 (point 3).
9. In kind, with the cap filled by 500 Remediations younger than 6 hours: kurita sends no create
   and deletes no record younger than 6 hours; once a record is older than 6 hours, the sweep
   deletes it to make room; and an Incident older than 6 hours is skipped without a create
   (points 3 and 8).
10. More than 500 fingerprints settle inside an hour, in kind: creates stop at 500, each refusal
    is counted, the incidents' Events and `detected` messages are all written and posted (within
    `--notify-max-per-hour`), and after a restart that adds 500 more, one sweep returns the count
    to 500 inside the sweep's 30-second deadline.

Bars 1 to 7 are kausa's ADR 0028's bars 1 to 7, and bar 10 is its bar 8; bars 8 and 9 are this
ADR's own.

Aligned on 2026-12-07 with kausa's ADR 0028, which corrected bar 4 on 2026-11-28, before it was
measured: the bar read "1024 `Detected` Events and 1024 Incident creates in a row", more creates
than the table of 500 lets kausa make.

If bar 2 fails after the extra data is trimmed, the maintainer chooses between dropping
`regarding.name`, so that `D008` with a controller and `D011` give `needs-human{unconfirmable}`
again (point 6), and changing kausa's ADR 0027 §10; this ADR is amended accordingly.

### Seen in kind

Seen on 2026-11-28 by kurita's end-to-end tests ([Run the end-to-end tests in
kind](../how-to/run-the-kind-tests.md)): kind v0.33.0, node image `kindest/node:v1.36.4` (etcd
with its default limits), kurita's chart installed in each `rbac.scope`, the requests sent with
a token of kurita's service account unless said otherwise. Not on the supported k3s versions, so
no bar above is met by it. Nothing seen changes the decision above.

- **The answers kurita's writes get** (points 3 and 8): a create of a taken name got `409` with
  `reason: AlreadyExists`; a delete whose `resourceVersion` or UID precondition failed got `409`
  with `reason: Conflict`; a delete carried out got `200` with a Status, and the object was gone;
  a create the schema refuses got `422`, `reason: Invalid`, with one `FieldValueInvalid` cause
  carrying the broken rule's message, in 20 cases that break each of the 15 CEL rules checked at
  create (the rule on `inspect.what` six ways) and for a pattern; a change of `spec` was refused
  by the 16th rule, `spec is immutable`. With `fieldValidation=Strict`, which kurita sends on
  both its creates, the Remediation's and the Event's, an unknown field got `400` `BadRequest`;
  without it, the field was pruned and the create got `201`. The consequence: a field the
  cluster's Remediation schema does not know, as when the chart's CRD is older than the binary,
  gets `400` on every create, which kurita counts as `unknown`, with no record and no Event, so
  it proposes nothing until the CRD matches; it shows in the `unknown` count of
  `kurita_remediation_creates_total`. The decision stands.
- **A create past a full ResourceQuota on `count/remediations.kurita.fedeam.com`** got `403`
  with `reason: Forbidden`, not a `409`: an answer not known (point 8), which kurita counted as
  `unknown`, logged as `result: unknown`, and followed with no Event. The quota bounded the
  records of its namespace, kurita's own creates included. A `409` with `reason: Conflict` from
  a quota's update was not provoked.
- **A delete answered `200` can leave the record** (point 8): on a Remediation with a finalizer,
  the delete got `200` with the Remediation, not a Status, in the body, and the object stayed
  with a `deletionTimestamp`.
- **A page of five Remediations under the page's cap** (point 8): the largest Remediation etcd
  accepted read 1,570,444 bytes in a `get`, and a page of five of them 7,852,351 bytes, under
  8 MiB.
- **`limit` and `continue` on a custom resource,** and the leading empty pair of kube 4.2's
  queries: a list of six Remediations with `limit=5` gave five items and a token, then one;
  kurita's lists of Remediations and Incidents, and its watch of Incidents, got `200`.
- **The fixed command for `node`** (point 2), run through `sh` on a crash-looping Pod: as
  cluster-admin it exited `0` and described the node; as a subject bound to `view` in N it
  exited `1`, the node's description forbidden; after the Pod was replaced by one of the same
  name, not scheduled, it exited `1` and described no node.
- **`view` bound in N cannot `get` Nodes:** `kubectl auth can-i get nodes` as a service account
  of N bound to `view` in N answered `no`.
- **A Lease deleted and installed again under a leader** (point 3) had a `resourceVersion` higher
  than the old one's, and the leader's next renewal got `409`, sent by the replica that held the
  Lease before the delete (its Pod's address in the audit log); a replica then led the new Lease.
- **Both CustomResourceDefinitions** were accepted by kind's API server, CEL rules included; on
  Kubernetes v1.36.4, not on the oldest supported k3s (bar 7).

Seen on 2026-11-30 with kausa at commit `62cfccee1f5dfbdde794290b434ed12afb7d7471`, installed
from its chart in the same kind ([Run the end-to-end tests in
kind](../how-to/run-the-kind-tests.md#with-kausa)), in each `rbac.scope`. Reported against the
trust statement, not decided:

- **A Remediation written by another principal** in the workload's namespace N: `edit` alone got
  `403`; a subject of N given `create` on `remediations` there, with kurita stopped, wrote a
  `needs-human` record naming kausa's Incident, and kausa sent one `remediation` message for it
  within 2 s, as for kurita's own; a record naming an Incident kausa never created was counted as
  ignored, `incident-unknown`, with no message. kurita, started again, counted that Incident
  `claimed`, sent no create and wrote no Event.
- **Who writes what:** kurita's service account cannot write `incidents` or `incidents/status`,
  kausa's cannot write `remediations`, and neither can read a Secret or a ConfigMap, in N, in
  either controller's namespace and across the cluster.

### Not verified

- **The answers kind did not give** (points 3 and 8): a `409` with `reason: Conflict` from a
  ResourceQuota's update conflict, and a `202` to a delete. A create answered `429`, `503` or
  `504`, which counts as spent and is not sent again (point 8, and the loop's reference page,
  "Never retried"): kind gave none of the three without a proxy, so no audit entry showed it sent
  once. Every other answer is under "Seen in kind".
- **That a page of five Remediations passes the page's cap on k3s** (point 8): the page of 5
  rests on the datastore's limit on one object, and in kind, with etcd's default, five of the
  largest came under 8 MiB; a datastore that stores larger objects silences every list. Test: on
  the supported k3s, with its default datastore, find the largest Remediation the server accepts,
  and whether a list page of five of them passes 8 MiB.
- **Whether kausa's metadata `get` on a ReplicaSet returns its annotations,** where the revision is.
  Test: read a ReplicaSet with a metadata-only `get` in kind and check the
  `deployment.kubernetes.io/revision` annotation.
- **That a ReplicaSet's revision only grows, and that a Deployment's revision is never lower than
  any of its ReplicaSets',** on which point 4 rests the claim that a stale revision of the same
  ReplicaSet can stop an undo proposal and never allow one: a hypothesis from the Deployment
  controller's known behaviour (a rollback gives the reused ReplicaSet the highest revision plus
  one), not read in its source here. A ReplicaSet recreated under the same name is covered by the
  UID, not by this. Test: read the controller's source; in kind, roll a Deployment out and back and
  compare the revisions; and delete the sample's ReplicaSet with `--cascade=orphan` so that the
  Deployment recreates it under the same name and its Pods are adopted, then let an incident about
  one of them be created within 600 seconds of a cached read: its Incident must carry
  `revision-lookup-failed`.
- **Whether a rollback onto the sample's ReplicaSet between the tick and the read reaches an undo
  proposal in kurita,** point 4: its comparison passes; whether its rows' other rules then propose
  the undo was not walked here. Test: in kind, with kurita, roll a Deployment back onto the
  ReplicaSet of failing Pods while their fact waits in kausa's queue.
- **The memory of a relist with objects near the size limit.** kausa's side is settled in kausa's
  ADR 0028: its watch on `remediations` asks for pages of 50, and since the schema bounds the
  `spec`, not `metadata`, it computes the worst transient page at 50 × 12 MiB = 600 MiB, past its
  chart's memory limit, and lists the measurement. kurita's watch on `incidents` has the same
  exposure to writers of Incidents, bounded by its code, computed and not measured: it lists in
  pages of 10 read item by item, keeps one line or item of at most 4 MiB a stream, builds one JSON
  value at a time under a heap budget of 8 MiB, and holds a queue of at most 1,000 × 2,392 =
  2,392,000 bytes; about 4 + 8 + 2.28 = 14.3 MiB at the worst moment across the cluster, and
  32 × 4 + 8 + 2.28 = 138.3 MiB in 32 namespaces with every stream in the middle of a 4 MiB line,
  each plus the frame being read (not measured; "The Incident source"). The pages rest on `limit`
  and `continue` on a list of a custom resource, seen in kind ("Seen in kind"). It was not seen
  whether an API server stores and serves back an Incident nested deeper than 64 levels, which
  kurita ignores as `too-large` (the tests nest it in `metadata.managedFields[0].fieldsV1`).
  Test: in kind, list more than 10 Incidents and count the list requests; create a page of
  Incidents with about 1.5 MiB of `metadata` each, force a relist, and read kurita's peak memory;
  create an Incident nested 65 levels deep in `metadata.managedFields[0].fieldsV1` and read it
  back.
- **That a `/status` write cannot change `metadata` or `spec`, and that root CEL rules run on
  `/status` writes:** checked in source only. Test both in kind before the execution ADR, or
  kausa's outcome check, relies on them.
- **The CEL cost of the per-detection rules.** Test: install both CustomResourceDefinitions on the
  oldest supported k3s (bar 7).
- **Open:** which live field gives E3 a Pod's failure time (point 5). Lifting the rule that keeps
  `delete-evicted-pods` a candidate for no detection takes an ADR that decides how its Pods are
  identified (by name from the incident, at a cost in kausa's memory, or from the live list,
  bounded to Pods that failed after the incident's detection), which live field gives E3 its
  time, and the redesign of E3 that 0006 lists under its known gaps.
- **That kurita's code keeps point 8's rule of one decision at a time,** on which "one namespace
  adds at most 10 to the cluster's window" rests. Test, with the part that lists the
  Remediations: deliver 100 confirmable Incidents in N concurrently in one term, and expect 10
  counted records and a cluster count of 10.
- **What the previous holder still creates after a handover** (point 8): the creates it had in
  flight, one if it decides one Incident at a time, provided it sends none once its term has
  ended, which rests on the Lease's timings. Test: in kind with two replicas, pause the holder
  while it decides, let the other take the Lease and list the Remediations, resume the first, and
  count the creates it sends after that list; expect no more than it had in flight, one when it
  decides one Incident at a time.
- **That an OOM kill of a container with no memory limit produces a `SystemOOM` Event on the
  Node.** It matters only to whether `node` is the right `what` for `D003`. Test: in kind, cap a
  node's memory, run a container with no limit that exhausts it, and compare the Node's Events
  with the Pod's.
- **The fixed command for `node` on the Pods of `D003` and `D010` incidents:** kind ran it on a
  crash-looping Pod ("Seen in kind"), not on an OOM-killed or evicted one.
- **That the API server refuses a change to a bound Pod's `spec.nodeName` and an invalid node name
  on the supported k3s** as it does in the Kubernetes source of v1.34.0, read for this ADR, which
  validates the name as a DNS-1123 subdomain. Test: in kind at
  that version, patch `spec.nodeName` on a bound Pod and expect a refusal, and create a Pod with
  an invalid `nodeName` and expect 422.
- **That kausa's strict parse of a Remediation does not read `inspect.object.kind`,** which
  matters only if a change to the schema reaches that parse. Test: a kausa unit test, with its
  code, that a Remediation whose `inspect.object` is a Pod with its UID, for `D003`, is sent.
- **Whether a forged Event's fingerprint can equal a Pod incident's.** Test: a kausa unit test of
  its fingerprint across an Event incident and a Pod incident with crafted text.
- **Whether one Incident every 120 seconds exactly keeps kausa's bound on `remediation` messages
  full** (trust statement), since that bound is a rolling 60 minutes and its code is not
  written. Test: read kausa's code for the bound once it exists.
- **What a ResourceQuota on `count/remediations.kurita.fedeam.com` bounds** (trust statement):
  in kind it bounded kurita's creates in its namespace ("Seen in kind"); records created there by
  another principal, and that it does not bound the cap, were not tried. Test: in kind, set the
  quota in one namespace and create records there as another principal.
- **How often kurita lists while the list is over 2,000** (point 8), and so how long its
  ⌈(L − 2,000) / 500⌉ passes take: 60 seconds after a pass's deletes end, which the loop's tests
  check against scripted answers, not against an API server. Test: in kind, create 2,501
  Remediations, and once they are 6 hours old, count the passes and the time until kurita decides
  again; expect 2 passes.
- **Not found:** a research note of kurita's on the rules table, which the design brief named;
  the data 0007 found missing was taken from 0007 point 7 instead.
- **Nothing above is measured,** but what "Seen in kind" lists. The Event latency is computed
  from measured totals.

## Consequences

- **Undo proposals can come back** for `D001` to `D005` and `D014` once this is accepted and kausa
  carries the values, under 0006's rows as 0007 amended them; v0.1 still executes none.
- **kurita's permissions of v0.1 are complete** once this is accepted: the open row of 0006 point
  11 is filled, and the [Security policy](../../SECURITY.md) changes with the code that uses them.
- **Each project still works alone.** kurita without kausa's Incidents proposes nothing and says
  why; kausa with its defaults is unchanged; neither chart depends on the other.
- **A kurita-token holder gains one thing:** making kausa's webhook send one false "kurita
  proposed X" per incident, when kausa's reporting is on (0006 point 1), within kausa's bound on
  `remediation` messages. Those messages are best effort and last in kausa's queue (point 2): a
  `detected` or an `explained` message waits for one only when it is already being sent, at most
  10 + 30 + 10 = 50 seconds: an attempt of at most 10 seconds, kausa's 30-second wait before its
  one retry, and a retry of at most 10 seconds (kausa's ADR 0028).
- **A writer of Events in a namespace gains, besides the forged detection it had,** Incidents about
  objects of its choice there and, for the outcomes kurita gives without a live confirmation, a
  sent "kurita proposed needs-human" about them (trust statement); never an acting id, and
  nothing it chooses outside that namespace.
- **A writer of Events reaches other namespaces, towards silence** (trust statement): while it
  makes kausa create one Incident every 43.2 seconds, kausa creates no new Incident in any
  namespace and kurita proposes nothing for the incidents it does not get; one Incident that
  kurita answers without a live confirmation every 120 seconds, or a little more often, keeps
  kausa from sending any other `remediation` message at the default bound; and with one object
  of its namespace that really fails, it gets up to 10 counted `inspect` an hour there, 10 of
  kurita's cluster budget of 60, so the same in 6 namespaces gives genuine incidents of every
  namespace `needs-human{budget}` (point 8). kausa still writes its Events and posts its
  `detected` messages.
- **500 Remediations younger than 6 hours silence kurita** across the cluster, whoever made
  them, until the oldest passes 6 hours (point 8); kausa still notifies. For records kurita
  creates itself, from Incidents written or caused by others, one more every 43.2 seconds holds
  the cap for as long as they come; forged Remediations count only from each term's list.
  Retention never widens the budget. More than 2,000 Remediations silence kurita for 6 hours and
  a pass more per 500 records, or part of 500, past 2,000, and make its sweep delete records
  younger than `remediations.days`; past 20,000, until enough of the first 20,000 in the list's
  order are `remediations.days` old to bring the list back to 20,000, which young records at the
  head of that order put off for as long as they are kept; 500 names claimed first in one term
  silence it until the
  oldest of their Incidents is 6 hours old or the term ends (point 8). A create whose answer is
  not known, or is a refusal, spends for the term (point 8).
- **The budget's numbers are defaults:** 1 proposal per namespace and fingerprint in 6 hours, 10
  per namespace and 60 per cluster in an hour, and a record counted while it is younger than the
  window, all from 0006 point 9, to be measured after v0.1 runs. The windows stay keyed by
  namespace and fingerprint, so one failing object in N named in Events with new fingerprints
  gets up to 10 counted `inspect` an hour (trust statement).
- **`inspect{node}` names the Pod, never a Node** (point 2): the record keeps no node name, and the
  person who runs the command needs read on Nodes, so it is an operator's command.
- **`D003` gives `inspect{node}` whenever the row's acting candidates do not apply,** as the
  decision core has it: it looks for an OOM-killed container's memory limit only under an owner
  it may act on, a Deployment, so a Pod of a Job, a StatefulSet or a bare ReplicaSet, or with no
  controller, gets `inspect{node}` even when that container has a limit. The measured case
  `d003-06`, a Job's Pod with a limit, is labelled `raise-memory-limit`, which the core cannot
  give for a Job. Known, and not changed here (Alternatives considered).
- **`delete-evicted-pods` is proposed for no detection in v0.1** (point 5).
- **A kurita down for more than 6 hours** proposes nothing for the incidents it missed (point 3).
- **The records are lost with the chart's resource.** The execution ADR has to settle retention
  before G3 counts from them.
- **Reference pages, the chart and the code** (the Remediation resource, kurita's permissions, the
  command line) come with the implementation, not with this ADR.

Update 2026-12-07: accepted on 2026-12-07, together with kausa's ADR 0028. The text above is the
proposal's of 2026-11-24 with its corrections, and condition 1 as amended on 2026-12-07; the
Decision's "Proposed on 2026-11-24" and the Consequences' "once this is accepted" are from before.
The bars were measured on three Raspberry Pi 4 Model B (8 GB) with k3s and in kind: kausa's in its
research notes [The Incident resource on Raspberry
Pi](https://github.com/fedeam/kausa/blob/main/docs/research/2026-11-30-incident-resource-on-raspberry-pi.md)
and [The Incident resource in
kind](https://github.com/fedeam/kausa/blob/main/docs/research/2026-12-07-incident-resource-in-kind.md),
and kurita's in [Measurement of v0.1 in kind and on three Raspberry Pi
4](../research/2026-11-30-v0.1-measurement.md):

- **Bar 1,** in kausa's notes: its memory half did not hold as first written, in kind; as amended,
  it held on the probe's three rounds of kausa's process on macOS's host, whose dirty memory stayed
  at 4,288 to 4,384 KiB against v0.6.3's 4,320 to 4,384 KiB, and the Pis' Linux process was not
  split this way. Its `can-i` matrix, on the Pis, differs from v0.6.3's by 0027's rule only.
- **Bars 2 and 3,** in kausa's notes: accepted on kausa's unit tests, a full fact queue of 1.65 MiB
  against 2 MiB and a full table of 392,000 bytes against 0.5 MiB; not shown by RSS, on the Pis or
  in kind.
- **Bar 4:** kausa's half, in kausa's notes, held on the Pis, with its `get`s not counted, and in
  kind, with them counted; its drain, 190.0 s in kind, is recorded. kurita's half, in kurita's
  research: no relist, watch restart, leadership change or restart for 1,024 Incidents in a row,
  in kind (handled in 50.0 s) and on the Pis (51.9 s), and no relist, restart or leadership change
  on the Pis with kausa's 1,024 failing Deployments.
- **Bar 5,** in kausa's notes: held on the Pis, in three runs, and in kind, where the sweep deleted
  the 500 beyond the cap in 0.758 s.
- **Bar 6,** in kausa's notes: observational. The sizes served on the Pis, and an Incident's
  1,122 bytes stored on k3s v1.32.0, were under the estimates of 2.5 KB and 7 KB.
- **Bar 7,** in kausa's notes: held on k3s v1.32.0, the oldest the chart allows, and on kind's
  Kubernetes v1.36.4.
- **Bar 8,** in kurita's research: held in kind; after a forced relist with 500 claimed Incidents,
  the audit log has 0 creates on `remediations`.
- **Bar 9,** in kurita's research: held in kind, with the ages rewritten in etcd: at a cap of 500
  young records, no create and no delete; an Incident 7 hours old skipped without a create; and,
  once records were 7 hours old, the sweep deleted the oldest of them and one record was created.
- **Bar 10,** in kausa's notes (its bar 8) and in kurita's research, each in its own kind run:
  held; the count of 1,000 Incidents after a restart went back to 500 in one sweep, the hourly
  sweep of the process the first restart started. In kausa's run, that sweep deleted 500 within
  1.1 s of when it was due, a bound read from its log line, and restart 2's sweep found 500 and
  deleted none; in kurita's, the sweep deleted 500 1.177 s after it was due, and kurita created
  500 Remediations with no relist or watch restart.

Update 2026-12-15: the minimum Kubernetes is now 1.33 (the chart's `kubeVersion`, `>=1.33.0-0`):
kube 5 needs `k8s-openapi` 0.29, which has no feature older than `v1_33`, and Kubernetes 1.32 is
past its end of support upstream. Bar 7 above held on k3s v1.32.0, then the oldest the chart
allowed, and on kind's Kubernetes v1.36.4; it was not run again on 1.33. That both
CustomResourceDefinitions are accepted within the CEL cost budget on 1.33 is a hypothesis,
not measured.
