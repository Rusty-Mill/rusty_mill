use crate::modes::{Action, Button, Modes, Mods, mouse_report, paste_bytes};
use rusty_mux_core::{BlockId, ClientId, Event, Size};
use rusty_mux_proto::{
    Features, Message, Takeover, VERSION,
    checkpoint::{MAX_SCREEN_CELLS, Receiver, validate_size},
    decode, encode,
};
use rusty_term_core::{AnsiParser, Grid};
use rusty_uuid::Uuid;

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

/// Most bytes kept while the lease is being asked for.
const WAITING_MAX: usize = 64 << 10;

/// Whether this connection may type into the block (C77).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Lease {
    #[default]
    None,
    /// `AcquireLease` sent with this request number.
    Asking(u64),
    Held,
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
    block: Option<BlockId>,
    out: Vec<u8>,
    client: Option<[u8; 16]>,
    next_req: u64,
    attach_req: u64,
    refusal: Option<String>,
    lease: Lease,
    waiting: Vec<u8>,
    typing_refusal: Option<String>,
    /// The `AcquireLease` request that won the held lease.
    held_from: u64,
    /// The last `Input` request sent.
    last_input: u64,
    /// The last `Resize` request sent.
    resize_req: u64,
    resize_refusal: Option<String>,
    /// The client to continue, when this view resumes an earlier connection.
    resume: Option<Takeover>,
    /// The secret the last `Welcome` gave, for the next reconnect (D44).
    token: Option<Uuid>,
}

impl View {
    /// Start the attach: queue a `Hello` for the page to send. The `Attach`
    /// for `block` follows once the `Welcome` arrives. The page has already
    /// sent the 32 token bytes (C56, D540).
    pub fn start(&mut self, block: [u8; 16]) -> Result<(), String> {
        self.start_with(block, None)
    }

    /// Like [`start`](Self::start), continuing the client `(client, token)`
    /// that a dropped connection had (see [`takeover`](Self::takeover)): the
    /// server keeps its id, shares and lease inside D44's grace (30 s) and
    /// closes the old connection. If the grace is over it refuses or admits
    /// a new client; [`client`](Self::client) tells which.
    pub fn start_with(
        &mut self,
        block: [u8; 16],
        resume: Option<([u8; 16], [u8; 16])>,
    ) -> Result<(), String> {
        self.block = Some(BlockId::from_uuid(Uuid::from_bytes(block)));
        self.resume = resume.map(|(client, token)| Takeover {
            client: ClientId::from_uuid(Uuid::from_bytes(client)),
            token: Uuid::from_bytes(token),
        });
        self.send(&Message::Hello {
            features: Features::CHECKPOINT_V6.union(Features::TAKEOVER),
            resume: None,
            takeover: self.resume,
            version: Some(VERSION.into()),
            lazy_images: false,
        })
    }

    /// Queue an `Attach` for the block given to [`start`](Self::start): at
    /// the `Welcome`, and again to retry after a refusal (a guest is let in
    /// once the owner shares a session with it, C14).
    pub fn attach(&mut self) -> Result<(), String> {
        let block = self.block.ok_or("attach before start")?;
        let req = self.req();
        self.attach_req = req;
        self.refusal = None;
        self.send(&Message::Attach { req, block })
    }

    /// The server's reason for refusing the last `Attach`, if it did.
    pub fn refusal(&self) -> Option<&str> {
        self.refusal.as_deref()
    }

    /// This connection's client id, once the `Welcome` is in: what an owner
    /// names to share a session with it.
    pub fn client(&self) -> Option<[u8; 16]> {
        self.client
    }

    /// `(client, token)` to give [`start_with`](Self::start_with) on the next
    /// connection, once a `Welcome` with a token is in. Each `Welcome`
    /// replaces the token, so read it when the connection drops.
    pub fn takeover(&self) -> Option<([u8; 16], [u8; 16])> {
        Some((self.client?, *self.token?.as_bytes()))
    }

    /// Whether the `Welcome` continued the client asked for in
    /// [`start_with`](Self::start_with), keeping its lease and shares. False
    /// for a fresh client, and before the `Welcome`.
    pub fn resumed(&self) -> bool {
        matches!((self.resume, self.client), (Some(t), Some(c)) if *t.client.uuid().as_bytes() == c)
    }

    fn req(&mut self) -> u64 {
        self.next_req += 1;
        self.next_req
    }

