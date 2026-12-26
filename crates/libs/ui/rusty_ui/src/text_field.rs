//! The editable text node (card #1864, third slice): a [`TextBuffer`] with
//! the state a field keeps between keys (the column Up and Down aim for), the
//! input it understands, and a builder that draws it as a [`Node`] tree.
//!
//! The host turns its own events into calls: typed or committed text goes to
//! [`TextField::type_text`], a key to [`TextField::key`], a click to
//! [`TextField::click`], and the clipboard is a seam of plain strings
//! ([`TextField::copy`], [`TextField::cut`], [`TextField::paste`]) so the host
//! owns the real clipboard. IME composition is the next slice. No retained
//! widget objects: the caller keeps the `TextField` and rebuilds the tree, as
//! with the rest of the kit.
//!
//! Layout and hit-testing are in the field's own pixels, measured with an
//! injected `measure`, so the model needs no font; [`TextField::view`] passes
//! the real one.

use crate::{Skin, TextBuffer, TextLayout};
use rusty_render::{Id, Node, UiText, Weight};

/// A line of text is this high, in logical px.
const LINE_H: f32 = 18.0;
const TEXT_PX: f32 = 13.0;
const CARET_W: f32 = 1.5;

/// The editing keys; the host maps its own (with Shift as `extend`) to these.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TextKey {
    Left,
    Right,
    Up,
    Down,
    Home,
    End,
    Backspace,
    Delete,
    /// A line break (Enter in a multi-line field).
    Newline,
    SelectAll,
    Undo,
    Redo,
}

/// A text buffer and the column Up and Down keep while the user moves
/// vertically.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TextField {
    buffer: TextBuffer,
    /// Where across the line Up and Down aim, kept from the first of a run of
    /// vertical moves so a short line in between does not lose the column.
    column: Option<f32>,
}

impl TextField {
    /// A field holding `text`, the caret at its end.
    pub fn new(text: &str) -> Self {
        Self {
            buffer: TextBuffer::new(text),
            column: None,
        }
    }

    pub fn buffer(&self) -> &TextBuffer {
        &self.buffer
    }

    pub fn text(&self) -> &str {
        self.buffer.text()
    }

    /// Type `text` (or commit an IME composition), replacing the selection.
    pub fn type_text(&mut self, text: &str) {
        self.column = None;
        self.buffer.insert(text);
    }

    /// Apply `key`, extending the selection if `extend` (Shift) for the keys
    /// that move. Up and Down lay the text out at `width` px with `measure`.
    pub fn key(&mut self, key: TextKey, extend: bool, width: f32, measure: impl Fn(&str) -> f32) {
        match key {
            TextKey::Up | TextKey::Down => {
                return self.vertical(key == TextKey::Down, extend, width, measure);
            }
            TextKey::Left => self.buffer.left(extend),
            TextKey::Right => self.buffer.right(extend),
            TextKey::Home => self.buffer.home(extend),
            TextKey::End => self.buffer.end(extend),
            TextKey::Backspace => self.buffer.backspace(),
            TextKey::Delete => self.buffer.delete(),
            TextKey::Newline => self.buffer.insert("\n"),
            TextKey::SelectAll => self.buffer.select_all(),
            TextKey::Undo => {
                self.buffer.undo();
            }
            TextKey::Redo => {
                self.buffer.redo();
            }
        }
        self.column = None;
    }

    fn vertical(&mut self, down: bool, extend: bool, width: f32, measure: impl Fn(&str) -> f32) {
        let text = self.buffer.text();
        let layout = TextLayout::new(text, width, &measure);
        let caret = self.buffer.caret();
        let x = *self
            .column
            .get_or_insert_with(|| layout.x_of(text, caret, &measure));
        let to = layout.vertical(text, caret, down, x, &measure);
        self.buffer.move_to(to, extend);
    }

    /// A click at `(x, y)` in the field's own px (lines `line_h` high), moving
    /// the caret there, or extending the selection to it if `extend`.
    pub fn click(
        &mut self,
        (x, y): (f32, f32),
        line_h: f32,
        width: f32,
        extend: bool,
        measure: impl Fn(&str) -> f32,
    ) {
        let layout = TextLayout::new(self.buffer.text(), width, &measure);
        let line = (y / line_h).floor().max(0.0) as usize;
        let to = layout.offset_at(self.buffer.text(), line, x, &measure);
        self.buffer.move_to(to, extend);
        self.column = None;
    }

