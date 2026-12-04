//! The user's key bindings in an attached window (mux C43; gui-design
//! D109-D111): a [`KeyRouter`] the source supplies, consulted before the
//! window's own prefix, and the name a key event goes by.
//!
//! Pure: no window and no config in here, so the router lives with the
//! source that reads the config (`rusty_mux_gui`), and the window only
//! asks it what a key means.

use winit::keyboard::{Key, ModifiersState, NamedKey};

/// What the router made of one key.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Routed {
    /// The key starts or continues a sequence: held back, more to come.
    Pending,
    /// The key is not the router's: the window handles it as usual, after
    /// the keys held back for the sequence it ends (see [`HeldKeys`]).
    Miss,
    /// The key was taken and does nothing more: a table entered or left,
    /// a sequence cancelled or broken in a mode.
    Taken,
    /// The key ends a binding of a client action, by its config name
    /// (`detach`, `focus-left`, `split-right`, ...).
    Client(String),
    /// The key ends a binding of a server action, which the window cannot
    /// run yet: it rings.
    Unsupported,
}

/// A binding under way, for the ribbon (gui-design D109).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct KeyHint {
    /// The key table; `root` unless a mode is entered.
    pub table: String,
    /// The keys of the sequence typed so far.
    pub pending: Vec<String>,
    /// Each key that may come next and, if it ends a sequence, its label.
    pub next: Vec<(String, Option<String>)>,
}

/// The user's bindings, as a source gives them to a window.
pub trait KeyRouter {
    /// Takes one key, named as [`key_name`] spells it.
    fn feed(&mut self, name: &str) -> Routed;
    /// The binding under way, or `None` when idle.
    fn hint(&self) -> Option<KeyHint>;
    /// Whether a key is held back or a table entered.
    fn active(&self) -> bool {
        self.hint().is_some()
    }
    /// Drops a binding under way: focus lost, a click, an overlay opened.
    fn reset(&mut self);
}

/// The key events held back for a sequence under way, in the order they
/// came: given back to the window to handle as usual if the sequence is
/// not a binding. A held key's release is held with it, so a miss replays
/// the whole run (a child that reports key events needs the pair).
#[derive(Debug)]
pub struct HeldKeys<K, T>(Vec<(K, bool, T)>);

impl<K, T> Default for HeldKeys<K, T> {
    fn default() -> Self {
        HeldKeys(Vec::new())
    }
}

impl<K: PartialEq, T> HeldKeys<K, T> {
    /// Hold the press of `key`.
    pub fn down(&mut self, key: K, event: T) {
        self.0.push((key, false, event));
    }

    /// Hold the release of `key` if its press is held and not yet
    /// released; otherwise the event is given back (`Err`) to handle.
    pub fn up(&mut self, key: K, event: T) -> Result<(), T> {
        let down = self.0.iter().rev().find(|(k, _, _)| *k == key);
        if !matches!(down, Some((_, false, _))) {
            return Err(event);
        }
        self.0.push((key, true, event));
        Ok(())
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// Whether the press of `key` is held (so its repeats are held too).
    pub fn holds(&self, key: &K) -> bool {
        self.0.iter().any(|(k, up, _)| k == key && !*up)
    }

    /// What was held, in order; nothing is left.
    pub fn take(&mut self) -> Vec<T> {
        std::mem::take(&mut self.0)
            .into_iter()
            .map(|(_, _, e)| e)
            .collect()
    }

    pub fn clear(&mut self) {
        self.0.clear();
    }
}

/// Whether `key` is a modifier on its own.
pub fn is_modifier(key: &Key) -> bool {
    matches!(
        key,
        Key::Named(
            NamedKey::Shift
                | NamedKey::Control
                | NamedKey::Alt
                | NamedKey::AltGraph
                | NamedKey::Super
                | NamedKey::Meta
                | NamedKey::CapsLock
                | NamedKey::NumLock
        )
    )
}

/// How a key is spelled to a router: `ctrl+`, `alt+`, then the name or
/// character, as the config writes it (the router makes it canonical).
/// `None` for a key it cannot name: a function key, a bare modifier, a
/// chord with Shift on a named key or with Super.
pub fn key_name(key: &Key, mods: ModifiersState) -> Option<String> {
    if mods.super_key() {
        return None;
    }
    let base = match key {
        Key::Named(NamedKey::Enter) => "enter".to_owned(),
        Key::Named(NamedKey::Tab) if !mods.shift_key() => "tab".to_owned(),
        Key::Named(NamedKey::Escape) => "esc".to_owned(),
        Key::Named(NamedKey::Space) => "space".to_owned(),
        Key::Named(NamedKey::Backspace) => "backspace".to_owned(),
        Key::Named(NamedKey::ArrowUp) if !mods.shift_key() => "up".to_owned(),
        Key::Named(NamedKey::ArrowDown) if !mods.shift_key() => "down".to_owned(),
        Key::Named(NamedKey::ArrowLeft) if !mods.shift_key() => "left".to_owned(),
        Key::Named(NamedKey::ArrowRight) if !mods.shift_key() => "right".to_owned(),
        Key::Character(c) if c == " " => "space".to_owned(),
        // Shift is in the character's case already.
        Key::Character(c) if c.chars().count() == 1 => c.to_string(),
        _ => return None,
    };
    let named = base.chars().count() > 1;
    if named && mods.shift_key() {
        return None;
    }
    Some(format!(
        "{}{}{base}",
        if mods.control_key() { "ctrl+" } else { "" },
        if mods.alt_key() { "alt+" } else { "" },
    ))
}

/// Silence that ends a recording.
pub const RECORD_IDLE: std::time::Duration = std::time::Duration::from_millis(1500);

/// Shortcut recording (gui-design D111): the chords pressed so far.
#[derive(Debug, Default)]
pub struct Recorder {
    chords: Vec<String>,
    last: Option<std::time::Instant>,
}

impl Recorder {
    /// Take one chord (`None`: a key a config cannot name, which is skipped).
    pub fn push(&mut self, chord: Option<String>, now: std::time::Instant) {
        if let Some(chord) = chord {
            self.chords.push(chord);
            self.last = Some(now);
        }
    }

