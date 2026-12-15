//! Runs the `footprint` example's unit tests under `cargo nextest`, which CI
//! uses and which does not run example targets' tests.
#![allow(dead_code)]

#[path = "../examples/footprint.rs"]
mod footprint;
