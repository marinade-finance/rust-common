use std::process::Command;

/// Both halves of this file run the same test binary again as a child, because
/// a process that exits from a panic hook cannot report its own exit code.
fn run_child(test_name: &str) -> std::process::Output {
    Command::new(std::env::current_exe().expect("no test binary path"))
        .args(["--exact", test_name, "--nocapture", "--test-threads=1"])
        .env("MARINADE_PANIC_HOOK_CHILD", "1")
        .output()
        .expect("failed to re-run the test binary")
}

fn is_child() -> bool {
    std::env::var_os("MARINADE_PANIC_HOOK_CHILD").is_some()
}

#[test]
fn a_panic_exits_the_whole_process_with_code_1() {
    if is_child() {
        crate::install_panic_exit_hook();
        panic!("worker exploded");
    }

    let output = run_child("panic_hook_test::a_panic_exits_the_whole_process_with_code_1");
    let stderr = String::from_utf8_lossy(&output.stderr);

    assert_eq!(output.status.code(), Some(1), "stderr: {stderr}");
    // The previous hook is chained, so the default panic message survives.
    assert!(stderr.contains("worker exploded"), "stderr: {stderr}");
}

/// The control. Without the hook the harness catches the unwind and the process
/// ends with the default panic code, which is what makes the hook's `exit(1)`
/// observable at all.
#[test]
fn without_the_hook_the_process_does_not_exit_with_code_1() {
    if is_child() {
        panic!("worker exploded");
    }

    let output =
        run_child("panic_hook_test::without_the_hook_the_process_does_not_exit_with_code_1");
    let stderr = String::from_utf8_lossy(&output.stderr);

    assert_eq!(output.status.code(), Some(101), "stderr: {stderr}");
}

/// A panic on a spawned thread also takes the process down. That is why the
/// hook exists: a panicked worker otherwise leaves the runtime limping along
/// with a dead task.
#[test]
fn a_panic_on_another_thread_exits_too() {
    if is_child() {
        crate::install_panic_exit_hook();
        let worker = std::thread::spawn(|| panic!("background exploded"));
        let joined = worker.join();
        // Unreachable, because the hook exits from inside the worker thread.
        std::process::exit(if joined.is_err() { 7 } else { 8 });
    }

    let output = run_child("panic_hook_test::a_panic_on_another_thread_exits_too");
    let stderr = String::from_utf8_lossy(&output.stderr);

    assert_eq!(output.status.code(), Some(1), "stderr: {stderr}");
}
