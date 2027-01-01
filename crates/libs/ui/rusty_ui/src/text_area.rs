//! A multi-line plain-text editor (card #1864): a [`TextBuffer`] wrapped to a
//! box, with the caret, selection and scrolling that drawing it needs.
//!
//! It takes no events of its own. The app maps its keys to [`TextArea::edit`]
//! and [`TextArea::motion`], a press to [`TextArea::click`] and a wheel turn to
//! [`TextArea::scroll`], so it works under any host.

use crate::{Skin, TextBuffer, TextLayout, max_offset, windowed};
use rusty_render::{Id, Node, UiText, Weight};
use std::borrow::Cow;
use std::ops::Range;

/// Row height as a multiple of the type size.
const LEADING: f32 = 1.5;
const CARET: f32 = 2.0;
/// How much of a selected line break is shown, as a multiple of the type size.
const BREAK: f32 = 0.4;
const TAB: &str = "    ";

/// A caret movement. [`Motion::Home`] and [`Motion::End`] are of the visual
/// line, [`Motion::Start`] and [`Motion::Finish`] of the whole text.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Motion {
    Left,
    Right,
    Up,
    Down,
    PageUp,
    PageDown,
    Home,
    End,
    Start,
    Finish,
}

/// Text being edited in a box of a known size, all lengths in device px.
///
/// The size is nothing until [`resize`](Self::resize) is called, and a length
/// that is not finite and positive counts as nothing. Every method that takes a
/// font must get the same one.
#[derive(Clone, Debug, PartialEq)]
pub struct TextArea {
    buffer: TextBuffer,
    layout: TextLayout,
    width: f32,
    height: f32,
    px: f32,
    offset: f32,
    /// The x Up and Down aim for, kept while they are used in a row.
    column: Option<f32>,
}

impl TextArea {
    /// An editor holding `text`, the caret and view at its start.
    pub fn new(text: &str) -> Self {
        let mut buffer = TextBuffer::new(text);
        buffer.move_to(0, false);
        Self {
            buffer,
            layout: TextLayout::new("", 0.0, |_| 0.0),
            width: 0.0,
            height: 0.0,
            px: 0.0,
            offset: 0.0,
            column: None,
        }
    }

    /// The text, caret and selection, read only: change them through
    /// [`edit`](Self::edit), which keeps the layout true.
    pub fn buffer(&self) -> &TextBuffer {
        &self.buffer
    }

    /// Fit the box `width` by `height` with type of `px`. Cheap when nothing
    /// changed, so it may be called every frame. A caret that was in view stays
    /// in view; a view scrolled away from it is left where it is.
    pub fn resize(&mut self, width: f32, height: f32, px: f32, font: &UiText) {
        let sound = |v: f32| if v.is_finite() && v > 0.0 { v } else { 0.0 };
        let (width, px) = (sound(width), sound(px));
        // Without type there are no rows to show.
        let height = if px > 0.0 { sound(height) } else { 0.0 };
        let rewrap = width != self.width || px != self.px;
        if !rewrap && height == self.height {
            return;
        }
        let followed = self.caret_in_view();
        (self.width, self.height, self.px) = (width, height, px);
        if rewrap {
            self.relay(font);
        }
        self.offset = self.offset.min(self.furthest());
        if followed {
            self.reveal();
        }
    }

    /// Change the buffer, then wrap again and bring the caret into view.
    pub fn edit(&mut self, font: &UiText, change: impl FnOnce(&mut TextBuffer)) {
        change(&mut self.buffer);
        self.column = None;
        self.relay(font);
        self.reveal();
    }

