//! A route's call log on disk: `lelPolicy.callLog` (LEL #1382 slice 5,
//! D~lel:1382:s5-call-log-wiring).
//!
//! Layout under the configured directory:
//!
//! - `<jti>/<session>.jsonl`: one hash-chained [`crate::call_log`] file per
//!   MCP session, under a directory per token. orch knows the `jti` it
//!   minted, so that is where it looks. Created at the session's first
//!   `tools/call` and never resumed.
//! - `<jti>/<session>.head`: `{"count":N,"head":"<hex>"}`, written when the
//!   session ends. A session file with no head file is "unsealed".
//! - `route.jsonl`: decisions no proven session owns (no session, or an id
//!   that can't name a file). Resumed across restarts after [`verify`].
//!
//! Every failure fails closed: [`CallLogs::open`] refuses a directory it
//! can't trust, and [`CallLogs::record`] returns [`Unlogged`] when a line
//! could not be written, so the caller refuses the call. A session whose file
//! failed once stays refused; a route file that failed once refuses every
//! call until restart.

use std::collections::HashMap;
use std::fs::{File, OpenOptions};
use std::io::{self, BufReader, Write};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, PoisonError};

use crate::call_log::{CallLog, CallRecord, ChainError, verify};

/// The file for decisions no proven session owns.
pub const ROUTE_FILE: &str = "route.jsonl";

/// The longest `jti` or session id that names a file.
pub const MAX_ID: usize = 128;

/// Why a call-log directory can't be used.
#[derive(Debug, thiserror::Error)]
pub enum CallLogsError {
    /// The directory itself is unusable.
    #[error("callLog `{path}`: {reason}")]
    Dir {
        /// The configured directory.
        path: String,
        /// What is wrong with it.
        reason: String,
    },
    /// `route.jsonl` exists but its chain is broken.
    #[error("callLog `{path}`: {source}")]
    Chain {
        /// The route file.
        path: String,
        /// Where the chain broke.
        source: ChainError,
    },
}

/// A line could not be written, so the call must be refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("the call log could not be written")]
pub struct Unlogged;

enum Session {
    Open { jti: String, log: CallLog<File> },
    Failed,
}

/// A route's call-log directory.
pub struct CallLogs {
    root: PathBuf,
    /// `None` once a write failed: every later call is refused.
    route: Mutex<Option<CallLog<File>>>,
    sessions: Mutex<HashMap<String, Session>>,
}

impl std::fmt::Debug for CallLogs {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CallLogs")
            .field("root", &self.root)
            .finish_non_exhaustive()
    }
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Whether `id` may name a file: `[A-Za-z0-9_-]{1,128}`.
#[must_use]
pub fn valid_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= MAX_ID
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}

fn create_new(path: &Path) -> io::Result<File> {
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt as _;
        options.mode(0o600);
    }
    options.open(path)
}

/// Open (creating, mode 0600) the route file for reading and appending. It
/// must be a regular file with one link, and the same file the path names
/// after the open, so neither a symlink nor a hard link from another call-log
/// directory can redirect or share the chain.
fn open_route(path: &Path) -> io::Result<File> {
    let refuse = |why: &str| io::Error::new(io::ErrorKind::InvalidInput, why.to_owned());
    if let Ok(meta) = std::fs::symlink_metadata(path)
        && !meta.file_type().is_file()
    {
        return Err(refuse("must be a regular file, not a symlink"));
    }
    let mut options = OpenOptions::new();
    options.read(true).append(true).create(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt as _;
        options.mode(0o600);
    }
    let file = options.open(path)?;
    let opened = file.metadata()?;
    let named = std::fs::symlink_metadata(path)?;
    if !opened.is_file() || !named.file_type().is_file() {
        return Err(refuse("must be a regular file, not a symlink"));
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt as _;
        if (opened.dev(), opened.ino()) != (named.dev(), named.ino()) {
            return Err(refuse("changed while opening"));
        }
        if opened.nlink() != 1 {
            return Err(refuse("must not be hard-linked"));
        }
    }
    Ok(file)
}

impl CallLogs {
    /// Check `root` and open (or resume) its route file.
    ///
    /// # Errors
    /// `root` is relative, missing, a symlink, not a directory or not
    /// writable; or `route.jsonl` can't be read or fails [`verify`].
    pub fn open(root: &Path) -> Result<Self, CallLogsError> {
        let dir_err = |reason: String| CallLogsError::Dir {
            path: root.display().to_string(),
            reason,
        };
        if !root.is_absolute() {
            return Err(dir_err("must be an absolute path".into()));
        }
        let meta = std::fs::symlink_metadata(root).map_err(|e| dir_err(e.to_string()))?;
        if meta.file_type().is_symlink() || !meta.is_dir() {
            return Err(dir_err("must be a directory, not a symlink".into()));
        }
        let probe = root.join(format!(".probe-{}", std::process::id()));
        create_new(&probe).map_err(|e| dir_err(format!("not writable: {e}")))?;
        std::fs::remove_file(&probe).map_err(|e| dir_err(format!("probe: {e}")))?;

        let route = root.join(ROUTE_FILE);
        let file = open_route(&route).map_err(|e| dir_err(format!("{ROUTE_FILE}: {e}")))?;
        let head = verify(BufReader::new(&file)).map_err(|source| CallLogsError::Chain {
            path: route.display().to_string(),
            source,
        })?;
        Ok(CallLogs {
            root: root.to_owned(),
            route: Mutex::new(Some(CallLog::resume(file, head))),
            sessions: Mutex::new(HashMap::new()),
        })
    }

