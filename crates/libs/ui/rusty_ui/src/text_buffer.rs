//! The editable text model (card #1864, first slice): a buffer with a caret,
//! a selection and undo, over UTF-8 text. Pure state, no drawing, no
//! windowing: the text node, IME and the clipboard come in later slices and
//! drive this. All positions are byte offsets on `char` boundaries, and a
//! `\r\n` pair is one step, so a caret never sits between them.

use std::ops::Range;

/// One change, kept so it can be undone and redone: `removed` replaced by
/// `inserted` at `at`, with the caret before and after.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Edit {
    at: usize,
    removed: String,
    inserted: String,
    before: usize,
    after: usize,
}

/// Text with a caret, an optional selection anchor and an undo history.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TextBuffer {
    text: String,
    caret: usize,
    anchor: Option<usize>,
    undo: Vec<Edit>,
    redo: Vec<Edit>,
}

impl TextBuffer {
    /// A buffer holding `text`, the caret at its end.
    pub fn new(text: &str) -> Self {
        Self {
            text: text.to_owned(),
            caret: text.len(),
            ..Self::default()
        }
    }

    pub fn text(&self) -> &str {
        &self.text
    }

    /// The caret's byte offset.
    pub fn caret(&self) -> usize {
        self.caret
    }

    /// The selected byte range, `None` when nothing is selected.
    pub fn selection(&self) -> Option<Range<usize>> {
        let anchor = self.anchor.filter(|a| *a != self.caret)?;
        Some(anchor.min(self.caret)..anchor.max(self.caret))
    }

    /// The selected text.
    pub fn selected(&self) -> Option<&str> {
        self.selection().map(|r| &self.text[r])
    }

    /// `at`, moved past the `\n` if it sits between a `\r` and a `\n`: an
    /// edit can bring a pair together around the caret.
    fn whole(&self, at: usize) -> usize {
        let between = self.text[..at].ends_with('\r') && self.text[at..].starts_with('\n');
        at + usize::from(between)
    }

    /// Keep the caret and the anchor off the inside of a `\r\n` pair.
    fn settle(&mut self) {
        self.caret = self.whole(self.caret);
        self.anchor = self.anchor.map(|a| self.whole(a));
    }

    /// The offset one step before `at`: a `char`, or a `\r\n` pair.
    fn before(&self, at: usize) -> usize {
        let head = &self.text[..at];
        if head.ends_with("\r\n") {
            return at - 2;
        }
        head.char_indices().next_back().map_or(0, |(i, _)| i)
    }

    /// The offset one step after `at`.
    fn after(&self, at: usize) -> usize {
        let tail = &self.text[at..];
        if tail.starts_with("\r\n") {
            return at + 2;
        }
        at + tail.chars().next().map_or(0, char::len_utf8)
    }

    /// Move the caret to `to`, extending the selection from where it was if
    /// `extend`, else dropping it.
    fn go(&mut self, to: usize, extend: bool) {
        match (extend, self.anchor) {
            (true, None) => self.anchor = Some(self.caret),
            (false, _) => self.anchor = None,
            _ => {}
        }
        self.caret = to;
    }

    /// Move the caret to byte offset `to`, as a click or Up and Down do:
    /// extending the selection if `extend`, else dropping it. An offset past
    /// the end goes to the end, one inside a `char` to the `char`'s start, and
    /// one inside a `\r\n` pair past it, so the caret is always on a step.
    pub fn move_to(&mut self, to: usize, extend: bool) {
        let mut to = to.min(self.text.len());
        while !self.text.is_char_boundary(to) {
            to -= 1;
        }
        self.go(self.whole(to), extend);
    }

    /// One step left. A plain move with a selection goes to its start.
    pub fn left(&mut self, extend: bool) {
        let to = match (extend, self.selection()) {
            (false, Some(r)) => r.start,
            _ => self.before(self.caret),
        };
        self.go(to, extend);
    }

    /// One step right. A plain move with a selection goes to its end.
    pub fn right(&mut self, extend: bool) {
        let to = match (extend, self.selection()) {
            (false, Some(r)) => r.end,
            _ => self.after(self.caret),
        };
        self.go(to, extend);
    }

    /// To the start of the caret's line.
    pub fn home(&mut self, extend: bool) {
        let to = self.text[..self.caret].rfind('\n').map_or(0, |i| i + 1);
        self.go(to, extend);
    }

