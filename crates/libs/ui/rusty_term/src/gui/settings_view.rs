//! Painting the settings page (C61 T5b, gui-design D121-D125) into one
//! pixmap under the strip, with the boxes a click can hit. It draws what
//! [`Settings`] holds and decides nothing: keys, edits and persistence stay
//! in `settings.rs`. Sizes are logical px times the DPI scale; colours are
//! the chrome's (D34).

use super::chrome::Chrome;
use super::font::{GlyphSource, Style};
use super::paint::{Pixmap, Rect, mix};
use super::settings::{Field, FontStatus, Picker, Preview, Settings, Widget};
use super::strip::{glass_material, wash_region};
use super::text::{UiText, Weight};
use super::widgets::{self, CONTROL_H, Look};
use crate::core::Theme;
use rusty_render::Flags;

const SIDEBAR_W: f32 = 200.0;
const SIDEBAR_ITEM_H: f32 = 36.0;
const TOP: f32 = 16.0;
const CARD_X: f32 = 32.0;
const CARD_W_MAX: f32 = 640.0;
const TITLE_H: f32 = 40.0;
pub(crate) const ROW_H: f32 = 64.0;
const FOOT_H: f32 = 36.0;
const WIDGET_W: f32 = 184.0;
const SWATCH: f32 = 10.0;
const TITLE_PX: f32 = 17.0;
const LABEL_PX: f32 = 14.0;
const SMALL_PX: f32 = 12.0;
const RADIUS: f32 = 6.0;
const BAR_W: f32 = 3.0;
const DOT: f32 = 6.0;
const SCROLLBAR_W: f32 = 4.0;

/// What a point on the page lands on.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) enum Hit {
    Category(usize),
    Search,
    /// A card, by list index.
    Row(usize),
    /// A card's value control: `back` on a stepper's left arrow.
    Widget {
        row: usize,
        back: bool,
    },
    /// An entry of the open theme picker, by list index.
    PickerItem(usize),
    /// One segment of a card's segmented control.
    Segment {
        row: usize,
        index: usize,
    },
    /// A card's slider track: `frac` is where along it the point is (0..=1).
    Slider {
        row: usize,
        frac: f32,
    },
    /// A card's "Reset" link, by list index.
    Reset(usize),
}

/// A painted page: its pixels and the boxes a click can hit.
pub(crate) struct Painted {
    pub pixmap: Pixmap,
    categories: Vec<Rect>,
    search: Rect,
    rows: Vec<(Rect, usize)>,
    widgets: Vec<(Rect, usize, f32)>,
    resets: Vec<(Rect, usize)>,
    segments: Vec<(Rect, usize, usize)>,
    sliders: Vec<(Rect, usize)>,
    picker_items: Vec<(Rect, usize)>,
    /// How many cards fit under the title, for scrolling.
    pub visible: usize,
    /// Last useful `fonts_scroll` of the fallback page.
    pub fonts_max: usize,
}

impl Painted {
    /// What is under `(x, y)`, in the page's own px.
    /// The slider value `x` means on the track of card `row`, even past its
    /// ends (clamped). `None` when that card has no slider on the page.
    pub(crate) fn slider_frac(&self, row: usize, x: f32) -> Option<f32> {
        let &(track, _) = self.sliders.iter().find(|&&(_, r)| r == row)?;
        Some(widgets::slider_value(track, x))
    }

    pub(crate) fn hit(&self, x: f32, y: f32) -> Option<Hit> {
        if let Some(i) = self.categories.iter().position(|r| r.contains(x, y)) {
            return Some(Hit::Category(i));
        }
        if self.search.contains(x, y) {
            return Some(Hit::Search);
        }
        if let Some(&(_, row)) = self.resets.iter().find(|(r, _)| r.contains(x, y)) {
            return Some(Hit::Reset(row));
        }
        if let Some(&(_, i)) = self.picker_items.iter().find(|(r, _)| r.contains(x, y)) {
            return Some(Hit::PickerItem(i));
        }
        if let Some(&(track, row)) = self.sliders.iter().find(|(r, _)| r.contains(x, y)) {
            return Some(Hit::Slider {
                row,
                frac: widgets::slider_value(track, x),
            });
        }
        if let Some(&(_, row, index)) = self.segments.iter().find(|(r, ..)| r.contains(x, y)) {
            return Some(Hit::Segment { row, index });
        }
        if let Some(&(r, row, back_w)) = self.widgets.iter().find(|(r, ..)| r.contains(x, y)) {
            return Some(Hit::Widget {
                row,
                back: x < r.x + back_w,
            });
        }
        self.rows
            .iter()
            .find(|(r, _)| r.contains(x, y))
            .map(|&(_, i)| Hit::Row(i))
    }
}

/// How many cards fit in a page `height` px tall at scale `s`.
pub(crate) fn visible_rows(height: f32, s: f32) -> usize {
    let room = height - (TOP + TITLE_H + FOOT_H) * s;
    (room / (ROW_H * s)).floor().max(0.0) as usize
}

/// The key hints under the page and the save state at its right.
fn hints(st: &Settings) -> &'static [(&'static str, &'static str)] {
    if st.fonts_open {
        &[("Esc", "go back")]
    } else if st.picker.is_some() {
        &[
            ("Up/Down", "preview"),
            ("Enter", "keep"),
            ("Esc", "go back"),
        ]
    } else if st.editing.is_some() {
        &[("Enter", "apply"), ("Esc", "keep old value")]
    } else if st.is_setup() && st.on_last_step() {
        &[
            ("Enter", "finish"),
            ("t", "test alert"),
            ("Esc", "skip setup"),
            ("Left/Right", "change"),
        ]
    } else if st.is_setup() {
        &[
            ("Enter", "next step"),
            ("Esc", "skip setup"),
            ("Left/Right", "change"),
            ("Shift+Tab", "back"),
        ]
    } else if st.filter.is_some() {
        &[
            ("type", "to refine"),
            ("Up/Down", "result"),
            ("Esc", "back"),
        ]
    } else {
        &[
            ("Tab", "category"),
            ("Up/Down", "row"),
            ("Left/Right", "change"),
            ("/", "search"),
            ("Enter", "edit"),
            ("Esc", "close & save"),
        ]
    }
}

/// The cursor shape `name` drawn in the stepper's text colour, left of the
/// value, in the box's own height.
fn cursor_preview(out: &mut Pixmap, name: &str, b: Rect, arrow: f32, (c, s): (&Chrome, f32)) {
    let (w, h) = (9.0 * s, 14.0 * s);
    let (x, y) = (b.x + arrow + 4.0 * s, b.y + (b.h - h) / 2.0);
    let shape = match name {
        "underline" => Rect {
            x,
            y: y + h - 2.0 * s,
            w,
            h: 2.0 * s,
        },
        "bar" => Rect {
            x,
            y,
            w: 2.0 * s,
            h,
        },
        _ => Rect { x, y, w, h },
    };
    out.fill(shape, 0.0, c.text);
}