    /// Move the caret, extending the selection if `extend`.
    pub fn motion(&mut self, motion: Motion, extend: bool, font: &UiText) {
        let column = self.column.take();
        let line = self.layout.line_of(self.buffer.caret());
        let range = self.layout.lines()[line].clone();
        let to = match motion {
            Motion::Left | Motion::Right => None,
            Motion::Home => Some(range.start),
            Motion::End => {
                let past = self.measure(font, &self.buffer.text()[range]) + 1.0;
                Some(self.nearest(line, past, font))
            }
            Motion::Start => Some(0),
            Motion::Finish => Some(self.buffer.text().len()),
            Motion::Up | Motion::Down | Motion::PageUp | Motion::PageDown => {
                let x = column.unwrap_or_else(|| self.caret_x(font));
                self.column = Some(x);
                Some(self.vertical(motion, line, x, font))
            }
        };
        match (to, motion) {
            (Some(to), _) => self.buffer.move_to(to, extend),
            (None, Motion::Left) => self.buffer.left(extend),
            (None, _) => self.buffer.right(extend),
        }
        self.reveal();
    }

    /// Put the caret where a press at `(x, y)` from the box's top left landed.
    pub fn click(&mut self, x: f32, y: f32, extend: bool, font: &UiText) {
        let row = ((y + self.offset) / self.row_h()).floor().max(0.0);
        let to = self.nearest(row as usize, x, font);
        self.column = None;
        self.buffer.move_to(to, extend);
        self.reveal();
    }

    /// A wheel turn of `dy` px, positive showing later text. NaN is no turn.
    pub fn scroll(&mut self, dy: f32) {
        if dy.is_nan() {
            return;
        }
        self.offset = (self.offset + dy).clamp(0.0, self.furthest());
    }

    /// The box, as `id`: focusable, so a press focuses it, and a scroll box,
    /// so it takes the wheel. Only visible rows are built. The caret is drawn
    /// when `focused`.
    pub fn node(&self, skin: Skin, id: Id, focused: bool, font: &UiText) -> Node {
        let lines = self.layout.lines();
        let (row_h, view_h, offset) = (self.row_h(), self.height, self.offset);
        let caret = focused.then(|| self.layout.line_of(self.buffer.caret()));
        windowed(id, lines.len(), row_h, view_h, offset, |i| {
            self.row(skin, i, caret == Some(i), font)
        })
        .focusable()
        .width(self.width)
    }

    /// One visual line: selection behind, text, caret in front.
    fn row(&self, skin: Skin, i: usize, caret: bool, font: &UiText) -> Node {
        let range = self.layout.lines()[i].clone();
        let text = &self.buffer.text()[range.clone()];
        // A spacer then a bar, which places it `left` px along the row.
        let bar = |left: f32, width: f32, color| {
            Node::row()
                .child(Node::row().width(left))
                .child(Node::row().width(width).fill(color, 0.0))
        };
        let across = |at: usize| self.measure(font, &text[..at - range.start]);
        let selected = self.selected_on(i).map(|(on, broken)| {
            let tail = if broken { self.px * BREAK } else { 0.0 };
            let left = across(on.start);
            bar(left, across(on.end) - left + tail, skin.chrome.press)
        });
        let caret = caret.then(|| {
            let at = self.buffer.caret().clamp(range.start, range.end);
            bar(across(at), skin.px(CARET), skin.chrome.accent)
        });
        let words = Node::text(shown(text), Weight::Regular, self.px, skin.chrome.text);
        Node::stack()
            .height(self.row_h())
            .children(selected)
            .child(Node::row().child(words))
            .children(caret)
    }

    /// The part of the selection on line `i`, and whether it goes on through
    /// the line break that ends the line.
    fn selected_on(&self, i: usize) -> Option<(Range<usize>, bool)> {
        let chosen = self.buffer.selection()?;
        let lines = self.layout.lines();
        let line = &lines[i];
        let start = chosen.start.max(line.start);
        let end = chosen.end.min(line.end);
        let hard = lines.get(i + 1).is_some_and(|next| next.start > line.end);
        let broken = hard && chosen.start <= line.end && chosen.end > line.end;
        (start < end || broken).then(|| (start.min(end)..end, broken))
    }

