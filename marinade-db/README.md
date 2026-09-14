# marinade-db

The Postgres seam for Marinade services. `connect_tls` bootstraps OpenSSL TLS,
connects, spawns the driver task, and hands back the driver `JoinHandle`
alongside the `Client`. TLS is enforced (`sslmode=require`), so the connection is
never silently plaintext; a URL that sets `sslmode=disable` is rejected. The CA
file replaces the host's roots rather than adding to them, so only a server it
vouches for is accepted.

```toml
[dependencies]
marinade-db = { git = "ssh://git@github.com/marinade-finance/rust-common.git", rev = "<commit>" }
```

```rust,no_run
use marinade_db::connect_tls;

async fn connect() -> anyhow::Result<()> {
    let (driver, client) =
        connect_tls("postgres://user@host/db", "/etc/ssl/ca.pem").await?;
    // Retain or await `driver` and decide the process's exit policy when the
    // connection drops.
    let _ = (driver, client);
    Ok(())
}
```