    /// The directory.
    #[must_use]
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// Whether the route file still takes lines. Once it doesn't, every call
    /// on the route is refused.
    #[must_use]
    pub fn route_ok(&self) -> bool {
        lock(&self.route).is_some()
    }

    /// Append `record`: to its session's file when it names a session and a
    /// `jti` that are both valid file names, otherwise to `route.jsonl`.
    ///
    /// # Errors
    /// [`Unlogged`] when the line was not written and flushed.
    pub fn record(&self, record: &CallRecord<'_>) -> Result<(), Unlogged> {
        match (record.session, record.jti) {
            (Some(session), Some(jti)) if valid_id(session) && valid_id(jti) => {
                self.session(session, jti, record)
            }
            _ => self.route(record),
        }
    }

    /// Append to `route.jsonl` only.
    ///
    /// # Errors
    /// [`Unlogged`] when the line was not written, or an earlier one failed.
    pub fn route(&self, record: &CallRecord<'_>) -> Result<(), Unlogged> {
        let mut route = lock(&self.route);
        let Some(log) = route.as_mut() else {
            return Err(Unlogged);
        };
        if let Err(err) = log.append(record) {
            rusty_log::error!(%err, root = %self.root.display(), "callLog route file failed; refusing every call");
            *route = None;
            return Err(Unlogged);
        }
        Ok(())
    }

    fn session(&self, session: &str, jti: &str, record: &CallRecord<'_>) -> Result<(), Unlogged> {
        let mut sessions = lock(&self.sessions);
        let entry = sessions
            .entry(session.to_owned())
            .or_insert_with(|| self.create(session, jti));
        let Session::Open { jti: owner, log } = entry else {
            return Err(Unlogged);
        };
        if owner != jti {
            // Session binding (#1375) should make this impossible; refuse
            // rather than mix two tokens' lines.
            rusty_log::error!(session, "callLog: a session changed token");
            return Err(Unlogged);
        }
        if let Err(err) = log.append(record) {
            rusty_log::error!(%err, session, "callLog session file failed; refusing the session");
            *entry = Session::Failed;
            return Err(Unlogged);
        }
        Ok(())
    }

    fn create(&self, session: &str, jti: &str) -> Session {
        let dir = self.root.join(jti);
        let file = std::fs::create_dir(&dir)
            .or_else(|e| match e.kind() {
                io::ErrorKind::AlreadyExists => Ok(()),
                _ => Err(e),
            })
            .and_then(|()| {
                let meta = std::fs::symlink_metadata(&dir)?;
                if meta.file_type().is_symlink() || !meta.is_dir() {
                    return Err(io::Error::other("token directory is not a directory"));
                }
                create_new(&dir.join(format!("{session}.jsonl")))
            });
        match file {
            Ok(file) => Session::Open {
                jti: jti.to_owned(),
                log: CallLog::new(file),
            },
            Err(err) => {
                rusty_log::error!(%err, session, "callLog: can't create the session file; refusing the session");
                Session::Failed
            }
        }
    }

