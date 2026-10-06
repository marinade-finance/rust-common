//! Scrubs secrets out of free text before it is served or logged.
//!
//! Whatever lands in an `error` field is whatever some library chose to render.
//! A `reqwest` error carries its URL, a Postgres error its DSN, an HTTP client
//! its `Authorization` header, and a paid RPC provider keeps its API key inside
//! that URL. [`redact`] replaces every URL, `key=value` secret, JSON secret
//! field, `Authorization:` header and bearer token with a marker.
//! [`RedactedError`] is a `String` that does the same when it serializes, so a
//! response type stops leaking once you change one field's type.
//!
//! It replaces a URL whole rather than stripping its query, because the key
//! sits in the path (`/v1/<key>`) as often as in the query, and the host says
//! little once the secret is gone. Redacting its own output changes nothing.

use std::sync::LazyLock;

use regex::Regex;
use serde::Serialize;
use serde::Serializer;

static URL_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?i)\b[a-z][a-z0-9+.-]*://[^\s"'<>()\[\]]+"#).expect("valid regex")
});
static KV_SECRET_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r#"(?i)\b(api[-_]?key|access[-_]?token|token|secret|password|passwd|pwd|key)=[^&\s"'<>()\[\]]+"#,
    )
    .expect("valid regex")
});
static JSON_SECRET_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r#"(?i)("(?:api[-_]?key|access[-_]?token|token|secret|password|passwd|pwd|key)"\s*:\s*)"[^"]*""#,
    )
    .expect("valid regex")
});
static AUTH_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)\bauthorization:.*").expect("valid regex"));
static BEARER_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)\bbearer\s+\S+").expect("valid regex"));

/// Replace every URL, `key=value` secret, JSON secret field, `Authorization:`
/// header and bearer token in `input` with a `<redacted…>` marker.
pub fn redact(input: &str) -> String {
    let s = URL_RE.replace_all(input, "<redacted-url>");
    let s = KV_SECRET_RE.replace_all(&s, "$1=<redacted>");
    let s = JSON_SECRET_RE.replace_all(&s, "$1\"<redacted>\"");
    let s = AUTH_RE.replace_all(&s, "Authorization: <redacted>");
    let s = BEARER_RE.replace_all(&s, "Bearer <redacted>");
    s.into_owned()
}

/// A `String` that serializes through [`redact`].
///
/// It only scrubs the serialized form. `Debug` and the inner `String` are still
/// the raw text, so a consumer that logs the value logs the secret.
#[derive(Debug, Clone)]
pub struct RedactedError(pub String);

impl<S: Into<String>> From<S> for RedactedError {
    fn from(s: S) -> Self {
        RedactedError(s.into())
    }
}

impl Serialize for RedactedError {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&redact(&self.0))
    }
}