/// `text` centred in `[x, x + room)`, cut with `…` to fit. A character the
/// interface font lacks is drawn from `fallback` (the terminal's fonts), so
/// a theme named outside the embedded coverage stays readable.
fn value_text(
    out: &mut Pixmap,
    (font, fallback): (&mut UiText, &mut dyn GlyphSource),
    text: &str,
    (px, x, room, base): (f32, f32, f32, f32),
    color: u32,
) {
    let cell = fallback.cell_size().0 as f32;
    // A fallback glyph takes its own width (at least one cell), so wide
    // characters neither overlap their neighbours nor outrun the fit.
    let advance = |font: &UiText, fallback: &mut dyn GlyphSource, c: char| {
        if font.covers(c) {
            return font.width(c.encode_utf8(&mut [0; 4]), Weight::Regular, px);
        }
        let g = fallback.glyph(c, Style::new(false, false));
        cell.max((g.left + g.width as i32) as f32 + 1.0)
    };
    let ellipsis = advance(font, fallback, '\u{2026}');
    let mut shown: Vec<char> = text.chars().collect();
    let mut widths: Vec<f32> = shown.iter().map(|&c| advance(font, fallback, c)).collect();
    if widths.iter().sum::<f32>() > room {
        let mut used = ellipsis;
        let keep = widths
            .iter()
            .take_while(|&&w| {
                used += w;
                used <= room
            })
            .count();
        shown.truncate(keep);
        widths.truncate(keep);
        shown.push('\u{2026}');
        widths.push(ellipsis);
    }
    let width: f32 = widths.iter().sum();
    let mut pen = x + ((room - width) / 2.0).max(0.0);
    let mut run = String::new();
    let mut run_x = pen;
    for (c, w) in shown.into_iter().zip(widths) {
        if font.covers(c) {
            if run.is_empty() {
                run_x = pen;
            }
            run.push(c);
            pen += w;
            continue;
        }
        if !run.is_empty() {
            out.text(font, &run, Weight::Regular, px, run_x, base, color);
            run.clear();
        }
        let g = fallback.glyph(c, Style::new(false, false));
        let at = (pen as i32 + g.left, base as i32 + g.top);
        blit(
            out,
            &g.coverage,
            (g.width, g.height),
            at,
            (x, x + room),
            color,
        );
        pen += w;
    }
    if !run.is_empty() {
        out.text(font, &run, Weight::Regular, px, run_x, base, color);
    }
}

/// Blend an 8-bit coverage bitmap at `(x, y)`, clipped to `[min_x, max_x)`.
fn blit(
    out: &mut Pixmap,
    coverage: &[u8],
    (w, h): (usize, usize),
    (x, y): (i32, i32),
    (min_x, max_x): (f32, f32),
    color: u32,
) {
    let (ow, oh) = (out.width, out.height);
    let pixels = out.pixels_mut();
    for gy in 0..h {
        for gx in 0..w {
            let (tx, ty) = (x + gx as i32, y + gy as i32);
            if tx < 0
                || ty < 0
                || tx as usize >= ow
                || ty as usize >= oh
                || (tx as f32) < min_x
                || tx as f32 >= max_x
            {
                continue;
            }
            let i = ty as usize * ow + tx as usize;
            pixels[i] = mix(pixels[i], color, f32::from(coverage[gy * w + gx]) / 255.0);
        }
    }
}

/// `text` broken into lines no wider than `width` at `px`, at spaces where
/// it can and anywhere when one word is wider than a line.
fn wrap(font: &UiText, text: &str, px: f32, width: f32) -> Vec<String> {
    let w = |s: &str| font.width(s, Weight::Regular, px);
    let mut lines = vec![String::new()];
    for word in text.split_whitespace() {
        let cur = lines.last_mut().expect("never empty");
        let joined = if cur.is_empty() {
            word.to_string()
        } else {
            format!("{cur} {word}")
        };
        if w(&joined) <= width {
            *cur = joined;
            continue;
        }
        let mut rest = word.to_string();
        if !cur.is_empty() {
            lines.push(String::new());
        }
        while w(&rest) > width && rest.chars().count() > 1 {
            let mut cut = String::new();
            for ch in rest.chars() {
                if w(&format!("{cut}{ch}")) > width && !cut.is_empty() {
                    break;
                }
                cut.push(ch);
            }
            rest = rest[cut.len()..].to_string();
            *lines.last_mut().expect("never empty") = cut;
            lines.push(String::new());
        }
        *lines.last_mut().expect("never empty") = rest;
    }
    lines
}

/// A sample terminal in `theme`'s own colours with its 16 swatches (D122),
/// drawn inside `r`. Text uses the interface font, since the sample shows
/// colours, not the terminal's glyphs.
fn sample(out: &mut Pixmap, r: Rect, theme: &Theme, (c, s): (&Chrome, f32), font: &mut UiText) {
    out.fill(r, RADIUS * s, theme.bg);
    out.border(r, RADIUS * s, s, c.line);
    let px = LABEL_PX * s;
    let (x, mut y) = (r.x + 14.0 * s, r.y + 22.0 * s);
    let p = &theme.palette16;
    // The swatches sit at the bottom: two rows of eight, or one row of
    // sixteen when the pane is short. Text lines go only where they fit above.
    let short = r.h < 150.0 * s;
    let sw = (SWATCH * 1.6 * s).min((r.w - 28.0 * s - 15.0 * 3.0 * s) / 16.0);
    let rows = if short { 1.0 } else { 2.0 };
    let top = r.y + r.h - rows * sw - (rows - 1.0) * 3.0 * s - 10.0 * s;
    let line = |out: &mut Pixmap, font: &mut UiText, y: f32, parts: &[(&str, u32)]| {
        let mut pen = x;
        for (text, color) in parts {
            pen += out.text(font, text, Weight::Regular, px, pen, y, *color);
            if text.ends_with(' ') {
                pen += 0.3 * px; // the measured width leaves out the space
            }
        }
    };
    let lines: [&[(&str, u32)]; 4] = [
        &[("$ ", p[2]), ("ls --color", theme.fg)],
        &[("src  ", p[4]), ("docs  ", p[6]), ("README", theme.fg)],
        &[("warning: ", p[3]), ("unused import", theme.fg)],
        &[("error: ", p[1]), ("not found", theme.fg)],
    ];
    let step = 20.0 * s;
    for parts in lines {
        if y + 4.0 * s > top - 6.0 * s {
            break; // the next line would run into the swatches
        }
        line(out, font, y, parts);
        y += step;
    }
    if y - 12.0 * s + 16.0 * s < top - 4.0 * s {
        out.fill(
            Rect {
                x,
                y: y - 12.0 * s,
                w: 9.0 * s,
                h: 16.0 * s,
            },
            0.0,
            theme.cursor,
        );
    }
    for (k, color) in p.iter().enumerate() {
        let (col, row) = if short { (k, 0) } else { (k % 8, k / 8) };
        let sq = Rect {
            x: x + col as f32 * (sw + 3.0 * s),
            y: top + row as f32 * (sw + 3.0 * s),
            w: sw,
            h: sw,
        };
        out.fill(sq, 2.0 * s, *color);
    }
}

