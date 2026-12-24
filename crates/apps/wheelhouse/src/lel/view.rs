//! Painting the LEL tab body (gui-design D53-D58, frame L1) into a pixmap
//! that covers the window under the strip: the stage strip, the read-only
//! intent panel, the claims map and the decision inbox, with the inbox rows a
//! click can hit. Pure drawing: the data is [`Map`] and [`Tab`], the colours
//! are the chrome's, and no new colour is introduced (D54).
#![cfg_attr(not(test), expect(dead_code))] // wired by the tab shell in a later slice (#1416)

use super::bars;
use super::inbox::Item;
use super::map::{Map, MapClaim, Stage, StageState, Status};
use super::tab::Tab;
use rusty_term::gui::Chrome;
use rusty_term::gui::{Pixmap, Rect, icons};
use rusty_term::gui::{UiText, Weight};

/// The strip above the view and the ribbon under it, which stay.
pub(super) const STRIP_H: f32 = 52.0;
const RIBBON_H: f32 = 34.0;
/// The view's inset from the window's sides and the strip (D47).
pub(super) const INSET: f32 = 8.0;
pub(super) const MARGIN: f32 = 16.0;
const GAP: f32 = 12.0;
pub(super) const RADIUS: f32 = 9.0;
const INTENT_W: f32 = 300.0;
const INBOX_W: f32 = 360.0;
/// The least a claims panel is given before the intent panel gives way.
const CLAIMS_MIN: f32 = 240.0;
const STAGE_H: f32 = 36.0;
pub(super) const HEAD_H: f32 = 32.0;
const ROW_H: f32 = 48.0;
const CARD_H: f32 = 64.0;
pub(super) const NAME_PX: f32 = 13.0;
pub(super) const SMALL_PX: f32 = 12.0;
pub(super) const ICON: f32 = 16.0;
pub(super) const STROKE: f32 = 1.4;
const BAR_H: f32 = 4.0;
/// How far a glass bar sits in from its panel's edge and top, in px.
const BAR_PAD: f32 = 4.0;
pub(super) const RING: f32 = 2.0;

/// A painted tab: its pixels and the inbox rows on them, by list index.
pub(crate) struct Painted {
    pub pixmap: Pixmap,
    pub rows: Vec<(Rect, usize)>,
}

impl Painted {
    /// The inbox row under `(x, y)`, in the pixmap's own px.
    pub(crate) fn hit(&self, x: f32, y: f32) -> Option<usize> {
        self.rows
            .iter()
            .find(|(r, _)| r.contains(x, y))
            .map(|&(_, i)| i)
    }
}

/// The view's size in px for a window `view` px wide and high at `s`.
pub(super) fn size(view: (f32, f32), s: f32) -> (f32, f32) {
    let w = (view.0 - 2.0 * INSET * s).max(1.0);
    let h = (view.1 - (STRIP_H + RIBBON_H + INSET) * s).max(1.0);
    (w.round(), h.round())
}

