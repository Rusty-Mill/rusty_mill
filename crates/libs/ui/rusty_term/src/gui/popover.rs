//! An attached window's popovers: the session switcher under the session
//! chip (gui-design F4, D60) and the detached blocks under their chip (F6,
//! D61). Each is a panel with a header and rows, and the switcher a footer
//! of keys.
//!
//! Pure: [`paint`] draws a [`Menu`] into a see-through [`Pop`] with the
//! rows a click can hit; [`start`], [`step`] and [`pick`] are its keyboard
//! rules, and [`Popover`] keeps one open. Sizes are the pack's logical px
//! times the DPI scale.

use super::blocks::{Glyph, Ink, ink, paint_glyph};
use super::chrome::Chrome;
use super::paint::{Pixmap, Rect, icons, mix};
use super::ribbon::{Cap, keycap};
use super::source::{HostGroup, HostState, Peer, SessionChoice};
use super::text::{UiText, Weight};
use std::time::Duration;

/// The switcher's and the detached list's widths.
pub(crate) const SWITCHER_W: f32 = 360.0;
pub(crate) const DETACHED_W: f32 = 340.0;
/// The hidden hosted tabs' list: its width, and the space above and below
/// its rows in place of a header (D1088).
pub(crate) const MORE_W: f32 = 240.0;
const MORE_PAD: f32 = 6.0;
/// Corner radius and border.
const RADIUS: f32 = 9.0;
const BORDER: f32 = 1.0;
/// The panels' top, 3 px under the strip's chips (y 46 in the 52 px
/// strip), and the switcher's left edge, on the session chip's.
pub(crate) const TOP: f32 = 46.0;
pub(crate) const SWITCHER_X: f32 = 14.0;
/// Header: padding (top, left, bottom) and text size.
const HEAD_PAD: (f32, f32, f32) = (10.0, 14.0, 4.0);
const HEAD_PX: f32 = 11.0;
/// A line of 11 px text.
const HEAD_LINE: f32 = 15.0;
/// Session rows: least height, padding (left, right), the current row's
/// bar, and the gap between parts.
const ROW_H: f32 = 44.0;
const ROW_PAD: (f32, f32) = (17.0, 14.0);
const BAR: f32 = 3.0;
const GAP: f32 = 10.0;
/// A host group's header after the first: the extra top padding, over
/// the 1 px rule (gui-design D102).
const GROUP_PAD: f32 = 6.0;
/// "Connecting" and the like at the header's right: the spinner, and the
/// gap before its word.
const STATUS_ICON: f32 = 12.0;
const STATUS_GAP: f32 = 6.0;
/// A host's one-row notes ("No sessions") and the down row's small button.
const NOTE_H: f32 = 32.0;
const SMALL_H: f32 = 24.0;
const SMALL_PAD: f32 = 10.0;
/// Detached rows: least height and side padding.
const DETACHED_H: f32 = 52.0;
const DETACHED_PAD: f32 = 14.0;
/// Name and detail sizes, and their line heights with the 2 px between.
const NAME_PX: f32 = 13.0;
const DETAIL_PX: f32 = 12.0;
const NAME_LINE: f32 = 17.0;
const DETAIL_LINE: f32 = 16.0;
const LINE_GAP: f32 = 2.0;
const ICON: f32 = 16.0;
const CHECK_STROKE: f32 = 1.8;
/// Menu items' height under the sessions' rule.
const ITEM_H: f32 = 36.0;
/// A primary button: height, side padding, radius and text size.
const BUTTON_H: f32 = 28.0;
const BUTTON_PAD: f32 = 12.0;
const BUTTON_R: f32 = 6.0;
/// Footer height, side padding, space between groups and before a label.
pub(crate) const FOOT_H: f32 = 34.0;
const FOOT_PAD: f32 = 14.0;
const FOOT_GAP: f32 = 16.0;
const KEY_GAP: f32 = 6.0;
/// The selection ring, inset in its row.
const RING: f32 = 2.0;
/// A disabled row's opacity (D26).
const DISABLED: f32 = 0.45;

/// The switcher's footer: its keys and what they do.
const FOOTER: [(&[&str], &str); 3] = [
    (&["Up", "Down"], "Move"),
    (&["Enter"], "Switch"),
    (&["Esc"], "Close"),
];

/// Which popover a menu is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Kind {
    /// The session switcher (D60).
    Switcher,
    /// The detached blocks (D61).
    Detached,
    /// What to do with one session across windows (C64, D93).
    Actions,
    /// The hosted tabs that don't fit the strip (D1087, D1088).
    More,
}

/// A popover's content: a header over rows.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Menu {
    pub kind: Kind,
    pub header: String,
    pub rows: Vec<Row>,
}

/// One row of a popover.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Row {
    /// A session to switch to.
    Session(SessionChoice),
    /// A menu item, under a rule after the sessions (D45 b).
    Item(String),
    /// A detached block to reattach.
    Detached(DetachedRow),
    /// The head of another host's group (C58, D102); never picked.
    Group(GroupRow),
    /// A session of another host.
    Remote(u64, SessionChoice),
    /// A host that gave no sessions, with the button that tries again.
    Down(DownRow),
    /// A host's one-line note, "No sessions"; never picked.
    Note(String),
    /// A session action across windows (C64, D93, D94).
    Act(ActRow),
    /// Hosted app tab `n` that the strip has no room for (D1088).
    Hosted(usize, &'static str),
}

/// The head of another host's group: its name and, while it connects, a
/// word at the right (gui-design D102).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct GroupRow {
    pub name: String,
    pub status: Option<&'static str>,
}

/// A host that can't be listed: what failed, and its one button.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct DownRow {
    pub host: u64,
    pub name: String,
    /// The token was refused: "Sign in again", else "Retry".
    pub refused: bool,
    /// A Retry is in flight: the button is dimmed and does nothing.
    pub busy: bool,
}

/// An action row: its label over a slate detail line, dimmed to 45 % when
/// it can't be picked (D93: "No other windows", "Only session").
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct ActRow {
    pub label: String,
    pub detail: Option<String>,
    pub enabled: bool,
}

/// A detached block as its row shows it (D61).
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct DetachedRow {
    pub key: u64,
    pub name: String,
    /// "{state}, detached {age}".
    pub detail: String,
    pub lead: Option<(Glyph, Ink)>,
}

/// What a row asks for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Pick {
    /// Show the session with this key.
    Session(u64),
    /// Run menu item `i`, counted among the items.
    Item(usize),
    /// Put the block with this key back in the layout.
    Reattach(u64),
    /// Run action `i` of the actions menu (C64).
    Act(usize),
    /// Show session `key` of host `host` (C58).
    Remote(u64, u64),
    /// Try host `host` again, or sign in to it again (C58).
    Retry(u64),
    /// Show hosted app tab `n` (D1088).
    Hosted(usize),
}

