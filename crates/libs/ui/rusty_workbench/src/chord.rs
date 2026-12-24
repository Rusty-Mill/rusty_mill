//! Chords: a key with its modifiers, as written in a settings file
//! (`ctrl+shift+p`) and as a host reports it.

use std::fmt;
use std::str::FromStr;

/// The key of a chord. Letters are stored lower-case, so `Shift` is the only
/// way a chord asks for a capital.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Key {
    Char(char),
    /// A function key, `F1` to `F24`.
    F(u8),
    Enter,
    Escape,
    Tab,
    Space,
    Backspace,
    Delete,
    Up,
    Down,
    Left,
    Right,
    Home,
    End,
    PageUp,
    PageDown,
}

const NAMED: [(&str, Key); 15] = [
    ("enter", Key::Enter),
    ("escape", Key::Escape),
    ("tab", Key::Tab),
    ("space", Key::Space),
    ("backspace", Key::Backspace),
    ("delete", Key::Delete),
    ("up", Key::Up),
    ("down", Key::Down),
    ("left", Key::Left),
    ("right", Key::Right),
    ("home", Key::Home),
    ("end", Key::End),
    ("pageup", Key::PageUp),
    ("pagedown", Key::PageDown),
    ("esc", Key::Escape),
];

/// Why a chord could not be read.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ParseError {
    /// Nothing, or a `+` with nothing after it.
    Empty,
    /// A part that is neither a modifier nor a key.
    Unknown(String),
    /// Modifiers with no key.
    NoKey,
    /// More than one key (`a+b`).
    TwoKeys,
    /// A modifier named twice.
    RepeatedModifier(String),
}

impl fmt::Display for ParseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Empty => f.write_str("empty chord"),
            Self::Unknown(p) => write!(f, "unknown key or modifier `{p}`"),
            Self::NoKey => f.write_str("a chord needs a key besides its modifiers"),
            Self::TwoKeys => f.write_str("a chord has one key"),
            Self::RepeatedModifier(m) => write!(f, "modifier `{m}` is repeated"),
        }
    }
}

impl std::error::Error for ParseError {}

/// A key and the modifiers held with it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Chord {
    pub ctrl: bool,
    pub alt: bool,
    pub shift: bool,
    /// Command on macOS, the Windows key elsewhere.
    pub meta: bool,
    pub key: Key,
}

impl Chord {
    /// `key` alone, with no modifier.
    pub const fn bare(key: Key) -> Self {
        Self {
            ctrl: false,
            alt: false,
            shift: false,
            meta: false,
            key,
        }
    }
}

impl FromStr for Chord {
    type Err = ParseError;

    /// `ctrl+shift+p`, `alt+left`, `F5`: modifiers then one key, joined by
    /// `+`, in any case and order. A literal plus is `plus`.
    fn from_str(text: &str) -> Result<Self, ParseError> {
        let mut chord = Self::bare(Key::Enter);
        let mut key = None;
        for part in text.split('+') {
            let part = part.trim().to_lowercase();
            if part.is_empty() {
                return Err(ParseError::Empty);
            }
            let flag = match part.as_str() {
                "ctrl" | "control" => Some(&mut chord.ctrl),
                "alt" | "option" => Some(&mut chord.alt),
                "shift" => Some(&mut chord.shift),
                "meta" | "cmd" | "super" | "win" => Some(&mut chord.meta),
                _ => None,
            };
            if let Some(flag) = flag {
                if std::mem::replace(flag, true) {
                    return Err(ParseError::RepeatedModifier(part));
                }
                continue;
            }
            if key.replace(key_of(&part)?).is_some() {
                return Err(ParseError::TwoKeys);
            }
        }
        chord.key = key.ok_or(ParseError::NoKey)?;
        Ok(chord)
    }
}

fn key_of(part: &str) -> Result<Key, ParseError> {
    if let Some((_, key)) = NAMED.iter().find(|(name, _)| *name == part) {
        return Ok(*key);
    }
    if part == "plus" {
        return Ok(Key::Char('+'));
    }
    if let Some(n) = part.strip_prefix('f').and_then(|n| n.parse::<u8>().ok())
        && (1..=24).contains(&n)
    {
        return Ok(Key::F(n));
    }
    let mut chars = part.chars();
    match (chars.next(), chars.next()) {
        (Some(c), None) if !c.is_control() => Ok(Key::Char(c)),
        _ => Err(ParseError::Unknown(part.to_owned())),
    }
}

impl fmt::Display for Chord {
    /// The canonical spelling: modifiers in `ctrl`, `alt`, `shift`, `meta`
    /// order, then the key; reading it back gives the same chord.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (held, name) in [
            (self.ctrl, "ctrl"),
            (self.alt, "alt"),
            (self.shift, "shift"),
            (self.meta, "meta"),
        ] {
            if held {
                write!(f, "{name}+")?;
            }
        }
        match self.key {
            Key::Char('+') => f.write_str("plus"),
            Key::Char(c) => write!(f, "{c}"),
            Key::F(n) => write!(f, "f{n}"),
            key => {
                let name = NAMED
                    .iter()
                    .find(|(_, k)| *k == key)
                    .map_or("?", |(n, _)| n);
                f.write_str(name)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn chord(text: &str) -> Chord {
        text.parse().expect("a chord")
    }

    #[test]
    fn modifiers_and_a_key_in_any_case_and_order() {
        let want = Chord {
            ctrl: true,
            shift: true,
            ..Chord::bare(Key::Char('p'))
        };
        assert_eq!(chord("ctrl+shift+p"), want);
        assert_eq!(chord("Shift+CTRL+P"), want);
        assert_eq!(chord("f5"), Chord::bare(Key::F(5)));
        assert_eq!(chord("Esc"), Chord::bare(Key::Escape));
        assert_eq!(chord("ctrl+plus").key, Key::Char('+'));
    }

    #[test]
    fn display_reads_back_as_the_same_chord() {
        for text in [
            "ctrl+shift+p",
            "alt+left",
            "f12",
            "meta+,",
            "ctrl+plus",
            "pagedown",
        ] {
            let c = chord(text);
            assert_eq!(c.to_string().parse::<Chord>(), Ok(c), "{text}");
        }
        assert_eq!(chord("shift+ctrl+a").to_string(), "ctrl+shift+a");
    }

    #[test]
    fn bad_chords_say_why() {
        assert_eq!("".parse::<Chord>(), Err(ParseError::Empty));
        assert_eq!("ctrl+".parse::<Chord>(), Err(ParseError::Empty));
        assert_eq!("ctrl".parse::<Chord>(), Err(ParseError::NoKey));
        assert_eq!("a+b".parse::<Chord>(), Err(ParseError::TwoKeys));
        assert_eq!(
            "ctrl+control+a".parse::<Chord>(),
            Err(ParseError::RepeatedModifier("control".into()))
        );
        assert_eq!(
            "f25".parse::<Chord>(),
            Err(ParseError::Unknown("f25".into()))
        );
        assert_eq!(
            "ctrl+hello".parse::<Chord>(),
            Err(ParseError::Unknown("hello".into()))
        );
    }
}
