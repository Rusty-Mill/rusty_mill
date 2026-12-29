//! An attached window's top strip (gui-design F1; geometry D46, scope D45):
//! the session chip, a tab per server window with its layout thumbnail, a
//! "+" for a new window, the detached-blocks chip (D61), the
//! attached-clients count and the caption buttons.
//!
//! Pure: [`paint`] turns a [`Session`] and a [`Look`] into a [`Strip`], the
//! pixels both renderers present plus the spots a click can hit. Sizes are
//! the pack's logical px times the DPI scale, never the terminal zoom.

use super::chrome::Chrome;
use super::layout::Dir;
use super::paint::{Pixmap, Rect, icons};
use super::source::{Session, Tree, WindowTab};
use super::text::{UiText, Weight};
use crate::core::ensure_contrast;
use rusty_render::paint::mix;
use rusty_render::{Flags, Material};

/// Strip height, logical px.
const HEIGHT: f32 = 52.0;
/// Left padding before the session chip.
const LEFT: f32 = 14.0;
/// Chips' height and corner radius.
const CHIP_H: f32 = 34.0;
const CHIP_R: f32 = 7.0;
/// Gap between the parts of a chip, and the session chip's side padding.
const GAP: f32 = 8.0;
const ICON: f32 = 16.0;
const ICON_STROKE: f32 = 1.5;
/// Space each side of the divider after the session chip; its height.
const DIVIDER_SPACE: f32 = 16.0;
const DIVIDER_H: f32 = 24.0;
/// Tab padding (left, right), thumbnail-to-label gap and gap between tabs.
const TAB_PAD: (f32, f32) = (12.0, 14.0);
const THUMB_GAP: f32 = 10.0;
const TAB_GAP: f32 = 6.0;
/// Room the hosted tabs always leave for a terminal tab, so a hosted page has a way back.
const KEEP_TAB: f32 = 230.0;
/// The widest a tab's label gets before it is cut short (D45 d).
const LABEL_MAX: f32 = 160.0;
const THUMB: (f32, f32) = (26.0, 16.0);
/// The "+" button's box, its radius and where its icon sits inside.
const ADD_BOX: f32 = 24.0;
const ADD_R: f32 = 5.0;
/// Caption buttons' width and the space before them.
const CAPTION_W: f32 = 46.0;
const CAPTION_SPACE: f32 = 16.0;
/// Text sizes: chips and tabs, and the clients line.
const TEXT_PX: f32 = 13.0;
const SMALL_PX: f32 = 12.0;
/// The caption close button's hover, native red as on Windows 11.
const CLOSE_HOVER: (u32, u32) = (0xFFFFFF, 0xC42B1C);
/// The detached chip's height and side padding (D61).
const DETACHED_H: f32 = 28.0;
const DETACHED_PAD: f32 = 12.0;
/// What a control that needs the server keeps of its look while the link
/// is down (D62: 45%).
const DISABLED: f32 = 0.45;

/// What a spot on the strip does when clicked.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Spot {
    /// The session chip: its menu (D45 b).
    Session,
    /// Show window `key`.
    Tab(u64),
    /// A new window.
    NewWindow,
    /// The detached chip: its popover (D61).
    Detached,
    /// The hosted tab's waiting-count chip: opens the tab (D53, D106).
    Inbox,
    /// The hosted app tab `n` (D103); the hosting app supplies them.
    Hosted(usize),
    /// The "{n} more" chip: the popover of hosted tabs that don't fit
    /// (D1087, D1088).
    More,
    Minimize,
    Maximize,
    Close,
}

/// How to draw the strip: colours, DPI scale and pointer state.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Look {
    pub chrome: Chrome,
    pub scale: f32,
    pub hover: Option<Spot>,
    pub pressed: Option<Spot>,
    /// Whether the detached popover is open (D61: raised, accent border).
    pub detached_open: bool,
    /// Whether the "{n} more" popover is open (D1088: raised, accent
    /// border).
    pub more_open: bool,
    /// Each hosted tab's label and whether it is the one shown (D103), in
    /// order; empty: none.
    pub tabs: Vec<(&'static str, bool)>,
    /// What waits on the first hosted tab (its chip, D53, D106, D129).
    pub badge: Option<super::tab::Badge>,
    /// The link to the server is down: tabs, "+" and the detached chip
    /// show at 45% and take no clicks (D62).
    pub offline: bool,
    /// Paint the band as glass over an accent wash under these flags
    /// (D1132, D1186); `None`: the plain opaque band.
    pub glass: Option<Flags>,
    /// What draws the window (`GPU`, `CPU`, `CPU (software)`), said before
    /// the clients line; `None`: not said.
    pub backend: Option<&'static str>,
}

/// A painted strip: its pixels and the spots on them. A click anywhere
/// else on it drags the window.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Strip {
    pub pixmap: Pixmap,
    pub spots: Vec<(Rect, Spot)>,
    /// The hosted tabs that didn't fit, in strip order (D1087).
    pub hidden: Vec<usize>,
}

impl Strip {
    /// The spot under `(x, y)`, if any.
    pub(crate) fn spot(&self, x: f32, y: f32) -> Option<Spot> {
        self.spots
            .iter()
            .find(|(r, _)| r.contains(x, y))
            .map(|&(_, s)| s)
    }
}

/// An attached window's strip: the session it shows and its last
/// painting, kept until the session, the look or the width changes.
pub(crate) struct StripState {
    session: Session,
    /// Blocks whose program runs, lit in their thumbnails (D46, D60).
    running: Vec<u64>,
    text: UiText,
    painted: Option<(Look, Strip)>,
}

impl StripState {
    /// A strip showing nothing yet; `None` if the interface font is broken.
    pub(crate) fn new() -> Option<Self> {
        Some(Self {
            session: Session::default(),
            running: Vec::new(),
            text: UiText::embedded()?,
            painted: None,
        })
    }

    /// Show `session` from the next painting on.
    pub(crate) fn show(&mut self, session: Session) {
        if session != self.session {
            self.session = session;
            self.painted = None;
        }
    }

    /// The session shown.
    pub(crate) fn session(&self) -> &Session {
        &self.session
    }

    /// Light `running` blocks' thumbnail cells from the next painting on.
    pub(crate) fn set_running(&mut self, mut running: Vec<u64>) {
        running.sort_unstable();
        if running != self.running {
            self.running = running;
            self.painted = None;
        }
    }

    /// Paint the strip for `look` across `width` px, unless the last
    /// painting already is that.
    pub(crate) fn repaint(&mut self, look: Look, width: usize) {
        let fresh = matches!(&self.painted, Some((l, s)) if *l == look && s.pixmap.width == width);
        if !fresh {
            let strip = paint(&self.session, &self.running, &look, width, &mut self.text);
            self.painted = Some((look, strip));
        }
    }

    /// The last painting, if any.
    pub(crate) fn painted(&self) -> Option<&Strip> {
        self.painted.as_ref().map(|(_, s)| s)
    }
}

/// The strip's height in px at `scale`.
pub(crate) fn height(scale: f32) -> usize {
    (HEIGHT * scale).round() as usize
}

/// One tab's label and its place.
struct TabPlan<'a> {
    tab: &'a WindowTab,
    label: String,
    weight: Weight,
    w: f32,
}