/// A painted popover: its pixels and each row's box, by row.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Pop {
    pub pixmap: Pixmap,
    pub rows: Vec<(Rect, usize)>,
}

impl Pop {
    /// The row under `(x, y)`, in the pop's own px, if any.
    pub(crate) fn row(&self, x: f32, y: f32) -> Option<usize> {
        self.rows
            .iter()
            .find(|(r, _)| r.contains(x, y))
            .map(|&(_, i)| i)
    }

    /// Whether `(x, y)`, in the pop's own px, is on it.
    pub(crate) fn contains(&self, x: f32, y: f32) -> bool {
        x >= 0.0 && y >= 0.0 && x < self.pixmap.width as f32 && y < self.pixmap.height as f32
    }
}

/// What tells two versions of a row apart as the same row.
#[derive(Clone, Debug, PartialEq, Eq)]
enum RowId {
    Session(u64),
    Item(String),
    Detached(u64),
    Act(String),
    Group(String),
    Remote(u64, u64),
    Down(u64),
    Note(String),
    Hosted(usize),
}

impl Row {
    fn id(&self) -> RowId {
        match self {
            Row::Session(s) => RowId::Session(s.key),
            Row::Item(label) => RowId::Item(label.clone()),
            Row::Detached(d) => RowId::Detached(d.key),
            Row::Act(a) => RowId::Act(a.label.clone()),
            Row::Group(g) => RowId::Group(g.name.clone()),
            Row::Remote(host, s) => RowId::Remote(*host, s.key),
            Row::Down(d) => RowId::Down(d.host),
            Row::Note(text) => RowId::Note(text.clone()),
            Row::Hosted(n, _) => RowId::Hosted(*n),
        }
    }

    /// Whether it can be picked: a session needs blocks to show (D60).
    fn enabled(&self) -> bool {
        match self {
            Row::Session(s) => s.can_show,
            Row::Item(_) | Row::Detached(_) | Row::Hosted(..) => true,
            Row::Act(a) => a.enabled,
            Row::Remote(_, s) => s.can_show,
            Row::Down(d) => !d.busy,
            Row::Group(_) | Row::Note(_) => false,
        }
    }

    fn height(&self) -> f32 {
        match self {
            Row::Session(_) => ROW_H,
            Row::Item(_) => ITEM_H,
            Row::Detached(_) => DETACHED_H,
            Row::Act(a) if a.detail.is_some() => ROW_H,
            Row::Act(_) => ITEM_H,
            Row::Remote(..) | Row::Down(_) => ROW_H,
            Row::Group(_) => GROUP_PAD + HEAD_PAD.0 + HEAD_LINE + HEAD_PAD.2,
            Row::Note(_) => NOTE_H,
            Row::Hosted(..) => ROW_H,
        }
    }
}

impl Menu {
    fn enabled(&self, i: usize) -> bool {
        self.rows.get(i).is_some_and(Row::enabled)
    }

    fn width(&self) -> f32 {
        match self.kind {
            Kind::Switcher => SWITCHER_W,
            Kind::Detached | Kind::Actions => DETACHED_W,
            Kind::More => MORE_W,
        }
    }

    /// Whether a rule goes before row `i`: a host's group (D102), or the
    /// first item after other rows.
    fn rule_before(&self, i: usize) -> bool {
        match self.rows[i] {
            Row::Group(_) => i > 0,
            Row::Item(_) => i > 0 && !matches!(self.rows[i - 1], Row::Item(_)),
            _ => false,
        }
    }

    /// The panel's height in px at `s`.
    fn height(&self, s: f32) -> f32 {
        let rules = (0..self.rows.len())
            .filter(|&i| self.rule_before(i))
            .count();
        let rows: f32 = self.rows.iter().map(Row::height).sum();
        let foot = match self.kind {
            Kind::Switcher => FOOT_H,
            Kind::Detached | Kind::Actions | Kind::More => 0.0,
        };
        let head = match self.kind {
            Kind::More => 2.0 * MORE_PAD,
            _ => HEAD_PAD.0 + HEAD_LINE + HEAD_PAD.2,
        };
        (2.0 * BORDER + head + rows + rules as f32 * BORDER + foot) * s
    }
}

/// The row the keyboard starts on: the current session's, else the
/// first that can be picked, else the first.
pub(crate) fn start(menu: &Menu) -> usize {
    let current = |r: &Row| matches!(r, Row::Session(s) if s.current);
    menu.rows
        .iter()
        .position(current)
        .or_else(|| menu.rows.iter().position(Row::enabled))
        .unwrap_or(0)
}

/// The next row from `from` that can be picked, wrapping; `from` itself
/// when no other can.
pub(crate) fn step(menu: &Menu, from: usize, forward: bool) -> usize {
    let n = menu.rows.len();
    if n == 0 {
        return 0;
    }
    (1..n)
        .map(|d| {
            if forward {
                (from + d) % n
            } else {
                (from + n - d % n) % n
            }
        })
        .find(|&i| menu.enabled(i))
        .unwrap_or(from)
}

/// What row `i` asks for; `None` for a disabled or missing row.
pub(crate) fn pick(menu: &Menu, i: usize) -> Option<Pick> {
    if !menu.enabled(i) {
        return None;
    }
    Some(match &menu.rows[i] {
        Row::Session(s) => Pick::Session(s.key),
        Row::Item(_) => Pick::Item(
            menu.rows[..i]
                .iter()
                .filter(|r| matches!(r, Row::Item(_)))
                .count(),
        ),
        Row::Detached(d) => Pick::Reattach(d.key),
        Row::Remote(host, s) => Pick::Remote(*host, s.key),
        Row::Down(d) => Pick::Retry(d.host),
        Row::Hosted(n, _) => Pick::Hosted(*n),
        Row::Group(_) | Row::Note(_) => return None,
        Row::Act(_) => Pick::Act(
            menu.rows[..i]
                .iter()
                .filter(|r| matches!(r, Row::Act(_)) && r.enabled())
                .count(),
        ),
    })
}

/// What an actions row does (C64, gui-design D93).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ShowAction {
    /// Show the session in a new window of its own.
    OpenNew,
    /// Show it in window `key` and leave it here.
    MoveTo(u64),
    /// Show it in every other window.
    All,
}