/// The theme picker (D122): the list at the left, the preview of the entry
/// under the cursor at the right, and the notice for a theme file that does
/// not load under the list, in `area`.
fn paint_picker(
    out: &mut Pixmap,
    st: &Settings,
    p: &Picker,
    (c, s): (&Chrome, f32),
    (font, painted): (&mut UiText, &mut Painted),
    area: Rect,
) {
    const ITEM_H: f32 = 32.0;
    let list_w = (area.w * 0.42).min(260.0 * s);
    let room = area.h;
    let shown = ((room / (ITEM_H * s)).floor() as usize).max(1);
    let entries = st.picker_entries();
    let first = (p.cursor + 1).saturating_sub(shown);
    for (i, (name, tag)) in entries.iter().enumerate().skip(first).take(shown) {
        let r = Rect {
            x: area.x,
            y: area.y + (i - first) as f32 * ITEM_H * s,
            w: list_w,
            h: (ITEM_H - 2.0) * s,
        };
        widgets::list_row(
            out,
            r,
            name,
            tag,
            (i == p.orig, i == p.cursor, false),
            (c, s),
            font,
        );
        painted.picker_items.push((r, i));
    }
    let pane = Rect {
        x: area.x + list_w + 16.0 * s,
        y: area.y,
        w: (area.w - list_w - 16.0 * s).max(0.0),
        // `auto` shows two samples, so it gets room for both.
        h: (if p.cursor + 1 == entries.len() {
            340.0
        } else {
            220.0
        } * s)
            .min(room),
    };
    match st.picker_preview(p.cursor) {
        Some(Preview::Theme(t)) => sample(out, pane, &t, (c, s), font),
        Some(Preview::Auto(dark, light)) => {
            let half = Rect {
                h: (pane.h - 8.0 * s) / 2.0,
                ..pane
            };
            for (k, t) in [dark, light].iter().enumerate() {
                let r = Rect {
                    y: half.y + k as f32 * (half.h + 8.0 * s),
                    ..half
                };
                match t {
                    Some(t) => sample(out, r, t, (c, s), font),
                    None => widgets::notice(out, r, "This theme does not load", (c, s), font),
                }
            }
        }
        Some(Preview::Failed(name, why)) => {
            // Not applied: the active theme stays as it was.
            let head = Rect {
                h: CONTROL_H * s,
                ..pane
            };
            widgets::notice(
                out,
                head,
                &format!("{name}.toml is not applied"),
                (c, s),
                font,
            );
            let px = SMALL_PX * s;
            let lines = wrap(font, &why, px, pane.w - 8.0 * s);
            for (k, line) in lines.iter().take(8).enumerate() {
                let y = head.y + head.h + 20.0 * s + k as f32 * 18.0 * s;
                out.text(font, line, Weight::Regular, px, pane.x + 4.0 * s, y, c.text);
            }
        }
        None => widgets::notice(out, pane, "This theme does not load", (c, s), font),
    }
}

/// `text` in the terminal's own glyphs on baseline `base`, from `x`, cut at
/// `room` px. Colour glyphs (emoji) are skipped: this is a sample of the
/// outline font and its weight, spacing and size.
fn terminal_line(
    out: &mut Pixmap,
    fallback: &mut dyn GlyphSource,
    text: &str,
    (x, base, room): (f32, f32, f32),
    color: u32,
) {
    let cell = fallback.cell_size().0 as f32;
    let mut pen = x;
    for ch in text.chars() {
        if pen + cell > x + room {
            break;
        }
        let g = fallback.glyph(ch, Style::new(false, false));
        if g.color.is_none() {
            let at = (pen as i32 + g.left, base as i32 + g.top);
            blit(
                out,
                &g.coverage,
                (g.width, g.height),
                at,
                (x, x + room),
                color,
            );
        }
        pen += cell;
    }
}

/// Height of the fallback page's sample box: it yields to the list so one
/// row of the list (below a 16 px gap) always fits in `page_h`.
fn sample_h(page_h: f32, cell_h: f32, s: f32) -> f32 {
    let room = (page_h - (16.0 + 32.0) * s).max(0.0);
    (cell_h * 2.0 + 24.0 * s).min(room)
}

/// The fallback-font list (D125): a live sample line in the terminal font as
/// it is set now, each configured font with what the loader made of it
/// (scrolling when they outrun the page), and what a skipped font means.
/// Read-only: the config file names the fonts.
fn paint_fonts(
    out: &mut Pixmap,
    st: &Settings,
    (c, s): (&Chrome, f32),
    (font, terminal): (&mut UiText, &mut dyn GlyphSource),
    area: Rect,
) -> usize {
    const ITEM_H: f32 = 32.0;
    let cell_h = terminal.cell_size().1 as f32;
    let box_h = sample_h(area.h, cell_h, s);
    let sample = Rect { h: box_h, ..area };
    out.fill(sample, RADIUS * s, c.sunk);
    out.border(sample, RADIUS * s, s, c.line);
    let base = terminal.baseline() as f32;
    let (x, room) = (sample.x + 14.0 * s, sample.w - 28.0 * s);
    let lines = [
        "The quick brown fox 0O1lI {}[] -> => !=",
        "R\u{e9}sum\u{e9} \u{3b1}\u{3b2}\u{3b3} \u{2713} \u{2192} \u{2588}",
    ];
    for (k, line) in lines.iter().enumerate() {
        let y = sample.y + 12.0 * s + k as f32 * cell_h + base;
        if y + 6.0 * s > sample.y + box_h {
            break;
        }
        terminal_line(out, terminal, line, (x, y, room), c.text);
    }
    let fonts = st.fallback_fonts();
    let px = SMALL_PX * s;
    let note = if fonts.is_empty() {
        "No fallback fonts set. Add paths to font_fallback under [window] in the config file; the built-in system fallbacks still apply.".to_string()
    } else {
        let bad: Vec<String> = fonts
            .iter()
            .filter_map(|f| match &f.status {
                FontStatus::Unusable(why) => Some(format!("{}: {why}", f.path)),
                _ => None,
            })
            .collect();
        let skipped = fonts
            .iter()
            .filter(|f| f.status != FontStatus::Found)
            .count();
        let mut words = if skipped == 0 {
            "Characters the main font lacks are tried in this order, then the built-in system fallbacks.".to_string()
        } else {
            format!(
                "{skipped} of {} skipped: their characters fall to the next font in the list, then the built-in system fallbacks.",
                fonts.len()
            )
        };
        for b in bad {
            words.push(' ');
            words.push_str(&b);
        }
        words
    };
    // One scrolling column: the fonts, then the note, a line per row, so
    // every diagnostic stays reachable however many there are.
    let mut rows: Vec<Option<usize>> = (0..fonts.len()).map(Some).collect();
    let note_lines = wrap(font, &note, px, area.w);
    rows.extend(note_lines.iter().map(|_| None));
    let top = area.y + box_h + 16.0 * s;
    let region = (area.y + area.h - top).max(0.0);
    let shown = ((region / (ITEM_H * s)).floor() as usize).max(1);
    let max = rows.len().saturating_sub(shown);
    let first = st.fonts_scroll.min(max);
    let list_w = area.w.min(520.0 * s);
    let note_color = if fonts.iter().all(|f| f.status == FontStatus::Found) {
        c.muted
    } else {
        c.text
    };
    for (k, row) in rows.iter().enumerate().skip(first).take(shown) {
        let y = top + (k - first) as f32 * ITEM_H * s;
        let Some(i) = *row else {
            let line = &note_lines[k - fonts.len()];
            out.text(
                font,
                line,
                Weight::Regular,
                px,
                area.x,
                y + 18.0 * s,
                note_color,
            );
            continue;
        };
        let f = &fonts[i];
        let r = Rect {
            x: area.x,
            y,
            w: list_w,
            h: (ITEM_H - 2.0) * s,
        };
        let tag = match f.status {
            FontStatus::Found => "Found",
            FontStatus::Missing => "Not found",
            FontStatus::Unusable(_) => "Not usable",
            FontStatus::Unchecked => "",
        };
        widgets::list_row(out, r, &f.path, tag, (false, false, false), (c, s), font);
    }
    if max > 0 {
        let more = format!("{}-{} of {}", first + 1, first + shown, rows.len());
        let w = font.width(&more, Weight::Regular, px);
        out.text(
            font,
            &more,
            Weight::Regular,
            px,
            area.x + area.w - w,
            top - 4.0 * s,
            c.muted,
        );
    }
    max
}

