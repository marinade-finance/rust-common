use std::time::Duration;

use testcontainers::runners::AsyncRunner;
use testcontainers::{ContainerAsync, ImageExt};
use testcontainers_modules::redis::{REDIS_PORT, Redis};

/// The Redis image tag, pinned so a `testcontainers-modules` bump cannot change
/// the server version under the tests.
const REDIS_TAG: &str = "7.4.1";

/// How long one `docker port` or `podman port` call gets. `Command::output`
/// waits forever by default, so a wedged container engine would hang the
/// integration test rather than fail it. Killing on timeout is best effort:
/// tokio signals the child, and reaping is the OS's business.
const CLI_TIMEOUT: Duration = Duration::from_secs(10);

/// Bind the container for as long as you need the URL. Dropping the
/// `ContainerAsync` stops it, so `let _ = start_redis().await;` gives you back
/// a URL that already points at nothing.
///
/// This panics instead of returning a `Result`, because a container that will
/// not start means a broken test environment rather than something a test
/// recovers from. It hands back a tuple rather than a fixture struct so the
/// caller holds the handle itself and decides how long to keep it.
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

/// This fallback is why the crate exists. testcontainers-rs 0.27 only counts a
/// binding as IPv4 when `HostIp` parses as an IPv4 address, and podman 4.x and
/// 5.x return an empty `HostIp` on both the CNI and netavark backends
/// (testcontainers-rs #750, podman #24654). So `get_host_port_ipv4` answers
/// `PortNotExposed` for a port that is published and reachable.
///
/// When that happens, ask the engine over its CLI instead. `docker` goes first,
/// which covers Docker and podman's docker-compat alias, then `podman` for
/// hosts that do not have the alias.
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

/// `docker port` and `podman port` answer with one `<host>:<port>` binding per
/// line, and the host half can be `0.0.0.0`, `[::]` or a literal address. The
/// port is therefore whatever follows the last colon of the first line.
fn parse_published_port(stdout: &str) -> Result<u16, String> {
    let Some(line) = stdout.lines().next() else {
        return Err("empty stdout".to_string());
    };
    line.rsplit(':')
        .next()
        .and_then(|p| p.trim().parse::<u16>().ok())
        .ok_or_else(|| format!("could not parse port from: {line:?}"))
}

#[cfg(test)]
#[path = "containers_test.rs"]
mod containers_test;
