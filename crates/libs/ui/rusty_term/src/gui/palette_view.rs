//! Painting the command palette (gui-design D77, D78) into a see-through
//! pixmap with the rows a click can hit. Sizes are the pack's logical px
//! times the DPI scale; colours are the chrome's, so dark and light follow
//! the terminal theme (D5, D25, D34).

use super::chrome::Chrome;
use super::paint::{Pixmap, Rect, icons, mix};
use super::palette::{Code, Entry, Item, Key, Line, Note, Out, Palette, QR_CELL};
use super::popover::{FOOT_H, Pop, paint_footer};
use super::source::Listed;
use super::text::{UiText, Weight};

/// The panel's width and the space above it, from the window's top (12
/// under the 52 px strip).
pub(crate) const WIDTH: f32 = 560.0;
pub(crate) const TOP: f32 = 64.0;
const RADIUS: f32 = 9.0;
const BORDER: f32 = 1.0;
/// The search row's height and side padding, and the browse's path line.
const INPUT_H: f32 = 44.0;
const PATH_H: f32 = 28.0;
const PAD: f32 = 14.0;
const ICON: f32 = 16.0;
const GAP: f32 = 10.0;
/// Text sizes: the typed query, a row's name, its detail and a header.
const QUERY_PX: f32 = 14.0;
const NAME_PX: f32 = 13.0;
const SMALL_PX: f32 = 12.0;
const HEAD_PX: f32 = 11.0;
const RING: f32 = 2.0;
const BAR: f32 = 3.0;
/// A disabled row's opacity (D26).
const DISABLED: f32 = 0.45;
const STROKE: f32 = 1.4;
/// The width of a folder row's right end that opens it (D78).
const CHEVRON_W: f32 = 40.0;

/// The commands' footer, and the browse's (D77, D78).
const COMMANDS: [(&[&str], &str); 3] = [
    (&["Up", "Down"], "Move"),
    (&["Enter"], "Run"),
    (&["Esc"], "Close"),
];
const ARCHIVE: [(&[&str], &str); 3] = [
    (&["Up", "Down"], "Move"),
    (&["Enter"], "Replay"),
    (&["Esc"], "Back"),
];
const PAIR: [(&[&str], &str); 2] = [(&["Enter"], "Continue"), (&["Esc"], "Back")];
/// The QR code's ink and paper: always dark on light, in both themes, since
/// a scanner needs the contrast (mux C57).
const QR_INK: u32 = 0x000000;
const QR_PAPER: u32 = 0xFFFFFF;
const BROWSE: [(&[&str], &str); 5] = [
    (&["Up", "Down"], "Move"),
    (&["Enter"], "Choose"),
    (&["Tab"], "Open folder"),
    (&["Backspace"], "Up"),
    (&["Esc"], "Close"),
];

/// A painted palette: its pixels, each row's box by line, and the boxes
/// of the folder rows' chevrons.
pub(crate) struct Painted {
    pub pop: Pop,
    pub chevrons: Vec<(Rect, usize)>,
}

impl Painted {
    /// The line under `(x, y)` in the panel's own px, and whether the
    /// point is on that row's chevron.
    pub(crate) fn hit(&self, x: f32, y: f32) -> Option<(usize, bool)> {
        let line = self.pop.row(x, y)?;
        let chevron = self
            .chevrons
            .iter()
            .any(|(r, i)| *i == line && r.contains(x, y));
        Some((line, chevron))
    }
}

/// The panel's height in px at `s` for the lines shown.
fn height(p: &Palette, lines: &[Line], s: f32) -> f32 {
    let list: f32 = p.visible(lines).map(|i| lines[i].height()).sum();
    let path = if p.browsing() { PATH_H } else { 0.0 };
    (2.0 * BORDER + path + INPUT_H + BORDER + list + FOOT_H) * s
}

