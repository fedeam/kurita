# 0002. Write kurita in Rust and license it MIT OR Apache-2.0

- Status: accepted
- Date: 2026-11-24

## Context

kurita is meant to run next to [kausa](https://github.com/fedeam/kausa) in the same clusters,
often small ones on linux/arm64, and to act on them ([Architecture](../explanation/architecture.md)). Two
facts shape the choice:

- kausa is written in Rust and licensed `MIT OR Apache-2.0` (kausa's ADR 0002). Its CI, its
  dependency policy and its image recipe are built for that, and kurita copies them.
- A controller that changes a cluster has to be small, predictable in memory and safe with the
  text it reads, the same properties kausa chose Rust for.

## Alternatives considered

- **Go with controller-runtime:** the ecosystem's default, with more potential contributors. It
  would split the two projects' toolchains, CI and dependency policy for no gain the maintainer
  needs.

## Decision

kurita is written in Rust and licensed `MIT OR Apache-2.0`, with the two texts in `LICENSE-MIT` and
`LICENSE-APACHE` and copies under `LICENSES/` (the REUSE layout, which the OpenSSF Best Practices
badge looks for; a unit test keeps them equal). The maintainer, FedeAM, approved this on
2026-11-24 with the plan that created the repository.

Dependencies arrive with the code that needs them; the skeleton has none. The Kubernetes client
crate is chosen with the first code that talks to a cluster.

## Consequences

- The toolchain is pinned in `rust-toolchain.toml` and in the CI image's base, and Dependabot moves
  both together.
- Every dependency has to be compatible with distributing kurita under `MIT OR Apache-2.0`;
  `deny.toml` checks the licenses of the whole crate graph and, as of 2026-11-24, allows only
  those two.
- Contributions are licensed inbound as the project is licensed outbound, with no CLA and no DCO
  sign-off ([Contributing to kurita](../../CONTRIBUTING.md)).

Update 2026-11-24: the first dependencies came with the live reads (`src/live_reads/`), the first
code that talks to a cluster. The Kubernetes client is `kube` 4.2.0 with only its `client` feature
(no TLS crate; the feature also compiles in kube-client's kubeconfig reader and tokio's runtime,
network and signal parts), with `k8s-openapi` 0.28.0 (`v1_32`), `tokio` 1.54.1 (`time`), `http`
1.5.0, `http-body` 1.1.0, `serde` 1.0.229 (`std`) and `serde_json` 1.0.154; the tests add `tower`
0.5.3, `bytes` 1.12.1 and `cap` 0.1.2. Every version is the one kausa locks, except `cap`, which
kausa does not use. The reason for each is beside it in `Cargo.toml`. So the Consequences bullet
above no longer holds as written: `deny.toml` also allows two licenses besides `MIT` and
`Apache-2.0`, both permissive and both the same entries as kausa's. `BSD-3-Clause` is for
`encoding_rs` (`(Apache-2.0 OR MIT) AND BSD-3-Clause`), under the kubeconfig parser, and
`Unicode-3.0` for the Unicode data in `unicode-ident` (`(MIT OR Apache-2.0) AND Unicode-3.0`),
under every procedural macro of the graph. Both permit distributing kurita under
`MIT OR Apache-2.0`, which does not change.

Update 2026-11-25: `kube` is 4.2.1 since the fix for RUSTSEC-2026-0600 (CHANGELOG.md).

Update 2026-11-27: TLS came with the binary that builds a client, `kurita run`: an in-cluster API
server is reached over HTTPS only, and kube-client without a TLS feature refuses an `https` URL.
`kube` now has the `rustls-tls` and `ring` features, as kausa's: rustls with ring, no OpenSSL and no
aws-lc, which `tests/dependencies.rs` checks in `Cargo.lock`. They bring 38 crates into the lock,
most of them the platform verifier's crates for other systems. `deny.toml` allows two more
permissive licenses for them, the same entries as kausa's: `ISC` for `ring`, `rustls-webpki` and
`untrusted`, and `CDLA-Permissive-2.0` for the root certificates of `webpki-root-certs`;
`BSD-3-Clause` also covers `subtle`. Distributing kurita under `MIT OR Apache-2.0` does not change.

Update 2026-12-15: `kube` is 5.3.0 and `k8s-openapi` 0.29.0, with its `v1_33` feature in place of
`v1_32`. kube 5 needs `k8s-openapi` 0.29, which has no feature older than `v1_33`, and Kubernetes
1.32 is past its end of support upstream. The feature is the oldest Kubernetes kurita supports, so
the minimum is now 1.33 (the chart's `kubeVersion`, `>=1.33.0-0`). No source change; `deny.toml`
does not change.
