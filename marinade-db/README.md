# marinade-db

The Postgres seam for Marinade services. `connect_tls` bootstraps OpenSSL,
connects over TLS, spawns the driver task, and hands back the driver's
`JoinHandle` alongside the `Client`. The `Connection` is already spawned and
running by the time the call returns.

`tokio_postgres` defaults to `sslmode=prefer`, which drops to plaintext the
moment a server doesn't offer TLS. `connect_tls` upgrades that to `require` and
rejects a URL that asks for `sslmode=disable`, so the `Client` it returns is
always on an encrypted connection. The CA file you pass in replaces the host's
default trust roots instead of adding to them, so it accepts only a server
whose certificate chains to that CA — a certificate signed by any public root
stops working on its own.

`tokio_postgres::connect` returns a `Client` and a `Connection` where nothing on
the wire moves until something polls the `Connection`, so `connect_tls` spawns
it before you ever see it and hands back the `JoinHandle`. What happens when
that connection dies isn't this crate's call to make — `exit(1)`, `exit(2)`,
reconnect — so it hands you the task rather than swallowing it. A caller with
no opinion writes `let (_driver, client) = …` and moves on.

```toml
[dependencies]
marinade-db = { git = "ssh://git@github.com/marinade-finance/rust-common.git", rev = "<commit>" }
```

```rust,no_run
use anyhow::Result;
use marinade_db::connect_tls;

async fn connect() -> Result<()> {
    let (driver, client) =
        connect_tls("postgres://user@host/db", "/etc/ssl/ca.pem").await?;
    // Retain or await `driver` and decide the process's exit policy when the
    // connection drops.
    let _ = (driver, client);
    Ok(())
}
```

The driver task is the only thing that knows when the connection has gone, so
whatever drives your readiness check needs to hear from it — a service that
never awaits the handle reports ready over a dead database. `HealthHandle`
below stands in for the real one `marinade-service`'s `health` feature hands
out; this crate takes no dependency on it, so wiring the two together is one
line in the consumer:

```rust,no_run
use anyhow::Result;
use marinade_db::connect_tls;

struct HealthHandle;
impl HealthHandle {
    fn mark_unhealthy(&self) {}
}

async fn connect_and_watch(postgres: HealthHandle) -> Result<()> {
    let (driver, client) =
        connect_tls("postgres://user@host/db", "/etc/ssl/ca.pem").await?;
    tokio::spawn(async move {
        // A clean close, a driver error, a panicked task — every way this await
        // ends is the connection ending, and readiness has to hear about all
        // three. The real handle logs the component name itself.
        let _ended = driver.await;
        postgres.mark_unhealthy();
    });
    let _ = client;
    Ok(())
}
```

Watching the handle only catches a connection that has dropped. A database
that's up but unusable — hung, read-only, out of connections — still looks
fine to a check that only listens for the driver to exit. Run a cheap query
against the `Client` on an interval too, and feed that result into the same
readiness endpoint or metric rather than trusting the driver handle alone.
