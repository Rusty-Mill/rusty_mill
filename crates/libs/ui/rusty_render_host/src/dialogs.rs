//! The host's native dialogs: a port the app reaches through `Cx`.
//!
//! [`Dialogs`] is the port. [`Declined`] is the adapter that needs no OS (the
//! default, and the fake for headless tests): every dialog reports cancelled.
//! With the `dialogs` feature, [`System`] opens real OS dialogs (rfd). Calls
//! block until the user answers.

use std::path::PathBuf;

/// What a message dialog offers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Level {
    Info,
    Warning,
    Error,
}

/// A place to ask the user for files and answers.
pub trait Dialogs {
    /// Pick one existing file; `None` when cancelled. `extensions` are
    /// lowercase without the dot; empty accepts any file.
    fn open_file(&mut self, title: &str, extensions: &[&str]) -> Option<PathBuf>;
    /// Pick where to save; `name` is the suggested file name. `None` when
    /// cancelled.
    fn save_file(&mut self, title: &str, name: &str) -> Option<PathBuf>;
    /// Ask a yes/no question; `false` when answered no or dismissed.
    fn confirm(&mut self, level: Level, title: &str, text: &str) -> bool;
}

/// Dialogs that always report cancelled, with no OS involved.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Declined;

impl Dialogs for Declined {
    fn open_file(&mut self, _: &str, _: &[&str]) -> Option<PathBuf> {
        None
    }

    fn save_file(&mut self, _: &str, _: &str) -> Option<PathBuf> {
        None
    }

    fn confirm(&mut self, _: Level, _: &str, _: &str) -> bool {
        false
    }
}

/// The OS dialogs.
#[cfg(feature = "dialogs")]
#[derive(Clone, Copy, Debug, Default)]
pub struct System;

#[cfg(feature = "dialogs")]
impl Dialogs for System {
    fn open_file(&mut self, title: &str, extensions: &[&str]) -> Option<PathBuf> {
        let mut d = rfd::FileDialog::new().set_title(title);
        if !extensions.is_empty() {
            d = d.add_filter("files", extensions);
        }
        d.pick_file()
    }

    fn save_file(&mut self, title: &str, name: &str) -> Option<PathBuf> {
        rfd::FileDialog::new()
            .set_title(title)
            .set_file_name(name)
            .save_file()
    }

    fn confirm(&mut self, level: Level, title: &str, text: &str) -> bool {
        let level = match level {
            Level::Info => rfd::MessageLevel::Info,
            Level::Warning => rfd::MessageLevel::Warning,
            Level::Error => rfd::MessageLevel::Error,
        };
        let done = rfd::MessageDialog::new()
            .set_level(level)
            .set_title(title)
            .set_description(text)
            .set_buttons(rfd::MessageButtons::YesNo)
            .show();
        done == rfd::MessageDialogResult::Yes
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn declined_cancels_every_dialog() {
        let mut d = Declined;
        assert_eq!(d.open_file("Open", &["md"]), None);
        assert_eq!(d.save_file("Save", "a.md"), None);
        assert!(!d.confirm(Level::Warning, "Quit", "Discard changes?"));
    }
}
