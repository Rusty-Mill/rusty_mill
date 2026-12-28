//! The host's text clipboard: a port the app reaches through `Cx`.
//!
//! [`Clipboard`] is the port. [`Memory`] is the adapter that needs no OS
//! (the default, and the fake for headless tests); with the `clipboard`
//! feature, [`System`] is the OS adapter (arboard). Text only for now.

use std::fmt;

/// Why the clipboard could not be read or written.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Error(pub String);

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "clipboard: {}", self.0)
    }
}

impl std::error::Error for Error {}

/// A place to copy text to and paste it from.
pub trait Clipboard {
    /// The text on the clipboard; `None` when it holds no text.
    fn get_text(&mut self) -> Result<Option<String>, Error>;
    /// Replace the clipboard's content with `text`.
    fn set_text(&mut self, text: &str) -> Result<(), Error>;
}

/// A clipboard held in memory: copy and paste work inside the app, nothing
/// reaches the OS.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Memory(Option<String>);

impl Clipboard for Memory {
    fn get_text(&mut self) -> Result<Option<String>, Error> {
        Ok(self.0.clone())
    }

    fn set_text(&mut self, text: &str) -> Result<(), Error> {
        self.0 = Some(text.to_owned());
        Ok(())
    }
}

/// The OS clipboard.
#[cfg(feature = "clipboard")]
pub struct System(arboard::Clipboard);

#[cfg(feature = "clipboard")]
impl System {
    /// Open the OS clipboard, or say why it is not there (no display, say).
    pub fn new() -> Result<Self, Error> {
        arboard::Clipboard::new()
            .map(Self)
            .map_err(|e| Error(e.to_string()))
    }
}

#[cfg(feature = "clipboard")]
impl Clipboard for System {
    fn get_text(&mut self) -> Result<Option<String>, Error> {
        match self.0.get_text() {
            Ok(text) => Ok(Some(text)),
            Err(arboard::Error::ContentNotAvailable) => Ok(None),
            Err(e) => Err(Error(e.to_string())),
        }
    }

    fn set_text(&mut self, text: &str) -> Result<(), Error> {
        self.0.set_text(text).map_err(|e| Error(e.to_string()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn memory_starts_empty_and_returns_the_last_text_set() {
        let mut c = Memory::default();
        assert_eq!(c.get_text(), Ok(None));
        c.set_text("one").unwrap();
        c.set_text("two ünï").unwrap();
        assert_eq!(c.get_text(), Ok(Some("two ünï".into())));
    }

    #[test]
    fn an_empty_string_is_text_not_absence() {
        let mut c = Memory::default();
        c.set_text("").unwrap();
        assert_eq!(c.get_text(), Ok(Some(String::new())));
    }

    #[test]
    fn the_error_names_the_clipboard() {
        assert_eq!(
            Error("no display".into()).to_string(),
            "clipboard: no display"
        );
    }
}