/// The actions menu's rows for session `key` (C64, gui-design D93, D94),
/// each with what it does. With other windows, "Move to another window"
/// is a row per window; with none it is one disabled row saying so, and
/// so is "Only session" for the one session there is.
pub(crate) fn actions(sessions: &[SessionChoice], peers: &[Peer]) -> (Vec<ShowAction>, Vec<Row>) {
    let row = |label: &str, detail: Option<&str>, enabled| {
        Row::Act(ActRow {
            label: label.to_owned(),
            detail: detail.map(str::to_owned),
            enabled,
        })
    };
    let mut acts = vec![ShowAction::OpenNew];
    let mut rows = vec![row("Open in new window", None, true)];
    if peers.is_empty() {
        rows.push(row(
            "Move to another window",
            Some("No other windows"),
            false,
        ));
    } else if sessions.len() < 2 {
        rows.push(row("Move to another window", Some("Only session"), false));
    } else {
        for peer in peers {
            acts.push(ShowAction::MoveTo(peer.key));
            rows.push(row(&format!("Move to {}", peer.label), None, true));
        }
    }
    if peers.is_empty() {
        rows.push(row("Show in every window", Some("No other windows"), false));
    } else {
        acts.push(ShowAction::All);
        rows.push(row("Show in every window", None, true));
    }
    // A disabled row has no action: `pick` skips it, so keep the lists
    // aligned by counting enabled rows only.
    (acts, rows)
}

/// An attached window's popover: closed, or open on a menu at a place,
/// with a row selected and its last painting.
pub(crate) struct Popover {
    text: UiText,
    open: Option<Open>,
}

/// An open popover.
struct Open {
    menu: Menu,
    /// Its top-left corner, window px.
    at: (usize, usize),
    sel: usize,
    hover: Option<usize>,
    painted: Option<((Chrome, f32), Pop)>,
}

impl Popover {
    /// A closed popover; `None` if the interface font is broken.
    pub(crate) fn new() -> Option<Self> {
        Some(Self {
            text: UiText::embedded()?,
            open: None,
        })
    }

    /// Which popover is open, if any.
    pub(crate) fn kind(&self) -> Option<Kind> {
        self.open.as_ref().map(|o| o.menu.kind)
    }

    /// Open `menu` at window px `at`, the [`start`] row selected.
    pub(crate) fn open(&mut self, menu: Menu, at: (usize, usize)) {
        let sel = start(&menu);
        self.open = Some(Open {
            menu,
            at,
            sel,
            hover: None,
            painted: None,
        });
    }

    pub(crate) fn close(&mut self) {
        self.open = None;
    }

    /// The open menu's rows now (D60: rows update live); the selection
    /// stays on its row while it is there. A menu left with no rows
    /// closes.
    pub(crate) fn update(&mut self, rows: Vec<Row>) {
        let Some(open) = &mut self.open else {
            return;
        };
        if open.menu.rows == rows {
            return;
        }
        if rows.is_empty() {
            self.open = None;
            return;
        }
        let picked = open.menu.rows.get(open.sel).map(Row::id);
        open.menu.rows = rows;
        open.sel = picked
            .and_then(|id| open.menu.rows.iter().position(|r| r.id() == id))
            .unwrap_or_else(|| start(&open.menu));
        open.hover = None;
        open.painted = None;
    }

    /// Move the selection to the next row that can be picked.
    pub(crate) fn step(&mut self, forward: bool) {
        if let Some(open) = &mut self.open {
            open.sel = step(&open.menu, open.sel, forward);
            open.painted = None;
        }
    }

    /// What the selected row asks for.
    pub(crate) fn selected(&self) -> Option<Pick> {
        let open = self.open.as_ref()?;
        pick(&open.menu, open.sel)
    }

    /// Whether session `key` is the one shown.
    pub(crate) fn is_current(&self, key: u64) -> bool {
        self.open.as_ref().is_some_and(|o| {
            o.menu
                .rows
                .iter()
                .any(|r| matches!(r, Row::Session(s) if s.key == key && s.current))
        })
    }

    /// The row at window px `(x, y)`, and whether the point is on the
    /// popover at all.
    pub(crate) fn hit(&self, x: f64, y: f64) -> (Option<Pick>, bool) {
        let Some(open) = &self.open else {
            return (None, false);
        };
        let Some((_, pop)) = &open.painted else {
            return (None, false);
        };
        let (px, py) = ((x - open.at.0 as f64) as f32, (y - open.at.1 as f64) as f32);
        let row = pop.row(px, py).and_then(|i| pick(&open.menu, i));
        (row, pop.contains(px, py))
    }

    /// The pointer moved to window px `(x, y)`; whether the lit row
    /// changed.
    pub(crate) fn hover(&mut self, x: f64, y: f64) -> bool {
        let Some(open) = &mut self.open else {
            return false;
        };
        let row = open.painted.as_ref().and_then(|(_, pop)| {
            pop.row((x - open.at.0 as f64) as f32, (y - open.at.1 as f64) as f32)
        });
        let row = row.filter(|&i| open.menu.enabled(i));
        if open.hover == row {
            return false;
        }
        open.hover = row;
        open.painted = None;
        true
    }

    /// Paint for `chrome` at `scale`, unless the last painting is that.
    pub(crate) fn repaint(&mut self, chrome: Chrome, scale: f32) {
        let Some(open) = &mut self.open else {
            return;
        };
        let look = (chrome, scale);
        if matches!(&open.painted, Some((l, _)) if *l == look) {
            return;
        }
        let pop = paint(
            &open.menu,
            open.sel,
            open.hover,
            (&chrome, scale),
            &mut self.text,
        );
        open.painted = Some((look, pop));
    }

    /// The last painting and its place, while open.
    pub(crate) fn painted(&self) -> Option<(&Pixmap, (usize, usize))> {
        let open = self.open.as_ref()?;
        open.painted.as_ref().map(|(_, p)| (&p.pixmap, open.at))
    }
}

/// A detached row's detail (D61): "{state}, detached {age}", or
/// "{state}, detached" when the block was detached before this client
/// saw it go.
pub(crate) fn detached_detail(state: &str, age: Option<Duration>) -> String {
    match age {
        Some(age) => format!("{state}, detached {}", ago(age)),
        None => format!("{state}, detached"),
    }
}

/// "just now" under a minute, then "{n} min ago", then "{n} h ago".
pub(super) fn ago(age: Duration) -> String {
    let secs = age.as_secs();
    match secs {
        0..60 => "just now".to_owned(),
        60..3600 => format!("{} min ago", secs / 60),
        _ => format!("{} h ago", secs / 3600),
    }
}