/// Paints `p` with `hover` the line under the pointer.
pub(crate) fn paint(
    p: &Palette,
    hover: Option<usize>,
    (c, s): (&Chrome, f32),
    font: &mut UiText,
) -> Painted {
    let lines = p.lines();
    let (w, h) = ((WIDTH * s).round(), height(p, &lines, s).round());
    let mut out = Pixmap::clear(w as usize, h as usize);
    let panel = Rect {
        x: 0.0,
        y: 0.0,
        w,
        h,
    };
    out.fill(panel, RADIUS * s, c.raised);
    let mut y = BORDER * s;
    if p.browsing() {
        paint_path(&mut out, p.folder(), (y, w), (c, s), font);
        y += PATH_H * s;
    }
    paint_input(&mut out, p, (y, w), (c, s), font);
    y += INPUT_H * s;
    out.fill(
        Rect {
            x: BORDER * s,
            y,
            w: w - 2.0 * BORDER * s,
            h: BORDER * s,
        },
        0.0,
        c.line,
    );
    y += BORDER * s;

    let mut rows = Vec::new();
    let mut chevrons = Vec::new();
    for i in p.visible(&lines) {
        let r = Rect {
            x: BORDER * s,
            y,
            w: w - 2.0 * BORDER * s,
            h: lines[i].height() * s,
        };
        match &lines[i] {
            Line::Head(text) => paint_head(&mut out, text, r, (c, s), font),
            Line::Item(item) => {
                let selected = i == p.selected_line();
                paint_item(
                    &mut out,
                    item,
                    r,
                    (hover == Some(i), selected),
                    (c, s),
                    font,
                );
                rows.push((r, i));
                if item.folder {
                    chevrons.push((
                        Rect {
                            x: r.x + r.w - CHEVRON_W * s,
                            w: CHEVRON_W * s,
                            ..r
                        },
                        i,
                    ));
                }
            }
            Line::Note(note) => paint_note(&mut out, note, r, (c, s), font),
            Line::Qr(code) => paint_qr(&mut out, code, r, s),
        }
        y += r.h;
    }
    let keys: &[(&[&str], &str)] = match (p.browsing(), p.archive_open(), p.pair_open()) {
        (true, _, _) => &BROWSE,
        (_, true, _) => &ARCHIVE,
        (_, _, true) => &PAIR,
        _ => &COMMANDS,
    };
    paint_footer(&mut out, panel, y, (c, s), font, keys);
    out.border(panel, RADIUS * s, BORDER * s, c.line);
    Painted {
        pop: Pop { pixmap: out, rows },
        chevrons,
    }
}

/// The code on a light square, centred in `r`: one filled box per run of
/// dark modules.
fn paint_qr(out: &mut Pixmap, code: &Code, r: Rect, s: f32) {
    let n = code.0.len();
    let cell = QR_CELL * s;
    let side = n as f32 * cell;
    let (x0, y0) = (r.x + (r.w - side) / 2.0, r.y);
    out.fill(
        Rect {
            x: x0,
            y: y0,
            w: side,
            h: side,
        },
        0.0,
        QR_PAPER,
    );
    for (y, row) in code.0.iter().enumerate() {
        let mut x = 0;
        while x < n {
            if !row[x] {
                x += 1;
                continue;
            }
            let start = x;
            while x < n && row[x] {
                x += 1;
            }
            out.fill(
                Rect {
                    x: (x0 + start as f32 * cell).round(),
                    y: (y0 + y as f32 * cell).round(),
                    w: ((x - start) as f32 * cell).round(),
                    h: cell.round().max(1.0),
                },
                0.0,
                QR_INK,
            );
        }
    }
}

/// The folder being browsed, over the search row (D78).
fn paint_path(
    out: &mut Pixmap,
    folder: Option<&str>,
    (y, w): (f32, f32),
    (c, s): (&Chrome, f32),
    font: &mut UiText,
) {
    let text = folder.unwrap_or("…");
    let room = w - 2.0 * PAD * s;
    let text = font.fit_tail(text, Weight::Regular, SMALL_PX * s, room);
    let base = y + PATH_H * s / 2.0 + font.centre_drop(SMALL_PX * s) + 3.0 * s;
    out.text(
        font,
        &text,
        Weight::Regular,
        SMALL_PX * s,
        PAD * s,
        base,
        c.muted,
    );
}