    /// Whether nothing was pressed yet.
    pub fn is_empty(&self) -> bool {
        self.chords.is_empty()
    }

    /// The sequence as the config writes it: `ctrl+b>c`.
    pub fn sequence(&self) -> String {
        self.chords.join(">")
    }

    /// The `binds` line for the sequence, for the user to finish with an action.
    pub fn snippet(&self) -> String {
        format!("keys = \"{}\"", self.sequence())
    }

    /// When the silence ends the recording; `None` before the first chord.
    pub fn deadline(&self) -> Option<std::time::Instant> {
        self.last.map(|t| t + RECORD_IDLE)
    }

    /// The hint the ribbon shows while recording.
    pub fn hint(&self) -> KeyHint {
        KeyHint {
            table: "record".to_owned(),
            pending: self.chords.clone(),
            next: Vec::new(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ch(c: &str) -> Key {
        Key::Character(c.into())
    }

    #[test]
    fn keys_are_spelled_as_the_config_writes_them() {
        let none = ModifiersState::empty();
        let ctrl = ModifiersState::CONTROL;
        let both = ModifiersState::CONTROL | ModifiersState::ALT;
        assert_eq!(key_name(&ch("b"), ctrl).as_deref(), Some("ctrl+b"));
        assert_eq!(key_name(&ch("c"), none).as_deref(), Some("c"));
        assert_eq!(key_name(&ch("x"), both).as_deref(), Some("ctrl+alt+x"));
        assert_eq!(
            key_name(&ch("C"), ModifiersState::SHIFT).as_deref(),
            Some("C")
        );
        assert_eq!(key_name(&ch(" "), none).as_deref(), Some("space"));
        assert_eq!(
            key_name(&Key::Named(NamedKey::ArrowUp), none).as_deref(),
            Some("up")
        );
        assert_eq!(
            key_name(&Key::Named(NamedKey::Escape), none).as_deref(),
            Some("esc")
        );
    }

    #[test]
    fn keys_a_config_cannot_name_have_no_name() {
        let none = ModifiersState::empty();
        assert_eq!(key_name(&Key::Named(NamedKey::F1), none), None);
        assert_eq!(key_name(&Key::Named(NamedKey::Shift), none), None);
        assert_eq!(key_name(&ch("b"), ModifiersState::SUPER), None);
        assert_eq!(
            key_name(&Key::Named(NamedKey::ArrowUp), ModifiersState::SHIFT),
            None
        );
        assert_eq!(key_name(&ch("ab"), none), None);
    }

    #[test]
    fn a_modifier_alone_is_no_key() {
        assert!(is_modifier(&Key::Named(NamedKey::Control)));
        assert!(!is_modifier(&Key::Named(NamedKey::Enter)));
        assert!(!is_modifier(&ch("b")));
    }

    #[test]
    fn held_keys_come_back_in_order_once() {
        let mut held = HeldKeys::default();
        held.down('a', 1);
        held.down('b', 2);
        assert_eq!(held.take(), [1, 2]);
        assert!(held.take().is_empty());
    }

    #[test]
    fn a_held_release_stays_between_its_press_and_the_next_key() {
        let mut held = HeldKeys::default();
        held.down('a', "a down");
        assert!(held.holds(&'a'));
        assert_eq!(held.up('a', "a up"), Ok(()));
        held.down('b', "b down");
        assert_eq!(held.up('b', "b up"), Ok(()));
        assert_eq!(held.take(), ["a down", "a up", "b down", "b up"]);
    }

    #[test]
    fn a_release_without_a_held_press_is_not_held() {
        let mut held = HeldKeys::default();
        assert_eq!(held.up('a', "a up"), Err("a up"));
        held.down('a', "a down");
        assert_eq!(held.up('a', "a up"), Ok(()));
        // The press was released already: a second release is the child's.
        assert_eq!(held.up('a', "again"), Err("again"));
    }

    #[test]
    fn a_taken_shortcut_replays_nothing() {
        let mut held = HeldKeys::default();
        held.down('a', 1);
        assert_eq!(held.up('a', 2), Ok(()));
        held.clear();
        assert!(held.is_empty());
        assert!(held.take().is_empty());
    }

    #[test]
    fn a_recording_joins_chords_and_ends_after_silence() {
        let t0 = std::time::Instant::now();
        let mut r = Recorder::default();
        assert!(r.is_empty());
        assert_eq!(r.deadline(), None);
        r.push(Some("ctrl+b".into()), t0);
        r.push(None, t0 + std::time::Duration::from_secs(5));
        r.push(Some("c".into()), t0);
        assert_eq!(r.sequence(), "ctrl+b>c");
        assert_eq!(r.snippet(), "keys = \"ctrl+b>c\"");
        assert_eq!(r.deadline(), Some(t0 + RECORD_IDLE));
        assert_eq!(r.hint().pending, ["ctrl+b", "c"]);
    }
}
