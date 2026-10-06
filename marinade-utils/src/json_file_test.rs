use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::json_file::{JsonFileError, read_from_json_file, write_to_json_file};

#[derive(Debug, PartialEq, Serialize, Deserialize)]
struct Settlement {
    epoch: u64,
    claims: Vec<String>,
}

fn sample() -> Settlement {
    Settlement {
        epoch: 700,
        claims: vec!["one".to_string(), "two".to_string()],
    }
}

#[test]
fn round_trips_a_value() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("settlement.json");

    write_to_json_file(&sample(), &path).unwrap();
    let read: Settlement = read_from_json_file(&path).unwrap();

    assert_eq!(read, sample());
}

/// Every path spelling a call site might hold has to bind, which is why the
/// parameter is `impl AsRef<Path>`.
#[test]
fn accepts_every_path_spelling_the_call_sites_hold() {
    let dir = tempfile::tempdir().unwrap();
    let owned: PathBuf = dir.path().join("paths.json");
    let borrowed: &Path = owned.as_path();
    let string: String = owned.to_str().unwrap().to_string();
    let str_slice: &str = string.as_str();

    write_to_json_file(&sample(), &owned).unwrap();
    write_to_json_file(&sample(), owned.clone()).unwrap();
    write_to_json_file(&sample(), borrowed).unwrap();
    write_to_json_file(&sample(), &string).unwrap();
    write_to_json_file(&sample(), str_slice).unwrap();

    let _: Settlement = read_from_json_file(&owned).unwrap();
    let _: Settlement = read_from_json_file(owned.clone()).unwrap();
    let _: Settlement = read_from_json_file(borrowed).unwrap();
    let _: Settlement = read_from_json_file(&string).unwrap();
    let _: Settlement = read_from_json_file(str_slice).unwrap();
}

/// The output is indented, and that is observable. These files get committed,
/// diffed and reviewed.
#[test]
fn write_is_pretty_printed_not_compact() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("pretty.json");

    write_to_json_file(&sample(), &path).unwrap();
    let written = std::fs::read_to_string(&path).unwrap();

    assert_eq!(written, serde_json::to_string_pretty(&sample()).unwrap());
    assert!(written.contains("\n  \"epoch\": 700"), "{written}");
    assert_ne!(written, serde_json::to_string(&sample()).unwrap());
}

/// `to_string_pretty` + `write_all` leaves no trailing newline. Anything that
/// diffs these files sees that, so it is part of the contract too.
#[test]
fn write_leaves_no_trailing_newline() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("trailing.json");

    write_to_json_file(&sample(), &path).unwrap();
    let written = std::fs::read_to_string(&path).unwrap();

    assert!(written.ends_with('}'), "{written:?}");
}

/// The read goes through a `BufReader`, so a value far larger than one buffer
/// refill has to come back whole.
#[test]
fn reads_a_value_larger_than_one_buffer() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("large.json");
    let large: Vec<u64> = (0..50_000).collect();

    write_to_json_file(&large, &path).unwrap();
    let read: Vec<u64> = read_from_json_file(&path).unwrap();

    assert_eq!(read, large);
}

/// Errors carry no decoration. The reported message is the OS one and does not
/// name the file. A consumer that wants the path back adds it at the call site,
/// which is also where it can name the CLI flag a library has no way to know
/// about.
#[test]
fn a_missing_file_reports_the_os_error_without_the_path() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("absent.json");

    let err = read_from_json_file::<Settlement>(&path).unwrap_err();
    let message = err.to_string();

    assert!(message.contains("os error 2"), "{message}");
    assert!(!message.contains("absent.json"), "{message}");
}

#[test]
fn malformed_json_is_an_error() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("malformed.json");
    std::fs::write(&path, b"{ \"epoch\": ").unwrap();

    assert!(read_from_json_file::<Settlement>(&path).is_err());
}

#[test]
fn a_write_into_a_missing_directory_is_an_error() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("no-such-dir").join("out.json");

    assert!(write_to_json_file(&sample(), &path).is_err());
}

