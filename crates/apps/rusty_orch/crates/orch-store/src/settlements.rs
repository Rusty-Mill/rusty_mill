//! The on-disk shape of one `settlement_seen` stamp (#1397, D37's clock):
//! when orch first saw an `AcceptLine` settlement, since the BBP log has no
//! wall time, and the claim's rev and the time at the first look past the
//! horizon. The
//! outcome is folded from the log when read and never stored.
//!
//! Positional bincode under the schema tag below: the v1 layout is the
//! format, and any layout change needs a new tag (see `record.rs`).

use orch_lens::calibrate::Seen;
use orch_lens::record::MsgId;
use rusty_multimodal_db_engine::generic::traits::{
    IndexedField, Record, ScannableField, SchemaTag,
};
use serde::{Deserialize, Serialize};

use crate::probes::hash_parts;
use crate::record::{ById, Revision};
use crate::StoreError;

/// Engine key for a settlement: its board, claim, epoch and rev.
pub fn key(board: &str, claim: MsgId, epoch: u32, rev: u64) -> i64 {
    hash_parts(&[
        board.as_bytes(),
        &claim.0.to_le_bytes(),
        &epoch.to_le_bytes(),
        &rev.to_le_bytes(),
    ])
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SettlementSeenRecord {
    id: i64,
    pub revision: i64,
    board: String,
    claim: u64,
    epoch: u32,
    rev: u64,
    seen_ms: u64,
    horizon_rev: Option<u64>,
    horizon_ms: Option<u64>,
}

impl SettlementSeenRecord {
    pub fn new(board: &str, s: &Seen, revision: u64) -> Self {
        Self {
            id: key(board, s.claim, s.epoch, s.rev),
            revision: revision as i64,
            board: board.to_owned(),
            claim: s.claim.0,
            epoch: s.epoch,
            rev: s.rev,
            seen_ms: s.seen_ms,
            horizon_rev: s.horizon_rev,
            horizon_ms: s.horizon_ms,
        }
    }

    /// Does this record hold the settlement `s` names on `board`?
    pub fn is(&self, board: &str, s: &Seen) -> bool {
        (self.board.as_str(), self.claim, self.epoch, self.rev)
            == (board, s.claim.0, s.epoch, s.rev)
    }

    /// The stamp, once its key checks out.
    pub fn into_seen(self) -> Result<Seen, StoreError> {
        let s = Seen {
            claim: MsgId(self.claim),
            epoch: self.epoch,
            rev: self.rev,
            seen_ms: self.seen_ms,
            horizon_rev: self.horizon_rev,
            horizon_ms: self.horizon_ms,
        };
        if key(&self.board, s.claim, s.epoch, s.rev) != self.id {
            return Err(StoreError::Corrupt(format!(
                "settlement stamp key {} does not match its fields",
                self.id
            )));
        }
        Ok(s)
    }
}

impl Record for SettlementSeenRecord {
    type Id = i64;
    fn id(&self) -> i64 {
        self.id
    }
}

impl SchemaTag for SettlementSeenRecord {
    const SCHEMA_TAG: &'static str = "rusty_orch::SettlementSeenRecord::v1";
}

impl IndexedField<ById> for SettlementSeenRecord {
    type IndexValue = i64;
    fn indexed_value(&self) -> &i64 {
        &self.id
    }
}

impl ScannableField<Revision> for SettlementSeenRecord {
    type ScanValue = i64;
    fn scannable_value(&self) -> i64 {
        self.revision
    }
    fn set_scannable_value(&mut self, value: i64) {
        self.revision = value;
    }
}
