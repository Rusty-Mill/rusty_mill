//! A mux server's side of pixel-free Kitty output (C53 S2b, D463, D620).
//!
//! A client that asked for `lazy_images` gets the program's output with the
//! payload of every Kitty graphics command cut out ([`KittySplit`]), so image
//! bytes never ride the live stream. Each cut command's control keys and its
//! terminator still arrive, so the client's parser keeps its place; what the
//! command did to the server's image store is told afterwards in three
//! private commands, built here: a shape declaration (`a=s`), a placement
//! (`a=p`), and a delete (`a=d`). The client fetches pixels itself
//! (`terminal.blob-read`). Only the server's own store decides what exists:
//! the client never evicts.

use crate::grid::Grid;
use crate::kitty::{kv_pairs, parse_u32};
use crate::parser::AnsiParser;

/// How many control bytes of one command are examined; a longer one is
/// forwarded but never answered with a shape.
const CONTROL_MAX: usize = 1024;

/// The keys of a transmission's first chunk that its aftermath needs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Command {
    /// `a=`: `t`, `T` or `f` for the commands that change the store.
    pub action: u8,
    /// `i=`: the image the command names (0 for none).
    pub id: u32,
    /// `c=`, `r=`: the placement's size in cells (0 for the image's own).
    pub cols: usize,
    pub rows: usize,
    /// `U=1`: a virtual placement.
    pub virt: bool,
}

impl Command {
    fn parse(control: &[u8]) -> (Self, bool) {
        let mut c = Self {
            action: b't',
            id: 0,
            cols: 0,
            rows: 0,
            virt: false,
        };
        let mut more = false;
        for (k, v) in kv_pairs(control) {
            match k {
                b"a" => c.action = v.first().copied().unwrap_or(b't'),
                b"i" => c.id = parse_u32(v),
                b"c" => c.cols = parse_u32(v) as usize,
                b"r" => c.rows = parse_u32(v) as usize,
                b"U" => c.virt = parse_u32(v) == 1,
                b"m" => more = parse_u32(v) == 1,
                _ => {}
            }
        }
        (c, more)
    }

    /// Whether the command's payload is cut from the live stream: all of
    /// them but a transmit-and-display with no id, which the store never
    /// holds, so the client can only learn its picture from the stream.
    fn cuts_payload(&self) -> bool {
        !(self.action == b'T' && self.id == 0)
    }

    /// Whether a finished command may have changed the store.
    fn changes_store(&self) -> bool {
        self.id != 0 && matches!(self.action, b't' | b'T' | b'f')
    }
}

/// One step through a span of output, in order.
#[derive(Debug, PartialEq, Eq)]
pub enum Item {
    /// The next `len` bytes of the span. They go to the client only if
    /// `forward`; the server's own terminal takes all of them.
    Bytes { len: usize, forward: bool },
    /// A transmission that may have changed the store ended with the bytes
    /// so far (the span's earlier items include its terminator).
    Done(Command),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum State {
    Ground,
    /// After `ESC`.
    Esc,
    /// After `ESC _`: the next byte says whether this is Kitty graphics.
    Intro,
    /// In a `G` command, before its `;`.
    Control,
    /// In a `G` command, after its `;`.
    Payload,
    /// After an `ESC` inside a `G` command: the next byte ends it.
    End,
    /// In some other APC string, which is passed whole.
    Other,
    OtherEnd,
}

/// Splits a block's output into what a pixel-free client is sent and what
/// the server's terminal needs. It reads the same bytes as the terminal
/// parser and ends a command where the parser does (`ESC` plus one byte;
/// `CAN` and `SUB` abort), and it keeps its state between spans.
pub struct KittySplit {
    state: State,
    control: Vec<u8>,
    overflow: bool,
    /// The first chunk of the transmission in flight (`m=1` so far).
    first: Option<Command>,
    /// What the chunk being read means, once its control is read: the
    /// command and whether more chunks follow. Applied only if the chunk
    /// ends, as the parser acts only on a chunk that ends.
    chunk: Option<(Command, bool)>,
    /// Whether this chunk's payload is cut.
    cut: bool,
}

impl Default for KittySplit {
    fn default() -> Self {
        Self {
            state: State::Ground,
            control: Vec::new(),
            overflow: false,
            first: None,
            chunk: None,
            cut: true,
        }
    }
}

fn flush(items: &mut Vec<Item>, end: usize, start: &mut usize, forward: bool) {
    if end > *start {
        items.push(Item::Bytes {
            len: end - *start,
            forward,
        });
        *start = end;
    }
}

impl KittySplit {
    /// Walk `data`, the next bytes of the block's output.
    pub fn scan(&mut self, data: &[u8]) -> Vec<Item> {
        let mut items = Vec::new();
        let (mut start, mut forward) = (0, true);
        for (i, &b) in data.iter().enumerate() {
            // A payload run is cut out; the byte that ends it opens a new
            // forwarded run.
            let cut_byte =
                self.state == State::Payload && self.cut && !matches!(b, 0x1b | 0x18 | 0x1a);
            if forward == cut_byte {
                flush(&mut items, i, &mut start, forward);
                forward = !cut_byte;
            }
            // Keep the closing `ESC x` of a command in a run of its own, so
            // the terminal's work on it can be told from the rest.
            if b == 0x1b && matches!(self.state, State::Control | State::Payload) {
                flush(&mut items, i, &mut start, forward);
            }
            if let Some(done) = self.step(b) {
                flush(&mut items, i + 1, &mut start, forward);
                items.push(Item::Done(done));
            }
        }
        flush(&mut items, data.len(), &mut start, forward);
        items
    }

