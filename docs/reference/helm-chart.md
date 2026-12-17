# Helm chart

The values of the chart in `charts/kurita`, what each one turns into, the objects it creates and
the permissions it grants, as of 2026-12-17.

**Released as v0.1.0 on 2026-12-17.** The Deployment runs `kurita run` ([Command
line](command-line.md), [The loop](loop.md)). v0.1.0 publishes the default repository,
`ghcr.io/fedeam/kurita`, and the chart at `oci://ghcr.io/fedeam/charts/kurita`, both signed
([0009](../adr/0009-releases.md)); [Install kurita with Helm](../how-to/install-with-helm.md)
installs and verifies them. The chart is in the repository so that its permissions and its
record can be reviewed and checked with the code. It is checked by
`helm lint --strict` in both scopes, by `tests/chart/render.sh` and by `tests/chart.rs`, in the
CI image ([Checks](#checks)), and installed by the end-to-end tests in kind, which are run by
hand ([Checks](#checks)).

The design: [0006. Propose from a closed, typed catalog checked again on live objects, and leave
execution to a later ADR bounded by an admission
policy](../adr/0006-security-model-and-action-catalog.md), points 6, 10 and 11, and [0008. Read
kausa's incidents from an immutable Incident that only kausa writes, and record every outcome in
an immutable Remediation that only kurita writes, whose create is the
claim](../adr/0008-contract-with-kausa.md), points 7 and 8. 0008 was accepted on 2026-12-07;
where this page and an ADR differ, the ADR holds. The chart follows kausa's
(`charts/kausa` in [kausa](https://github.com/fedeam/kausa)) wherever kurita needs the same
thing.

## Install

`rbac.scope` has no default: `helm install`, `helm upgrade` and `helm template` fail until it is
set, on every install and upgrade. Every namespace of `rbac.namespaces` must exist first.

The chart requires Kubernetes 1.33 or later (`kubeVersion: ">=1.33.0-0"` in `Chart.yaml`).
`helm template` without a cluster needs `--kube-version` (1.33 or later): Helm's default version
can be older, and Helm 3.16 renders for 1.31 and refuses the chart.

```sh
helm template kurita charts/kurita -n kurita --kube-version 1.36.0 --set rbac.scope=cluster
helm template kurita charts/kurita -n kurita --kube-version 1.36.0 --set rbac.scope=namespaced \
  --set 'rbac.namespaces={team-a,team-b}'
```

kurita v0.1 only proposes, from kausa's Incidents: it needs kausa with its Incidents turned on
(0008), and without them it records nothing.

## Objects

`<full name>` is the release name, followed by `-kurita` unless the release name already contains
`kurita`, cut at 55 characters (and a trailing `-` dropped), so that the metrics Service's name,
`<full name>-metrics`, fits the 63 characters of a Service name. Helm takes release names of at
most 53 characters, so only a release name of 49 or more without `kurita` is cut: `-kurita` is
then cut short. The other suffixed names, `-leader` and `-remediation-reader`, name objects whose
names may have 253 characters.

The chart does not check the release name; the API server does, on each object's name. In kind,
on Kubernetes v1.36.4, seen on 2026-11-28: a release name that starts with a digit (`1e2e`)
installed and became ready, its Service named `1e2e-kurita-metrics`; one with a dot
(`e2e.kurita`) was refused, its metrics Service's name invalid, and nothing ran. An API server
that takes a Service's name as a DNS-1035 label, which must start with a letter, would refuse
the first as well: not tried on the supported k3s versions.

| Object | Name | Notes |
|---|---|---|
| ServiceAccount | `<full name>` | `serviceAccount.name` to override. kurita's only identity |
| ClusterRole and ClusterRoleBinding | `<full name>` | Only with `rbac.scope=cluster`: the rules of [Permissions](#permissions) |
| Role and RoleBinding, in each namespace of `rbac.namespaces` | `<full name>` | Only with `rbac.scope=namespaced`: the same rules. The subject is the ServiceAccount in the release namespace |
| Lease | `<full name>-leader` | Always, in the release namespace, with `spec: {}`: Helm owns the object, kurita writes its `spec` |
| Role and RoleBinding | `<full name>-leader` | Always, in the release namespace: `get` and `patch` on that one Lease |
| Deployment | `<full name>` | `replicaCount` replicas, `Recreate` ([The Pod](#the-pod)) |
| PodDisruptionBudget | `<full name>` | Only with `replicaCount: 2`: `maxUnavailable: 1`, `unhealthyPodEvictionPolicy: AlwaysAllow` |
| Service | `<full name>-metrics` | `ClusterIP`, port `9090` (`metrics`) |
| NetworkPolicy | `<full name>` | Only with `networkPolicy.enabled` |
| CustomResourceDefinition | `remediations.kurita.fedeam.com` | Always, cluster-scoped, in both scopes ([Remediation resource](remediation-resource.md)). Its schema is `charts/kurita/files/remediation-schema.json`, as it is; the `status` subresource is declared, and nothing is granted on it. No `helm.sh/resource-policy: keep` |
| ClusterRole | `<full name>-remediation-reader` | Always: `get`, `list` and `watch` on `remediations`, labelled `rbac.authorization.k8s.io/aggregate-to-view: "true"`, bound to no one |

The chart renders no Secret, no ConfigMap, no webhook and no admission policy, and no `crds/`
directory: the CustomResourceDefinition is a template, so `helm upgrade` updates it.

## Values

Every value is checked when the chart renders, and a value it refuses fails `helm install`,
`helm upgrade` and `helm template` with the reason. A map or list left out or set to `null` takes
its default, except `resources`: its default is not empty and the chart does not repeat it, so
`null` is refused. Helm merges a map into its default, so `resources: {}` keeps the default too:
setting `resources.requests` or `resources.limits` to `null` drops that one.

| Value | Default | What it turns into |
|---|---|---|
| `rbac.scope` | `""` (required) | `cluster` or `namespaced`; anything else is refused |
| `rbac.namespaces` | `[]` | With `namespaced`, required: 1 to 32 namespace names (lowercase letters, digits and `-`, at most 63, starting and ending with a letter or digit), none twice; one `--namespace` argument each. With `cluster`, must be empty |
| `replicaCount` | `1` | 1 or 2. With 2, a standby replica (0006 point 10), a PodDisruptionBudget and, unless `affinity` is set, a preferred anti-affinity on `kubernetes.io/hostname` |
| `remediations.days` | `7` | `--remediation-days`: delete Remediations this many days old or more (0008 point 8). A whole number from 1 to 65535. Two other deletes reach younger records, by the same point: at the cap of 500 records, the sweep deletes the oldest record older than 6 hours to make room; and when a complete list holds more than 2,000 Remediations, it deletes the oldest records more than 6 hours old, at most 500, whatever `remediations.days` says. No delete reaches a record 6 hours old or younger |
| `gitops.extraMarkers` | `[]` | One `--gitops-marker` argument each: a label or annotation key that marks an object as managed by GitOps, beside the built-in ones (0006 point 6). An optional DNS subdomain of at most 253 characters and `/`, then a name of at most 63 (letters, digits, `-`, `_` and `.`, starting and ending with a letter or digit); none twice; at most 16, the binary's bound (no ADR sets it). They only add markers |
| `image.repository` | `ghcr.io/fedeam/kurita` | Required. Published from v0.1.0, signed |
| `image.tag` | `""` | The chart's `appVersion` when empty. A string (a number is refused: YAML reads `1.10` as `1.1`, so quote it or use `--set-string`): letters, digits, `_`, `.` and `-`, starting with a letter, digit or `_`, at most 128 |
| `image.digest` | `""` | `sha256:` and 64 lowercase hexadecimal digits; takes precedence over the tag |
| `image.pullPolicy` | `IfNotPresent` | `Always`, `IfNotPresent` or `Never` |
| `imagePullSecrets` | `[]` | The Pod's `imagePullSecrets`, as they are |
| `serviceAccount.name` | `""` | The ServiceAccount's name, `<full name>` when empty: a string (a number or a boolean is refused), a DNS subdomain of at most 253 characters |
| `serviceAccount.annotations` | `{}` | The ServiceAccount's annotations, as they are |
| `resources` | requests `10m`, `48Mi`; limits `200m`, `256Mi` | The container's resources, a map; `null` is refused (set `resources.requests` or `resources.limits` to `null` to drop one). Placeholders: nothing measured them. The memory limit against the stated bounds is in [Memory](#memory) |
| `networkPolicy.enabled` | `false` | `true` or `false` (a string is refused): the NetworkPolicy, which allows egress to the API server only and ingress to port 9090 only. It allows no DNS: the in-cluster configuration takes the API server's address from `KUBERNETES_SERVICE_HOST` and `KUBERNETES_SERVICE_PORT`, and kurita resolves no name |
| `networkPolicy.apiServer.cidrs` | `[]` | Required when enabled: the API server's addresses as Pods reach them, each an IPv4 or IPv6 CIDR. The chart checks a pattern, not the address: octets 0 to 255 and a prefix to 32, or hex groups (in full or with one `::`) and a prefix to 128. It does not check the host bits nor the number of groups around `::`, and it refuses an IPv6 address with a dotted IPv4 tail |
| `networkPolicy.apiServer.port` | `6443` | The API server's port, 1 to 65535 |
| `networkPolicy.metricsFrom` | `[]` | NetworkPolicy peers allowed to reach port 9090; empty allows any |
| `podAnnotations`, `podLabels` | `{}` | The Pod's annotations and extra labels, as they are |
| `nodeSelector`, `tolerations`, `affinity` | `{}`, `[]`, `{}` | The Pod's, as they are; `affinity` replaces the default anti-affinity |

`rbac.scope` is checked first, then `rbac.namespaces` against it, the names, the repeats and the
count, then the other values.

### Refusals

Each refusal of `kurita.validate`, in the order it checks them, with its message (`<value>` is the
value given, `<n>` a count). The first refusal found is the one reported.

| Value | Message |
|---|---|
| `rbac` | `rbac must be a map with scope and namespaces` |
| `rbac.scope` | `rbac.scope is not set: set rbac.scope=cluster to let kurita read and record in every namespace, or rbac.scope=namespaced with rbac.namespaces` |
| `rbac.scope` | `rbac.scope must be cluster or namespaced, not '<value>'` |
| `rbac.namespaces` | `rbac.namespaces must be a list of namespace names` |
| `rbac.namespaces` | `rbac.scope=namespaced needs rbac.namespaces: the namespaces kurita may read and record in` |
| `rbac.namespaces` | `rbac.namespaces is set but rbac.scope is cluster, which grants every namespace: set rbac.scope=namespaced` |
| `rbac.namespaces` | `rbac.namespaces: '<value>' is not a namespace name (lowercase letters, digits and '-', at most 63 characters)` |
| `rbac.namespaces` | `rbac.namespaces: '<value>' is listed twice` |
| `rbac.namespaces` | `rbac.namespaces lists <n> namespaces; kurita watches at most 32 (use rbac.scope=cluster instead)` |
| `replicaCount` | `replicaCount must be 1 or 2, not '<value>': a second replica is a standby that takes over through a Lease (docs/adr/0006-security-model-and-action-catalog.md point 10)` |
| `remediations` | `remediations must be a map with days` |
| `remediations.days` | `remediations.days must be a whole number of days from 1 to 65535, not '<value>'` |
| `gitops` | `gitops must be a map with extraMarkers` |
| `gitops.extraMarkers` | `gitops.extraMarkers must be a list of label or annotation keys` |
| `gitops.extraMarkers` | `gitops.extraMarkers: '<value>' is not a label or annotation key (an optional DNS subdomain and '/', then at most 63 letters, digits, '-', '_' and '.', starting and ending with a letter or digit)` |
| `gitops.extraMarkers` | `gitops.extraMarkers: '<value>' is listed twice` |
| `gitops.extraMarkers` | `gitops.extraMarkers lists <n> keys; kurita takes at most 16 extra marker keys` |
| `image` | `image must be a map with repository, tag, digest and pullPolicy` |
| `image.repository` | `image.repository is required` |
| `image.digest` | `image.digest must be sha256: and 64 lowercase hexadecimal digits, not '<value>'` |
| `image.tag` | `image.tag must be a string, not '<value>': quote it in a values file or pass it with --set-string, since YAML reads a tag such as 1.10 as the number 1.1` |
| `image.tag` | `image.tag must be an image tag (letters, digits, '_', '.' and '-', at most 128 characters), not '<value>'` |
| `image.pullPolicy` | `image.pullPolicy must be Always, IfNotPresent or Never, not '<value>'` |
| `serviceAccount` | `serviceAccount must be a map with name and annotations` |
| `serviceAccount.name` | `serviceAccount.name must be a string, not '<value>': quote it in a values file or pass it with --set-string` |
| `serviceAccount.name` | `serviceAccount.name: '<value>' is not a ServiceAccount name (lowercase letters, digits, '-' and '.')` |
| `serviceAccount.name` | `serviceAccount.name is longer than 253 characters` |
| `networkPolicy` | `networkPolicy must be a map with enabled, apiServer and metricsFrom` |
| `networkPolicy.enabled` | `networkPolicy.enabled must be true or false, not '<value>'` |
| `networkPolicy.apiServer` | `networkPolicy.apiServer must be a map with cidrs and port` |
| `networkPolicy.apiServer.cidrs` | `networkPolicy.apiServer.cidrs must be a list of CIDRs` |
| `networkPolicy.apiServer.cidrs` | `networkPolicy.apiServer.cidrs is required with networkPolicy.enabled: without it kurita cannot reach the API server` |
| `networkPolicy.apiServer.cidrs` | `networkPolicy.apiServer.cidrs: '<value>' is not a CIDR (an IPv4 or IPv6 address, '/' and a prefix length)` |
| `networkPolicy.apiServer.port` | `networkPolicy.apiServer.port must be a port from 1 to 65535, not '<value>'` |
| `networkPolicy.metricsFrom` | `networkPolicy.metricsFrom must be a list of NetworkPolicy peers` |
| `resources` | `resources is null, which would render a container with no requests or limits: set resources.requests or resources.limits to null to drop one` |
| `podAnnotations`, `podLabels`, `nodeSelector`, `affinity` or `resources` | `<key> must be a map` |
| `serviceAccount.annotations` | `serviceAccount.annotations must be a map` |
| `tolerations` or `imagePullSecrets` | `<key> must be a list` |

## Permissions

Every rule bound to kurita's ServiceAccount, in both scopes: in a ClusterRole with
`rbac.scope=cluster`, in a Role in each listed namespace with `rbac.scope=namespaced`. Both
scopes render the same rules from one helper (`kurita.rules`). 0006 point 11 and 0008 point 7
decide them, but for one verb: on Pods the chart grants `get` only, since nothing in v0.1 lists
them (0006, `Update 2026-11-28`).

| API group | Resource | Verbs | Why |
|---|---|---|---|
| `""` | `pods` | `get` | The live re-read of a Pod |
| `apps` | `deployments` | `get` | The live re-read of a Deployment |
| `apps` | `replicasets` | `get`, `list` | A Pod's owner, and a Deployment's ReplicaSets |
| `batch` | `jobs` | `get` | The live re-read of a Job |
| `""` | `persistentvolumeclaims` | `get` | The live re-read of a claim |
| `autoscaling` | `horizontalpodautoscalers` | `get` | Whether a workload is autoscaled |
| `""` | `events` | `create` | kurita's Event on the object |
| `kausa.fedeam.com` | `incidents` | `list`, `watch` | kausa's Incidents, the input |
| `kurita.fedeam.com` | `remediations` | `create`, `list`, `delete` | The record and its claim, the budget's count, retention |

In the release namespace, always: `get` and `patch` on `coordination.k8s.io` `leases`, with
`resourceNames: [<full name>-leader]` (0006 point 10).

### Each request, its rule

Every request the binary sends, as its reference page states it, and the rule that grants it.
The rules are in one fixture, `tests/chart/rules.json`, which both checks read.
`tests/chart/render.sh` checks that the chart renders exactly those rules, in the ClusterRole and
in every Role. Two tests in `src/run/tests/driver.rs` each run the loop for 40 s against a fake
API server and check every request it sends against them, by API group, resource and verb: one
across namespaces, the ClusterRole's case, and one with `--namespace`, where each request must
also name the listed namespace, or the release namespace for the Lease. The requests those runs
do not send, such as the sweep's delete and the live reads other than a Job's, are not checked
against the fixture. Each module's own tests check its requests against its own list of rules:
the record's, the delete among them ([The Remediation
resource](remediation-resource.md#the-requests)), the source's ([The Incident
source](incident-source.md)) and the live reads' ([Live reads](live-reads.md#permissions)).

| Request | Page | Rule |
|---|---|---|
| `GET` and merge `PATCH` of the Lease | [Leader election](leader-election.md) | `coordination.k8s.io` `leases` `get`, `patch`, one `resourceNames` |
| `GET` of the Remediations, in pages, per namespace or across them | [Remediation resource](remediation-resource.md) | `kurita.fedeam.com` `remediations` `list` |
| `POST` of a Remediation | [Remediation resource](remediation-resource.md) | `kurita.fedeam.com` `remediations` `create` |
| `DELETE` of a Remediation, with preconditions | [Remediation resource](remediation-resource.md) | `kurita.fedeam.com` `remediations` `delete` |
| `POST /api/v1/namespaces/<ns>/events` | [Proposed Event](proposed-event.md) | `""` `events` `create` |
| `GET` of the Incidents, in pages, and their watch | [Incident source](incident-source.md) | `kausa.fedeam.com` `incidents` `list`, `watch` |
| `GET` of a Pod | [Live reads](live-reads.md) | `""` `pods` `get` |
| `GET` of a Deployment | [Live reads](live-reads.md) | `apps` `deployments` `get` |
| `GET` of a ReplicaSet, and the list of a namespace's ReplicaSets | [Live reads](live-reads.md) | `apps` `replicasets` `get`, `list` |
| `GET` of a Job | [Live reads](live-reads.md) | `batch` `jobs` `get` |
| `GET` of a claim | [Live reads](live-reads.md) | `""` `persistentvolumeclaims` `get` |
| `GET` of an HPA, `autoscaling/v2` | [Live reads](live-reads.md) | `autoscaling` `horizontalpodautoscalers` `get` |

The `Proposed` Event is a core `v1` Event: kurita creates it with `POST
/api/v1/namespaces/<ns>/events`, not through `events.k8s.io`, so the rule that grants it is the
core group's (`""`) `events` `create`, which the chart has.

Every rule maps back to a request. 0006 point 11 also has `list` on `pods`, for the live Pod list
of 0008 point 5. Nothing in v0.1 sends it: `D009` always ends in `needs-human`, and the live reads
read the sample Pod by name ([Live reads](live-reads.md#permissions)). So the chart does not grant
it. It comes back with the change that wires the live Pod list, under that change's ADR.

The reader ClusterRole, `<full name>-remediation-reader`, is for people, through the built-in
`view` role. It is bound to no one, and the binary sends nothing that needs it.

**Never**, in any rule (`tests/chart/render.sh` fails if one appears): a wildcard; any
subresource, `pods/log`, `pods/exec`, `remediations/status` and `incidents/status` included;
`secrets`, `configmaps` or `nodes`; a read of Events; `watch` on a workload; `list` on `pods`;
any write on a workload; on `incidents`, anything but `list` and `watch`; on `remediations`,
`get`, `watch`, `update`, `patch` or `deletecollection`; on the Lease, anything but `get` and
`patch`, or a rule without its one `resourceNames`.

## The Pod

The container runs, in this order:

```
run
--leader-lease <release namespace>/<full name>-leader
--namespace <name>               (one per rbac.namespaces entry, with rbac.scope=namespaced)
--remediation-days <remediations.days>
--gitops-marker <key>            (one per gitops.extraMarkers entry)
--metrics-address [::]:9090
```

Its only environment variable is `POD_NAME`, from the downward API (`metadata.name`): the Lease
holder's identity. It mounts the ServiceAccount token, and nothing else; it reads no Secret and
no ConfigMap. `enableServiceLinks: false` keeps the namespace's Services out of its environment:
kurita reads none of their variables. The in-cluster configuration reads `KUBERNETES_SERVICE_HOST`
and `KUBERNETES_SERVICE_PORT`, which the kubelet sets whatever that field says.

### Port and probes

What kurita serves is decided in [0008 point 12, "What kurita exposes about
itself"](../adr/0008-contract-with-kausa.md#12-what-kurita-exposes-about-itself), and fixed with
the code in [Metrics and logs](metrics-and-logs.md). The chart's values match the binary's:

| Chart | Binary |
|---|---|
| Port `9090`, named `metrics`; the argument `--metrics-address [::]:9090` | `--metrics-address`, `[::]:9090` by default (`DEFAULT_METRICS_ADDRESS`) |
| Liveness: `GET /healthz`, every 20 seconds, timeout 3 | `/healthz` answers `ok` while the process serves |
| Readiness: `GET /readyz`, every 10 seconds, timeout 3 | `/readyz` answers `ready` while it holds the Lease, `standby` while it does not (both `200`), `503 starting` before |
| The Service `<full name>-metrics`, port `9090` | `/metrics`, the Prometheus text format |

A standby replica is ready: `/readyz` answers `200` with `standby`, so a rollout does not wait
for the Lease. The endpoint takes `GET` only, a request line of at most 1,024 bytes within 2
seconds and the answer within 2 seconds (`MAX_REQUEST_LINE`, `IO_TIMEOUT`); the probes' 3-second
timeout is above either bound alone. A connection that used both to the end would take 4
seconds, but a probe's request and its answer are a few bytes, and connections that send nothing
do not make it wait: a new connection takes the slot of the oldest silent one ([The
loop](loop.md#the-endpoint)). In the kind tests the chart's probes passed on every replica, the
leader and a standby.

The Pod runs as user and group 65532 (`runAsNonRoot`), with the `RuntimeDefault` seccomp
profile; the container has no privilege escalation, a read-only root filesystem and drops every
capability. This is the restricted Pod Security Standard's set, as kausa's chart has it; no
admission has checked it: the kind tests install the chart in namespaces with no Pod Security
label.

## Memory

The container asks for `48Mi` and is limited to `256Mi` (`resources`). Both are placeholders:
nothing measured kurita's memory under load. At rest, in kind, after the end-to-end checks with
a handful of namespaces and Incidents (seen on 2026-11-28, Kubernetes v1.36.4, linux/arm64): the
container's working set was 584 KiB and 808 KiB in the two scopes' runs, and the process's
resident set 3,636 kB and 3,836 kB, its peak (`VmHWM`) the same, far under the request; that
bounds none of the worst cases below. The pages below state the worst case of each part,
computed from the code; added up, as asked of the allocator (MiB, 1,048,576 bytes):

| Part | Worst case | Page |
|---|---|---|
| One incident's live reads | 72 (about 94 with the allocator's rounding, 1.3) | [Live reads](live-reads.md) |
| The Incident source, across namespaces | 4 + 8 + 2.28, about 14.3 | [Incident source](incident-source.md) |
| The Incident source, in 32 namespaces | 32 × 4 + 8 + 2.28, about 138.3 | [Incident source](incident-source.md) |
| The ledger, while it sweeps | about 3.6 | [Remediation resource](remediation-resource.md) |
| The endpoint | one request line of 1 KiB at a time | [Metrics and logs](metrics-and-logs.md) |
| hyper's read buffer per connection, unverified estimate | about 33 connections with 32 watches, up to about 400 KiB each: about 13 | none |

The list of Remediations runs before the source starts and before any live read ([The
loop](loop.md#the-order-of-a-term)), so its page does not add to them. The loop runs on a
`current_thread` runtime, so the source parsing a line and the live reads parsing a page never
run at the same moment: their parse peaks do not overlap. The source's streams keep their partial
lines while an incident's live reads run, so those add up. The sums below still count the
source's whole worst case beside the live reads', which errs high.

The live reads' 72 MiB includes `K`, the kept ReplicaSets, which is an estimate held by type
bounds (names of at most 253 bytes, at most eight owners, at most 5,000 ReplicaSets), not a
budget the code enforces ([Live reads](live-reads.md)). A tenant who can create objects in a
watched namespace can push one incident's live reads toward their bound.

- **`rbac.scope=cluster`:** 72 + 14.3 + 3.6, about 90 MiB asked; about 117 MiB with the factor
  of 1.3 on all of it. It fits under `256Mi`.
- **`rbac.scope=namespaced` with 32 namespaces:** 72 + 138.3 + 3.6, about 214 MiB asked. With
  the factor on the live reads only, about 236 MiB. With hyper's read buffers added, an
  unverified estimate of about 13 MiB, about 249 MiB, before the runtime, the binary and the
  factor of musl's allocator. With the factor on all of it, about 278 MiB: over the limit. It
  may not fit.

If kurita passes the limit, the kernel kills it (OOMKilled) and the Pod restarts, in a crash loop
while the load stays. That fails closed: while it is down, kurita proposes nothing and writes
nothing. The cost is availability only, and W11 measures it.

On top of these, and in no figure above: fragmentation, the frames hyper has in flight beyond
its read buffers, the runtime, the binary itself, and the factor of musl's allocator in the
image. The limit stays at `256Mi`: the 32-namespace case is at the limit or over it, and that is
for a measurement to settle, not a guess.

To be measured (W11), each a hypothesis until then: the factor of 1.3 and musl's; every figure
in the table, which is computed; hyper's read buffers; the source's 138.3 MiB, with every stream
in the middle of a 4 MiB line at once; whether a crash loop at the limit happens, and how it
looks; the resident memory at rest with many Incidents and namespaces; and the peak of a relist
of Incidents of about 1.5 MiB each ([0008, "Not
verified"](../adr/0008-contract-with-kausa.md#not-verified)).

## Upgrade and uninstall

- **Upgrade.** `helm upgrade` needs `rbac.scope` again. It updates the CustomResourceDefinition
  with the chart, and with it every Remediation's schema. Changing `rbac.scope` or
  `rbac.namespaces` replaces the RBAC objects; the Remediations already written stay.
- **Uninstall.** `helm uninstall` deletes the CustomResourceDefinition, and the API server then
  deletes every Remediation in every namespace: the record of what kurita proposed is gone. The
  chart has no `helm.sh/resource-policy: keep`, so that an uninstall leaves nothing behind. To
  keep the records, export them first (`kubectl get remediations -A -o yaml`).

## What the chart does not do

- It does not install kausa, nor kausa's Incident resource or its reader role: kausa's chart
  does.
- It creates no namespace and no ResourceQuota (0008 point 8 leaves the count of records to the
  operator's ResourceQuota).
- It grants nothing for execution: no write on any workload, and nothing on
  `remediations/status`. Execution needs its own ADR (0006).
- It has no ServiceMonitor and no alerting rules, and no value turns the metrics Service off.
- It has no `helm test` hook.

## Checks

`tests/chart/render.sh` lints the chart and renders it in both scopes, with one and two replicas,
the NetworkPolicy on and off, and with and without extra markers; it checks the exact objects,
the exact rules of each scope and of the Lease (a rule more or a verb more fails), the "Never"
list, the bindings, the container's arguments and environment, the Pod's security settings, the
schema against `charts/kurita/files/remediation-schema.json`, `NOTES.txt` and every refusal with
its message. It needs `helm` and `jq`, and contacts no cluster. The expected rules are in
`tests/chart/rules.json`, which the loop's tests read too ([Each request, its
rule](#each-request-its-rule)).

It also keeps the container's arguments of every render in `tests/chart/args.json`, and fails
when that file differs from the render; one render reaches every bound of `kurita run` at once
(32 namespaces of 63 characters, 16 markers with a prefix of 253 and a name of 63, 65535 days,
the longest release name). `KURITA_UPDATE_GOLDEN=1 tests/chart/render.sh` rewrites the file.
`tests/chart.rs`, a Rust test that needs no `helm`, parses each entry with `kurita run`'s parser
(`kurita::cli::parse_run`) and checks that it parsed what the chart passed. It also pins the
chart to the binary: the whole text of the namespace and marker checks, comparison and message,
with `MAX_NAMESPACES` and `MAX_GITOPS_MARKERS` in them; that the days pattern takes exactly 1 to
`u16::MAX`, matched for every number up to 100,000; the Remediation rule and the
CustomResourceDefinition (`record_requests::PLURAL`, and the group and version of
`remediation::API_VERSION`); and the Incident rule (`source::PLURAL` and the group of
`incidents::API_VERSION`). The arguments are checked in two halves because `render.sh` runs
before the crate is built in the CI image and runs no code of it, and `cargo test` needs no
`helm`.

The kind tests ([Run the end-to-end tests in kind](../how-to/run-the-kind-tests.md)) install
the chart in each scope, by hand, not in CI. On kind v0.33.0 with the node image
`kindest/node:v1.36.4`, seen on 2026-11-28: the install with the default values succeeded and
kurita became ready; `kubectl auth can-i` as kurita's service account answered as the rules
above say for every rule, in a watched namespace and, in the cluster scope only, across all
namespaces, and refused every row of the "Never" list, the Lease's `get` and `patch` on another
Lease, and `* *`; no binding but the chart's names the service account; the reader ClusterRole
has its one rule, and `view`, `edit` and `admin` bound in a namespace read Remediations and
cannot write them or their status; a release named with a leading digit installed, and one
with a dot was refused ([Objects](#objects)).

Not checked: a server-side dry run, an admission, the supported k3s versions, and an install
with the NetworkPolicy on, so nothing has shown that kurita needs no other egress.

## Not verified

Beyond the checks above, these have not been tried, and each is a hypothesis:

- The probes and `networkPolicy.metricsFrom`. The kubelet's liveness and readiness probes reach
  port 9090, the port the NetworkPolicy restricts. On a CNI that applies policy to traffic from
  the node, a non-empty `metricsFrom` may block the probes, and the kubelet would restart a
  healthy Pod. An empty list allows any peer.
- Binding `[::]:9090` on a node booted with IPv6 disabled. There the bind may fail; kurita then
  exits at start (`cannot_start("bind")`), and the chart has no value to change the address.
