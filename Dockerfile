# CI image for kurita: every check runs here, so the Gitea job, the GitHub job and a developer
# machine run the same thing. Build it from a git checkout with full history (the secret scan
# reads .git):
#
#     docker build --target ci .
#
# Nothing from this image is pushed or shipped.
#
# The runtime target is the image of the binary: a static binary on distroless, for the
# architecture of the build:
#
#     docker build --target runtime -t kurita .
#
# As of 2026-11-28 that binary prints its version (the image's default argument), its help, or
# runs `kurita run`, the loop. Nothing is published from here: the release workflow
# (.github/workflows/release.yml, docs/adr/0009-releases.md) builds this target for a tag and
# publishes it with the chart in charts/kurita, which is checked here.
#
# It comes after the ci target on purpose: the classic builder builds every stage up to the target,
# so `--target ci` never compiles the release binary, and `--target runtime` runs the checks first.
# The Gitea job, which has only the classic builder, cuts the file from the build stage's FROM line
# on, so the build and runtime stages must stay last and must not use the ci stage.
#
# It works with BuildKit and with the classic builder (a runner without buildx falls back to the
# classic one): no RUN --mount, no heredocs, no ADD --checksum, and TARGETARCH, which only
# BuildKit sets, falls back to the architecture of the build container.
#
# The same file as kausa's (https://github.com/fedeam/kausa), less what kurita does not have yet:
# no alerting rules, so promtool only lints the metrics. That comes back with the change that needs
# it.

# Same release as rust-toolchain.toml: Dependabot moves both in one pull request (the "rust" group
# in .github/dependabot.yml). The slim variant keeps the image small on the runner's shared disk.
FROM rust:1.100.0-slim-trixie@sha256:24516ae4487ab804e3db145c93f7240e58e225587ab9b7c62ea31a218727bf67 AS ci

ARG TARGETARCH

