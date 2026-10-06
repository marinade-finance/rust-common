//! Times every JSON-RPC call the client makes, at the one choke point every
//! account read passes through.
//!
//! The threshold is a constructor argument rather than a constant, because what
//! counts as slow differs by deployment. A route that fans out to a dozen
//! accounts per request cares about a different number than a once-per-epoch
//! batch job does.

use std::time::{Duration, Instant};

use async_trait::async_trait;
use solana_rpc_client::rpc_sender::{RpcSender, RpcTransportStats};
use solana_rpc_client_api::client_error;
use solana_rpc_client_api::request::RpcRequest;

/// The threshold a caller gets when it has no reason to pick its own.
pub const DEFAULT_SLOW_RPC_CALL: Duration = Duration::from_secs(1);

/// Times every JSON-RPC call of the sender it wraps, which is the one choke
/// point every caller's account reads pass through. A call slower than the
/// threshold logs at `info`, along with the transport's running totals.
///
/// `rate_limited_time` is cumulative and monotonic, so a jump across a stall
/// means the server sent a 429 and the underlying sender slept out its
/// `Retry-After`.
#[derive(Debug)]
pub struct TimedRpcSender<S> {
    inner: S,
    slow_call: Duration,
}

impl<S> TimedRpcSender<S> {
    pub fn new(inner: S, slow_call: Duration) -> Self {
        Self { inner, slow_call }
    }
}

#[async_trait]
impl<S: RpcSender + Send + Sync> RpcSender for TimedRpcSender<S> {
    async fn send(
        &self,
        request: RpcRequest,
        params: serde_json::Value,
    ) -> client_error::Result<serde_json::Value> {
        let start = Instant::now();
        let result = self.inner.send(request, params).await;
        let elapsed = start.elapsed();
        if elapsed >= self.slow_call {
            let stats = self.inner.get_transport_stats();
            tracing::info!(
                rpc_method = %request,
                rpc_elapsed_ms = elapsed.as_millis(),
                rpc_request_count_total = stats.request_count,
                rpc_elapsed_ms_total = stats.elapsed_time.as_millis(),
                rpc_rate_limited_ms_total = stats.rate_limited_time.as_millis(),
                "slow RPC call",
            );
        }
        result
    }

    fn get_transport_stats(&self) -> RpcTransportStats {
        self.inner.get_transport_stats()
    }

    fn url(&self) -> String {
        self.inner.url()
    }
}