/// Paints the tab for `chrome` at `scale`. `map` is `None` until the first
/// claims read arrives.
///
/// With `bars` the stages strip and each panel's heading sit on a glass bar
/// the callback draws for a size in px (D1132, card #1948); the text goes on
/// top, and rows and bodies stay opaque. `None` is the plain tab.
pub(crate) fn paint(
    tab: &Tab,
    map: Option<&Map>,
    (c, s): (&Chrome, f32),
    font: &mut UiText,
    view: (f32, f32),
    mut bars: Option<&mut bars::Draw<'_>>,
) -> Painted {
    let (w, h) = size(view, s);
    let mut out = Pixmap::clear(w as usize, h as usize);
    let whole = Rect {
        x: 0.0,
        y: 0.0,
        w,
        h,
    };
    out.fill(whole, RADIUS * s, c.frame);
    let (x0, y0) = (MARGIN * s, MARGIN * s);
    let inner_w = w - 2.0 * x0;
    let glass = bars.is_some();
    let ink = if glass { c.text } else { c.muted };
    let mut bar = |out: &mut Pixmap, r: Rect, font: &mut UiText| {
        if let Some(draw) = bars.as_mut() {
            draw(out, r, font);
        }
    };
    if let Some(map) = map {
        let strip = Rect {
            x: x0,
            y: y0,
            w: inner_w,
            h: STAGE_H * s,
        };
        bar(&mut out, strip, font);
        paint_stages(&mut out, map, (x0, y0, inner_w), (c, s), glass, font);
    }
    let top = y0 + (STAGE_H + GAP) * s;
    let panel_h = (h - top - MARGIN * s).max(1.0);
    let at = |x: f32, w: f32| Rect {
        x,
        y: top,
        w,
        h: panel_h,
    };
    let (gap, bw) = (GAP * s, INBOX_W * s);
    // Narrow views drop the intent panel first, then the claims map, so no
    // panel is ever squeezed below its minimum or drawn past the pixmap.
    let three = (INTENT_W + CLAIMS_MIN + INBOX_W + 2.0 * GAP) * s;
    let two = (CLAIMS_MIN + INBOX_W + GAP) * s;
    let (intent, claims, inbox) = if inner_w >= three {
        let iw = INTENT_W * s;
        let cw = inner_w - iw - bw - 2.0 * gap;
        (
            Some(at(x0, iw)),
            Some(at(x0 + iw + gap, cw)),
            at(x0 + iw + cw + 2.0 * gap, bw),
        )
    } else if inner_w >= two {
        let cw = inner_w - bw - gap;
        (None, Some(at(x0, cw)), at(x0 + cw + gap, bw))
    } else {
        (None, None, at(x0, inner_w.max(1.0)))
    };
    for r in [intent, claims, Some(inbox)].into_iter().flatten() {
        out.fill(r, RADIUS * s, c.base);
        out.border(r, RADIUS * s, s, c.line);
    }
    // Each heading's bar, centred on the line `paint_head` centres its text on.
    let pad = BAR_PAD * s;
    let head = |r: Rect| Rect {
        x: r.x + pad,
        y: r.y + pad,
        w: (r.w - 2.0 * pad).max(1.0),
        h: (HEAD_H * s - 2.0 * pad).max(1.0),
    };
    if let Some(r) = intent {
        bar(&mut out, head(r), font);
        paint_intent(&mut out, map, r, (c, s), ink, font);
    }
    if let Some(r) = claims {
        bar(&mut out, head(r), font);
        paint_claims(&mut out, map, r, (c, s), ink, font);
    }
    bar(&mut out, head(inbox), font);
    let rows = paint_inbox(&mut out, tab, inbox, (c, s), ink, font);
    out.border(whole, RADIUS * s, s, c.line);
    Painted { pixmap: out, rows }
}

fn stage_name(stage: Stage) -> &'static str {
    match stage {
        Stage::Intent => "Intent",
        Stage::Skeletons => "Skeletons",
        Stage::UnderAttack => "Under attack",
        Stage::ShadowRun => "Shadow run",
        Stage::LivingApp => "Living app",
    }
}

fn stage_word(state: StageState) -> &'static str {
    match state {
        StageState::Done => "Done",
        StageState::Current => "Now",
        StageState::Pending => "Later",
    }
}

