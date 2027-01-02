//! Paints the Mill Board tab into a pixmap under the strip: one raised panel,
//! a title and project, the column strip, then the selected column's cards
//! scrolled by whole rows. App tabs are drawn in pixels (Nano, 2026-12-07);
//! colours are the chrome's, none is new. Status is words, never colour alone.

use super::tab::{Line, Over, Popover, Sheet, Shown, Status};
use rusty_render::{
    Chrome, Flags, Id, Material, Node, Pixmap, Rect, Scene, UiText, Weight, compose,
};
use rusty_ui::{Skin, tabs};

/// The strip above the view and the view's inset from it and the sides.
pub const STRIP_H: f32 = 52.0;
pub const INSET: f32 = 8.0;
const MARGIN: f32 = Skin::MARGIN;
const RADIUS: f32 = 9.0;
const TITLE_PX: f32 = 16.0;
const NAME_PX: f32 = 13.0;
const SMALL_PX: f32 = 12.0;
const ROW_H: f32 = 48.0;
/// How far a picked row's highlight reaches above its row, at scale 1.
const OVERSCAN: f32 = 2.0;
const HEAD_H: f32 = 40.0;
const COLS_H: f32 = 32.0;
const PANEL_ROW_H: f32 = 22.0;
const BAR_W: f32 = 120.0;

/// What a click can land on: a column of the strip, or a card row (its index
/// in the column, counted from the first card, not from the scrolled one).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Target {
    Column(usize),
    Card(usize),
}

/// Card ids start here, past any column's.
const CARD_ID: Id = 1 << 16;

/// How many px one card row takes at scale `s`.
pub fn row_px(s: f32) -> f32 {
    ROW_H * s
}

impl Target {
    /// The id of the node a click on this lands on.
    pub fn id(self) -> Id {
        match self {
            Target::Column(i) => i as Id + 1,
            Target::Card(i) => CARD_ID + i as Id,
        }
    }

    /// The target an id belongs to; `None` for an id this view never gives.
    pub fn from_id(id: Id) -> Option<Self> {
        match id {
            0 => None,
            i if i < CARD_ID => Some(Target::Column(i as usize - 1)),
            i => Some(Target::Card((i - CARD_ID) as usize)),
        }
    }
}

/// The view's size in px for a window `view` px wide and high at `s`.
pub fn size(view: (f32, f32), s: f32) -> (usize, usize) {
    let w = (view.0 - 2.0 * INSET * s).max(1.0);
    let h = (view.1 - (STRIP_H + INSET) * s).max(1.0);
    (w.round() as usize, h.round() as usize)
}

/// The height in px (at scale 1) the Needs Nano and progress panels take above
/// the columns: a heading and rows each, none when empty.
pub fn extra(what: &Shown) -> f32 {
    let panel = |rows: usize| {
        if rows == 0 {
            0.0
        } else {
            (rows as f32 + 1.0) * PANEL_ROW_H + 6.0
        }
    };
    panel(what.needs.len()) + panel(what.stones.len())
}

/// How many card rows fit a view of height `h` px at `s`, with `extra`
/// px (at scale 1) of panels above.
pub fn visible(h: usize, s: f32, extra: f32) -> usize {
    (((h as f32) - (HEAD_H + COLS_H + 2.0 * MARGIN + extra) * s) / (ROW_H * s))
        .floor()
        .max(1.0) as usize
}

/// The first row to show so that row `picked` is on screen, from `skip`.
pub fn scroll(skip: usize, picked: usize, shown: usize) -> usize {
    skip.clamp((picked + 1).saturating_sub(shown), picked)
}

/// A fixed-width gap in a row.
fn gap_w(w: f32) -> Node {
    Node::row().width(w)
}

/// A fixed-height gap in a column.
fn gap_h(h: f32) -> Node {
    Node::row().height(h)
}

/// Free space that pushes what follows it to the far end.
fn push() -> Node {
    Node::row().grow(1.0)
}

/// A one-line label in a box `h` px high, its text centred on the box.
fn label(text: &str, weight: Weight, px: f32, color: u32, h: f32) -> Node {
    Node::text(text, weight, px, color).height(h)
}

/// `child`, `width` px wide, flush with the right edge of its `inner`-wide
/// stack however narrow that is: placed from the left by `inner - width`, so
/// an overflowing row spills to the left like text drawn at `x + inner - width`.
fn flush_right(child: Node, width: f32, inner: f32) -> Node {
    child.inset(inner - width, 0.0, 0.0, 0.0)
}

/// `child` between the view's side margins, `h` px high.
fn padded(h: f32, margin: f32, child: Node) -> Node {
    Node::row()
        .height(h)
        .child(gap_w(margin))
        .child(child.grow(1.0))
        .child(gap_w(margin))
}

/// The Mill Board tab as a tree for a view of `size` px: lay it out over that
/// box and draw the scene (see [`paint`]). Opaque, as the tab has always been.
pub fn view(what: &Shown, skip: usize, look: Skin, font: &UiText, size: (usize, usize)) -> Node {
    view_with(what, skip, look, None, font, size)
}

/// [`view`] with the chrome bars (the header and the column strip) as glass,
/// shaped by `flags`: reduced transparency or increased contrast make them
/// opaque. `None` is the plain opaque tab. Content stays opaque (D1132), and
/// text on glass is the primary text colour, the one that holds the contrast
/// floor over any backdrop.
pub fn view_with(
    what: &Shown,
    skip: usize,
    look: Skin,
    glass: Option<Flags>,
    font: &UiText,
    size: (usize, usize),
) -> Node {
    view_panel(what, skip, look, glass, None, font, size)
}

/// [`view_with`] with the tab's own panel as glass too, when `panel` is a
/// material (an opted-in see-through content panel, D1142; see
/// `Chrome::panel`, which says `None` for the plain opaque panel). The panel
/// blurs an accent wash, and all its text is the primary colour, the one that
/// holds the contrast floor over the worst backdrop: `muted` does not.
pub fn view_panel(
    what: &Shown,
    skip: usize,
    Skin {
        chrome: c,
        scale: s,
    }: Skin,
    glass: Option<Flags>,
    panel: Option<Material>,
    font: &UiText,
    (w, h): (usize, usize),
) -> Node {
    // A panel is glass over the chrome's own backdrop, so it needs the flags,
    // and they win over whatever material it was given: reduced transparency
    // and increased contrast leave the plain opaque panel.
    let panel = Chrome::admit(panel, glass);
    let own = match panel {
        Some(_) => Chrome {
            muted: c.text,
            ..*c
        },
        None => *c,
    };
    let c = &own;
    // Panel headings are accent-coloured so they are found first; on a glass
    // panel they are primary text, as the accent does not hold the floor.
    let heading = if panel.is_some() { c.text } else { c.accent };
    let glass = glass.map(|f| c.glass(f));
    let (m, inner) = (MARGIN * s, w as f32 - 2.0 * MARGIN * s);
    let mut body =
        Node::column()
            .child(gap_h(m))
            .child(header(what, Skin::new(c, s), glass, font, inner));
    body = match &what.detail {
        Some(lines) => {
            body.child(gap_h(8.0 * s))
                .children(detail(lines, Skin::new(c, s), font, inner))
        }
        None => body
            .children(needs(what, Skin::new(c, s), heading, font, inner))
            .children(stones(what, Skin::new(c, s), heading, font, inner))
            .child(columns(what, Skin::new(c, s), glass, font, inner, skip))
            .child(gap_h(8.0 * s))
            .children(cards(what, skip, Skin::new(c, s), font, (w, h))),
    };
    let look = Skin::new(c, s);
    let over = floating(&what.over, look, glass, font, (w as f32, h as f32));
    let root = Node::stack().border(s, c.line).child(body).children(over);
    match panel {
        Some(m) => Node::stack()
            .child(c.wash(w as f32, h as f32))
            .child(root.glass(m, RADIUS * s)),
        None => root.fill(c.base, RADIUS * s),
    }
}

