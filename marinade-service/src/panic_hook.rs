/// Make a panic on any thread end the whole process instead of limping on.
///
/// Without it a panicked worker leaves the runtime running with a dead task,
/// which looks like a hang rather than a crash. The hook chains the previous
/// hook (so the default panic message still prints), emits a single `tracing`
/// error, flushes the span pipeline, and exits with code 1.
///
/// The flush is why the exit is not a bare `process::exit`: that call runs no
/// destructors, so [`TracingGuard`](crate::TracingGuard)'s `Drop` never fires on
/// this path and the buffered spans that explain the crash would be lost.
/// `apm::flush_tracing` ships them first.
///
/// A hook that logs without exiting is a different function; this one always
/// exits. The message is emitted on the crash path so operators see a line
/// pointing at a panicked worker thread as the cause of the exit.
///
/// It also ends the panicking task before its joiner sees anything, so
/// [`try_join_spawned!`](crate::try_join_spawned)'s "Task panicked" branch
/// cannot be reached in a process that installs this. Both are deliberate: the
/// hook's job is that a panic anywhere stops the process, rather than leaving
/// one task dead and the rest serving.
pub fn install_panic_exit_hook() {
    let default_panic = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        default_panic(info);
        tracing::error!("Worker thread panicked, exiting.");
        crate::apm::flush_tracing();
        std::process::exit(1);
    }));
}
