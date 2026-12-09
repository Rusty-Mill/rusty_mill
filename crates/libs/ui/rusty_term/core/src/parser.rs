//! The escape-sequence parser (L06): an incremental state machine that turns a
//! shell's output byte stream into [`Grid`] mutations.
//!
//! It implements a pragmatic subset of the VT100/ECMA-48 escape repertoire
//! (SGR colors, cursor positioning, erase line/display, scrolling region,
//! alternate screen, device-attribute replies) and tracks the current SGR
//! colors across `advance` calls. OSC strings are handed to [`osc::dispatch`];
//! DCS/APC/PM/SOS strings are consumed opaquely so they never leak as text.

use super::cell::{
    ATTR_BLINK, ATTR_BOLD, ATTR_DIM, ATTR_HIDDEN, ATTR_ITALIC, ATTR_OVERLINE, ATTR_PROTECTED,
    ATTR_REVERSE, ATTR_STRIKE, ATTR_UNDERLINE, ATTR_UNDERLINE_COLOR, CellColors, Pen, Source,
    UnderlineStyle,
};
use super::charset::Charset;
use super::color::{Palette, Theme};
use super::grid::{CursorShape, Grid, LineAttr, alt_mode};
use super::kitty;
use super::osc;
use super::sixel;

/// States of the escape-sequence recognizer.
#[derive(Debug, Clone, Copy, PartialEq)]
enum ParserState {
    /// Printable / control bytes go straight to the grid.
    Ground,
    /// Saw `ESC`; awaiting the sequence introducer.
    Esc,
    /// Inside a `CSI` (`ESC [`) sequence; accumulating parameter bytes.
    Csi,
    /// Mid-way through a multibyte UTF-8 code point; awaiting continuation bytes.
    Utf8,
    /// Inside an `OSC` (`ESC ]`) string; bytes are consumed until a `BEL` or
    /// `ST` terminator. We don't act on OSC payloads (titles, cwd reports), we
    /// just keep them from leaking onto the screen.
    Osc,
    /// Saw `ESC` while inside an OSC string; awaiting the `\` of an `ST`
    /// (`ESC \`) terminator.
    OscEsc,
    /// A charset-designation escape (`ESC ( B`, etc.); consume one more byte.
    EscCharset,
    /// An `ESC #` sequence; the next byte selects the function (`8` = DECALN).
    EscHash,
    /// Inside a SOS (`ESC X`) or PM (`ESC ^`) string. The body is consumed
    /// opaquely until `ST` so it never leaks as printed text.
    StrSink,
    /// Saw `ESC` while inside a [`ParserState::StrSink`] string; awaiting the
    /// `\` of an `ST` terminator.
    StrSinkEsc,
    /// Inside a DCS (`ESC P`) string; the body is buffered into `dcs_buffer` so
    /// a Sixel image (`<params> q <data>`) can be decoded at `ST`. Other DCS
    /// types are recognized and discarded.
    Dcs,
    /// Saw `ESC` while inside a [`ParserState::Dcs`] string; awaiting `ST`.
    DcsEsc,
    /// Inside an APC (`ESC _`) string; buffered into `apc_buffer` so a Kitty
    /// graphics command (`G…`) can be decoded at `ST`. Other APC strings are
    /// recognized and discarded.
    Apc,
    /// Saw `ESC` while inside a [`ParserState::Apc`] string; awaiting `ST`.
    ApcEsc,
}

/// Incremental parser that turns a shell's output byte stream into [`Grid`]
/// mutations. Tracks the current SGR colors across `advance` calls.
pub struct AnsiParser {
    state: ParserState,
    /// Current SGR graphic rendition (colors + attributes) stamped onto each
    /// glyph written to the grid.
    pen: Pen,
    param_buffer: String,
    /// Set when a CSI sequence carries a private marker (`?`, `<`, `=`, `>`).
    /// Such sequences (e.g. DEC private mode set/reset) are consumed but not
    /// acted upon.
    csi_private: bool,
    /// The actual private-marker byte (`?`/`<`/`=`/`>`) of the CSI in flight, or
    /// `0` if none. Lets the dispatcher tell DA2 (`CSI > c`) from DEC private
    /// modes (`CSI ? … h/l`). Reset at the start of each CSI.
    csi_marker: u8,
    /// The last intermediate byte (`0x20..=0x2f`) seen in the CSI in flight, or
    /// `0` if none. Distinguishes e.g. DECSTR (`CSI ! p`) from a bare `CSI p`.
    /// Reset at the start of each CSI.
    csi_intermediate: u8,
    /// Code point accumulated so far while in [`ParserState::Utf8`].
    utf8_acc: u32,
    /// Number of UTF-8 continuation bytes still expected.
    utf8_remaining: usize,
    /// Smallest scalar the in-flight sequence's length may legally encode.
    /// Anything below it is an overlong form — rejected, or a sequence like
    /// `E0 80 9B` would smuggle a raw ESC past the parser into a cell.
    utf8_min: u32,
    /// Bytes the parser owes the host in reply to a query (DA1/DA2/DSR). The
    /// driver drains these via [`AnsiParser::take_responses`] after each
    /// `advance` and writes them back to the PTY master, where the child reads
    /// them as terminal input.
    responses: Vec<u8>,
    /// DECSCA (`CSI 1 " q`): newly written cells are protected from
    /// selective erase. Separate from the pen's SGR state — SGR 0 must not
    /// clear it. Reset by RIS/DECSTR.
    protected: bool,
    /// Raw bytes of the OSC string currently being collected (between `ESC ]`
    /// and its `BEL`/`ST` terminator). Decoded as UTF-8 at dispatch. Capped at
    /// [`OSC_MAX`] so a pathological unterminated OSC can't grow without bound.
    osc_buffer: Vec<u8>,
    /// Raw bytes of the DCS string currently being collected (between `ESC P`
    /// and its `ST`), used to decode Sixel images. Capped at [`DCS_MAX`].
    dcs_buffer: Vec<u8>,
    /// Raw bytes of the APC string currently being collected (between `ESC _`
    /// and its `ST`), used to decode Kitty graphics. Capped at [`DCS_MAX`].
    apc_buffer: Vec<u8>,
    /// In-flight Kitty graphics transmission, accumulated across APC chunks.
    kitty: kitty::Transmission,
    /// The most recently printed graphic character, for `REP` (`CSI b`) to
    /// repeat. Cleared by C0 controls (CR/LF/BS/HT) so `REP` only repeats a
    /// character still adjacent to the cursor, matching xterm.
    last_char: Option<char>,
    /// The four G0–G3 character-set slots, designated by `ESC ( ) * +`. G0 is
    /// active in GL initially; SI/SO switch GL between G0 and G1.
    charsets: [Charset; 4],
    /// Active GL slot: `0` (G0, selected by SI) or `1` (G1, selected by SO).
    /// The printable-byte path maps through `charsets[gl]`.
    gl: usize,
    /// The G-slot a pending `ESC ( ) * +` designation writes to, captured when
    /// the intermediate byte is seen so the final byte lands in the right slot.
    charset_slot: usize,
    /// The live color table: 256 indexed colors plus the dynamic default
    /// fg/bg/cursor. SGR color selectors resolve through it; OSC 4/10/11/12
    /// mutate it.
    palette: Palette,
    /// Set whenever the rendition is reset (SGR 0 or empty, DECSTR, RIS,
    /// DECRC with nothing saved); taken by [`AnsiParser::take_rendition_reset`].
    /// Transient: not checkpointed.
    rendition_reset: bool,
    /// What DECSC saved beside the cursor position, which the grid keeps in
    /// its one register. `None` until a save; DECRC then restores the reset
    /// state, as xterm does.
    saved: Option<SavedState>,
    /// What `?1049h` stashed, as the grid stashes the cursor and its DECSC
    /// register: restored when the alternate screen it opened is left,
    /// whatever mode leaves it. `None` outside a `?1049` alternate screen.
    alt_entry: Option<AltEntry>,
}

/// The parser's side of a `?1049` alternate-screen entry.
#[derive(Debug, Clone, Copy, PartialEq)]
struct AltEntry {
    /// The live state at entry, restored on exit.
    state: SavedState,
    /// The DECSC register at entry, put back on exit.
    register: Option<SavedState>,
}

/// The rendition and character-set state DECSC / SCOSC / `?1049h` save and
/// DECRC / SCORC / `?1049l` restore (the position lives in the grid).
#[derive(Debug, Clone, Copy, PartialEq)]
struct SavedState {
    pen: Pen,
    protected: bool,
    charsets: [Charset; 4],
    gl: usize,
}

/// Length of the leading run of printable ASCII (`0x20..=0x7e`) in `bytes`,
/// scanned eight bytes at a time.
///
/// Per byte of a little-endian word, the high bit of `mask` is set when the
/// byte is below 0x20 (subtracting 0x20 borrows), at or above 0x7f (adding 1
/// reaches 0x80), or already has its high bit set. A carry or borrow only
/// leaves a byte that is itself flagged and only moves to higher bytes, so
/// the lowest flagged byte is exact.
pub(crate) fn printable_ascii_len(bytes: &[u8]) -> usize {
    const ONES: u64 = 0x0101_0101_0101_0101;
    const HIGH: u64 = 0x8080_8080_8080_8080;
    let (words, tail) = bytes.as_chunks::<8>();
    for (i, word) in words.iter().enumerate() {
        let w = u64::from_le_bytes(*word);
        let mask = ((w.wrapping_sub(0x20 * ONES) & !w) | w.wrapping_add(ONES) | w) & HIGH;
        if mask != 0 {
            return i * 8 + (mask.trailing_zeros() / 8) as usize;
        }
    }
    words.len() * 8
        + tail
            .iter()
            .take_while(|b| (0x20..=0x7e).contains(*b))
            .count()
}

/// Length of the leading run of `bytes` that holds none of `stops`, found a
/// word at a time like [`printable_ascii_len`].
///
/// Per stop, a byte of `w ^ stop` is zero exactly where `w` holds the stop,
/// and `(x - ONES) & !x & HIGH` flags zero bytes. A borrow only reaches the
/// bytes above a real zero, so each stop's lowest flag is exact, and so is
/// the lowest across all of them.
pub(crate) fn string_body_len(bytes: &[u8], stops: &[u8]) -> usize {
    const ONES: u64 = 0x0101_0101_0101_0101;
    const HIGH: u64 = 0x8080_8080_8080_8080;
    let (words, tail) = bytes.as_chunks::<8>();
    for (i, word) in words.iter().enumerate() {
        let w = u64::from_le_bytes(*word);
        let mask = stops.iter().fold(0, |m, &stop| {
            let x = w ^ (u64::from(stop) * ONES);
            m | (x.wrapping_sub(ONES) & !x & HIGH)
        });
        if mask != 0 {
            return i * 8 + (mask.trailing_zeros() / 8) as usize;
        }
    }
    words.len() * 8 + tail.iter().take_while(|b| !stops.contains(b)).count()
}

/// Bytes that end an OSC body: BEL, the ESC of an ST, or a CAN or SUB
/// abort.
const OSC_STOPS: &[u8] = &[0x07, 0x1b, 0x18, 0x1a];
/// Bytes that end a DCS, APC or ignored string body: the ESC of an ST, or a
/// CAN or SUB abort.
const STRING_STOPS: &[u8] = &[0x1b, 0x18, 0x1a];

/// The leading run of valid UTF-8 in the first [`UTF8_RUN_WINDOW`] bytes of
/// `bytes`, made only of non-ASCII scalars (every byte at or above 0x80), or
/// `None` when it is empty. It stops before the first ASCII byte and before a
/// malformed or incomplete sequence, which the byte-wise decoder then
/// handles; a sequence the window's edge cuts short starts the next call.
///
/// The window bounds the work per call, so a stream of rejected bytes costs
/// linear time overall instead of a rescan of the rest of the input per byte.
pub(crate) fn utf8_run(bytes: &[u8]) -> Option<&str> {
    let window = &bytes[..bytes.len().min(UTF8_RUN_WINDOW)];
    let high = window
        .iter()
        .position(|&b| b < 0x80)
        .unwrap_or(window.len());
    let text = window[..high].utf8_chunks().next()?.valid();
    (!text.is_empty()).then_some(text)
}

