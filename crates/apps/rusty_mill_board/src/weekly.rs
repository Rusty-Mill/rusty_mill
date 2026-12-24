//! The scheduled reconciler pass (card #1783): an opt-in stale-note phase and a read-only
//! disagreement report, on a period that survives restarts (see [`delay_ms`]).
//!
//! The pass acts as the fixed [`ACTOR`] with `Triage` over every project. Its only writes are the
//! one-per-quiet-spell stale comments ([`Board::comment_stale`], only when the notes phase is
//! on), a report file and a state file;
//! [`Board::reconcile`] stays a read and its findings are never stored on a card.

use std::collections::BTreeSet;
use std::path::Path;

use crate::board::Board;
use crate::domain::{Actor, BoardError, Capability};
use crate::reconcile::{Limits, report};
use crate::store::Store;

/// The name stale notes and the schedule's log lines carry.
pub const ACTOR: &str = "reconciler";

/// What one pass did. The two phases are separate: the notes write card comments, the report
/// is a read, and one failing does not stop the other.
#[derive(Debug, PartialEq, Eq)]
pub struct Pass {
    /// Stale notes posted; `None` when the notes phase is off.
    pub notes: Option<Result<usize, String>>,
    /// The plain-words disagreement report, written to the report file when one is set.
    pub report: Result<String, String>,
}

/// Run one pass. `notes` turns on the stale-note phase (the only phase that writes card
/// comments); the report phase always runs and replaces `report_path` when given.
pub fn run<S: Store>(board: &Board<S>, report_path: Option<&Path>, notes: bool) -> Pass {
    let by = Actor {
        name: ACTOR.to_owned(),
        caps: BTreeSet::from([Capability::Triage]),
        projects: None,
        provider: None,
    };
    let notes = notes.then(|| {
        board
            .comment_stale(&by, |_| true)
            .map_err(|e: BoardError| format!("stale notes: {e:?}"))
    });
    let report = board
        .reconcile(|_| true, Limits::default())
        .map_err(|e| format!("reconcile: {e:?}"))
        .map(|run| report(&run))
        .and_then(|text| {
            let Some(path) = report_path else {
                return Ok(text);
            };
            let tmp = path.with_extension("tmp");
            std::fs::write(&tmp, &text)
                .and_then(|()| std::fs::rename(&tmp, path))
                .map_err(|e| format!("report {}: {e}", path.display()))?;
            Ok(text)
        });
    Pass { notes, report }
}

/// Milliseconds to sleep before the next pass: what is left of `period_ms` since the last pass
/// (`last_ms`), so a restart keeps the due time. No record waits a full period; a clock set
/// back never waits longer than one.
#[must_use]
pub fn delay_ms(last_ms: Option<i64>, now_ms: i64, period_ms: i64) -> i64 {
    last_ms.map_or(period_ms, |l| (l + period_ms - now_ms).clamp(0, period_ms))
}

/// The schedule's memory inside the process: the last pass it attempted. A pass counts as done
/// when it is attempted, so a state file that cannot be written (leaving an old, overdue time)
/// cannot make the next iteration due again at once.
#[derive(Debug, Default)]
pub struct Cadence {
    attempted_ms: Option<i64>,
}

impl Cadence {
    /// Milliseconds to sleep, given the last pass the state file shows (`recorded_ms`): the later
    /// of that and this process's own last attempt counts.
    #[must_use]
    pub fn wait_ms(&self, recorded_ms: Option<i64>, now_ms: i64, period_ms: i64) -> i64 {
        delay_ms(recorded_ms.max(self.attempted_ms), now_ms, period_ms)
    }

    /// Note that a pass was attempted at `now_ms`, whether or not it could be recorded.
    pub fn attempted(&mut self, now_ms: i64) {
        self.attempted_ms = Some(now_ms);
    }
}

/// The time of the last pass, from the state file; `None` if it is absent or unreadable.
#[must_use]
pub fn last_pass(state: &Path) -> Option<i64> {
    std::fs::read_to_string(state).ok()?.trim().parse().ok()
}

