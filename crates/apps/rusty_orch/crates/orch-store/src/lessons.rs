//! The on-disk shape of one `lesson_written` row (#599 §3, D58, D286): a
//! lesson orch sent, or is sending, to remind-me for one (task, claim,
//! trigger). Saved pending before any request byte is sent; then unsent
//! (provably never left) or written with its memory id.
//!
//! Positional bincode under the schema tag below: the v1 layout is the
//! format, and any layout change needs a new tag (see `record.rs`).

use orch_lens::lesson::{Sent, Trigger, Written};
use rusty_multimodal_db_engine::generic::traits::{
    IndexedField, Record, ScannableField, SchemaTag,
};
use serde::{Deserialize, Serialize};

use crate::probes::hash_parts;
use crate::record::{ById, Revision};
use crate::StoreError;

/// Engine key for a lesson: its board, claim and trigger.
pub fn key(board: &str, claim: u64, trigger: Trigger) -> i64 {
    hash_parts(&[
        board.as_bytes(),
        &claim.to_le_bytes(),
        trigger.as_str().as_bytes(),
    ])
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LessonRecord {
    id: i64,
    pub revision: i64,
    board: String,
    claim: u64,
    trigger: String,
    rev: u64,
    /// `pending`, `unsent` or `written`.
    sent: String,
    /// Set exactly when `sent` is `written`.
    memory_id: Option<String>,
}

impl LessonRecord {
    pub fn new(board: &str, row: &Written, revision: u64) -> Self {
        Self {
            id: key(board, row.claim, row.trigger),
            revision: revision as i64,
            board: board.to_owned(),
            claim: row.claim,
            trigger: row.trigger.as_str().to_owned(),
            rev: row.rev,
            sent: match row.sent {
                Sent::Pending => "pending",
                Sent::Unsent => "unsent",
                Sent::Written(_) => "written",
            }
            .to_owned(),
            memory_id: match &row.sent {
                Sent::Written(id) => Some(id.clone()),
                _ => None,
            },
        }
    }

    /// Does this record hold `row`'s lesson on `board`?
    pub fn is(&self, board: &str, claim: u64, trigger: Trigger) -> bool {
        (self.board.as_str(), self.claim, self.trigger.as_str()) == (board, claim, trigger.as_str())
    }

    /// The row, once its trigger and key check out.
    pub fn into_row(self) -> Result<Written, StoreError> {
        let trigger = Trigger::parse(&self.trigger).ok_or_else(|| {
            StoreError::Corrupt(format!("lesson has an unknown trigger {:?}", self.trigger))
        })?;
        if key(&self.board, self.claim, trigger) != self.id {
            return Err(StoreError::Corrupt(format!(
                "lesson key {} does not match its fields",
                self.id
            )));
        }
        let sent = match (self.sent.as_str(), self.memory_id) {
            ("pending", None) => Sent::Pending,
            ("unsent", None) => Sent::Unsent,
            ("written", Some(id)) => Sent::Written(id),
            (state, id) => {
                return Err(StoreError::Corrupt(format!(
                    "lesson state {state:?} with memory id {id:?}"
                )))
            }
        };
        Ok(Written {
            claim: self.claim,
            trigger,
            rev: self.rev,
            sent,
        })
    }
}

impl Record for LessonRecord {
    type Id = i64;
    fn id(&self) -> i64 {
        self.id
    }
}

impl SchemaTag for LessonRecord {
    const SCHEMA_TAG: &'static str = "rusty_orch::LessonRecord::v1";
}

impl IndexedField<ById> for LessonRecord {
    type IndexValue = i64;
    fn indexed_value(&self) -> &i64 {
        &self.id
    }
}

impl ScannableField<Revision> for LessonRecord {
    type ScanValue = i64;
    fn scannable_value(&self) -> i64 {
        self.revision
    }
    fn set_scannable_value(&mut self, value: i64) {
        self.revision = value;
    }
}
