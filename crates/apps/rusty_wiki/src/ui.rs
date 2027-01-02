//! `rusty_wiki ui`: a window that mounts and unmounts without the command line.
//!
//! The window only builds a `mount` command and runs it as a child of itself,
//! so mounting behaves exactly as it does from a terminal. Closing the window
//! closes the child's input, which unmounts; until an unmount is
//! confirmed, or the operator says so, no window starts another.

mod app;
pub mod editor;
mod marker;
mod rich;
mod session;
mod settings;
mod view;

pub use app::run;