/// The five stages, numbered, each with a glyph and a word (D55).
fn paint_stages(
    out: &mut Pixmap,
    map: &Map,
    (x, y, w): (f32, f32, f32),
    (c, s): (&Chrome, f32),
    on_glass: bool,
    font: &mut UiText,
) {
    let cell = w / map.stages.len() as f32;
    for (i, &(stage, state)) in map.stages.iter().enumerate() {
        let left = x + i as f32 * cell;
        let mid = y + STAGE_H * s / 2.0;
        // On a glass bar only `accent` and `text` hold their contrast.
        let color = match state {
            StageState::Current => c.accent,
            _ if on_glass => c.text,
            StageState::Done => c.muted,
            StageState::Pending => c.dim,
        };
        let glyph = match state {
            StageState::Done => icons::CHECK,
            StageState::Current => icons::CHEVRON_RIGHT,
            StageState::Pending => icons::PAUSE,
        };
        out.icon(
            glyph,
            left,
            mid - ICON * s / 2.0,
            ICON * s,
            STROKE * s,
            color,
        );
        let px = NAME_PX * s;
        let label = format!("{} {}", i + 1, stage_name(stage));
        let label = font.fit(&label, Weight::Medium, px, cell - (ICON + 24.0) * s);
        let used = out.text(
            font,
            &label,
            Weight::Medium,
            px,
            left + (ICON + 6.0) * s,
            mid + font.centre_drop(px),
            if state == StageState::Current {
                c.text
            } else {
                color
            },
        );
        let spx = SMALL_PX * s;
        out.text(
            font,
            stage_word(state),
            Weight::Regular,
            spx,
            left + (ICON + 12.0) * s + used,
            mid + font.centre_drop(spx),
            if on_glass { c.text } else { c.muted },
        );
    }
}

/// A panel's header: a title on the left, a note on the right.
pub(super) fn paint_head(
    out: &mut Pixmap,
    r: Rect,
    texts: (&str, &str),
    look: (&Chrome, f32),
    font: &mut UiText,
) -> f32 {
    paint_head_in(out, r, texts, look, look.0.muted, font)
}

/// [`paint_head`] with the note in `note_ink`: on a glass bar only `text`
/// holds its contrast over the wash, `muted` does not (`Chrome::glass`).
fn paint_head_in(
    out: &mut Pixmap,
    r: Rect,
    (title, note): (&str, &str),
    (c, s): (&Chrome, f32),
    note_ink: u32,
    font: &mut UiText,
) -> f32 {
    let px = NAME_PX * s;
    let mid = r.y + HEAD_H * s / 2.0;
    let x = r.x + MARGIN * s * 0.75;
    out.text(
        font,
        title,
        Weight::Medium,
        px,
        x,
        mid + font.centre_drop(px),
        c.text,
    );
    let spx = SMALL_PX * s;
    let width = font.width(note, Weight::Regular, spx);
    out.text(
        font,
        note,
        Weight::Regular,
        spx,
        r.x + r.w - MARGIN * s * 0.75 - width,
        mid + font.centre_drop(spx),
        note_ink,
    );
    r.y + HEAD_H * s
}

/// The task brief, read-only (D56).
fn paint_intent(
    out: &mut Pixmap,
    map: Option<&Map>,
    r: Rect,
    (c, s): (&Chrome, f32),
    note_ink: u32,
    font: &mut UiText,
) {
    let y = paint_head_in(
        out,
        r,
        ("Product intent", "Read-only"),
        (c, s),
        note_ink,
        font,
    );
    let x = r.x + MARGIN * s * 0.75;
    let (px, room) = (SMALL_PX * s, r.w - 1.5 * MARGIN * s);
    let Some(brief) = map.and_then(|m| m.intent.brief.as_deref()) else {
        let base = y + 8.0 * s + font.centre_drop(px);
        out.text(font, "No brief yet", Weight::Regular, px, x, base, c.muted);
        return;
    };
    for (i, line) in brief
        .lines()
        .take((((r.h - HEAD_H * s) / (18.0 * s)) as usize).saturating_sub(2))
        .enumerate()
    {
        let line = font.fit(line, Weight::Regular, px, room);
        let base = y + (8.0 + 18.0 * i as f32) * s + font.centre_drop(px);
        out.text(font, &line, Weight::Regular, px, x, base, c.text);
    }
    let base = r.y + r.h - 14.0 * s;
    out.text(
        font,
        "This is the task brief. It is edited outside this view.",
        Weight::Regular,
        px,
        x,
        base,
        c.dim,
    );
}

fn status_word(status: Status) -> &'static str {
    match status {
        Status::Accepted => "Settled",
        Status::Open => "Open",
        Status::Escalated => "Needs you",
        Status::Dropped => "Dropped",
        Status::Void => "Void",
        Status::Superseded => "Superseded",
    }
}

