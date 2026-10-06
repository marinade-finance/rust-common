# marinade-test

Throwaway container fixtures for Marinade integration tests. The crate exports
one function, `start_redis`, which starts a Redis container and hands back its
URL together with the `ContainerAsync` handle that's keeping it alive. Hold
that handle for as long as you need the URL — drop it and Redis stops, and the
URL you're still holding points at nothing. `start_redis` panics instead of
returning a `Result`: a container that won't start means the test environment
is broken, not something a test should recover from. Take the crate as a
dev-dependency only — nothing here belongs in a shipped binary.

The reason it exists is a testcontainers-rs bug on podman. `get_host_port_ipv4`
only counts a binding as IPv4 when its `HostIp` parses as one, and podman 4.x
and 5.x return an empty `HostIp` on both the CNI and netavark backends
(testcontainers-rs #750, podman #24654) — so it answers `PortNotExposed` for a
port that is published and reachable. When that happens, `start_redis` falls
back to reading the binding straight from the engine's CLI: `docker port`
first, which also covers podman's docker-compat alias, then `podman port` for
hosts without it.

`COMMON.md` at the repo root has the scope call behind the one function — a
Postgres fixture was in the original design and got cut for want of a second
caller.

```toml
[dev-dependencies]
marinade-test = { git = "ssh://git@github.com/marinade-finance/rust-common.git", rev = "<commit>" }
tokio = { version = "1", features = ["macros", "rt-multi-thread"] }
```

```rust,no_run
async fn it_talks_to_redis() {
    let (url, container) = marinade_test::start_redis().await;
    // Hold `container` for as long as you need `url`; drop it and Redis stops.
    let _ = url;
    drop(container);
}
```

The test that actually connects and PINGs the container needs a running
engine, so it's `#[ignore]`d out of the default run: `cargo test -p
marinade-test -- --ignored` is what runs it.
