//! Retrying an RPC call: the backoff curve, and which failures are worth another
//! try.
//!
//! The loop itself is not here — it is per-service policy (one service rotates a
//! pool, another always hits a single client, and each flips its own health
//! handle). The config, the curve and the classifier are not.

use std::time::Duration;

use serde::{Deserialize, Serialize};
use solana_rpc_client_api::client_error;
use solana_rpc_client_api::request::RpcError;
use tokio_retry::strategy::ExponentialBackoff;

#[derive(Debug, Deserialize, Serialize, Clone)]
// A partial table reaches `Default` rather than erroring, which is what a
// config file that sets only `base` expects.
#[serde(default)]
pub struct SolanaRetryConfig {
    /// Base for the exponential backoff, in milliseconds. The first delay is
    /// `2 * base` and doubles each attempt (the curve is `2^attempt * base`),
    /// capped at 10s.
    ///
    /// Non-zero: `strategy` multiplies the whole curve by it, so zero is a
    /// retry loop with no backoff at all, which hammers a node that is already
    /// behind. Both ways in reject it — this constructor and serde.
    #[serde(deserialize_with = "deserialize_backoff_base")]
    base: u64,
    /// The maximum number of retries: the strategy yields this many delays, and
    /// the caller's initial call is not counted.
    ///
    /// `max_attempts` is accepted as an alias: the donor struct in
    /// `unstake-auction-service` and `unstake-taker-client` spells it that way,
    /// and their deployed `config/default.toml` still does.
    #[serde(alias = "max_attempts")]
    max_retries: usize,
}

/// One message for both entry points, so a config file and a test read the same
/// rejection.
const ZERO_BASE: &str = "retry base must be non-zero: it scales the whole \
                         backoff curve, so zero retries with no delay at all";

/// Rejects a zero `base` where it arrives from a config file, which is the path
/// that carries a value nobody in this process chose.
fn deserialize_backoff_base<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<u64, D::Error> {
    let base = u64::deserialize(deserializer)?;
    if base == 0 {
        return Err(serde::de::Error::custom(ZERO_BASE));
    }
    Ok(base)
}

impl Default for SolanaRetryConfig {
    fn default() -> Self {
        Self {
            base: 500,
            max_retries: 3,
        }
    }
}

impl SolanaRetryConfig {
    /// Production reaches this type through [`Default`] or through serde from a
    /// config file; this constructor is for tests that want a specific curve.
    ///
    /// # Panics
    ///
    /// When `base` is zero — see the field.
    pub fn new(base: u64, max_retries: usize) -> Self {
        assert!(base > 0, "{ZERO_BASE}");
        Self { base, max_retries }
    }

    /// `impl Iterator` rather than `Take<ExponentialBackoff>`: tokio-retry has
    /// not shipped since 2021, and its inverted base/factor is the bug the body
    /// works around — naming its type here would make swapping it a breaking
    /// change for every consumer.
    pub fn strategy(&self) -> impl Iterator<Item = Duration> {
        // tokio-retry yields base^n * factor, not base * factor^n, so base and
        // factor are swapped here to make the curve 2^n * base:
        // https://github.com/srijs/rust-tokio-retry/issues/22
        ExponentialBackoff::from_millis(2)
            .factor(self.base)
            .max_delay(Duration::from_secs(10))
            .take(self.max_retries)
    }
}

/// JSON-RPC error codes that mean the node is behind or the data is not yet
/// available, so a later attempt (or a different node) can succeed.
///
/// Solana's own server error codes are negative. The positive `429`/`>=500` case
/// in [`should_retry`] is an HTTP status some RPC providers copy into the
/// JSON-RPC `code` field, not something the stock validator emits — on the stock
/// client an HTTP 429/5xx arrives as [`client_error::ErrorKind::Reqwest`].
const TRANSIENT_RPC_CODES: [i64; 4] = [
    -32004, // block not available for the requested slot
    -32005, // node is unhealthy / behind by N slots
    -32014, // block status not yet available
    -32016, // minimum context slot not yet reached
];

