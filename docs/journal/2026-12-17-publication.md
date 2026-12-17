# 2026-12-17 — The repository goes public

## Request: run the publication checklist of ADR 0005 and make the repository public

Run every step of [ADR 0005](../adr/0005-publication-checklist.md) on a fresh mirror, change the
visibility only when they pass, then enable what a public repository gets and record it (step 24).

## What was done

- **Before the change (steps 1 to 17):** the scans of the history, the tags, the issues, pull
  requests, comments and reviews, and the logs of every Actions run, against the maintainer's
  file of private patterns, found nothing. They ran on a mirror in the morning, and again on a new
  mirror right before the change, for what had been merged and run since.
  - Step 5: seven cancelled runs have no stored log (`BlobNotFound`), four in the first pass and
    three in the second. A run cancelled before its first step wrote nothing, so nothing of them
    can be exposed.
  - Step 6 matched only the text of ADR 0005 itself, its own pattern and the `cluster.local` it
    quotes. Step 9 printed four `Co-authored-by: dependabot[bot]` trailers. The maintainer read
    both outputs and accepted them, as the updates of 2026-12-17 in ADR 0005 say.
  - Step 13: `sha_pinning_required` was `false`; it was enabled, and the check printed `true`.
  - Step 14: no Actions or Dependabot secret, no variable and no environment.
  - Step 16: the landscape survey dated 2026-11-24 was repeated
    ([Remediation landscape, repeated on
    2026-12-17](../research/2026-12-17-remediation-landscape.md)), and ADR 0001 got an update.
  - Step 17: the sweep of the text that described the repository as private (#35).
- **The change (step 18):** `gh repo view --json visibility` prints `PUBLIC`. The conditions on
  `github.event.repository.private` left the workflows (#37); the publish job of the release
  workflow keeps its own (ADR 0009).
- **After the change (step 19):** private vulnerability reporting, secret scanning, push
  protection and Dependabot security updates enabled. The security link of the issue forms opens
  the reporting form.
- **Step 20:** the CI run on `main` at the merge of #37 passed `ci`, `ci-arm64`,
  `image (ubuntu-24.04)` and `image (ubuntu-24.04-arm)`, the first on `main` on arm64 runners.
- **Step 21:** the ruleset on `main`, as ADR 0005 writes it: the five checks, one approving
  review, squash merges only, linear history, no deletion and no force push, with the admin role
  allowed to bypass it for pull requests. The merge settings print what `AGENTS.md` documents.
  `AGENTS.md`, `CONTRIBUTING.md` and the comment of `pr-title.yml` now wait with
  `gh pr checks <number> --required --watch --fail-fast`.

## The first Scorecard result (step 22)

The run on `main` at the merge of #37 published a score of 6.2. It ran before the ruleset
existed. Checks at 10: Dangerous-Workflow, Security-Policy, Dependency-Update-Tool,
Token-Permissions, Binary-Artifacts, Pinned-Dependencies, Vulnerabilities, Packaging, License and
CI-Tests. At 0, with Scorecard's reason:

| Check | Reason |
|---|---|
| Maintained | Created within the last 90 days. |
| Code-Review | 0 of 26 changesets approved: the maintainer merges alone. |
| Branch-Protection | Not enabled; the ruleset came after the run. |
| CII-Best-Practices | No badge. |
| Fuzzing | Not fuzzed. |
| SAST | No SAST tool on every commit. |
| Contributors | No contributing organization. |

Signed-Releases is -1: no release yet. No minimum score is set (ADR 0005). The bypass of the
ruleset counts against Branch-Protection, as it does for kausa.

## Pending

- **Step 23 (maintainer):** a message to the address of the Code of conduct reaches the
  maintainer. No command checks it.
- **Whether a bypass merge skips the required checks** is still not tested (ADR 0005, step 21).
  Until it is, every bypass merge waits for `gh pr checks <number> --required` first.
