# 0009. Release from a tag through one workflow that rehearses on pull requests and publishes only from its publish job

- Status: accepted
- Date: 2026-12-15
- Builds on: [0005. Make the repository public, and cut the first release, only after a
  checklist](0005-publication-checklist.md), whose step 26 asks for this ADR and whose step 28
  fixes the commands that verify a release. Follows kausa's ADRs [0012. Release from a tag: a
  signed image on GHCR and the chart on the GitHub
  release](https://github.com/fedeam/kausa/blob/main/docs/adr/0012-releases.md) and [0023. Publish
  the chart as a signed OCI artifact at `oci://ghcr.io/fedeam/charts/kausa`, list it on Artifact
  Hub, and attest a CycloneDX SBOM of an auditable binary to each
  image](https://github.com/fedeam/kausa/blob/main/docs/adr/0023-oci-chart-and-sbom.md), except
  where the Decision says otherwise.

## Context

0005 lets the first release happen only after an accepted ADR decides what is published (the
image, the chart, an SBOM of the image of each architecture), where, and how it is signed and
attested. Its step 28 verifies the result with the identity
`https://github.com/fedeam/kurita/.github/workflows/release.yml@refs/tags/v<version>` and the
issuer `https://token.actions.githubusercontent.com`, so the workflow's path is fixed.

The repository is private until publication (0005). A cosign keyless signature is written to
Sigstore's public transparency log, and an image pushed to `ghcr.io` is published. The workflow
must therefore be rehearsed before then without signing or pushing anything, and the rehearsal
must check the same file that will publish.

kausa's `.github/workflows/release.yml` is the model: it has published kausa's releases since
v0.1.0 (its 0012), with the chart on GHCR and an SBOM per architecture since 0023. Checked on
2026-12-15:

- **Gitea** reads `.gitea/workflows` and falls back to `.github/workflows` only when the first
  does not exist (`ListWorkflows` in Gitea's source, release/v1.23; on `main`, the first existing
  directory of `setting.Actions.WorkflowDirs`). kurita has `.gitea/workflows/ci.yml`, so the
  private Git server never runs this workflow.
- **GitHub's arm64 hosted runners** are free for public repositories; while private, `ci.yml`
  builds amd64 only (0005, "Context").
- **The event payload's `repository`** has `visibility` (`public`, `private` or `internal`) and
  `private`, both required in the schema of octokit/webhooks (`common/repository.schema.json`).
  GitHub's webhook reference does not list `visibility`; `ci.yml` already reads `private`.
- **A job's outputs from a matrix:** each leg may set an output of its own name; "An output with an
  empty value is not set, so it does not override a value set by another matrix job" (GitHub's
  documentation, "Defining outputs for jobs").
- **A local build** (linux/arm64, Docker 29) of the `runtime` target with cargo-auditable 0.7.7
  kept the `.dep-v0` section through the release profile's strip and LTO and the static musl link.
  syft 1.55.0 read the `docker save` archive of that image (`docker-archive:`) and listed
  `pkg:cargo/kurita@0.1.0-dev`, `pkg:cargo/kube@4.2.1` and distroless's Debian packages, and
  `--source-name` named the SBOM's component. The archive's `manifest.json` named the image's
  config digest, which `docker image inspect` reported as the image's ID.

## Alternatives considered

- **Push from the build job, as kausa does, and guard each publishing step.** The image job of
  kausa logs in and pushes; a rehearsal would need a condition on the login, the push, and every
  step of the later jobs, and the build job would hold `packages: write` on pull requests. Several
  guards are several places to get wrong. Rejected for one job-level guard (Decision, point 9).
- **Rehearse with `workflow_dispatch` only.** It cannot run a branch's workflow before that
  workflow is on `main`, and nothing starts it when the Dockerfile or the chart changes. Rejected.
- **A separate rehearsal workflow.** Two files that drift: the rehearsal would pass while the file
  that publishes is broken. Rejected.
