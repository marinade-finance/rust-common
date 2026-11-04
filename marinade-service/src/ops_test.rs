use std::panic::AssertUnwindSafe;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use axum::body::{Body, to_bytes};
use axum::http::header::CONTENT_TYPE;
use axum::http::{Request, StatusCode};
use metrics_exporter_prometheus::{PrometheusBuilder, PrometheusHandle};
use tower::ServiceExt;
use tracing::instrument::WithSubscriber;

use crate::health::{HealthRegistry, SystemHealth};
use crate::ops::{
    DEFAULT_LISTEN, OpsConfig, PROBE_TIMEOUT, install_metrics, ops_router, run_probe, serve_ops,
};
use crate::test_log::Captured;

fn local_handle() -> PrometheusHandle {
    PrometheusBuilder::new().build_recorder().handle()
}

async fn get(
    registry: &Arc<HealthRegistry>,
    handle: PrometheusHandle,
    path: &str,
) -> (StatusCode, String, String) {
    let response = ops_router(Arc::clone(registry), handle)
        .oneshot(Request::get(path).body(Body::empty()).unwrap())
        .await
        .unwrap();
    let status = response.status();
    let content_type = response
        .headers()
        .get(CONTENT_TYPE)
        .map(|value| value.to_str().unwrap().to_string())
        .unwrap_or_default();
    let body = to_bytes(response.into_body(), usize::MAX).await.unwrap();
    (
        status,
        content_type,
        String::from_utf8(body.to_vec()).unwrap(),
    )
}

#[tokio::test]
async fn healthz_answers_200_with_no_body_even_when_a_critical_component_is_down() {
    let registry = Arc::new(HealthRegistry::new("1.2.3".to_string()));
    registry.register("database", true).mark_unhealthy();

    let (status, _, body) = get(&registry, local_handle(), "/healthz").await;

    assert_eq!(status, StatusCode::OK);
    assert_eq!(body, "");
}

#[tokio::test]
async fn readyz_follows_the_critical_components() {
    let registry = Arc::new(HealthRegistry::new("1.2.3".to_string()));
    let database = registry.register("database", true);
    database.mark_unhealthy();

    let (status, content_type, body) = get(&registry, local_handle(), "/readyz").await;
    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE);
    assert_eq!(content_type, "application/json");
    let health: SystemHealth = serde_json::from_str(&body).unwrap();
    assert_eq!(health.version, "1.2.3");
    assert_eq!(
        serde_json::to_value(&health.components).unwrap(),
        serde_json::json!({ "database": "unhealthy" })
    );

    database.mark_healthy();
    let (status, _, body) = get(&registry, local_handle(), "/readyz").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        serde_json::from_str::<serde_json::Value>(&body).unwrap()["status"],
        "healthy"
    );
}

#[tokio::test]
async fn readyz_is_503_before_anything_critical_is_registered() {
    let registry = Arc::new(HealthRegistry::new("1.2.3".to_string()));

    let (status, _, _) = get(&registry, local_handle(), "/readyz").await;

    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE);
}

#[tokio::test]
async fn metrics_renders_what_the_recorder_holds() {
    let registry = Arc::new(HealthRegistry::new("1.2.3".to_string()));
    let recorder = PrometheusBuilder::new().build_recorder();
    let handle = recorder.handle();
    metrics::with_local_recorder(&recorder, || {
        metrics::counter!("svc_events_total", "kind" => "sweep").increment(2);
    });

    let (status, content_type, body) = get(&registry, handle, "/metrics").await;

    assert_eq!(status, StatusCode::OK);
    assert_eq!(content_type, "text/plain; version=0.0.4");
    assert!(
        body.lines()
            .any(|line| line == "svc_events_total{kind=\"sweep\"} 2"),
        "{body}"
    );
}

#[test]
fn install_metrics_needs_no_runtime_and_records_build_info_under_a_prometheus_safe_prefix() {
    let registry = Arc::new(HealthRegistry::new("1.2.3".to_string()));
    let (handle, upkeep) = install_metrics("my-svc", "1.2.3").unwrap();

    let runtime = tokio::runtime::Runtime::new().unwrap();
    let body = runtime.block_on(async {
        let upkeep = tokio::spawn(upkeep);
        let (_, _, body) = get(&registry, handle, "/metrics").await;
        upkeep.abort();
        body
    });

    assert!(
        body.lines()
            .any(|line| line == "my_svc_build_info{version=\"1.2.3\"} 1"),
        "{body}"
    );
    assert!(install_metrics("my-svc", "1.2.3").is_err());
}

