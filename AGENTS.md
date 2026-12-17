# AGENTS.md — kurita

Instructions for coding agents and humans working in this repository; `CLAUDE.md` imports this
file. Start with [the documentation front page](docs/index.md), then
[Architecture](docs/explanation/architecture.md) (what kurita is meant to be: the starting
design), [ARCHITECTURE.md](ARCHITECTURE.md) (the map of the code and its invariants) and the
decisions in [`docs/adr/`](docs/adr/).

These rules are the maintainer's repository standard, translated to English and made
self-contained because the project is meant to be public. They follow those of its sibling,
[kausa](https://github.com/fedeam/kausa). They hold for everyone; where a rule speaks of approval,
it means the approval of the person you are working for, and the maintainer's own clone and
remotes are described apart, under [Remotes, merges and CI](#remotes-merges-and-ci).

## What this repo is

kurita: a planned companion to kausa, in Rust. kausa detects failing workloads in a Kubernetes
cluster and stays read-only; kurita is meant to take the incidents kausa publishes, check them
again on the live objects and **propose** a remediation from a closed list (v0.1), and later
**apply** two of them, off by default and only for workloads that opt in (v0.2). Open source,
`MIT OR Apache-2.0`. Maintainer: FedeAM (GitHub: `fedeam`).

**Status as of 2026-12-17: v0.1.0 was released on 2026-12-17; it only proposes.** The binary
prints its version or a short help, or runs
`kurita run`: the loop that takes a Lease, lists the Remediations, reads kausa's Incidents, checks
each on the live objects, decides with the rules table and records a proposal and its Event, and
serves its metrics ([The loop](docs/reference/loop.md)). It has run against fake API servers and in
the kind tests, run by hand; nothing is applied. The chart in `charts/kurita` renders the Deployment
that runs `kurita run`, its permissions, the Lease and the Remediation's CustomResourceDefinition,
and CI checks it with no cluster ([Helm chart](docs/reference/helm-chart.md)); the maintainer
has installed it only in the kind tests. The release publishes the signed image
`ghcr.io/fedeam/kurita` and the chart at
`oci://ghcr.io/fedeam/charts/kurita` ([0009](docs/adr/0009-releases.md)); 0008 was accepted on
2026-12-07.
The scope and positioning are decided ([0001](docs/adr/0001-scope-and-positioning.md)), and so are
the security model and action catalog of v0.1, which only proposes
([0006](docs/adr/0006-security-model-and-action-catalog.md)), and the decider, the rules table alone
with no model and no action marked for execution ([0007](docs/adr/0007-the-decider.md)); execution
is not decided, and the contract with kausa in [Architecture](docs/explanation/architecture.md) was
accepted in [0008](docs/adr/0008-contract-with-kausa.md) on 2026-12-07, with kausa's ADR 0028.
The other accepted ADRs are about the language, the license, the language of the docs, the name and
the publication checklist.

## How to work

- **Context first:** read [the documentation front page](docs/index.md) and the ADRs before
  changing anything.
- **The simplest thing that works.** No feature, flag, action or output format that is not backed
  by an accepted ADR. Do not refactor adjacent code you were not asked to touch.
- **English everywhere** that gets committed: code, comments, docs, commit messages, issues and
  pull requests ([0003. Write everything in English](docs/adr/0003-english-only.md)).
- **Honesty:** if you do not know, say so. Do not invent APIs, files, configuration, versions,
  SHAs, digests, checksums or license texts: fetch them from the official source and verify
  them. Mark anything you could not verify as a hypothesis.
- **Ask first** when something is ambiguous, and before destructive actions (`rm`, force push,
  deleting branches or tags).
- **Dependencies:** each new crate needs a reason in the pull request and must pass
  `cargo deny --locked check` (licenses, advisories, bans, sources). Prefer small, well-known
  crates; a crate that opens network connections or reads the environment needs an explicit
  reason. A new license in `deny.toml` needs its reason in the same pull request.
- **What kurita may read, write and send are decisions.** A new permission, a new action in the
  catalog, a new write to the cluster or anything that leaves the cluster needs an accepted ADR
  and, in the same change, an update to the [Security policy](SECURITY.md). The design
  commitments listed there may not be weakened by any change.
- **Private agent notes** go in `.claude/notes.md` (gitignored), never in `docs/`.

## Commits

- [Conventional Commits 1.0.0](https://www.conventionalcommits.org/en/v1.0.0/) with a
  **required scope**: `type(scope): subject`. Types: `feat`, `fix`, `perf`, `refactor`, `style`,
  `test`, `docs`, `build`, `ci`, `chore`, `revert`, picked by user-visible effect (unsure: the
  smaller version bump).
- Subject in the imperative, lowercase start, no trailing period; header up to 72 characters.
  The body explains why. A breaking change takes `!` before the colon and a `BREAKING CHANGE:`
  footer.
- One logical change per commit. Reuse existing scopes (`git log --oneline`).
- **Pull requests are squash-merged on GitHub:** the pull request title, followed by GitHub's
  ` (#<number>)`, becomes the commit header on `main`, and the description its body, so both
  follow these rules. That holds because of a repository setting
  ([Remotes, merges and CI](#remotes-merges-and-ci)), not by GitHub's default. Keep the title to
  64 characters, so that the header stays within 72. A change users will notice adds a line under
  `Unreleased` in [`CHANGELOG.md`](CHANGELOG.md).
- **No AI attribution** anywhere: no co-author trailer and no "generated by" footer naming an
  assistant.
- **Never** `--no-verify`; never skip hooks.
- **No commit and no push without explicit approval** from the person you are working for (in
  the maintainer's clone, the maintainer). Confirm the branch before the first commit of a
  session, and announce a new branch before creating it.

## How to build and run

```sh
cargo build --locked
cargo run --locked -- --version
cargo run --locked -- --help
```

`rust-toolchain.toml` pins the compiler; rustup installs it the first time `cargo` runs in the
checkout. Only `kurita run` reads its environment and connects to an API server
([ARCHITECTURE.md](ARCHITECTURE.md), invariants 1 and 9). The code is `src/main.rs` (the binary),
the decision core under `src/decision/`, the parse of kausa's Incidents under `src/incidents/` and
the live reads under `src/live_reads/`, which feed it, the source of kausa's Incidents under
`src/source/`, the record of its outcome under
`src/remediation/`, with the body of the `Proposed` Event that shows a proposal, the arguments of
`kurita run` under `src/cli/`, the metrics and their endpoint under `src/metrics/`, the log line in
`src/log.rs`, the leader election under `src/leader/` and the requests about the record under
`src/record_requests/`, and the loop that runs them under `src/run/`, each with its unit tests: the
core's are in `src/decision/tests.rs` and `src/decision/tests/`, the parse's in
`src/incidents/tests.rs` and `src/incidents/tests/`, the live reads' in `src/live_reads/tests.rs`,
and their memory bound in `tests/memory.rs`, the source's in `src/source/tests/`, the record's in
`src/remediation/tests.rs` and
`src/remediation/tests/`, which read the schema in `charts/kurita/files/` and compare the Event's
texts with `docs/reference/proposed-event.md`, the arguments' in `src/cli/tests.rs`, the metrics' in
`src/metrics/tests.rs`, with the golden file `tests/golden/metrics.prom`, the log's in `src/log.rs`,
the election's in `src/leader/tests.rs` and `src/leader/pure/tests.rs`, the requests' in
`src/record_requests/tests.rs`, and the loop's in `src/run/tests/` and `tests/run.rs`.
`tests/cases/` holds the frozen measurement cases of [0007](docs/adr/0007-the-decider.md), which the
build does not read. The chart is `charts/kurita`, checked by `tests/chart/render.sh`;
`tests/chart.rs` parses the arguments it renders with `kurita run`'s parser and pins its
Remediation rule and CustomResourceDefinition to the binary's group and plural
([Helm chart](docs/reference/helm-chart.md)).

## Verification (same as CI)

Run these before proposing a change; CI runs the same set, in the same order. If this list and
the `Dockerfile` diverge, fix whichever is wrong in the same change.

```sh
gitleaks git --redact .
cargo fmt --all -- --check
cargo deny --locked check
cargo audit
helm lint --strict charts/kurita --set rbac.scope=cluster
helm lint --strict charts/kurita --set rbac.scope=namespaced --set 'rbac.namespaces={team-a}'
tests/chart/render.sh
promtool check metrics < tests/golden/metrics.prom
cargo clippy --locked --all-targets --all-features -- -D warnings
cargo test --locked --all-features
docker build --target ci .
```

**Difference from kausa:** `promtool` only lints the metrics exposition
(`tests/golden/metrics.prom`), because kurita has no alerting rules yet; the rule checks come back
with them. `promtool` is not a cargo tool: the CI image pins it (the `PROMETHEUS_VERSION` `ARG`),
and the line runs there. To run it locally, install a Prometheus release, which ships `promtool`,
and run the line from the top of the checkout. The chart's checks are `helm lint --strict` in each
scope and `tests/chart/render.sh` (helm and jq, no cluster); a bare `helm lint` passes a chart
whose `fail` refuses the values, so the script renders with `helm template` instead. The kind
tests (`tests/e2e/run.sh`, one run per `rbac.scope`; see `docs/how-to/run-the-kind-tests.md`)
are run by hand: they need Docker and kind, take minutes, and no check of a pull request runs
them.
The image is `docker build --target runtime .`; it only runs `kurita --version`.

The checks that run no code from the crate or its dependencies come first: clippy and the tests
compile and run build scripts, procedural macros and tests, which could tamper with whatever runs
after them. The CI image adds only output flags to `gitleaks`.

`docker build --target ci .` runs the checks inside the CI image, on Linux. GitHub's hosted
runners, which check pull requests, are linux/amd64; the Gitea Actions runner, which checks `main`
after each sync, is linux/arm64.

## Security rules

- **No secrets and no real cluster output** in any file, fixture, test corpus or commit message:
  no real logs, event messages, names or addresses, even sanitized by hand. Fixtures use obviously
  fake values: `example.com`, the documentation ranges `192.0.2.0/24` and `2001:db8::/32`, AWS
  account `123456789012`, and token strings that are visibly fake.
- **No internal hostnames, private IP addresses, the maintainer's usernames on their own systems,
  the names of their clusters or personal data** in any file: the repository is public. The
  only maintainer identity allowed is "FedeAM", the GitHub handle `fedeam`, and the public site
  `fedeam.com` (with its addresses meant to be public, such as `conduct@fedeam.com`). Commits use
  the GitHub noreply address.
- **Pin by digest or SHA:** container images by `@sha256:` digest, Actions by full commit SHA,
  crates through `Cargo.lock` and `--locked`. Take digests and SHAs from the registry or the forge
  API and verify them; never type them from memory.
- **No value from the cluster in a metric's label, and none in the log but a validated name.**
  Label values are constants of closed lists, named through the typed counters and gauges of
  `src/metrics/`; a log field is a number, a fixed word, or a namespace or name of the core's
  checked types (`src/log.rs`). A label or a kind of field that takes other text needs an ADR
  ([0008](docs/adr/0008-contract-with-kausa.md) point 12). What holds a word fixed: it is a
  `&'static str`, the crate forbids `unsafe`, and `clippy.toml` refuses `Box::leak`,
  `String::leak` and `Vec::leak`. A `static` filled at run time (a `OnceLock<String>`) could still
  lend run-time text as one; only review stops that, so refuse it in review.
- **The design commitments** in the [Security policy](SECURITY.md) (no execution without opt-in,
  never on objects managed by GitOps, a closed list of actions, a fresh check on live objects
  before acting, write permission bounded on the server) hold for every change that adds code. A
  change that weakens one is a security bug.

## Remotes, merges and CI

- **GitHub is where changes land.** Issues, pull requests, reviews and merges happen on
  [`fedeam/kurita`](https://github.com/fedeam/kurita). Pull requests are squash-merged there. The
  repository is public from 2026-12-17.
- **In a fork** (contributors): one remote is enough. Branch from
  your fork's `main`, push the branch to your fork and open a pull request against
  `fedeam/kurita`'s `main` ([Contributing to kurita](CONTRIBUTING.md)). The rest of this section
  describes the maintainer's clone; it does not apply to yours.
- **Nobody pushes new commits to `main`**, the maintainer included: every change is a pull request
  from a branch of `github/main`, pushed with `git push origin <branch>`. The only push to `main` is
  the sync, which carries commits GitHub already has.
- **Merges.** The maintainer merges, or delegates the merge to someone, or to an agent, for a
  stated scope and period ([Contributing to kurita](CONTRIBUTING.md#issues-and-pull-requests)).
  Without such a delegation, agents do not merge pull requests or sync `main`.
- **Checks before a merge:** `ci`, `ci-arm64`, `image (ubuntu-24.04)`,
  `image (ubuntu-24.04-arm)` and `pr title` must be green. The ruleset on `main` (from
  2026-12-17) requires all five: wait with `gh pr checks <number> --required --watch --fail-fast`,
  which exits non-zero on the first failure. The admin role may bypass the ruleset for pull
  requests (`gh pr merge --admin`, for the review a sole maintainer cannot give); a bypass merge
  still waits for that command to pass
  ([ADR 0005](docs/adr/0005-publication-checklist.md), step 21).
- **Merge settings of the repository**, as in kausa: squash merges only, the squash commit takes
  the pull request title and description, and the branch is deleted on merge. Check them with:

  ```sh
  gh api repos/fedeam/kurita --jq '{allow_squash_merge, allow_merge_commit, allow_rebase_merge,
    squash_merge_commit_title, squash_merge_commit_message, delete_branch_on_merge}'
  ```

  Expected: `allow_squash_merge` `true`, the other two `false`, `squash_merge_commit_title`
  `PR_TITLE`, `squash_merge_commit_message` `PR_BODY`, `delete_branch_on_merge` `true`.
- **Gitea is a private copy that runs the arm64 CI.** After each merge on GitHub, `main` is synced
  to it. Its `main` is protected there too, against force pushes, since the repository was
  created. [0005. Make the repository public, and cut the first release, only after a
  checklist](docs/adr/0005-publication-checklist.md) does not cover Gitea, because Gitea is not
  part of publishing: its copy stays private.
- **The maintainer's clone has two remotes.** `origin` fetches from Gitea and pushes to Gitea and
  GitHub (two push URLs, one `git push`). `github` fetches from GitHub; its push URL is disabled
  on purpose. **Never push to `github`** and never change the remotes: push through `origin`, and
  only with approval.
- **Start from GitHub's `main`.** Between a merge on GitHub and the sync, `github/main` is ahead
  of `origin/main`: run `git fetch github` and branch from `github/main`.
- **Never write the Gitea hostname** (or any internal URL) in a file, a badge or a commit. The
  Gitea workflow reads the clone URL from a repository variable.
- **CI:** the `CI` workflow on GitHub Actions checks every pull request on linux/amd64 and builds
  the image, on linux/arm64 too (`ci-arm64`, `image (ubuntu-24.04-arm)`). Gitea Actions
  (linux/arm64) checks `main` after each sync and once a week. Both run
  `docker build --target ci .`. The `e2e` workflow (`.github/workflows/e2e.yml`) runs the kind
  tests in both scopes, started by hand only (`workflow_dispatch`); nothing requires it. The
  `Release` workflow (`.github/workflows/release.yml`, [0009](docs/adr/0009-releases.md))
  publishes a tag and rehearses on pull requests that touch it, the `Dockerfile`, the chart or
  `Cargo.toml`; only its `publish` job's `if` lets a run push, sign or attest. There is no
  fuzzing yet.
- **Dependency updates** come from Dependabot on GitHub (`.github/dependabot.yml`), which moves
  the `rust` image and `rust-toolchain.toml` together. The tools pinned by `ARG` in the
  `Dockerfile`, the tools the release workflow downloads and the digest of the distroless image
  of its `runtime` target are bumped by hand. A Dependabot title can pass the 64 characters of
  the `pr title` check: the person who merges shortens the title on GitHub before merging, and the
  check runs again on the edit. The bot is not exempted from the check.

## README badges

Two lines under the H1.

- **The maintainer's standard**, first, in this order: `repository` (`private` or `public`),
  `internet` (`no`: kurita is meant to run in its users' clusters and serve nothing on the
  internet) and `status` (`active`, `in development` or `archived`). Change a badge in the same
  change that makes it true: before the repository goes public, review the whole git history for
  secrets and internal names, commit `repository: public`, and only then change the visibility.
- **Project badges**, second. Static shields.io badges: `license: MIT OR Apache-2.0` and
  `rust: 1.99+` (the `rust-version` in `Cargo.toml`), in `0969da`, the standard's blue. The alt
  text repeats label and value; no logos. The CI, OpenSSF Scorecard and OpenSSF Best Practices
  badges are added once each one can work, which needs the repository to be public.

## Documentation

Diátaxis plus ADRs and a journal:

```
docs/
├── index.md       # front page (required): what it is, status with date, how to run it
├── how-to/        # recipes and runbooks
├── reference/     # command line, permissions, data, tables
├── explanation/   # how it works and why
├── research/      # dated research before a decision: YYYY-MM-DD-slug.md
├── adr/           # decisions: NNNN-slug.md
└── journal/       # what a session did: YYYY-MM-DD-slug.md
```

- Folder names are fixed. A folder is created with its first page, never empty (`tutorials/`
  does not exist yet).
- One H1 per page; the first sentence after it summarises the page. File names in kebab-case.
- **ADR** (Michael Nygard's format): H1 `# NNNN. Decision in one sentence`, then
  `- Status:` (`proposed`, `accepted`, `rejected`, `obsolete` or
  `superseded by [NNNN](NNNN-slug.md)`) and `- Date: YYYY-MM-DD`; sections Context, Alternatives
  considered (optional, only alternatives that were really evaluated), Decision, Consequences.
  Numbers are never reused and ADRs are never deleted. Once accepted, only the Status changes, or
  an `Update YYYY-MM-DD: …` paragraph is appended; a new decision is a new ADR. Number `0001` is
  the scope and positioning decision, which followed the survey of existing tools.
- **Journal:** `docs/journal/YYYY-MM-DD-slug.md`, H1 `# YYYY-MM-DD — Topic`. One per day, only
  when a session left relevant changes, decisions or incidents. Parts: the request in one line,
  what was done, decisions (linking the ADR), follow-ups. History, not state: never rewritten.
- Write for agents: absolute ISO dates, "Status as of YYYY-MM-DD" instead of "currently", exact
  names in `code`, acronyms defined on first use, unverified claims marked as hypotheses.
- Links are relative to the Markdown file, and the link text is the title of the target page.
