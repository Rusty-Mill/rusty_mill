//! Vector strokes: polylines and paths with a width, round caps and joins,
//! and an affine transform. One coverage rule serves both backends, so the
//! CPU painter and the wgpu batch draw the same pixels, and one distance
//! test serves hit-testing.

use crate::paint::{Rect, flatten_at, segment_distance};

/// Polylines in scene px.
pub type Lines = Vec<Vec<(f32, f32)>>;

/// An affine map: `x' = a*x + c*y + e`, `y' = b*x + d*y + f`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Transform {
    pub a: f32,
    pub b: f32,
    pub c: f32,
    pub d: f32,
    pub e: f32,
    pub f: f32,
}

impl Transform {
    pub const IDENTITY: Transform = Transform {
        a: 1.0,
        b: 0.0,
        c: 0.0,
        d: 1.0,
        e: 0.0,
        f: 0.0,
    };

    /// The most this map stretches any direction: the largest singular
    /// value of its linear part. Shear and unequal axis scales count, which
    /// the square root of the determinant (the mean scale) would hide.
    pub fn max_stretch(&self) -> f32 {
        let sum = self.a * self.a + self.b * self.b + self.c * self.c + self.d * self.d;
        let det = self.a * self.d - self.b * self.c;
        let gap = (sum * sum - 4.0 * det * det).max(0.0).sqrt();
        ((sum + gap) / 2.0).sqrt()
    }

    pub fn translate(x: f32, y: f32) -> Self {
        Self {
            e: x,
            f: y,
            ..Self::IDENTITY
        }
    }

    pub fn scale(x: f32, y: f32) -> Self {
        Self {
            a: x,
            d: y,
            ..Self::IDENTITY
        }
    }

    /// Counter-clockwise on a y-up page, so clockwise on screen, by `radians`.
    pub fn rotate(radians: f32) -> Self {
        let (s, c) = radians.sin_cos();
        Self {
            a: c,
            b: s,
            c: -s,
            d: c,
            e: 0.0,
            f: 0.0,
        }
    }

    /// `self` applied after `first`.
    pub fn after(&self, first: &Transform) -> Transform {
        Transform {
            a: self.a * first.a + self.c * first.b,
            b: self.b * first.a + self.d * first.b,
            c: self.a * first.c + self.c * first.d,
            d: self.b * first.c + self.d * first.d,
            e: self.a * first.e + self.c * first.f + self.e,
            f: self.b * first.e + self.d * first.f + self.f,
        }
    }

    pub fn apply(&self, (x, y): (f32, f32)) -> (f32, f32) {
        (
            self.a * x + self.c * y + self.e,
            self.b * x + self.d * y + self.f,
        )
    }
}

/// The polylines of an SVG `path` (the commands [`flatten`] reads), mapped by `t`.
/// Curves take more segments the more `t` stretches them (at most the
/// flattening cap, [`crate::paint::flatten_at`]).
pub fn path_lines(path: &str, t: &Transform) -> Lines {
    transform(&flatten_at(path, t.max_stretch()), t)
}

/// `lines` mapped by `t`.
pub fn transform(lines: &[Vec<(f32, f32)>], t: &Transform) -> Lines {
    lines
        .iter()
        .map(|l| l.iter().map(|&p| t.apply(p)).collect())
        .collect()
}

/// Distance from `p` to the nearest stroke segment.
pub fn distance(lines: &[Vec<(f32, f32)>], p: (f32, f32)) -> f32 {
    lines
        .iter()
        .flat_map(|l| {
            let single = (l.len() == 1).then(|| (l[0], l[0]));
            l.windows(2).map(|w| (w[0], w[1])).chain(single)
        })
        .map(|(a, b)| segment_distance(p, a, b))
        .fold(f32::INFINITY, f32::min)
}

/// Share of the pixel centred at `p` that a `width`-px stroke covers.
pub fn coverage(lines: &[Vec<(f32, f32)>], width: f32, p: (f32, f32)) -> f32 {
    (width / 2.0 + 0.5 - distance(lines, p)).clamp(0.0, 1.0)
}

