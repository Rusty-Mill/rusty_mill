//! What a user types, for an app that edits text. The click-and-focus keys of
//! [`HostEvent`](crate::HostEvent) say nothing of characters or modifiers.

/// A key that edits or moves rather than producing a character.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EditKey {
    Left,
    Right,
    Up,
    Down,
    Home,
    End,
    PageUp,
    PageDown,
    Backspace,
    Delete,
    Enter,
    Tab,
    Escape,
}

/// The modifiers held with a key.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Mods {
    pub shift: bool,
    /// Ctrl, or the Super/Command key. AltGr, which types characters, is not.
    pub command: bool,
}

/// One thing typed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Typed {
    /// Characters to insert: a key's own, or what an input method committed.
    Text(String),
    Key(EditKey, Mods),
    /// A character key pressed with the command modifier, in lower case.
    Command(char, Mods),
}
