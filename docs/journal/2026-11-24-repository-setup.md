# 2026-11-24 — Repository setup

## Request

Set up the kurita repository with kausa's standard, adapted, with a minimal binary so that the
checks have something to run on.

## What was done

- **The name was checked** against crates.io, Artifact Hub, npm, PyPI and GitHub
  ([Availability of the name kurita](../research/2026-11-24-name-availability.md)) and kept
  ([0004](../adr/0004-name-without-prefix.md)).
- **The repository was created** on GitHub (`fedeam/kurita`, private) and on the maintainer's Gitea
  instance, with the same two remotes as kausa, and a first commit with the licenses, the
  `.gitignore`, `.gitattributes`, `.editorconfig` and a short README.
- **The skeleton**, on the branch `chore/skeleton`:
  - A Rust crate with no dependencies whose binary prints its version or a short help
    ([Command line](../reference/command-line.md)), with unit tests, one of which keeps the copies
    in `LICENSES/` equal to `LICENSE-MIT` and `LICENSE-APACHE`.
  - `rust-toolchain.toml`, `deny.toml` and a `Dockerfile` with the `ci`, `build` and `runtime`
    targets, the same recipe as kausa's.
  - GitHub workflows `CI`, `PR title` and `Scorecard`, with actions pinned by commit SHA; a Gitea
    workflow for the arm64 CI; Dependabot, issue forms, a pull request template and release-note
    categories.
  - `AGENTS.md`, `CLAUDE.md`, `ARCHITECTURE.md` (the map of the code and its invariants),
    `CONTRIBUTING.md`, `SECURITY.md`, `CODE_OF_CONDUCT.md`, `CHANGELOG.md`, and these docs, with
    the starting design in [Architecture](../explanation/architecture.md).
  - The secret scan of the `ci` target fails when the build context has no git repository or no
    commit: gitleaks itself exits 0 after scanning nothing, as it did from a git worktree.

## Decisions

- [0002. Write kurita in Rust and license it MIT OR Apache-2.0](../adr/0002-rust-and-dual-license.md).
- [0003. Write everything in English](../adr/0003-english-only.md).
- [0004. Name the project kurita, without a type prefix](../adr/0004-name-without-prefix.md).
- `0001`, scope and positioning, is left for after the survey of existing tools.
- **Deliberate differences from kausa,** none of them an ADR because each is temporary or a
  consequence of what does not exist yet:
  - No chart, no alerting rules and no metrics, so the CI image has no `helm` and no `promtool`,
    and the `ci` target has no `helm lint` or `promtool` steps. They come back with the v0.1
    chart.
  - No release, so no `cargo-auditable` in the `build` stage and no release workflow; no end-to-end
    test in kind and no fuzzing, so no `e2e` or `cflite` workflow and no `fuzz/` crate.
  - The image's default argument is `--version`, since there is no `run` command.
  - While the repository is private, the GitHub arm64 jobs and the Scorecard job are skipped by a
    condition on the repository's visibility; they run unchanged once it is public.
  - The maintainer may delegate the merge of pull requests ([Contributing to
    kurita](../../CONTRIBUTING.md#issues-and-pull-requests)); in kausa only the maintainer merges.
  - The `deny.toml` license allowlist has only `Apache-2.0` and `MIT`, because there are no
    dependencies yet.

## Follow-ups

- Outside the repository, before CI can run: the Gitea repository's Actions variable
  `REPO_CLONE_URL` and a runner with the `native` label; on GitHub, the labels the repository
  files use that a new repository lacks: `dependencies` (Dependabot), `needs-triage` (the issue
  forms, beside GitHub's default `bug`), and `security`, `catalog` and `ci` (the categories of
  `.github/release.yml`). As of
  2026-11-24 the private repository's plan offers no branch ruleset, so no check is required.
- On GitHub the maintainer set the repository's merges as in kausa: squash only, the squash
  commit built from the pull request title and description, and the branch deleted on merge. The
  command that checks it is in [AGENTS.md](../../AGENTS.md#remotes-merges-and-ci).
- Hypothesis to check on the first pull request: that GitHub runs the amd64 jobs of a private
  repository within the account's included minutes.
- The survey, the labelled cases and the ADRs for scope, the security model and the decider.
