# Run the end-to-end tests in kind

Build kurita's image from your checkout, install its chart in a kind cluster the script creates,
with kausa's Incident resource and hand-made Incidents, check what kurita reads, decides and
writes, and delete the cluster. One run per chart `rbac.scope`. To run kurita next to kausa
itself, with kausa's chart and image, see [With kausa](#with-kausa).

Status as of 2026-11-28: the tests are run by hand, on a workstation or with the `e2e` workflow
(`.github/workflows/e2e.yml`), which is started by hand only and gates nothing. Both scopes
passed on kind v0.33.0 with the node image `kindest/node:v1.36.4`, on linux/arm64 (Docker
Desktop on an arm64 Mac). The k3s versions kurita supports are not tested here.

## Before you start

- **Docker**, running, with a few GiB of free disk for the image build, the node image and the
  cluster (not measured). Docker is used for four things only: to build `kurita:e2e`, to pull
  and tag the helper image, by kind, and `docker exec` on the kind node, to read the API
  server's audit log and, for the memory check, `crictl` and the node's `/proc`. The script
  removes no image, container or volume.
- **kind** v0.33.0, **helm** 3.16.1 (the `Dockerfile`'s `HELM_VERSION`), **kubectl**, **jq**,
  **curl** and **python3**.
- No kind cluster with the name of the scope you run, `kurita-e2e-cluster` or
  `kurita-e2e-namespaced`: the script checks that name only, before it builds the image and again
  before it creates the cluster, and refuses to start rather than touch it. If `kind get
  clusters` itself fails, the script stops too.
- Network access the first time: the node image (pinned by digest in `tests/e2e/lib.sh`, the
  one kind v0.33.0 lists), `python:3.12-alpine` (pinned by digest) and the crates the image
  build downloads.

## Steps

1. From the top of the checkout, run one scope, then the other:

   ```sh
   KURITA_E2E_SCOPE=cluster tests/e2e/run.sh
   KURITA_E2E_SCOPE=namespaced tests/e2e/run.sh
   ```

   `KURITA_E2E_SCOPE` defaults to `cluster`. `KIND_NODE_IMAGE` overrides the node image, for a
   try on another Kubernetes version; the results on this page are for the pinned one.

2. Read the summary at the end, under `What the checks saw`: one line per check, with the status
   codes, the shape of each body (its kind, keys, `reason`, `code` and the reasons of its
   causes), counts and times. It never prints a body's free text, a token or a kubeconfig.

## What a run creates and removes

- **Images:** `kurita:e2e`, built from the checkout (`docker build --target runtime`), and
  `kurita-e2e/python:pinned`, a tag of the pinned Python image, used by the slow metrics client
  and an indexed Job. Both stay, so the next run reuses their layers; remove them by hand with
  `docker image rm` if you want.
- **The cluster:** `kurita-e2e-<scope>`, one control-plane node, with the API server's audit
  log on (`tests/e2e/audit-policy.yaml`: the requests of the service accounts of
  `kurita-e2e-system`, kurita's, with the bodies of its writes). Its context `kind-kurita-e2e-
  <scope>` is passed to every `kubectl` and `helm` command, never the current one, and the
  script checks that it names a kind cluster before it installs anything. The context lives in
  a kubeconfig of the run's own, in its temporary directory (`KUBECONFIG` is set for the run):
  your kubeconfig and its current context are not touched.
- **In the cluster:** the namespaces `kurita-e2e-*`, the chart's release `kurita` in
  `kurita-e2e-system`, kausa's Incident CustomResourceDefinition (`tests/e2e/incident-crd.yaml`,
  a copy of kausa's that is never edited), crash-looping Deployments, Pods and Jobs, Incidents,
  Remediations and Events, two more releases of the chart under other names, and a short-lived
  token of kurita's service account for the requests the checks send with `curl`, kept in a file
  of a temporary directory with mode `0600`.
- **Removed at the end:** the temporary directory, whatever ends the run, a missing tool or a
  failed image build included; and the cluster, once its create has succeeded, whether the run
  passed or failed, interrupted by `Ctrl-C` included. A cluster that existed before the run is
  never deleted, and neither is one whose create failed (kind removes its own on a failed
  create).

On an arm64 Mac the checks took 3.5 to 4.5 minutes after the install (211 to 252 s over four
runs, two of each scope), most of it waiting for Pods to crash-loop, for the Lease's timings and for
the binary search of the largest Remediation. The whole runs took 13 and 21 minutes: the rest
went to building the image, creating the cluster and loading the images, which depend on the
build cache and the network.

## What is checked

`tests/e2e/run.sh` runs these in order, each a function that fails with what it expected:

1. **Not installed:** the chart installed before the Incident resource exists: `/readyz` answers
   `200 ready`, `kurita_incident_source_ready` is `0`, kurita logs that the resource is not
   installed, and sends no write but its Lease renewals.
2. **The source:** the Incident resource applied after kurita: the gauge goes to `1` and kurita
   logs `incident source ready`.
3. **RBAC:** with `kubectl auth can-i`, whose every answer must be `yes` or `no` (an error, an
   empty answer or a resource the server does not have fails the check): every rule of the chart
   allowed as kurita's service account, in a watched namespace, and across all namespaces in the
   cluster scope only; every row of the never list refused
   (Secrets, ConfigMaps, logs, exec, eviction, scale, Event reads and updates, writes of what
   kurita reads, Incident writes and status, Remediation reads beyond `list`, updates and status,
   `* *`, `escalate`, `bind`, `impersonate`, Nodes, Namespaces); the Lease `get` and `patch` on
   the one Lease only; no binding names the service account but the chart's.
4. **The reader ClusterRole:** one rule, `get`, `list` and `watch` on `remediations`; `view`,
   `edit` and `admin`, bound in a namespace, can read Remediations and cannot write them or their
   status; `view` bound in a namespace cannot `get` Nodes.
5. **The scenario:** a crash-looping Deployment and a hand-made `D001` Incident give exactly one
   Remediation, `inspect` `previous-logs` of the sample Pod, and one `Proposed` Event whose
   command is the reference's, shown by `kubectl describe` and `kubectl get events`; a second
   create of the Event with kurita's token gets `409`; the same Incident again gives nothing.
6. **GitOps:** a Deployment with an Argo CD tracking annotation gives `managedBy: argocd` in the
   record, and still a proposal and its Event.
7. **A forged Event:** a `Detected` Event with no Incident, about a Deployment `web` that does
   crash-loop, gives no record, no Event and no request in its namespace; the audit log holds
   kurita's lists of Incidents and no `get`, `list` or `watch` of Events by its service account,
   in any namespace.
8. **Hostile strings** in the Incident's labels and annotations, the Pod's labels and annotations
   and its container's name: none reaches kurita's log, a Remediation or an Event, and every log
   line is one JSON object.
9. **A ResourceQuota** on `count/remediations.kurita.fedeam.com`: the create past the quota is
   refused, with kurita's token and to kurita itself; kurita's log line says `result: unknown`
   and its `unknown` count rises by one; the answer and the counters are recorded.
10. **The answers of the writes,** with kurita's token and its URL forms: a create, a double
    create, every CEL rule broken, the immutable `spec`, a pattern, an unknown field with and
    without strict validation, deletes with a stale `resourceVersion`, another UID, carried out,
    and on a record with a finalizer, the list's leading empty pair with `continue`, and the
    delete's trailing `?` as the audit log records it.
11. **The seven `inspect` commands,** each run through `sh` on an object of its kind; both
    previous-logs commands with `--ignore-errors` on a Pod with an init container and a
    crash-looping one, and on a Job whose Pod's init container failed; which Pod
    `kubectl logs job/` picks; `node` as cluster-admin, as `view` and after the Pod is replaced.
12. **The metrics endpoint** against a client on Linux that never reads.
13. **Memory:** each kurita container's working set, from `crictl stats` on the node, and its
    process's resident memory and peak, from the node's `/proc`.
14. **The Lease:** two replicas, one leader; `helm upgrade` with no change keeps
    `holderIdentity`; the leader's Pod deleted, the other takes over within 40 s; the Lease
    deleted and installed again, the renewal of the holder before the delete gets `409`, told by
    its Pod's address in the audit log.
15. **The largest Remediation** the API server accepts, and whether a page of five passes 8 MiB.
16. **kurita's requests:** from the audit log, each request's verb, resource, query keys and
    status, counted, and how long each completed watch of Incidents lasted.
17. **Release names:** one that starts with a digit and one with a dot.

## Seen on 2026-11-28

Both scopes passed, with the same answers. What each page settled is in its "Seen in kind"
section: [Remediation resource](../reference/remediation-resource.md#seen-in-kind), [Live
reads](../reference/live-reads.md#seen-in-kind), [Incident
source](../reference/incident-source.md#seen-in-kind), [Leader
election](../reference/leader-election.md#seen-in-kind), [The
loop](../reference/loop.md#seen-in-kind), [The `Proposed`
Event](../reference/proposed-event.md#seen-in-kind) and
[0008](../adr/0008-contract-with-kausa.md#seen-in-kind); the chart's in [Helm
chart](../reference/helm-chart.md#checks). In short:

- **Writes:** a create `201`; a taken name `409` `AlreadyExists`; a stale `resourceVersion` or
  another UID on a delete `409` `Conflict`; a delete `200` with a Status, or with the
  Remediation when a finalizer keeps it; every CEL rule and pattern `422` `Invalid` with one
  `FieldValueInvalid` cause; an unknown field `400` `BadRequest` with strict validation, pruned
  without; past a ResourceQuota `403` `Forbidden`, counted by kurita as `unknown`, with no Event.
- **The scenario:** one Remediation and one `Proposed` Event; the Event's second create `409`
  `AlreadyExists`; the same Incident again, nothing; a GitOps marker gives `managedBy: argocd`;
  a forged `Detected` Event and hostile strings reach nothing.
- **The `inspect` commands:** all exit `0` but two cases: on a crash-looping Pod,
  `previous-logs` printed no crash log (the node had removed that container) and exited `0`;
  `node` as `view` and after the Pod is replaced exits `1`. `kubectl logs job/…` picked the
  running Pod, not the failed one.
- **The Lease:** one leader of two; a deleted leader's Pod replaced in 1 to 2 s; the Lease
  installed again, the holder's renewal `409`.
- **Sizes:** the largest Remediation 1,570,444 bytes in a `get`, a page of five 7,852,351 bytes;
  kurita's memory at rest, a working set under 1 MiB and a resident set under 4 MiB.
- **Release names:** `1e2e` installed; `e2e.kurita` refused at its Service's name.
- **The metrics endpoint:** a client that never reads did not make kurita's write block.

## With kausa

`tests/e2e/with-kausa.sh` runs kurita next to kausa, which detects the failure and writes the
Incident itself, instead of the hand-made Incidents above. It sources `tests/e2e/lib.sh` and
installs kurita as `run.sh` does.

1. Have a checkout of kausa and kausa's image of that commit in the local Docker daemon. The
   script loads the image into kind; it never pulls, pushes or builds kausa.
2. From the top of kurita's checkout, run one scope, then the other:

   ```sh
   KAUSA_SRC=<kausa checkout> KAUSA_IMAGE=<repository>:<tag> \
     KURITA_E2E_SCOPE=cluster tests/e2e/with-kausa.sh
   KAUSA_SRC=<kausa checkout> KAUSA_IMAGE=<repository>:<tag> \
     KURITA_E2E_SCOPE=namespaced tests/e2e/with-kausa.sh
   ```

What it installs, in a kind cluster `kurita-e2e-kausa-<scope>` it creates and deletes:

- **kausa's receiver,** `tests/e2e/fake_endpoint.py` of the kausa checkout, used as it is, by path:
  a ConfigMap of the file and a Deployment of the pinned Python image in `kurita-e2e-kausa`. It
  only records: it answers the first notification `503`, every later one `200`, and appends each
  to a file the checks read. kausa's webhook URL goes from a file into the Secret
  `kausa-notify`, never to the output.
- **kausa,** from `charts/kausa` of the checkout, release `kausa` in `kurita-e2e-kausa`, in the
  run's `rbac.scope` (namespaced over the namespaces kurita watches), with
  `incidents.enabled`, `incidents.reportRemediations`, `incidents.reportEnd` (kausa's ADR 0029:
  the `closed` and `outcome` messages; the outcome window stays at its default, 60 minutes), json
  notifications to the receiver and `settleSeconds=10`. The Incident resource comes from kausa's
  chart: `tests/e2e/incident-crd.yaml` is not applied. `bar10` installs kausa without
  `incidents.reportEnd`.
- **kurita,** as in `run.sh`, with one replica.
- **The Deployment `pull`,** in `kurita-e2e-ends`, right after kausa's install: one Pod whose
  image no node holds, under `imagePullPolicy: Never`, so its container waits in
  `ErrImageNeverPull` (kausa's `D002`). The image's host is under `.example`, so nothing is ever
  pulled. It is replaced with no surge, so a change of its template leaves no old Pod.

What it checks, in order:

1. **The schema:** the Incident resource's versions and schemas, as the API server holds them,
   equal `tests/e2e/incident-crd.yaml`'s; a difference fails the run with the paths that differ.
2. **The source:** before kurita, kausa's `kausa_remediation_source_ready` is `0` and it logs
   `remediation source missing`; after kurita's install, the gauge goes to `1`.
3. **Who writes what,** with `kubectl auth can-i` in the workload's namespace, in kurita's, in
   kausa's and across all: kurita's service account cannot create, update, patch, delete or
   delete a collection of `incidents`, nor update or patch their status; kausa's cannot do the
   same on `remediations`; neither can get, list or watch Secrets or ConfigMaps. kurita listing
   Incidents and kausa creating Incidents and listing Remediations must be `yes`.
4. **The reader roles:** `kausa-incident-reader` holds one rule, `get`, `list` and `watch` on
   `incidents`, and aggregates to `view` only; `view`, `edit` and `admin` hold exactly that rule
   about `kausa.fedeam.com`, and bound in a namespace can read Incidents and cannot write them or
   their status.
5. **The scenario:** a crash-looping Deployment, nothing made by hand. Timed from its create:
   kausa's `D001` Incident; kurita's Remediation naming it, its UID, its detection and its
   fingerprint, with the Incident's object as its target; kurita's `Proposed` Event; kausa's
   `remediation` message at the receiver, whose keys are the documented ones only, whose action
   and time are the record's, and whose result is `proposed`.
6. **The same failure again:** the Pod replaced and crash-looping again within kausa's window:
   no second Incident, Remediation, Event, `remediation` or `detected` message.
7. **The outcome:** kausa's `D002` Incident about `pull`; kurita's Remediation naming it,
   `set-image-pull-policy`, the row's proposal when the Deployment has a single revision; kausa's
   `remediation` message. Then the script makes the change by hand, as an operator acting on the
   proposal would, since kurita executes nothing: the container's policy set to `IfNotPresent`.
   kausa's `outcome` message must come within 120 s of it, with the keys of 0029 point 4 only, the
   record's action and time, `result_of_record` `proposed`, the condition `pull-policy-not-never`,
   a window of the chart's 60 minutes, and a result among the five; it must be `observed`, at or
   after the change. kausa ends the check at the first tick its condition holds, so no 20-minute
   wait is needed. Then the failure is fixed: the image set to one the node holds, and rolled out.
8. **A Remediation by hand,** during the 330 s before the closing: the scenario's own service
   account, bound to `edit` in the workload's namespace, cannot create a Remediation. Given
   `create` on `remediations` there too, with kurita stopped, it writes a `needs-human` record
   naming kausa's next Incident, and one naming an Incident kausa never created; then kurita
   starts again. The check records what kausa sent and counted and what kurita did with the claim
   taken first, and decides nothing about it (0008's trust statement).
9. **The closing:** kausa's `closed` message about `pull`, waited for until 1200 s after the fix on
   the host's clock (the closings seen on a loaded host came up to 1,113 s after), with
   the keys of 0029 point 4 only, `stopped-observing` on the `state` basis, `closed.at` more than
   330 s after `closed.last_seen`, the last signal at most 6 s before the fix, `pods_now` `1`, and
   `remediation` `recorded` `yes` with the record's action and time. 0029's "at most 335 s"
   assumes ticks 5 s apart, and a late tick moves the closing as late, so the gap is printed and
   not bounded above. kausa's counters of ends and of end messages are printed too.

kausa's times in 7 and 9 are compared with the API server's own record of each change by hand,
the time of its field manager's entry in the Deployment's `managedFields`, never with the host's
clock: on a loaded host the clock of Docker's VM, which kind's nodes share, drifted from the
host's by up to 1,036 s and then stepped back. The host's lead over the cluster's clock is taken
at the policy's change, at the fix and at the closing; if it moves by more than 15 s, kausa's
times are not comparable and the run fails by name (see [If something
fails](#if-something-fails)).

`tests/e2e/with-kausa.sh bar10 [--jobs N] [--interval S]` is 0008's bar 10 (kausa's ADR 0028's
bar 8), cluster scope only, in a cluster `kurita-e2e-kausa-bar10`: Jobs that fail at once with
`DeadlineExceeded` (`D008`; their Pods ask for a node label no node has, so nothing is pulled),
one every `S` seconds, `N` of them (520 and 6 by default), then until each is an incident and
600 s more; kausa restarted; the same again; kausa restarted again. It checks the Incidents held
(at most 500), the refusals counted as `table-full`, a `Detected` Event and a posted `detected`
message for each incident, with `notifications.maxPerHour=3600`, and the one sweep that brings
the second phase's 1,000 back to 500, deleting 500 within 30 s of the instant it was due.

kausa sweeps the Incidents at its start and then once an hour has passed since its last sweep
began, so the mode reads each phase's count as soon as each Job is an incident, before the
10-minute wait: 60 s plus `N` times `S` must stay under 3,600 s, which the script checks before
it starts (3,180 s with the defaults). The sweep that brings 1,000 back to 500 is the first one
that deletes after that read, from kausa's log: the hourly sweep of the process started at the
first restart when the 10-minute wait reaches its hour, as it does with the defaults, or else the
next process's sweep at its start. A restart that would come within 90 s of an hourly sweep
waits until that sweep has ended. The sweep's seconds are counted from the instant it was due,
kausa's `started` line plus whole hours, so they also count the wait for kausa's next loop pass
(at most its 5 s tick). With the defaults it takes about 2 hours 10 minutes.

### Seen on 2026-11-30 with kausa

kausa at commit `62cfccee1f5dfbdde794290b434ed12afb7d7471`, image
`sha256:2ccd4ee252c811be6ee97c5ef66ebcaea75fbed2028605b8d5d6c32abc040ec8`; kind v0.33.0, node
image `kindest/node:v1.36.4`, on an arm64 Mac. Both scopes passed, the cluster scope twice, the
checks taking 189 to 203 s after the cluster. The times are kind's:

- **The schema** of kausa's chart equals `tests/e2e/incident-crd.yaml`'s.
- **The scenario:** kausa's Incident 17 to 21 s after the Deployment's create; kurita's
  Remediation, `inspect` `previous-logs`, within 1 s of it; its `Proposed` Event within 1 s more;
  kausa's `remediation` message 48 to 53 s after the create, behind the `detected` message that
  the receiver answered `503` and kausa sent again 30 s later.
- **Again:** nothing more from either.
- **Who writes what:** 104 rows `no` in each scope; the reader roles as above.
- **By hand:** with `edit` alone, the create is `403` `Forbidden`. As a writer of Remediations,
  kausa sent one `remediation` message for the record by hand within 2 s, `needs-human`,
  `proposed`, about the Deployment `api`, as for kurita's own; the record naming an Incident kausa
  never created was counted as ignored, `incident-unknown`, and sent nothing. kurita, started
  again, skipped the Incident as `claimed`, sent no create for it and wrote no Event.

### Seen on 2026-12-14 with kausa v0.7.0

kausa's release v0.7.0, tag `v0.7.0` at commit `fef1e3a52f7dca3b191ba1406cf5fca2451c86eb`, its
image loaded into kind; kind node image `kindest/node:v1.36.4`, on an arm64 Mac shared with other
heavy work, its load average between 11 and 31. Both scopes passed at `cc78839`'s script: the
cluster scope in 788 s, its checks 758 s after the cluster, and the namespaced scope in 3,000 s,
its checks 2,907 s after the cluster: with the load near 15, 13 minutes of checks; near 30, 48.
At least 330 s of them is the closing's wait after the fix, which the checks of the record by
hand overlap. The times are kind's:

- **The schema** of kausa's chart equals `tests/e2e/incident-crd.yaml`'s.
- **The scenario:** kausa's Incident 20 s after the Deployment's create in the cluster scope and
  631 s in the namespaced one; kurita's Remediation, `inspect` `previous-logs`, and its `Proposed`
  Event within 1 s of it.
- **The outcome:** kausa's `D002` Incident 13 to 19 s after `pull`'s create, kurita's
  `set-image-pull-policy` within 1 s; kausa's `outcome` message 2 s after the policy's change, the
  record's action, `pull-policy-not-never`, a window of 60 minutes, `observed`, ended 1 s after the
  change.
- **The closing:** `stopped-observing` on the `state` basis, `pods_now` `1`, `recorded` `yes`
  with the record's action and time, the last signal 1 s before the fix; `closed.at` 618 s after
  it in the cluster scope and 1,113 s in the namespaced one, past 0029's 335 s for ticks on time,
  with no step of the cluster's clock seen. An earlier run of the cluster scope closed after
  333 s, and one after 347 s.
- **By hand:** as on 2026-11-30, except that kurita, started again, took the lease after 471 s in
  the cluster scope.

## If something fails

- **`a kind cluster named kurita-e2e-<scope> exists`** → a run was killed before its cleanup,
  or the name is someone else's → check what it is, delete it with `kind delete cluster --name
  kurita-e2e-<scope>` if it is a leftover of these tests, and run again.
- **`kind get clusters failed`** → kind cannot reach Docker or is broken → fix kind, then run
  again; the script stops before it builds or creates anything.
- **`FAIL: ...`** → the line names what was expected. Before the cluster goes, the script prints
  the last 100 lines of kurita's log and the Remediations; a crash-loop that did not happen
  prints the namespace's Pods and Events.
- **The image build fails** → see [Set up a development environment and run the
  checks](develop.md#if-something-fails).
- **`FAIL: the schema of incidents.kausa.fedeam.com from kausa's chart differs`** → kausa's
  checkout carries another Incident schema than `tests/e2e/incident-crd.yaml` → compare the
  paths printed above the line with kurita's bounds in [Reading
  incidents](../reference/reading-incidents.md) before changing either.
- **`FAIL: the cluster's clock stepped N s against the host's`** → Docker's VM stepped its clock
  during the checks with kausa, which happens on a host under heavy load → run again when the
  host is less loaded; nothing in kurita or kausa is at fault.
- **`kind create cluster` fails on the audit flags** → the node image's kubeadm does not take the
  `extraArgs` list form of `v1beta4` → use the pinned node image.
