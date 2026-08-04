# rust-common

Marinade Finance shared Rust crates. One monorepo, multiple
separately-published crates on crates.io, prefixed `marinade-` —
mirrors `typescript-common`'s convention.

**Status: design phase.** No code lands here until `specs/SPEC.md` is
approved and the first `specs/MIGRATION.md` steps are signed off.

## What's here today

```
rust-common/
├── README.md                          (this file)
├── COMMON.md                          marinade-test-tc design note (spawn_postgres/spawn_redis)
└── specs/
    ├── SPEC.md                        v3 design spec (13 crates, promoted from named files)
    ├── MIGRATION.md                   ordered swap plan, one PR per step
    ├── commonization-catalogue.md     evidence: C1-C10 / W1-W18 / M1-M6, file:line sourced
    ├── RESEARCH-PROTOCOL.md           six-round review protocol used to derive v2 (historical)
    └── migrations/                    superseded — see migrations/index.md banner
```

## How to read these

1. **`specs/commonization-catalogue.md`** — the evidence. Every
   duplication claim in `SPEC.md`/`MIGRATION.md` traces back to a
   candidate here (C1-C10: the tx-router/auction split-kernel fork;
   W1-W18: workspace-wide duplication; M1-M6: money/units). Spot-
   checked file:line by file:line before v3 was written; corrections
   found during that check are noted inline in `SPEC.md` and
   `MIGRATION.md` where they matter (e.g. the "byte-identical
   logger.rs/health.rs" claims turned out to be near-identical, not
   byte-identical — both docs say so at the relevant crate).

2. **`specs/SPEC.md`** — the design: 13 small, independently-shippable
   crates. Each section names the exact in-tree file the crate is
   promoted from, which sibling copies get deleted, and what was cut
   because no current call site needs it.

3. **`specs/MIGRATION.md`** — the adoption order: one numbered step
   per PR, file:line targets, a verify command, a rollback. Ordered
   pure-adoption-first; anything that changes behavior is marked
   **SIGN-OFF** and sorted last. Two known semantic divergences (the
   `best_sale` tie-break, f64-vs-decimal fixed-point scaling) are
   flagged as "do not silently merge," not migration steps.

4. **`COMMON.md`** — the detailed design for one crate,
   `marinade-test-tc`. Predates `SPEC.md` v3; kept because it's
   already a complete, ready-to-build design (`spawn_postgres`,
   honoring `TESTCONTAINERS_HOST_OVERRIDE`). `SPEC.md` is still the
   source of truth for how this crate fits the rest.

5. **`specs/migrations/`** — nine per-repo plans and a coverage matrix
   written against the retired v2 16-crate design (`marinade-obs`
   monolith, per-Anchor crates, `marinade-redis`, unified-metrics
   decision). Superseded by `specs/MIGRATION.md`; kept for history,
   not as an active plan — `specs/migrations/index.md` carries a
   banner saying so.

6. **`specs/RESEARCH-PROTOCOL.md`** — the six-round review method used
   to derive v2. Historical; v3 was derived by direct re-verification
   against the live repos instead (see `commonization-catalogue.md`).

## The central finding

Four shared crates already exist in-tree
(`validator-bonds/common-rs`, `settlement-common`,
`staking-rewards-common`, `rust-template/rust_app`) and **no
cross-repo consumer imports any of them** — confirmed by grep, zero
non-local `Cargo.toml` references. Most of `SPEC.md` is adoption of
code that already works, not new extraction; see `SPEC.md`'s "The
central finding" section.

## Naming

One scheme: `marinade-*`. `rs-common`/`rs_common` (used in `COMMON.md`
and the retired `specs/migrations/*.md`) is retired terminology —
`COMMON.md` has been updated to the new name; the per-repo migration
plans have not (historical, not active).

## Hosting

Public crates.io, mirroring `@marinade.finance` on npm.

## Companion docs

- The `marinade-explorer` scratch workbench at
  `../internal-docs/marinade-explorer/` is where the v2 analysis
  lived while that spec was being drafted. Sources of truth are here.
- The workspace-root `/home/ondra/links/mnde/COMMON.md` covers the
  same `marinade-test-tc` design as this repo's `COMMON.md`, plus one
  extra table (the Tier-1/Tier-2 commonization map). It is not owned
  by this repo and still says `rs-common` — treat it as a second copy
  of the same design note, not a competing one.
