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

There is no reconnect. Treat the driver task finishing as fatal and exit, so
Kubernetes restarts the pod, or connect per use the way a readiness ping can. A
`Client` kept after its connection died answers every query with an error, and
`/readyz` stays `503` while `/healthz` stays `200`, so nothing restarts it.

Where the URL sets none, `connect_tls` sets `connect_timeout` 10 s,
`tcp_user_timeout` 30 s and `keepalives_idle` 60 s, so a blackholed host or a
half-open socket fails in seconds rather than in minutes. URL parameters win,
except `0`: tokio-postgres reads `connect_timeout=0`, `tcp_user_timeout=0` and
`keepalives_idle=0` as unset, so they cannot turn the defaults off, and a
`keepalives_idle` of exactly 7200, the driver's own default, also becomes 60 s.
`keepalives=0` still turns keepalives off. The connect timeout needs a Tokio
runtime with the time driver enabled.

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
    fn mark_healthy(&self) {}
    fn mark_unhealthy(&self) {}
}

async fn connect_and_watch(postgres: HealthHandle) -> Result<tokio_postgres::Client> {
    let (driver, client) =
        connect_tls("postgres://user@host/db", "/etc/ssl/ca.pem").await?;
    postgres.mark_healthy();
    tokio::spawn(async move {
        // A clean close, a driver error, a panicked task — every way this await
        // ends is the connection ending, and readiness has to hear about all
        // three. The real handle logs the component name itself.
        let _ended = driver.await;
        postgres.mark_unhealthy();
    });
    // Dropping the client ends the connection, so the service keeps it.
    Ok(client)
}
```

Watching the handle only catches a connection that has dropped. A database
that's up but unusable — hung, read-only, out of connections — still looks
fine to a check that only listens for the driver to exit. Run a cheap query
against the `Client` on an interval too, and feed that result into the same
readiness endpoint or metric rather than trusting the driver handle alone.
