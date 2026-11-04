//! Error paths only. Everything past `tokio_postgres::connect` needs a
//! server.

use std::io::Write;
use std::time::Duration;

use crate::connect::{
    CONNECT_TIMEOUT, KEEPALIVES_IDLE, TCP_USER_TIMEOUT, apply_timeout_defaults, connect_tls,
};

/// A self-signed certificate, so that `set_ca_file` succeeds and the failure
/// under test is the one the test is about.
fn write_ca_file() -> tempfile::NamedTempFile {
    let key = openssl::pkey::PKey::from_rsa(openssl::rsa::Rsa::generate(2048).unwrap()).unwrap();

    let mut name = openssl::x509::X509NameBuilder::new().unwrap();
    name.append_entry_by_text("CN", "marinade-db-test").unwrap();
    let name = name.build();

    let mut certificate = openssl::x509::X509::builder().unwrap();
    certificate.set_version(2).unwrap();
    certificate.set_subject_name(&name).unwrap();
    certificate.set_issuer_name(&name).unwrap();
    certificate.set_pubkey(&key).unwrap();
    certificate
        .set_not_before(&openssl::asn1::Asn1Time::days_from_now(0).unwrap())
        .unwrap();
    certificate
        .set_not_after(&openssl::asn1::Asn1Time::days_from_now(1).unwrap())
        .unwrap();
    certificate
        .sign(&key, openssl::hash::MessageDigest::sha256())
        .unwrap();

    let mut file = tempfile::NamedTempFile::new().unwrap();
    file.write_all(&certificate.build().to_pem().unwrap())
        .unwrap();
    file.flush().unwrap();
    file
}

#[tokio::test]
async fn a_missing_ca_file_fails_before_any_connection() {
    let result = connect_tls("postgres://user@127.0.0.1:1/db", "/nonexistent/ca.pem").await;

    assert!(result.is_err());
}

#[tokio::test]
async fn an_unreadable_ca_file_fails() {
    let mut not_a_certificate = tempfile::NamedTempFile::new().unwrap();
    not_a_certificate.write_all(b"this is not a PEM").unwrap();
    not_a_certificate.flush().unwrap();

    let result = connect_tls(
        "postgres://user@127.0.0.1:1/db",
        not_a_certificate.path().to_str().unwrap(),
    )
    .await;

    assert!(result.is_err());
}

#[tokio::test]
async fn an_unparseable_url_is_an_error() {
    let ca = write_ca_file();

    let result = connect_tls("not-a-postgres-url", ca.path().to_str().unwrap()).await;

    let Err(err) = result else {
        panic!("an unparseable url cannot connect");
    };
    assert!(err.to_string().contains("invalid"), "{err}");
}

/// This is the behaviour that justifies the crate over a bare
/// `tokio_postgres::connect`. An explicit `sslmode=disable` is refused before
/// any connection, rather than quietly downgrading to plaintext.
#[tokio::test]
async fn sslmode_disable_is_rejected() {
    let ca = write_ca_file();

    let Err(err) = connect_tls(
        "postgres://user@127.0.0.1:1/db?sslmode=disable",
        ca.path().to_str().unwrap(),
    )
    .await
    else {
        panic!("sslmode=disable must be rejected");
    };
    assert!(err.to_string().contains("sslmode=disable"), "{err}");
}

/// The connection failure comes back as an error rather than a hang or a
/// `Client` nobody can use. The caller never receives a half-built pair.
#[tokio::test]
async fn a_refused_connection_is_an_error() {
    let ca = write_ca_file();

    let result = connect_tls(
        "postgres://user@127.0.0.1:1/db",
        ca.path().to_str().unwrap(),
    )
    .await;

    assert!(result.is_err());
}

/// A store with nothing in it rejects every server, and the failure belongs at
/// the call rather than at the first query.
#[tokio::test]
async fn a_ca_file_with_no_certificate_is_rejected() {
    let empty = tempfile::NamedTempFile::new().expect("a temp file");

    let err = connect_tls(
        "postgres://user@127.0.0.1:1/db",
        empty.path().to_str().expect("a utf-8 path"),
    )
    .await
    .expect_err("an empty CA file is not a trust store");

    assert!(err.to_string().contains("no certificate in"), "{err}");
}

#[test]
fn timeout_defaults_apply_when_the_url_sets_none() {
    let mut config: tokio_postgres::Config = "postgres://user@host/db".parse().unwrap();

    apply_timeout_defaults(&mut config);

    assert_eq!(config.get_connect_timeout(), Some(&CONNECT_TIMEOUT));
    assert_eq!(config.get_tcp_user_timeout(), Some(&TCP_USER_TIMEOUT));
    assert_eq!(config.get_keepalives_idle(), KEEPALIVES_IDLE);
}

/// tokio-postgres reads all three in seconds, unlike libpq, which reads `tcp_user_timeout` in ms.
#[test]
fn timeouts_in_the_url_win() {
    let mut config: tokio_postgres::Config =
        "postgres://user@host/db?connect_timeout=5&tcp_user_timeout=7&keepalives_idle=33"
            .parse()
            .unwrap();

    apply_timeout_defaults(&mut config);

    assert_eq!(config.get_connect_timeout(), Some(&Duration::from_secs(5)));
    assert_eq!(config.get_tcp_user_timeout(), Some(&Duration::from_secs(7)));
    assert_eq!(config.get_keepalives_idle(), Duration::from_secs(33));
}

#[test]
fn keepalives_off_stays_off() {
    let mut config: tokio_postgres::Config =
        "postgres://user@host/db?keepalives=0".parse().unwrap();

    apply_timeout_defaults(&mut config);

    assert!(!config.get_keepalives());
}
