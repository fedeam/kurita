# Contributing to kurita

Thanks for your interest in kurita. Status as of 2026-11-25: the repository is private and holds
only a skeleton; the binary prints its version and exits, the strict parse of kausa's Incidents, a
decision library, the live reads that feed it, the library of its record, and those of the
arguments of `kurita run`, the metrics with their endpoint, the log line and the leader election
exist, which the binary does not call, so nothing running reads a cluster. This page describes how
changes are made today and how contributions will work once the repository is public. Issues and
ideas will be welcome then; for code, open an issue first so we agree on the approach before you
spend time on it.

## Ground rules

- Read [the documentation front page](docs/index.md),
  [Architecture](docs/explanation/architecture.md) (the starting design),
  [ARCHITECTURE.md](ARCHITECTURE.md) (the map of the code and its invariants) and the decisions
  in [`docs/adr/`](docs/adr/). **A new feature needs an accepted ADR before the code.**
- Everything is written in English: code, comments, docs, commits, issues and pull requests.
- Everyone taking part follows the [Contributor Covenant Code of Conduct](CODE_OF_CONDUCT.md).
- Security vulnerabilities go through the [Security policy](SECURITY.md), never a public issue.
- Never paste real cluster output (logs, events, names, addresses) in an issue, a pull request or
  a fixture: reduce it to an invented example first.

## Build and test

You need Rust through [rustup](https://rustup.rs), which installs the toolchain pinned in
`rust-toolchain.toml`. For the full check you also need `cargo-deny`, `cargo-audit`, `gitleaks`
and Docker ([Set up a development environment and run the checks](docs/how-to/develop.md)). The
tests need no cluster and no credentials.

```sh
cargo build --locked
cargo test --locked
```

Before opening a pull request, run the same checks as CI, listed in
[Verification (same as CI)](AGENTS.md#verification-same-as-ci). The shortest path is
`docker build --target ci .`, which runs them in the CI image.

## Propose a feature

A feature (a new action in the catalog, a new flag, a new mode, a new resource kurita reads or
writes) starts with a **Feature, docs or question** issue. If the maintainer thinks it fits the
scope, the next step is an ADR: a pull request that adds `docs/adr/NNNN-slug.md` with
`Status: proposed`, in the format of the existing ones (Context, Alternatives considered,
Decision, Consequences). The code comes once the ADR is accepted, in a pull request of its own or
together with it. The scope itself is decided in [0001. Remediate kausa's incidents in a
separate controller that proposes first, from a fixed
table](docs/adr/0001-scope-and-positioning.md).

## How decisions are made

kurita has one maintainer, FedeAM, who accepts ADRs and decides what is merged. Decisions are
recorded in [`docs/adr/`](docs/adr/), so that the reason for each one outlives the conversation
that led to it. A contributor who reviews and lands changes over time can be asked to become a
reviewer; that, and anything else about how the project is run, will be written here when it
happens.

## Issues and pull requests

Everything happens on GitHub, at <https://github.com/fedeam/kurita>: issues, pull requests and
reviews. Open an issue with one of its forms: **Bug report**, or **Feature, docs or question**,
which is also the one to open before a pull request that is not a bug fix. Fork the repository,
push a branch to your fork and open a pull request against `main`.

- **Every change goes through a pull request.** Nobody pushes to `main` directly, the maintainer
  included. The maintainer's own branches start from GitHub's `main`.
- **Who merges.** The maintainer merges, after reviewing the pull request. **The maintainer may
  delegate the merge**, to a person or to an agent, for a stated scope and period (for example,
  the pull requests with a given label until a given date). A delegated merge follows every rule
  on this page: the `ci`, `image` and `pr title` checks green (see **CI** below), an accepted ADR
  for a feature, a squash merge with a title that passes the `pr title` check. The delegation
  and its limits are written down by the maintainer before it is used, and it ends on its date.
- **Squash merges.** Pull requests are merged with GitHub's squash button, the only merge method
  the repository allows. Your pull request becomes one commit on `main`: its header is the pull
  request title, followed by GitHub's ` (#<number>)`, and its body the pull request description,
  because the repository is set to build the squash commit that way
  ([Remotes, merges and CI](AGENTS.md#remotes-merges-and-ci)). The commits in your branch are
  squashed, so their messages do not reach `main`.
- **The pull request title** follows
  [Conventional Commits 1.0.0](https://www.conventionalcommits.org/en/v1.0.0/) with a required
  scope: `type(scope): subject`, for example `feat(catalog): propose undoing a stuck rollout`.
  Types: `feat`, `fix`, `perf`, `refactor`, `style`, `test`, `docs`, `build`, `ci`, `chore`,
  `revert`. Subject in the imperative, lowercase start, no trailing period, title up to 64
  characters, so that the header with the number stays within 72. A breaking change takes `!`
  before the colon. The `pr title` check (`.github/workflows/pr-title.yml`) checks the type, the
  scope, the start and end of the subject and the length, and runs again when you edit the
  title. The maintainer may edit the title before merging.
- **The description** says why the change is needed: it becomes the body of the commit.
- **One logical change per pull request.**
- **Tests come with the change.** New functionality and bug fixes add automated tests in the
  same pull request, next to the code they test. A bug fix adds a test that fails without it. A
  pull request without tests says why (documentation, for example).
- **CI.** For every pull request, GitHub Actions run the checks of `docker build --target ci .`
  on linux/amd64 and build the image (`ci` and `image` checks); once the repository is public,
  also on linux/arm64. As of 2026-11-24 the repository is private, its plan offers no branch
  ruleset, and so no check is required by GitHub and nothing stops a merge with a red check. The
  person who merges waits until `ci`, `image` (shown with its runner, `image (ubuntu-24.04)`) and
  `pr title` are green, with `gh pr checks <number> --watch --fail-fast`, which exits non-zero
  on the first failure. Once a ruleset requires those checks, the command takes `--required`.
  Run the checks yourself first ([Build and test](#build-and-test)).
- **After the merge** the maintainer copies `main` to a private Git server where the same build
  runs again on linux/arm64, as a backstop. If it fails there, the maintainer opens an issue on
  GitHub that links your pull request, and the fix is a new pull request.
- **Changelog.** If users will notice your change, add a line under `Unreleased` in the
  [Changelog](CHANGELOG.md).
- Do not add AI attribution trailers or footers. You are responsible for what you submit.
- Do not bypass hooks with `--no-verify`.

## License of contributions

There is no CLA and no DCO sign-off. Contributions are licensed inbound as the project is
licensed outbound: unless you explicitly state otherwise, any contribution intentionally
submitted for inclusion in the work by you, as defined in the Apache-2.0 license, shall be dual
licensed under the [MIT license](LICENSE-MIT) and the [Apache License, Version 2.0](LICENSE-APACHE),
without any additional terms or conditions.
