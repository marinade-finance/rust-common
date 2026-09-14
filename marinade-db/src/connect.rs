use openssl::ssl::{SslConnector, SslMethod};
use postgres_openssl::MakeTlsConnector;
use tokio::task::JoinHandle;
use tokio_postgres::Client;
use tokio_postgres::config::SslMode;

/// TLS bootstrap, connect, and the driver task, as one call. The `Connection` is
/// already spawned when this returns.
///
/// # TLS is enforced, not merely offered
///
/// `tokio_postgres` defaults to `sslmode=prefer`, which silently falls back to a
/// plaintext session when the server offers no TLS — the CA would then be
/// decoration and the "tls" in the name untrue. This upgrades `prefer` to
/// `require`, and rejects a URL that explicitly asks for `sslmode=disable`, so a
/// returned `Client` is always on an encrypted connection.
///
/// # The CA file is the whole trust store
///
/// `ca_path` **replaces** the host's default roots rather than adding to them,
/// so a server certificate signed by a public CA is rejected unless that CA is
/// in the file. Passing a CA file otherwise buys nothing: it would leave every
/// public root trusted, and a certificate for the same hostname from any of
/// them would validate.
///
/// # Why the handle comes back, and comes back first
///
/// `tokio_postgres::connect` hands back a `(Client, Connection)` pair where
/// nothing works until something polls the `Connection`, so it has to be spawned.
/// The exit policy for a dropped connection belongs to the binary, not to this
/// library: a process whose connection has died holds a `Client` whose every
/// later query fails, and only the caller can decide whether that is `exit(1)`,
/// `exit(2)`, or a reconnect. A `-> Client` would bury that decision, and a
/// library cannot call `process::exit` on a binary's behalf — so the policy stays
/// with the caller and the driver handle is how the caller reaches it:
///
/// ```no_run
/// use marinade_db::connect_tls;
///
/// async fn exit_when_the_connection_drops(
///     driver: tokio::task::JoinHandle<Result<(), tokio_postgres::Error>>,
/// ) {
///     // Both layers. The outer one is the task panicking or being aborted,
///     // and a driver that panicked leaves a `Client` whose every query fails
///     // — a hang rather than a crash, which is the state worth exiting on.
///     match driver.await {
///         Ok(Ok(())) => eprintln!("PSQL connection closed"),
///         Ok(Err(err)) => eprintln!("PSQL connection terminated: {err}"),
///         Err(err) => eprintln!("PSQL driver task did not finish: {err}"),
///     }
///     std::process::exit(1);
/// }
///
/// # #[tokio::main]
/// # async fn main() -> anyhow::Result<()> {
/// let (driver, client) = connect_tls("postgres://user@host/db", "/etc/ssl/ca.pem").await?;
/// tokio::spawn(exit_when_the_connection_drops(driver));
/// # let _client = client;
/// # Ok(())
/// # }
/// ```
///
/// A caller with no opinion writes `let (_driver, client) = …`.
///
/// # Path and error types
///
/// `ca_path` is `&str`: a caller holds an owned `String` and passes a reference.
/// The error type is `anyhow` rather than `tokio_postgres::Error` because this
/// call can also fail while parsing the URL and inside `openssl`.
/// The certificates in `ca_path`, as the only ones that can vouch for the
/// server.
fn pinned_store(ca_path: &str) -> anyhow::Result<openssl::x509::store::X509Store> {
    let pem = std::fs::read(ca_path)?;
    let certificates = openssl::x509::X509::stack_from_pem(&pem)?;
    anyhow::ensure!(
        !certificates.is_empty(),
        "no certificate in {ca_path}: a store with nothing in it rejects every server"
    );

    let mut store = openssl::x509::store::X509StoreBuilder::new()?;
    for certificate in certificates {
        store.add_cert(certificate)?;
    }

    Ok(store.build())
}

pub async fn connect_tls(
    url: &str,
    ca_path: &str,
) -> anyhow::Result<(JoinHandle<Result<(), tokio_postgres::Error>>, Client)> {
    let mut builder = SslConnector::builder(SslMethod::tls())?;
    // A store holding this file and nothing else. `set_ca_file` would *add* to
    // the default verify paths that `SslConnector::builder` has already
    // installed, so the server would be accepted on the strength of any public
    // CA as well — which is not what passing a CA file means.
    builder.set_verify_cert_store(pinned_store(ca_path)?)?;
    let connector = MakeTlsConnector::new(builder.build());

    let mut config: tokio_postgres::Config = url.parse()?;
    if config.get_ssl_mode() == SslMode::Disable {
        anyhow::bail!("connect_tls was given sslmode=disable, which forbids the TLS it enforces");
    }
    config.ssl_mode(SslMode::Require);

    let (client, connection) = config.connect(connector).await?;
    let driver = tokio::spawn(connection);

    Ok((driver, client))
}