#[test]
fn ops_config_defaults_to_port_9000_and_refuses_unknown_keys() {
    let config: OpsConfig = serde_json::from_str("{}").unwrap();
    assert_eq!(config.listen, DEFAULT_LISTEN);
    assert_eq!(DEFAULT_LISTEN.to_string(), "0.0.0.0:9000");
    assert_eq!(OpsConfig::default().listen, DEFAULT_LISTEN);

    let listen: OpsConfig = serde_json::from_str(r#"{"listen":"127.0.0.1:9100"}"#).unwrap();
    assert_eq!(listen.listen.to_string(), "127.0.0.1:9100");

    assert!(serde_json::from_str::<OpsConfig>(r#"{"port":9000}"#).is_err());
}

#[tokio::test]
async fn serve_ops_names_the_address_it_cannot_bind() {
    let taken = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let config = OpsConfig {
        listen: taken.local_addr().unwrap(),
    };
    let registry = Arc::new(HealthRegistry::new("1.2.3".to_string()));

    let error = serve_ops(
        &config,
        ops_router(registry, local_handle()),
        std::future::pending(),
    )
    .await
    .unwrap_err();

    assert!(
        format!("{error:#}").contains(&config.listen.to_string()),
        "{error:#}"
    );
}

#[tokio::test]
async fn serve_ops_returns_once_shutdown_resolves() {
    let config = OpsConfig {
        listen: "127.0.0.1:0".parse().unwrap(),
    };
    let registry = Arc::new(HealthRegistry::new("1.2.3".to_string()));

    tokio::time::timeout(
        Duration::from_secs(5),
        serve_ops(&config, ops_router(registry, local_handle()), async {}),
    )
    .await
    .expect("serve_ops did not return after shutdown")
    .unwrap();
}

#[tokio::test(start_paused = true)]
async fn a_failing_probe_marks_unhealthy_and_a_passing_one_restores_it() {
    let registry = HealthRegistry::new("1.2.3".to_string());
    let handle = registry.register("rpc", true);
    let calls = Arc::new(AtomicUsize::new(0));
    let counter = Arc::clone(&calls);

    let task = tokio::spawn(run_probe(
        handle,
        Duration::from_secs(10),
        PROBE_TIMEOUT,
        move || {
            let call = counter.fetch_add(1, Ordering::SeqCst);
            async move {
                if call == 0 {
                    Err("connection refused")
                } else {
                    Ok(())
                }
            }
        },
    ));

    tokio::time::sleep(Duration::from_secs(1)).await;
    assert_eq!(calls.load(Ordering::SeqCst), 1);
    assert!(!registry.is_component_healthy("rpc"));

    tokio::time::sleep(Duration::from_secs(10)).await;
    assert_eq!(calls.load(Ordering::SeqCst), 2);
    assert!(registry.is_component_healthy("rpc"));

    task.abort();
}

#[tokio::test(start_paused = true)]
async fn a_component_is_not_ready_until_its_first_probe_passes() {
    let registry = HealthRegistry::new("1.2.3".to_string());
    let handle = registry.register("database", true);

    let task = tokio::spawn(run_probe(
        handle,
        Duration::from_secs(10),
        PROBE_TIMEOUT,
        || async {
            tokio::time::sleep(Duration::from_secs(1)).await;
            Ok::<(), String>(())
        },
    ));
    assert!(!registry.is_component_healthy("database"));

    tokio::time::sleep(Duration::from_millis(500)).await;
    assert!(!registry.is_component_healthy("database"));

    tokio::time::sleep(Duration::from_secs(1)).await;
    assert!(registry.is_component_healthy("database"));

    task.abort();
}

#[tokio::test]
async fn a_zero_interval_panics_in_the_caller_and_leaves_the_component_alone() {
    let registry = HealthRegistry::new("1.2.3".to_string());
    let handle = registry.register("database", true);
    handle.mark_healthy();

    let built = std::panic::catch_unwind(AssertUnwindSafe(|| {
        run_probe(handle, Duration::ZERO, PROBE_TIMEOUT, || async {
            Ok::<(), String>(())
        })
    }));

    assert!(built.is_err());
    assert!(registry.is_component_healthy("database"));
}

#[tokio::test(start_paused = true)]
async fn the_timeout_is_the_callers() {
    let registry = HealthRegistry::new("1.2.3".to_string());
    let handle = registry.register("database", true);
    let calls = Arc::new(AtomicUsize::new(0));
    let counter = Arc::clone(&calls);

    let task = tokio::spawn(run_probe(
        handle,
        Duration::from_secs(10),
        Duration::from_secs(1),
        move || {
            let call = counter.fetch_add(1, Ordering::SeqCst);
            async move {
                if call > 0 {
                    std::future::pending::<()>().await;
                }
                Ok::<(), String>(())
            }
        },
    ));

    tokio::time::sleep(Duration::from_millis(100)).await;
    assert!(registry.is_component_healthy("database"));

    tokio::time::sleep(Duration::from_millis(10_400)).await;
    assert_eq!(calls.load(Ordering::SeqCst), 2);
    assert!(registry.is_component_healthy("database"));

    tokio::time::sleep(Duration::from_secs(1)).await;
    assert!(!registry.is_component_healthy("database"));

    task.abort();
}

#[tokio::test(start_paused = true)]
async fn a_probe_that_hangs_times_out_and_the_next_one_still_runs() {
    let registry = HealthRegistry::new("1.2.3".to_string());
    let handle = registry.register("database", true);
    let calls = Arc::new(AtomicUsize::new(0));
    let counter = Arc::clone(&calls);

    let task = tokio::spawn(run_probe(
        handle,
        Duration::from_secs(10),
        PROBE_TIMEOUT,
        move || {
            let call = counter.fetch_add(1, Ordering::SeqCst);
            async move {
                if call == 0 {
                    std::future::pending::<()>().await;
                }
                Ok::<(), String>(())
            }
        },
    ));

    tokio::time::sleep(Duration::from_secs(4)).await;
    assert_eq!(calls.load(Ordering::SeqCst), 1);
    assert!(!registry.is_component_healthy("database"));

    tokio::time::sleep(Duration::from_secs(10)).await;
    assert_eq!(calls.load(Ordering::SeqCst), 2);
    assert!(registry.is_component_healthy("database"));

    task.abort();
}

#[tokio::test(start_paused = true)]
async fn an_outage_logs_one_warn_per_failure_text_and_one_info_on_recovery() {
    let registry = HealthRegistry::new("1.2.3".to_string());
    let handle = registry.register("database", true);
    let calls = Arc::new(AtomicUsize::new(0));
    let counter = Arc::clone(&calls);
    let captured = Captured::default();

    let probe = run_probe(handle, Duration::from_secs(1), PROBE_TIMEOUT, move || {
        let call = counter.fetch_add(1, Ordering::SeqCst);
        async move {
            match call {
                0 | 1 => Err("a".to_string()),
                2 => Err("b".to_string()),
                _ => Ok(()),
            }
        }
    });
    let task = tokio::spawn(probe.with_subscriber(captured.dispatch()));

    tokio::time::sleep(Duration::from_millis(4_500)).await;
    assert_eq!(calls.load(Ordering::SeqCst), 5);
    assert!(registry.is_component_healthy("database"));

    let warns = captured.lines_with("WARN");
    assert_eq!(warns.len(), 2, "{warns:?}");
    assert!(
        warns[0].contains("failure=a") && warns[0].contains("database"),
        "{warns:?}"
    );
    assert!(
        warns[1].contains("failure=b") && warns[1].contains("database"),
        "{warns:?}"
    );
    let infos = captured.lines_with("INFO");
    assert_eq!(infos.len(), 1, "{infos:?}");
    assert!(infos[0].contains("Readiness probe recovered"), "{infos:?}");
    assert!(captured.lines_with("ERROR").is_empty());

    task.abort();
}

#[tokio::test(start_paused = true)]
async fn a_timeout_counts_as_a_failure_text() {
    let registry = HealthRegistry::new("1.2.3".to_string());
    let handle = registry.register("database", true);
    let calls = Arc::new(AtomicUsize::new(0));
    let counter = Arc::clone(&calls);
    let captured = Captured::default();

    let probe = run_probe(
        handle,
        Duration::from_secs(10),
        Duration::from_secs(1),
        move || {
            let call = counter.fetch_add(1, Ordering::SeqCst);
            async move {
                if call > 0 {
                    std::future::pending::<()>().await;
                }
                Err::<(), String>("a".to_string())
            }
        },
    );
    let task = tokio::spawn(probe.with_subscriber(captured.dispatch()));

    tokio::time::sleep(Duration::from_secs(25)).await;
    assert_eq!(calls.load(Ordering::SeqCst), 3);
    assert!(!registry.is_component_healthy("database"));

    let warns = captured.lines_with("WARN");
    assert_eq!(warns.len(), 2, "{warns:?}");
    assert!(warns[0].contains("failure=a"), "{warns:?}");
    assert!(warns[1].contains("timed out after 1s"), "{warns:?}");

    task.abort();
}

#[tokio::test]
async fn readyz_is_503_after_drain_with_a_healthy_component() {
    let registry = Arc::new(HealthRegistry::new("1.2.3".to_string()));
    registry.register("database", true).mark_healthy();

    let (status, _, _) = get(&registry, local_handle(), "/readyz").await;
    assert_eq!(status, StatusCode::OK);

    registry.drain();
    let (status, _, body) = get(&registry, local_handle(), "/readyz").await;
    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE);
    let health: serde_json::Value = serde_json::from_str(&body).unwrap();
    assert_eq!(health["status"], "unhealthy");
    assert_eq!(health["components"]["database"], "healthy");

    let (status, _, _) = get(&registry, local_handle(), "/healthz").await;
    assert_eq!(status, StatusCode::OK);
}

#[tokio::test(start_paused = true)]
async fn a_failure_logs_the_whole_error_chain() {
    let registry = HealthRegistry::new("1.2.3".to_string());
    let handle = registry.register("database", true);
    let captured = Captured::default();

    let probe = run_probe(handle, Duration::from_secs(10), PROBE_TIMEOUT, || async {
        Err::<(), _>(anyhow::anyhow!("connection refused").context("error connecting to server"))
    });
    let task = tokio::spawn(probe.with_subscriber(captured.dispatch()));

    tokio::time::sleep(Duration::from_millis(100)).await;
    let warns = captured.lines_with("WARN");
    assert_eq!(warns.len(), 1, "{warns:?}");
    assert!(
        warns[0].contains("error connecting to server: connection refused"),
        "{warns:?}"
    );

    task.abort();
}
