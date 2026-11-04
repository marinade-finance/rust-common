//! Tracing setup for a Marinade service: a `tracing-subscriber` registry that
//! logs to stderr, spans exported over OTLP, and a guard that flushes them.
//!
//! APM is application performance monitoring: spans shipped to a vendor that
//! reassembles them into traces.
//!
//! This is a crate of its own rather than a feature on `marinade-service`
//! because cargo unifies features across a dependency graph. An `apm` feature
//! there would mean one consumer switching it on switches it on for everyone
//! else in the same build, and they would all pay for the opentelemetry, OTLP,
//! reqwest and rustls trees. That is 123 crates, where `marinade-service` on
//! its own is 18. Nobody has to build a crate they do not depend on, so
//! splitting it is the only thing that lets a service say no. A service that
//! wants both takes both.
//!
//! It exports spans and nothing else. There is no meter provider and no
//! metrics endpoint here; `marinade-service`'s `ops` feature serves `/metrics`.
//!
//! [`setup_apm_tracing`] installs the global subscriber, the span pipeline and
//! a panic hook that flushes the batch. It returns a [`TracingGuard`] that
//! flushes again at shutdown.

use std::str::FromStr;

use anyhow::Context;
use anyhow::Result;
use opentelemetry::KeyValue;
use opentelemetry::trace::TracerProvider;
use opentelemetry_otlp::WithExportConfig;
use opentelemetry_otlp::WithHttpConfig;
use opentelemetry_sdk::Resource;
use opentelemetry_sdk::trace::{SdkTracer, SdkTracerProvider};
use tracing::Subscriber;
use tracing_subscriber::filter::{EnvFilter, LevelFilter};
use tracing_subscriber::fmt::MakeWriter;
use tracing_subscriber::prelude::*;
use tracing_subscriber::registry::{LookupSpan, Registry};
use tracing_subscriber::{Layer, fmt};

/// How a log line is written to stderr.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum LogFormat {
    /// One human-readable line per event.
    #[default]
    Plain,
    /// `Plain` with ANSI colour, for a terminal.
    Pretty,
    /// One JSON object per event, for a collector that parses fields.
    Json,
}

impl FromStr for LogFormat {
    type Err = anyhow::Error;

    /// `plain`, `pretty` or `json`, the values of rust-template's `LOG_OUTPUT`.
    fn from_str(value: &str) -> Result<Self> {
        match value {
            "plain" => Ok(Self::Plain),
            "pretty" => Ok(Self::Pretty),
            "json" => Ok(Self::Json),
            other => anyhow::bail!("log format `{other}` is none of `plain`, `pretty` or `json`"),
        }
    }
}

/// Flushes the span batch when it drops.
///
/// Dropping the guard exports whatever is still buffered, so `main` returning
/// or an early `?` unwinding past it both flush. The one exit that does not is
/// `process::exit`, which runs no destructors at all, and that is what
/// `marinade-service`'s `install_panic_exit_hook` calls on a crashing thread.
/// [`setup_apm_tracing`] therefore installs a panic hook that flushes the same
/// pipeline, so a crash still ships the spans that explain it.
///
/// Hold the guard in a named local for the life of the process. Writing
/// `let _ = setup_apm_tracing(...)` drops it on the spot and flushes before
/// anything has been recorded, which is the easiest way to break span export
/// without noticing.
#[derive(Debug)]
#[must_use = "hold the guard for the life of the process; dropping it flushes and ends span export"]
pub struct TracingGuard(SdkTracerProvider);

impl Drop for TracingGuard {
    fn drop(&mut self) {
        if let Err(err) = self.0.force_flush() {
            // A Drop can run while the thread is already unwinding, and a
            // panic there aborts the process, so a failed flush is logged
            // rather than raised.
            eprintln!("failed to flush tracing events on shutdown: {err}");
        }
    }
}

/// What [`setup_apm_tracing`] needs, with every value named at the call site.
///
/// A struct rather than four `&str` arguments because the compiler cannot tell
/// four strings apart. Passed positionally, a swapped pair would export the
/// service under its own log level, or ship the token to the vendor as the
/// service name. Field names it can check.
///
/// It does not derive `Debug`, because `apm_token` is a secret and a config
/// that prints itself ends up in a log.
#[derive(Clone, Copy)]
pub struct ApmConfig<'a> {
    /// Names the OTLP resource and the tracer.
    pub service_name: &'a str,
    /// `error` … `trace`, or `off`; parsed by `tracing-subscriber`. It and
    /// `log_directives` decide which spans are exported, not only what stderr shows.
    pub log_level: &'a str,
    /// Comma-separated per-target overrides on top of `log_level`, such as
    /// `hyper=warn,my_service=debug`. Empty leaves `log_level` alone; a bare
    /// level with no target replaces it, the last one winning.
    pub log_directives: &'a str,
    pub log_format: LogFormat,
    /// The OTLP HTTP endpoint. Must be `https`, or `http` to a loopback host, alongside a live token.
    pub apm_url: &'a str,
    /// The ingest token. Empty turns span export off, so a value read straight
    /// from a config file needs no `Option` around it. Surrounding whitespace
    /// is trimmed first, so a token read from a secret file works with the
    /// file's trailing newline, and a blank one counts as empty.
    pub apm_token: &'a str,
}