    /// Type `data` (committed text or key bytes) into the block. The first
    /// call asks for the input lease and holds `data` until the answer; a
    /// refusal drops it and shows in [`typing_refusal`](Self::typing_refusal).
    /// A guest types only with a lease its owner granted (C14, C77).
    pub fn input(&mut self, data: &[u8]) -> Result<(), String> {
        let block = self.block.ok_or("input before start")?;
        if data.is_empty() || !self.ready() {
            return Ok(());
        }
        self.typing_refusal = None;
        // Typing brings the view back to the live screen, as in the GUI.
        if let Some((grid, _)) = &mut self.screen {
            grid.reset_view();
        }
        if self.lease == Lease::Held {
            let req = self.req();
            self.last_input = req;
            return self.send(&Message::Input {
                req,
                block,
                data: data.to_vec(),
            });
        }
        if self.waiting.len() + data.len() > WAITING_MAX {
            return Err("too much input while the lease is asked for".into());
        }
        self.waiting.extend_from_slice(data);
        if self.lease == Lease::None {
            let req = self.req();
            self.lease = Lease::Asking(req);
            return self.send(&Message::AcquireLease { req, block });
        }
        Ok(())
    }

    /// Paste `text`: typed as written, or wrapped in the paste markers when
    /// the program turned on bracketed paste (`?2004`). Same lease rules as
    /// [`input`](Self::input).
    pub fn paste(&mut self, text: &[u8]) -> Result<(), String> {
        let bytes = paste_bytes(text, self.modes());
        self.input(&bytes)
    }

    /// Report a mouse event at cell (`col`, `row`) to the program, if it asked
    /// for mouse reports (`?1000`, `?1002`, `?1003`): returns whether bytes
    /// were typed or queued. Presses, releases and wheel steps ask for the
    /// lease like any typing; motion alone never does, it is dropped unless
    /// the lease is held.
    pub fn mouse(
        &mut self,
        action: Action,
        button: Button,
        mods: Mods,
        col: u16,
        row: u16,
    ) -> Result<bool, String> {
        let Some(bytes) = mouse_report(self.modes(), action, button, mods, col, row) else {
            return Ok(false);
        };
        if action == Action::Move && self.lease != Lease::Held {
            return Ok(false);
        }
        self.input(&bytes)?;
        Ok(true)
    }

    /// The program's terminal modes; all off before [`ready`](Self::ready).
    pub fn modes(&self) -> Modes {
        self.screen
            .as_ref()
            .map_or_else(Modes::default, |(g, _)| Modes::of(g))
    }

    /// Ask the server to make the block `cols` x `rows`. A block has one
    /// size for every client, and the server lets only the lease holder
    /// change it, so this sends nothing (and returns `false`) unless this
    /// connection holds the lease: resizing never asks for it. The screen
    /// changes when the server's `BlockResized` event arrives.
    pub fn resize(&mut self, cols: u16, rows: u16) -> Result<bool, String> {
        let block = self.block.ok_or("resize before start")?;
        let size = Size::new(cols, rows).map_err(|e| e.to_string())?;
        if !self.ready() || self.lease != Lease::Held || self.size() == (cols.into(), rows.into()) {
            return Ok(false);
        }
        validate_size(size)?;
        let req = self.req();
        self.resize_req = req;
        self.resize_refusal = None;
        self.send(&Message::Resize { req, block, size })?;
        Ok(true)
    }

    /// Why the server refused the last resize, once: the screen keeps its
    /// size then.
    pub fn take_resize_refusal(&mut self) -> Option<String> {
        self.resize_refusal.take()
    }

    /// The largest size at most `cols` x `rows` (in that ratio) the server
    /// accepts: within 4096 per axis, the screen cell limit and the retained
    /// cell limit that counts a full history. What a window's fit is bounded by.
    pub fn fit(cols: u16, rows: u16) -> (u16, u16) {
        let (mut cols, mut rows) = (cols.clamp(1, 4096), rows.clamp(1, 4096));
        let cells = usize::from(cols) * usize::from(rows);
        if cells > MAX_SCREEN_CELLS {
            let k = (MAX_SCREEN_CELLS as f64 / cells as f64).sqrt();
            cols = ((f64::from(cols) * k) as u16).max(1);
            rows = ((f64::from(rows) * k) as u16).max(1);
        }
        while cols > 1 && Size::new(cols, rows).is_ok_and(|s| validate_size(s).is_err()) {
            cols -= 1;
        }
        (cols, rows)
    }

    /// Whether the connection holds the input lease.
    pub fn lease(&self) -> Lease {
        self.lease
    }

    /// Why the last typing was refused, if it was (no grant, another
    /// holder, an input gate).
    pub fn typing_refusal(&self) -> Option<&str> {
        self.typing_refusal.as_deref()
    }

