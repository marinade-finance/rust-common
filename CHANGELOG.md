# Changelog

The `marinade-*` crates share one version, moved on every change worth telling a
consumer about, so a section here names a state of the repository you can point
at.

They are proprietary and never published to crates.io, since `publish = false`.
Consumers take them as git dependencies and pin a `rev`, which is what cargo
actually resolves: it reads a version, it does not fetch one. A release here is a
version bump, a section below, and a commit. Nothing is tagged. CLAUDE.md says
why.

## 0.11.0 — 2026-12-16

### Changed

- `marinade-service` — feature `auth` moves to jsonwebtoken 12, the major
  `marinade-auth` uses, so a service that takes both compiles one copy.
  `JwtAuth::new` now returns `Result` and gives an error for an empty secret.
  Add `?` at each call.

## 0.10.0 — 2026-12-14

### Added

- `marinade-auth` — a new crate, the access JWT check for a service behind the
  auth service. `Verifier::spawn` checks the config and spawns the task that
  keeps the issuer's JWK set current. `Verifier::verify` checks an EdDSA token
  against that set and gives its `sub`. `verify` refuses every token after the
  task stops. Feature `axum`: the `extract::Subject` extractor gives a handler
  the `sub`, and a request without a valid token gets 401.

## 0.9.0 — 2026-12-02

### Added

- `marinade-utils` — feature `timefmt`: `timefmt::serialize_utc`,
  `serialize_opt_utc` and `format_utc_offset` write a `jiff::Timestamp` byte
  for byte as chrono wrote a `DateTime<Utc>`, for serde and for `to_rfc3339()`,
  for years 0000 to 9999.
  validator-bonds, native-staking and paddling-pool replace their copies by
  adding `marinade-utils` with feature `timefmt` as a git dependency and
  swapping the import.

## 0.8.0 — 2026-11-21

### Added

- `marinade-solana-3x` — feature `offchain-message`: `offchain_message::OffchainMessage`
  builds, parses, signs and verifies spec off-chain messages, v0 and v1, byte
  for byte with `@solana/kit`.
  `solana-offchain-message` 3.x and 4.x cannot parse a kit v0 message and have
  no v1.

## 0.7.0 — 2026-10-29

### Added

- `marinade-service` — `HealthRegistry::drain()` turns readiness off for good
  and logs once at INFO, so a graceful shutdown no longer logs an ERROR.
  `second_signal()` resolves on the second SIGINT/SIGTERM, so a drain can be
  raced against it and a second Ctrl+C cuts it short.
- `marinade-apm` — `LogFormat::Pretty`, the plain line in ANSI colour, parsed
  from `pretty`. A live token may go over `http` to `127.0.0.1`, `localhost`
  or `[::1]`.
- `marinade-db` — `connect_tls` sets `connect_timeout` 10 s,
  `tcp_user_timeout` 30 s and `keepalives_idle` 60 s where the URL sets none.
- `marinade-test` — feature `postgres`: `start_postgres_tls()` starts a
  TLS-only Postgres and hands back its URL, its self-signed cert as the CA file,
  and the container.

### Changed

- `marinade-service` — a registered health component starts pending, not
  healthy, so a pod whose critical component is never marked healthy never turns Ready and
  the compiler says nothing. Find each `.register(` and call `mark_healthy` once
  it works, unless a `run_probe` already sets that handle. `run_probe` takes the timeout as
  an argument (`PROBE_TIMEOUT` is the old 3 s), and logs a WARN once per
  distinct failure and an INFO on recovery instead of a WARN every tick and an
  ERROR on the transition.
- `marinade-apm` — a bare level in `log_directives` replaces `log_level`
  instead of being refused.
- Bumps `metrics-exporter-prometheus` to 0.18 and `opentelemetry` to 0.33, to
  match axum-prometheus 0.10 and rust-template.

## 0.6.0 — 2026-10-27

### Added

- `marinade-solana-3x` — feature `keypair`: `keypair::parse` turns a string that
  is solana-keygen's JSON byte array or the path of a keypair file into a
  `solana_keypair::Keypair`, and `keypair::deserialize` is the same as a serde
  `deserialize_with` function, which is how a confique config takes it on
  `Keypair` and `Option<Keypair>` fields. A key mounted as a file stays out of
  the process environment. An error never repeats the input, not even as a
  path. Adds `solana-keypair`, which `rpc` already had in the lock.

