//! C22: idle blocks parked. A block untouched for `Config::park_after` has
//! its screen encoded (RTCP v6, images included) and its grid and parser
//! dropped, leaving the title and working directory the listings and the
//! store read; the first use rebuilds it (`BlockRt::rouse`). The saved
//! bytes stay in memory, so a parked block costs about what the encoding
//! does (spike 5: 16 MB live to 0.9 MB for a full scrollback, ~110 KB to
//! ~5 KB for an idle shell). On disk the store seals screens (C28).

use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use rusty_term_core::{AnsiParser, Grid, ShellPhase, checkpoint};

use super::{BlockRt, State};

/// Blocks parked in one pass: each costs an encode and a check decode
/// (about 15 ms for a full scrollback) on the state's thread.
const PER_PASS: usize = 4;

/// Blocks parked since the process started; read through
/// [`parks_so_far`] by tests that wait for a park to happen.
static PARKS: AtomicU64 = AtomicU64::new(0);

/// How many blocks this process has parked so far: an observation for
/// tests, not a wire or control surface.
pub(crate) fn parks_so_far() -> u64 {
    PARKS.load(Ordering::Relaxed)
}

/// What a parked block keeps of its screen.
pub(super) struct Parked {
    pub(super) snapshot: Vec<u8>,
    /// What the checkpoint leaves out and the server still reads (the
    /// `Grid` fields it excludes are host state: pending signals the server
    /// drains after every output, and client views, none of which it keeps).
    scrollback_max: usize,
    shell_phase: Option<ShellPhase>,
}

impl BlockRt {
    /// Marks the block in use now.
    pub(super) fn touch(&mut self) {
        self.active = Instant::now();
    }

    /// Marks the block in use and rebuilds its screen if it was parked.
    pub(super) fn rouse(&mut self) -> Result<(), String> {
        self.touch();
        let Some(parked) = self.parked.take() else {
            return Ok(());
        };
        match checkpoint::decode(&parked.snapshot) {
            Ok((mut grid, parser)) => {
                // What the checkpoint does not carry.
                grid.collect_program_status = true;
                grid.set_scrollback_max(parked.scrollback_max);
                grid.set_shell_phase(parked.shell_phase);
                grid.spill_evicted(self.spool.is_some());
                self.grid = grid;
                self.parser = parser;
                Ok(())
            }
            Err(e) => {
                self.parked = Some(parked);
                Err(format!("waking a parked block: {e}"))
            }
        }
    }

    /// Whether the block's screen is parked.
    #[cfg(test)]
    pub(super) fn is_parked(&self) -> bool {
        self.parked.is_some()
    }

    /// Whether it may be parked now: idle for `after`, with nothing in
    /// flight that needs the screen, and, when a store is open, saved.
    fn parkable(&self, after: Duration, stored: bool) -> bool {
        self.parked.is_none()
            && self.replay.is_none()
            && !(stored && self.unsaved)
            && self.waiting.due().is_none()
            && self.active.elapsed() >= after
    }

    /// Encodes the screen, checks the bytes decode, and drops the grid
    /// and parser for stand-ins that keep the title and directory.
    fn park(&mut self) -> Result<(), String> {
        let snapshot = checkpoint::encode_with_images(&self.grid, &self.parser)
            .map_err(|e| format!("encoding: {e}"))?;
        checkpoint::decode(&snapshot).map_err(|e| format!("checking: {e}"))?;
        let mut stand_in = Grid::new(1, 1);
        stand_in.title = std::mem::take(&mut self.grid.title);
        stand_in.cwd = std::mem::take(&mut self.grid.cwd);
        let scrollback_max = self.grid.scrollback_max();
        let shell_phase = self.grid.shell_phase();
        self.grid = stand_in;
        self.parser = AnsiParser::new();
        self.parked = Some(Parked {
            snapshot,
            scrollback_max,
            shell_phase,
        });
        PARKS.fetch_add(1, Ordering::Relaxed);
        Ok(())
    }

    /// The bytes the store saves for this block: the parked snapshot, else
    /// the screen as it is.
    pub(super) fn screen_bytes(&self) -> Result<Vec<u8>, String> {
        match &self.parked {
            Some(parked) => Ok(parked.snapshot.clone()),
            None => checkpoint::encode(&self.grid, &self.parser).map_err(|e| e.to_string()),
        }
    }
}

impl State {
    /// How long a block may idle before it is parked; `None` never parks.
    pub(crate) fn park_after(&self) -> Option<Duration> {
        self.config.park_after
    }

    /// Tries to park up to [`PER_PASS`] blocks idle for `after`, counting
    /// failed attempts too; how many it parked.
    pub(crate) fn park_idle(&mut self, after: Duration) -> usize {
        let stored = self.store.is_some();
        let (mut parked, mut tried) = (0, 0);
        for (block, rt) in &mut self.blocks {
            if tried == PER_PASS {
                break;
            }
            if !rt.parkable(after, stored) {
                continue;
            }
            tried += 1;
            match rt.park() {
                Ok(()) => parked += 1,
                Err(e) => {
                    eprintln!("rusty-mux-server: not parking block {block}: {e}");
                    rt.touch();
                }
            }
        }
        parked
    }
}

/// Parks idle blocks about every quarter of `after`, at most every 30 s;
/// ends with the state.
pub(crate) async fn park_periodically(
    state: std::rc::Weak<std::cell::RefCell<State>>,
    after: Duration,
) {
    let tick = (after / 4).clamp(Duration::from_millis(10), Duration::from_secs(30));
    loop {
        rusty_tokio::time::sleep(tick).await;
        let Some(shared) = state.upgrade() else {
            return;
        };
        shared.borrow_mut().park_idle(after);
    }
}

#[cfg(test)]
mod tests;
