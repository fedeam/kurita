# 0005. Make the repository public, and cut the first release, only after a checklist

- Status: accepted
- Date: 2026-11-24

## Context

- The GitHub repository `fedeam/kurita` is private as of 2026-11-24. After each merge, `main` is
  copied to a private Git server, which stays private
  ([Contributing to kurita](../../CONTRIBUTING.md)).
- Making a repository public exposes its whole history, commit metadata included, every ref GitHub
  holds, every issue, pull request, review and comment, and the logs of the Actions runs, not only
  the current tree. kurita is developed next to the maintainer's own clusters, whose hostnames,
  addresses and usernames must never be published.
- Some checks exist only once the repository is public: the `ci-arm64` job, the arm64 `image` job
  and the Scorecard workflow skip themselves while it is private (`.github/workflows/`). GitHub's
  private vulnerability reporting, the channel the [Security policy](../../SECURITY.md) points to,
  is enabled per repository at publication. As of 2026-11-24 the plan of the private repository
  offers no branch ruleset, so no check is required on `main` yet (CONTRIBUTING).
- kausa went through the same step with its ADR 0006 (2026-10-23) and its how-to "Publish the
  repository on GitHub". kausa's 0006 says the ruleset on `main` has "no bypass". The ruleset
  GitHub returns for `fedeam/kausa` on 2026-11-24 (created 2026-10-27, last updated 2026-10-28)
  has one: the repository's admin role, in `pull_request` mode. kausa's how-to describes that
  bypass and why it is there: GitHub does not let an author approve their own pull request.
  kausa's 0006 also has Dependabot alerts on from the start.
- The maintainer, FedeAM, decided on 2026-11-24 that the publication and the first release may be
  carried out by whoever the maintainer delegates to, once every condition below passes.

## Decision

