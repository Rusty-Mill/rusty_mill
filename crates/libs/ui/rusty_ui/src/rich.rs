//! Rich text, first slice (card #1867): styled spans wrapped into lines.
//! Pure layout over an injected width measure, so it needs no font and the
//! caller decides what a width is. Blocks, tables, code and inline images
//! come in later slices. Lines break at spaces; a word wider than the line
//! is split at character boundaries; a span's style follows its text.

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

/// Wrap `spans` to `width`, measuring each piece with `measure`. Each line
/// holds spans whose text is merged where neighbours share a style; the
/// space a break replaces is dropped, and an empty input gives no lines.
pub fn wrap(spans: &[Span], width: f32, measure: impl Fn(&str, Style) -> f32) -> Vec<Vec<Span>> {
    let mut lines: Vec<Vec<Span>> = Vec::new();
    let mut line: Vec<Span> = Vec::new();
    let mut used = 0.0;
    for span in spans {
        for piece in pieces(&span.text) {
            let w = measure(piece, span.style);
            let is_space = piece.starts_with(' ');
            if used + w > width && !line.is_empty() {
                lines.push(trimmed(std::mem::take(&mut line)));
                used = 0.0;
                if is_space {
                    continue;
                }
            }
            if w > width && !is_space {
                for part in split_to_fit(piece, width, |s| measure(s, span.style)) {
                    let pw = measure(part, span.style);
                    if used + pw > width && !line.is_empty() {
                        lines.push(trimmed(std::mem::take(&mut line)));
                        used = 0.0;
                    }
                    push(&mut line, part, span.style);
                    used += pw;
                }
                continue;
            }
            push(&mut line, piece, span.style);
            used += w;
        }
    }
    if !line.is_empty() {
        lines.push(trimmed(line));
    }
    lines
}

/// Words and the runs of spaces between them, in order.
fn pieces(text: &str) -> impl Iterator<Item = &str> {
    let mut rest = text;
    std::iter::from_fn(move || {
        let first = rest.chars().next()?;
        let n = rest
            .find(|c: char| (c == ' ') != (first == ' '))
            .unwrap_or(rest.len());
        let (head, tail) = rest.split_at(n);
        rest = tail;
        Some(head)
    })
}

/// `word` cut into chunks that each fit `width` (one character at least).
fn split_to_fit(word: &str, width: f32, measure: impl Fn(&str) -> f32) -> Vec<&str> {
    let mut parts = Vec::new();
    let mut start = 0;
    for (i, c) in word.char_indices() {
        let end = i + c.len_utf8();
        if i > start && measure(&word[start..end]) > width {
            parts.push(&word[start..i]);
            start = i;
        }
    }
    parts.push(&word[start..]);
    parts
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
    fn multibyte_text_splits_on_character_boundaries() {
        let lines = wrap(&plain("é😀é😀"), 2.0, m);
        assert_eq!(texts(&lines), ["é😀", "é😀"]);
    }
}