    /// To the end of the caret's line, before its line break.
    pub fn end(&mut self, extend: bool) {
        let tail = &self.text[self.caret..];
        let line = match tail.find('\n') {
            Some(i) => tail[..i].strip_suffix('\r').map_or(i, str::len),
            None => tail.len(),
        };
        self.go(self.caret + line, extend);
    }

    /// Select everything.
    pub fn select_all(&mut self) {
        self.anchor = Some(0);
        self.caret = self.text.len();
    }

    /// Replace `range` with `with` as one undoable edit, the caret after it.
    fn replace(&mut self, range: Range<usize>, with: &str) {
        let edit = Edit {
            at: range.start,
            removed: self.text[range.clone()].to_owned(),
            inserted: with.to_owned(),
            before: self.caret,
            after: range.start + with.len(),
        };
        self.text.replace_range(range, with);
        self.caret = edit.after;
        self.anchor = None;
        self.settle();
        self.redo.clear();
        self.undo.push(edit);
    }

    /// Type `text`, replacing the selection.
    pub fn insert(&mut self, text: &str) {
        let range = self.selection().unwrap_or(self.caret..self.caret);
        if range.is_empty() && text.is_empty() {
            return;
        }
        self.replace(range, text);
    }

    /// Delete the selection, else the step before the caret.
    pub fn backspace(&mut self) {
        let range = self
            .selection()
            .unwrap_or_else(|| self.before(self.caret)..self.caret);
        if !range.is_empty() {
            self.replace(range, "");
        }
    }

    /// Delete the selection, else the step after the caret.
    pub fn delete(&mut self) {
        let range = self
            .selection()
            .unwrap_or_else(|| self.caret..self.after(self.caret));
        if !range.is_empty() {
            self.replace(range, "");
        }
    }

    /// Undo the last edit; `false` if there is none.
    pub fn undo(&mut self) -> bool {
        let Some(edit) = self.undo.pop() else {
            return false;
        };
        let end = edit.at + edit.inserted.len();
        self.text.replace_range(edit.at..end, &edit.removed);
        self.caret = edit.before;
        self.anchor = None;
        self.settle();
        self.redo.push(edit);
        true
    }