const TOAST_H: f32 = 32.0;
const POP_W: f32 = 240.0;

/// `node` as a floating surface: chrome glass when there is a material
/// (opaque when the flags say so), else a raised opaque panel with an edge.
/// It sits over content, so it blurs the card passing beneath it.
fn float(
    node: Node,
    glass: Option<Material>,
    Skin {
        chrome: c,
        scale: s,
    }: Skin,
) -> Node {
    match glass {
        Some(m) => node.glass(m, 8.0 * s),
        None => node.fill(c.raised, 8.0 * s).border(s, c.line),
    }
}

/// The overlays over the open card (card #1885), in painting order: the move
/// popover under the header at the right, the comment sheet and the toast at
/// the foot. Text on them is the primary colour, as on the bars.
fn floating(
    over: &Over,
    look: Skin,
    glass: Option<Material>,
    font: &UiText,
    (w, h): (f32, f32),
) -> Vec<Node> {
    let Skin {
        chrome: c,
        scale: s,
    } = look;
    let (m, inner) = (MARGIN * s, w - 2.0 * MARGIN * s);
    let row = |text: &str, weight: Weight, px: f32, room: f32| {
        let text = font.fit(text, weight, px, room - 2.0 * m);
        padded(
            PANEL_ROW_H * s,
            m,
            label(&text, weight, px, c.text, PANEL_ROW_H * s),
        )
    };
    let mut out = Vec::new();
    if let Some(Popover { rows, hint }) = &over.popover {
        let pw = (POP_W * s).min(inner);
        let ph = (rows.len() as f32 + 2.0) * PANEL_ROW_H * s;
        let mut col =
            Node::column()
                .height(ph)
                .child(row("Move to", Weight::Medium, NAME_PX * s, pw));
        for (name, target) in rows {
            let (mark, weight) = if *target {
                ("› ", Weight::Medium)
            } else {
                ("   ", Weight::Regular)
            };
            col = col.child(row(&format!("{mark}{name}"), weight, SMALL_PX * s, pw));
        }
        col = col.child(row(hint, Weight::Regular, SMALL_PX * s, pw));
        let top = (MARGIN + HEAD_H + 8.0) * s + m;
        out.push(float(col, glass, look).inset(w - m - pw, top, m, h - top - ph));
    }
    let foot = m + if over.toast.is_some() {
        (TOAST_H * s) + m
    } else {
        0.0
    };
    if let Some(Sheet { title, hint, text }) = &over.sheet {
        let sh = 3.0 * PANEL_ROW_H * s;
        let col = Node::column()
            .height(sh)
            .child(row(title, Weight::Medium, SMALL_PX * s, inner))
            .child(row(hint, Weight::Regular, SMALL_PX * s, inner))
            .child(row(text, Weight::Regular, NAME_PX * s, inner));
        out.push(float(col, glass, look).inset(m, h - foot - sh, m, foot));
    }
    if let Some(said) = &over.toast {
        let t = float(
            row(said, Weight::Regular, SMALL_PX * s, inner).height(TOAST_H * s),
            glass,
            look,
        );
        out.push(t.inset(m, h - m - TOAST_H * s, m, m));
    }
    out
}

/// Title at the left, the status note fitted into what is left at the right.
fn header(
    what: &Shown,
    Skin {
        chrome: c,
        scale: s,
    }: Skin,
    glass: Option<Material>,
    font: &UiText,
    inner: f32,
) -> Node {
    let (px, spx) = (TITLE_PX * s, SMALL_PX * s);
    let used = font.width("Mill Board", Weight::Medium, px);
    let drawn = what
        .backend
        .map(|b| format!("  ·  {b}"))
        .unwrap_or_default();
    let note = match &what.status {
        Status::Loading => format!("{}{drawn}  ·  reading…", what.project),
        Status::Ready if what.detail.is_some() => format!(
            "{}{drawn}  ·  Left back, Enter comment, A approve, R refresh",
            what.project
        ),
        Status::Ready => format!(
            "{}{drawn}  ·  Enter opens a card, P next project, R refresh",
            what.project
        ),
        Status::Failed(why) => format!("{}{drawn}  ·  read failed: {why}", what.project),
        Status::Wrote(said) => format!("{}{drawn}  ·  {said}", what.project),
    };
    // On glass the note is primary text; a failure is still said in words.
    let tone = match (&what.status, glass) {
        (_, Some(_)) => c.text,
        (Status::Failed(_) | Status::Wrote(_), None) => c.accent,
        _ => c.muted,
    };
    let note = font.fit(
        &note,
        Weight::Regular,
        spx,
        (inner - used - 16.0 * s).max(1.0),
    );
    let note_w = font.width(&note, Weight::Regular, spx);
    let row = Node::stack()
        .child(label("Mill Board", Weight::Medium, px, c.text, HEAD_H * s))
        .child(flush_right(
            Node::text(&note, Weight::Regular, spx, tone),
            note_w,
            inner,
        ));
    padded(
        HEAD_H * s,
        MARGIN * s,
        c.on_glass(row, glass, 8.0 * s, (inner, HEAD_H * s), None),
    )
}

/// The open card: its first line in medium weight, then one fitted line per
/// fact or comment.
fn detail(
    lines: &[String],
    Skin {
        chrome: c,
        scale: s,
    }: Skin,
    font: &UiText,
    inner: f32,
) -> Vec<Node> {
    let (npx, spx) = (NAME_PX * s, SMALL_PX * s);
    let row = |i: usize, text: &String| {
        let (px, weight, tone) = if i == 0 {
            (npx, Weight::Medium, c.text)
        } else {
            (spx, Weight::Regular, c.muted)
        };
        let text = font.fit(text, weight, px, inner);
        padded(
            PANEL_ROW_H * s,
            MARGIN * s,
            label(&text, weight, px, tone, PANEL_ROW_H * s),
        )
    };
    lines.iter().enumerate().map(|(i, t)| row(i, t)).collect()
}