/// The most bytes [`utf8_run`] examines per call.
const UTF8_RUN_WINDOW: usize = 64;

/// Upper bound on the bytes buffered for a single OSC string. Real titles and
/// cwd URIs are far shorter; past this we keep consuming the string but stop
/// storing it.
const OSC_MAX: usize = 4096;

/// Upper bound on an OSC string carrying an iTerm2 inline image
/// (`OSC 1337 ; File=...:<base64>`), which is far larger than a title. Matched on
/// the `1337;File=` prefix so ordinary OSC strings keep the tight [`OSC_MAX`] cap.
const OSC_IMAGE_MAX: usize = 8 * 1024 * 1024;

/// Upper bound on an OSC 52 clipboard string (`OSC 52 ; <selection> ;
/// <base64>`). The generic [`OSC_MAX`] (4 KiB) silently truncated any copy
/// past ~3 KiB of decoded text — real terminals allow copying far more than a
/// window title's worth. Matched on the `52;` prefix, same pattern as the
/// image cap above.
const OSC_CLIPBOARD_MAX: usize = 1024 * 1024;

/// Upper bound on the bytes buffered for a single DCS string. Sixel images can
/// be large but are bounded here; past this we keep consuming but stop storing.
const DCS_MAX: usize = 4 * 1024 * 1024;

/// Upper bound on the bytes buffered for one CSI's parameters. ECMA-48 params
/// are short (the longest realistic SGR runs well under 100 bytes); past this
/// we keep consuming the sequence but stop storing, matching the OSC/DCS caps —
/// without it, `ESC [` followed by an endless digit stream grows unboundedly.
const CSI_PARAM_MAX: usize = 256;

/// Parameters a CSI holds inline before [`Params`] spills to the heap. Real
/// sequences carry at most a handful; a long DEC mode list is the exception.
const PARAMS_INLINE: usize = 16;

/// A CSI's positional parameters, where an absent or empty field is `None`.
/// Up to [`PARAMS_INLINE`] fields live inline as plain values with a
/// presence bit each (absent reads as 0), so building one never allocates;
/// a longer list spills every field to the heap.
struct Params {
    vals: [usize; PARAMS_INLINE],
    present: u16,
    len: usize,
    spill: Vec<Option<usize>>,
}

impl Params {
    /// No fields.
    const EMPTY: Self = Self {
        vals: [0; PARAMS_INLINE],
        present: 0,
        len: 0,
        spill: Vec::new(),
    };

    /// Split `buf` on `;` and parse each field as `str::parse::<usize>` would:
    /// empty, non-digit (such as a `:` sub-parameter) or overflowing is `None`.
    /// An empty `buf` has no fields.
    fn parse(buf: &[u8]) -> Self {
        let mut params = Self::EMPTY;
        if !buf.is_empty() {
            for field in buf.split(|&b| b == b';') {
                params.push(parse_field(field));
            }
        }
        params
    }

    /// Append the next field.
    #[inline(always)]
    fn push(&mut self, val: Option<usize>) {
        if self.len < PARAMS_INLINE {
            self.vals[self.len] = val.unwrap_or(0);
            self.present |= u16::from(val.is_some()) << self.len;
        } else {
            if self.len == PARAMS_INLINE {
                self.spill = (0..PARAMS_INLINE).map(|i| self.get(i)).collect();
            }
            self.spill.push(val);
        }
        self.len += 1;
    }

    /// Field `i`; `None` when it is absent, empty or past the end.
    fn get(&self, i: usize) -> Option<usize> {
        if self.len > PARAMS_INLINE {
            return self.spill.get(i).copied().flatten();
        }
        (i < self.len && self.present >> i & 1 == 1).then(|| self.vals[i])
    }

    /// The number of fields.
    fn len(&self) -> usize {
        self.len
    }

    /// Every field in order.
    fn iter(&self) -> impl Iterator<Item = Option<usize>> + '_ {
        (0..self.len).map(|i| self.get(i))
    }

    /// The fields as SGR codes, absent as 0, without copying; `None` once
    /// they spilled to the heap.
    fn codes(&self) -> Option<&[usize]> {
        (self.len <= PARAMS_INLINE).then(|| &self.vals[..self.len])
    }
}

/// One CSI parameter field as a decimal `usize`; `None` when it is empty,
/// holds a non-digit or overflows.
fn parse_field(field: &[u8]) -> Option<usize> {
    if field.is_empty() {
        return None;
    }
    field.iter().try_fold(0usize, |acc, &b| {
        let digit = b.wrapping_sub(b'0');
        if digit > 9 {
            return None;
        }
        acc.checked_mul(10)?.checked_add(usize::from(digit))
    })
}

/// Parse an SGR (`m`) sequence's parameter bytes into the flat parameter
/// list [`AnsiParser::apply_sgr`] consumes. Semicolon (`;`) always separates
/// independent SGR codes; colon (`:`) groups ECMA-48 sub-parameters within
/// *one* code. The two are ambiguous only for SGR 4 — `4;3` means
/// "underline, then italic" but `4:3` means "underline, curly style" — so
/// a colon-grouped `4:N` is encoded as a synthetic `4000 + N` sentinel that
/// `apply_sgr` decodes back into the style. Every other code's
/// colon-grouped sub-parameters (e.g. the `38:2:r:g:b` truecolor form) are
/// simply flattened, since `apply_sgr` already consumes the semicolon form
/// of those the same way, positionally.
fn parse_sgr_params(buf: &[u8]) -> Vec<usize> {
    if buf.is_empty() {
        return Vec::new();
    }
    let code = |field: &[u8]| parse_field(field).unwrap_or(0);
    let mut out = Vec::new();
    for field in buf.split(|&b| b == b';') {
        if field.contains(&b':') {
            let mut sub = field.split(|&b| b == b':').map(code);
            let base = sub.next().unwrap_or(0);
            if base == 4 {
                let style = sub.next().unwrap_or(1).min(5);
                out.push(4000 + style);
            } else {
                out.push(base);
                let rest: Vec<usize> = sub.collect();
                // T.416 direct color carries an optional colorspace id:
                // `38:2:<id>:r:g:b`. Drop the id so the flattened form
                // lines up with the semicolon layout `38;2;r;g;b`.
                if matches!(base, 38 | 48 | 58) && rest.first() == Some(&2) && rest.len() >= 5 {
                    out.push(2);
                    out.extend(&rest[2..]);
                } else {
                    out.extend(rest);
                }
            }
        } else {
            out.push(code(field));
        }
    }
    out
}

/// The frame of a CSI that [`scan_plain_csi`] found wholly inside one chunk.
struct PlainCsi {
    /// The private marker (`<`, `=`, `>`, `?`) that led the body, or 0.
    marker: u8,
    /// Where the parameter bytes start and end in the scanned slice.
    raw: std::ops::Range<usize>,
    /// The final byte.
    cmd: u8,
}

/// Scan and parse a plain CSI body at the start of `rest` (the bytes after
/// `ESC [`) in one pass: an optional leading private marker, parameter digits
/// and `;`, then a final byte. Each field accumulates as its digits go by and
/// lands in `params` as its `;` or the final byte passes, with the values
/// [`Params::parse`] gives for the same bytes. The final byte is at
/// `rest[raw.end]`.
///
/// `None` when the sequence carries anything else (a second or late marker,
/// `:`, an intermediate, a C0 control), is cut by the end of the chunk, or
/// holds more than [`CSI_PARAM_MAX`] parameter bytes: the byte-wise state
/// machine handles those, and `params` is then left partly filled.
/// Inlined so `params` stays in the caller's frame.
#[inline(always)]
fn scan_plain_csi(rest: &[u8], params: &mut Params) -> Option<PlainCsi> {
    let start = usize::from(matches!(rest.first(), Some(0x3c..=0x3f)));
    let marker = if start == 1 { rest[0] } else { 0 };
    let body = &rest[start..rest.len().min(start + CSI_PARAM_MAX + 1)];
    // The open field: its value so far, whether it has a digit, and whether
    // it still fits a `usize`.
    let (mut acc, mut digits, mut fits) = (0usize, false, true);
    for (i, &b) in body.iter().enumerate() {
        if b.is_ascii_digit() {
            match acc
                .checked_mul(10)
                .and_then(|v| v.checked_add(usize::from(b - b'0')))
            {
                Some(v) => acc = v,
                None => fits = false,
            }
            digits = true;
            continue;
        }
        let is_final = (0x40..=0x7e).contains(&b);
        if b != b';' && !is_final {
            return None;
        }
        // Every `;` closes a field, and so does the final byte unless the
        // body is empty (no fields at all).
        if !is_final || i > 0 {
            params.push((digits && fits).then_some(acc));
            (acc, digits, fits) = (0, false, true);
        }
        if is_final {
            return Some(PlainCsi {
                marker,
                raw: start..start + i,
                cmd: b,
            });
        }
    }
    None
}

impl Default for AnsiParser {
    fn default() -> Self {
        Self::new()
    }
}

impl AnsiParser {
    /// Create a parser in the ground state with default colors.
    pub fn new() -> Self {
        Self::with_theme(super::color::Theme::default())
    }

    /// Create a parser in the ground state whose palette — and every later
    /// reset of it — is seeded from `theme`. The initial pen uses the theme's
    /// default colors, so text drawn before any SGR lands in the right colors.
    pub fn with_theme(theme: super::color::Theme) -> Self {
        let palette = Palette::with_theme(theme);
        let pen = Pen::default_colors(palette.fg, palette.bg);
        Self {
            state: ParserState::Ground,
            pen,
            param_buffer: String::new(),
            csi_private: false,
            csi_marker: 0,
            csi_intermediate: 0,
            utf8_acc: 0,
            utf8_remaining: 0,
            utf8_min: 0,
            responses: Vec::new(),
            protected: false,
            osc_buffer: Vec::new(),
            dcs_buffer: Vec::new(),
            apc_buffer: Vec::new(),
            kitty: kitty::Transmission::default(),
            last_char: None,
            charsets: [Charset::Ascii; 4],
            gl: 0,
            charset_slot: 0,
            palette,
            saved: None,
            alt_entry: None,
            rendition_reset: false,
        }
    }

    /// Whether the next character would be written as after `SGR 0` with
    /// nothing else set: between sequences, with the reset rendition,
    /// US-ASCII in GL, unprotected. A client drawing over a passed-through
    /// screen can then put the rendition back exactly with `SGR 0`, and its
    /// bytes cannot land inside an unfinished escape or UTF-8 sequence.
    pub fn plain(&self) -> bool {
        self.state == ParserState::Ground
            && self.pen == Pen::default_colors(self.palette.fg, self.palette.bg)
            && !self.protected
            && self.charsets[self.gl] == Charset::Ascii
    }

    /// Whether the parser is between sequences: not inside an escape, control
    /// or string sequence, nor a UTF-8 character. Bytes a host adds to the
    /// stream here are read on their own, not as the rest of something
    /// unfinished.
    pub fn ground(&self) -> bool {
        self.state == ParserState::Ground
    }

    /// Drain the bytes the parser owes the host in reply to queries (DA1/DA2/
    /// DSR). Returns an empty vector when there is nothing to send. The driver
    /// calls this after `advance` and writes the result to the PTY master.
    pub fn take_responses(&mut self) -> Vec<u8> {
        std::mem::take(&mut self.responses)
    }

    /// Whether the rendition was reset since the last call: SGR 0 or an
    /// empty SGR, DECSTR, RIS, or DECRC with nothing saved, exactly as this
    /// parser applied them. A console host clears state that only a reset
    /// clears (conhost's gridlines) on it, without parsing SGR again.
    pub fn take_rendition_reset(&mut self) -> bool {
        std::mem::take(&mut self.rendition_reset)
    }

    /// The current SGR pen, the one the next printed character takes.
    pub fn pen_colors(&self) -> CellColors {
        self.pen.colors()
    }

    /// The live 256-entry palette as `0x00RRGGBB`, OSC 4 / 104 and theme
    /// changes included.
    pub fn palette(&self) -> &[u32; 256] {
        self.palette.colors()
    }

