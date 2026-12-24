//! Test support for rusty_fuse backends.
//!
//! - [`MemFs`]: an in-memory backend, built with `add_*` calls. It is the reference the port is tested against with no OS
//!   mount (DECISIONS D12, D22).
//! - [`fixture`]: the tree every backend is loaded with before the shared
//!   assertions run.
//! - [`assert_fixture`]: the shared assertions. They panic on failure, as test
//!   helpers do. [`assert_text_fixture`] is the same set for a text store with
//!   implied directories.
//! - [`assert_writable`]: the shared assertions for a [`rusty_fuse::Writable`]
//!   backend.

#![forbid(unsafe_code)]

mod assertions;
mod fixture;
mod memfs;

pub use assertions::{
    assert_fixture, assert_symlink, assert_text_fixture, assert_writable, assert_xattrs,
    collect_dir, CappedSink,
};
pub use fixture::{big_contents, fixture, text_big_contents, FixtureItem, BIG_LEN, HELLO};
pub use memfs::MemFs;