/// The card scrolled just off the top, as two lines that sit inside the column
/// strip: under the glass bar they blur, so the cards are seen to pass beneath
/// it (card #1845). Whole rows scroll, so this is the row above the first one
/// shown, laid out to fit the strip rather than cropped to it.
fn peek(
    Skin {
        chrome: c,
        scale: s,
    }: Skin,
    font: &UiText,
    inner: f32,
    line: &Line,
) -> Node {
    let (npx, spx) = (NAME_PX * s, SMALL_PX * s);
    let title = font.fit(&line.title, Weight::Medium, npx, inner - 2.0 * MARGIN * s);
    let mut out = Node::stack().child(Node::text(&title, Weight::Medium, npx, c.text).inset(
        MARGIN * s,
        2.0 * s,
        0.0,
        0.0,
    ));
    if !line.detail.is_empty() {
        let detail = font.fit(&line.detail, Weight::Regular, spx, inner - 2.0 * MARGIN * s);
        out = out.child(Node::text(&detail, Weight::Regular, spx, c.muted).inset(
            MARGIN * s,
            17.0 * s,
            0.0,
            0.0,
        ));
    }
    out
}

/// One entry per board column, the selected one in medium weight with a bar
/// under it; each shows its name and card count.
fn columns(
    what: &Shown,
    Skin {
        chrome: c,
        scale: s,
    }: Skin,
    glass: Option<Material>,
    font: &UiText,
    inner: f32,
    skip: usize,
) -> Node {
    let peek = (skip > 0)
        .then(|| what.lines.get(skip - 1))
        .flatten()
        .map(|line| peek(Skin::new(c, s), font, inner, line));
    // The kit's tabs: ids `1 + i` are `Target::Column(i)`. Each label is cut
    // to its share of the strip, so a narrow canvas still shows every column.
    let cell = inner / what.heads.len().max(1) as f32;
    let texts: Vec<String> = what
        .heads
        .iter()
        .map(|head| {
            let text = format!("{} {}", head.label, head.count);
            font.fit(
                &text,
                Weight::Medium,
                NAME_PX * s,
                (cell - 24.0 * s).max(0.0),
            )
        })
        .collect();
    let labels: Vec<&str> = texts.iter().map(String::as_str).collect();
    let picked = what
        .heads
        .iter()
        .position(|head| head.picked)
        .unwrap_or(labels.len());
    // Tabs are as wide as their label and padding, so on a canvas too narrow
    // for them they would run off the end and leave columns unclickable:
    // then the strip falls back to equal cells, each inside its share.
    let fits = texts
        .iter()
        .map(|text| font.width(text, Weight::Medium, NAME_PX * s) + 24.0 * s)
        .sum::<f32>()
        <= inner;
    let row = match fits {
        true => tabs(
            Skin::new(c, s),
            font,
            Target::Column(0).id(),
            &labels,
            picked,
        ),
        false => cells(what, Skin::new(c, s), glass.is_some(), font, cell),
    };
    padded(
        COLS_H * s,
        MARGIN * s,
        c.on_glass(row, glass, 8.0 * s, (inner, COLS_H * s), peek),
    )
}

/// The strip as equal cells, each column's name and count cut to its share,
/// the picked one in medium weight with a bar under it.
fn cells(
    what: &Shown,
    Skin {
        chrome: c,
        scale: s,
    }: Skin,
    glass: bool,
    font: &UiText,
    cell: f32,
) -> Node {
    let px = NAME_PX * s;
    let cells = what.heads.iter().enumerate().map(|(i, head)| {
        let weight = if head.picked {
            Weight::Medium
        } else {
            Weight::Regular
        };
        let text = format!("{} {}", head.label, head.count);
        let text = font.fit(&text, weight, px, cell - 8.0 * s);
        let color = if head.picked || glass {
            c.text
        } else {
            c.muted
        };
        let mut stack = Node::stack()
            .id(Target::Column(i).id())
            .width(cell)
            .child(Node::text(&text, weight, px, color));
        if head.picked {
            let bar = Node::row()
                .inset(0.0, COLS_H * s - 3.0 * s, 8.0 * s, 1.0 * s)
                .fill(c.accent, s);
            stack = stack.child(bar);
        }
        stack
    });
    Node::row().children(cells)
}

/// A panel heading in the `heading` colour (the accent, so it is found first,
/// unless the panel is glass); `aside` sits at the far end.
fn panel_head(
    text: &str,
    aside: Option<(&str, u32)>,
    heading: u32,
    Skin { scale: s, .. }: Skin,
    font: &UiText,
    inner: f32,
) -> Node {
    let (h, px) = (PANEL_ROW_H * s, SMALL_PX * s);
    let mut row = Node::stack().child(label(text, Weight::Medium, px, heading, h));
    if let Some((more, tone)) = aside {
        let width = font.width(more, Weight::Regular, px);
        let text = Node::text(more, Weight::Regular, px, tone);
        row = row.child(flush_right(text, width, inner));
    }
    padded(h, MARGIN * s, row)
}

/// Cards waiting on Nano, as the board's tags say: the heading with the
/// count, then up to [`PANEL_ROWS`](crate::tab::PANEL_ROWS) one-line rows.
fn needs(
    what: &Shown,
    Skin {
        chrome: c,
        scale: s,
    }: Skin,
    heading: u32,
    font: &UiText,
    inner: f32,
) -> Vec<Node> {
    if what.needs.is_empty() {
        return vec![];
    }
    let px = SMALL_PX * s;
    let head = format!("Needs Nano ({})", what.needs_total);
    let more = (what.needs_total > what.needs.len())
        .then(|| format!("+{} more", what.needs_total - what.needs.len()));
    let aside = more.as_deref().map(|m| (m, c.muted));
    let mut out = vec![panel_head(
        &head,
        aside,
        heading,
        Skin::new(c, s),
        font,
        inner,
    )];
    for l in &what.needs {
        let text = font.fit(&l.title, Weight::Regular, px, inner - 12.0 * s);
        let row = Node::row().child(gap_w(12.0 * s)).child(label(
            &text,
            Weight::Regular,
            px,
            c.text,
            PANEL_ROW_H * s,
        ));
        out.push(padded(PANEL_ROW_H * s, MARGIN * s, row));
    }
    out.push(gap_h(6.0 * s));
    out
}

/// Each open milestone as `done/total` words and a bar; blocked cards are
/// said in words too.
fn stones(
    what: &Shown,
    Skin {
        chrome: c,
        scale: s,
    }: Skin,
    heading: u32,
    font: &UiText,
    inner: f32,
) -> Vec<Node> {
    if what.stones.is_empty() {
        return vec![];
    }
    let (h, px) = (PANEL_ROW_H * s, SMALL_PX * s);
    let mut out = vec![panel_head(
        "Progress",
        None,
        heading,
        Skin::new(c, s),
        font,
        inner,
    )];
    for m in &what.stones {
        let mut tally = format!("{}/{} done", m.done, m.total);
        if m.blocked > 0 {
            tally = format!("{tally}, {} blocked", m.blocked);
        }
        let tw = font.width(&tally, Weight::Regular, px);
        let room = (inner - tw - (BAR_W + 12.0) * s - 24.0 * s).max(1.0);
        let title = font.fit(&m.title, Weight::Regular, px, room);
        let frac = if m.total == 0 {
            0.0
        } else {
            (m.done as f32 / m.total as f32).clamp(0.0, 1.0)
        };
        let mut track = Node::row()
            .width(BAR_W * s)
            .height(6.0 * s)
            .fill(c.line, 3.0 * s);
        if frac > 0.0 {
            let fill = Node::row()
                .width((BAR_W * s * frac).max(1.0))
                .fill(c.accent, 3.0 * s);
            track = track.child(fill);
        }
        let centred = Node::column()
            .width(BAR_W * s)
            .child(push())
            .child(track)
            .child(push());
        let end = Node::row()
            .child(centred)
            .child(gap_w(12.0 * s))
            .child(Node::text(&tally, Weight::Regular, px, c.muted));
        let title = Node::text(&title, Weight::Regular, px, c.text);
        let row = Node::stack()
            .child(title.inset(12.0 * s, 0.0, 0.0, 0.0))
            .child(flush_right(end, tw + (BAR_W + 12.0) * s, inner));
        out.push(padded(h, MARGIN * s, row));
    }
    out.push(gap_h(6.0 * s));
    out
}