    /// Live theme switch (config reload). Returns the previous seed theme so
    /// the caller can remap the grid with [`Grid::retheme`].
    ///
    /// The live palette's dynamic state rides through: entries still at their
    /// old built-in value follow the new theme, while colors the child set
    /// itself (OSC 4/10/11/12) are kept — the child's choices outrank ours,
    /// exactly as they would have had the new theme been set at startup. The
    /// pen's and the saved pens' default and palette colours follow the new
    /// palette and their explicit ones are remapped, as [`Grid::retheme`]
    /// treats cells, so text typed next stays coherent.
    pub fn retheme(&mut self, new: super::color::Theme) -> super::color::Theme {
        let old = self.palette.seed();
        self.palette.retheme(&old, &new);
        self.pen = retheme_pen(self.pen, &old, &new, &self.palette);
        for pen in saved_pens(&mut self.saved, &mut self.alt_entry) {
            *pen = retheme_pen(*pen, &old, &new, &self.palette);
        }
        old
    }

    /// Feed a chunk of bytes, applying their effects to `g`. Parser state
    /// persists across calls, so escape sequences may straddle chunk boundaries.
    pub fn advance(&mut self, g: &mut Grid, bytes: &[u8]) {
        let mut i = 0;
        while i < bytes.len() {
            // Fast path: a run of printable ASCII in the ground state, with
            // ASCII in GL, goes to the grid in one call.
            if self.state == ParserState::Ground
                && (0x20..=0x7e).contains(&bytes[i])
                && self.charsets[self.gl] == Charset::Ascii
            {
                let run = printable_ascii_len(&bytes[i..]);
                g.put_ascii(&bytes[i..i + run], self.write_pen());
                self.last_char = Some(char::from(bytes[i + run - 1]));
                i += run;
                continue;
            }
            let b = bytes[i];
            i += 1;
            match self.state {
                // Fast path: a run of well-formed non-ASCII text goes to the
                // grid in one call. A malformed or chunk-split sequence goes
                // through the byte-wise decoder instead.
                ParserState::Ground if b >= 0xc2 => match utf8_run(&bytes[i - 1..]) {
                    Some(text) => {
                        g.put_text(text, self.write_pen());
                        self.last_char = text.chars().next_back();
                        i += text.len() - 1;
                    }
                    None => self.ground_byte(b, g),
                },
                ParserState::Ground => self.ground_byte(b, g),
                ParserState::Utf8 => {
                    if (0x80..=0xbf).contains(&b) {
                        // Valid continuation byte: fold in its 6 payload bits.
                        self.utf8_acc = (self.utf8_acc << 6) | (b as u32 & 0x3f);
                        self.utf8_remaining -= 1;
                        if self.utf8_remaining == 0 {
                            // `from_u32` rejects surrogates and > U+10FFFF; the
                            // minimum check rejects overlong encodings.
                            let ch = char::from_u32(self.utf8_acc)
                                .filter(|_| self.utf8_acc >= self.utf8_min)
                                .unwrap_or('\u{FFFD}');
                            g.put_char(ch, self.write_pen());
                            self.last_char = Some(ch);
                            self.state = ParserState::Ground;
                        }
                    } else {
                        // Truncated sequence: emit a replacement char, then
                        // reprocess this byte from the ground state.
                        g.put_char('\u{FFFD}', self.pen);
                        self.state = ParserState::Ground;
                        self.ground_byte(b, g);
                    }
                }
                ParserState::Esc => match b {
                    b'[' => {
                        self.param_buffer.clear();
                        self.csi_private = false;
                        self.csi_marker = 0;
                        self.csi_intermediate = 0;
                        // Fast path: a plain CSI wholly inside this chunk is
                        // parsed and dispatched in one step, with the same
                        // effects as the byte-wise `Csi` state.
                        let mut params = Params::EMPTY;
                        match scan_plain_csi(&bytes[i..], &mut params) {
                            Some(csi) => {
                                self.state = ParserState::Ground;
                                let raw = &bytes[i + csi.raw.start..i + csi.raw.end];
                                if csi.marker == 0 {
                                    self.dispatch_csi(csi.cmd, g, raw, &params);
                                } else {
                                    self.csi_marker = csi.marker;
                                    self.dispatch_private_csi(csi.cmd, g, raw, &params);
                                }
                                i += csi.raw.end + 1;
                            }
                            None => self.state = ParserState::Csi,
                        }
                    }
                    b']' => {
                        self.osc_buffer.clear();
                        self.state = ParserState::Osc;
                    }
                    // DECSC / DECRC: save and restore the cursor.
                    b'7' => {
                        self.save_cursor(g);
                        self.state = ParserState::Ground;
                    }
                    b'8' => {
                        self.restore_cursor(g);
                        self.state = ParserState::Ground;
                    }
                    // IND — index: down one line, scrolling at the region bottom.
                    b'D' => {
                        g.newline();
                        self.state = ParserState::Ground;
                    }
                    // NEL — next line: carriage return followed by an index.
                    b'E' => {
                        g.carriage_return();
                        g.newline();
                        self.state = ParserState::Ground;
                    }
                    // RI — reverse index: up one line, scrolling at the region top.
                    b'M' => {
                        g.reverse_index();
                        self.state = ParserState::Ground;
                    }
                    // HTS — set a tab stop at the current column.
                    b'H' => {
                        g.set_tab_stop();
                        self.state = ParserState::Ground;
                    }
                    // RIS — reset to initial state (full reset).
                    b'c' => {
                        let before = *self.palette.colors();
                        self.palette.reset();
                        self.reset_sgr();
                        self.protected = false;
                        // Sync the themed defaults *before* the grid refills
                        // its cells, so the blank screen lands in theme colors.
                        g.set_default_colors(self.palette.fg, self.palette.bg, self.palette.cursor);
                        g.reset();
                        g.push_program_status(super::grid::StatusSignal::Reset);
                        self.charsets = [Charset::Ascii; 4];
                        self.gl = 0;
                        (self.saved, self.alt_entry) = (None, None);
                        self.sync_palette(g, &before);
                        self.last_char = None;
                        self.state = ParserState::Ground;
                    }
                    // ESC # — the next byte selects the function (8 = DECALN).
                    b'#' => self.state = ParserState::EscHash,
                    // Charset designation: `ESC ( ) * +` choose the G0–G3 slot
                    // the next (final) byte designates into.
                    b'(' => {
                        self.charset_slot = 0;
                        self.state = ParserState::EscCharset;
                    }
                    b')' => {
                        self.charset_slot = 1;
                        self.state = ParserState::EscCharset;
                    }
                    b'*' => {
                        self.charset_slot = 2;
                        self.state = ParserState::EscCharset;
                    }
                    b'+' => {
                        self.charset_slot = 3;
                        self.state = ParserState::EscCharset;
                    }
                    // DECKPAM / DECKPNM — application / numeric keypad mode.
                    // Tracked for the windowed front-end's key encoder and
                    // relayed to the host, which does the real keypad encoding
                    // in TUI mode (same split as DECCKM).
                    b'=' | b'>' => {
                        g.app_keypad = b == b'=';
                        g.host_out.push(0x1b);
                        g.host_out.push(b);
                        self.state = ParserState::Ground;
                    }
                    // DCS (`ESC P`) is buffered so a Sixel image can be decoded
                    // at ST (see `finish_dcs`); other DCS types are discarded.
                    // SOS (`X`), PM (`^`), and APC (`_`, e.g. Kitty graphics) are
                    // consumed opaquely so they don't leak as printed text.
                    b'P' => {
                        self.dcs_buffer.clear();
                        self.state = ParserState::Dcs;
                    }
                    b'_' => {
                        self.apc_buffer.clear();
                        self.state = ParserState::Apc;
                    }
                    b'X' | b'^' => self.state = ParserState::StrSink,
                    // Any other ESC X sequence is a single byte we don't model;
                    // consuming b returns us to ground without leaking it.
                    _ => self.state = ParserState::Ground,
                },
                ParserState::Csi => match b {
                    // Parameter bytes, bounded (a hostile unterminated CSI must
                    // not grow the buffer without limit). `:` (ECMA-48
                    // sub-parameter separator) is only meaningful to SGR (see
                    // `parse_sgr_params`); every other command's `Params::parse`
                    // never sees a field containing one in practice, so
                    // collecting it here unconditionally is harmless.
                    b'0'..=b'9' | b';' | b':' => {
                        if self.param_buffer.len() < CSI_PARAM_MAX {
                            self.param_buffer.push(b as char);
                        }
                    }
                    // Private markers (`<`, `=`, `>`, `?`): flag, remember which,
                    // and keep collecting.
                    0x3c..=0x3f => {
                        self.csi_private = true;
                        self.csi_marker = b;
                    }
                    // Intermediate bytes (space..`/`): remembered (the last one
                    // is enough to tell DECSTR `CSI ! p` from a bare `CSI p`).
                    0x20..=0x2f => self.csi_intermediate = b,
                    // Final byte: dispatch and reset. Private sequences (with a
                    // `?`/`<`/`=`/`>` marker) go to their own handler.
                    0x40..=0x7e => {
                        if self.csi_private {
                            self.handle_private_csi(b, g);
                        } else {
                            self.handle_csi(b, g);
                        }
                        self.state = ParserState::Ground;
                        self.param_buffer.clear();
                        self.csi_private = false;
                    }
                    // CAN / SUB cancel the sequence.
                    0x18 | 0x1a => {
                        self.state = ParserState::Ground;
                        self.param_buffer.clear();
                        self.csi_private = false;
                    }
                    // ESC starts a fresh escape sequence.
                    0x1b => {
                        self.state = ParserState::Esc;
                        self.param_buffer.clear();
                        self.csi_private = false;
                    }
                    // Other C0 controls execute in place; the CSI continues
                    // (VT500 parser semantics) so its parameters are preserved.
                    0x00..=0x17 | 0x19 | 0x1c..=0x1f => {
                        self.ground_byte(b, g);
                        self.state = ParserState::Csi;
                    }
                    // DEL is ignored inside a CSI; any other byte aborts.
                    _ => {
                        if b != 0x7f {
                            self.state = ParserState::Ground;
                            self.param_buffer.clear();
                            self.csi_private = false;
                        }
                    }
                },
                ParserState::Osc => match b {
                    0x07 => {
                        // BEL terminator: act on the collected string.
                        self.finish_osc(g);
                        self.state = ParserState::Ground;
                    }
                    0x1b => self.state = ParserState::OscEsc, // possible ST (ESC \)
                    0x18 | 0x1a => {
                        // CAN / SUB abort the string with no action.
                        self.osc_buffer.clear();
                        self.state = ParserState::Ground;
                    }
                    // Fast path: the body up to the next terminator is
                    // collected in one step.
                    _ => i += self.string_body(&bytes[i - 1..]) - 1,
                },
                ParserState::OscEsc => {
                    // Whether or not this is the `\` of an ST, the OSC string is
                    // over; act on it and return to ground, unless CAN / SUB
                    // abort it.
                    match b {
                        0x18 | 0x1a => self.osc_buffer.clear(),
                        _ => self.finish_osc(g),
                    }
                    self.state = ParserState::Ground;
                }
                ParserState::EscCharset => {
                    // The final byte designates a charset into the slot chosen
                    // by the `( ) * +` intermediate; `0` is DEC line-drawing.
                    self.charsets[self.charset_slot] = Charset::from_designator(b);
                    self.state = ParserState::Ground;
                }
                ParserState::EscHash => {
                    // `ESC # 8` is DECALN (screen-alignment fill); `ESC # 3/4/5/6`
                    // set the current line's size (DECDHL top/bottom, DECDWL,
                    // DECSWL). Anything else is consumed without effect.
                    match b {
                        b'8' => g.fill_alignment(),
                        b'3' => g.set_line_attr(LineAttr::DoubleTop),
                        b'4' => g.set_line_attr(LineAttr::DoubleBottom),
                        b'5' => g.set_line_attr(LineAttr::Single),
                        b'6' => g.set_line_attr(LineAttr::DoubleWidth),
                        _ => {}
                    }
                    self.state = ParserState::Ground;
                }
                ParserState::StrSink => match b {
                    0x1b => self.state = ParserState::StrSinkEsc, // possible ST (ESC \)
                    0x18 | 0x1a => self.state = ParserState::Ground, // CAN / SUB abort
                    _ => i += self.string_body(&bytes[i - 1..]) - 1, // skip the body
                },
                ParserState::StrSinkEsc => {
                    // Whether or not this is the `\` of an ST, the string is
                    // over; drop the byte and return to ground.
                    self.state = ParserState::Ground;
                }
                ParserState::Dcs => match b {
                    0x1b => self.state = ParserState::DcsEsc, // possible ST (ESC \)
                    0x18 | 0x1a => {
                        // CAN / SUB abort the string with no action.
                        self.dcs_buffer.clear();
                        self.state = ParserState::Ground;
                    }
                    _ => i += self.string_body(&bytes[i - 1..]) - 1,
                },
                ParserState::DcsEsc => {
                    // The DCS string is over (ST or otherwise); act on it,
                    // unless CAN / SUB abort it.
                    match b {
                        0x18 | 0x1a => self.dcs_buffer.clear(),
                        _ => self.finish_dcs(g),
                    }
                    self.state = ParserState::Ground;
                }
                ParserState::Apc => match b {
                    0x1b => self.state = ParserState::ApcEsc, // possible ST (ESC \)
                    0x18 | 0x1a => {
                        // CAN / SUB abort the string with no action.
                        self.apc_buffer.clear();
                        self.state = ParserState::Ground;
                    }
                    _ => i += self.string_body(&bytes[i - 1..]) - 1,
                },
                ParserState::ApcEsc => {
                    // The APC string is over (ST or otherwise); act on it,
                    // unless CAN / SUB abort it.
                    match b {
                        0x18 | 0x1a => self.apc_buffer.clear(),
                        _ => self.finish_apc(g),
                    }
                    self.state = ParserState::Ground;
                }
            }
        }
        // Between batches nothing outside the grid's cells holds a style id.
        g.sweep_styles();
    }

