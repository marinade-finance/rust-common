use std::fmt::Write;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use solana_rpc_client::rpc_sender::{RpcSender, RpcTransportStats};
use solana_rpc_client_api::client_error::Result as ClientResult;
use solana_rpc_client_api::request::RpcRequest;
use tracing_subscriber::layer::SubscriberExt;

use crate::timing::{DEFAULT_SLOW_RPC_CALL, TimedRpcSender};

/// Echoes the params back as the response, so a test can tell the wrapper's
/// return value apart from anything the wrapper invented.
struct EchoSender {
    calls: Arc<AtomicUsize>,
}

#[async_trait]
impl RpcSender for EchoSender {
    async fn send(
        &self,
        _request: RpcRequest,
        params: serde_json::Value,
    ) -> ClientResult<serde_json::Value> {
        self.calls.fetch_add(1, Ordering::Relaxed);
        Ok(params)
    }

    fn get_transport_stats(&self) -> RpcTransportStats {
        RpcTransportStats {
            request_count: self.calls.load(Ordering::Relaxed),
            elapsed_time: Duration::from_millis(70),
            rate_limited_time: Duration::from_millis(30),
        }
    }

    fn url(&self) -> String {
        "http://sender.test".to_string()
    }
}

fn echo_sender() -> (TimedRpcSender<EchoSender>, Arc<AtomicUsize>) {
    let calls = Arc::new(AtomicUsize::new(0));
    let sender = TimedRpcSender::new(
        EchoSender {
            calls: calls.clone(),
        },
        DEFAULT_SLOW_RPC_CALL,
    );
    (sender, calls)
}

#[tokio::test]
async fn passes_the_call_through_and_returns_the_inner_response() {
    let (sender, calls) = echo_sender();
    let params = serde_json::json!([1, 2, 3]);

    let response = sender
        .send(RpcRequest::GetEpochInfo, params.clone())
        .await
        .expect("the echo sender never fails");

    assert_eq!(response, params);
    assert_eq!(calls.load(Ordering::Relaxed), 1);
}

#[tokio::test]
async fn delegates_the_transport_stats_and_the_url() {
    let (sender, _calls) = echo_sender();

    assert_eq!(sender.url(), "http://sender.test");
    let stats = sender.get_transport_stats();
    assert_eq!(stats.elapsed_time, Duration::from_millis(70));
    assert_eq!(stats.rate_limited_time, Duration::from_millis(30));
}

/// A zero threshold makes every call slow, which is the only way a test reaches
/// the logging branch. The response has to survive it unchanged.
#[tokio::test]
async fn a_slow_call_still_returns_its_response() {
    let calls = Arc::new(AtomicUsize::new(0));
    let sender = TimedRpcSender::new(
        EchoSender {
            calls: calls.clone(),
        },
        Duration::ZERO,
    );

    let response = sender
        .send(RpcRequest::GetEpochInfo, serde_json::json!("payload"))
        .await
        .expect("the echo sender never fails");

    assert_eq!(response, serde_json::json!("payload"));
    assert_eq!(calls.load(Ordering::Relaxed), 1);
}

/// Every event the wrapper emits, rendered field by field. That is the only way
/// to tell a threshold that fires from one that was deleted, since neither
/// shows up in the value `send` returns.
#[derive(Clone, Default)]
struct RecordedEvents {
    rendered: Arc<Mutex<Vec<String>>>,
}

impl RecordedEvents {
    fn take(&self) -> Vec<String> {
        std::mem::take(
            &mut *self
                .rendered
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner()),
        )
    }
}

impl<S: tracing::Subscriber> tracing_subscriber::Layer<S> for RecordedEvents {
    fn on_event(
        &self,
        event: &tracing::Event<'_>,
        _ctx: tracing_subscriber::layer::Context<'_, S>,
    ) {
        let mut rendered = String::new();
        event.record(&mut FieldRenderer(&mut rendered));
        self.rendered
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .push(rendered);
    }
}

struct FieldRenderer<'a>(&'a mut String);

impl tracing::field::Visit for FieldRenderer<'_> {
    fn record_debug(&mut self, field: &tracing::field::Field, value: &dyn std::fmt::Debug) {
        write!(self.0, "{}={value:?} ", field.name()).expect("writing to a String cannot fail");
    }
}

/// The recorder stays the thread's default subscriber until the guard drops, and
/// `#[tokio::test]` polls the test future on the thread that set it.
fn recording_events() -> (RecordedEvents, tracing::subscriber::DefaultGuard) {
    let events = RecordedEvents::default();
    let guard = tracing::subscriber::set_default(
        tracing_subscriber::registry::Registry::default().with(events.clone()),
    );
    (events, guard)
}

#[tokio::test]
async fn a_call_under_the_threshold_logs_nothing() {
    let (events, _guard) = recording_events();
    let (sender, _calls) = echo_sender();

    sender
        .send(RpcRequest::GetEpochInfo, serde_json::json!("payload"))
        .await
        .expect("the echo sender never fails");

    assert_eq!(events.take(), Vec::<String>::new());
}

#[tokio::test]
async fn a_call_over_the_threshold_logs_the_transport_totals() {
    let (events, _guard) = recording_events();
    let calls = Arc::new(AtomicUsize::new(0));
    let sender = TimedRpcSender::new(
        EchoSender {
            calls: calls.clone(),
        },
        Duration::ZERO,
    );

    sender
        .send(RpcRequest::GetEpochInfo, serde_json::json!("payload"))
        .await
        .expect("the echo sender never fails");

    let recorded = events.take();
    assert_eq!(recorded.len(), 1);
    let event = &recorded[0];
    for expected in [
        "message=slow RPC call",
        "rpc_method=getEpochInfo",
        "rpc_elapsed_ms=",
        "rpc_request_count_total=1",
        "rpc_elapsed_ms_total=70",
        "rpc_rate_limited_ms_total=30",
    ] {
        assert!(
            event.contains(expected),
            "{expected:?} missing from {event:?}"
        );
    }
}
