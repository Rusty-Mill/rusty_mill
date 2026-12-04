//! Sessions that survive a server restart (C45): the store directory holds
//! the model as `rusty_multimodal_db_engine` records (`sessions.mmap` and
//! its companions; rusty_term D73) and one RTCP v6 screen per block
//! (`<block>.rtcp`). Screens are files, not records: the engine keeps every
//! record in memory and logs each change, and a screen is megabytes that
//! the server already holds as a grid (D76).
//!
//! A block's history past its scrollback is spooled beside them, in
//! `<block>.spool/` (C70, [`crate::spool`]), written as lines leave the
//! grid rather than at a save, and deleted with the block.
//!
//! A save writes screens first, each to a `.tmp` beside it renamed over the
//! old one, then the changed session records, so a run that dies midway
//! leaves records with screens at least as new. The directory is locked
//! while a server holds it. A store that cannot be read is moved aside and
//! the server starts empty: a bad store never stops a start.

mod record;

use std::collections::BTreeSet;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};

use crate::park::Unsealed;
use rusty_multimodal_db_engine::dir_lock::DirLock;
use rusty_multimodal_db_engine::generic::query::{AllIds, GetById};
use rusty_multimodal_db_engine::generic::{
    DeleteError, GenericMmapStore, InsertError, ReplaceError,
};
use rusty_mux_core::BlockId;
use rusty_term_core::{AnsiParser, Grid};

use crate::spool::Spool;
use record::{ByGenerated, ByOrder, SessionRecord};
pub(crate) use record::{Manifest, Started};

const SESSIONS: &str = "sessions.mmap";
const LOCK: &str = "server.lock";
const SCREEN: &str = "rtcp";
/// The directory of the sealing key, and its file (C28).
const KEYS: &str = "keys";
const KEY_FILE: &str = "parking.key";
const SPOOL: &str = "spool";
const UPLOAD: &str = "upload";
/// Saves between compactions of the engine's insert log.
const COMPACT_EVERY: u32 = 64;

type Sessions = GenericMmapStore<SessionRecord, ByGenerated, ByOrder>;

/// A store directory, made owner-only and locked. Clones share it.
#[derive(Clone)]
pub(crate) struct Store {
    dir: PathBuf,
    /// Seals each saved screen (C28).
    keys: Arc<crate::park::Keys>,
    inner: Arc<Mutex<Inner>>,
}

struct Inner {
    /// `None` until [`Store::load`] opens it.
    sessions: Option<Sessions>,
    /// The newest save written, so saves land one at a time and an older
    /// one finishing late never overwrites a newer one.
    written: u64,
    saves: u32,
    /// Held from open to drop, through a [`Store::set_aside`] too.
    _lock: DirLock,
}

/// What a store held: the manifest and each block's screen it could read.
pub(crate) struct Loaded {
    pub(crate) manifest: Manifest,
    pub(crate) screens: Vec<(BlockId, Grid, AnsiParser)>,
}

impl Store {
    /// Opens `dir`, making it (and its parents) if missing, and locks it;
    /// refused while another server holds it. On Windows `dir` may not be
    /// a junction or link itself.
    pub(crate) fn open(dir: PathBuf) -> io::Result<Self> {
        let dir = make_private_dir(&dir)?;
        let lock = DirLock::acquire(&dir, LOCK).map_err(io::Error::other)?;
        let inner = Inner {
            sessions: None,
            written: 0,
            saves: 0,
            _lock: lock,
        };
        let keys = crate::park::Keys::open(&dir.join(KEYS))?;
        Ok(Self {
            dir,
            keys: Arc::new(keys),
            inner: Arc::new(Mutex::new(inner)),
        })
    }

