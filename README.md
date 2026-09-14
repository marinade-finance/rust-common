# rust-common

Marinade Finance's shared Rust crates. One workspace, nine `marinade-*`
crates — proprietary, not published, pulled as git dependencies — mirroring
`typescript-common`'s private-workspace convention on npm.

Nothing here is new code. Almost every item was promoted from a named site
in a Marinade service with at least two independent repos behind it.
`marinade-bigquery` is the exception, extracted from validator-bonds alone,
ahead of its second consumer. The reasoning that is worth keeping lives in
the doc comment on the item — read those before changing a signature.

## The crates

A **band** below means a Solana major-version line — the 2.x crates or the 3.x
crates. It matters because one crate cannot depend on two of them at once, which
is what splits `marinade-solana-2x` from `-3x`.

| crate | what it is | dependencies |
|---|---|---|
| [`marinade-utils`](marinade-utils) | the "common common" crate — `bps`, `apply_bps`, `json_file` behind the `json` feature, and `redact` behind the `redact` feature | **none** required, and nothing Solana-typed at any version |
| [`marinade-solana-utils`](marinade-solana-utils) | band-independent Solana domain knowledge — `stake_offset`, the rent-exempt reserve, the minimum delegation | **none** — all plain integers |
| [`marinade-service`](marinade-service) | process lifecycle — tracing/APM init, panic hook, `shutdown_signal`, `try_join_spawned!`; health, operator-token auth and its axum extractor behind features | tokio, opentelemetry |
| [`marinade-db`](marinade-db) | the Postgres seam — `connect_tls` | tokio-postgres, postgres-openssl, openssl |
| [`marinade-bigquery`](marinade-bigquery) | the BigQuery read seam — `query_all` reads a query to completion: paginated, completion-polled, row-count-verified | gcp-bigquery-client |
| [`marinade-solana-2x`](marinade-solana-2x) / [`-3x`](marinade-solana-3x) | the genuinely band-specific RPC surface — stake-authority filters, and in 3x RPC retry plus call timing and a read-through TTL cache behind the `rpc` feature | solana-rpc-client-api + solana-pubkey of that band; `rpc` adds solana-rpc-client and moka |
| [`marinade-test`](marinade-test) | the Redis container fixture | testcontainers; take it as a dev-dependency |
| [`marinade-litesvm`](marinade-litesvm) | the litesvm fixtures — a stake account, the clock epoch, a populated `StakeHistory` | litesvm, and the Solana generation litesvm resolves to; take it as a dev-dependency |

**The layering is the point.** `marinade-utils` takes no dependency at
all, so any repo can use it whatever Solana major it is pinned to. Solana
domain knowledge lives one crate over even when it is a plain integer —
a `utils` crate that knows the byte layout of a stake account has stopped
being a common crate. Anything genuinely band-specific lives one crate
further out, because a single crate cannot depend on both `solana-sdk`
2.x and 3.x. A consumer that spans the bands may depend on both.

## Features

| crate | feature | adds | unlocks |
|---|---|---|---|
| `marinade-utils` | `json` | serde, serde_json, thiserror | `json_file::{read_from_json_file, write_to_json_file}` |
| `marinade-utils` | `redact` | regex, serde | `redact::{redact, RedactedError}` |
| `marinade-service` | `health` | dashmap, serde | `health::{HealthRegistry, HealthHandle, SystemHealth, HealthStatus}` |
| `marinade-service` | `auth` | jsonwebtoken, serde | `auth::{JwtAuth, Claims, Capability, Read, Write, AuthError}` |
| `marinade-service` | `axum` | axum, and `auth` | `auth_axum::{Auth, ProvideJwtAuth, AuthRejection}` |
| `marinade-solana-3x` | `rpc` | solana-rpc-client, moka, async-trait, serde_json | `timing::TimedRpcSender`, `cache::RpcCache` |

None is on by default. `marinade-utils` with no feature has zero
dependencies, which is what makes it safe for every repo; a CLI that wants
only the panic hook should not compile a health registry; and a consumer that
came for the stake filters should not compile a cache and an RPC client. What
the `rpc` feature does **not** save you is the transport tree — reqwest and
tokio arrive with `solana-rpc-client-api`, in both bands, whether it is on or
not.

## Building

```sh
make build
make test        # unit only
make test-all    # adds the container-gated tests; needs docker or podman
make lint        # clippy + fmt --check + rustdoc in both feature states
make fmt         # rustfmt, in place
```

Three Rust floors, not one, because the dependency trees differ and each is
compiled on its own to prove it: **1.85** for `marinade-utils` and
`marinade-solana-utils`, which have no dependencies to raise it; **1.89** for
the six in between; **1.93** for `marinade-litesvm`, whose litesvm tree reaches
a crate that needs it. Edition 2024 alone would be 1.85 throughout.

GitHub Actions runs `make lint` and `make test-all` on every push to `main` and
every pull request, and a third job compiles the workspace on 1.89 itself, so
the declared floor is checked rather than trusted. It also fails on a drifted
`Cargo.lock`, so a run is the one the author tested.

