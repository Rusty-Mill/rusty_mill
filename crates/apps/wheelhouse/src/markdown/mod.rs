//! Read-only Markdown preview. Native and WASI run the same parser-to-pixels
//! test. From the repository root with the wasm32-wasip1 target installed:
//! ```text
//! cargo test --locked -p wheelhouse --lib markdown
//! CARGO_TARGET_WASM32_WASIP1_RUNNER="node $PWD/crates/libs/ui/rusty_render/tests/wasi_run.mjs" \
//!   cargo test --locked -p wheelhouse --lib --target wasm32-wasip1
//! ```
#[cfg(not(target_arch = "wasm32"))]
mod host;
#[cfg(not(target_arch = "wasm32"))]
pub use host::{PreviewHost, Snapshot};
mod project;
mod view;
use project::project;
#[cfg(test)]
mod tests {
    use rusty_ui::{Block, Span};
    #[test]
    fn projects_heading() {
        assert_eq!(
            super::project("guide.md", "# Guide"),
            vec![Block::Heading(
                1,
                vec![Span::new("Guide", Default::default())]
            )]
        );
    }

    fn plain(s: &str) -> Span {
        Span::new(s, Default::default())
    }

    #[test]
    fn ordered_blocks_and_inert_content() {
        let input = "---\ntitle: Hidden\n---\n***café*** [read](javascript:alert) `x`\n\n- [x] One\n  - Two\n\n3. Three\n\n> Quote\n\n> [!note] Important\n\n---\n\n```sh\n  a\n\nb\n```\n\n|A|B|\n|-|-|\n|1|2|\n\n![[private]]\n\n<script>alert(1)</script>";
        let out = super::project("guide.md", input);
        let Block::Paragraph(first) = &out[0] else {
            panic!("missing paragraph")
        };
        assert!(first[0].style.bold && first[0].style.italic);
        assert_eq!(first[0].text, "café");
        assert_eq!(first[1], plain(" read "));
        assert!(first[2].style.code);
        let lines: Vec<String> = out[1..]
            .iter()
            .filter_map(|b| match b {
                Block::Paragraph(ss) => Some(ss.iter().map(|s| s.text.as_str()).collect()),
                _ => None,
            })
            .collect();
        assert_eq!(
            lines[..6],
            [
                "- [x] One",
                "  - Two",
                "3. Three",
                "> Quote",
                "> [note] Important",
                "[Embed]"
            ]
        );
        assert!(lines[6].contains("<script>"));
        assert_eq!(out[6], Block::Rule);
        assert_eq!(
            out[7],
            Block::Code(vec!["  a".into(), "".into(), "b".into()])
        );
        assert_eq!(
            out[8],
            Block::Table {
                header: vec![vec![plain("A")], vec![plain("B")]],
                rows: vec![vec![vec![plain("1")], vec![plain("2")]]]
            }
        );
    }
    #[test]
    fn empty_invalid_and_excess_are_visible() {
        assert_eq!(
            super::project("p.md", ""),
            [Block::Paragraph(vec![plain("Empty document")])]
        );
        assert!(matches!(
            super::project("p.md", "---\nx: [\n---\nbody").as_slice(),
            [Block::Paragraph(_), Block::Code(_)]
        ));
        for src in [
            "x".repeat(8193),
            ">".repeat(200),
            format!("{}deep", ">".repeat(128)),
            format!("{}deep", "- ".repeat(80)),
            "a\n".repeat(300),
            "---\na: &a [*a]\n---\n".into(),
        ] {
            assert_eq!(
                super::project("p.md", &src),
                [Block::Paragraph(vec![plain("Preview limit exceeded")])]
            );
        }
    }

    pub(super) const FIXTURE: &str = "# Field notes\n\n**Bold** and *italic* beside `code` and a few words to wrap.\n\n- [x] done\n\n> check\n\n---\n\n```rust\nlet x = 1;\n\n  x + 2\n```\n\n|Key|Value|\n|---|---|\n|a|alpha|\n|b|beta|\n\n![alt](file:///not-loaded)";
    #[test]
    fn preview_pixel_golden() {
        use rusty_render::{Chrome, Theme, UiText};
        use rusty_ui::Skin;
        let mut font = UiText::embedded().unwrap();
        let chrome = Chrome::from_theme(&Theme::default());
        let blocks = super::project("fixture.md", FIXTURE);
        let mut hashes = Vec::new();
        for width in [208, 460] {
            let page = super::view::layout(&blocks, Skin::new(&chrome, 1.), &mut font, width);
            assert!(page.height > 300);
            for offset in [0, page.height - 199, page.height - 96] {
                let frame = super::view::visible(&page, offset, 96, chrome.base);
                assert!(frame.pixels().iter().any(|&p| p != chrome.base));
                hashes.push(frame.fingerprint().2);
            }
        }
        assert_eq!(
            hashes,
            [
                16874732500155225996,
                3755760896711267239,
                2526467099554262853,
                3243088203169239857,
                5215128753594439355,
                5744525024807121953
            ]
        );
    }

    #[test]
    fn tall_layout_shows_a_message_instead_of_allocating_the_whole_page() {
        use rusty_render::{Chrome, Theme, UiText};
        let mut font = UiText::embedded().unwrap();
        let chrome = Chrome::from_theme(&Theme::default());
        let skin = rusty_ui::Skin::new(&chrome, 2.);
        let input = format!("```\n{}```", "x\n".repeat(200));
        let page =
            super::view::layout(&super::project("fixture.md", &input), skin, &mut font, 2048);
        assert!(page.height < 200);
        assert!(page.pixels().iter().any(|&p| p != chrome.base));
    }

    #[test]
    fn accepted_nesting_fits_the_parser_stack() {
        let input = format!("{}ok", ">".repeat(16));
        assert_eq!(
            super::project("p.md", &input),
            [Block::Paragraph(vec![plain(&"> ".repeat(16)), plain("ok")])]
        );
    }

    #[test]
    fn every_line_ending_counts_once_before_parsing() {
        for sep in ["\r", "\r\n", "\n"] {
            let rows = format!("x{sep}");
            assert_ne!(
                super::project("p.md", &rows.repeat(256)),
                [super::project::message("Preview limit exceeded")]
            );
            assert_eq!(
                super::project("p.md", &rows.repeat(257)),
                [super::project::message("Preview limit exceeded")]
            );
            let yaml = "---\ntitle: Hidden\n---\n# Title";
            assert_eq!(
                super::project("p.md", &yaml.replace('\n', sep)),
                super::project("p.md", yaml)
            );
        }
    }

    #[test]
    fn siblings_and_literal_greater_thans_are_not_nesting() {
        let flat = "- item\n".repeat(17);
        assert_eq!(super::project("p.md", &flat).len(), 17);
        let prose = "x > y ".repeat(17);
        assert_eq!(
            super::project("p.md", &prose),
            [Block::Paragraph(vec![plain(prose.trim_end())])]
        );
        let quoted = "> text\n".repeat(17);
        assert_ne!(
            super::project("p.md", &quoted),
            [super::project::message("Preview limit exceeded")]
        );
    }
}