    /// In a string body state, take the leading run of `bytes` that holds no
    /// terminator into the state's buffer, within its cap, and return its
    /// length. `bytes` starts with a body byte, so the run is never empty.
    fn string_body(&mut self, bytes: &[u8]) -> usize {
        let (stops, buf, cap) = match self.state {
            ParserState::Osc => (OSC_STOPS, &mut self.osc_buffer, OSC_MAX),
            ParserState::Dcs => (STRING_STOPS, &mut self.dcs_buffer, DCS_MAX),
            ParserState::Apc => (STRING_STOPS, &mut self.apc_buffer, DCS_MAX),
            ParserState::StrSink => (STRING_STOPS, &mut Vec::new(), 0),
            _ => return 1,
        };
        let run = string_body_len(bytes, stops).max(1);
        let body = &bytes[..run];
        let fill = |buf: &mut Vec<u8>, cap: usize, from: usize| {
            let take = cap.saturating_sub(buf.len()).min(body.len() - from);
            buf.extend_from_slice(&body[from..from + take]);
            from + take
        };
        let used = fill(buf, cap, 0);
        // Past `OSC_MAX` only an image or clipboard OSC keeps collecting; by
        // then its prefix is in the buffer.
        if self.state == ParserState::Osc && used < run {
            let cap = if buf.starts_with(b"1337;File=") {
                OSC_IMAGE_MAX
            } else if buf.starts_with(b"52;") {
                OSC_CLIPBOARD_MAX
            } else {
                OSC_MAX
            };
            fill(buf, cap, used);
        }
        run
    }

    /// Finalize a collected DCS string. If it's a Sixel (`<params> q <data>`),
    /// decode it and render it into the grid as half-block cells; other DCS
    /// types are ignored. Clears the buffer either way.
    fn finish_dcs(&mut self, g: &mut Grid) {
        // XTGETTCAP (`DCS + q <hex>;... ST`): answer terminfo capability queries.
        // The `+` intermediate distinguishes it from Sixel (`<params> q <data>`).
        if self.dcs_buffer.starts_with(b"+q") {
            self.answer_xtgettcap();
            self.dcs_buffer.clear();
            return;
        }
        // DECRQSS (`DCS $ q <request> ST`): report a control function's
        // current setting. The `$` intermediate distinguishes it from Sixel.
        if self.dcs_buffer.starts_with(b"$q") {
            self.answer_decrqss(g);
            self.dcs_buffer.clear();
            return;
        }
        let mut i = 0;
        // Skip the Sixel parameter bytes (digits and `;`) to the final byte,
        // which for Sixel is `q`.
        while i < self.dcs_buffer.len()
            && (self.dcs_buffer[i].is_ascii_digit() || self.dcs_buffer[i] == b';')
        {
            i += 1;
        }
        if self.dcs_buffer.get(i) == Some(&b'q') {
            let img = sixel::decode(&self.dcs_buffer[i + 1..]);
            g.render_sixel(&img);
        }
        self.dcs_buffer.clear();
    }

    /// Answer an XTGETTCAP query (`DCS + q <hex>;... ST`). For each `;`-separated
    /// hex-encoded capability name, reply `DCS 1 + r <name>=<value> ST` for a
    /// string/number cap, `DCS 1 + r <name> ST` for a boolean, or `DCS 0 + r
    /// <name> ST` for one we don't advertise. The requested name is echoed back
    /// verbatim; values are hex-encoded. The advertised set mirrors the shipped
    /// `extra/rusty_term.terminfo` (xterm-256color core + the `Tc` truecolor flag).
    fn answer_xtgettcap(&mut self) {
        // `starts_with(b"+q")` guarantees at least two bytes, so `[2..]` is safe.
        for name in self.dcs_buffer[2..].split(|&b| b == b';') {
            if name.is_empty() {
                continue;
            }
            match hex_decode(name).as_deref().and_then(lookup_cap) {
                Some(Cap::Bool) => {
                    self.responses.extend_from_slice(b"\x1bP1+r");
                    self.responses.extend_from_slice(name);
                    self.responses.extend_from_slice(b"\x1b\\");
                }
                Some(Cap::Str(val)) => {
                    self.responses.extend_from_slice(b"\x1bP1+r");
                    self.responses.extend_from_slice(name);
                    self.responses.push(b'=');
                    push_hex(&mut self.responses, val.as_bytes());
                    self.responses.extend_from_slice(b"\x1b\\");
                }
                None => {
                    self.responses.extend_from_slice(b"\x1bP0+r");
                    self.responses.extend_from_slice(name);
                    self.responses.extend_from_slice(b"\x1b\\");
                }
            }
        }
    }

    /// Answer a DECRQSS request (`DCS $ q <request> ST`) with a DECRPSS report:
    /// `DCS 1 $ r <setting><request> ST` for a control function whose setting
    /// this terminal tracks, `DCS 0 $ r ST` for anything else (`1` = valid is
    /// xterm's convention, inverting the original — historically backwards —
    /// DEC documentation; every modern client follows xterm). Supported
    /// requests: `m` (SGR — the current pen), `r` (DECSTBM scrolling region),
    /// and `SP q` (DECSCUSR cursor style).
    fn answer_decrqss(&mut self, g: &Grid) {
        let payload = match &self.dcs_buffer[2..] {
            b"m" => Some(self.pen_sgr_params()),
            b"\"q" => Some(format!("{}\"q", if self.protected { 1 } else { 0 })),
            b"r" => Some(format!("{};{}r", g.scroll_top + 1, g.scroll_bottom + 1)),
            b" q" => {
                let ps = match (g.cursor_shape, g.cursor_blink) {
                    (CursorShape::Block, true) => 1,
                    (CursorShape::Block, false) => 2,
                    (CursorShape::Underline, true) => 3,
                    (CursorShape::Underline, false) => 4,
                    (CursorShape::Bar, true) => 5,
                    (CursorShape::Bar, false) => 6,
                };
                Some(format!("{ps} q"))
            }
            _ => None,
        };
        match payload {
            Some(p) => {
                self.responses.extend_from_slice(b"\x1bP1$r");
                self.responses.extend_from_slice(p.as_bytes());
                self.responses.extend_from_slice(b"\x1b\\");
            }
            None => self.responses.extend_from_slice(b"\x1bP0$r\x1b\\"),
        }
    }

    /// Serialize the parser's current pen as SGR parameters for DECRQSS `m`
    /// (leading `0` reset, then each set attribute, then truecolor fg/bg/
    /// underline parameters for each explicit colour),
    /// ending with the `m` final byte.
    fn pen_sgr_params(&self) -> String {
        use std::fmt::Write as _;
        let mut s = String::from("0");
        for (bit, code) in [
            (ATTR_BOLD, 1),
            (ATTR_DIM, 2),
            (ATTR_ITALIC, 3),
            (ATTR_BLINK, 5),
            (ATTR_REVERSE, 7),
            (ATTR_HIDDEN, 8),
            (ATTR_STRIKE, 9),
            (ATTR_OVERLINE, 53),
        ] {
            if self.pen.attrs & bit != 0 {
                let _ = write!(s, ";{code}");
            }
        }
        if self.pen.attrs & ATTR_UNDERLINE != 0 {
            let style = match UnderlineStyle::from_attrs(self.pen.attrs) {
                UnderlineStyle::Straight => 1,
                UnderlineStyle::Double => 2,
                UnderlineStyle::Curly => 3,
                UnderlineStyle::Dotted => 4,
                UnderlineStyle::Dashed => 5,
            };
            let _ = write!(s, ";4:{style}");
        }
        let rgb = |c: u32| ((c >> 16) & 0xFF, (c >> 8) & 0xFF, c & 0xFF);
        if !self.pen.fg_is_default() {
            let (r, g, b) = rgb(self.pen.fg);
            let _ = write!(s, ";38;2;{r};{g};{b}");
        }
        if !self.pen.bg_is_default() {
            let (r, g, b) = rgb(self.pen.bg);
            let _ = write!(s, ";48;2;{r};{g};{b}");
        }
        if self.pen.attrs & ATTR_UNDERLINE_COLOR != 0 {
            let (r, g, b) = rgb(self.pen.underline_color);
            let _ = write!(s, ";58;2;{r};{g};{b}");
        }
        s.push('m');
        s
    }

    /// Finalize a collected APC string. Kitty graphics commands begin with `G`;
    /// hand those to the Kitty decoder (which may render an image and queue a
    /// response). Other APC strings are ignored. Clears the buffer either way.
    fn finish_apc(&mut self, g: &mut Grid) {
        if self.apc_buffer.first() == Some(&b'G') {
            kitty::feed(&mut self.kitty, &self.apc_buffer, g, &mut self.responses);
        }
        self.apc_buffer.clear();
    }

    /// Act on a completed OSC string. The L13 structured channel claims its
    /// private OSC code (`OSC 5379 ; …`); everything else goes to [`osc::dispatch`].
    fn finish_osc(&mut self, g: &mut Grid) {
        #[cfg(feature = "l13")]
        if let Some(payload) = self.osc_buffer.strip_prefix(rusty_term_l13::OSC_PREFIX) {
            rusty_term_l13::handle(payload, g, &mut self.responses);
            return;
        }
        let before = *self.palette.colors();
        osc::dispatch(
            &self.osc_buffer,
            g,
            &mut self.palette,
            &mut self.responses,
            &mut self.pen,
        );
        self.sync_palette(g, &before);
    }

    /// After the indexed colours may have changed from `before` (OSC 4,
    /// OSC 104, RIS, DECSTR): recolour the pens and every cell drawn in a
    /// changed entry, then re-sync the erase fill, which OSC 10/11 can also
    /// move.
    fn sync_palette(&mut self, g: &mut Grid, before: &[u32; 256]) {
        if self.palette.colors() != before {
            self.pen = resolve_pen(self.pen, &self.palette);
            for pen in saved_pens(&mut self.saved, &mut self.alt_entry) {
                *pen = resolve_pen(*pen, &self.palette);
            }
            g.repaint(|n| self.palette.index(usize::from(n)));
        }
        self.sync_erase_bg(g);
    }

    /// The pen cells are actually written with: the SGR pen plus the
    /// DECSCA protection bit when set.
    fn write_pen(&self) -> Pen {
        let mut p = self.pen;
        if self.protected {
            p.attrs |= ATTR_PROTECTED;
        }
        p
    }