/// The search icon and the typed text with its caret, or the placeholder.
fn paint_input(
    out: &mut Pixmap,
    p: &Palette,
    (y, w): (f32, f32),
    (c, s): (&Chrome, f32),
    font: &mut UiText,
) {
    let mid = y + INPUT_H * s / 2.0;
    out.icon(
        icons::SEARCH,
        PAD * s,
        mid - ICON * s / 2.0,
        ICON * s,
        STROKE * s,
        c.muted,
    );
    let x = (PAD + ICON + GAP) * s;
    let base = mid + font.centre_drop(QUERY_PX * s);
    let query = p.query();
    let pre = p.preedit();
    if query.is_empty() && pre.is_empty() {
        let hint = match (p.browsing(), p.archive_open(), p.pair_open()) {
            (true, _, _) => "Filter this folder",
            (_, true, _) => "Filter archived runs",
            (_, _, true) => "ts:LOGIN or ts-node:NAME",
            _ => "Type a command, session or tab",
        };
        out.text(font, hint, Weight::Regular, QUERY_PX * s, x, base, c.muted);
        caret(out, x, mid, (c, s));
        return;
    }
    let room = w - x - PAD * s;
    let both = format!("{query}{pre}");
    let shown = font.fit_tail(&both, Weight::Regular, QUERY_PX * s, room);
    // Split on the preedit's own characters from the end: clipping may
    // have prefixed `…`, so the query's byte length no longer indexes it.
    let typed = shown
        .char_indices()
        .rev()
        .nth(pre.chars().count().saturating_sub(1))
        .map_or(0, |(i, _)| i);
    let typed = if pre.is_empty() { shown.len() } else { typed };
    let used = out.text(
        font,
        &shown[..typed],
        Weight::Regular,
        QUERY_PX * s,
        x,
        base,
        c.text,
    );
    let more = out.text(
        font,
        &shown[typed..],
        Weight::Regular,
        QUERY_PX * s,
        x + used,
        base,
        c.muted,
    );
    caret(out, x + used + more, mid, (c, s));
}

fn caret(out: &mut Pixmap, x: f32, mid: f32, (c, s): (&Chrome, f32)) {
    let h = 18.0 * s;
    out.fill(
        Rect {
            x: x.round(),
            y: (mid - h / 2.0).round(),
            w: (1.5 * s).max(1.0).round(),
            h,
        },
        0.0,
        c.accent,
    );
}

fn paint_head(out: &mut Pixmap, text: &str, r: Rect, (c, s): (&Chrome, f32), font: &mut UiText) {
    let base = r.y + r.h / 2.0 + font.centre_drop(HEAD_PX * s) + 3.0 * s;
    out.text(
        font,
        text,
        Weight::Regular,
        HEAD_PX * s,
        r.x + (PAD - 1.0) * s,
        base,
        c.muted,
    );
}

/// A row: its icon, its label with the matched letters in the heavier
/// face, its detail or chevron, and the selection ring.
fn paint_item(
    out: &mut Pixmap,
    item: &Item,
    r: Rect,
    (hovered, selected): (bool, bool),
    (c, s): (&Chrome, f32),
    font: &mut UiText,
) {
    if hovered && item.enabled {
        out.fill(r, 0.0, c.hover);
    }
    let under = if hovered && item.enabled {
        c.hover
    } else {
        c.raised
    };
    let shade = |color: u32| match item.enabled {
        true => color,
        false => mix(under, color, DISABLED),
    };
    if item.current {
        out.fill(Rect { w: BAR * s, ..r }, 0.0, c.accent);
    }
    let mid = r.y + r.h / 2.0;
    let mut x = r.x + PAD * s;
    let mut right = r.x + r.w - PAD * s;
    if item.folder {
        out.icon(
            icons::FOLDER,
            x,
            mid - ICON * s / 2.0,
            ICON * s,
            STROKE * s,
            shade(c.muted),
        );
        x += (ICON + GAP) * s;
        right -= (ICON + GAP) * s;
        out.icon(
            icons::CHEVRON_RIGHT,
            r.x + r.w - (PAD + ICON) * s,
            mid - ICON * s / 2.0,
            ICON * s,
            STROKE * s,
            shade(c.muted),
        );
    }
    if !item.detail.is_empty() {
        let room = (right - x) / 2.0;
        let detail = font.fit(&item.detail, Weight::Regular, SMALL_PX * s, room);
        let width = font.width(&detail, Weight::Regular, SMALL_PX * s);
        let base = mid + font.centre_drop(SMALL_PX * s);
        out.text(
            font,
            &detail,
            Weight::Regular,
            SMALL_PX * s,
            right - width,
            base,
            shade(c.muted),
        );
        right -= width + GAP * s;
    }
    paint_label(out, item, (x, right, mid), shade(c.text), s, font);
    if selected && item.enabled {
        out.border(r, 0.0, RING * s, c.accent);
    }
}