# curl downloads the pinned tools below, retrying, and the checksum still decides. git is needed
# by cargo-deny 0.20 (it fetches the advisory database with the git command) and by gitleaks (it
# reads the history with git log). jq reads the rendered chart in tests/chart/render.sh. apt
# checks the signatures of the Debian packages.
RUN set -eu; \
    apt-get update; \
    DEBIAN_FRONTEND=noninteractive apt-get install -y --no-install-recommends ca-certificates curl git jq; \
    rm -rf /var/lib/apt/lists/*

# The image ships rustup's minimal profile; clippy and rustfmt come from the same release.
RUN rustup component add clippy rustfmt

# Pinned tools, each checked against a SHA-256 before it is installed. Dependabot does not update
# these ARGs: bump the version and both checksums by hand, from the new release; the build fails
# until they match.

# cargo-deny: dependency policy (deny.toml). Checksums: the .sha256 file published next to each
# archive in the release, https://github.com/EmbarkStudios/cargo-deny/releases
ARG CARGO_DENY_VERSION=0.20.2
ARG CARGO_DENY_SHA256_AMD64=9f12ed4c49936e09b48bf862b595cde2fe64fcbd9d74dfacac6131ca824c8d5f
ARG CARGO_DENY_SHA256_ARM64=995c82be0defc7a025cae49a2aa2644ce8245c9a3318fc4103907c6a285e8c7d
RUN set -eu; \
    arch="${TARGETARCH:-$(dpkg --print-architecture)}"; \
    case "$arch" in \
      amd64) triple=x86_64-unknown-linux-musl; sum="$CARGO_DENY_SHA256_AMD64" ;; \
      arm64) triple=aarch64-unknown-linux-musl; sum="$CARGO_DENY_SHA256_ARM64" ;; \
      *) echo "no pinned cargo-deny for architecture '$arch'" >&2; exit 1 ;; \
    esac; \
    name="cargo-deny-$CARGO_DENY_VERSION-$triple"; \
    curl --proto '=https' --tlsv1.2 -fsSL --connect-timeout 20 --retry 5 --retry-all-errors -o /tmp/cargo-deny.tar.gz \
      "https://github.com/EmbarkStudios/cargo-deny/releases/download/$CARGO_DENY_VERSION/$name.tar.gz"; \
    echo "$sum  /tmp/cargo-deny.tar.gz" | sha256sum -c -; \
    tar -xzf /tmp/cargo-deny.tar.gz -C /tmp "$name/cargo-deny"; \
    install -m 0755 "/tmp/$name/cargo-deny" /usr/local/bin/cargo-deny; \
    rm -rf /tmp/cargo-deny.tar.gz "/tmp/$name"; \
    cargo-deny --version

# cargo-audit: RustSec advisories. Its releases (https://github.com/rustsec/rustsec/releases)
# publish no checksum file; these are the SHA-256 digests GitHub reports for the release assets:
#   gh api repos/rustsec/rustsec/releases/tags/cargo-audit%2Fv<version> --jq '.assets[].digest'
# There is no musl build for arm64, so arm64 uses the glibc one.
ARG CARGO_AUDIT_VERSION=0.22.2
ARG CARGO_AUDIT_SHA256_AMD64=7fb9497f8594b389e5fce5ef9b92db08432996895b2e0c5a0167a69ed445c428
ARG CARGO_AUDIT_SHA256_ARM64=c6603814ddaa45e51263dafd31c0ac98808f688d26f7395804f9670b0fd599dd
RUN set -eu; \
    arch="${TARGETARCH:-$(dpkg --print-architecture)}"; \
    case "$arch" in \
      amd64) triple=x86_64-unknown-linux-musl; sum="$CARGO_AUDIT_SHA256_AMD64" ;; \
      arm64) triple=aarch64-unknown-linux-gnu; sum="$CARGO_AUDIT_SHA256_ARM64" ;; \
      *) echo "no pinned cargo-audit for architecture '$arch'" >&2; exit 1 ;; \
    esac; \
    name="cargo-audit-$triple-v$CARGO_AUDIT_VERSION"; \
    curl --proto '=https' --tlsv1.2 -fsSL --connect-timeout 20 --retry 5 --retry-all-errors -o /tmp/cargo-audit.tgz \
      "https://github.com/rustsec/rustsec/releases/download/cargo-audit%2Fv$CARGO_AUDIT_VERSION/$name.tgz"; \
    echo "$sum  /tmp/cargo-audit.tgz" | sha256sum -c -; \
    tar -xzf /tmp/cargo-audit.tgz -C /tmp "$name/cargo-audit"; \
    install -m 0755 "/tmp/$name/cargo-audit" /usr/local/bin/cargo-audit; \
    rm -rf /tmp/cargo-audit.tgz "/tmp/$name"; \
    cargo-audit --version

# gitleaks: secret scan of the full git history. Checksums: gitleaks_<version>_checksums.txt in
# the release, https://github.com/gitleaks/gitleaks/releases
ARG GITLEAKS_VERSION=8.30.1
ARG GITLEAKS_SHA256_AMD64=551f6fc83ea457d62a0d98237cbad105af8d557003051f41f3e7ca7b3f2470eb
ARG GITLEAKS_SHA256_ARM64=e4a487ee7ccd7d3a7f7ec08657610aa3606637dab924210b3aee62570fb4b080
RUN set -eu; \
    arch="${TARGETARCH:-$(dpkg --print-architecture)}"; \
    case "$arch" in \
      amd64) asset=x64; sum="$GITLEAKS_SHA256_AMD64" ;; \
      arm64) asset=arm64; sum="$GITLEAKS_SHA256_ARM64" ;; \
      *) echo "no pinned gitleaks for architecture '$arch'" >&2; exit 1 ;; \
    esac; \
    curl --proto '=https' --tlsv1.2 -fsSL --connect-timeout 20 --retry 5 --retry-all-errors -o /tmp/gitleaks.tar.gz \
      "https://github.com/gitleaks/gitleaks/releases/download/v$GITLEAKS_VERSION/gitleaks_${GITLEAKS_VERSION}_linux_$asset.tar.gz"; \
    echo "$sum  /tmp/gitleaks.tar.gz" | sha256sum -c -; \
    tar -xzf /tmp/gitleaks.tar.gz -C /tmp gitleaks; \
    install -m 0755 /tmp/gitleaks /usr/local/bin/gitleaks; \
    rm -f /tmp/gitleaks.tar.gz /tmp/gitleaks; \
    gitleaks version

# helm: lints and renders the chart in charts/. Checksums: the .sha256sum file published next to
# each archive, https://github.com/helm/helm/releases (the archives are on get.helm.sh). Helm 3,
# not kausa's 4: tests/chart/render.sh was written and run against 3.16.1.
ARG HELM_VERSION=3.16.1
ARG HELM_SHA256_AMD64=e57e826410269d72be3113333dbfaac0d8dfdd1b0cc4e9cb08bdf97722731ca9
ARG HELM_SHA256_ARM64=780b5b86f0db5546769b3e9f0204713bbdd2f6696dfdaac122fbe7f2f31541d2
RUN set -eu; \
    arch="${TARGETARCH:-$(dpkg --print-architecture)}"; \
    case "$arch" in \
      amd64) sum="$HELM_SHA256_AMD64" ;; \
      arm64) sum="$HELM_SHA256_ARM64" ;; \
      *) echo "no pinned helm for architecture '$arch'" >&2; exit 1 ;; \
    esac; \
    curl --proto '=https' --tlsv1.2 -fsSL --connect-timeout 20 --retry 5 --retry-all-errors -o /tmp/helm.tar.gz \
      "https://get.helm.sh/helm-v$HELM_VERSION-linux-$arch.tar.gz"; \
    echo "$sum  /tmp/helm.tar.gz" | sha256sum -c -; \
    tar -xzf /tmp/helm.tar.gz -C /tmp "linux-$arch/helm"; \
    install -m 0755 "/tmp/linux-$arch/helm" /usr/local/bin/helm; \
    rm -rf /tmp/helm.tar.gz "/tmp/linux-$arch"; \
    helm version --short

# promtool: lints the metrics exposition kurita renders (tests/golden/metrics.prom). It ships only
# inside the Prometheus release archive. Same release as kausa's, so both projects check with the
# same tool. Checksums: sha256sums.txt in the release, https://github.com/prometheus/prometheus/releases
ARG PROMETHEUS_VERSION=3.15.1
ARG PROMETHEUS_SHA256_AMD64=6a726885328ad9efebbf36e876ce2fb6225468a71fd1e7ce3ba666d5f4d97a84
ARG PROMETHEUS_SHA256_ARM64=ceb6d21493c37ca0b4513b147642797c68cf39a0f50a444d50e1e80c74f21b26
RUN set -eu; \
    arch="${TARGETARCH:-$(dpkg --print-architecture)}"; \
    case "$arch" in \
      amd64) sum="$PROMETHEUS_SHA256_AMD64" ;; \
      arm64) sum="$PROMETHEUS_SHA256_ARM64" ;; \
      *) echo "no pinned promtool for architecture '$arch'" >&2; exit 1 ;; \
    esac; \
    name="prometheus-$PROMETHEUS_VERSION.linux-$arch"; \
    curl --proto '=https' --tlsv1.2 -fsSL --connect-timeout 20 --retry 5 --retry-all-errors -o /tmp/prometheus.tar.gz \
      "https://github.com/prometheus/prometheus/releases/download/v$PROMETHEUS_VERSION/$name.tar.gz"; \
    echo "$sum  /tmp/prometheus.tar.gz" | sha256sum -c -; \
    tar -xzf /tmp/prometheus.tar.gz -C /tmp "$name/promtool"; \
    install -m 0755 "/tmp/$name/promtool" /usr/local/bin/promtool; \
    rm -rf /tmp/prometheus.tar.gz "/tmp/$name"; \
    promtool --version

# The checks run as an unprivileged user.
RUN groupadd --gid 10001 ci \
 && useradd --uid 10001 --gid 10001 --create-home --shell /usr/sbin/nologin ci \
 && install -d -o 10001 -g 10001 /home/ci/kurita
WORKDIR /home/ci/kurita
USER 10001:10001
# A toolchain that does not match rust-toolchain.toml fails the build instead of being downloaded.
ENV RUSTUP_AUTO_INSTALL=0

COPY --chown=10001:10001 . .

# The commands of "Verification (same as CI)" in AGENTS.md, in the same order; gitleaks adds only
# output flags (--no-banner --no-color --verbose). Each RUN is one check, so a failure names it.
#
# The order is a security control. clippy and the tests compile and run code from the crate and
# its dependencies (build scripts, procedural macros, tests), and each RUN keeps what that code
# writes. The base image leaves $CARGO_HOME (whose bin/ comes first in PATH) and $RUSTUP_HOME
# writable for every user, and cargo and the advisory checks write to $CARGO_HOME; the sources and
# target/ belong to the ci user. So that code could replace the tools of every later step, and the
# checks that run no crate code (secret scan, formatting, dependency policy, advisories, the
# chart, the metrics exposition, which promtool reads as a file) come first; nothing but the tests
# runs after clippy.
#
# The advisory checks download the RustSec database and cargo audit refreshes the crates.io
# index; cargo downloads the crates of Cargo.lock from crates.io and checks them against its
# checksums. gitleaks scans every commit reachable in .git; a shallow clone limits it to the
# commits it has.
#
# gitleaks exits 0 when it finds no repository to read ("0 commits scanned"), so the secret scan
# would pass without scanning anything. Before it, this step fails unless the build context is the
# top of a readable git repository with at least one commit. In a git worktree .git is a file that
# points outside the build context, so the build fails here: run it from a clone.
RUN set -eu; \
    top=$(git rev-parse --show-toplevel 2>/dev/null) || top=""; \
    if [ "$top" != "$PWD" ]; then \
      echo "secret scan: the build context has no readable git repository at its top (a git worktree's .git points outside the context); build from a clone" >&2; \
      exit 1; \
    fi; \
    commits=$(git rev-list --count HEAD 2>/dev/null) || commits=0; \
    if [ "$commits" -eq 0 ]; then \
      echo "secret scan: the git repository in the build context has no commits to scan" >&2; \
      exit 1; \
    fi; \
    echo "secret scan: $commits commits to scan"; \
    gitleaks git --no-banner --no-color --redact --verbose .
RUN cargo fmt --all -- --check
RUN cargo deny --locked check
RUN cargo audit
RUN helm lint --strict charts/kurita --set rbac.scope=cluster
RUN helm lint --strict charts/kurita --set rbac.scope=namespaced --set 'rbac.namespaces={team-a}'
RUN tests/chart/render.sh
RUN promtool check metrics < tests/golden/metrics.prom
RUN cargo clippy --locked --all-targets --all-features -- -D warnings
RUN cargo test --locked --all-features

# The release binary, linked statically against musl, so the runtime image needs no libc. Built
# for the architecture of the build: a multi-architecture image is two native builds (the image
# jobs of .github/workflows/ci.yml and release.yml, and the Gitea job for arm64), so no cross
# compiler is needed.
FROM rust:1.100.0-slim-trixie@sha256:24516ae4487ab804e3db145c93f7240e58e225587ab9b7c62ea31a218727bf67 AS build

ARG TARGETARCH

# musl-gcc compiles psm's assembly for the musl target (psm comes with the Kubernetes client:
# kube-client, jsonpath-rust, pest). Without it and the CC_ variables below, the cc crate looks
# for <arch>-linux-musl-gcc, which no Debian package installs, and the build fails. As kausa's
# build stage. curl and xz-utils download and unpack cargo-auditable below (ca-certificates is
# already in the image); apt checks the signatures of the Debian packages.
RUN set -eu; \
    apt-get update; \
    DEBIAN_FRONTEND=noninteractive apt-get install -y --no-install-recommends \
      musl-tools curl xz-utils; \
    rm -rf /var/lib/apt/lists/*

RUN set -eu; \
    arch="${TARGETARCH:-$(dpkg --print-architecture)}"; \
    case "$arch" in \
      amd64) triple=x86_64-unknown-linux-musl ;; \
      arm64) triple=aarch64-unknown-linux-musl ;; \
      *) echo "no musl target for architecture '$arch'" >&2; exit 1 ;; \
    esac; \
    rustup target add "$triple"; \
    echo "$triple" > /etc/kurita-triple

# cargo-auditable: embeds the crate list in the binary (a linker section named .dep-v0, under
# 4 kB), so that the SBOM of each released image, cargo audit bin, grype and Trivy can read it
# (docs/adr/0009-releases.md). The same version and checksums as kausa's. Pinned in this stage,
# not in the ci target: only the release binary needs it. Checksums: the .sha256 file next to each
# archive, https://github.com/rust-secure-code/cargo-auditable/releases (also GitHub's asset
# digests). The install ends with test -x, not a version: `cargo auditable --version` passes the
# flag to cargo and prints cargo's version.
ARG CARGO_AUDITABLE_VERSION=0.7.7
ARG CARGO_AUDITABLE_SHA256_AMD64=7676443367c5e33d9fb22acef63cccb5e9202de12dae1b0579995eb3e2bc7a18
ARG CARGO_AUDITABLE_SHA256_ARM64=c324af56990601354bbf40080f582ba46f8ec8b807a1388e25bb7e429d285c18
RUN set -eu; \
    arch="${TARGETARCH:-$(dpkg --print-architecture)}"; \
    case "$arch" in \
      amd64) triple=x86_64-unknown-linux-musl; sum="$CARGO_AUDITABLE_SHA256_AMD64" ;; \
      arm64) triple=aarch64-unknown-linux-musl; sum="$CARGO_AUDITABLE_SHA256_ARM64" ;; \
      *) echo "no pinned cargo-auditable for architecture '$arch'" >&2; exit 1 ;; \
    esac; \
    name="cargo-auditable-$triple"; \
    curl --proto '=https' --tlsv1.2 -fsSL --connect-timeout 20 --retry 5 --retry-all-errors -o /tmp/cargo-auditable.tar.xz \
      "https://github.com/rust-secure-code/cargo-auditable/releases/download/v$CARGO_AUDITABLE_VERSION/$name.tar.xz"; \
    echo "$sum  /tmp/cargo-auditable.tar.xz" | sha256sum -c -; \
    tar -xJf /tmp/cargo-auditable.tar.xz -C /tmp "$name/cargo-auditable"; \
    install -m 0755 "/tmp/$name/cargo-auditable" /usr/local/bin/cargo-auditable; \
    rm -rf /tmp/cargo-auditable.tar.xz "/tmp/$name"; \
    test -x /usr/local/bin/cargo-auditable

ENV RUSTUP_AUTO_INSTALL=0 \
    CC_x86_64_unknown_linux_musl=musl-gcc \
    CC_aarch64_unknown_linux_musl=musl-gcc
WORKDIR /src
COPY Cargo.toml Cargo.lock rust-toolchain.toml ./
COPY src ./src
# Cargo.toml declares the memory test (tests/memory.rs), and cargo resolves every target when it
# parses the manifest, so the build needs the file to exist. A release build compiles nothing of
# tests/ into the binary.
COPY tests ./tests
# The build fails if the crate list did not survive LTO, strip and static linking.
RUN set -eu; \
    triple=$(cat /etc/kurita-triple); \
    cargo auditable build --locked --release --target "$triple"; \
    readelf -S --wide "target/$triple/release/kurita" | grep -q '\.dep-v0' \
      || { echo "the binary has no .dep-v0 section: no crate list embedded" >&2; exit 1; }; \
    install -m 0755 "target/$triple/release/kurita" /kurita

# The image. distroless static: CA certificates, /etc/passwd with the nonroot user, time zone
# data, and nothing else (no shell, no package manager). The digest is the multi-architecture
# index, so both architectures use the same pin.
FROM gcr.io/distroless/static-debian13:nonroot@sha256:18f4cc26c9ffa7f20a359298be7deadac5c607c8e03a02b8119f1a5fc2f82c99 AS runtime

LABEL org.opencontainers.image.title="kurita" \
      org.opencontainers.image.description="A planned companion to kausa that proposes remediations for the Kubernetes incidents kausa detects" \
      org.opencontainers.image.source="https://github.com/fedeam/kurita" \
      org.opencontainers.image.licenses="MIT OR Apache-2.0"

COPY --from=build /kurita /kurita
# The nonroot user of distroless, by number, so that runAsNonRoot can check it.
USER 65532:65532
ENTRYPOINT ["/kurita"]
CMD ["--version"]
