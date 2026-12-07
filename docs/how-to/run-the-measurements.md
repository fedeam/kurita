# Run the measurements

Measure kurita in a cluster for the bars of [0008](../adr/0008-contract-with-kausa.md)'s
"Conditions of acceptance" that are kurita's (4, 6, 7, 8 and 9) and for the items its "Not
verified" and the reference pages leave open: build kurita's image from your checkout, install its
chart, create hand-made Incidents and Remediations, and read kurita's metrics, its log, the API
server's audit log and its memory. Two scripts, one measurement a run, each with its own output
directory. The results of 2026-11-30 are in [Measurement of v0.1 in
kind](../research/2026-11-30-v0.1-measurement.md).

Status as of 2026-11-30: every mode measured in kind (kind v0.33.0, node image
`kindest/node:v1.36.4`, Docker Desktop on an arm64 Mac), kind's numbers, not k3s's:
`measure-crd.sh` and the modes `bar4` (kurita's side only), `replicasets-5000`, `latency` and
`handover` at commit `1584c2a`; `bar8`, `bar9`, `records-2501` and `big-metadata` at `1c20550`,
after fixes to the scripts; `big-metadata` again at `f8521f9`, whose read-back of the deep
Incident keeps `managedFields` (`1839904`). On the same day bars 4, 6 and 7 ran on three
Raspberry Pi 4 with k3s, and bar 7 on k3s v1.32, at `8c37571` (the research note's "On three
Raspberry Pi 4"); `latency` and `replicasets-5000` have not run there, and their commands are in
its "Not measured".

## Before you start

- **kubectl**, **helm** 3.16.1 (the `Dockerfile`'s `HELM_VERSION`), **jq** and **python3**.
- **For kind:** **Docker**, running, and **kind** v0.33.0. Docker is used to build kurita's image
  (`kurita-bench/kurita:bench`, `docker build --target runtime`), by kind, and with `docker exec`
  on the kind node: to read the API server's audit log, the process's `/proc/<pid>/status`
  through `crictl`, to age objects in etcd with the node's own `etcdctl`, and to reset kurita's
  watch of Incidents for a forced relist. The scripts remove no image, container or volume; the
  image stays for the next run.
- **For kind:** no kind cluster with the name you give: the scripts check it before they build
  and again before they create it, and refuse to start rather than touch it.
- **Not kind:** a context in your kubeconfig whose cluster has no `remediations.kurita.fedeam.com`
  resource, and kurita's image pushed where the cluster can pull it. The kubeconfig is read,
  never written.
- Network access the first time: the node image (pinned by digest in `tests/e2e/lib.sh`) and the
  crates the image build downloads. `measure-crd.sh` downloads nothing.

## Steps

1. Choose the context. `KURITA_BENCH_CONTEXT` names it and has no default:

   - `kind-kurita-bench-<name>`: the script creates the kind cluster `kurita-bench-<name>`, uses
     it through that context only, in a kubeconfig of the run's own, and deletes it at the end,
     whether the run passed or failed, `Ctrl-C` included. Your kubeconfig and current context are
     not touched.
   - Any other context, with `--not-kind`: the script installs kurita and its objects in its own
     namespaces, `kurita-bench-*`, and removes what it created at the end: the release, the
     namespaces, the Incident resource if it installed it, and the Remediation resource. A kind
     context of another name is refused.

2. From the top of the checkout, run one measurement at a time. A fresh kind cluster for each:

   ```sh
   KURITA_BENCH_CONTEXT=kind-kurita-bench-crd tests/bench/measure-crd.sh
   KURITA_BENCH_CONTEXT=kind-kurita-bench-bar4 tests/bench/measure.sh bar4
   KURITA_BENCH_CONTEXT=kind-kurita-bench-bar8 tests/bench/measure.sh bar8
   KURITA_BENCH_CONTEXT=kind-kurita-bench-bar9 tests/bench/measure.sh bar9
   KURITA_BENCH_CONTEXT=kind-kurita-bench-rec tests/bench/measure.sh records-2501
   KURITA_BENCH_CONTEXT=kind-kurita-bench-rs tests/bench/measure.sh replicasets-5000
   KURITA_BENCH_CONTEXT=kind-kurita-bench-lat tests/bench/measure.sh latency
   KURITA_BENCH_CONTEXT=kind-kurita-bench-big tests/bench/measure.sh big-metadata
   KURITA_BENCH_CONTEXT=kind-kurita-bench-ho tests/bench/measure.sh handover
   ```

   On another cluster, for example k3s on the Raspberry Pis, with the image pushed to a registry
   the nodes can pull from:

   ```sh
   KURITA_BENCH_CONTEXT=<context> tests/bench/measure-crd.sh --not-kind
   KURITA_BENCH_CONTEXT=<context> tests/bench/measure.sh bar4 --not-kind \
     --image-repository <registry>/kurita --image-tag <tag>
   ```

   Only `bar4`, `latency` and `replicasets-5000` run with `--not-kind`: the others need kind's
   node (the audit log, etcd, the process's network namespace or `SIGSTOP`).

3. Read the lines `RESULT:` as the run prints them, then the output directory it names at the
   start and the end.

## The modes

| Script and mode | What it does | Measures |
|---|---|---|
| `measure-crd.sh` | Creates the Remediation resource as `helm template` renders it for the server's version and prints the server's answer; creates one Remediation of each of the seven `inspect` pairs and of each other action at the longest value of every field, in a namespace of 63 characters | Bar 7 (accepted within the CEL cost budget); bar 6 (the size served by a `get`, `managedFields` included, and, in kind, the bytes etcd stores) |
| `bar4` | 1,024 Incidents created in a row, one request each, with kurita running | Bar 4, kurita's side: its relists, watch restarts, leadership changes and container restarts before and after; the time to handle all 1,024; peak memory |
| `bar8` | 500 Incidents decided, then a forced relist: from the leader's network namespace, its packets to the API server's service address are reset from 4 s before its watch of Incidents ends (the watch's `timeoutSeconds`, read from the audit log) until 9 s after, so the renewed watch fails and kurita lists again 60 s later | Bar 8: the creates kurita sends after the relist that follows, from the audit log |
| `bar9` | kurita stopped; 500 Remediations made by the operator and an Incident whose `creationTimestamp` is rewritten in etcd to 7 hours ago; kurita started; a young Incident; three records rewritten to 7 hours old; a new term | Bar 9: the creates, Events and deletes at each step, what is logged and counted |
| `records-2501` | kurita stopped; 2,501 Remediations made and rewritten in etcd to 7 hours old; an Incident; kurita started | The passes over 2,000, their deletes and lists, and the time until kurita decides again |
| `replicasets-5000` | 5,000 ReplicaSets in one namespace and an Incident about a Deployment there; then 5,001 | H3 of [Live reads](../reference/live-reads.md): the time of the list and of each page, the record; peak memory |
| `latency` | One Incident at a time, five times | From the Incident's create to kurita's Event, from the audit log in kind |
| `big-metadata` | The largest Incident the server takes (a binary search on long labels), 12 of them, a forced relist; an Incident nested 65 levels deep in `metadata.managedFields[0].fieldsV1` | Peak memory through a relist of large Incidents; whether the server stores and serves back the deep one |
| `handover` | Two replicas; the holder paused with `SIGSTOP` while it decides 30 Incidents | The time until the other takes the Lease, against 40 s; the creates the paused one sends once resumed, after the new holder's list |

The memory is read in kind from the node's `/proc/<pid>/status` of kurita's process: `VmHWM`,
its peak since it started, and `VmRSS`. With `--not-kind` the script samples the kubelet's
`rssBytes` of kurita's container every 2 s, which can miss a shorter peak. The chart's memory
limit, `256Mi`, is never changed by a run.

## What the scripts assume about the cluster

- **kind:** one node, `<cluster>-control-plane`, with the API server's audit log at
  `/var/log/kubernetes/audit.log` (`tests/bench/audit-policy.yaml`: kurita's requests and the
  creates of Incidents, metadata only, never a body), etcd as a static Pod whose `etcdctl` is
  reached through `/proc/<pid>/root`, its client certificate under `/etc/kubernetes/pki/etcd`,
  objects stored as JSON under `/registry/<group>/<resource>/<namespace>/<name>`, and `crictl`,
  `nsenter` and `iptables` on the node.
- **kurita reaches the API server** at the service `kubernetes` in `default`, by its cluster
  address (the forced relist resets that address). An idle watch sends no packet a rule could
  reset, and a kernel without `CONFIG_INET_DIAG_DESTROY`, as Docker Desktop's, cannot close a
  socket from outside, so the forced relist waits for the watch's own end: up to about 290 s
  after kurita started it. The reset also drops the Lease's renewals in its 13 s: two in each
  of the `bar8` and `big-metadata` runs at `1c20550`, a gap of 15 s, under the 20 s
  `RENEW_DEADLINE`; three would make a gap of about 20 s.
- **The Pods' tokens are bound to their Pod,** so the audit log names the Pod of each request
  (`authentication.kubernetes.io/pod-name`); the handover tells the two replicas apart by it.
- **Not kind:** the context's user can create and delete namespaces and CustomResourceDefinitions
  and install a chart; with an existing Incident resource the script uses it and leaves it; the
  nodes' kubelet summary is readable through the API server's node proxy.
- **The budget:** each run's Incidents are in one namespace, so after 10 proposals an hour the
  rest are `needs-human{budget}` records ([The Remediation resource](../reference/remediation-resource.md));
  `bar4` and `bar8` count records and requests, not proposals.

## What a run creates and removes

- **The output directory:** `tests/bench/out/<mode>-<UTC time>-<commit>/`, ignored by git:
  `run.txt` (the mode, the commit and whether the tree had uncommitted changes, the date, kind's
  version and node image, the server, kubectl and helm versions, the nodes' architecture, OS,
  kernel, kubelet, runtime and capacity, never a name or an address, and the exit status),
  `results.txt` (one `key=value` a line, as printed), the leader's metrics at named moments,
  `rss.txt`, kurita's logs and, in kind, `audit-kurita.jsonl`. Nothing written there holds a
  token, a kubeconfig or a Secret.
- **The cluster or the namespaces,** as in step 1. The temporary directory of the run, with its
  kubeconfig, is removed whatever ends it.

In kind on 2026-11-30, with the node image pulled and the image build cached, a run took from
36 s (`measure-crd.sh`) to about 3 minutes (`bar4` 185 s, `handover` 153 s, `latency` 104 s,
`replicasets-5000` 89 s), the cluster's creation and deletion included; `bar9` took 122 s and
`records-2501` 259 s. `bar8` and `big-metadata`, which wait for the watch's end, up to about
290 s, and the 60 s before the relist, took 459 s and 464 s. Docker needs free disk for the
node and the image: that day its free space fell from 11.1 GB to 1.8 GB over the first nine
runs, and a run whose node cannot be created fails before it installs anything.