/// "{n} windows, {m} clients", singular for one.
fn detail(s: &SessionChoice) -> String {
    let plural = |n: usize, one: &str| match n {
        1 => format!("1 {one}"),
        n => format!("{n} {one}s"),
    };
    format!(
        "{}, {}",
        plural(s.windows, "window"),
        plural(s.clients, "client")
    )
}

/// Paint `menu` with row `sel` selected and `hover` under the pointer.
pub(crate) fn paint(
    menu: &Menu,
    sel: usize,
    hover: Option<usize>,
    (c, s): (&Chrome, f32),
    font: &mut UiText,
) -> Pop {
    let (w, h) = ((menu.width() * s).round(), menu.height(s).round());
    let mut out = Pixmap::clear(w as usize, h as usize);
    let panel = Rect {
        x: 0.0,
        y: 0.0,
        w,
        h,
    };
    out.fill(panel, RADIUS * s, c.raised);
    let inner = |y: f32, rh: f32| Rect {
        x: BORDER * s,
        y,
        w: w - 2.0 * BORDER * s,
        h: rh,
    };
    let mut rows = Vec::new();

    let y = if menu.kind == Kind::More {
        (BORDER + MORE_PAD) * s
    } else {
        paint_header(&mut out, &menu.header, w, (c, s), font)
    };
    let mut y = y;

    for (i, row) in menu.rows.iter().enumerate() {
        if menu.rule_before(i) {
            out.fill(inner(y, BORDER * s), 0.0, c.line);
            y += BORDER * s;
        }
        let r = inner(y, row.height() * s);
        let hovered = hover == Some(i);
        match row {
            Row::Session(session) => paint_session(&mut out, session, r, hovered, (c, s), font),
            Row::Item(label) => paint_item(&mut out, label, r, hovered, (c, s), font),
            Row::Detached(d) => paint_detached(&mut out, d, r, hovered, (c, s), font),
            Row::Act(a) => paint_act(&mut out, a, r, hovered, (c, s), font),
            Row::Group(g) => paint_group(&mut out, g, r, (c, s), font),
            Row::Remote(_, session) => paint_session(&mut out, session, r, hovered, (c, s), font),
            Row::Down(d) => paint_down(&mut out, d, r, hovered, (c, s), font),
            Row::Note(text) => paint_note(&mut out, text, r, (c, s), font),
            Row::Hosted(_, label) => paint_hosted(&mut out, label, r, hovered, (c, s), font),
        }
        rows.push((r, i));
        y += row.height() * s;
    }
    if let Some(&(r, _)) = rows.iter().find(|&&(_, i)| i == sel) {
        out.border(r, 0.0, RING * s, c.accent);
    }
    if menu.kind == Kind::Switcher {
        paint_footer(&mut out, panel, y, (c, s), font, &FOOTER);
    }
    out.border(panel, RADIUS * s, BORDER * s, c.line);
    Pop { pixmap: out, rows }
}

/// A popover's header line, `w` wide; returns where the rows start.
fn paint_header(
    out: &mut Pixmap,
    header: &str,
    w: f32,
    (c, s): (&Chrome, f32),
    font: &mut UiText,
) -> f32 {
    let y = BORDER * s + HEAD_PAD.0 * s;
    let base = y + HEAD_LINE * s / 2.0 + font.centre_drop(HEAD_PX * s);
    let room = w - 2.0 * HEAD_PAD.1 * s;
    let header = font.fit(header, Weight::Regular, HEAD_PX * s, room);
    out.text(
        font,
        &header,
        Weight::Regular,
        HEAD_PX * s,
        HEAD_PAD.1 * s,
        base,
        c.muted,
    );
    y + (HEAD_LINE + HEAD_PAD.2) * s
}

/// A hidden hosted tab's row in `r`: its name (D1088).
fn paint_hosted(
    out: &mut Pixmap,
    label: &str,
    r: Rect,
    hovered: bool,
    (c, s): (&Chrome, f32),
    font: &mut UiText,
) {
    if hovered {
        out.fill(r, 0.0, c.hover);
    }
    let base = r.y + r.h / 2.0 + font.centre_drop(NAME_PX * s);
    let x = r.x + ROW_PAD.0 * s;
    out.text(font, label, Weight::Medium, NAME_PX * s, x, base, c.text);
}

/// A footer of `keys` and what they do, from `y` down, its bottom
/// corners the panel's.
pub(crate) fn paint_footer(
    out: &mut Pixmap,
    panel: Rect,
    y: f32,
    (c, s): (&Chrome, f32),
    font: &mut UiText,
    keys: &[(&[&str], &str)],
) -> f32 {
    let foot = Rect {
        x: 0.0,
        y,
        w: panel.w,
        h: panel.h - y,
    };
    out.fill_part(panel, RADIUS * s, foot, c.sunk);
    out.fill(
        Rect {
            x: BORDER * s,
            y,
            w: panel.w - 2.0 * BORDER * s,
            h: BORDER * s,
        },
        0.0,
        c.line,
    );
    let mid = y + BORDER * s + (FOOT_H - BORDER) * s / 2.0;
    let base = mid + font.centre_drop(DETAIL_PX * s);
    let mut x = FOOT_PAD * s;
    for (caps, label) in keys {
        for k in *caps {
            x += keycap(out, font, k, (x, mid), Cap::Plain, (c, s)) + KEY_GAP * s;
        }
        x += out.text(
            font,
            label,
            Weight::Regular,
            DETAIL_PX * s,
            x,
            base,
            c.muted,
        );
        x += FOOT_GAP * s;
    }
    x
}

/// A name over a detail line in `r`, from `x` to `right`, in `name_ink`
/// and `detail_ink`.
#[allow(clippy::too_many_arguments)]
fn two_lines(
    out: &mut Pixmap,
    (name, detail): (&str, &str),
    r: Rect,
    (x, right): (f32, f32),
    (name_ink, detail_ink): (u32, u32),
    s: f32,
    font: &mut UiText,
) {
    let room = (right - x).max(0.0);
    let top = r.y + (r.h - (NAME_LINE + LINE_GAP + DETAIL_LINE) * s) / 2.0;
    let name = font.fit(name, Weight::Medium, NAME_PX * s, room);
    let base = top + NAME_LINE * s / 2.0 + font.centre_drop(NAME_PX * s);
    out.text(font, &name, Weight::Medium, NAME_PX * s, x, base, name_ink);
    let line = font.fit(detail, Weight::Regular, DETAIL_PX * s, room);
    let mid = top + (NAME_LINE + LINE_GAP + DETAIL_LINE / 2.0) * s;
    let base = mid + font.centre_drop(DETAIL_PX * s);
    out.text(
        font,
        &line,
        Weight::Regular,
        DETAIL_PX * s,
        x,
        base,
        detail_ink,
    );
}