    fn leased(&mut self, req: u64) -> Result<(), String> {
        self.lease = Lease::Held;
        self.held_from = req;
        let block = self.block.ok_or("lease before start")?;
        let data = std::mem::take(&mut self.waiting);
        if data.is_empty() {
            return Ok(());
        }
        let req = self.req();
        self.last_input = req;
        self.send(&Message::Input { req, block, data })
    }

    /// Whether `req` is an `Input` sent under the lease held now.
    fn input_under_lease(&self, req: u64) -> bool {
        self.lease == Lease::Held && req > self.held_from && req <= self.last_input
    }

    fn send(&mut self, message: &Message) -> Result<(), String> {
        self.out.extend(encode(message).map_err(|e| e.to_string())?);
        Ok(())
    }

    /// Bytes the page must send, in order.
    pub fn outgoing(&self) -> &[u8] {
        &self.out
    }

    /// The page has sent what [`outgoing`](Self::outgoing) held.
    pub fn sent(&mut self) {
        self.out.clear();
    }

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
            Message::Welcome {
                features,
                client,
                token,
                ..
            } => {
                self.token = token;
                if !features.contains(Features::CHECKPOINT_V6) {
                    return Err("the server cannot send checkpoints".into());
                }
                self.client = Some(*client.uuid().as_bytes());
                self.attach()
            }
            Message::Failed { req, reason, .. } if req == self.attach_req => {
                self.refusal = Some(reason);
                Ok(())
            }
            // Before the lease arms: a resize sent under the lease has a request
            // number inside the range of inputs sent under it.
            Message::Failed { req, reason, .. } if req == self.resize_req => {
                self.resize_refusal = Some(reason);
                Ok(())
            }
            Message::Done { req, .. } if self.lease == Lease::Asking(req) => self.leased(req),
            // The lease ask, or typing under the held lease, was refused: the
            // next typing asks again. Late answers to older requests are
            // ignored so they cannot wipe a newer ask or its bytes.
            Message::Failed { req, reason, .. }
                if self.lease == Lease::Asking(req) || self.input_under_lease(req) =>
            {
                self.lease = Lease::None;
                self.waiting.clear();
                self.typing_refusal = Some(reason);
                Ok(())
            }
            Message::Event {
                event: Event::LeaseChanged { block, holder },
                ..
            } if Some(block) == self.block => {
                let mine = holder.map(|h| *h.uuid().as_bytes()) == self.client;
                if !mine && self.lease == Lease::Held {
                    self.lease = Lease::None;
                }
                Ok(())
            }
            Message::Event {
                event: Event::BlockResized { block, size },
                ..
            } if Some(block) == self.block => {
                if let Some((grid, _)) = &mut self.screen {
                    grid.resize(size.cols().into(), size.rows().into());
                }
                Ok(())
            }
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

    /// The cursor, if there is a screen. Hidden while the view is scrolled
    /// into history.
    pub fn cursor(&self) -> Option<Cursor> {
        let (g, _) = self.screen.as_ref()?;
        Some(Cursor {
            col: g.cursor.0,
            row: g.cursor.1,
            visible: g.cursor_visible && g.view_offset == 0,
        })
    }

    /// Scroll the view `lines` into history (negative: back toward the live
    /// screen). Local to this client: the server and other clients do not
    /// see it. Returns whether the view moved. The alternate screen has no
    /// history, so it never moves there.
    pub fn scroll(&mut self, lines: i32) -> bool {
        let Some((grid, _)) = &mut self.screen else {
            return false;
        };
        let n = lines.unsigned_abs() as usize;
        if lines >= 0 {
            grid.scroll_view_up(n)
        } else {
            grid.scroll_view_down(n)
        }
    }

    /// How many lines the view is scrolled up and how many lines of history
    /// there are, `(0, 0)` before [`ready`](Self::ready).
    pub fn scrolled(&self) -> (usize, usize) {
        self.screen
            .as_ref()
            .map_or((0, 0), |(g, _)| (g.view_offset, g.scrollback_len()))
    }

    /// The screen as `cols * rows * CELL_WORDS` words, row by row, as the
    /// view shows it (scrolled into history, see [`scroll`](Self::scroll)). Empty
    /// before [`ready`](Self::ready). The slice is valid until the next call.
    pub fn cells(&mut self) -> &[u32] {
        self.cells.clear();
        let Some((grid, _)) = &self.screen else {
            return &self.cells;
        };
        for y in 0..grid.rows {
            if grid.view_offset == 0 {
                for c in grid.row_cells(y) {
                    self.cells.extend([u32::from(c.ch), c.fg, c.bg, c.flags]);
                }
            } else {
                for x in 0..grid.cols {
                    let c = grid.viewport_cell(x, y);
                    self.cells.extend([u32::from(c.ch), c.fg, c.bg, c.flags]);
                }
            }
        }
        &self.cells
    }
}