Strictness (`warnings = "deny"`, `clippy::all = "deny"`) and the dev
profile live in the workspace `Cargo.toml`, with the reasoning beside
them. **Compilation flags belong to a `[profile.*]` table, never to
`RUSTFLAGS`** — `RUSTFLAGS` leaks into every dependency's compilation and
busts cargo's fingerprint cache whenever it differs between local and CI.

## Depending on these crates

They are not on crates.io — `publish = false`, and `cargo publish` refuses the
whole set — so a consumer names the repository instead of a version:

```toml
[dependencies]
marinade-utils = { git = "ssh://git@github.com/marinade-finance/rust-common.git", rev = "<commit>" }
```

- **SSH, because the repository is private.** cargo's own git client wants an
  agent-loaded key; `net.git-fetch-with-cli = true` in `.cargo/config.toml`
  makes cargo shell out to `git` instead and reuse whatever access already
  works, which is usually what CI needs.
- **Pin `rev`.** There are no tags, on purpose, and every crate here is
  `0.1.0` — so a commit is the only thing that tells one state of this
  repository from another. `branch = "main"` tracks the tip and moves under you.
- One entry per crate you take. Cargo resolves them from the single checkout,
  and a crate that depends on a sibling gets it from the same one.

## Adopting a crate

Each item was shaped so its donor call sites adopt with an import swap,
and where that is not quite true the doc comment says so. Three worth
knowing before the first migration PR:

- **`bps` and `apply_bps` are complementary, not synonyms.** One measures a
  ratio, the other applies one; floor rounding means they do not round-trip.
  A migration step once called them "the same arithmetic".
- **`apply_bps` takes the amount first.** The only *named* donor,
  `calculate_proportional_value(bps, value)`, takes the rate first, and
  both parameters are `u64`, so a swapped adoption compiles silently.
- **`json_file` takes `impl AsRef<Path>`**, so one call site that spells
  its generics with a turbofish has to drop them; every other path
  spelling binds unchanged.

## Conventions this repo prescribes but does not ship

Where a maintained crate already does the job, the deliverable is a named
convention rather than a module — no dependency, no semver coupling,
nothing to maintain.

- **`Display`/`FromStr` string serde → `serde_with`.** Write
  `#[serde_as(as = "DisplayFromStr")]` (and `Option<…>`, `Vec<…>`,
  `HashMap<…, _>` for the composed shapes) instead of a hand-rolled serde
  module. It covers all 68 annotated fields in the org, its wire form is
  identical, and its impls are unchanged between `serde_with` 2.x and
  3.x. One behaviour does change: a hand-rolled map module sorts entries
  before writing and `HashMap<DisplayFromStr, _>` does not — use a
  `BTreeMap` if that byte stability matters.
- **lamports ↔ SOL → `solana_sdk::native_token`.** Use
  `lamports_to_sol` / `sol_to_lamports`; the SDK has shipped both since
  forever, and the hand-rolled copies disagree with each other about
  rounding.
- **Program deploy + upgrade authority in a Rust litesvm test →
  `litesvm-loader`.** Call `deploy_upgradeable_program` and
  `set_upgrade_authority` directly, no Marinade wrapper. Both already take
  typed arguments and do the whole job — buffer creation, chunked writes,
  deploy, and the authority handoff — so a wrapper would be indirection with
  no magic number to hide and no boilerplate to remove.
- **Health endpoints are `/health/live` and `/health/ready`**, `200` from
  liveness and `200`/`503` from readiness off `SystemHealth::status`.
  `marinade-service` owns the registry and the body; the routes stay with
  the consumer, which owns its own path prefix.

## Still open

Decisions nobody has made yet. They are recorded because the design
deliberately did not invent an answer:

1. **Crate versions.** Everything is `0.1.0`. The crates are proprietary and
   never published (`publish = false`); a consumer pulls them as git
   dependencies, and cargo resolves each `marinade-*` member in-tree. The
   `-2x`/`-3x` dependency on `marinade-solana-utils` carries a path and a
   version, but with no crates.io the version is documentation and the path is
   what resolves.
2. **A 4.0 band.** `staking-rewards` spans 3.0 and 4.0 today. A watch
   item; act on a second consumer.
3. **`marinade-merkle-tree`.** Two independently forked crates sharing a
   golden test hash — a whole-crate-identity merge, and no default was
   picked between validator-bonds' fork and distributor's.

## Related

- [`COMMON.md`](COMMON.md) — the `marinade-test` design note: why the crate
  is `start_redis` and nothing else, and where the fuller worked example
  lives, which is in no repository.
- Four in-tree "common" crates already exist elsewhere in the org
  (`validator-bonds/common-rs`, `settlement-common`,
  `staking-rewards-common`, and `rust-template`'s generated core) and
  **no cross-repo consumer imports any of them**. That is what these
  crates are for: the cheap win in this org is adoption, not extraction.
