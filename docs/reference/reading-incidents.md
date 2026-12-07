# Reading incidents

How kurita reads one of kausa's Incidents, as of 2026-11-25: which fields it takes, the bound of
each and where the bound comes from, the rules across fields, the name rule, why an Incident is
ignored, and the names of the counters and the log. The design is [0008. Read kausa's incidents
from an immutable Incident that only kausa writes, and record every outcome in an immutable
Remediation that only kurita writes, whose create is the claim](../adr/0008-contract-with-kausa.md),
point 1, and the schema it copies is kausa's ADR 0028, point 2; both are `proposed`, not
accepted, and where this page and 0008 differ, 0008 holds.

The code is a library, `src/incidents/`, that `kurita run` calls through
[The Incident source](incident-source.md), the list and the watch that feed it: it parses one
Incident as a watch or a list delivers it, and decides which ignored Incidents are logged, but it
watches nothing, logs nothing and counts nothing; the loop counts and logs
([The loop](loop.md#metrics-per-event)). No release ships it before 0008 is accepted. The parse
was
checked against the text of kausa's ADR 0028 and kausa's code at commit `25e048d`; its bounds were
compared again with kausa's schema file and code at `62cfcce`, and it took the Incidents a kausa
of that commit wrote in kind ("Seen with kausa", below).

Cited lines are of `docs/adr/0008-contract-with-kausa.md` in this repository and of kausa's
`docs/adr/0028-incident-resource-and-remediation-report.md` at `25e048d`.

## What the parse gives

`incidents::parse` takes one Incident as a `serde_json::Value` and returns one of two:

- **`Parsed`**: the decision core's `Incident`; the `Names` the live reads look its objects up by
  (the object, the sample Pod, the object `regarding` names); the `Identity` the record needs (the
  Incident's name, UID, namespace, `firstSeen`, `creationTimestamp` and `object` as the record's
  target), whose `context(proposedAt)` gives the record's `RecordContext`; and `skipped`, the
  count of the fields of `spec` kurita does not know.
- **`Ignored`**: a `reason` from a closed list, and `at`, the namespace and the name, only when
  both are names (an RFC 1123 label and an RFC 1123 subdomain); nothing of the `spec`.

The parse keeps nothing of the JSON value but bounded, typed values. The core's `object.kind`
comes from `object`'s `apiVersion` and `kind` through `Target::object_kind`, the library's one
mapping, so the core and the record cannot disagree on it.

## The order of the checks

The first check that fails gives the reason; the later ones are not made.

1. The root is not an object: `version`, with no `at`.
2. `apiVersion` is not `kausa.fedeam.com/v1alpha1` or `kind` is not `Incident`: `version`.
3. `metadata`: `metadata`.
4. The fields of `spec`, in the order of the table below: `schema` or `vocabulary`.
5. The name rule: `name`.
6. The rules across fields: `rule`.

## The envelope and `metadata`

| Field | Bound | 0008 | 0028 |
|---|---|---|---|
| `apiVersion` | exactly `kausa.fedeam.com/v1alpha1` | :170 | :151-152 |
| `kind` | exactly `Incident` | :170 | :152 |
| `metadata.name` | RFC 1123 subdomain, at most 253; then the name rule | :172, :224-228 | :154-156 |
| `metadata.namespace` | RFC 1123 label, at most 63 | :234-235 | :154 |
| `metadata.uid` | 8-4-4-4-12 lowercase hexadecimal digits | :228-229 | (set by the API server) |
| `metadata.creationTimestamp` | exactly `YYYY-MM-DDTHH:MM:SSZ` | :229-230, :377-378 (point 3) | (set by the API server) |

Nothing else of `metadata` is read: no label and no annotation (0008:235-236), no owner, no
`generation`. The root's other keys, `status` among them, are not read and not counted.

## The `spec`

`Time` is exactly `YYYY-MM-DDTHH:MM:SSZ`, a real date from 1970, no leap second, no fraction and
no other offset (`remediation::Time`); `UID` is 8-4-4-4-12 lowercase hexadecimal digits; `Name` is
an RFC 1123 subdomain of at most 253 characters. A required field that is absent, `null`, of
another JSON type or out of its bound is `schema`; a string outside a closed list is `vocabulary`.

| Field | Required | Bound | 0008 | 0028 |
|---|---|---|---|---|
| `detection` | yes | `D001` to `D014` | :182 | :226 |
| `fingerprint` | yes | 16 lowercase hexadecimal digits | :182 | :227 |
| `firstSeen` | yes | `Time` | :182-184 | :228, :261 |
| `settledAt` | yes | `Time`, its form only | :182-184 | :229, :261 |
| `object.apiVersion` | yes | an optional DNS-1123 subdomain group and `/`, then a DNS-1035 label (its first character a letter); at most 253 in all, with no limit of its own for the group's labels or the version | :185 | :231 |
| `object.kind` | yes | `^[A-Z][A-Za-z0-9]*$`, at most 63 | :185 | :232 |
| `object.name` | yes | `Name` | :185 | :233, :262 |
| `object.uid` | no | `UID` | :185 | :234, :261-262 |
| `facts.reason` | no | one of the 32 values of [the fact reasons](#the-fact-reasons) | :186 | :236, :264 |
| `facts.exitCode` | no | a JSON integer that fits an `i32` | :187 | :237 |
| `facts.container` | no | RFC 1123 label, at most 63 | :187 | :238 |
| `facts.podsSeen` | yes | 0 to 100 | :187-189 | :239 |
| `facts.podsSeenIsMinimum` | yes | a boolean | :187-189 | :240 |
| `facts.podsNow` | yes | 0 to 1,000,000 | :187 | :241 |
| `sample.pod.name` | with `sample` | `Name` | :190 | :243 |
| `sample.pod.uid` | with `sample` | `UID` | :190 | :243 |
| `sample.controller.kind` | with `controller` | `ReplicaSet`, `Job`, `StatefulSet`, `DaemonSet`, `Other` | :190-192 | :245 |
| `sample.controller.uid` | with `controller` | `UID` | :192 | :246 |
| `sample.controller.revision` | no | 1 to 2^53 | :192, :206-207 | :247, :250-251 |
| `deployment.generation` | with `deployment` | 1 to 2^63 - 1 | :194 | :252 |
| `deployment.revision` | with `deployment` | 1 to 2^53 | :194-195 | :252, :290 |
| `regarding.kind` | with `regarding` | `Job`, `ReplicaSet`, `StatefulSet`, `DaemonSet`, `CronJob`, `PersistentVolumeClaim`, `HorizontalPodAutoscaler` | :196-198 | :254-255 |
| `regarding.name` | with `regarding` | `Name` | :198 | :256 |
| `regarding.uid` | no | `UID` | :198 | :257 |
| `missing` | yes | an array of at most 2 codes, each once: `owner-lookup-failed`, `revision-lookup-failed` | :199 | :258 |

`facts` is checked in full, but only `podsSeen` and `podsSeenIsMinimum` are kept, for the rules
below: the core does not use the others.

## The rules across fields

Each holds, or the Incident is ignored with `rule`.

| | Rule | 0008 | 0028 |
|---|---|---|---|
| R1 | `sample` is present exactly when `podsSeen` is above 0 | :190 | :242, :318-321 |
| R2 | `podsSeen` is 0 exactly for `D008` and `D011` to `D014` | :187-188 | :239, :306-310 |
| R3 | `podsSeenIsMinimum` is true exactly when `podsSeen` is 100 | :189 | :315-318 |
| R4 | `deployment` is present exactly for `D014` | :194 | :252, :357-358 |
| R5 | `sample.controller.revision` only with the kind `ReplicaSet` | :192 | :251 |
| R6 | `revision-lookup-failed` exactly when a `ReplicaSet` controller has no `revision` | :205-207 | :247-251, :355-356 |
| R7 | never both `sample` and `regarding` | (none) | :340-342 |
| R8 | `owner-lookup-failed` never for `D012`, `D013` and `D014` | :199-201 | :345-351 |
| R9 | for `D008` and `D011` with `owner-lookup-failed`, `regarding` names the same Job or ReplicaSet as `object`: the same kind, the same name, and both the same UID or both none | :201-202 | :348-351 |

R9 compares the kinds through `Target::object_kind`: `regarding.kind` `Job` with an `object` of
`batch/v1` `Job`, `ReplicaSet` with `apps/v1` `ReplicaSet`.

## The name rule

`metadata.name` must be exactly the text `kausa.<fingerprint>.<firstSeenUnix>` of the Incident's
own `spec.fingerprint` and `spec.firstSeen`, the seconds in decimal with no leading zero
(0008:224-228, 0028:154-156). Anything else is `name`. The record's name follows from it with
`kurita.` in place of `kausa.` (0008 point 2).

The seconds have at most 10 digits, the pattern of the record's `incident.name`
([The Remediation resource](remediation-resource.md)): a `firstSeen` above 9,999,999,999, that is
at or after 2286-11-20T17:46:40Z, has no name and is `name` (`MAX_NAME_SECONDS`).

A name with upper-case hexadecimal digits is not an RFC 1123 subdomain, so it fails `metadata`
first, with no `at`, and never reaches the name rule.

## Unknown fields

A key the parse does not know inside `spec` is skipped and counted in `Parsed::skipped`, so that
kausa can add fields within `v1alpha1` (0008:223-224, 0028:273). It is counted at every level of
`spec`: `spec`, `object`, `facts`, `sample`, `sample.pod`, `sample.controller`, `deployment` and
`regarding`. Keys at the root and in `metadata` are neither read nor counted. An ignored Incident
counts none. The loop adds each Incident's count to `kurita_incident_fields_skipped_total` when
the source hands it over, before the age and claim checks, so an Incident that decides nothing
counts its fields too.

## The reasons

`Ignored::reason` is one of six, in `Reason::ALL`; the label is the value of the counter's
`reason`.

| Reason | Label | When |
|---|---|---|
| `Version` | `version` | the root is not an object, or `apiVersion` or `kind` differ |
| `Metadata` | `metadata` | `name`, `namespace`, `uid` or `creationTimestamp` absent or out of its bound |
| `Schema` | `schema` | a field of `spec` absent, of another type or out of its bound |
| `Vocabulary` | `vocabulary` | a string of `spec` outside its closed list |
| `Name` | `name` | the name rule fails |
| `Rule` | `rule` | a rule across fields fails |

## Metrics and the log

The names 0008 proposes, fixed here with the code (`src/incidents/mod.rs`):

| Name | What | 0008 |
|---|---|---|
| `kurita_incidents_ignored_total` | counter, label `reason` | :222 |
| `kurita_incident_fields_skipped_total` | counter of the unknown fields of `spec` | :223-224 |
| `kurita_incident_source_ready` | gauge, 0 while the Incident resource is not installed | :653-654 |
| `kausa's Incident resource is not installed: install kausa with incidents.enabled=true` | the log line while it is not installed | :652-653 |

**Two more values of `reason`, which the loop supplies.** 0008 counts two skips in point
1's counter with their own reason: an Incident 6 hours old or more (point 3, :377-380) and one met
while the count of Remediations is at the cap (point 8, :579-581). They come from the ledger's
`Skip::TooOld` and `Skip::AtCap` in `src/remediation/ledger.rs`, not from the parse, so they are
not in `Ignored`: they are the constants `TOO_OLD_LABEL` (`too-old`) and `AT_CAP_LABEL`
(`at-cap`), and a test checks that they differ from every label above. The loop counts them, from
the ledger's `Skip`. The four names in the table are the registry's and the log's ([Metrics and
logs](metrics-and-logs.md)).

## The log rate

Of an ignored Incident kurita logs the namespace, the name and the reason, at most once a minute
per reason, and counts the others of that minute without logging them (0008:230-233). `LogRate`
decides it, with the clock as a parameter: `admit(reason, now)` gives `Log { unlogged }`, with how
many of that reason were not logged since its last line, or `Count`. A reason logs when it has no
line yet, when 60 seconds (`LOG_INTERVAL`) have passed since its last line, or when the clock went
back before it. The six reasons are independent. Within one reason, the line of a minute names the
first Incident ignored in it, and the counter counts every one, logged or not.

## The fact reasons

`facts.reason` is one of the 32 values kausa's fact statement admits, the union of `fn reasons` in
kausa's `src/fact.rs`, lines 28-68, at commit `25e048d` (0028:236, :264), in
`incidents::FACT_REASONS`: `CrashLoopBackOff`, `Error`, `ErrImagePull`, `ImagePullBackOff`,
`InvalidImageName`, `ErrImageNeverPull`, `OOMKilled`, `CreateContainerConfigError`,
`CreateContainerError`, `RunContainerError`, `Unschedulable`, `SchedulerError`, `Unhealthy`,
`FailedMount`, `FailedAttachVolume`, `BackoffLimitExceeded`, `DeadlineExceeded`,
`PodFailurePolicy`, `MaxFailedIndexesExceeded`, `FailedIndexes`, `Evicted`,
`FailedCreatePodSandBox`, `FailedCreate`, `ProvisioningFailed`, `FailedGetResourceMetric`,
`FailedGetContainerResourceMetric`, `FailedGetPodsMetric`, `FailedGetObjectMetric`,
`FailedGetExternalMetric`, `FailedComputeMetricsReplicas`, `FailedGetScale`,
`ProgressDeadlineExceeded`. The parse does not check that the reason belongs to the detection's
own list.

## Readings taken

Where 0008 and 0028 leave a choice, the parse takes one:

- `null` is not an absent field: an optional field set to `null` is `schema`.
- In `missing`, more than 2 entries, or a code twice, is `schema` (the schema's `maxItems` and
  `listType: set`), whatever the codes; an unknown code is `vocabulary`.
- `facts.exitCode` must be a JSON integer: `1.0` is `schema`.
- `deployment` is present exactly for `D014`, a rule (R4), not only "for `D014` only".
- `deployment.revision` is 1 to 2^53, like the sample's revision, where 0028:252 writes `int64 >=
  1`; `deployment.generation` is 1 to 2^63 - 1, an `int64`.
- `revision-lookup-failed` without a `ReplicaSet` controller is `rule` (R6).
- Times are read only in the exact form `YYYY-MM-DDTHH:MM:SSZ`: any other RFC 3339 form is
  `schema`. `settledAt` is checked for its form only; a `settledAt` before `firstSeen` is not
  refused.
- A `firstSeen` at or after 2286-11-20T17:46:40Z is `name`, not `schema`: it is a valid time with
  no valid name.
- A UID with upper-case hexadecimal digits is `schema` in `spec` and `metadata` in `metadata`.
- `Ignored::at` is set for every reason but a root that is not an object, as soon as `namespace`
  and `name` are names, even when `apiVersion` differs.

## Seen with kausa

On 2026-11-30, kausa at commit `62cfccee1f5dfbdde794290b434ed12afb7d7471` (image
`sha256:2ccd4ee252c811be6ee97c5ef66ebcaea75fbed2028605b8d5d6c32abc040ec8`), installed from its
chart in kind with `incidents.enabled=true` ([Run the end-to-end tests in
kind](../how-to/run-the-kind-tests.md#with-kausa)), in both of kurita's scopes:

- **kausa's Incidents.** kurita took kausa's `D001` Incident of a crash-looping Deployment,
  and wrote a Remediation naming it and its UID; kurita's count of ignored Incidents was not
  read. The Incident schema kausa's chart
  installs equals `tests/e2e/incident-crd.yaml`, kurita's copy.
- **What followed kausa's implementation.** At `62cfcce` kausa's schema file,
  `charts/kausa/files/incident-schema.json`, holds R4 as `has(self.deployment) == (self.detection
  == 'D014')` (`:34`); `deployment.revision` 1 to 9,007,199,254,740,992, that is 2^53 (`:299-302`),
  and `deployment.generation` an `int64` from 1 (`:291-295`); the lower-case UID pattern
  (`:123`, `:236`, `:269`, `:336`); R7 (`:42`); R8 as "`owner-lookup-failed` only with a
  `sample` or for `D008` and `D011`" (`:46`), the same as kurita's given R1 and R2; and R9, the
  kinds `Job` of `batch/v1` and `ReplicaSet` of `apps/v1` included (`:50`). Each bound and rule
  of this page agrees; none differs.
- **kausa's `apiVersion` pattern.** At `62cfcce`, `object.apiVersion`'s pattern is the text of
  kurita's, with a maximum of 253 characters (`:105-106`): the version begins with a letter.
- **The fact reasons.** kausa's list at `62cfcce` (`src/fact.rs:28-68`) has the 32 reasons of
  `FACT_REASONS`, in the same order; `the_fact_reasons_copied_from_kausa` pins them.

## Not verified

- **Against every detection.** kausa's Incidents were seen for `D001` only; the other detections,
  the rules R2 to R9 and a `deployment` were not written by kausa in a test cluster.
- **A reason kausa adds after `62cfcce`** is `vocabulary` here until `FACT_REASONS` is updated;
  the test that pins it fails only when kurita's copy changes.
- **How the API server writes integers.** The parse reads JSON integers only; that the API server
  writes `podsSeen`, `exitCode` and the revisions as integers, never as `1.0`, was not checked.
