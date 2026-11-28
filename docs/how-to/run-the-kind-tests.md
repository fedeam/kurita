# Run the end-to-end tests in kind

Build kurita's image from your checkout, install its chart in a kind cluster the script creates,
with kausa's Incident resource and hand-made Incidents, check what kurita reads, decides and
writes, and delete the cluster. One run per chart `rbac.scope`.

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
- **`kind create cluster` fails on the audit flags** → the node image's kubeadm does not take the
  `extraArgs` list form of `v1beta4` → use the pinned node image.
