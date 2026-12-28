//! Resize edges of an undecorated window: which edge or corner of the window
//! a point is on, so the shell can show a resize cursor and start a resize.

/// An edge or corner of the window.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Edge {
    North,
    South,
    East,
    West,
    NorthEast,
    NorthWest,
    SouthEast,
    SouthWest,
}

/// The edge or corner of a `size` window (physical px) that `(x, y)` is within
/// `inset` px of, `None` inside. A point near two edges is the corner. A
/// window too small to have an inside has only corners.
pub fn edge_at((x, y): (f32, f32), (w, h): (f32, f32), inset: f32) -> Option<Edge> {
    if !(x.is_finite() && y.is_finite() && w > 0.0 && h > 0.0 && inset > 0.0) {
        return None;
    }
    if x < 0.0 || y < 0.0 || x >= w || y >= h {
        return None;
    }
    let west = x < inset;
    let east = x >= w - inset;
    let north = y < inset;
    let south = y >= h - inset;
    match (north, south, west, east) {
        (true, _, true, _) => Some(Edge::NorthWest),
        (true, _, _, true) => Some(Edge::NorthEast),
        (_, true, true, _) => Some(Edge::SouthWest),
        (_, true, _, true) => Some(Edge::SouthEast),
        (true, ..) => Some(Edge::North),
        (_, true, ..) => Some(Edge::South),
        (_, _, true, _) => Some(Edge::West),
        (_, _, _, true) => Some(Edge::East),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SIZE: (f32, f32) = (100.0, 80.0);

    #[test]
    fn the_inside_is_no_edge() {
        assert_eq!(edge_at((50.0, 40.0), SIZE, 6.0), None);
        assert_eq!(edge_at((6.0, 6.0), SIZE, 6.0), None);
        assert_eq!(edge_at((93.9, 73.9), SIZE, 6.0), None);
    }

    #[test]
    fn sides_and_corners_are_found() {
        let at = |x, y| edge_at((x, y), SIZE, 6.0);
        assert_eq!(at(50.0, 2.0), Some(Edge::North));
        assert_eq!(at(50.0, 79.0), Some(Edge::South));
        assert_eq!(at(1.0, 40.0), Some(Edge::West));
        assert_eq!(at(99.0, 40.0), Some(Edge::East));
        assert_eq!(at(1.0, 1.0), Some(Edge::NorthWest));
        assert_eq!(at(99.0, 1.0), Some(Edge::NorthEast));
        assert_eq!(at(1.0, 79.0), Some(Edge::SouthWest));
        assert_eq!(at(99.0, 79.0), Some(Edge::SouthEast));
    }

    #[test]
    fn outside_or_bad_input_is_no_edge() {
        assert_eq!(edge_at((-1.0, 5.0), SIZE, 6.0), None);
        assert_eq!(edge_at((5.0, 80.0), SIZE, 6.0), None);
        assert_eq!(edge_at((f32::NAN, 5.0), SIZE, 6.0), None);
        assert_eq!(edge_at((5.0, 5.0), (0.0, 0.0), 6.0), None);
        assert_eq!(edge_at((5.0, 5.0), SIZE, 0.0), None);
    }

    #[test]
    fn a_tiny_window_is_all_corners() {
        assert_eq!(edge_at((2.0, 2.0), (8.0, 8.0), 6.0), Some(Edge::NorthWest));
        assert_eq!(edge_at((6.0, 6.0), (8.0, 8.0), 6.0), Some(Edge::SouthEast));
    }
}
