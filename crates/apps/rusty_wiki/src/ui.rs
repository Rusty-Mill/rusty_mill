//! `rusty_wiki ui`: a window that mounts and unmounts without the command line.
//!
//! The window only builds a `mount` command and runs it as a child of itself,
//! so mounting behaves exactly as it does from a terminal. Closing the window
//! closes the child's input, which unmounts; if that is not confirmed in time,
//! the next window says so.

mod app;
mod session;
mod settings;
mod view;

pub use app::run;
