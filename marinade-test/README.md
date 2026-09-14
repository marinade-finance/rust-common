# marinade-test

Throwaway container fixtures for Marinade integration tests. `start_redis` starts
a Redis container and returns its URL, resolving the published host port even
under podman, where testcontainers-rs cannot. Take it as a dev-dependency only —
nothing here belongs in a shipped binary.

```toml
[dev-dependencies]
marinade-test = { git = "ssh://git@github.com/marinade-finance/rust-common.git", rev = "<commit>" }
tokio = { version = "1", features = ["macros", "rt-multi-thread"] }
```

```rust
#[tokio::test]
async fn it_talks_to_redis() {
    let (url, _container) = marinade_test::start_redis().await;
    // Bind `_container` for as long as the URL is needed; dropping it stops Redis.
}
```
