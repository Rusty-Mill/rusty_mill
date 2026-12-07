//! An attached window's prefix keys (gui-design F2, D49; handoff D104):
//! Ctrl-] arms the prefix, and the next key is a command for the layout,
//! as in the rusty_mux TUI. The mode is one-shot: it ends on that key,
//! with no timer.
//!
//! Pure: [`is_prefix`] tells the arming key and [`command`] what the next
//! one asks for; the window carries them out.

use winit::keyboard::{Key, KeyCode, ModifiersState, NamedKey, PhysicalKey};

use super::floats::Dir4;
use super::layout::Dir;

/// Ctrl-], typed into the focused block by pressing the prefix twice.
pub(crate) const PREFIX: u8 = 0x1d;

/// What the key after the prefix asks for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Command {
    /// Split the focused block: `Dir::Vertical` right, `Dir::Horizontal` down.
    Split(Dir),
    /// Zoom the focused block, or unzoom.
    Zoom,
    /// Close the focused block.
    Close,
    /// Focus the neighbour that way (one axis at a time).
    Focus(isize, isize),
    /// Focus the block with this F2 number, from 1.
    Jump(usize),
    /// Detach the whole window; the session keeps running.
    Detach,
    /// Float the focused block over the layout (mux C42, the TUI's `f`).
    Float,
    /// Raise (`true`) or lower the focused float (`u`, `U`).
    Stack { top: bool },
    /// Focus the next block shown, floats last (`n`): the way to a float
    /// over the tile under it.
    Next,
    /// `m`: the next key, `h j k l`, moves the focused float.
    MoveMode,
    /// Move the focused float one step (after `m`).
    Move(Dir4),
    /// Resize the focused float one step (`H J K L`).
    Resize(Dir4),
    /// Show or leave the session overview (`o`, gui-design D97).
    Overview,
    /// Open or close the workspace explorer (`e`, gui-design D99).
    Explorer,
    /// Start the focused block's ended command again (`r`, gui-design D101).
    Rerun,
    /// Type a Ctrl-] into the focused block.
    Type,
    /// Leave the mode without a command (Esc).
    Cancel,
    /// A modifier alone: the mode waits for the key it modifies.
    Wait,
    /// Any other key: dropped, with a bell.
    Unknown,
}

/// Whether `key` with `mods` is the prefix, Ctrl-].
pub(crate) fn is_prefix(key: &Key, physical: PhysicalKey, mods: ModifiersState) -> bool {
    let bracket = matches!(key, Key::Character(c) if c == "]")
        || physical == PhysicalKey::Code(KeyCode::BracketRight);
    mods.control_key() && !mods.alt_key() && bracket
}

/// The command a client action of the user's keymap names (mux C43), or
/// `None` for one that is not a prefix command (`find`).
pub(crate) fn client_command(name: &str) -> Option<Command> {
    Some(match name {
        "detach" => Command::Detach,
        "focus-left" => Command::Focus(-1, 0),
        "focus-right" => Command::Focus(1, 0),
        "focus-up" => Command::Focus(0, -1),
        "focus-down" => Command::Focus(0, 1),
        "zoom" => Command::Zoom,
        "split-right" => Command::Split(Dir::Vertical),
        "split-down" => Command::Split(Dir::Horizontal),
        "close" => Command::Close,
        "cycle" => Command::Next,
        "float" => Command::Float,
        "send-prefix" => Command::Type,
        _ => return None,
    })
}

/// What `key` asks for after `m`: `h j k l` or an arrow moves the focused
/// float a step; Esc leaves; anything else is dropped.
pub(crate) fn move_command(key: &Key) -> Command {
    match key {
        Key::Named(NamedKey::Escape) => Command::Cancel,
        Key::Named(NamedKey::ArrowLeft) => Command::Move(Dir4::Left),
        Key::Named(NamedKey::ArrowRight) => Command::Move(Dir4::Right),
        Key::Named(NamedKey::ArrowUp) => Command::Move(Dir4::Up),
        Key::Named(NamedKey::ArrowDown) => Command::Move(Dir4::Down),
        Key::Named(NamedKey::Shift | NamedKey::Control | NamedKey::Alt) => Command::Wait,
        Key::Character(c) => match c.as_str() {
            "h" => Command::Move(Dir4::Left),
            "j" => Command::Move(Dir4::Down),
            "k" => Command::Move(Dir4::Up),
            "l" => Command::Move(Dir4::Right),
            _ => Command::Unknown,
        },
        _ => Command::Unknown,
    }
}

/// What `key`, pressed while the prefix is armed, asks for.
pub(crate) fn command(key: &Key, physical: PhysicalKey, mods: ModifiersState) -> Command {
    if is_prefix(key, physical, mods) {
        return Command::Type;
    }
    match key {
        Key::Named(named) => named_command(*named),
        Key::Character(c) => char_command(c),
        _ => Command::Unknown,
    }
}

fn named_command(key: NamedKey) -> Command {
    match key {
        NamedKey::Escape => Command::Cancel,
        NamedKey::ArrowLeft => Command::Focus(-1, 0),
        NamedKey::ArrowRight => Command::Focus(1, 0),
        NamedKey::ArrowUp => Command::Focus(0, -1),
        NamedKey::ArrowDown => Command::Focus(0, 1),
        NamedKey::Shift
        | NamedKey::Control
        | NamedKey::Alt
        | NamedKey::Super
        | NamedKey::AltGraph
        | NamedKey::Meta => Command::Wait,
        _ => Command::Unknown,
    }
}

