# Install kurita with Helm

Install the released chart, which runs the published image, next to kausa, then check what it
proposes, and verify the release before you trust it.

Status as of 2026-12-21: v0.1.0, released on 2026-12-21, publishes the chart at
`oci://ghcr.io/fedeam/charts/kurita` and the image `ghcr.io/fedeam/kurita`, both signed
([0009](../adr/0009-releases.md)). kurita v0.1 only proposes: it changes no workload. The chart in
the repository is installed in both scopes by the end-to-end tests in kind, run by hand, with
hand-made Incidents and, on 2026-12-14, with kausa v0.7.0 ([Run the end-to-end tests in
kind](run-the-kind-tests.md)). That run was at `cc78839`, a commit on the branch of #24, later
squash-merged as `95c16d4`, before the move to kube 5 and Kubernetes 1.33 (#34): v0.1.0 as
released has not been run with kausa. At the tag `v0.1.0`, the end-to-end workflow with hand-made
Incidents passed in both scopes on 2026-12-21 (run
[50854282801](https://github.com/fedeam/kurita/actions/runs/50854282801)).
The published chart and the commands below were not run from the registry when this page was
written.

## Before you start

- **Kubernetes 1.33 or later:** the chart's `kubeVersion` is `>=1.33.0-0`.
- **kausa with its Incidents turned on** (`incidents.enabled=true` in kausa's chart), which
  installs kausa's Incident resource. Without it kurita records nothing, logs `kausa's Incident
  resource is not installed: install kausa with incidents.enabled=true`, and
  `kurita_incident_source_ready` stays 0 ([Reading
  incidents](../reference/reading-incidents.md)).
- **A scope.** `rbac.scope` has no default: `cluster`, or `namespaced` with `rbac.namespaces`, 1
  to 32 namespaces that must exist first. Set it on every install and upgrade: keep it in a
  values file, or upgrade with `--reuse-values`.
- **Helm 3** with `oci://` support; the chart is packaged and tested with Helm 3.16.1. Nodes that
  reach `ghcr.io`.

Every value, the objects and the permissions: [Helm chart](../reference/helm-chart.md).

## Steps

1. Install in one scope. In every namespace of the cluster:

   ```sh
   helm install kurita oci://ghcr.io/fedeam/charts/kurita --version 0.1.0 \
     -n kurita --create-namespace --set rbac.scope=cluster
   ```

   Or only in some namespaces:

   ```sh
   helm install kurita oci://ghcr.io/fedeam/charts/kurita --version 0.1.0 \
     -n kurita --create-namespace --set rbac.scope=namespaced \
     --set 'rbac.namespaces={team-a,team-b}'
   ```

2. Read the notes Helm prints: the scope, the Lease of the replica that proposes, and the command
   that lists the Remediations.

`replicaCount=2` adds a standby that takes over if the leader stops; `remediations.days` (7 by
default) sets when kurita deletes its records. Both, and the rest, are in [Helm
chart](../reference/helm-chart.md#values).

## Verify

- `kubectl -n kurita get pods`: the Pod is running.
- `kubectl -n kurita get lease kurita-leader -o jsonpath='{.spec.holderIdentity}'` names the
  replica that proposes ([Leader election](../reference/leader-election.md)).
- Once kausa has written an Incident, `kubectl get remediations -A` (or `-n <namespace>` for each
  listed namespace) lists kurita's record of it, and a proposal that spends the budget also has a
  `Proposed` Event on the target ([The `Proposed` Event](../reference/proposed-event.md)).
- The metrics: [Metrics and logs](../reference/metrics-and-logs.md).

## Verify a release

Each release's notes give these commands with the release's digests filled in. Below, `INDEX`,
`AMD64`, `ARM64` and `CHART_DIGEST` are the `sha256:…` digests the notes list for the image, the
image of each architecture and the chart: verify by digest, because a tag can be moved. With
cosign v3 or later, and no registry login:

```sh
TAG=v0.1.0
IMAGE=ghcr.io/fedeam/kurita
CHART=ghcr.io/fedeam/charts/kurita
R=fedeam/kurita
INDEX=sha256:...  AMD64=sha256:...  ARM64=sha256:...  CHART_DIGEST=sha256:...  # from the notes
ID="https://github.com/fedeam/kurita/.github/workflows/release.yml@refs/tags/$TAG"
ISSUER=https://token.actions.githubusercontent.com
cosign verify "$IMAGE@$INDEX" \
  --certificate-identity "$ID" --certificate-oidc-issuer "$ISSUER" > /dev/null
cosign verify-attestation --type https://slsa.dev/provenance/v1 "$IMAGE@$INDEX" \
  --certificate-identity "$ID" --certificate-oidc-issuer "$ISSUER" > /dev/null
cosign verify-attestation --type https://cyclonedx.org/bom "$IMAGE@$AMD64" \
  --certificate-identity "$ID" --certificate-oidc-issuer "$ISSUER" > /dev/null
cosign verify-attestation --type https://cyclonedx.org/bom "$IMAGE@$ARM64" \
  --certificate-identity "$ID" --certificate-oidc-issuer "$ISSUER" > /dev/null
cosign verify "$CHART@$CHART_DIGEST" \
  --certificate-identity "$ID" --certificate-oidc-issuer "$ISSUER" > /dev/null
cosign verify-attestation --type https://slsa.dev/provenance/v1 "$CHART@$CHART_DIGEST" \
  --certificate-identity "$ID" --certificate-oidc-issuer "$ISSUER" > /dev/null
helm show chart "oci://$CHART" --version "${TAG#v}"
```

Every command exits 0: the signature and the provenance of the image and of the chart, the
CycloneDX SBOM attested to the image of each architecture, and the chart's metadata. With the
GitHub CLI, logged in with `gh auth login`, which it needs:

```sh
gh attestation verify "oci://$IMAGE@$INDEX" -R "$R"
```

The notes give the same check with `--signer-workflow` and `--source-ref` pinned to the tag, for
the chart, both SBOMs and the attached `.tgz` too, and how to install exactly the chart you
checked, against the signed `SHA256SUMS`. These are the commands of
[0005](../adr/0005-publication-checklist.md) step 28.

## Uninstall

```sh
helm uninstall kurita -n kurita
```

The chart installs the CustomResourceDefinition `remediations.kurita.fedeam.com`: uninstalling
deletes it and every Remediation in the cluster. To keep the records, export them first
(`kubectl get remediations -A -o yaml`). The Incidents are kausa's, and stay ([Helm
chart](../reference/helm-chart.md#upgrade-and-uninstall)).