- **Rehearse the pushes on a throwaway registry** (a registry container as a job service; kausa's
  0023 planned such a rehearsal by hand before its v0.6.0). It would also check `docker push`, the
  index, `helm push` and the registry checks, but not the signatures or the attestations, which
  need Sigstore and GitHub's API; it adds a third-party image to CI. Not now: those commands are
  kausa's, which ran in its releases. It can come later as its own change.
- **One build job per architecture** instead of a matrix. Same result; the matrix keeps `ci.yml`'s
  visibility expression in one form. Taken: the matrix.

## Decision

1. **A release starts with a tag** `vX.Y.Z` on `main` (`.github/workflows/release.yml`, trigger
   `push: tags: ['v[0-9]+.[0-9]+.[0-9]+']`). Its `version` job refuses a tag that is not on `main`,
   whose version differs from `Cargo.toml`'s or the chart's `version` or `appVersion`, or that
   has no dated section in `CHANGELOG.md`. As kausa's 0012; no `latest` tag.
2. **The image** is `ghcr.io/fedeam/kurita:X.Y.Z`, a multi-architecture index of two native builds
   (linux/amd64 on `ubuntu-24.04`, linux/arm64 on `ubuntu-24.04-arm`), with the tags `X.Y.Z-amd64`
   and `X.Y.Z-arm64` for its parts. As kausa's 0012. **Differs:** the `build` job only builds,
   checks (platform, user `65532:65532`, `--version` prints the version) and saves the image with
   `docker save`; the `publish` job loads each checked archive, pushes it, and refuses unless the
   registry holds one platform's manifest whose config is the archive's.
3. **The binary is auditable:** the Dockerfile's build stage runs `cargo auditable build` (0.7.7,
   pinned with its checksums) and fails without the `.dep-v0` section. As kausa's 0023.
4. **An SBOM per architecture:** CycloneDX 1.6 by syft, checked to name kurita's version, `kube`
   and the Debian packages, attested to that architecture's image digest with `actions/attest`,
   and attached to the release. As kausa's 0023. **Differs:** syft reads the saved archive, not
   the registry, so that the rehearsal makes the same SBOM; its component is named
   `ghcr.io/fedeam/kurita`, version `X.Y.Z-<arch>`.
5. **The chart** goes to `oci://ghcr.io/fedeam/charts/kurita`, version `X.Y.Z`; the registry's
   manifest must have the packaged `kurita-X.Y.Z.tgz` as its one layer. The same `.tgz` is a
   release asset. As kausa's 0023. **Differs:** Helm 3.16.1, the version the `ci` target checks
   the chart with (kausa has moved to Helm 4); and no Artifact Hub listing (no
   `charts/artifacthub-repo.yml`, no `artifacthub` job), which waits for its own decision.
6. **Signatures and provenance without keys:** cosign keyless signs the index (`--recursive`, so
   each architecture too), the chart and `SHA256SUMS` (a bundle); GitHub attests the SLSA build
   provenance of the index, the chart, and the `.tgz` with `SHA256SUMS`, kept as
   `kurita-X.Y.Z.intoto.jsonl`. No secret is configured. As kausa's 0012 and 0023.
7. **The release** has the `.tgz`, both SBOMs, `SHA256SUMS`, `SHA256SUMS.sigstore.json` and the
   `.intoto.jsonl`. Its notes are the version's `CHANGELOG.md` section, how to install, and how to
   verify: 0005 step 28's commands with the digests filled in, and the `gh attestation verify`
   form. As kausa's 0012. **A published release is final:** `publish` stops if the release exists;
   before that, a rerun pushes again.
8. **Least privilege per job, hand-offs by digest.** `version`, `build`, `sbom` and `package` have
   `contents: read` and no registry login or OIDC token. `publish` has `packages: write`,
   `id-token: write` and `attestations: write`; `release`, which runs no downloaded tool, has
   `contents: write`. Each job checks the files it downloads against the SHA-256 the job that made
   them wrote in its outputs, and `publish` checks what it pushed against the registry. As kausa;
   the hand-off of images as archives is the difference of point 2.
