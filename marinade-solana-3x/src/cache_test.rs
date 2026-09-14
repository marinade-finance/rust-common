use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use async_trait::async_trait;
use solana_pubkey::Pubkey;
use solana_rpc_client::http_sender::HttpSender;
use solana_rpc_client::nonblocking::rpc_client::RpcClient;
use solana_rpc_client::rpc_client::RpcClientConfig;
use solana_rpc_client::rpc_sender::{RpcSender, RpcTransportStats};
use solana_rpc_client_api::client_error;
use solana_rpc_client_api::request::{RpcError, RpcRequest, RpcResponseErrorData};

use crate::cache::{CachedReadError, RpcCache, TtlCache};
use crate::retry::should_retry;

/// Counts how many times the cache went upstream, and answers with the count it
/// saw, so a test can also tell a fresh answer from a held one.
struct Upstream {
    calls: AtomicUsize,
    delay: Duration,
}

impl Upstream {
    fn new(delay: Duration) -> Arc<Self> {
        Arc::new(Self {
            calls: AtomicUsize::new(0),
            delay,
        })
    }

    async fn fetch(self: Arc<Self>) -> Result<usize, CachedReadError> {
        tokio::time::sleep(self.delay).await;
        Ok(self.calls.fetch_add(1, Ordering::SeqCst))
    }
}

