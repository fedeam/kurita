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
  checks. Its egress is the API server only, with no DNS rule (see the review below).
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

## Review

Three readers reviewed the branch; one round of corrections followed, as new commits.

**On the commits.** Three subjects carry no scope: `f6b6a6d` ("docs: add the Helm chart's
reference"), `7885e40` ("docs: record the Helm chart in the project docs") and `35963c0` ("ci:
lint and render the chart in the ci image"). `f6b6a6d` also edited `docs/how-to/develop.md`, a
shared file, outside the commit that holds the other shared docs. History is not rewritten; this
records both.

**Findings and what changed:**

- **Extra markers had no count.** The binary refuses a 17th `--gitops-marker`; the chart passed
  any number, so 17 rendered and the Pod would exit 2. The chart now refuses more than 16. Every
  other argument was checked again against the binary's parser and agrees: at most 32 namespaces,
  each an RFC 1123 label; `days` 1 to 65535 (the chart also refuses a leading zero, which the
  binary takes); the marker key's grammar with no repeat; the Lease as `NS/NAME`; the metrics
  address.
- **The aggregation and the ServiceAccount were not guarded.** An `aggregationRule`, or an
  `aggregate-to-*` label on the wrong role, left the test green, and so did a `secrets:` field
  added to the ServiceAccount. The test now refuses any `aggregationRule`, any
  `rbac.authorization.k8s.io/` label outside the reader (which carries `aggregate-to-view` alone),
  and pins the ServiceAccount's keys.
- **Values that reached an object unchecked:** a `serviceAccount.name` that is not a string, an
  `image.tag` that YAML reads as a number (`1.10` rendered `:1.1`), and `resources: null`. Each
  is now refused with a message; the name is quoted wherever it renders. Namespaces that YAML
  reads as other types (`123`, `true`, `on`) are now rendered in a test that checks they come out
  as strings, and the two length bounds (the tag's 128, the name's 253) are tested at the bound
  and one over.
- **The CIDR check took what is not a CIDR** (`999.999.999.999/99`, `:/999`). It is now a
  tighter pattern: IPv4 octets 0 to 255 with a prefix 0 to 32, IPv6 hex groups with a prefix 0 to
  128. The reference page says what it still does not catch.
- **The metrics Service's name could pass 63 characters** with a long release name. The full
  name is now cut at 55, so every suffix the chart appends fits; a 53-character release name is
  tested.
- **The NetworkPolicy's DNS rule is dropped.** It allowed port 53 to any destination, and kurita
  resolves no name: the client's in-cluster configuration takes the API server's address from the
  environment. The rule came from kausa, which has a name to resolve.
- **The documented `helm template` commands failed**, since helm 3.16.1 defaults to Kubernetes
  1.31 and the chart requires 1.32 or later; both pages now pass `--kube-version` and say why.
- **`remediations.days`** now says that the sweep at the cap and the one over 2,000 listed
  delete records younger than it, never younger than six hours (ADR 0008 point 8).
- **helm and jq** are now named among the tools to have and the tools bumped by hand.
- **The reference page's refusals table** now lists each refusal `kurita.validate` can give,
  checked against the template.
- Found while fixing: a `serviceAccount` that is not a map gave a template error instead of the
  chart's message, because its template renders before the checks run; it is now guarded.
  `resources: {}` does not clear the defaults (helm merges maps); the page says to set
  `requests` or `limits` to null instead. One commit of this round, `b4102cd`, went in with two
  of its own tests failing (the non-map `serviceAccount` above); `d34b306`, the next commit,
  fixes it.

**Not verified.** No install has run: there is no API server behind any of this. The admission
of the CustomResourceDefinition (its schema and CEL rules) and of the NetworkPolicy by a real
API server is untested, as is the build of the image the Deployment names. A release name that
starts with a digit or holds a dot gives a Service name that is not a DNS-1035 label; the chart
does not refuse it, and whether the API server takes it is not checked.