## 0.5.0 — 2026-10-16

### Added

- `marinade-service` — feature `ops`: the ops listener a worker serves on
  `0.0.0.0:9000`. `ops_router` answers `/healthz` (`200`, no body),
  `/readyz` (`200` or `503`, the `SystemHealth` JSON) and `/metrics`;
  `serve_ops` runs it until a shutdown future resolves; `install_metrics`
  installs the process-wide `metrics` recorder, records
  `<service>_build_info{version}` and returns its 5 s upkeep as a future the
  caller runs; `run_probe` returns a future that re-checks an idle
  dependency on an interval with a 3 s timeout, and the component is not ready
  until the first check passes.
- `marinade-apm` — `ApmConfig` gains `log_directives`, comma-separated
  per-target overrides on top of `log_level` that refuse a directive that does
  not parse, and `log_format`, `LogFormat::Plain` or `LogFormat::Json`. A
  struct literal must name both: `log_directives: ""` and
  `log_format: LogFormat::Plain` keep the old output. The `env-filter` and
  `json` features of `tracing-subscriber` take the tree from 115 crates to 123.

### Changed

- Health endpoints are `/healthz` and `/readyz`, the default probe paths of the
  `mnde-app` chart, in place of `/health/live` and `/health/ready`.

## 0.4.1 — 2026-10-05

### Fixed

- `marinade-bigquery` — the `query_all` future is `Send` again, so a consumer
  can await it from `tokio::spawn` or an axum handler. The page fetch inside
  was an `AsyncFnMut`, and the compiler could not prove that bound's future
  `Send`.
- `marinade-bigquery` — every follow-up read carries the job location from the
  first answer. A later answer that left it out sent the next read without
  one, which BigQuery refuses outside the US and EU multi-regions.
- `marinade-solana-3x` — a cached read's upstream call runs in the caller's
  tracing span, so with a live TTL it stays in the request's trace, as it does
  without one.
- `marinade-apm` — `setup_apm_tracing` trims the token, and refuses one that
  cannot be an HTTP header value. The exporter dropped such a header without a
  word, so a token read from a file with a trailing newline shipped every span
  with no `Authorization`. A `%` in the token now reaches the vendor as
  written, where the exporter url-decoded it.

### Changed

- The 2.x/3.x crate split is described as the choice it is. One crate can
  depend on both Solana majors; the split keeps each band's Solana crates out
  of a repo on the other band.

## 0.4.0 — 2026-09-23

### Changed

- `marinade-solana-3x` — `RpcCache::rpc` is a method rather than a public field.
  It is still the documented escape hatch for the reads that must not be shared;
  it now hands back `&Arc<RpcClient>` instead of exposing the field, so the
  struct has no public field left to repoint. Callers replace `cache.rpc` with
  `cache.rpc()`.

### Added

- `Debug` for `TimedRpcSender`, `HealthRegistry`, `TracingGuard` and `RpcCache`,
  so a consumer struct holding one can derive its own. `RpcCache` is written out
  rather than derived, because `RpcClient` has no `Debug` upstream: it prints
  whether caching is on and nothing else, since the field worth printing is the
  URL and a paid endpoint keeps its API key there. `ApmConfig` still has none on
  purpose — it holds the token.
- The three terms the docs used without explaining: "seam" (root `README.md`),
  "sysvar" (`marinade-solana-utils`, `marinade-litesvm`) and "APM"
  (`marinade-apm`), each defined where the crate first says it.

## 0.3.0 — 2026-09-23

### Removed

- `marinade-apm` — `ApmToken` is gone and `ApmConfig.apm_token` is a `&str`. The
  wrapper was justified by four interchangeable positional strings, which
  `ApmConfig` never was: its fields are named, so no permutation compiles in the
  first place. What it actually added over `&str` was a second spelling of the
  empty string, `ApmToken::disabled()`, and a missing `Debug` that `ApmConfig`
  does not derive either. An empty token is still the off switch. Callers replace
  `ApmToken::new(t)` with `t` and `ApmToken::disabled()` with `""`.
- `marinade-apm` — `impl From<SdkTracerProvider> for TracingGuard`. The guard is
  built in one place, and the impl was the only thing putting an
  `opentelemetry_sdk` type in the public surface.
