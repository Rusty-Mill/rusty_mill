//! The keyboard: bytes go to the focused block, except after the prefix,
//! Ctrl-], whose next key is a command.
//!
//! | After Ctrl-] | Does |
//! |---|---|
//! | `d` | detach |
//! | arrow, or `h` `j` `k` `l` | focus the block that way |
//! | `z` | zoom the focused block, or unzoom |
//! | `\|` or `-` | split the focused block right or down |
//! | `x` | close the focused block |
//! | `H` `J` `K` `L` | make the focused block narrower, taller, shorter or wider |
//! | `{` or `}` | swap the focused block with the previous or next block |
//! | `D` | detach the focused block from the layout; it keeps running |
//! | `/` | find in the focused block's scrollback (Enter or Ctrl-N next, Ctrl-P previous, Esc leaves) |
//! | `e` | open the focused block's workspace tree, read-only (j/k or arrows move, Enter or l opens, h up, y copies the path, q or Esc leaves); needs the lease and a server with `workspace explorer` |
//! | `r` | re-run the focused block's command once its program has ended (D338); needs the lease and a server with `terminal.rerun` |
//! | `[` or `]` | scroll the focused block to the previous or next prompt (OSC 133) |
//! | Ctrl-] | type a Ctrl-] |
//!
//! Any other key is dropped.

use std::time::{Duration, Instant};

use rusty_mux_client::keymap::{self, Keymap, Matcher, Step, Target};

/// Ctrl-].
pub const PREFIX: u8 = 0x1d;

/// A direction on the screen.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Dir {
    Left,
    Right,
    Up,
    Down,
}

/// What a key asks for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Action {
    /// Bytes for the focused block.
    Input(Vec<u8>),
    Detach,
    Focus(Dir),
    ToggleZoom,
    /// Split the focused block; `true` side by side, `false` stacked.
    Split {
        beside: bool,
    },
    Close,
    /// Resize the focused block within its split along the direction's
    /// axis: `Right` wider, `Left` narrower, `Down` taller, `Up` shorter.
    Resize(Dir),
    /// Swap the focused block with the next block in layout order
    /// (`true`) or the previous one.
    Swap {
        next: bool,
    },
    /// Take the focused block out of the layout, still running.
    DetachBlock,
    /// Scroll the focused block's history to the next (`true`) or previous
    /// prompt its shell marked (OSC 133). The next key typed returns to the
    /// live screen.
    Prompt {
        next: bool,
    },
    /// Open find in the focused block's scrollback.
    Find,
    /// Open the workspace tree of the focused block (card #1573).
    Explorer,
    /// Open the pairing overlay: make a QR code that admits a device (C57).
    Pair,
    /// Start the focused block's ended command again (D338, card #1569).
    Rerun,
    /// Focus the next block shown, floats last, wrapping: the way to a
    /// float that overlaps the tile under it, which no direction reaches.
    Cycle,
    /// Float the focused block over the window (C42).
    Float,
    /// Raise (`true`) or lower the focused float.
    Stack {
        top: bool,
    },
    /// Move the focused float one step toward the direction.
    Move(Dir),
    /// A key after the prefix that means nothing.
    Unknown,
}

impl Action {
    /// Whether this moves the focus to another block.
    pub fn moves_focus(&self) -> bool {
        matches!(self, Action::Focus(_) | Action::Cycle)
    }

    /// Whether this acts on the focused block, which must then be shown.
    pub fn on_focused_block(&self) -> bool {
        !matches!(
            self,
            Action::Detach | Action::Focus(_) | Action::Cycle | Action::Unknown
        )
    }
}

/// Where the parser is in a prefix command, which may span reads.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
enum State {
    #[default]
    Typing,
    Prefix,
    /// ESC after the prefix: an arrow key may follow.
    Escape,
    /// `ESC [`, or `ESC O` with application cursor keys, after the prefix.
    Arrow,
    /// `m` after the prefix: a direction key follows.
    Move,
}

