# Availability of the name kurita

Whether the name `kurita` was free in the places the project would be published or searched for,
checked on 2026-11-24 without credentials, for
[0004. Name the project kurita, without a type prefix](../adr/0004-name-without-prefix.md).

## Results

| Where | How | Result on 2026-11-24 |
|---|---|---|
| crates.io | Sparse index `https://index.crates.io/ku/ri/kurita` and `https://crates.io/api/v1/crates/kurita` | 404 on both: no crate |
| Artifact Hub | Package search for `kurita` | 0 packages |
| npm | `https://registry.npmjs.org/kurita` | 404 |
| PyPI | `https://pypi.org/pypi/kurita/json` | 404 |
| GitHub | Repository search `kurita in:name is:public` | 164 results, several named exactly `kurita`, all from other owners and fields; the largest is `xkcd/kurita`, "A system for competitive selection, primarily of emoji", in Haskell |
| GitHub | Repository search `kurita kubernetes` | 0 results |
| Docker Hub | `https://hub.docker.com/v2/repositories/library/kurita/` | 404: no official image |
| Docker Hub | `https://hub.docker.com/v2/users/kurita/` | 200: a user `kurita` exists, unrelated to the project |

`fedeam/kurita` did not exist before this repository was created. Because the Docker Hub
namespace `kurita` belongs to someone else, the image is to be published on `ghcr.io`, under the
maintainer's namespace.

## Not checked

- **Trademarks.** No trademark register was searched. Kurita Water Industries, a Japanese
  water-treatment company, uses the name; this is general knowledge, not the result of a search.
  Its field is unrelated to software for Kubernetes.
- **ghcr.io and other container registries.** Not checked beyond the choice of the maintainer's
  namespace on `ghcr.io`.