- The ten per-crate `LICENSE` copies and their `license-file` keys. Cargo reads
  `license-file` only when it packages a crate, and `publish = false` means it
  never does, so the copies were ten identical files nothing read. The root
  `LICENSE` is unchanged and still governs the whole workspace.

### Fixed

- `marinade-db` — `connect_tls` shipped with no documentation at all. Its entire
  doc block, the TLS-is-enforced and CA-replaces-the-roots sections and the
  driver-handle example included, was one unbroken run of `///` lines that landed
  on the private `pinned_store` below it, so rustdoc rendered none of it on the
  crate's only public function.
- The `rpc` feature row in the README under-listed what the feature pulls in.
  `solana-account` and `solana-epoch-info` come with it too.

### Changed

- CI installs all three MSRV toolchains before `rust-cache` runs. The action keys
  on the toolchains present when it starts, and the job was installing 1.93 and
  1.85 after it, so two of the three compilers writing to `target/` were missing
  from the key naming those artifacts.
- `Result<T>` means the `anyhow` alias everywhere. Every file that returns one
  imports `anyhow::Result`, and the doc examples show that import rather than
  hiding it. A two-parameter `Result<T, E>` still resolves, so the typed-error
  crates are untouched.
- `marinade-db`'s README now tells a consumer to ping the database on an interval
  as well as watching the driver handle. The handle only reports a connection
  that has dropped; one that is up but hung, read-only or out of connections
  still looks healthy.
- Every doc comment, code comment and README is written in plain sentences. No
  behaviour changed, and no fact was dropped. Two were corrected on the way:
  `marinade-utils` blamed its 1.89 workspace pin on litesvm, which needs 1.93 and
  overrides upward, and `marinade-utils`'s README did not say that
  `RedactedError` redacts only on serialize, so logging one still logs the
  secret.

## 0.2.0 — 2026-09-11

### Added

- `marinade-apm` — the telemetry seam: the `tracing-subscriber` registry, OTLP
  span export, the `TracingGuard` that flushes the batch at shutdown, and a panic
  hook that flushes it on the crash path, where destructors do not run. That hook
  chains whatever hook was installed before it and neither logs nor exits, so it
  composes with `marinade-service`'s `install_panic_exit_hook` in either
  installation order and there is no wiring call to forget. `setup_apm_tracing`
  takes one `ApmConfig` whose fields are named at the call site, the token among
  them an `ApmToken` no other field accepts — four positional `&str` accept any
  permutation of themselves, and the one that puts the token in `service_name`
  ships the credential to the APM vendor as the `service.name` resource
  attribute. A live token over a non-`https` `apm_url` is refused before anything
  is built rather than put on the wire in cleartext; an empty token —
  `ApmToken::disabled()` — is the off switch.

### Changed

- `marinade-service` — span export moved to `marinade-apm`, so the crate costs a
  consumer tokio and `tracing`: 18 crates where it was 118. The opentelemetry,
  OTLP, reqwest and rustls trees are resolved only by a service that names
  `marinade-apm`. A feature could not have done this — cargo unifies features
  across a dependency graph, so one crate enabling `apm` would enable it for
  every consumer in that build. Callers of `setup_apm_tracing`, `TracingGuard`,
  `ApmConfig` and `ApmToken` take the new crate and change the import; the panic
  hook, `shutdown_signal`, `try_join_spawned!` and the `health`/`auth`/`axum`
  features are where they were.
- `marinade-solana-3x` — a cached read runs its upstream call from a task of its
  own, so `RpcCache` with a live TTL wants a tokio runtime, and a caller that
  goes away mid-flight leaves the call running for whoever else is waiting
  rather than cancelling it. moka makes the first caller of a key the owner of
  the fetch, and a dropped owner sent the parked callers into a restart loop
  bounded by an `assert!`, so a per-request handler going away could panic
  another one.

### Fixed

- `marinade-bigquery` — the completion-poll budget bounds every answer that says
  the job is not complete, page token or not. Charging only the token-less ones
  left `query_all` re-asking forever against a server that keeps answering
  `job_complete: false` with a token, which is a hang rather than an error.
  Paging a job that has finished is still unbounded, because those answers are
  rows rather than waiting. The loop is driven by a test now: the fetch is a
  parameter, so the budget is exercised without a live `Client`.
