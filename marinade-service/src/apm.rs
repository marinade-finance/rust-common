//! One canonical tracing/APM setup: a `tracing-subscriber` registry, spans
//! exported over OTLP, and a guard that flushes them.

use std::str::FromStr;
use std::sync::OnceLock;

use anyhow::Result;
use opentelemetry::KeyValue;
use opentelemetry::trace::TracerProvider;
use opentelemetry_otlp::WithExportConfig;
use opentelemetry_otlp::WithHttpConfig;
use opentelemetry_sdk::Resource;
use opentelemetry_sdk::trace::SdkTracerProvider;
use tracing::Subscriber;
use tracing_subscriber::filter::LevelFilter;
use tracing_subscriber::prelude::*;
use tracing_subscriber::registry::{LookupSpan, Registry};

/// The provider [`flush_tracing`] flushes. Registered by [`setup_apm_tracing`]
/// and read by the panic hook, which reaches the span batch through here because
/// its `process::exit` runs no destructors and so never fires `Drop`.
static FLUSH_ON_EXIT: OnceLock<SdkTracerProvider> = OnceLock::new();

/// Flush the span batch registered by [`setup_apm_tracing`], if any.
///
/// [`install_panic_exit_hook`](crate::install_panic_exit_hook) calls this before
/// `process::exit`, where destructors do not run and [`TracingGuard`]'s `Drop`
/// therefore never fires — so without it a crashing thread loses exactly the
/// buffered spans that explain the crash.
pub(crate) fn flush_tracing() {
    let Some(provider) = FLUSH_ON_EXIT.get() else {
        return;
    };
    if let Err(err) = provider.force_flush() {
        eprintln!("failed to flush tracing on exit: {err}");
    }
}

/// Flushes the span batch from `Drop`.
///
/// The buffered batch is exported when the guard drops: `main` returning, an
/// early `?` unwinding past it, or any scope exit that runs destructors. The one
/// path that runs no destructors is `process::exit`, which the panic hook this
/// crate installs calls on a crashing thread — so
/// [`install_panic_exit_hook`](crate::install_panic_exit_hook) flushes the same
/// pipeline explicitly first. Between the two, a crash does not lose the spans
/// that explain it.
///
/// **Hold the guard in a named local for the life of the process.**
/// `let _ = setup_apm_tracing(...)` drops it immediately and flushes before
/// anything has been emitted, which is the single easiest way to silently break
/// span export.
#[must_use = "hold the guard for the life of the process; dropping it flushes and ends span export"]
pub struct TracingGuard(SdkTracerProvider);

impl Drop for TracingGuard {
    fn drop(&mut self) {
        if let Err(err) = self.0.force_flush() {
            // A Drop can run while unwinding, where a panic would abort the
            // process (double panic), so a failed flush is logged, not raised.
            eprintln!("failed to flush tracing events on shutdown: {err}");
        }
    }
}

impl From<SdkTracerProvider> for TracingGuard {
    fn from(value: SdkTracerProvider) -> Self {
        Self(value)
    }
}

/// Install the global subscriber and the OTLP span pipeline.
///
/// An **empty `apm_token` disables span export**: the provider is built with no
/// exporter, so an unconfigured service drops its spans rather than shipping them
/// anywhere — and rather than pretty-printing every span to stdout. Logs still
/// go to stderr. There is no `Option` in the signature; the empty string is the
/// off switch.
///
/// `service_name` names the OTLP resource and the tracer.
pub fn setup_apm_tracing(
    service_name: &str,
    log_level: &str,
    apm_url: &str,
    apm_token: &str,
) -> Result<TracingGuard> {
    // log to stderr before the OTLP layer is added.
    let _guard = build_tracing_registry(log_level)?.set_default();

    let otel_tracer_provider = SdkTracerProvider::builder().with_resource(
        Resource::builder()
            .with_attribute(KeyValue::new("service.name", service_name.to_string()))
            .build(),
    );
    let apm_disabled = apm_token.is_empty();
    let otel_tracer_provider = if apm_disabled {
        // No exporter: an unconfigured service exports nothing.
        otel_tracer_provider
    } else {
        let otlp_exporter = opentelemetry_otlp::SpanExporter::builder()
            .with_http()
            .with_headers([("Authorization".to_string(), format!("Bearer {apm_token}"))].into())
            .with_endpoint(apm_url)
            .with_timeout(std::time::Duration::from_secs(3))
            .build()?;
        otel_tracer_provider.with_batch_exporter(otlp_exporter)
    };
    let otel_tracer_provider = otel_tracer_provider.build();
    let otel_tracer = tracing_opentelemetry::layer()
        .with_tracked_inactivity(true)
        .with_threads(true)
        .with_tracer(otel_tracer_provider.tracer(service_name.to_string()));
    let logger = build_tracing_registry(log_level)?.with(otel_tracer.with_filter(
        tracing_subscriber::filter::filter_fn(|metadata| {
            // Spans are what this exporter is for, and events are dropped as a
            // rule because one span can carry thousands of them — but not at
            // WARN and above, so a trace of a request that failed carries the
            // error that failed it.
            //
            // This reaches less far than it looks: `tracing-opentelemetry`
            // attaches an event to the span it is inside and drops one that is
            // in no span at all, and a span ships when it closes. An `error!`
            // from a bare `tokio::spawn`, the panic hook's included, is
            // therefore still a stderr-only line — the log shipper is what
            // carries those, not the trace.
            metadata.is_span() || *metadata.level() <= tracing::Level::WARN
        }),
    ));

    tracing::subscriber::set_global_default(logger)?;
    // After the subscriber is installed, never before: a failed
    // `set_global_default` would otherwise leave the provider and its batch
    // exporter parked in `FLUSH_ON_EXIT` for the life of the process.
    register_flush_on_exit(otel_tracer_provider.clone());

    if apm_disabled {
        // Loud once at startup: an empty token looks healthy but ships no traces,
        // which an on-call engineer cannot otherwise tell from a working service.
        tracing::warn!("APM span export disabled: apm_token is empty, no traces are sent");
    }

    Ok(otel_tracer_provider.into())
}

/// Record the provider the panic hook flushes. The first registration wins: a
/// second `setup_apm_tracing` would anyway fail at `set_global_default`.
fn register_flush_on_exit(provider: SdkTracerProvider) {
    if FLUSH_ON_EXIT.set(provider).is_err() {
        eprintln!("tracing pipeline already registered for flush-on-exit; keeping the first");
    }
}

fn build_tracing_registry(log_level: &str) -> Result<impl Subscriber + for<'a> LookupSpan<'a>> {
    let base = Registry::default()
        .with(LevelFilter::from_str(log_level)?)
        .with(tracing_error::ErrorLayer::default())
        .with(
            tracing_subscriber::fmt::layer()
                .with_writer(std::io::stderr)
                .with_ansi(false)
                .with_target(true)
                .with_file(true)
                .with_line_number(true)
                .with_thread_names(true),
        );
    Ok(base)
}
