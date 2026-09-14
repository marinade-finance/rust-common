use std::time::Duration;

use solana_rpc_client_api::client_error;
use solana_rpc_client_api::request::{RpcError, RpcResponseErrorData};

use crate::retry::{SolanaRetryConfig, retry_for_http_status, should_retry};

fn rpc_response_error(code: i64) -> client_error::Error {
    client_error::Error::from(client_error::ErrorKind::RpcError(
        RpcError::RpcResponseError {
            code,
            message: "server said no".to_string(),
            data: RpcResponseErrorData::Empty,
        },
    ))
}

/// The curve is the fix-once knowledge this module exists for: `tokio_retry`
/// computes `base^retry * factor`, not `base * factor^retry`, so the strategy
/// passes `from_millis(2).factor(base)`. Written the obvious way round —
/// `from_millis(base).factor(2)` — the first delay would be 1000ms only by
/// accident and the growth would be wrong from the second attempt on.
#[test]
fn the_backoff_doubles_from_the_configured_base() {
    let delays: Vec<Duration> = SolanaRetryConfig::new(500, 4).strategy().collect();

    assert_eq!(
        delays,
        vec![
            Duration::from_millis(1_000),
            Duration::from_millis(2_000),
            Duration::from_millis(4_000),
            Duration::from_millis(8_000),
        ]
    );
}

/// A zero base makes every delay zero, so it is rejected where a test can hand
/// it in.
#[test]
#[should_panic(expected = "retry base must be non-zero")]
fn a_zero_base_is_rejected_by_the_constructor() {
    SolanaRetryConfig::new(0, 3);
}

/// And where a config file can, which is the path a human edits.
#[test]
fn a_zero_base_is_rejected_by_serde() {
    let err = serde_json::from_str::<SolanaRetryConfig>(r#"{"base":0,"max_retries":3}"#)
        .expect_err("a zero base must not deserialize");

    assert!(err.to_string().contains("must be non-zero"), "{err}");
}

#[test]
fn a_non_zero_base_deserializes() {
    let config: SolanaRetryConfig =
        serde_json::from_str(r#"{"base":250,"max_retries":1}"#).expect("valid config");

    assert_eq!(
        config.strategy().collect::<Vec<Duration>>(),
        vec![Duration::from_millis(500)]
    );
}

#[test]
fn the_backoff_is_capped_at_ten_seconds() {
    let delays: Vec<Duration> = SolanaRetryConfig::new(500, 8).strategy().collect();

    assert_eq!(delays.len(), 8);
    assert!(delays.iter().all(|d| *d <= Duration::from_secs(10)));
    assert_eq!(delays[7], Duration::from_secs(10));
}

#[test]
fn max_retries_bounds_the_strategy() {
    assert_eq!(SolanaRetryConfig::new(500, 0).strategy().count(), 0);
    assert_eq!(SolanaRetryConfig::default().strategy().count(), 3);
}

/// Production reaches this type through `Default` or through serde from a config
/// file — a `[solana.retry_config]` table — so both have to work.
#[test]
fn it_deserializes_from_a_config_table() {
    let parsed: SolanaRetryConfig =
        serde_json::from_str(r#"{"base": 100, "max_retries": 2}"#).unwrap();

    let delays: Vec<Duration> = parsed.strategy().collect();
    assert_eq!(
        delays,
        vec![Duration::from_millis(200), Duration::from_millis(400)]
    );
}

#[test]
fn transport_failures_are_retried() {
    let io = client_error::Error::from(client_error::ErrorKind::Io(std::io::Error::other(
        "socket closed",
    )));

    assert!(should_retry(&io));
}

#[test]
fn rate_limits_and_server_errors_are_retried() {
    assert!(should_retry(&rpc_response_error(429)));
    assert!(should_retry(&rpc_response_error(500)));
    assert!(should_retry(&rpc_response_error(503)));
}

/// Solana's own server error codes are negative, and the node-behind family is
/// transient: a later attempt against a caught-up node can succeed.
#[test]
fn node_behind_codes_are_retried() {
    assert!(should_retry(&rpc_response_error(-32004))); // block not available
    assert!(should_retry(&rpc_response_error(-32005))); // node unhealthy / behind
    assert!(should_retry(&rpc_response_error(-32014))); // block status not ready
    assert!(should_retry(&rpc_response_error(-32016))); // min context slot not reached
}

/// A request the server rejected on its merits will be rejected again.
#[test]
fn client_errors_are_not_retried() {
    assert!(!should_retry(&rpc_response_error(400)));
    assert!(!should_retry(&rpc_response_error(-32602)));
    assert!(!should_retry(&client_error::Error::from(
        client_error::ErrorKind::Custom("nothing transient".to_string())
    )));
}

#[test]
fn a_malformed_response_is_not_retried() {
    let broken = serde_json::from_str::<u64>("not json").unwrap_err();

    assert!(!should_retry(&client_error::Error::from(
        client_error::ErrorKind::SerdeJson(broken)
    )));
}

/// An HTTP status is the server's answer, and `HttpSender` funnels every non-2xx
/// through the `Reqwest` arm — so this table is what stops a rotated key from
/// being retried as though the node were busy.
#[test]
fn only_the_later_statuses_are_retried() {
    for status in [408, 429, 500, 502, 503, 504] {
        assert!(retry_for_http_status(status), "{status} should be retried");
    }
    for status in [400, 401, 403, 404, 409, 422] {
        assert!(
            !retry_for_http_status(status),
            "{status} should not be retried"
        );
    }
}

/// The donor spells this field `max_attempts` and its deployed config still
/// does, so adopting this type without the alias fails at startup with
/// "missing field max_retries".
#[test]
fn the_donor_s_field_name_still_deserializes() {
    let config: SolanaRetryConfig =
        serde_json::from_str(r#"{"base":500,"max_attempts":7}"#).expect("the donor's spelling");

    assert_eq!(config.strategy().count(), 7);
}

/// A table that sets one field gets the defaults for the rest rather than an
/// error.
#[test]
fn a_partial_config_falls_back_to_the_defaults() {
    let config: SolanaRetryConfig =
        serde_json::from_str(r#"{"base":250}"#).expect("a partial table");

    assert_eq!(
        config.strategy().collect::<Vec<Duration>>(),
        vec![
            Duration::from_millis(500),
            Duration::from_millis(1_000),
            Duration::from_millis(2_000)
        ]
    );
}