    /// The session ended: sync its file and write `<session>.head`. A
    /// session that never called a tool has nothing to seal.
    ///
    /// # Errors
    /// Syncing or writing the head file failed; the witness then reads the
    /// session as unsealed.
    pub fn seal(&self, session: &str) -> io::Result<()> {
        let Some(Session::Open { jti, log }) = lock(&self.sessions).remove(session) else {
            return Ok(());
        };
        log.get_ref().sync_data()?;
        let head = log.head();
        let dir = self.root.join(&jti);
        let tmp = dir.join(format!("{session}.head.tmp"));
        let mut file = create_new(&tmp)?;
        writeln!(file, r#"{{"count":{},"head":"{}"}}"#, head.count, head.hash)?;
        file.sync_data()?;
        std::fs::rename(&tmp, dir.join(format!("{session}.head")))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::call_log::{Decision, GENESIS, Head};

    fn rec<'a>(session: Option<&'a str>, jti: Option<&'a str>, d: Decision) -> CallRecord<'a> {
        CallRecord {
            ts_ms: 1,
            session,
            jti,
            sub: Some("p/c/critic/1"),
            claim: Some("7"),
            tool: "sandbox_read",
            decision: d,
            reason: if d == Decision::Allow { "ok" } else { "lens" },
        }
    }

    fn read(path: &Path) -> Head {
        verify(BufReader::new(File::open(path).expect("open"))).expect("verifies")
    }

    #[test]
    fn ids_name_files_only_when_plain() {
        assert!(valid_id("abc-DEF_09"));
        assert!(!valid_id(""));
        assert!(!valid_id("../x"));
        assert!(!valid_id("a/b"));
        assert!(!valid_id(&"a".repeat(MAX_ID + 1)));
    }

    #[test]
    fn open_refuses_what_it_cannot_trust() {
        assert!(CallLogs::open(Path::new("relative")).is_err());
        let dir = tempfile::tempdir().expect("tempdir");
        assert!(CallLogs::open(&dir.path().join("missing")).is_err());
        let file = dir.path().join("file");
        std::fs::write(&file, "").expect("write");
        assert!(CallLogs::open(&file).is_err());
        #[cfg(unix)]
        {
            let link = dir.path().join("link");
            std::os::unix::fs::symlink(dir.path(), &link).expect("symlink");
            assert!(CallLogs::open(&link).is_err());
        }
        std::fs::write(dir.path().join(ROUTE_FILE), "garbage\n").expect("write");
        assert!(matches!(
            CallLogs::open(dir.path()),
            Err(CallLogsError::Chain { .. })
        ));
    }

    #[cfg(unix)]
    #[test]
    fn the_route_file_is_private_regular_and_unshared() {
        use std::os::unix::fs::PermissionsExt as _;
        let dir = tempfile::tempdir().expect("tempdir");
        drop(CallLogs::open(dir.path()).expect("opens"));
        let mode = std::fs::metadata(dir.path().join(ROUTE_FILE))
            .expect("route file")
            .permissions()
            .mode();
        assert_eq!(mode & 0o777, 0o600);

        let other = tempfile::tempdir().expect("tempdir");
        let route = other.path().join(ROUTE_FILE);
        std::os::unix::fs::symlink("/dev/null", &route).expect("symlink");
        assert!(CallLogs::open(other.path()).is_err(), "symlink refused");
        std::fs::remove_file(&route).expect("unlink");
        std::fs::hard_link(dir.path().join(ROUTE_FILE), &route).expect("hard link");
        assert!(CallLogs::open(other.path()).is_err(), "hard link refused");
        assert!(CallLogs::open(dir.path()).is_err(), "either side");
        std::fs::remove_file(&route).expect("unlink");
        std::fs::create_dir(&route).expect("dir");
        assert!(CallLogs::open(other.path()).is_err(), "directory refused");
    }

    #[test]
    fn session_lines_go_to_their_file_and_seal_writes_the_head() {
        let dir = tempfile::tempdir().expect("tempdir");
        let logs = CallLogs::open(dir.path()).expect("opens");
        logs.record(&rec(Some("s1"), Some("j1"), Decision::Allow))
            .expect("logged");
        logs.record(&rec(Some("s1"), Some("j1"), Decision::Deny))
            .expect("logged");
        let file = dir.path().join("j1/s1.jsonl");
        let head = read(&file);
        assert_eq!(head.count, 2);
        logs.seal("s1").expect("seals");
        let sealed = std::fs::read_to_string(dir.path().join("j1/s1.head")).expect("head file");
        assert_eq!(
            sealed,
            format!("{{\"count\":2,\"head\":\"{}\"}}\n", head.hash)
        );
        assert!(!dir.path().join("j1/s1.head.tmp").exists());
        logs.seal("never-called").expect("nothing to seal");
        assert_eq!(read(&dir.path().join(ROUTE_FILE)).hash, GENESIS);
    }

    #[test]
    fn unproven_callers_go_to_the_route_file_which_resumes() {
        let dir = tempfile::tempdir().expect("tempdir");
        {
            let logs = CallLogs::open(dir.path()).expect("opens");
            logs.record(&rec(None, Some("j1"), Decision::Deny))
                .expect("logged");
            logs.record(&rec(Some("../x"), Some("j1"), Decision::Deny))
                .expect("logged");
        }
        let logs = CallLogs::open(dir.path()).expect("reopens");
        logs.record(&rec(Some("s"), None, Decision::Deny))
            .expect("logged");
        assert_eq!(read(&dir.path().join(ROUTE_FILE)).count, 3);
        assert!(!dir.path().join("j1").exists());
    }

    #[test]
    fn an_existing_session_file_is_never_resumed() {
        let dir = tempfile::tempdir().expect("tempdir");
        std::fs::create_dir(dir.path().join("j1")).expect("mkdir");
        std::fs::write(dir.path().join("j1/s1.jsonl"), "").expect("write");
        let logs = CallLogs::open(dir.path()).expect("opens");
        assert_eq!(
            logs.record(&rec(Some("s1"), Some("j1"), Decision::Allow)),
            Err(Unlogged)
        );
        assert_eq!(
            logs.record(&rec(Some("s1"), Some("j1"), Decision::Allow)),
            Err(Unlogged),
            "the session stays refused"
        );
    }

    #[test]
    fn a_session_cannot_change_token() {
        let dir = tempfile::tempdir().expect("tempdir");
        let logs = CallLogs::open(dir.path()).expect("opens");
        logs.record(&rec(Some("s1"), Some("j1"), Decision::Allow))
            .expect("logged");
        assert_eq!(
            logs.record(&rec(Some("s1"), Some("j2"), Decision::Allow)),
            Err(Unlogged)
        );
    }
}
