//! The Portfolio Intelligence tab's model (card #1707, slices 1 to 3): the port the
//! tab reads through and the pure view built from its answers.
//!
//! Portfolio Intelligence (PI) is the only source of truth: this module ranks,
//! thresholds and scores nothing. It keeps PI's hedges (candidate, advisory,
//! evidence) and refuses to show an item that lost them (PT5). The view and the
//! wire parsing do no I/O; only [`CliSource`] (slice 2) runs `portfolio-cli`,
//! behind [`PortfolioSource`].

mod cli;
mod host;
mod paint;
mod rows;
mod setup;
mod view;
mod wire;

pub use cli::{CliSource, Config, Output, Process, Runner};
pub use host::PortfolioHost;
pub use rows::{Row, Tone, detail, items, rows};
pub use setup::from_settings;
pub use view::{Snapshot, View, headline};
pub use wire::Scope;

/// A reply that does not use PI's `schema_version` 2 fails closed (PI D21).
pub const SCHEMA_VERSION: u32 = 2;

/// Registry entity kinds the first slices list.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EntityKind {
    Project,
    Repository,
}

/// A registry entity, as `registry-query entities` lists it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entity {
    pub id: String,
    pub kind: EntityKind,
    pub label: String,
}

/// What a finding is. Each kind has fixed wording in [`headline`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FindingKind {
    Duplicate,
    Consolidation,
    Dormancy,
    Activity,
    Link,
}

/// How PI came to know it; shown as a text label, never colour alone.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Basis {
    Observed,
    Inferred,
}

/// One candidate or observation, with the marks PI set on it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Finding {
    pub kind: FindingKind,
    pub subject: String,
    pub repositories: Vec<String>,
    /// Entity ids PI cites. An item with none is not shown as an insight.
    pub evidence: Vec<String>,
    pub basis: Option<Basis>,
    /// PI's hedge was present: `verified_duplicate: false`, `advisory` or
    /// `decision_required`. Without it the item is not shown as an insight.
    pub hedged: bool,
    /// Dormancy only: last observed work and the window PI used.
    pub since: Option<String>,
    pub window_days: Option<u32>,
}

/// One answer: its items, PI's `partial` (exit 2) and whether more pages
/// remain. Cursors are PI's and stay with the adapter.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Page<T> {
    pub items: Vec<T>,
    pub partial: bool,
    pub more: bool,
}

/// Why a read failed. Shown as plain text, never as markup.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SourceError {
    /// A reply with a `schema_version` other than [`SCHEMA_VERSION`].
    Schema(u32),
    /// The derived file does not match the scope or grant.
    Binding,
    /// PI's stderr line (exit 1), the timeout or an unreadable reply.
    Failed(String),
}

/// The port: PI's read-only queries. Every method only reads.
pub trait PortfolioSource {
    fn entities(&self) -> Result<Page<Entity>, SourceError>;
    fn findings(&self) -> Result<Page<Finding>, SourceError>;
}
