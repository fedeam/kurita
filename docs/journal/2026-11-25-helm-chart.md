# 2026-11-25 — The Helm chart

## Request

Write kurita's Helm chart for v0.1 and a render test that pins its objects, its permissions and
its arguments, with no cluster.

## What was done

- **The chart**, `charts/kurita` ([Helm chart](../reference/helm-chart.md)): the Remediation
  CustomResourceDefinition with the schema file as it is and the `status` subresource declared,
  its reader ClusterRole aggregated to `view`, the Lease and its Role, the ServiceAccount, the
  rules of 0006 point 11 and 0008 point 7 in either `rbac.scope` from one helper, the Deployment,
  a metrics Service, a PodDisruptionBudget with two replicas and an optional NetworkPolicy.
  Every value is checked when the chart renders, and a missing or `null` map takes its default
  with no nil-pointer error. The chart is not installable: its Deployment runs `kurita run`, which
  the binary does not have yet, and no image is published.
- **The render test**, `tests/chart/render.sh`, with helm and jq only: the matrix of both scopes,
  one and two replicas, the NetworkPolicy on and off and extra markers; the exact objects, rules,
  bindings, arguments, environment and security settings of each render; the Never list; the
  schema compared with its file, keys sorted; `NOTES.txt`; every refusal with its message; and
  hostile values refused or rendered inert. Adding a rule, adding a verb and changing an argument
  each make it fail.
- **CI**: the `ci` target installs helm 3.16.1 (pinned by checksum) and jq, and runs
  `helm lint --strict` in both scopes and the render test, before any crate code runs.
- **Docs**: the chart's reference page; [Set up a development environment and run the
  checks](../how-to/develop.md), AGENTS.md, ARCHITECTURE.md, SECURITY.md and the index no longer
  say there is no chart.

## Decisions

No ADR: the chart applies 0006 and 0008, and each reading below is where they say nothing.

- The CustomResourceDefinition declares the `status` subresource, and nothing is granted on
  `remediations/status`; the reader role does not name it.
- The CustomResourceDefinition is always rendered, with no `helm.sh/resource-policy: keep`: an
  uninstall deletes every Remediation, as the reference page warns.
- The Lease and its Role are rendered with one replica too, so `--leader-lease` is always passed.
- `rbac.namespaces` takes at most 32 namespaces; `remediations.days` is 1 to 65535, the range of
  the binary's type; extra markers follow the binary's key rule and none may repeat.
- The NetworkPolicy uses kausa's three values (`enabled`, `apiServer`, `metricsFrom`) and kausa's
  checks, and allows DNS egress.
- The metrics Service is always rendered, with no value to turn it off.
- The Pod has no `fsGroup`: kurita writes no volume.
- helm 3.16.1 in the CI image, not kausa's 4.3.1, because the render test was run with 3.16.1.

## Follow-ups

- `kurita run`, with the arguments the chart passes; until then the chart is not installable.
- The test in kind that 0008 point 7 asks of the chart (`kubectl auth can-i` for each rule and
  each Never, and for `view`, `edit` and `admin`), and an install under the restricted Pod
  Security Standard: both need a cluster and the `run` command.
- The resource requests and limits are placeholders until kurita runs and is measured.
- The `ci` target with the chart's steps runs for the first time in CI.