    /// The selected text, for the host to put on the clipboard.
    pub fn copy(&self) -> Option<String> {
        self.buffer.selected().map(str::to_owned)
    }

    /// The selected text, removed from the field.
    pub fn cut(&mut self) -> Option<String> {
        let out = self.copy()?;
        self.column = None;
        self.buffer.backspace();
        Some(out)
    }

    /// Paste `text` from the host's clipboard, replacing the selection.
    pub fn paste(&mut self, text: &str) {
        self.type_text(text);
    }

    /// The field as a node tree `width` px wide (device px, at `skin`'s
    /// scale) and as high as its lines: the text, the selection behind it
    /// with its text in `on_accent`, and, if `focused`, the caret. With an
    /// `id` the whole field is one hit and focus target.
    pub fn view(
        &self,
        skin: Skin,
        font: &UiText,
        id: Option<Id>,
        width: f32,
        focused: bool,
    ) -> Node {
        let Skin {
            chrome: c,
            scale: s,
        } = skin;
        let (line_h, px) = (LINE_H * s, TEXT_PX * s);
        let measure = |t: &str| font.width(t, Weight::Regular, px);
        let text = self.buffer.text();
        let layout = TextLayout::new(text, width, measure);
        let height = line_h * layout.lines().len() as f32;
        let selection = self.buffer.selection();
        let at = |from: usize, line_start: usize| measure(&text[line_start..from]);
        let mut kids: Vec<Node> = Vec::new();
        for (i, line) in layout.lines().iter().enumerate() {
            let y = i as f32 * line_h;
            let picked = selection
                .as_ref()
                .map(|r| r.start.max(line.start)..r.end.min(line.end))
                .filter(|r| r.start < r.end);
            if let Some(r) = &picked {
                let (x0, x1) = (at(r.start, line.start), at(r.end, line.start));
                kids.push(Node::row().fill(c.accent, 0.0).inset(
                    x0,
                    y,
                    (width - x1).max(0.0),
                    (height - y - line_h).max(0.0),
                ));
            }
            let (head, tail) = match &picked {
                Some(r) => (line.start..r.start, r.end..line.end),
                None => (line.start..line.start, line.clone()),
            };
            let pieces = [
                (head, c.text),
                (picked.unwrap_or(0..0), c.on_accent),
                (tail, c.text),
            ];
            for (range, color) in pieces.into_iter().filter(|(r, _)| !r.is_empty()) {
                let x = at(range.start, line.start);
                kids.push(
                    Node::text(&text[range], Weight::Regular, px, color).inset(x, y, 0.0, 0.0),
                );
            }
        }
        if focused {
            let caret = self.buffer.caret();
            let line = layout.line_of(caret);
            let x = layout.x_of(text, caret, measure);
            kids.push(Node::row().fill(c.text, 0.0).inset(
                x,
                line as f32 * line_h,
                (width - x - CARET_W * s).max(0.0),
                (height - (line as f32 + 1.0) * line_h).max(0.0),
            ));
        }
        let root = Node::stack().width(width).height(height).children(kids);
        match id {
            Some(id) => root.id(id).focusable(),
            None => root,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rusty_render::{Chrome, Rect, Theme, compose};

    fn mono(s: &str) -> f32 {
        s.chars().count() as f32
    }

    fn key(f: &mut TextField, k: TextKey, extend: bool) {
        f.key(k, extend, 99.0, mono);
    }

    #[test]
    fn typing_keys_and_undo_drive_the_buffer() {
        let mut f = TextField::new("ab");
        f.type_text("日");
        key(&mut f, TextKey::Newline, false);
        f.type_text("c");
        assert_eq!(f.text(), "ab日\nc");
        key(&mut f, TextKey::Backspace, false);
        key(&mut f, TextKey::Left, false);
        key(&mut f, TextKey::Delete, false);
        assert_eq!(f.text(), "ab日");
        key(&mut f, TextKey::Undo, false);
        assert_eq!(f.text(), "ab日\n");
        key(&mut f, TextKey::Redo, false);
        assert_eq!(f.text(), "ab日");
        key(&mut f, TextKey::Home, true);
        assert_eq!(f.copy().as_deref(), Some("ab日"));
    }

    #[test]
    fn up_and_down_keep_their_column_over_a_short_line() {
        let mut f = TextField::new("abcdef\nab\nabcdef");
        f.buffer.move_to(5, false);
        key(&mut f, TextKey::Down, false);
        assert_eq!(f.buffer().caret(), 9, "the short line's end");
        key(&mut f, TextKey::Down, false);
        assert_eq!(f.buffer().caret(), 15, "column 5 again");
        key(&mut f, TextKey::Left, false);
        key(&mut f, TextKey::Up, false);
        assert_eq!(f.buffer().caret(), 9, "a plain key forgot the old column");
    }

    #[test]
    fn shift_with_up_and_down_selects() {
        let mut f = TextField::new("ab\ncd");
        f.buffer.move_to(1, false);
        key(&mut f, TextKey::Down, true);
        assert_eq!(f.buffer().selection(), Some(1..4));
    }

    #[test]
    fn a_click_puts_the_caret_by_line_and_column_and_shift_extends() {
        let mut f = TextField::new("abc\ndef");
        f.click((1.2, 12.0), 10.0, 99.0, false, mono);
        assert_eq!(f.buffer().caret(), 5, "line 1, column 1");
        f.click((3.0, 2.0), 10.0, 99.0, true, mono);
        assert_eq!(f.buffer().selection(), Some(3..5));
        f.click((0.0, -4.0), 10.0, 99.0, false, mono);
        assert_eq!(f.buffer().caret(), 0, "above the field is the first line");
    }

    #[test]
    fn the_clipboard_seam_copies_cuts_and_pastes() {
        let mut f = TextField::new("hello world");
        assert_eq!(f.copy(), None);
        assert_eq!(f.cut(), None);
        f.buffer.move_to(5, false);
        key(&mut f, TextKey::Home, true);
        assert_eq!(f.cut().as_deref(), Some("hello"));
        assert_eq!(f.text(), " world");
        f.paste("日本");
        assert_eq!(f.text(), "日本 world");
        f.paste("");
        assert_eq!(f.text(), "日本 world");
    }

    fn chrome() -> Chrome {
        Chrome::from_theme(&Theme::default())
    }

    fn laid(root: &Node, font: &UiText) -> rusty_render::Frame {
        let whole = Rect {
            x: 0.0,
            y: 0.0,
            w: 200.0,
            h: 120.0,
        };
        compose(root, whole, font)
    }

    #[test]
    fn the_view_is_one_target_and_shows_caret_selection_and_wrapped_lines() {
        let (c, font) = (chrome(), UiText::embedded().expect("fonts"));
        let skin = Skin::new(&c, 1.0);
        let mut f = TextField::new("one two three four");
        let plain = laid(&f.view(skin, &font, Some(7), 60.0, false), &font);
        assert!(plain.hits.iter().any(|h| h.id == 7), "an id is a target");
        let none = laid(&f.view(skin, &font, None, 60.0, false), &font);
        assert!(none.hits.is_empty(), "no id, no target");
        let caret = laid(&f.view(skin, &font, Some(7), 60.0, true), &font);
        assert!(caret.scene != plain.scene, "focus adds the caret");
        f.buffer.select_all();
        let picked = laid(&f.view(skin, &font, Some(7), 60.0, true), &font);
        assert!(picked.scene != caret.scene, "a selection changes the paint");
        // Narrower means more lines, so a different, taller paint.
        let wide = laid(&f.view(skin, &font, Some(7), 190.0, true), &font);
        assert!(wide.scene != picked.scene);
    }

    #[test]
    fn an_empty_field_still_has_a_line_and_a_caret() {
        let (c, font) = (chrome(), UiText::embedded().expect("fonts"));
        let skin = Skin::new(&c, 2.0);
        let f = TextField::new("");
        let off = laid(&f.view(skin, &font, Some(1), 80.0, false), &font);
        let on = laid(&f.view(skin, &font, Some(1), 80.0, true), &font);
        assert!(on.scene != off.scene);
    }
}