/// The guarantee in the module docs is unconditional, so it has to hold when
/// several writers race for one destination. Each stages under a name of its
/// own, and a reader either finds the file absent or finds one writer's whole
/// document. A shared staging name would show up here as a reader seeing JSON
/// that parses to two writers' values, or that does not parse at all.
#[test]
fn concurrent_writers_never_publish_a_partial_file() {
    const WRITERS: u64 = 8;
    const ENTRIES: usize = 20_000;

    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("contended.json");
    let whole_reads = std::sync::atomic::AtomicUsize::new(0);
    // Seeded, so every read below has to find a whole document rather than
    // proving nothing by racing ahead of the first write.
    write_to_json_file(&vec![0u64; ENTRIES], &path).expect("the seed write succeeds");

    std::thread::scope(|scope| {
        for writer in 0..WRITERS {
            let path = path.clone();
            scope.spawn(move || {
                let payload: Vec<u64> = vec![writer; ENTRIES];
                for _ in 0..5 {
                    write_to_json_file(&payload, &path).expect("the write succeeds");
                }
            });
        }
        scope.spawn(|| {
            for _ in 0..300 {
                match read_from_json_file::<Vec<u64>>(&path) {
                    Ok(read) => {
                        whole_reads.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                        assert_eq!(read.len(), ENTRIES, "a reader saw a short document");
                        assert!(
                            read.iter().all(|entry| *entry == read[0]),
                            "a reader saw two writers' values in one document"
                        );
                    }
                    // Before the first rename lands there is nothing to read.
                    Err(JsonFileError::Io(why)) if why.kind() == std::io::ErrorKind::NotFound => {}
                    Err(why) => panic!("a reader saw a partial file: {why}"),
                }
            }
        });
    });

    let read: Vec<u64> = read_from_json_file(&path).unwrap();
    assert_eq!(read.len(), ENTRIES);
    assert!(read.iter().all(|entry| *entry == read[0]));
    assert!(
        whole_reads.load(std::sync::atomic::Ordering::Relaxed) > 0,
        "the reader never got to read anything, so it proved nothing"
    );
}

/// Replacing a file must not widen it. These files can hold a payout schedule,
/// and a `0600` destination that comes back `0644` after a write is a silent
/// permission change.
#[cfg(unix)]
#[test]
fn a_replacement_keeps_the_destination_s_permissions() {
    use std::os::unix::fs::PermissionsExt;

    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("private.json");

    write_to_json_file(&sample(), &path).unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600)).unwrap();
    write_to_json_file(&sample(), &path).unwrap();

    let mode = std::fs::metadata(&path).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode, 0o600, "got {mode:o}");
}

/// The staging file is an implementation detail, so a successful write must not
/// leave one behind.
#[test]
fn a_successful_write_leaves_only_the_destination() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("only.json");

    write_to_json_file(&sample(), &path).unwrap();

    let left: Vec<PathBuf> = std::fs::read_dir(dir.path())
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .collect();
    assert_eq!(left, vec![path]);
}

/// A replacement that cannot complete reports the failure and cleans up after
/// itself. A directory at the destination is a rename the filesystem refuses.
#[test]
fn a_failed_replacement_reports_and_cleans_up() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("occupied.json");
    std::fs::create_dir(&path).unwrap();

    assert!(write_to_json_file(&sample(), &path).is_err());

    let left: Vec<PathBuf> = std::fs::read_dir(dir.path())
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .collect();
    assert_eq!(left, vec![path]);
}

/// A serialization failure must not destroy the file already on disk. The bytes
/// are built before anything is written, so a value that fails to serialize
/// leaves the previous contents untouched.
#[test]
fn a_failed_serialization_leaves_the_existing_file_intact() {
    struct AlwaysFailsToSerialize;

    impl Serialize for AlwaysFailsToSerialize {
        fn serialize<S: serde::Serializer>(&self, _serializer: S) -> Result<S::Ok, S::Error> {
            Err(serde::ser::Error::custom(
                "deliberate serialization failure",
            ))
        }
    }

    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("preserve.json");

    write_to_json_file(&sample(), &path).unwrap();
    let before = std::fs::read_to_string(&path).unwrap();

    assert!(write_to_json_file(&AlwaysFailsToSerialize, &path).is_err());

    let after = std::fs::read_to_string(&path).unwrap();
    assert_eq!(before, after);
}