/// Non-zero winding number of `lines` around `p`, each subpath closed.
fn winding(lines: &[Vec<(f32, f32)>], p: (f32, f32)) -> i32 {
    let mut w = 0;
    for l in lines.iter().filter(|l| l.len() > 1) {
        let edges = l.iter().zip(l.iter().cycle().skip(1));
        for (&(x0, y0), &(x1, y1)) in edges {
            if (y0 <= p.1) == (y1 <= p.1) {
                continue;
            }
            let cross = (x1 - x0) * (p.1 - y0) - (p.0 - x0) * (y1 - y0);
            if y1 > y0 && cross > 0.0 {
                w += 1;
            } else if y1 < y0 && cross < 0.0 {
                w -= 1;
            }
        }
    }
    w
}

/// `lines` with each subpath's closing edge written out.
pub fn close(lines: &[Vec<(f32, f32)>]) -> Lines {
    lines
        .iter()
        .map(|l| l.iter().chain(l.first()).copied().collect())
        .collect()
}

/// Sub-scanlines per pixel for an edge pixel's fill coverage.
const ROWS: usize = 16;

/// Share of the pixel centred at `p` that the filled `lines` cover, by the
/// non-zero rule. Away from every edge it is the winding at the centre; on
/// an edge pixel it is the exact horizontal overlap of the filled spans on
/// [`ROWS`] sub-scanlines, so overlapping, nested, thin and cancelling
/// contours all come out as their true area (to `1/ROWS` vertically) with no
/// per-edge classification. `closed` is [`close`]d once by the caller, not
/// per pixel.
pub fn fill_coverage(closed: &[Vec<(f32, f32)>], p: (f32, f32)) -> f32 {
    if distance(closed, p) >= 0.75 {
        return f32::from(winding(closed, p) != 0);
    }
    let (x0, x1) = (p.0 - 0.5, p.0 + 0.5);
    let mut covered = 0.0;
    let mut crossings: Vec<(f32, i32)> = Vec::new();
    for row in 0..ROWS {
        let y = p.1 - 0.5 + (row as f32 + 0.5) / ROWS as f32;
        crossings.clear();
        for w in closed.iter().flat_map(|l| l.windows(2)) {
            let ((ax, ay), (bx, by)) = (w[0], w[1]);
            if (ay <= y) != (by <= y) {
                let x = ax + (y - ay) * (bx - ax) / (by - ay);
                crossings.push((x, if by > ay { 1 } else { -1 }));
            }
        }
        crossings.sort_by(|a, b| a.0.total_cmp(&b.0));
        let mut wind = 0;
        for pair in crossings.windows(2) {
            wind += pair[0].1;
            if wind != 0 {
                covered += (pair[1].0.min(x1) - pair[0].0.max(x0)).max(0.0);
            }
        }
    }
    covered / ROWS as f32
}

/// Whether a stroke of `width` px over `lines` is under `p`.
pub fn hit(lines: &[Vec<(f32, f32)>], width: f32, p: (f32, f32)) -> bool {
    distance(lines, p) <= width / 2.0
}

