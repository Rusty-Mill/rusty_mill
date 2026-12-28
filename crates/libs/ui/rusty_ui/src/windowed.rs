//! A long list that builds only the rows its box shows (card #1865). The
//! caller keeps the scroll offset (the box reports wheel turns as
//! `Act::Scroll`), so a 100 000-row file tree or search result list costs a
//! screenful of nodes, not 100 000.
//!
//! One policy for bad input, shared by every function here: the geometry is
//! *sound* when `len > 0`, the row height is finite and positive, the whole
//! list's height (`len * row_h`) is finite, and the view height is finite
//! and positive. Anything else is empty geometry: no rows are shown or built
//! and the box has no content. A NaN offset counts as 0, and any offset is
//! clamped into the list. At most [`MAX_ROWS`] rows are ever built, however
//! tall the view.

use rusty_render::{Id, Node};
use std::ops::Range;

/// The most rows one box builds; a view taller than this many rows shows
/// only its first `MAX_ROWS`.
pub const MAX_ROWS: usize = 2048;

/// The list's height when the geometry is sound, else `None`.
fn height(len: usize, row_h: f32, view_h: f32) -> Option<f32> {
    let total = len as f32 * row_h;
    let sound = len > 0
        && row_h.is_finite()
        && row_h > 0.0
        && total.is_finite()
        && view_h.is_finite()
        && view_h > 0.0;
    sound.then_some(total)
}

/// The furthest the box can scroll: the list's height less one view, never
/// below zero; 0 for empty geometry. Callers clamp their offset to
/// `0.0..=max_offset(..)`.
pub fn max_offset(len: usize, row_h: f32, view_h: f32) -> f32 {
    height(len, row_h, view_h).map_or(0.0, |total| (total - view_h).max(0.0))
}

/// `offset` brought into the list: NaN is 0, the rest clamped.
fn top(len: usize, row_h: f32, view_h: f32, offset: f32) -> f32 {
    let offset = if offset.is_nan() { 0.0 } else { offset };
    offset.clamp(0.0, max_offset(len, row_h, view_h))
}

/// The rows of `len` equal rows of `row_h` px that a box `view_h` px tall
/// shows at scroll `offset`, partly shown rows included, at most
/// [`MAX_ROWS`]. Empty geometry (see the module docs) shows `0..0`, so a
/// view with no area shows nothing at any offset.
pub fn visible(len: usize, row_h: f32, view_h: f32, offset: f32) -> Range<usize> {
    if height(len, row_h, view_h).is_none() {
        return 0..0;
    }
    let at = top(len, row_h, view_h, offset);
    let first = ((at / row_h).floor() as usize).min(len);
    let end = (((at + view_h) / row_h).ceil() as usize).min(len);
    first..end.max(first).min(first.saturating_add(MAX_ROWS))
}

