//! The Let Em Loose manifest, `lel.manifest.json` version 1.
//!
//! Spec: `docs/projects/ai-env-manager/lel-manifest-spec.md`. Pure, no I/O (pack D4): a caller
//! reads the file and the Factory facts, [`parse`] turns text into a [`Manifest`], and [`check`]
//! compares it with [`Known`]. Ai Env Manager's CLI and orch both call these, so CI and runtime
//! cannot disagree (D52).

mod check;
mod parse;

pub use check::{check, Finding, Known, Severity, SizedFile};
pub use parse::{parse, Budget, LensEntry, Manifest, ParseError, MAX_BYTES};