/// Paints `st` into a `w` × `h` px page. With `glass` flags the title row,
/// the category rail and the footer are glass (card #1949); cards, rows and
/// widgets stay opaque. Ink on glass is `text` or `accent`, never `muted`.
pub(crate) fn paint(
    st: &Settings,
    (c, s): (&Chrome, f32),
    glass: Option<Flags>,
    (font, fallback, terminal): (&mut UiText, &mut dyn GlyphSource, &mut dyn GlyphSource),
    (w, h): (usize, usize),
) -> Painted {
    let mut out = Pixmap::new(w, h, c.base);
    let (wf, hf) = (w as f32, h as f32);
    let setup = st.is_setup();
    let filtering = st.filter.is_some();
    let mut painted = Painted {
        pixmap: Pixmap::new(1, 1, c.base),
        categories: Vec::new(),
        search: Rect {
            x: 0.0,
            y: 0.0,
            w: 0.0,
            h: 0.0,
        },
        rows: Vec::new(),
        widgets: Vec::new(),
        resets: Vec::new(),
        segments: Vec::new(),
        sliders: Vec::new(),
        picker_items: Vec::new(),
        visible: visible_rows(hf, s),
        fonts_max: 0,
    };
    let foot_y = hf - FOOT_H * s;
    let material = glass_material(c, glass);
    let dim = if material.is_some() { c.text } else { c.muted };

    // A narrow window shrinks the sidebar and the card margins so no
    // control reaches over the sidebar.
    let side = (SIDEBAR_W * s).min(wf * 0.3);
    let margin = if wf < 600.0 * s { 16.0 * s } else { CARD_X * s };
    if let Some(m) = &material {
        let band = |y: f32, h: f32, x: f32, w: f32| Rect { x, y, w, h };
        let title_h = (TOP + TITLE_H) * s;
        wash_region(&mut out, c, m, band(0.0, title_h, 0.0, wf));
        wash_region(&mut out, c, m, band(title_h, foot_y - title_h, 0.0, side));
        wash_region(&mut out, c, m, band(foot_y, hf - foot_y, 0.0, wf));
        out.fill(band(title_h - s, s, 0.0, wf), 0.0, m.rim);
        out.fill(band(foot_y, s, 0.0, wf), 0.0, m.rim);
    }
    // Sidebar: the active category on a raised band with the accent bar.
    out.fill(
        Rect {
            x: side,
            y: 0.0,
            w: s,
            h: foot_y,
        },
        0.0,
        c.line,
    );
    for (i, (label, _)) in st.sections().iter().enumerate() {
        let r = Rect {
            x: 8.0 * s,
            y: (TOP + i as f32 * SIDEBAR_ITEM_H) * s,
            w: side - 16.0 * s,
            h: SIDEBAR_ITEM_H * s,
        };
        let active = i == st.cat && !filtering;
        if active {
            out.fill(r, RADIUS * s, c.raised);
            out.fill(
                Rect {
                    x: r.x,
                    y: r.y + 8.0 * s,
                    w: BAR_W * s,
                    h: r.h - 16.0 * s,
                },
                BAR_W * s / 2.0,
                c.accent,
            );
        }
        let label = if setup {
            format!("{}  {label}", i + 1)
        } else {
            (*label).to_string()
        };
        let color = if active { c.text } else { dim };
        let weight = if active {
            Weight::Medium
        } else {
            Weight::Regular
        };
        let base = r.y + r.h / 2.0 + font.centre_drop(LABEL_PX * s);
        let lw = out.text(
            font,
            &label,
            weight,
            LABEL_PX * s,
            r.x + 16.0 * s,
            base,
            color,
        );
        if st.section_modified(i) {
            let d = DOT * s;
            out.fill(
                Rect {
                    x: r.x + 16.0 * s + lw + 8.0 * s,
                    y: r.y + (r.h - d) / 2.0,
                    w: d,
                    h: d,
                },
                d / 2.0,
                c.accent,
            );
        }
        painted.categories.push(r);
    }

    // Title row and the search affordance.
    let cx = side + margin;
    let cw = (wf - cx - margin).min(CARD_W_MAX * s).max(0.0);
    let widget_w = (WIDGET_W * s).min(cw * 0.5);
    let title = if st.fonts_open {
        "Font fallback".to_string()
    } else if st.picker.is_some() {
        "Color theme".to_string()
    } else if filtering {
        match st.len() {
            0 => "No settings match".to_string(),
            1 => "1 result".to_string(),
            n => format!("{n} results"),
        }
    } else if setup {
        format!(
            "Set up rusty_term: step {} of {}",
            st.cat + 1,
            st.sections().len()
        )
    } else {
        st.sections()[st.cat].0.to_string()
    };
    let title_base = (TOP + TITLE_H / 2.0) * s + font.centre_drop(TITLE_PX * s);
    out.text(
        font,
        &title,
        Weight::Medium,
        TITLE_PX * s,
        cx,
        title_base,
        c.text,
    );
    if !setup {
        let sw = (160.0 * s).min(cw * 0.6);
        let r = Rect {
            x: cx + cw - sw,
            y: (TOP + 6.0) * s,
            w: sw,
            h: CONTROL_H * s,
        };
        out.fill(r, RADIUS * s, c.sunk);
        out.border(r, RADIUS * s, s, if filtering { c.accent } else { c.line });
        let (text, color) = match &st.filter {
            Some(q) => (format!("/{q}_"), c.text),
            None => ("/ search".to_string(), c.muted),
        };
        let fit = font.fit(&text, Weight::Regular, SMALL_PX * s, r.w - 20.0 * s);
        let base = r.y + r.h / 2.0 + font.centre_drop(SMALL_PX * s);
        out.text(
            font,
            &fit,
            Weight::Regular,
            SMALL_PX * s,
            r.x + 10.0 * s,
            base,
            color,
        );
        painted.search = r;
    }
    out.fill(
        Rect {
            x: cx,
            y: (TOP + TITLE_H) * s - s,
            w: cw,
            h: s,
        },
        0.0,
        c.line,
    );

    // Cards, or the theme picker in their place.
    if let Some(p) = &st.picker {
        paint_picker(
            &mut out,
            st,
            p,
            (c, s),
            (font, &mut painted),
            Rect {
                x: cx,
                y: (TOP + TITLE_H) * s + 8.0 * s,
                w: cw,
                h: foot_y - (TOP + TITLE_H) * s - 16.0 * s,
            },
        );
    }
    if st.fonts_open {
        painted.fonts_max = paint_fonts(
            &mut out,
            st,
            (c, s),
            (font, terminal),
            Rect {
                x: cx,
                y: (TOP + TITLE_H) * s + 8.0 * s,
                w: cw,
                h: foot_y - (TOP + TITLE_H) * s - 16.0 * s,
            },
        );
    }
    let list = if st.picker.is_some() || st.fonts_open {
        Vec::new()
    } else {
        st.rows()
    };
    let scroll = st.scroll.min(list.len().saturating_sub(1));
    let top = (TOP + TITLE_H) * s + 4.0 * s;
    for (vi, row) in list.iter().enumerate().skip(scroll).take(painted.visible) {
        let y = top + (vi - scroll) as f32 * ROW_H * s;
        let r = Rect {
            x: cx - 8.0 * s,
            y,
            w: cw + 16.0 * s,
            h: (ROW_H - 4.0) * s,
        };
        let selected = vi == st.sel;
        let hovered = st.hover == Some(vi) && !row.disabled;
        if selected || hovered {
            out.fill(r, RADIUS * s, c.raised);
        }
        if selected {
            out.fill(
                Rect {
                    x: r.x,
                    y: r.y + 10.0 * s,
                    w: BAR_W * s,
                    h: r.h - 20.0 * s,
                },
                BAR_W * s / 2.0,
                c.accent,
            );
        }
        let label_color = if row.disabled { c.muted } else { c.text };
        let base = y + 22.0 * s;
        let lw = out.text(
            font,
            row.label,
            Weight::Medium,
            LABEL_PX * s,
            cx,
            base,
            label_color,
        );
        let mut after = cx + lw;
        if row.modified {
            let d = DOT * s;
            out.fill(
                Rect {
                    x: after + 8.0 * s,
                    y: base - 10.0 * s,
                    w: d,
                    h: d,
                },
                d / 2.0,
                c.accent,
            );
            after += 8.0 * s + d;
        }
        if let Some(cat) = row.category {
            let tagw = font.width(&format!("\u{B7} {cat}"), Weight::Regular, SMALL_PX * s);
            out.text(
                font,
                &format!("\u{B7} {cat}"),
                Weight::Regular,
                SMALL_PX * s,
                after + 10.0 * s,
                base,
                c.muted,
            );
            after += 10.0 * s + tagw;
        }
        let room = cw - widget_w - 16.0 * s;
        let desc = font.fit(row.description, Weight::Regular, SMALL_PX * s, room);
        out.text(
            font,
            &desc,
            Weight::Regular,
            SMALL_PX * s,
            cx,
            y + 42.0 * s,
            c.muted,
        );

        // The value control, right-aligned.
        let wr = Rect {
            x: cx + cw - widget_w,
            y: y + 6.0 * s,
            w: widget_w,
            h: CONTROL_H * s,
        };
        let look = Look {
            hover: hovered || selected,
            focus: false,
            disabled: row.disabled,
        };
        let editing = selected && st.editing.is_some();
        match (&row.widget, row.slider) {
            (Widget::Number(v) | Widget::Choice(v), Some(frac)) => {
                // Value text at the right, the slider in the rest.
                let text_w = 52.0 * s;
                let rail = Rect {
                    w: wr.w - text_w,
                    ..wr
                };
                let shown = match (&st.editing, editing) {
                    (Some(buf), true) => format!("{buf}_"),
                    _ => v.clone(),
                };
                let track = widgets::slider(&mut out, rail, frac, look, (c, s));
                let tw = font.width(&shown, Weight::Regular, LABEL_PX * s);
                let color = if look.disabled { c.muted } else { c.text };
                let base = wr.y + wr.h / 2.0 + font.centre_drop(LABEL_PX * s);
                out.text(
                    font,
                    &shown,
                    Weight::Regular,
                    LABEL_PX * s,
                    wr.x + wr.w - tw,
                    base,
                    color,
                );
                // The whole rail is clickable, not just the thin track.
                let hit = Rect {
                    y: rail.y,
                    h: rail.h,
                    ..track
                };
                painted.sliders.push((hit, vi));
            }
            (Widget::Toggle(on), _) => {
                let t = widgets::switch(&mut out, wr, *on, look, (c, s));
                painted.widgets.push((t, vi, 0.0));
            }
            (Widget::Segmented(labels, chosen), _) => {
                let boxes = widgets::segmented(&mut out, wr, labels, *chosen, look, (c, s), font);
                painted
                    .segments
                    .extend(boxes.into_iter().enumerate().map(|(i, b)| (b, vi, i)));
            }
            (Widget::Choice(v) | Widget::Number(v), None) => {
                // The cursor row's value leads with a block glyph the
                // interface font lacks: drawn as a shape instead.
                let name = if row.field == Field::Cursor {
                    v.split_once(' ').map_or(v.as_str(), |(_, n)| n)
                } else {
                    v.as_str()
                };
                let shown = match (&st.editing, editing) {
                    (Some(buf), true) => format!("{buf}_"),
                    _ => name.to_string(),
                };
                let (b, back) = widgets::stepper(&mut out, wr, look, (c, s));
                if row.field == Field::Cursor {
                    cursor_preview(&mut out, name, b, back, (c, s));
                }
                let room = b.w - 2.0 * back;
                let base = b.y + b.h / 2.0 + font.centre_drop(LABEL_PX * s);
                let color = if look.disabled { c.muted } else { c.text };
                value_text(
                    &mut out,
                    (&mut *font, &mut *fallback),
                    &shown,
                    (LABEL_PX * s, b.x + back, room, base),
                    color,
                );
                painted.widgets.push((b, vi, back));
            }
        }
        // Reset sits left of the value. A narrow window with no room left of
        // the label drops the link (Delete still resets) rather than cover
        // the label, which a click would then reset instead of select.
        let reset_w = font.width("Reset", Weight::Regular, SMALL_PX * s) + 16.0 * s;
        let reset_x = wr.x - reset_w - 4.0 * s;
        if row.resettable && !editing && reset_x >= after + 8.0 * s {
            let tag = "Reset";
            let hit = Rect {
                x: reset_x,
                y: wr.y,
                w: reset_w,
                h: wr.h,
            };
            out.text(
                font,
                tag,
                Weight::Regular,
                SMALL_PX * s,
                hit.x + 8.0 * s,
                base + 8.0 * s - s,
                c.accent,
            );
            painted.resets.push((hit, vi));
        }
        if row.next_launch && !editing {
            let tag = "next launch";
            let tw = font.width(tag, Weight::Regular, SMALL_PX * s);
            out.text(
                font,
                tag,
                Weight::Regular,
                SMALL_PX * s,
                wr.x - tw - 12.0 * s,
                base + 8.0 * s - s,
                c.muted,
            );
        }
        // The theme row previews its palette under the control.
        if row.field == Field::Theme
            && let Some(t) = st.theme_value()
        {
            let sw = SWATCH * s;
            let x0 = wr.x + wr.w - 16.0 * (sw + 2.0 * s);
            for (k, color) in t.palette16.iter().enumerate() {
                let sq = Rect {
                    x: x0 + k as f32 * (sw + 2.0 * s),
                    y: wr.y + wr.h + 6.0 * s,
                    w: sw,
                    h: sw,
                };
                out.fill(sq, 2.0 * s, *color);
            }
        }
        painted.rows.push((r, vi));
    }

    // Scrollbar when the list continues past the window.
    let (n, vis) = (list.len(), painted.visible);
    if n > vis && vis > 0 {
        let track = Rect {
            x: cx + cw + 20.0 * s,
            y: top,
            w: SCROLLBAR_W * s,
            h: vis as f32 * ROW_H * s - 4.0 * s,
        };
        out.fill(track, SCROLLBAR_W * s / 2.0, c.line);
        let thumb_h = (track.h * vis as f32 / n as f32).max(16.0 * s);
        let denom = (n - vis).max(1) as f32;
        let thumb_y = track.y + (track.h - thumb_h) * scroll as f32 / denom;
        out.fill(
            Rect {
                y: thumb_y,
                h: thumb_h,
                ..track
            },
            SCROLLBAR_W * s / 2.0,
            c.muted,
        );
    }

    // Footer: key hints at the left, the save state at the right.
    out.fill(
        Rect {
            x: 0.0,
            y: foot_y,
            w: wf,
            h: s,
        },
        0.0,
        c.line,
    );
    let fbase = foot_y + FOOT_H * s / 2.0 + font.centre_drop(SMALL_PX * s);
    let status = if setup {
        "saves when you finish"
    } else if st.dirty() {
        "modified - saves on close"
    } else {
        "saved"
    };
    let sw = font.width(status, Weight::Regular, SMALL_PX * s);
    let limit = wf - sw - 48.0 * s;
    let mut x = 16.0 * s;
    for (key, verb) in hints(st) {
        let kw = font.width(key, Weight::Medium, SMALL_PX * s);
        let vw = font.width(verb, Weight::Regular, SMALL_PX * s);
        if x + kw + vw + 20.0 * s > limit {
            break; // drop trailing hints rather than clip mid-word
        }
        out.text(font, key, Weight::Medium, SMALL_PX * s, x, fbase, c.text);
        out.text(
            font,
            verb,
            Weight::Regular,
            SMALL_PX * s,
            x + kw + 6.0 * s,
            fbase,
            dim,
        );
        x += kw + vw + 24.0 * s;
    }
    let scolor = if st.dirty() && !setup { c.text } else { dim };
    out.text(
        font,
        status,
        Weight::Regular,
        SMALL_PX * s,
        wf - sw - 16.0 * s,
        fbase,
        scolor,
    );

    painted.pixmap = out;
    painted
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Config;
    use crate::core::Theme;
    use crate::gui::font::Glyph;
    use std::rc::Rc;

    /// A fallback whose every glyph is a solid block, `.0` px wide, 10 high,
    /// in 8 × 16 cells.
    struct Solid(usize);

    impl GlyphSource for Solid {
        fn cell_size(&self) -> (usize, usize) {
            (8, 16)
        }
        fn baseline(&self) -> i32 {
            12
        }
        fn glyph(&mut self, _: char, _: Style) -> Rc<Glyph> {
            Rc::new(Glyph {
                width: self.0,
                height: 10,
                left: 1,
                top: -10,
                coverage: vec![255; self.0 * 10],
                color: None,
            })
        }
    }

    fn settings() -> Settings {
        Settings::new(&Config::default(), &Theme::default(), 18.0, &[], true)
    }

    /// The page at `logical` px wide and 600 high, scaled by `s`.
    fn page_at(logical: usize, s: f32) -> Painted {
        let c = Chrome::from_theme(&Theme::default());
        let mut font = UiText::embedded().expect("embedded font");
        let size = ((logical as f32 * s) as usize, (600.0 * s) as usize);
        paint(
            &settings(),
            (&c, s),
            None,
            (&mut font, &mut Solid(6), &mut Solid(6)),
            size,
        )
    }

    fn page() -> (Painted, f32) {
        (page_at(900, 1.0), 1.0)
    }

    #[test]
    fn modified_font_row_shows_a_reset_box_that_hits() {
        let c = Chrome::from_theme(&Theme::default());
        let mut font = UiText::embedded().expect("embedded font");
        let mut st = settings();
        let size = (900, 600);
        let clean = paint(
            &st,
            (&c, 1.0),
            None,
            (&mut font, &mut Solid(6), &mut Solid(6)),
            size,
        );
        assert!(clean.resets.is_empty(), "defaults offer no reset");
        st.set_category(0);
        st.select(4); // Font weight
        st.change(true);
        let p = paint(
            &st,
            (&c, 1.0),
            None,
            (&mut font, &mut Solid(6), &mut Solid(6)),
            size,
        );
        let &(r, row) = p.resets.first().expect("a reset box");
        assert_eq!(row, 4);
        assert_eq!(p.hit(r.x + r.w / 2.0, r.y + r.h / 2.0), Some(Hit::Reset(4)));
    }

    #[test]
    fn narrow_window_drops_reset_instead_of_covering_the_label() {
        let c = Chrome::from_theme(&Theme::default());
        let mut font = UiText::embedded().expect("embedded font");
        let mut st = settings();
        st.select(6); // Letter spacing
        st.change(true);
        let p = paint(
            &st,
            (&c, 1.0),
            None,
            (&mut font, &mut Solid(6), &mut Solid(6)),
            (360, 600),
        );
        assert!(p.resets.is_empty(), "no room left of the label");
        let wide = paint(
            &st,
            (&c, 1.0),
            None,
            (&mut font, &mut Solid(6), &mut Solid(6)),
            (900, 600),
        );
        assert_eq!(wide.resets.len(), 1);
    }

    #[test]
    fn contrast_row_paints_segments_that_hit() {
        let c = Chrome::from_theme(&Theme::default());
        let mut font = UiText::embedded().expect("embedded font");
        let st = settings();
        let list = st.rows();
        let vi = list
            .iter()
            .position(|r| r.field == Field::MinContrast)
            .expect("contrast row");
        let mut st = st;
        st.select(vi);
        st.scroll = vi;
        let p = paint(
            &st,
            (&c, 1.0),
            None,
            (&mut font, &mut Solid(6), &mut Solid(6)),
            (900, 900),
        );
        assert_eq!(p.segments.len(), 4);
        let &(r, row, i) = &p.segments[2];
        assert_eq!((row, i), (vi, 2));
        assert_eq!(
            p.hit(r.x + r.w / 2.0, r.y + r.h / 2.0),
            Some(Hit::Segment { row: vi, index: 2 })
        );
    }

    #[test]
    fn opacity_row_paints_a_slider_that_hits_with_its_fraction() {
        let c = Chrome::from_theme(&Theme::default());
        let mut font = UiText::embedded().expect("embedded font");
        let mut st = settings();
        st.cat = 2;
        let vi = st
            .rows()
            .iter()
            .position(|r| r.field == Field::Opacity)
            .expect("window page has opacity");
        let p = paint(
            &st,
            (&c, 1.0),
            None,
            (&mut font, &mut Solid(6), &mut Solid(6)),
            (900, 900),
        );
        let &(r, row) = p.sliders.first().expect("a slider");
        assert_eq!(row, vi);
        match p.hit(r.x + r.w - 0.5, r.y + r.h / 2.0) {
            Some(Hit::Slider { frac, .. }) => assert!(frac > 0.95),
            other => panic!("expected the slider, got {other:?}"),
        }
    }

    #[test]
    fn a_dragged_slider_follows_the_pointer_past_its_ends() {
        let c = Chrome::from_theme(&Theme::default());
        let mut font = UiText::embedded().expect("embedded font");
        let mut st = settings();
        st.cat = 2;
        let p = paint(
            &st,
            (&c, 1.0),
            None,
            (&mut font, &mut Solid(6), &mut Solid(6)),
            (900, 900),
        );
        let &(r, row) = p.sliders.first().expect("a slider");
        let mid = p.slider_frac(row, r.x + r.w / 2.0).expect("on the page");
        assert!((mid - 0.5).abs() < 0.01);
        assert_eq!(p.slider_frac(row, r.x - 300.0), Some(0.0));
        assert_eq!(p.slider_frac(row, r.x + r.w + 300.0), Some(1.0));
        assert_eq!(p.slider_frac(row + 99, r.x), None, "no such slider");
    }

    #[test]
    fn the_picker_lists_themes_beside_a_preview_and_hits_entries() {
        let c = Chrome::from_theme(&Theme::default());
        let mut font = UiText::embedded().expect("embedded font");
        let mut st = settings();
        st.sel = 0; // Color theme
        assert!(st.open_picker(Theme::default()));
        let p = paint(
            &st,
            (&c, 1.0),
            None,
            (&mut font, &mut Solid(6), &mut Solid(6)),
            (900, 600),
        );
        assert!(p.picker_items.len() >= 3, "several entries fit");
        assert!(
            p.rows.is_empty() && p.widgets.is_empty(),
            "no cards under it"
        );
        let &(r, i) = &p.picker_items[1];
        assert_eq!(p.hit(r.x + 4.0, r.y + r.h / 2.0), Some(Hit::PickerItem(i)));
        let plain = paint(
            &settings(),
            (&c, 1.0),
            None,
            (&mut font, &mut Solid(6), &mut Solid(6)),
            (900, 600),
        );
        assert_ne!(p.pixmap.pixels(), plain.pixmap.pixels());
    }

    #[test]
    fn a_cursor_past_the_visible_entries_scrolls_the_list_to_keep_it_shown() {
        let c = Chrome::from_theme(&Theme::default());
        let mut font = UiText::embedded().expect("embedded font");
        let mut st = settings();
        st.sel = 0;
        st.open_picker(Theme::default());
        let last = st.picker_entries().len() - 1;
        st.picker_pick(last);
        let p = paint(
            &st,
            (&c, 1.0),
            None,
            (&mut font, &mut Solid(6), &mut Solid(6)),
            (900, 300),
        );
        assert!(
            p.picker_items.iter().any(|&(_, i)| i == last),
            "the cursor entry is drawn"
        );
    }

    #[test]
    fn wrap_keeps_every_line_within_the_width_and_loses_no_text() {
        let font = UiText::embedded().expect("embedded font");
        let text =
            "theme file /a/very/long/path/to/broken-theme.toml: line 3 is not a #RRGGBB colour";
        let lines = wrap(&font, text, 12.0, 120.0);
        assert!(lines.len() > 1);
        for l in &lines {
            assert!(font.width(l, Weight::Regular, 12.0) <= 120.0 + 0.5, "{l}");
        }
        let joined: String = lines.join(" ").split_whitespace().collect();
        assert_eq!(joined, text.split_whitespace().collect::<String>());
    }

    #[test]
    fn the_fallback_list_replaces_the_cards_and_closes_back_to_them() {
        let c = Chrome::from_theme(&Theme::default());
        let mut font = UiText::embedded().expect("embedded font");
        let cfg = Config {
            font_fallback: vec!["/no/such/a.ttf".into(), "/no/such/b.ttf".into()],
            ..Config::default()
        };
        let mut st = Settings::new(&cfg, &Theme::default(), 18.0, &[], true);
        let cards = paint(
            &st,
            (&c, 1.0),
            None,
            (&mut font, &mut Solid(6), &mut Solid(6)),
            (900, 600),
        );
        assert!(!cards.rows.is_empty());
        st.fonts_open = true;
        let list = paint(
            &st,
            (&c, 1.0),
            None,
            (&mut font, &mut Solid(6), &mut Solid(6)),
            (900, 600),
        );
        assert!(list.rows.is_empty() && list.widgets.is_empty());
        assert_ne!(cards.pixmap.pixels(), list.pixmap.pixels());
        st.fonts_open = false;
        let back = paint(
            &st,
            (&c, 1.0),
            None,
            (&mut font, &mut Solid(6), &mut Solid(6)),
            (900, 600),
        );
        assert_eq!(cards.pixmap.pixels(), back.pixmap.pixels());
    }

    #[test]
    fn a_long_fallback_list_scrolls_inside_a_short_page() {
        let c = Chrome::from_theme(&Theme::default());
        let mut font = UiText::embedded().expect("embedded font");
        let cfg = Config {
            font_fallback: (0..8).map(|i| format!("/no/such/{i}.ttf").into()).collect(),
            ..Config::default()
        };
        let mut st = Settings::new(&cfg, &Theme::default(), 18.0, &[], true);
        st.fonts_open = true;
        let at = |st: &Settings, font: &mut UiText| {
            paint(
                st,
                (&c, 1.0),
                None,
                (font, &mut Solid(6), &mut Solid(6)),
                (900, 400),
            )
        };
        let top = at(&st, &mut font);
        st.fonts_scroll_by(7);
        let end = at(&st, &mut font);
        assert_ne!(
            top.pixmap.pixels(),
            end.pixmap.pixels(),
            "scrolling moves the list"
        );
        // Nothing is painted over the footer rule.
        let foot = (400 - 36) * 900;
        let strip = &end.pixmap.pixels()[foot + 1000..foot + 1100];
        assert!(
            strip.iter().all(|&p| p == strip[0]),
            "list stays above the footer"
        );
    }

    #[test]
    fn a_long_note_scrolls_with_the_list() {
        let mut font = UiText::embedded().expect("embedded font");
        let c = Chrome::from_theme(&Theme::default());
        let cfg = Config {
            font_fallback: vec!["/no/such/font.ttf".into()],
            ..Config::default()
        };
        let mut st = Settings::new(&cfg, &Theme::default(), 18.0, &[], true);
        st.fonts_open = true;
        let at = |st: &Settings, font: &mut UiText, h| {
            paint(
                st,
                (&c, 1.0),
                None,
                (font, &mut Solid(6), &mut Solid(6)),
                (500, h),
            )
        };
        let tall = at(&st, &mut font, 900);
        assert_eq!(tall.fonts_max, 0, "everything fits a tall page");
        let short = at(&st, &mut font, 270);
        assert!(short.fonts_max > 0, "the note needs scrolling here");
        st.fonts_scroll_by(isize::MAX);
        let end = at(&st, &mut font, 270);
        assert_ne!(short.pixmap.pixels(), end.pixmap.pixels());
    }

    #[test]
    fn the_sample_always_leaves_a_list_row() {
        for (page, cell) in [(300.0, 16.0), (120.0, 24.0), (70.0, 40.0), (50.0, 24.0)] {
            let box_h = sample_h(page, cell, 1.0);
            assert!(
                box_h + 16.0 + 32.0 <= page.max(48.0),
                "page {page}: sample {box_h} leaves no row"
            );
        }
        assert_eq!(
            sample_h(500.0, 16.0, 1.0),
            56.0,
            "roomy pages keep it whole"
        );
        assert_eq!(sample_h(60.0, 16.0, 1.0), 12.0, "short pages shrink it");
        assert_eq!(sample_h(10.0, 16.0, 1.0), 0.0, "never negative");
    }

    fn overlap(a: Rect, b: Rect) -> bool {
        a.x < b.x + b.w && b.x < a.x + a.w && a.y < b.y + b.h && b.y < a.y + a.h
    }

    #[test]
    fn visible_rows_follow_the_height_and_never_underflow() {
        assert_eq!(visible_rows(600.0, 1.0), 7);
        assert_eq!(visible_rows(10.0, 1.0), 0);
        assert_eq!(visible_rows(1200.0, 2.0), 7, "scale cancels out");
    }

    #[test]
    fn the_page_maps_sidebar_search_cards_and_dead_space() {
        let (p, _) = page();
        assert_eq!(p.hit(20.0, 30.0), Some(Hit::Category(0)));
        assert_eq!(p.hit(20.0, 70.0), Some(Hit::Category(1)));
        assert_eq!(p.hit(20.0, 300.0), None, "below the last category");
        let s = p.search;
        assert_eq!(p.hit(s.x + 5.0, s.y + 5.0), Some(Hit::Search));
        let (r, i) = p.rows[1];
        assert_eq!(p.hit(r.x + 5.0, r.y + 5.0), Some(Hit::Row(i)));
    }

    #[test]
    fn a_stepper_hits_back_on_its_left_arrow_and_forward_elsewhere() {
        let (p, _) = page();
        let (r, row, back_w) = p.widgets[0];
        assert_eq!(
            p.hit(r.x + 2.0, r.y + 4.0),
            Some(Hit::Widget { row, back: true })
        );
        assert_eq!(
            p.hit(r.x + back_w + 10.0, r.y + 4.0),
            Some(Hit::Widget { row, back: false })
        );
    }

    #[test]
    fn the_active_category_is_marked_with_the_accent() {
        let c = Chrome::from_theme(&Theme::default());
        let (p, _) = page();
        let r = p.categories[0];
        let at = (r.y as usize + 12) * 900 + r.x as usize + 1;
        assert_eq!(p.pixmap.pixels()[at], c.accent);
    }

    #[test]
    fn narrow_windows_keep_controls_off_the_sidebar_at_1x_and_2x() {
        for s in [1.0, 2.0] {
            for logical in [360, 420, 600, 900] {
                let p = page_at(logical, s);
                let controls: Vec<Rect> = std::iter::once(p.search)
                    .chain(p.widgets.iter().map(|w| w.0))
                    .collect();
                for ctl in &controls {
                    for cat in &p.categories {
                        assert!(!overlap(*ctl, *cat), "{logical}@{s}: {ctl:?} over {cat:?}");
                    }
                    assert!(ctl.x >= 0.0 && ctl.x + ctl.w <= p.pixmap.width as f32);
                }
                // Search, the first stepper's back arrow and the next
                // category each land on themselves.
                let c = p.search;
                assert_eq!(p.hit(c.x + c.w / 2.0, c.y + c.h / 2.0), Some(Hit::Search));
                let (r, row, _) = p.widgets[0];
                assert_eq!(
                    p.hit(r.x + 2.0 * s, r.y + r.h / 2.0),
                    Some(Hit::Widget { row, back: true }),
                    "{logical}@{s}"
                );
                let cat = p.categories[1];
                assert_eq!(
                    p.hit(cat.x + cat.w / 2.0, cat.y + cat.h / 2.0),
                    Some(Hit::Category(1))
                );
            }
        }
    }

    #[test]
    fn a_name_outside_the_font_is_drawn_from_the_fallback() {
        let c = Chrome::from_theme(&Theme::default());
        let mut font = UiText::embedded().expect("embedded font");
        assert!(font.covers('x') && !font.covers('\u{65e5}'));
        let mut out = Pixmap::new(120, 30, c.base);
        value_text(
            &mut out,
            (&mut font, &mut Solid(6)),
            "\u{65e5}",
            (13.0, 10.0, 100.0, 20.0),
            0xFF0000,
        );
        let hits = out.pixels().iter().filter(|&&p| p == 0xFF0000).count();
        assert_eq!(hits, 60, "the fallback's 6 x 10 block is painted");
    }

    #[test]
    fn long_values_are_cut_to_the_room() {
        let c = Chrome::from_theme(&Theme::default());
        let mut font = UiText::embedded().expect("embedded font");
        let mut out = Pixmap::new(120, 30, c.base);
        value_text(
            &mut out,
            (&mut font, &mut Solid(6)),
            &"w".repeat(40),
            (13.0, 10.0, 50.0, 20.0),
            0xFF0000,
        );
        let right = (0..30)
            .flat_map(|y| (62..120).map(move |x| (x, y)))
            .any(|(x, y)| out.pixels()[y * 120 + x] != c.base);
        assert!(!right, "nothing past the room");
    }

    #[test]
    fn the_cursor_row_draws_its_shape() {
        let c = Chrome::from_theme(&Theme::default());
        let mut out = Pixmap::new(100, 40, c.base);
        let b = Rect {
            x: 10.0,
            y: 6.0,
            w: 80.0,
            h: 28.0,
        };
        cursor_preview(&mut out, "bar", b, 26.0, (&c, 1.0));
        assert_eq!(out.pixels()[20 * 100 + 10 + 26 + 4], c.text);
    }

    #[test]
    fn wide_fallback_glyphs_do_not_overlap_or_leave_the_value_area() {
        let c = Chrome::from_theme(&Theme::default());
        let mut font = UiText::embedded().expect("embedded font");
        let mut out = Pixmap::new(200, 30, c.base);
        // Three 16 px glyphs in 8 px cells, into a 40 px room.
        value_text(
            &mut out,
            (&mut font, &mut Solid(16)),
            "\u{65e5}\u{672c}\u{8a9e}",
            (13.0, 20.0, 40.0, 20.0),
            0xFF0000,
        );
        let painted: Vec<usize> = (0..200)
            .filter(|&x| (0..30).any(|y| out.pixels()[y * 200 + x] == 0xFF0000))
            .collect();
        assert!(!painted.is_empty());
        assert!(
            painted.iter().all(|&x| (20..60).contains(&x)),
            "{painted:?}"
        );
        // Whole glyphs plus the ellipsis fit, so fewer than three show.
        let blocks = out.pixels().iter().filter(|&&p| p == 0xFF0000).count();
        assert!(blocks <= 2 * 16 * 10, "{blocks} px: at most two glyphs fit");
    }

    #[test]
    fn tiny_windows_keep_the_painted_arrows_and_hit_zones_aligned() {
        for s in [1.0, 2.0] {
            let p = page_at(160, s);
            let (r, row, back_w) = p.widgets[0];
            assert!(back_w <= r.w / 3.0 + 0.01, "back zone is a third at most");
            let y = r.y + r.h / 2.0;
            // The painted right arrow is the last `back_w` of the box.
            assert_eq!(
                p.hit(r.x + r.w - back_w / 2.0, y),
                Some(Hit::Widget { row, back: false }),
                "right arrow goes forward at {s}x"
            );
            assert_eq!(
                p.hit(r.x + back_w / 2.0, y),
                Some(Hit::Widget { row, back: true }),
                "left arrow goes back at {s}x"
            );
        }
    }

    /// The page painted with `glass` flags on theme `theme`.
    fn glassy(theme: &Theme, glass: Option<Flags>) -> (Chrome, Painted) {
        let c = Chrome::from_theme(theme);
        let mut font = UiText::embedded().expect("embedded font");
        let p = paint(
            &settings(),
            (&c, 1.0),
            glass,
            (&mut font, &mut Solid(6), &mut Solid(6)),
            (900, 600),
        );
        (c, p)
    }

    #[test]
    fn glass_changes_only_the_title_rail_and_footer() {
        let (c, plain) = glassy(&Theme::default(), None);
        let (_, glass) = glassy(&Theme::default(), Some(Flags::default()));
        let (a, b) = (plain.pixmap.pixels(), glass.pixmap.pixels());
        let at = |p: &[u32], x: usize, y: usize| p[y * 900 + x];
        // Title row, rail and footer differ.
        assert_ne!(at(a, 600, 20), at(b, 600, 20), "title row");
        assert_ne!(at(a, 100, 560), at(b, 100, 560), "footer");
        assert_ne!(at(a, 20, 400), at(b, 20, 400), "rail");
        // The page body and its cards do not.
        let body = (TOP + TITLE_H + 40.0) as usize;
        for x in [300, 500, 700, 880] {
            assert_eq!(at(a, x, body), at(b, x, body), "body at {x}");
        }
        assert_eq!(painted_search(&plain), painted_search(&glass));
        let _ = c;
    }

    fn painted_search(p: &Painted) -> (f32, f32, f32, f32) {
        (p.search.x, p.search.y, p.search.w, p.search.h)
    }

    #[test]
    fn reduced_transparency_or_high_contrast_or_no_flags_keep_the_page_plain() {
        let (_, plain) = glassy(&Theme::default(), None);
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
            let (_, p) = glassy(&Theme::default(), Some(flags));
            assert_eq!(plain.pixmap.pixels(), p.pixmap.pixels());
        }
    }

    #[test]
    fn glass_holds_on_a_light_theme_too() {
        let light = crate::config::preset("solarized-light").expect("preset");
        let (c, plain) = glassy(&light, None);
        let (_, glass) = glassy(&light, Some(Flags::default()));
        assert_ne!(plain.pixmap.pixels(), glass.pixmap.pixels());
        let foot = 600 - FOOT_H as usize;
        let px = glass.pixmap.pixels();
        assert!(px[foot * 900 + 1..600 * 900].iter().all(|&p| p != c.muted));
    }

    #[test]
    fn nothing_on_glass_is_muted_ink() {
        // Footer hint verbs and the inactive rail labels use `text` on glass:
        // no pixel of the footer or the rail is exactly the muted colour.
        let (c, p) = glassy(&Theme::default(), Some(Flags::default()));
        let px = p.pixmap.pixels();
        let foot = 600 - FOOT_H as usize;
        for y in foot + 1..600 {
            for x in 0..900 {
                assert_ne!(px[y * 900 + x], c.muted, "muted at {x},{y}");
            }
        }
    }
}
