use std::sync::OnceLock;

use tokio::sync::watch;

/// Flipped once, by the first signal to arrive, and never flipped back.
///
/// The listener goes in once for the process rather than per call. Tokio's
/// signal streams are edge-triggered, so a `Signal` created after a signal was
/// delivered never sees it, and a fresh listener per call would lose any signal
/// that landed while the caller was busy elsewhere.
static SHUTDOWN: OnceLock<watch::Sender<bool>> = OnceLock::new();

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
    let mut shutting_down = subscribe();
    // Reading the current value before waiting is what makes this answer for a
    // signal that already arrived.
    while !*shutting_down.borrow() {
        if shutting_down.changed().await.is_err() {
            // The sender lives in a static, so it cannot be dropped. If that
            // ever changed, hanging a shutdown path on it would be the worse
            // failure.
            break;
        }
    }
}

/// Installs the process-wide listener on first use and hands out a receiver.
fn subscribe() -> watch::Receiver<bool> {
    SHUTDOWN
        .get_or_init(|| {
            let (signalled, _) = watch::channel(false);
            tokio::spawn(wait_for_first_signal(signalled.clone()));
            signalled
        })
        .subscribe()
}

/// Waits for Ctrl+C or SIGTERM once, for the life of the process.
async fn wait_for_first_signal(signalled: watch::Sender<bool>) {
    let ctrl_c = async {
        tokio::signal::ctrl_c()
            .await
            .expect("Failed to install Ctrl+C handler");
    };

    #[cfg(unix)]
    let terminate = async {
        tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
            .expect("Failed to install signal handler")
            .recv()
            .await;
    };

    #[cfg(not(unix))]
    let terminate = std::future::pending::<()>();

    tokio::select! {
        _ = ctrl_c => {},
        _ = terminate => {},
    }

    // `send_replace` rather than `send`. With no receiver parked right now,
    // `send` reports an error for a shutdown that really did happen.
    signalled.send_replace(true);
}
