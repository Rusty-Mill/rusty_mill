//! Blackboard Protocol core. Pure: no I/O, no clock, no randomness.
//!
//! `engine::handle` turns a `Command` into events and a response. `TaskState`
//! is the fold over events. `store` holds the storage trait and an in-memory
//! implementation for stage 1.

#![forbid(unsafe_code)]

pub mod claims;
mod claims_engine;
pub mod codec;
pub mod coedit;
pub mod command;
pub mod engine;
pub mod event;
pub mod fs_store;
pub mod history;
pub mod ids;
pub mod metrics;
pub mod paths;
pub mod policy;
pub mod record;
pub mod role;
pub mod shadow;
pub mod spec_metrics;
pub mod state;
pub mod store;
pub mod wake;

pub use claims::{
    Affects, ClaimBody, ClaimEscalation, ClaimOutcome, ClaimStatus, ClaimView, ClaimsConfig,
    Direction, EvidenceBody, EvidenceKind, MarkOutcome, Mode, PauseReason, ReopenCause, Stakes,
    Takeover, TakeoverEnd, TakeoverPhase,
};
pub use claims_engine::{MAX_TAKEOVER_BATCH, MAX_TAKEOVER_MINUTES, TAKEOVER_DRAIN_MS};
pub use codec::{decode_artifact, encode_artifact, spec_markdown, SpecFile};
pub use coedit::{Doc, LineId, LineOp, SpecEdit, Unapplied, Version};
pub use command::{
    AgentAction, Code, Command, HostAction, HumanAction, OpenTask, Rejection, Response,
};
pub use engine::{handle, Handled};
pub use event::{
    log_schema, schema_for, schema_supported, EscalateReason, Event, TurnEnd, LOG_SCHEMA,
    LOG_SCHEMA_CLAIMS, LOG_SCHEMA_CONCURRENT, LOG_SCHEMA_EVENT_DRIVEN,
};
pub use fs_store::{log_path_for, FsError, FsStore};
pub use history::claim_history;
pub use ids::*;
pub use policy::{Gates, SchedulingPolicy};
pub use record::*;
pub use role::*;
pub use shadow::{Comparison, Shadow, ShadowKind};
pub use state::{Budget, BudgetField, Card, Gate, Slice, State, TaskState, Turn, TurnKind};
pub use store::{Driver, MemStore, ShadowSink, Store, StoreError};
pub use wake::{can_act, pick_from, wake_set, WakeReason, WAKE_RULES};

pub mod view;
pub use view::TaskView;
