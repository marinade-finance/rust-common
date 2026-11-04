# marinade-service

Process lifecycle for a Marinade service: how it starts, how it shuts down,
and — behind two optional features — whether it says it's healthy and who's
allowed to call its operator endpoints.

`install_panic_exit_hook` makes a panic on any thread take the whole process
down instead of leaving a dead task in a live runtime: it chains whatever
panic hook was already installed, logs an error, and exits with code 1.
`shutdown_signal` resolves on Ctrl+C or SIGTERM, including one that already
arrived before you started waiting on it — hand it to whatever drains
in-flight work, an axum server's graceful shutdown or a `select!` arm in a
worker loop. `second_signal` resolves once a second one has arrived, so a drain can be
raced against it and a second Ctrl+C cuts it short. `try_join_spawned!` runs `tokio::try_join!` over a set of
`JoinHandle`s and unwraps both layers `tokio::spawn` forces on you: it fails
fast on the first error, and a sibling task whose `JoinHandle` gets dropped
keeps running in the background rather than being cancelled — this joins, it
doesn't supervise.

The `health` feature adds a `HealthRegistry`: components register as critical
or not and start pending until marked healthy or their first probe passes,
readiness aggregates only the critical ones (so a registry with
nothing critical registered is never ready), and liveness just answers
healthy as long as the process can respond at all. Serve them at `/healthz`
and `/readyz`, the default probe paths of the platform's `mnde-app` chart.

The `ops` feature is that wiring for a worker, which has no API of its own:
`ops_router` answers `/healthz` (`200`, no body, never a dependency check),
`/readyz` (`200` or `503`, the `SystemHealth` as JSON) and `/metrics` (the
Prometheus text of the process-wide `metrics` recorder), and `serve_ops` runs
it on `0.0.0.0:9000` until a shutdown future resolves. `install_metrics`
installs that recorder, records `<service>_build_info{version}`, with `-`
written as `_`, and hands back its upkeep, which runs every 5 s; `run_probe`
re-checks an idle dependency on an interval, with the caller's timeout
(`PROBE_TIMEOUT` is 3 s), and sets its
health handle from the answer — not ready until the first check passes. It
logs a WARN once per distinct failure and an INFO on recovery, not every tick. Both
return a future that never ends and spawn nothing, so the caller owns them:
spawn them or make them `select!` arms, never `join!` them with tasks that end
at shutdown. On the shutdown signal, call `HealthRegistry::drain()`, which
turns readiness off for good and logs once at INFO, then sleep the drain
period before the listeners stop. Serve `/readyz` on the ops port only: its
body names the version and every critical component, which a public router
should not hand out.

The `auth` feature adds `JwtAuth`, which mints and verifies HS256 bearer
tokens for an operator surface. A token carries one scope, `read` or `write`,
and a `write` token satisfies a `read` gate. `axum` builds on `auth` and adds
the `Auth<Read>` / `Auth<Write>` extractor: add it as a handler argument and
the route is gated, a missing or invalid token comes back as a bare `401`, a
valid token without the scope as `403`, and a router with no secret
configured answers `503` rather than letting the surface open.

Taking this crate costs tokio and tracing, 18 crates in all. Span export
lives in `marinade-apm` instead of behind a feature here: its
`setup_apm_tracing` installs a panic hook of its own that flushes the span
batch and hands on, so a service that takes both crates flushes its spans
before this hook exits the process, whichever order the two were installed
in.

```toml
[dependencies]
marinade-service = { git = "ssh://git@github.com/marinade-finance/rust-common.git", rev = "<commit>", features = ["health", "axum"] }
```

```rust,no_run
use marinade_service::{install_panic_exit_hook, shutdown_signal};

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    install_panic_exit_hook();
    // Serve until SIGTERM or Ctrl+C.
    shutdown_signal().await;
    Ok(())
}
```
