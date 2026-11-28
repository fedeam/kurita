# Helm chart

The values of the chart in `charts/kurita`, what each one turns into, the objects it creates and
the permissions it grants, as of 2026-11-25.

**Not installable yet.** The Deployment runs `kurita run`, and the binary has no `run` command
([Command line](command-line.md)): a Pod installed from this chart exits with a usage error. No
image is published either: `ghcr.io/fedeam/kurita`, the default repository, does not exist until
the first release. The chart is in the repository so that its permissions and its record can be
reviewed and checked before kurita runs. It is checked by `helm lint --strict` in both scopes and
by `tests/chart/render.sh`, in the CI image ([Checks](#checks)); it has never been installed on a
cluster.

The design: [0006. Propose from a closed, typed catalog checked again on live objects, and leave
execution to a later ADR bounded by an admission
policy](../adr/0006-security-model-and-action-catalog.md), points 6, 10 and 11, and [0008. Read
kausa's incidents from an immutable Incident that only kausa writes, and record every outcome in
an immutable Remediation that only kurita writes, whose create is the
claim](../adr/0008-contract-with-kausa.md), points 7 and 8. 0008 is `proposed`, not accepted;
where this page and an ADR differ, the ADR holds. The chart follows kausa's
(`charts/kausa` in [kausa](https://github.com/fedeam/kausa)) wherever kurita needs the same
thing.

## Install

`rbac.scope` has no default: `helm install`, `helm upgrade` and `helm template` fail until it is
set, on every install and upgrade. Every namespace of `rbac.namespaces` must exist first.

The chart requires Kubernetes 1.32 or later (`kubeVersion: ">=1.32.0-0"` in `Chart.yaml`).
`helm template` without a cluster needs `--kube-version` (1.32 or later): Helm's default version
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
| `image.repository` | `ghcr.io/fedeam/kurita` | Required. Not published yet |
| `image.tag` | `""` | The chart's `appVersion` when empty. A string (a number is refused: YAML reads `1.10` as `1.1`, so quote it or use `--set-string`): letters, digits, `_`, `.` and `-`, starting with a letter, digit or `_`, at most 128 |
| `image.digest` | `""` | `sha256:` and 64 lowercase hexadecimal digits; takes precedence over the tag |
| `image.pullPolicy` | `IfNotPresent` | `Always`, `IfNotPresent` or `Never` |
| `imagePullSecrets` | `[]` | The Pod's `imagePullSecrets`, as they are |
| `serviceAccount.name` | `""` | The ServiceAccount's name, `<full name>` when empty: a string (a number or a boolean is refused), a DNS subdomain of at most 253 characters |
| `serviceAccount.annotations` | `{}` | The ServiceAccount's annotations, as they are |
| `resources` | requests `10m`, `48Mi`; limits `200m`, `256Mi` | The container's resources, a map; `null` is refused (set `resources.requests` or `resources.limits` to `null` to drop one). Placeholders: kurita does not run, so nothing measured them |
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
decide them.

| API group | Resource | Verbs | Why |
|---|---|---|---|
| `""` | `pods` | `get`, `list` | The live re-read of a Pod, and the Pods of a ReplicaSet |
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

**Never**, in any rule (`tests/chart/render.sh` fails if one appears): a wildcard; any
subresource, `pods/log`, `pods/exec`, `remediations/status` and `incidents/status` included;
`secrets`, `configmaps` or `nodes`; a read of Events; `watch` on a workload; any write on a
workload; on `incidents`, anything but `list` and `watch`; on `remediations`, `get`, `watch`,
`update`, `patch` or `deletecollection`; on the Lease, anything but `get` and `patch`, or a rule
without its one `resourceNames`.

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
no ConfigMap. The port `9090` is named `metrics`; the liveness probe is `GET /healthz` (every 20
seconds) and the readiness probe `GET /readyz` (every 10), both on it.

The Pod runs as user and group 65532 (`runAsNonRoot`), with the `RuntimeDefault` seccomp
profile; the container has no privilege escalation, a read-only root filesystem and drops every
capability. This is the restricted Pod Security Standard's set, as kausa's chart has it; no
admission has checked it, because the chart has never been installed.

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
its message. It needs `helm` and `jq`, and contacts no cluster.

Not checked: an install, a server-side dry run, an admission, and the `kubectl auth can-i` test
in kind that 0008 point 7 asks of the chart; they need a cluster and a binary with `run`. No
install has run with the NetworkPolicy on, so nothing has shown that kurita needs no other egress.
