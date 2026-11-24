# 0004. Name the project kurita, without a type prefix

- Status: accepted
- Date: 2026-11-24

## Context

The maintainer's personal standard gives every repository name a **type prefix**; a controller
would be `tool-kurita` or `infra-kurita`. Since 2026-10-23 the standard names public open-source
projects after the product, without a prefix, and each one records this in an ADR of its own, as
kausa did (kausa's ADR 0005).

The name: *curita* is a band-aid in Rioplatense Spanish, a small fix applied on the spot, which is
what kurita proposes. The *k*, for Kubernetes, pairs it with *kausa* ("cause"): one says why a
workload fails, the other proposes the patch.

What was checked on 2026-11-24, without credentials
([Availability of the name kurita](../research/2026-11-24-name-availability.md)):

- crates.io: no crate named `kurita` (the sparse index and the API answer 404).
- Artifact Hub: no package matches `kurita`.
- npm and PyPI: no package named `kurita` (404).
- GitHub: 164 public repositories have `kurita` in their name, none about Kubernetes; the
  largest, `xkcd/kurita`, is a tool for choosing emoji. A search for `kurita` and `kubernetes`
  returns nothing. No `fedeam/kurita` existed before this one.
- Docker Hub, through its public API: no official image named `kurita` (`library/kurita` answers
  404), but a user `kurita` exists, unrelated to the project. So the image is to be published on
  `ghcr.io`, under the maintainer's namespace, not on Docker Hub. `ghcr.io` was not checked
  beyond that.
- Kurita Water Industries is a Japanese water-treatment company with the same name, in an
  unrelated field. This comes from general knowledge; no trademark register was searched.

## Alternatives considered

- **Follow the standard as is** (`tool-kurita`): consistent with the maintainer's private
  repositories, but a prefixed name is harder to find for potential users, and it would not
  match kausa.
- **Look for another name:** the package registries that were checked (crates.io, Artifact Hub,
  npm, PyPI) have nothing named `kurita`, and the existing uses of the word are in other fields,
  so the name was kept. On Docker Hub the name `kurita` belongs to an unrelated user, which only
  rules Docker Hub out for the image.

## Decision

The repository is named `kurita`, without a type prefix, as the standard allows for public
open-source projects. The maintainer, FedeAM, approved this on 2026-11-24 with the plan that
created the repository.

## Consequences

- The repository, the crate, the binary and the container image share one name: `kurita`, on Gitea
  and on GitHub (`fedeam/kurita`).
- The crate is not published (`publish = false`); reserving the name on crates.io is left for a
  real release.
- If Kurita Water Industries' name ever causes confusion or a claim, the project is renamed; nothing
  published depends on the name yet.
