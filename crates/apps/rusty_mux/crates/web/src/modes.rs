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
