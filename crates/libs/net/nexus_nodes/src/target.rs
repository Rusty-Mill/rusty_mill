use std::fmt;

use crate::{Error, printable};

/// A name that is safe to hand to `ssh`: not empty, no leading `-` (which
/// `ssh` would read as an option), no space and no control character.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Target(String);

impl Target {
    /// Checks `name`; the only way to make a `Target`.
    pub fn new(name: &str) -> Result<Self, Error> {
        let bad = name.is_empty()
            || name.starts_with('-')
            || name.chars().any(|c| c.is_whitespace() || c.is_control());
        if bad {
            return Err(Error::BadName(printable(name)));
        }
        Ok(Self(name.to_owned()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for Target {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.pad(&self.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_ssh_could_misread_is_refused() {
        for bad in ["", "-oProxyCommand=x", "a b", "a\u{1b}[2J", "a\n"] {
            assert!(Target::new(bad).is_err(), "{bad:?}");
        }
        assert_eq!(
            Target::new("me@box").map(|t| t.to_string()),
            Ok("me@box".into())
        );
    }

    #[test]
    fn the_error_does_not_repeat_control_characters() {
        let said = Target::new("-\u{1b}[2J").expect_err("refused").to_string();
        assert!(!said.contains('\u{1b}'), "{said:?}");
    }
}