/// Installs the global subscriber, the OTLP span pipeline, and the panic hook
/// that flushes it.
///
/// An empty `apm_token` turns span export off. The provider is then built with
/// no exporter, so a service nobody has configured drops its spans instead of
/// shipping them somewhere, and instead of pretty-printing every one to stdout.
/// Logs still go to stderr. There is no `Option` in the signature because the
/// empty string is already the off switch.
///
/// A live token over a non-`https` `apm_url` returns an error, unless it is loopback `http`
/// with no `HTTP_PROXY` or `ALL_PROXY` set. Nothing has been sent by the time it is raised,
/// so the token never reaches the wire. Only those variables are checked: where reqwest's
/// `system-proxy` feature is on, a macOS or Windows system proxy still receives the token.
///
/// A token that cannot be an HTTP header value, such as one with a newline
/// inside it, also returns an error. The exporter drops a header it cannot
/// encode without a word, and every span would then ship with no
/// `Authorization` at all.
pub fn setup_apm_tracing(config: ApmConfig<'_>) -> Result<TracingGuard> {
    let ApmConfig {
        service_name,
        log_level,
        log_directives,
        log_format,
        apm_url,
        ..
    } = config;
    let apm_token = config.apm_token.trim();
    anyhow::ensure!(
        apm_token.is_empty() || is_https(apm_url) || is_loopback_http(apm_url),
        "apm_url must be an https endpoint, or a loopback http one, when an apm_token \
         is set: cleartext would put the token on the wire"
    );
    if !apm_token.is_empty()
        && !is_https(apm_url)
        && let Some(proxy_var) = proxy_var(|name| std::env::var_os(name))
    {
        anyhow::bail!(
            "apm_url is loopback http but {proxy_var} is set: the exporter would send \
             the token to that proxy in cleartext"
        );
    }
    let authorization = format!("Bearer {apm_token}");
    anyhow::ensure!(
        http::HeaderValue::from_str(&authorization).is_ok(),
        "apm_token is not a valid HTTP header value, so the exporter would drop \
         the Authorization header and send spans unauthenticated"
    );

    let _guard = build_tracing_registry(log_level, log_directives, log_format, std::io::stderr)?
        .set_default();

    let otel_tracer_provider = SdkTracerProvider::builder().with_resource(
        Resource::builder()
            .with_attribute(KeyValue::new("service.name", service_name.to_string()))
            .build(),
    );
    let apm_disabled = apm_token.is_empty();
    let otel_tracer_provider = if apm_disabled {
        otel_tracer_provider
    } else {
        // `with_headers` url-decodes each value, so every `%` is escaped to put
        // on the wire exactly the value the header check above approved.
        let escaped = authorization.replace('%', "%25");
        let otlp_exporter = opentelemetry_otlp::SpanExporter::builder()
            .with_http()
            .with_headers([("Authorization".to_string(), escaped)].into())
            .with_endpoint(apm_url)
            .with_timeout(std::time::Duration::from_secs(3))
            .build()?;
        otel_tracer_provider.with_batch_exporter(otlp_exporter)
    };
    let otel_tracer_provider = otel_tracer_provider.build();
    let logger = build_tracing_registry(log_level, log_directives, log_format, std::io::stderr)?
        .with(build_span_export_layer(
            otel_tracer_provider.tracer(service_name.to_string()),
        ));

    tracing::subscriber::set_global_default(logger)?;
    // This goes after the subscriber is installed, never before. If
    // `set_global_default` fails, an already-installed hook would hold the
    // provider and its batch exporter for the life of the process.
    install_flush_on_panic(otel_tracer_provider.clone());

    if apm_disabled {
        // Say it once at startup. A service with an empty token looks healthy
        // but ships no traces, and there is nothing else for an on-call
        // engineer to tell it apart by.
        tracing::warn!("APM span export disabled: apm_token is empty, no traces are sent");
    }

    Ok(TracingGuard(otel_tracer_provider))
}

/// Flushes the batch on the panic path, where `Drop` does not run.
///
/// `marinade-service`'s `install_panic_exit_hook` ends the process with
/// `process::exit`, which runs no destructors, so a crashing thread would lose
/// exactly the buffered spans that explain the crash. This hook holds the
/// provider and chains whatever hook was installed before it. It neither logs
/// nor exits, so it composes with a hook that does in either installation
/// order, and a consumer has no wiring call to forget.
///
/// It flushes on every panic, caught or not. A Marinade service installs
/// `install_panic_exit_hook`, which turns every panic into an exit, so this is
/// one flush on the way out. A service that lets panics be caught pays a
/// blocking flush for each, which a slow collector can stretch to the SDK's
/// five-second limit.
fn install_flush_on_panic(provider: SdkTracerProvider) {
    let previous = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        if let Err(err) = provider.force_flush() {
            eprintln!("failed to flush tracing on exit: {err}");
        }
        previous(info);
    }));
}

