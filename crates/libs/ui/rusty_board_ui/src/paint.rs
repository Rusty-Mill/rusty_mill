//! Paints the Mill Board tab into a pixmap under the strip: one raised panel,
//! a title and project, the column strip, then the selected column's cards
//! scrolled by whole rows. App tabs are drawn in pixels (Nano, 2026-12-07);
//! colours are the chrome's, none is new. Status is words, never colour alone.

use super::tab::{Shown, Status};
use rusty_render::{Chrome, Pixmap, Rect, UiText, Weight};

/// The strip above the view and the view's inset from it and the sides.
pub const STRIP_H: f32 = 52.0;
pub const INSET: f32 = 8.0;
const MARGIN: f32 = 16.0;
const RADIUS: f32 = 9.0;
const TITLE_PX: f32 = 16.0;
const NAME_PX: f32 = 13.0;
const SMALL_PX: f32 = 12.0;
const ROW_H: f32 = 48.0;
const HEAD_H: f32 = 40.0;
const COLS_H: f32 = 32.0;
const PANEL_ROW_H: f32 = 22.0;
const BAR_W: f32 = 120.0;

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

pub fn paint(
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
        Status::Ready if what.detail.is_some() => {
            format!(
                "{}  ·  Left or Enter back, A approve, R refresh",
                what.project
            )
        }
        Status::Ready => format!(
            "{}  ·  Enter opens a card, P next project, R refresh",
            what.project
        ),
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
    let mut y = mid + HEAD_H * s / 2.0;
    if let Some(lines) = &what.detail {
        paint_detail(&mut out, lines, (x, y + 8.0 * s, inner, (c, s)), font);
        return out;
    }
    y = paint_needs(&mut out, what, (x, y, inner, (c, s)), font);
    y = paint_stones(&mut out, what, (x, y, inner, (c, s)), font);
    paint_columns(&mut out, what, (x, inner, (c, s)), font, y);
    paint_cards(&mut out, what, skip, (c, s), font, (w, h));
    out
}

