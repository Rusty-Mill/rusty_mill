//! Line layout for editable text (card #1864, second slice): where a
//! buffer's text breaks into visual lines, and the three questions a text
//! node asks of it: which line a caret is on and how far across (to draw it),
//! which offset a click lands on, and where Up and Down go.
//!
//! Pure computation over an injected width measure, as in [`crate::wrap`], so
//! it needs no font. Lines break at `\n` and `\r\n` (the terminator belongs to
//! no line), then soft-wrap at spaces to `width`. Spaces hang past the edge
//! instead of forcing a break, so a line may end in spaces and the line ranges
//! tile the text between terminators. A word wider than `width` splits at a
//! character boundary; a character always fits an empty line.
//!
//! All offsets are byte offsets on `char` boundaries, like [`TextBuffer`].
//! The measure must be monotone: adding text never shrinks its width. That
//! exact path remeasures a growing prefix, so a very long line costs time
//! quadratic in its length. [`TextLayout::new_additive`] is for a measure that
//! is also additive (the width of joined text is the sum of its parts, as in a
//! monospace or unkerned font): it sums one advance per character and is linear.
//!
//! [`TextBuffer`]: crate::TextBuffer

use std::ops::Range;

/// The visual lines of one text at one width.
///
/// A layout holds byte ranges, not the text. Every method that takes `text`
/// needs the same, unchanged string given to [`TextLayout::new`]: build a new
/// layout after any edit. With other text the answer is meaningless or the
/// call panics.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TextLayout {
    lines: Vec<Range<usize>>,
    additive: bool,
}

impl TextLayout {
    /// Lay `text` out to `width`, measuring runs with `measure`. Empty text
    /// is one empty line, and a trailing line break leaves an empty last line.
    pub fn new(text: &str, width: f32, measure: impl Fn(&str) -> f32) -> Self {
        Self::build(text, width, &measure, false)
    }

    /// As [`TextLayout::new`], for a measure that is additive: the width of
    /// joined text is the sum of its parts, so widths are summed one character
    /// at a time and a long line costs linear time. `offset_at` and `vertical`
    /// on this layout do the same, and must be given the same measure. With a
    /// measure that kerns or shapes, use [`TextLayout::new`]: the lines here
    /// could break differently.
    pub fn new_additive(text: &str, width: f32, measure: impl Fn(&str) -> f32) -> Self {
        Self::build(text, width, &measure, true)
    }

    fn build(text: &str, width: f32, measure: &impl Fn(&str) -> f32, additive: bool) -> Self {
        let mut lines = Vec::new();
        let mut start = 0;
        loop {
            let Some(k) = text[start..].find('\n') else {
                wrap_line(
                    text,
                    start..text.len(),
                    width,
                    measure,
                    additive,
                    &mut lines,
                );
                break;
            };
            let end = start + k;
            let content = if text[start..end].ends_with('\r') {
                end - 1
            } else {
                end
            };
            wrap_line(text, start..content, width, measure, additive, &mut lines);
            start = end + 1;
        }
        Self { lines, additive }
    }

    /// The lines as byte ranges, never empty.
    pub fn lines(&self) -> &[Range<usize>] {
        &self.lines
    }

    /// The line the caret at `at` is drawn on. A caret where one line soft-wraps
    /// into the next sits at the start of the next; at the end of a line that
    /// ends in a line break it stays on that line.
    pub fn line_of(&self, at: usize) -> usize {
        self.lines
            .partition_point(|l| l.start <= at)
            .saturating_sub(1)
    }

    /// How far across its line the caret at `at` is drawn.
    ///
    /// # Panics
    ///
    /// If `at` falls inside a `char` on its line, or `text` is not the laid-out
    /// text and a line range does not fit it.
    pub fn x_of(&self, text: &str, at: usize, measure: impl Fn(&str) -> f32) -> f32 {
        let line = &self.lines[self.line_of(at)];
        measure(&text[line.start..at.clamp(line.start, line.end)])
    }