/// One session's row in `r`: its name over its windows and clients, and
/// the current one's bar, check and "Current".
fn paint_session(
    out: &mut Pixmap,
    session: &SessionChoice,
    r: Rect,
    hovered: bool,
    (c, s): (&Chrome, f32),
    font: &mut UiText,
) {
    let fill = match (session.current, hovered && session.can_show) {
        (_, true) => Some(c.hover),
        (true, false) => Some(c.base),
        (false, false) => None,
    };
    if let Some(fill) = fill {
        out.fill(r, 0.0, fill);
    }
    let under = fill.unwrap_or(c.raised);
    let shade = |color: u32| {
        if session.can_show {
            color
        } else {
            mix(under, color, DISABLED)
        }
    };
    let mut right = r.x + r.w - ROW_PAD.1 * s;
    if session.current {
        out.fill(Rect { w: BAR * s, ..r }, 0.0, c.accent);
        right -= font.width("Current", Weight::Medium, DETAIL_PX * s);
        let base = r.y + r.h / 2.0 + font.centre_drop(DETAIL_PX * s);
        out.text(
            font,
            "Current",
            Weight::Medium,
            DETAIL_PX * s,
            right,
            base,
            c.text,
        );
        right -= (GAP + ICON) * s;
        let iy = r.y + (r.h - ICON * s) / 2.0;
        out.icon(
            icons::CHECK,
            right,
            iy,
            ICON * s,
            CHECK_STROKE * s,
            c.accent,
        );
        right -= GAP * s;
    }
    two_lines(
        out,
        (&session.name, &detail(session)),
        r,
        (r.x + ROW_PAD.0 * s, right),
        (shade(c.text), shade(c.muted)),
        s,
        font,
    );
}

/// A host group's header in `r`: its name, and at the right the word for a
/// host not connected yet or again, after a static spinner (D102, D27).
fn paint_group(out: &mut Pixmap, g: &GroupRow, r: Rect, (c, s): (&Chrome, f32), font: &mut UiText) {
    let mid = r.y + (GROUP_PAD + HEAD_PAD.0) * s + HEAD_LINE * s / 2.0;
    let base = mid + font.centre_drop(HEAD_PX * s);
    let mut right = r.x + r.w - HEAD_PAD.1 * s;
    if let Some(word) = g.status {
        let w = font.width(word, Weight::Regular, HEAD_PX * s);
        right -= w;
        out.text(
            font,
            word,
            Weight::Regular,
            HEAD_PX * s,
            right,
            base,
            c.muted,
        );
        right -= (STATUS_GAP + STATUS_ICON) * s;
        let icon = Rect {
            x: right,
            y: mid - STATUS_ICON * s / 2.0,
            w: STATUS_ICON * s,
            h: STATUS_ICON * s,
        };
        paint_glyph(
            out,
            Glyph::Spinner,
            icon.x,
            icon.y,
            s * STATUS_ICON / ICON,
            c.muted,
            c.line,
        );
        right -= STATUS_GAP * s;
    }
    let x = r.x + HEAD_PAD.1 * s;
    let name = font.fit(&g.name, Weight::Regular, HEAD_PX * s, (right - x).max(0.0));
    out.text(font, &name, Weight::Regular, HEAD_PX * s, x, base, c.muted);
}

/// A host's down row in `r`: the oxide alert, what failed over what to
/// check, and the button, which the whole row presses (D102).
fn paint_down(
    out: &mut Pixmap,
    d: &DownRow,
    r: Rect,
    hovered: bool,
    (c, s): (&Chrome, f32),
    font: &mut UiText,
) {
    if hovered && !d.busy {
        out.fill(r, 0.0, c.hover);
    }
    let under = if hovered && !d.busy {
        c.hover
    } else {
        c.raised
    };
    let label = if d.refused { "Sign in again" } else { "Retry" };
    let bw = font.width(label, Weight::Medium, DETAIL_PX * s) + 2.0 * SMALL_PAD * s;
    let button = Rect {
        x: r.x + r.w - ROW_PAD.1 * s - bw,
        y: r.y + (r.h - SMALL_H * s) / 2.0,
        w: bw,
        h: SMALL_H * s,
    };
    // "Sign in again" is the primary button, "Retry" the secondary (D62).
    let (fill, ink) = if d.refused {
        (c.accent, c.on_accent)
    } else {
        (c.raised, c.text)
    };
    out.fill(button, BUTTON_R * s, fill);
    if !d.refused {
        out.border(button, BUTTON_R * s, s.max(1.0).round(), c.line);
    }
    let base = button.y + button.h / 2.0 + font.centre_drop(DETAIL_PX * s);
    let tx = button.x + SMALL_PAD * s;
    out.text(font, label, Weight::Medium, DETAIL_PX * s, tx, base, ink);
    if d.busy {
        out.fade(button, under, DISABLED);
    }
    let iy = r.y + (r.h - ICON * s) / 2.0;
    let x = r.x + ROW_PAD.0 * s;
    out.icon(icons::ALERT, x, iy, ICON * s, CHECK_STROKE * s, c.failure);
    let (title, hint) = match d.refused {
        true => (
            format!("{} rejected this client's token", d.name),
            "The token expired or was revoked.",
        ),
        false => (
            format!("Can't reach {}", d.name),
            "Check the network and that rusty_mux is running there.",
        ),
    };
    two_lines(
        out,
        (&title, hint),
        r,
        (x + (ICON + GAP) * s, button.x - GAP * s),
        (c.text, c.muted),
        s,
        font,
    );
}

/// A host's one-line note in `r`.
fn paint_note(out: &mut Pixmap, text: &str, r: Rect, (c, s): (&Chrome, f32), font: &mut UiText) {
    let base = r.y + r.h / 2.0 + font.centre_drop(DETAIL_PX * s);
    let x = r.x + ROW_PAD.0 * s;
    out.text(font, text, Weight::Regular, DETAIL_PX * s, x, base, c.muted);
}