The repository becomes public only after every condition of [Before the visibility
changes](#before-the-visibility-changes) passes, and the steps of [At
publication](#at-publication) run in order. The first release is cut only after every condition of
[Before the first release](#before-the-first-release) passes. A condition that fails stops the
step until it is fixed. The maintainer, FedeAM, accepted this on 2026-11-24 under the plan they
approved that day, which sets the limits this decision stays within.

Each condition is a command and the output it must give. Conditions marked **(maintainer)** are
the maintainer's own; every other one is run by the maintainer or whoever the maintainer delegates
to.

The commands use these names. `IMAGE` and `CHART` are the references the plan gives, in the form
of kausa's (`ghcr.io/fedeam/kausa`, `ghcr.io/fedeam/charts/kausa`); if the release ADR (step 26)
names others, these two lines change with it.

```sh
R=fedeam/kurita
MIRROR="$(mktemp -d)/kurita.git"                # a fresh mirror clone, outside any working copy
PATTERNS=/path/outside/the/repository.txt       # the private patterns file
OUT="$(mktemp -d)"                              # what the scans read, outside any working copy
IMAGE=ghcr.io/fedeam/kurita                     # the image of the release
CHART=ghcr.io/fedeam/charts/kurita              # the Helm chart of the release, an OCI artifact
```

**How a scan passes.** Steps 3 to 5 search text with the patterns file. What they search is first
written to files under `$OUT`, by commands that must each exit 0 and print nothing, so that a
failed `git` or `gh` call cannot look like a clean result. The search then runs as
`test -s "$PATTERNS" && { grep -r -n -i -E -f "$PATTERNS" <files>; test $? -eq 1; }`, and the scan
passes only if that exits 0: the patterns file exists and is not empty, and `grep` exited 1, which
means it read everything and matched nothing. Silence alone proves neither: `grep` prints nothing
on standard output and exits 2 when it cannot read the patterns or the input, and an empty
patterns file matches nothing.

### Before the visibility changes

1. **The history is read as GitHub holds it**, every ref included:
   `gh repo clone "$R" "$MIRROR" -- --mirror`. Every check of the history below runs on this
   clone.
2. **The private patterns file is complete (maintainer).** It lists, one extended regular
   expression per line, the internal names and personal data that must not be published. It lives
   outside the repository, is never committed, and its patterns are not written in this ADR or
   anywhere in the repository. Only the maintainer writes it and confirms it is complete; whoever
   runs the next checks only reads it.
3. **No private data in the history, the commit messages, the identities, the ref names or the
   tags:**

   ```sh
   mkdir "$OUT/git"
   git -C "$MIRROR" log --all -p > "$OUT/git/history"
   git -C "$MIRROR" log --all --format='%an%n%ae%n%cn%n%ce%n%B' > "$OUT/git/identities"
   git -C "$MIRROR" for-each-ref --format='%(refname)' > "$OUT/git/refs"
   git -C "$MIRROR" for-each-ref refs/tags \
     --format='%(taggername)%0a%(taggeremail)%0a%(contents)' > "$OUT/git/tags"
   test -s "$PATTERNS" && { grep -r -n -i -E -f "$PATTERNS" "$OUT/git"; test $? -eq 1; }
   ```

   Every command exits 0 and nothing is printed. The ref names are those of the branches, the
   tags and the pull requests; the last file holds the tagger and the message of each annotated
   tag, which `git log` does not show.
4. **No private data in issues, pull requests, reviews and comments**, which become public with the
   repository:

   ```sh
   mkdir "$OUT/forge"
   for p in 'issues?state=all&' 'issues/comments?' 'pulls/comments?' 'comments?'; do
     gh api --paginate "repos/$R/${p}per_page=100" --jq '.[] | .title // empty, .body // empty' \
       >> "$OUT/forge/text" || echo "failed: $p"
   done
   gh api --paginate "repos/$R/pulls?state=all&per_page=100" --jq '.[].number' > "$OUT/pulls"
   while read -r n; do
     gh api --paginate "repos/$R/pulls/$n/reviews?per_page=100" --jq '.[].body // empty' \
       >> "$OUT/forge/text" || echo "failed: reviews of pull request $n"
   done < "$OUT/pulls"
   test -s "$PATTERNS" && { grep -r -n -i -E -f "$PATTERNS" "$OUT/forge"; test $? -eq 1; }
   ```

   Every command exits 0 and nothing is printed. The four paths are issues and pull requests
   (their titles and descriptions), the comments on them, the review comments on lines of code,
   and the comments on commits; the loop over pull requests reads the body of each review.
5. **No private data in the logs of the Actions runs**, which become public with the repository:

   ```sh
   mkdir "$OUT/logs"
   gh api --paginate "repos/$R/actions/runs?per_page=100" --jq '.workflow_runs[].id' > "$OUT/runs"
   while read -r id; do
     gh run view "$id" -R "$R" --log > "$OUT/logs/$id" || echo "failed: run $id"
   done < "$OUT/runs"
   test -s "$PATTERNS" && { grep -r -l -i -E -f "$PATTERNS" "$OUT/logs"; test $? -eq 1; }
   ```

   Every command exits 0 and nothing is printed. If the last command names files, each name is the
   id of a run whose log matches: that run is deleted with `gh run delete <id> -R "$R"`, and the
   step is repeated. A run whose jobs were all skipped has an empty log. A run still in progress
   has no log yet and the loop prints `failed: run <id>` for it: the step waits for that run to
   finish and is repeated. The step is run again, for the runs that started after it, right before
   the visibility change (step 18).
6. **No private addresses or internal domains in the history:**

   ```sh
   git -C "$MIRROR" log --all -p | grep -n -E \
     '\b(10\.[0-9]{1,3}|192\.168|172\.(1[6-9]|2[0-9]|3[01]))\.[0-9]{1,3}\.[0-9]{1,3}\b|\.(lan|internal|home\.arpa)\b|\.local\b'
   ```

   It prints nothing, or only lines the maintainer has read and accepted as documentation
   examples, such as a Kubernetes `cluster.local` service name.
7. **No secrets in the whole history:** `gitleaks git --redact --log-opts="--all" "$MIRROR"` exits
   0 and reports no leaks.
8. **Every commit and tag carries a GitHub noreply identity:**

   ```sh
   { git -C "$MIRROR" log --all --format='%ae%n%ce'
     git -C "$MIRROR" for-each-ref refs/tags --format='%(taggeremail)' | tr -d '<>'
   } | sort -u | grep -v -E '^$|@users\.noreply\.github\.com$|^noreply@github\.com$'
   ```

   It prints nothing.
9. **No AI attribution in any commit message:**
   `git -C "$MIRROR" log --all --format=%B | grep -n -i -E '^co-authored-by:|generated (with|by)'`
   prints nothing. A co-author trailer that names a person is the one accepted exception, and the
   maintainer reads each such line.

   **Update, 2026-12-17.** GitHub writes `Co-authored-by: dependabot[bot]` with its noreply
   address into the squash commit of a Dependabot pull request. That trailer names GitHub's
   dependency bot, not an AI assistant, and is accepted as a person's is. On 2026-12-17 the
   command printed four lines, all of them that trailer.
10. **The licenses are in place**, in a working copy of the commit to publish:

    ```sh
    cmp LICENSE-MIT LICENSES/MIT.txt && cmp LICENSE-APACHE LICENSES/Apache-2.0.txt
    grep -q '^license = "MIT OR Apache-2.0"$' Cargo.toml
    cargo deny --locked check licenses
    ```

    All three exit 0 ([0002. Write kurita in Rust and license it MIT OR
    Apache-2.0](0002-rust-and-dual-license.md)).
11. **The Security policy points to private vulnerability reporting:**
    `grep -q 'private vulnerability reporting' SECURITY.md` exits 0. Reporting itself is enabled at
    publication (step 19).
12. **Every label the repository refers to exists, and every label is in English:**

    ```sh
    for l in bug needs-triage dependencies security catalog enhancement documentation ci; do
      gh label list -R "$R" --limit 200 --json name --jq '.[].name' | grep -qx "$l" || echo "missing: $l"
    done
    gh label list -R "$R" --limit 200 --json name,description --jq '.[]
      | select(.name | test("^(bug|documentation|duplicate|enhancement|good first issue|help wanted|invalid|question|wontfix|dependencies|needs-triage|security|catalog|ci)$") | not)
      | "\(.name): \(.description)"'
    ```

    The loop prints nothing. The list is the labels `.github/` (issue forms, Dependabot, release
    notes) names as of 2026-11-24, and grows with it. The second command prints the labels outside
    GitHub's defaults and that list, with their descriptions; each one it prints has an English
    name and description ([0003. Write everything in English](0003-english-only.md)), or is renamed
    or deleted before the visibility changes.

    On 2026-11-24 it prints three. `accessibility` and `docker` are in English; Dependabot set
    `docker` on its pull request for the `rust` group, although `.github/` does not name it.
    `plan-complemento` is the one exception: it is the maintainer's temporary label for tracking
    the work that creates the repository. It keeps its English description until that work ends,
    and is deleted then, not renamed or deleted at publication.

    **Update, 2026-12-17.** The second command prints a fourth label,
    `rust_toolchain_package_manager`, which Dependabot created for its pull requests that update
    `rust-toolchain.toml`; its name and description are in English.
13. **The Actions token is read-only by default, cannot approve pull requests, and every action is
    pinned by commit SHA**, as the [Security policy](../../SECURITY.md) says:

    ```sh
    gh api "repos/$R/actions/permissions/workflow"
    gh api "repos/$R/actions/permissions" --jq .sha_pinning_required
    git grep -n 'uses:' -- .github/workflows | grep -v -E '@[0-9a-f]{40}( |$)'
    ```

    The first prints `default_workflow_permissions` `read` and `can_approve_pull_request_reviews`
    `false`, the second `true`, and the third nothing. On 2026-11-24 the first and the third pass,
    and the second prints `false`. GitHub's REST API documents this call to turn it on, which was
    not run on that date:

    ```sh
    gh api -X PUT "repos/$R/actions/permissions" -F enabled=true -f allowed_actions=all -F sha_pinning_required=true
    ```
14. **Every CI secret, variable and environment is listed and justified:**

    ```sh
    gh secret list -R "$R" --app actions
    gh secret list -R "$R" --app dependabot
    gh variable list -R "$R"
    gh api "repos/$R/environments" --jq '.total_count, .environments[].name'
    ```

    Each name they print, and the secrets of each environment (`gh secret list -R "$R" --env
    <name>`), is listed in the publication's journal entry (step 24) with what uses it and why. On
    2026-11-24 the lists are empty and there are no environments.
15. **Dependabot alerts are on**, as they are from the start in kausa:
    `gh api -i "repos/$R/vulnerability-alerts" | head -1` prints a `204` status. They were enabled
    on 2026-11-24.
16. **The survey of existing tools is repeated**, because the positioning of [0001. Remediate
    kausa's incidents in a separate controller that proposes first, from a fixed
    table](0001-scope-and-positioning.md) rests on it and the other projects move fast:
    `ls docs/research/*-remediation-landscape.md | tail -1` names a note dated no more than 14 days
    before the visibility change. If the repeated survey finds a project that does the same, the
    README says so.
17. **The README states the real status, the sentences that publication makes false are swept,
    and that commit lands before the visibility change:**

    ```sh
    grep -oE 'badge/(repository|internet|status)-[^-]*' README.md
    git grep -n -i -E 'is private|repository-private|private as of' \
      -- . ':!docs/adr' ':!docs/journal' ':!docs/research'
    git grep -n -i 'prints its version' -- . ':!docs/adr' ':!docs/journal' ':!docs/research'
    ```

    The first prints `badge/repository-public`, `badge/internet-no` and the status that is true at
    that commit. The second prints nothing, except lines in `.github/workflows/`, which go in step
    18. Every line the third prints is still true at that commit, or is changed in it; on
    2026-11-24 it finds the status sentences of ten files, the source, the `Dockerfile` and the
    bug report form among them. The README's "Status as of" paragraph says what the binary does at
    that commit and nothing more. ADRs, journals and research notes are history and keep what was
    true on their dates.

    **Update, 2026-12-17.** The second command also prints a doc comment of
    `src/live_reads/mod.rs` about a Rust field that is private, which is not about the repository
    and stays.

### At publication

18. **Change the visibility, then drop the visibility conditions from the workflows:**
    `gh repo edit "$R" --visibility public --accept-visibility-change-consequences`; then
    `gh repo view "$R" --json visibility --jq .visibility` prints `PUBLIC`. Then a pull request
    removes the `if` and the matrix condition on `github.event.repository.private` from
    `.github/workflows/ci.yml` and `scorecard.yml`, and the comments in `.github/workflows/` that
    say the repository is private, so that
    the arm64 jobs and Scorecard no longer depend on a setting; after it is merged,
    `git grep -n -E 'repository\.private|is private' -- .github` prints nothing. It comes after
    the visibility change, not before, because the arm64 runners would otherwise run while the
    repository is still private.
19. **Turn on the security features:**

    ```sh
    gh api -X PUT "repos/$R/private-vulnerability-reporting"
    gh repo edit "$R" --enable-secret-scanning --enable-secret-scanning-push-protection
    gh api -X PUT "repos/$R/automated-security-fixes"
    ```

    Then `gh api "repos/$R/private-vulnerability-reporting" --jq .enabled` prints `true`,
    `gh api "repos/$R" --jq .security_and_analysis` shows secret scanning and push protection
    `enabled`, and `gh api "repos/$R/automated-security-fixes" --jq .enabled` prints `true`.

    Once reporting is enabled, a pull request points the "Security vulnerability" link of
    `.github/ISSUE_TEMPLATE/config.yml` (its `url` and `about`) back to the reporting form, which
    until then would not open; the same pull request makes the sentence of `SECURITY.md` about when
    reporting is enabled say that it is. After it is merged,
    `grep -q 'url: https://github.com/fedeam/kurita/security/advisories/new' .github/ISSUE_TEMPLATE/config.yml`
    exits 0.
20. **CI is green on amd64 and arm64.** The first push to `main` after the change, or the next
    merge, runs the arm64 jobs:

    ```sh
    id=$(gh run list -R "$R" --workflow ci.yml --branch main --limit 1 --json databaseId --jq '.[0].databaseId')
    gh run view "$id" -R "$R" --json headSha,jobs --jq '.headSha, (.jobs[] | "\(.name) \(.conclusion)")'
    ```

    The SHA is the head of `main`, and `ci`, `ci-arm64`, `image (ubuntu-24.04)` and
    `image (ubuntu-24.04-arm)` are all `success`.
21. **A branch rule on `main`**, with the four CI check names read from that run and the
    `pr title` check from the last run of `pr-title.yml`, which is a workflow of its own:

    ```sh
    id=$(gh run list -R "$R" --workflow pr-title.yml --limit 1 --json databaseId --jq '.[0].databaseId')
    gh run view "$id" -R "$R" --json jobs --jq '.jobs[] | "\(.name) \(.conclusion)"'
    ```

    It prints `pr title success`. The ruleset has the shape of the one GitHub returns for
    `fedeam/kausa` on 2026-11-24, bypass included:

    ```sh
    gh api -X POST "repos/$R/rulesets" --input - <<'EOF'
    {
      "name": "main",
      "target": "branch",
      "enforcement": "active",
      "conditions": { "ref_name": { "include": ["~DEFAULT_BRANCH"], "exclude": [] } },
      "bypass_actors": [
        { "actor_id": 5, "actor_type": "RepositoryRole", "bypass_mode": "pull_request" }
      ],
      "rules": [
        { "type": "deletion" },
        { "type": "non_fast_forward" },
        { "type": "required_linear_history" },
        {
          "type": "pull_request",
          "parameters": {
            "required_approving_review_count": 1,
            "dismiss_stale_reviews_on_push": true,
            "require_code_owner_review": false,
            "require_last_push_approval": true,
            "required_review_thread_resolution": false,
            "require_extra_approval_for_unattributed_changes": true,
            "allowed_merge_methods": ["squash"]
          }
        },
        {
          "type": "required_status_checks",
          "parameters": {
            "strict_required_status_checks_policy": true,
            "do_not_enforce_on_create": false,
            "required_status_checks": [
              { "context": "ci" },
              { "context": "ci-arm64" },
              { "context": "image (ubuntu-24.04)" },
              { "context": "image (ubuntu-24.04-arm)" },
              { "context": "pr title" }
            ]
          }
        }
      ]
    }
    EOF
    ```

    Then:

    ```sh
    id=$(gh api "repos/$R/rulesets" --jq '.[] | select(.name == "main") | .id')
    gh api "repos/$R/rulesets/$id" --jq '.bypass_actors,
      [.rules[] | select(.type == "required_status_checks") | .parameters.required_status_checks[].context]'
    ```

    prints the admin role in `pull_request` mode and the five check names. The `pull_request`
    parameters are the ones kausa's ruleset returns, including
    `require_extra_approval_for_unattributed_changes`, which kausa's how-to does not list.

    **What the bypass is, as it is.** The repository's admin role (`actor_id` 5, the maintainer)
    may bypass the ruleset for pull requests only: it lets the maintainer merge a pull request
    without a second person's approval (`gh pr merge --admin`), which GitHub would otherwise
    require, since an author cannot approve their own pull request. It does not allow a direct
    push, a force push or a deletion of `main`, which the ruleset blocks for everyone.

    **Not verified as of 2026-11-24:** whether a bypass merge also skips the required checks.
    Until a test on this repository settles it, it is treated as if it does: before any bypass
    merge, the one who merges runs `gh pr checks <number> --required` and merges only if every
    required check passed.

    **The documented merge command takes `--required`.** Once the ruleset exists, a pull request
    changes the wait before a merge, in `AGENTS.md`, `CONTRIBUTING.md` and the comment of
    `.github/workflows/pr-title.yml`, to `gh pr checks <number> --required --watch --fail-fast`,
    and drops the sentences that say no ruleset exists. After it is merged,
    `git grep -n 'gh pr checks <number> --watch' -- . ':!docs/adr' ':!docs/journal'` prints
    nothing.

    **The merge settings are the ones `AGENTS.md` documents**, checked with its command:

    ```sh
    gh api "repos/$R" --jq '{allow_squash_merge, allow_merge_commit, allow_rebase_merge,
      squash_merge_commit_title, squash_merge_commit_message, delete_branch_on_merge}'
    ```

    It prints `allow_squash_merge` `true`, `allow_merge_commit` and `allow_rebase_merge` `false`,
    `squash_merge_commit_title` `PR_TITLE`, `squash_merge_commit_message` `PR_BODY` and
    `delete_branch_on_merge` `true`. The ruleset allows only squash merges as well, but the title
    and body of the squash commit, which the `pr title` check relies on, come from these settings.
22. **Scorecard runs and publishes its result:**

    ```sh
    gh run list -R "$R" --workflow scorecard.yml --limit 1 --json conclusion --jq '.[0].conclusion'
    curl -fsS https://api.scorecard.dev/projects/github.com/fedeam/kurita | jq .score
    ```

    The first prints `success`, and the second a number. No minimum score is set; the first
    result of each check is recorded (step 24). The bypass of step 21 counts against
    Branch-Protection, as it does for kausa.
23. **The conduct address works (maintainer).** A message sent to the address in the [Code of
    conduct](../../CODE_OF_CONDUCT.md) reaches the maintainer. This is the one condition that no
    command checks.
24. **Record it.** A journal entry for the day says what was checked and enabled and the first
    Scorecard result, and `CHANGELOG.md` gets a line under `Unreleased`.

### Before the first release

25. **The repository is public and every step above passed:**
    `gh repo view "$R" --json visibility --jq .visibility` prints `PUBLIC`, and the publication's
    journal entry exists.
26. **An accepted ADR decides the release**: what is published (the image, the chart, an SBOM of
    the image of each architecture), where, and how it is signed and attested, as kausa's ADRs 0012
    and 0023 do for kausa:

    ```sh
    for f in docs/adr/*.md; do
      case "$f" in */0005-*) continue ;; esac
      grep -q -i -E '^# [0-9]{4}\. .*releas' "$f" && grep -l '^- Status: accepted' "$f"
    done
    ```

    It names that ADR. This ADR is skipped, because its own title mentions the release; the loop
    reads only the files it names, so it cannot wait on standard input when none matches.
27. **The tagged commit is green, and the version matches the tag** (`TAG` is the tag, for example
    `v0.1.0`):

    ```sh
    gh run list -R "$R" --workflow ci.yml --commit "$(git rev-list -n 1 "$TAG")" --json conclusion --jq '.[].conclusion'
    test "v$(cargo metadata --no-deps --format-version 1 | jq -r '.packages[0].version')" = "$TAG"
    grep -q "^## \[${TAG#v}\]" CHANGELOG.md
    ! grep -q 'not released' README.md
    ```

    The first prints only `success`, and the other three exit 0.
28. **After the release, anyone can verify the image, the chart and the SBOMs without logging
    in**, with the exact identity of the release workflow at that tag. The commands have the form
    of kausa's (its `release.yml`, which writes them into each release's notes, and the "Verify a
    release" section of its how-to "Install kausa with Helm"). `INDEX`, `AMD64`, `ARM64` and
    `CHART_DIGEST` are the `sha256:…` digests the release's notes list for the image, the image of
    each architecture and the chart: the check is by digest, because a tag can be moved. With
    cosign v3 or later:

    ```sh
    ID="https://github.com/fedeam/kurita/.github/workflows/release.yml@refs/tags/$TAG"
    ISSUER=https://token.actions.githubusercontent.com
    cosign verify "$IMAGE@$INDEX" --certificate-identity "$ID" --certificate-oidc-issuer "$ISSUER" > /dev/null
    cosign verify-attestation --type https://slsa.dev/provenance/v1 "$IMAGE@$INDEX" --certificate-identity "$ID" --certificate-oidc-issuer "$ISSUER" > /dev/null
    cosign verify-attestation --type https://cyclonedx.org/bom "$IMAGE@$AMD64" --certificate-identity "$ID" --certificate-oidc-issuer "$ISSUER" > /dev/null
    cosign verify-attestation --type https://cyclonedx.org/bom "$IMAGE@$ARM64" --certificate-identity "$ID" --certificate-oidc-issuer "$ISSUER" > /dev/null
    cosign verify "$CHART@$CHART_DIGEST" --certificate-identity "$ID" --certificate-oidc-issuer "$ISSUER" > /dev/null
    cosign verify-attestation --type https://slsa.dev/provenance/v1 "$CHART@$CHART_DIGEST" --certificate-identity "$ID" --certificate-oidc-issuer "$ISSUER" > /dev/null
    helm show chart "oci://$CHART" --version "${TAG#v}"
    ```

    Every command exits 0, from a shell with no registry login: the signature and the provenance
    of the image and of the chart, the CycloneDX SBOM attested to the image of each architecture,
    and the chart's metadata. Then, logged in with `gh auth login`, which it needs,
    `gh attestation verify "oci://$IMAGE@$INDEX" -R "$R"` exits 0 too. All of this is a condition
    of the first release, chart included.

### Where this departs from kausa's 0006

- **The bypass is written as it is.** kausa's 0006 says "with no bypass"; its ruleset has the
  admin bypass in `pull_request` mode. This ADR gives kurita the same bypass and describes it.
- **The required checks** are the four CI checks and `pr title`, which the [Contributing
  guide](../../CONTRIBUTING.md) relies on for the format of the squash commit's title. kausa's
  `kind (...)` checks have no counterpart yet: kurita has no end-to-end test. When one exists, its
  checks join the ruleset, as kausa's did.
- **Identities and AI attribution are conditions with a command**, not only a review.
- **The commands are in this ADR**, not in a separate how-to.
- **The first release has its own conditions** here; kausa decided its releases in later ADRs.
- **What publication enables is followed by the change that uses it:** the reporting form in the
  issue chooser after reporting is enabled (step 19), and `--required` in the merge command after
  the ruleset exists (step 21).
- **The private Git server is not part of this checklist**, because it is not part of publishing:
  its copy stays private and is not published. Its own protection of `main` is recorded in
  [`AGENTS.md`](../../AGENTS.md#remotes-merges-and-ci).
- **The sentences that publication makes false are swept by a command**, and the visibility
  conditions of the workflows are removed after the change (steps 17 and 18).
- **Labels not in English are renamed or deleted before publication** (step 12), except the
  maintainer's temporary label for the work that creates the repository, deleted when that work
  ends.
- **Reviews, commit comments, ref names, annotated tags and the logs of the Actions runs are
  scanned too** (steps 3 to 5), and a scan passes on `grep`'s exit status, not on its silence.
- **The Actions token, the pinning of actions, the CI secrets and Dependabot alerts are
  conditions with a command** (steps 13 to 15).
- **The steps can be delegated**, except those marked (maintainer).

## Consequences

- Publication is a deliberate, recorded step; a failed condition stops it. If something private
  turns up after publication, the repository is made private again first, and the badge is
  changed back after.
- Until publication nothing on GitHub requires a check on `main`; the person who merges waits
  until `ci`, `image` and `pr title` are green with `gh pr checks <number> --watch --fail-fast`
  (CONTRIBUTING). After publication, the ruleset requires them, the documented command takes
  `--required` (step 21), and the bypass leaves the duty to run it before a bypass merge.
- The completeness of the scan depends on the patterns file, which only the maintainer writes. A
  delegate can run the scan, but cannot vouch that the file lists everything private.
- Vulnerability reports have a private channel only from step 19 on
  ([Security policy](../../SECURITY.md)).
- The steps are written against GitHub's API and `gh` as of 2026-11-24. A command that changes
  shape is fixed here, with an `Update` paragraph, not worked around.
