//! `lel.manifest.json` (v1): which Factory domains each Let Em Loose lens may
//! load. Spec: `docs/projects/ai-env-manager/lel-manifest-spec.md`.
//!
//! Pure: [`Manifest::parse`] reads the text, [`Facts`] is what the caller read
//! from Factory (`lens.json`, `domains.json`, file sizes), and [`check`]
//! compares the two. The `aienv` CLI and `rusty_orch` both call [`check`].

mod check;
mod facts;
mod manifest;

pub use check::{check, Report};
pub use facts::{Facts, FileFact, Pack};
pub use manifest::{Budget, LensEntry, Manifest};

/// The manifest's file name, at the target repo root.
pub const FILE: &str = "lel.manifest.json";
/// The most bytes a manifest may have.
pub const MAX_BYTES: usize = 64 * 1024;
