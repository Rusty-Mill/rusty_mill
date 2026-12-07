//! A layout without its blocks (C65): the splits and their shares, with a
//! plain pane for each leaf. A shape is what a named layout keeps, and what
//! is built again in a window of new blocks.
//!
//! The text form is a layout's with `_` for a leaf: `cols50(_,rows30(_,_))`.

use std::fmt;
use std::str::FromStr;

use crate::layout::{Axis, Layout, MAX_DEPTH, ParseError, Share};

/// Splits and panes, left to right and top to bottom, at most
/// [`MAX_DEPTH`] splits deep.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Shape {
    Pane,
    Split {
        axis: Axis,
        share: Share,
        first: Box<Shape>,
        second: Box<Shape>,
    },
}

/// One split to make when building a shape. Panes are numbered by their
/// place in the finished shape, from 0; pane `of` already exists, and
/// splitting it makes pane `new` beside it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Step {
    pub of: usize,
    pub new: usize,
    pub axis: Axis,
    /// What the pane being split keeps of the area it had.
    pub share: Share,
}

impl Layout {
    /// This layout's splits, without its blocks.
    pub fn shape(&self) -> Shape {
        match self {
            Self::Block(_) => Shape::Pane,
            Self::Split {
                axis,
                share,
                first,
                second,
            } => Shape::Split {
                axis: *axis,
                share: *share,
                first: Box::new(first.shape()),
                second: Box::new(second.shape()),
            },
        }
    }
}

impl Shape {
    /// How many panes it has.
    pub fn panes(&self) -> usize {
        match self {
            Self::Pane => 1,
            Self::Split { first, second, .. } => first.panes() + second.panes(),
        }
    }

    /// The columns and rows the first block needs for every split of
    /// [`Self::steps`] to find room: a new pane takes half of the pane it is
    /// split from and that pane keeps its recorded size, so each step down a
    /// chain of second children needs twice the room.
    pub fn room(&self) -> (u32, u32) {
        let more = |own: u32, other: u32| own.max(other.saturating_mul(2).saturating_add(2));
        match self {
            Self::Pane => (2, 2),
            Self::Split {
                axis,
                first,
                second,
                ..
            } => {
                let (a, b) = (first.room(), second.room());
                match axis {
                    Axis::Columns => (more(a.0, b.0), a.1.max(b.1)),
                    Axis::Rows => (a.0.max(b.0), more(a.1, b.1)),
                }
            }
        }
    }

    /// The splits that build the shape from one pane, in an order each of
    /// which finds its pane already made.
    pub fn steps(&self) -> Vec<Step> {
        let mut steps = Vec::new();
        self.collect(0, &mut steps);
        steps
    }

    fn collect(&self, lo: usize, steps: &mut Vec<Step>) {
        let Self::Split {
            axis,
            share,
            first,
            second,
        } = self
        else {
            return;
        };
        let mid = lo + first.panes();
        steps.push(Step {
            of: lo,
            new: mid,
            axis: *axis,
            share: *share,
        });
        first.collect(lo, steps);
        second.collect(mid, steps);
    }

    /// The shape drawn in `cols` by `rows` cells inside a frame, each pane
    /// numbered from 1, a divider between the panes of a split.
    pub fn diagram(&self, cols: u16, rows: u16) -> String {
        let (w, h) = (usize::from(cols.max(3)), usize::from(rows.max(3)));
        let mut grid = vec![vec![' '; w]; h];
        let mut next = 1;
        self.paint(&mut grid, (0, 0, w, h), &mut next);
        let edge = "─".repeat(w);
        let mut lines = vec![format!("┌{edge}┐")];
        lines.extend(
            grid.iter()
                .map(|row| format!("│{}│", row.iter().collect::<String>())),
        );
        lines.push(format!("└{edge}┘"));
        lines.join("\n")
    }

    fn paint(&self, grid: &mut [Vec<char>], (x, y, w, h): Area, next: &mut usize) {
        match self {
            Self::Pane => {
                let label = next.to_string();
                *next += 1;
                let (cx, cy) = (x + w.saturating_sub(label.len()) / 2, y + h / 2);
                if label.len() <= w {
                    for (i, c) in label.chars().enumerate() {
                        grid[cy][cx + i] = c;
                    }
                }
            }
            Self::Split {
                axis,
                share,
                first,
                second,
            } => {
                let len = if *axis == Axis::Columns { w } else { h };
                let Some((a, b)) = share.lengths(u16::try_from(len).unwrap_or(u16::MAX)) else {
                    // No room to divide: the first child has it all, and the
                    // second is counted so the numbers stay right.
                    first.paint(grid, (x, y, w, h), next);
                    *next += second.panes();
                    return;
                };
                let (a, b) = (usize::from(a), usize::from(b));
                if *axis == Axis::Columns {
                    first.paint(grid, (x, y, a, h), next);
                    (y..y + h).for_each(|r| grid[r][x + a] = '│');
                    second.paint(grid, (x + a + 1, y, b, h), next);
                } else {
                    first.paint(grid, (x, y, w, a), next);
                    (x..x + w).for_each(|c| grid[y + a][c] = '─');
                    second.paint(grid, (x, y + a + 1, w, b), next);
                }
            }
        }
    }
}