    /// Handle a single byte while in the ground state: C0 controls, printable
    /// ASCII, and the lead byte of a UTF-8 code point (which transitions into
    /// [`ParserState::Utf8`]).
    fn ground_byte(&mut self, b: u8, g: &mut Grid) {
        match b {
            0x1b => self.state = ParserState::Esc,
            // BEL — flag the ring for the windowed front-end (attention
            // request + tab badge) and relay the byte so a TUI-mode host
            // terminal rings its own bell.
            0x07 => {
                g.bell = true;
                g.host_out.push(0x07);
            }
            0x08 => {
                g.cursor.0 = g.cursor.0.saturating_sub(1); // backspace
                self.last_char = None;
            }
            b'\n' => {
                // LNM (ANSI mode 20): reset (the default) means a bare LF
                // only moves down; set additionally returns to column 0.
                if g.line_feed_new_line {
                    g.carriage_return();
                }
                g.newline();
                self.last_char = None;
            }
            b'\r' => {
                g.carriage_return();
                self.last_char = None;
            }
            b'\t' => {
                // Advance to the next tab stop (non-destructive), clamped at the
                // right margin so we never wrap/scroll on a tab.
                g.tab_forward(1);
                self.last_char = None;
            }
            // SO / SI — locking shifts selecting G1 / G0 into GL. ncurses
            // toggles these around line-drawing runs (`smacs` / `rmacs`).
            0x0e => self.gl = 1,
            0x0f => self.gl = 0,
            0x20..=0x7e => {
                let ch = self.charsets[self.gl].map(b);
                g.put_char(ch, self.write_pen());
                self.last_char = Some(ch);
            }
            // UTF-8 lead bytes: stash the payload bits and how many continuation
            // bytes to expect. (0xC0/0xC1 are always overlong, hence excluded.)
            0xc2..=0xdf => {
                self.utf8_acc = (b as u32) & 0x1f;
                self.utf8_remaining = 1;
                self.utf8_min = 0x80;
                self.state = ParserState::Utf8;
            }
            0xe0..=0xef => {
                self.utf8_acc = (b as u32) & 0x0f;
                self.utf8_remaining = 2;
                self.utf8_min = 0x800;
                self.state = ParserState::Utf8;
            }
            0xf0..=0xf4 => {
                self.utf8_acc = (b as u32) & 0x07;
                self.utf8_remaining = 3;
                self.utf8_min = 0x10000;
                self.state = ParserState::Utf8;
            }
            // Stray continuation or otherwise invalid lead byte.
            0x80..=0xbf | 0xc0..=0xc1 | 0xf5..=0xff => {
                g.put_char('\u{FFFD}', self.pen);
            }
            // Other C0 controls are ignored.
            _ => {}
        }
    }

    /// Handle a private CSI sequence (one carrying a `?`/`<`/`=`/`>` marker).
    ///
    /// Alternate-screen DEC modes are acted upon internally, as is
    /// synchronized output (`2026`, [`Grid::set_sync_output`]). Input-generating
    /// modes (mouse, focus, bracketed paste, and the Kitty keyboard / xterm
    /// modifyOtherKeys protocols) are *relayed* to the host terminal so it
    /// produces the corresponding input — see [`is_host_input_mode`].
    /// Modes the grid keeps (cursor visibility `25`, autowrap `7`, origin `6`,
    /// …) set grid state; everything else is consumed and ignored so it never
    /// leaks as text.
    fn handle_private_csi(&mut self, cmd: u8, g: &mut Grid) {
        // Lent out for the dispatch and handed back, so its capacity is kept.
        let raw = std::mem::take(&mut self.param_buffer);
        let params = Params::parse(raw.as_bytes());
        self.dispatch_private_csi(cmd, g, raw.as_bytes(), &params);
        self.param_buffer = raw;
    }

    /// Act on a completed private-marker CSI given its final byte, its raw
    /// parameter bytes and their parsed [`Params`].
    fn dispatch_private_csi(&mut self, cmd: u8, g: &mut Grid, raw: &[u8], params: &Params) {
        // DA2 (Secondary Device Attributes): `CSI > c`. Reply with a terminal
        // type (0), a firmware "version", and a ROM cartridge field (0) — the
        // values are conventional; programs care that an answer arrives.
        if self.csi_marker == b'>' && cmd == b'c' {
            self.responses.extend_from_slice(b"\x1b[>0;1;0c");
            return;
        }
        // XTVERSION (`CSI > q`): report terminal name + version in xterm's
        // `DCS > | <name>(<version>) ST` form. Feature-detection probes read it.
        if self.csi_marker == b'>' && cmd == b'q' {
            self.responses.extend_from_slice(
                concat!("\x1bP>|rusty_term(", env!("CARGO_PKG_VERSION"), ")\x1b\\").as_bytes(),
            );
            return;
        }
        // DA3 (Tertiary Device Attributes): `CSI = c`. Reply with the xterm-style
        // `DCS ! | <unit id> ST`; the id is a conventional all-zero site code.
        if self.csi_marker == b'=' && cmd == b'c' {
            self.responses.extend_from_slice(b"\x1bP!|00000000\x1b\\");
            return;
        }
        // Kitty keyboard protocol (`CSI > flags u` push, `= flags ; mode u` set,
        // `< n u` pop, `? u` query) and the xterm key-modifier resources /
        // modifyOtherKeys (`CSI > Pp ; Pv m`) are input-generating, so in TUI
        // mode they're relayed verbatim to the host, which does the real key
        // encoding. The Kitty forms are *also* applied to `Grid`'s own
        // enhancement-flag stack (`push_kitty_flags`/etc.), which the windowed
        // front-end's native key encoder (`gui/input.rs`) reads directly since
        // it has no host to relay to. A query (`? u`) is answered locally from
        // that tracked state too — the one case where TUI mode could in
        // principle see a reply both from us and (redundantly) relayed back
        // from a kitty-protocol-aware host; harmless duplication in practice
        // since a well-formed `CSI ? flags u` reply is idempotent to parse.
        let kitty_keyboard = cmd == b'u' && matches!(self.csi_marker, b'>' | b'<' | b'=' | b'?');
        let modify_keys = cmd == b'm' && self.csi_marker == b'>';
        if kitty_keyboard || modify_keys {
            g.host_out.push(0x1b);
            g.host_out.push(b'[');
            g.host_out.push(self.csi_marker);
            g.host_out.extend_from_slice(raw);
            g.host_out.push(cmd);
            if kitty_keyboard {
                let p = |i: usize, default: usize| params.get(i).unwrap_or(default);
                match self.csi_marker {
                    b'>' => g.push_kitty_flags(p(0, 0) as u8),
                    b'<' => g.pop_kitty_flags(p(0, 1)),
                    b'=' => g.set_kitty_flags(p(0, 0) as u8, p(1, 1) as u8),
                    b'?' => {
                        let flags = g.kitty_keyboard_flags();
                        self.responses
                            .extend_from_slice(format!("\x1b[?{flags}u").as_bytes());
                    }
                    _ => {}
                }
            }
            return;
        }
        // DECRQM (`CSI ? Ps $ p`) — report whether DEC private mode `Ps` is
        // set/reset, answered with a DECRPM (`CSI ? Ps ; Pv $ y`).
        if self.csi_marker == b'?' && self.csi_intermediate == b'$' && cmd == b'p' {
            let mode = params.get(0).unwrap_or(0);
            self.report_dec_mode(g, mode);
            return;
        }
        // Private-form DSR (`CSI ? Ps n`): ?996n (Contour dark/light
        // extension) reports the current color-scheme preference as
        // `CSI ? 997 ; 1|2 n` (1 dark, 2 light), derived from the live
        // default background's luminance; ?6n (DECXCPR, extended cursor
        // position report) answers with the private-marker CPR form
        // (`CSI ? row ; col ; page R`) — without this, a program that probed
        // with the private form (rather than plain `CSI 6 n`, also handled
        // below) would block forever waiting for a reply that never came.
        // Other private DSR requests are silently ignored rather than
        // answered with something we'd have to make up.
        if self.csi_marker == b'?' && cmd == b'n' {
            let param = params.get(0).unwrap_or(0);
            match param {
                996 => self.responses.extend_from_slice(&g.color_scheme_report()),
                6 => {
                    let (cx, cy) = g.report_cursor();
                    self.responses
                        .extend_from_slice(format!("\x1b[?{};{};1R", cy + 1, cx + 1).as_bytes());
                }
                _ => {}
            }
            return;
        }
        // XTSMGRAPHICS (`CSI ? Pi ; Pa ; Pv S`) — query/set graphics
        // attributes. Sixel-emitting apps (notcurses, chafa, img2sixel) probe
        // this before choosing an output strategy; silence makes them fall
        // back to conservative defaults.
        if self.csi_marker == b'?' && cmd == b'S' {
            self.answer_xtsmgraphics(params);
            return;
        }
        // DECSED / DECSEL (`CSI ? Ps J` / `CSI ? Ps K`) — selective erase:
        // like ED/EL, but cells written under DECSCA protection survive.
        if self.csi_marker == b'?' && (cmd == b'J' || cmd == b'K') {
            let mode = params.get(0).unwrap_or(0);
            if cmd == b'J' {
                g.selective_erase_display(mode);
            } else {
                g.selective_erase_line(mode);
            }
            return;
        }
        // Only DEC-private (`?`) set/reset (`h`/`l`) sequences are actionable
        // here; other private forms are consumed without effect.
        if self.csi_marker != b'?' || (cmd != b'h' && cmd != b'l') {
            return;
        }
        let set = cmd == b'h';
        for param in params.iter().flatten() {
            if let Some(mode) = alt_mode(param) {
                // 47 / 1047 / 1049 select the alternate screen buffer; the mode
                // governs cursor save/restore (only 1049). The leave path uses
                // the mode stashed on entry, so the reset value doesn't matter.
                // The rendition follows the cursor through the same stash.
                if set {
                    if mode == super::grid::AltMode::Dec1049 && !g.in_alt_screen() {
                        self.alt_entry = Some(AltEntry {
                            state: self.state(),
                            register: self.saved,
                        });
                    }
                    g.enter_alt_screen(mode);
                } else {
                    let entered = g.alt_mode();
                    g.leave_alt_screen();
                    let entry = self.alt_entry.take();
                    if let (Some(super::grid::AltMode::Dec1049), Some(entry)) = (entered, entry) {
                        self.apply_state(g, Some(entry.state));
                        self.saved = entry.register;
                    }
                }
            } else if is_host_input_mode(param) {
                // Relay verbatim to the host terminal so it starts/stops
                // generating mouse/focus/paste input, which flows through our
                // stdin back to the child. Queued on host_out, drained by the
                // renderer each frame (same channel as OSC 52 clipboard).
                g.host_out.extend_from_slice(b"\x1b[?");
                g.host_out.extend_from_slice(param.to_string().as_bytes());
                g.host_out.push(if set { b'h' } else { b'l' });
                // Also record state the windowed front-end needs: it has no
                // host to relay to and must wrap pastes / encode mouse events
                // itself. (TUI mode relays above and never reads these.)
                match param {
                    1 => g.app_cursor_keys = set,
                    66 => g.app_keypad = set, // DECNKM — same state as ESC = / ESC >
                    1004 => g.focus_reporting = set,
                    2031 => g.report_color_scheme = set,
                    9001 => g.win32_input = set,
                    1007 => g.alt_scroll = set,
                    2004 => g.bracketed_paste = set,
                    1000 | 1002 | 1003 => {
                        g.mouse_modes.base = if set {
                            param
                        } else if g.mouse_modes.base == param {
                            0
                        } else {
                            g.mouse_modes.base
                        };
                    }
                    1005 | 1006 | 1015 | 1016 => {
                        let bit: u8 = match param {
                            1005 => 1,
                            1006 => 2,
                            1015 => 4,
                            _ => 8, // 1016
                        };
                        if set {
                            g.mouse_modes.extended |= bit;
                        } else {
                            g.mouse_modes.extended &= !bit;
                        }
                    }
                    _ => {}
                }
            } else if param == 25 {
                // DECTCEM — text cursor enable. The renderer reads this to show
                // or hide the host cursor; not relayed (we own the host cursor).
                g.cursor_visible = set;
            } else if param == 7 {
                // DECAWM — autowrap mode.
                g.autowrap = set;
            } else if param == 6 {
                // DECOM — origin mode; toggling it homes the cursor.
                g.set_origin_mode(set);
            } else if param == 69 {
                // DECLRMM — left/right margin mode. Disabling resets the
                // margins to the full width (xterm behavior).
                g.lr_margin_mode = set;
                if !set {
                    g.left_margin = 0;
                    g.right_margin = g.cols.saturating_sub(1);
                }
            } else if param == 2501 {
                // Terminal-WG bidi: paragraph-direction autodetection
                // (default on; off = the SCP-fixed direction applies).
                g.bidi_autodetect = set;
            } else if param == 40 {
                // Allow DECCOLM. Default off; nothing to undo when it is
                // reset, since DECCOLM never resizes the grid.
                g.allow_deccolm = set;
            } else if param == 3 {
                // DECCOLM: ignored unless mode 40 allows it, and then only
                // its side effects run (see Grid::deccolm).
                if g.allow_deccolm {
                    g.deccolm(set);
                }
            } else if param == 2027 {
                // Grapheme clustering: off = wcwidth widths per code point
                // (what apps assume), on = one cell per UAX #29 grapheme.
                g.grapheme_clustering = set;
            } else if param == 2026 {
                // Synchronized output: suppress render-loop wakeups until the
                // matching reset (or a timeout) so a multi-write frame update
                // never paints half-drawn. See Grid::sync_output_active.
                g.set_sync_output(set);
            }
        }
    }

