# marinade-apm

APM is application performance monitoring: spans shipped to a vendor that
reassembles them into traces.

Telemetry for a Marinade service: a `tracing-subscriber` registry that writes
logs to stderr, spans exported over OTLP, a `TracingGuard` that flushes the
batch when it drops, and a panic hook that flushes it on the crash path, where
destructors never run. `setup_apm_tracing` takes every value by name. It trims
the whitespace around the token, and an empty token turns span export off. It
refuses a live token over a non-`https` endpoint instead of putting it on the
wire in cleartext, and a token that cannot be an HTTP header value instead of
shipping spans with no `Authorization`. `log_directives` adds per-target
overrides on top of `log_level`, comma-separated as in `hyper=warn,my_service=debug`,
and refuses one that does not parse. `log_format` writes each event as a plain
line or as one JSON object, the `plain` and `json` of rust-template's
`LOG_OUTPUT`.

This is a crate of its own rather than a feature on `marinade-service`, because
cargo unifies features across a dependency graph: a feature one crate switches
on is one no other consumer in that build can switch off. The opentelemetry,
OTLP, reqwest and rustls trees come to 123 crates, where `marinade-service` on
its own is 18, and nobody builds a crate they do not depend on. A service that
wants the process lifecycle too takes `marinade-service` alongside this one.

It exports spans and nothing else. No meter provider, no `/metrics`: those
are `marinade-service`'s `ops` feature.

```toml
[dependencies]
marinade-apm = { git = "ssh://git@github.com/marinade-finance/rust-common.git", rev = "<commit>" }
```

```rust,no_run
use marinade_apm::{ApmConfig, LogFormat, setup_apm_tracing};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    // Hold the guard for the life of the process; dropping it flushes.
    let _guard = setup_apm_tracing(ApmConfig {
        service_name: "my-service",
        log_level: "info",
        log_directives: "hyper=warn",
        log_format: LogFormat::Json,
        apm_url: "https://apm.example.com/v1/traces",
        apm_token: "an-apm-token",
    })?;
    Ok(())
}
```