/// The rows of the other hosts' groups (C58, gui-design D102), in order.
/// A host that is connecting or reconnecting keeps its sessions but none
/// can be picked; `offline` (this window's own link is down) dims all.
pub(crate) fn groups(hosts: &[HostGroup], offline: bool) -> Vec<Row> {
    let mut rows = Vec::new();
    for h in hosts {
        let status = match h.state {
            HostState::Connecting | HostState::Down { retrying: true } => Some("Connecting"),
            HostState::Reconnecting => Some("Reconnecting"),
            HostState::Up | HostState::Down { .. } | HostState::Refused => None,
        };
        rows.push(Row::Group(GroupRow {
            name: h.name.clone(),
            status,
        }));
        let live = h.state == HostState::Up && !offline;
        match h.state {
            HostState::Down { retrying } => rows.push(Row::Down(DownRow {
                host: h.key,
                name: h.name.clone(),
                refused: false,
                busy: retrying,
            })),
            HostState::Refused => rows.push(Row::Down(DownRow {
                host: h.key,
                name: h.name.clone(),
                refused: true,
                busy: false,
            })),
            HostState::Up if h.sessions.is_empty() => rows.push(Row::Note("No sessions".into())),
            _ => {}
        }
        rows.extend(h.sessions.iter().cloned().map(|mut s| {
            s.can_show &= live;
            Row::Remote(h.key, s)
        }));
    }
    rows
}

/// A menu item's row in `r`.
fn paint_item(
    out: &mut Pixmap,
    label: &str,
    r: Rect,
    hovered: bool,
    (c, s): (&Chrome, f32),
    font: &mut UiText,
) {
    if hovered {
        out.fill(r, 0.0, c.hover);
    }
    let base = r.y + r.h / 2.0 + font.centre_drop(NAME_PX * s);
    let x = r.x + ROW_PAD.0 * s;
    out.text(font, label, Weight::Regular, NAME_PX * s, x, base, c.text);
}

/// An action's row in `r`: its label, over its detail when it has one,
/// shaded when it can't be picked.
fn paint_act(
    out: &mut Pixmap,
    a: &ActRow,
    r: Rect,
    hovered: bool,
    (c, s): (&Chrome, f32),
    font: &mut UiText,
) {
    let hovered = hovered && a.enabled;
    if hovered {
        out.fill(r, 0.0, c.hover);
    }
    let under = if hovered { c.hover } else { c.raised };
    let shade = |color: u32| {
        if a.enabled {
            color
        } else {
            mix(under, color, DISABLED)
        }
    };
    let x = r.x + ROW_PAD.0 * s;
    let right = r.x + r.w - ROW_PAD.1 * s;
    match &a.detail {
        Some(detail) => two_lines(
            out,
            (&a.label, detail),
            r,
            (x, right),
            (shade(c.text), shade(c.muted)),
            s,
            font,
        ),
        None => {
            let base = r.y + r.h / 2.0 + font.centre_drop(NAME_PX * s);
            out.text(
                font,
                &a.label,
                Weight::Regular,
                NAME_PX * s,
                x,
                base,
                shade(c.text),
            );
        }
    }
}

/// A detached block's row in `r`: its lead glyph, its name over its state
/// and age, and a primary "Reattach" button.
fn paint_detached(
    out: &mut Pixmap,
    d: &DetachedRow,
    r: Rect,
    hovered: bool,
    (c, s): (&Chrome, f32),
    font: &mut UiText,
) {
    if hovered {
        out.fill(r, 0.0, c.hover);
    }
    let label = "Reattach";
    let bw = font.width(label, Weight::Medium, DETAIL_PX * s) + 2.0 * BUTTON_PAD * s;
    let button = Rect {
        x: r.x + r.w - DETACHED_PAD * s - bw,
        y: r.y + (r.h - BUTTON_H * s) / 2.0,
        w: bw,
        h: BUTTON_H * s,
    };
    out.fill(button, BUTTON_R * s, c.accent);
    let base = button.y + button.h / 2.0 + font.centre_drop(DETAIL_PX * s);
    out.text(
        font,
        label,
        Weight::Medium,
        DETAIL_PX * s,
        button.x + BUTTON_PAD * s,
        base,
        c.on_accent,
    );
    let mut x = r.x + DETACHED_PAD * s;
    if let Some((glyph, i)) = d.lead {
        let iy = r.y + (r.h - ICON * s) / 2.0;
        paint_glyph(out, glyph, x, iy, s, ink(c, i), c.line);
        x += (ICON + GAP) * s;
    }
    two_lines(
        out,
        (&d.name, &d.detail),
        r,
        (x, button.x - GAP * s),
        (c.text, c.muted),
        s,
        font,
    );
}

/// The footer's least width, for tests: every group fits the panel.
#[cfg(test)]
fn footer_width(s: f32, font: &UiText) -> f32 {
    use super::ribbon::keycap_width;
    FOOTER
        .iter()
        .map(|(keys, label)| {
            keys.iter()
                .map(|k| keycap_width(k, s, font) + KEY_GAP * s)
                .sum::<f32>()
                + font.width(label, Weight::Regular, DETAIL_PX * s)
        })
        .sum::<f32>()
        + 2.0 * (FOOT_GAP + FOOT_PAD) * s
}

#[cfg(test)]
mod tests {
    use super::*;

    fn chrome() -> Chrome {
        Chrome::from_theme(&crate::core::Theme::default())
    }

    fn session(key: u64, name: &str, current: bool, can_show: bool) -> Row {
        Row::Session(SessionChoice {
            key,
            name: name.into(),
            windows: 3,
            clients: 1,
            current,
            can_show,
        })
    }

    fn menu() -> Menu {
        Menu {
            kind: Kind::Switcher,
            header: "baileyai".into(),
            rows: vec![
                session(7, "rusty_mill", true, true),
                session(8, "empty", false, false),
                session(9, "agents-night", false, true),
                Row::Item("Settings".into()),
                Row::Item("Open config file".into()),
            ],
        }
    }

    fn detached() -> Menu {
        Menu {
            kind: Kind::Detached,
            header: "Detached blocks".into(),
            rows: vec![Row::Detached(DetachedRow {
                key: 4,
                name: "cargo watch -x check".into(),
                detail: "Idle, detached 4 min ago".into(),
                lead: Some((Glyph::Check, Ink::Success)),
            })],
        }
    }

    #[test]
    fn the_hidden_tabs_list_has_no_header_and_picks_the_tab() {
        let menu = Menu {
            kind: Kind::More,
            header: String::new(),
            rows: vec![Row::Hosted(1, "mill board"), Row::Hosted(2, "portfolio")],
        };
        let mut font = UiText::embedded().expect("embedded faces");
        let pop = paint(&menu, 0, None, (&chrome(), 1.0), &mut font);
        assert_eq!(pop.pixmap.width, MORE_W as usize);
        let tall = 2.0 * (BORDER + MORE_PAD + ROW_H);
        assert_eq!(pop.pixmap.height, tall as usize);
        assert_eq!(start(&menu), 0);
        assert_eq!(step(&menu, 0, true), 1);
        assert_eq!(pick(&menu, 1), Some(Pick::Hosted(2)));
    }

