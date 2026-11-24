## What and why

<!-- What this changes and why. Link the issue or ADR it implements. -->

## Checklist

- [ ] The title follows Conventional Commits with a scope: `type(scope): subject`, up to 64 characters (GitHub appends ` (#<number>)` and the result becomes the commit header on `main`)
- [ ] The checks in [AGENTS.md](https://github.com/fedeam/kurita/blob/main/AGENTS.md#verification-same-as-ci) pass (`docker build --target ci .` runs them all)
- [ ] A feature comes after its ADR was accepted; a new or changed remediation comes with fixtures that select it, the closest ones that must not, and the expected proposal
- [ ] No new permission, no new write to the cluster and nothing new leaving it without an ADR and an update to `SECURITY.md`
- [ ] Docs are updated, with an ADR if this makes a decision, and `CHANGELOG.md` under `Unreleased` if users will notice the change
- [ ] No secrets, internal hostnames, personal data or real cluster output (logs, event messages, names, addresses, even sanitized by hand) in code, fixtures or docs: fixtures use invented values
