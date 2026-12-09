//! Pixel controls for the settings page (gui-design D121-D125): a segmented
//! control, a select, a switch, a slider, a list row and a notice. Each paints
//! into a [`Pixmap`] inside the box it is given and returns the boxes a click
//! can hit. Sizes are logical px times the DPI scale `s`; colours are the
//! chrome's (D34), so dark and light follow the terminal theme.
//!
//! Not wired to the settings page yet (C61 T5b slice B), hence the allow.
#![allow(dead_code)]

use super::chrome::Chrome;
use super::paint::{Pixmap, Rect, icons};
use super::text::{UiText, Weight};

/// A control's height, corner radius and label size.
pub(crate) const CONTROL_H: f32 = 28.0;
const RADIUS: f32 = 6.0;
const LABEL_PX: f32 = 13.0;
const PAD: f32 = 10.0;
const ICON: f32 = 16.0;
const STROKE: f32 = 1.4;
/// The switch's track and the slider's thumb.
const TRACK_W: f32 = 36.0;
const TRACK_H: f32 = 20.0;
const THUMB: f32 = 14.0;
const SLIDER_TRACK_H: f32 = 4.0;
/// The selection bar of a list row (D122).
const BAR_W: f32 = 3.0;
/// A disabled control's opacity (D26).
const DISABLED: f32 = 0.45;

/// How a control is drawn right now.
#[derive(Clone, Copy, Default)]
pub(crate) struct Look {
    pub hover: bool,
    pub focus: bool,
    pub disabled: bool,
}

/// A text's baseline in `r` so its x-height sits on the box's middle.
fn baseline(r: Rect, font: &UiText, s: f32) -> f32 {
    r.y + r.h / 2.0 + font.centre_drop(LABEL_PX * s)
}

/// Focus ring and the dimming of a disabled control, over what was drawn.
fn finish(out: &mut Pixmap, r: Rect, look: Look, (c, s): (&Chrome, f32)) {
    if look.focus && !look.disabled {
        out.border(r.inset(-s), RADIUS * s + s, 1.5 * s, c.accent);
    }
    if look.disabled {
        out.fade(r, c.base, DISABLED);
    }
}

/// A row of choices in one raised track, the chosen one filled. Returns
/// each choice's box, in order.
pub(crate) fn segmented(
    out: &mut Pixmap,
    r: Rect,
    labels: &[&str],
    chosen: usize,
    look: Look,
    (c, s): (&Chrome, f32),
    font: &mut UiText,
) -> Vec<Rect> {
    out.fill(r, RADIUS * s, c.sunk);
    out.border(r, RADIUS * s, s, c.line);
    let n = labels.len().max(1) as f32;
    let cell = (r.w - 2.0 * s) / n;
    let mut hits = Vec::with_capacity(labels.len());
    for (i, label) in labels.iter().enumerate() {
        let b = Rect {
            x: r.x + s + cell * i as f32,
            y: r.y + s,
            w: cell,
            h: r.h - 2.0 * s,
        };
        let on = i == chosen;
        if on {
            out.fill(b.inset(s), (RADIUS - 1.0) * s, c.accent);
        }
        let w = font.width(label, Weight::Medium, LABEL_PX * s);
        let color = if on { c.on_accent } else { c.text };
        out.text(
            font,
            label,
            Weight::Medium,
            LABEL_PX * s,
            b.x + (b.w - w) / 2.0,
            baseline(b, font, s),
            color,
        );
        hits.push(b);
    }
    finish(out, r, look, (c, s));
    hits
}

/// A closed select: the value, a chevron, a raised box. Returns its box.
pub(crate) fn select(
    out: &mut Pixmap,
    r: Rect,
    value: &str,
    look: Look,
    (c, s): (&Chrome, f32),
    font: &mut UiText,
) -> Rect {
    let fill = if look.hover && !look.disabled {
        c.hover
    } else {
        c.raised
    };
    out.fill(r, RADIUS * s, fill);
    out.border(r, RADIUS * s, s, c.line);
    let room = r.w - (2.0 * PAD + ICON + 4.0) * s;
    let text = font.fit(value, Weight::Regular, LABEL_PX * s, room);
    out.text(
        font,
        &text,
        Weight::Regular,
        LABEL_PX * s,
        r.x + PAD * s,
        baseline(r, font, s),
        c.text,
    );
    out.icon(
        icons::CHEVRON_DOWN,
        r.x + r.w - (PAD + ICON) * s,
        r.y + (r.h - ICON * s) / 2.0,
        ICON * s,
        STROKE * s,
        c.muted,
    );
    finish(out, r, look, (c, s));
    r
}

