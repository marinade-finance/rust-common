use anyhow::Result;

use crate::try_join_spawned;

async fn ok_task(value: u32) -> Result<u32> {
    Ok(value)
}

async fn failing_task() -> Result<u32> {
    Err(anyhow::anyhow!("task said no"))
}

async fn panicking_task() -> Result<u32> {
    panic!("task exploded");
}

#[tokio::test]
async fn all_ok_yields_the_tuple_of_values() {
    let first = tokio::spawn(ok_task(1));
    let second = tokio::spawn(ok_task(2));

    let joined = try_join_spawned!(first, second).expect("both tasks succeeded");

    assert_eq!(joined, (1, 2));
}

/// The inner layer. The task's own error comes back unwrapped rather than
/// shaped like a `JoinError`.
#[tokio::test]
async fn a_task_error_is_returned_as_itself() {
    let first = tokio::spawn(ok_task(1));
    let second = tokio::spawn(failing_task());

    let err = try_join_spawned!(first, second).expect_err("the second task failed");

    assert_eq!(err.to_string(), "task said no");
}

/// The `to_string()` above survives any conversion, so it cannot tell a
/// forwarded error from one rebuilt out of its own rendering. This one can,
/// because it asserts the whole chain. A macro that rendered the error instead
/// of forwarding it, whether through `anyhow!("{err}")` or a `to_string()`
/// anywhere on the path, loses the source and fails here.
#[tokio::test]
async fn a_typed_task_error_keeps_its_source() {
    #[derive(Debug)]
    struct DrainFailed(std::io::Error);

    impl std::fmt::Display for DrainFailed {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            write!(f, "while draining the queue")
        }
    }

    impl std::error::Error for DrainFailed {
        fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
            Some(&self.0)
        }
    }

    async fn failing_with_a_source() -> Result<(), DrainFailed> {
        Err(DrainFailed(std::io::Error::new(
            std::io::ErrorKind::BrokenPipe,
            "the socket is closed",
        )))
    }

    let task = tokio::spawn(failing_with_a_source());

    let err = try_join_spawned!(task).expect_err("the task failed");

    assert_eq!(err.to_string(), "while draining the queue");
    assert_eq!(
        err.chain()
            .map(ToString::to_string)
            .collect::<Vec<String>>(),
        vec![
            "while draining the queue".to_string(),
            "the socket is closed".to_string()
        ],
        "the source was dropped, so the error was rebuilt from its Display"
    );
}

/// The outer layer, and the one a bare `tokio::try_join!` cannot reach. A
/// panicked task arrives as a `JoinError` wrapped around nothing useful, so the
/// macro labels it.
#[tokio::test]
async fn a_panicked_task_is_labelled() {
    let first = tokio::spawn(ok_task(1));
    let second = tokio::spawn(panicking_task());

    let err = try_join_spawned!(first, second).expect_err("the second task panicked");

    assert!(err.to_string().starts_with("Task panicked: "), "{err}");
}

#[tokio::test]
async fn it_accepts_one_task_and_a_trailing_comma() {
    let only = tokio::spawn(ok_task(9));

    let joined = try_join_spawned!(only,).expect("the task succeeded");

    assert_eq!(joined, (9,));
}