/// moka asserts on a time-to-live past a thousand years, so the saturation in
/// `TtlCache::new` is the only thing between a caller spelling "forever" as
/// `Duration::MAX` and a panicked process.
#[tokio::test]
async fn a_ttl_past_moka_s_ceiling_does_not_panic() {
    let cache: TtlCache<&str, usize> = TtlCache::new(Duration::MAX);
    let upstream = Upstream::new(Duration::ZERO);

    for _ in 0..2 {
        let value = cache
            .get("key", || upstream.clone().fetch())
            .await
            .expect("the upstream never fails");
        assert_eq!(value, 0);
    }
    assert_eq!(upstream.calls.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn a_zero_ttl_holds_nothing() {
    let cache: TtlCache<&str, usize> = TtlCache::new(Duration::ZERO);
    let upstream = Upstream::new(Duration::ZERO);

    for expected in 0..3 {
        let value = cache
            .get("key", || upstream.clone().fetch())
            .await
            .expect("the upstream never fails");
        assert_eq!(value, expected);
    }
    assert_eq!(upstream.calls.load(Ordering::SeqCst), 3);
}

#[tokio::test]
async fn a_live_ttl_serves_the_held_value() {
    let cache: TtlCache<&str, usize> = TtlCache::new(Duration::from_secs(60));
    let upstream = Upstream::new(Duration::ZERO);

    for _ in 0..3 {
        let value = cache
            .get("key", || upstream.clone().fetch())
            .await
            .expect("the upstream never fails");
        assert_eq!(value, 0);
    }
    assert_eq!(upstream.calls.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn a_distinct_key_is_a_distinct_entry() {
    let cache: TtlCache<&str, usize> = TtlCache::new(Duration::from_secs(60));
    let upstream = Upstream::new(Duration::ZERO);

    for key in ["a", "b", "a", "b"] {
        cache
            .get(key, || upstream.clone().fetch())
            .await
            .expect("the upstream never fails");
    }
    assert_eq!(upstream.calls.load(Ordering::SeqCst), 2);
}

/// The reason the cache exists: a burst of concurrent cold readers must not turn
/// into a burst of upstream calls.
#[tokio::test]
async fn concurrent_cold_readers_collapse_into_one_call() {
    let cache: TtlCache<&str, usize> = TtlCache::new(Duration::from_secs(60));
    let upstream = Upstream::new(Duration::from_millis(50));

    let readers = (0..8).map(|_| cache.get("key", || upstream.clone().fetch()));
    let values = futures_util::future::join_all(readers).await;

    for value in values {
        assert_eq!(value.expect("the upstream never fails"), 0);
    }
    assert_eq!(upstream.calls.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn a_failed_fetch_reaches_the_caller_and_is_not_held() {
    let cache: TtlCache<&str, usize> = TtlCache::new(Duration::from_secs(60));
    let upstream = Upstream::new(Duration::ZERO);

    let err = cache
        .get("key", || async {
            Err(CachedReadError::Answer("upstream is down".to_string()))
        })
        .await
        .expect_err("the fetch fails");
    assert!(err.to_string().contains("upstream is down"));

    let value = cache
        .get("key", || upstream.clone().fetch())
        .await
        .expect("the upstream never fails");
    assert_eq!(value, 0);
}

/// Answers the two requests these tests make, numbering each epoch it hands out
/// by how many calls it has seen — so a held answer and a fresh one tell apart
/// by value, not only by the call count. `getMultipleAccounts` always answers
/// with exactly one entry, however many keys it was asked for, which is what a
/// test needs to reach the short-response guard.
struct StubSender {
    calls: Arc<AtomicUsize>,
}

#[async_trait]
impl RpcSender for StubSender {
    async fn send(
        &self,
        request: RpcRequest,
        _params: serde_json::Value,
    ) -> client_error::Result<serde_json::Value> {
        let call = self.calls.fetch_add(1, Ordering::SeqCst);
        Ok(match request {
            RpcRequest::GetEpochInfo => serde_json::json!({
                "epoch": call,
                "slotIndex": 0,
                "slotsInEpoch": 432_000,
                "absoluteSlot": 0,
                "blockHeight": 0,
                "transactionCount": serde_json::Value::Null,
            }),
            RpcRequest::GetMultipleAccounts => serde_json::json!({
                "context": { "slot": 0, "apiVersion": serde_json::Value::Null },
                "value": [serde_json::Value::Null],
            }),
            other => panic!("the stub sender was not asked to answer {other}"),
        })
    }

    fn get_transport_stats(&self) -> RpcTransportStats {
        RpcTransportStats::default()
    }

    fn url(&self) -> String {
        "http://stub.test".to_string()
    }
}

fn stub_client() -> (Arc<RpcClient>, Arc<AtomicUsize>) {
    let calls = Arc::new(AtomicUsize::new(0));
    let rpc = RpcClient::new_sender(
        StubSender {
            calls: calls.clone(),
        },
        RpcClientConfig::default(),
    );
    (Arc::new(rpc), calls)
}

#[tokio::test]
async fn the_client_stays_reachable_for_the_per_request_reads() {
    let (rpc, _calls) = stub_client();
    let cache = RpcCache::uncached(rpc.clone());

    assert!(Arc::ptr_eq(&cache.rpc, &rpc));
}

#[tokio::test]
async fn the_epoch_is_read_once_per_ttl() {
    let (rpc, calls) = stub_client();
    let cache = RpcCache::new(rpc, Duration::from_secs(60));

    let first = cache.epoch_info().await.expect("the stub answers");
    let second = cache.epoch_info().await.expect("the stub answers");

    assert_eq!(first.epoch, 0);
    assert_eq!(second, first);
    assert_eq!(calls.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn an_uncached_cache_reads_every_time() {
    let (rpc, calls) = stub_client();
    let cache = RpcCache::uncached(rpc);

    let first = cache.epoch_info().await.expect("the stub answers");
    let second = cache.epoch_info().await.expect("the stub answers");

    assert_eq!(first.epoch, 0);
    assert_eq!(second.epoch, 1);
    assert_eq!(calls.load(Ordering::SeqCst), 2);
}

/// An account the chain does not have is `None`, not an error — and the `None`
/// is held for the TTL like any other answer, because "absent" is the answer a
/// caller asked for.
#[tokio::test]
async fn a_missing_account_is_none_and_is_held() {
    let (rpc, calls) = stub_client();
    let cache = RpcCache::new(rpc, Duration::from_secs(60));
    let key = Pubkey::new_unique();

    assert!(
        cache
            .maybe_account(&key)
            .await
            .expect("the stub answers")
            .is_none()
    );
    assert!(
        cache
            .maybe_account(&key)
            .await
            .expect("the stub answers")
            .is_none()
    );
    assert_eq!(calls.load(Ordering::SeqCst), 1);
}

/// `account` is the same read with the absence turned into an error, and it
/// names the key so the caller can tell which one was missing.
#[tokio::test]
async fn a_missing_account_names_itself_in_the_error() {
    let (rpc, _calls) = stub_client();
    let cache = RpcCache::uncached(rpc);
    let key = Pubkey::new_unique();

    let err = cache
        .account(&key)
        .await
        .expect_err("the stub answers with no account");

    assert!(err.to_string().contains(&key.to_string()), "{err}");
}

/// Callers index the answer by the position of their key, so a response with
/// fewer entries than keys is a wrong answer rather than a partial one.
#[tokio::test]
async fn a_short_account_response_is_an_error() {
    let (rpc, _calls) = stub_client();
    let cache = RpcCache::uncached(rpc);

    let err = cache
        .accounts(&[Pubkey::new_unique(), Pubkey::new_unique()])
        .await
        .expect_err("the stub answers two keys with one account");

    assert!(err.to_string().contains("1 accounts for 2 keys"));
}

/// Answers every request with the JSON-RPC code that means "node is behind",
/// which is the whole point: it is a failure the retry classifier calls
/// transient.
struct FailingSender;

#[async_trait]
impl RpcSender for FailingSender {
    async fn send(
        &self,
        _request: RpcRequest,
        _params: serde_json::Value,
    ) -> client_error::Result<serde_json::Value> {
        Err(client_error::Error::from(
            client_error::ErrorKind::RpcError(RpcError::RpcResponseError {
                code: -32005,
                message: "node is behind by 42 slots".to_string(),
                data: RpcResponseErrorData::Empty,
            }),
        ))
    }

    fn get_transport_stats(&self) -> RpcTransportStats {
        RpcTransportStats::default()
    }

    fn url(&self) -> String {
        "http://stub.test".to_string()
    }
}

/// The failure a caller gets has to be the same failure whether a TTL is set or
/// not — type included, not just text. Flattened to a string, a cached read's
/// error cannot be classified, so switching the cache on would switch the retry
/// resilience off.
#[tokio::test]
async fn a_failure_stays_typed_with_and_without_a_ttl() {
    for ttl in [Duration::ZERO, Duration::from_secs(60)] {
        let rpc = Arc::new(RpcClient::new_sender(
            FailingSender,
            RpcClientConfig::default(),
        ));
        let cache = RpcCache::new(rpc, ttl);

        let err = cache.epoch_info().await.expect_err("the stub always fails");

        let typed = err
            .rpc_error()
            .unwrap_or_else(|| panic!("the RPC failure stays typed at ttl {ttl:?}"));
        assert!(should_retry(typed), "{err}");
        assert!(err.to_string().contains("node is behind"), "{err}");
    }
}

/// An answer this crate rejected is not an RPC failure, and retrying it would
/// change nothing — so it carries no typed error to classify.
#[tokio::test]
async fn a_rejected_answer_is_not_an_rpc_failure() {
    let (rpc, _calls) = stub_client();
    let cache = RpcCache::uncached(rpc);

    let err = cache
        .accounts(&[Pubkey::new_unique(), Pubkey::new_unique()])
        .await
        .expect_err("the stub answers two keys with one account");

    assert!(err.rpc_error().is_none(), "{err}");
}

/// The endpoint URL carries the provider's API key, and this error is what a
/// caller holds, logs and wraps — so no rendering of it may contain the URL.
/// `reqwest` appends one to every error it builds, so the redaction has to be
/// this type's own doing.
#[tokio::test]
async fn no_rendering_of_a_transport_failure_carries_the_endpoint_url() {
    let secret = "SUPERSECRET-7f3a-4c21";
    let rpc = Arc::new(RpcClient::new_sender(
        // Nothing listens on port 1, so the call fails in the transport with
        // the URL attached — the shape a rotated key or a down provider takes.
        HttpSender::new(format!("http://127.0.0.1:1/?api-key={secret}")),
        RpcClientConfig::default(),
    ));
    let cache = RpcCache::uncached(rpc);

    let err = cache
        .epoch_info()
        .await
        .expect_err("nothing is listening on port 1");

    for rendering in [
        format!("{err}"),
        format!("{err:?}"),
        format!("{:#}", anyhow::Error::new(err)),
    ] {
        assert!(!rendering.contains(secret), "leaked the key: {rendering}");
        assert!(
            !rendering.contains("127.0.0.1"),
            "leaked the url: {rendering}"
        );
    }
}
