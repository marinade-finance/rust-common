# rust-common

Marinade Finance's shared Rust crates: one workspace, eleven `marinade-*` crates.
Proprietary, not published, pulled as git dependencies.

Nothing here is new code. Almost every item came from a named call site in a
Marinade service that at least two repositories kept their own copy of.
`marinade-bigquery` and `marinade-auth` are the exceptions, extracted from
validator-bonds alone and from address-book alone, ahead of a second consumer. The reasoning worth keeping lives in the doc
comment on the item, so read those before you change a signature.

## The crates

A *band* below is a Solana major-version line — the 2.x crates or the 3.x
crates. `marinade-solana-2x` and `-3x` each take one band, and neither brings in
a Solana crate from the other band.

| crate | what it is | dependencies |
|---|---|---|
| [`marinade-utils`](marinade-utils) | the common-common crate: `bps` and `apply_bps`, `json_file` behind the `json` feature, `redact` behind the `redact` feature, `timefmt` behind the `timefmt` feature | none required, and no Solana type at any version |
| [`marinade-solana-utils`](marinade-solana-utils) | band-independent Solana domain knowledge: `stake_offset`, the rent-exempt reserve, the minimum delegation | none — every value is a plain integer |
| [`marinade-service`](marinade-service) | process lifecycle: panic hook, `shutdown_signal`, `try_join_spawned!`, plus health and operator-token auth behind features | tokio, tracing |
| [`marinade-apm`](marinade-apm) | telemetry: the tracing registry, OTLP span export, the flush guard and the panic-path flush | the opentelemetry 0.32 stack, with reqwest and rustls under it |
| [`marinade-auth`](marinade-auth) | the access JWT check for a service behind the auth service: `Verifier` checks EdDSA tokens against the issuer's JWK set, a spawned task keeps the set current, and the `Subject` axum extractor is behind `axum` | jsonwebtoken, reqwest with rustls, tokio |
| [`marinade-db`](marinade-db) | the Postgres seam: `connect_tls` | tokio-postgres, postgres-openssl, openssl |
| [`marinade-bigquery`](marinade-bigquery) | the BigQuery read seam: `query_all` reads a query to completion, paginated, completion-polled and row-count-verified | gcp-bigquery-client |
| [`marinade-solana-2x`](marinade-solana-2x) / [`-3x`](marinade-solana-3x) | the band-specific RPC surface: stake-authority filters, and in 3x RPC retry plus call timing and a read-through TTL cache behind the `rpc` feature, a keypair loader behind `keypair`, and spec off-chain messages behind `offchain-message` | solana-rpc-client-api and solana-pubkey of that band; `rpc` adds solana-rpc-client, moka and tokio, `keypair` adds solana-keypair, `offchain-message` adds solana-signature and solana-signer |
| [`marinade-test`](marinade-test) | the Redis and, behind `postgres`, the TLS Postgres container fixtures | testcontainers; take it as a dev-dependency |
| [`marinade-litesvm`](marinade-litesvm) | litesvm fixtures: a stake account, the clock epoch, a populated `StakeHistory` | litesvm, and the Solana generation litesvm resolves to; take it as a dev-dependency |

A seam above is the one place a service touches an external system: the crate
owns the connection and the protocol traps, the service owns what it does with
the answer.

`marinade-utils` takes no dependency at all, so any repo can use it whatever
Solana major it is pinned to. Solana domain knowledge lives one crate over even
when it is a plain integer: a `utils` crate that knows the byte layout of a
stake account has stopped being a common crate. Anything genuinely band-specific
lives one crate further out again, and a consumer that spans the bands depends
on both. A separation a consumer has to be able to decline gets a crate here,
not a feature.

## Features

