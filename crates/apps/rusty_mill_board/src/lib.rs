//! Mill Board: a capability-gated kanban board for humans and agents.
//!
//! - [`api`]: the operation table shared by MCP and web.
//! - [`identities`]: per-model bearer tokens bound to an actor and role.
//! - [`board`]: the service: roles, clock, commit with retry.
//! - [`projects`]: the applications one board serves, and the paths each may change.
//! - [`domain`]: pure cards, column ids and capabilities.
//! - [`external`]: observation-only refs to execution outside Orch (ADR-0006).
//! - [`workflow`]: the admin-edited columns and the moves between them.
//! - [`roadmap`]: a project's roadmap lanes, derived from its cards.
//! - [`refs`]: one typed reference grammar and a read-only view of every pointer a card holds (card #1781).
//! - [`homes`]: each document's one home and `board_where` (card #1782).
//! - [`reconcile`]: where the board and its owners disagree, in plain words (card #1783).
//! - [`trace`]: parent/child decomposition and milestone links, rolled up from cards.
//! - [`mergewatch`]: open cards whose pull request already merged, found from the forge (card #1620).
//! - [`metrics`]: work in progress, flow and lead time, derived from cards.
//! - [`retag`]: re-filing cards when the workflow's columns change, with a rollback record.
//! - [`lift`]: the one-off lift of headed body sections into the typed card fields, with a rollback record.
//! - [`store`]: the storage port and an in-memory adapter.
//! - [`mcp`], [`web`]: the two surfaces over [`api`].
//! - [`github`]: the GitHub issues adapter.
//! - [`sync`]: forge reconcile (issues <-> cards) over a `Forge` port; [`syncer`] runs it in the background.
//! - [`settings`]: admin changes (agents, repositories, projects, roles, GitHub) persisted to files and applied live.
//! - [`tick`]: the rusty_tick adapter, where the cards live (ADR-0012).
//! - [`migrate`]: the one-way copy from rusty_tick into SQLite, with a dry run that writes nothing.
//! - [`drain`]: work in flight, so a stop can wait for it.
//! - [`inbox`]: the decision inbox, open BBP escalations and the actions on them (#595); [`bbp_cli`] reads them from the host's `bbp`.

pub mod agents;
pub mod anchor;
pub mod api;
pub mod backfill;
pub mod bbp_cli;
pub mod board;
pub mod client;
pub mod domain;
pub mod drain;
pub mod duties;
pub mod external;
pub mod github;
pub mod history;
pub mod homes;
pub mod http;
pub mod identities;
pub mod inbox;
pub mod lift;
pub mod logref;
pub mod mcp;
pub mod mergewatch;
pub mod metrics;
pub mod migrate;
pub mod milestones;
// Inert P1B model: no transport, CLI, key discovery or production caller.
#[allow(dead_code)]
mod owner_authority;
pub mod page;
pub mod projects;
pub mod projects_v3;
pub mod receipts;
pub mod reconcile;
pub mod refs;
pub mod repo_feed;
pub mod repos;
pub mod retag;
pub mod roadmap;
pub mod settings;
pub mod spellings;
pub mod sqlite;
pub mod stale;
pub mod store;
pub mod sync;
pub mod syncer;
pub mod tick;
pub mod trace;
pub mod web;
pub mod webdir;
pub mod weekly;
pub mod workflow;

/// Fixture-only exact-head Board source model (P1A); no registered route.
pub mod pr_source;