- `marinade-solana-3x` — a cached read whose fetch the runtime cancelled says
  so. `JoinError::into_panic` panics on its own `expect` when the reason is a
  cancellation rather than a panic, so a runtime going down under an in-flight
  fetch buried the cause under a line about the reason not being a panic. A
  genuine panic is still re-raised on the caller's stack with its payload
  unchanged. `CachedReadError` gains no variant: it says what the call
  answered, and a shutdown is not an answer.

## 0.1.0 — 2026-09-11

Initial release — nine shared crates, each promoted from code duplicated across
Marinade's Rust services. The README names the donor and the layering; the
per-repo call-site evidence behind "at least two consumers" was working material
and is not checked in, so treat the claim as the author's and ask if it matters
to a decision. `marinade-bigquery` is the acknowledged exception, extracted from
validator-bonds alone.

### Added

- `marinade-utils` — `bps` / `apply_bps` basis-point arithmetic (widened to
  `u128` so a routine-magnitude balance cannot wrap the multiply), and
  `json_file` read/write behind the `json` feature (owns its error type, does not
  leak `anyhow`; the write stages a sibling and renames, so a failed write leaves
  the previous file whole, concurrent writers of one destination cannot share a
  staging file, and an existing destination keeps its permissions), and `redact`
  behind the `redact` feature (replaces every URL, `key=value` secret, JSON
  secret field, `Authorization:` header and bearer token in a string with a
  marker, idempotently; `RedactedError` is a `String` that does so when
  serialized, so a response type stops leaking by changing one field's type).
- `marinade-solana-utils` — band-independent Solana domain constants:
  stake-account authority offsets, the rent-exempt reserve, the minimum
  delegation. Zero dependencies.
- `marinade-service` — process lifecycle: tracing/APM init that flushes on the
  panic-exit path (`process::exit` runs no destructors, so the panic hook flushes
  spans explicitly), a panic-exit hook, `shutdown_signal`, `try_join_spawned!`,
  and a health registry behind the `health` feature (monotonic-`Instant` uptime,
  so a wall-clock step cannot panic a probe), and HS256 operator tokens
  behind the `auth` feature (`JwtAuth` mints and verifies;
  a token carries one scope, `read` or `write`, `write` satisfies a `read` gate,
  and a rejection is coarse — invalid or forbidden — so a response carries no
  hint which check failed), with the `axum` feature adding the `Auth<Read>` /
  `Auth<Write>` extractor (a bare `401` or `403`, and `503` from a state with no
  secret configured, so a surface without a secret is unreachable rather than
  open).
- `marinade-db` — `connect_tls`: TLS bootstrap + connect + driver-task spawn,
  enforcing `sslmode=require` (rejects an explicit `sslmode=disable` rather than
  silently downgrading to plaintext).
- `marinade-bigquery` — `query_all`: reads a BigQuery query to genuine
  completion — follows every page, waits out a job that answers `job_complete:
  false` before its rows are ready (bounded polls), carries the mandatory
  `location` back into each follow-up read, and verifies rows loaded against the
  reported total, so a short read is an error rather than a silently truncated
  `Vec`. The caller supplies only its SQL and a row parser.
- `marinade-solana-2x` / `marinade-solana-3x` — stake-account authority RPC
  filters for the Solana 2.x and 3.x bands; `-3x` also carries typed RPC retry
  that classifies node-behind JSON-RPC codes and the HTTP statuses that mean
  "later" as transient — never an auth failure or a body that will not decode —
  rejects a zero backoff base from both a test and a config file, and renders no
  error with the endpoint URL a provider keeps its API key in, and — behind the
  non-default `rpc` feature, which is what pulls in `solana-rpc-client` — a
  `TimedRpcSender` that logs any JSON-RPC call slower than its threshold
  together with the transport's running rate-limited total, and an `RpcCache`
  whose concurrent cold readers of one key collapse into a single upstream call
  (a zero TTL holds nothing, so the uncached path is the same code, and a
  failure keeps its type on both so the retry classifier still sees it). The
  blockhash is deliberately not cached.
- `marinade-test` — a Redis testcontainer fixture with the podman
  port-resolution workaround. Dev-dependency.
- `marinade-litesvm` — litesvm test fixtures: a stake account, the clock epoch,
  and a populated `StakeHistory` (rejects a gap in the epochs). Dev-dependency.
