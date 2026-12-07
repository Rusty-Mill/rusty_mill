use rusty_mux_proto::{Message, checkpoint::Receiver, decode};
use rusty_term_core::{AnsiParser, Grid};

/// `u32` words per cell in [`View::cells`]: scalar, foreground, background,
/// flags. Colours are `0xRRGGBB`; flags are `rusty_term_core::cell` bits.
pub const CELL_WORDS: usize = 4;

/// The cursor as the block's program left it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Cursor {
    pub col: usize,
    pub row: usize,
    pub visible: bool,
}

/// One block's screen, built from its frames.
#[derive(Default)]
pub struct View {
    pending: Vec<u8>,
    transfer: Receiver,
    screen: Option<(Grid, AnsiParser)>,
    cells: Vec<u32>,
    failed: Option<String>,
    last_error: String,
}

impl View {
    /// Feed connection bytes. A frame may arrive in any number of pieces.
    /// An error is sticky: the page reconnects and starts a new `View`.
    pub fn push(&mut self, bytes: &[u8]) -> Result<(), String> {
        if let Some(e) = &self.failed {
            return Err(e.clone());
        }
        self.pending.extend_from_slice(bytes);
        let result = self.drain();
        if let Err(e) = &result {
            self.failed = Some(e.clone());
            self.pending = Vec::new();
        }
        result
    }

    fn drain(&mut self) -> Result<(), String> {
        let mut used = 0;
        let result = loop {
            match decode(&self.pending[used..]) {
                Ok(Some((message, n))) => {
                    used += n;
                    if let Err(e) = self.apply(message) {
                        break Err(e);
                    }
                }
                Ok(None) => break Ok(()),
                Err(e) => break Err(e.to_string()),
            }
        };
        self.pending.drain(..used);
        result
    }

    fn apply(&mut self, message: Message) -> Result<(), String> {
        match message {
            Message::Checkpoint {
                offset,
                total,
                data,
                ..
            } => self.transfer.push(offset, total, &data),
            Message::Ready { .. } => {
                self.screen = Some(std::mem::take(&mut self.transfer).finish()?);
                Ok(())
            }
            Message::Output { data, .. } => {
                if let Some((grid, parser)) = &mut self.screen {
                    parser.advance(grid, &data);
                }
                Ok(())
            }
            _ => Ok(()),
        }
    }

    /// Keep the text of the error the C ABI reports.
    pub(crate) fn set_last_error(&mut self, e: String) {
        self.last_error = e;
    }

    pub(crate) fn last_error(&self) -> &str {
        &self.last_error
    }

    /// True once `Ready` has delivered a screen.
    pub fn ready(&self) -> bool {
        self.screen.is_some()
    }

    /// Columns and rows of the screen, `(0, 0)` before [`ready`](Self::ready).
    pub fn size(&self) -> (usize, usize) {
        self.screen
            .as_ref()
            .map_or((0, 0), |(g, _)| (g.cols, g.rows))
    }

    /// The cursor, if there is a screen.
    pub fn cursor(&self) -> Option<Cursor> {
        let (g, _) = self.screen.as_ref()?;
        Some(Cursor {
            col: g.cursor.0,
            row: g.cursor.1,
            visible: g.cursor_visible,
        })
    }

    /// The screen as `cols * rows * CELL_WORDS` words, row by row. Empty
    /// before [`ready`](Self::ready). The slice is valid until the next call.
    pub fn cells(&mut self) -> &[u32] {
        self.cells.clear();
        let Some((grid, _)) = &self.screen else {
            return &self.cells;
        };
        for y in 0..grid.rows {
            for c in grid.row_cells(y) {
                self.cells.extend([u32::from(c.ch), c.fg, c.bg, c.flags]);
            }
        }
        &self.cells
    }
}
