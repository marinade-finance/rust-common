//! Reads and writes a JSON file, taking one path type in both directions.
//!
//! The two bodies are not mirror images, and neither difference is untidiness.
//! Both are behaviour a consumer can see and depends on.
//!
//! The write pretty-prints. These output files get committed, diffed and
//! reviewed, so `to_string` or `to_writer` would reflow every settlement,
//! stake-meta and rewards JSON into one line. The read streams instead, through
//! `from_reader` over a `BufReader` and never a whole `String` first, because a
//! stake-meta collection is large and buffering one entire costs real memory.
//! So the write builds a `String` and `write_all`s it, while the read goes
//! straight through the reader.
//!
//! The write replaces rather than truncates. The bytes go to a temporary
//! sibling of the destination, get flushed to disk, and only then take the
//! destination's name. An out-of-space or interrupted write therefore leaves the
//! previous file whole instead of a half-written one, and no reader ever sees
//! the destination empty. That holds when several writers race for one
//! destination too, since each stages under a name of its own.
//!
//! The rename does three things worth knowing about. The destination keeps
//! whatever permissions it already had, while a file this creates lands at
//! `0600`. A destination that is a symlink gets replaced by a regular file
//! rather than written through. And a hardlinked destination diverges, because
//! this repoints the name at a new inode instead of rewriting the old one.
//!
//! Errors carry no decoration on purpose. [`JsonFileError`] delegates its
//! `Display` to the underlying IO or serde error, so `File::open(p)?` reports
//! "No such file or directory (os error 2)" without naming the file. A consumer
//! that wants the path back adds it at the call site, which is also where it can
//! name the CLI flag a library has no way to know about.