| crate | feature | adds | unlocks |
|---|---|---|---|
| `marinade-utils` | `json` | serde, serde_json, thiserror | `json_file::{read_from_json_file, write_to_json_file}` |
| `marinade-utils` | `redact` | regex, serde | `redact::{redact, RedactedError}` |
| `marinade-utils` | `timefmt` | jiff 0.2, serde | `timefmt::{serialize_utc, serialize_opt_utc, format_utc_offset}` |
| `marinade-service` | `health` | dashmap, serde | `health::{HealthRegistry, HealthHandle, SystemHealth, HealthStatus}` |
| `marinade-service` | `auth` | jsonwebtoken, serde | `auth::{JwtAuth, Claims, Capability, Read, Write, AuthError}` |
| `marinade-service` | `axum` | axum, and `auth` | `auth_axum::{Auth, ProvideJwtAuth, AuthRejection}` |
| `marinade-service` | `ops` | axum, metrics, metrics-exporter-prometheus, and `health` | `ops::{OpsConfig, ops_router, serve_ops, install_metrics, run_probe}` |
| `marinade-auth` | `axum` | axum | `extract::{Subject, Unauthorized}` |
| `marinade-solana-3x` | `rpc` | solana-rpc-client, moka, async-trait, serde_json, solana-account, solana-epoch-info, tokio | `timing::TimedRpcSender`, `cache::RpcCache` |
| `marinade-solana-3x` | `keypair` | solana-keypair | `keypair::{parse, deserialize}` |
| `marinade-solana-3x` | `offchain-message` | num_enum, solana-hash, solana-sanitize, solana-sha256-hasher, solana-signature, solana-signer | `offchain_message::{OffchainMessage, VersionInput, MessageFormat}` |

None of them is on by default. `marinade-utils` with nothing enabled has zero
dependencies, which is what makes it safe for every repo. A CLI that wants only
the panic hook should not compile a health registry, and a consumer that came
for the stake filters should not compile a cache and an RPC client: `rpc` adds
118 crates, moka and borsh and a compression set among them. It does not save
you the transport tree, though — reqwest and tokio arrive with
`solana-rpc-client-api` in both bands, on or off.

## Building

```sh
make build
make test        # unit only
make test-all    # adds the container-gated tests; needs docker or podman
make lint        # clippy + fmt --check + rustdoc in both feature states
make fmt         # rustfmt, in place
```

Three Rust floors, not one, because the dependency trees differ: **1.85** for
`marinade-utils` and `marinade-solana-utils`, which carry no dependency to raise
it, **1.89** for the eight in between, and **1.93** for `marinade-litesvm`,
whose litesvm tree reaches a crate that needs it. Edition 2024 on its own would
be 1.85 throughout.

GitHub Actions runs `make lint` and `make test-all` on every push to `main` and
every pull request, and a third job compiles each of the three floors on its own
toolchain, read from the manifest that declares it, so a floor is checked rather
than trusted. It also fails on a drifted `Cargo.lock`, so a run is the one the
author tested.

The lint policy and the dev profile live in the workspace `Cargo.toml`, with the
reasoning beside them.

## Depending on these crates

They are not on crates.io — `publish = false`, and `cargo publish` refuses the
whole set — so a consumer names the repository instead of a version:

```toml
[dependencies]
marinade-utils = { git = "ssh://git@github.com/marinade-finance/rust-common.git", rev = "<commit>" }
```

- Use SSH, because the repository is private. Cargo's own git client wants an
  agent-loaded key. Set `net.git-fetch-with-cli = true` in `.cargo/config.toml`
  and cargo shells out to `git` instead, reusing whatever access already works,
  which is usually what CI needs.
- Pin `rev`. Cargo resolves a git dependency by revision and never reads the
  crate version, so the commit is the whole of what a build is pinned to, and
  `branch = "main"` tracks the tip and moves under you. The version moves per
  change and `CHANGELOG.md` says what each one carries — that is how you tell
  one state from another while reading, and it is not what you pin.
- Give every crate you take its own entry. Cargo resolves them all from the
  single checkout, and a crate that depends on a sibling gets it from the same
  one.
- Move the `rev` together across repositories that pass these types to each
  other. Cargo keys a git source by URL *and* revision and never unifies two
  revisions of one source, so a consumer that takes this repository at rev X
  while taking another Marinade repository that takes it at rev Y links both:
  two `RpcCache` types, two `HealthRegistry` types, and an error that reads
  "expected `RpcCache`, found `RpcCache`". No build in this repository can
  catch that, because it only exists in a consumer's graph.

