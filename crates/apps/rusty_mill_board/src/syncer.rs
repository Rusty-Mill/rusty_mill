//! The background GitHub sync: one thread that runs [`reconcile`] every so often, and can be
//! started, stopped and restarted while the board serves (a settings change replaces it).

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use crate::api::Shared;
use crate::github::{GithubConfig, GithubForge};
use crate::mergewatch::watch;
use crate::sync::{Draft, Forge, Issue, SyncError, reconcile};

/// Shortest interval between runs, in seconds.
pub const MIN_SECS: u64 = 5;

/// Shortest interval between merge watch runs: it reads whole pages of closed pull requests
/// with the sync's token, so it runs far less often than the sync itself.
const WATCH_EVERY: Duration = Duration::from_secs(300);

struct Running {
    stop: Arc<AtomicBool>,
    repo: String,
}

/// Owns the sync thread, if one is running.
pub struct Syncer {
    board: Arc<Shared>,
    running: Mutex<Option<Running>>,
    /// Held while a run is in progress, so a replaced thread's last run and the new thread's
    /// first never overlap.
    run: Arc<Mutex<()>>,
    /// Held while issues are being mirrored, so turning the mirror off can wait for it.
    mirroring: Arc<Mutex<()>>,
}

impl Syncer {
    /// A syncer for `board`, not yet running.
    pub fn new(board: Arc<Shared>) -> Self {
        Self {
            board,
            running: Mutex::new(None),
            run: Arc::new(Mutex::new(())),
            mirroring: Arc::new(Mutex::new(())),
        }
    }

    /// Start syncing with `config` every `every`, replacing any running sync. With `auto_close`
    /// the merge watch also closes cards a merged PR named (`Closes card #N`); without, it
    /// only lists them. With `issue_sync` off the merge watch is all that runs: no issue is
    /// read, made or changed, and on return no replaced run is still mirroring or will start to.
    /// A request a replaced run already has in flight is waited for.
    ///
    /// # Errors
    /// If the HTTP client or the thread cannot start (an existing sync keeps running).
    pub fn start(
        &self,
        config: GithubConfig,
        repo: &str,
        every: Duration,
        auto_close: bool,
        issue_sync: bool,
    ) -> Result<(), String> {
        if auto_close && !self.board.keeps_merge_record() {
            rusty_log::warn!(
                "auto_close is on, but this store cannot keep the record that undoes a merge close: the merge watch will close nothing"
            );
        }
        let pulls = config.merged()?;
        let versions = config.versions()?;
        let forge = issue_sync
            .then(|| GithubForge::new(config).map_err(|e| e.to_string()))
            .transpose()?;
        let stop = Arc::new(AtomicBool::new(false));
        let (flag, board, run, mirroring) = (
            Arc::clone(&stop),
            Arc::clone(&self.board),
            Arc::clone(&self.run),
            Arc::clone(&self.mirroring),
        );
        std::thread::Builder::new()
            .name("github-sync".into())
            .spawn(move || {
                let mut last_watch: Option<Instant> = None;
                while !flag.load(Ordering::SeqCst) {
                    {
                        let _one_at_a_time = run.lock().unwrap_or_else(PoisonError::into_inner);
                        if !flag.load(Ordering::SeqCst) {
                            if last_watch.is_none_or(|t| t.elapsed() >= WATCH_EVERY) {
                                last_watch = Some(Instant::now());
                                if let Err(e) = watch(&board, &pulls, auto_close) {
                                    rusty_log::warn!(error = %e, "merge watch failed; will retry");
                                }
                            }
                            if let Some(forge) = &forge {
                                let _mirroring =
                                    mirroring.lock().unwrap_or_else(PoisonError::into_inner);
                                mirror(&board, forge, &flag);
                            }
                        }
                    }
                    // Sleep in short steps so a stop (or a replacement) takes effect promptly.
                    let mut left = every;
                    while !left.is_zero() && !flag.load(Ordering::SeqCst) {
                        let step = left.min(Duration::from_millis(500));
                        std::thread::sleep(step);
                        left -= step;
                    }
                }
            })
            .map_err(|e| format!("cannot start sync thread: {e}"))?;
        let old = self
            .running
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .replace(Running {
                stop,
                repo: repo.to_owned(),
            });
        if let Some(old) = old {
            old.stop.store(true, Ordering::SeqCst);
        }
        self.board.set_versions(Some(Arc::new(versions)));
        // Not when the new run mirrors: it would be waited for too.
        if !issue_sync {
            self.drain_mirror();
        }
        Ok(())
    }

    /// Wait until no stopped run is mirroring. One that has not started yet sees its stop flag
    /// under the same lock and does nothing.
    fn drain_mirror(&self) {
        drop(
            self.mirroring
                .lock()
                .unwrap_or_else(PoisonError::into_inner),
        );
    }

    /// Stop syncing. No issue is mirrored after this returns; a merge watch in progress
    /// finishes on its own.
    pub fn stop(&self) {
        if let Some(old) = self
            .running
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take()
        {
            old.stop.store(true, Ordering::SeqCst);
        }
        self.board.set_versions(None);
        self.drain_mirror();
    }

    /// The repository being synced, if a sync is running.
    pub fn repo(&self) -> Option<String> {
        self.running
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .as_ref()
            .map(|r| r.repo.clone())
    }
}

/// A forge that refuses every new request once its run is stopped, which ends a run in
/// progress at its next request.
struct UntilStopped<'a> {
    forge: &'a GithubForge,
    stop: &'a AtomicBool,
}

impl UntilStopped<'_> {
    fn running(&self) -> Result<&GithubForge, SyncError> {
        if self.stop.load(Ordering::SeqCst) {
            return Err(SyncError::Forge("the sync was stopped".into()));
        }
        Ok(self.forge)
    }
}

impl Forge for UntilStopped<'_> {
    fn list_issues(&self) -> Result<Vec<Issue>, SyncError> {
        self.running()?.list_issues()
    }

    fn create_issue(&self, draft: &Draft) -> Result<Issue, SyncError> {
        self.running()?.create_issue(draft)
    }

    fn update_issue(&self, number: u64, draft: &Draft) -> Result<Issue, SyncError> {
        self.running()?.update_issue(number, draft)
    }
}

/// One run of the issue mirror, unless already stopped.
fn mirror(board: &Shared, forge: &GithubForge, stop: &AtomicBool) {
    if stop.load(Ordering::SeqCst) {
        return;
    }
    match reconcile(board, &UntilStopped { forge, stop }) {
        Ok(r) if r.is_quiet() && r.drift.is_empty() && r.missing.is_empty() => {}
        Ok(r) => rusty_log::info!(?r, "github sync"),
        Err(e) if stop.load(Ordering::SeqCst) => {
            rusty_log::info!(error = %e, "github sync cut short");
        }
        Err(e) => rusty_log::warn!(error = %e, "github sync failed; will retry"),
    }
}

impl Drop for Syncer {
    fn drop(&mut self) {
        self.stop();
    }
}