    fn step(&mut self, b: u8) -> Option<Command> {
        use State::*;
        let abort = matches!(b, 0x18 | 0x1a);
        match (self.state, b) {
            (Ground | Esc, 0x1b) => self.state = Esc,
            (Esc, b'_') => self.state = Intro,
            (Esc, _) => self.state = Ground,
            (Intro, b'G') => {
                self.state = Control;
                self.control.clear();
                self.overflow = false;
                self.chunk = None;
                self.cut = true;
            }
            (Intro, 0x1b) | (Other, 0x1b) => self.state = OtherEnd,
            (Intro, _) if abort => self.state = Ground,
            (Intro, _) => self.state = Other,
            (Other, _) if abort => self.state = Ground,
            (OtherEnd, _) => self.state = Ground,
            (Control, b';') => {
                self.read_control();
                self.state = Payload;
            }
            (Control, 0x1b) => {
                self.read_control();
                self.state = End;
            }
            (Payload, 0x1b) => self.state = End,
            (Control | Payload, _) if abort => self.state = Ground,
            (Control, _) => {
                if self.control.len() < CONTROL_MAX {
                    self.control.push(b);
                } else {
                    self.overflow = true;
                }
            }
            (End, _) if abort => self.state = Ground,
            (End, _) => {
                self.state = Ground;
                return self.finish();
            }
            _ => {}
        }
        None
    }

    /// The control is complete: read the command it opens or continues.
    fn read_control(&mut self) {
        if self.overflow {
            return;
        }
        let (cmd, more) = match &self.first {
            // A continuation chunk keeps the first chunk's keys; only `m`
            // is read from it.
            Some(first) => (
                first.clone(),
                kv_pairs(&self.control).any(|(k, v)| k == b"m" && parse_u32(v) == 1),
            ),
            None => Command::parse(&self.control),
        };
        self.cut = cmd.cuts_payload();
        self.chunk = Some((cmd, more));
    }

    fn finish(&mut self) -> Option<Command> {
        let (cmd, more) = self.chunk.take()?;
        if more {
            self.first = Some(cmd);
            return None;
        }
        self.first = None;
        cmd.changes_store().then_some(cmd)
    }
}

/// `ESC _ G a=s,...`: image `id` now has this shape.
pub fn declare(id: u32, w: usize, h: usize, frames: usize) -> Vec<u8> {
    format!("\x1b_Ga=s,i={id},s={w},v={h},n={frames}\x1b\\").into_bytes()
}

/// `ESC _ G a=d,d=i,...`: the server dropped image `id`.
pub fn delete(id: u32) -> Vec<u8> {
    format!("\x1b_Ga=d,d=i,i={id}\x1b\\").into_bytes()
}

/// The placement half of a transmit-and-display, for an image the client
/// knows by shape.
pub fn place(cmd: &Command) -> Vec<u8> {
    let mut s = format!("\x1b_Ga=p,i={}", cmd.id);
    if cmd.cols != 0 {
        s.push_str(&format!(",c={}", cmd.cols));
    }
    if cmd.rows != 0 {
        s.push_str(&format!(",r={}", cmd.rows));
    }
    if cmd.virt {
        s.push_str(",U=1");
    }
    s.push_str("\x1b\\");
    s.into_bytes()
}

/// What a block keeps to serve its pixel-free clients: the splitter, and
/// the ids of the images those clients have been told of.
#[derive(Default)]
pub struct LazyOutput {
    split: KittySplit,
    told: std::collections::BTreeSet<u32>,
    /// Deletes are owed: the store dropped an image while the terminal was
    /// inside a sequence. They go out at the first boundary of the next
    /// output, before any byte after it.
    owed: bool,
}

impl LazyOutput {
    /// A pixel-free client was just given a checkpoint of `grid`: it knows
    /// the images of the store, and no others.
    pub fn attached(&mut self, grid: &Grid) {
        self.told = grid.image_shapes().iter().map(|s| s.id).collect();
    }