    /// The offset on `line` nearest `x` across; a line past the last is the
    /// last. On a line that soft-wraps the offset stops before its last
    /// character, since the line's end is drawn at the start of the next.
    ///
    /// # Panics
    ///
    /// If `text` is not the laid-out text and a line range does not fit it.
    pub fn offset_at(
        &self,
        text: &str,
        line: usize,
        x: f32,
        measure: impl Fn(&str) -> f32,
    ) -> usize {
        let last = self.lines.len() - 1;
        let line = line.min(last);
        let range = &self.lines[line];
        let soft = line < last && self.lines[line + 1].start == range.end;
        let stop = match soft {
            true => text[range.clone()]
                .char_indices()
                .next_back()
                .map_or(range.start, |(i, _)| range.start + i),
            false => range.end,
        };
        let mut best = (range.start, f32::INFINITY);
        // For an additive layout, the width of `range.start..at`, grown by one
        // advance per character.
        let mut w = 0.0;
        let ends = text[range.start..stop]
            .char_indices()
            .map(|(i, c)| (range.start + i, c.len_utf8()))
            .chain(std::iter::once((stop, 0)));
        for (at, len) in ends {
            let width = match self.additive {
                true => w,
                false => measure(&text[range.start..at]),
            };
            let off = (width - x).abs();
            if off < best.1 {
                best = (at, off);
            }
            if self.additive && len > 0 {
                w += measure(&text[at..at + len]);
            }
        }
        best.0
    }

    /// Where Up (`down` false) or Down takes the caret at `at`, aiming for
    /// `x` across (the caller keeps the column it started from while the user
    /// keeps moving vertically). Up on the first line goes to the start of the
    /// text and Down on the last to its end.
    ///
    /// # Panics
    ///
    /// As [`TextLayout::offset_at`], if `text` is not the laid-out text.
    pub fn vertical(
        &self,
        text: &str,
        at: usize,
        down: bool,
        x: f32,
        measure: impl Fn(&str) -> f32,
    ) -> usize {
        let line = self.line_of(at);
        match (down, line) {
            (false, 0) => 0,
            (true, l) if l + 1 == self.lines.len() => text.len(),
            (false, l) => self.offset_at(text, l - 1, x, measure),
            (true, l) => self.offset_at(text, l + 1, x, measure),
        }
    }
}

/// Soft-wrap the hard line `range` of `text` to `width` into `out`.
fn wrap_line(
    text: &str,
    range: Range<usize>,
    width: f32,
    measure: &impl Fn(&str) -> f32,
    additive: bool,
    out: &mut Vec<Range<usize>>,
) {
    let mut start = range.start;
    // The offset just after the latest space seen on this line, where a word
    // that does not fit may start instead.
    let mut after_space: Option<usize> = None;
    let mut i = start;
    // For an additive layout, the width of `start..i`.
    let mut w = 0.0;
    while i < range.end {
        let Some(c) = text[i..].chars().next() else {
            break;
        };
        let j = i + c.len_utf8();
        let adv = if additive { measure(&text[i..j]) } else { 0.0 };
        if c == ' ' {
            after_space = Some(j);
            w += adv;
            i = j;
            continue;
        }
        let over = match additive {
            true => w + adv > width,
            false => measure(&text[start..j]) > width,
        };
        if i > start && over {
            let at = after_space.filter(|b| *b > start).unwrap_or(i);
            out.push(start..at);
            start = at;
            after_space = None;
            i = at;
            w = 0.0;
            continue;
        }
        w += adv;
        i = j;
    }
    out.push(start..range.end);
}

#[cfg(test)]
mod tests {
    use super::*;

    /// One unit per character: a monospace font.
    fn mono(s: &str) -> f32 {
        s.chars().count() as f32
    }

    fn lay(text: &str, width: f32) -> Vec<&str> {
        let l = TextLayout::new(text, width, mono);
        l.lines().iter().map(|r| &text[r.clone()]).collect()
    }

