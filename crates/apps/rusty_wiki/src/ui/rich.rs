//! Pure wiki views shared with the headless rendering tests.

use rusty_render::{Node, UiText};
use rusty_ui::{blocks, Block, Skin, Span, Style};

// Wiki-only, line-oriented subset. Never load links or interpret HTML.
fn markdown(source: &str) -> Vec<Block> {
    let mut lines = source.lines();
    let mut doc = Vec::new();
    while let Some(line) = lines.next() {
        if line.starts_with("```") {
            let code = lines
                .by_ref()
                .take_while(|s| s.trim_end() != "```")
                .map(str::to_owned)
                .collect();
            doc.push(Block::Code(code));
        } else if line.trim() == "---" {
            doc.push(Block::Rule);
        } else if !line.trim().is_empty() {
            let title = line.trim_start_matches('#');
            let level = line.len() - title.len();
            if (1..=6).contains(&level) && title.starts_with(' ') {
                doc.push(Block::Heading(level as u8, spans(title.trim_start())));
            } else {
                doc.push(Block::Paragraph(spans(line)));
            }
        }
    }
    doc
}

fn spans(mut line: &str) -> Vec<Span> {
    let mut runs = Vec::new();
    let mut start = 0;
    while let Some(i) = line[start..].find(['*', '`']).map(|n| start + n) {
        let rest = &line[i..];
        let marker = if rest.starts_with("**") {
            "**"
        } else {
            &rest[..1]
        };
        let after = &rest[marker.len()..];
        let Some((text, tail)) = after.split_once(marker).filter(|(s, _)| !s.is_empty()) else {
            start = i + marker.len();
            continue;
        };
        if i > 0 {
            runs.push(Span::new(&line[..i], Style::default()));
        }
        let style = Style {
            bold: marker == "**",
            italic: marker == "*",
            code: marker == "`",
        };
        runs.push(Span::new(text, style));
        line = tail;
        start = 0;
    }
    if !line.is_empty() {
        runs.push(Span::new(line, Style::default()));
    }
    runs
}

/// Mount output is literal, even if a path contains Markdown punctuation.
pub fn mount_log(
    skin: Skin,
    font: &UiText,
    width: f32,
    lines: impl Iterator<Item = String>,
) -> Node {
    // Preserve the distinguishing suffix inside the SDK's padded code block.
    let room = (width - skin.px(16.0)).max(0.0);
    let lines = lines
        .map(|s| font.fit_tail(&s, rusty_render::Weight::Mono, skin.px(13.0), room))
        .collect();
    blocks(skin, font, width, &[Block::Code(lines)])
}

struct Layout {
    width: f32,
    scale: f32,
    document: Node,
    extent: f32,
}

/// Parsed on edits; measured only when the document or pane geometry changes.
#[derive(Default)]
pub struct Preview {
    source: String,
    content: Vec<Block>,
    offset: f32,
    layout: Option<Layout>,
}

impl Preview {
    /// Replace the preview from the current buffer without touching its scroll position.
    pub fn update(&mut self, source: &str) {
        // This preview lays out the whole document. Bound the work per key;
        // the editor and save path always keep the complete source.
        let source = if source.len() > 64 * 1024 || source.lines().take(1001).count() > 1000 {
            "Preview unavailable above 64 KiB or 1,000 lines."
        } else {
            source
        };
        if source != self.source {
            source.clone_into(&mut self.source);
            self.content = markdown(source);
            self.layout = None;
        }
    }

    /// Apply a wheel delta in device pixels; the next layout clamps the bottom.
    pub fn scroll(&mut self, dy: f32) {
        if dy.is_finite() {
            self.offset = (self.offset + dy).max(0.0);
        }
    }

    /// A clipped, independently scrollable pane for the editor.
    pub fn node(
        &mut self,
        skin: Skin,
        font: &UiText,
        id: rusty_render::Id,
        width: f32,
        height: f32,
    ) -> Node {
        if self
            .layout
            .as_ref()
            .is_some_and(|layout| layout.width != width || layout.scale != skin.scale)
        {
            self.layout = None;
        }
        let layout = self.layout.get_or_insert_with(|| {
            let document = blocks(skin, font, width, &self.content);
            // Measure the natural column once per reflow, outside the scroll clip.
            let probe = Node::column().child(document.clone().id(id));
            let bounds = rusty_render::Rect {
                x: 0.0,
                y: 0.0,
                w: width,
                h: height,
            };
            let frame = rusty_render::compose(&probe, bounds, font);
            let extent = frame.hits.first().map_or(0.0, |hit| hit.rect.h);
            Layout {
                width,
                scale: skin.scale,
                document,
                extent,
            }
        });
        self.offset = self.offset.min((layout.extent - height).max(0.0));
        Node::column()
            .id(id)
            .width(width)
            .height(height)
            .scroll(self.offset)
            .child(layout.document.clone())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn oversized_pages_do_not_build_a_node_per_line() {
        let mut preview = Preview::default();
        preview.update(&"x\n".repeat(10000));
        assert_eq!(preview.content.len(), 1);
        preview.update("# Back");
        assert!(matches!(preview.content.as_slice(), [Block::Heading(1, _)]));
    }

    #[test]
    fn markdown_keeps_fences_literal_and_styles_runs() {
        let doc = markdown("## Notes\r\n\r\n**yes** *now* `ok` *open\r\n---\r\n```rs\r\n# raw\r\n");
        let [Block::Heading(2, _), Block::Paragraph(runs), Block::Rule, Block::Code(lines)] =
            doc.as_slice()
        else {
            panic!("{doc:?}")
        };
        assert!(runs[0].style.bold);
        assert!(runs[2].style.italic);
        assert!(runs[4].style.code);
        assert_eq!(runs[5].text, " *open");
        assert_eq!(lines, &["# raw"]);
    }

    fn pixels(node: Node, font: &mut UiText, width: usize, height: usize) -> u64 {
        use rusty_render::{compose, Pixmap, Rect};
        let bounds = Rect {
            x: 0.0,
            y: 0.0,
            w: width as f32,
            h: height as f32,
        };
        let mut image = Pixmap::new(width, height, 0xffffff);
        compose(&node, bounds, font).scene.paint(&mut image, font);
        image.fingerprint().2
    }

    #[test]
    fn preview_pixel_golden() {
        let chrome = rusty_render::Chrome::from_theme(&rusty_render::Theme::default());
        let mut font = UiText::embedded().expect("fonts");
        let mut preview = Preview::default();
        preview.update("# Draft\n**Bold** and *italic* with `code` that wraps onto another line.\n---\n```rs\nlet x = 42;\n```");
        let pane = preview.node(Skin::new(&chrome, 1.0), &font, 5, 184.0, 150.0);
        assert_eq!(
            pixels(pane, &mut font, 184, 150),
            18_169_592_607_503_985_103
        );
    }

    #[test]
    fn log_pixel_golden() {
        let chrome = rusty_render::Chrome::from_theme(&rusty_render::Theme::default());
        let mut font = UiText::embedded().expect("fonts");
        let lines = ["**literal**".into(), "mount: /long/path/to/notes.db".into()];
        let log = mount_log(Skin::new(&chrome, 1.0), &font, 176.0, lines.into_iter());
        let root = Node::column().child(log);
        assert_eq!(pixels(root, &mut font, 176, 54), 15_359_512_541_979_398_235);
    }
}
