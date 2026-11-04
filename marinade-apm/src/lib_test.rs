use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Mutex, PoisonError};

use opentelemetry::trace::{Tracer, TracerProvider};
use opentelemetry_sdk::trace::{InMemorySpanExporter, SdkTracerProvider};
use tracing_subscriber::prelude::*;

use std::io::Write;
use std::sync::Arc;

use tracing_subscriber::filter::LevelFilter;
use tracing_subscriber::fmt::MakeWriter;

use crate::{
    ApmConfig, LogFormat, TracingGuard, build_filter, build_span_export_layer,
    build_tracing_registry, install_flush_on_panic, proxy_var, setup_apm_tracing,
};

/// An in-memory stderr, so a test reads exactly the lines its subscriber wrote.
#[derive(Clone, Default)]
struct Captured(Arc<Mutex<Vec<u8>>>);

impl Captured {
    fn text(&self) -> String {
        String::from_utf8(self.0.lock().unwrap().clone()).unwrap()
    }
}

impl Write for Captured {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

impl<'a> MakeWriter<'a> for Captured {
    type Writer = Captured;

    fn make_writer(&'a self) -> Self::Writer {
        self.clone()
    }
}

/// The panic hook is process-global, so the two tests that swap it take turns.
/// A failed assertion poisons this and the other test would fail on the lock
/// rather than on its own assertion, which is why the poison is stepped over.
static PANIC_HOOK: Mutex<()> = Mutex::new(());

/// An APM-disabled starting point, so a test names only the field it is about.
fn base_config() -> ApmConfig<'static> {
    ApmConfig {
        service_name: "marinade-apm-test",
        log_level: "info",
        log_directives: "",
        log_format: LogFormat::Plain,
        apm_url: "",
        apm_token: "",
    }
}

/// The guard flushes from `Drop`, so a normal scope exit exports the batch with
/// no explicit call, whether that is `main` returning or an early `?` unwinding
/// past it. `the_panic_hook_flushes_the_batch_it_holds_before_chaining` proves
/// the same for the crash path. This test holds the provider as well as the
/// guard, for the reason that one does: an `InMemorySpanExporter` drops what it
/// has when its last provider handle does, and the guard's handle is the one
/// this test means to drop.
#[test]
fn dropping_the_guard_flushes_the_batch_it_holds() {
    let exporter = InMemorySpanExporter::default();
    let provider = SdkTracerProvider::builder()
        .with_batch_exporter(exporter.clone())
        .build();
    provider.tracer("drop-flush-test").in_span("a-span", |_| {});
    assert!(
        exporter
            .get_finished_spans()
            .expect("the exporter reads")
            .is_empty(),
        "the batch is still buffered before the drop"
    );

    drop(TracingGuard(provider.clone()));

    assert_eq!(
        exporter
            .get_finished_spans()
            .expect("the exporter reads")
            .len(),
        1,
        "dropping the guard did not flush the batch"
    );
}

/// An empty `apm_token` is the off switch. No exporter is installed and setup
/// still succeeds, so a service with no APM configured needs no `Option`
/// anywhere.
///
/// Only one test can install the global subscriber, because a second call would
/// fail. This is deliberately that test, so it also asserts the hook setup
/// leaves behind rather than spending a second successful setup on it.
#[tokio::test]
async fn an_empty_token_disables_span_export_and_leaves_a_chaining_hook() {
    static PREVIOUS_HOOK_RAN: AtomicBool = AtomicBool::new(false);
    let _turn = PANIC_HOOK.lock().unwrap_or_else(PoisonError::into_inner);
    let installed_before_setup = std::panic::take_hook();
    std::panic::set_hook(Box::new(|_| {
        PREVIOUS_HOOK_RAN.store(true, Ordering::SeqCst)
    }));

    let guard = setup_apm_tracing(base_config()).expect("setup with an empty token");

    tracing::info_span!("apm-test-span").in_scope(|| tracing::info!("emitted inside a span"));

    // Setup's hook neither logs nor exits, so a caught panic shows that it ran
    // and handed on to the hook already there. That is what lets it compose with
    // a hook that does exit, whichever order the two go in.
    assert!(std::panic::catch_unwind(|| panic!("a worker exploded")).is_err());
    assert!(
        PREVIOUS_HOOK_RAN.load(Ordering::SeqCst),
        "the hook installed before setup did not run"
    );

    std::panic::set_hook(installed_before_setup);
    drop(guard);
}