    /// Feed `data`, the block's next output, to its terminal, and return
    /// what pixel-free clients are sent instead of `data` (`None` when it
    /// is `data` itself). With `clients` false only the terminal is fed.
    pub fn feed(
        &mut self,
        grid: &mut Grid,
        parser: &mut AnsiParser,
        data: &[u8],
        clients: bool,
    ) -> Option<Vec<u8>> {
        let (mut at, mut out, mut same) = (0, Vec::new(), true);
        let mut before = grid.image_stamp();
        for item in self.split.scan(data) {
            match item {
                Item::Bytes { len, forward } => {
                    before = grid.image_stamp();
                    let mut run = &data[at..at + len];
                    if clients && self.owed {
                        // Up to the end of the sequence the drop came
                        // inside, then the deletes, then the rest: a byte
                        // after the boundary must not see a dropped image.
                        while !parser.is_idle()
                            && let Some((first, rest)) = run.split_first()
                        {
                            parser.advance(grid, std::slice::from_ref(first));
                            if forward {
                                out.push(*first);
                            }
                            run = rest;
                        }
                        if parser.is_idle() {
                            self.owed = false;
                            same &= self.forget_dropped(grid, &mut out);
                        }
                    }
                    parser.advance(grid, run);
                    if clients && forward {
                        out.extend_from_slice(run);
                    }
                    same &= forward;
                    at += len;
                }
                // Only a command that changed the store has aftermath.
                Item::Done(cmd) if clients && grid.image_stamp() != before => {
                    same = false;
                    self.tell(grid, &cmd, &mut out);
                }
                Item::Done(_) => {}
            }
        }
        if !clients {
            return None;
        }
        // Deletes of the server's own go only between sequences; otherwise
        // they are owed to the first boundary of the next span.
        if parser.is_idle() {
            self.owed = false;
            same &= self.forget_dropped(grid, &mut out);
        } else {
            self.owed = true;
        }
        (!same).then_some(out)
    }

    /// Deletes for the images the store dropped without a command of the
    /// program's (a server-wide budget). Empty if there are none, or while
    /// `parser` is inside a sequence: they would end it. They are then owed,
    /// and the next [`Self::feed`] sends them where that sequence ends,
    /// before anything after it.
    pub fn dropped(&mut self, grid: &Grid, parser: &AnsiParser) -> Vec<u8> {
        let mut out = Vec::new();
        if parser.is_idle() {
            self.owed = false;
            self.forget_dropped(grid, &mut out);
        } else {
            self.owed = true;
        }
        out
    }

    /// Tell what a transmission left in the store.
    fn tell(&mut self, grid: &Grid, cmd: &Command, out: &mut Vec<u8>) {
        self.forget_dropped(grid, out);
        let Some(shape) = grid.image_shapes().into_iter().find(|s| s.id == cmd.id) else {
            return;
        };
        out.extend(declare(shape.id, shape.w, shape.h, shape.frames));
        self.told.insert(shape.id);
        if cmd.action == b'T' {
            out.extend(place(cmd));
        }
    }