/// Turns keyboard bytes into actions.
#[derive(Debug, Default)]
pub struct Keys {
    state: State,
    /// The user's bindings (C43), tried before typing reaches the block;
    /// empty without a config.
    map: Keymap,
    matcher: Matcher,
    /// The start of a key whose end is in the next read.
    tail: Vec<u8>,
    /// When `tail` was last held; see [`Keys::stale`].
    held: Option<Instant>,
}

/// How long input must stay quiet before a held ESC is Esc. A key's bytes
/// come together; a read is not a key boundary.
const SETTLE: Duration = Duration::from_millis(50);

impl Keys {
    /// Keys that also run the bindings of `map`.
    pub fn with_keymap(map: Keymap) -> Keys {
        Keys {
            map,
            ..Keys::default()
        }
    }

    /// The table and keys of a binding under way, with the keys that may
    /// come next, for a hint; `None` when idle.
    pub fn hint(&self) -> Option<Hint> {
        if !self.matcher.is_active() {
            return None;
        }
        let pending = self.matcher.pending();
        let next = self
            .map
            .next(self.matcher.table(), &pending)
            .into_iter()
            .map(|(key, end)| (key.name().to_owned(), end.map(label)))
            .collect();
        Some(Hint {
            table: self.matcher.table().to_owned(),
            pending: pending.iter().map(|k| k.name().to_owned()).collect(),
            next,
        })
    }

    /// The actions in `bytes`, in order; typed runs are merged into one
    /// [`Action::Input`].
    pub fn feed(&mut self, bytes: &[u8]) -> Vec<Action> {
        self.run(bytes, false)
    }

    /// Whether a key's start has waited for its end long enough that
    /// [`Keys::settle`] should decide it.
    pub fn stale(&self, now: Instant) -> bool {
        self.held.is_some_and(|at| now.duration_since(at) >= SETTLE)
    }

    /// Decides the key held for more bytes: a lone ESC is Esc, an
    /// unfinished sequence is typed as it came.
    pub fn settle(&mut self) -> Vec<Action> {
        self.run(&[], true)
    }

    /// Ends the input: settles what is held and types a sequence waiting in
    /// the root table as it came, so no byte is lost at end of input.
    pub fn finish(&mut self) -> Vec<Action> {
        let mut actions = self.settle();
        let held = self.matcher.flush();
        if !held.is_empty() {
            actions.push(Action::Input(held));
        }
        actions
    }

    fn run(&mut self, bytes: &[u8], settled: bool) -> Vec<Action> {
        let mut out = Out::default();
        if self.map.is_empty() {
            for &b in bytes {
                out.push(self.byte(b));
            }
            return out.done();
        }
        let mut data = std::mem::take(&mut self.tail);
        if !bytes.is_empty() || settled {
            self.held = None;
        }
        data.extend_from_slice(bytes);
        let mut at = 0;
        while at < data.len() {
            let prefix = data[at] == PREFIX && !self.matcher.is_active();
            if self.state != State::Typing || prefix {
                out.push(self.byte(data[at]));
                at += 1;
                continue;
            }
            let Some((key, len)) = keymap::first(&data[at..], settled) else {
                self.tail = data[at..].to_vec();
                self.held = Some(self.held.unwrap_or_else(Instant::now));
                break;
            };
            let raw = &data[at..at + len];
            at += len;
            match self.matcher.feed(&self.map, key, raw) {
                Step::Pending => {}
                Step::Miss(typed) if typed.is_empty() => {}
                Step::Miss(typed) => out.push(Some(Action::Input(typed))),
                Step::Hit(target) => out.push(self.target(target)),
            }
        }
        out.done()
    }

    /// What a binding that ended asks for; entering and leaving a table
    /// asks for nothing. A server action is not run by this client yet.
    fn target(&mut self, target: Target) -> Option<Action> {
        match target {
            Target::Client(name) => Some(client_action(&name)),
            Target::Run { .. } => Some(Action::Unknown),
            Target::Enter(_) | Target::Leave => None,
        }
    }