/// The hook's whole job: a span still sitting in the batch reaches the exporter
/// because the process panicked, on the path where `Drop` never runs. This test
/// holds the provider alongside the hook for the same reason
/// `dropping_the_guard_flushes_the_batch_it_holds` holds it alongside the
/// guard.
///
/// It flushes before handing the panic on. That is the half of the composition
/// with `marinade-service`'s `install_panic_exit_hook` only this crate can
/// assert: that hook ends the process with `process::exit`, so in a service
/// which installed it first it is the `previous` here and nothing after it
/// runs. Reading the exporter from inside `previous` reads it at the moment
/// that exit would be reached. The other installation order asserts itself,
/// since the exit hook chains before it exits, so it reaches this hook and what
/// this hook then does is what the count below measures.
#[test]
fn the_panic_hook_flushes_the_batch_it_holds_before_chaining() {
    static SPANS_AT_THE_PREVIOUS_HOOK: AtomicUsize = AtomicUsize::new(0);
    let _turn = PANIC_HOOK.lock().unwrap_or_else(PoisonError::into_inner);
    let exporter = InMemorySpanExporter::default();
    let provider = SdkTracerProvider::builder()
        .with_batch_exporter(exporter.clone())
        .build();
    provider
        .tracer("flush-on-panic-test")
        .in_span("a-span", |_| {});
    assert!(
        exporter
            .get_finished_spans()
            .expect("the exporter reads")
            .is_empty(),
        "the batch is still buffered before the panic"
    );

    let installed_before = std::panic::take_hook();
    let exporter_as_previous_sees_it = exporter.clone();
    std::panic::set_hook(Box::new(move |_| {
        SPANS_AT_THE_PREVIOUS_HOOK.store(
            exporter_as_previous_sees_it
                .get_finished_spans()
                .expect("the exporter reads")
                .len(),
            Ordering::SeqCst,
        );
    }));
    install_flush_on_panic(provider.clone());
    assert!(std::panic::catch_unwind(|| panic!("a worker exploded")).is_err());
    std::panic::set_hook(installed_before);

    assert_eq!(
        SPANS_AT_THE_PREVIOUS_HOOK.load(Ordering::SeqCst),
        1,
        "the batch had not reached the exporter when the previous hook was handed \
         the panic, so a hook that exits there loses it"
    );
}

#[test]
fn an_unparseable_log_level_is_an_error() {
    let config = ApmConfig {
        log_level: "shouting",
        ..base_config()
    };

    let Err(err) = setup_apm_tracing(config) else {
        panic!("'shouting' is not a log level");
    };

    assert!(err.to_string().to_lowercase().contains("level"), "{err}");
}

/// A token over a cleartext endpoint is refused before anything is built, so the
/// credential never reaches the wire.
#[test]
fn a_token_over_a_cleartext_url_is_rejected() {
    let config = ApmConfig {
        apm_url: "http://apm.example.com/v1/traces",
        apm_token: "an-apm-token",
        ..base_config()
    };

    let Err(err) = setup_apm_tracing(config) else {
        panic!("http carries the token in cleartext");
    };

    assert!(err.to_string().contains("https"), "{err}");
}

/// opentelemetry-otlp drops a header it cannot encode and says nothing, so a
/// token with a newline inside would ship every span with no `Authorization`.
/// Setup refuses it instead.
#[test]
fn a_token_that_cannot_be_a_header_value_is_rejected() {
    let config = ApmConfig {
        apm_url: "https://apm.example.com/v1/traces",
        apm_token: "an-apm\ntoken",
        ..base_config()
    };

    let Err(err) = setup_apm_tracing(config) else {
        panic!("a newline is not a header character");
    };

    assert!(err.to_string().contains("header value"), "{err}");
}

/// A token read from a secret file arrives with the file's trailing newline.
/// What fails here is the setup that follows the header check, and that is the
/// assertion: the trimmed token passed it.
#[test]
fn a_token_is_trimmed_before_it_is_checked() {
    let config = ApmConfig {
        log_level: "shouting",
        apm_url: "https://apm.example.com/v1/traces",
        apm_token: "an-apm-token\n",
        ..base_config()
    };

    let Err(err) = setup_apm_tracing(config) else {
        panic!("'shouting' is not a log level");
    };

    assert!(err.to_string().to_lowercase().contains("level"), "{err}");
}

/// A token that is only whitespace trims to empty, which turns span export
/// off, so a cleartext endpoint beside it is not refused. What fails here is
/// the setup that follows the check, and that is the assertion: the https gate
/// passed.
#[test]
fn a_blank_token_over_a_cleartext_url_counts_as_empty() {
    let config = ApmConfig {
        log_level: "shouting",
        apm_url: "http://apm.example.com/v1/traces",
        apm_token: " \n",
        ..base_config()
    };

    let Err(err) = setup_apm_tracing(config) else {
        panic!("'shouting' is not a log level");
    };

    assert!(err.to_string().to_lowercase().contains("level"), "{err}");
}

