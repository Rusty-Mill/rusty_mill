//! Rich text, first slice (card #1867): styled spans wrapped into lines.
//! Pure layout over an injected width measure, so it needs no font and the
//! caller decides what a width is. Blocks, tables, code and inline images
//! come in later slices. Lines break at spaces; a word wider than the line
//! is split at character boundaries; a span's style follows its text.
//!
//! Spans are first coalesced where neighbours share a style, so the way the
//! caller cut the text into spans never changes the wrap, and a word that
//! crosses a style change stays one word. A line's width is the sum of
//! `measure` over its coalesced runs, the very runs that are emitted, so a
//! measure with kerning or shaping need not be additive; it should only never
//! shrink when text is added to a run.

/// How a run of text is drawn.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Style {
    pub bold: bool,
    pub italic: bool,
    pub code: bool,
}

/// A run of text in one style.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Span {
    pub text: String,
    pub style: Style,
}

impl Span {
    pub fn new(text: &str, style: Style) -> Self {
        Self {
            text: text.to_owned(),
            style,
        }
    }
}

/// Wrap `spans` to `width`, measuring each style run of a line as emitted
/// with `measure`. Empty input, whitespace-only input and lines left empty
/// give no line; spaces at a line's end are dropped, and so are the spaces a
/// wrap falls on. A character always fits an empty line, so a zero width
/// gives one character per line. Leading spaces on the first line are
/// dropped if they would keep its first word or character from fitting. The
/// measure must be monotone: adding text to a run never shrinks its width.
/// This remeasures the line per word, so a very long line costs quadratic
/// time; [`wrap_additive`] is linear for an additive measure.
pub fn wrap(spans: &[Span], width: f32, measure: impl Fn(&str, Style) -> f32) -> Vec<Vec<Span>> {
    let fits = |line: &[Span]| line.iter().map(|s| measure(&s.text, s.style)).sum::<f32>() <= width;
    let mut out: Vec<Vec<Span>> = Vec::new();
    let mut line: Vec<Span> = Vec::new();
    for token in tokens(spans) {
        if token.space {
            // Spaces open only the first line; later they hang or are dropped.
            if !line.is_empty() || out.is_empty() {
                token.push_to(&mut line);
            }
            continue;
        }
        let mut joined = line.clone();
        token.push_to(&mut joined);
        if fits(&joined) {
            line = joined;
            continue;
        }
        // Leading spaces give way when they keep the word from fitting.
        let before = std::mem::take(&mut line);
        if has_text(&before) {
            finish(&mut out, before);
        }
        let mut alone = Vec::new();
        token.push_to(&mut alone);
        if fits(&alone) {
            line = alone;
            continue;
        }
        for (style, text) in &token.frags {
            for c in text.chars() {
                let mut joined = line.clone();
                push(&mut joined, c.encode_utf8(&mut [0; 4]), *style);
                if !fits(&joined) && has_text(&line) {
                    finish(&mut out, std::mem::take(&mut line));
                    joined = Vec::new();
                    push(&mut joined, c.encode_utf8(&mut [0; 4]), *style);
                }
                line = joined;
            }
        }
    }
    finish(&mut out, line);
    out
}

/// As [`wrap`], for a measure that is additive: the width of joined text is the
/// sum of its parts, so a line's width is the sum of its words' widths, each
/// measured once, and a long line costs linear time. With a measure that kerns
/// or shapes across a word or run boundary the lines could break differently
/// from [`wrap`]; use that instead.
pub fn wrap_additive(
    spans: &[Span],
    width: f32,
    measure: impl Fn(&str, Style) -> f32,
) -> Vec<Vec<Span>> {
    let mut out: Vec<Vec<Span>> = Vec::new();
    let mut line: Vec<Span> = Vec::new();
    // The width of `line`: the sum of its tokens' widths, never remeasured.
    let mut line_w = 0.0;
    for token in tokens(spans) {
        let token_w: f32 = token.frags.iter().map(|(st, t)| measure(t, *st)).sum();
        if token.space {
            // Spaces open only the first line; later they hang or are dropped.
            if !line.is_empty() || out.is_empty() {
                token.push_to(&mut line);
                line_w += token_w;
            }
            continue;
        }
        if line_w + token_w <= width {
            token.push_to(&mut line);
            line_w += token_w;
            continue;
        }
        // Leading spaces give way when they keep the word from fitting.
        let before = std::mem::take(&mut line);
        if has_text(&before) {
            finish(&mut out, before);
        }
        if token_w <= width {
            token.push_to(&mut line);
            line_w = token_w;
            continue;
        }
        line_w = 0.0;
        for (style, text) in &token.frags {
            for c in text.chars() {
                let mut buf = [0; 4];
                let s = c.encode_utf8(&mut buf);
                let adv = measure(s, *style);
                if line_w + adv > width && has_text(&line) {
                    finish(&mut out, std::mem::take(&mut line));
                    line_w = 0.0;
                }
                push(&mut line, s, *style);
                line_w += adv;
            }
        }
    }
    finish(&mut out, line);
    out
}

