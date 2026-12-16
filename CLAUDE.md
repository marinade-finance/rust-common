# Development Wisdom — rust-common

Project-specific patterns and gotchas. `README.md` is the map: the crate table,
the layering rule, the feature table, the MSRV floors, what CI runs, and what a
consumer inherits. This file is what the README does not say — the conventions a
maintainer works under and the traps that have already bitten.

## Layout

Eleven `marinade-*` crates in one workspace. **A separation that has to hold gets a
crate, not a feature.** The README states the rule; the argument for it belongs
here. Cargo unifies features across a dependency graph, so one crate switching a
feature on switches it on for every consumer in that build and none of them can
switch it back off. Taking a crate costs its own graph and nothing else, which
is the only way to hand a consumer a tree it can decline. That is what puts span
export in `marinade-apm` rather than behind a feature on `marinade-service`:
`marinade-service` resolves 18 crates, `marinade-apm` resolves 123, and only a
service that exports spans names it. `marinade-auth` is a crate on the same
rule: it resolves reqwest and rustls, and only a service that checks access
JWTs names it.

The existing feature gates (`health`/`auth`/`axum`, `json`/`redact`, `rpc`) are
deliberate and were not revisited — inside one crate, the consumer that enables
a feature is the consumer that pays for it, which is what a feature is for.

**Prefer extending an existing crate over adding one.** `marinade-web` was cut
at spec time on that rule, and `auth`/`auth_axum` went into `marinade-service`
instead. `marinade-apm` is the measured exception: the crates-not-flags rule
outranks it when the whole point is a tree a consumer can decline.

**These crates exist to be imported across repos**, which is what the four
in-tree "common" crates elsewhere in the org do not do — `validator-bonds/common-rs`,
`settlement-common`, `staking-rewards-common` and `rust-template`'s generated
core have no cross-repo consumer between them.

## Build / test / lint

**The Makefile stays the plain list of local commands** — the CI-only flags live
in the workflow, not threaded through it. Run `make lint test` before committing
anyway; a red CI arrives long after the push.

Every make target is workspace-wide; narrow by hand while iterating.
`cargo test -p marinade-solana-3x --all-features cache` runs one crate's matching
tests, `cargo test -p marinade-test -- --ignored` runs only the container-gated
ones. Advisory scanning is not a target here — an org-level `cargo-deny`
workflow fails the build on one, and this repo carries no `deny.toml`.

## Test layout

A unit test lives in a sibling file, never an inline `mod tests` — `bps.rs` is
tested by `bps_test.rs`. Two wirings are in use, and the difference is
load-bearing: most crates declare the module from `lib.rs` (`#[cfg(test)] mod
bps_test;`), which makes the test a *sibling* of the code and leaves private
items unreachable; a crate that needs a private item declares it at the bottom
of the source file itself with `#[cfg(test)] #[path = "clock_test.rs"] mod
clock_test;`, which makes it a *child* that can see them. `marinade-litesvm`,
`marinade-solana-3x`, `marinade-test` and `marinade-bigquery` all do. Use the
child form rather than widening an item to `pub(crate)` for a test's sake. The test module for a feature-gated module gates on the feature too,
`#[cfg(all(test, feature = "json"))]`; without that the default-feature build
cannot resolve what the test imports. Four files live in a `tests/`
directory instead, and they share a reason: none pairs with a source module, and
each takes the outside view of the crate. The two `tests/stake_layout.rs`, in
`marinade-solana-3x` and `marinade-solana-2x`, each serialize a real
`StakeStateV2` as ground truth for `marinade-solana-utils`'s published offsets;
`marinade-bigquery/tests/query_wiring.rs` drives `query_all` over a socket
against a fake BigQuery, which is the only way to see the two calls that talk to
Google. `marinade-apm/tests/export.rs` drives span export over a socket to a stub
collector, the only way to see the `Authorization` header on the wire.

## Traps

- **A consumer's resolver never reads this repository's `Cargo.lock`.** Every
  break in this class is invisible to every build in here: `marinade-litesvm`'s
  version floor (litesvm 0.16 asks for the agave 4.2 line a fresh resolver picks
  anyway; 0.15.2 did not, and no pin here could have reached a consumer), and the
  two-revisions collision the README's last bullet spells out. Check a version
  bump with a scratch crate that depends on the path and has its own lockfile.
- **The `StakeStateV2` ground-truth offset test is one file per band**:
  `marinade-solana-3x/tests/stake_layout.rs` for 3.x and
  `marinade-solana-2x/tests/stake_layout.rs` for 2.x. Between them they are what a
  green build catches Solana stake-layout drift with, and both bands need one
  because `filters.rs` builds live `memcmp` filters from those constants, where a
  diverged layout returns an empty page rather than an error. Neither can live in
  `marinade-solana-utils`, which is zero-dep by design. Each band's
  `solana-stake-interface` dev-dependency is the release that shares its own
  `solana-pubkey`: 2.0 for `-3x` on 3.0.0, 1.2 for `-2x` on 2.x. That is a
  preference, not a constraint — two `solana-pubkey` majors do not collide,
  because both are re-exports of `solana-address`, and `-3x` already resolves
  4.2.1 under `solana-rpc-client-api`.
- **`marinade-solana-2x` and `-3x` keep `src/filters.rs` and
  `src/filters_test.rs` byte-identical on purpose.** Nothing enforces either
  pair; if you touch one, mirror it.
- **A crate doc must not link a `cfg`-gated item.** `[`json_file`]`,
  `[`health`]`, `[`cache`]` and friends resolve only when their feature is on;
  rustdoc reads the same doc with it off and fails. Name a gated module as a
  code span. The two-state `make lint` doc build is the only thing in this repo
  that catches it — clippy and the tests do not build docs.
- **The README's "prescribes but does not ship" list is a decision, not a gap.**
  Each item was weighed and left to a maintained crate or to the consumer. Do not
  add a module for one; the reasoning is in the README.
- **A dependency bump can move an MSRV floor silently.** A crate can need a
  newer rustc than it declares, so no manifest in the tree will say the floor
  moved; only compiling on the toolchain finds it, which is what CI does. Each
  floor's own cause sits in the manifest that declares it.

## Docs

- Every crate ships a short, factual `README.md` — what it is, its features, a
  tiny usage snippet. That is the page a consumer reads on GitHub; keep them
  good, do not let them rot.
- **No `ARCHITECTURE.md`.** The root `README.md` carries the layering and the
  per-crate provenance; the per-item rustdoc carries the why. A separate
  architecture doc would only drift out of sync.
- `COMMON.md` is the one design note that outlived its spec — `marinade-test`'s
  scope decision. A second one earns its own file only on the same terms.
- Design scratch is gitignored, never committed: `.ship/`, `.diary/`, `specs/`,
  `BUGS.md`. The code and the READMEs are the documentation.

## Release

Same convention as `typescript-common`. One `LICENSE` at the root and no
per-crate copy: cargo only reads `license-file` when it packages, and
`publish = false` means it never does.

- **A release is a version bump + `CHANGELOG.md` entry + commit.** Do NOT tag.
  A tag would read as a coordinate a consumer can pin, and there is no such
  thing here: cargo resolves a git dependency by revision and never reads the
  version, so a `rev` is the only thing that pins a build.
- **A change a consumer would want to know about earns a bump; a typo does not.**
- **One version for the eleven.** `[workspace.package].version` is where it is
  written and every member inherits it with `version.workspace = true`, so the
  set cannot drift apart. A path dependency between members carries no `version`
  of its own — a second copy is a thing to forget, and cargo resolves it by path
  regardless.