/// The claims, grouped by feature area. No new colour (D54): a claim that
/// needs the human takes the accent, a settled one slate, the rest muted.
fn paint_claims(
    out: &mut Pixmap,
    map: Option<&Map>,
    r: Rect,
    (c, s): (&Chrome, f32),
    note_ink: u32,
    font: &mut UiText,
) {
    let total: usize = map.map_or(0, |m| m.groups.iter().map(|g| g.claims.len()).sum());
    let note = match map {
        Some(m) if m.gathering => "new, gathering".to_owned(),
        Some(_) => format!("{total} claims"),
        None => "reading".to_owned(),
    };
    let mut y = paint_head_in(out, r, ("Claims", &note), (c, s), note_ink, font);
    let Some(map) = map else {
        return;
    };
    let x = r.x + MARGIN * s * 0.75;
    let room = r.w - 1.5 * MARGIN * s;
    let bottom = r.y + r.h;
    for group in &map.groups {
        if y + ROW_H * s > bottom {
            break;
        }
        let px = SMALL_PX * s;
        out.text(
            font,
            &group.name,
            Weight::Medium,
            px,
            x,
            y + 10.0 * s + font.centre_drop(px),
            c.muted,
        );
        y += 22.0 * s;
        for claim in &group.claims {
            if y + ROW_H * s > bottom {
                return;
            }
            paint_claim(
                out,
                claim,
                Rect {
                    x,
                    y,
                    w: room,
                    h: ROW_H * s,
                },
                (c, s),
                font,
            );
            y += ROW_H * s;
        }
    }
}

/// One claim: its text, a status glyph and word, and progress to accept.
fn paint_claim(
    out: &mut Pixmap,
    claim: &MapClaim,
    r: Rect,
    (c, s): (&Chrome, f32),
    font: &mut UiText,
) {
    let color = match claim.status {
        Status::Escalated => c.accent,
        Status::Accepted => c.muted,
        _ => c.dim,
    };
    let glyph = match claim.status {
        Status::Accepted => icons::CHECK,
        Status::Escalated => icons::ALERT,
        _ => icons::PAUSE,
    };
    let px = NAME_PX * s;
    let word = status_word(claim.status);
    let spx = SMALL_PX * s;
    let word_w = font.width(word, Weight::Regular, spx);
    let right = r.x + r.w;
    let line = r.y + 14.0 * s;
    out.icon(
        glyph,
        right - word_w - (ICON + 6.0) * s,
        line - ICON * s / 2.0,
        ICON * s,
        STROKE * s,
        color,
    );
    out.text(
        font,
        word,
        Weight::Regular,
        spx,
        right - word_w,
        line + font.centre_drop(spx),
        color,
    );
    let text = font.fit(
        &claim.text,
        Weight::Regular,
        px,
        r.w - word_w - (ICON + 18.0) * s,
    );
    out.text(
        font,
        &text,
        Weight::Regular,
        px,
        r.x,
        line + font.centre_drop(px),
        c.text,
    );
    let bar = Rect {
        x: r.x,
        y: r.y + 32.0 * s,
        w: r.w,
        h: BAR_H * s,
    };
    out.fill(bar, BAR_H * s / 2.0, c.sunk);
    let done = progress(claim);
    if done > 0.0 {
        out.fill(
            Rect {
                w: bar.w * done,
                ..bar
            },
            BAR_H * s / 2.0,
            color,
        );
    }
}

/// How far a claim is to its accept point, 0 to 1.
fn progress(claim: &MapClaim) -> f32 {
    if claim.status == Status::Accepted {
        return 1.0;
    }
    if claim.accept_at <= 0 {
        return 0.0;
    }
    (claim.score.max(0) as f32 / claim.accept_at as f32).clamp(0.0, 1.0)
}

