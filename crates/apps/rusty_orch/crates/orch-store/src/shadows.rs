//! The on-disk shape of one #596 shadow row (lel:596:shadow-record): one lens's round in one
//! pass of one `lens run`, saved only when a shadow policy is set.
//!
//! Positional bincode under the schema tag below: the v1 layout is the
//! format, and any layout change needs a new tag (see `record.rs`).

use orch_lens::ask::Gap;
use orch_lens::schedule::Slot;
use orch_lens::shadow::{Pick, ShadowRow};
use rusty_multimodal_db_engine::generic::traits::{
    IndexedField, Record, ScannableField, SchemaTag,
};
use serde::{Deserialize, Serialize};

use crate::probes::hash_parts;
use crate::record::{ById, Revision};
use crate::StoreError;

/// Engine key for a row: its task, run, pass and lens.
pub fn key(row: &ShadowRow) -> i64 {
    hash_parts(&[
        row.task.as_bytes(),
        row.run.as_bytes(),
        &row.pass.to_le_bytes(),
        row.lens.as_bytes(),
    ])
}

/// A slot as stored: 0 review, 1 look-harder, 2 rebel, 256 + n proposal n,
/// 512 + the gap's code for an ask (lel:596:ask-slot), 768 + n for revision n
/// (#1849).
fn slot_code(slot: Slot) -> u16 {
    match slot {
        Slot::Review => 0,
        Slot::LookHarder => 1,
        Slot::Rebel => 2,
        Slot::Revise(n) => 768 + u16::from(n),
        Slot::Propose(n) => 256 + u16::from(n),
        Slot::Ask(g) => 512 + u16::from(g.code()),
    }
}

fn slot_of(code: u16) -> Result<Slot, StoreError> {
    match code {
        0 => Ok(Slot::Review),
        1 => Ok(Slot::LookHarder),
        2 => Ok(Slot::Rebel),
        256..=511 => Ok(Slot::Propose((code - 256) as u8)),
        512..=767 => u8::try_from(code - 512)
            .ok()
            .and_then(Gap::of_code)
            .map(Slot::Ask)
            .ok_or_else(|| StoreError::Corrupt(format!("shadow slot code {code}"))),
        768..=1023 => Ok(Slot::Revise((code - 768) as u8)),
        _ => Err(StoreError::Corrupt(format!("shadow slot code {code}"))),
    }
}

fn codes(picks: &[Pick]) -> Vec<(u64, u16)> {
    picks.iter().map(|(c, s)| (*c, slot_code(*s))).collect()
}

fn picks(codes: Vec<(u64, u16)>) -> Result<Vec<Pick>, StoreError> {
    codes
        .into_iter()
        .map(|(c, s)| Ok((c, slot_of(s)?)))
        .collect()
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ShadowRecord {
    id: i64,
    pub revision: i64,
    task: String,
    run: String,
    pass: u32,
    lens: String,
    policy: String,
    shadow_policy: String,
    ran: Vec<(u64, u16)>,
    shadow: Vec<(u64, u16)>,
    values: Vec<(u64, u64)>,
}

impl ShadowRecord {
    pub fn new(row: &ShadowRow, revision: u64) -> Self {
        Self {
            id: key(row),
            revision: revision as i64,
            task: row.task.clone(),
            run: row.run.clone(),
            pass: row.pass,
            lens: row.lens.clone(),
            policy: row.policy.clone(),
            shadow_policy: row.shadow_policy.clone(),
            ran: codes(&row.ran),
            shadow: codes(&row.shadow),
            values: row.values.clone(),
        }
    }

    /// Does this record hold the round `row` names?
    pub fn is(&self, row: &ShadowRow) -> bool {
        self.task == row.task
            && self.run == row.run
            && self.pass == row.pass
            && self.lens == row.lens
    }

    /// The row, once its key and slots check out.
    pub fn into_row(self) -> Result<ShadowRow, StoreError> {
        let id = self.id;
        let row = ShadowRow {
            task: self.task,
            run: self.run,
            pass: self.pass,
            lens: self.lens,
            policy: self.policy,
            shadow_policy: self.shadow_policy,
            ran: picks(self.ran)?,
            shadow: picks(self.shadow)?,
            values: self.values,
        };
        if key(&row) != id {
            return Err(StoreError::Corrupt(format!(
                "shadow key {id} does not match its fields"
            )));
        }
        Ok(row)
    }
}

impl Record for ShadowRecord {
    type Id = i64;
    fn id(&self) -> i64 {
        self.id
    }
}

impl SchemaTag for ShadowRecord {
    const SCHEMA_TAG: &'static str = "rusty_orch::ShadowRecord::v1";
}

impl IndexedField<ById> for ShadowRecord {
    type IndexValue = i64;
    fn indexed_value(&self) -> &i64 {
        &self.id
    }
}

impl ScannableField<Revision> for ShadowRecord {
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

    fn row() -> ShadowRow {
        ShadowRow {
            task: "t".to_owned(),
            run: "r1".to_owned(),
            pass: 2,
            lens: "adversary".to_owned(),
            policy: "event".to_owned(),
            shadow_policy: "value:1".to_owned(),
            ran: vec![(7, Slot::Review), (8, Slot::Propose(1)), (8, Slot::Rebel)],
            shadow: vec![
                (8, Slot::LookHarder),
                (8, Slot::Propose(255)),
                (8, Slot::Ask(Gap::NoExecution)),
                (9, Slot::Ask(Gap::UntestedRisk)),
            ],
            values: vec![(7, 0), (8, 400)],
        }
    }

    #[test]
    fn a_record_round_trips_every_slot() {
        assert_eq!(
            ShadowRecord::new(&row(), 1).into_row().expect("valid"),
            row()
        );
    }

    #[test]
    fn a_moved_key_or_unknown_slot_is_corrupt() {
        let mut moved = ShadowRecord::new(&row(), 1);
        moved.pass = 3;
        assert!(matches!(moved.into_row(), Err(StoreError::Corrupt(_))));
        let mut bad = ShadowRecord::new(&row(), 1);
        bad.ran[0].1 = 3;
        assert!(matches!(bad.into_row(), Err(StoreError::Corrupt(_))));
        let mut high = ShadowRecord::new(&row(), 1);
        high.shadow[0].1 = 517;
        assert!(matches!(high.into_row(), Err(StoreError::Corrupt(_))));
    }
}
