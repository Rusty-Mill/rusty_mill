//! Rich text blocks (card #1867, slice 2): paragraphs, headings, rules and
//! code lines as a [`Node`] column, laid out for a given width. Spans are
//! wrapped with [`wrap`]. Bold is Medium (there is no bold face), italic is
//! the italic face, and code is the monospace face on a tinted chip (D1271,
//! D1277). Bold italic draws as bold.

use crate::{Skin, Span, Style, wrap};
use rusty_render::{Node, UiText, Weight};
use std::sync::Arc;

const BODY_PX: f32 = 13.0;
const HEADING_PX: [f32; 3] = [22.0, 18.0, 15.0];
const BLOCK_GAP: f32 = 10.0;
const LINE_GAP: f32 = 2.0;
const CHIP_RADIUS: f32 = 3.0;
const CODE_RADIUS: f32 = 6.0;
const CODE_PAD: f32 = 8.0;
const CELL_GAP: f32 = 12.0;
const ROW_GAP: f32 = 6.0;

/// One block of a document.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Block {
    Paragraph(Vec<Span>),
    /// A heading of `level` 1 to 3; deeper levels draw as 3, 0 as 1.
    Heading(u8, Vec<Span>),
    /// A horizontal rule.
    Rule,
    /// Code lines in the monospace face, not reflowed: a line wider than the
    /// block is cut with "…".
    Code(Vec<String>),
    /// An image, opaque `0xRRGGBB` pixels `width` per row, drawn at its own
    /// pixel size (the renderer does not scale bitmaps) and clipped to the
    /// block's width.
    Image {
        width: usize,
        pixels: Arc<[u32]>,
    },
    /// A table: `header` cells in Medium over a rule, then `rows`. The header
    /// sets the column count; a short row leaves cells empty, extra cells are
    /// dropped. Columns share the width equally and cells wrap inside them.
    Table {
        header: Vec<Vec<Span>>,
        rows: Vec<Vec<Vec<Span>>>,
    },
}

fn weight(style: Style, base: Weight) -> Weight {
    match style {
        Style { code: true, .. } => Weight::Mono,
        Style { bold: true, .. } => Weight::Medium,
        Style { italic: true, .. } => Weight::Italic,
        _ => base,
    }
}

fn heading_px(level: u8) -> f32 {
    let i = usize::from(level.max(1) - 1).min(HEADING_PX.len() - 1);
    HEADING_PX[i]
}

/// The blocks as a column `width` wide (device px); `skin.scale` scales type
/// and gaps. Wraps spans to `width` by measuring with `font`.
pub fn blocks(skin: Skin, font: &UiText, width: f32, blocks: &[Block]) -> Node {
    let s = skin.scale;
    Node::column()
        .width(width)
        .gap(BLOCK_GAP * s)
        .children(blocks.iter().map(|b| block(skin, font, width, b)))
}

fn block(skin: Skin, font: &UiText, width: f32, b: &Block) -> Node {
    let (c, s) = (skin.chrome, skin.scale);
    match b {
        Block::Paragraph(spans) => text_lines(skin, font, width, spans, BODY_PX, Weight::Regular),
        Block::Heading(level, spans) => {
            text_lines(skin, font, width, spans, heading_px(*level), Weight::Medium)
        }
        Block::Rule => Node::row().height(s).fill(c.line, 0.0),
        // No columns means nothing to draw: it must not reserve a pixel row
        // per buffer element (the renderer divides length by width).
        Block::Image { width: 0, .. } => Node::column().width(width),
        Block::Image { width: w, pixels } => Node::row()
            .width(width)
            .scroll(0.0)
            .child(Node::image(*w, pixels.clone())),
        Block::Table { header, rows } => table(skin, font, width, header, rows),
        Block::Code(lines) => {
            let (column, rows) = code_rows(skin, font, width, lines);
            column.children(rows)
        }
    }
}

