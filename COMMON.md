# `marinade-test` — design note

The crate itself is the source of truth: `marinade-test`, whose
doc comments carry the exact signature and the podman port-resolution
workaround that is the reason it exists. Note that the Postgres half of
the original design was **cut** at the 2026-08-05 minimality review —
n=1, `staking-rewards` and its worktrees — so the crate is `start_redis`
and nothing else.

The fuller worked example — `Cargo.toml`, `lib.rs`, workspace wiring,
before/after call sites, and the Tier-1/Tier-2 commonization map — lives in
the private multi-repo workspace this repository is cloned into, and is
checked into no repository at all. Nothing here depends on reading it: the
crate's own doc comments are the source of truth and this file is the
checked-in summary. Anyone who does open it should read every
`rs-common`/`rs_common` in it as `marinade-test`/`marinade_test`.