/// The decision inbox: a card per waiting decision, the selected one ringed.
fn paint_inbox(
    out: &mut Pixmap,
    tab: &Tab,
    r: Rect,
    (c, s): (&Chrome, f32),
    note_ink: u32,
    font: &mut UiText,
) -> Vec<(Rect, usize)> {
    let items = tab.list().items();
    let waiting = if items.is_empty() {
        String::new()
    } else {
        format!("{} waiting", items.len())
    };
    let mut y = paint_head_in(out, r, ("Inbox", &waiting), (c, s), note_ink, font);
    let x = r.x + MARGIN * s * 0.75;
    let room = r.w - 1.5 * MARGIN * s;
    let mut rows = Vec::new();
    if items.is_empty() {
        let (px, spx) = (NAME_PX * s, SMALL_PX * s);
        out.text(
            font,
            "Nothing needs you",
            Weight::Regular,
            px,
            x,
            y + 10.0 * s + font.centre_drop(px),
            c.text,
        );
        let hint = "Decisions appear here when a claim needs your call.";
        let hint = font.fit(hint, Weight::Regular, spx, room);
        out.text(
            font,
            &hint,
            Weight::Regular,
            spx,
            x,
            y + 30.0 * s + font.centre_drop(spx),
            c.muted,
        );
    }
    let selected = tab.list().selected().map(|i| i.id.as_str());
    // As many cards as fit under the header; the window follows the selection
    // so the decision an action would target is always on screen.
    let step = (CARD_H + 8.0) * s;
    let room_h = r.y + r.h - y - 24.0 * s;
    let cap = (room_h / step).floor().max(0.0) as usize;
    let at = items
        .iter()
        .position(|i| Some(i.id.as_str()) == selected)
        .unwrap_or(0);
    let first = (at + 1).saturating_sub(cap);
    let last = (first + cap).min(items.len());
    for (i, item) in items.iter().enumerate().take(last).skip(first) {
        let card = Rect {
            x,
            y,
            w: room,
            h: CARD_H * s,
        };
        paint_card(
            out,
            item,
            card,
            selected == Some(item.id.as_str()),
            (c, s),
            font,
        );
        rows.push((card, i));
        y += step;
    }
    if cap > 0 && items.len() > last - first {
        let spx = SMALL_PX * s;
        let more = format!("{}-{} of {}", first + 1, last, items.len());
        let width = font.width(&more, Weight::Regular, spx);
        out.text(
            font,
            &more,
            Weight::Regular,
            spx,
            r.x + r.w - MARGIN * s * 0.75 - width,
            r.y + r.h - 14.0 * s,
            c.muted,
        );
    }
    if let Some(note) = tab.note() {
        let spx = SMALL_PX * s;
        let note = font.fit(note, Weight::Regular, spx, (room - 90.0 * s).max(0.0));
        out.text(
            font,
            &note,
            Weight::Regular,
            spx,
            x,
            r.y + r.h - 14.0 * s,
            c.muted,
        );
    }
    rows
}