fn code_rows(skin: Skin, font: &UiText, width: f32, lines: &[String]) -> (Node, Vec<Node>) {
    let (c, s) = (skin.chrome, skin.scale);
    // Padding gives way first, then the text: nothing leaves `width`.
    let pad = (CODE_PAD * s).min(width / 2.0);
    let room = width - 2.0 * pad;
    let cut = |l: &String| {
        let cut = font.fit(l, Weight::Mono, BODY_PX * s, room);
        let fits = font.width(&cut, Weight::Mono, BODY_PX * s) <= room;
        if fits { cut } else { String::new() }
    };
    let column = Node::column()
        .width(width)
        .pad(pad)
        .gap(LINE_GAP * s)
        .fill(c.sunk, CODE_RADIUS * s);
    let rows = lines
        .iter()
        .map(|l| Node::text(cut(l), Weight::Mono, BODY_PX * s, c.text))
        .collect();
    (column, rows)
}

fn table(
    skin: Skin,
    font: &UiText,
    width: f32,
    header: &[Vec<Span>],
    rows: &[Vec<Vec<Span>>],
) -> Node {
    let (c, s) = (skin.chrome, skin.scale);
    let n = header.len();
    if n == 0 {
        return Node::column().width(width);
    }
    let gap = (CELL_GAP * s).min(width / n as f32);
    let col = ((width - gap * (n - 1) as f32) / n as f32).max(0.0);
    let row = |cells: &[Vec<Span>], base: Weight| {
        Node::row().gap(gap).children((0..n).map(|i| {
            let cell = cells.get(i).map_or(&[][..], Vec::as_slice);
            // Clipped to the column: a glyph wider than a tiny column is cut,
            // never painted over its neighbour.
            Node::row()
                .width(col)
                .scroll(0.0)
                .child(text_lines(skin, font, col, cell, BODY_PX, base))
        }))
    };
    Node::column()
        .width(width)
        .gap(ROW_GAP * s)
        .child(row(header, Weight::Medium))
        .child(Node::row().height(s).fill(c.line, 0.0))
        .children(rows.iter().map(|r| row(r, Weight::Regular)))
}

/// Wrapped lines of styled spans: a column of rows of text runs.
fn text_lines(
    skin: Skin,
    font: &UiText,
    width: f32,
    spans: &[Span],
    px: f32,
    base: Weight,
) -> Node {
    Node::column()
        .gap(skin.px(LINE_GAP))
        .children(text_rows(skin, font, width, spans, px, base))
}

fn text_rows(
    skin: Skin,
    font: &UiText,
    width: f32,
    spans: &[Span],
    px: f32,
    base: Weight,
) -> Vec<Node> {
    let (c, s) = (skin.chrome, skin.scale);
    let measure = |t: &str, st: Style| font.width(t, weight(st, base), px * s);
    let run = |sp: &Span| {
        let node = Node::text(sp.text.as_str(), weight(sp.style, base), px * s, c.text);
        if sp.style.code {
            node.fill(c.sunk, CHIP_RADIUS * s)
        } else {
            node
        }
    };
    wrap(spans, width, measure)
        .iter()
        .map(|line| Node::row().children(line.iter().map(run)))
        .collect()
}

/// One reflowed rich block. Keep while width, skin, font and content are unchanged.
/// Text and code have uniform row heights; tables and images are atomic.
pub struct BlockLayout {
    column: Node,
    rows: Vec<Node>,
    pad: f32,
    gap: f32,
    step: f32,
    height: f32,
}

impl BlockLayout {
    /// Wrap once and measure only the first row with the renderer's font metrics.
    pub fn new(skin: Skin, font: &UiText, width: f32, content: &Block) -> Self {
        let gap = skin.px(LINE_GAP);
        let text = |spans: &[Span], px, weight| {
            (
                Node::column().gap(gap),
                text_rows(skin, font, width, spans, px, weight),
                0.0,
            )
        };
        let (column, rows, pad) = match content {
            Block::Paragraph(spans) => text(spans, BODY_PX, Weight::Regular),
            Block::Heading(level, spans) => text(spans, heading_px(*level), Weight::Medium),
            Block::Code(lines) => {
                let (column, rows) = code_rows(skin, font, width, lines);
                (column, rows, skin.px(CODE_PAD).min(width / 2.0))
            }
            _ => (Node::column(), vec![block(skin, font, width, content)], 0.0),
        };
        let row_h = rows.first().map_or(0.0, |row| {
            let probe = Node::column().child(row.clone().id(1));
            let bounds = rusty_render::Rect {
                x: 0.0,
                y: 0.0,
                w: width,
                h: 0.0,
            };
            rusty_render::compose(&probe, bounds, font)
                .hits
                .first()
                .map_or(0.0, |hit| hit.rect.h)
        });
        let height =
            2.0 * pad + rows.len() as f32 * row_h + rows.len().saturating_sub(1) as f32 * gap;
        Self {
            column: column.width(width),
            rows,
            pad,
            gap,
            step: row_h + gap,
            height,
        }
    }