/// Paint `session` across a strip `width` px wide, the `running` blocks
/// lit in their thumbnails.
pub(crate) fn paint(
    session: &Session,
    running: &[u64],
    look: &Look,
    width: usize,
    font: &mut UiText,
) -> Strip {
    // Labels on a glass band take the lifted muted ink (see `on_glass`).
    let lifted;
    let look = if glass_material(&look.chrome, look.glass).is_some() {
        lifted = Look {
            chrome: on_glass(&look.chrome, look.chrome.frame, 1.0),
            ..look.clone()
        };
        &lifted
    } else {
        look
    };
    let s = look.scale;
    let c = &look.chrome;
    let mut p = Pixmap::new(width, height(s), c.frame);
    let backdrop = glass_band(&mut p, look);
    let mut spots = Vec::new();
    let mid = HEIGHT * s / 2.0;
    let base = mid + font.centre_drop(TEXT_PX * s);
    let chip = |x: f32, w: f32| Rect {
        x,
        y: mid - CHIP_H * s / 2.0,
        w,
        h: CHIP_H * s,
    };

    // What the session chip and its divider take.
    let host = format!("on {}", session.host);
    let name_w = font.width(&session.name, Weight::Medium, TEXT_PX * s);
    let host_w = font.width(&host, Weight::Regular, TEXT_PX * s);
    let chip_w = (GAP + ICON + GAP) * s + name_w + GAP * s + host_w + (GAP + ICON + GAP) * s;
    let tabs_x = LEFT * s + chip_w + DIVIDER_SPACE * 2.0 * s + 1.0;
    // "+" keeps its room; the terminal tabs keep up to `KEEP_TAB` of theirs.
    let plus = (TAB_GAP + ADD_BOX + TAB_GAP) * s;
    let all = hosted_width(&look.tabs, font, s);
    let windows = plan_tabs(&session.windows, font, s, f32::MAX);
    let terminal = (windows.iter().map(|t| t.w + TAB_GAP * s).sum::<f32>() - TAB_GAP * s)
        .clamp(0.0, KEEP_TAB * s);

    // The right group first: what the tabs must leave room for.
    let caption_x = width as f32 - 3.0 * CAPTION_W * s;
    caption(&mut p, &mut spots, look, caption_x);
    let clients = with_backend(clients_label(session.clients), look.backend);
    let clients_w = font.width(&clients, Weight::Regular, SMALL_PX * s);
    let text_x = caption_x - CAPTION_SPACE * s - clients_w;
    let icon_x = text_x - (GAP + ICON) * s;
    // The clients line is the first to yield to the hosted tabs (D1088).
    let detached = session.detached.len();
    let others = if detached == 0 {
        0.0
    } else {
        detached_width(font, detached, s) + CAPTION_SPACE * s
    } + look
        .badge
        .as_ref()
        .map_or(0.0, |b| inbox_width(font, &b.label, s) + CAPTION_SPACE * s);
    let crowded = !look.tabs.is_empty()
        && icon_x - CAPTION_SPACE * s - others < tabs_x + terminal + plus + all;
    let mut right = caption_x - CAPTION_SPACE * s;
    if !crowded {
        let small_base = mid + font.centre_drop(SMALL_PX * s);
        p.text(
            font,
            &clients,
            Weight::Regular,
            SMALL_PX * s,
            text_x,
            small_base,
            c.muted,
        );
        p.icon(
            icons::CLIENTS,
            icon_x,
            mid - ICON * s / 2.0,
            ICON * s,
            ICON_STROKE * s,
            c.muted,
        );
        right = icon_x - CAPTION_SPACE * s;
    }
    if detached != 0 {
        let r = detached_chip(&mut p, look, font, detached, right);
        spots.push((r, Spot::Detached));
        right = r.x - CAPTION_SPACE * s;
    }

    // The session chip.
    let mut x = LEFT * s;
    let r = chip(x, chip_w);
    surface(&mut p, look, Spot::Session, r, None);
    spots.push((r, Spot::Session));
    let icon_y = mid - ICON * s / 2.0;
    x += GAP * s;
    p.icon(icons::SERVER, x, icon_y, ICON * s, ICON_STROKE * s, c.muted);
    x += (ICON + GAP) * s;
    x += p.text(
        font,
        &session.name,
        Weight::Medium,
        TEXT_PX * s,
        x,
        base,
        c.text,
    );
    x += GAP * s;
    x += p.text(font, &host, Weight::Regular, TEXT_PX * s, x, base, c.muted);
    x += GAP * s;
    p.icon(
        icons::CHEVRON_DOWN,
        x,
        icon_y,
        ICON * s,
        ICON_STROKE * s,
        c.muted,
    );
    x = r.x + r.w + DIVIDER_SPACE * s;
    p.fill(
        Rect {
            x: x.round(),
            y: mid - DIVIDER_H * s / 2.0,
            w: s.max(1.0).round(),
            h: DIVIDER_H * s,
        },
        0.0,
        c.line,
    );
    x += DIVIDER_SPACE * s + 1.0;

    // "+" and the hosted tab keep their room: the hosted tab is the only way in.
    // With several hosted tabs the chip yields before one overflows (D1088).
    // The terminal tab that stays beside hosted tabs.
    let back = match session.windows.first() {
        Some(tab) if !look.tabs.is_empty() => Some(compact_tab(tab, font, s)),
        _ => None,
    };
    let kept = if look.tabs.len() > 1 {
        terminal
    } else {
        back.as_ref().map_or(0.0, |b| b.w + TAB_GAP * s)
    };
    let reserve = plus + all + kept;
    // The inbox chip yields first: its count alone, then nothing (D129).
    if let Some(badge) = &look.badge {
        let count = badge.count.to_string();
        let fits = [badge.label.as_str(), count.as_str()]
            .into_iter()
            .find(|l| right - inbox_width(font, l, s) - CAPTION_SPACE * s >= x + reserve);
        if let Some(label) = fits {
            let r = inbox_chip(&mut p, look, font, label, right);
            spots.push((r, Spot::Inbox));
            right = r.x - CAPTION_SPACE * s;
        }
    }

    // The tabs, then "+".
    // The open hosted tab, else the first, keeps its room (the way in),
    // with the "more" chip if it isn't the only one; the rest yield so a
    // terminal tab stays to go back to.
    let open = look.tabs.iter().position(|&(_, open)| open);
    let widths: Vec<f32> = look
        .tabs
        .iter()
        .map(|&(label, open)| hosted_tab_width(font, label, open, s))
        .collect();
    let least = match open {
        Some(n) if widths.len() > 1 => {
            widths[n] + TAB_GAP * s + more_width(font, widths.len() - 1, s)
        }
        Some(n) => widths[n],
        None => widths.first().copied().unwrap_or(0.0),
    };
    let reserve = plus + all.min((right - x - plus - KEEP_TAB * s).max(least));
    // Beside hosted tabs, a terminal tab stays, compact if need be, whatever
    // else must yield: with a page open it is the way back to the terminal.
    let mut limit = right - reserve;
    if let Some(back) = &back {
        limit = limit.max((x + back.w).min(right));
    }
    let mut plans = plan_tabs(&session.windows, font, s, limit - x);
    if let (Some(back), Some(first)) = (back, plans.first_mut())
        && x + first.w > limit
    {
        *first = back;
    }
    for plan in plans {
        if x + plan.w > limit {
            break;
        }
        let r = chip(x, plan.w);
        let selected = plan.tab.shown && !look.tabs.iter().any(|&(_, open)| open);
        let spot = Spot::Tab(plan.tab.key);
        surface(&mut p, look, spot, r, selected.then_some(c.base));
        if selected {
            p.border(r, CHIP_R * s, 1.0, c.line);
        }
        spots.push((r, spot));
        let tx = x + TAB_PAD.0 * s;
        // On a lit tab the thumbnail takes the selected fill, which holds
        // against `raised` and `line` as the unselected one can't.
        let lit = selected || look.hover == Some(spot) || look.pressed == Some(spot);
        let fill = |key: u64| {
            if running.contains(&key) {
                c.accent
            } else {
                c.thumb[usize::from(lit)]
            }
        };
        thumbnail(&mut p, plan.tab, fill, tx, mid - THUMB.1 * s / 2.0, s);
        let fg = if selected || look.pressed == Some(spot) {
            c.text
        } else {
            c.muted
        };
        let lx = tx + (THUMB.0 + THUMB_GAP) * s;
        p.text(font, &plan.label, plan.weight, TEXT_PX * s, lx, base, fg);
        x += plan.w + TAB_GAP * s;
    }
    // The open tab's narrowest drawable form: padding and an ellipsis.
    let cut = (TAB_PAD.0 + TAB_PAD.1) * s + font.width("…", Weight::Medium, TEXT_PX * s);
    // "+" yields to the open tab and to the chip that lists the others.
    // `listed` keeps every tab reachable; `least` is what must survive.
    let n = widths.len();
    let listed = match open {
        Some(_) if n > 1 => cut + TAB_GAP * s + more_width(font, n - 1, s),
        Some(_) => cut,
        None if n > 1 => more_width(font, n, s),
        None => widths.first().copied().unwrap_or(0.0),
    };
    let least = open.map_or(listed, |_| cut);
    let room = right - x;
    let after = room - (ADD_BOX + TAB_GAP) * s;
    let spare = n == 0 || after >= listed || (room < listed && (after >= least || room < least));
    if spare && x + ADD_BOX * s <= right {
        let r = Rect {
            x,
            y: mid - ADD_BOX * s / 2.0,
            w: ADD_BOX * s,
            h: ADD_BOX * s,
        };
        let fg = if look.hover == Some(Spot::NewWindow) || look.pressed == Some(Spot::NewWindow) {
            c.text
        } else {
            c.control
        };
        surface_r(&mut p, look, Spot::NewWindow, r, ADD_R * s, None);
        let inset = (ADD_BOX - ICON) * s / 2.0;
        p.icon(
            icons::PLUS,
            r.x + inset,
            r.y + inset,
            ICON * s,
            ICON_STROKE * s,
            fg,
        );
        spots.push((r, Spot::NewWindow));
        x += r.w + TAB_GAP * s;
    }
    let fit = fit_hosted(
        &widths,
        open.map(|n| (n, cut)),
        |n| more_width(font, n, s),
        right - x,
        TAB_GAP * s,
    );
    for &(i, w) in &fit.shown {
        let (label, open) = look.tabs[i];
        let r = chip(x, w);
        hosted_tab(&mut p, look, (i, label, open), font, r, base);
        spots.push((r, Spot::Hosted(i)));
        x += w + TAB_GAP * s;
    }
    if fit.chip {
        let r = chip(x, more_width(font, fit.hidden.len(), s));
        more_chip(&mut p, look, font, fit.hidden.len(), r, base);
        spots.push((r, Spot::More));
    }
    if look.offline {
        disable_server_spots(&mut p, &mut spots, backdrop);
    }
    Strip {
        pixmap: p,
        spots,
        hidden: fit.hidden,
    }
}