    /// One byte of the built-in prefix machine; typing is returned a byte
    /// at a time.
    fn byte(&mut self, b: u8) -> Option<Action> {
        match self.state {
            State::Typing if b == PREFIX => self.go(State::Prefix, None),
            State::Typing => Some(Action::Input(vec![b])),
            State::Prefix => self.command(b),
            State::Escape if b == b'[' || b == b'O' => self.go(State::Arrow, None),
            State::Escape => self.go(State::Typing, Some(Action::Unknown)),
            State::Arrow => self.go(State::Typing, Some(arrow(b))),
            State::Move => self.go(State::Typing, Some(step(b))),
        }
    }

    fn go(&mut self, state: State, action: Option<Action>) -> Option<Action> {
        self.state = state;
        action
    }

    /// The key after the prefix.
    fn command(&mut self, b: u8) -> Option<Action> {
        let action = match b {
            0x1b => return self.go(State::Escape, None),
            PREFIX => Action::Input(vec![PREFIX]),
            b'd' => Action::Detach,
            b'h' => Action::Focus(Dir::Left),
            b'j' => Action::Focus(Dir::Down),
            b'k' => Action::Focus(Dir::Up),
            b'l' => Action::Focus(Dir::Right),
            b'z' => Action::ToggleZoom,
            b'|' => Action::Split { beside: true },
            b'-' => Action::Split { beside: false },
            b'x' => Action::Close,
            b'H' => Action::Resize(Dir::Left),
            b'J' => Action::Resize(Dir::Down),
            b'K' => Action::Resize(Dir::Up),
            b'L' => Action::Resize(Dir::Right),
            b'{' => Action::Swap { next: false },
            b'}' => Action::Swap { next: true },
            b'D' => Action::DetachBlock,
            b'/' => Action::Find,
            b'e' => Action::Explorer,
            b'P' => Action::Pair,
            b'r' => Action::Rerun,
            b'n' => Action::Cycle,
            b'f' => Action::Float,
            b'u' => Action::Stack { top: true },
            b'U' => Action::Stack { top: false },
            b'm' => return self.go(State::Move, None),
            b'[' => Action::Prompt { next: false },
            b']' => Action::Prompt { next: true },
            _ => Action::Unknown,
        };
        self.go(State::Typing, Some(action))
    }
}

/// Collects actions, merging typed runs into one [`Action::Input`].
#[derive(Default)]
struct Out {
    typed: Vec<u8>,
    actions: Vec<Action>,
}

impl Out {
    fn push(&mut self, action: Option<Action>) {
        match action {
            None => {}
            Some(Action::Input(more)) => self.typed.extend(more),
            Some(other) => {
                self.flush();
                self.actions.push(other);
            }
        }
    }

    fn flush(&mut self) {
        if !self.typed.is_empty() {
            self.actions
                .push(Action::Input(std::mem::take(&mut self.typed)));
        }
    }

    fn done(mut self) -> Vec<Action> {
        self.flush();
        self.actions
    }
}

/// A hint for the binding under way (C43).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Hint {
    /// The key table, `root` unless a mode is entered.
    pub table: String,
    /// The keys typed so far of the sequence.
    pub pending: Vec<String>,
    /// Each key that may come next and, if it ends a sequence, what it does.
    pub next: Vec<(String, Option<String>)>,
}

/// What a binding's target is called in a hint.
fn label(target: &Target) -> String {
    match target {
        Target::Client(name) => name.clone(),
        Target::Enter(table) => format!("mode {table}"),
        Target::Leave => "leave mode".to_owned(),
        Target::Run { action, .. } => action.clone(),
    }
}