    /// Redo the last undone edit; `false` if there is none.
    pub fn redo(&mut self) -> bool {
        let Some(edit) = self.redo.pop() else {
            return false;
        };
        let end = edit.at + edit.removed.len();
        self.text.replace_range(edit.at..end, &edit.inserted);
        self.caret = edit.after;
        self.anchor = None;
        self.settle();
        self.undo.push(edit);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn typing_inserts_at_the_caret_and_replaces_a_selection() {
        let mut b = TextBuffer::new("hello");
        b.left(false);
        b.insert("X");
        assert_eq!((b.text(), b.caret()), ("hellXo", 5));
        b.select_all();
        b.insert("!");
        assert_eq!((b.text(), b.caret(), b.selection()), ("!", 1, None));
    }

    #[test]
    fn the_caret_steps_by_characters_not_bytes() {
        let mut b = TextBuffer::new("aé😀b");
        let mut seen = vec![b.caret()];
        for _ in 0..4 {
            b.left(false);
            seen.push(b.caret());
        }
        assert_eq!(seen, [8, 7, 3, 1, 0]);
        b.left(false);
        assert_eq!(b.caret(), 0, "the start is a wall");
        b.right(false);
        b.right(false);
        assert_eq!(b.caret(), 3);
        b.backspace();
        assert_eq!(b.text(), "a😀b");
    }

    #[test]
    fn a_crlf_is_one_step_for_the_caret_and_for_delete() {
        let mut b = TextBuffer::new("a\r\nb");
        b.left(false);
        b.left(false);
        assert_eq!(b.caret(), 1, "left over b stops before the pair");
        b.delete();
        assert_eq!(b.text(), "ab", "delete takes the whole pair");
        let mut b = TextBuffer::new("a\r\nb");
        b.left(false);
        b.backspace();
        assert_eq!(b.text(), "ab", "backspace takes the whole pair");
    }

    /// The caret never rests between a `\r` and a `\n`.
    fn whole_pair(b: &TextBuffer) -> bool {
        let t = b.text();
        let ok = |p: usize| !(t[..p].ends_with('\r') && t[p..].starts_with('\n'));
        ok(b.caret()) && b.selection().is_none_or(|r| ok(r.start) && ok(r.end))
    }

    #[test]
    fn an_edit_that_joins_a_crlf_around_the_caret_never_leaves_it_inside() {
        let mut b = TextBuffer::new("a\nb");
        b.left(false);
        b.left(false);
        b.insert("\r");
        assert_eq!(
            (b.text(), b.caret()),
            ("a\r\nb", 3),
            "caret moves past the pair"
        );
        assert!(whole_pair(&b));
        // Deleting what separated a CR and an LF joins them.
        let mut b = TextBuffer::new("a\rx\nb");
        b.left(false);
        b.left(false);
        b.backspace();
        assert_eq!(b.text(), "a\r\nb");
        assert!(whole_pair(&b));
        // Undo and redo across a join.
        assert!(b.undo());
        assert!(whole_pair(&b));
        assert!(b.redo());
        assert!(whole_pair(&b));
        // A selection edge settles the same way.
        let mut b = TextBuffer::new("a\r\nb");
        b.select_all();
        b.insert("\r");
        b.insert("\n");
        assert_eq!(b.text(), "\r\n");
        assert!(whole_pair(&b));
    }

    #[test]
    fn selecting_extends_from_where_it_began_and_a_plain_move_collapses_it() {
        let mut b = TextBuffer::new("abcdef");
        b.left(true);
        b.left(true);
        assert_eq!((b.selection(), b.selected()), (Some(4..6), Some("ef")));
        b.right(true);
        assert_eq!(b.selected(), Some("f"));
        b.right(true);
        assert_eq!(
            b.selection(),
            None,
            "extending back to the anchor selects nothing"
        );
        b.left(true);
        b.left(false);
        assert_eq!(
            (b.selection(), b.caret()),
            (None, 5),
            "left collapses to the start"
        );
    }

    #[test]
    fn home_and_end_stay_on_the_carets_line() {
        let mut b = TextBuffer::new("ab\r\ncd\nef");
        b.left(false);
        b.home(false);
        assert_eq!(b.caret(), 7);
        b.end(false);
        assert_eq!(b.caret(), 9);
        let mut b = TextBuffer::new("ab\r\ncd");
        b.home(false);
        b.left(false);
        b.left(false);
        assert_eq!(b.caret(), 1);
        b.end(false);
        assert_eq!(b.caret(), 2, "end stops before the line break");
    }

    #[test]
    fn a_lone_cr_is_an_ordinary_character_for_end() {
        let mut b = TextBuffer::new("a\r");
        b.end(false);
        assert_eq!(b.caret(), 2, "from the end");
        b.home(false);
        b.end(false);
        assert_eq!(b.caret(), 2, "from the start: same destination");
    }

    #[test]
    fn undo_and_redo_restore_text_and_caret_and_a_new_edit_drops_redo() {
        let mut b = TextBuffer::new("ab");
        b.insert("c");
        b.backspace();
        b.backspace();
        assert_eq!(b.text(), "a");
        assert!(b.undo());
        assert_eq!((b.text(), b.caret()), ("ab", 2));
        assert!(b.undo());
        assert_eq!((b.text(), b.caret()), ("abc", 3));
        assert!(b.undo());
        assert!(!b.undo(), "nothing left");
        assert_eq!((b.text(), b.caret()), ("ab", 2));
        assert!(b.redo());
        assert_eq!(b.text(), "abc");
        b.insert("!");
        assert!(!b.redo(), "a new edit drops what was undone");
    }

    #[test]
    fn empty_and_boundary_edits_do_nothing_and_leave_no_history() {
        let mut b = TextBuffer::new("");
        b.backspace();
        b.delete();
        b.left(false);
        b.right(false);
        b.home(false);
        b.end(false);
        b.insert("");
        assert_eq!((b.text(), b.caret()), ("", 0));
        assert!(!b.undo());
        let mut b = TextBuffer::new("x");
        b.delete();
        assert_eq!(b.text(), "x", "delete at the end removes nothing");
        assert!(!b.undo());
    }

    #[test]
    fn move_to_lands_on_a_step_and_selects_when_asked() {
        let mut b = TextBuffer::new("a日\r\nb");
        b.move_to(2, false);
        assert_eq!(b.caret(), 1, "inside a char goes to its start");
        b.move_to(5, false);
        assert_eq!(b.caret(), 6, "inside a CRLF goes past it");
        b.move_to(99, true);
        assert_eq!(b.caret(), 7);
        assert_eq!(b.selection(), Some(6..7));
        b.move_to(0, false);
        assert_eq!((b.caret(), b.selection()), (0, None));
    }
}