    #[test]
    fn rows_say_windows_and_clients_in_the_singular_for_one() {
        let mut s = SessionChoice {
            key: 1,
            name: "a".into(),
            windows: 3,
            clients: 1,
            current: false,
            can_show: true,
        };
        assert_eq!(detail(&s), "3 windows, 1 client");
        (s.windows, s.clients) = (1, 0);
        assert_eq!(detail(&s), "1 window, 0 clients");
    }

    #[test]
    fn the_keyboard_starts_on_current_and_skips_what_cannot_be_picked() {
        let m = menu();
        assert_eq!(start(&m), 0);
        assert_eq!(step(&m, 0, true), 2, "the empty session is skipped");
        assert_eq!(step(&m, 4, true), 0, "wraps");
        assert_eq!(step(&m, 0, false), 4, "wraps back to the last item");
        assert_eq!(pick(&m, 1), None);
        assert_eq!(pick(&m, 2), Some(Pick::Session(9)));
        assert_eq!(pick(&m, 3), Some(Pick::Item(0)));
        assert_eq!(pick(&m, 4), Some(Pick::Item(1)));
        // No current session (it ended): the first that can be picked.
        let none = Menu {
            rows: vec![session(1, "a", false, false), session(2, "b", false, true)],
            ..menu()
        };
        assert_eq!(start(&none), 1);
        assert_eq!(pick(&m, 5), None);
        assert_eq!(pick(&detached(), 0), Some(Pick::Reattach(4)));
        let none = Menu {
            rows: Vec::new(),
            ..m
        };
        assert_eq!(step(&none, 0, true), 0);
    }

    #[test]
    fn the_switcher_is_360_wide_with_a_row_per_session_and_item() {
        let c = chrome();
        let mut font = UiText::embedded().expect("the embedded faces parse");
        let pop = paint(&menu(), 0, None, (&c, 1.0), &mut font);
        assert_eq!(pop.pixmap.width, 360);
        let want = 2.0 + 29.0 + 3.0 * 44.0 + 1.0 + 2.0 * 36.0 + 34.0;
        assert_eq!(pop.pixmap.height, want as usize);
        let rows: Vec<usize> = pop.rows.iter().map(|r| r.1).collect();
        assert_eq!(rows, [0, 1, 2, 3, 4]);
        assert_eq!(pop.row(100.0, 31.0 + 22.0), Some(0));
        assert!(footer_width(1.0, &font) < 360.0, "the footer fits");
        let at = |x: usize, y: usize| pop.pixmap.pixels()[y * 360 + x];
        assert_eq!(at(0, 0), crate::gui::paint::CLEAR, "a rounded corner");
        assert_eq!(at(180, 0), c.line, "the border");
    }

    fn host(key: u64, name: &str, state: HostState, sessions: Vec<SessionChoice>) -> HostGroup {
        HostGroup {
            key,
            name: name.into(),
            state,
            sessions,
        }
    }

    fn listed(key: u64, can_show: bool) -> SessionChoice {
        SessionChoice {
            key,
            name: format!("s{key}"),
            windows: 1,
            clients: 1,
            current: false,
            can_show,
        }
    }

    fn hubbed() -> Menu {
        let mut rows = vec![session(7, "rusty_mill", true, true)];
        rows.extend(groups(
            &[
                host(1, "box", HostState::Up, vec![listed(10, true)]),
                host(2, "nas", HostState::Down { retrying: false }, vec![]),
                host(3, "vps", HostState::Reconnecting, vec![listed(30, true)]),
                host(4, "old", HostState::Up, vec![]),
                host(5, "lab", HostState::Refused, vec![]),
            ],
            false,
        ));
        rows.push(Row::Item("Settings".into()));
        Menu { rows, ..menu() }
    }

    #[test]
    fn other_hosts_follow_in_groups_and_only_live_rows_can_be_picked() {
        let m = hubbed();
        let kinds: Vec<&str> = m
            .rows
            .iter()
            .map(|r| match r {
                Row::Session(_) => "session",
                Row::Group(_) => "group",
                Row::Remote(..) => "remote",
                Row::Down(_) => "down",
                Row::Note(_) => "note",
                Row::Item(_) => "item",
                _ => "other",
            })
            .collect();
        assert_eq!(
            kinds,
            [
                "session", "group", "remote", "group", "down", "group", "remote", "group", "note",
                "group", "down", "item"
            ]
        );
        assert_eq!(pick(&m, 2), Some(Pick::Remote(1, 10)));
        assert_eq!(pick(&m, 1), None, "a header");
        assert_eq!(pick(&m, 4), Some(Pick::Retry(2)));
        assert_eq!(pick(&m, 6), None, "reconnecting: listed, not pickable");
        assert_eq!(pick(&m, 8), None, "a note");
        assert_eq!(pick(&m, 10), Some(Pick::Retry(5)), "sign in again");
        // The keyboard walks only what can be picked, wrapping.
        let walk: Vec<usize> = (0..5)
            .scan(0, |at, _| {
                *at = step(&m, *at, true);
                Some(*at)
            })
            .collect();
        assert_eq!(walk, [2, 4, 10, 11, 0]);
    }

    #[test]
    fn a_click_on_another_hosts_session_or_its_retry_row_picks_it() {
        let mut pop = Popover::new().expect("the embedded faces parse");
        pop.open(hubbed(), (0, 0));
        pop.repaint(chrome(), 1.0);
        let (pixels, _) = pop.painted().expect("painted");
        assert_eq!(pixels.width, 360);
        // Rows stack under the 30 px header: the current session (44),
        // then "box"'s header (6 + 29), its session, then "nas"'s header
        // and its down row.
        let y = |top: f32| f64::from(top);
        let box_session = 30.0 + 44.0 + 1.0 + 35.0 + 22.0;
        assert_eq!(pop.hit(100.0, y(box_session)).0, Some(Pick::Remote(1, 10)));
        let nas_row = box_session + 22.0 + 1.0 + 35.0 + 22.0;
        assert_eq!(pop.hit(100.0, y(nas_row)).0, Some(Pick::Retry(2)));
        // A header is on the panel but asks for nothing.
        assert_eq!(pop.hit(100.0, y(30.0 + 44.0 + 10.0)), (None, true));
    }

    #[test]
    fn a_retry_in_flight_is_dimmed_and_the_header_says_connecting() {
        let rows = groups(
            &[host(2, "nas", HostState::Down { retrying: true }, vec![])],
            false,
        );
        assert!(matches!(&rows[0], Row::Group(g) if g.status == Some("Connecting")));
        let menu = Menu { rows, ..menu() };
        assert_eq!(pick(&menu, 1), None, "the button does nothing meanwhile");
        let offline = groups(
            &[host(1, "box", HostState::Up, vec![listed(10, true)])],
            true,
        );
        assert_eq!(
            pick(
                &Menu {
                    rows: offline,
                    ..menu
                },
                1
            ),
            None
        );
    }