use std::fs::File;
use std::io::{BufReader, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use serde::Serialize;
use serde::de::DeserializeOwned;

/// What reading or writing a JSON file can fail with.
///
/// This crate owns the type rather than reaching for `anyhow`, so a consumer's
/// public API does not have to take `anyhow` as a dependency.
/// `#[error(transparent)]` leaves the message as the underlying error's own; the
/// module docs say why.
#[derive(Debug, thiserror::Error)]
pub enum JsonFileError {
    #[error(transparent)]
    Io(#[from] std::io::Error),
    #[error(transparent)]
    Json(#[from] serde_json::Error),
}

/// Read a `T` out of a JSON file.
///
/// It takes `impl AsRef<Path>` rather than `&Path` because most call sites hold
/// a `String` or a `&str`, and `str` does not `Deref` to `Path`. That conversion
/// only exists through `AsRef`, so `&Path` would put a `Path::new(...)` at every
/// one of them.
pub fn read_from_json_file<T: DeserializeOwned>(
    path: impl AsRef<Path>,
) -> Result<T, JsonFileError> {
    let file = File::open(path)?;
    let reader = BufReader::new(file);
    let result: T = serde_json::from_reader(reader)?;

    Ok(result)
}

/// Write `data` to a JSON file, pretty-printed, replacing what is there.
///
/// The pretty-printing and the atomic replacement are both part of the
/// contract. The module docs say why.
pub fn write_to_json_file<T: Serialize>(
    data: &T,
    path: impl AsRef<Path>,
) -> Result<(), JsonFileError> {
    let path = path.as_ref();
    // Serialize first, so a value that cannot serialize never reaches the
    // filesystem at all, not even as a temporary file to clean up.
    let json = serde_json::to_string_pretty(data)?;
    let (file, staged) = create_staging_file(path)?;
    if let Err(why) = write_and_sync(file, &staged, json.as_bytes(), path) {
        remove_after_failure(&staged);
        return Err(why);
    }
    if let Err(why) = std::fs::rename(&staged, path) {
        remove_after_failure(&staged);
        return Err(why.into());
    }
    sync_parent_directory(path);

    Ok(())
}

/// Counts staged writes, so two writers in one process do not pick the same
/// name. It is the cheap half of the answer. The guarantee is
/// [`create_staging_file`], which refuses a name that is already taken.
static STAGED_WRITES: AtomicU64 = AtomicU64::new(0);

/// How many names to try before giving up. Reaching the end means something is
/// creating staging files as fast as this loop names them, which is a broken
/// system rather than contention to wait out.
const STAGING_ATTEMPTS: u32 = 32;

/// Where the bytes are staged before they take `path`'s name.
///
/// It stages beside the destination, because `rename` is only atomic within one
/// filesystem: staging under `/tmp` would quietly turn into a copy across a
/// mount boundary, or fail outright. The name is unique per call, which is what
/// makes concurrent writers of one destination safe rather than merely unlikely
/// to collide.
fn staging_path(path: &Path) -> PathBuf {
    let mut name = std::ffi::OsString::from(".");
    name.push(path.file_name().unwrap_or(std::ffi::OsStr::new("json")));
    name.push(format!(
        ".{}.{}.tmp",
        std::process::id(),
        STAGED_WRITES.fetch_add(1, Ordering::Relaxed)
    ));

    path.with_file_name(name)
}

/// Creates the staging file, and either wins its name or fails. `create_new`
/// refuses a file that already exists instead of truncating it, so no two
/// writers can ever share one. The counter in the name is not enough by itself,
/// because two processes a container runtime each gave pid 1 compute the same
/// first name on a shared volume, and truncating a name someone else is filling
/// is how a torn destination gets published.
///
/// It opens at `0600` rather than at the umask, so a payout schedule is never
/// world-readable in the window between creating the file and taking the
/// destination's permissions.
fn create_staging_file(destination: &Path) -> Result<(File, PathBuf), JsonFileError> {
    let mut taken = None;
    for _ in 0..STAGING_ATTEMPTS {
        let staged = staging_path(destination);
        let mut options = std::fs::OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
        match options.open(&staged) {
            Ok(file) => return Ok((file, staged)),
            Err(why) if why.kind() == std::io::ErrorKind::AlreadyExists => taken = Some(why),
            Err(why) => return Err(why.into()),
        }
    }

    Err(taken
        .expect("the loop returns on the first attempt that is not a taken name")
        .into())
}

/// The rename is a durable replacement only if the bytes reached the device
/// first. Without the `sync_all`, a crash can leave the destination name
/// pointing at an empty file.
///
/// The staged file also takes on the permissions of the destination it is about
/// to become, so replacing a `0600` file does not widen it.
fn write_and_sync(
    mut file: File,
    staged: &Path,
    bytes: &[u8],
    destination: &Path,
) -> Result<(), JsonFileError> {
    if let Ok(existing) = std::fs::metadata(destination) {
        std::fs::set_permissions(staged, existing.permissions())?;
    }
    file.write_all(bytes)?;
    file.sync_all()?;

    Ok(())
}

/// A renamed-into-place file is only as durable as the directory entry that
/// names it, and that entry lives in the parent directory's own data. Without
/// this, a crash right after a successful write can leave the destination
/// pointing at nothing.
fn sync_parent_directory(path: &Path) {
    let parent = match path.parent() {
        // A bare filename renames within the current directory.
        Some(parent) if parent.as_os_str().is_empty() => Path::new("."),
        Some(parent) => parent,
        None => return,
    };
    match File::open(parent).and_then(|dir| dir.sync_all()) {
        Ok(()) => {}
        Err(why) => {
            // The bytes and the rename both succeeded, so this is a weaker
            // durability guarantee rather than a failed write. Some filesystems
            // also refuse to sync a directory handle at all.
            eprintln!("could not sync {}: {why}", parent.display());
        }
    }
}

fn remove_after_failure(path: &Path) {
    if let Err(why) = std::fs::remove_file(path) {
        // The write error the caller is about to get is the one that matters,
        // so this one cannot be returned. A staging file that will not delete is
        // still worth a line on stderr.
        eprintln!(
            "could not remove the staging file {}: {why}",
            path.display()
        );
    }
}
