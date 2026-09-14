use tokio::io::{AsyncReadExt, AsyncWriteExt};

use crate::containers::{parse_published_port, start_redis};

#[test]
fn it_reads_an_ipv4_binding() {
    assert_eq!(parse_published_port("0.0.0.0:32768\n"), Ok(32768));
}

/// The IPv6 shape, which is why the port is taken from the *last* colon and not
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

/// Both failure shapes name themselves, because they land in a panic message
/// that is the only evidence anyone gets when the fallback fails.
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

/// Needs a container engine, so it is not part of the default run:
/// `cargo test -p marinade-test -- --ignored`.
///
/// It PINGs rather than only reading the URL apart. The whole point of the
/// podman port fallback is that the published port is the reachable one, and a
/// test that asserts the shape of the string passes just as well when the
/// address points at nothing.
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
