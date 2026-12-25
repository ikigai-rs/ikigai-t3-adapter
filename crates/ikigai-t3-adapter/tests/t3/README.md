# Files copied from T3 Code

`v0.1.17/` holds three files from [T3 Code](https://github.com/pingdotgg/t3code) at tag `v0.1.17`,
commit `7d83e0cad934e53da313b1e4e410695d9706669d`, byte for byte:

- `LinearApi.graphql` and `LinearApi.graphql.ts`, from `packages/issue-tracker-linear/src/server/`:
  the queries T3 sends to Linear, and the types it decodes the answers with.
- `LICENSE`, T3 Code's MIT license and copyright notice, which covers both.

`SHA256SUMS` is their digests; check them with `shasum -a 256 -c SHA256SUMS`. Nothing here is
compiled or run. The tests read the first two as text.

The directory's name is the crate's `SUPPORTED_T3`. To support another release, copy its files
into a directory of that name, change the constant, and change the pin in `tests/pinned.rs`. A test
fails when any one of them changes alone.
