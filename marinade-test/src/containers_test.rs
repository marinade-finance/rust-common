use tokio::io::{AsyncReadExt, AsyncWriteExt};

use super::{parse_published_port, start_redis};

#[test]
fn it_reads_an_ipv4_binding() {
    assert_eq!(parse_published_port("0.0.0.0:32768\n"), Ok(32768));
}

/// The IPv6 shape, which is why the port comes from the last colon rather than
/// the first.
#[test]
fn it_reads_an_ipv6_binding() {
    assert_eq!(parse_published_port("[::]:32768\n"), Ok(32768));
}

/// Podman prints one line per binding; the first is the one that was asked for.
#[test]
fn it_reads_the_first_of_several_bindings() {
    assert_eq!(
        parse_published_port("0.0.0.0:32768\n[::]:32769\n"),
        Ok(32768)
    );
}

#[test]
fn it_tolerates_a_carriage_return() {
    assert_eq!(parse_published_port("0.0.0.0:32768\r\n"), Ok(32768));
}

/// Both failure shapes name themselves, because they end up in a panic message
/// that is all the evidence anyone gets when the fallback fails.
#[test]
fn an_empty_answer_is_reported_as_such() {
    assert_eq!(parse_published_port(""), Err("empty stdout".to_string()));
}

#[test]
fn an_unparseable_answer_quotes_the_line() {
    let err = parse_published_port("no bindings\n").unwrap_err();

    assert!(err.contains("could not parse port from"), "{err}");
    assert!(err.contains("no bindings"), "{err}");
}

#[test]
fn a_port_out_of_range_is_not_accepted() {
    assert!(parse_published_port("0.0.0.0:70000\n").is_err());
}

/// This needs a container engine, so it stays out of the default run. Run it
/// with `cargo test -p marinade-test -- --ignored`.
///
/// It sends a PING rather than just picking the URL apart, because a test that
/// only checks the string's shape would pass even if the published port pointed
/// at nothing. Sending a PING proves the port is reachable, which is what the
/// podman fallback is for.
#[tokio::test]
#[ignore = "requires a running docker or podman"]
async fn it_starts_a_reachable_redis() {
    let (url, container) = start_redis().await;

    assert!(url.starts_with("redis://"), "{url}");
    let address = url.strip_prefix("redis://").expect("a redis:// url");
    let mut server = tokio::net::TcpStream::connect(address)
        .await
        .unwrap_or_else(|e| panic!("connect to {address}: {e}"));
    server.write_all(b"PING\r\n").await.expect("send PING");
    let mut answer = [0u8; 7];
    server
        .read_exact(&mut answer)
        .await
        .expect("read the reply");

    assert_eq!(&answer, b"+PONG\r\n");

    drop(container);
}

/// The fixture is only worth having if the TLS really pins its CA: a query passes with it, and
/// a second, unrelated self-signed cert is refused at the handshake.
#[cfg(feature = "postgres")]
#[tokio::test]
#[ignore = "requires a running docker or podman"]
async fn it_starts_a_postgres_reachable_only_over_its_own_tls() {
    use std::io::Write;

    let (url, ca, _postgres) = super::start_postgres_tls().await;

    let (driver, client) = marinade_db::connect_tls(&url, ca.path().to_str().unwrap())
        .await
        .unwrap();
    client.simple_query("SELECT 1").await.unwrap();
    drop(client);
    driver.await.unwrap().unwrap();

    let Err(plaintext) =
        tokio_postgres::connect(&format!("{url}?sslmode=disable"), tokio_postgres::NoTls).await
    else {
        panic!("the fixture must refuse a plaintext connection");
    };
    let refusal = plaintext
        .as_db_error()
        .map(|db| db.message())
        .unwrap_or_default();
    assert!(refusal.contains("no pg_hba.conf entry"), "{plaintext:?}");

    let mut other = tempfile::NamedTempFile::new().unwrap();
    other
        .write_all(&super::self_signed_localhost_cert().0)
        .unwrap();
    other.flush().unwrap();
    let Err(err) = marinade_db::connect_tls(&url, other.path().to_str().unwrap()).await else {
        panic!("a CA that did not sign the server cert must be refused");
    };
    assert!(
        format!("{err:#}").contains("certificate verify failed"),
        "{err:#}"
    );
}