Cargo never reads a git dependency's `Cargo.lock`, so your own resolver decides
the rest, and nothing in this repository's build can show you what you get:

- A Rust floor, the one listed above for the crate you took.
  `marinade-litesvm` brings 1.93 into a test build.
- gcp-bigquery-client 0.28, if you take `marinade-bigquery`. It re-exports the
  client at its crate root so a caller names one version of those types, which
  also means you cannot move past 0.28 until this crate does.
- The opentelemetry 0.32 stack, if you take `marinade-apm` — 123 crates,
  reqwest and rustls among them, and that exact opentelemetry generation.
- jsonwebtoken 12 and reqwest 0.13 with rustls, if you take `marinade-auth`.
- Both `five8` majors side by side, if you span the bands. That resolves; a
  scratch consumer holding its own lockfile confirmed it, which is the only
  place it can be confirmed.

## Adopting a crate

Each item was shaped so its donor call sites adopt with an import swap, and the
doc comment says so where that is not quite true. Three to know before the first
migration PR:

- `bps` and `apply_bps` are complementary, not synonyms. One measures a ratio,
  the other applies one, and floor rounding means they do not round-trip. A
  migration step once called them "the same arithmetic".
- `apply_bps` takes the amount first. The only *named* donor,
  `calculate_proportional_value(bps, value)`, takes the rate first, and both
  parameters are `u64`, so a swapped adoption compiles silently.
- `json_file` takes `impl AsRef<Path>`, so the one call site that spells its
  generics with a turbofish has to drop them. Every other path spelling binds
  unchanged.

## Conventions this repo prescribes but does not ship

Where a maintained crate already does the job, the deliverable is a named
convention rather than a module.

- `Display`/`FromStr` string serde: use `serde_with`. Write
  `#[serde_as(as = "DisplayFromStr")]`, and `Option<…>`, `Vec<…>` or
  `HashMap<…, _>` for the composed shapes, in place of a hand-rolled serde
  module. It covers all 68 annotated fields in the org, its wire form is
  identical, and its impls are unchanged between `serde_with` 2.x and 3.x. One
  behaviour does change: a hand-rolled map module sorts entries before writing
  and `HashMap<DisplayFromStr, _>` does not, so reach for a `BTreeMap` where
  that byte stability matters.
- lamports to SOL and back: use `solana_sdk::native_token::lamports_to_sol` and
  `sol_to_lamports`. The SDK has shipped both since forever, and the
  hand-rolled copies disagree with each other about rounding.
- Program deploy and upgrade authority in a Rust litesvm test: call
  `litesvm-loader`'s `deploy_upgradeable_program` and `set_upgrade_authority`
  directly. Both already take typed arguments and do the whole job — buffer
  creation, chunked writes, deploy, and the authority handoff — so a Marinade
  wrapper would hide no magic number and remove no boilerplate.
- Metric definitions belong to the consumer. `marinade-service`'s `ops`
  feature ships the plumbing every worker had rebuilt — native-staking,
  waypoint, manifold and the operator bot each serve the same `/metrics`
  beside their probes — and records only `<service>_build_info`. Names follow
  `<service>_<name>`, with `_total` on counters and `_seconds` on durations.
  `marinade-apm` stays spans-only.
- Health endpoints are `/healthz` and `/readyz`, the default probe paths of the
  platform's `mnde-app` chart, answering `200` from liveness and `200` or `503`
  from readiness off `SystemHealth::status`. `marinade-service` owns the
  registry and the body, and its `ops` router serves both with `/metrics` on
  `0.0.0.0:9000`.

## Still open

Two decisions nobody has made yet, recorded because the design deliberately did
not invent an answer:

1. A 4.0 band. `staking-rewards` spans 3.0 and 4.0 today. Watch it, and act on
   a second consumer.
2. `marinade-merkle-tree`. Two independently forked crates share a golden test
   hash, so merging them merges a whole crate identity, and nobody picked
   between validator-bonds' fork and distributor's.