/// `item`'s label from `x`, cut to `right`; letters the query matched in
/// the heavier face when there is a query, else the whole name in it.
fn paint_label(
    out: &mut Pixmap,
    item: &Item,
    (x, right, mid): (f32, f32, f32),
    ink: u32,
    s: f32,
    font: &mut UiText,
) {
    let px = NAME_PX * s;
    let base = mid + font.centre_drop(px);
    let room = (right - x).max(0.0);
    let label = font.fit(&item.label, Weight::Medium, px, room);
    if item.at.is_empty() {
        out.text(font, &label, Weight::Medium, px, x, base, ink);
        return;
    }
    let mut x = x;
    let mut run = String::new();
    let mut lit = false;
    let mut flush = |run: &mut String, lit: bool, x: &mut f32, out: &mut Pixmap| {
        if run.is_empty() {
            return;
        }
        let weight = if lit { Weight::Medium } else { Weight::Regular };
        *x += out.text(font, run, weight, px, *x, base, ink);
        run.clear();
    };
    for (i, ch) in label.chars().enumerate() {
        let now = item.at.contains(&i);
        if now != lit {
            flush(&mut run, lit, &mut x, out);
            lit = now;
        }
        run.push(ch);
    }
    flush(&mut run, lit, &mut x, out);
}

/// An empty state, "Reading", or an unreadable folder: an icon and a title
/// over a slate hint, as the pack's empty states (D28).
fn paint_note(out: &mut Pixmap, note: &Note, r: Rect, (c, s): (&Chrome, f32), font: &mut UiText) {
    let mut x = r.x + PAD * s;
    let icon_y = r.y + (if note.hint.is_some() { 22.0 } else { 20.0 } - ICON / 2.0) * s;
    if note.alert {
        out.icon(icons::ALERT, x, icon_y, ICON * s, STROKE * s, c.failure);
        x += (ICON + GAP) * s;
    } else if note.spinner {
        // Static (D27): the ring with its quarter arc.
        out.icon(icons::SPINNER_RING, x, icon_y, ICON * s, STROKE * s, c.line);
        out.icon(
            icons::SPINNER_ARC,
            x,
            icon_y,
            ICON * s,
            STROKE * s,
            c.accent,
        );
        x += (ICON + GAP) * s;
    }
    let room = r.x + r.w - PAD * s - x;
    let title = font.fit(&note.title, Weight::Regular, NAME_PX * s, room);
    let line = r.y + 20.0 * s;
    let base = line + font.centre_drop(NAME_PX * s);
    let ink = if note.spinner { c.muted } else { c.text };
    out.text(font, &title, Weight::Regular, NAME_PX * s, x, base, ink);
    if let Some(hint) = &note.hint {
        let hint = font.fit(hint, Weight::Regular, SMALL_PX * s, room);
        let base = r.y + 40.0 * s + font.centre_drop(SMALL_PX * s);
        out.text(font, &hint, Weight::Regular, SMALL_PX * s, x, base, c.muted);
    }
}

/// What a painting was made for.
type Look = (Chrome, f32, usize);

/// An attached window's palette: closed, or open with its last painting.
pub(crate) struct PaletteUi {
    text: UiText,
    open: Option<Open>,
    /// The last folder request number any palette used.
    asks: u64,
}