/// Which hosted tabs the strip draws and how wide, which are not drawn (the
/// "more" popover's rows), and whether its chip is drawn. The strip draws
/// exactly this, so a tab is always either drawn or in `hidden`.
#[derive(Debug, PartialEq)]
struct Fit {
    shown: Vec<(usize, f32)>,
    hidden: Vec<usize>,
    chip: bool,
}

impl Fit {
    fn new(widths: &[f32], shown: Vec<(usize, f32)>, chip: bool) -> Self {
        let hidden = (0..widths.len())
            .filter(|&i| shown.iter().all(|&(n, _)| n != i))
            .collect();
        Fit {
            shown,
            hidden,
            chip,
        }
    }
}

/// Fit tabs `widths` wide into `room` px with `gap` between them (D1087,
/// D1088): all of them if they fit, else as many from the start as fit
/// beside the chip (`more(n)` wide for `n` hidden), the `open` one always
/// among them. `open` is its index and the narrowest it can be cut to: it is
/// cut before the chip is dropped, and listed with the rest only when not
/// even that fits.
fn fit_hosted(
    widths: &[f32],
    open: Option<(usize, f32)>,
    more: impl Fn(usize) -> f32,
    room: f32,
    gap: f32,
) -> Fit {
    let n = widths.len();
    let total = widths.iter().sum::<f32>() + gap * n.saturating_sub(1) as f32;
    if total <= room {
        return Fit::new(widths, widths.iter().copied().enumerate().collect(), false);
    }
    let rest: Vec<usize> = (0..n)
        .filter(|&i| open.is_none_or(|(o, _)| o != i))
        .collect();
    for lead in (0..=rest.len()).rev() {
        let mut shown: Vec<(usize, f32)> = rest[..lead]
            .iter()
            .copied()
            .chain(open.map(|(o, _)| o))
            .map(|i| (i, widths[i]))
            .collect();
        shown.sort_unstable_by_key(|&(i, _)| i);
        let hidden = n - shown.len();
        let used: f32 = shown.iter().map(|&(_, w)| w + gap).sum();
        if hidden > 0 && used + more(hidden) <= room {
            return Fit::new(widths, shown, true);
        }
    }
    if let Some((o, cut)) = open {
        let beside = room - gap - more(n.saturating_sub(1));
        if n > 1 && beside >= cut {
            return Fit::new(widths, vec![(o, widths[o].min(beside))], true);
        }
        if room >= cut {
            return Fit::new(widths, vec![(o, widths[o].min(room))], false);
        }
    }
    Fit::new(widths, Vec::new(), n > 0 && more(n) <= room)
}

/// A terminal tab at its narrowest, its number alone: the way back to the
/// terminal when a page is open and the strip is full.
fn compact_tab<'a>(tab: &'a WindowTab, font: &UiText, s: f32) -> TabPlan<'a> {
    let weight = if tab.shown {
        Weight::Medium
    } else {
        Weight::Regular
    };
    let label = String::from("1");
    let w =
        (TAB_PAD.0 + THUMB.0 + THUMB_GAP + TAB_PAD.1) * s + font.width(&label, weight, TEXT_PX * s);
    TabPlan {
        tab,
        label,
        weight,
        w,
    }
}

/// A hosted tab's width at `s`; the open one's label is medium.
fn hosted_tab_width(font: &UiText, label: &str, open: bool, s: f32) -> f32 {
    let weight = if open {
        Weight::Medium
    } else {
        Weight::Regular
    };
    (TAB_PAD.0 + TAB_PAD.1) * s + font.width(label, weight, TEXT_PX * s)
}

/// The "{n} more" chip's width: padding, text, gap, chevron, padding.
fn more_width(font: &UiText, n: usize, s: f32) -> f32 {
    (TAB_PAD.0 + GAP + ICON + TAB_PAD.0) * s
        + font.width(&format!("{n} more"), Weight::Regular, TEXT_PX * s)
}

/// The "{n} more" chip in `r` (D1088): an unselected hosted tab with a
/// chevron; raised with an accent border while its popover is open.
fn more_chip(p: &mut Pixmap, look: &Look, font: &mut UiText, n: usize, r: Rect, base: f32) {
    let (s, c) = (look.scale, &look.chrome);
    surface(p, look, Spot::More, r, look.more_open.then_some(c.raised));
    if look.more_open {
        p.border(r, CHIP_R * s, s.max(1.0).round(), c.accent);
    }
    let lit = look.more_open || look.hover == Some(Spot::More);
    let fg = if lit || look.pressed == Some(Spot::More) {
        c.text
    } else {
        c.muted
    };
    let label = format!("{n} more");
    let x = r.x + TAB_PAD.0 * s;
    let w = p.text(font, &label, Weight::Regular, TEXT_PX * s, x, base, fg);
    p.icon(
        icons::CHEVRON_DOWN,
        x + w + GAP * s,
        r.y + (r.h - ICON * s) / 2.0,
        ICON * s,
        ICON_STROKE * s,
        fg,
    );
}

/// The hosted tabs' widest size in px (selected, medium weight, with the gaps
/// between), as [`hosted_tab`] sizes them; none without any.
fn hosted_width(tabs: &[(&str, bool)], font: &UiText, s: f32) -> f32 {
    tabs.iter()
        .map(|&(label, _)| {
            (TAB_PAD.0 + TAB_PAD.1) * s
                + font.width(label, Weight::Medium, TEXT_PX * s)
                + TAB_GAP * s
        })
        .sum::<f32>()
        - if tabs.is_empty() { 0.0 } else { TAB_GAP * s }
}

/// Hosted tab `n` (`label`, open) in `r` (D103), its label cut to fit. It
/// keeps working offline: it is the client's own, not the server's.
fn hosted_tab(
    p: &mut Pixmap,
    look: &Look,
    (n, label, open): (usize, &str, bool),
    font: &mut UiText,
    r: Rect,
    base: f32,
) {
    let (s, c) = (look.scale, &look.chrome);
    let weight = if open {
        Weight::Medium
    } else {
        Weight::Regular
    };
    // Half a pixel spare, so rounding never cuts a label that fits.
    let room = r.w - (TAB_PAD.0 + TAB_PAD.1) * s + 0.5;
    let label = font.fit(label, weight, TEXT_PX * s, room);
    surface(p, look, Spot::Hosted(n), r, open.then_some(c.base));
    if open {
        p.border(r, CHIP_R * s, 1.0, c.line);
    }
    let lit = open || look.hover == Some(Spot::Hosted(n)) || look.pressed == Some(Spot::Hosted(n));
    let fg = if lit { c.text } else { c.muted };
    p.text(
        font,
        &label,
        weight,
        TEXT_PX * s,
        r.x + TAB_PAD.0 * s,
        base,
        fg,
    );
}