/// A stepped value (`‹ value ›`): a click on the left arrow's third goes
/// back, anywhere else forward. Returns the box and the back zone's width.
pub(crate) fn stepper(
    out: &mut Pixmap,
    r: Rect,
    value: &str,
    look: Look,
    (c, s): (&Chrome, f32),
    font: &mut UiText,
) -> (Rect, f32) {
    let fill = if look.hover && !look.disabled {
        c.hover
    } else {
        c.raised
    };
    out.fill(r, RADIUS * s, fill);
    out.border(r, RADIUS * s, s, c.line);
    let arrow = (PAD + ICON) * s;
    for (path, x) in [
        (icons::CHEVRON_LEFT, r.x + PAD * s / 2.0),
        (icons::CHEVRON_RIGHT, r.x + r.w - arrow),
    ] {
        out.icon(
            path,
            x,
            r.y + (r.h - ICON * s) / 2.0,
            ICON * s,
            STROKE * s,
            c.muted,
        );
    }
    let room = r.w - 2.0 * arrow;
    let text = font.fit(value, Weight::Regular, LABEL_PX * s, room);
    let w = font.width(&text, Weight::Regular, LABEL_PX * s);
    out.text(
        font,
        &text,
        Weight::Regular,
        LABEL_PX * s,
        r.x + (r.w - w) / 2.0,
        baseline(r, font, s),
        c.text,
    );
    finish(out, r, look, (c, s));
    (r, arrow)
}

/// An on/off switch, drawn in the middle of `r` at its right end. Returns
/// the switch's own box.
pub(crate) fn switch(
    out: &mut Pixmap,
    r: Rect,
    on: bool,
    look: Look,
    (c, s): (&Chrome, f32),
) -> Rect {
    let t = Rect {
        x: r.x + r.w - TRACK_W * s,
        y: r.y + (r.h - TRACK_H * s) / 2.0,
        w: TRACK_W * s,
        h: TRACK_H * s,
    };
    out.fill(t, t.h / 2.0, if on { c.accent } else { c.line });
    let pad = (TRACK_H - THUMB) / 2.0 * s;
    let x = if on {
        t.x + t.w - pad - THUMB * s
    } else {
        t.x + pad
    };
    let thumb = Rect {
        x,
        y: t.y + pad,
        w: THUMB * s,
        h: THUMB * s,
    };
    out.fill(
        thumb,
        THUMB * s / 2.0,
        if on { c.on_accent } else { c.text },
    );
    finish(out, t, look, (c, s));
    t
}

/// A slider with `frac` (0..=1) filled. Returns the track's box, whose
/// width maps a click's x back to a value.
pub(crate) fn slider(
    out: &mut Pixmap,
    r: Rect,
    frac: f32,
    look: Look,
    (c, s): (&Chrome, f32),
) -> Rect {
    let frac = frac.clamp(0.0, 1.0);
    let inner = THUMB * s;
    let track = Rect {
        x: r.x + inner / 2.0,
        y: r.y + (r.h - SLIDER_TRACK_H * s) / 2.0,
        w: (r.w - inner).max(1.0),
        h: SLIDER_TRACK_H * s,
    };
    out.fill(track, track.h / 2.0, c.line);
    out.fill(
        Rect {
            w: track.w * frac,
            ..track
        },
        track.h / 2.0,
        c.accent,
    );
    let cx = track.x + track.w * frac;
    let thumb = Rect {
        x: cx - inner / 2.0,
        y: r.y + (r.h - inner) / 2.0,
        w: inner,
        h: inner,
    };
    out.fill(thumb, inner / 2.0, c.text);
    // The ring marks the thumb, but a disabled slider dims whole.
    finish(
        out,
        thumb,
        Look {
            disabled: false,
            ..look
        },
        (c, s),
    );
    if look.disabled {
        out.fade(r, c.base, DISABLED);
    }
    track
}