    fn vertical(&self, motion: Motion, line: usize, x: f32, font: &UiText) -> usize {
        let down = matches!(motion, Motion::Down | Motion::PageDown);
        let rows = match motion {
            Motion::PageUp | Motion::PageDown => {
                ((self.height / self.row_h()) as usize).saturating_sub(1)
            }
            _ => 1,
        };
        let last = self.layout.lines().len() - 1;
        match (down, line) {
            (false, 0) => 0,
            (true, l) if l == last => self.buffer.text().len(),
            (false, l) => self.nearest(l.saturating_sub(rows.max(1)), x, font),
            (true, l) => self.nearest(l.saturating_add(rows.max(1)), x, font),
        }
    }

    fn nearest(&self, line: usize, x: f32, font: &UiText) -> usize {
        let measure = |s: &str| self.measure(font, s);
        self.layout.offset_at(self.buffer.text(), line, x, measure)
    }

    fn caret_x(&self, font: &UiText) -> f32 {
        let measure = |s: &str| self.measure(font, s);
        self.layout
            .x_of(self.buffer.text(), self.buffer.caret(), measure)
    }

    fn measure(&self, font: &UiText, s: &str) -> f32 {
        font.width(&shown(s), Weight::Regular, self.px)
    }

    fn relay(&mut self, font: &UiText) {
        let measure = |s: &str| self.measure(font, s);
        self.layout = TextLayout::new(self.buffer.text(), self.width, measure);
    }

    fn row_h(&self) -> f32 {
        (self.px * LEADING).round().max(1.0)
    }

    fn furthest(&self) -> f32 {
        max_offset(self.layout.lines().len(), self.row_h(), self.height)
    }

    /// Whether the caret's line is wholly shown.
    fn caret_in_view(&self) -> bool {
        let top = self.layout.line_of(self.buffer.caret()) as f32 * self.row_h();
        top >= self.offset && top + self.row_h() <= self.offset + self.height
    }

    /// Scroll the least that shows the caret's line whole.
    fn reveal(&mut self) {
        let top = self.layout.line_of(self.buffer.caret()) as f32 * self.row_h();
        let lowest = top + self.row_h() - self.height;
        self.offset = self.offset.max(lowest).min(top).clamp(0.0, self.furthest());
    }
}

