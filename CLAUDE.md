# Development Wisdom — rust-common

Project-specific patterns and gotchas. The crate layout, the layering rationale,
and the per-crate provenance live in `README.md`; this file is the conventions
and the traps.

## Layout

Nine `marinade-*` crates in one workspace — proprietary, never published, pulled
as git dependencies (`publish = false` across the set). The layering is
load-bearing, not cosmetic — see the README table. The short version:
`marinade-utils` takes zero dependencies so any repo on any Solana major can use
it; Solana domain knowledge is one crate out (`marinade-solana-utils`, still
plain integers); anything that names a Solana type lives one crate further
(`marinade-solana-2x`/`-3x`). A single crate cannot depend on both `solana-sdk`
2.x and 3.x — that is why the band split exists and must stay.

## Zero-warnings is a precondition, not a goal

`[workspace.lints]` denies `warnings` + `clippy::all`. These crates start clean
and inherit it from birth. A local `#[allow(..., reason = "...")]` is fine; a
warning backlog is not — never paste this policy into a repo that has one.

## Build / test / lint

`make build` / `make test` / `make lint` / `make fmt`. `make test` is unit only;
`make test-all` adds the container-gated integration tests (`marinade-test`'s
Redis fixture, `#[ignore]`d otherwise) and needs docker/podman. `make lint` is
clippy + `fmt --check` + rustdoc under `-D warnings`, the last one twice: once
`--all-features` and once with none, because a doc that resolves in one feature
state can fail in the other. GitHub Actions (`.github/workflows/ci.yml`) runs
`make lint` and `make test-all`, plus a `cargo check` on the MSRV toolchain and
a `cargo metadata --locked` lockfile guard. **The Makefile stays the plain list
of local commands** — the CI-only flags live in the workflow, not threaded
through it. Run `make lint test` before committing anyway; a red CI arrives long
after the push.

Every make target is workspace-wide; narrow by hand while iterating.
`cargo test -p marinade-solana-3x --all-features cache` runs one crate's matching
tests, `cargo test -p marinade-test -- --ignored` runs only the container-gated
ones. `make audit` needs `cargo install cargo-audit`.

## Test layout

A unit test lives in a sibling file, never an inline `mod tests` — `bps.rs` is
tested by `bps_test.rs`. Two wirings are in use, and the difference is
load-bearing: most crates declare the module from `lib.rs` (`#[cfg(test)] mod
bps_test;`), which makes the test a *sibling* of the code and leaves private
items unreachable; `marinade-litesvm` declares it at the bottom of the source
file itself with `#[cfg(test)] #[path = "clock_test.rs"] mod clock_test;`, which
makes it a *child* that can see them. Prefer the child form when a test needs a
private item, rather than widening the item to `pub(crate)` for the test's
sake. The test module for a feature-gated module gates on the feature too,
`#[cfg(all(test, feature = "json"))]`; without that the default-feature build
cannot resolve what the test imports. `marinade-litesvm/tests/stake_layout.rs`
is the workspace's only `tests/` file: it serializes a real `StakeStateV2` as
ground truth for `marinade-solana-utils`'s published offsets.

## Traps

- **`marinade-litesvm`'s version floor is a consumer's problem, not ours.** A
  consumer's resolver never reads this repository's `Cargo.lock`, so a dependency
  bound that only works with our pins works nowhere else. litesvm 0.16 asks for
  the agave 4.2 line a fresh resolver picks anyway; 0.15.2 did not, and no pin
  here could have reached a consumer. Check a version bump with a scratch crate
  that depends on the path and has its own lockfile — the workspace build cannot
  see this class of break.
- **The `StakeStateV2` ground-truth offset test lives in `marinade-litesvm`**, not
  `marinade-solana-utils` (zero-dep, can't host it) nor `-3x` (its pubkey 3.x
  collides with `solana-stake-interface` 3.1's pubkey 4.x). It is the one place a
  green build catches Solana stake-layout drift.
- **`marinade-solana-2x/src/filters.rs` and `-3x/src/filters.rs` are kept
  byte-identical on purpose.** Nothing enforces it; if you touch one, mirror it.
- **A crate doc must not link a `cfg`-gated item.** `[`json_file`]`,
  `[`health`]`, `[`cache`]` and friends resolve only when their feature is on;
  rustdoc reads the same doc with it off and fails. Name a gated module as a
  code span. `make lint` documents the workspace in both feature states, which
  is the only thing in this repo that catches it — clippy and the tests do not
  build docs.
- **The README's "prescribes but does not ship" list is a decision, not a gap.**
  String serde (`serde_with`), lamports ↔ SOL (`solana_sdk::native_token`),
  litesvm program deploy (`litesvm-loader`), the health *routes* — each was
  weighed and left to a maintained crate or to the consumer. Do not add a module
  for one; the reasoning is in the README.
- **MSRV is the dependency tree's floor, not the edition's, and there are three
  of them.** 1.85 for the two zero-dependency crates, 1.89 for the workspace,
  1.93 for `marinade-litesvm` — whose litesvm tree reaches `solana-syscalls`
  4.2.2, a crate that needs 1.93 while declaring no `rust-version` at all. That
  is why every floor here was found by compiling on the toolchain and not by
  reading manifests, and why CI runs three checks. A dependency bump can move a
  floor without any manifest saying so.

## Docs

- Every crate ships a short, factual `README.md` — what it is, its features, a
  tiny usage snippet. That is the page a consumer reads on GitHub; keep them
  good, do not let them rot.
- **No `ARCHITECTURE.md`.** The root `README.md` carries the layering and the
  per-crate provenance; the per-item rustdoc carries the why. A separate
  architecture doc would only drift out of sync.
- Design scratch is gitignored, never committed: `.ship/`, `.diary/`, `specs/`,
  `BUGS.md`. The code and the READMEs are the documentation.

## Release

Same convention as `typescript-common` — private workspace, not published.

- **Proprietary, all rights reserved (see `LICENSE`).** Not open source. Not
  published anywhere. `publish = false` is inherited by every crate, so
  `cargo publish` refuses the whole set — the guard, not just the intent.
- **Consumed as git dependencies.** A consumer names the crate and the repo;
  cargo resolves the workspace member in-tree. Nothing goes to crates.io.
- **A release is a version bump + `CHANGELOG.md` entry + commit.** Do NOT tag.
- The `marinade-*` crates version together as a set. The `version` on the
  `-2x`/`-3x` path dep of `marinade-solana-utils` is documentation now, not a
  crates.io coordinate; the git-dep consumer resolves it by path.
