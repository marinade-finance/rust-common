use crate::redact::{RedactedError, redact};

#[test]
fn url_query_key() {
    assert_eq!(
        redact("failed: https://api.example.com/v1?api-key=sk_live_abc123 timeout"),
        "failed: <redacted-url> timeout"
    );
}

#[test]
fn basic_auth_url() {
    assert_eq!(
        redact("connect: postgres://dbuser:s3cr3t@db.internal:5432/rewards"),
        "connect: <redacted-url>"
    );
}

#[test]
fn bearer_token() {
    assert_eq!(
        redact("401, Authorization: Bearer eyJ.abc.def"),
        "401, Authorization: <redacted>"
    );
}

#[test]
fn dsn_password_kv() {
    assert_eq!(
        redact("db error: host=db.internal port=5432 password=s3cr3t dbname=rewards"),
        "db error: host=db.internal port=5432 password=<redacted> dbname=rewards"
    );
}

#[test]
fn json_secret() {
    assert_eq!(
        redact("body {\"apiKey\":\"sk_live_abc\",\"x\":1}"),
        "body {\"apiKey\":\"<redacted>\",\"x\":1}"
    );
}

#[test]
fn plain_untouched() {
    let s = "connection refused: timeout after 30s, retrying";
    assert_eq!(redact(s), s);
}

#[test]
fn idempotent() {
    let once =
        redact("https://x.com/y?token=abc Bearer zzz key=val, then Authorization: Basic Zm9v");
    assert_eq!(redact(&once), once);
}

/// The type exists so a response struct can change one field's type and stop
/// leaking. The wire form is the scrubbed text; the value itself is not.
#[test]
fn redacted_error_scrubs_on_serialize_only() {
    let error = RedactedError::from("rpc https://rpc.example.com/v1/sk_live_abc failed");

    assert_eq!(
        serde_json::to_string(&error).unwrap(),
        "\"rpc <redacted-url> failed\""
    );
    assert_eq!(error.0, "rpc https://rpc.example.com/v1/sk_live_abc failed");
}
