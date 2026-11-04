//! The ops listener of a worker: one port where the orchestrator probes
//! `/healthz` and `/readyz` and the scraper reads `/metrics`.
//!
//! `/healthz` answers `200` with no body whenever the process can answer, and
//! never looks at a dependency, so a slow database cannot get a pod restarted.
//! `/readyz` answers `200` or `503` off [`HealthRegistry::get_readiness_health`]
//! with the [`SystemHealth`](crate::health::SystemHealth) as its JSON body.
//! These are the default probe paths of the platform's `mnde-app` chart. Its
//! probes default to the `http` port, so a worker that serves only this
//! listener, which [`OpsConfig`] defaults to `0.0.0.0:9000`, points them at
//! `metrics`.

use std::fmt::Display;
use std::future::Future;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::sync::Arc;
use std::time::Duration;

use anyhow::Context;
use axum::Json;
use axum::Router;
use axum::extract::State;
use axum::http::StatusCode;
use axum::http::header::CONTENT_TYPE;
use axum::response::IntoResponse;
use axum::routing::get;
use metrics_exporter_prometheus::{PrometheusBuilder, PrometheusHandle};
use serde::Deserialize;
use tokio::net::TcpListener;
use tokio::time::MissedTickBehavior;

use crate::health::{HealthHandle, HealthRegistry, HealthStatus};

pub const DEFAULT_LISTEN: SocketAddr = SocketAddr::new(IpAddr::V4(Ipv4Addr::UNSPECIFIED), 9000);

/// A default for [`run_probe`]'s timeout: how long one probe may run before it counts as failed.
pub const PROBE_TIMEOUT: Duration = Duration::from_secs(3);

/// Seconds, from 5 ms to 10 s, so request and RPC latencies of a worker land in
/// distinct buckets.
pub const DEFAULT_BUCKETS: &[f64] = &[
    0.005, 0.01, 0.025, 0.05, 0.1, 0.25, 0.5, 1.0, 2.5, 5.0, 10.0,
];

const PROMETHEUS_TEXT: &str = "text/plain; version=0.0.4";

/// How often recorded histogram samples are folded into their buckets, whether
/// or not anything scrapes `/metrics`.
pub const UPKEEP_INTERVAL: Duration = Duration::from_secs(5);

#[derive(Debug, Clone, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct OpsConfig {
    pub listen: SocketAddr,
}

impl Default for OpsConfig {
    fn default() -> Self {
        Self {
            listen: DEFAULT_LISTEN,
        }
    }
}

/// Installs the process-wide `metrics` recorder and records
/// `<service>_build_info{version}` as `1`. Returns the recorder's handle and its
/// upkeep, a future that never returns and runs [`run_upkeep`] every
/// [`UPKEEP_INTERVAL`]; poll it for the life of the process, as a `select!` arm
/// or a spawned task, and never inside a `join!` that should end at shutdown.
///
/// Call it once, before anything records a metric: the recorder is global, a
/// second install fails, and a metric recorded before it is lost. Prometheus
/// names allow no `-`, so `my-service` records `my_service_build_info`.
/// Histograms render as [`DEFAULT_BUCKETS`].
///
/// [`run_upkeep`]: PrometheusHandle::run_upkeep
pub fn install_metrics(
    service: &str,
    version: &str,
) -> anyhow::Result<(PrometheusHandle, impl Future<Output = ()> + Send + 'static)> {
    let handle = PrometheusBuilder::new()
        .set_buckets(DEFAULT_BUCKETS)
        .context("setting the histogram buckets")?
        .install_recorder()
        .context("installing the metrics recorder")?;
    let upkeep = handle.clone();
    let prefix = service.replace('-', "_");
    metrics::gauge!(format!("{prefix}_build_info"), "version" => version.to_string()).set(1.0);
    Ok((handle, async move {
        let mut ticker = tokio::time::interval(UPKEEP_INTERVAL);
        loop {
            ticker.tick().await;
            upkeep.run_upkeep();
        }
    }))
}

#[derive(Clone)]
struct Ops {
    health: Arc<HealthRegistry>,
    metrics: PrometheusHandle,
}

pub fn ops_router(health: Arc<HealthRegistry>, metrics: PrometheusHandle) -> Router {
    Router::new()
        .route("/healthz", get(healthz))
        .route("/readyz", get(readyz))
        .route("/metrics", get(render_metrics))
        .with_state(Ops { health, metrics })
}

/// Serves `router` until `shutdown` resolves, then lets in-flight requests
/// finish. Call [`HealthRegistry::drain`] when the signal arrives and sleep the
/// drain period before `shutdown` resolves, so `/readyz` turns `503` while the pod drains.
pub async fn serve_ops(
    config: &OpsConfig,
    router: Router,
    shutdown: impl Future<Output = ()> + Send + 'static,
) -> anyhow::Result<()> {
    let listener = TcpListener::bind(config.listen)
        .await
        .with_context(|| format!("binding the ops listener on {}", config.listen))?;
    tracing::info!(listen = %config.listen, "Ops listener started (/healthz /readyz /metrics)");
    axum::serve(listener, router)
        .with_graceful_shutdown(shutdown)
        .await
        .context("serving the ops listener")
}

/// Returns a future that never returns and runs `probe` every `interval`,
/// setting `handle` from its result, so a dependency that sits idle still has a
/// current readiness answer. Poll it the way [`install_metrics`] says to poll
/// its upkeep. The component is not ready from this call until the first probe
/// passes, and a probe that runs past `timeout` counts as failed.
///
/// # Panics
///
/// If `interval` is zero, before `handle` is touched.
pub fn run_probe<F, Fut, E>(
    handle: HealthHandle,
    interval: Duration,
    timeout: Duration,
    probe: F,
) -> impl Future<Output = ()> + Send + 'static
where
    F: Fn() -> Fut + Send + 'static,
    Fut: Future<Output = Result<(), E>> + Send + 'static,
    E: Display + Send + 'static,
{
    let mut ticker = tokio::time::interval(interval);
    ticker.set_missed_tick_behavior(MissedTickBehavior::Delay);
    handle.set_healthy(false);
    async move {
        let mut last_failure: Option<String> = None;
        loop {
            ticker.tick().await;
            let failure = match tokio::time::timeout(timeout, probe()).await {
                Ok(Ok(())) => None,
                Ok(Err(error)) => Some(format!("{error:#}")),
                Err(_) => Some(format!("timed out after {timeout:?}")),
            };
            match failure {
                None => {
                    if last_failure.take().is_some() {
                        tracing::info!(component = handle.name(), "Readiness probe recovered");
                    }
                    handle.set_healthy(true);
                }
                Some(failure) => {
                    if last_failure.as_deref() != Some(failure.as_str()) {
                        tracing::warn!(component = handle.name(), %failure, "Readiness probe failed");
                    }
                    handle.set_healthy(false);
                    last_failure = Some(failure);
                }
            }
        }
    }
}

async fn healthz() -> StatusCode {
    StatusCode::OK
}

async fn readyz(State(ops): State<Ops>) -> impl IntoResponse {
    let health = ops.health.get_readiness_health();
    let status = match health.status {
        HealthStatus::Healthy => StatusCode::OK,
        HealthStatus::Unhealthy => StatusCode::SERVICE_UNAVAILABLE,
    };
    (status, Json(health))
}

async fn render_metrics(State(ops): State<Ops>) -> impl IntoResponse {
    ([(CONTENT_TYPE, PROMETHEUS_TEXT)], ops.metrics.render())
}
