# marinade-service

Process lifecycle for a Marinade service: tracing/APM setup with a flush guard
(`setup_apm_tracing`), a panic hook that ends the process and flushes telemetry
first (`install_panic_exit_hook`), a `SIGTERM`/Ctrl+C future (`shutdown_signal`),
the `try_join_spawned!` macro that joins spawned tasks and unrolls both of the
error layers `tokio::spawn` imposes — it joins, it does not supervise: a failing
branch does not cancel its siblings — and three features: `health`, a
component health registry; `auth`, HS256 bearer tokens for an operator surface
(`JwtAuth` mints and verifies; a token carries `read` or `write`, and `write`
satisfies a `read` gate); and `axum`, the `Auth<Read>` / `Auth<Write>`
extractor that gates a handler on one of them — `401` and `403` are bare
statuses, and a state with no secret configured answers `503`.

```toml
[dependencies]
marinade-service = { git = "ssh://git@github.com/marinade-finance/rust-common.git", rev = "<commit>", features = ["health", "axum"] }
```

```rust,no_run
use marinade_service::{install_panic_exit_hook, setup_apm_tracing};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    // Hold the guard for the life of the process; dropping it flushes.
    let _guard = setup_apm_tracing(
        "my-service",
        "info",
        "https://apm.example.com/v1/traces",
        "an-apm-token",
    )?;
    install_panic_exit_hook();
    Ok(())
}
```
