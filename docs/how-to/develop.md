# Set up a development environment and run the checks

Install the toolchain, build kurita and run the same checks as CI before proposing a change. CI is
built as in kausa, every check inside one pinned container build; why, in kausa's ADR 0003:
[Run CI in one pinned container build, on GitHub Actions and Gitea
Actions](https://github.com/fedeam/kausa/blob/main/docs/adr/0003-ci-in-one-pinned-container-build.md).

Status as of 2026-11-24: only the skeleton exists (`kurita --version` and `kurita --help`), and
the checks run over it. There is no chart and no cluster to test against yet, so there is no
`helm`, `promtool` or kind step; they arrive with v0.1.

## Before you start

- **Rust** through [rustup](https://rustup.rs). `rust-toolchain.toml` pins the Rust release, with
  clippy and rustfmt, the same release as the CI image; rustup installs it the first time you run
  `cargo` in the checkout. This page does not repeat the release, so that Dependabot's update of
  `rust-toolchain.toml` leaves nothing behind.
- **cargo-deny** and **cargo-audit**, for the dependency policy and the RustSec advisories.
- **gitleaks**, for the secret scan.
- **Docker** (BuildKit or the classic builder), for the CI target.

The CI image pins cargo-deny 0.20.2, cargo-audit 0.22.2 and gitleaks 8.30.1 (the `ARG`s in the
`Dockerfile`). Install cargo tools with `--locked` so they build with the dependency versions their
authors tested:

```sh
cargo install --locked cargo-deny@0.20.2 cargo-audit@0.22.2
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

3. Run the checks, the same set and order as CI, as listed in
   [Verification (same as CI)](../../AGENTS.md#verification-same-as-ci):

   ```sh
   gitleaks git --redact .
   cargo fmt --all -- --check
   cargo deny --locked check
   cargo audit
   cargo clippy --locked --all-targets --all-features -- -D warnings
   cargo test --locked --all-features
   ```

4. Run the CI build, which repeats the checks inside the pinned CI image on Linux, and, if you
   want, build the image:

   ```sh
   docker build --target ci .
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
- **The test `the_licenses_directory_matches_the_license_files` fails** → a file in `LICENSES/`
  no longer matches `LICENSE-MIT` or `LICENSE-APACHE` → copy the root file over it.
- **`docker build --target ci .` fails with `secret scan: the build context has no readable git
  repository`** → the build runs from a git worktree, whose `.git` is a file that points outside
  the build context, so the secret scan would have nothing to read → run the build from a clone
  (`git clone --branch <branch> <worktree> <dir>`, then `docker build --target ci <dir>`).
- **`docker build --target ci .` passes locally but fails in CI** → check the platform (amd64 on
  GitHub, arm64 on Gitea) and that the file the build needs is in the `.dockerignore` allowlist.