    /// `AV` kerns: together they are narrower than apart.
    fn kern(s: &str) -> f32 {
        match s {
            "AV" => 1.5,
            _ => mono(s),
        }
    }

    #[test]
    fn the_exact_path_honours_a_kerned_measure_and_the_additive_one_sums_advances() {
        let exact = TextLayout::new("AV", 1.6, kern);
        assert_eq!(exact.lines().len(), 1, "measure(\"AV\") = 1.5 fits 1.6");
        assert_eq!(exact.offset_at("AV", 0, 1.5, kern), 2);
        let sum = TextLayout::new_additive("AV", 1.6, kern);
        assert_eq!(sum.lines(), [0..1, 1..2], "1 + 1 does not");
    }

    #[test]
    fn additive_layout_matches_exact_for_an_additive_measure() {
        for text in ["aa bb cc dd", "abcdefg hi", "日本語 日本", "a\nb  c d\r\ne"] {
            for width in [0.0, 1.0, 3.0, 5.0, 99.0] {
                let e = TextLayout::new(text, width, mono);
                let a = TextLayout::new_additive(text, width, mono);
                assert_eq!(e.lines(), a.lines(), "{text:?} at {width}");
                for line in 0..e.lines().len() {
                    for x in [-1.0, 0.0, 0.4, 0.6, 2.5, 99.0] {
                        assert_eq!(
                            e.offset_at(text, line, x, mono),
                            a.offset_at(text, line, x, mono),
                            "{text:?} at {width}, line {line}, x {x}"
                        );
                    }
                }
            }
        }
    }

    /// An additive layout, a click and a vertical move on one long line
    /// measure a number of bytes that grows linearly with it (card #2027).
    #[test]
    fn additive_measured_bytes_grow_linearly_with_the_line() {
        use std::cell::Cell;
        let total = Cell::new(0usize);
        let counted = |s: &str| {
            total.set(total.get() + s.len());
            mono(s)
        };
        let n = 20_000;
        for text in ["x".repeat(n), "ab ".repeat(n / 3)] {
            for width in [50.0, 1e9] {
                total.set(0);
                let l = TextLayout::new_additive(&text, width, counted);
                l.offset_at(&text, 0, 10.0, counted);
                l.vertical(&text, 0, true, 5.0, counted);
                assert!(total.get() <= 6 * n, "measured {} bytes", total.get());
            }
        }
    }

    #[test]
    fn empty_text_is_one_empty_line() {
        assert_eq!(lay("", 5.0), [""]);
        assert_eq!(TextLayout::new("", 5.0, mono).line_of(0), 0);
    }

    #[test]
    fn line_breaks_end_lines_and_belong_to_none() {
        assert_eq!(lay("ab\ncd", 9.0), ["ab", "cd"]);
        assert_eq!(lay("ab\r\ncd\n", 9.0), ["ab", "cd", ""]);
        // A lone CR is an ordinary character.
        assert_eq!(lay("a\rb", 9.0), ["a\rb"]);
        assert_eq!(lay("\n\n", 9.0), ["", "", ""]);
    }

    #[test]
    fn soft_wrap_breaks_at_spaces_and_spaces_hang() {
        assert_eq!(lay("aa bb cc", 5.0), ["aa bb ", "cc"]);
        // The space that would overflow stays on its line.
        assert_eq!(lay("aaaaa bb", 5.0), ["aaaaa ", "bb"]);
        assert_eq!(lay("ab   cd", 4.0), ["ab   ", "cd"]);
    }

    #[test]
    fn a_word_wider_than_the_line_splits_by_character() {
        assert_eq!(lay("abcdefg", 3.0), ["abc", "def", "g"]);
        assert_eq!(lay("x abcdefg", 3.0), ["x ", "abc", "def", "g"]);
        // A character always fits an empty line.
        assert_eq!(lay("abc", 0.0), ["a", "b", "c"]);
    }