/// A decision card: glyph and title, then the host's reason and detail.
fn paint_card(
    out: &mut Pixmap,
    item: &Item,
    r: Rect,
    selected: bool,
    (c, s): (&Chrome, f32),
    font: &mut UiText,
) {
    out.fill(r, RADIUS * s, c.raised);
    out.border(r, RADIUS * s, s, c.line);
    let pad = 12.0 * s;
    let (px, spx) = (NAME_PX * s, SMALL_PX * s);
    let lead = if item.irreversible {
        icons::ALERT
    } else {
        icons::BRANCH
    };
    let line = r.y + 18.0 * s;
    out.icon(
        lead,
        r.x + pad,
        line - ICON * s / 2.0,
        ICON * s,
        STROKE * s,
        c.accent,
    );
    let tx = r.x + pad + (ICON + 6.0) * s;
    let title = font.fit(&item.title, Weight::Medium, px, r.x + r.w - pad - tx);
    out.text(
        font,
        &title,
        Weight::Medium,
        px,
        tx,
        line + font.centre_drop(px),
        c.text,
    );
    let reason = match &item.detail {
        Some(d) => format!("{} · {d}", item.reason),
        None => item.reason.clone(),
    };
    let reason = font.fit(&reason, Weight::Regular, spx, r.w - 2.0 * pad);
    out.text(
        font,
        &reason,
        Weight::Regular,
        spx,
        r.x + pad,
        r.y + 42.0 * s + font.centre_drop(spx),
        c.muted,
    );
    if selected {
        out.border(r.inset(s), RADIUS * s, RING * s, c.accent);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rusty_term::gui::Chrome;

    fn chrome() -> Chrome {
        Chrome::from_theme(&rusty_term::core::Theme::default())
    }

    const INBOX: &str = include_str!("testdata/lel_inbox.json");

    fn tab() -> Tab {
        let mut tab = Tab::default();
        tab.loaded(Ok(INBOX));
        tab
    }

    #[test]
    fn the_view_fills_the_window_less_strip_and_ribbon() {
        let (w, h) = size((1000.0, 700.0), 2.0);
        assert_eq!((w, h), (968.0, 512.0));
    }

    #[test]
    fn a_waiting_decision_is_a_hittable_row() {
        let Some(mut font) = UiText::embedded() else {
            return;
        };
        let tab = tab();
        let n = tab.list().items().len();
        assert!(n > 0, "the fixture has decisions");
        let p = paint(
            &tab,
            None,
            (&chrome(), 1.0),
            &mut font,
            (1400.0, 900.0),
            None,
        );
        assert_eq!(p.rows.len(), n.min(p.rows.len()));
        let (r, i) = p.rows[0];
        assert_eq!(p.hit(r.x + 2.0, r.y + 2.0), Some(i));
        assert_eq!(p.hit(1.0, 1.0), None);
    }

    #[test]
    fn an_empty_inbox_draws_no_rows() {
        let Some(mut font) = UiText::embedded() else {
            return;
        };
        let p = paint(
            &Tab::default(),
            None,
            (&chrome(), 1.0),
            &mut font,
            (1400.0, 900.0),
            None,
        );
        assert!(p.rows.is_empty());
        assert_eq!((p.pixmap.width, p.pixmap.height), (1384, 806));
    }

    #[test]
    fn a_short_view_with_a_brief_does_not_underflow() {
        let Some(mut font) = UiText::embedded() else {
            return;
        };
        let map = Map {
            intent: crate::lel::map::Intent {
                brief: Some("Goal\nAlways\nNever".to_owned()),
                version: 1,
            },
            stages: [
                (Stage::Intent, StageState::Done),
                (Stage::Skeletons, StageState::Current),
                (Stage::UnderAttack, StageState::Pending),
                (Stage::ShadowRun, StageState::Pending),
                (Stage::LivingApp, StageState::Pending),
            ],
            groups: vec![],
            gathering: false,
        };
        let p = paint(
            &tab(),
            Some(&map),
            (&chrome(), 1.0),
            &mut font,
            (1400.0, 240.0),
            None,
        );
        assert_eq!(p.pixmap.height, 146, "painted without underflow");
    }

    #[test]
    fn the_selection_stays_on_screen_in_a_short_inbox() {
        let Some(mut font) = UiText::embedded() else {
            return;
        };
        let mut tab = tab();
        let n = tab.list().items().len();
        for _ in 0..n {
            tab.key(crate::lel::tab::Key::Down);
        }
        let at = tab
            .list()
            .items()
            .iter()
            .position(|i| Some(&i.id) == tab.list().selected().map(|s| &s.id))
            .unwrap();
        let p = paint(
            &tab,
            None,
            (&chrome(), 1.0),
            &mut font,
            (1400.0, 400.0),
            None,
        );
        assert!(p.rows.len() < n, "the view is too short for every card");
        assert!(p.rows.iter().any(|&(_, i)| i == at));
    }

    #[test]
    fn short_views_keep_every_hit_row_inside_the_pixmap() {
        let Some(mut font) = UiText::embedded() else {
            return;
        };
        for height in [240.0, 180.0, 120.0] {
            let p = paint(
                &tab(),
                None,
                (&chrome(), 1.0),
                &mut font,
                (1400.0, height),
                None,
            );
            let h = p.pixmap.height as f32;
            for (r, _) in &p.rows {
                assert!(
                    r.y >= 0.0 && r.y + r.h <= h,
                    "{height}: {} > {h}",
                    r.y + r.h
                );
            }
        }
    }

    #[test]
    fn narrow_views_keep_every_hit_row_inside_the_pixmap() {
        let Some(mut font) = UiText::embedded() else {
            return;
        };
        for width in [400.0, 600.0, 800.0] {
            let p = paint(
                &tab(),
                None,
                (&chrome(), 1.0),
                &mut font,
                (width, 900.0),
                None,
            );
            let w = p.pixmap.width as f32;
            for (r, _) in &p.rows {
                assert!(r.x >= 0.0 && r.x + r.w <= w, "{width}: {} > {w}", r.x + r.w);
            }
        }
    }

    #[test]
    fn a_settled_claim_is_full_and_an_open_one_is_partial() {
        let claim = |status, score| MapClaim {
            id: 1,
            text: String::new(),
            domains: vec![],
            status,
            score,
            accept_at: 10,
            confidence: 0,
            spent: 0,
            budget: 0,
            deps: vec![],
            candidates: vec![],
            current: None,
            human_touched: false,
            holdout_due: false,
            proven_at: None,
        };
        assert_eq!(progress(&claim(Status::Accepted, 0)), 1.0);
        assert_eq!(progress(&claim(Status::Open, 5)), 0.5);
        assert_eq!(progress(&claim(Status::Open, 99)), 1.0);
        assert_eq!(progress(&claim(Status::Open, -3)), 0.0);
    }

    fn a_map() -> Map {
        Map {
            intent: crate::lel::map::Intent {
                brief: Some("Goal\nAlways\nNever".to_owned()),
                version: 1,
            },
            stages: [
                (Stage::Intent, StageState::Done),
                (Stage::Skeletons, StageState::Current),
                (Stage::UnderAttack, StageState::Pending),
                (Stage::ShadowRun, StageState::Pending),
                (Stage::LivingApp, StageState::Pending),
            ],
            groups: vec![],
            gathering: false,
        }
    }

    /// The bars the glass tab lays, as the rectangles the tab paints them in.
    fn bar_rects(w: usize, s: f32) -> Vec<Rect> {
        let mut out: Vec<Rect> = Vec::new();
        let mut font = UiText::embedded().expect("fonts");
        let tab = tab();
        let mut record = |_: &mut Pixmap, r: Rect, _: &mut UiText| out.push(r);
        paint(
            &tab,
            Some(&a_map()),
            (&chrome(), s),
            &mut font,
            (w as f32, 900.0),
            Some(&mut record),
        );
        out
    }

    /// One bar over the stage strip and one over each of the three headings,
    /// each inside its panel and as high as its heading, centred on it.
    #[test]
    fn the_glass_tab_asks_for_a_bar_under_the_strip_and_each_heading() {
        let rects = bar_rects(1400, 1.0);
        assert_eq!(rects.len(), 4);
        assert_eq!(rects[0].h, STAGE_H);
        for r in &rects[1..] {
            assert_eq!(r.h, HEAD_H - 2.0 * BAR_PAD);
        }
        let narrow = bar_rects(700, 1.0);
        assert_eq!(narrow.len(), 3, "the intent panel gives way, and its bar");
        assert!(bar_rects(1400, 2.0)[0].h == 2.0 * STAGE_H);
    }

    /// Glass changes the bars and nothing else: every pixel outside them is
    /// the plain tab's, so rows and bodies stay opaque.
    #[test]
    fn glass_changes_only_the_bars() {
        let mut font = UiText::embedded().expect("fonts");
        let (tab, map, view) = (tab(), a_map(), (1400.0, 900.0));
        let plain = paint(&tab, Some(&map), (&chrome(), 1.0), &mut font, view, None);
        let mut bars = crate::lel::bars::Bars::new(
            crate::glass::Raster::new("test", rusty_board_ui::Flags::default())
                .with_glass(Some(rusty_board_ui::Flags::default()))
                .without_gpu(),
        )
        .expect("glass");
        let mut lay = |out: &mut Pixmap, r: Rect, font: &mut UiText| {
            bars.lay(out, (&chrome(), 1.0), r, font);
        };
        let glass = paint(
            &tab,
            Some(&map),
            (&chrome(), 1.0),
            &mut font,
            view,
            Some(&mut lay),
        );
        let rects = bar_rects(1400, 1.0);
        let w = plain.pixmap.width;
        let inside = |i: usize| {
            let (x, y) = ((i % w) as f32 + 0.5, (i / w) as f32 + 0.5);
            rects.iter().any(|r| r.contains(x, y))
        };
        let moved = |i: usize| plain.pixmap.pixels()[i] != glass.pixmap.pixels()[i];
        let all = 0..plain.pixmap.pixels().len();
        assert_eq!(all.clone().filter(|&i| !inside(i) && moved(i)).count(), 0);
        assert!(all.filter(|&i| inside(i) && moved(i)).count() > 0);
        assert_eq!(plain.rows, glass.rows, "the hit rows do not move");
    }

    /// Tiny and odd viewports with glass paint without a panic and keep the
    /// pixmap the plain tab would have.
    #[test]
    fn glass_survives_tiny_viewports() {
        let mut font = UiText::embedded().expect("fonts");
        let (tab, map) = (tab(), a_map());
        let flags = rusty_board_ui::Flags::default();
        let raster = crate::glass::Raster::new("test", flags)
            .with_glass(Some(flags))
            .without_gpu();
        let mut bars = crate::lel::bars::Bars::new(raster).expect("glass");
        for view in [
            (1.0, 1.0),
            (20.0, 20.0),
            (60.0, 300.0),
            (300.0, 60.0),
            (1400.0, 130.0),
        ] {
            let plain = paint(&tab, Some(&map), (&chrome(), 1.0), &mut font, view, None);
            let mut lay = |out: &mut Pixmap, r: Rect, font: &mut UiText| {
                bars.lay(out, (&chrome(), 1.0), r, font);
            };
            let glass = paint(
                &tab,
                Some(&map),
                (&chrome(), 1.0),
                &mut font,
                view,
                Some(&mut lay),
            );
            let size = |p: &Painted| (p.pixmap.width, p.pixmap.height);
            assert_eq!(size(&plain), size(&glass), "{view:?}");
        }
    }

    /// Over the glass only `text` and `accent` hold their contrast
    /// (`Chrome::glass`): no muted or dim text is left inside a bar, while the
    /// plain tab still draws it there.
    #[test]
    fn text_on_the_glass_bars_is_never_muted_or_dim() {
        let mut font = UiText::embedded().expect("fonts");
        let (tab, map, view) = (tab(), a_map(), (1400.0, 900.0));
        let c = chrome();
        let plain = paint(&tab, Some(&map), (&c, 1.0), &mut font, view, None);
        let flags = rusty_board_ui::Flags::default();
        let mut bars = crate::lel::bars::Bars::new(
            crate::glass::Raster::new("test", flags)
                .with_glass(Some(flags))
                .without_gpu(),
        )
        .expect("glass");
        let mut lay = |out: &mut Pixmap, r: Rect, font: &mut UiText| {
            bars.lay(out, (&c, 1.0), r, font);
        };
        let glass = paint(&tab, Some(&map), (&c, 1.0), &mut font, view, Some(&mut lay));
        let rects = bar_rects(1400, 1.0);
        let w = plain.pixmap.width;
        let count = |p: &Painted, ink: u32| {
            (0..p.pixmap.pixels().len())
                .filter(|&i| p.pixmap.pixels()[i] & 0x00FF_FFFF == ink & 0x00FF_FFFF)
                .filter(|&i| {
                    let (x, y) = ((i % w) as f32 + 0.5, (i / w) as f32 + 0.5);
                    rects.iter().any(|r| r.contains(x, y))
                })
                .count()
        };
        for ink in [c.muted, c.dim] {
            assert!(
                count(&plain, ink) > 0,
                "the plain tab draws {ink:06X} in the bars"
            );
            assert_eq!(count(&glass, ink), 0, "glass text in {ink:06X}");
        }
    }
}