/// The scheme is matched case-insensitively, the way URL schemes are compared
/// everywhere else, so a spelling that is genuinely encrypted is not refused.
/// What fails here is the setup that follows the check, and that is the
/// assertion: the https gate passed.
#[test]
fn an_uppercase_https_scheme_passes_the_cleartext_gate() {
    let config = ApmConfig {
        log_level: "shouting",
        apm_url: "HTTPS://apm.example.com/v1/traces",
        apm_token: "an-apm-token",
        ..base_config()
    };

    let Err(err) = setup_apm_tracing(config) else {
        panic!("'shouting' is not a log level");
    };

    assert!(err.to_string().to_lowercase().contains("level"), "{err}");
}

/// A loopback collector keeps the token on the host, so `http` passes the gate. What fails
/// here is the setup that follows the check, and that is the assertion: the gate passed.
#[test]
fn a_token_over_loopback_http_passes_the_cleartext_gate() {
    for apm_url in [
        "http://127.0.0.1:4318/v1/traces",
        "http://localhost/v1/traces",
        "HTTP://[::1]:4318/v1/traces",
        "http://LOCALHOST:4318",
        "http://127.0.0.2:4318/v1/traces",
    ] {
        let config = ApmConfig {
            log_level: "shouting",
            apm_url,
            apm_token: "an-apm-token",
            ..base_config()
        };

        let Err(err) = setup_apm_tracing(config) else {
            panic!("'shouting' is not a log level");
        };

        assert!(
            err.to_string().to_lowercase().contains("level"),
            "{apm_url}: {err}"
        );
    }
}

#[test]
fn a_proxy_variable_is_found_and_an_empty_one_is_not() {
    let only = |set: &'static str, value: &'static str| {
        move |name: &str| (name == set).then(|| value.into())
    };

    assert_eq!(proxy_var(|_| None), None);
    assert_eq!(proxy_var(only("HTTP_PROXY", "")), None);
    assert_eq!(proxy_var(only("NO_PROXY", "localhost")), None);
    for name in ["HTTP_PROXY", "http_proxy", "ALL_PROXY", "all_proxy"] {
        assert_eq!(proxy_var(only(name, "http://proxy:3128")), Some(name));
    }
}

#[test]
fn a_token_over_remote_http_is_still_rejected() {
    for apm_url in [
        "http://localhost.example.com/v1/traces",
        "http://127.0.0.1.nip.io/v1/traces",
        "http://10.0.0.1:4318/v1/traces",
        "http://localhost@evil.example/v1/traces",
        "http://[::1].evil.example/v1/traces",
        "ftp://localhost/v1/traces",
        "http://[::2]:4318/v1/traces",
        "http://localhost:notaport/v1/traces",
    ] {
        let config = ApmConfig {
            apm_url,
            apm_token: "an-apm-token",
            ..base_config()
        };

        let Err(err) = setup_apm_tracing(config) else {
            panic!("{apm_url} carries the token in cleartext off the host");
        };

        assert!(err.to_string().contains("https"), "{apm_url}: {err}");
    }
}

/// The live exporter branch, which every other case here steps around. A token
/// over `https` reaches it, and the endpoint it builds with is `apm_url`. An
/// unparseable URL is what asserts that, because the OTLP builder falls back to
/// a localhost default and succeeds when it is given no endpoint at all. The
/// failure is raised rather than degraded into a provider that exports nowhere.
///
/// An error is also the only outcome this binary has room for. A success would
/// spend `set_global_default`, the one-shot that
/// `an_empty_token_disables_span_export_and_leaves_a_chaining_hook` holds.
#[test]
fn an_unparseable_apm_url_is_an_error_from_the_exporter() {
    let config = ApmConfig {
        apm_url: "https://apm example.com/v1/traces",
        apm_token: "an-apm-token",
        ..base_config()
    };

    let Err(err) = setup_apm_tracing(config) else {
        panic!("a space is not a URI character");
    };

    assert!(
        err.to_string().to_lowercase().contains("invalid uri"),
        "{err}"
    );
}

