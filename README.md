# kurita

![repository: public](https://img.shields.io/badge/repository-public-0969da) ![internet: no](https://img.shields.io/badge/internet-no-0969da "kurita is meant to serve nothing on the internet") ![status: in development](https://img.shields.io/badge/status-in%20development-9a6700)

![license: MIT OR Apache-2.0](https://img.shields.io/badge/license-MIT%20OR%20Apache--2.0-0969da) ![rust: 1.99+](https://img.shields.io/badge/rust-1.99%2B-0969da)

> **What it is meant to do:** propose, and later apply, remediations for the incidents that
> [kausa](https://github.com/fedeam/kausa) detects in a Kubernetes cluster, from a closed list of
> actions, after checking the failure again on the live objects.
>
> **Status as of 2026-12-17: [v0.1.0](https://github.com/fedeam/kurita/releases/tag/v0.1.0)
> was released on 2026-12-17; it only proposes.** `kurita run` wires the modules into one loop: it
> takes a Lease, lists its Remediations, reads kausa's Incidents, checks each again on the live
> objects, decides with the rules table and records a proposal and its Event, while it serves its
> metrics. The release publishes a signed image, `ghcr.io/fedeam/kurita`, and the chart in
> `charts/kurita` at `oci://ghcr.io/fedeam/charts/kurita` ([0009](docs/adr/0009-releases.md)); its
> release notes and [Install kurita with Helm](docs/how-to/install-with-helm.md) carry the
> commands to install and verify them. Beyond fake API servers, it has run only in the end-to-end
> tests in kind, run by hand, which install the chart; nothing is applied;
> [0008](docs/adr/0008-contract-with-kausa.md) was accepted on 2026-12-07.
>
> The `internet: no` badge means kurita is meant to run inside its users' clusters and serve
> nothing on the internet.

## Plan

- **v0.1, propose only:** take an incident kausa published, check it again, and propose one action
  from a closed list, or none.
- **v0.2, apply two actions** (the candidates: undo a stuck rollout, delete evicted Pods), off by
  default, only for workloads that opt in, and only if v0.1 meets its measured bars first. As of
  2026-11-24 it does not: the rules table was measured and met neither accuracy bar, so v0.2 waits
  for a new measurement on unseen cases and its own ADR
  ([0007](docs/adr/0007-the-decider.md)).

The design and its commitments: [Architecture](docs/explanation/architecture.md) and the
[Security policy](SECURITY.md). The scope is decided in
[0001](docs/adr/0001-scope-and-positioning.md), and the security model and action catalog of
v0.1 in [0006](docs/adr/0006-security-model-and-action-catalog.md), and the decider in
[0007](docs/adr/0007-the-decider.md): the rules table alone, with no model. Execution is not
decided, and the contract with kausa was accepted in
[0008](docs/adr/0008-contract-with-kausa.md) on 2026-12-07, with kausa's ADR 0028.
The map of the code: [ARCHITECTURE.md](ARCHITECTURE.md).

**Similar projects.** Two projects are close:
[nvsentinel-capi-remediator](https://github.com/petasus-ai/nvsentinel-capi-remediator) maps the
records of another tool (NVSentinel) to a closed list of actions with a table it ships, for GPU
nodes through Cluster API. [KubeResolve](https://github.com/silasfrancis/kube-resolve) maps cause
categories to restart, scale or rollback, from its own diagnosis of alerts. As of 2026-12-17, in a
bounded search, no project was found that does this for another tool's workload incidents
([Remediation landscape, repeated on
2026-12-17](docs/research/2026-12-17-remediation-landscape.md)).

## Build

```sh
cargo run --locked -- --version
docker build --target ci .
```

More in [Set up a development environment and run the checks](docs/how-to/develop.md).

## Documentation

[The documentation front page](docs/index.md) · [Contributing to kurita](CONTRIBUTING.md) ·
[Changelog](CHANGELOG.md)

## License

Licensed under either of [Apache License, Version 2.0](LICENSE-APACHE) or
[MIT license](LICENSE-MIT) at your option.

Unless you explicitly state otherwise, any contribution intentionally submitted for inclusion in
the work by you, as defined in the Apache-2.0 license, shall be dual licensed as above, without
any additional terms or conditions.