/// `s` as drawn and measured: the font has no tab stops.
fn shown(s: &str) -> Cow<'_, str> {
    match s.contains('\t') {
        true => Cow::Owned(s.replace('\t', TAB)),
        false => Cow::Borrowed(s),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rusty_render::{Chrome, Frame, Item, Rect, Theme, compose};

    const PX: f32 = 10.0;
    const ROW: f32 = 15.0;

    fn font() -> UiText {
        UiText::embedded().expect("fonts")
    }

    /// An area `rows` rows tall and wide enough not to wrap.
    fn area(text: &str, rows: f32, font: &UiText) -> TextArea {
        let mut area = TextArea::new(text);
        area.resize(1000.0, rows * ROW, PX, font);
        area
    }

    fn width(s: &str, font: &UiText) -> f32 {
        font.width(s, Weight::Regular, PX)
    }

    fn laid(area: &TextArea, focused: bool, font: &UiText) -> Frame {
        let chrome = Chrome::from_theme(&Theme::default());
        let node = area.node(Skin::new(&chrome, 1.0), 1, focused, font);
        let bounds = Rect {
            x: 0.0,
            y: 0.0,
            w: 1000.0,
            h: 1000.0,
        };
        compose(&node, bounds, font)
    }

    /// The rectangles filled in `color`.
    fn fills(frame: &Frame, color: u32) -> Vec<Rect> {
        let quad = |item: &Item| match item {
            Item::Quad { rect, color: c, .. } if *c == color => Some(*rect),
            _ => None,
        };
        frame.scene.items.iter().filter_map(quad).collect()
    }

    fn words(frame: &Frame) -> Vec<String> {
        let text = |item: &Item| match item {
            Item::Text(run) => Some(run.text.clone()),
            _ => None,
        };
        frame.scene.items.iter().filter_map(text).collect()
    }

    #[test]
    fn a_new_area_starts_at_the_top_and_typing_goes_there() {
        let font = font();
        let mut a = area("one\ntwo", 5.0, &font);
        assert_eq!(a.buffer().caret(), 0);
        a.edit(&font, |b| b.insert("#\r\n"));
        assert_eq!(a.buffer().text(), "#\r\none\ntwo");
        assert_eq!(words(&laid(&a, false, &font)), ["#", "one", "two"]);
    }

    #[test]
    fn up_and_down_keep_their_column_through_a_short_line() {
        let font = font();
        let mut a = area("abcdef\nx\nabcdef", 5.0, &font);
        for _ in 0..4 {
            a.motion(Motion::Right, false, &font);
        }
        a.motion(Motion::Down, false, &font);
        assert_eq!(a.buffer().caret(), 8);
        a.motion(Motion::Down, false, &font);
        assert_eq!(a.buffer().caret(), 13);
        a.motion(Motion::Down, false, &font);
        assert_eq!(a.buffer().caret(), 15, "past the last line is the end");
        a.motion(Motion::Start, false, &font);
        a.motion(Motion::Up, false, &font);
        assert_eq!(a.buffer().caret(), 0);
    }

    #[test]
    fn home_and_end_are_of_the_visual_line() {
        let font = font();
        let mut a = TextArea::new("aaaa bbbb");
        a.resize(width("aaaa b", &font), 5.0 * ROW, PX, &font);
        a.motion(Motion::End, false, &font);
        assert_eq!(a.buffer().caret(), 4, "before the space that wraps");
        a.motion(Motion::Finish, false, &font);
        a.motion(Motion::Home, false, &font);
        assert_eq!(a.buffer().caret(), 5);
        a.motion(Motion::End, true, &font);
        assert_eq!(a.buffer().selected(), Some("bbbb"));
    }

    #[test]
    fn the_caret_stays_in_view_and_paging_moves_a_box_less_one() {
        let font = font();
        let text = (0..20)
            .map(|i| i.to_string())
            .collect::<Vec<_>>()
            .join("\n");
        let mut a = area(&text, 4.0, &font);
        a.motion(Motion::PageDown, false, &font);
        assert_eq!(a.layout.line_of(a.buffer().caret()), 3);
        assert_eq!(a.offset, 0.0, "still shown");
        a.motion(Motion::Down, false, &font);
        assert_eq!(a.offset, ROW);
        a.motion(Motion::Finish, false, &font);
        assert_eq!(a.offset, 16.0 * ROW);
        a.motion(Motion::Start, false, &font);
        assert_eq!(a.offset, 0.0);
    }

    #[test]
    fn the_wheel_scrolls_within_the_text_and_a_click_counts_it() {
        let font = font();
        let mut a = area("ab\ncd\nef\ngh", 2.0, &font);
        a.scroll(-50.0);
        assert_eq!(a.offset, 0.0);
        a.scroll(1000.0);
        assert_eq!(a.offset, 2.0 * ROW);
        a.click(width("e", &font), 1.0, false, &font);
        assert_eq!(a.buffer().caret(), 7);
        a.click(500.0, ROW + 1.0, true, &font);
        assert_eq!(a.buffer().selected(), Some("f\ngh"));
        a.click(0.0, 900.0, false, &font);
        assert_eq!(a.buffer().caret(), 9, "below the text is the last line");
    }

    #[test]
    fn a_resize_rewraps_and_a_shorter_text_pulls_the_view_back() {
        let font = font();
        let mut a = TextArea::new("aaaa bbbb");
        a.resize(1000.0, ROW, PX, &font);
        assert_eq!(a.layout.lines().len(), 1);
        a.resize(width("aaaa b", &font), ROW, PX, &font);
        assert_eq!(a.layout.lines().len(), 2);
        a.scroll(ROW);
        a.resize(1000.0, ROW, PX, &font);
        assert_eq!(a.offset, 0.0);
    }

    #[test]
    fn the_caret_and_selection_are_drawn_where_the_text_is() {
        let font = font();
        let chrome = Chrome::from_theme(&Theme::default());
        let mut a = area("abc\n\ndef", 5.0, &font);
        assert_eq!(fills(&laid(&a, false, &font), chrome.accent), []);

        a.motion(Motion::Right, false, &font);
        let caret = fills(&laid(&a, true, &font), chrome.accent);
        assert_eq!((caret.len(), caret[0].y, caret[0].h), (1, 0.0, ROW));
        assert!((caret[0].x - width("a", &font)).abs() < 0.01);

        // "bc", both line breaks and "d".
        for _ in 0..5 {
            a.motion(Motion::Right, true, &font);
        }
        let chosen = fills(&laid(&a, true, &font), chrome.press);
        let rows: Vec<f32> = chosen.iter().map(|r| r.y).collect();
        assert_eq!(rows, [0.0, ROW, 2.0 * ROW]);
        assert!((chosen[0].w - width("bc", &font) - PX * BREAK).abs() < 0.01);
        assert_eq!(chosen[1].w, PX * BREAK);
        assert!((chosen[2].w - width("d", &font)).abs() < 0.01);
    }

    #[test]
    fn a_tab_is_drawn_and_measured_as_spaces() {
        let font = font();
        let mut a = area("\tx", 2.0, &font);
        assert_eq!(words(&laid(&a, false, &font)), ["    x"]);
        a.click(width("    ", &font), 1.0, false, &font);
        assert_eq!(a.buffer().caret(), 1);
    }

    #[test]
    fn an_unsized_area_builds_nothing_and_takes_moves() {
        let font = font();
        let mut a = TextArea::new("abc");
        a.motion(Motion::Down, false, &font);
        a.scroll(10.0);
        assert!(words(&laid(&a, true, &font)).is_empty());
    }

    #[test]
    fn a_wheel_turn_that_is_no_number_moves_nothing() {
        let font = font();
        let mut a = area("ab\ncd\nef\ngh", 2.0, &font);
        a.scroll(ROW);
        a.scroll(f32::NAN);
        assert_eq!(a.offset, ROW);
        a.click(0.0, ROW + 1.0, false, &font);
        assert_eq!(a.buffer().caret(), 6, "the third line, as drawn");
        a.scroll(f32::INFINITY);
        assert_eq!(a.offset, 2.0 * ROW);
    }

    #[test]
    fn paging_a_box_of_extreme_height_reaches_the_last_line() {
        let font = font();
        let mut a = TextArea::new("ab\ncd\nef");
        a.resize(1000.0, f32::MAX, PX, &font);
        a.motion(Motion::Down, false, &font);
        a.motion(Motion::PageDown, false, &font);
        assert_eq!(a.buffer().caret(), 6);
    }

    #[test]
    fn a_size_that_is_no_length_shows_nothing() {
        let font = font();
        for bad in [f32::NAN, f32::INFINITY, -1.0, 0.0] {
            for (w, h, px) in [(100.0, bad, PX), (100.0, 100.0, bad)] {
                let mut a = TextArea::new("abc");
                a.resize(w, h, px, &font);
                a.motion(Motion::PageDown, false, &font);
                assert!(words(&laid(&a, true, &font)).is_empty(), "{h} {px}");
                assert_eq!(a.offset, 0.0);
            }
            let mut a = TextArea::new("abc");
            a.resize(bad, ROW, PX, &font);
            assert_eq!(a.width, 0.0);
            assert_eq!(a.layout.lines().len(), 3, "a character a line");
        }
    }

    #[test]
    fn a_resize_keeps_a_shown_caret_and_leaves_a_scrolled_away_view() {
        let font = font();
        let mut a = area("ab\ncd\nef\ngh\nij", 4.0, &font);
        for _ in 0..3 {
            a.motion(Motion::Down, false, &font);
        }
        a.resize(1000.0, 2.0 * ROW, PX, &font);
        assert_eq!(a.offset, 2.0 * ROW, "the caret follows the shrink");

        a.scroll(-1000.0);
        a.resize(1000.0, ROW, PX, &font);
        assert_eq!(a.offset, 0.0, "scrolled away on purpose");
    }
}
