# 0003. Write everything in English

- Status: accepted
- Date: 2026-11-24

## Context

kurita is meant to become a public open-source project, read and contributed to by people the
maintainer does not know, next to [kausa](https://github.com/fedeam/kausa), which is written in
English.

The maintainer's personal standard, which the maintainer's other repositories follow, is written
for Spanish: repositories, documentation and commits in Spanish, session logs in
`docs/bitacoras/`, ADRs with Spanish field names, and README badges that read `repositorio`,
`internet` and `estado`. kausa made an exception to it on 2026-10-23 (kausa's ADR 0004).

## Alternatives considered

- **Follow the standard as is** (Spanish, `docs/bitacoras/`): consistent with the maintainer's
  private repositories, but a Spanish-only project is harder to find, read and contribute to, and
  kurita's documentation would not match kausa's.

## Decision

Everything in the kurita repository is written in English, as an exception to the maintainer's
Spanish standard and in the same terms as kausa: code, comments, documentation, ADRs, journal
entries, commit messages, issues and pull requests. The maintainer, FedeAM, approved this on
2026-11-24 with the plan that created the repository. Conversations outside the repository are not
affected.

The documentation keeps the standard's structure, with the same English stand-ins as kausa:

| Standard (Spanish) | kurita (English) |
|---|---|
| `docs/bitacoras/YYYY-MM-DD-slug.md` | `docs/journal/YYYY-MM-DD-slug.md`, H1 `# YYYY-MM-DD — Topic` |
| `- Estado:` / `- Fecha:` in ADRs | `- Status:` / `- Date:` |
| `propuesto`, `aceptado`, `rechazado`, `obsoleto`, `reemplazado por` | `proposed`, `accepted`, `rejected`, `obsolete`, `superseded by` |
| `Estado al YYYY-MM-DD` on the front page | `Status as of YYYY-MM-DD` |
| Badges `repositorio`, `internet`, `estado` | `repository`, `internet`, `status`, same values translated and same colors |

## Consequences

- The README's first line carries the standard's three badges in English with the standard's
  colors: `repository: private` and `internet: no` in `0969da`, `status: in development` in
  `9a6700`. A second line carries the project's own badges ([`AGENTS.md`](../../AGENTS.md#readme-badges)).
- Agents working in this repository write English even where the maintainer's workspace asks for
  Spanish; [`AGENTS.md`](../../AGENTS.md) says so.