/// The selected column's cards from row `skip`, as many as fit.
fn cards(
    what: &Shown,
    skip: usize,
    Skin {
        chrome: c,
        scale: s,
    }: Skin,
    font: &UiText,
    (w, h): (usize, usize),
) -> Vec<Node> {
    let (m, inner) = (MARGIN * s, w as f32 - 2.0 * MARGIN * s);
    let (npx, spx) = (NAME_PX * s, SMALL_PX * s);
    if what.lines.is_empty() {
        let word = if what.heads.is_empty() {
            "Nothing read yet."
        } else {
            "No cards in this column."
        };
        return vec![padded(
            28.0 * s,
            m,
            label(word, Weight::Regular, spx, c.muted, 28.0 * s),
        )];
    }
    let row = |(at, line): (usize, &Line)| {
        let mut row = Node::stack().id(Target::Card(at).id()).height(ROW_H * s);
        if line.picked {
            // The bar carries the row's id too, so its overhang is part of the
            // picked card's hit area (later hits win, so it beats the row above).
            // The bar carries the row's id too, so its overhang is part of the
            // picked card's hit area (later hits win, so it beats the row above).
            let bar = Node::row()
                .id(Target::Card(at).id())
                .inset(6.0 * s, -OVERSCAN * s, 6.0 * s, 6.0 * s)
                .fill(c.raised, 6.0 * s);
            row = row.child(bar);
        }
        let title = font.fit(&line.title, Weight::Medium, npx, inner);
        row = row.child(Node::text(&title, Weight::Medium, npx, c.text).inset(
            m,
            0.0,
            m,
            (ROW_H - 28.0) * s,
        ));
        if !line.detail.is_empty() {
            let detail = font.fit(&line.detail, Weight::Regular, spx, inner);
            row = row.child(Node::text(&detail, Weight::Regular, spx, c.muted).inset(
                m,
                28.0 * s,
                m,
                (ROW_H - 40.0) * s,
            ));
        }
        row
    };
    // A window of rows in a scroll box exactly `shown` rows high: one row
    // above `skip` (when there is one) and one below, which the box clips.
    // The offset is the row above, so whole-row scrolling looks as it always
    // has; a fractional offset would scroll by pixels. The box reaches
    // `OVERSCAN` above its first row so a picked row's highlight, which
    // overshoots its row, is not cut (what sits there is blank either way).
    let shown = visible(h, s, extra(what));
    let above = skip.min(1);
    let over = OVERSCAN * s;
    let window = what
        .lines
        .iter()
        .enumerate()
        .skip(skip - above)
        .take(shown + above + 1)
        .map(row);
    vec![
        Node::stack().height(shown as f32 * ROW_H * s).child(
            Node::column()
                .inset(0.0, -over, 0.0, 0.0)
                .scroll(above as f32 * ROW_H * s - over)
                .children(window),
        ),
    ]
}

/// The tab as a scene, and its size in px: lay [`view`] out over the view's
/// box. A backend draws it.
pub fn scene(
    what: &Shown,
    skip: usize,
    look: Skin,
    font: &mut UiText,
    view_px: (f32, f32),
) -> (Scene, (usize, usize)) {
    scene_with(what, skip, look, None, font, view_px)
}

/// [`scene`] with glass chrome (see [`view_with`]).
pub fn scene_with(
    what: &Shown,
    skip: usize,
    look: Skin,
    glass: Option<Flags>,
    font: &mut UiText,
    view_px: (f32, f32),
) -> (Scene, (usize, usize)) {
    scene_panel(what, skip, look, glass, None, font, view_px)
}

/// [`scene_with`] with the opted-in glass panel (see [`view_panel`]).
pub fn scene_panel(
    what: &Shown,
    skip: usize,
    look: Skin,
    glass: Option<Flags>,
    panel: Option<Material>,
    font: &mut UiText,
    view_px: (f32, f32),
) -> (Scene, (usize, usize)) {
    let (w, h) = size(view_px, look.scale);
    let whole = Rect {
        x: 0.0,
        y: 0.0,
        w: w as f32,
        h: h as f32,
    };
    let tree = view_panel(what, skip, look, glass, panel, font, (w, h));
    (compose(&tree, whole, font).scene, (w, h))
}

/// The tab drawn on a fresh pixmap with the CPU backend.
pub fn paint(
    what: &Shown,
    skip: usize,
    look: Skin,
    font: &mut UiText,
    view_px: (f32, f32),
) -> Pixmap {
    paint_with(what, skip, look, None, font, view_px)
}

