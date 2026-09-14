use opentelemetry_sdk::trace::SdkTracerProvider;

use crate::apm::{TracingGuard, setup_apm_tracing};

/// The guard flushes from `Drop`, so a normal scope exit — `main` returning or
/// an early `?` unwinding past it — exports the batch with no explicit call.
#[test]
fn dropping_the_guard_flushes_without_panicking() {
    let guard = TracingGuard::from(SdkTracerProvider::builder().build());

    drop(guard);
}

/// An empty `apm_token` is the off switch: no exporter is installed and setup
/// still succeeds, so a service with no APM configured needs no `Option`
/// anywhere.
///
/// One test installs the global subscriber, and a second call would fail — this
/// is deliberately the only one.
#[tokio::test]
async fn an_empty_token_disables_span_export() {
    let guard = setup_apm_tracing("marinade-service-test", "info", "", "")
        .expect("setup with an empty token");

    tracing::info_span!("apm-test-span").in_scope(|| tracing::info!("emitted inside a span"));

    drop(guard);
}

#[test]
fn an_unparseable_log_level_is_an_error() {
    let Err(err) = setup_apm_tracing("marinade-service-test", "shouting", "", "") else {
        panic!("'shouting' is not a log level");
    };

    assert!(err.to_string().to_lowercase().contains("level"), "{err}");
}