/// A scroll box `view_h` px tall with id `id`, holding row `i` from `row(i)`
/// for each visible row only. Spacers stand in for the rows above and below,
/// so the content is as long as the whole list and the box scrolls over all
/// of it. Every row must be exactly `row_h` px tall (the spacers are sized
/// from it); rows fill the box's width. Bad input follows the module's
/// policy: the box keeps its id, so it still takes the wheel, but is empty
/// and, unless `view_h` is finite and not negative, zero-height.
///
/// Call sites: the Nexus file tree and the search results list.
pub fn windowed(
    id: Id,
    len: usize,
    row_h: f32,
    view_h: f32,
    offset: f32,
    row: impl FnMut(usize) -> Node,
) -> Node {
    let shown = visible(len, row_h, view_h, offset);
    let spacer = |rows: usize| Node::row().height(rows as f32 * row_h);
    let (above, below) = (shown.start, len.saturating_sub(shown.end));
    let sound = !shown.is_empty();
    let view = if view_h.is_finite() {
        view_h.max(0.0)
    } else {
        0.0
    };
    Node::column()
        .id(id)
        .height(view)
        .scroll(top(len, row_h, view_h, offset))
        .children((sound && above > 0).then(|| spacer(above)))
        .children(shown.map(row))
        .children((sound && below > 0).then(|| spacer(below)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use rusty_render::{Frame, Rect, UiText, compose};

    #[test]
    fn the_visible_rows_follow_the_offset_and_include_partly_shown_ones() {
        // 10 rows of 10 px in a 25 px box.
        assert_eq!(visible(10, 10.0, 25.0, 0.0), 0..3);
        assert_eq!(visible(10, 10.0, 25.0, 5.0), 0..3, "row 3 starts at 30");
        assert_eq!(visible(10, 10.0, 25.0, 10.0), 1..4);
        assert_eq!(
            visible(10, 10.0, 25.0, 12.0),
            1..4,
            "row 1 is cut at the top"
        );
    }

    #[test]
    fn the_range_stops_at_both_ends_of_the_list() {
        assert_eq!(visible(10, 10.0, 25.0, -50.0), 0..3, "before the top");
        assert_eq!(visible(10, 10.0, 25.0, 1e9), 7..10, "past the bottom");
        assert_eq!(visible(2, 10.0, 100.0, 0.0), 0..2, "a short list fits");
        assert_eq!(max_offset(10, 10.0, 25.0), 75.0);
        assert_eq!(max_offset(2, 10.0, 100.0), 0.0);
    }

    #[test]
    fn nothing_is_shown_for_an_empty_list_or_a_bad_row_height() {
        assert_eq!(visible(0, 10.0, 25.0, 0.0), 0..0);
        for h in [0.0, -4.0, f32::NAN, f32::INFINITY] {
            assert_eq!(visible(10, h, 25.0, 0.0), 0..0, "row height {h}");
        }
        assert_eq!(visible(10, 10.0, f32::NAN, 0.0), 0..0, "view height NaN");
    }

    #[test]
    fn a_view_with_no_area_shows_nothing_at_any_offset() {
        for (view, at) in [(0.0, 0.0), (0.0, 5.0), (0.0, 30.0), (-3.0, 5.0)] {
            assert_eq!(visible(10, 10.0, view, at), 0..0, "view {view} at {at}");
        }
    }

    #[test]
    fn a_nan_offset_is_the_top_and_an_infinite_one_is_clamped() {
        let top = visible(10, 10.0, 25.0, 0.0);
        assert_eq!(visible(10, 10.0, 25.0, f32::NAN), top);
        assert_eq!(visible(10, 10.0, 25.0, f32::NEG_INFINITY), top);
        assert_eq!(visible(10, 10.0, 25.0, f32::INFINITY), 7..10);
    }

    #[test]
    fn a_list_too_tall_for_f32_or_a_view_too_tall_to_build_is_bounded() {
        // len * row_h overflows to infinity: empty geometry, not a huge range.
        assert_eq!(visible(usize::MAX, f32::MAX, 25.0, 0.0), 0..0);
        assert_eq!(max_offset(usize::MAX, f32::MAX, 25.0), 0.0);
        // A view as tall as the whole list builds at most MAX_ROWS rows.
        let shown = visible(usize::MAX, 1.0, 1e30, 0.0);
        assert_eq!(shown, 0..MAX_ROWS);
        let shown = visible(100_000, 1.0, 1e9, 50_000.0);
        assert_eq!(shown.len(), MAX_ROWS.min(100_000 - shown.start));
    }

    fn laid(root: &Node) -> Frame {
        let font = UiText::embedded().expect("fonts");
        compose(
            root,
            Rect {
                x: 0.0,
                y: 0.0,
                w: 100.0,
                h: 100.0,
            },
            &font,
        )
    }

    /// Row `i` is a focusable target `i + 1`, 10 px tall.
    fn row(i: usize) -> Node {
        Node::row().id(i as Id + 1).focusable().height(10.0)
    }

    #[test]
    fn only_the_visible_rows_are_built_and_they_sit_where_the_whole_list_would() {
        let mut built = Vec::new();
        let root = windowed(500, 100_000, 10.0, 30.0, 4_000.0, |i| {
            built.push(i);
            row(i)
        });
        assert_eq!(built, vec![400, 401, 402], "a screenful, not 100 000");
        let f = laid(&root);
        assert_eq!(f.focus, vec![401, 402, 403]);
        // The box scrolled 4 000 px, so row 400 is at the top of the view.
        let y = |id| {
            f.hits
                .iter()
                .find(|h| h.id == id)
                .map(|h| h.rect.y)
                .expect("row")
        };
        assert_eq!((y(401), y(402), y(403)), (0.0, 10.0, 20.0));
    }

    #[test]
    fn the_box_scrolls_over_the_whole_list_and_clamps_a_wild_offset() {
        let f = laid(&windowed(500, 100, 10.0, 30.0, 0.0, row));
        assert_eq!(f.scrolls.len(), 1);
        assert_eq!(f.scrolls[0].id, 500, "wheel turns reach the box");
        // Offset far past the end: the last rows, flush with the bottom.
        let mut built = Vec::new();
        let end = windowed(500, 100, 10.0, 30.0, 1e9, |i| {
            built.push(i);
            row(i)
        });
        assert_eq!(built, vec![97, 98, 99]);
        let f = laid(&end);
        assert_eq!(f.hits.iter().map(|h| h.rect.y).fold(0.0, f32::max), 20.0);
    }

    #[test]
    fn an_empty_list_is_an_empty_box_that_still_takes_the_wheel() {
        let f = laid(&windowed(500, 0, 10.0, 30.0, 0.0, row));
        assert!(f.focus.is_empty());
        assert_eq!(f.scrolls.len(), 1);
    }

    /// The box's geometry, from a frame laid out in a 100 x 100 area.
    fn box_of(root: &Node) -> (Frame, Rect) {
        let f = laid(root);
        let rect = f.scrolls[0].rect;
        (f, rect)
    }

    #[test]
    fn bad_geometry_builds_an_empty_box_with_finite_size_that_keeps_its_id() {
        let cases: [(&str, usize, f32, f32, f32); 6] = [
            ("NaN row height", 100, f32::NAN, 30.0, 0.0),
            ("negative row height", 100, -10.0, 30.0, 0.0),
            ("NaN view height", 100, 10.0, f32::NAN, 0.0),
            ("zero view height", 100, 10.0, 0.0, 5.0),
            ("negative view height", 100, 10.0, -30.0, 0.0),
            ("height overflows f32", usize::MAX, f32::MAX, 30.0, 0.0),
        ];
        for (what, len, row_h, view_h, offset) in cases {
            let mut built = 0;
            let root = windowed(500, len, row_h, view_h, offset, |i| {
                built += 1;
                row(i)
            });
            assert_eq!(built, 0, "{what}: no rows built");
            let (f, rect) = box_of(&root);
            assert_eq!(f.scrolls[0].id, 500, "{what}: still takes the wheel");
            assert!(f.focus.is_empty(), "{what}");
            let dims = [rect.x, rect.y, rect.w, rect.h];
            assert!(
                dims.iter().all(|d| d.is_finite() && *d >= 0.0),
                "{what}: {dims:?}"
            );
        }
    }

    #[test]
    fn a_nan_offset_lays_out_like_the_top_and_a_tall_view_builds_a_bounded_box() {
        let at = |offset| laid(&windowed(500, 100, 10.0, 30.0, offset, row));
        assert_eq!(at(f32::NAN).hits, at(0.0).hits);
        let mut built = 0;
        let root = windowed(500, usize::MAX, 1.0, 1e30, 0.0, |i| {
            built += 1;
            row(i)
        });
        assert_eq!(built, MAX_ROWS, "bounded construction");
        let (_, rect) = box_of(&root);
        assert!(rect.w.is_finite() && rect.h.is_finite());
    }
}
