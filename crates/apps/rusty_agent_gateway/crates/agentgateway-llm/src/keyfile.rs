//! `backendAuth.keyFile`: a provider key read from a file, and read again
//! whenever the file changes (#1412, D340).
//!
//! The case it exists for is a subscription login that another program keeps
//! fresh, such as the Claude CLI's `~/.claude/.credentials.json`, whose
//! access token lasts hours. A key read once at startup goes stale while the
//! gateway runs on.
//!
//! Each request checks the file's metadata, which is cheap, and reads it again
//! only when its modification time, length or inode moved. The gateway never
//! writes the file and never refreshes the login itself. Nothing here watches
//! the file or runs a timer: a reload happens on the request that needs it.
//!
//! The key never appears in a log, an error or `Debug` output. Errors name
//! the route, the path, the pointer and what went wrong. A JSON error carries
//! only its line and column, because serde's message can quote the text it
//! choked on.

use std::fs::{File, Metadata};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::SystemTime;

use agentgateway_config::KeyFile;

/// Why a key file could not give a key, with where it came from.
#[derive(Debug, thiserror::Error)]
#[error("{at}.backendAuth.keyFile `{path}`{pointer}: {failure}")]
pub struct KeyFileError {
    at: String,
    path: String,
    pointer: Pointer,
    failure: Failure,
}

/// The pointer as shown in an error: empty when there is none.
#[derive(Debug)]
struct Pointer(Option<String>);

impl std::fmt::Display for Pointer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match &self.0 {
            Some(pointer) => write!(f, " at `{pointer}`"),
            None => Ok(()),
        }
    }
}

/// What went wrong reading a key file. Never holds any of its content.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
enum Failure {
    #[error("the path must be absolute")]
    NotAbsolute,
    #[error("cannot be read ({0})")]
    Unreadable(std::io::ErrorKind),
    #[error("is not a regular file")]
    NotAFile,
    #[error("is larger than {MAX_LEN} bytes")]
    TooLarge,
    #[error("is not valid JSON (line {line}, column {column})")]
    Json { line: usize, column: usize },
    #[error("the pointer names nothing in the file")]
    NoValue,
    #[error("the pointer names something other than a string")]
    NotString,
    #[error("the key is empty")]
    Empty,
}

/// The most a key file may hold. A credentials file is well under 1 KiB;
/// the cap keeps a wrong or runaway file from filling the gateway's memory.
const MAX_LEN: u64 = 64 * 1024;

/// A file's identity as far as a reload cares: any change means read again.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Stamp {
    modified: Option<SystemTime>,
    len: u64,
    inode: u64,
}

impl Stamp {
    fn of(metadata: &Metadata) -> Self {
        Stamp {
            modified: metadata.modified().ok(),
            len: metadata.len(),
            inode: inode(metadata),
        }
    }
}

#[cfg(unix)]
fn inode(metadata: &Metadata) -> u64 {
    std::os::unix::fs::MetadataExt::ino(metadata)
}

#[cfg(not(unix))]
fn inode(_: &Metadata) -> u64 {
    0
}

/// A key that must never be printed.
struct Secret(String);

impl std::fmt::Debug for Secret {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("[redacted]")
    }
}

/// What the last reads found.
#[derive(Debug)]
struct State {
    /// The file as it was when `key` was read from it.
    stamp: Stamp,
    key: Secret,
    /// The file as it was at the last failed read that was logged, so a
    /// broken file is reported once rather than on every request. `None`
    /// inside means its metadata could not be read either.
    warned: Option<Option<Stamp>>,
}

/// A provider key kept in step with its file.
#[derive(Debug)]
pub struct FileKey {
    at: String,
    path: PathBuf,
    pointer: Option<String>,
    state: Mutex<State>,
}

impl FileKey {
    /// Reads the key for the first time.
    ///
    /// # Errors
    /// The path is relative, or the file gives no key: unreadable, not JSON,
    /// nothing or not a string at the pointer, or empty. The route is not
    /// built, so a gateway never starts with no key it was told to use.
    pub fn load(config: &KeyFile, at: &str) -> Result<Self, KeyFileError> {
        let error = |failure| KeyFileError {
            at: at.to_string(),
            path: config.path.display().to_string(),
            pointer: Pointer(config.json_pointer.clone()),
            failure,
        };
        if !config.path.is_absolute() {
            return Err(error(Failure::NotAbsolute));
        }
        let (stamp, key) = read(&config.path, config.json_pointer.as_deref()).map_err(error)?;
        Ok(FileKey {
            at: at.to_string(),
            path: config.path.clone(),
            pointer: config.json_pointer.clone(),
            state: Mutex::new(State {
                stamp,
                key: Secret(key),
                warned: None,
            }),
        })
    }

