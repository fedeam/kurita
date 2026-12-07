# kurita

A companion to [kausa](https://github.com/fedeam/kausa): it reads the Incidents kausa publishes,
checks each failure again on the live objects and records a remediation it proposes, from a closed
list, in a Remediation object. v0.1 only proposes: it changes no workload. Status: pre-alpha.

**Installed only in kind, by hand.** As of 2026-11-28 the chart's Deployment runs `kurita run`, and
the end-to-end tests install it in kind in each scope, but no image is published:
`ghcr.io/fedeam/kurita` does not exist until the first release, so an install needs your own build
in `image.repository`. The chart renders with `helm template`; it is in the repository so that its
permissions and its record can be reviewed and tested before kurita runs.

`rbac.scope` has no default: set it on every install and upgrade, to `cluster`, or to `namespaced`
with `rbac.namespaces`. The chart requires Kubernetes 1.32 or later (`kubeVersion: ">=1.32.0-0"`),
so `helm template` without a cluster needs `--kube-version`: Helm's default version can be older.

```sh
helm template kurita charts/kurita --kube-version 1.36.0 --set rbac.scope=cluster
```

Every value, the permissions and what an uninstall deletes:
[Helm chart](https://github.com/fedeam/kurita/blob/main/docs/reference/helm-chart.md). Security
policy: [SECURITY.md](https://github.com/fedeam/kurita/blob/main/SECURITY.md).