struct Open {
    palette: Palette,
    hover: Option<usize>,
    painted: Option<(Look, Painted, (usize, usize))>,
}

impl PaletteUi {
    /// A closed palette; `None` if the interface font is broken.
    pub(crate) fn new() -> Option<Self> {
        Some(Self {
            text: UiText::embedded()?,
            open: None,
            asks: 0,
        })
    }

    pub(crate) fn is_open(&self) -> bool {
        self.open.is_some()
    }

    pub(crate) fn open(&mut self, entries: Vec<Entry>) {
        self.close();
        self.open = Some(Open {
            palette: Palette::open(entries, self.asks),
            hover: None,
            painted: None,
        });
    }

    pub(crate) fn close(&mut self) {
        if let Some(open) = self.open.take() {
            self.asks = open.palette.asks();
        }
    }

    /// Whether the open palette is browsing a folder.
    pub(crate) fn browsing(&self) -> bool {
        self.open.as_ref().is_some_and(|o| o.palette.browsing())
    }

    /// The rows' new state (D77: the list updates live).
    pub(crate) fn update(&mut self, entries: Vec<Entry>) {
        if let Some(open) = &mut self.open {
            open.palette.update(entries);
            open.painted = None;
        }
    }

    /// The composition in progress, drawn after the query.
    pub(crate) fn set_preedit(&mut self, text: &str) {
        if let Some(open) = &mut self.open {
            open.palette.set_preedit(text);
            open.painted = None;
        }
    }

    /// A key; what the window does next, or `None` when closed.
    pub(crate) fn key(&mut self, key: Key) -> Option<Out> {
        let open = self.open.as_mut()?;
        open.hover = None;
        open.painted = None;
        Some(open.palette.key(key))
    }

    /// The source said what admitting the typed principal grants (C57).
    pub(crate) fn consent(&mut self, answer: Result<String, String>) {
        if let Some(open) = &mut self.open {
            open.palette.consent(answer);
            open.painted = None;
        }
    }

    /// The token asked under `ask` was made, or why not (C57).
    pub(crate) fn paired(&mut self, ask: u64, listed: Listed) {
        if let Some(open) = &mut self.open {
            open.palette.paired(ask, listed);
            open.painted = None;
        }
    }

    /// A folder read finished.
    pub(crate) fn listed(&mut self, ask: u64, listed: Listed) {
        if let Some(open) = &mut self.open {
            open.palette.listed(ask, listed);
            open.painted = None;
        }
    }

    /// The archive listing arrived, at unix seconds `now` (D112).
    pub(crate) fn archived(&mut self, ask: u64, listed: Listed, now: u64) {
        if let Some(open) = &mut self.open {
            open.palette.archived(ask, listed, now);
            open.painted = None;
        }
    }

    /// The replay asked under `ask` was answered: closed once it opened,
    /// else the refusal shown on the list (D112).
    pub(crate) fn replayed(&mut self, ask: u64, answer: Result<(), String>) {
        let Some(open) = &mut self.open else {
            return;
        };
        if !open.palette.opening(ask) {
            return;
        }
        match answer {
            Ok(()) => self.close(),
            Err(why) => {
                open.palette.replay_refused(ask, why);
                open.painted = None;
            }
        }
    }

    /// A click at window px `(x, y)`: what it asks, and whether it was on
    /// the panel at all (a click off it closes, D77).
    pub(crate) fn click(&mut self, x: f64, y: f64) -> (Option<Out>, bool) {
        let Some(open) = &mut self.open else {
            return (None, false);
        };
        let Some((_, painted, at)) = &open.painted else {
            return (None, false);
        };
        let (px, py) = ((x - at.0 as f64) as f32, (y - at.1 as f64) as f32);
        let on = painted.pop.contains(px, py);
        let Some((line, chevron)) = painted.hit(px, py) else {
            return (None, on);
        };
        open.painted = None;
        (Some(open.palette.click(line, chevron)), true)
    }

