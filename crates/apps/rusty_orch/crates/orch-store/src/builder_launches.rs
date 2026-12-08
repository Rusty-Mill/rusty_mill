//! The on-disk shape of one BBP board's builder launch records (#1635, the
//! launch fence of `1635-agent-block-rerun-design.md` §6): the
//! `builder_launch` table, one record per board holding every
//! [`Launch`], beside the `builder_session` table, whose format it leaves
//! untouched (Nano, 2026-12-07).
//!
//! Positional bincode under the schema tag below: the v1 layout is the
//! format, and any layout change needs a new tag (see `record.rs`).

use orch_lens::launch::Launch;
use rusty_bbp::MsgId;
use rusty_multimodal_db_engine::generic::traits::{
    IndexedField, Record, ScannableField, SchemaTag,
};
use serde::{Deserialize, Serialize};

use crate::record::{ById, Revision};
use crate::StoreError;

/// Engine key for a board, as for lens states, with its own prefix.
pub fn key(board: &str) -> i64 {
    crate::lens_states::key(&format!("launches:{board}"))
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct LaunchRow {
    claim: u64,
    n: u32,
    generation: u64,
    launch_by: u64,
    open_by: Option<u64>,
    block: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BuilderLaunchRecord {
    id: i64,
    pub revision: i64,
    pub board: String,
    rows: Vec<LaunchRow>,
}

impl BuilderLaunchRecord {
    pub fn new(board: &str, launches: &[Launch], revision: u64) -> Self {
        Self {
            id: key(board),
            revision: revision as i64,
            board: board.to_owned(),
            rows: launches.iter().map(row).collect(),
        }
    }

    /// The launches, once the board and every row check out.
    pub fn into_launches(self, board: &str) -> Result<Vec<Launch>, StoreError> {
        if self.board != board {
            return Err(StoreError::Corrupt(format!(
                "builder launch key for {board:?} holds {:?}",
                self.board
            )));
        }
        let launches: Vec<Launch> = self.rows.into_iter().map(launch).collect();
        check(&launches).map_err(StoreError::Corrupt)?;
        Ok(launches)
    }
}

/// Every `n` is at least 1, every generation at least 1, and `(claim, n)`
/// is unique.
pub fn check(launches: &[Launch]) -> Result<(), String> {
    let mut seen = std::collections::BTreeSet::new();
    for l in launches {
        if l.n == 0 || l.generation == 0 {
            return Err(format!(
                "builder launch {} #{}: number or generation is 0",
                l.claim, l.n
            ));
        }
        if !seen.insert((l.claim, l.n)) {
            return Err(format!("builder launch {} #{} twice", l.claim, l.n));
        }
    }
    Ok(())
}

fn row(l: &Launch) -> LaunchRow {
    LaunchRow {
        claim: l.claim.0,
        n: l.n,
        generation: l.generation,
        launch_by: l.launch_by,
        open_by: l.open_by,
        block: l.block.clone(),
    }
}

fn launch(r: LaunchRow) -> Launch {
    Launch {
        claim: MsgId(r.claim),
        n: r.n,
        generation: r.generation,
        launch_by: r.launch_by,
        open_by: r.open_by,
        block: r.block,
    }
}

impl Record for BuilderLaunchRecord {
    type Id = i64;
    fn id(&self) -> i64 {
        self.id
    }
}

impl SchemaTag for BuilderLaunchRecord {
    const SCHEMA_TAG: &'static str = "rusty_orch::BuilderLaunchRecord::v1";
}

impl IndexedField<ById> for BuilderLaunchRecord {
    type IndexValue = i64;
    fn indexed_value(&self) -> &i64 {
        &self.id
    }
}

impl ScannableField<Revision> for BuilderLaunchRecord {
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

    fn one(claim: u64, n: u32) -> Launch {
        Launch {
            claim: MsgId(claim),
            n,
            generation: 1,
            launch_by: 10,
            open_by: Some(20),
            block: Some("b".into()),
        }
    }

    #[test]
    fn a_record_round_trips() {
        let launches = vec![one(7, 1), one(7, 2)];
        let r = BuilderLaunchRecord::new("board", &launches, 1);
        assert_eq!(r.into_launches("board").expect("reads"), launches);
    }

    #[test]
    fn a_record_for_another_board_is_refused() {
        let r = BuilderLaunchRecord::new("a", &[one(7, 1)], 1);
        assert!(r.into_launches("b").is_err());
    }

    #[test]
    fn bad_rows_are_corrupt() {
        assert!(check(&[one(7, 1), one(7, 1)]).is_err(), "twice");
        assert!(check(&[one(7, 0)]).is_err(), "number 0");
        let mut zero = one(7, 1);
        zero.generation = 0;
        assert!(check(&[zero]).is_err(), "generation 0");
    }
}