/// A word or a run of spaces, possibly across several styles.
struct Token {
    space: bool,
    frags: Vec<(Style, String)>,
}

impl Token {
    fn push_to(&self, line: &mut Vec<Span>) {
        for (style, text) in &self.frags {
            push(line, text, *style);
        }
    }
}

/// The words and space runs of `spans`, in order; a word crossing a style
/// change is one token.
fn tokens(spans: &[Span]) -> Vec<Token> {
    let mut out: Vec<Token> = Vec::new();
    for span in spans {
        for c in span.text.chars() {
            let space = c == ' ';
            if out.last().is_none_or(|t| t.space != space) {
                out.push(Token {
                    space,
                    frags: Vec::new(),
                });
            }
            let Some(token) = out.last_mut() else {
                continue;
            };
            match token.frags.last_mut() {
                Some((style, text)) if *style == span.style => text.push(c),
                _ => token.frags.push((span.style, c.to_string())),
            }
        }
    }
    out
}

/// Whether `line` holds anything but spaces.
fn has_text(line: &[Span]) -> bool {
    line.iter().any(|s| s.text.chars().any(|c| c != ' '))
}

/// Add `line`, without its end spaces, to `out` unless nothing is left.
fn finish(out: &mut Vec<Vec<Span>>, line: Vec<Span>) {
    let line = trimmed(line);
    if !line.is_empty() {
        out.push(line);
    }
}

/// `line` without the spaces at its end.
fn trimmed(mut line: Vec<Span>) -> Vec<Span> {
    while let Some(last) = line.last_mut() {
        last.text.truncate(last.text.trim_end_matches(' ').len());
        if !last.text.is_empty() {
            break;
        }
        line.pop();
    }
    line
}