9. **One guard.** Nothing before `publish` can push, sign or attest, and `publish` runs only when
   its job-level `if` holds:

   ```yaml
   if: >-
     github.server_url == 'https://github.com'
     && github.repository == 'fedeam/kurita'
     && github.event_name == 'push'
     && startsWith(github.ref, 'refs/tags/v')
     && github.event.repository.visibility == 'public'
   ```

   GitHub, not the private Git server; this repository, not a fork; a tag push, never a pull
   request; and a public repository, so that nothing reaches the transparency log or GHCR while it
   is private. `release` needs `publish`, so it is skipped with it, and no job uses `always()`.
   Gitea does not read the file (Context), and the first condition stops it if it ever did.
10. **The rehearsal is the same workflow on `pull_request`**, for changes to the workflow, the
    `Dockerfile`, `charts/**` or `Cargo.toml` (where the version is). It runs `version` (the
    chart's `version` and `appVersion` equal `Cargo.toml`'s), `build`, `sbom` and `package`: the
    image of each architecture, the SBOMs and their checks, `helm package` and its metadata,
    `SHA256SUMS`, and the notes, filled once with zero digests to prove no placeholder is left
    (from the version's `CHANGELOG.md` section, or `Unreleased` until it has one). `publish` is
    skipped by point 9. Changes to `CHANGELOG.md` alone do not start it: nearly every pull request
    has one.
11. **While the repository is private, only linux/amd64 is built,** by the same matrix expression
    on `github.event.repository.private` as `ci.yml`. 0005 step 18's grep finds that expression,
    the `ARCHES` variable built the same way, and the comments that say the repository is
    private, the one above `publish` included; all of them go with `ci.yml`'s after the
    visibility change. The `visibility == 'public'` condition of point 9 does not match that
    grep and stays.
12. **Pins.** Only GitHub's own actions, by full commit SHA: `actions/checkout` v7.0.1,
    `actions/upload-artifact` v7.0.2, `actions/download-artifact` v8.0.2,
    `actions/attest-build-provenance` v4.2.2 and `actions/attest` v4.2.2, the same as kausa's.
    Downloaded tools, by version and SHA-256 from their releases: syft v1.55.0 (its checksums
    file, whose cosign bundle verifies), cosign v3.1.4 (its checksums file, signed, and GitHub's
    asset digest), helm v3.16.1 (get.helm.sh's `.sha256sum`, the Dockerfile's pin) and
    cargo-auditable 0.7.7 (its `.sha256` files). The same versions as kausa's where both use one.
    They are bumped by hand; Dependabot moves the actions.

## Consequences

- **No release while private.** A tag pushed before publication builds linux/amd64 and stops at
  `publish`; 0005 already forbids it. The first release builds linux/arm64 for the first time in
  this workflow (`ci.yml` builds the same target on that runner once public).
- **The rehearsal does not cover** the pushes, the index, the signatures, the attestations or the
  release itself: those run first on v0.1.0, as kausa's commands did on its releases. If one
  fails, the release does not exist yet and a rerun repeats the pushes (point 7).
- **GHCR creates new packages private** (kausa's 0012): after the first release, `kurita` and
  `charts/kurita` are made public by hand, before step 28's logged-out verification.
- **Hypotheses:** the push payload carries `repository.visibility` (if not, `publish` never runs,
  which fails closed and is seen on the first tag); Helm 3.16.1 pushes the chart with the media
  types `publish` checks, as Helm 4 does for kausa; the runners' Docker keeps the config digest
  through `docker save`, `docker load` and `docker push` (seen locally; `publish` refuses
  otherwise).
- **Costs:** a runtime build per architecture on pull requests that touch the paths of point 10;
  four tools bumped by hand.
- **Docs, same change:** `SECURITY.md` (build tools and the release workflow's permissions),
  `docs/index.md`, `AGENTS.md` (CI), the Dockerfile's comments and `.github/dependabot.yml`. kurita
  has no install how-to yet, so the verify commands live in each release's notes and in 0005 step
  28; a how-to with a "Verify a release" section comes with the first release.
