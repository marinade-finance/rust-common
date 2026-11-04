//! Component health, aggregated into a liveness and a readiness answer.
//!
//! Serve them at `/healthz` and `/readyz`, the platform's probe paths, with
//! `200` from liveness and `200` or `503` from readiness off
//! [`SystemHealth::status`]. The `ops` feature's router does exactly that, next
//! to `/metrics`. Keep `/readyz` off a public router: its body names the
//! version and every critical component.

use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use dashmap::DashMap;
use serde::{Deserialize, Serialize};

#[derive(Debug, Serialize, Deserialize, Copy, Clone, PartialEq, Eq, Hash)]
pub enum HealthStatus {
    #[serde(rename = "healthy")]
    Healthy,
    #[serde(rename = "unhealthy")]
    Unhealthy,
}

impl From<bool> for HealthStatus {
    fn from(is_healthy: bool) -> Self {
        if is_healthy {
            HealthStatus::Healthy
        } else {
            HealthStatus::Unhealthy
        }
    }
}

/// System health returned to the client.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SystemHealth {
    pub status: HealthStatus,
    pub timestamp: u64,
    pub uptime_seconds: u64,
    pub version: String,
    pub components: HashMap<String, HealthStatus>,
}

/// Private, and deliberately not `Serialize`. Nothing serializes it, and the
/// derive would need serde's `rc` feature for the `Arc`.
#[derive(Debug, Clone)]
struct ComponentHealth {
    critical: bool,
    status: Arc<AtomicBool>,
}

/// Tracks component health as operations succeed and fail.
///
/// Splitting components into critical and non-critical is what makes this
/// useful. Readiness aggregates only the critical ones, so a degraded
/// non-critical dependency leaves the pod in rotation and a broken critical one
/// takes it out.
#[derive(Debug)]
pub struct HealthRegistry {
    components: DashMap<String, ComponentHealth>,
    draining: AtomicBool,
    start_time: std::time::Instant,
    version: String,
}

impl HealthRegistry {
    /// It returns `Self` rather than `Arc<Self>`. A caller that needs shared
    /// ownership adds the `Arc` itself.
    pub fn new(version: String) -> Self {
        Self {
            components: DashMap::new(),
            draining: AtomicBool::new(false),
            start_time: std::time::Instant::now(),
            version,
        }
    }

    /// Starts pending; `mark_healthy` or a passing probe makes it ready.
    pub fn register(&self, component_name: &str, is_critical: bool) -> HealthHandle {
        let health_flag = Arc::new(AtomicBool::new(false));

        let component_health = ComponentHealth {
            critical: is_critical,
            status: Arc::clone(&health_flag),
        };
        self.components
            .insert(component_name.to_string(), component_health);

        tracing::debug!(
            component = component_name,
            "Registered component for health monitoring"
        );

        HealthHandle {
            component_name: component_name.to_string(),
            health_flag,
        }
    }

    /// Whether one named component is healthy. An unregistered name answers
    /// `false`.
    pub fn is_component_healthy(&self, component_name: &str) -> bool {
        self.components
            .get(component_name)
            .map(|flag| flag.value().status.load(Ordering::Relaxed))
            .unwrap_or(false)
    }

    /// Readiness over the critical components only. One unhealthy component
    /// makes the whole answer unhealthy.
    ///
    /// A registry with no critical component is not ready. The natural wiring
    /// serves the probes before it connects anything, so answering "healthy" to
    /// an empty registry would put a pod with no database and no RPC into
    /// rotation, and a rolling deploy would then retire the replicas that
    /// work.
    pub fn get_readiness_health(&self) -> SystemHealth {
        let mut components_health = HashMap::new();

        let mut overall_status = self
            .components
            .iter()
            .filter(|entry| entry.value().critical)
            .fold(HealthStatus::Healthy, |acc, entry| {
                let is_healthy = entry.value().status.load(Ordering::Relaxed);
                components_health.insert(entry.key().to_string(), is_healthy.into());
                if is_healthy {
                    acc
                } else {
                    HealthStatus::Unhealthy
                }
            });
        if components_health.is_empty() || self.draining.load(Ordering::Relaxed) {
            overall_status = HealthStatus::Unhealthy;
        }

        SystemHealth {
            status: overall_status,
            timestamp: self.now_secs(),
            uptime_seconds: self.uptime_secs(),
            version: self.version.clone(),
            components: components_health,
        }
    }

    /// Sticky: `/readyz` answers 503 from here on while `/healthz` keeps 200.
    pub fn drain(&self) {
        if !self.draining.swap(true, Ordering::Relaxed) {
            tracing::info!("Draining: not ready until the process exits");
        }
    }

    /// Liveness is healthy whenever the process can answer at all, so it
    /// carries no components.
    pub fn get_liveness_health(&self) -> SystemHealth {
        SystemHealth {
            status: HealthStatus::Healthy,
            timestamp: self.now_secs(),
            uptime_seconds: self.uptime_secs(),
            version: self.version.clone(),
            components: HashMap::new(),
        }
    }

    /// Wall-clock seconds since the unix epoch, for the `timestamp` field. A
    /// backward clock step, say from NTP, gives `0` rather than panicking a
    /// probe.
    fn now_secs(&self) -> u64 {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs()
    }

    /// Uptime off a monotonic [`Instant`](std::time::Instant). This is called on
    /// the request path, so a wall-clock step must never panic here and
    /// crash-loop the pod.
    fn uptime_secs(&self) -> u64 {
        self.start_time.elapsed().as_secs()
    }
}

/// A component's own handle on its health flag.
#[derive(Debug, Clone)]
pub struct HealthHandle {
    component_name: String,
    health_flag: Arc<AtomicBool>,
}

impl HealthHandle {
    pub fn mark_healthy(&self) {
        let was_unhealthy = !self.health_flag.swap(true, Ordering::Relaxed);
        if was_unhealthy {
            tracing::trace!(component = %self.component_name, "Component is healthy");
        }
    }

    /// Silent, because `run_probe` logs the change itself.
    #[cfg(feature = "ops")]
    pub(crate) fn set_healthy(&self, healthy: bool) {
        self.health_flag.store(healthy, Ordering::Relaxed);
    }

    #[cfg(feature = "ops")]
    pub(crate) fn name(&self) -> &str {
        &self.component_name
    }

    /// It takes no argument. The handle already carries the component name and
    /// logs it here.
    pub fn mark_unhealthy(&self) {
        let was_healthy = self.health_flag.swap(false, Ordering::Relaxed);
        if was_healthy {
            tracing::error!(component = %self.component_name, "Component marked as unhealthy");
        }
    }
}