/// Which HTTP statuses are worth another attempt: a request timeout, a rate
/// limit, and anything the server blames on itself. A 4xx other than 408 and
/// 429 is the server rejecting the request, and retrying it changes nothing.
pub(crate) fn retry_for_http_status(status: u16) -> bool {
    status == 408 || status == 429 || (500..600).contains(&status)
}

/// Whether an RPC failure is worth another attempt.
///
/// Retriable: a transport failure that never got an answer (`Io`, and a
/// `Reqwest` error with no status), an HTTP status that says "later" — 408, 429,
/// any 5xx — and a JSON-RPC response whose code says the node is behind or the
/// data is not yet available: `429`/`>=500` from a provider that maps HTTP
/// status onto the code, or one of `TRANSIENT_RPC_CODES`. Everything the server
/// rejected on its merits — a bad request, an expired key, a signing or
/// transaction error, a malformed response — is not.
///
/// It takes the whole [`client_error::Error`] rather than its `kind` because a
/// caller matches on the kind at exactly this boundary. It emits a `warn!` on a
/// retriable failure, so the retry is not silent.
pub fn should_retry(err: &client_error::Error) -> bool {
    let should_retry = match err.kind() {
        client_error::ErrorKind::Io(_) => true,
        client_error::ErrorKind::Reqwest(e) => match e.status() {
            // `HttpSender` turns every non-2xx answer into this variant, so the
            // status is the whole classification. Without it a rotated API key
            // reads as a transient failure and the caller retries a 401 until
            // its backoff runs out.
            Some(status) => retry_for_http_status(status.as_u16()),
            // No status covers two unlike things. The request never reaching an
            // answer — DNS, connect, TLS, timeout — is worth another attempt.
            // A body that arrived and would not decode is not: `HttpSender`
            // raises that from `response.json()`, so a proxy's HTML error page
            // under a 200 lands here, and no number of attempts parses it.
            None => e.is_timeout() || e.is_connect() || e.is_request(),
        },
        client_error::ErrorKind::RpcError(RpcError::RpcResponseError { code, .. }) => {
            *code == 429 || *code >= 500 || TRANSIENT_RPC_CODES.contains(code)
        }
        client_error::ErrorKind::Middleware(_)
        | client_error::ErrorKind::RpcError(_)
        | client_error::ErrorKind::SerdeJson(_)
        | client_error::ErrorKind::SigningError(_)
        | client_error::ErrorKind::TransactionError(_)
        | client_error::ErrorKind::Custom(_) => false,
    };
    if should_retry {
        // "retriable", not "retrying": the attempt budget lives in the
        // caller's loop, and on the last permitted attempt no retry follows.
        tracing::warn!(error = %redacted(err), "Solana operation failed, retriable");
    }
    should_retry
}

/// A client error rendered **without the endpoint URL**, which is the only way
/// this crate is allowed to put one into a log line or an error message.
///
/// `reqwest::Error`'s `Display` appends ` for url (…)` to every kind it has, and
/// a paid RPC provider keeps the API key in that URL — so rendering one of these
/// errors directly writes the credential to stderr and everything downstream of
/// it. `client_error::Error` is `#[error("{kind}")]` over a transparent
/// `Reqwest` variant, so it inherits that behaviour and cannot be trusted to
/// print itself either.
pub(crate) fn redacted(err: &client_error::Error) -> String {
    match err.kind() {
        client_error::ErrorKind::Reqwest(e) => match e.status() {
            Some(status) => format!("HTTP {status}"),
            None => match std::error::Error::source(e) {
                Some(cause) => format!("transport failure: {cause}"),
                None => "transport failure".to_string(),
            },
        },
        // No other kind carries a URL: they are JSON-RPC payloads, IO errors and
        // this crate's own strings.
        other => other.to_string(),
    }
}