    /// Answer an XTSMGRAPHICS query (`CSI ? Pi ; Pa ; Pv S`) with
    /// `CSI ? Pi ; Ps ; Pv S`: `Ps` is `0` success, `1` error in `Pi`, `2`
    /// error in `Pa`, `3` failure. Item 1 (color registers) and item 2
    /// (Sixel geometry) answer with this terminal's fixed limits — the Sixel
    /// decoder's register table and per-axis dimension cap aren't
    /// runtime-adjustable, so a "set"/"reset" action succeeds by reporting
    /// the actual (unchanged) values, same as a read. Item 3 (ReGIS) is not
    /// implemented and reports an item error.
    fn answer_xtsmgraphics(&mut self, params: &Params) {
        let p = |i: usize| params.get(i).unwrap_or(0);
        let (item, action) = (p(0), p(1));
        let reply = match (item, action) {
            (1, 1..=4) => "\x1b[?1;0;256S".to_string(),
            (2, 1..=4) => {
                format!("\x1b[?2;0;{0};{0}S", sixel::MAX_DIM)
            }
            (1 | 2, _) => format!("\x1b[?{item};2S"),
            _ => format!("\x1b[?{item};1S"),
        };
        self.responses.extend_from_slice(reply.as_bytes());
    }

    /// Answer a DEC private DECRQM query (`CSI ? Ps $ p`) with a DECRPM report
    /// (`CSI ? Ps ; Pv $ y`). `Pv` is `1` set, `2` reset, or `0` "not
    /// recognized" — used honestly for modes this terminal doesn't track
    /// state for itself, rather than guessing. Never reports the "permanently
    /// set/reset" `3`/`4` forms — nothing here is locked.
    fn report_dec_mode(&mut self, g: &mut Grid, mode: usize) {
        let set = match mode {
            1 => g.app_cursor_keys,
            6 => g.origin_mode,
            66 => g.app_keypad,
            69 => g.lr_margin_mode,
            1004 => g.focus_reporting,
            2031 => g.report_color_scheme,
            9001 => g.win32_input,
            2501 => g.bidi_autodetect,
            7 => g.autowrap,
            25 => g.cursor_visible,
            47 | 1047 | 1049 => g.in_alt_screen(),
            1000 | 1002 | 1003 => g.mouse_modes.base == mode,
            1005 => g.mouse_modes.extended & 1 != 0,
            1006 => g.mouse_modes.extended & 2 != 0,
            1015 => g.mouse_modes.extended & 4 != 0,
            1016 => g.mouse_modes.extended & 8 != 0,
            1007 => g.alt_scroll,
            2004 => g.bracketed_paste,
            2026 => g.sync_output_active(),
            2027 => g.grapheme_clustering,
            3 => g.column_mode_132,
            40 => g.allow_deccolm,
            _ => {
                self.responses
                    .extend_from_slice(format!("\x1b[?{mode};0$y").as_bytes());
                return;
            }
        };
        let status = if set { 1 } else { 2 };
        self.responses
            .extend_from_slice(format!("\x1b[?{mode};{status}$y").as_bytes());
    }

    /// Answer an ANSI (non-private) DECRQM query (`CSI Ps $ p`) with a DECRPM
    /// report (`CSI Ps ; Pv $ y`). See [`Self::report_dec_mode`] for `Pv`.
    fn report_ansi_mode(&mut self, g: &Grid, mode: usize) {
        let status = match mode {
            4 => {
                if g.insert_mode {
                    1
                } else {
                    2
                }
            }
            8 => match g.bdsm {
                Some(true) => 1,
                Some(false) => 2,
                // Never set: report the effective default (implicit on the
                // main screen, explicit on the alternate screen).
                None => {
                    if g.in_alt_screen() {
                        2
                    } else {
                        1
                    }
                }
            },
            20 => {
                if g.line_feed_new_line {
                    1
                } else {
                    2
                }
            }
            _ => 0,
        };
        self.responses
            .extend_from_slice(format!("\x1b[{mode};{status}$y").as_bytes());
    }

    /// Dispatch a completed CSI sequence given its final command byte.
    fn handle_csi(&mut self, cmd: u8, g: &mut Grid) {
        // Lent out for the dispatch and handed back, so its capacity is kept.
        let raw = std::mem::take(&mut self.param_buffer);
        let params = Params::parse(raw.as_bytes());
        self.dispatch_csi(cmd, g, raw.as_bytes(), &params);
        self.param_buffer = raw;
    }

