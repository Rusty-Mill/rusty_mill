//! Paints the Mill Board tab into a pixmap under the strip: one raised panel,
//! a title and project, the column strip, then the selected column's cards
//! scrolled by whole rows. App tabs are drawn in pixels (Nano, 2026-12-07);
//! colours are the chrome's, none is new. Status is words, never colour alone.

use super::tab::{Shown, Status};
use rusty_term::gui::{Chrome, Pixmap, Rect, UiText, Weight};

/// The strip above the view and the view's inset from it and the sides.
pub(super) const STRIP_H: f32 = 52.0;
pub(super) const INSET: f32 = 8.0;
const MARGIN: f32 = 16.0;
const RADIUS: f32 = 9.0;
const TITLE_PX: f32 = 16.0;
const NAME_PX: f32 = 13.0;
const SMALL_PX: f32 = 12.0;
const ROW_H: f32 = 48.0;
const HEAD_H: f32 = 40.0;
const COLS_H: f32 = 32.0;

/// The view's size in px for a window `view` px wide and high at `s`.
pub(super) fn size(view: (f32, f32), s: f32) -> (usize, usize) {
    let w = (view.0 - 2.0 * INSET * s).max(1.0);
    let h = (view.1 - (STRIP_H + INSET) * s).max(1.0);
    (w.round() as usize, h.round() as usize)
}

/// How many card rows fit a view of height `h` px at `s`.
pub(super) fn visible(h: usize, s: f32) -> usize {
    (((h as f32) - (HEAD_H + COLS_H + 2.0 * MARGIN) * s) / (ROW_H * s))
        .floor()
        .max(1.0) as usize
}

/// The first row to show so that row `picked` is on screen, from `skip`.
pub(super) fn scroll(skip: usize, picked: usize, shown: usize) -> usize {
    skip.clamp((picked + 1).saturating_sub(shown), picked)
}

pub(super) fn paint(
    what: &Shown,
    skip: usize,
    (c, s): (&Chrome, f32),
    font: &mut UiText,
    view: (f32, f32),
) -> Pixmap {
    let (w, h) = size(view, s);
    let mut out = Pixmap::clear(w, h);
    let whole = Rect {
        x: 0.0,
        y: 0.0,
        w: w as f32,
        h: h as f32,
    };
    out.fill(whole, RADIUS * s, c.base);
    out.border(whole, RADIUS * s, s, c.line);
    let (x, inner) = (MARGIN * s, w as f32 - 2.0 * MARGIN * s);
    let mid = MARGIN * s + HEAD_H * s / 2.0;
    let px = TITLE_PX * s;
    let used = out.text(
        font,
        "Mill Board",
        Weight::Medium,
        px,
        x,
        mid + font.centre_drop(px),
        c.text,
    );
    let spx = SMALL_PX * s;
    let note = match &what.status {
        Status::Loading => format!("{}  ·  reading…", what.project),
        Status::Ready => format!("{}  ·  P next project, R refresh", what.project),
        Status::Failed(why) => format!("{}  ·  read failed: {why}", what.project),
    };
    let tone = if matches!(what.status, Status::Failed(_)) {
        c.accent
    } else {
        c.muted
    };
    let room = (inner - used - 16.0 * s).max(1.0);
    let note = font.fit(&note, Weight::Regular, spx, room);
    let at = x + inner - font.width(&note, Weight::Regular, spx);
    out.text(
        font,
        &note,
        Weight::Regular,
        spx,
        at,
        mid + font.centre_drop(spx),
        tone,
    );
    paint_columns(
        &mut out,
        what,
        (x, inner, (c, s)),
        font,
        mid + HEAD_H * s / 2.0,
    );
    paint_cards(&mut out, what, skip, (c, s), font, (w, h));
    out
}

/// One entry per board column, the selected one in medium weight with a bar
/// under it; each shows its name and card count.
fn paint_columns(
    out: &mut Pixmap,
    what: &Shown,
    (x, inner, (c, s)): (f32, f32, (&Chrome, f32)),
    font: &mut UiText,
    y: f32,
) {
    if what.heads.is_empty() {
        return;
    }
    let cell = inner / what.heads.len() as f32;
    let px = NAME_PX * s;
    for (i, head) in what.heads.iter().enumerate() {
        let left = x + i as f32 * cell;
        let weight = if head.picked {
            Weight::Medium
        } else {
            Weight::Regular
        };
        let label = font.fit(
            &format!("{} {}", head.label, head.count),
            weight,
            px,
            cell - 8.0 * s,
        );
        let color = if head.picked { c.text } else { c.muted };
        out.text(
            font,
            &label,
            weight,
            px,
            left,
            y + COLS_H * s / 2.0 + font.centre_drop(px),
            color,
        );
        if head.picked {
            let bar = Rect {
                x: left,
                y: y + COLS_H * s - 3.0 * s,
                w: cell - 8.0 * s,
                h: 2.0 * s,
            };
            out.fill(bar, s, c.accent);
        }
    }
}

fn paint_cards(
    out: &mut Pixmap,
    what: &Shown,
    skip: usize,
    (c, s): (&Chrome, f32),
    font: &mut UiText,
    (w, h): (usize, usize),
) {
    let (x, inner) = (MARGIN * s, w as f32 - 2.0 * MARGIN * s);
    let top = (MARGIN + HEAD_H + COLS_H) * s + 8.0 * s;
    let (npx, spx) = (NAME_PX * s, SMALL_PX * s);
    if what.lines.is_empty() {
        let word = if what.heads.is_empty() {
            "Nothing read yet."
        } else {
            "No cards in this column."
        };
        out.text(
            font,
            word,
            Weight::Regular,
            spx,
            x,
            top + 14.0 * s + font.centre_drop(spx),
            c.muted,
        );
    }
    for (i, line) in what.lines.iter().skip(skip).take(visible(h, s)).enumerate() {
        let y = top + i as f32 * ROW_H * s;
        if line.picked {
            let bar = Rect {
                x: 6.0 * s,
                y: y - 2.0 * s,
                w: w as f32 - 12.0 * s,
                h: ROW_H * s - 4.0 * s,
            };
            out.fill(bar, 6.0 * s, c.raised);
        }
        let title = font.fit(&line.title, Weight::Medium, npx, inner);
        out.text(
            font,
            &title,
            Weight::Medium,
            npx,
            x,
            y + 14.0 * s + font.centre_drop(npx),
            c.text,
        );
        if !line.detail.is_empty() {
            let detail = font.fit(&line.detail, Weight::Regular, spx, inner);
            out.text(
                font,
                &detail,
                Weight::Regular,
                spx,
                x,
                y + 34.0 * s + font.centre_drop(spx),
                c.muted,
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn size_never_collapses_and_visible_is_at_least_one() {
        assert_eq!(size((0.0, 0.0), 1.0), (1, 1));
        assert_eq!(visible(1, 1.0), 1);
        assert!(visible(600, 1.0) > 5);
    }

    #[test]
    fn scrolling_keeps_the_picked_row_on_screen() {
        assert_eq!(scroll(0, 0, 5), 0);
        assert_eq!(scroll(0, 9, 5), 5);
        assert_eq!(scroll(7, 3, 5), 3);
        assert_eq!(scroll(2, 4, 5), 2);
    }
}