    /// The pointer moved; whether the lit row changed.
    pub(crate) fn hover(&mut self, x: f64, y: f64) -> bool {
        let Some(open) = &mut self.open else {
            return false;
        };
        let line = open.painted.as_ref().and_then(|(_, p, at)| {
            p.hit((x - at.0 as f64) as f32, (y - at.1 as f64) as f32)
                .map(|(line, _)| line)
        });
        if open.hover == line {
            return false;
        }
        open.hover = line;
        open.painted = None;
        true
    }

    /// Paint for `chrome` at `scale` in a window `view` px wide and high,
    /// unless the last painting is that.
    pub(crate) fn repaint(&mut self, chrome: Chrome, scale: f32, view: (f32, f32)) {
        let Some(open) = &mut self.open else {
            return;
        };
        let look = (chrome, scale, view.0 as usize);
        if matches!(&open.painted, Some((l, ..)) if *l == look) {
            return;
        }
        let painted = paint(&open.palette, open.hover, (&chrome, scale), &mut self.text);
        let width = painted.pop.pixmap.width as f32;
        let at = (
            ((view.0 - width) / 2.0).max(0.0).round() as usize,
            (TOP * scale).round() as usize,
        );
        open.painted = Some((look, painted, at));
    }

    /// Where the query field's text starts (window px: x, y, height), for
    /// the IME candidate window; `None` until painted.
    pub(crate) fn input_area(&self) -> Option<(usize, usize, usize)> {
        let ((_, s, _), _, at) = self.open.as_ref()?.painted.as_ref()?;
        Some((
            at.0 + ((PAD + ICON + GAP) * s).round() as usize,
            at.1,
            (INPUT_H * s).round() as usize,
        ))
    }