/// URL schemes are case-insensitive, so `HTTPS://` is the same endpoint as
/// `https://`.
fn is_https(apm_url: &str) -> bool {
    apm_url
        .get(..8)
        .is_some_and(|scheme| scheme.eq_ignore_ascii_case("https://"))
}

/// The first set variable reqwest takes an `http` proxy from; `NO_PROXY` is not consulted.
fn proxy_var(env: impl Fn(&str) -> Option<std::ffi::OsString>) -> Option<&'static str> {
    ["HTTP_PROXY", "http_proxy", "ALL_PROXY", "all_proxy"]
        .into_iter()
        .find(|name| env(name).is_some_and(|value| !value.is_empty()))
}

/// `http://` to `localhost` or a loopback IP, where the token never leaves the host.
fn is_loopback_http(apm_url: &str) -> bool {
    let Ok(uri) = apm_url.parse::<http::Uri>() else {
        return false;
    };
    let Some(authority) = uri.authority() else {
        return false;
    };
    let host = authority.host();
    // http::Uri takes `[::1].evil.example` as host `[::1]`; only a port may follow the host.
    let after_host = authority.as_str().strip_prefix(host);
    uri.scheme() == Some(&http::uri::Scheme::HTTP)
        && after_host.is_some_and(|rest| rest.is_empty() || authority.port().is_some())
        && (host.eq_ignore_ascii_case("localhost")
            || host
                .trim_start_matches('[')
                .trim_end_matches(']')
                .parse::<std::net::IpAddr>()
                .is_ok_and(|ip| ip.is_loopback()))
}

fn build_span_export_layer<S>(tracer: SdkTracer) -> impl Layer<S>
where
    S: Subscriber + for<'a> LookupSpan<'a>,
{
    tracing_opentelemetry::layer()
        .with_tracked_inactivity(true)
        .with_threads(true)
        .with_tracer(tracer)
        .with_filter(tracing_subscriber::filter::filter_fn(|metadata| {
            // The exporter is here for spans. Events are dropped as a rule,
            // because one span can carry thousands of them, except at WARN and
            // above so that a trace of a failed request still carries the error
            // that failed it.
            //
            // This catches less than it looks like it does.
            // `tracing-opentelemetry` attaches an event to the span it is
            // inside and drops one that is in no span at all, and a span only
            // ships once it closes. So an `error!` from a bare `tokio::spawn`,
            // including the one in a panic hook, stays a stderr-only line. The
            // log shipper carries those, not the trace.
            metadata.is_span() || *metadata.level() <= tracing::Level::WARN
        }))
}

fn build_tracing_registry<W>(
    log_level: &str,
    log_directives: &str,
    log_format: LogFormat,
    writer: W,
) -> Result<impl Subscriber + for<'a> LookupSpan<'a>>
where
    W: for<'w> MakeWriter<'w> + Send + Sync + 'static,
{
    let base = Registry::default()
        .with(build_filter(log_level, log_directives)?)
        .with(tracing_error::ErrorLayer::default())
        .with(build_fmt_layer(log_format, writer));
    Ok(base)
}

fn build_filter(log_level: &str, log_directives: &str) -> Result<EnvFilter> {
    let mut level = LevelFilter::from_str(log_level)?;
    let mut targets = Vec::new();
    for directive in log_directives
        .split(',')
        .map(str::trim)
        .filter(|directive| !directive.is_empty())
    {
        match LevelFilter::from_str(directive) {
            Ok(bare) => level = bare,
            Err(_) => targets.push(
                directive
                    .parse()
                    .with_context(|| format!("log directive `{directive}` does not parse"))?,
            ),
        }
    }
    Ok(targets.into_iter().fold(
        EnvFilter::default().add_directive(level.into()),
        EnvFilter::add_directive,
    ))
}

fn build_fmt_layer<S, W>(log_format: LogFormat, writer: W) -> Box<dyn Layer<S> + Send + Sync>
where
    S: Subscriber + for<'a> LookupSpan<'a>,
    W: for<'w> MakeWriter<'w> + Send + Sync + 'static,
{
    let layer = fmt::layer()
        .with_writer(writer)
        .with_target(true)
        .with_file(true)
        .with_line_number(true)
        .with_thread_names(true);
    match log_format {
        LogFormat::Plain => layer.with_ansi(false).boxed(),
        LogFormat::Pretty => layer.with_ansi(true).boxed(),
        LogFormat::Json => layer.with_ansi(false).json().boxed(),
    }
}

#[cfg(test)]
mod lib_test;

/// `cargo test --doc` compiles the Rust snippets in the README, so a snippet a
/// reader could not paste fails the build before it reaches them.
#[cfg(doctest)]
#[doc = include_str!("../README.md")]
pub struct ReadmeSnippets;
