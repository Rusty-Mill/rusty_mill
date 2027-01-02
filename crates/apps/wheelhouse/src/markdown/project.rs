//! Only this adapter knows Nexus types. No links, HTML or embeds become actions.
use nexus_markdown::{
    Annotation, AnnotationType, BlockId, BlockType as Kind, Document, MarkdownParser, ParseOptions,
    PropertyValue,
};
use rusty_ui::{Block, Span, Style};
use std::collections::HashSet;

pub(super) const MAX_BYTES: usize = 8192;
const MAX_DEPTH: usize = 16;
const LIMIT: &str = "Preview limit exceeded";

fn plain(text: &str) -> Span {
    Span::new(text, Style::default())
}
pub(super) fn message(text: &str) -> Block {
    Block::Paragraph(vec![plain(text)])
}

// Bound the pinned walker's recursion before it builds a tree. A new block
// must repeat its quote ancestors and indent at least two columns per
// continuing list item. Count just this prefix, not siblings or prose. Tabs
// cost at most four columns. Overestimate inside code rather than parse it.
fn shallow_prefix(line: &str) -> bool {
    let mut rest = line.trim_start_matches('\u{feff}');
    let mut depth = 0;
    loop {
        let start = rest.trim_start_matches([' ', '\t']);
        let digits = start.trim_start_matches(|c: char| c.is_ascii_digit());
        let after = if let Some(tail) = start.strip_prefix('>') {
            tail
        } else {
            let tail = if digits.len() == start.len() {
                start.strip_prefix(['-', '+', '*'])
            } else {
                digits.strip_prefix(['.', ')'])
            };
            let Some(tail) = tail else { return true };
            if !tail.is_empty() && !tail.starts_with([' ', '\t']) {
                return true;
            }
            tail
        };
        let indent: usize = rest[..rest.len() - start.len()]
            .bytes()
            .map(|b| if b == b'\t' { 4 } else { 1 })
            .sum();
        depth += 1 + indent / 2;
        if depth > MAX_DEPTH {
            return false;
        }
        rest = after.strip_prefix(' ').unwrap_or(after);
    }
}

fn admitted(source: &str) -> bool {
    // Match Nexus's header split, including a body starting on the closing
    // delimiter line. Reject YAML anchors before alias expansion.
    let mut body = source;
    if let Some((header, tail)) = source
        .strip_prefix("---\n")
        .and_then(|s| s.split_once("\n---"))
    {
        if header.contains('&') || header.matches(['[', '{', ':', '-']).count() > 24 {
            return false;
        }
        body = tail;
    }
    // Comrak pads even pipe-free rows to the header width. Across all
    // possible tables the widest candidate times all lines bounds the cells.
    let lines = source.lines().count();
    let columns = source
        .lines()
        .map(|line| line.matches('|').count() + 1)
        .max()
        .unwrap_or(0);
    lines <= 256
        && columns * lines <= 4096
        && body.lines().all(shallow_prefix)
        && body.matches(['*', '_', '~', '[', '{']).count() <= 128
        && body.matches('|').count() <= 512
}

pub(super) fn project(path: &str, source: &str) -> Vec<Block> {
    if path.len() > 1024 || source.len() > MAX_BYTES {
        return vec![message(LIMIT)];
    }
    // Use the same logical lines for budgets, frontmatter, Comrak and fallback.
    let normalized = source.replace("\r\n", "\n").replace('\r', "\n");
    let source = normalized.as_str();
    if !admitted(source) {
        return vec![message(LIMIT)];
    }
    let parser = MarkdownParser::new(ParseOptions {
        file_path: path.into(),
        ..Default::default()
    });
    let Ok(doc) = parser.parse(source) else {
        return vec![
            message("Cannot parse Markdown. Showing source:"),
            Block::Code(source.lines().map(String::from).collect()),
        ];
    };
    let mut page = Projection {
        doc: &doc,
        seen: HashSet::new(),
        blocks: Vec::new(),
    };
    for &root in doc.root_blocks() {
        if page.visit(root, 0, "").is_none() {
            return vec![message(LIMIT)];
        }
    }
    if page.blocks.is_empty() {
        page.blocks.push(message("Empty document"));
    }
    page.blocks
}

struct Projection<'a> {
    doc: &'a Document,
    seen: HashSet<BlockId>,
    blocks: Vec<Block>,
}

