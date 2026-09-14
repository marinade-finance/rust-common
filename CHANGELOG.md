# Changelog

The `marinade-*` crates are versioned together as a set. They are proprietary
and not published to crates.io (`publish = false`); consumers pull them as git
dependencies. A release is a version bump + this entry + a commit — not tagged
(see CLAUDE.md).

## 0.1.0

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
  behind the `auth` feature (`JwtAuth` mints and verifies; a token carries one
  scope, `read` or `write`, `write` satisfies a `read` gate, and a rejection is
  coarse — invalid or forbidden — so a response carries no hint which check
  failed), with the `axum` feature adding the `Auth<Read>` / `Auth<Write>`
  extractor (a bare `401` or `403`, and `503` from a state with no secret
  configured, so a surface without a secret is unreachable rather than open).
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
