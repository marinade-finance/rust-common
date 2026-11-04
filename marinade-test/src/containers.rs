use std::time::Duration;

use testcontainers::runners::AsyncRunner;
use testcontainers::{ContainerAsync, Image, ImageExt};
use testcontainers_modules::redis::{REDIS_PORT, Redis};

/// The Redis image tag, pinned so a `testcontainers-modules` bump cannot change
/// the server version under the tests.
const REDIS_TAG: &str = "7.4.1";

/// Pinned for the same reason; the module's own default is the end-of-life `11-alpine`.
#[cfg(feature = "postgres")]
const POSTGRES_TAG: &str = "17-alpine";

/// How long one `docker port` or `podman port` call gets. `Command::output`
/// waits forever by default, so a wedged container engine would hang the
/// integration test rather than fail it. Killing on timeout is best effort:
/// tokio signals the child, and reaping is the OS's business.
const CLI_TIMEOUT: Duration = Duration::from_secs(10);

/// Bind the container for as long as you need the URL. Dropping the
/// `ContainerAsync` stops it, so `let _ = start_redis().await;` gives you back
/// a URL that already points at nothing.
///
/// This panics instead of returning a `Result`, because a container that will
/// not start means a broken test environment rather than something a test
/// recovers from. It hands back a tuple rather than a fixture struct so the
/// caller holds the handle itself and decides how long to keep it.
pub async fn start_redis() -> (String, ContainerAsync<Redis>) {
    let container = Redis::default()
        .with_tag(REDIS_TAG)
        .start()
        .await
        .expect("Failed to start Redis container");
    let host = container.get_host().await.expect("Failed to get host");
    let port = host_port(&container, REDIS_PORT).await;
    let url = format!("redis://{host}:{port}");
    (url, container)
}

/// This fallback is why the crate exists. testcontainers-rs 0.27 only counts a
/// binding as IPv4 when `HostIp` parses as an IPv4 address, and podman 4.x and
/// 5.x return an empty `HostIp` on both the CNI and netavark backends
/// (testcontainers-rs #750, podman #24654). So `get_host_port_ipv4` answers
/// `PortNotExposed` for a port that is published and reachable.
///
/// When that happens, ask the engine over its CLI instead. `docker` goes first,
/// which covers Docker and podman's docker-compat alias, then `podman` for
/// hosts that do not have the alias.
async fn host_port<I: Image>(container: &ContainerAsync<I>, container_port: u16) -> u16 {
    if let Ok(port) = container.get_host_port_ipv4(container_port).await {
        return port;
    }
    let port_arg = format!("{container_port}/tcp");
    let mut errors: Vec<String> = Vec::new();
    for cli in ["docker", "podman"] {
        let call = tokio::process::Command::new(cli)
            .args(["port", container.id(), &port_arg])
            .kill_on_drop(true)
            .output();
        match tokio::time::timeout(CLI_TIMEOUT, call).await {
            Ok(Ok(output)) if output.status.success() => {
                match parse_published_port(&String::from_utf8_lossy(&output.stdout)) {
                    Ok(port) => return port,
                    Err(why) => errors.push(format!("{cli}: {why}")),
                }
            }
            Ok(Ok(output)) => {
                let stderr = String::from_utf8_lossy(&output.stderr);
                errors.push(format!(
                    "{cli}: exit={:?}: {}",
                    output.status.code(),
                    stderr.trim()
                ));
            }
            Ok(Err(e)) => errors.push(format!("{cli}: spawn failed: {e}")),
            Err(_) => errors.push(format!("{cli}: no answer in {CLI_TIMEOUT:?}")),
        }
    }
    panic!(
        "Failed to resolve host port {container_port} via CLI fallback: {}",
        errors.join("; ")
    );
}