    /// Delete, for the client, every image it was told of that the store no
    /// longer holds (evicted, or deleted by the program). Returns whether
    /// there was none.
    fn forget_dropped(&mut self, grid: &Grid, out: &mut Vec<u8>) -> bool {
        let held: std::collections::BTreeSet<u32> =
            grid.image_shapes().iter().map(|s| s.id).collect();
        let gone: Vec<u32> = self.told.difference(&held).copied().collect();
        for id in &gone {
            out.extend(delete(*id));
            self.told.remove(id);
        }
        gone.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::checkpoint;

    const PX: &str = "/wAA//8AAP8="; // 1x2 RGBA
    fn put(id: u32) -> Vec<u8> {
        format!("\x1b_Ga=T,f=32,s=1,v=2,i={id},c=4,r=2;{PX}\x1b\\").into_bytes()
    }
    fn store(id: u32) -> Vec<u8> {
        format!("\x1b_Ga=t,f=32,s=1,v=2,i={id};{PX}\x1b\\").into_bytes()
    }
    fn forwarded(split: &mut KittySplit, data: &[u8]) -> (Vec<u8>, Vec<Command>) {
        let (mut out, mut done, mut at) = (Vec::new(), Vec::new(), 0);
        for item in split.scan(data) {
            match item {
                Item::Bytes { len, forward } => {
                    if forward {
                        out.extend_from_slice(&data[at..at + len]);
                    }
                    at += len;
                }
                Item::Done(c) => done.push(c),
            }
        }
        assert_eq!(at, data.len(), "items cover the span");
        (out, done)
    }

    #[test]
    fn the_payload_is_cut_and_the_command_reported() {
        let (out, done) = forwarded(
            &mut KittySplit::default(),
            b"a\x1b_Ga=T,i=3,c=4,U=1;AAAA\x1b\\b",
        );
        assert_eq!(out, b"a\x1b_Ga=T,i=3,c=4,U=1;\x1b\\b");
        let [c] = &done[..] else { panic!("{done:?}") };
        assert_eq!(
            (c.action, c.id, c.cols, c.rows, c.virt),
            (b'T', 3, 4, 0, true)
        );
    }

    #[test]
    fn a_split_anywhere_gives_the_same_stream() {
        let mut data = b"x\x1b[1my".to_vec();
        data.extend(put(1));
        data.extend(b"\x1b_Gi=2,a=t,m=1,f=24,s=1,v=2;AAAA\x1b\\\x1b_Gm=0;AAAA\x1b\\".iter());
        data.extend(b"\x1b_Ga=d,d=i,i=1\x1b\\\x1b_Gx\x18\x1b_Hfoo\x1b\\z");
        let whole = forwarded(&mut KittySplit::default(), &data);
        assert_eq!(whole.1.len(), 2, "{:?}", whole.1);
        for k in 0..=data.len() {
            let mut s = KittySplit::default();
            let (mut a, mut d) = forwarded(&mut s, &data[..k]);
            let (b, e) = forwarded(&mut s, &data[k..]);
            a.extend(b);
            d.extend(e);
            assert_eq!((a, d), whole.clone(), "split at {k}");
        }
    }

    #[test]
    fn only_the_last_chunk_ends_a_transmission_and_an_aborted_chunk_counts_for_nothing() {
        let mut s = KittySplit::default();
        let (_, d) = forwarded(&mut s, b"\x1b_Ga=t,i=2,m=1;AA\x1b\\\x1b_Gm=1;AA\x18");
        assert!(d.is_empty());
        let (out, d) = forwarded(&mut s, b"\x1b_Gm=1;AA\x1b\\\x1b_Gm=0;AA\x1b\\");
        assert_eq!(d.len(), 1);
        assert_eq!(out, b"\x1b_Gm=1;\x1b\\\x1b_Gm=0;\x1b\\");
    }

    #[test]
    fn a_placement_without_an_id_keeps_its_picture_and_other_strings_pass() {
        let data = b"\x1b_Ga=T,f=32,s=1,v=2;/wAA//8AAP8=\x1b\\\x1b_Hxyz\x1b\\\x1b]0;t\x07";
        let (out, d) = forwarded(&mut KittySplit::default(), data);
        assert_eq!(out, data);
        assert!(d.is_empty());
    }

    /// Server and pixel-free client fed `chunks`: `(server, client)` grids.
    fn run(chunks: &[&[u8]], rows: usize) -> (Grid, Grid) {
        let (mut sg, mut sp) = (Grid::new(20, rows), AnsiParser::new());
        let (mut cg, mut cp) = (Grid::new(20, rows), AnsiParser::new());
        cg.set_accepts_stubs(true);
        let mut lazy = LazyOutput::default();
        lazy.attached(&sg);
        for chunk in chunks {
            let sent = lazy.feed(&mut sg, &mut sp, chunk, true);
            cp.advance(&mut cg, sent.as_deref().unwrap_or(chunk));
        }
        (sg, cg)
    }
    fn shapes(g: &Grid) -> Vec<(u32, usize, usize, usize)> {
        let mut v: Vec<_> = g
            .image_shapes()
            .iter()
            .map(|s| (s.id, s.w, s.h, s.frames))
            .collect();
        v.extend(g.image_stubs().iter().map(|s| (s.id, s.w, s.h, s.frames)));
        v.sort();
        v
    }
    fn same(server: &Grid, client: &Grid) {
        assert_eq!(client.cursor, server.cursor);
        assert_eq!(client.placements(), server.placements());
        assert_eq!(shapes(client), shapes(server));
    }

    #[test]
    fn a_pixel_free_client_ends_up_where_the_server_is() {
        let mut data = b"hi\r\n".to_vec();
        data.extend(put(7));
        data.extend(b"\x1b_Ga=p,i=7,c=2\x1b\\ok");
        data.extend(store(9));
        for k in 0..=data.len() {
            let (s, c) = run(&[&data[..k], &data[k..]], 10);
            assert_eq!(c.image_stubs().len(), 2, "split at {k}");
            same(&s, &c);
        }
    }

    #[test]
    fn evictions_and_deletes_reach_the_client() {
        let mut data = Vec::new();
        for id in 1..=17 {
            data.extend(put(id));
        }
        let (s, c) = run(&[&data], 40);
        assert_eq!(s.image_shapes().len(), 16);
        same(&s, &c);
        let (s, c) = run(
            &[&data, b"\x1b_Ga=d,d=i,i=5\x1b\\\x1b_Ga=d\x1b\\".as_slice()],
            40,
        );
        assert!(s.image_shapes().is_empty());
        same(&s, &c);
    }

    #[test]
    fn a_failed_transmission_changes_nothing_for_the_client() {
        let bad = b"\x1b_Ga=T,f=32,s=9,v=9,i=4;AAAA\x1b\\".as_slice();
        let (s, c) = run(&[&put(1), bad], 10);
        assert_eq!(s.image_shapes().len(), 1);
        same(&s, &c);
    }

    #[test]
    fn a_budget_drop_is_told_as_a_delete() {
        let (mut sg, mut sp) = (Grid::new(20, 10), AnsiParser::new());
        let (mut cg, mut cp) = (Grid::new(20, 10), AnsiParser::new());
        cg.set_accepts_stubs(true);
        let mut lazy = LazyOutput::default();
        for data in [put(1), put(2)] {
            let sent = lazy.feed(&mut sg, &mut sp, &data, true);
            cp.advance(&mut cg, sent.as_deref().unwrap_or(&data));
        }
        assert_eq!(sg.image_bytes(), 2 * 2 * 4);
        assert!(sg.drop_oldest_image());
        assert_eq!(sg.image_bytes(), 2 * 4);
        cp.advance(&mut cg, &lazy.dropped(&sg, &sp));
        same(&sg, &cg);
        assert!(lazy.dropped(&sg, &sp).is_empty());
        assert!(sg.drop_oldest_image() && !sg.drop_oldest_image());
    }

    #[test]
    fn a_budget_drop_waits_for_the_end_of_a_sequence() {
        let (mut sg, mut sp) = (Grid::new(20, 10), AnsiParser::new());
        let mut lazy = LazyOutput::default();
        lazy.feed(&mut sg, &mut sp, &put(1), true);
        lazy.feed(&mut sg, &mut sp, b"\x1b]0;ti", true);
        assert!(sg.drop_oldest_image());
        assert!(lazy.dropped(&sg, &sp).is_empty(), "inside an OSC");
        let sent = lazy.feed(&mut sg, &mut sp, b"tle\x07", true).unwrap();
        assert!(sent.ends_with(&delete(1)), "sent after the BEL: {sent:?}");
    }

    #[test]
    fn an_owed_delete_goes_out_at_the_boundary_not_the_end_of_the_span() {
        let (mut sg, mut sp) = (Grid::new(20, 10), AnsiParser::new());
        let (mut cg, mut cp) = (Grid::new(20, 10), AnsiParser::new());
        cg.set_accepts_stubs(true);
        let mut lazy = LazyOutput::default();
        for data in [store(1), b"\x1b]0;ti".to_vec()] {
            let sent = lazy.feed(&mut sg, &mut sp, &data, true);
            cp.advance(&mut cg, sent.as_deref().unwrap_or(&data));
        }
        assert!(sg.drop_oldest_image());
        assert!(lazy.dropped(&sg, &sp).is_empty(), "inside an OSC");
        // The OSC ends, then the program places the dropped image: the
        // server places nothing, so the client must have forgotten it first.
        let mut data = b"tle\x07".to_vec();
        data.extend(b"\x1b_Ga=p,i=1,c=4,r=2\x1b\\x");
        let sent = lazy.feed(&mut sg, &mut sp, &data, true).unwrap();
        let mut want = b"tle\x07".to_vec();
        want.extend(delete(1));
        assert!(sent.starts_with(&want), "the delete first: {sent:?}");
        cp.advance(&mut cg, &sent);
        same(&sg, &cg);
        assert!(cg.placements().is_empty());
    }

    #[test]
    fn a_span_ending_inside_a_sequence_owes_its_deletes() {
        let (mut sg, mut sp) = (Grid::new(20, 10), AnsiParser::new());
        let mut lazy = LazyOutput::default();
        lazy.feed(&mut sg, &mut sp, &store(1), true);
        let mut data = b"\x1b_Ga=d,d=i,i=1\x1b\\".to_vec();
        data.extend(b"\x1b]0;ti");
        let sent = lazy.feed(&mut sg, &mut sp, &data, true);
        assert_eq!(sent, None, "the program's own delete is passed as is");
        let sent = lazy.feed(&mut sg, &mut sp, b"tle\x07z", true).unwrap();
        let mut want = b"tle\x07".to_vec();
        want.extend(delete(1));
        want.push(b'z');
        assert_eq!(sent, want);
    }

    #[test]
    fn a_frame_and_a_virtual_placement_follow() {
        let frame = format!("\x1b_Ga=f,i=1,f=32,s=1,v=2;{PX}\x1b\\");
        let virt = format!("\x1b_Ga=T,f=32,s=1,v=2,i=2,U=1,c=3,r=2;{PX}\x1b\\");
        let (s, c) = run(&[&store(1), frame.as_bytes(), virt.as_bytes()], 10);
        assert_eq!(shapes(&s)[0], (1, 1, 2, 2));
        same(&s, &c);
        assert_eq!(c.kitty_virtual_geometry(2), s.kitty_virtual_geometry(2));
    }

    #[test]
    fn a_client_attached_mid_transmission_gets_the_whole_aftermath() {
        let data = put(3);
        for k in 1..data.len() {
            let (mut sg, mut sp) = (Grid::new(20, 10), AnsiParser::new());
            let mut lazy = LazyOutput::default();
            lazy.feed(&mut sg, &mut sp, &data[..k], false);
            let (mut cg, mut cp) =
                checkpoint::decode(&checkpoint::encode_lazy(&sg, &sp).unwrap()).unwrap();
            cg.set_accepts_stubs(true);
            lazy.attached(&sg);
            let sent = lazy.feed(&mut sg, &mut sp, &data[k..], true);
            cp.advance(&mut cg, sent.as_deref().unwrap_or(&data[k..]));
            assert_eq!(cg.image_stubs().len(), 1, "attached at {k}");
            same(&sg, &cg);
        }
    }

    #[test]
    fn declarations_are_ignored_unless_asked_for_and_refused_over_the_caps() {
        let mut g = Grid::new(20, 10);
        let mut p = AnsiParser::new();
        p.advance(&mut g, &declare(1, 2, 2, 1));
        assert!(g.image_stubs().is_empty(), "a program cannot declare");
        g.set_accepts_stubs(true);
        for (id, w, h, f) in [(0, 2, 2, 1), (1, 0, 2, 1), (1, 2, 2, 0), (1, 5000, 5000, 1)] {
            p.advance(&mut g, &declare(id, w, h, f));
            assert!(g.image_stubs().is_empty(), "{id} {w} {h} {f}");
        }
        for id in 1..=17 {
            p.advance(&mut g, &declare(id, 2, 2, 1));
        }
        assert_eq!(
            g.image_stubs().len(),
            16,
            "the 17th is refused, none evicted"
        );
        p.advance(&mut g, &declare(3, 4, 4, 2));
        assert_eq!(
            g.image_stubs().iter().find(|s| s.id == 3).unwrap().frames,
            2
        );
    }
}