    /// Act on a completed CSI given its final byte, its raw parameter bytes
    /// (digits, `;` and `:`) and their parsed [`Params`]. An empty or absent
    /// slot (e.g. the leading field of `CSI ;5H`) is `None`, so each command
    /// applies its default in the right position, per ECMA-48 §5.4.2.
    fn dispatch_csi(&mut self, cmd: u8, g: &mut Grid, raw: &[u8], params: &Params) {
        // Positional parameter `i` with `default` applied to an absent/empty slot.
        let p = |i: usize, default: usize| params.get(i).unwrap_or(default);
        // Most cursor-motion commands take a single count that defaults to (and
        // treats 0 as) 1.
        let count = p(0, 1).max(1);

        match cmd {
            b'm' => {
                // Colon-free SGR is its positional fields; only the colon
                // sub-parameter forms need the full parse.
                match params.codes().filter(|_| !raw.contains(&b':')) {
                    Some(codes) => self.apply_sgr(codes),
                    None => self.apply_sgr(&parse_sgr_params(raw)),
                }
                self.sync_erase_bg(g);
            }
            b'H' | b'f' => {
                // CSI row ; col H — both 1-based; default to 1. Origin-aware.
                g.set_cursor_abs(p(1, 1).saturating_sub(1), p(0, 1).saturating_sub(1));
            }
            b'A' => g.cursor_up(count),   // CUU (margin-aware)
            b'B' => g.cursor_down(count), // CUD (margin-aware)
            b'C' => g.set_cursor(g.cursor.0.saturating_add(count), g.cursor.1), // CUF
            b'D' => g.set_cursor(g.cursor.0.saturating_sub(count), g.cursor.1), // CUB
            b'E' => g.set_cursor(0, g.cursor.1.saturating_add(count)), // CNL
            b'F' => g.set_cursor(0, g.cursor.1.saturating_sub(count)), // CPL
            b'G' => g.set_cursor(p(0, 1).saturating_sub(1), g.cursor.1), // CHA
            b'd' => g.set_cursor_abs(g.cursor.0, p(0, 1).saturating_sub(1)), // VPA (origin-aware)
            b'b' => {
                // REP — repeat the last printed graphic character `count` times.
                // Clamp to the addressable capacity (screen + scrollback): a
                // larger count only overwrites cells it has already filled, while
                // an unclamped value (parsed up to `usize`) would spin under the
                // held grid lock and hang the terminal on hostile input.
                if let Some(ch) = self.last_char {
                    let cap = g
                        .rows
                        .saturating_add(g.scrollback_max)
                        .saturating_mul(g.cols);
                    for _ in 0..count.min(cap) {
                        g.put_char(ch, self.write_pen());
                    }
                }
            }
            b'@' => g.insert_chars(count), // ICH
            b'I' => g.tab_forward(count),  // CHT
            b'Z' => g.tab_backward(count), // CBT
            b'g' => match p(0, 0) {
                0 => g.clear_tab_stop(),      // TBC 0 — clear stop at cursor
                3 => g.clear_all_tab_stops(), // TBC 3 — clear all stops
                _ => {}
            },
            b'P' => g.delete_chars(count), // DCH
            b'X' => g.erase_chars(count),  // ECH
            b'L' => g.insert_lines(count), // IL
            b'M' => g.delete_lines(count), // DL
            b'S' => g.scroll_up_n(count),  // SU
            b'T' => {
                // SD — scroll down. The multi-parameter `CSI Ps;Ps;Ps;Ps;Ps T`
                // form is xterm highlight-mouse-tracking, which we don't model;
                // only the single-parameter form is SD.
                if params.len() <= 1 {
                    g.scroll_down_n(count);
                }
            }
            b's' => {
                // While DECLRMM (?69) is set, `CSI Pl;Pr s` is DECSLRM;
                // otherwise the legacy SCP save-cursor.
                if g.lr_margin_mode {
                    let left = p(0, 1).saturating_sub(1);
                    let right = p(1, g.cols).saturating_sub(1);
                    g.set_lr_margins(left, right);
                } else {
                    self.save_cursor(g); // SCOSC
                }
            }
            b'u' => self.restore_cursor(g), // SCORC
            b'r' => {
                // DECSTBM — set top/bottom scrolling margins (1-based).
                let top = p(0, 1).saturating_sub(1);
                let bottom = p(1, g.rows).saturating_sub(1);
                g.set_scroll_region(top, bottom);
            }
            b'J' => {
                // ED — erase in display.
                let (cx, cy) = g.cursor;
                match p(0, 0) {
                    0 => {
                        // Cursor to end of screen.
                        g.clear_row_range(cy, cx, g.cols);
                        for y in (cy + 1)..g.rows {
                            g.clear_row_range(y, 0, g.cols);
                        }
                    }
                    1 => {
                        // Start of screen to cursor (inclusive).
                        for y in 0..cy {
                            g.clear_row_range(y, 0, g.cols);
                        }
                        g.clear_row_range(cy, 0, cx + 1);
                    }
                    2 => g.clear_all(),
                    3 => {
                        // xterm `ED 3`: erase saved lines too. `clear(1)` sends
                        // `2J` then `3J` expecting the latter to wipe history.
                        g.clear_all();
                        g.clear_scrollback();
                    }
                    _ => {}
                }
            }
            b'K' => {
                // EL — erase in line.
                let (cx, cy) = g.cursor;
                match p(0, 0) {
                    0 => g.clear_row_range(cy, cx, g.cols),
                    1 => g.clear_row_range(cy, 0, cx + 1),
                    2 => g.clear_row_range(cy, 0, g.cols),
                    _ => {}
                }
            }
            b'h' | b'l' => {
                // ANSI (non-private) mode set/reset. Only IRM (mode 4 —
                // insert/replace) and LNM (mode 20 — line/new-line) are
                // modeled; the rest of ECMA-48's ANSI mode family (GATM, KAM,
                // CRM, …) are vestigial even in xterm and left unimplemented.
                let set = cmd == b'h';
                for param in params.iter().flatten() {
                    match param {
                        4 => g.insert_mode = set,
                        // BDSM (mode 8): implicit vs explicit bidi (the
                        // Terminal-WG recommendation's core switch). Only
                        // observable when the `bidi` config enables the
                        // feature at all.
                        8 => g.bdsm = Some(set),
                        20 => g.line_feed_new_line = set,
                        _ => {}
                    }
                }
            }
            // DECRQM, ANSI (non-private) form (`CSI Ps $ p`) — report whether
            // standard mode `Ps` is set/reset via DECRPM (`CSI Ps ; Pv $ y`).
            b'p' if self.csi_intermediate == b'$' => {
                self.report_ansi_mode(g, p(0, 0));
            }
            // DECCRA — copy rectangular area: `CSI Pts;Pls;Pbs;Prs;Pps;Ptd;
            // Pld;Ppd $ v`. `Pps`/`Ppd` (source/destination page) are ignored
            // — there's only ever one page. Absolute screen coordinates, not
            // origin-mode-relative (unlike cursor motion).
            b'v' if self.csi_intermediate == b'$' => {
                let top = p(0, 1).saturating_sub(1);
                let left = p(1, 1).saturating_sub(1);
                let bottom = p(2, g.rows).saturating_sub(1);
                let right = p(3, g.cols).saturating_sub(1);
                let dst_top = p(5, 1).saturating_sub(1);
                let dst_left = p(6, 1).saturating_sub(1);
                g.copy_rect(top, left, bottom, right, dst_top, dst_left);
            }
            // DECFRA — fill rectangular area with character `Pch` (a decimal
            // code point), in the pen's current attributes: `CSI Pch;Pt;Pl;
            // Pb;Pr $ x`.
            b'x' if self.csi_intermediate == b'$' => {
                if let Some(ch) = char::from_u32(p(0, 32) as u32) {
                    let top = p(1, 1).saturating_sub(1);
                    let left = p(2, 1).saturating_sub(1);
                    let bottom = p(3, g.rows).saturating_sub(1);
                    let right = p(4, g.cols).saturating_sub(1);
                    g.fill_rect(ch, self.pen, top, left, bottom, right);
                }
            }
            // DECERA — erase rectangular area (blank in the default colors,
            // same convention as ED/EL): `CSI Pt;Pl;Pb;Pr $ z`.
            b'z' if self.csi_intermediate == b'$' => {
                let top = p(0, 1).saturating_sub(1);
                let left = p(1, 1).saturating_sub(1);
                let bottom = p(2, g.rows).saturating_sub(1);
                let right = p(3, g.cols).saturating_sub(1);
                g.erase_rect(top, left, bottom, right);
            }
            b'p' if self.csi_intermediate == b'!' => {
                // DECSTR — soft terminal reset (`CSI ! p`).
                let before = *self.palette.colors();
                self.palette.reset();
                self.reset_sgr();
                self.protected = false;
                g.set_default_colors(self.palette.fg, self.palette.bg, self.palette.cursor);
                g.soft_reset();
                self.last_char = None;
                self.charsets = [Charset::Ascii; 4];
                self.gl = 0;
                // DECSTR keeps the alternate screen, so it keeps its entry.
                self.saved = None;
                self.sync_palette(g, &before);
            }
            b'q' if self.csi_intermediate == b'"' => {
                // DECSCA — select character protection attribute
                // (`CSI Ps " q`): 1 protects newly written cells against
                // selective erase; 0/2 (and default) unprotect.
                self.protected = p(0, 0) == 1;
            }
            // SCP — select character path (`CSI Ps1;Ps2 SP k`, ECMA-48):
            // Ps1 = 1 LTR, 2 RTL, 0 implementation default. Ps2 (how the
            // data stream maps onto the path) is accepted and ignored — the
            // stream stays logical order here regardless, per the
            // Terminal-WG recommendation. Effective while paragraph
            // autodetection (private mode 2501) is off.
            b'k' if self.csi_intermediate == b' ' => {
                g.bidi_para_rtl = match p(0, 0) {
                    1 => Some(false),
                    2 => Some(true),
                    _ => None,
                };
            }
            b'q' if self.csi_intermediate == b' ' => {
                // DECSCUSR — set cursor style (`CSI Ps SP q`). Odd params blink,
                // even are steady: 0/1 block, 2 block, 3/4 underline, 5/6 bar.
                let (shape, blink) = match p(0, 0) {
                    0 | 1 => (CursorShape::Block, true),
                    2 => (CursorShape::Block, false),
                    3 => (CursorShape::Underline, true),
                    4 => (CursorShape::Underline, false),
                    5 => (CursorShape::Bar, true),
                    6 => (CursorShape::Bar, false),
                    _ => return, // unknown style: leave the cursor unchanged
                };
                g.set_cursor_style(shape, blink);
                // Relay to the host (TUI), which owns its own cursor; the windowed
                // front-end reads the grid state and renders the shape directly.
                g.host_out.extend_from_slice(b"\x1b[");
                g.host_out.extend_from_slice(raw);
                g.host_out.extend_from_slice(b" q");
            }
            b'c' => {
                // DA1 (Primary Device Attributes). Only the default/`0` form is
                // a query; reply that we're a VT100 with Advanced Video Option
                // plus Sixel graphics (attribute `4`) — this terminal decodes
                // Sixel and answers XTSMGRAPHICS, but omitting `4` here made
                // apps that gate Sixel on DA1 containing it (some versions of
                // img2sixel/chafa/mpv) conclude it wasn't supported. A program
                // that sent this would otherwise block waiting for the answer.
                if p(0, 0) == 0 {
                    self.responses.extend_from_slice(b"\x1b[?1;2;4c");
                }
            }
            b'n' => match p(0, 0) {
                // DSR — Device Status Report.
                5 => self.responses.extend_from_slice(b"\x1b[0n"), // terminal OK
                6 => {
                    // CPR — report the cursor position, 1-based row;col.
                    let (cx, cy) = g.report_cursor();
                    self.responses
                        .extend_from_slice(format!("\x1b[{};{}R", cy + 1, cx + 1).as_bytes());
                }
                _ => {}
            },
            // XTWINOPS (`CSI Ps ; Ps ; Ps t`) — only the sub-forms rusty_term
            // has a real answer for; others (iconify, move, resize, raise,
            // …) are consumed as no-ops rather than leaking as text.
            b't' => match p(0, 0) {
                18 => {
                    // Report the text-area size in characters: CSI 8;rows;cols t.
                    self.responses
                        .extend_from_slice(format!("\x1b[8;{};{}t", g.rows, g.cols).as_bytes());
                }
                16 => {
                    // Report one cell's size in pixels: CSI 6;height;width t.
                    // No answer in TUI mode (or before the first GUI frame) —
                    // there are no real pixels here to report.
                    if let Some((cw, ch)) = g.cell_px {
                        self.responses
                            .extend_from_slice(format!("\x1b[6;{ch};{cw}t").as_bytes());
                    }
                }
                14 => {
                    // Report the text-area size in pixels: CSI 4;height;width t.
                    if let Some((cw, ch)) = g.cell_px {
                        let w = cw as usize * g.cols;
                        let h = ch as usize * g.rows;
                        self.responses
                            .extend_from_slice(format!("\x1b[4;{h};{w}t").as_bytes());
                    }
                }
                22 => g.push_title(), // XTPUSHTITLE (sub-param ignored — one title, not icon+title)
                23 => g.pop_title(),  // XTPOPTITLE
                _ => {}
            },
            _ => {}
        }
    }

    /// DECSC / SCOSC: save the cursor position and the rendition state.
    fn save_cursor(&mut self, g: &mut Grid) {
        g.save_cursor();
        self.saved = Some(self.state());
    }

    /// DECRC / SCORC: restore what [`Self::save_cursor`] saved.
    fn restore_cursor(&mut self, g: &mut Grid) {
        g.restore_cursor();
        self.apply_state(g, self.saved);
    }

    /// The pen, protection and charsets, as DECSC saves them.
    fn state(&self) -> SavedState {
        SavedState {
            pen: self.pen,
            protected: self.protected,
            charsets: self.charsets,
            gl: self.gl,
        }
    }

    /// Restore `state`, or the reset state for `None`. A saved default or
    /// palette colour takes its value now.
    fn apply_state(&mut self, g: &mut Grid, state: Option<SavedState>) {
        match state {
            Some(s) => {
                self.pen = resolve_pen(s.pen, &self.palette);
                (self.protected, self.charsets, self.gl) = (s.protected, s.charsets, s.gl);
            }
            None => {
                self.reset_sgr();
                self.protected = false;
                self.charsets = [Charset::Ascii; 4];
                self.gl = 0;
            }
        }
        self.sync_erase_bg(g);
    }

    /// Tell the grid which background erases fill with (BCE): the pen's,
    /// or `None` while it is the default colour so OSC 11 still applies.
    fn sync_erase_bg(&self, g: &mut Grid) {
        g.set_erase_bg((!self.pen.bg_is_default()).then_some((self.pen.bg, self.pen.bg_index)));
    }

    /// Reset SGR state to the default pen (default colors, no attributes).
    fn reset_sgr(&mut self) {
        self.pen = Pen::default_colors(self.palette.fg, self.palette.bg);
        self.rendition_reset = true;
    }

    /// Apply an SGR (`CSI … m`) parameter list. Supports reset, the text
    /// attributes (bold/dim/italic/underline/blink/reverse/hidden/strike/
    /// overline and their resets, and 21 as double underline), the underline
    /// style/color sub-forms (`4:0`-`4:5`, `58`,
    /// `59`), the 16-color palette (normal + bright), and the extended
    /// `38/48;5;n` (256-color) and `38/48;2;r;g;b` (truecolor) forms. An empty
    /// list means reset. `params[i]` in `4000..=4005` is the synthetic
    /// underline-style sentinel [`parse_sgr_params`] produces for the
    /// colon sub-parameter form — not a real SGR code.
    fn apply_sgr(&mut self, params: &[usize]) {
        if params.is_empty() {
            self.reset_sgr();
            return;
        }
        let mut i = 0;
        while i < params.len() {
            match params[i] {
                0 => self.reset_sgr(),
                // Set text attributes.
                1 => self.pen.attrs |= ATTR_BOLD,
                2 => self.pen.attrs |= ATTR_DIM,
                3 => self.pen.attrs |= ATTR_ITALIC,
                // Bare SGR 4 always means a plain single underline, even if a
                // colon style was left over from an earlier `4:N` without an
                // intervening `24` reset (matches xterm/kitty behavior).
                4 => {
                    self.pen.attrs =
                        UnderlineStyle::Straight.pack_into(self.pen.attrs | ATTR_UNDERLINE)
                }
                // Colon sub-parameter form of SGR 4 (see `parse_sgr_params`):
                // `4:0` turns underline off, `4:1..=4:5` sets the style.
                4000..=4005 => {
                    let style = params[i] - 4000;
                    if style == 0 {
                        self.pen.attrs &= !ATTR_UNDERLINE;
                    } else {
                        let style = match style {
                            2 => UnderlineStyle::Double,
                            3 => UnderlineStyle::Curly,
                            4 => UnderlineStyle::Dotted,
                            5 => UnderlineStyle::Dashed,
                            _ => UnderlineStyle::Straight,
                        };
                        self.pen.attrs = style.pack_into(self.pen.attrs | ATTR_UNDERLINE);
                    }
                }
                // 5 (slow) and 6 (rapid) blink both map to our single blink bit.
                5 | 6 => self.pen.attrs |= ATTR_BLINK,
                7 => self.pen.attrs |= ATTR_REVERSE,
                8 => self.pen.attrs |= ATTR_HIDDEN,
                9 => self.pen.attrs |= ATTR_STRIKE,
                // ECMA-48 doubly underlined, as current xterm-compatible
                // terminals read it (not the old "bold off").
                21 => {
                    self.pen.attrs =
                        UnderlineStyle::Double.pack_into(self.pen.attrs | ATTR_UNDERLINE)
                }
                // Reset text attributes. 22 clears both bold and dim.
                22 => self.pen.attrs &= !(ATTR_BOLD | ATTR_DIM),
                23 => self.pen.attrs &= !ATTR_ITALIC,
                24 => {
                    self.pen.attrs =
                        UnderlineStyle::Straight.pack_into(self.pen.attrs & !ATTR_UNDERLINE)
                }
                25 => self.pen.attrs &= !ATTR_BLINK,
                27 => self.pen.attrs &= !ATTR_REVERSE,
                28 => self.pen.attrs &= !ATTR_HIDDEN,
                29 => self.pen.attrs &= !ATTR_STRIKE,
                53 => self.pen.attrs |= ATTR_OVERLINE,
                55 => self.pen.attrs &= !ATTR_OVERLINE,
                // Colors.
                30..=37 => self.set_fg_index(params[i] - 30),
                38 => {
                    if let Some((color, source, consumed)) = self.palette.extended(&params[i + 1..])
                    {
                        self.pen.set_fg(color, source);
                        i += consumed;
                    }
                }
                39 => self.pen.set_fg(self.palette.fg, Source::Default),
                40..=47 => self.set_bg_index(params[i] - 40),
                48 => {
                    if let Some((color, source, consumed)) = self.palette.extended(&params[i + 1..])
                    {
                        self.pen.set_bg(color, source);
                        i += consumed;
                    }
                }
                49 => self.pen.set_bg(self.palette.bg, Source::Default),
                // 58/59 — set/reset the underline color independent of `fg`
                // (colon `58:2:r:g:b`/`58:5:n` and semicolon `58;2;r;g;b` both
                // land here identically; see `palette.extended`).
                58 => {
                    if let Some((color, _, consumed)) = self.palette.extended(&params[i + 1..]) {
                        self.pen.underline_color = color;
                        self.pen.attrs |= ATTR_UNDERLINE_COLOR;
                        i += consumed;
                    }
                }
                59 => self.pen.attrs &= !ATTR_UNDERLINE_COLOR,
                90..=97 => self.set_fg_index(8 + (params[i] - 90)),
                100..=107 => self.set_bg_index(8 + (params[i] - 100)),
                _ => {}
            }
            i += 1;
        }
    }