/// Left, top, width and height of an area of the diagram.
type Area = (usize, usize, usize, usize);

impl fmt::Display for Shape {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Pane => f.write_str("_"),
            Self::Split {
                axis,
                share,
                first,
                second,
            } => write!(f, "{}{}({first},{second})", axis.name(), share.percent()),
        }
    }
}

impl FromStr for Shape {
    type Err = ParseError;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        let mut rest = text;
        let shape = parse(&mut rest, 0)?;
        match rest.is_empty() {
            true => Ok(shape),
            false => Err(ParseError),
        }
    }
}

fn parse(rest: &mut &str, depth: usize) -> Result<Shape, ParseError> {
    if let Some(tail) = rest.strip_prefix('_') {
        *rest = tail;
        return Ok(Shape::Pane);
    }
    let axis = [Axis::Columns, Axis::Rows]
        .into_iter()
        .find(|axis| rest.starts_with(axis.name()))
        .ok_or(ParseError)?;
    if depth >= MAX_DEPTH {
        return Err(ParseError);
    }
    *rest = &rest[axis.name().len()..];
    let digits = rest.find('(').ok_or(ParseError)?;
    let percent = &rest[..digits];
    if percent.is_empty() || !percent.bytes().all(|b| b.is_ascii_digit()) {
        return Err(ParseError);
    }
    let share = percent
        .parse()
        .ok()
        .and_then(Share::new)
        .ok_or(ParseError)?;
    *rest = &rest[digits + 1..];
    let first = parse(rest, depth + 1)?;
    *rest = rest.strip_prefix(',').ok_or(ParseError)?;
    let second = parse(rest, depth + 1)?;
    *rest = rest.strip_prefix(')').ok_or(ParseError)?;
    Ok(Shape::Split {
        axis,
        share,
        first: Box::new(first),
        second: Box::new(second),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::BlockId;

    fn shape(text: &str) -> Shape {
        text.parse().expect(text)
    }

    #[test]
    fn text_round_trips() {
        let text = "cols50(_,rows30(_,_))";
        assert_eq!(shape(text).to_string(), text);
        assert_eq!(shape("_").to_string(), "_");
    }

    #[test]
    fn bad_text_is_refused() {
        for bad in [
            "",
            "cols0(_,_)",
            "cols100(_,_)",
            "cols50(_,_",
            "cols50(_)",
            "x",
            "_ _",
        ] {
            assert!(bad.parse::<Shape>().is_err(), "{bad}");
        }
        let deep = "cols50(_,".repeat(MAX_DEPTH + 1) + "_" + &")".repeat(MAX_DEPTH + 1);
        assert!(deep.parse::<Shape>().is_err());
    }

    #[test]
    fn a_layout_keeps_its_shape_and_loses_its_blocks() {
        let (a, b) = (BlockId::random(), BlockId::random());
        let layout = Layout::Split {
            axis: Axis::Rows,
            share: Share::new(70).unwrap(),
            first: Box::new(Layout::Block(a)),
            second: Box::new(Layout::Block(b)),
        };
        assert_eq!(layout.shape().to_string(), "rows70(_,_)");
        assert_eq!(layout.shape().panes(), 2);
    }

    /// Each step finds its pane made, and the panes end up numbered by place.
    #[test]
    fn steps_build_the_shape_pane_by_pane() {
        let s = shape("cols40(rows60(_,_),_)");
        let steps = s.steps();
        assert_eq!(steps.len(), s.panes() - 1);
        let mut made = vec![0usize];
        for step in &steps {
            assert!(made.contains(&step.of), "{step:?}");
            assert!(!made.contains(&step.new), "{step:?}");
            made.push(step.new);
        }
        made.sort_unstable();
        assert_eq!(made, [0, 1, 2]);
        assert_eq!(
            steps[0],
            Step {
                of: 0,
                new: 2,
                axis: Axis::Columns,
                share: Share::new(40).unwrap()
            }
        );
        assert!(shape("_").steps().is_empty());
    }

    /// Halving a block as the model does leaves room for every split of a
    /// chain of second children, at the size `room` names.
    #[test]
    fn room_is_enough_for_a_chain_of_second_children() {
        let chain = shape("rows50(_,rows50(_,rows50(_,rows50(_,_))))");
        let (_, rows) = chain.room();
        let mut len = u16::try_from(rows).unwrap();
        for _ in chain.steps() {
            (_, len) = Share::HALF.lengths(len).expect("room to split");
        }
        assert_eq!(shape("_").room(), (2, 2));
        assert!(rows > 24, "{rows}");
    }

    #[test]
    fn the_diagram_numbers_the_panes_and_divides_them() {
        let text = shape("cols50(_,rows50(_,_))").diagram(21, 5);
        // The rows split of the right half is at its middle.
        assert_eq!(text.lines().count(), 7, "{text}");
        for n in ['1', '2', '3'] {
            assert!(text.contains(n), "{text}");
        }
        assert!(text.contains('│') && text.contains('─'), "{text}");
        assert!(!text.contains('4'));
    }
}