impl<'a> Projection<'a> {
    fn take(&mut self, id: BlockId) -> Option<&'a nexus_markdown::Block> {
        if self.seen.len() >= 256 || !self.seen.insert(id) {
            return None;
        }
        self.doc.get(id)
    }

    fn visit(&mut self, id: BlockId, depth: usize, quote: &str) -> Option<()> {
        if depth > MAX_DEPTH {
            return None;
        }
        let b = self.take(id)?;
        let mut prefix = quote.to_owned();
        let mut child_quote = quote.to_owned();
        match &b.ty {
            Kind::Quote | Kind::Callout { .. } => {
                child_quote.push_str("> ");
                prefix.clone_from(&child_quote);
                if let Kind::Callout { alert_type, .. } = &b.ty {
                    prefix.push_str(&format!("[{alert_type}] "));
                }
            }
            Kind::BulletList { indent_level } | Kind::NumberedList { indent_level, .. } => {
                prefix.push_str(&"  ".repeat(usize::from(*indent_level)));
                if let Kind::NumberedList { number, .. } = b.ty {
                    prefix.push_str(&format!("{number}. "));
                } else {
                    prefix.push_str("- ");
                }
                if let Some(PropertyValue::Boolean(done)) =
                    b.properties.attributes.get("task.completed")
                {
                    prefix.push_str(if *done { "[x] " } else { "[ ] " });
                }
            }
            _ => {}
        }
        let text = || {
            let mut runs = spans(&b.content, &b.annotations);
            if !prefix.is_empty() {
                runs.insert(0, plain(&prefix));
            }
            runs
        };
        match &b.ty {
            Kind::Heading { level } => self.blocks.push(Block::Heading(*level, text())),
            Kind::Divider => self.blocks.push(Block::Rule),
            Kind::CodeBlock { .. } => self
                .blocks
                .push(Block::Code(b.content.lines().map(String::from).collect())),
            Kind::Table { .. } => return self.table(&b.children),
            Kind::Quote if b.content.is_empty() => (),
            Kind::Image { alt_text, .. } => self
                .blocks
                .push(message(&format!("{prefix}[Image: {alt_text}]"))),
            Kind::Embed { .. } => self.blocks.push(message(&format!("{prefix}[Embed]"))),
            Kind::DatabaseView { .. } => self
                .blocks
                .push(message(&format!("{prefix}[Database view]"))),
            _ if prefix.is_empty() && b.content.is_empty() => {
                self.blocks.push(message("[Unsupported block]"))
            }
            _ => self.blocks.push(Block::Paragraph(text())),
        }
        for &child in &b.children {
            self.visit(child, depth + 1, &child_quote)?;
        }
        Some(())
    }

    fn table(&mut self, ids: &[BlockId]) -> Option<()> {
        let mut rows = Vec::new();
        for &id in ids {
            let Kind::TableRow { cells } = &self.take(id)?.ty else {
                return None;
            };
            rows.push(cells);
        }
        let columns = rows.first()?.len();
        if !(1..=12).contains(&columns) || rows.iter().any(|r| r.len() > columns) {
            self.blocks
                .extend(rows.iter().map(|row| message(&row.join(" | "))));
        } else {
            // The SDK leaves missing trailing cells empty.
            let mut rows = rows
                .into_iter()
                .map(|r| r.iter().map(|s| vec![plain(s)]).collect());
            self.blocks.push(Block::Table {
                header: rows.next()?,
                rows: rows.collect(),
            });
        }
        Some(())
    }
}

fn spans(text: &str, annotations: &[Annotation]) -> Vec<Span> {
    let mut cuts = vec![0, text.len()];
    let valid: Vec<_> = annotations
        .iter()
        .filter(|a| !a.is_empty() && text.get(a.start..a.end).is_some())
        .collect();
    for a in &valid {
        cuts.extend([a.start, a.end]);
    }
    cuts.sort_unstable();
    cuts.dedup();
    let mut runs: Vec<Span> = Vec::new();
    for pair in cuts.windows(2) {
        let mut style = Style::default();
        for a in &valid {
            if !(a.start..a.end).contains(&pair[0]) {
                continue;
            }
            match a.ty {
                AnnotationType::Bold => style.bold = true,
                AnnotationType::Italic => style.italic = true,
                AnnotationType::Code => style.code = true,
                _ => {}
            }
        }
        let part = &text[pair[0]..pair[1]];
        if let Some(last) = runs.last_mut().filter(|r| r.style == style) {
            last.text.push_str(part);
        } else {
            runs.push(Span::new(part, style));
        }
    }
    runs
}

#[test]
fn broken_byte_offsets_cannot_style_or_remove_text() {
    let invalid = |start, end| Annotation {
        start,
        end,
        ty: AnnotationType::Bold,
    };
    assert_eq!(
        spans("é!", &[invalid(1, 2), invalid(0, 4), invalid(2, 0)]),
        [plain("é!")]
    );
}

#[test]
fn short_table_rows_can_expand_to_the_full_header_width() {
    let header = "a|".repeat(64);
    let divider = "-|".repeat(64);
    let src = format!("{header}\n{divider}\n{}", "x\n".repeat(200));
    assert!(
        !admitted(&src),
        "a low pipe count does not bound padded cells"
    );
    assert_eq!(project("p.md", &src.replace('\n', "\r")), [message(LIMIT)]);
}

#[test]
fn nested_containers_are_refused_before_the_recursive_walker() {
    for source in [
        "> ".repeat(17),
        "- ".repeat(17),
        "1) ".repeat(17),
        ">- ".repeat(10),
        (0..17)
            .map(|n| format!("{}- item\n", "  ".repeat(n)))
            .collect(),
        format!("\u{feff}{}deep", ">".repeat(80)),
        format!("---\ntitle: Header\n---{}deep", ">".repeat(80)),
    ] {
        assert!(!admitted(&source));
    }
}