/// A box holding the whole stroke, with its antialiased edge.
pub fn bounds(lines: &[Vec<(f32, f32)>], width: f32) -> Rect {
    let mut pts = lines.iter().flatten();
    let Some(&(x0, y0)) = pts.next() else {
        return Rect {
            x: 0.0,
            y: 0.0,
            w: 0.0,
            h: 0.0,
        };
    };
    let (mut lo, mut hi) = ((x0, y0), (x0, y0));
    for &(x, y) in pts {
        lo = (lo.0.min(x), lo.1.min(y));
        hi = (hi.0.max(x), hi.1.max(y));
    }
    let m = width / 2.0 + 1.0;
    Rect {
        x: lo.0 - m,
        y: lo.1 - m,
        w: hi.0 - lo.0 + 2.0 * m,
        h: hi.1 - lo.1 + 2.0 * m,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(a: (f32, f32), b: (f32, f32)) -> Lines {
        vec![vec![a, b]]
    }

    #[test]
    fn a_horizontal_stroke_covers_its_width_and_fades_at_the_edge() {
        let l = line((2.0, 5.0), (12.0, 5.0));
        assert_eq!(coverage(&l, 2.0, (6.5, 5.5)), 1.0);
        assert_eq!(coverage(&l, 2.0, (6.5, 4.5)), 1.0);
        assert!((coverage(&l, 2.0, (6.5, 7.5)) - 0.0).abs() < 1e-6);
        assert!((coverage(&l, 2.0, (6.5, 6.0)) - 0.5).abs() < 1e-6);
    }

    #[test]
    fn caps_are_round() {
        let l = line((5.0, 5.0), (10.0, 5.0));
        assert!(hit(&l, 4.0, (3.5, 5.0)));
        assert!(!hit(&l, 4.0, (3.5, 6.9)));
    }

    #[test]
    fn a_transform_moves_a_path_and_composes() {
        let t = Transform::translate(10.0, 0.0).after(&Transform::scale(2.0, 2.0));
        assert_eq!(t.apply((1.0, 1.0)), (12.0, 2.0));
        let r = Transform::rotate(std::f32::consts::FRAC_PI_2).apply((1.0, 0.0));
        assert!((r.0).abs() < 1e-6 && (r.1 - 1.0).abs() < 1e-6);
        let lines = path_lines("M0 0L4 0", &t);
        assert_eq!(lines, vec![vec![(10.0, 0.0), (18.0, 0.0)]]);
    }

    #[test]
    fn hit_test_follows_the_curve_not_its_box() {
        let l = path_lines("M0 0C0 10 10 10 10 0", &Transform::IDENTITY);
        assert!(hit(&l, 2.0, (5.0, 7.5)));
        assert!(!hit(&l, 2.0, (5.0, 1.0)));
    }

    fn square() -> Lines {
        vec![vec![(2.0, 2.0), (8.0, 2.0), (8.0, 8.0), (2.0, 8.0)]]
    }

    #[test]
    fn a_fill_covers_inside_fades_at_the_edge_and_misses_outside() {
        let s = square();
        assert_eq!(fill_coverage(&close(&s), (5.0, 5.0)), 1.0);
        assert_eq!(fill_coverage(&close(&s), (20.0, 5.0)), 0.0);
        assert!(
            (fill_coverage(&close(&s), (2.0, 5.0)) - 0.5).abs() < 1e-6,
            "on the edge"
        );
        assert!((fill_coverage(&close(&s), (2.25, 5.0)) - 0.75).abs() < 1e-6);
        assert!((fill_coverage(&close(&s), (1.75, 5.0)) - 0.25).abs() < 1e-6);
    }

    #[test]
    fn a_fill_is_non_zero_so_an_inner_subpath_the_same_way_round_stays_filled() {
        let mut two = square();
        two.push(vec![(4.0, 4.0), (6.0, 4.0), (6.0, 6.0), (4.0, 6.0)]);
        assert_eq!(fill_coverage(&close(&two), (5.0, 5.0)), 1.0);
        let mut hole = square();
        hole.push(vec![(4.0, 4.0), (4.0, 6.0), (6.0, 6.0), (6.0, 4.0)]);
        assert_eq!(
            fill_coverage(&close(&hole), (5.0, 5.0)),
            0.0,
            "opposite winding cuts a hole"
        );
        assert_eq!(fill_coverage(&close(&hole), (3.0, 5.0)), 1.0);
    }

    #[test]
    fn open_and_degenerate_subpaths_fill_nothing_wrong() {
        assert_eq!(fill_coverage(&close(&[]), (1.0, 1.0)), 0.0);
        assert_eq!(fill_coverage(&close(&[vec![(1.0, 1.0)]]), (5.0, 5.0)), 0.0);
        let open = vec![vec![(2.0, 2.0), (8.0, 2.0), (8.0, 8.0)]];
        assert_eq!(
            fill_coverage(&close(&open), (6.0, 4.0)),
            1.0,
            "closed implicitly"
        );
        assert_eq!(fill_coverage(&close(&open), (3.0, 6.0)), 0.0);
    }

    #[test]
    fn a_filled_curve_follows_the_curve_and_zoom_adds_segments() {
        let t = Transform::scale(8.0, 8.0);
        let small = path_lines("M0 0C0 10 10 10 10 0z", &Transform::IDENTITY);
        let big = path_lines("M0 0C0 10 10 10 10 0z", &t);
        assert!(
            big[0].len() > small[0].len(),
            "{} vs {}",
            big[0].len(),
            small[0].len()
        );
        assert_eq!(fill_coverage(&close(&big), (40.0, 40.0)), 1.0);
        assert_eq!(
            fill_coverage(&close(&big), (40.0, 70.0)),
            0.0,
            "below the dome, outside the curve"
        );
        let steep = path_lines("M0 0C0 10 10 10 10 0z", &Transform::scale(1e6, 1e6));
        assert!(steep[0].len() <= 100, "capped");
    }

    #[test]
    fn slivers_and_cancelling_contours_fill_nothing_and_get_no_fade() {
        let at = |l: Lines, p| fill_coverage(&close(&l), p);
        assert_eq!(at(vec![vec![(5.0, 5.0)]], (5.0, 5.0)), 0.0, "a point");
        assert_eq!(
            at(vec![vec![(2.0, 2.0), (8.0, 2.0)]], (5.0, 2.0)),
            0.0,
            "a line"
        );
        assert_eq!(
            at(vec![vec![(2.0, 2.0), (8.0, 8.0)]], (5.0, 5.0)),
            0.0,
            "a diagonal"
        );
        let mut cancel = square();
        cancel.push(vec![(2.0, 2.0), (2.0, 8.0), (8.0, 8.0), (8.0, 2.0)]);
        for p in [(5.0, 5.0), (2.0, 5.0), (2.25, 5.0), (1.75, 5.0)] {
            assert_eq!(
                at(cancel.clone(), p),
                0.0,
                "opposite coincident contours at {p:?}"
            );
        }
        let mut twice = square();
        twice.push(square()[0].clone());
        assert_eq!(at(twice.clone(), (5.0, 5.0)), 1.0);
        assert!(
            (at(twice, (2.0, 5.0)) - 0.5).abs() < 1e-6,
            "same-way contours keep the edge"
        );
    }

    #[test]
    fn thin_features_and_far_coordinates_cover_their_true_area() {
        let thin = close(&[vec![(5.496, 2.0), (5.504, 2.0), (5.504, 8.0), (5.496, 8.0)]]);
        let mid = fill_coverage(&thin, (5.5, 5.5));
        assert!(
            (mid - 0.008).abs() < 1e-3,
            "an eighth-of-a-percent sliver is not opaque: {mid}"
        );
        let half = fill_coverage(&thin, (5.0, 5.5));
        assert!(
            (half - 0.004).abs() < 1e-3,
            "the pixel it only touches: {half}"
        );
        assert_eq!(fill_coverage(&thin, (4.0, 5.5)), 0.0);
        let far = close(&[vec![
            (9000.0, 9000.0),
            (9010.0, 9000.0),
            (9010.0, 9010.0),
            (9000.0, 9010.0),
        ]]);
        assert!(
            (fill_coverage(&far, (9000.0, 9005.0)) - 0.5).abs() < 5e-3,
            "edge at 9000"
        );
        assert_eq!(fill_coverage(&far, (9005.0, 9005.0)), 1.0);
    }

    #[test]
    fn a_concave_corner_of_overlapping_contours_matches_the_union() {
        // Two same-way squares whose union has a notch at (8.75, 5.25).
        let two = close(&[
            vec![(2.0, 2.0), (8.75, 2.0), (8.75, 8.75), (2.0, 8.75)],
            vec![(5.25, 5.25), (12.0, 5.25), (12.0, 12.0), (5.25, 12.0)],
        ]);
        // Rows above y=5.25 reach only x=8.75; the rest reach 12: 3/4 and 1.
        let c = fill_coverage(&two, (8.5, 5.5));
        assert!((c - 0.9375).abs() < 1e-3, "the exact union area: {c}");
    }

    #[test]
    fn edges_inside_the_filled_region_leave_no_seam() {
        let mut nested = square();
        nested.push(vec![(4.5, 4.0), (6.0, 4.0), (6.0, 6.0), (4.5, 6.0)]);
        let c = close(&nested);
        assert_eq!(fill_coverage(&c, (4.5, 5.5)), 1.0, "on an inner edge");
        assert_eq!(fill_coverage(&c, (5.0, 5.0)), 1.0);
        assert!(
            (fill_coverage(&c, (2.25, 5.0)) - 0.75).abs() < 1e-6,
            "the outer edge still fades"
        );
        let mut overlap = square();
        overlap.push(vec![(5.0, 5.0), (12.0, 5.0), (12.0, 12.0), (5.0, 12.0)]);
        let c = close(&overlap);
        assert_eq!(
            fill_coverage(&c, (6.0, 5.0)),
            1.0,
            "an edge inside the other square"
        );
        assert_eq!(
            fill_coverage(&c, (8.0, 6.0)),
            1.0,
            "the other's edge inside this one"
        );
        assert!(
            (fill_coverage(&c, (12.0, 8.0)) - 0.5).abs() < 1e-6,
            "the union's outline"
        );
    }

    #[test]
    fn stretch_is_the_largest_singular_value_so_skew_and_shear_count() {
        let near = |a: f32, b: f32| (a - b).abs() < 1e-3 * b.max(1.0);
        assert!(near(Transform::IDENTITY.max_stretch(), 1.0));
        assert!(near(Transform::scale(100.0, 0.01).max_stretch(), 100.0));
        assert!(near(Transform::scale(3.0, 3.0).max_stretch(), 3.0));
        assert!(near(Transform::rotate(1.0).max_stretch(), 1.0));
        let shear = Transform {
            c: 50.0,
            ..Transform::IDENTITY
        };
        assert!(shear.max_stretch() > 50.0);
        assert_eq!(
            Transform::scale(0.0, 0.0).max_stretch(),
            0.0,
            "singular does not blow up"
        );
    }

    #[test]
    fn a_stretched_or_sheared_curve_gets_more_segments_and_all_stay_capped() {
        let n = |t: &Transform| path_lines("M0 0C0 10 10 10 10 0", t)[0].len();
        let flat = n(&Transform::IDENTITY);
        assert!(n(&Transform::scale(100.0, 0.01)) > flat, "anisotropic");
        assert!(
            n(&Transform {
                c: 50.0,
                ..Transform::IDENTITY
            }) > flat,
            "shear"
        );
        let cap = crate::paint::MAX_STEPS + 1;
        assert!(n(&Transform::scale(1e6, 1e6)) <= cap, "curve cap");
        let arc = path_lines("M0 0A5 5 0 1 1 10 0", &Transform::scale(1e6, 1e6));
        assert!(arc[0].len() <= cap, "arc cap: {}", arc[0].len());
        assert!(
            n(&Transform::scale(0.0, 0.0)) == flat,
            "singular keeps the base"
        );
    }

    #[test]
    fn bounds_hold_the_stroke() {
        let b = bounds(&line((2.0, 3.0), (8.0, 9.0)), 2.0);
        assert!(b.x <= 1.0 && b.y <= 2.0 && b.x + b.w >= 9.0 && b.y + b.h >= 10.0);
    }
}
