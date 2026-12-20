//! The scheduled reconciler pass (card #1783): one stale-note run and one disagreement report.
//!
//! The pass acts as the fixed [`ACTOR`] with `Triage` over every project. Its only writes are the
//! one-per-quiet-spell stale comments ([`Board::comment_stale`]) and, when asked, a report file;
//! [`Board::reconcile`] stays a read and its findings are never stored on a card.

use std::collections::BTreeSet;
use std::path::Path;

use crate::board::Board;
use crate::domain::{Actor, BoardError, Capability};
use crate::reconcile::{Limits, report};
use crate::store::Store;

/// The name stale notes and the schedule's log lines carry.
pub const ACTOR: &str = "reconciler";

/// What one pass did.
#[derive(Debug, PartialEq, Eq)]
pub struct Pass {
    /// Stale notes posted.
    pub commented: usize,
    /// The plain-words disagreement report.
    pub report: String,
}

/// Run one pass; write the report to `report_path` (replacing it) when given.
///
/// # Errors
/// On a store failure, or if the report file cannot be written.
pub fn run<S: Store>(board: &Board<S>, report_path: Option<&Path>) -> Result<Pass, String> {
    let by = Actor {
        name: ACTOR.to_owned(),
        caps: BTreeSet::from([Capability::Triage]),
        projects: None,
        provider: None,
    };
    let commented = board
        .comment_stale(&by, |_| true)
        .map_err(|e: BoardError| format!("stale notes: {e:?}"))?;
    let run = board
        .reconcile(|_| true, Limits::default())
        .map_err(|e| format!("reconcile: {e:?}"))?;
    let report = report(&run);
    if let Some(path) = report_path {
        let tmp = path.with_extension("tmp");
        std::fs::write(&tmp, &report)
            .and_then(|()| std::fs::rename(&tmp, path))
            .map_err(|e| format!("report {}: {e}", path.display()))?;
    }
    Ok(Pass { commented, report })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::board::Roles;
    use crate::store::MemStore;

    #[test]
    fn an_empty_board_passes_clean_and_writes_the_report_file() {
        let board = Board::new(MemStore::default(), Roles::default());
        let dir = std::env::temp_dir().join(format!("weekly-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("dir");
        let path = dir.join("report.txt");
        let pass = run(&board, Some(&path)).expect("pass");
        assert_eq!(pass.commented, 0);
        assert!(pass.report.contains("No disagreements found"));
        assert_eq!(std::fs::read_to_string(&path).expect("file"), pass.report);
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn an_unwritable_report_path_is_an_error_not_a_silent_skip() {
        let board = Board::new(MemStore::default(), Roles::default());
        let bad = Path::new("/nonexistent-dir/report.txt");
        assert!(run(&board, Some(bad)).is_err());
    }
}