    /// The last painting and its place, while open.
    pub(crate) fn painted(&self) -> Option<(&Pixmap, (usize, usize))> {
        let (_, painted, at) = self.open.as_ref()?.painted.as_ref()?;
        Some((&painted.pop.pixmap, *at))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::Theme;
    use crate::gui::palette::{Cmd, Entry, Id, Key, Out};

    fn entries(n: usize) -> Vec<Entry> {
        (0..n)
            .map(|i| Entry {
                id: Id::Cmd(Cmd::Settings),
                label: format!("Command {i}"),
                detail: "detail".into(),
                enabled: i != 1,
                current: i == 0,
            })
            .collect()
    }

    fn paint_at(p: &Palette, scale: f32) -> Painted {
        let chrome = Chrome::from_theme(&Theme::default());
        let mut font = UiText::embedded().expect("font");
        paint(p, None, (&chrome, scale), &mut font)
    }

    /// Paints a pairing code of 22 x 22 modules (dark on the diagonal) and
    /// checks both inks reach the pixels, whatever the theme.
    #[test]
    fn the_pairing_code_is_dark_on_light_in_both_themes() {
        let mut text = String::new();
        for line in 0..11 {
            for x in 0..22 {
                text.push(match (x == 2 * line, x == 2 * line + 1) {
                    (true, _) => '\u{2584}',
                    (_, true) => '\u{2580}',
                    _ => '\u{2588}',
                });
            }
            text.push('\n');
        }
        let mut p = Palette::open(
            vec![Entry {
                id: Id::Pair,
                label: "Pair a device".into(),
                detail: String::new(),
                enabled: true,
                current: false,
            }],
            0,
        );
        p.key(Key::Enter);
        p.key(Key::Char("ts:a".into()));
        p.key(Key::Enter);
        p.consent(Ok("ok".into()));
        let Out::Pair { ask, .. } = p.key(Key::Char("y".into())) else {
            panic!("y confirms");
        };
        p.paired(ask, Ok(format!("{text}link\nvalid until 5")));
        for bg in [0x101418, 0xF4F6F5] {
            let theme = Theme {
                bg,
                ..Theme::default()
            };
            let chrome = Chrome::from_theme(&theme);
            let mut font = UiText::embedded().expect("font");
            let painted = paint(&p, None, (&chrome, 1.0), &mut font);
            let px = painted.pop.pixmap.pixels();
            let ink = px.iter().filter(|&&c| c & 0xFFFFFF == QR_INK).count();
            let paper = px.iter().filter(|&&c| c & 0xFFFFFF == QR_PAPER).count();
            // At least the 22 dark and 462 light modules, 4 px a side each; text
            // and edges add a few more of either ink.
            assert!(ink >= 22 * 16, "dark modules: {ink}");
            assert!(paper >= (22 * 22 - 22) * 16, "light modules: {paper}");
        }
    }

    #[test]
    fn the_panel_is_560_wide_and_rows_are_hittable() {
        let p = Palette::open(entries(3), 0);
        let painted = paint_at(&p, 1.0);
        assert_eq!(painted.pop.pixmap.width, 560);
        let (rect, line) = painted.pop.rows[0];
        assert_eq!(painted.hit(rect.x + 5.0, rect.y + 5.0), Some((line, false)));
        assert_eq!(painted.hit(5.0, 5.0), None, "the search row is no row");
    }

    #[test]
    fn a_long_list_is_capped_at_eight_rows() {
        let few = paint_at(&Palette::open(entries(3), 0), 1.0);
        let many = paint_at(&Palette::open(entries(40), 0), 1.0);
        assert!(many.pop.pixmap.height > few.pop.pixmap.height);
        let shorter = paint_at(&Palette::open(entries(5), 0), 1.0);
        let taller = paint_at(&Palette::open(entries(60), 0), 1.0);
        assert!(taller.pop.pixmap.height >= shorter.pop.pixmap.height);
        assert!(
            f32::from(taller.pop.pixmap.height as u16)
                <= 2.0 + 44.0 + 1.0 + 28.0 + 8.0 * 40.0 + 34.0 + 40.0
        );
    }

    #[test]
    fn the_browse_adds_a_path_line_and_folder_rows_have_a_chevron() {
        let mut p = Palette::open(
            vec![Entry {
                id: Id::GoTo,
                label: "Go to directory".into(),
                detail: String::new(),
                enabled: true,
                current: false,
            }],
            0,
        );
        let plain = paint_at(&p, 1.0).pop.pixmap.height;
        let Out::List { ask, .. } = p.key(Key::Enter) else {
            panic!("no listing asked");
        };
        p.listed(ask, Ok("/home/me\nd\tsrc".into()));
        let painted = paint_at(&p, 1.0);
        assert!(!painted.chevrons.is_empty());
        assert!(painted.pop.pixmap.height > plain - 40);
        let (rect, line) = painted.chevrons[0];
        assert_eq!(
            painted.hit(rect.x + rect.w - 5.0, rect.y + 5.0),
            Some((line, true))
        );
    }

    #[test]
    fn requests_stay_unique_across_openings() {
        let go = || {
            vec![Entry {
                id: Id::GoTo,
                label: "Go".into(),
                detail: String::new(),
                enabled: true,
                current: false,
            }]
        };
        let mut ui = PaletteUi::new().expect("font");
        ui.open(go());
        let Some(Out::List { ask: old, .. }) = ui.key(Key::Enter) else {
            panic!("no listing asked");
        };
        ui.close();
        ui.open(go());
        let Some(Out::List { ask: new, .. }) = ui.key(Key::Enter) else {
            panic!("no listing asked");
        };
        assert_ne!(old, new);
        assert!(ui.browsing());
    }

    #[test]
    fn a_larger_scale_scales_the_panel() {
        let p = Palette::open(entries(3), 0);
        let one = paint_at(&p, 1.0);
        let two = paint_at(&p, 2.0);
        assert_eq!(two.pop.pixmap.width, 2 * one.pop.pixmap.width);
        assert!(two.pop.pixmap.height >= 2 * one.pop.pixmap.height - 2);
    }

    #[test]
    fn a_long_composition_clips_without_splitting_a_character() {
        let mut p = Palette::open(entries(3), 0);
        let _ = p.key(Key::Char("a".into()));
        p.set_preedit(&"日本語の長い変換候補".repeat(8));
        paint_at(&p, 1.0);
        p.set_preedit("é");
        paint_at(&p, 2.0);
    }
}
