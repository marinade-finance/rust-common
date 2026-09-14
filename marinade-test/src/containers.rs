use std::time::Duration;

use testcontainers::runners::AsyncRunner;
use testcontainers::{ContainerAsync, ImageExt};
use testcontainers_modules::redis::{REDIS_PORT, Redis};

/// The Redis image tag, pinned so a `testcontainers-modules` bump cannot change
/// the server version under the tests.
const REDIS_TAG: &str = "7.4.1";

/// How long one `docker port` / `podman port` call gets. `Command::output`
/// waits forever by default, so a wedged container engine would hang the
/// integration test instead of failing it. The kill on timeout is best effort —
/// tokio signals the child, reaping is the OS's business.
const CLI_TIMEOUT: Duration = Duration::from_secs(10);

/// **The caller must bind the container** for as long as it needs the URL:
/// dropping the `ContainerAsync` stops it, so `let _ = start_redis().await;`
/// hands back a URL that already points at nothing.
///
/// It panics rather than returning a `Result`: a container that will not start
/// is a broken test environment, not a condition a test recovers from. The tuple
/// is returned rather than a fixture struct so the caller owns the handle
/// directly and decides how long to hold it.
pub async fn start_redis() -> (String, ContainerAsync<Redis>) {
    let container = Redis::default()
        .with_tag(REDIS_TAG)
        .start()
        .await
        .expect("Failed to start Redis container");
    let host = container.get_host().await.expect("Failed to get host");
    let port = redis_host_port(&container).await;
    let url = format!("redis://{host}:{port}");
    (url, container)
}

/// **This fallback is the reason this crate exists.** testcontainers-rs 0.27
/// classifies bindings as IPv4 only when `HostIp` parses as an IPv4 address.
/// Podman returns
/// `HostIp: ""` (empty) on both CNI and netavark backends as of 4.x/5.x (see
/// testcontainers-rs #750, podman #24654), so `get_host_port_ipv4` returns
/// `PortNotExposed` even though the port is published. When that happens, fall
/// back to asking the engine directly via the CLI: try `docker` first (covers
/// Docker and the Podman docker-compat alias), then `podman` for hosts without
/// the alias.
async fn redis_host_port(container: &ContainerAsync<Redis>) -> u16 {
    if let Ok(port) = container.get_host_port_ipv4(REDIS_PORT).await {
        return port;
    }
    let port_arg = format!("{REDIS_PORT}/tcp");
    let mut errors: Vec<String> = Vec::new();
    for cli in ["docker", "podman"] {
        let call = tokio::process::Command::new(cli)
            .args(["port", container.id(), &port_arg])
            .kill_on_drop(true)
            .output();
        match tokio::time::timeout(CLI_TIMEOUT, call).await {
            Ok(Ok(output)) if output.status.success() => {
                match parse_published_port(&String::from_utf8_lossy(&output.stdout)) {
                    Ok(port) => return port,
                    Err(why) => errors.push(format!("{cli}: {why}")),
                }
            }
            Ok(Ok(output)) => {
                let stderr = String::from_utf8_lossy(&output.stderr);
                errors.push(format!(
                    "{cli}: exit={:?}: {}",
                    output.status.code(),
                    stderr.trim()
                ));
            }
            Ok(Err(e)) => errors.push(format!("{cli}: spawn failed: {e}")),
            Err(_) => errors.push(format!("{cli}: no answer in {CLI_TIMEOUT:?}")),
        }
    }
    panic!(
        "Failed to resolve Redis host port via CLI fallback: {}",
        errors.join("; ")
    );
}

/// `docker port` / `podman port` answer with one `<host>:<port>` binding per
/// line, and the host half can be `0.0.0.0`, `[::]` or a literal address — so
/// the port is what follows the *last* colon of the first line.
pub(crate) fn parse_published_port(stdout: &str) -> Result<u16, String> {
    let Some(line) = stdout.lines().next() else {
        return Err("empty stdout".to_string());
    };
    line.rsplit(':')
        .next()
        .and_then(|p| p.trim().parse::<u16>().ok())
        .ok_or_else(|| format!("could not parse port from: {line:?}"))
}
