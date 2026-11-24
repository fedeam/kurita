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
