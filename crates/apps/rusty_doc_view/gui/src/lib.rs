//! rusty_doc_view desktop shell (Tauri 2). All behaviour is in [`service`]
//! over the `doc_view_app` core; this crate wires windows to it.
//!
//! Security boundary: only the `library` window has a Tauri capability. Doc
//! windows load claude.ai with none, and every navigation or new-window
//! request passes through the core's `decide`.

pub mod config;
pub mod opener;
pub mod service;
pub mod store;

mod app;

pub use app::run;