fn push(line: &mut Vec<Span>, text: &str, style: Style) {
    match line.last_mut() {
        Some(last) if last.style == style => last.text.push_str(text),
        _ => line.push(Span::new(text, style)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// One unit per character, two for bold.
    fn m(s: &str, st: Style) -> f32 {
        s.chars().count() as f32 * if st.bold { 2.0 } else { 1.0 }
    }

    fn plain(t: &str) -> Vec<Span> {
        vec![Span::new(t, Style::default())]
    }

    fn texts(lines: &[Vec<Span>]) -> Vec<String> {
        lines
            .iter()
            .map(|l| l.iter().map(|s| s.text.as_str()).collect())
            .collect()
    }

    /// A run with a space inside kerns one unit tighter than its parts.
    fn kern(s: &str, st: Style) -> f32 {
        let tight = s.len() >= 3 && s.contains(' ') && !s.starts_with(' ');
        m(s, st) - if tight { 1.0 } else { 0.0 }
    }

    #[test]
    fn the_exact_wrap_honours_a_kerned_run_and_the_additive_one_sums_words() {
        let spans = plain("ab cd");
        assert_eq!(texts(&wrap(&spans, 4.0, kern)), ["ab cd"], "the run is 4");
        assert_eq!(texts(&wrap_additive(&spans, 4.0, kern)), ["ab", "cd"]);
    }

    #[test]
    fn the_additive_wrap_matches_the_exact_one_for_an_additive_measure() {
        let bold = Style {
            bold: true,
            ..Style::default()
        };
        let spans = vec![
            Span::new("  ab cd", Style::default()),
            Span::new("efghij kl ", bold),
            Span::new("mnopqrstu  v", Style::default()),
        ];
        for width in [0.0, 1.0, 3.0, 5.0, 9.0, 99.0] {
            assert_eq!(
                wrap(&spans, width, m),
                wrap_additive(&spans, width, m),
                "{width}"
            );
        }
    }

    /// Wrapping one long line measures bytes linearly in its length (card #2027).
    #[test]
    fn additive_wrap_measures_bytes_linearly_in_the_line() {
        use std::cell::Cell;
        let total = Cell::new(0usize);
        let counted = |s: &str, st: Style| {
            total.set(total.get() + s.len());
            m(s, st)
        };
        let n = 20_000;
        for text in ["x".repeat(n), "ab ".repeat(n / 3)] {
            for width in [50.0, 1e9] {
                total.set(0);
                wrap_additive(&plain(&text), width, counted);
                assert!(total.get() <= 3 * n, "measured {} bytes", total.get());
            }
        }
    }

    #[test]
    fn words_wrap_at_spaces_and_the_break_space_is_dropped() {
        let lines = wrap(&plain("aa bb cc dd"), 5.0, m);
        assert_eq!(texts(&lines), ["aa bb", "cc dd"]);
    }

    #[test]
    fn a_word_wider_than_the_line_splits_by_character() {
        let lines = wrap(&plain("abcdefg"), 3.0, m);
        assert_eq!(texts(&lines), ["abc", "def", "g"]);
        let lines = wrap(&plain("ab abcdefg"), 4.0, m);
        assert_eq!(texts(&lines), ["ab", "abcd", "efg"]);
    }

    #[test]
    fn style_follows_its_text_across_a_wrap_and_neighbours_merge() {
        let bold = Style {
            bold: true,
            ..Style::default()
        };
        let spans = vec![
            Span::new("ab ", Style::default()),
            Span::new("cd", bold),
            Span::new(" ef", Style::default()),
        ];
        let lines = wrap(&spans, 8.0, m);
        assert_eq!(texts(&lines), ["ab cd", "ef"]);
        assert_eq!(lines[0][0], Span::new("ab ", Style::default()));
        assert_eq!(lines[0][1], Span::new("cd", bold));
        let merged = wrap(&[Span::new("a", bold), Span::new("b", bold)], 9.0, m);
        assert_eq!(merged, vec![vec![Span::new("ab", bold)]]);
    }

    #[test]
    fn empty_and_zero_width_input_do_not_loop_or_panic() {
        assert!(wrap(&[], 10.0, m).is_empty());
        assert!(wrap(&plain(""), 10.0, m).is_empty());
        let lines = wrap(&plain("abc"), 0.0, m);
        assert_eq!(
            texts(&lines),
            ["a", "b", "c"],
            "one character per line at least"
        );
    }

    #[test]
    fn how_the_text_is_cut_into_spans_never_changes_the_wrap() {
        let st = Style::default();
        let one = wrap(&plain("abcdef gh"), 3.0, m);
        let cut = wrap(
            &[
                Span::new("a", st),
                Span::new("bcdef", st),
                Span::new(" g", st),
                Span::new("h", st),
            ],
            3.0,
            m,
        );
        assert_eq!(cut, one);
    }

    #[test]
    fn a_word_split_over_spans_wraps_like_the_same_text_in_one_span() {
        let st = Style::default();
        let cut = wrap(&[Span::new("a he", st), Span::new("llo", st)], 5.0, m);
        assert_eq!(texts(&cut), ["a", "hello"]);
        assert_eq!(cut, wrap(&plain("a hello"), 5.0, m));
    }

    #[test]
    fn a_word_across_a_style_change_stays_together() {
        let bold = Style {
            bold: true,
            ..Style::default()
        };
        let spans = vec![
            Span::new("x ", Style::default()),
            Span::new("ab", bold),
            Span::new("cd", Style::default()),
        ];
        // "x " + "ab"(4) + "cd"(2) = 8 > 7: the word moves down whole.
        let lines = wrap(&spans, 7.0, m);
        assert_eq!(texts(&lines), ["x", "abcd"]);
        assert_eq!(
            lines[1],
            vec![Span::new("ab", bold), Span::new("cd", Style::default())]
        );
    }

    #[test]
    fn a_measure_that_is_not_additive_still_keeps_lines_within_the_width() {
        // Each run costs one extra unit, as a shaper with side bearings might.
        let per_run = |s: &str, st: Style| m(s, st) + 1.0;
        let bold = Style {
            bold: true,
            ..Style::default()
        };
        let spans = vec![
            Span::new("ab ", Style::default()),
            Span::new("cd ef gh", bold),
            Span::new(" ij", Style::default()),
        ];
        for width in [6.0, 8.0, 12.0, 20.0] {
            for line in wrap(&spans, width, per_run) {
                let used: f32 = line.iter().map(|s| per_run(&s.text, s.style)).sum();
                let one_char = line.iter().map(|s| s.text.chars().count()).sum::<usize>() == 1;
                assert!(used <= width || one_char, "{used} > {width}: {line:?}");
            }
        }
    }

    #[test]
    fn whitespace_only_input_gives_no_line_and_a_wrap_drops_the_spaces_it_falls_on() {
        assert!(wrap(&plain("   "), 5.0, m).is_empty());
        assert!(
            wrap(
                &[
                    Span::new(" ", Style::default()),
                    Span::new("  ", Style::default())
                ],
                1.0,
                m
            )
            .is_empty()
        );
        assert_eq!(texts(&wrap(&plain("ab     cd"), 3.0, m)), ["ab", "cd"]);
        assert_eq!(
            texts(&wrap(&plain("  ab"), 9.0, m)),
            ["  ab"],
            "leading spaces open the first line"
        );
    }

    #[test]
    fn multibyte_text_splits_on_character_boundaries() {
        let lines = wrap(&plain("é😀é😀"), 2.0, m);
        assert_eq!(texts(&lines), ["é😀", "é😀"]);
    }
}
