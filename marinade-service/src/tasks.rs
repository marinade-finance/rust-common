//! Joining spawned tasks, flattening the double `Result` and failing fast.

/// `tokio::try_join!` over `JoinHandle`s, with both error layers unrolled.
///
/// This does not wrap `spawn`. What it removes is the
/// `Result<Result<T, E>, JoinError>` that `tokio::spawn` forces on every spawned
/// task. The outer layer is the join, meaning the task panicked or was
/// cancelled, and the inner one is the task's own error. Neither `select!` nor
/// a bare `tokio::try_join!` flattens that. A panicked or cancelled join comes
/// back labelled as such, and the task's own error comes back unchanged.
///
/// It fails fast the way `try_join!` does: the first error returns at once and
/// the other `JoinHandle`s are dropped. Dropping a `JoinHandle` detaches its
/// task rather than aborting it, so the siblings keep running to completion in
/// the background. This joins; it does not supervise and cancel.
///
/// The macro is hygienic. It reaches `tokio` and `anyhow` through this crate, so
/// a consumer needs neither name in its own scope.
///
/// With [`install_panic_exit_hook`](crate::install_panic_exit_hook) in the same
/// process, the "Task panicked" label is unreachable: that hook ends the process
/// from inside the panic, so no `JoinError` is ever delivered here. The label is
/// for a process that does not install it.
///
/// ```
/// use anyhow::Result;
/// use marinade_service::try_join_spawned;
///
/// async fn serve(port: u16) -> Result<u16> { Ok(port) }
///
/// # #[tokio::main]
/// # async fn main() -> Result<()> {
/// let web_task = tokio::spawn(serve(8080));
/// let metrics_task = tokio::spawn(serve(9090));
///
/// let (web, metrics) = try_join_spawned!(web_task, metrics_task)?;
/// assert_eq!((web, metrics), (8080, 9090));
/// # Ok(())
/// # }
/// ```
#[macro_export]
macro_rules! try_join_spawned {
    ($($task:expr),* $(,)?) => {{
        $crate::__tokio::try_join!(
            $(
                {
                    async {
                        $task
                            .await
                            .map_err(|err| {
                                let how = if err.is_cancelled() { "was cancelled" } else { "panicked" };
                                $crate::__anyhow::anyhow!("Task {how}: {err}")
                            })?
                            .map_err(|err| $crate::__anyhow::anyhow!(err))
                    }
                }
            ),*
        )
    }};
}
