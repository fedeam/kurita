# Set up a development environment and run the checks

Install the toolchain, build kurita and run the same checks as CI before proposing a change. CI is
built as in kausa, every check inside one pinned container build; why, in kausa's ADR 0003:
[Run CI in one pinned container build, on GitHub Actions and Gitea
Actions](https://github.com/fedeam/kausa/blob/main/docs/adr/0003-ci-in-one-pinned-container-build.md).

Status as of 2026-11-28: `kurita --version`, `kurita --help` and `kurita run`, the loop that wires
the strict parse of kausa's Incidents, the live reads, the decision library, the record, the
metrics, the log and the leader election ([The loop](../reference/loop.md)), and the checks run
over it. The loop is tested with scripted answers and a fake API server behind the client, and
as a process in `tests/run.rs`, against a fake API server on a loopback port. The live
reads are tested with no cluster and no network but loopback: against a fake API service in the
unit tests, three of which also send requests to a loopback listener (one of kube's retry layer,
two of the Incident parse feeding the live reads), and in `tests/memory.rs`, its own test binary,
whose fake server answers on a loopback port. That test caps the heap at the memory bound of [Live
reads](../reference/live-reads.md#memory) and prints, after each scenario, the highest heap so far,
cumulative over the scenarios before it: an upper bound of each one's (`cargo test --locked --test
memory` runs it alone; `cargo test` runs it too). The record's tests read the Remediation's schema
in `charts/kurita/files/`, and those of the `Proposed` Event read
`docs/adr/0006-security-model-and-action-catalog.md` and `docs/reference/proposed-event.md`.
`.dockerignore` is an allowlist and the `ci` image gets only what it lets through, so a file a test
reads must be listed there, or `cargo test` in the image does not compile. The endpoint's tests
answer clients on a loopback listener, and the metrics' tests compare the whole exposition with
`tests/golden/metrics.prom`; after an intended change to the registry, regenerate it with
`KURITA_UPDATE_GOLDEN=1 cargo test --locked --lib the_exposition_matches_its_golden_file` and read
its diff before committing it. The chart in `charts/kurita` is linted and rendered with no cluster
by `tests/chart/render.sh` ([Helm chart](../reference/helm-chart.md)), which also compares the
arguments it renders with `tests/chart/args.json`; `tests/chart.rs` parses each of them with
`kurita run`'s parser. After an intended change to the chart's arguments, regenerate that file with
`KURITA_UPDATE_GOLDEN=1 tests/chart/render.sh` and read its diff before committing it. The tests
in kind, which install the chart and run kurita's image against an API server, are not among
these checks and no pull request runs them: they are run by hand ([Run the end-to-end tests in
kind](run-the-kind-tests.md)). There are no alerting rules yet, so `promtool` only lints the
exposition, with `promtool check metrics < tests/golden/metrics.prom`. The
first build downloads the dependencies from crates.io.

## Before you start

- **Rust** through [rustup](https://rustup.rs). `rust-toolchain.toml` pins the Rust release, with
  clippy and rustfmt, the same release as the CI image; rustup installs it the first time you run
  `cargo` in the checkout. This page does not repeat the release, so that Dependabot's update of
  `rust-toolchain.toml` leaves nothing behind.
- **cargo-deny** and **cargo-audit**, for the dependency policy and the RustSec advisories.
- **gitleaks**, for the secret scan.
- **helm** and **jq**, for the chart's lint and `tests/chart/render.sh`.
- **promtool**, for the metrics exposition. It comes in the Prometheus release archive, not as a
  cargo tool; the `PROMETHEUS_VERSION` `ARG` in the `Dockerfile` is the version.
- **Docker** (BuildKit or the classic builder), for the CI target.

Use the versions the CI image pins: the `*_VERSION` `ARG`s in the `Dockerfile`. This page does
not repeat them, so that a bump in the `Dockerfile` leaves nothing behind. Install cargo tools
with `--locked` so they build with the dependency versions their authors tested, putting each
version from the `Dockerfile` after the `@`:

```sh
cargo install --locked cargo-deny@<version> cargo-audit@<version>
```

## Steps

1. Clone the repository from GitHub. To propose a change, fork it on GitHub first and clone your
   fork instead:

   ```sh
   git clone https://github.com/fedeam/kurita.git
   cd kurita
   ```

2. Build and run:

   ```sh
   cargo build --locked
   cargo run --locked -- --version
   ```

3. Run the checks listed in [Verification (same as CI)](../../AGENTS.md#verification-same-as-ci),
   in that order. That list is the only copy outside the `Dockerfile`; this page does not repeat
   it. Its last command, `docker build --target ci .`, repeats the checks inside the pinned CI
   image on Linux.

4. If you want, build the image and run it:

   ```sh
   docker build --target runtime -t kurita .
   docker run --rm kurita
   ```

   On an arm64 Mac this builds for linux/arm64, the same platform as the Gitea Actions runner
   that checks `main`. GitHub's hosted runners, which check pull requests, are linux/amd64; to
   reproduce them, add `--platform linux/amd64` (emulated, and much slower).

## Verify

Every command in steps 2 to 4 exits with code `0`. `gitleaks` ends with `no leaks found`, and
`docker run --rm kurita` prints `kurita` and the version.

## If something fails

- **`cargo fmt` reports a diff** → the code is not formatted → run `cargo fmt --all` and commit
  the result.
- **`cargo clippy` fails on a warning** → CI treats warnings as errors → fix the code. An
  `#[allow(...)]` needs a comment that says why.
- **`cargo deny --locked check` rejects a license, a source or a banned crate** → a new or
  updated dependency does not fit the policy in `deny.toml` → explain the dependency in the pull
  request before touching the policy.
- **`cargo audit` or `cargo deny check advisories` cannot fetch the advisory database** → both
  download the RustSec advisory database, and `cargo audit` also refreshes the crates.io index →
  work offline with the cached copy (`cargo audit --no-fetch`, `cargo deny --offline check`), and
  run the full check before pushing.
- **`gitleaks` finds something** → do not commit it. If it is a real secret, remove it and rotate
  it at its source, because it may already be in the history. If it is a false positive in a
  fixture, replace the value with an obviously fake one instead of allowlisting it.
- **`tests/chart/render.sh` prints `FAIL:` lines** → a template no longer renders what
  [Helm chart](../reference/helm-chart.md) says, or a value is no longer refused as it says → fix
  the template, or, for a change the ADRs decide, change the page and the expectation in the
  script together. A rule more or a verb more fails on purpose: permissions change only with their
  ADR.
- **The test `the_licenses_directory_matches_the_license_files` fails** → a file in `LICENSES/`
  no longer matches `LICENSE-MIT` or `LICENSE-APACHE` → copy the root file over it.
- **`docker build --target ci .` fails with `secret scan: the build context has no readable git
  repository`** → the build runs from a git worktree, whose `.git` is a file that points outside
  the build context, so the secret scan would have nothing to read → run the build from a clone
  (`git clone --branch <branch> <worktree> <dir>`, then `docker build --target ci <dir>`).
- **`docker build --target runtime .` fails in `psm`'s build script with `failed to find tool
  "<arch>-linux-musl-gcc"`** → the C compiler for the musl target is missing → the `build` stage
  installs `musl-tools` and sets `CC_<triple>=musl-gcc`; a native musl build outside the
  `Dockerfile` needs the same.
- **`docker build --target ci .` passes locally but fails in CI** → check the platform (amd64 on
  GitHub, arm64 on Gitea) and that the file the build needs is in the `.dockerignore` allowlist.
