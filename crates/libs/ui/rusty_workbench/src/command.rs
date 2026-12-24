//! Commands: what can be done, by a stable id.

use std::fmt;

/// One thing a user can do. The id is what keybindings and settings name, so it
/// never changes; the title is what a menu or palette shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Command {
    pub id: &'static str,
    pub title: &'static str,
}

/// Why a [`Registry`] could not be built.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RegistryError {
    /// Two commands share an id.
    Duplicate(&'static str),
    /// An id is empty.
    Empty,
}

impl fmt::Display for RegistryError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Duplicate(id) => write!(f, "command `{id}` is registered twice"),
            Self::Empty => f.write_str("a command has an empty id"),
        }
    }
}

impl std::error::Error for RegistryError {}

/// Every command a screen offers, in the order it lists them.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Registry(Vec<Command>);

impl Registry {
    /// The registry of `commands`; ids must be non-empty and unique.
    pub fn new(commands: impl IntoIterator<Item = Command>) -> Result<Self, RegistryError> {
        let mut all: Vec<Command> = Vec::new();
        for command in commands {
            if command.id.is_empty() {
                return Err(RegistryError::Empty);
            }
            if all.iter().any(|c| c.id == command.id) {
                return Err(RegistryError::Duplicate(command.id));
            }
            all.push(command);
        }
        Ok(Self(all))
    }

    /// The command named `id`.
    pub fn get(&self, id: &str) -> Option<&Command> {
        self.0.iter().find(|c| c.id == id)
    }

    /// Every command, in registration order.
    pub fn all(&self) -> &[Command] {
        &self.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAVE: Command = Command {
        id: "file.save",
        title: "Save",
    };
    const OPEN: Command = Command {
        id: "file.open",
        title: "Open",
    };

    #[test]
    fn commands_are_found_by_id_and_listed_in_order() {
        let r = Registry::new([SAVE, OPEN]).expect("unique ids");
        assert_eq!(r.get("file.open"), Some(&OPEN));
        assert_eq!(r.get("file.close"), None);
        assert_eq!(r.all(), &[SAVE, OPEN]);
    }

    #[test]
    fn a_duplicate_or_empty_id_is_refused() {
        assert_eq!(
            Registry::new([SAVE, SAVE]),
            Err(RegistryError::Duplicate("file.save"))
        );
        let blank = Command { id: "", title: "x" };
        assert_eq!(Registry::new([blank]), Err(RegistryError::Empty));
        assert_eq!(Registry::new([]), Ok(Registry::default()));
    }
}
