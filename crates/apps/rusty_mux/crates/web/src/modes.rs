//! What the block's program asked of its terminal, as far as the page needs
//! it: key encoding, paste and mouse reporting follow these (C15 follow-ups).
use rusty_term_core::Grid;

const PASTE_START: &[u8] = b"\x1b[200~";
const PASTE_END: &[u8] = b"\x1b[201~";

/// Mouse reporting level the program set (DEC `?1000`, `?1002`, `?1003`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Tracking {
    #[default]
    Off,
    /// Presses, releases and wheel.
    Click,
    /// Also motion while a button is held.
    Drag,
    /// Also motion with no button.
    Any,
}

/// The program's terminal modes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Modes {
    /// DECCKM: cursor keys send `ESC O x`, not `ESC [ x`.
    pub app_cursor: bool,
    /// `?2004`: paste is wrapped in markers.
    pub bracketed_paste: bool,
    pub tracking: Tracking,
    /// `?1006`: mouse reports use the SGR form.
    pub sgr: bool,
    /// The alternate screen is up: it has no scrollback.
    pub alt_screen: bool,
}

impl Modes {
    pub(crate) fn of(grid: &Grid) -> Self {
        let m = grid.mouse_modes;
        Self {
            app_cursor: grid.app_cursor_keys,
            bracketed_paste: grid.bracketed_paste,
            tracking: match m.base {
                1000 => Tracking::Click,
                1002 => Tracking::Drag,
                1003 => Tracking::Any,
                _ => Tracking::Off,
            },
            sgr: m.extended & 2 != 0,
            alt_screen: grid.in_alt_screen(),
        }
    }

    /// The modes packed for the C ABI: bit 0 app cursor, 1 bracketed paste,
    /// 2-3 tracking (0 off, 1 click, 2 drag, 3 any), 4 SGR, 5 alt screen.
    pub fn bits(self) -> u32 {
        u32::from(self.app_cursor)
            | u32::from(self.bracketed_paste) << 1
            | (self.tracking as u32) << 2
            | u32::from(self.sgr) << 4
            | u32::from(self.alt_screen) << 5
    }
}

/// `text` as the program wants a paste: wrapped in markers when it asked,
/// and then never carrying the end marker itself, which would let pasted
/// text type its own commands.
pub(crate) fn paste_bytes(text: &[u8], modes: Modes) -> Vec<u8> {
    if !modes.bracketed_paste {
        return text.to_vec();
    }
    let mut body = text.to_vec();
    while let Some(at) = body.windows(PASTE_END.len()).position(|w| w == PASTE_END) {
        body.drain(at..at + PASTE_END.len());
    }
    [PASTE_START, &body, PASTE_END].concat()
}

/// A mouse button, or none (motion alone), or one wheel step.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Button {
    Left = 0,
    Middle = 1,
    Right = 2,
    Hover = 3,
    WheelUp = 4,
    WheelDown = 5,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    Press = 0,
    Release = 1,
    Move = 2,
}

/// Modifier keys held: bit 0 shift, 1 alt, 2 ctrl.
pub type Mods = u8;

/// The report for a mouse event at cell (`col`, `row`), 0-based, or `None`
/// when the program asked for none: tracking is off, the event is outside
/// its level (motion needs `?1002` with a button or `?1003`), it is a wheel
/// release, or the cell cannot be written in the legacy form (past column or
/// row 222; the program must ask for SGR, `?1006`, for more). Only the cell
/// forms are made: `?1005`, `?1015` and `?1016` programs get the legacy or
/// SGR form by `?1006`.
pub fn mouse_report(
    modes: Modes,
    action: Action,
    button: Button,
    mods: Mods,
    col: u16,
    row: u16,
) -> Option<Vec<u8>> {
    let wheel = matches!(button, Button::WheelUp | Button::WheelDown);
    let allowed = match (modes.tracking, action) {
        (Tracking::Off, _) => false,
        (_, Action::Release) if wheel => false,
        (_, Action::Move) if wheel => false,
        (Tracking::Click, Action::Move) => false,
        (Tracking::Drag, Action::Move) => button != Button::Hover,
        _ => true,
    };
    if !allowed {
        return None;
    }
    let mut cb: u32 = match button {
        Button::WheelUp => 64,
        Button::WheelDown => 65,
        b => b as u32,
    };
    cb |= u32::from(mods & 1) << 2 | u32::from(mods >> 1 & 1) << 3 | u32::from(mods >> 2 & 1) << 4;
    if action == Action::Move {
        cb |= 32;
    }
    let (x, y) = (u32::from(col) + 1, u32::from(row) + 1);
    if modes.sgr {
        let end = if action == Action::Release { 'm' } else { 'M' };
        return Some(format!("\x1b[<{cb};{x};{y}{end}").into_bytes());
    }
    // Legacy: a release does not say which button, and each value is one byte.
    if action == Action::Release {
        cb = cb & !3 | 3;
    }
    let byte = |v: u32| u8::try_from(v + 32).ok();
    Some(vec![0x1b, b'[', b'M', byte(cb)?, byte(x)?, byte(y)?])
}
