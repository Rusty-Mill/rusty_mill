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

// Block recursion in the pinned walker costs substantially more stack than
// inline recursion. Count possible containers across lines (lists may nest
// across line breaks), before the walker runs, not just while projecting.
fn containers(source: &str) -> usize {
    let bytes = source.as_bytes();
    source
        .match_indices(['>', '-', '+', '*', '.', ')'])
        .filter(|&(at, marker)| {
            if marker == ">" {
                return true;
            }
            let ordered = matches!(marker, "." | ")");
            let starts = if ordered {
                at > 0 && bytes[at - 1].is_ascii_digit()
            } else {
                at == 0 || bytes[at - 1].is_ascii_whitespace()
            };
            starts && bytes.get(at + 1).is_none_or(u8::is_ascii_whitespace)
        })
        .count()
}

// Count markers even inside literals and reject YAML anchors before alias
// expansion. Header values are never rendered.
fn admitted(source: &str) -> bool {
    source.len() <= MAX_BYTES
        && source.lines().count() <= 256
        && containers(source) <= MAX_DEPTH
        && source
            .matches(['>', '*', '_', '~', '[', '-', '+', '.', ')', '{'])
            .count()
            <= 128
        && source.matches('|').count() <= 512
        && !source
            .strip_prefix("---\n")
            .and_then(|s| s.split_once("\n---"))
            .is_some_and(|(header, _)| {
                header.contains('&') || header.matches(['[', '{', ':', '-']).count() > 24
            })
}

pub(super) fn project(path: &str, source: &str) -> Vec<Block> {
    if path.len() > 1024 || !admitted(source) {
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
