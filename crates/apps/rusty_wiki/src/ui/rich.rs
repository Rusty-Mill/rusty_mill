//! Pure wiki views shared with the headless rendering tests.

use rusty_render::{Node, UiText};
use rusty_ui::{blocks, Block, BlockLayout, Skin, Span, Style};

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
                doc.push(Block::Paragraph(paragraph(line)));
            }
        }
    }
    doc
}

// Flat, single-line markers only. Keep numbering as written.
fn paragraph(line: &str) -> Vec<Span> {
    if let Some(quote) = line.strip_prefix("> ") {
        let mut runs = spans(quote);
        for run in &mut runs {
            if !run.style.code {
                run.style.italic = true;
            }
        }
        return runs;
    }
    let Some((marker, text)) = line.split_once(' ') else {
        return spans(line);
    };
    let label = match marker {
        "-" | "*" | "+" => "• ",
        _ if marker
            .strip_suffix('.')
            .is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit())) =>
        {
            &line[..=marker.len()]
        }
        _ => return spans(line),
    };
    let mut runs = vec![Span::new(
        label,
        Style {
            bold: true,
            ..Style::default()
        },
    )];
    runs.extend(spans(text));
    runs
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
    chrome: rusty_render::Chrome,
    positions: Vec<(f32, BlockLayout)>,
    extent: f32,
}

/// Parsed on edits; measured only when the document or pane geometry changes.
#[derive(Default)]
pub struct Preview {
    source: String,
    content: Vec<Block>,
    // The last *laid out* content, even if multiple keys arrive before paint.
    previous: Option<Vec<Block>>,
    offset: f32,
    layout: Option<Layout>,
    #[cfg(test)]
    measured: usize,
}