    /// Full height in device pixels, excluding the inter-block gap.
    pub fn height(&self) -> f32 {
        self.height
    }

    /// Space between adjacent blocks, as in [`blocks`].
    pub fn gap(skin: Skin) -> f32 {
        skin.px(BLOCK_GAP)
    }

    /// Preserve full geometry but emit only the parent's clip (`top` to `bottom`
    /// relative to this block) plus a guard row for glyph overhang on each edge.
    pub fn slice(&self, top: f32, bottom: f32) -> Node {
        let index = |v: f32| (v as usize).min(self.rows.len());
        let first = index(((top - self.pad) / self.step).floor() - 1.0);
        let end = index(((bottom - self.pad) / self.step).ceil() + 1.0).max(first);
        let mut column = self.column.clone().height(self.height);
        if first > 0 {
            column = column.child(Node::row().height(first as f32 * self.step - self.gap));
        }
        column.children(self.rows[first..end].iter().cloned())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rusty_render::{Chrome, Frame, Item, Rect, Theme, compose};

    fn setup() -> (Chrome, UiText) {
        (
            Chrome::from_theme(&Theme::default()),
            UiText::embedded().expect("fonts"),
        )
    }

    fn laid(root: &Node, font: &UiText) -> Frame {
        compose(
            root,
            Rect {
                x: 0.0,
                y: 0.0,
                w: 600.0,
                h: 800.0,
            },
            font,
        )
    }

    fn runs(f: &Frame) -> Vec<(String, Weight, f32, f32)> {
        f.scene
            .items
            .iter()
            .filter_map(|i| match i {
                Item::Text(t) => Some((t.text.clone(), t.weight, t.px, t.baseline)),
                _ => None,
            })
            .collect()
    }

    fn para(t: &str) -> Block {
        Block::Paragraph(vec![Span::new(t, Style::default())])
    }

    #[test]
    fn cached_rule_keeps_document_width_in_a_wider_parent() {
        let (chrome, font) = setup();
        let skin = Skin::new(&chrome, 1.0);
        let width = 120.0;
        // `laid` gives the parent 600px, not the document's 120px.
        let view = |child| laid(&Node::column().child(child), &font).scene;
        let full = blocks(skin, &font, width, &[Block::Rule]);
        let cached = BlockLayout::new(skin, &font, width, &Block::Rule);
        assert_eq!(view(cached.slice(0.0, cached.height())), view(full));
    }

    #[test]
    fn cached_slices_match_regular_blocks_under_a_scroll_clip() {
        let (chrome, font) = setup();
        let skin = Skin::new(&chrome, 1.25);
        let width = 120.0;
        let view = |node: Node, offset| {
            let pane = Node::column()
                .height(42.0)
                .width(width)
                .scroll(offset)
                .child(node);
            laid(&Node::column().child(pane), &font).scene
        };
        for content in [
            para(&"wrap these words ".repeat(12)),
            Block::Code(vec!["abc".to_owned(); 20]),
            Block::Rule,
            Block::Image {
                width: 4,
                pixels: vec![0xabcdef; 80].into(),
            },
            Block::Table {
                header: vec![vec![Span::new("text", Style::default())]],
                rows: vec![vec![]],
            },
        ] {
            let cached = BlockLayout::new(skin, &font, width, &content);
            for offset in [0.0, 24.5, 90.0] {
                let full = blocks(skin, &font, width, std::slice::from_ref(&content));
                let slice = cached.slice(offset, offset + 42.0);
                assert_eq!(
                    view(slice, offset),
                    view(full, offset),
                    "{content:?} at {offset}"
                );
            }
        }
    }

    #[test]
    fn a_narrower_block_wraps_to_more_lines_and_none_exceeds_the_width() {
        let (c, font) = setup();
        let skin = Skin::new(&c, 1.0);
        let text = "the quick brown fox jumps over the lazy dog again and again";
        let wide = laid(&blocks(skin, &font, 500.0, &[para(text)]), &font);
        let narrow = laid(&blocks(skin, &font, 120.0, &[para(text)]), &font);
        assert!(runs(&narrow).len() > runs(&wide).len());
        for (t, w, px, _) in runs(&narrow) {
            assert!(font.width(&t, w, px) <= 120.5, "{t:?} is too wide");
        }
    }

    #[test]
    fn headings_are_medium_and_larger_by_level_and_clamped() {
        let (c, font) = setup();
        let skin = Skin::new(&c, 1.0);
        let h = |l| {
            let b = [Block::Heading(
                l,
                vec![Span::new("Title", Style::default())],
            )];
            runs(&laid(&blocks(skin, &font, 400.0, &b), &font))[0].clone()
        };
        let (h1, h2, h3) = (h(1), h(2), h(3));
        assert!(h1.2 > h2.2 && h2.2 > h3.2);
        assert_eq!(h1.1, Weight::Medium);
        assert_eq!(h(0).2, h1.2, "level 0 draws as 1");
        assert_eq!(h(9).2, h3.2, "deep levels draw as 3");
    }

    #[test]
    fn bold_is_medium_italic_and_code_have_their_own_faces_and_code_is_a_chip() {
        let (c, font) = setup();
        let skin = Skin::new(&c, 1.0);
        let st = |bold, italic, code| Style { bold, italic, code };
        let spans = vec![
            Span::new("plain ", st(false, false, false)),
            Span::new("bold ", st(true, false, false)),
            Span::new("ital ", st(false, true, false)),
            Span::new("code", st(false, false, true)),
        ];
        let f = laid(
            &blocks(skin, &font, 500.0, &[Block::Paragraph(spans)]),
            &font,
        );
        let by = |t: &str| {
            f.scene
                .items
                .iter()
                .find_map(|i| match i {
                    Item::Text(r) if r.text.trim() == t => Some(r.clone()),
                    _ => None,
                })
                .expect("run")
        };
        assert_eq!(by("bold").weight, Weight::Medium);
        assert_eq!(by("plain").weight, Weight::Regular);
        assert_eq!(by("ital").weight, Weight::Italic);
        assert_eq!(by("code").weight, Weight::Mono);
        assert_eq!(
            by("ital").color,
            c.text,
            "the face carries the look, not a colour"
        );
        let chips = f
            .scene
            .items
            .iter()
            .filter(|i| matches!(i, Item::Quad { color, .. } if *color == c.sunk))
            .count();
        assert_eq!(chips, 1, "only the code span has a chip");
    }

    #[test]
    fn a_rule_is_one_line_and_code_lines_are_cut_not_wrapped() {
        let (c, font) = setup();
        let skin = Skin::new(&c, 1.0);
        let long = "let x = a_very_long_identifier_that_cannot_possibly_fit_in_the_block_width();";
        let b = [Block::Rule, Block::Code(vec!["short".into(), long.into()])];
        let f = laid(&blocks(skin, &font, 160.0, &b), &font);
        let r = runs(&f);
        assert_eq!(r.len(), 2, "one run per code line, no reflow");
        assert!(
            r.iter().all(|t| t.1 == Weight::Mono),
            "code lines use the mono face"
        );
        assert!(r[1].0.ends_with('…'));
        assert!(font.width(&r[1].0, r[1].1, r[1].2) <= 160.0 - 16.0 + 0.5);
        let lines = f
            .scene
            .items
            .iter()
            .filter(|i| matches!(i, Item::Quad { color, .. } if *color == c.line))
            .count();
        assert_eq!(lines, 1);
    }

    #[test]
    fn code_never_leaves_a_narrow_or_scaled_block() {
        let (c, font) = setup();
        let code = [Block::Code(vec!["let x = 1;".into(), String::new()])];
        for scale in [1.0, 2.0] {
            let skin = Skin::new(&c, scale);
            for width in [0.0, 6.0, 16.0, 20.0, 40.0, 80.0] {
                let f = laid(&blocks(skin, &font, width, &code), &font);
                for (t, w, px, _) in runs(&f) {
                    assert!(
                        font.width(&t, w, px) <= width + 0.5,
                        "{t:?} at {width}, {scale}x"
                    );
                }
                for item in &f.scene.items {
                    if let Item::Quad { rect, .. } = item {
                        assert!(rect.x + rect.w <= width + 0.5, "box at {width}, {scale}x");
                    }
                }
            }
        }
    }

    #[test]
    fn blocks_stack_in_order_and_scale_with_the_skin() {
        let (c, font) = setup();
        let b = [para("one"), para("two")];
        let one = runs(&laid(&blocks(Skin::new(&c, 1.0), &font, 300.0, &b), &font));
        let two = runs(&laid(&blocks(Skin::new(&c, 2.0), &font, 600.0, &b), &font));
        assert!(one[0].3 < one[1].3, "second block below the first");
        assert!(two[1].3 > one[1].3 * 1.5, "scale grows the layout");
        assert_eq!(two[0].2, 2.0 * one[0].2);
    }

    fn cells(t: &[&str]) -> Vec<Vec<Span>> {
        t.iter()
            .map(|c| vec![Span::new(c, Style::default())])
            .collect()
    }

    #[test]
    fn a_table_has_a_medium_header_over_a_rule_and_cells_stay_in_their_columns() {
        let (c, font) = setup();
        let b = [Block::Table {
            header: cells(&["Name", "Role"]),
            rows: vec![
                cells(&["Ada", "writes the analytical engine notes at some length"]),
                cells(&["Bo"]),
            ],
        }];
        let ink = |f: &Frame| {
            f.scene
                .items
                .iter()
                .filter_map(|i| match i {
                    Item::Text(t) => Some(t.clone()),
                    _ => None,
                })
                .collect::<Vec<_>>()
        };
        for (scale, width) in [(1.0, 300.0), (2.0, 600.0)] {
            let skin = Skin::new(&c, scale);
            let f = laid(&blocks(skin, &font, width, &b), &font);
            let runs = ink(&f);
            let head = runs.iter().find(|t| t.text == "Name").expect("header");
            assert_eq!(head.weight, Weight::Medium);
            let ada = runs.iter().find(|t| t.text == "Ada").expect("cell");
            assert_eq!(ada.weight, Weight::Regular);
            let rules: Vec<_> = f
                .scene
                .items
                .iter()
                .filter_map(|i| match i {
                    Item::Quad { color, rect, .. } if *color == c.line => Some(rect.y),
                    _ => None,
                })
                .collect();
            assert_eq!(rules.len(), 1, "one rule, under the header");
            assert!(head.baseline < rules[0] && rules[0] < ada.baseline);
        }
        // Every run is painted under its own column's clip, whatever the
        // width: clips stay inside the block and never overlap each other.
        let many = [Block::Table {
            header: cells(&["a", "b", "c", "d", "e", "f", "g", "h", "i", "j", "k", "l"]),
            rows: vec![cells(&["one", "two", "three", "four"])],
        }];
        for (tbl, scale, width) in [
            (&b, 1.0, 0.0),
            (&b, 1.0, 2.0),
            (&b, 1.0, 40.0),
            (&b, 2.0, 40.0),
            (&b, 1.0, 120.0),
            (&many, 1.0, 0.0),
            (&many, 1.0, 60.0),
            (&many, 2.0, 60.0),
        ] {
            let f = laid(&blocks(Skin::new(&c, scale), &font, width, tbl), &font);
            let mut clip = None;
            let mut seen: Vec<(f32, f32)> = Vec::new();
            for i in &f.scene.items {
                match i {
                    Item::Clip(c) => clip = *c,
                    Item::Text(_) => {
                        let r = clip.expect("cell text is clipped");
                        assert!(
                            r.x >= -0.5 && r.x + r.w <= width + 0.5,
                            "clip in block at {width}"
                        );
                        if !seen.iter().any(|s| (s.0 - r.x).abs() < 0.01) {
                            seen.push((r.x, r.x + r.w));
                        }
                    }
                    _ => {}
                }
            }
            seen.sort_by(|a, b| a.0.total_cmp(&b.0));
            for w in seen.windows(2) {
                assert!(
                    w[0].1 <= w[1].0 + 0.5,
                    "columns overlap at {width}, {scale}x"
                );
            }
        }
    }

    #[test]
    fn a_table_without_columns_is_empty_and_a_short_row_leaves_cells_empty() {
        let (c, font) = setup();
        let skin = Skin::new(&c, 1.0);
        let none = [Block::Table {
            header: vec![],
            rows: vec![cells(&["x"])],
        }];
        assert!(runs(&laid(&blocks(skin, &font, 200.0, &none), &font)).is_empty());
        let short = [Block::Table {
            header: cells(&["a", "b"]),
            rows: vec![cells(&["1"]), cells(&["1", "2", "3"])],
        }];
        let texts: Vec<_> = runs(&laid(&blocks(skin, &font, 200.0, &short), &font))
            .into_iter()
            .map(|r| r.0)
            .collect();
        assert_eq!(
            texts,
            ["a", "b", "1", "1", "2"],
            "extra cell dropped, short row empty"
        );
    }

    fn pic(w: usize, h: usize) -> Block {
        Block::Image {
            width: w,
            pixels: vec![0x336699; w * h].into(),
        }
    }

    #[test]
    fn an_image_keeps_its_size_and_is_clipped_to_the_block_width() {
        let (c, font) = setup();
        let skin = Skin::new(&c, 1.0);
        let b = [para("above"), pic(30, 20), para("below")];
        let f = laid(&blocks(skin, &font, 100.0, &b), &font);
        let rect = f.scene.items.iter().find_map(|i| match i {
            Item::Image { rect, .. } => Some(*rect),
            _ => None,
        });
        let r = rect.expect("image drawn");
        assert_eq!((r.w, r.h), (30.0, 20.0), "natural size");
        let r = runs(&f);
        let below = r.iter().find(|t| t.0 == "below").expect("below");
        assert!(
            below.3 > rect.map_or(0.0, |r| r.y + r.h),
            "text flows under the image"
        );
        // Wider than the block: the clip stops it at the block's edge.
        let wide = laid(&blocks(skin, &font, 20.0, &[pic(30, 20)]), &font);
        let mut clip = None;
        for i in &wide.scene.items {
            match i {
                Item::Clip(c) => clip = *c,
                Item::Image { .. } => {
                    let c = clip.expect("wide image is clipped");
                    assert!(c.x + c.w <= 20.5);
                }
                _ => {}
            }
        }
    }

    #[test]
    fn a_zero_width_image_takes_no_room() {
        let (c, font) = setup();
        let skin = Skin::new(&c, 1.0);
        let zero = Block::Image {
            width: 0,
            pixels: vec![1; 10_000].into(),
        };
        let y = |b: &[Block]| {
            let f = laid(&blocks(skin, &font, 100.0, b), &font);
            runs(&f)[0].3
        };
        let shift = y(&[zero, para("x")]) - y(&[para("x")]);
        assert!(
            shift <= BLOCK_GAP + 0.5,
            "shifted {shift}px by an invisible image"
        );
    }

    #[test]
    fn malformed_images_lay_out_without_panicking_or_leaving_the_block() {
        let (c, font) = setup();
        let odd = Block::Image {
            width: 7,
            pixels: vec![1; 20].into(), // two whole rows and a ragged tail
        };
        let empty = Block::Image {
            width: 5,
            pixels: Vec::new().into(),
        };
        let zero = Block::Image {
            width: 0,
            pixels: vec![1; 9].into(),
        };
        for scale in [1.0, 2.0] {
            let skin = Skin::new(&c, scale);
            for img in [&odd, &empty, &zero] {
                for width in [0.0, 5.0, 100.0] {
                    let f = laid(
                        &blocks(skin, &font, width, std::slice::from_ref(img)),
                        &font,
                    );
                    let mut clip = None;
                    for i in &f.scene.items {
                        match i {
                            Item::Clip(c) => clip = *c,
                            Item::Image { .. } => {
                                let c = clip.expect("image is clipped");
                                assert!(c.x + c.w <= width + 0.5, "{img:?} at {width}, {scale}x");
                            }
                            _ => {}
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn an_empty_document_is_an_empty_column() {
        let (c, font) = setup();
        let f = laid(&blocks(Skin::new(&c, 1.0), &font, 300.0, &[]), &font);
        assert!(runs(&f).is_empty());
    }
}