/// What the export filter is for, asserted through the registry and the layer
/// `setup_apm_tracing` builds rather than through a restatement of the
/// predicate. The span ships, and of the events inside it only WARN and above
/// ride along, so a failed request carries the error that failed it and the
/// collector is not billed for the thousands of INFO lines around it.
///
/// Only the exporter is swapped and the subscriber is thread-local, so this
/// spends none of the one global install
/// `an_empty_token_disables_span_export_and_leaves_a_chaining_hook` holds.
#[test]
fn a_span_exports_the_events_at_warn_and_above_and_no_others() {
    let exporter = InMemorySpanExporter::default();
    let provider = SdkTracerProvider::builder()
        .with_batch_exporter(exporter.clone())
        .build();
    let subscriber = build_tracing_registry("trace", "", LogFormat::Plain, std::io::sink)
        .expect("'trace' is a log level")
        .with(build_span_export_layer(provider.tracer("span-filter-test")));

    tracing::subscriber::with_default(subscriber, || {
        tracing::info_span!("a-span").in_scope(|| {
            tracing::error!("the request failed");
            tracing::warn!("the retry budget is nearly spent");
            tracing::info!("one of the thousands an INFO event costs");
        });
    });
    provider.force_flush().expect("the batch flushes");

    let exported = exporter.get_finished_spans().expect("the exporter reads");
    let [span] = exported.as_slice() else {
        panic!("one span closed, {} were exported", exported.len());
    };
    let levels: Vec<_> = span
        .events
        .iter()
        .flat_map(|event| &event.attributes)
        .filter(|attribute| attribute.key.as_str() == "level")
        .map(|attribute| attribute.value.as_str())
        .collect();

    assert_eq!(
        levels,
        ["ERROR", "WARN"],
        "the exported span carries the wrong events"
    );
}

#[test]
fn a_directive_opens_one_target_and_holds_the_rest_at_the_level() {
    let captured = Captured::default();
    let subscriber =
        build_tracing_registry("info", "chatty=debug, ", LogFormat::Plain, captured.clone())
            .expect("the directive parses");

    tracing::subscriber::with_default(subscriber, || {
        tracing::debug!(target: "chatty", "debug from the opened target");
        tracing::debug!(target: "quiet", "debug from another target");
        tracing::info!(target: "quiet", "info from another target");
    });

    let text = captured.text();
    assert!(text.contains("debug from the opened target"), "{text}");
    assert!(text.contains("info from another target"), "{text}");
    assert!(!text.contains("debug from another target"), "{text}");
}

#[test]
fn json_output_is_one_object_per_event() {
    let captured = Captured::default();
    let subscriber = build_tracing_registry("info", "", LogFormat::Json, captured.clone())
        .expect("'info' is a log level");

    tracing::subscriber::with_default(subscriber, || {
        tracing::info!(target: "svc", wallet_count = 3, "first");
        tracing::warn!(target: "svc", "second");
    });

    let events: Vec<serde_json::Value> = captured
        .text()
        .lines()
        .map(|line| serde_json::from_str(line).expect("each line is one JSON object"))
        .collect();
    let [first, second] = events.as_slice() else {
        panic!("two events were written, {} lines came out", events.len());
    };
    assert_eq!(first["level"], "INFO");
    assert_eq!(first["target"], "svc");
    assert_eq!(first["fields"]["message"], "first");
    assert_eq!(first["fields"]["wallet_count"], 3);
    assert_eq!(second["level"], "WARN");
}

#[test]
fn an_unparseable_directive_is_an_error_naming_it() {
    let Err(err) = build_filter("info", "fine=debug,broken=shouting") else {
        panic!("'shouting' is not a level");
    };

    assert!(format!("{err:#}").contains("broken=shouting"), "{err:#}");
}

#[test]
fn a_bare_level_in_the_directives_replaces_the_level() {
    let hint = |level: &str, directives: &str| {
        build_filter(level, directives)
            .unwrap()
            .max_level_hint()
            .unwrap()
    };

    assert_eq!(hint("info", "debug"), LevelFilter::DEBUG);
    assert_eq!(hint("debug", "hyper=warn,warn"), LevelFilter::WARN);
    assert_eq!(hint("error", "debug,warn"), LevelFilter::WARN);
    assert_eq!(hint("warn", "debug,hyper=trace"), LevelFilter::TRACE);
    assert!(build_filter("debug", "hyper=warn,tower_http").is_ok());
}

#[test]
fn a_log_format_parses_from_the_template_spelling() {
    assert_eq!("plain".parse::<LogFormat>().unwrap(), LogFormat::Plain);
    assert_eq!("pretty".parse::<LogFormat>().unwrap(), LogFormat::Pretty);
    assert_eq!("json".parse::<LogFormat>().unwrap(), LogFormat::Json);
    assert_eq!(LogFormat::default(), LogFormat::Plain);

    let err = "compact".parse::<LogFormat>().unwrap_err();
    assert!(err.to_string().contains("compact"), "{err}");
}

#[test]
fn pretty_output_carries_ansi_colour_and_plain_does_not() {
    for (format, coloured) in [(LogFormat::Pretty, true), (LogFormat::Plain, false)] {
        let captured = Captured::default();
        let subscriber = build_tracing_registry("info", "", format, captured.clone())
            .expect("'info' is a log level");

        tracing::subscriber::with_default(subscriber, || tracing::info!("one event"));

        let text = captured.text();
        assert!(text.contains("one event"), "{text}");
        assert_eq!(text.contains("\u{1b}["), coloured, "{format:?}: {text}");
    }
}
