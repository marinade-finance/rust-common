use crate::health::{HealthRegistry, HealthStatus};

#[test]
fn a_registered_component_starts_healthy() {
    let registry = HealthRegistry::new("1.2.3".to_string());
    let handle = registry.register("rpc", true);

    assert!(registry.is_component_healthy("rpc"));
    assert_eq!(
        registry.get_readiness_health().status,
        HealthStatus::Healthy
    );

    handle.mark_unhealthy();

    assert!(!registry.is_component_healthy("rpc"));
}

#[test]
fn an_unregistered_component_is_not_healthy() {
    let registry = HealthRegistry::new("1.2.3".to_string());

    assert!(!registry.is_component_healthy("never-registered"));
}

/// The aggregation that decides whether a pod is routed traffic: a broken
/// critical component fails readiness, a broken non-critical one does not.
#[test]
fn readiness_aggregates_only_the_critical_components() {
    let registry = HealthRegistry::new("1.2.3".to_string());
    let critical = registry.register("database", true);
    let optional = registry.register("cache", false);

    optional.mark_unhealthy();
    let after_optional = registry.get_readiness_health();
    assert_eq!(after_optional.status, HealthStatus::Healthy);
    assert!(!after_optional.components.contains_key("cache"));

    critical.mark_unhealthy();
    let after_critical = registry.get_readiness_health();
    assert_eq!(after_critical.status, HealthStatus::Unhealthy);
    assert_eq!(
        after_critical.components.get("database"),
        Some(&HealthStatus::Unhealthy)
    );
}

#[test]
fn a_component_can_recover() {
    let registry = HealthRegistry::new("1.2.3".to_string());
    let handle = registry.register("rpc", true);

    handle.mark_unhealthy();
    assert_eq!(
        registry.get_readiness_health().status,
        HealthStatus::Unhealthy
    );

    handle.mark_healthy();
    assert_eq!(
        registry.get_readiness_health().status,
        HealthStatus::Healthy
    );
}

/// Liveness answers healthy whenever the process can answer at all — a pod that
/// is merely not ready must not be restarted.
#[test]
fn liveness_stays_healthy_and_carries_no_components() {
    let registry = HealthRegistry::new("1.2.3".to_string());
    let handle = registry.register("rpc", true);
    handle.mark_unhealthy();

    let liveness = registry.get_liveness_health();

    assert_eq!(liveness.status, HealthStatus::Healthy);
    assert!(liveness.components.is_empty());
    assert_eq!(liveness.version, "1.2.3");
}

/// The wire form is what a probe reads, and the two spellings are lowercase.
#[test]
fn the_status_serializes_lowercase() {
    let registry = HealthRegistry::new("1.2.3".to_string());
    registry.register("rpc", true).mark_unhealthy();

    let body = serde_json::to_string(&registry.get_readiness_health()).unwrap();

    assert!(body.contains("\"status\":\"unhealthy\""), "{body}");
    assert!(body.contains("\"version\":\"1.2.3\""), "{body}");
    assert!(body.contains("\"uptime_seconds\":"), "{body}");
}

#[test]
fn re_registering_a_component_replaces_its_flag() {
    let registry = HealthRegistry::new("1.2.3".to_string());
    let first = registry.register("rpc", true);
    first.mark_unhealthy();

    // Re-registering replaces the entry, so the older handle stops steering it.
    let second = registry.register("rpc", true);
    assert!(registry.is_component_healthy("rpc"));

    second.mark_unhealthy();
    assert!(!registry.is_component_healthy("rpc"));
}

/// Nothing registered means nothing is known to work, and readiness is the
/// answer that puts a pod into rotation.
#[test]
fn an_empty_registry_is_not_ready() {
    let registry = HealthRegistry::new("0.1.0".to_string());

    let readiness = registry.get_readiness_health();

    assert_eq!(readiness.status, HealthStatus::Unhealthy);
    assert!(readiness.components.is_empty());
}

/// A registry holding only optional components is the same case: readiness
/// filters them out, so it still knows nothing.
#[test]
fn a_registry_of_only_optional_components_is_not_ready() {
    let registry = HealthRegistry::new("0.1.0".to_string());
    registry.register("metrics", false).mark_healthy();

    assert_eq!(
        registry.get_readiness_health().status,
        HealthStatus::Unhealthy
    );
}
