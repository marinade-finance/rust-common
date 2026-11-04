use std::time::Duration;

use crate::shutdown::{second_signal, shutdown_signal};

/// One test, because a raised signal is process-wide and would leak into a
/// second one running in parallel.
///
/// It raises SIGTERM rather than Ctrl+C. A container runtime sends SIGTERM, and
/// a handler that only watches SIGINT drains nothing in production.
#[cfg(unix)]
#[tokio::test]
async fn it_waits_until_a_sigterm_arrives() {
    // Install the process-wide handler before raising anything. With the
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

    // Confirms the level-triggered behaviour `shutdown_signal`'s own doc
    // promises: a future created after the signal already landed resolves at
    // once instead of waiting for a second one.
    tokio::time::timeout(Duration::from_secs(5), shutdown_signal())
        .await
        .expect("a shutdown_signal created after the signal waited for another");

    let mut second = tokio::spawn(second_signal());
    let early = tokio::time::timeout(Duration::from_millis(200), &mut second).await;
    assert!(early.is_err(), "second_signal resolved on the first signal");

    // SAFETY: as above.
    let raised = unsafe { libc::raise(libc::SIGTERM) };
    assert_eq!(raised, 0);

    tokio::time::timeout(Duration::from_secs(5), second)
        .await
        .expect("second_signal did not resolve on a second SIGTERM")
        .expect("the second-signal task panicked");
    tokio::time::timeout(Duration::from_secs(5), second_signal())
        .await
        .expect("a second_signal created after both signals waited for another");
    tokio::time::timeout(Duration::from_secs(5), shutdown_signal())
        .await
        .expect("shutdown_signal stopped resolving after the second signal");
}