    fn inner(&self) -> io::Result<MutexGuard<'_, Inner>> {
        self.inner
            .lock()
            .map_err(|_| io::Error::other("an earlier save panicked"))
    }

    fn screen(&self, block: BlockId) -> PathBuf {
        self.dir.join(format!("{block}.{SCREEN}"))
    }

    fn spool_dir(&self, block: BlockId) -> PathBuf {
        self.dir.join(format!("{block}.{SPOOL}"))
    }

    /// The store directory.
    pub(crate) fn dir(&self) -> &Path {
        &self.dir
    }

    /// Opens `block`'s history spool, making it if missing.
    pub(crate) fn spool(&self, block: BlockId) -> io::Result<Spool> {
        Spool::open(self.spool_dir(block))
    }

    /// Deletes `block`'s spool, if any: the block closed. Its handle must be
    /// dropped first, for Windows to let the files go.
    pub(crate) fn remove_spool(&self, block: BlockId) -> io::Result<()> {
        match fs::remove_dir_all(self.spool_dir(block)) {
            Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e),
            _ => Ok(()),
        }
    }

    /// Where `block`'s uploaded files are kept, made or not.
    pub(crate) fn upload_path(&self, block: BlockId) -> PathBuf {
        self.dir.join(format!("{block}.{UPLOAD}"))
    }

    /// `block`'s folder of uploaded files (C82), made owner-only if missing.
    pub(crate) fn upload_dir(&self, block: BlockId) -> io::Result<PathBuf> {
        make_private_dir(&self.dir.join(format!("{block}.{UPLOAD}")))
    }

    /// Opens the session records and returns what they hold, `Ok(None)`
    /// when they hold no session. Records that cannot be read are an error; a screen
    /// that cannot be read is skipped with a warning, so its block
    /// restarts blank.
    pub(crate) fn load(&self) -> Result<Option<Loaded>, String> {
        let mut inner = self.inner().map_err(|e| e.to_string())?;
        let path = self.dir.join(SESSIONS);
        if !path.exists() {
            let empty = Sessions::create(Vec::new(), &path)
                .map_err(|e| format!("creating {SESSIONS}: {e}"))?;
            inner.sessions = Some(empty);
            self.remove_orphan_spools(&Manifest::default());
            return Ok(None);
        }
        let sessions =
            Sessions::open_portable(&path).map_err(|e| format!("reading {SESSIONS}: {e}"))?;
        let records: Vec<_> = sessions
            .all_ids()
            .into_iter()
            .filter_map(|id| sessions.get(id))
            .collect();
        inner.sessions = Some(sessions);
        if records.is_empty() {
            self.remove_orphan_spools(&Manifest::default());
            return Ok(None);
        }
        let manifest = record::manifest(records)?;
        self.remove_orphan_spools(&manifest);
        let screens = manifest
            .started
            .keys()
            .filter_map(|block| self.load_screen(*block))
            .collect();
        Ok(Some(Loaded { manifest, screens }))
    }

    /// Deletes the spools and uploads of blocks `manifest` does not hold:
    /// closed while a crash kept them. Only at load, before any block starts, so
    /// a new block's spool is never taken for one. A failure is a warning.
    fn remove_orphan_spools(&self, manifest: &Manifest) {
        let Ok(entries) = fs::read_dir(&self.dir) else {
            return;
        };
        for path in entries.filter_map(|e| e.ok()).map(|e| e.path()) {
            let orphan = path
                .file_name()
                .and_then(|n| n.to_str())
                .and_then(|n| {
                    n.strip_suffix(&format!(".{SPOOL}"))
                        .or_else(|| n.strip_suffix(&format!(".{UPLOAD}")))
                })
                .and_then(|id| id.parse().ok())
                .map(BlockId::from_uuid)
                .is_some_and(|block| !manifest.started.contains_key(&block));
            if orphan && let Err(e) = fs::remove_dir_all(&path) {
                eprintln!("rusty-mux-server: removing {}: {e}", path.display());
            }
        }
    }

    fn load_screen(&self, block: BlockId) -> Option<(BlockId, Grid, AnsiParser)> {
        let data = match fs::read(self.screen(block)) {
            Ok(data) => data,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return None,
            Err(e) => return warn(block, &e.to_string()),
        };
        let data = match self.keys.open_sealed(block, &data) {
            Ok(plain) => plain,
            // A screen saved before C28; the next save seals it.
            Err(Unsealed::Plain) => data,
            Err(Unsealed::NoKey(id)) => {
                return warn(block, &format!("sealed under key {id}, which is not held"));
            }
            Err(Unsealed::Damaged) => return warn(block, "its seal does not open"),
        };
        match crate::checkpoint::restore(&data) {
            Ok((grid, parser)) => Some((block, grid, parser)),
            Err(e) => warn(block, &e),
        }
    }

    /// Writes the screens given, then the session records that changed,
    /// then removes screens of blocks the manifest no longer holds;
    /// skipped, and `Ok`, when a save numbered `generation` or later has
    /// been written already.
    pub(crate) fn save(
        &self,
        generation: u64,
        manifest: &Manifest,
        screens: &[(BlockId, Vec<u8>)],
    ) -> io::Result<()> {
        let mut inner = self.inner()?;
        if generation <= inner.written {
            return Ok(());
        }
        for (block, data) in screens {
            replace(&self.screen(*block), &self.keys.seal(*block, data)?)?;
        }
        let sessions = inner
            .sessions
            .as_mut()
            .ok_or_else(|| io::Error::other("the store was never loaded"))?;
        sync(sessions, record::records(manifest))?;
        inner.saves += 1;
        if inner.saves % COMPACT_EVERY == 0
            && let Some(sessions) = inner.sessions.as_mut()
        {
            sessions.compact().map_err(io::Error::other)?;
        }
        for entry in fs::read_dir(&self.dir)? {
            let path = entry?.path();
            if is_stale(&path, manifest) {
                fs::remove_file(&path)?;
            }
        }
        inner.written = generation;
        Ok(())
    }

    /// Moves an unreadable store's files to `<dir>.bad-<seconds>` and
    /// starts a new empty one in their place. The lock file stays, held
    /// throughout, so no other server opens the store meanwhile; so does the
    /// audit log, which is open and is no store data.
    pub(crate) fn set_aside(&self) -> io::Result<PathBuf> {
        let mut inner = self.inner()?;
        // Windows moves no file that is open.
        inner.sessions = None;
        let secs = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_secs());
        let mut aside = self.dir.clone().into_os_string();
        aside.push(format!(".bad-{secs}"));
        let aside = make_private_dir(Path::new(&aside))?;
        for entry in fs::read_dir(&self.dir)? {
            let name = entry?.file_name();
            if name != LOCK && name != KEYS && name != crate::audit::DIR {
                fs::rename(self.dir.join(&name), aside.join(&name))?;
            }
        }
        // The key stays with the live store, which goes on sealing under it,
        // and a copy goes with the screens it sealed.
        let kept = make_private_dir(&aside.join(KEYS))?;
        fs::copy(self.dir.join(KEYS).join(KEY_FILE), kept.join(KEY_FILE))?;
        let path = self.dir.join(SESSIONS);
        inner.sessions = Some(Sessions::create(Vec::new(), &path).map_err(io::Error::other)?);
        Ok(aside)
    }
}