    /// The key as the file holds it now.
    ///
    /// When the file changed but cannot give a key, the last good key is
    /// kept and the failure is logged once for that state of the file; the
    /// next request tries again.
    pub fn current(&self) -> String {
        let mut state = match self.state.lock() {
            Ok(state) => state,
            // A panic while holding the lock left the state as it was; the
            // last good key in it is still the best answer.
            Err(poisoned) => poisoned.into_inner(),
        };
        let now = std::fs::metadata(&self.path).map(|m| Stamp::of(&m));
        if now.as_ref().is_ok_and(|stamp| *stamp == state.stamp) {
            return state.key.0.clone();
        }
        match now
            .map_err(|e| Failure::Unreadable(e.kind()))
            .and_then(|_| read(&self.path, self.pointer.as_deref()))
        {
            Ok((stamp, key)) => {
                state.stamp = stamp;
                state.key = Secret(key);
                state.warned = None;
            }
            Err(failure) => {
                let seen = std::fs::metadata(&self.path).ok().map(|m| Stamp::of(&m));
                if state.warned != Some(seen) {
                    state.warned = Some(seen);
                    rusty_log::warn!(
                        route = %self.at,
                        path = %self.path.display(),
                        %failure,
                        "keeping the last key: the key file changed but gives no key"
                    );
                }
            }
        }
        state.key.0.clone()
    }
}

/// The file's stamp and the key in it.
///
/// The stamp comes from the opened file, before its bytes are read, so a
/// write that lands during the read leaves a stamp that differs from the
/// file's next one, and the next request reads again. Only a regular file of
/// at most [`MAX_LEN`] bytes is read: a FIFO or device could block the
/// request, and an unbounded read could exhaust memory.
fn read(path: &Path, pointer: Option<&str>) -> Result<(Stamp, String), Failure> {
    let unreadable = |e: std::io::Error| Failure::Unreadable(e.kind());
    let file = open(path)?;
    let metadata = file.metadata().map_err(unreadable)?;
    if !metadata.is_file() {
        return Err(Failure::NotAFile);
    }
    let stamp = Stamp::of(&metadata);
    let mut bytes = Vec::new();
    file.take(MAX_LEN + 1)
        .read_to_end(&mut bytes)
        .map_err(unreadable)?;
    if bytes.len() as u64 > MAX_LEN {
        return Err(Failure::TooLarge);
    }
    let text = String::from_utf8(bytes)
        .map_err(|_| Failure::Unreadable(std::io::ErrorKind::InvalidData))?;
    let key = extract(&text, pointer)?;
    Ok((stamp, key))
}

/// Opens a file for reading without waiting on a writer: a FIFO opens at
/// once and is then refused as not a regular file. On a regular file
/// `O_NONBLOCK` changes nothing.
#[cfg(unix)]
fn open(path: &Path) -> Result<File, Failure> {
    use std::os::unix::fs::OpenOptionsExt;
    std::fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NONBLOCK)
        .open(path)
        .map_err(|e| Failure::Unreadable(e.kind()))
}

/// Opens a file for reading. Windows can't open a directory as a file, so
/// one is refused by its metadata first, as on Unix, not as unreadable.
#[cfg(not(unix))]
fn open(path: &Path) -> Result<File, Failure> {
    let unreadable = |e: std::io::Error| Failure::Unreadable(e.kind());
    if !std::fs::metadata(path).map_err(unreadable)?.is_file() {
        return Err(Failure::NotAFile);
    }
    File::open(path).map_err(unreadable)
}

/// The key in a file's text: the whole text, or the string at `pointer`.
fn extract(text: &str, pointer: Option<&str>) -> Result<String, Failure> {
    let raw = match pointer {
        None => text.to_string(),
        Some(pointer) => {
            let value: serde_json::Value =
                serde_json::from_str(text).map_err(|e| Failure::Json {
                    line: e.line(),
                    column: e.column(),
                })?;
            match value.pointer(pointer) {
                None => return Err(Failure::NoValue),
                Some(serde_json::Value::String(key)) => key.clone(),
                Some(_) => return Err(Failure::NotString),
            }
        }
    };
    let key = raw.trim();
    if key.is_empty() {
        return Err(Failure::Empty);
    }
    Ok(key.to_string())
}

#[cfg(test)]
mod tests;