    #[test]
    fn multibyte_text_breaks_on_character_boundaries() {
        assert_eq!(lay("héllo wörld", 6.0), ["héllo ", "wörld"]);
        assert_eq!(lay("日本語日本語", 4.0), ["日本語日", "本語"]);
        let text = "日本語";
        let l = TextLayout::new(text, 2.0, mono);
        assert_eq!(l.lines(), [0..6, 6..9]);
    }

    #[test]
    fn the_ranges_tile_the_text_between_terminators() {
        let text = "one two three\nfour  five six\r\nseven";
        let l = TextLayout::new(text, 7.0, mono);
        let joined: String = l
            .lines()
            .iter()
            .map(|r| &text[r.clone()])
            .collect::<Vec<_>>()
            .join("");
        assert_eq!(joined, "one two threefour  five sixseven");
    }

    #[test]
    fn a_caret_on_a_soft_wrap_is_on_the_next_line_and_at_a_break_on_its_own() {
        let text = "aa bb\ncc";
        let l = TextLayout::new(text, 3.0, mono);
        assert_eq!(l.lines(), [0..3, 3..5, 6..8]);
        assert_eq!(l.line_of(2), 0);
        assert_eq!(l.line_of(3), 1);
        assert_eq!(l.line_of(5), 1, "the end of a line before a break");
        assert_eq!(l.line_of(6), 2);
        assert_eq!(l.line_of(8), 2);
        assert_eq!(l.x_of(text, 3, mono), 0.0);
        assert_eq!(l.x_of(text, 5, mono), 2.0);
    }

    #[test]
    fn a_click_lands_on_the_nearest_boundary_and_stops_before_a_soft_end() {
        let text = "aa bb cc";
        let l = TextLayout::new(text, 5.0, mono);
        assert_eq!(l.lines(), [0..6, 6..8]);
        assert_eq!(l.offset_at(text, 1, 0.4, mono), 6);
        assert_eq!(l.offset_at(text, 1, 0.6, mono), 7);
        assert_eq!(l.offset_at(text, 1, 99.0, mono), 8, "the last line may end");
        // Line 0 soft-wraps: far right stops before its last space.
        assert_eq!(l.offset_at(text, 0, 99.0, mono), 5);
        assert_eq!(l.offset_at(text, 0, -3.0, mono), 0);
        // Past the last line is the last line.
        assert_eq!(l.offset_at(text, 7, 1.0, mono), 7);
    }

    #[test]
    fn a_click_on_multibyte_text_gives_a_char_boundary() {
        let text = "日本語";
        let l = TextLayout::new(text, 9.0, mono);
        for x in [0.0, 0.4, 0.6, 1.5, 2.2, 9.0] {
            let at = l.offset_at(text, 0, x, mono);
            assert!(text.is_char_boundary(at), "x {x} gave {at}");
        }
        assert_eq!(l.offset_at(text, 0, 1.2, mono), 3);
    }

    #[test]
    fn up_and_down_keep_the_column_and_clamp_at_the_ends() {
        let text = "abcdef\nab\nabcdef";
        let l = TextLayout::new(text, 99.0, mono);
        // From column 5 of line 0, down lands at the end of the short line,
        // and a sticky x of 5 comes back to column 5 on line 2.
        let down = l.vertical(text, 5, true, 5.0, mono);
        assert_eq!(down, 9);
        assert_eq!(l.vertical(text, down, true, 5.0, mono), 15);
        assert_eq!(l.vertical(text, 15, false, 5.0, mono), 9);
        assert_eq!(l.vertical(text, 9, false, 5.0, mono), 5);
        // Up on the first line goes to the start, Down on the last to the end.
        assert_eq!(l.vertical(text, 3, false, 3.0, mono), 0);
        assert_eq!(l.vertical(text, 12, true, 5.0, mono), text.len());
    }

    #[test]
    fn vertical_moves_follow_soft_wrapped_lines() {
        let text = "aa bb cc";
        let l = TextLayout::new(text, 5.0, mono);
        assert_eq!(l.vertical(text, 1, true, 1.0, mono), 7);
        assert_eq!(l.vertical(text, 7, false, 1.0, mono), 1);
    }
}
