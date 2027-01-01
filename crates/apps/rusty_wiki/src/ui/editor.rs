//! `rusty_wiki edit <store.db>`: a window that edits the pages of a store as
//! markdown source. A save is a compare-and-set against the revision that was
//! opened, so a page changed elsewhere is never overwritten.

mod app;
mod pages;
mod view;

pub use app::run;
