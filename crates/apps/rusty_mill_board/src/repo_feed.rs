//! Keeps the board's repository list current: one thread that reads it from GitHub every so
//! often, and a refresh on demand. A failed read keeps the last good list, marked stale.

use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use crate::api::Shared;
use crate::repos::{Owner, RepoSource, Snapshot, SourceError};

/// Shortest interval between reads, in seconds (a listing is up to a page per hundred repos).
pub const MIN_SECS: u64 = 60;

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| u64::try_from(d.as_millis()).unwrap_or(u64::MAX))
}

/// The saved list at `path`, or an empty one if there is none yet.
///
/// # Errors
/// If the file exists but cannot be read or parsed.
pub fn load(path: &Path) -> Result<Snapshot, String> {
    if !path.exists() {
        return Ok(Snapshot::default());
    }
    let json = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
    serde_json::from_str(&json).map_err(|e| format!("{}: {e}", path.display()))
}

/// Read the list once and store the result in `board` (and in `path`, when given). On a
/// failure the last good list is kept, marked stale; the failure is returned.
///
/// # Errors
/// What the source reported, or that the saved list could not be written (it is still applied).
pub fn refresh(
    board: &Shared,
    source: &dyn RepoSource,
    owners: &[Owner],
    path: Option<&Path>,
) -> Result<Snapshot, SourceError> {
    let listed = source.list(owners);
    apply(board, listed, path)
}

/// Store a read's result, as [`refresh`] does.
fn apply(
    board: &Shared,
    listed: Result<Vec<crate::repos::Observed>, SourceError>,
    path: Option<&Path>,
) -> Result<Snapshot, SourceError> {
    let failure = listed.as_ref().err().cloned();
    let next = board.repo_list().refreshed(now_ms(), listed);
    board.set_repo_list(next.clone());
    if let Some(path) = path {
        let json = serde_json::to_string_pretty(&next).map_err(|e| SourceError(e.to_string()))?;
        rusty_atomic_file::write(path, json.as_bytes())
            .map_err(|e| SourceError(format!("{}: {e}", path.display())))?;
    }
    failure.map_or(Ok(next), Err)
}

/// Owns the refresher thread, if one is running.
#[derive(Default)]
pub struct Feed {
    stop: Mutex<Option<Arc<AtomicBool>>>,
    /// Held while a read is applied and while a refresher is stopped, so a read that was in
    /// flight when the feed stopped is dropped instead of putting a list back.
    applying: Arc<Mutex<()>>,
}

impl Feed {
    /// Read the list now, then every `every`, replacing any running refresher.
    ///
    /// # Errors
    /// If the thread cannot start (an existing refresher keeps running).
    pub fn start(
        &self,
        board: Arc<Shared>,
        source: Arc<dyn RepoSource + Send + Sync>,
        owners: Vec<Owner>,
        every: Duration,
        path: Option<std::path::PathBuf>,
    ) -> Result<(), String> {
        let stop = Arc::new(AtomicBool::new(false));
        let flag = Arc::clone(&stop);
        let applying = Arc::clone(&self.applying);
        std::thread::Builder::new()
            .name("repo-feed".into())
            .spawn(move || {
                while !flag.load(Ordering::SeqCst) {
                    let listed = source.list(&owners);
                    let guard = applying.lock().unwrap_or_else(PoisonError::into_inner);
                    if flag.load(Ordering::SeqCst) {
                        break;
                    }
                    if let Err(e) = apply(&board, listed, path.as_deref()) {
                        rusty_log::warn!(error = %e.0, "repository list refresh failed; keeping the last list");
                    }
                    drop(guard);
                    let mut left = every;
                    while !left.is_zero() && !flag.load(Ordering::SeqCst) {
                        let step = left.min(Duration::from_millis(500));
                        std::thread::sleep(step);
                        left -= step;
                    }
                }
            })
            .map_err(|e| format!("cannot start repo-feed thread: {e}"))?;
        let _applying = self.applying.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(old) = self
            .stop
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .replace(stop)
        {
            old.store(true, Ordering::SeqCst);
        }
        Ok(())
    }

    /// Stop refreshing. A read in progress is dropped: once this returns, the stopped
    /// refresher changes nothing.
    pub fn stop(&self) {
        let _applying = self.applying.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(old) = self
            .stop
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take()
        {
            old.store(true, Ordering::SeqCst);
        }
    }

    /// Whether a refresher is running.
    pub fn running(&self) -> bool {
        self.stop
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .is_some()
    }
}

