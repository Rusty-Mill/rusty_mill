//! `lel_treegen`: the seeded synthetic dedup test tree for Let Em Loose card
//! #1319 (design `docs/projects/let-em-loose/1319-synthetic-tree-design.md`,
//! D240–D243, D246).
//!
//! [`plan`] turns `(seed, scale, profile)` into every entry and every expected
//! group with no I/O, [`delta`] adds the seeded 50 GB x scale delta, and
//! [`manifest`] renders either as canonical JSON Lines whose sha256 names the
//! tree. File bytes are a pure function of an entry ([`bytes`], [`image`]);
//! [`fsio`] is the only module that touches the filesystem.
//!
//! ```
//! use lel_treegen::{Profile, manifest, plan::plan};
//! let profile = Profile::default();
//! let tree = plan(42, 0.0001, &profile)?;
//! let bytes = manifest::render(&tree)?;
//! assert_eq!(manifest::digest(&bytes).len(), 64);
//! # Ok::<(), lel_treegen::ProfileError>(())
//! ```

pub mod bytes;
pub mod delta;
pub mod fsio;
pub mod image;
pub mod manifest;
pub mod plan;
pub mod profile;
pub mod rng;
pub mod validate;

pub use profile::{Profile, ProfileError};