/// Makes the stored sessions `records`: inserts the new, replaces the
/// changed, deletes the gone; an unchanged session writes nothing.
fn sync(sessions: &mut Sessions, records: Vec<SessionRecord>) -> io::Result<()> {
    let keep: BTreeSet<_> = records.iter().map(|r| r.id).collect();
    for record in records {
        match sessions.get(record.id) {
            Some(old) if old == record => {}
            Some(_) => sessions.replace(record).map_err(|e| match e {
                ReplaceError::NotFound(id) => io::Error::other(format!("session {id} vanished")),
                ReplaceError::Durability(e) => io::Error::other(e),
            })?,
            None => sessions.insert(record).map_err(|e| match e {
                InsertError::Duplicate(id) => io::Error::other(format!("session {id} twice")),
                InsertError::Durability(e) => io::Error::other(e),
            })?,
        }
    }
    let gone: Vec<_> = sessions
        .all_ids()
        .into_iter()
        .filter(|id| !keep.contains(id))
        .collect();
    for id in gone {
        sessions.delete(id).map_err(|e| match e {
            DeleteError::NotFound(id) => io::Error::other(format!("session {id} vanished")),
            DeleteError::Durability(e) => io::Error::other(e),
        })?;
    }
    Ok(())
}

fn warn<T>(block: BlockId, why: &str) -> Option<T> {
    eprintln!(
        "rusty-mux-server: block {block}'s saved screen is unreadable, restarting it blank: {why}"
    );
    None
}