/// How many strips make the wash, and how much accent the brightest holds.
pub(super) const WASH_STRIPS: usize = 64;
pub(super) const WASH_PEAK: f32 = 0.8;
/// How far the wash colour is lifted from the accent toward white, so a
/// near-neutral accent still reads as a glow (Nano, 2026-12-21: "brighter").
pub(super) const WASH_LIFT: f32 = 0.6;

/// How far glass labels lift from `muted` toward `text`. The wash is bright
/// enough to read as glass (Nano, 2026-12-26: it "never looked like anything"),
/// which a dim label cannot hold 4.5:1 over, so labels on glass bars carry
/// this lifted colour and stay dimmer than `text`.
const GLASS_MUTED_LIFT: f32 = 0.8;

/// How much of the wash the tint hides on a pixmap-painted bar.
pub(super) const PIXMAP_GLASS_OPACITY: f32 = 0.7;

/// The brightest the pixels behind a glass bar get: the wash at `share` of
/// its peak over `base`, under the `PIXMAP_GLASS_OPACITY` tint of the same
/// colour. Inks are held against this, so they hold everywhere on the bar.
pub(super) fn worst_backdrop(c: &Chrome, base: u32, share: f32) -> u32 {
    let glow = mix(c.accent, 0xFFFFFF, WASH_LIFT);
    mix(
        mix(base, glow, share * WASH_PEAK),
        base,
        PIXMAP_GLASS_OPACITY,
    )
}

/// `c` with the inks a glass bar draws held against its brightest backdrop:
/// `muted` lifted toward `text`, then `failure` and `control` pushed to their
/// floors (4.5:1 text, 3:1 control). `base` is the bar's tint and `share` how
/// much of the wash it takes (1.0 for the strip, `HEADER_WASH` for a header).
pub(super) fn on_glass(c: &Chrome, base: u32, share: f32) -> Chrome {
    let backdrop = worst_backdrop(c, base, share);
    let hold = |ink: u32, floor: f32| ensure_contrast(ink, backdrop, floor);
    Chrome {
        muted: hold(mix(c.muted, c.text, GLASS_MUTED_LIFT), 4.5),
        failure: hold(c.failure, 4.5),
        control: hold(c.control, 3.0),
        ..*c
    }
}

/// The glass material of chrome `c` under `flags`, `None` when it stays
/// opaque: no flags, or flags that make glass opaque (reduced transparency,
/// high contrast). The tint is the `frame` token, so the chrome keeps its look.
pub(super) fn glass_material(c: &Chrome, flags: Option<Flags>) -> Option<Material> {
    let m = Material {
        tint: c.frame,
        ..c.glass(flags?)
    };
    // A pixmap's backdrop is the wash, not the desktop, so its fill can be
    // thinner than `Chrome::glass`'s, which holds 4.5:1 over pure white. The
    // tests below check the real pixels.
    (m.opacity < 1.0).then_some(Material {
        opacity: m.opacity.min(PIXMAP_GLASS_OPACITY),
        ..m
    })
}

/// Paint `r` of `p` as glass: a soft accent wash, brightest a quarter across
/// (the board's, D1163), under the translucent `m.tint` fill. Nothing is
/// behind the pixmap to blur, so there is no blur, only the tint over the
/// wash (D1132).
pub(super) fn wash_region(p: &mut Pixmap, c: &Chrome, m: &Material, r: Rect) {
    let strip = r.w / WASH_STRIPS as f32;
    let peak = WASH_STRIPS as f32 * 0.25;
    let glow = mix(c.accent, 0xFFFFFF, WASH_LIFT);
    for i in 0..WASH_STRIPS {
        let near = 1.0 - ((i as f32 + 0.5 - peak).abs() / (WASH_STRIPS as f32 - peak)).min(1.0);
        let color = mix(c.frame, glow, WASH_PEAK * near);
        p.fill(
            Rect {
                x: r.x + i as f32 * strip,
                y: r.y,
                w: strip + 1.0,
                h: r.h,
            },
            0.0,
            color,
        );
    }
    p.fill_over(r, 0.0, m.tint, m.opacity);
}

/// Paint the band's backdrop for glass: the wash and tint, then a bottom
/// rim. Returns the colour dimmed controls fade into: `frame`, which the
/// band reads as to within the wash.
fn glass_band(p: &mut Pixmap, look: &Look) -> u32 {
    let c = &look.chrome;
    let Some(m) = glass_material(c, look.glass) else {
        return c.frame;
    };
    let (w, h) = (p.width as f32, p.height as f32);
    wash_region(
        p,
        c,
        &m,
        Rect {
            x: 0.0,
            y: 0.0,
            w,
            h,
        },
    );
    let rim = look.scale.max(1.0).round();
    p.fill(
        Rect {
            x: 0.0,
            y: h - rim,
            w,
            h: rim,
        },
        0.0,
        m.rim,
    );
    c.frame
}

/// Fade the spots that need the server to 45% and drop them (D62).
fn disable_server_spots(p: &mut Pixmap, spots: &mut Vec<(Rect, Spot)>, bg: u32) {
    spots.retain(|&(r, spot)| {
        let server = matches!(spot, Spot::Tab(_) | Spot::NewWindow | Spot::Detached);
        if server {
            p.fade(r, bg, DISABLED);
        }
        !server
    });
}

/// The "{n} detached" chip ending at `right` (D61): a zoom icon, the
/// count and a chevron; raised with an accent border while its popover
/// is open.
fn detached_chip(p: &mut Pixmap, look: &Look, font: &mut UiText, n: usize, right: f32) -> Rect {
    let s = look.scale;
    let c = &look.chrome;
    let mid = HEIGHT * s / 2.0;
    let label = format!("{n} detached");
    let w = detached_width(font, n, s);
    let r = Rect {
        x: right - w,
        y: mid - DETACHED_H * s / 2.0,
        w,
        h: DETACHED_H * s,
    };
    let lit = look.detached_open || look.hover == Some(Spot::Detached);
    let rest = if lit { c.raised } else { c.base };
    surface(p, look, Spot::Detached, r, Some(rest));
    let edge = if look.detached_open { c.accent } else { c.line };
    p.border(r, CHIP_R * s, s.max(1.0).round(), edge);
    let icon_y = mid - ICON * s / 2.0;
    let mut x = r.x + DETACHED_PAD * s;
    p.icon(icons::ZOOM, x, icon_y, ICON * s, ICON_STROKE * s, c.muted);
    x += (ICON + GAP) * s;
    let base = mid + font.centre_drop(SMALL_PX * s);
    x += p.text(font, &label, Weight::Medium, SMALL_PX * s, x, base, c.text);
    x += GAP * s;
    p.icon(
        icons::CHEVRON_DOWN,
        x,
        icon_y,
        ICON * s,
        ICON_STROKE * s,
        c.muted,
    );
    r
}

/// The detached chip's width for `n` blocks: icon, gap, text, chevron.
fn detached_width(font: &UiText, n: usize, s: f32) -> f32 {
    (DETACHED_PAD + ICON + GAP + GAP + ICON + DETACHED_PAD) * s
        + font.width(&format!("{n} detached"), Weight::Medium, SMALL_PX * s)
}

/// The inbox chip's width for `label`: icon, gap, text.
fn inbox_width(font: &UiText, label: &str, s: f32) -> f32 {
    (DETACHED_PAD + ICON + GAP + DETACHED_PAD) * s + font.width(label, Weight::Medium, SMALL_PX * s)
}

/// The hosted tab's inbox chip ending at `right` (D53, D129, D22 pattern):
/// the inbox icon and `label` on a raised rest, lit on hover. No chevron:
/// it selects the tab until the D53 popover exists.
fn inbox_chip(p: &mut Pixmap, look: &Look, font: &mut UiText, label: &str, right: f32) -> Rect {
    let s = look.scale;
    let c = &look.chrome;
    let mid = HEIGHT * s / 2.0;
    let w = inbox_width(font, label, s);
    let r = Rect {
        x: right - w,
        y: mid - DETACHED_H * s / 2.0,
        w,
        h: DETACHED_H * s,
    };
    let lit = look.hover == Some(Spot::Inbox) || look.pressed == Some(Spot::Inbox);
    surface(
        p,
        look,
        Spot::Inbox,
        r,
        Some(if lit { c.raised } else { c.base }),
    );
    p.border(r, CHIP_R * s, s.max(1.0).round(), c.line);
    let x = r.x + DETACHED_PAD * s;
    p.icon(
        icons::INBOX,
        x,
        mid - ICON * s / 2.0,
        ICON * s,
        ICON_STROKE * s,
        c.muted,
    );
    let base = mid + font.centre_drop(SMALL_PX * s);
    p.text(
        font,
        label,
        Weight::Medium,
        SMALL_PX * s,
        x + (ICON + GAP) * s,
        base,
        c.text,
    );
    r
}