/// The value a click at `x` on a slider `track` means, 0..=1.
pub(crate) fn slider_value(track: Rect, x: f32) -> f32 {
    ((x - track.x) / track.w).clamp(0.0, 1.0)
}

/// A list row (D122): raised on hover, the accent bar and a tint for the
/// keyboard selection, an accent dot when in use, a tag at the right.
#[allow(clippy::too_many_arguments)]
pub(crate) fn list_row(
    out: &mut Pixmap,
    r: Rect,
    name: &str,
    tag: &str,
    (in_use, selected, hover): (bool, bool, bool),
    (c, s): (&Chrome, f32),
    font: &mut UiText,
) {
    if selected {
        out.fill(r, RADIUS * s, c.raised);
        out.fill(
            Rect {
                x: r.x,
                y: r.y + 4.0 * s,
                w: BAR_W * s,
                h: r.h - 8.0 * s,
            },
            BAR_W * s / 2.0,
            c.accent,
        );
    } else if hover {
        out.fill(r, RADIUS * s, c.raised);
    }
    let dot = 8.0 * s;
    if in_use {
        out.fill(
            Rect {
                x: r.x + 12.0 * s,
                y: r.y + (r.h - dot) / 2.0,
                w: dot,
                h: dot,
            },
            dot / 2.0,
            c.accent,
        );
    }
    let tag_w = font.width(tag, Weight::Regular, (LABEL_PX - 1.0) * s);
    out.text(
        font,
        tag,
        Weight::Regular,
        (LABEL_PX - 1.0) * s,
        r.x + r.w - PAD * s - tag_w,
        baseline(r, font, s),
        c.muted,
    );
    let room = r.w - (36.0 + PAD) * s - tag_w - PAD * s;
    let text = font.fit(name, Weight::Regular, LABEL_PX * s, room);
    out.text(
        font,
        &text,
        Weight::Regular,
        LABEL_PX * s,
        r.x + 28.0 * s,
        baseline(r, font, s),
        c.text,
    );
}

