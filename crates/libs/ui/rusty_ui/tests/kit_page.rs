//! The whole kit on one page (card #1865): every widget composes at 1x and 2x
//! inside the window, is a target where it should be, and the layers keep their
//! focus inside. Runs native and on wasm with the rest of the suite.

// Shared with the host example, which uses items this test does not.
#[allow(dead_code)]
#[path = "support/kit_page.rs"]
mod page;

use page::*;
use rusty_render::{Chrome, Frame, Rect, Theme, UiText, compose};
use rusty_ui::{Focus, Input, Key, Route, reachable};

fn frame(node: &rusty_render::Node, scale: f32, font: &UiText) -> Frame {
    let root = rusty_render::Node::column().child(node.clone());
    let bounds = Rect {
        x: 0.0,
        y: 0.0,
        w: WINDOW.0 * scale,
        h: WINDOW.1 * scale,
    };
    reachable(compose(&root, bounds, font))
}

fn setup() -> (Chrome, UiText) {
    (
        Chrome::from_theme(&Theme::default()),
        UiText::embedded().expect("fonts"),
    )
}

#[test]
fn every_widget_is_a_target_inside_the_window_at_both_scales() {
    let (chrome, font) = setup();
    for scale in [1.0, 2.0] {
        let state = State {
            select_open: false,
            scroll: 0.0,
        };
        let f = frame(&kit_page(&chrome, &font, scale, state), scale, &font);
        for id in [TABS, CHECK, SELECT, SPLIT, TREE, LIST] {
            let hit = f.hits.iter().find(|h| h.id == id);
            let hit = hit.unwrap_or_else(|| panic!("no target {id} at {scale}x"));
            assert!(hit.rect.w > 0.0 && hit.rect.h > 0.0, "{id} at {scale}x");
            let (w, h) = (WINDOW.0 * scale, WINDOW.1 * scale);
            assert!(hit.rect.x >= 0.0 && hit.rect.y >= 0.0, "{id} at {scale}x");
            assert!(hit.rect.x + hit.rect.w <= w + 0.5, "{id} at {scale}x");
            assert!(hit.rect.y + hit.rect.h <= h + 0.5, "{id} at {scale}x");
        }
    }
}

#[test]
fn the_page_is_the_same_each_time_it_is_composed() {
    let (chrome, font) = setup();
    let state = State {
        select_open: false,
        scroll: 48.0,
    };
    let a = frame(&kit_page(&chrome, &font, 1.0, state), 1.0, &font);
    let b = frame(&kit_page(&chrome, &font, 1.0, state), 1.0, &font);
    assert_eq!(a.scene.items.len(), b.scene.items.len());
    assert_eq!(a.focus, b.focus);
    assert_eq!(a.hits.len(), b.hits.len());
}

#[test]
fn list_rows_sit_on_the_stride_the_window_counts_on() {
    let (chrome, font) = setup();
    for scale in [1.0, 2.0] {
        let state = State {
            select_open: false,
            scroll: 0.0,
        };
        let f = frame(&kit_page(&chrome, &font, scale, state), scale, &font);
        let rows: Vec<f32> = f
            .scene
            .items
            .iter()
            .filter_map(|i| match i {
                rusty_render::Item::Text(t) if t.text.starts_with("Row ") => Some(t.baseline),
                _ => None,
            })
            .collect();
        assert!(rows.len() >= 6, "{} rows at {scale}x", rows.len());
        for pair in rows.windows(2) {
            assert!(
                (pair[1] - pair[0] - ROW_H * scale).abs() < 0.5,
                "{pair:?} at {scale}x"
            );
        }
        // The viewport is filled: the built rows reach its bottom.
        let shown = rows.len() as f32 * ROW_H * scale;
        assert!(shown >= VIEW_H * scale, "{shown} at {scale}x");
    }
}

#[test]
fn a_long_list_builds_only_its_visible_rows() {
    let (chrome, font) = setup();
    let state = State {
        select_open: false,
        scroll: 0.0,
    };
    let short = frame(&kit_page(&chrome, &font, 1.0, state), 1.0, &font);
    let state = State {
        select_open: false,
        scroll: 2000.0,
    };
    let far = frame(&kit_page(&chrome, &font, 1.0, state), 1.0, &font);
    assert!(short.scene.items.len().abs_diff(far.scene.items.len()) < 40);
}

#[test]
fn the_select_layer_sits_inside_the_window_and_holds_tab() {
    let (chrome, font) = setup();
    for scale in [1.0, 2.0] {
        let anchor = Rect {
            x: 200.0 * scale,
            y: 90.0 * scale,
            w: 120.0 * scale,
            h: 28.0 * scale,
        };
        let f = frame(&select_layer(&chrome, &font, scale, anchor), scale, &font);
        assert!(f.hits.iter().any(|h| h.id == SCRIM), "{scale}x");
        assert!(f.hits.iter().any(|h| h.id == PANEL), "{scale}x");
        let mut focus = Focus::default();
        let n = f.focus.len();
        assert_eq!(n, 3, "three options at {scale}x");
        let mut seen = vec![];
        for _ in 0..=n {
            f.route(&mut focus, Input::Key(Key::Next));
            seen.push(focus.owner());
        }
        assert_eq!(
            seen.first(),
            seen.last(),
            "Tab wraps inside the layer at {scale}x"
        );
    }
}

#[test]
fn the_dialog_layer_traps_focus_and_keeps_its_buttons_reachable() {
    let (chrome, font) = setup();
    for scale in [1.0, 2.0] {
        let f = frame(&dialog_layer(&chrome, &font, scale), scale, &font);
        assert!(
            f.focus.contains(&DIALOG) && f.focus.contains(&(DIALOG + 1)),
            "{scale}x"
        );
        assert!(f.focus.iter().all(|id| f.hits.iter().any(|h| h.id == *id)));
    }
}

/// The page painted on the CPU, as the fingerprint the renderer's own goldens
/// use. It is the same on native and on wasm; a change to any widget's pixels
/// changes it, and then the new value is pinned after looking at the page
/// (`cargo run -p rusty_render_host --features softbuffer --example kit`).
fn fingerprint(scale: f32) -> (usize, usize, u64) {
    let (chrome, mut font) = setup();
    let state = State {
        select_open: false,
        scroll: 0.0,
    };
    let f = frame(&kit_page(&chrome, &font, scale, state), scale, &font);
    let (w, h) = ((WINDOW.0 * scale) as usize, (WINDOW.1 * scale) as usize);
    let mut pixmap = rusty_render::Pixmap::new(w, h, 0x000000);
    f.scene.paint(&mut pixmap, &mut font);
    pixmap.fingerprint()
}

#[test]
fn the_kit_page_has_a_stable_fingerprint_at_both_scales() {
    assert_eq!(fingerprint(1.0), (720, 480, 6893475139226126947));
    assert_eq!(fingerprint(2.0), (1440, 960, 3393653299270639037));
}