    /// Set the pen's foreground to palette entry `n` (below 16).
    fn set_fg_index(&mut self, n: usize) {
        let source = u8::try_from(n).map_or(Source::Rgb, Source::Index);
        self.pen.set_fg(self.palette.index(n), source);
    }

    /// Set the pen's background to palette entry `n` (below 16).
    fn set_bg_index(&mut self, n: usize) {
        let source = u8::try_from(n).map_or(Source::Rgb, Source::Index);
        self.pen.set_bg(self.palette.index(n), source);
    }
}

/// Every pen held for later: the DECSC register and the `?1049` entry's
/// state and register.
fn saved_pens<'a>(
    saved: &'a mut Option<SavedState>,
    entry: &'a mut Option<AltEntry>,
) -> impl Iterator<Item = &'a mut Pen> {
    let (state, register) = match entry {
        Some(e) => (Some(&mut e.state), e.register.as_mut()),
        None => (None, None),
    };
    [saved.as_mut(), state, register]
        .into_iter()
        .flatten()
        .map(|s| &mut s.pen)
}

/// `pen` after a theme change from `old` to `new`: explicit RGB remapped as
/// [`super::color::remap`] does, default and palette colours taken from
/// `palette`, which has already switched.
fn retheme_pen(mut pen: Pen, old: &Theme, new: &Theme, palette: &Palette) -> Pen {
    if !pen.fg_is_default() && pen.fg_index == 0 {
        pen.fg = super::color::remap(pen.fg, old, new);
    }
    if !pen.bg_is_default() && pen.bg_index == 0 {
        pen.bg = super::color::remap(pen.bg, old, new);
    }
    resolve_pen(pen, palette)
}

/// `pen` with its default and palette colours taken from `palette`, as
/// they read now; explicit RGB is kept.
fn resolve_pen(mut pen: Pen, palette: &Palette) -> Pen {
    if pen.fg_is_default() {
        pen.fg = palette.fg;
    } else if let Some(n) = Source::entry(pen.fg_index) {
        pen.fg = palette.index(usize::from(n));
    }
    if pen.bg_is_default() {
        pen.bg = palette.bg;
    } else if let Some(n) = Source::entry(pen.bg_index) {
        pen.bg = palette.index(usize::from(n));
    }
    pen
}

/// Whether a DEC private mode controls *host-terminal input generation* —
/// cursor-key encoding, mouse tracking, focus reporting, or bracketed paste —
/// and so must be relayed to the host rather than handled internally or ignored.
///
/// - `1` — DECCKM cursor-keys mode (arrows send `SS3` vs `CSI`); relaying it
///   keeps the host's arrow encoding in step with what the child expects
/// - `1000`/`1002`/`1003` — X11 mouse: click, button-event (drag), any-event
/// - `1004` — focus in/out reporting
/// - `1005`/`1006`/`1015`/`1016` — extended mouse coordinate encodings
/// - `1007` — alternate scroll mode (wheel → arrow keys in the alt screen)
/// - `2004` — bracketed paste
/// - `9001` — win32-input-mode (full key records, press and release)
fn is_host_input_mode(param: usize) -> bool {
    matches!(
        param,
        1 | 66 | 1000 | 1002 | 1003 | 1004 | 1005 | 1006 | 1007 | 1015 | 1016 | 2004 | 2031 | 9001
    )
}

/// A terminfo capability rusty_term advertises via XTGETTCAP: a boolean flag
/// (present, no value) or a string/number whose value is reported.
#[derive(Clone, Copy)]
enum Cap {
    Bool,
    Str(&'static str),
}

/// Look up a capability name we advertise, mirroring `extra/rusty_term.terminfo`
/// (xterm-256color core + `Tc`): 256 colors, the `Tc` truecolor flag, and the
/// terminal name. Anything else is unknown (the caller replies `DCS 0 + r`).
fn lookup_cap(name: &[u8]) -> Option<Cap> {
    match name {
        b"Co" | b"colors" => Some(Cap::Str("256")),
        b"Tc" => Some(Cap::Bool),
        b"TN" | b"name" => Some(Cap::Str("rusty_term")),
        _ => None,
    }
}

/// Decode an even-length ASCII-hex slice into bytes; `None` on odd length or a
/// non-hex digit.
fn hex_decode(hex: &[u8]) -> Option<Vec<u8>> {
    rusty_hex::decode(hex).ok()
}

/// Append `data` to `out` as lowercase ASCII hex (two digits per byte).
fn push_hex(out: &mut Vec<u8>, data: &[u8]) {
    out.extend_from_slice(rusty_hex::encode(data).as_bytes());
}

impl crate::checkpoint::Wire for AnsiParser {
    fn write(&self, w: &mut crate::checkpoint::Writer) -> crate::checkpoint::Result<()> {
        crate::checkpoint::Wire::write(&self.state, w)?;
        crate::checkpoint::Wire::write(&self.pen, w)?;
        crate::checkpoint::Wire::write(&self.param_buffer, w)?;
        crate::checkpoint::Wire::write(&self.csi_private, w)?;
        crate::checkpoint::Wire::write(&self.csi_marker, w)?;
        crate::checkpoint::Wire::write(&self.csi_intermediate, w)?;
        crate::checkpoint::Wire::write(&self.utf8_acc, w)?;
        crate::checkpoint::Wire::write(&self.utf8_remaining, w)?;
        crate::checkpoint::Wire::write(&self.utf8_min, w)?;
        crate::checkpoint::Wire::write(&self.responses, w)?;
        crate::checkpoint::Wire::write(&self.protected, w)?;
        crate::checkpoint::Wire::write(&self.osc_buffer, w)?;
        crate::checkpoint::Wire::write(&self.dcs_buffer, w)?;
        self.write_apc_buffer(w)?;
        crate::checkpoint::Wire::write(&self.kitty, w)?;
        crate::checkpoint::Wire::write(&self.last_char, w)?;
        crate::checkpoint::Wire::write(&self.charsets, w)?;
        crate::checkpoint::Wire::write(&self.gl, w)?;
        crate::checkpoint::Wire::write(&self.charset_slot, w)?;
        crate::checkpoint::Wire::write(&self.palette, w)?;
        crate::checkpoint::Wire::write(&self.saved, w)?;
        crate::checkpoint::Wire::write(&self.alt_entry, w)?;
        Ok(())
    }
    fn read(r: &mut crate::checkpoint::Reader<'_>) -> crate::checkpoint::Result<Self> {
        Ok(Self {
            state: crate::checkpoint::Wire::read(r)?,
            pen: crate::checkpoint::Wire::read(r)?,
            param_buffer: crate::checkpoint::Wire::read(r)?,
            csi_private: crate::checkpoint::Wire::read(r)?,
            csi_marker: crate::checkpoint::Wire::read(r)?,
            csi_intermediate: crate::checkpoint::Wire::read(r)?,
            utf8_acc: crate::checkpoint::Wire::read(r)?,
            utf8_remaining: crate::checkpoint::Wire::read(r)?,
            utf8_min: crate::checkpoint::Wire::read(r)?,
            responses: crate::checkpoint::Wire::read(r)?,
            protected: crate::checkpoint::Wire::read(r)?,
            osc_buffer: crate::checkpoint::Wire::read(r)?,
            dcs_buffer: crate::checkpoint::Wire::read(r)?,
            apc_buffer: crate::checkpoint::Wire::read(r)?,
            kitty: crate::checkpoint::Wire::read(r)?,
            last_char: crate::checkpoint::Wire::read(r)?,
            charsets: crate::checkpoint::Wire::read(r)?,
            gl: crate::checkpoint::Wire::read(r)?,
            charset_slot: crate::checkpoint::Wire::read(r)?,
            palette: crate::checkpoint::Wire::read(r)?,
            saved: crate::checkpoint::Wire::read(r)?,
            alt_entry: crate::checkpoint::Wire::read(r)?,
            rendition_reset: Default::default(),
        })
    }
}
impl AnsiParser {
    /// Whether the parser is between sequences: nothing is half-read, so
    /// bytes the server adds on its own cannot be taken for part of one.
    pub fn is_idle(&self) -> bool {
        self.state == ParserState::Ground && self.utf8_remaining == 0
    }

    /// The APC string in progress. A pixel-free checkpoint (C53 S2b) must not
    /// carry the pixels of a half-received Kitty command: only its payload is
    /// dropped, so its control keys (a delete, a continuation chunk) still act
    /// at the string's end. A first chunk that lost payload bytes is forced to
    /// an undecodable format, so the rest of its payload renders nothing.
    fn write_apc_buffer(&self, w: &mut crate::checkpoint::Writer) -> crate::checkpoint::Result<()> {
        if w.lazy_images && self.apc_buffer.first() == Some(&b'G') {
            let buf = &self.apc_buffer;
            let kept = match buf.iter().position(|&b| b == b';') {
                // Payload-free so far (or a command that has none, like a
                // delete): keep it whole, its control keys are the command.
                None => buf.clone(),
                Some(p) if p + 1 == buf.len() => buf.clone(),
                // Continuation chunk: the transmission is already truncated.
                Some(p) if self.kitty.active => buf[..=p].to_vec(),
                // First chunk with a payload prefix: keep the keys, force an
                // undecodable format so the payload's tail cannot render.
                Some(p) => [&buf[..p], b",f=0;"].concat(),
            };
            return crate::checkpoint::Wire::write(&kept, w);
        }
        crate::checkpoint::Wire::write(&self.apc_buffer, w)
    }
}
crate::checkpoint::fields!(SavedState, [pen, protected, charsets, gl]);
crate::checkpoint::fields!(AltEntry, [state, register]);
crate::checkpoint::variants!(
    ParserState,
    [
        Ground, Esc, Csi, Utf8, Osc, OscEsc, EscCharset, EscHash, StrSink, StrSinkEsc, Dcs, DcsEsc,
        Apc, ApcEsc
    ]
);
impl AnsiParser {
    pub(crate) fn validate_checkpoint(&self) -> crate::checkpoint::Result<()> {
        if self.gl > 1
            || self.saved.is_some_and(|s| s.gl > 1)
            || self
                .alt_entry
                .is_some_and(|e| e.state.gl > 1 || e.register.is_some_and(|s| s.gl > 1))
            || self.charset_slot > 3
            || self.utf8_remaining > 3
            || (self.state == ParserState::Utf8 && self.utf8_remaining == 0)
            || self.param_buffer.len() > CSI_PARAM_MAX
            || self.osc_buffer.len() > OSC_IMAGE_MAX
            || self.dcs_buffer.len() > DCS_MAX
            || self.apc_buffer.len() > DCS_MAX
        {
            return Err(crate::checkpoint::Error("parser state bounds"));
        }
        self.kitty.validate_checkpoint()
    }
}