/// `label`, led by what draws the window when it is said.
fn with_backend(label: String, backend: Option<&str>) -> String {
    match backend {
        Some(b) => format!("{b}  ·  {label}"),
        None => label,
    }
}

/// "{n} clients attached", singular for one.
fn clients_label(n: usize) -> String {
    match n {
        1 => "1 client attached".to_owned(),
        n => format!("{n} clients attached"),
    }
}

/// Each tab's label and width. Labels are cut at [`LABEL_MAX`]; when the
/// tabs still don't fit `room`, unselected ones keep only their number
/// (D45 d).
fn plan_tabs<'a>(tabs: &'a [WindowTab], font: &UiText, s: f32, room: f32) -> Vec<TabPlan<'a>> {
    let plan = |short: bool| -> Vec<TabPlan<'a>> {
        tabs.iter()
            .enumerate()
            .map(|(i, tab)| {
                let weight = if tab.shown {
                    Weight::Medium
                } else {
                    Weight::Regular
                };
                let label = if (short && !tab.shown) || tab.name.is_empty() {
                    format!("{}", i + 1)
                } else {
                    let full = format!("{}  {}", i + 1, tab.name);
                    font.fit(&full, weight, TEXT_PX * s, LABEL_MAX * s)
                };
                let text = font.width(&label, weight, TEXT_PX * s);
                let w = (TAB_PAD.0 + THUMB.0 + THUMB_GAP + TAB_PAD.1) * s + text;
                TabPlan {
                    tab,
                    label,
                    weight,
                    w,
                }
            })
            .collect()
    };
    let total = |p: &[TabPlan]| p.iter().map(|t| t.w + TAB_GAP * s).sum::<f32>();
    let full = plan(false);
    if total(&full) <= room {
        return full;
    }
    plan(true)
}

/// A chip's fill: pressed `line`, hover `raised`, else `rest` (D43).
fn surface(p: &mut Pixmap, look: &Look, spot: Spot, r: Rect, rest: Option<u32>) {
    surface_r(p, look, spot, r, CHIP_R * look.scale, rest);
}

fn surface_r(p: &mut Pixmap, look: &Look, spot: Spot, r: Rect, radius: f32, rest: Option<u32>) {
    let fill = if look.pressed == Some(spot) {
        Some(look.chrome.line)
    } else if look.hover == Some(spot) && rest.is_none() {
        Some(look.chrome.raised)
    } else {
        rest
    };
    if let Some(fill) = fill {
        p.fill(r, radius, fill);
    }
}

/// The minimize, maximize and close buttons from `x` to the right edge,
/// full height, with today's states (D45 a).
fn caption(p: &mut Pixmap, spots: &mut Vec<(Rect, Spot)>, look: &Look, x: f32) {
    let s = look.scale;
    let c = &look.chrome;
    let h = p.height as f32;
    let buttons = [
        (Spot::Minimize, icons::MINIMIZE),
        (Spot::Maximize, icons::MAXIMIZE),
        (Spot::Close, icons::CLOSE),
    ];
    for (i, (spot, path)) in buttons.into_iter().enumerate() {
        let last = i == buttons.len() - 1;
        let bx = x + i as f32 * CAPTION_W * s;
        // The last button runs to the edge: the corner always closes.
        let w = if last {
            p.width as f32 - bx
        } else {
            CAPTION_W * s
        };
        let r = Rect {
            x: bx,
            y: 0.0,
            w,
            h,
        };
        let (hover, pressed) = (look.hover == Some(spot), look.pressed == Some(spot));
        let (fg, bg) = match (spot, hover, pressed) {
            (Spot::Close, true, _) => (CLOSE_HOVER.0, Some(CLOSE_HOVER.1)),
            (_, _, true) => (c.text, Some(c.line)),
            (_, true, _) => (c.text, Some(c.raised)),
            _ => (c.muted, None),
        };
        if let Some(bg) = bg {
            p.fill(r, 0.0, bg);
        }
        let size = 12.0 * s;
        let ix = bx + (CAPTION_W * s - size) / 2.0;
        p.icon(path, ix, (h - size) / 2.0, size, s.max(1.0), fg);
        spots.push((r, spot));
    }
}

/// A tab's 26×16 thumbnail of its window's blocks (D10, D46): a rounded
/// cell per block with 1.5 px gaps, each `fill(key)`.
fn thumbnail(p: &mut Pixmap, tab: &WindowTab, fill: impl Fn(u64) -> u32, x: f32, y: f32, s: f32) {
    // A window with no blocks shows an empty slot.
    let Some(tree) = &tab.tree else {
        return;
    };
    for (key, (fx, fy, fw, fh)) in cells(tree) {
        let r = Rect {
            x: x + (fx * THUMB.0 + 0.5) * s,
            y: y + (fy * THUMB.1 + 0.5) * s,
            w: (fw * THUMB.0 - 1.5) * s,
            h: (fh * THUMB.1 - 1.5) * s,
        };
        p.fill(r, 1.5 * s, fill(key));
    }
}

/// A place in the unit square, as fractions `(x, y, w, h)`.
type Unit = (f32, f32, f32, f32);

/// Each block's key and place in the unit square.
fn cells(tree: &Tree) -> Vec<(u64, Unit)> {
    let mut out = Vec::new();
    place(tree, (0.0, 0.0, 1.0, 1.0), &mut out);
    out
}

