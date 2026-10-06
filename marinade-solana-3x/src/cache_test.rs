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
use tracing::Instrument;

use super::{CachedReadError, RpcCache, TtlCache};
use crate::retry::should_retry;

/// Counts how many times the cache went upstream and answers with the count it
/// saw, so a test can tell a fresh answer from a held one.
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
            .get("key", {
                let handle = Arc::clone(&upstream);
                move || handle.fetch()
            })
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
            .get("key", {
                let handle = Arc::clone(&upstream);
                move || handle.fetch()
            })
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
            .get("key", {
                let handle = Arc::clone(&upstream);
                move || handle.fetch()
            })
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
            .get(key, {
                let handle = Arc::clone(&upstream);
                move || handle.fetch()
            })
            .await
            .expect("the upstream never fails");
    }
    assert_eq!(upstream.calls.load(Ordering::SeqCst), 2);
}

/// This is why the cache exists. A burst of concurrent cold readers must not
/// turn into a burst of upstream calls.
#[tokio::test]
async fn concurrent_cold_readers_collapse_into_one_call() {
    let cache: TtlCache<&str, usize> = TtlCache::new(Duration::from_secs(60));
    let upstream = Upstream::new(Duration::from_millis(50));

    let readers = (0..8).map(|_| {
        let handle = Arc::clone(&upstream);
        cache.get("key", move || handle.fetch())
    });
    let values = futures_util::future::join_all(readers).await;

    for value in values {
        assert_eq!(value.expect("the upstream never fails"), 0);
    }
    assert_eq!(upstream.calls.load(Ordering::SeqCst), 1);
}

/// moka makes the first caller of a key the owner of the fetch and parks every
/// other caller on it. It reads a dropped owner as the fetch aborting, wakes
/// the parked callers to restart it, and bounds that restart loop with an
/// `assert!` that fires in whichever caller stayed parked rather than in the
/// one that left. Two hundred and fifty callers dropped in a row, each replaced
/// by a fresh one arriving exactly as a new request would, is past that bound.
/// `TtlCache::get` owns the fetch from a task of its own, so dropping a caller
/// drops only that caller's handle on it.
#[tokio::test(flavor = "multi_thread")]
async fn a_parked_reader_survives_two_hundred_and_fifty_dropped_callers() {
    let cache: TtlCache<&str, usize> = TtlCache::new(Duration::from_secs(60));
    let waker = std::task::Waker::noop();
    let mut cx = std::task::Context::from_waker(waker);
    let never_answers = || std::future::pending::<Result<usize, CachedReadError>>();

    let mut caller = Box::pin(cache.get("k", never_answers));
    assert!(caller.as_mut().poll(&mut cx).is_pending());

    let mut reader = Box::pin(cache.get("k", never_answers));
    assert!(reader.as_mut().poll(&mut cx).is_pending());

    for round in 0..250 {
        drop(caller);
        caller = Box::pin(cache.get("k", never_answers));
        assert!(
            caller.as_mut().poll(&mut cx).is_pending(),
            "round {round}: a fresh caller waits like any other"
        );
        assert!(
            reader.as_mut().poll(&mut cx).is_pending(),
            "round {round}: the reader that stayed must not panic or resolve"
        );
    }
}

/// A fetch that panics is re-raised on the caller's stack, which is where
/// awaiting the fetch directly would have left it. The payload is unchanged, so
/// a caller's `catch_unwind` or panic hook reads what the fetch said.
#[tokio::test]
#[should_panic(expected = "the fetch panicked")]
async fn a_panicking_fetch_is_re_raised_on_the_caller() {
    let cache: TtlCache<&str, usize> = TtlCache::new(Duration::from_secs(60));

    let _ = cache
        .get("key", || async { panic!("the fetch panicked") })
        .await;
}

/// The other way the spawned fetch ends without a value. A runtime shutting
/// down cancels every task it owns, and that `JoinError` carries no panic to
/// re-raise. Polling the caller by hand is what lets the runtime go away with
/// the fetch still in flight.
#[test]
#[should_panic(expected = "the runtime cancelled a cached read")]
fn a_runtime_that_goes_away_under_the_fetch_says_so() {
    let cache: TtlCache<&str, usize> = TtlCache::new(Duration::from_secs(60));
    let waker = std::task::Waker::noop();
    let mut cx = std::task::Context::from_waker(waker);
    let runtime = tokio::runtime::Builder::new_current_thread()
        .build()
        .expect("a current-thread runtime asks nothing of the environment");

    let mut caller = Box::pin(cache.get("key", || {
        std::future::pending::<Result<usize, CachedReadError>>()
    }));
    {
        let _entered = runtime.enter();
        assert!(
            caller.as_mut().poll(&mut cx).is_pending(),
            "the fetch is spawned and in flight"
        );
    }
    drop(runtime);

    let _ = caller.as_mut().poll(&mut cx);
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
        .get("key", move || upstream.fetch())
        .await
        .expect("the upstream never fails");
    assert_eq!(value, 0);
}

/// `tokio::spawn` starts a task in no span at all. Unless the caller's span
/// goes with it, the upstream call of a cached read leaves the request's trace
/// while the uncached one, awaited in place, stays in it.
#[tokio::test]
async fn a_cached_fetch_runs_in_the_callers_span() {
    let _subscriber = tracing::subscriber::set_default(tracing_subscriber::registry());
    let cache: TtlCache<&str, Option<tracing::Id>> = TtlCache::new(Duration::from_secs(60));
    let request = tracing::info_span!("request");

    let fetch_span = cache
        .get("key", || async { Ok(tracing::Span::current().id()) })
        .instrument(request.clone())
        .await
        .expect("the fetch never fails");

    assert!(
        request.id().is_some(),
        "a disabled span has no id, so a fetch in no span would match it"
    );
    assert_eq!(fetch_span, request.id());
}

/// Answers the two requests these tests make, numbering each epoch it hands out
/// by how many calls it has seen, so a held answer and a fresh one differ by
/// value and not only by the call count. `getMultipleAccounts` always answers
/// with exactly one entry however many keys it was asked for, which is what a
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

    assert!(Arc::ptr_eq(cache.rpc(), &rpc));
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

/// An account the chain does not have is `None`, not an error, and that `None`
/// is held for the TTL like any other answer. "Absent" is the answer the caller
/// asked for.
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

/// `account` is the same read with the absence turned into an error. It names
/// the key, so the caller can tell which one was missing.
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
/// which is a failure the retry classifier calls transient.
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
/// not, in type as well as text. Flattened to a string, a cached read's error
/// cannot be classified, so turning the cache on would turn the retry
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
/// change nothing, so it carries no typed error to classify.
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
/// caller holds, logs and wraps, so nothing that renders it may contain the
/// URL. `reqwest` appends one to every error it builds, which is why the
/// redaction has to be this type's own doing.
#[tokio::test]
async fn no_rendering_of_a_transport_failure_carries_the_endpoint_url() {
    let secret = "SUPERSECRET-7f3a-4c21";
    let rpc = Arc::new(RpcClient::new_sender(
        // Nothing listens on port 1, so the call fails in the transport with
        // the URL attached, which is the shape a rotated key or a down provider
        // takes.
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
