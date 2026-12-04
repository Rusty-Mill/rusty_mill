//! The on-disk shape of one #596 question record (lel:596:question-record):
//! one ask that made a call, answered or failed.
//!
//! Positional bincode under the schema tag below: the v1 layout is the
//! format, and any layout change needs a new tag (see `record.rs`).

use orch_core::AgentId;
use orch_lens::ask::{Gap, QuestionRow};
use rusty_multimodal_db_engine::generic::traits::{
    IndexedField, Record, ScannableField, SchemaTag,
};
use serde::{Deserialize, Serialize};

use crate::probes::hash_parts;
use crate::record::{ById, Revision};
use crate::StoreError;

/// Engine key for a row: its task, claim, epoch, gap and lens.
pub fn key(row: &QuestionRow) -> i64 {
    hash_parts(&[
        row.task.as_bytes(),
        &row.claim.to_le_bytes(),
        &row.epoch.to_le_bytes(),
        &[row.gap.code()],
        row.lens.as_bytes(),
    ])
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct QuestionRecord {
    id: i64,
    pub revision: i64,
    task: String,
    run: String,
    pass: u32,
    claim: u64,
    epoch: u32,
    gap: u8,
    lens: String,
    provider: String,
    value: u64,
    asked_ms: u64,
    /// 0 answered, 1 failed.
    outcome: u8,
    posts: Vec<u64>,
}

impl QuestionRecord {
    pub fn new(row: &QuestionRow, revision: u64) -> Self {
        Self {
            id: key(row),
            revision: revision as i64,
            task: row.task.clone(),
            run: row.run.clone(),
            pass: row.pass,
            claim: row.claim,
            epoch: row.epoch,
            gap: row.gap.code(),
            lens: row.lens.clone(),
            provider: row.provider.as_str().to_owned(),
            value: row.value,
            asked_ms: row.asked_ms,
            outcome: u8::from(!row.answered),
            posts: row.posts.clone(),
        }
    }

    /// Does this record hold the ask `row` names?
    pub fn is(&self, row: &QuestionRow) -> bool {
        self.task == row.task
            && self.claim == row.claim
            && self.epoch == row.epoch
            && self.gap == row.gap.code()
            && self.lens == row.lens
    }

    /// The row, once its key, gap, provider and outcome check out.
    pub fn into_row(self) -> Result<QuestionRow, StoreError> {
        let corrupt = |what: String| StoreError::Corrupt(format!("question {}: {what}", self.id));
        let gap =
            Gap::of_code(self.gap).ok_or_else(|| corrupt(format!("gap code {}", self.gap)))?;
        let provider = AgentId::new(&self.provider)
            .map_err(|e| corrupt(format!("provider {:?}: {e}", self.provider)))?;
        let answered = match self.outcome {
            0 => true,
            1 => false,
            n => return Err(corrupt(format!("outcome code {n}"))),
        };
        let id = self.id;
        let row = QuestionRow {
            task: self.task,
            run: self.run,
            pass: self.pass,
            claim: self.claim,
            epoch: self.epoch,
            gap,
            lens: self.lens,
            provider,
            value: self.value,
            asked_ms: self.asked_ms,
            answered,
            posts: self.posts,
        };
        if key(&row) != id {
            return Err(StoreError::Corrupt(format!(
                "question key {id} does not match its fields"
            )));
        }
        Ok(row)
    }
}

impl Record for QuestionRecord {
    type Id = i64;
    fn id(&self) -> i64 {
        self.id
    }
}

impl SchemaTag for QuestionRecord {
    const SCHEMA_TAG: &'static str = "rusty_orch::QuestionRecord::v1";
}

impl IndexedField<ById> for QuestionRecord {
    type IndexValue = i64;
    fn indexed_value(&self) -> &i64 {
        &self.id
    }
}

impl ScannableField<Revision> for QuestionRecord {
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

    fn row(gap: Gap, answered: bool) -> QuestionRow {
        QuestionRow {
            task: "t".to_owned(),
            run: "r1".to_owned(),
            pass: 2,
            claim: 7,
            epoch: 1,
            gap,
            lens: "adversary".to_owned(),
            provider: AgentId::new("claude").expect("id"),
            value: 400,
            asked_ms: 1_700_000,
            answered,
            posts: if answered { vec![100, 101] } else { vec![] },
        }
    }

    #[test]
    fn a_record_round_trips_every_gap_and_outcome() {
        for g in orch_lens::ask::GAPS {
            for answered in [true, false] {
                let r = row(g, answered);
                assert_eq!(QuestionRecord::new(&r, 1).into_row().expect("valid"), r);
            }
        }
    }

    #[test]
    fn a_moved_key_or_bad_code_is_corrupt() {
        let mut moved = QuestionRecord::new(&row(Gap::Contested, true), 1);
        moved.epoch = 2;
        assert!(matches!(moved.into_row(), Err(StoreError::Corrupt(_))));
        let mut gap = QuestionRecord::new(&row(Gap::Contested, true), 1);
        gap.gap = 5;
        assert!(matches!(gap.into_row(), Err(StoreError::Corrupt(_))));
        let mut outcome = QuestionRecord::new(&row(Gap::Contested, true), 1);
        outcome.outcome = 2;
        assert!(matches!(outcome.into_row(), Err(StoreError::Corrupt(_))));
        let mut provider = QuestionRecord::new(&row(Gap::Contested, true), 1);
        provider.provider = "Not An Id".to_owned();
        assert!(matches!(provider.into_row(), Err(StoreError::Corrupt(_))));
    }
}