fn place(tree: &Tree, at: Unit, out: &mut Vec<(u64, Unit)>) {
    let (x, y, w, h) = at;
    match tree {
        Tree::Pane(key) => out.push((*key, at)),
        Tree::Split { dir, ratio, a, b } => {
            let r = ratio.clamp(0.0, 1.0);
            let (first, second) = match dir {
                Dir::Vertical => ((x, y, w * r, h), (x + w * r, y, w * (1.0 - r), h)),
                Dir::Horizontal => ((x, y, w, h * r), (x, y + h * r, w, h * (1.0 - r))),
            };
            place(a, first, out);
            place(b, second, out);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Look, Session, Spot, Tree, WindowTab, cells, clients_label, height, paint};
    use crate::core::Theme;
    use crate::gui::chrome::Chrome;
    use crate::gui::layout::Dir;
    use crate::gui::source::Detached;
    use crate::gui::text::UiText;
    use rusty_render::Flags;

    fn session(windows: usize) -> Session {
        Session {
            name: "rusty_mill".into(),
            host: "baileyai".into(),
            windows: (0..windows)
                .map(|i| WindowTab {
                    key: i as u64 + 10,
                    name: format!("window {i}"),
                    tree: Some(Tree::Split {
                        dir: Dir::Vertical,
                        ratio: 0.6,
                        a: Box::new(Tree::Pane(1)),
                        b: Box::new(Tree::Pane(2)),
                    }),
                    shown: i == 0,
                })
                .collect(),
            clients: 2,
            local: true,
            sessions: Vec::new(),
            hosts: Vec::new(),
            detached: Vec::new(),
            peers: Vec::new(),
            overview: None,
        }
    }

    fn look(scale: f32) -> Look {
        Look {
            chrome: Chrome::from_theme(&Theme::default()),
            scale,
            hover: None,
            pressed: None,
            detached_open: false,
            more_open: false,
            tabs: vec![("let em loose", false)],
            badge: None,
            offline: false,
            glass: None,
            backend: None,
        }
    }

    fn font() -> UiText {
        UiText::embedded().expect("embedded faces")
    }

    #[test]
    fn the_strip_is_52_logical_px_scaled_by_dpi() {
        assert_eq!(height(1.0), 52);
        assert_eq!(height(1.5), 78);
        let strip = paint(&session(1), &[], &look(2.0), 1200, &mut font());
        assert_eq!((strip.pixmap.width, strip.pixmap.height), (1200, 104));
    }

    #[test]
    fn every_window_gets_a_tab_in_order_after_the_session_chip() {
        let strip = paint(&session(3), &[], &look(1.0), 1400, &mut font());
        let xs: Vec<(f32, Spot)> = strip.spots.iter().map(|(r, s)| (r.x, *s)).collect();
        let order: Vec<Spot> = {
            let mut v = xs.clone();
            v.sort_by(|a, b| a.0.total_cmp(&b.0));
            v.into_iter().map(|(_, s)| s).collect()
        };
        assert_eq!(
            order,
            [
                Spot::Session,
                Spot::Tab(10),
                Spot::Tab(11),
                Spot::Tab(12),
                Spot::NewWindow,
                Spot::Hosted(0),
                Spot::Minimize,
                Spot::Maximize,
                Spot::Close,
            ]
        );
    }

    #[test]
    fn the_top_right_corner_closes() {
        let strip = paint(&session(1), &[], &look(1.0), 900, &mut font());
        assert_eq!(strip.spot(899.0, 0.0), Some(Spot::Close));
        assert_eq!(strip.spot(899.0, 51.0), Some(Spot::Close));
    }

    #[test]
    fn empty_strip_is_no_spot_so_it_drags() {
        let strip = paint(&session(1), &[], &look(1.0), 1400, &mut font());
        assert_eq!(strip.spot(700.0, 26.0), None);
        assert_eq!(strip.spot(2.0, 26.0), None, "the left padding");
    }

    #[test]
    fn crowded_tabs_drop_unselected_names_then_stop_before_the_right_group() {
        let roomy = paint(&session(3), &[], &look(1.0), 1400, &mut font());
        let tab_w = |strip: &super::Strip, key| {
            strip
                .spots
                .iter()
                .find(|(_, s)| *s == Spot::Tab(key))
                .map(|(r, _)| r.w)
        };
        let tight = paint(&session(3), &[], &look(1.0), 880, &mut font());
        let (a, b) = (
            tab_w(&roomy, 11).expect("tab"),
            tab_w(&tight, 11).expect("tab"),
        );
        assert!(b < a, "unselected tab shrinks: {a} -> {b}");
        assert_eq!(
            tab_w(&tight, 10),
            tab_w(&roomy, 10),
            "the selected one keeps its name"
        );
        let crowded = paint(&session(30), &[], &look(1.0), 760, &mut font());
        let clients_x = crowded
            .spots
            .iter()
            .find(|(_, s)| *s == Spot::Minimize)
            .map(|(r, _)| r.x)
            .expect("caption");
        assert!(
            crowded
                .spots
                .iter()
                .filter(|(_, s)| matches!(s, Spot::Tab(_) | Spot::NewWindow))
                .all(|(r, _)| r.x + r.w < clients_x - 100.0),
            "tabs stop before the clients line"
        );
    }

    #[test]
    fn hover_and_press_change_only_the_pixels() {
        let mut f = font();
        let rest = paint(&session(2), &[], &look(1.0), 1200, &mut f);
        let mut hovered = look(1.0);
        hovered.hover = Some(Spot::Tab(11));
        let hover = paint(&session(2), &[], &hovered, 1200, &mut f);
        assert_eq!(rest.spots, hover.spots);
        assert_ne!(rest.pixmap, hover.pixmap);
    }

    #[test]
    fn the_selected_tab_has_the_base_surface() {
        let strip = paint(&session(2), &[], &look(1.0), 1200, &mut font());
        let (r, _) = strip
            .spots
            .iter()
            .find(|(_, s)| *s == Spot::Tab(10))
            .expect("tab");
        let c = look(1.0).chrome;
        let px = |x: f32, y: f32| strip.pixmap.pixels()[y as usize * 1200 + x as usize];
        assert_eq!(px(r.x + r.w - 4.0, r.y + 4.0), c.base);
        assert_eq!(px(r.x + r.w + 2.0, r.y + 4.0), c.frame);
    }

    #[test]
    fn thumbnails_split_as_the_tree_does() {
        let tree = Tree::Split {
            dir: Dir::Vertical,
            ratio: 0.6,
            a: Box::new(Tree::Pane(1)),
            b: Box::new(Tree::Split {
                dir: Dir::Horizontal,
                ratio: 0.5,
                a: Box::new(Tree::Pane(2)),
                b: Box::new(Tree::Pane(3)),
            }),
        };
        let got = cells(&tree);
        let keys: Vec<u64> = got.iter().map(|c| c.0).collect();
        assert_eq!(keys, [1, 2, 3]);
        let got: Vec<_> = got.into_iter().map(|c| c.1).collect();
        assert_eq!(got[0], (0.0, 0.0, 0.6, 1.0));
        assert!((got[1].0 - 0.6).abs() < 1e-6 && got[1].3 == 0.5);
        assert!((got[2].1 - 0.5).abs() < 1e-6);
    }

    /// The band's top row, which no chip reaches.
    fn top_row(glass: Option<Flags>) -> Vec<u32> {
        let look = Look { glass, ..look(1.0) };
        let strip = paint(&session(1), &[], &look, 1200, &mut font());
        strip.pixmap.pixels()[..1200].to_vec()
    }

    #[test]
    fn glass_shows_an_accent_wash_that_peaks_a_quarter_across() {
        let c = look(1.0).chrome;
        let row = top_row(Some(Flags::default()));
        let dist = |p: u32| {
            (0..3)
                .map(|i| ((p >> (8 * i)) & 255).abs_diff((c.frame >> (8 * i)) & 255))
                .sum::<u32>()
        };
        let (peak, end) = (dist(row[300]), dist(row[1199]));
        assert!(peak > 0 && peak > end, "peak {peak}, end {end}");
        assert_ne!(row[300], c.frame);
    }

    #[test]
    fn reduced_transparency_or_high_contrast_keep_the_band_plain() {
        let c = look(1.0).chrome;
        for flags in [
            Flags {
                reduce_transparency: true,
                ..Flags::default()
            },
            Flags {
                high_contrast: true,
                ..Flags::default()
            },
        ] {
            assert!(top_row(Some(flags)).iter().all(|&p| p == c.frame));
        }
        assert!(top_row(None).iter().all(|&p| p == c.frame));
    }

    #[test]
    fn the_glass_band_keeps_text_readable_on_every_tab_state() {
        let c = super::on_glass(&look(1.0).chrome, look(1.0).chrome.frame, 1.0);
        let row = top_row(Some(Flags::default()));
        let lum = |p: u32| {
            let ch = |s: u32| {
                let v = ((p >> s) & 255) as f32 / 255.0;
                if v <= 0.04045 {
                    v / 12.92
                } else {
                    ((v + 0.055) / 1.055).powf(2.4)
                }
            };
            0.2126 * ch(16) + 0.7152 * ch(8) + 0.0722 * ch(0)
        };
        let ratio = |a: u32, b: u32| {
            let (x, y) = (lum(a) + 0.05, lum(b) + 0.05);
            x.max(y) / x.min(y)
        };
        let worst = row
            .iter()
            .map(|&p| ratio(c.muted, p))
            .fold(f32::MAX, f32::min);
        assert!(worst >= 4.5, "muted on the band: {worst}");
        // The unhovered new-window control and the error ink hold their floors
        // over the brightest part of the wash too.
        let worst = row
            .iter()
            .map(|&p| ratio(c.control, p))
            .fold(f32::MAX, f32::min);
        assert!(worst >= 3.0, "control on the band: {worst}");
        let worst = row
            .iter()
            .map(|&p| ratio(c.failure, p))
            .fold(f32::MAX, f32::min);
        assert!(worst >= 4.5, "failure on the band: {worst}");
    }

    #[test]
    fn the_strip_names_what_draws_the_window_before_the_clients_line() {
        use super::with_backend;
        assert_eq!(
            with_backend("1 client attached".into(), Some("GPU")),
            "GPU  ·  1 client attached"
        );
        assert_eq!(
            with_backend("2 clients attached".into(), None),
            "2 clients attached"
        );
        let mut f = font();
        let plain = paint(&session(1), &[], &look(1.0), 1400, &mut f);
        let said = Look {
            backend: Some("CPU (software)"),
            ..look(1.0)
        };
        let named = paint(&session(1), &[], &said, 1400, &mut f);
        assert_ne!(plain.pixmap.pixels(), named.pixmap.pixels());
        // Only the pixels change: the same controls take the same clicks.
        assert_eq!(plain.spots.len(), named.spots.len());
    }

    #[test]
    fn one_client_is_singular() {
        assert_eq!(clients_label(1), "1 client attached");
        assert_eq!(clients_label(3), "3 clients attached");
    }

    #[test]
    fn a_running_block_lights_its_thumbnail_cell() {
        let mut f = font();
        let c = look(1.0).chrome;
        let accent = |strip: &super::Strip| {
            strip
                .pixmap
                .pixels()
                .iter()
                .filter(|&&px| px == c.accent)
                .count()
        };
        let idle = paint(&session(1), &[], &look(1.0), 1200, &mut f);
        let running = paint(&session(1), &[2], &look(1.0), 1200, &mut f);
        assert_eq!(accent(&idle), 0);
        assert!(accent(&running) > 0, "block 2's cell is the accent");
    }

    fn with_detached(n: usize) -> Session {
        let mut s = session(2);
        s.detached = (0..n)
            .map(|i| Detached {
                key: 30 + i as u64,
                name: format!("block {i}"),
                since: None,
            })
            .collect();
        s
    }

    #[test]
    fn the_detached_chip_shows_only_with_detached_blocks() {
        let mut f = font();
        let none = paint(&session(2), &[], &look(1.0), 1200, &mut f);
        assert!(!none.spots.iter().any(|(_, s)| *s == Spot::Detached));
        let some = paint(&with_detached(2), &[], &look(1.0), 1200, &mut f);
        let (chip, _) = some
            .spots
            .iter()
            .find(|(_, s)| *s == Spot::Detached)
            .expect("a detached chip");
        assert_eq!(chip.h, 28.0);
        let add = some
            .spots
            .iter()
            .find(|(_, s)| *s == Spot::NewWindow)
            .map(|(r, _)| r.x + r.w)
            .expect("+");
        assert!(add < chip.x, "the chip sits right of the tabs");
    }

    #[test]
    fn an_open_detached_chip_has_an_accent_border() {
        let mut f = font();
        let c = look(1.0).chrome;
        let accent = |strip: &super::Strip| {
            strip
                .pixmap
                .pixels()
                .iter()
                .filter(|&&px| px == c.accent)
                .count()
        };
        let shut = paint(&with_detached(1), &[], &look(1.0), 1200, &mut f);
        let open = Look {
            detached_open: true,
            tabs: vec![("let em loose", false)],
            badge: None,
            ..look(1.0)
        };
        let open = paint(&with_detached(1), &[], &open, 1200, &mut f);
        assert_eq!(accent(&shut), 0);
        assert!(accent(&open) > 0);
    }

    #[test]
    fn offline_only_the_session_chip_and_captions_take_clicks() {
        let mut f = font();
        let offline = Look {
            offline: true,
            ..look(1.0)
        };
        let strip = paint(&with_detached(1), &[], &offline, 1400, &mut f);
        let spots: Vec<Spot> = strip.spots.iter().map(|&(_, s)| s).collect();
        assert_eq!(
            spots,
            [
                Spot::Minimize,
                Spot::Maximize,
                Spot::Close,
                Spot::Session,
                Spot::Hosted(0)
            ]
        );
    }

    #[test]
    fn the_lel_tab_takes_the_selection_from_the_session_tab() {
        let mut f = font();
        let sess = session(3);
        let plain = paint(&sess, &[], &look(1.0), 1400, &mut f);
        let lit = Look {
            tabs: vec![("let em loose", true)],
            badge: None,
            ..look(1.0)
        };
        let open = paint(&sess, &[], &lit, 1400, &mut f);
        assert_ne!(plain.pixmap, open.pixmap);
        let at = |s: &super::Strip| {
            s.spots
                .iter()
                .find(|(_, k)| matches!(k, Spot::Hosted(_)))
                .map(|&(r, _)| r)
        };
        assert!(at(&plain).is_some_and(|r| r.w > 0.0));
        // Medium weight is a little wider; the tab stays where it is.
        assert_eq!(at(&plain).map(|r| r.x), at(&open).map(|r| r.x));
    }

    #[test]
    fn several_hosted_tabs_each_get_a_spot_in_order_and_the_open_one_is_lit() {
        let mut f = font();
        let sess = session(2);
        let two = Look {
            tabs: vec![("let em loose", false), ("portfolio", true)],
            ..look(1.0)
        };
        let strip = paint(&sess, &[], &two, 1400, &mut f);
        let at = |n: usize| {
            strip
                .spots
                .iter()
                .find(|(_, k)| *k == Spot::Hosted(n))
                .map(|&(r, _)| r)
        };
        let (a, b) = (at(0).expect("first"), at(1).expect("second"));
        assert!(a.x + a.w < b.x, "side by side, in order");
        assert!(at(2).is_none());
        let one = paint(&sess, &[], &look(1.0), 1400, &mut f);
        assert_ne!(strip.pixmap, one.pixmap);
    }

    #[test]
    fn a_narrow_strip_drops_the_hosted_tabs_that_do_not_fit_from_the_end() {
        let mut f = font();
        let sess = session(2);
        let two = Look {
            tabs: vec![("let em loose", false), ("portfolio", false)],
            ..look(1.0)
        };
        let full = paint(&sess, &[], &two, 1400, &mut f);
        let right = |s: &super::Strip, n| {
            s.spots
                .iter()
                .find(|(_, k)| *k == Spot::Hosted(n))
                .map(|&(r, _)| r.x + r.w)
        };
        let first_end = right(&full, 0).expect("first");
        let mut seen_second = false;
        for width in (300..1400).rev().step_by(20) {
            let s = paint(&sess, &[], &two, width, &mut f);
            seen_second |= right(&s, 1).is_some();
            if right(&s, 1).is_some() {
                assert!(
                    right(&s, 0).is_some(),
                    "{width}px: the second needs the first"
                );
            }
        }
        assert!(seen_second && first_end > 0.0);
    }

    #[test]
    fn overflowing_hosted_tabs_leave_a_terminal_tab_to_return_to() {
        let mut f = font();
        let sess = session(2);
        let many = Look {
            tabs: vec![
                ("let em loose", false),
                ("portfolio", false),
                ("mill board", false),
            ],
            badge: None,
            ..look(1.0)
        };
        // The first hosted tab keeps its room as before; later ones must not
        // cost the terminal tab.
        let none = Look {
            tabs: vec![("let em loose", false)],
            ..many.clone()
        };
        for width in (300..1400).step_by(20) {
            let has = |l: &Look, f: &mut UiText| {
                let s = paint(&sess, &[], l, width, f);
                s.spots.iter().any(|(_, k)| matches!(k, Spot::Tab(_)))
            };
            if !has(&none, &mut f) {
                continue; // too narrow for a tab beside the first hosted one
            }
            let s = paint(&sess, &[], &many, width, &mut f);
            assert!(
                s.spots.iter().any(|(_, k)| matches!(k, Spot::Tab(_))),
                "{width}px: no terminal tab to return to"
            );
        }
    }

    /// Three hosted tabs, `open` one of them shown.
    fn three(open: Option<usize>) -> Look {
        Look {
            tabs: ["let em loose", "mill board", "portfolio"]
                .into_iter()
                .enumerate()
                .map(|(i, label)| (label, open == Some(i)))
                .collect(),
            ..look(1.0)
        }
    }

    #[test]
    fn every_hosted_tab_is_drawn_or_listed_and_the_open_one_stays() {
        let mut f = font();
        for width in (300..1400).step_by(4) {
            for open in [None, Some(0), Some(1), Some(2)] {
                for windows in [1, 3, 12] {
                    let strip = paint(&session(windows), &[], &three(open), width, &mut f);
                    let drawn: Vec<usize> = strip
                        .spots
                        .iter()
                        .filter_map(|&(_, k)| match k {
                            Spot::Hosted(n) => Some(n),
                            _ => None,
                        })
                        .collect();
                    let chip = spot_rect(&strip, Spot::More);
                    let at = format!("{width}px, {windows} windows, open {open:?}");
                    let mut every: Vec<usize> =
                        drawn.iter().chain(&strip.hidden).copied().collect();
                    every.sort_unstable();
                    if width < 700 {
                        continue; // below this even the chip may not fit
                    }
                    assert_eq!(every, [0, 1, 2], "{at}");
                    assert_eq!(chip.is_some(), !strip.hidden.is_empty(), "{at}");
                    if let Some(n) = open {
                        assert!(drawn.contains(&n), "{at}: the open tab");
                    }
                    let caption = spot_rect(&strip, Spot::Minimize).expect("minimize");
                    for &(r, k) in &strip.spots {
                        if matches!(k, Spot::Hosted(_) | Spot::More) {
                            assert!(r.x + r.w <= caption.x, "{at}: {k:?} under captions");
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn the_clients_line_yields_before_a_hosted_tab() {
        let mut f = font();
        // Nano's window: all three fit at 816 px once the line is gone.
        let mut nano = Session {
            name: "cosy-oak".into(),
            host: "BEAST".into(),
            clients: 1,
            ..session(1)
        };
        nano.windows[0].name = "main".into();
        let strip = paint(&nano, &[], &three(None), 816, &mut f);
        assert_eq!(strip.hidden, Vec::<usize>::new());
        assert!(spot_rect(&strip, Spot::More).is_none());
    }

    #[test]
    fn an_opened_tab_takes_the_last_slot_and_the_rest_keep_their_order() {
        let more = |_: usize| 60.0;
        let fit = |open: Option<usize>, room| {
            let open = open.map(|n| (n, 30.0));
            let fit = super::fit_hosted(&[90.0, 90.0, 90.0], open, more, room, 6.0);
            let shown: Vec<usize> = fit.shown.iter().map(|t| t.0).collect();
            (shown, fit.hidden, fit.chip)
        };
        assert_eq!(fit(None, 300.0), (vec![0, 1, 2], vec![], false));
        assert_eq!(fit(None, 270.0).0, [0, 1]);
        assert_eq!(fit(Some(2), 270.0).0, [0, 2]);
        assert_eq!(fit(Some(2), 270.0).1, [1]);
        // Narrower: the chip alone, or the open tab cut short beside it.
        assert_eq!(fit(None, 100.0), (vec![], vec![0, 1, 2], true));
        assert_eq!(fit(Some(1), 100.0), (vec![1], vec![0, 2], true));
        // Room for the chip but not for the chip and a cut tab: the tab.
        assert_eq!(fit(Some(1), 70.0), (vec![1], vec![0, 2], false));
        // Not even a cut tab: it is listed with the rest, never lost.
        assert_eq!(fit(Some(1), 20.0), (vec![], vec![0, 1, 2], false));
        let narrow_chip = super::fit_hosted(&[90.0], Some((0, 80.0)), more, 70.0, 6.0);
        assert!(narrow_chip.chip);
        assert_eq!(narrow_chip.hidden, [0]);
    }

    #[test]
    fn resizing_keeps_the_way_back_and_the_open_tab() {
        let mut f = font();
        let mut long = session(3);
        long.windows[0].name = "a very long window name that will be cut".into();
        for session in [session(1), session(12), long] {
            for open in [None, Some(0), Some(1), Some(2)] {
                for width in (300..1400).rev() {
                    let strip = paint(&session, &[], &three(open), width, &mut f);
                    let at = format!("{width}px, open {open:?}");
                    let captions = spot_rect(&strip, Spot::Minimize).expect("minimize").x;
                    let session_end = spot_rect(&strip, Spot::Session).map(|r| r.x + r.w);
                    // Room past the session chip for a tab each side.
                    let room = captions - session_end.expect("session chip");
                    if room < 200.0 {
                        continue;
                    }
                    if room >= 280.0 {
                        let chip = spot_rect(&strip, Spot::More).is_some();
                        assert!(strip.hidden.is_empty() || chip, "{at}: the others");
                    }
                    let back = strip.spots.iter().find(|s| matches!(s.1, Spot::Tab(_)));
                    let back = back.unwrap_or_else(|| panic!("{at}: no terminal tab")).0;
                    assert!(back.x + back.w <= captions, "{at}: terminal tab");
                    let Some(open) = open else { continue };
                    let tab = spot_rect(&strip, Spot::Hosted(open));
                    let tab = tab.unwrap_or_else(|| panic!("{at}: the open tab"));
                    assert!(tab.x + tab.w <= captions + 0.5, "{at}: open tab");
                }
            }
        }
    }

    #[test]
    fn at_every_width_a_tab_is_drawn_or_listed() {
        let mut f = font();
        for width in 200..900 {
            for open in [None, Some(1)] {
                let strip = paint(&session(3), &[], &three(open), width, &mut f);
                for n in 0..3 {
                    let drawn = spot_rect(&strip, Spot::Hosted(n)).is_some();
                    assert_ne!(drawn, strip.hidden.contains(&n), "{width}px tab {n}");
                }
            }
        }
    }

    #[test]
    fn without_a_hosted_tab_the_strip_has_no_spot_for_one() {
        let mut f = font();
        let none = Look {
            tabs: vec![],
            badge: None,
            ..look(1.0)
        };
        let strip = paint(&session(3), &[], &none, 1400, &mut f);
        assert!(
            !strip
                .spots
                .iter()
                .any(|&(_, k)| matches!(k, Spot::Hosted(_)))
        );
    }

    #[test]
    fn the_lel_tab_stays_reachable_in_a_crowded_strip() {
        let mut f = font();
        for width in [700, 900, 1100, 1400] {
            let strip = paint(&session(12), &[], &look(1.0), width, &mut f);
            let has = |spot| strip.spots.iter().any(|&(_, k)| k == spot);
            assert!(has(Spot::Hosted(0)), "{width}px: LEL tab");
            assert!(has(Spot::NewWindow), "{width}px: +");
        }
    }

    fn waiting(n: usize) -> Look {
        Look {
            badge: Some(super::super::tab::Badge {
                count: n,
                label: format!("{n} decisions waiting"),
            }),
            ..look(1.0)
        }
    }

    fn spot_rect(strip: &super::Strip, spot: Spot) -> Option<crate::gui::paint::Rect> {
        strip
            .spots
            .iter()
            .find(|&&(_, k)| k == spot)
            .map(|&(r, _)| r)
    }

    #[test]
    fn the_inbox_chip_draws_the_inbox_icon_before_its_text() {
        let mut f = font();
        let look = waiting(3);
        let strip = paint(&session(1), &[], &look, 1400, &mut f);
        let r = spot_rect(&strip, Spot::Inbox).expect("an inbox chip");
        let px = strip.pixmap.pixels();
        let w = strip.pixmap.width;
        let (x0, y0) = (
            (r.x + super::DETACHED_PAD) as usize,
            (super::HEIGHT / 2.0 - super::ICON / 2.0) as usize,
        );
        let icon = super::ICON as usize;
        let inked = (y0..y0 + icon)
            .flat_map(|y| (x0..x0 + icon).map(move |x| y * w + x))
            .filter(|&i| px[i] != look.chrome.base)
            .count();
        assert!(inked > 10, "the icon's strokes: {inked} px");
    }

    #[test]
    fn the_inbox_chip_yields_before_the_lel_tab_and_plus() {
        let mut f = font();
        let mut shown = Vec::new();
        for width in [700, 760, 900, 1100, 1400] {
            for windows in [1, 3, 12] {
                let strip = paint(&session(windows), &[], &waiting(12), width, &mut f);
                let has = |spot| spot_rect(&strip, spot).is_some();
                assert!(has(Spot::Hosted(0)), "{width}px, {windows}: LEL tab");
                assert!(has(Spot::NewWindow), "{width}px, {windows}: +");
                let Some(chip) = spot_rect(&strip, Spot::Inbox) else {
                    continue;
                };
                shown.push((width, windows, chip.w));
                for &(r, k) in &strip.spots {
                    let apart = r.x + r.w <= chip.x || chip.x + chip.w <= r.x;
                    assert!(k == Spot::Inbox || apart, "{width}px: chip over {k:?}");
                }
            }
        }
        // As the window narrows: the words, then the count alone, then
        // nothing.
        let mut widths = Vec::new();
        for width in (400..=1400).rev().step_by(10) {
            let strip = paint(&session(1), &[], &waiting(12), width, &mut f);
            widths.push(spot_rect(&strip, Spot::Inbox).map(|r| r.w));
        }
        widths.dedup();
        let [Some(full), Some(count), None] = widths[..] else {
            panic!("chip widths as the window narrows: {widths:?}");
        };
        assert!(count < full);
    }
}