/// Record a pass at `now_ms` in the state file (replacing it).
///
/// # Errors
/// If the file cannot be written.
pub fn record_pass(state: &Path, now_ms: i64) -> Result<(), String> {
    let tmp = state.with_extension("tmp");
    std::fs::write(&tmp, now_ms.to_string())
        .and_then(|()| std::fs::rename(&tmp, state))
        .map_err(|e| format!("state {}: {e}", state.display()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::board::Roles;
    use crate::store::MemStore;

    fn board() -> Board<MemStore> {
        Board::new(MemStore::default(), Roles::default())
    }

    #[test]
    fn a_clean_pass_writes_the_report_file_and_skips_notes_when_off() {
        let dir = std::env::temp_dir().join(format!("weekly-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("dir");
        let path = dir.join("report.txt");
        let pass = run(&board(), Some(&path), false);
        assert_eq!(pass.notes, None, "notes are a separate, opt-in phase");
        let text = pass.report.expect("report");
        assert!(text.contains("No disagreements found"));
        assert_eq!(std::fs::read_to_string(&path).expect("file"), text);
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn the_notes_phase_runs_only_when_asked() {
        let pass = run(&board(), None, true);
        assert_eq!(pass.notes, Some(Ok(0)));
    }

    #[test]
    fn an_unwritable_report_path_fails_the_report_not_the_notes() {
        let pass = run(&board(), Some(Path::new("/nonexistent-dir/r.txt")), true);
        assert!(pass.report.is_err());
        assert_eq!(pass.notes, Some(Ok(0)));
    }

    #[test]
    fn restarts_keep_the_due_time() {
        const WEEK: i64 = 7 * 24 * 3600 * 1000;
        const DAY: i64 = 24 * 3600 * 1000;
        assert_eq!(delay_ms(None, 0, WEEK), WEEK, "no record: a full period");
        // Restarted daily for a week: the pass still falls due on day 7, never postponed.
        let last = Some(0);
        assert_eq!(delay_ms(last, 3 * DAY, WEEK), 4 * DAY);
        assert_eq!(delay_ms(last, 6 * DAY, WEEK), DAY);
        assert_eq!(delay_ms(last, 7 * DAY, WEEK), 0, "due");
        assert_eq!(delay_ms(last, 30 * DAY, WEEK), 0, "overdue runs at once");
        assert_eq!(
            delay_ms(last, -5 * DAY, WEEK),
            WEEK,
            "clock set back: capped"
        );
    }

    #[test]
    fn a_failed_state_write_cannot_make_the_next_pass_due_again_at_once() {
        const WEEK: i64 = 7 * 24 * 3600 * 1000;
        let mut cadence = Cadence::default();
        let stale = Some(0); // the state file still shows the old pass
        let due = 8 * 24 * 3600 * 1000;
        assert_eq!(cadence.wait_ms(stale, due, WEEK), 0, "overdue: run now");
        cadence.attempted(due); // the pass ran; record_pass failed, the file is unchanged
        assert_eq!(
            cadence.wait_ms(stale, due, WEEK),
            WEEK,
            "no spin: a full period"
        );
        assert_eq!(
            cadence.wait_ms(stale, due + WEEK, WEEK),
            0,
            "next one is due on time"
        );
        // Persistence recovers: the file shows the pass again and the cadence is unchanged.
        assert_eq!(cadence.wait_ms(Some(due + WEEK), due + WEEK, WEEK), WEEK);
    }

    #[test]
    fn the_state_file_round_trips_and_a_bad_one_reads_as_no_record() {
        let dir = std::env::temp_dir().join(format!("weekly-state-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("dir");
        let path = dir.join("last");
        assert_eq!(last_pass(&path), None);
        record_pass(&path, 1234).expect("write");
        assert_eq!(last_pass(&path), Some(1234));
        std::fs::write(&path, "garbage").expect("write");
        assert_eq!(last_pass(&path), None);
        std::fs::remove_dir_all(&dir).ok();
    }
}
