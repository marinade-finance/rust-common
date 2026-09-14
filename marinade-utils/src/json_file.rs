//! Read and write a JSON file, one path type in both directions.
//!
//! The two bodies are deliberately **not** mirror images, and neither difference
//! is untidiness — both are observable behaviour a consumer depends on:
//!
//! - **The write pretty-prints.** The output files are committed, diffed and
//!   reviewed, so `to_string` / `to_writer` would reflow every settlement,
//!   stake-meta and rewards JSON into one line.
//! - **The read streams.** `from_reader` over a `BufReader`, never a whole
//!   `String` first: a stake-meta collection is large and buffering one entire
//!   is a real memory cost.
//!
//! So the write builds a `String` and `write_all`s it, while the read goes
//! straight through the reader.
//!
//! **The write replaces, it does not truncate.** The bytes go to a temporary
//! sibling of the destination, are flushed to disk, and only then take the
//! destination's name. An out-of-space or interrupted write therefore leaves
//! the previous file whole rather than a half-written one, and no reader ever
//! sees the destination empty — including when several writers race for one
//! destination, since each stages under a name of its own.
//!
//! Two things the rename does that a caller should know: the destination keeps
//! the permissions it already had, while a file this creates lands at `0600`;
//! and a destination that is a symlink is **replaced** by a regular file rather
//! than written through.
//!
//! **Errors are undecorated on purpose.** [`JsonFileError`] delegates its
//! `Display` to the underlying IO or serde error, so `File::open(p)?` reports
//! "No such file or directory (os error 2)" without naming the file. A consumer
//! that wants the path back adds it at the call site, where it can also name the
//! CLI flag a library cannot know.

use std::fs::File;
use std::io::{BufReader, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use serde::Serialize;
use serde::de::DeserializeOwned;

/// What reading or writing a JSON file can fail with.
///
/// Owned by this crate rather than `anyhow`, so a consumer's public API is not
/// forced to take `anyhow` as a dependency. `#[error(transparent)]` keeps the
/// message the underlying error's own — see the module docs on undecorated
/// errors.
#[derive(Debug, thiserror::Error)]
pub enum JsonFileError {
    #[error(transparent)]
    Io(#[from] std::io::Error),
    #[error(transparent)]
    Json(#[from] serde_json::Error),
}

/// Read a `T` out of a JSON file.
///
/// `impl AsRef<Path>` rather than `&Path` because most call sites hold a
/// `String`/`&str`: there is no `Deref` from `str` to `Path` — that conversion
/// exists only through `AsRef` — so `&Path` would put a `Path::new(...)` at
/// every one of them.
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
/// contract — see the module docs.
pub fn write_to_json_file<T: Serialize>(
    data: &T,
    path: impl AsRef<Path>,
) -> Result<(), JsonFileError> {
    let path = path.as_ref();
    // Serialize first, so a value that cannot serialize never reaches the
    // filesystem — not even as a temporary file to clean up.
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

/// Counts staged writes, so two writers in one process do not pick one name.
/// It is the cheap half of the answer; the guarantee is
/// [`create_staging_file`], which refuses a name already taken.
static STAGED_WRITES: AtomicU64 = AtomicU64::new(0);

/// How many names to try before giving up. Reaching the end means something is
/// creating staging files as fast as this loop names them, which is a broken
/// system rather than contention to wait out.
const STAGING_ATTEMPTS: u32 = 32;

/// Where the bytes are staged before they take `path`'s name.
///
/// A **sibling** of the destination: `rename` is atomic only within one
/// filesystem, so staging under `/tmp` would silently become a copy across a
/// mount boundary — or fail. The name is unique per call, which is what makes
/// concurrent writers of one destination safe rather than merely unlikely to
/// collide.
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

/// Creates the staging file, and **wins its name or fails**: `create_new`
/// refuses a file that already exists rather than truncating it, so no two
/// writers can ever share one. The counter in the name is not enough on its own
/// — two processes that a container runtime each gave pid 1 compute the same
/// first name on a shared volume — and truncating a name someone else is
/// filling is how a torn destination gets published.
///
/// It opens at `0600` rather than at the umask, so the window between creating
/// the file and taking the destination's permissions is not one where a payout
/// schedule is world-readable.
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

/// The rename is a durable replacement only if the bytes are on the device
/// before it happens: without the `sync_all` a crash can leave the destination
/// name pointing at an empty file.
///
/// The staged file also takes over the permissions of the destination it is
/// about to become, so replacing a `0600` file does not widen it.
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
            // durability guarantee rather than a failed write — and some
            // filesystems refuse to sync a directory handle at all.
            eprintln!("could not sync {}: {why}", parent.display());
        }
    }
}

fn remove_after_failure(path: &Path) {
    if let Err(why) = std::fs::remove_file(path) {
        // The write error the caller is about to get is the one that matters,
        // so this one cannot be returned — but a staging file that will not
        // delete is worth a line on stderr.
        eprintln!(
            "could not remove the staging file {}: {why}",
            path.display()
        );
    }
}
