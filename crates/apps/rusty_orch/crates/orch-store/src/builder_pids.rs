//! The launcher process of each builder launch (#1635, hung-launcher kill,
//! Nano 2026-12-14): the `builder_pids` table, one record per board listing
//! each launch's `(claim, n, pid, start, boot)`.
//!
//! A sidecar like `builder_keyed`, so the `builder_launch` v1 layout stays
//! untouched. `start` is the process's start time in clock ticks since boot
//! (`/proc/<pid>/stat` field 22) and the boot id, so a pid the kernel reused,
//! or one that matches across a reboot, is never taken for the launcher. A launch with no row here has no known launcher. A
//! layout change needs a new tag (see `record.rs`).

use rusty_bbp::MsgId;
use rusty_multimodal_db_engine::generic::traits::{
    IndexedField, Record, ScannableField, SchemaTag,
};
use serde::{Deserialize, Serialize};

use crate::record::{ById, Revision};
use crate::StoreError;

/// A launch's launcher: who it is and when it started.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Launcher {
    pub claim: MsgId,
    pub n: u32,
    pub pid: u32,
    pub start: u64,
    /// The boot the start time counts from (`/proc/sys/kernel/random/boot_id`):
    /// ticks restart at zero each boot, so a start time alone is not an identity.
    pub boot: String,
}

/// Engine key for a board, with its own prefix.
pub fn key(board: &str) -> i64 {
    crate::lens_states::key(&format!("pids:{board}"))
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BuilderPidsRecord {
    id: i64,
    pub revision: i64,
    pub board: String,
    rows: Vec<(u64, u32, u32, u64, String)>,
}

impl BuilderPidsRecord {
    pub fn new(board: &str, launchers: &[Launcher], revision: u64) -> Self {
        Self {
            id: key(board),
            revision: revision as i64,
            board: board.to_owned(),
            rows: launchers
                .iter()
                .map(|l| (l.claim.0, l.n, l.pid, l.start, l.boot.clone()))
                .collect(),
        }
    }

    /// The launchers, once the board checks out.
    pub fn into_launchers(self, board: &str) -> Result<Vec<Launcher>, StoreError> {
        if self.board != board {
            return Err(StoreError::Corrupt(format!(
                "builder pids key for {board:?} holds {:?}",
                self.board
            )));
        }
        Ok(self
            .rows
            .into_iter()
            .map(|(c, n, pid, start, boot)| Launcher {
                claim: MsgId(c),
                n,
                pid,
                start,
                boot,
            })
            .collect())
    }
}

impl Record for BuilderPidsRecord {
    type Id = i64;
    fn id(&self) -> i64 {
        self.id
    }
}

impl SchemaTag for BuilderPidsRecord {
    const SCHEMA_TAG: &'static str = "rusty_orch::BuilderPidsRecord::v1";
}

impl IndexedField<ById> for BuilderPidsRecord {
    type IndexValue = i64;
    fn indexed_value(&self) -> &i64 {
        &self.id
    }
}

impl ScannableField<Revision> for BuilderPidsRecord {
    type ScanValue = i64;
    fn scannable_value(&self) -> i64 {
        self.revision
    }
    fn set_scannable_value(&mut self, value: i64) {
        self.revision = value;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_record_round_trips_and_refuses_another_board() {
        let l = vec![Launcher {
            claim: MsgId(7),
            n: 1,
            pid: 42,
            start: 99,
            boot: "b".to_owned(),
        }];
        let r = BuilderPidsRecord::new("board", &l, 1);
        assert_eq!(r.clone().into_launchers("board").expect("reads"), l);
        assert!(r.into_launchers("other").is_err());
    }
}