    #[test]
    fn a_group_has_a_rule_above_and_the_down_row_a_button() {
        let c = chrome();
        let mut font = UiText::embedded().expect("the embedded faces parse");
        let m = Menu {
            rows: vec![
                session(7, "here", true, true),
                Row::Group(GroupRow {
                    name: "nas".into(),
                    status: Some("Connecting"),
                }),
                Row::Down(DownRow {
                    host: 2,
                    name: "nas".into(),
                    refused: false,
                    busy: false,
                }),
            ],
            ..menu()
        };
        let pop = paint(&m, 2, None, (&c, 1.0), &mut font);
        let head = 6.0 + 10.0 + 15.0 + 4.0;
        let want = 2.0 + 29.0 + 44.0 + 1.0 + head + 44.0 + 34.0;
        assert_eq!(pop.pixmap.height, want as usize);
        let at = |x: f32, y: f32| pop.pixmap.pixels()[y as usize * 360 + x as usize];
        assert_eq!(at(180.0, 30.0 + 44.0 + 0.5), c.line, "the rule");
        let (down, _) = pop.rows[2];
        assert_eq!(at(down.x + 300.0, down.y + 12.5), c.raised, "button fill");
        let edge: Vec<u32> = (8..14)
            .map(|d| at(down.x + 320.0, down.y + d as f32))
            .collect();
        assert!(edge.contains(&c.line), "button border {edge:?}");
    }

    #[test]
    fn current_has_the_bar_and_the_selection_a_ring() {
        let c = chrome();
        let mut font = UiText::embedded().expect("the embedded faces parse");
        let pop = paint(&menu(), 2, Some(3), (&c, 1.0), &mut font);
        let at = |x: f32, y: f32| pop.pixmap.pixels()[y as usize * 360 + x as usize];
        let (cur, _) = pop.rows[0];
        assert_eq!(at(cur.x + 1.0, cur.y + 20.0), c.accent, "the bar");
        assert_eq!(at(cur.x + 200.0, cur.y + 4.0), c.base, "the fill");
        let (sel, _) = pop.rows[2];
        assert_eq!(at(sel.x + 100.0, sel.y + 0.5), c.accent, "the ring");
        assert_eq!(at(sel.x + 100.0, sel.y + 4.0), c.raised, "inside it");
        let (hov, _) = pop.rows[3];
        assert_eq!(at(hov.x + 300.0, hov.y + 4.0), c.hover);
    }

    #[test]
    fn the_detached_list_is_340_wide_with_no_footer_and_a_reattach_button() {
        let c = chrome();
        let mut font = UiText::embedded().expect("the embedded faces parse");
        let pop = paint(&detached(), 0, None, (&c, 1.0), &mut font);
        assert_eq!(pop.pixmap.width, 340);
        assert_eq!(pop.pixmap.height, (2.0 + 29.0 + 52.0) as usize);
        let (r, _) = pop.rows[0];
        let at = |x: f32, y: f32| pop.pixmap.pixels()[y as usize * 340 + x as usize];
        // The button's left padding, at its middle: the accent fill.
        let right = r.x + r.w - DETACHED_PAD - 4.0;
        assert_eq!(at(right, r.y + r.h / 2.0), c.accent);
    }

    #[test]
    fn an_update_keeps_the_selection_on_its_row_and_an_empty_one_closes() {
        let mut p = Popover::new().expect("the embedded faces parse");
        p.open(menu(), (0, 0));
        p.step(true);
        assert_eq!(p.selected(), Some(Pick::Session(9)));
        let mut rows = menu().rows;
        rows.remove(1);
        p.update(rows);
        assert_eq!(
            p.selected(),
            Some(Pick::Session(9)),
            "still the same session"
        );
        assert!(p.is_current(7));
        p.update(Vec::new());
        assert_eq!(p.kind(), None);
    }

    #[test]
    fn a_detached_row_says_its_state_and_age() {
        let d = |s: u64| Some(Duration::from_secs(s));
        assert_eq!(detached_detail("Idle", None), "Idle, detached");
        assert_eq!(detached_detail("Idle", d(5)), "Idle, detached just now");
        assert_eq!(
            detached_detail("Working", d(240)),
            "Working, detached 4 min ago"
        );
        assert_eq!(detached_detail("Done", d(7300)), "Done, detached 2 h ago");
    }

    fn choice(key: u64) -> SessionChoice {
        SessionChoice {
            key,
            name: format!("s{key}"),
            windows: 1,
            clients: 1,
            current: key == 1,
            can_show: true,
        }
    }

    fn peer(key: u64, n: u32) -> Peer {
        Peer {
            key,
            label: format!("Window {n}"),
        }
    }

    #[test]
    fn with_other_windows_each_is_a_move_and_all_is_one_row() {
        let (acts, rows) = actions(&[choice(1), choice(2)], &[peer(5, 2), peer(6, 3)]);
        assert_eq!(
            acts,
            [
                ShowAction::OpenNew,
                ShowAction::MoveTo(5),
                ShowAction::MoveTo(6),
                ShowAction::All
            ]
        );
        assert_eq!(rows.len(), 4);
        let m = Menu {
            kind: Kind::Actions,
            header: "s1".into(),
            rows,
        };
        assert_eq!(pick(&m, 0), Some(Pick::Act(0)));
        assert_eq!(pick(&m, 3), Some(Pick::Act(3)));
    }

    #[test]
    fn without_other_windows_move_and_show_all_are_disabled_with_a_reason() {
        let (acts, rows) = actions(&[choice(1), choice(2)], &[]);
        assert_eq!(acts, [ShowAction::OpenNew]);
        let reasons: Vec<_> = rows
            .iter()
            .map(|r| match r {
                Row::Act(a) => (a.enabled, a.detail.as_deref()),
                _ => unreachable!(),
            })
            .collect();
        assert_eq!(
            reasons,
            [
                (true, None),
                (false, Some("No other windows")),
                (false, Some("No other windows"))
            ]
        );
    }

    #[test]
    fn moving_the_only_session_is_disabled() {
        let (acts, rows) = actions(&[choice(1)], &[peer(5, 2)]);
        assert_eq!(acts, [ShowAction::OpenNew, ShowAction::All]);
        assert!(
            matches!(&rows[1], Row::Act(a) if !a.enabled && a.detail.as_deref() == Some("Only session"))
        );
    }
}