impl Preview {
    /// Replace the preview from the current buffer without touching its scroll position.
    pub fn update(&mut self, source: &str) {
        // Bound the parsing work per edit and the retained row cache;
        // the editor and save path always keep the complete source.
        let source = if source.len() > 64 * 1024 || source.lines().take(1001).count() > 1000 {
            "Preview unavailable above 64 KiB or 1,000 lines."
        } else {
            source
        };
        if source != self.source {
            source.clone_into(&mut self.source);
            let old = std::mem::replace(&mut self.content, markdown(source));
            if self.layout.is_some() && self.previous.is_none() {
                self.previous = Some(old);
            }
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
        if self.layout.as_ref().is_some_and(|layout| {
            layout.width != width || layout.scale != skin.scale || layout.chrome != *skin.chrome
        }) {
            self.layout = None;
        }
        if self.layout.is_none() {
            self.previous = Some(Vec::new());
        }
        let layout = self.layout.get_or_insert_with(|| Layout {
            width,
            scale: skin.scale,
            chrome: *skin.chrome,
            positions: Vec::new(),
            extent: 0.0,
        });
        if let Some(old) = self.previous.take() {
            // Compare parsed blocks, not lines: changing a fence can change the
            // meaning of many unchanged lines. Reuse both sides of an edit.
            let new = &self.content;
            let prefix = old.iter().zip(new).take_while(|(a, b)| a == b).count();
            let suffix = old[prefix..]
                .iter()
                .rev()
                .zip(new[prefix..].iter().rev())
                .take_while(|(a, b)| a == b)
                .count();
            let changed = new[prefix..new.len() - suffix].iter().map(|block| {
                #[cfg(test)]
                {
                    self.measured += 1;
                }
                (0.0, BlockLayout::new(skin, font, width, block))
            });
            layout.positions.splice(prefix..old.len() - suffix, changed);
            layout.extent = 0.0;
            for (i, (top, block)) in layout.positions.iter_mut().enumerate() {
                *top = if i == 0 {
                    0.0
                } else {
                    layout.extent + BlockLayout::gap(skin)
                };
                layout.extent = *top + block.height();
            }
        }
        self.offset = self.offset.min((layout.extent - height).max(0.0));
        let bottom = self.offset + height;
        // Include the nearest neighbour on each side for text overhang.
        let positions = &layout.positions;
        let first = positions
            .partition_point(|(y, block)| *y + block.height() <= self.offset)
            .saturating_sub(1);
        let end = (positions.partition_point(|(y, _)| *y < bottom) + 1).min(positions.len());
        let window = &positions[first..end];
        let origin = window.first().map_or(0.0, |(y, _)| *y);
        let visible = window
            .iter()
            .map(|(y, block)| block.slice(self.offset - y, bottom - y));
        Node::column()
            .id(id)
            .width(width)
            .height(height)
            .scroll(self.offset - origin)
            .gap(BlockLayout::gap(skin))
            .children(visible)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn flat_lists_and_quotes_keep_inline_styles_and_fences_literal() {
        let doc = markdown("* **task**\n12. next\n> note `here`\n```\n- raw\n```\n1.2");
        let [Block::Paragraph(item), Block::Paragraph(numbered), Block::Paragraph(quote), Block::Code(lines), Block::Paragraph(decimal)] =
            doc.as_slice()
        else {
            panic!("{doc:?}")
        };
        assert_eq!(item[0].text, "• ");
        assert!(item[1].style.bold);
        assert_eq!(numbered[0].text, "12. ");
        assert!(numbered[0].style.bold);
        assert!(quote[0].style.italic && quote[1].style.code);
        assert_eq!(lines, &["- raw"]);
        assert_eq!(decimal[0].text, "1.2");
    }

    #[test]
    fn edits_reflow_only_changed_blocks_and_resize_invalidates() {
        let chrome = rusty_render::Chrome::from_theme(&rusty_render::Theme::default());
        let font = UiText::embedded().expect("fonts");
        let skin = Skin::new(&chrome, 1.0);
        let mut preview = Preview::default();
        let mut draw = |source, width| {
            preview.update(source);
            preview.node(skin, &font, 5, width, 80.0);
            std::mem::take(&mut preview.measured)
        };
        assert_eq!(draw("a\nb\nc", 120.0), 3);
        assert_eq!(draw("a\nb\nc", 120.0), 0);
        assert_eq!(draw("a\nB\nc", 120.0), 1);
        assert_eq!(draw("a\nc", 120.0), 0);
        assert_eq!(draw("a\nb\nc", 120.0), 1);
        assert_eq!(draw("a\nb\nc", 160.0), 3);
    }

    #[test]
    fn redraw_only_materializes_visible_rows() {
        let chrome = rusty_render::Chrome::from_theme(&rusty_render::Theme::default());
        let font = UiText::embedded().expect("fonts");
        let skin = Skin::new(&chrome, 1.0);
        let rows = "sentinel\n".repeat(998);
        for source in [
            rows.clone(),
            format!("```\n{rows}```"),
            "sentinel ".repeat(3000),
        ] {
            let mut preview = Preview::default();
            preview.update(&source);
            for dy in [0.0, 9000.0, 0.0, 1e6] {
                preview.scroll(dy);
                // At 80px only one sentinel fits per row, including the
                // wrapped paragraph. Allow guard rows for glyph overhang.
                let pane = preview.node(skin, &font, 5, 80.0, 80.0);
                // Inspect the actual tree *before* compose clips invisible items.
                let count = format!("{pane:?}").matches("sentinel").count();
                assert!((1..=12).contains(&count), "{count} words in an 80px pane");
            }
        }
    }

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
    fn clipped_preview_matches_full_layout_after_batched_edits_and_scroll() {
        let chrome = rusty_render::Chrome::from_theme(&rusty_render::Theme::default());
        let mut font = UiText::embedded().expect("fonts");
        let mut preview = Preview::default();
        let source = format!(
            "# Draft\n---\n- **task**\n> quote\n{}\n```\n{}```\nEnd",
            "word ".repeat(40),
            "code\n".repeat(20)
        );
        for scale in [1.0, 1.5] {
            let skin = Skin::new(&chrome, scale);
            preview.update("# Draft\nold\nEnd");
            preview.node(skin, &font, 5, 144.0, 73.0);
            preview.update("```\nold\nEnd");
            preview.update(&source);
            for offset in [0.0, 30.0, 70.0, 169.0, 352.0, 538.0, 1e5] {
                preview.offset = offset;
                let pane = preview.node(skin, &font, 5, 144.0, 73.0);
                let full = Node::column().scroll(preview.offset).child(blocks(
                    skin,
                    &font,
                    144.0,
                    &markdown(&source),
                ));
                assert_eq!(
                    pixels(pane, &mut font, 144, 73),
                    pixels(full, &mut font, 144, 73),
                    "{scale}x at {offset}"
                );
            }
        }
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