/// An inline notice (D122): a warning glyph in oxide and the words in the
/// text colour, so it never leans on colour alone.
pub(crate) fn notice(
    out: &mut Pixmap,
    r: Rect,
    words: &str,
    (c, s): (&Chrome, f32),
    font: &mut UiText,
) {
    out.fill(r, RADIUS * s, c.raised);
    out.border(r, RADIUS * s, s, c.line);
    out.icon(
        icons::ALERT,
        r.x + PAD * s,
        r.y + (r.h - ICON * s) / 2.0,
        ICON * s,
        STROKE * s,
        c.failure,
    );
    let x = r.x + (2.0 * PAD + ICON) * s;
    let text = font.fit(
        words,
        Weight::Regular,
        LABEL_PX * s,
        r.x + r.w - x - PAD * s,
    );
    out.text(
        font,
        &text,
        Weight::Regular,
        LABEL_PX * s,
        x,
        baseline(r, font, s),
        c.text,
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    fn chrome() -> Chrome {
        Chrome::from_theme(&crate::core::Theme::default())
    }

    fn page(c: &Chrome) -> Pixmap {
        Pixmap::new(300, 60, c.base)
    }

    fn box_at(x: f32, w: f32) -> Rect {
        Rect {
            x,
            y: 10.0,
            w,
            h: CONTROL_H,
        }
    }

    fn changed(a: &Pixmap, b: &Pixmap) -> bool {
        a.pixels() != b.pixels()
    }

    #[test]
    fn segmented_returns_one_box_per_choice_and_fills_the_chosen() {
        let c = chrome();
        let Some(mut font) = UiText::embedded() else {
            return;
        };
        let mut out = page(&c);
        let hits = segmented(
            &mut out,
            box_at(10.0, 240.0),
            &["Off", "3", "4.5", "7"],
            2,
            Look::default(),
            (&c, 1.0),
            &mut font,
        );
        assert_eq!(hits.len(), 4);
        assert!(hits.windows(2).all(|w| w[0].x + w[0].w <= w[1].x + 0.01));
        let (x, y) = (hits[2].x as usize + 3, hits[2].y as usize + 3);
        assert_eq!(out.pixels()[y * 300 + x], c.accent, "chosen cell is accent");
        let (x, y) = (hits[0].x as usize + 3, hits[0].y as usize + 3);
        assert_eq!(
            out.pixels()[y * 300 + x],
            c.sunk,
            "others stay on the track"
        );
    }

    #[test]
    fn a_disabled_control_is_dimmed_and_a_focused_one_is_ringed() {
        let c = chrome();
        let Some(mut font) = UiText::embedded() else {
            return;
        };
        let (mut plain, mut off, mut ringed) = (page(&c), page(&c), page(&c));
        let r = box_at(10.0, 140.0);
        select(&mut plain, r, "Nord", Look::default(), (&c, 1.0), &mut font);
        select(
            &mut off,
            r,
            "Nord",
            Look {
                disabled: true,
                ..Look::default()
            },
            (&c, 1.0),
            &mut font,
        );
        select(
            &mut ringed,
            r,
            "Nord",
            Look {
                focus: true,
                ..Look::default()
            },
            (&c, 1.0),
            &mut font,
        );
        assert!(changed(&plain, &off) && changed(&plain, &ringed));
        let ring = (r.y as usize - 1) * 300 + r.x as usize + 20;
        assert_eq!(ringed.pixels()[ring], c.accent);
    }

    #[test]
    fn the_switch_thumb_moves_and_the_track_takes_the_accent_when_on() {
        let c = chrome();
        let (mut on, mut off) = (page(&c), page(&c));
        let r = box_at(10.0, 100.0);
        let t = switch(&mut on, r, true, Look::default(), (&c, 1.0));
        switch(&mut off, r, false, Look::default(), (&c, 1.0));
        let probe = (t.y as usize + 2) * 300 + t.x as usize + 8;
        assert_eq!(on.pixels()[probe], c.accent);
        assert_eq!(off.pixels()[probe], c.line);
    }

    #[test]
    fn a_disabled_slider_dims_its_track_too() {
        let c = chrome();
        let (mut on, mut off) = (page(&c), page(&c));
        let r = box_at(10.0, 200.0);
        let t = slider(&mut on, r, 0.5, Look::default(), (&c, 1.0));
        slider(
            &mut off,
            r,
            0.5,
            Look {
                disabled: true,
                ..Look::default()
            },
            (&c, 1.0),
        );
        let probe = (t.y as usize + 1) * 300 + t.x as usize + 5;
        assert_eq!(on.pixels()[probe], c.accent);
        assert_ne!(off.pixels()[probe], c.accent, "the fill is dimmed");
    }

    #[test]
    fn slider_values_round_trip_through_the_track() {
        let c = chrome();
        let mut out = page(&c);
        let t = slider(
            &mut out,
            box_at(10.0, 200.0),
            0.5,
            Look::default(),
            (&c, 1.0),
        );
        assert!((slider_value(t, t.x + t.w / 2.0) - 0.5).abs() < 1e-4);
        assert_eq!(slider_value(t, t.x - 50.0), 0.0);
        assert_eq!(slider_value(t, t.x + t.w + 50.0), 1.0);
    }

    #[test]
    fn list_rows_and_notices_paint_inside_their_box() {
        let c = chrome();
        let Some(mut font) = UiText::embedded() else {
            return;
        };
        let mut out = page(&c);
        let before = out.clone();
        list_row(
            &mut out,
            box_at(10.0, 200.0),
            "Nord",
            "Built-in",
            (true, true, false),
            (&c, 1.0),
            &mut font,
        );
        assert!(changed(&before, &out));
        let mut n = page(&c);
        notice(
            &mut n,
            box_at(10.0, 280.0),
            "broken.toml line 3 is not a colour",
            (&c, 1.0),
            &mut font,
        );
        let outside = 2 * 300 + 150;
        assert_eq!(n.pixels()[outside], c.base, "nothing leaks outside the box");
    }
}
