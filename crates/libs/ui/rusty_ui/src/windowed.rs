//! A long list that builds only the rows its box shows (card #1865). The
//! caller keeps the scroll offset (the box reports wheel turns as
//! `Act::Scroll`), so a 100 000-row file tree or search result list costs a
//! screenful of nodes, not 100 000.

use rusty_render::{Id, Node};
use std::ops::Range;

/// The furthest the box can scroll: the list's height less one view, never
/// below zero. Callers clamp their offset to `0.0..=max_offset(..)`.
pub fn max_offset(len: usize, row_h: f32, view_h: f32) -> f32 {
    (len as f32 * row_h - view_h).max(0.0)
}

/// The rows of `len` equal rows of `row_h` px that a box `view_h` px tall
/// shows at scroll `offset`, partly shown rows included. An offset outside
/// the list is clamped to it; a row height that is not a positive number
/// shows nothing.
pub fn visible(len: usize, row_h: f32, view_h: f32, offset: f32) -> Range<usize> {
    if !(row_h > 0.0 && row_h.is_finite()) || !view_h.is_finite() || len == 0 {
        return 0..0;
    }
    let top = offset.clamp(0.0, max_offset(len, row_h, view_h));
    let first = ((top / row_h).floor() as usize).min(len);
    let end = (((top + view_h.max(0.0)) / row_h).ceil() as usize).min(len);
    first..end.max(first)
}

/// A scroll box `view_h` px tall with id `id`, holding row `i` from `row(i)`
/// for each visible row only. Spacers stand in for the rows above and below,
/// so the content is as long as the whole list and the box scrolls over all
/// of it. Every row must be exactly `row_h` px tall (the spacers are sized
/// from it); rows fill the box's width.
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
    Node::column()
        .id(id)
        .height(view_h)
        .scroll(offset.clamp(0.0, max_offset(len, row_h, view_h)))
        .children((above > 0).then(|| spacer(above)))
        .children(shown.map(row))
        .children((below > 0).then(|| spacer(below)))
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
        assert_eq!(visible(10, 10.0, 0.0, 30.0), 3..3, "a zero-height view");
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
}
