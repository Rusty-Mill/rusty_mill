//! The revision state of a board's questions (#1849, 1320-followup §3): the
//! `lens_revisions` table, one record per board listing, for each question
//! whose candidates all dropped, the dropped claims already revised and
//! whether its one fresh proposal round was opened.
//!
//! A sidecar to the `lens_states` table, whose v1 layout it leaves untouched
//! (the `builder_keyed` precedent, Nano 2026-12-08, over a v2 file). A board
//! with no row here has spent no revision. Positional bincode under the
//! schema tag below; a layout change needs a new tag (see `record.rs`).

use rusty_multimodal_db_engine::generic::traits::{
    IndexedField, Record, ScannableField, SchemaTag,
};
use serde::{Deserialize, Serialize};

use crate::record::{ById, Revision};
use crate::StoreError;

/// One question's row: its id, the revised dropped claims, the fresh flag.
pub type Row = (u64, Vec<u64>, bool);

/// Engine key for a board, with its own prefix.
pub fn key(board: &str) -> i64 {
    crate::lens_states::key(&format!("revisions:{board}"))
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LensRevisionsRecord {
    id: i64,
    pub revision: i64,
    pub board: String,
    rows: Vec<Row>,
}

impl LensRevisionsRecord {
    pub fn new(board: &str, rows: &[Row], revision: u64) -> Self {
        Self {
            id: key(board),
            revision: revision as i64,
            board: board.to_owned(),
            rows: rows.to_vec(),
        }
    }

    /// The rows, once the board checks out.
    pub fn into_rows(self, board: &str) -> Result<Vec<Row>, StoreError> {
        if self.board != board {
            return Err(StoreError::Corrupt(format!(
                "lens revisions key for {board:?} holds {:?}",
                self.board
            )));
        }
        Ok(self.rows)
    }
}

impl Record for LensRevisionsRecord {
    type Id = i64;
    fn id(&self) -> i64 {
        self.id
    }
}

impl SchemaTag for LensRevisionsRecord {
    const SCHEMA_TAG: &'static str = "rusty_orch::LensRevisionsRecord::v1";
}

impl IndexedField<ById> for LensRevisionsRecord {
    type IndexValue = i64;
    fn indexed_value(&self) -> &i64 {
        &self.id
    }
}

impl ScannableField<Revision> for LensRevisionsRecord {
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
        let rows = vec![(3, vec![10, 12], true), (4, vec![], false)];
        let r = LensRevisionsRecord::new("board", &rows, 1);
        assert_eq!(r.clone().into_rows("board").expect("reads"), rows);
        assert!(r.into_rows("other").is_err());
    }
}
