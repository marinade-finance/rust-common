/// Makes a panic on any thread end the whole process instead of limping on.
///
/// Without it, a panicked worker leaves the runtime up with a dead task, which
/// looks like a hang rather than a crash. The hook chains the previous hook so
/// the default panic message still prints, logs one `tracing` error, and exits
/// with code 1.
///
/// `process::exit` runs no destructors, so anything that still owes a teardown
/// installs a chaining hook of its own ahead of this one. `marinade-apm`'s
/// `setup_apm_tracing` does exactly that to flush its span batch, and because
/// both hooks chain, the two compose whichever order they went in.
///
/// This one always exits. A hook that logs without exiting is a different
/// function. The message goes out on the crash path so operators get a line
/// naming a panicked worker thread as the cause.
///
/// It also ends the panicking task before its joiner sees anything, so
/// [`try_join_spawned!`](crate::try_join_spawned)'s "Task panicked" branch is
/// unreachable in a process that installs this. Both of those are deliberate:
/// the hook's job is to stop the process when anything panics, rather than
/// leave one task dead and the rest serving.
pub fn install_panic_exit_hook() {
    let default_panic = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        default_panic(info);
        tracing::error!("Worker thread panicked, exiting.");
        std::process::exit(1);
    }));
}