/// [`paint`] with glass chrome (see [`view_with`]); the CPU backend draws the
/// translucent fill with no blur (D1132).
pub fn paint_with(
    what: &Shown,
    skip: usize,
    look: Skin,
    glass: Option<Flags>,
    font: &mut UiText,
    view_px: (f32, f32),
) -> Pixmap {
    let (scene, (w, h)) = scene_with(what, skip, look, glass, font, view_px);
    let mut out = Pixmap::clear(w, h);
    scene.paint(&mut out, font);
    out
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_target_round_trips_through_its_id_and_zero_is_none() {
        for t in [
            Target::Column(0),
            Target::Column(7),
            Target::Card(0),
            Target::Card(500),
        ] {
            assert_eq!(Target::from_id(t.id()), Some(t));
        }
        assert_eq!(Target::from_id(0), None);
        assert_ne!(Target::Column(65_000).id(), Target::Card(0).id());
    }

    use super::*;
    use rusty_render::chrome::{WASH_PEAK, WASH_STRIPS};
    use rusty_render::paint::mix;

    #[test]
    fn size_never_collapses_and_visible_is_at_least_one() {
        assert_eq!(size((0.0, 0.0), 1.0), (1, 1));
        assert_eq!(visible(1, 1.0, 0.0), 1);
        assert!(visible(600, 1.0, 0.0) > 5);
        assert!(visible(600, 1.0, 150.0) < visible(600, 1.0, 0.0));
    }

    #[test]
    fn scrolling_keeps_the_picked_row_on_screen() {
        assert_eq!(scroll(0, 0, 5), 0);
        assert_eq!(scroll(0, 9, 5), 5);
        assert_eq!(scroll(7, 3, 5), 3);
        assert_eq!(scroll(2, 4, 5), 2);
    }

    use crate::tab::{Head, Line, Stone};

    fn line(t: &str, d: &str, picked: bool) -> Line {
        Line {
            id: String::new(),
            title: t.into(),
            detail: d.into(),
            picked,
        }
    }

    fn shown(status: Status) -> Shown {
        Shown {
            project: "wheelhouse".into(),
            needs: vec![],
            needs_total: 0,
            stones: vec![],
            heads: vec![],
            lines: vec![],
            status,
            detail: None,
            backend: None,
            over: Over::default(),
        }
    }

    /// Every region of the painter in one board: panels, columns, cards.
    fn busy() -> Shown {
        let head = |l: &str, n, picked| Head {
            label: l.into(),
            count: n,
            picked,
        };
        Shown {
            needs: vec![
                line("Approve the render pilot G1 crate split", "", false),
                line(
                    "Pick the first-load wasm size budget for the browser build",
                    "",
                    false,
                ),
            ],
            needs_total: 5,
            stones: vec![
                Stone {
                    title: "Render pilot".into(),
                    done: 3,
                    total: 8,
                    blocked: 1,
                },
                Stone {
                    title: "Writes".into(),
                    done: 0,
                    total: 4,
                    blocked: 0,
                },
                Stone {
                    title: "Empty milestone with a very long title that must be cut".into(),
                    done: 0,
                    total: 0,
                    blocked: 0,
                },
            ],
            heads: vec![
                head("Backlog", 12, false),
                head("Ready", 3, true),
                head("Doing", 1, false),
            ],
            lines: (0..9)
                .map(|i| {
                    line(
                        &format!(
                            "Render pilot G{i}: a card title long enough to need fitting to the row"
                        ),
                        "wheelhouse  claude-cloud  wgpu",
                        i == 2,
                    )
                })
                .collect(),
            ..shown(Status::Ready)
        }
    }

    fn states() -> Vec<(&'static str, Shown, usize)> {
        let mut open = busy();
        open.detail = Some(vec![
            "#1832 Render pilot G3".into(),
            "column: backlog".into(),
            "a comment that is very long and has to be fitted to the width of the pane".into(),
        ]);
        let mut failed = shown(Status::Failed(
            "The board did not answer within 40 s".into(),
        ));
        failed.heads = vec![];
        let mut empty = shown(Status::Ready);
        empty.heads = vec![Head {
            label: "Backlog".into(),
            count: 0,
            picked: true,
        }];
        vec![
            ("loading", shown(Status::Loading), 0),
            ("failed", failed, 0),
            ("empty column", empty, 0),
            ("busy", busy(), 0),
            ("busy scrolled", busy(), 3),
            ("detail", open, 0),
        ]
    }

    /// The painter's pixels for each state, pinned before it moved onto the
    /// render tree and kept to prove the move changed nothing.
    #[test]
    fn the_painted_board_is_pixel_stable() {
        let chrome = Chrome::from_theme(&rusty_render::Theme::default());
        let mut font = UiText::embedded().expect("fonts");
        let mut got = Vec::new();
        for (name, what, skip) in states() {
            for s in [1.0, 1.5, 2.0] {
                let p = paint(
                    &what,
                    skip,
                    Skin::new(&chrome, s),
                    &mut font,
                    (900.0, 1000.0),
                );
                got.push(format!("{name} @{s}: {:?}", p.fingerprint()));
            }
        }
        assert_eq!(got.join("\n"), GOLDEN.trim());
    }

    const GOLDEN: &str = "
loading @1: (884, 940, 1957207607313687111)
loading @1.5: (876, 910, 17519250909962140418)
loading @2: (868, 880, 14315768273787162972)
failed @1: (884, 940, 14994247802302338822)
failed @1.5: (876, 910, 693256276176066633)
failed @2: (868, 880, 7026610843502799077)
empty column @1: (884, 940, 18010012998554957670)
empty column @1.5: (876, 910, 8044459166107246400)
empty column @2: (868, 880, 17626727999093337833)
busy @1: (884, 940, 13457039039212264189)
busy @1.5: (876, 910, 10002965588962569622)
busy @2: (868, 880, 15900376178446039721)
busy scrolled @1: (884, 940, 7543869785833737444)
busy scrolled @1.5: (876, 910, 10711868748734961984)
busy scrolled @2: (868, 880, 7984778946457348783)
detail @1: (884, 940, 7551000697298247044)
detail @1.5: (876, 910, 1563203905373532950)
detail @2: (868, 880, 15495880931971839187)
";

    /// The tree, not just its pixels: laid out, the title sits on the left
    /// margin and the selected column carries the accent bar.
    #[test]
    fn the_view_is_a_tree_that_composes_into_a_scene() {
        let chrome = Chrome::from_theme(&rusty_render::Theme::default());
        let font = UiText::embedded().expect("fonts");
        let (w, h) = size((900.0, 1000.0), 1.0);
        let tree = view(&busy(), 0, Skin::new(&chrome, 1.0), &font, (w, h));
        let whole = Rect {
            x: 0.0,
            y: 0.0,
            w: w as f32,
            h: h as f32,
        };
        let scene = compose(&tree, whole, &font).scene;
        let title = scene.items.iter().find_map(|i| match i {
            rusty_render::Item::Text(t) if t.text == "Mill Board" => Some(t),
            _ => None,
        });
        assert_eq!(title.map(|t| t.x), Some(MARGIN));
        let bars = scene.items.iter().filter(
            |i| matches!(i, rusty_render::Item::Quad { color, .. } if *color == chrome.accent),
        );
        // The selected column's bar and the one milestone with progress.
        assert_eq!(bars.count(), 1 + 1);
    }

    fn glass_items(what: &Shown, glass: Option<Flags>) -> Vec<rusty_render::Item> {
        let chrome = Chrome::from_theme(&rusty_render::Theme::default());
        let mut font = UiText::embedded().expect("fonts");
        let (scene, _) = scene_with(
            what,
            0,
            Skin::new(&chrome, 1.0),
            glass,
            &mut font,
            (900.0, 1000.0),
        );
        scene
            .items
            .into_iter()
            .filter(|i| matches!(i, rusty_render::Item::Glass { .. }))
            .collect()
    }

    /// Chrome is glass, content is not: the header and the column strip, and
    /// nothing else, however many cards there are.
    #[test]
    fn only_the_header_and_the_column_strip_are_glass() {
        assert!(glass_items(&busy(), None).is_empty());
        for (_, what, _) in states() {
            let n = glass_items(&what, Some(Flags::default())).len();
            let strip = what.detail.is_none();
            assert_eq!(n, if strip { 2 } else { 1 });
        }
    }

    #[test]
    fn reduced_transparency_and_contrast_make_the_chrome_opaque() {
        for f in [
            Flags {
                reduce_transparency: true,
                ..Flags::default()
            },
            Flags {
                high_contrast: true,
                ..Flags::default()
            },
        ] {
            for g in glass_items(&busy(), Some(f)) {
                let rusty_render::Item::Glass { material, .. } = g else {
                    unreachable!()
                };
                assert_eq!((material.opacity, material.blur), (1.0, 0.0));
            }
        }
        for g in glass_items(&busy(), Some(Flags::default())) {
            let rusty_render::Item::Glass { material, .. } = g else {
                unreachable!()
            };
            assert!(material.opacity < 1.0);
        }
    }

    fn panel_items(what: &Shown, panel: Option<Material>) -> Vec<rusty_render::Item> {
        let chrome = Chrome::from_theme(&rusty_render::Theme::default());
        let mut font = UiText::embedded().expect("fonts");
        scene_panel(
            what,
            0,
            Skin::new(&chrome, 1.0),
            Some(Flags::default()),
            panel,
            &mut font,
            (900.0, 1000.0),
        )
        .0
        .items
    }

    fn material(opacity: f32) -> Option<Material> {
        let chrome = Chrome::from_theme(&rusty_render::Theme::default());
        chrome.panel(Flags::default(), opacity, true)
    }

    /// An opted-in panel is one more glass surface at the asked opacity, over
    /// a wash, and the opaque base fill is gone; no panel is the plain tab.
    #[test]
    fn an_opted_in_panel_is_glass_over_a_wash_and_no_panel_is_the_plain_tab() {
        let chrome = Chrome::from_theme(&rusty_render::Theme::default());
        let what = busy();
        let glass = |items: &[rusty_render::Item]| {
            items
                .iter()
                .filter_map(|i| match i {
                    rusty_render::Item::Glass { material, .. } => Some(material.opacity),
                    _ => None,
                })
                .collect::<Vec<_>>()
        };
        let plain = panel_items(&what, None);
        let see_through = panel_items(&what, material(0.8));
        assert_eq!(glass(&see_through).len(), glass(&plain).len() + 1);
        assert!(glass(&see_through).contains(&0.8));
        let base = |items: &[rusty_render::Item]| {
            items
                .iter()
                .filter(|i| matches!(i, rusty_render::Item::Quad { color, .. } if *color == chrome.base))
                .count()
        };
        assert!(base(&see_through) < base(&plain));
        let washed = |items: &[rusty_render::Item]| {
            let colors = wash_colors(&chrome);
            items
                .iter()
                .filter(|i| matches!(i, rusty_render::Item::Quad { color, .. } if colors.contains(color)))
                .count()
        };
        assert!(washed(&see_through) > washed(&plain));
    }

    /// Text on the panel is the primary colour only: `muted` fails the floor
    /// over the worst backdrop, so none is drawn (and the plain tab does use it).
    #[test]
    fn text_on_an_opted_in_panel_is_never_muted() {
        let chrome = Chrome::from_theme(&rusty_render::Theme::default());
        let muted = |items: &[rusty_render::Item]| {
            items
                .iter()
                .filter(|i| matches!(i, rusty_render::Item::Text(t) if t.color == chrome.muted))
                .count()
        };
        for (_, what, _) in states() {
            assert_eq!(muted(&panel_items(&what, material(0.8))), 0);
        }
        assert!(
            states()
                .iter()
                .any(|(_, w, _)| muted(&panel_items(w, None)) > 0)
        );
    }

    /// Nor accent-coloured text (the panel headings): the accent does not
    /// hold the floor over the wash either. Its bars stay accent.
    #[test]
    fn no_text_on_an_opted_in_panel_is_accent_coloured() {
        let chrome = Chrome::from_theme(&rusty_render::Theme::default());
        let accent = |items: &[rusty_render::Item]| {
            items
                .iter()
                .filter(|i| matches!(i, rusty_render::Item::Text(t) if t.color == chrome.accent))
                .count()
        };
        for (_, what, _) in states() {
            assert_eq!(accent(&panel_items(&what, material(0.8))), 0);
        }
        assert!(
            states()
                .iter()
                .any(|(_, w, _)| accent(&panel_items(w, None)) > 0)
        );
    }

    /// The flags win over a material handed to the public entry points: with
    /// reduced transparency or increased contrast, any panel material (here
    /// one at 0.5, below every floor) leaves the plain opaque tab.
    #[test]
    fn the_flags_beat_any_panel_material_given_to_the_entry_points() {
        let chrome = Chrome::from_theme(&rusty_render::Theme::default());
        let any = Some(Material {
            opacity: 0.5,
            ..chrome.glass(Flags::default())
        });
        let what = busy();
        for off in [
            Flags {
                reduce_transparency: true,
                ..Flags::default()
            },
            Flags {
                high_contrast: true,
                ..Flags::default()
            },
        ] {
            let mut font = UiText::embedded().expect("fonts");
            let look = Skin::new(&chrome, 1.0);
            let view = (900.0, 1000.0);
            let plain = scene_with(&what, 0, look, Some(off), &mut font, view).0;
            let given = scene_panel(&what, 0, look, Some(off), any, &mut font, view).0;
            assert_eq!(given.items, plain.items);
        }
        // No glass flags at all is the plain tab too, whatever it is given.
        let mut font = UiText::embedded().expect("fonts");
        let look = Skin::new(&chrome, 1.0);
        let view = (900.0, 1000.0);
        let plain = scene_with(&what, 0, look, None, &mut font, view).0;
        let given = scene_panel(&what, 0, look, None, any, &mut font, view).0;
        assert_eq!(given.items, plain.items);
    }

    /// Reduced transparency or contrast: no material, so the tab is as it was.
    #[test]
    fn a_forced_opaque_panel_is_the_plain_tab() {
        let chrome = Chrome::from_theme(&rusty_render::Theme::default());
        let off = Flags {
            reduce_transparency: true,
            ..Flags::default()
        };
        assert_eq!(chrome.panel(off, 0.8, true), None);
        let what = busy();
        assert_eq!(
            panel_items(&what, None),
            panel_items(&what, chrome.panel(off, 0.8, true))
        );
    }

    /// The colours the wash can take, panel colour excluded.
    fn wash_colors(chrome: &Chrome) -> Vec<u32> {
        let peak = WASH_STRIPS as f32 * 0.25;
        (0..WASH_STRIPS)
            .map(|i| {
                let near =
                    1.0 - ((i as f32 + 0.5 - peak).abs() / (WASH_STRIPS as f32 - peak)).min(1.0);
                mix(chrome.base, chrome.accent, WASH_PEAK * near)
            })
            .filter(|c| *c != chrome.base)
            .collect()
    }

    /// Wash strips in the scene, found by their colour, with the paint-order
    /// index of each.
    fn wash_quads(what: &Shown, glass: Option<Flags>) -> Vec<(usize, u32)> {
        let chrome = Chrome::from_theme(&rusty_render::Theme::default());
        let colors = wash_colors(&chrome);
        let mut font = UiText::embedded().expect("fonts");
        let (scene, _) = scene_with(
            what,
            0,
            Skin::new(&chrome, 1.0),
            glass,
            &mut font,
            (900.0, 1000.0),
        );
        scene
            .items
            .iter()
            .enumerate()
            .filter_map(|(n, i)| match i {
                rusty_render::Item::Quad { color, .. } if colors.contains(color) => {
                    Some((n, *color))
                }
                _ => None,
            })
            .collect()
    }

    /// The glass has something to blur: strips from the panel colour toward
    /// the accent, and never past the peak. Opaque chrome and the plain tab
    /// have none, since nothing would show it.
    #[test]
    fn glass_bars_sit_over_a_soft_accent_wash() {
        let chrome = Chrome::from_theme(&rusty_render::Theme::default());
        let strips = wash_quads(&busy(), Some(Flags::default()));
        // One wash for each of the two bars.
        assert_eq!(strips.len(), 2 * wash_colors(&chrome).len());
        let top = mix(chrome.base, chrome.accent, WASH_PEAK);
        let dist = |a: u32, b: u32| {
            (0..3)
                .map(|k| (((a >> (8 * k)) & 255) as i32 - ((b >> (8 * k)) & 255) as i32).abs())
                .sum::<i32>()
        };
        for (_, c) in &strips {
            assert!(
                dist(*c, chrome.base) <= dist(top, chrome.base),
                "{c:06x} is past the peak"
            );
        }
        assert!(wash_quads(&busy(), None).is_empty());
        let opaque = Flags {
            reduce_transparency: true,
            ..Flags::default()
        };
        assert!(wash_quads(&busy(), Some(opaque)).is_empty());
    }

    /// The washed glass chrome, drawn on the CPU, is pinned: a change to the
    /// wash, the tint or the bars moves it on purpose or not at all.
    #[test]
    fn the_washed_glass_chrome_is_pixel_stable() {
        let chrome = Chrome::from_theme(&rusty_render::Theme::default());
        let mut font = UiText::embedded().expect("fonts");
        let p = paint_with(
            &busy(),
            0,
            Skin::new(&chrome, 1.0),
            Some(Flags::default()),
            &mut font,
            (900.0, 1000.0),
        );
        assert_eq!(p.fingerprint(), (884, 940, 3553798048366832344));
    }

    /// The header says what draws the board, right after the project, and
    /// says nothing when the host did not.
    #[test]
    fn the_header_names_the_backend_when_given() {
        let chrome = Chrome::from_theme(&rusty_render::Theme::default());
        let mut font = UiText::embedded().expect("fonts");
        let mut notes = |backend: Option<&'static str>| {
            let mut what = busy();
            what.backend = backend;
            let (scene, _) = scene(
                &what,
                0,
                Skin::new(&chrome, 1.0),
                &mut font,
                (900.0, 1000.0),
            );
            scene
                .items
                .iter()
                .filter_map(|i| match i {
                    rusty_render::Item::Text(t) => Some(t.text.clone()),
                    _ => None,
                })
                .collect::<Vec<_>>()
        };
        for b in ["GPU", "CPU"] {
            let all = notes(Some(b));
            assert!(
                all.iter().any(|t| t.contains(&format!("  ·  {b}  ·  "))),
                "{b} missing from {all:?}"
            );
        }
        let none = notes(None);
        assert!(
            none.iter()
                .all(|t| !t.contains("GPU") && !t.contains("CPU"))
        );
    }

    /// A picked row's highlight reaches above its row; the scroll box must not
    /// cut that overscan, whether the row is the first of the list or the first
    /// shown after a scroll.
    #[test]
    fn the_first_visible_rows_highlight_keeps_its_top_overscan() {
        let chrome = Chrome::from_theme(&rusty_render::Theme::default());
        let mut font = UiText::embedded().expect("fonts");
        for (picked, skip) in [(0, 0), (3, 3), (4, 3)] {
            let mut what = busy();
            for (i, l) in what.lines.iter_mut().enumerate() {
                l.picked = i == picked;
            }
            let (scene, (w, h)) = scene_with(
                &what,
                skip,
                Skin::new(&chrome, 1.0),
                None,
                &mut font,
                (900.0, 1000.0),
            );
            let bar = scene
                .items
                .iter()
                .find_map(|i| match i {
                    rusty_render::Item::Quad {
                        rect,
                        radius,
                        color,
                    } if *radius == 6.0 && *color == chrome.raised => Some(*rect),
                    _ => None,
                })
                .expect("a highlight");
            let mut p = Pixmap::clear(w, h);
            scene.paint(&mut p, &mut font);
            let (x, y) = ((bar.x + bar.w / 2.0) as usize, (bar.y + 1.0) as usize);
            assert_eq!(
                p.pixels()[y * w + x],
                chrome.raised,
                "picked {picked} skip {skip}: top edge of {bar:?}"
            );
        }
    }

    /// A click anywhere on the painted highlight picks that card, including
    /// the overhang above its row, which belongs to the row above.
    #[test]
    fn a_click_anywhere_on_the_highlight_picks_its_card() {
        let chrome = Chrome::from_theme(&rusty_render::Theme::default());
        let font = UiText::embedded().expect("fonts");
        for (picked, skip) in [(0, 0), (3, 3), (4, 3)] {
            let mut what = busy();
            for (i, l) in what.lines.iter_mut().enumerate() {
                l.picked = i == picked;
            }
            let look = Skin::new(&chrome, 1.0);
            let (w, h) = size((900.0, 1000.0), look.scale);
            let tree = view_panel(&what, skip, look, None, None, &font, (w, h));
            let whole = Rect {
                x: 0.0,
                y: 0.0,
                w: w as f32,
                h: h as f32,
            };
            let frame = compose(&tree, whole, &font);
            // The strip's tabs raise the picked one in the same fill; the card
            // highlight is painted after them, so it is the last.
            let bar = frame
                .scene
                .items
                .iter()
                .rev()
                .find_map(|i| match i {
                    rusty_render::Item::Quad {
                        rect,
                        radius,
                        color,
                    } if *radius == 6.0 && *color == chrome.raised => Some(*rect),
                    _ => None,
                })
                .expect("a highlight");
            let x = bar.x + bar.w / 2.0;
            for y in [
                bar.y + 0.5,
                bar.y + 1.5,
                bar.y + bar.h / 2.0,
                bar.y + bar.h - 0.5,
            ] {
                assert_eq!(
                    frame.hit_test(x, y).and_then(Target::from_id),
                    Some(Target::Card(picked)),
                    "picked {picked} skip {skip}: y {y} of {bar:?}"
                );
            }
        }
    }

    /// Text drawn before the last glass bar (so under it) whose words start with
    /// a card title: the card peeking out beneath the column strip.
    fn under_the_strip(what: &Shown, skip: usize, glass: Option<Flags>) -> Vec<String> {
        let chrome = Chrome::from_theme(&rusty_render::Theme::default());
        let mut font = UiText::embedded().expect("fonts");
        let (scene, _) = scene_with(
            what,
            skip,
            Skin::new(&chrome, 1.0),
            glass,
            &mut font,
            (900.0, 1000.0),
        );
        let last = scene
            .items
            .iter()
            .rposition(|i| matches!(i, rusty_render::Item::Glass { .. }))
            .unwrap_or(0);
        scene.items[..last]
            .iter()
            .filter_map(|i| match i {
                rusty_render::Item::Text(t) if t.text.starts_with("Render pilot G") => {
                    Some(t.text.clone())
                }
                _ => None,
            })
            .collect()
    }

    /// Scrolled cards pass under the glass strip: the row just above the first
    /// shown one is blurred beneath it. Nothing peeks at the top of the list,
    /// on the plain tab, or under opaque chrome, where it would not show.
    #[test]
    fn the_row_scrolled_off_the_top_is_seen_under_the_strip() {
        let what = busy();
        let peeked = under_the_strip(&what, 3, Some(Flags::default()));
        assert_eq!(peeked.len(), 1);
        assert!(peeked[0].starts_with("Render pilot G2"));
        assert!(under_the_strip(&what, 0, Some(Flags::default())).is_empty());
        assert!(under_the_strip(&what, 3, None).is_empty());
        let opaque = Flags {
            reduce_transparency: true,
            ..Flags::default()
        };
        assert!(under_the_strip(&what, 3, Some(opaque)).is_empty());
    }

    /// On the CPU the glass is the translucent fill: the board still paints
    /// and differs from the opaque tab only where the bars are.
    #[test]
    fn the_cpu_paints_glass_chrome_as_a_translucent_fill() {
        let chrome = Chrome::from_theme(&rusty_render::Theme::default());
        let mut font = UiText::embedded().expect("fonts");
        let what = busy();
        let plain = paint(
            &what,
            0,
            Skin::new(&chrome, 1.0),
            &mut font,
            (900.0, 1000.0),
        );
        let glass = paint_with(
            &what,
            0,
            Skin::new(&chrome, 1.0),
            Some(Flags::default()),
            &mut font,
            (900.0, 1000.0),
        );
        assert_eq!((plain.width, plain.height), (glass.width, glass.height));
        assert_ne!(plain.fingerprint(), glass.fingerprint());
        // Below the bars (the card rows) nothing changed.
        let w = plain.width;
        let rows = |p: &Pixmap| p.pixels()[(400 * w)..].to_vec();
        assert_eq!(rows(&plain), rows(&glass));
    }

    /// The same, in windows narrower than the content: the old painter anchored
    /// right-aligned text at the right edge however far rows overflowed, and
    /// the tree must too (pinned from the old painter).
    #[test]
    fn the_narrow_board_is_pixel_stable() {
        let chrome = Chrome::from_theme(&rusty_render::Theme::default());
        let mut font = UiText::embedded().expect("fonts");
        let mut got = Vec::new();
        for (name, what, skip) in states() {
            for (vw, s) in [(250.0, 1.0), (160.0, 1.0), (330.0, 2.0)] {
                let p = paint(&what, skip, Skin::new(&chrome, s), &mut font, (vw, 1000.0));
                got.push(format!("{name} {vw}@{s}: {:?}", p.fingerprint()));
            }
        }
        assert_eq!(got.join("\n"), NARROW.trim());
    }

    const NARROW: &str = "