/// Hold all three for the test: the container stops on drop, and the cert file is the CA to pin.
///
/// The cert is self-signed for `127.0.0.1` and `localhost`, so it fails where `get_host` is neither.
#[cfg(feature = "postgres")]
pub async fn start_postgres_tls() -> (
    String,
    tempfile::NamedTempFile,
    ContainerAsync<testcontainers_modules::postgres::Postgres>,
) {
    use std::io::Write;

    let (cert_pem, key_pem) = self_signed_localhost_cert();
    let mut ca = tempfile::NamedTempFile::new().expect("Failed to create the CA file");
    ca.write_all(&cert_pem)
        .expect("Failed to write the CA file");
    ca.flush().expect("Failed to write the CA file");

    // Postgres refuses a key not owned by its user with mode 0600, and a copy lands root-owned.
    let container = testcontainers_modules::postgres::Postgres::default()
        .with_tag(POSTGRES_TAG)
        .with_cmd([
            "sh",
            "-c",
            "install -o postgres -m 600 /tls/cert.pem /tls/key.pem /tls/pg_hba.conf \
             /var/lib/postgresql/ \
             && exec docker-entrypoint.sh postgres -c ssl=on \
             -c ssl_cert_file=/var/lib/postgresql/cert.pem \
             -c ssl_key_file=/var/lib/postgresql/key.pem \
             -c hba_file=/var/lib/postgresql/pg_hba.conf",
        ])
        .with_copy_to("/tls/cert.pem", cert_pem)
        .with_copy_to("/tls/key.pem", key_pem)
        .with_copy_to(
            "/tls/pg_hba.conf",
            b"local all all trust\nhostssl all all all md5\n".to_vec(),
        )
        .start()
        .await
        .expect("Failed to start Postgres container");
    let host = container.get_host().await.expect("Failed to get host");
    let port = host_port(&container, POSTGRES_PORT).await;
    let url = format!("postgres://postgres:postgres@{host}:{port}/postgres");
    (url, ca, container)
}

#[cfg(feature = "postgres")]
const POSTGRES_PORT: u16 = 5432;

/// A one-day EC certificate and its key, both PEM.
#[cfg(feature = "postgres")]
fn self_signed_localhost_cert() -> (Vec<u8>, Vec<u8>) {
    use openssl::asn1::Asn1Time;
    use openssl::bn::BigNum;
    use openssl::ec::{EcGroup, EcKey};
    use openssl::hash::MessageDigest;
    use openssl::nid::Nid;
    use openssl::pkey::PKey;
    use openssl::x509::extension::{BasicConstraints, SubjectAlternativeName};
    use openssl::x509::{X509, X509NameBuilder};

    let group = EcGroup::from_curve_name(Nid::X9_62_PRIME256V1).expect("P-256");
    let key = PKey::from_ec_key(EcKey::generate(&group).expect("an EC key")).expect("a key");

    let mut name = X509NameBuilder::new().expect("a name builder");
    name.append_entry_by_text("CN", "127.0.0.1").expect("a CN");
    let name = name.build();

    let mut cert = X509::builder().expect("a cert builder");
    cert.set_version(2).expect("v3");
    let serial = BigNum::from_u32(1)
        .and_then(|n| n.to_asn1_integer())
        .expect("a serial");
    cert.set_serial_number(&serial).expect("the serial");
    cert.set_subject_name(&name).expect("a subject");
    cert.set_issuer_name(&name).expect("an issuer");
    cert.set_pubkey(&key).expect("a public key");
    cert.set_not_before(&Asn1Time::days_from_now(0).expect("now"))
        .expect("not before");
    cert.set_not_after(&Asn1Time::days_from_now(1).expect("tomorrow"))
        .expect("not after");
    let san = SubjectAlternativeName::new()
        .ip("127.0.0.1")
        .dns("localhost")
        .build(&cert.x509v3_context(None, None))
        .expect("a SAN");
    cert.append_extension(san).expect("the SAN");
    cert.append_extension(BasicConstraints::new().build().expect("CA:FALSE"))
        .expect("basic constraints");
    cert.sign(&key, MessageDigest::sha256())
        .expect("a signature");

    (
        cert.build().to_pem().expect("a cert PEM"),
        key.private_key_to_pem_pkcs8().expect("a key PEM"),
    )
}

/// `docker port` and `podman port` answer with one `<host>:<port>` binding per
/// line, and the host half can be `0.0.0.0`, `[::]` or a literal address. The
/// port is therefore whatever follows the last colon of the first line.
fn parse_published_port(stdout: &str) -> Result<u16, String> {
    let Some(line) = stdout.lines().next() else {
        return Err("empty stdout".to_string());
    };
    line.rsplit(':')
        .next()
        .and_then(|p| p.trim().parse::<u16>().ok())
        .ok_or_else(|| format!("could not parse port from: {line:?}"))
}

#[cfg(test)]
#[path = "containers_test.rs"]
mod containers_test;
