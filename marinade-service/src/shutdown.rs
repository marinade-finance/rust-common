use std::sync::OnceLock;

use tokio::sync::watch;

/// How many SIGINT/SIGTERM have arrived; two that coalesce before the handler runs count once.
///
/// The listener goes in once for the process rather than per call. Tokio's
/// signal streams are edge-triggered, so a `Signal` created after a signal was
/// delivered never sees it, and a fresh listener per call would lose any signal
/// that landed while the caller was busy elsewhere.
static SHUTDOWN: OnceLock<watch::Sender<u32>> = OnceLock::new();

/// Resolves on Ctrl+C or SIGTERM, whichever arrives first, including one that
/// arrived already.
///
/// Hand it to whatever drains in-flight work, such as an `axum` server's
/// `with_graceful_shutdown` or a select arm in a worker loop, so the process
/// stops taking new work and finishes what it holds rather than being
/// `SIGKILL`ed mid-flight.
///
/// The worker loop is the shape that makes this level-triggered rather than
/// edge-triggered:
///
/// ```ignore
/// loop {
///     tokio::select! {
///         _ = shutdown_signal() => break,
///         job = queue.next() => handle(job).await,
///     }
/// }
/// ```
///
/// Every iteration builds a new future here. If this waited for the next signal,
/// a SIGTERM landing while `handle` was running would reach nobody, the loop
/// would keep taking work, and the pod would be `SIGKILL`ed at the end of its
/// grace period instead of draining. So it answers immediately for a signal it
/// has already seen.
///
/// It `.expect`s rather than returning a `Result`, because a `-> ()` future has
/// nowhere to put one and failing to install a signal handler at startup is not
/// something a process recovers from.
pub async fn shutdown_signal() {
    signals_at_least(1).await;
}

/// Resolves once a second SIGINT/SIGTERM has arrived, so a drain can be raced against it.
pub async fn second_signal() {
    signals_at_least(2).await;
}

async fn signals_at_least(count: u32) {
    // The sender is static; if it ever dropped, resolving beats hanging a shutdown path.
    let _ = subscribe().wait_for(|seen| *seen >= count).await;
}

/// Installs the process-wide listener on first use and hands out a receiver.
fn subscribe() -> watch::Receiver<u32> {
    SHUTDOWN
        .get_or_init(|| {
            let (signalled, _) = watch::channel(0);
            tokio::spawn(count_signals(signalled.clone()));
            signalled
        })
        .subscribe()
}

/// Counts Ctrl+C and SIGTERM for the life of the process.
#[cfg(unix)]
async fn count_signals(signalled: watch::Sender<u32>) {
    use tokio::signal::unix::{SignalKind, signal};

    let mut interrupt = signal(SignalKind::interrupt()).expect("Failed to install Ctrl+C handler");
    let mut terminate = signal(SignalKind::terminate()).expect("Failed to install signal handler");
    loop {
        tokio::select! {
            Some(()) = interrupt.recv() => {},
            Some(()) = terminate.recv() => {},
            else => break,
        }
        signalled.send_modify(|seen| *seen += 1);
    }
}

#[cfg(not(unix))]
async fn count_signals(signalled: watch::Sender<u32>) {
    loop {
        tokio::signal::ctrl_c()
            .await
            .expect("Failed to install Ctrl+C handler");
        signalled.send_modify(|seen| *seen += 1);
    }
}