/// The open card: its first line in medium weight, then one fitted line per
/// fact or comment.
fn paint_detail(
    out: &mut Pixmap,
    lines: &[String],
    (x, y, inner, (c, s)): (f32, f32, f32, (&Chrome, f32)),
    font: &mut UiText,
) {
    let (npx, spx) = (NAME_PX * s, SMALL_PX * s);
    for (i, text) in lines.iter().enumerate() {
        let (px, weight, tone) = if i == 0 {
            (npx, Weight::Medium, c.text)
        } else {
            (spx, Weight::Regular, c.muted)
        };
        let text = font.fit(text, weight, px, inner);
        let base = y + (i as f32 + 0.5) * PANEL_ROW_H * s + font.centre_drop(px);
        out.text(font, &text, weight, px, x, base, tone);
    }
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

/// A panel heading, in the accent so it is found first.
fn panel_head(
    out: &mut Pixmap,
    text: &str,
    (x, y, (c, s)): (f32, f32, (&Chrome, f32)),
    font: &mut UiText,
) {
    let px = SMALL_PX * s;
    let base = y + PANEL_ROW_H * s / 2.0 + font.centre_drop(px);
    out.text(font, text, Weight::Medium, px, x, base, c.accent);
}

/// Cards waiting on Nano, as the board's tags say: the heading with the
/// count, then up to [`PANEL_ROWS`] one-line rows.
fn paint_needs(
    out: &mut Pixmap,
    what: &Shown,
    (x, y, inner, (c, s)): (f32, f32, f32, (&Chrome, f32)),
    font: &mut UiText,
) -> f32 {
    if what.needs.is_empty() {
        return y;
    }
    let head = format!("Needs Nano ({})", what.needs_total);
    panel_head(out, &head, (x, y, (c, s)), font);
    let px = SMALL_PX * s;
    for (i, l) in what.needs.iter().enumerate() {
        let ry = y + (i as f32 + 1.0) * PANEL_ROW_H * s;
        let base = ry + PANEL_ROW_H * s / 2.0 + font.centre_drop(px);
        let text = font.fit(&l.title, Weight::Regular, px, inner - 12.0 * s);
        out.text(font, &text, Weight::Regular, px, x + 12.0 * s, base, c.text);
    }
    if what.needs_total > what.needs.len() {
        let more = format!("+{} more", what.needs_total - what.needs.len());
        let width = font.width(&more, Weight::Regular, px);
        let base = y + PANEL_ROW_H * s / 2.0 + font.centre_drop(px);
        out.text(
            font,
            &more,
            Weight::Regular,
            px,
            x + inner - width,
            base,
            c.muted,
        );
    }
    y + ((what.needs.len() as f32 + 1.0) * PANEL_ROW_H + 6.0) * s
}

/// Each open milestone as `done/total` words and a bar; blocked cards are
/// said in words too.
fn paint_stones(
    out: &mut Pixmap,
    what: &Shown,
    (x, y, inner, (c, s)): (f32, f32, f32, (&Chrome, f32)),
    font: &mut UiText,
) -> f32 {
    if what.stones.is_empty() {
        return y;
    }
    panel_head(out, "Progress", (x, y, (c, s)), font);
    let px = SMALL_PX * s;
    for (i, m) in what.stones.iter().enumerate() {
        let ry = y + (i as f32 + 1.0) * PANEL_ROW_H * s;
        let base = ry + PANEL_ROW_H * s / 2.0 + font.centre_drop(px);
        let mut tally = format!("{}/{} done", m.done, m.total);
        if m.blocked > 0 {
            tally = format!("{tally}, {} blocked", m.blocked);
        }
        let tw = font.width(&tally, Weight::Regular, px);
        let bar_x = x + inner - tw - (BAR_W + 12.0) * s;
        let room = (bar_x - x - 24.0 * s).max(1.0);
        let title = font.fit(&m.title, Weight::Regular, px, room);
        out.text(
            font,
            &title,
            Weight::Regular,
            px,
            x + 12.0 * s,
            base,
            c.text,
        );
        let track = Rect {
            x: bar_x,
            y: ry + PANEL_ROW_H * s / 2.0 - 3.0 * s,
            w: BAR_W * s,
            h: 6.0 * s,
        };
        out.fill(track, 3.0 * s, c.line);
        let frac = if m.total == 0 {
            0.0
        } else {
            (m.done as f32 / m.total as f32).clamp(0.0, 1.0)
        };
        if frac > 0.0 {
            let w = (track.w * frac).max(1.0);
            out.fill(Rect { w, ..track }, 3.0 * s, c.accent);
        }
        out.text(
            font,
            &tally,
            Weight::Regular,
            px,
            x + inner - tw,
            base,
            c.muted,
        );
    }
    y + ((what.stones.len() as f32 + 1.0) * PANEL_ROW_H + 6.0) * s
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
    let top = (MARGIN + HEAD_H + COLS_H + extra(what)) * s + 8.0 * s;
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
    for (i, line) in what
        .lines
        .iter()
        .skip(skip)
        .take(visible(h, s, extra(what)))
        .enumerate()
    {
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
                let p = paint(&what, skip, (&chrome, s), &mut font, (900.0, 1000.0));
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
empty column @1: (884, 940, 1855234707966334355)
empty column @1.5: (876, 910, 12042957209790934431)
empty column @2: (868, 880, 5208895817570563317)
busy @1: (884, 940, 2479499355552113111)
busy @1.5: (876, 910, 2578092780786090535)
busy @2: (868, 880, 14893251771692638796)
busy scrolled @1: (884, 940, 13978215842320711638)
busy scrolled @1.5: (876, 910, 10805207779398679293)
busy scrolled @2: (868, 880, 7777640564150992706)
detail @1: (884, 940, 2228887520955128039)
detail @1.5: (876, 910, 2624594824107350228)
detail @2: (868, 880, 13801596949170823794)
";
}