/// A screen file whose block is gone, or a leftover `.tmp`.
fn is_stale(path: &Path, manifest: &Manifest) -> bool {
    let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
        return false;
    };
    if name.ends_with(".tmp") {
        return true;
    }
    let Some(id) = name.strip_suffix(&format!(".{SCREEN}")) else {
        return false;
    };
    id.parse()
        .map(BlockId::from_uuid)
        .is_ok_and(|block| !manifest.started.contains_key(&block))
}

/// Writes `data` to `path` through a `.tmp` beside it, synced before the
/// rename so a crash leaves the old file or the new one, never half.
fn replace(path: &Path, data: &[u8]) -> io::Result<()> {
    let mut tmp = path.as_os_str().to_owned();
    tmp.push(".tmp");
    let tmp = PathBuf::from(tmp);
    {
        let mut file = fs::File::create(&tmp)?;
        io::Write::write_all(&mut file, data)?;
        file.sync_all()?;
    }
    fs::rename(&tmp, path)
}

/// Makes `dir` (and its parents) if missing, owner-only, and returns the
/// path to use for it.
#[cfg(unix)]
pub(crate) fn make_private_dir(dir: &Path) -> io::Result<PathBuf> {
    use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
    fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(dir)?;
    // An existing directory keeps its mode through `create`; make it ours alone.
    fs::set_permissions(dir, fs::Permissions::from_mode(0o700))?;
    Ok(dir.to_path_buf())
}

/// Makes `dir` (and its parents) if missing and owner-only, with what is
/// already in it, and returns its resolved path. Windows checks no
/// parent's DACL to open a child, so each entry is restricted, and new
/// ones inherit the directory's entry. A junction or link as `dir` or in
/// it is refused: restricting one would leave its target as it was.
#[cfg(windows)]
pub(crate) fn make_private_dir(dir: &Path) -> io::Result<PathBuf> {
    fs::create_dir_all(dir)?;
    refuse_link(dir)?;
    let real = fs::canonicalize(dir)?;
    restrict_tree(&real)?;
    Ok(real)
}

#[cfg(windows)]
fn refuse_link(path: &Path) -> io::Result<()> {
    use std::os::windows::fs::MetadataExt;
    const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;
    if fs::symlink_metadata(path)?.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
        return Err(io::Error::other(format!(
            "{} is a junction or link: the state directory must be a real directory",
            path.display()
        )));
    }
    Ok(())
}

/// Restricts `dir`, then everything in it.
#[cfg(windows)]
fn restrict_tree(dir: &Path) -> io::Result<()> {
    let restricted = |path: &Path, result: Result<(), _>| {
        result.map_err(|e| io::Error::other(format!("restricting {}: {e:?}", path.display())))
    };
    restricted(dir, platform_windows::fs::restrict_dir_to_owner(dir))?;
    for entry in fs::read_dir(dir)? {
        let path = entry?.path();
        refuse_link(&path)?;
        if path.is_dir() {
            restrict_tree(&path)?;
        } else {
            restricted(&path, platform_windows::fs::restrict_to_owner(&path))?;
        }
    }
    Ok(())
}

#[cfg(not(any(unix, windows)))]
pub(crate) fn make_private_dir(dir: &Path) -> io::Result<PathBuf> {
    fs::create_dir_all(dir)?;
    Ok(dir.to_path_buf())
}

#[cfg(test)]
mod tests;