loading 250@1: (234, 940, 15364553821466863792)
loading 160@1: (144, 940, 10020978956433798707)
loading 330@2: (298, 880, 13759010325955404162)
failed 250@1: (234, 940, 731007861904610946)
failed 160@1: (144, 940, 1335683318302014605)
failed 330@2: (298, 880, 11484493897102688640)
empty column 250@1: (234, 940, 11587299955853803050)
empty column 160@1: (144, 940, 15803739697032084897)
empty column 330@2: (298, 880, 1897166543497156736)
busy 250@1: (234, 940, 14030524674036203713)
busy 160@1: (144, 940, 4528103966412533752)
busy 330@2: (298, 880, 10300759852386236701)
busy scrolled 250@1: (234, 940, 9813981997512716251)
busy scrolled 160@1: (144, 940, 9641756670701049130)
busy scrolled 330@2: (298, 880, 10124449385730360392)
detail 250@1: (234, 940, 13427878264941597504)
detail 160@1: (144, 940, 10316700654747025372)
detail 330@2: (298, 880, 2818108641570986715)
";

    /// The open card with everything that can float over it.
    fn floating_card() -> Shown {
        let mut what = busy();
        what.detail = Some(vec!["#1885 Glass chrome".into(), "column: ready".into()]);
        what.over = Over {
            toast: Some("Moved to Done.".into()),
            popover: Some(Popover {
                rows: vec![("Review".into(), false), ("Done".into(), true)],
                hint: "Up and Down choose, Right moves",
            }),
            sheet: Some(Sheet {
                title: "Comment: note, resolves nothing".into(),
                hint: "Enter: send  ·  Esc: discard".into(),
                text: "> draft_".into(),
            }),
        };
        what
    }

    /// Sheets, popovers and toasts are chrome: each is one glass surface, and
    /// none is drawn when nothing floats (card #1885).
    #[test]
    fn the_sheet_popover_and_toast_are_glass_over_the_open_card() {
        let bars = glass_items(
            &{
                let mut w = floating_card();
                w.over = Over::default();
                w
            },
            Some(Flags::default()),
        )
        .len();
        let all = glass_items(&floating_card(), Some(Flags::default()));
        assert_eq!(all.len(), bars + 3, "a sheet, a popover and a toast");
        assert!(
            glass_items(&floating_card(), None).is_empty(),
            "plain stays opaque"
        );
        let mut quiet = floating_card();
        quiet.over = Over::default();
        assert_eq!(glass_items(&quiet, Some(Flags::default())).len(), bars);
    }

    /// Reduced transparency or increased contrast make every overlay opaque,
    /// and on glass the text is the primary colour (4.5:1 floor).
    #[test]
    fn overlays_are_opaque_under_the_flags_and_their_text_is_primary() {
        let c = Chrome::from_theme(&rusty_render::Theme::default());
        for f in [
            Flags {
                reduce_transparency: true,
                ..Flags::default()
            },
            Flags {
                high_contrast: true,
                ..Flags::default()
            },
        ] {
            for g in glass_items(&floating_card(), Some(f)) {
                let rusty_render::Item::Glass { material, .. } = g else {
                    panic!()
                };
                assert!(material.opacity >= 1.0, "{f:?}");
            }
        }
        let mut font = UiText::embedded().expect("fonts");
        let (scene, _) = scene_with(
            &floating_card(),
            0,
            Skin::new(&c, 1.0),
            Some(Flags::default()),
            &mut font,
            (700.0, 500.0),
        );
        let at = scene
            .items
            .iter()
            .position(|i| matches!(i, rusty_render::Item::Glass { rect, .. } if rect.y > 200.0))
            .expect("a foot overlay");
        for i in &scene.items[at..] {
            if let rusty_render::Item::Text(rusty_render::TextRun { color, .. }) = i {
                assert_eq!(*color, c.text);
            }
        }
    }

    /// Every column stays a click target inside the canvas however narrow it
    /// gets or however many columns there are: tabs while they fit, equal
    /// cells when they do not.
    #[test]
    fn every_column_stays_clickable_on_a_narrow_strip() {
        let chrome = Chrome::from_theme(&rusty_render::Theme::default());
        let font = UiText::embedded().expect("fonts");
        for s in [1.0, 2.0] {
            for vw in [100.0, 160.0, 250.0, 900.0] {
                let mut what = busy();
                let head = what.heads[0].clone();
                what.heads = (0..8).map(|_| head.clone()).collect();
                what.heads[2].picked = true;
                let look = Skin::new(&chrome, s);
                let (w, h) = size((vw, 1000.0), s);
                let tree = view_panel(&what, 0, look, None, None, &font, (w, h));
                let whole = Rect {
                    x: 0.0,
                    y: 0.0,
                    w: w as f32,
                    h: h as f32,
                };
                let frame = compose(&tree, whole, &font);
                for i in 0..8 {
                    let at = frame
                        .hits
                        .iter()
                        .find(|hit| hit.id == Target::Column(i).id());
                    let at = at.unwrap_or_else(|| panic!("column {i} at {vw}@{s}")).rect;
                    assert!(
                        at.w > 0.0 && at.x >= 0.0 && at.x + at.w <= w as f32 + 0.01,
                        "column {i} at {vw}@{s}: {at:?} of {w}"
                    );
                }
            }
        }
    }
}