impl Drop for Feed {
    fn drop(&mut self) {
        self.stop();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::repos::Observed;

    struct Fake(Mutex<Result<Vec<Observed>, SourceError>>);

    impl RepoSource for Fake {
        fn list(&self, _: &[Owner]) -> Result<Vec<Observed>, SourceError> {
            self.0
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .clone()
        }
    }

    fn repo(id: u64, slug: &str) -> Observed {
        Observed {
            id,
            slug: slug.into(),
            default_branch: "main".into(),
            archived: false,
            private: false,
            former: vec![],
        }
    }

    fn board() -> Shared {
        crate::board::Board::new(
            Box::new(crate::store::MemStore::default()),
            crate::board::Roles::default(),
        )
    }

    #[test]
    fn a_refresh_applies_saves_and_a_failure_keeps_the_last_list_stale() {
        let dir = std::env::temp_dir().join(format!("repo-feed-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("dir");
        let path = dir.join("repos-observed.json");
        let board = board();
        let fake = Fake(Mutex::new(Ok(vec![repo(1, "a/x")])));
        let got = refresh(&board, &fake, &[], Some(&path)).expect("first refresh");
        assert_eq!(got.repos.len(), 1);
        assert_eq!(load(&path).expect("saved").repos, got.repos);

        *fake.0.lock().unwrap_or_else(PoisonError::into_inner) = Err(SourceError("down".into()));
        assert_eq!(
            refresh(&board, &fake, &[], Some(&path)),
            Err(SourceError("down".into()))
        );
        let kept = board.repo_list();
        assert!(kept.stale);
        assert_eq!(kept.repos, got.repos);
        assert!(load(&path).expect("saved").stale, "stale is saved too");
        std::fs::remove_dir_all(&dir).ok();
    }

    /// A source that answers only when told to, and says when it has been asked.
    struct Gate {
        asked: Mutex<std::sync::mpsc::Sender<()>>,
        answer: Mutex<std::sync::mpsc::Receiver<()>>,
    }

    impl RepoSource for Gate {
        fn list(&self, _: &[Owner]) -> Result<Vec<Observed>, SourceError> {
            let _ = self
                .asked
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .send(());
            let _ = self
                .answer
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .recv();
            Ok(vec![repo(1, "a/x")])
        }
    }

    #[test]
    fn a_read_in_flight_when_the_feed_stops_puts_no_list_back() {
        let (asked_tx, asked) = std::sync::mpsc::channel();
        let (answer, answer_rx) = std::sync::mpsc::channel();
        let gate: Arc<dyn RepoSource + Send + Sync> = Arc::new(Gate {
            asked: Mutex::new(asked_tx),
            answer: Mutex::new(answer_rx),
        });
        let board = Arc::new(board());
        let feed = Feed::default();
        feed.start(
            Arc::clone(&board),
            gate,
            vec![],
            Duration::from_secs(3600),
            None,
        )
        .expect("start");
        asked
            .recv_timeout(Duration::from_secs(10))
            .expect("the refresher reads");
        feed.stop();
        answer.send(()).expect("answer");
        std::thread::sleep(Duration::from_millis(300));
        assert!(
            board.repo_list().repos.is_empty(),
            "the stopped refresher's read is dropped"
        );
    }

    #[test]
    fn a_running_feed_applies_what_it_reads() {
        let (asked_tx, asked) = std::sync::mpsc::channel();
        let (answer, answer_rx) = std::sync::mpsc::channel();
        let gate: Arc<dyn RepoSource + Send + Sync> = Arc::new(Gate {
            asked: Mutex::new(asked_tx),
            answer: Mutex::new(answer_rx),
        });
        let board = Arc::new(board());
        let feed = Feed::default();
        feed.start(
            Arc::clone(&board),
            gate,
            vec![],
            Duration::from_secs(3600),
            None,
        )
        .expect("start");
        asked
            .recv_timeout(Duration::from_secs(10))
            .expect("the refresher reads");
        answer.send(()).expect("answer");
        let until = std::time::Instant::now() + Duration::from_secs(10);
        while board.repo_list().repos.is_empty() {
            assert!(std::time::Instant::now() < until, "never applied");
            std::thread::sleep(Duration::from_millis(20));
        }
        feed.stop();
    }

    #[test]
    fn feed_starts_and_stops() {
        let feed = Feed::default();
        let fake: Arc<dyn RepoSource + Send + Sync> = Arc::new(Fake(Mutex::new(Ok(vec![]))));
        feed.start(
            Arc::new(board()),
            fake,
            vec![],
            Duration::from_secs(3600),
            None,
        )
        .expect("start");
        assert!(feed.running());
        feed.stop();
        assert!(!feed.running());
    }
}