/// The client action a `client:NAME` binding names; script checks the
/// names, so an unknown one means nothing here.
fn client_action(name: &str) -> Action {
    match name {
        "detach" => Action::Detach,
        "focus-left" => Action::Focus(Dir::Left),
        "focus-down" => Action::Focus(Dir::Down),
        "focus-up" => Action::Focus(Dir::Up),
        "focus-right" => Action::Focus(Dir::Right),
        "zoom" => Action::ToggleZoom,
        "split-right" => Action::Split { beside: true },
        "split-down" => Action::Split { beside: false },
        "close" => Action::Close,
        "find" => Action::Find,
        "cycle" => Action::Cycle,
        "float" => Action::Float,
        "send-prefix" => Action::Input(vec![PREFIX]),
        _ => Action::Unknown,
    }
}

/// The direction key after `m`: vi keys; anything else means nothing.
fn step(b: u8) -> Action {
    match b {
        b'h' => Action::Move(Dir::Left),
        b'j' => Action::Move(Dir::Down),
        b'k' => Action::Move(Dir::Up),
        b'l' => Action::Move(Dir::Right),
        _ => Action::Unknown,
    }
}

fn arrow(b: u8) -> Action {
    match b {
        b'A' => Action::Focus(Dir::Up),
        b'B' => Action::Focus(Dir::Down),
        b'C' => Action::Focus(Dir::Right),
        b'D' => Action::Focus(Dir::Left),
        _ => Action::Unknown,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn typing_passes_through_in_one_run() {
        let mut keys = Keys::default();
        assert_eq!(keys.feed(b"ls\r"), vec![Action::Input(b"ls\r".to_vec())]);
        assert_eq!(keys.feed(b""), vec![]);
    }

    #[test]
    fn prefix_commands_split_the_typed_runs() {
        let mut keys = Keys::default();
        assert_eq!(
            keys.feed(b"a\x1dzb\x1dd"),
            vec![
                Action::Input(b"a".to_vec()),
                Action::ToggleZoom,
                Action::Input(b"b".to_vec()),
                Action::Detach,
            ]
        );
    }

    #[test]
    fn float_keys() {
        let mut keys = Keys::default();
        assert_eq!(
            keys.feed(b"\x1dn\x1df\x1du\x1dU\x1dml\x1dmx"),
            vec![
                Action::Cycle,
                Action::Float,
                Action::Stack { top: true },
                Action::Stack { top: false },
                Action::Move(Dir::Right),
                Action::Unknown,
            ]
        );
    }

    #[test]
    fn a_doubled_prefix_types_one() {
        let mut keys = Keys::default();
        assert_eq!(
            keys.feed(b"a\x1d\x1db"),
            vec![Action::Input(b"a\x1db".to_vec())]
        );
    }

    #[test]
    fn a_command_may_span_reads() {
        let mut keys = Keys::default();
        assert_eq!(keys.feed(b"\x1d"), vec![]);
        assert_eq!(keys.feed(b"\x1b"), vec![]);
        assert_eq!(keys.feed(b"["), vec![]);
        assert_eq!(keys.feed(b"C"), vec![Action::Focus(Dir::Right)]);
        assert_eq!(keys.feed(b"\x1d\x1bO"), vec![]);
        assert_eq!(keys.feed(b"D"), vec![Action::Focus(Dir::Left)]);
        assert_eq!(keys.feed(b"\x1d-"), vec![Action::Split { beside: false }]);
    }

    #[test]
    fn every_command_key_maps() {
        let cases = [
            (&b"\x1dh"[..], Action::Focus(Dir::Left)),
            (b"\x1dj", Action::Focus(Dir::Down)),
            (b"\x1dk", Action::Focus(Dir::Up)),
            (b"\x1dl", Action::Focus(Dir::Right)),
            (b"\x1d\x1b[A", Action::Focus(Dir::Up)),
            (b"\x1d\x1b[B", Action::Focus(Dir::Down)),
            (b"\x1d\x1b[D", Action::Focus(Dir::Left)),
            // Application cursor keys (DECCKM), mirrored from the block.
            (b"\x1d\x1bOA", Action::Focus(Dir::Up)),
            (b"\x1d\x1bOB", Action::Focus(Dir::Down)),
            (b"\x1d\x1bOC", Action::Focus(Dir::Right)),
            (b"\x1d\x1bOD", Action::Focus(Dir::Left)),
            (b"\x1d|", Action::Split { beside: true }),
            (b"\x1dx", Action::Close),
            (b"\x1dH", Action::Resize(Dir::Left)),
            (b"\x1dJ", Action::Resize(Dir::Down)),
            (b"\x1dK", Action::Resize(Dir::Up)),
            (b"\x1dL", Action::Resize(Dir::Right)),
            (b"\x1d{", Action::Swap { next: false }),
            (b"\x1d}", Action::Swap { next: true }),
            (b"\x1dD", Action::DetachBlock),
            (b"\x1d/", Action::Find),
            (b"\x1de", Action::Explorer),
            (b"\x1dP", Action::Pair),
            (b"\x1dr", Action::Rerun),
            (b"\x1d[", Action::Prompt { next: false }),
            (b"\x1d]", Action::Prompt { next: true }),
            (b"\x1dq", Action::Unknown),
            (b"\x1d\x1bq", Action::Unknown),
            (b"\x1d\x1b[Z", Action::Unknown),
        ];
        for (bytes, action) in cases {
            assert_eq!(Keys::default().feed(bytes), vec![action], "{bytes:?}");
        }
    }

    fn custom() -> Keys {
        let map = Keymap::from_json(
            r#"{"binds": [
              {"keys": "ctrl+b>d", "action": "client:detach"},
              {"keys": "ctrl+r", "action": "table:resize"},
              {"keys": "h", "table": "resize", "keep": true, "action": "client:focus-left"},
              {"keys": "up", "table": "resize", "keep": true, "action": "client:focus-up"},
              {"keys": "esc", "table": "resize", "action": "table:"},
              {"keys": "ctrl+g", "action": "list"}
            ]}"#,
        )
        .expect("valid");
        Keys::with_keymap(map)
    }

    #[test]
    fn bound_sequences_run_and_the_rest_is_typed() {
        let mut keys = custom();
        assert_eq!(
            keys.feed(b"ab\x02d c"),
            vec![
                Action::Input(b"ab".to_vec()),
                Action::Detach,
                Action::Input(b" c".to_vec()),
            ]
        );
        assert_eq!(keys.feed(b"\x02x"), vec![Action::Input(b"\x02x".to_vec())]);
    }

    #[test]
    fn a_mode_takes_keys_until_it_is_left() {
        let mut keys = custom();
        assert_eq!(keys.feed(b"\x12"), vec![]);
        assert_eq!(keys.hint().map(|h| h.table), Some("resize".to_owned()));
        assert_eq!(
            keys.feed(b"hhq"),
            vec![Action::Focus(Dir::Left), Action::Focus(Dir::Left)]
        );
        assert_eq!(keys.hint(), None);
        assert_eq!(keys.feed(b"z"), vec![Action::Input(b"z".to_vec())]);
    }

    #[test]
    fn a_key_may_span_reads_and_the_builtin_prefix_still_works() {
        let mut keys = custom();
        assert_eq!(keys.feed(b"\x02"), vec![]);
        assert_eq!(keys.feed(b"d"), vec![Action::Detach]);
        assert_eq!(
            keys.feed(b"a\x1dzb"),
            vec![
                Action::Input(b"a".to_vec()),
                Action::ToggleZoom,
                Action::Input(b"b".to_vec()),
            ]
        );
        // A function key is not a binding of ours; it is typed whole.
        assert_eq!(keys.feed(b"\x1b[1"), vec![]);
        assert_eq!(keys.feed(b"5~"), vec![Action::Input(b"\x1b[15~".to_vec())]);
    }

    #[test]
    fn hints_name_the_next_keys() {
        let mut keys = custom();
        keys.feed(b"\x02");
        let hint = keys.hint().expect("under way");
        assert_eq!(hint.pending, ["ctrl+b"]);
        assert_eq!(hint.next, [("d".to_owned(), Some("detach".to_owned()))]);
    }

    #[test]
    fn a_server_action_rings_until_clients_run_them() {
        assert_eq!(custom().feed(b"\x07"), vec![Action::Unknown]);
        // An unbound function key is typed whole.
        assert_eq!(
            custom().feed(b"\x1bOP"),
            vec![Action::Input(b"\x1bOP".to_vec())]
        );
    }

    #[test]
    fn a_split_arrow_does_not_leave_a_mode() {
        let mut keys = custom();
        keys.feed(b"\x12");
        // The read ends between ESC and the rest of the arrow.
        assert_eq!(keys.feed(b"\x1b"), vec![]);
        assert_eq!(keys.hint().map(|h| h.table), Some("resize".to_owned()));
        assert_eq!(keys.feed(b"[A"), vec![Action::Focus(Dir::Up)]);
        // The same arrow in one read is the same.
        assert_eq!(keys.feed(b"\x1b[A"), vec![Action::Focus(Dir::Up)]);
        assert_eq!(keys.hint().map(|h| h.table), Some("resize".to_owned()));
    }

    #[test]
    fn a_standalone_esc_leaves_the_mode_once_the_input_settles() {
        let mut keys = custom();
        keys.feed(b"\x12");
        assert_eq!(keys.feed(b"\x1b"), vec![]);
        let at = Instant::now();
        assert!(!keys.stale(at), "not yet");
        assert!(keys.stale(at + SETTLE));
        assert_eq!(keys.settle(), vec![]);
        assert_eq!(keys.hint(), None, "Esc left the mode");
        assert!(!keys.stale(at + SETTLE * 2), "nothing is held");
    }

    #[test]
    fn a_held_esc_that_gets_its_rest_is_one_key() {
        let mut keys = custom();
        keys.feed(b"\x12");
        keys.feed(b"\x1b");
        assert_eq!(keys.feed(b"["), vec![]);
        assert_eq!(keys.feed(b"A"), vec![Action::Focus(Dir::Up)]);
    }

    #[test]
    fn an_unfinished_sequence_is_typed_as_it_came_when_it_settles() {
        let mut keys = custom();
        assert_eq!(keys.feed(b"\x1b["), vec![]);
        assert_eq!(keys.settle(), vec![Action::Input(b"\x1b[".to_vec())]);
        // A lone ESC outside a mode is typed too, once settled.
        assert_eq!(keys.feed(b"\x1b"), vec![]);
        assert_eq!(keys.settle(), vec![Action::Input(b"\x1b".to_vec())]);
    }

    #[test]
    fn a_miss_keeps_the_raw_bytes_of_every_key() {
        let mut keys = custom();
        assert_eq!(keys.feed(b"\x02"), vec![]);
        assert_eq!(
            keys.feed(b"\x1b[A"),
            vec![Action::Input(b"\x02\x1b[A".to_vec())]
        );
    }

    #[test]
    fn the_end_of_input_types_what_is_held() {
        let mut keys = custom();
        // A lone ESC and half a binding, both held for more.
        assert_eq!(keys.feed(b"\x02"), vec![]);
        assert_eq!(keys.finish(), vec![Action::Input(b"\x02".to_vec())]);
        assert_eq!(keys.feed(b"a\x1b["), vec![Action::Input(b"a".to_vec())]);
        assert_eq!(keys.finish(), vec![Action::Input(b"\x1b[".to_vec())]);
        // Nothing held, nothing typed; a mode holds nothing to type.
        assert_eq!(keys.finish(), vec![]);
        keys.feed(b"\x12");
        assert_eq!(keys.finish(), vec![]);
        assert_eq!(keys.hint(), None);
    }
}