fn char_command(c: &str) -> Command {
    match c {
        "|" => Command::Split(Dir::Vertical),
        "-" => Command::Split(Dir::Horizontal),
        "z" => Command::Zoom,
        "x" => Command::Close,
        "d" => Command::Detach,
        "f" => Command::Float,
        "u" => Command::Stack { top: true },
        "U" => Command::Stack { top: false },
        "o" => Command::Overview,
        "e" => Command::Explorer,
        "r" => Command::Rerun,
        "n" => Command::Next,
        "m" => Command::MoveMode,
        "H" => Command::Resize(Dir4::Left),
        "J" => Command::Resize(Dir4::Down),
        "K" => Command::Resize(Dir4::Up),
        "L" => Command::Resize(Dir4::Right),
        "h" => Command::Focus(-1, 0),
        "l" => Command::Focus(1, 0),
        "k" => Command::Focus(0, -1),
        "j" => Command::Focus(0, 1),
        _ => match c.parse::<usize>() {
            Ok(n @ 1..=9) => Command::Jump(n),
            _ => Command::Unknown,
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const NONE: ModifiersState = ModifiersState::empty();
    const OTHER: PhysicalKey = PhysicalKey::Code(KeyCode::KeyA);

    fn ch(c: &str) -> Command {
        command(&Key::Character(c.into()), OTHER, NONE)
    }

    #[test]
    fn ctrl_bracket_arms_the_prefix() {
        let key = Key::Character("]".into());
        assert!(is_prefix(&key, OTHER, ModifiersState::CONTROL));
        assert!(!is_prefix(&key, OTHER, NONE), "a plain ] is typed");
        let layout = Key::Character("+".into());
        let bracket = PhysicalKey::Code(KeyCode::BracketRight);
        assert!(
            is_prefix(&layout, bracket, ModifiersState::CONTROL),
            "the key where ] is on a US layout"
        );
    }

    #[test]
    fn client_actions_name_prefix_commands() {
        assert_eq!(
            client_command("split-right"),
            Some(Command::Split(Dir::Vertical))
        );
        assert_eq!(client_command("focus-up"), Some(Command::Focus(0, -1)));
        assert_eq!(client_command("send-prefix"), Some(Command::Type));
        assert_eq!(client_command("find"), None);
        assert_eq!(client_command("nonsense"), None);
    }

    #[test]
    fn the_next_key_is_the_tui_command() {
        assert_eq!(ch("|"), Command::Split(Dir::Vertical));
        assert_eq!(ch("-"), Command::Split(Dir::Horizontal));
        assert_eq!(ch("z"), Command::Zoom);
        assert_eq!(ch("x"), Command::Close);
        assert_eq!(ch("d"), Command::Detach);
        assert_eq!(ch("o"), Command::Overview);
        assert_eq!(ch("e"), Command::Explorer);
        assert_eq!(ch("r"), Command::Rerun);
        assert_eq!(ch("h"), Command::Focus(-1, 0));
        assert_eq!(ch("j"), Command::Focus(0, 1));
        let arrow = Key::Named(NamedKey::ArrowUp);
        assert_eq!(command(&arrow, OTHER, NONE), Command::Focus(0, -1));
    }

    #[test]
    fn the_float_keys_are_the_tuis() {
        assert_eq!(ch("f"), Command::Float);
        assert_eq!(ch("u"), Command::Stack { top: true });
        assert_eq!(ch("U"), Command::Stack { top: false });
        assert_eq!(ch("n"), Command::Next);
        assert_eq!(ch("m"), Command::MoveMode);
        assert_eq!(ch("H"), Command::Resize(Dir4::Left));
        assert_eq!(ch("L"), Command::Resize(Dir4::Right));
        assert_eq!(ch("K"), Command::Resize(Dir4::Up));
        assert_eq!(ch("J"), Command::Resize(Dir4::Down));
    }

    #[test]
    fn after_m_the_vi_keys_and_arrows_move() {
        let key = |c: &str| move_command(&Key::Character(c.into()));
        assert_eq!(key("h"), Command::Move(Dir4::Left));
        assert_eq!(key("l"), Command::Move(Dir4::Right));
        assert_eq!(key("k"), Command::Move(Dir4::Up));
        assert_eq!(key("j"), Command::Move(Dir4::Down));
        assert_eq!(key("H"), Command::Unknown, "resize is not move");
        let esc = Key::Named(NamedKey::Escape);
        assert_eq!(move_command(&esc), Command::Cancel);
        let right = Key::Named(NamedKey::ArrowRight);
        assert_eq!(move_command(&right), Command::Move(Dir4::Right));
    }

    #[test]
    fn digits_one_to_nine_jump() {
        assert_eq!(ch("1"), Command::Jump(1));
        assert_eq!(ch("9"), Command::Jump(9));
        assert_eq!(ch("0"), Command::Unknown);
    }

    #[test]
    fn the_prefix_twice_types_it() {
        let key = Key::Character("]".into());
        assert_eq!(command(&key, OTHER, ModifiersState::CONTROL), Command::Type);
    }

    #[test]
    fn esc_cancels_a_modifier_waits_and_the_rest_are_unknown() {
        let esc = Key::Named(NamedKey::Escape);
        assert_eq!(command(&esc, OTHER, NONE), Command::Cancel);
        let shift = Key::Named(NamedKey::Shift);
        assert_eq!(command(&shift, OTHER, NONE), Command::Wait);
        assert_eq!(ch("q"), Command::Unknown);
        assert_eq!(ch("Z"), Command::Unknown, "the TUI's keys are lower case");
        let enter = Key::Named(NamedKey::Enter);
        assert_eq!(command(&enter, OTHER, NONE), Command::Unknown);
    }
}
