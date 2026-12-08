//! Which of a board's builder launches were made with a mux launch key
//! (#1635, D~lel:1635:builder-launch-keyed-flag): the `builder_keyed` table,
//! one record per board listing each keyed `(claim, n)`.
//!
//! A sidecar to the `builder_launch` table, whose v1 layout it leaves
//! untouched (Nano, 2026-12-08, over a v2 launch file). A launch with no row
//! here is unkeyed: one from before keys existed, which no mux lookup can
//! find, so the reconciler never reads a missing block as proof for it.
//! Positional bincode under the schema tag below; a layout change needs a
//! new tag (see `record.rs`).

use rusty_bbp::MsgId;
use rusty_multimodal_db_engine::generic::traits::{
    IndexedField, Record, ScannableField, SchemaTag,
};
use serde::{Deserialize, Serialize};

use crate::record::{ById, Revision};
use crate::StoreError;

/// Engine key for a board, with its own prefix.
pub fn key(board: &str) -> i64 {
    crate::lens_states::key(&format!("keyed:{board}"))
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BuilderKeyedRecord {
    id: i64,
    pub revision: i64,
    pub board: String,
    rows: Vec<(u64, u32)>,
}

impl BuilderKeyedRecord {
    pub fn new(board: &str, keyed: &[(MsgId, u32)], revision: u64) -> Self {
        Self {
            id: key(board),
            revision: revision as i64,
            board: board.to_owned(),
            rows: keyed.iter().map(|(c, n)| (c.0, *n)).collect(),
        }
    }

    /// The keyed launches, once the board checks out.
    pub fn into_keyed(self, board: &str) -> Result<Vec<(MsgId, u32)>, StoreError> {
        if self.board != board {
            return Err(StoreError::Corrupt(format!(
                "builder keyed key for {board:?} holds {:?}",
                self.board
            )));
        }
        Ok(self.rows.into_iter().map(|(c, n)| (MsgId(c), n)).collect())
    }
}

impl Record for BuilderKeyedRecord {
    type Id = i64;
    fn id(&self) -> i64 {
        self.id
    }
}

impl SchemaTag for BuilderKeyedRecord {
    const SCHEMA_TAG: &'static str = "rusty_orch::BuilderKeyedRecord::v1";
}

impl IndexedField<ById> for BuilderKeyedRecord {
    type IndexValue = i64;
    fn indexed_value(&self) -> &i64 {
        &self.id
    }
}

impl ScannableField<Revision> for BuilderKeyedRecord {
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
        let keyed = vec![(MsgId(7), 1), (MsgId(7), 2)];
        let r = BuilderKeyedRecord::new("board", &keyed, 1);
        assert_eq!(r.clone().into_keyed("board").expect("reads"), keyed);
        assert!(r.into_keyed("other").is_err());
    }
}
