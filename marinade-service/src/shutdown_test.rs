use std::time::Duration;

use crate::shutdown::shutdown_signal;

/// One test, because a raised signal is process-wide and would leak into a
/// second one running in parallel.
///
/// SIGTERM, not just Ctrl+C: a container runtime sends SIGTERM, and a handler
/// that only watches SIGINT drains nothing in production.
#[cfg(unix)]
#[tokio::test]
async fn it_waits_until_a_sigterm_arrives() {
    // Install the process-wide handler before raising anything: with the
    // default disposition still in place, SIGTERM would kill the test binary.
    let _installed = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
        .expect("failed to install the SIGTERM handler");

    let mut waiting = tokio::spawn(shutdown_signal());

    let unprompted = tokio::time::timeout(Duration::from_millis(200), &mut waiting).await;
    assert!(unprompted.is_err(), "shutdown_signal resolved unprompted");

    // SAFETY: `raise` is an async-signal-safe libc call whose only precondition
    // is a valid signal number.
    let raised = unsafe { libc::raise(libc::SIGTERM) };
    assert_eq!(raised, 0);

    tokio::time::timeout(Duration::from_secs(5), waiting)
        .await
        .expect("shutdown_signal did not resolve on SIGTERM")
        .expect("the shutdown task panicked");

    // The worker-loop shape, and the reason the listener is process-wide: a
    // future built *after* the signal has to answer at once. Listening for the
    // next signal instead, this waits forever — the loop keeps taking work and
    // the pod is SIGKILLed at the end of its grace period.
    tokio::time::timeout(Duration::from_secs(5), shutdown_signal())
        .await
        .expect("a shutdown_signal created after the signal waited for another");
}
