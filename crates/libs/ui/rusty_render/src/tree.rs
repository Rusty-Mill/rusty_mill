//! The view tree and its flex layout.
//!
//! A [`Node`] describes one box: a direction, gap, padding, a grow weight and
//! optional fixed sizes. [`compose`] lays the tree out inside a bounds and
//! returns a [`Frame`]: the [`Scene`] to draw, the hit targets and the focus
//! order. The subset is deliberately small (row, column, gap, grow, padding):
//! boxes never shrink below their content and nothing wraps or scrolls.

use std::sync::Arc;

use crate::damage::bounds;
use crate::motion::Flags;
use crate::paint::Rect;
use crate::scene::{Color, Item, Material, Scene, TextRun};
use crate::text::{UiText, Weight};

/// A hit and focus target chosen by the view; the controller maps it to an action.
pub type Id = u32;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Dir {
    #[default]
    Column,
    Row,
    /// Layers: every child gets the whole inner box (or its [`Node::inset`] of it).
    Stack,
}

#[derive(Clone, Debug, PartialEq)]
enum Content {
    Empty,
    Text {
        text: String,
        weight: Weight,
        px: f32,
        color: Color,
    },
    Image {
        width: usize,
        pixels: Arc<[u32]>,
    },
}

/// What a target is, for assistive technology.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    Button,
    Checkbox,
    Tab,
    TreeItem,
    MenuItem,
    ComboBox,
}

/// A target's role, name and state, as a screen reader needs them.
#[derive(Clone, Debug, PartialEq)]
pub struct Semantics {
    pub role: Role,
    pub name: String,
    /// `Some` for a control that can be checked.
    pub checked: Option<bool>,
    pub selected: bool,
    /// `Some` for a row that can expand.
    pub expanded: Option<bool>,
    pub disabled: bool,
}

/// A laid-out target with its [`Semantics`]; `rect` is its visible box, as in [`Hit`].
#[derive(Clone, Debug, PartialEq)]
pub struct Access {
    pub id: Id,
    pub rect: Rect,
    pub what: Semantics,
}

/// One box of the view tree. Built with the chained methods; never mutated.
#[derive(Clone, Debug, PartialEq)]
pub struct Node {
    dir: Dir,
    gap: f32,
    pad: f32,
    grow: f32,
    width: Option<f32>,
    height: Option<f32>,
    fill: Option<(Color, f32)>,
    glass: Option<(Material, f32)>,
    scroll: Option<f32>,
    custom: bool,
    border: Option<(f32, Color)>,
    inset: Option<[f32; 4]>,
    content: Content,
    id: Option<Id>,
    focusable: bool,
    access: Option<Semantics>,
    children: Vec<Node>,
}

impl Node {
    fn new(dir: Dir, content: Content) -> Self {
        Self {
            dir,
            gap: 0.0,
            pad: 0.0,
            grow: 0.0,
            width: None,
            height: None,
            fill: None,
            glass: None,
            scroll: None,
            custom: false,
            border: None,
            inset: None,
            content,
            id: None,
            focusable: false,
            access: None,
            children: Vec::new(),
        }
    }

    pub fn row() -> Self {
        Self::new(Dir::Row, Content::Empty)
    }

    pub fn column() -> Self {
        Self::new(Dir::Column, Content::Empty)
    }

    /// Children drawn over one another, in order, each filling the box.
    pub fn stack() -> Self {
        Self::new(Dir::Stack, Content::Empty)
    }

    pub fn text(text: impl Into<String>, weight: Weight, px: f32, color: Color) -> Self {
        let text = text.into();
        Self::new(
            Dir::Row,
            Content::Text {
                text,
                weight,
                px,
                color,
            },
        )
    }

    /// Opaque pixels, `width` per row; its natural size is the bitmap's.
    pub fn image(width: usize, pixels: Arc<[u32]>) -> Self {
        Self::new(Dir::Row, Content::Image { width, pixels })
    }

    /// Space between children, in px.
    pub fn gap(self, gap: f32) -> Self {
        Self { gap, ..self }
    }

    /// Space inside the box on every side, in px.
    pub fn pad(self, pad: f32) -> Self {
        Self { pad, ..self }
    }

    /// Share of the free main-axis space this box takes; 0 takes none.
    pub fn grow(self, grow: f32) -> Self {
        Self { grow, ..self }
    }

    pub fn width(self, w: f32) -> Self {
        Self {
            width: Some(w),
            ..self
        }
    }

    pub fn height(self, h: f32) -> Self {
        Self {
            height: Some(h),
            ..self
        }
    }

    /// Paint the box's own rectangle, with corners of `radius`.
    pub fn fill(self, color: Color, radius: f32) -> Self {
        Self {
            fill: Some((color, radius)),
            ..self
        }
    }

    /// Paint the box's own rectangle as glass over what is behind it, with
    /// corners of `radius`; drawn before any fill and border.
    pub fn glass(self, material: Material, radius: f32) -> Self {
        Self {
            glass: Some((material, radius)),
            ..self
        }
    }

    /// Clip the children to the box's inner area and shift them back by
    /// `offset` px along the box's own direction (a column scrolls down, a
    /// row sideways). Children keep their natural size and never shrink, so
    /// the content may be longer than the box; what lies outside is not drawn
    /// and not hit. Size the box with `height`/`width` or `grow`.
    pub fn scroll(self, offset: f32) -> Self {
        Self {
            scroll: Some(offset),
            ..self
        }
    }

    /// A `width`-px line just inside the box, drawn after its fill.
    pub fn border(self, width: f32, color: Color) -> Self {
        Self {
            border: Some((width, color)),
            ..self
        }
    }

    /// Inside a [`stack`](Self::stack): the box is the stack's inner box
    /// shrunk by `left`, `top`, `right` and `bottom` (negative grows it).
    pub fn inset(self, left: f32, top: f32, right: f32, bottom: f32) -> Self {
        Self {
            inset: Some([left, top, right, bottom]),
            ..self
        }
    }

    /// A box the app paints itself (terminal cells, an editor viewport): the
    /// tree gives it a place, hits and focus under `id`, and lists it in
    /// [`Frame::regions`] for the host to paint. Size it with `width`,
    /// `height` or `grow`.
    pub fn custom(id: Id) -> Self {
        Self {
            custom: true,
            id: Some(id),
            focusable: true,
            ..Self::new(Dir::Row, Content::Empty)
        }
    }

    /// Make the box a hit target.
    pub fn id(self, id: Id) -> Self {
        Self {
            id: Some(id),
            ..self
        }
    }

    /// Put the box (which needs an [`id`](Self::id)) in the tab order.
    pub fn focusable(self) -> Self {
        Self {
            focusable: true,
            ..self
        }
    }

    /// Give the box (which needs an [`id`](Self::id)) a `role` and `name`
    /// for assistive technology; it is listed in [`Frame::access`].
    pub fn role(self, role: Role, name: impl Into<String>) -> Self {
        Self {
            access: Some(Semantics {
                role,
                name: name.into(),
                checked: None,
                selected: false,
                expanded: None,
                disabled: false,
            }),
            ..self
        }
    }

    /// Set the box's state; a no-op until [`role`](Self::role) is set.
    fn state(mut self, f: impl FnOnce(&mut Semantics)) -> Self {
        if let Some(a) = self.access.as_mut() {
            f(a);
        }
        self
    }

    pub fn checked(self, on: bool) -> Self {
        self.state(|a| a.checked = Some(on))
    }

    pub fn selected(self, on: bool) -> Self {
        self.state(|a| a.selected = on)
    }

    pub fn expanded(self, on: bool) -> Self {
        self.state(|a| a.expanded = Some(on))
    }

    pub fn disabled(self, on: bool) -> Self {
        self.state(|a| a.disabled = on)
    }

    pub fn child(mut self, child: Node) -> Self {
        self.children.push(child);
        self
    }

    pub fn children(mut self, kids: impl IntoIterator<Item = Node>) -> Self {
        self.children.extend(kids);
        self
    }
}

/// A rectangle that takes the hits of the box `id`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Hit {
    pub rect: Rect,
    pub id: Id,
}

/// A [`Node::custom`] box laid out: where the app paints.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Region {
    pub id: Id,
    pub rect: Rect,
    /// The scroll clip in force, if any: paint only inside it.
    pub clip: Option<Rect>,
    /// How many scene items come before it. Paint `scene.items[..at]`, then
    /// the region, then the rest, so what the tree draws over it stays over it.
    ///
    /// Each submission to a backend starts with no clip, so a span of items
    /// must open by re-applying the clip in force where it starts.
    /// [`Frame::around`] does that for one region. For several, walk
    /// [`Frame::regions`] once, in order (tree order; `at` never decreases,
    /// and regions sharing an `at` are painted in that order with no items
    /// between them). Keep a `cursor` at 0 and, for each region:
    /// 1. submit `items[cursor..at]`, led by `Item::Clip(c)` where `c` is the
    ///    clip of the last `Item::Clip` in `items[..cursor]` (`None` if there
    ///    is none), skipping the submission when the span is empty;
    /// 2. paint the region inside `Region::clip`;
    /// 3. set `cursor = at`.
    ///
    /// Then submit `items[cursor..]` the same way. The spans do not overlap,
    /// so no ordinary item is painted twice.
    pub at: usize,
}

/// The result of laying a tree out: everything a backend and the controller need.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Frame {
    pub scene: Scene,
    /// Paint order: a later hit covers an earlier one.
    pub hits: Vec<Hit>,
    /// Focusable ids in tree order.
    pub focus: Vec<Id>,
    /// App-painted boxes in tree order.
    pub regions: Vec<Region>,
    /// The visible view of each scroll box that has an id, in tree order: a
    /// later (inner) one covers an earlier one. See `rusty_ui::Route`.
    pub scrolls: Vec<Hit>,
    /// Role, name and state of each visible target that has them, in tree order.
    pub access: Vec<Access>,
}

impl Frame {
    /// The scene split at `region`: the items before it, and the items after
    /// it led by the clip that was in force there (see [`Region::at`]). Paint
    /// the first, the region inside `region.clip`, then the second.
    pub fn around(&self, region: &Region) -> (Scene, Scene) {
        let at = region.at.min(self.scene.items.len());
        let before = self.scene.items[..at].to_vec();
        let mut after = vec![Item::Clip(region.clip)];
        after.extend_from_slice(&self.scene.items[at..]);
        (Scene { items: before }, Scene { items: after })
    }

    /// The topmost target at `(x, y)`.
    pub fn hit_test(&self, x: f32, y: f32) -> Option<Id> {
        self.hits
            .iter()
            .rev()
            .find(|h| h.rect.contains(x, y))
            .map(|h| h.id)
    }

    /// This frame with every glass item resolved against `flags`: opaque
    /// under reduced transparency or high contrast. The one place the flags
    /// reach a scene, so every backend honours them.
    pub fn with_flags(mut self, flags: Flags) -> Self {
        for item in &mut self.scene.items {
            if let Item::Glass { material, .. } = item {
                *material = material.resolved(flags);
            }
        }
        self
    }
}

/// Lay `root` out filling `bounds`.
pub fn compose(root: &Node, bounds: Rect, text: &UiText) -> Frame {
    let mut frame = Frame::default();
    place(root, bounds, text, None, &mut frame);
    frame
}

fn line_height(px: f32) -> f32 {
    (px * 1.3).round()
}

/// Content size plus padding, before fixed sizes.
fn natural(n: &Node, text: &UiText) -> (f32, f32) {
    let (w, h) = match &n.content {
        Content::Text {
            text: s,
            weight,
            px,
            ..
        } => (text.width(s, *weight, *px), line_height(*px)),
        Content::Image { width, pixels } => {
            (*width as f32, (pixels.len() / (*width).max(1)) as f32)
        }
        Content::Empty => stack(n, text),
    };
    (w + 2.0 * n.pad, h + 2.0 * n.pad)
}

/// Size of the children along and across `n`'s direction, as `(width, height)`.
fn stack(n: &Node, text: &UiText) -> (f32, f32) {
    let sizes = n.children.iter().map(|c| size(c, text));
    if n.dir == Dir::Stack {
        return sizes.fold((0.0, 0.0), |(w, h), (cw, ch)| (w.max(cw), h.max(ch)));
    }
    let (mut main, mut cross) = (0.0f32, 0.0f32);
    for (w, h) in sizes {
        let (m, c) = if n.dir == Dir::Row { (w, h) } else { (h, w) };
        main += m;
        cross = cross.max(c);
    }
    main += n.gap * n.children.len().saturating_sub(1) as f32;
    if n.dir == Dir::Row {
        (main, cross)
    } else {
        (cross, main)
    }
}

fn size(n: &Node, text: &UiText) -> (f32, f32) {
    let (w, h) = natural(n, text);
    (n.width.unwrap_or(w), n.height.unwrap_or(h))
}

/// Draw `item` unless the clip hides it whole.
fn emit(out: &mut Frame, clip: Option<Rect>, item: Item) {
    let hidden = clip.is_some_and(|c| bounds(&item).intersect(&c).is_none());
    if !hidden {
        out.scene.items.push(item);
    }
}

fn place(n: &Node, r: Rect, text: &UiText, clip: Option<Rect>, out: &mut Frame) {
    if let Some((material, radius)) = n.glass {
        emit(
            out,
            clip,
            Item::Glass {
                rect: r,
                radius,
                material,
            },
        );
    }
    if let Some((color, radius)) = n.fill {
        emit(
            out,
            clip,
            Item::Quad {
                rect: r,
                radius,
                color,
            },
        );
    }
    if let Some((width, color)) = n.border {
        let radius = n.fill.map_or(0.0, |(_, radius)| radius);
        emit(
            out,
            clip,
            Item::Border {
                rect: r,
                radius,
                width,
                color,
            },
        );
    }
    if let Some(id) = n.id {
        if let Some(rect) = clip.map_or(Some(r), |c| r.intersect(&c)) {
            out.hits.push(Hit { rect, id });
            if let Some(what) = &n.access {
                out.access.push(Access {
                    id,
                    rect,
                    what: what.clone(),
                });
            }
        }
        if n.focusable {
            out.focus.push(id);
        }
    }
    if n.custom
        && let Some(id) = n.id
        && clip.is_none_or(|c| r.intersect(&c).is_some())
    {
        out.regions.push(Region {
            id,
            rect: r,
            clip,
            at: out.scene.items.len(),
        });
    }
    let inner = r.inset(n.pad);
    match &n.content {
        Content::Text {
            text: s,
            weight,
            px,
            color,
        } => emit(
            out,
            clip,
            Item::Text(TextRun {
                x: inner.x,
                baseline: inner.y + inner.h / 2.0 + text.centre_drop(*px),
                text: s.clone(),
                weight: *weight,
                px: *px,
                color: *color,
            }),
        ),
        Content::Image { width, pixels } => emit(
            out,
            clip,
            Item::Image {
                rect: inner,
                width: *width,
                pixels: pixels.clone(),
            },
        ),
        Content::Empty => match n.scroll.filter(|_| n.dir != Dir::Stack) {
            Some(offset) => {
                let view = clip.map_or(Some(inner), |c| inner.intersect(&c));
                if let Some(view) = view {
                    out.scene.items.push(Item::Clip(Some(view)));
                    if let Some(id) = n.id {
                        out.scrolls.push(Hit { rect: view, id });
                    }
                    place_children(n, inner, offset, text, Some(view), out);
                    out.scene.items.push(Item::Clip(clip));
                }
            }
            None => place_children(n, inner, 0.0, text, clip, out),
        },
    }
}

fn place_children(
    n: &Node,
    inner: Rect,
    offset: f32,
    text: &UiText,
    clip: Option<Rect>,
    out: &mut Frame,
) {
    if n.dir == Dir::Stack {
        for c in &n.children {
            let rect = match c.inset {
                Some([l, t, r, b]) => Rect {
                    x: inner.x + l,
                    y: inner.y + t,
                    w: (inner.w - l - r).max(0.0),
                    h: (inner.h - t - b).max(0.0),
                },
                None => Rect {
                    x: inner.x,
                    y: inner.y,
                    w: c.width.unwrap_or(inner.w),
                    h: c.height.unwrap_or(inner.h),
                },
            };
            place(c, rect, text, clip, out);
        }
        return;
    }
    let row = n.dir == Dir::Row;
    let main_of = |(w, h): (f32, f32)| if row { w } else { h };
    let natural_main: Vec<f32> = n.children.iter().map(|c| main_of(size(c, text))).collect();
    let gaps = n.gap * n.children.len().saturating_sub(1) as f32;
    // A scrolling box never squeezes or stretches its children.
    let free = if n.scroll.is_some() {
        0.0
    } else {
        (if row { inner.w } else { inner.h }) - natural_main.iter().sum::<f32>() - gaps
    };
    let weight: f32 = n.children.iter().map(|c| c.grow).sum();
    let mut at = (if row { inner.x } else { inner.y }) - offset;
    for (c, base) in n.children.iter().zip(natural_main) {
        let share = if weight > 0.0 && free > 0.0 {
            free * c.grow / weight
        } else {
            0.0
        };
        let main = base + share;
        // Across the axis a fixed size wins; otherwise a box stretches to the
        // container but never below its own content.
        let (w, h) = natural(c, text);
        let rect = if row {
            let h = c.height.unwrap_or(h.max(inner.h));
            Rect {
                x: at,
                y: inner.y,
                w: main,
                h,
            }
        } else {
            let w = c.width.unwrap_or(w.max(inner.w));
            Rect {
                x: inner.x,
                y: at,
                w,
                h: main,
            }
        };
        place(c, rect, text, clip, out);
        at += main + n.gap;
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_glass_box_emits_glass_before_its_fill_and_border() {
        use crate::scene::Material;
        let m = Material {
            tint: 0x112233,
            opacity: 0.5,
            rim: 0xFFFFFF,
            blur: 4.0,
            refraction: 2.0,
        };
        let root = Node::stack()
            .glass(m, 6.0)
            .fill(0x000000, 6.0)
            .border(1.0, 0xFFFFFF);
        let f = compose(
            &root,
            Rect {
                x: 0.0,
                y: 0.0,
                w: 40.0,
                h: 20.0,
            },
            &UiText::embedded().expect("fonts"),
        );
        assert!(matches!(&f.scene.items[0], Item::Glass { radius, .. } if *radius == 6.0));
        assert!(matches!(&f.scene.items[1], Item::Quad { .. }));
        assert!(matches!(&f.scene.items[2], Item::Border { .. }));
    }

    use super::*;

    /// The documented traversal: non-overlapping spans, each led by the clip
    /// in force where it starts, with a region painted between spans.
    use crate::paint::Pixmap;

    fn in_spans(f: &Frame, paint_region: &mut dyn FnMut(&Region, &mut Pixmap), p: &mut Pixmap) {
        let mut ui = UiText::embedded().expect("fonts");
        let items = &f.scene.items;
        let clip_at = |i: usize| {
            items[..i]
                .iter()
                .rev()
                .find_map(|it| match it {
                    Item::Clip(c) => Some(*c),
                    _ => None,
                })
                .flatten()
        };
        let mut span = |from: usize, to: usize, p: &mut Pixmap| {
            if from < to {
                let mut v = vec![Item::Clip(clip_at(from))];
                v.extend_from_slice(&items[from..to]);
                Scene { items: v }.paint(p, &mut ui);
            }
        };
        let mut cursor = 0;
        for r in &f.regions {
            span(cursor, r.at, p);
            paint_region(r, p);
            cursor = r.at;
        }
        span(cursor, items.len(), p);
    }

    #[test]
    fn several_regions_paint_in_order_with_no_item_painted_twice() {
        // Two custom boxes sharing one paint index (nothing is drawn between
        // them), then an ordinary box over the second, all under one scroll
        // clip that cuts the last box off.
        let tree = Node::column()
            .height(25.0)
            .width(30.0)
            .scroll(5.0)
            .children([
                Node::row().height(10.0).fill(0x111111, 0.0),
                Node::column()
                    .height(10.0)
                    .children([Node::custom(1).height(5.0), Node::custom(2).height(5.0)]),
                Node::stack().height(8.0).children([
                    Node::row().fill(0x00FF00, 0.0),
                    Node::row().fill(0x0000FF, 0.0).inset(0.0, 0.0, 0.0, 4.0),
                ]),
                Node::row().height(40.0).fill(0xFF00FF, 0.0),
            ]);
        let f = laid(&tree);
        assert_eq!(f.regions.iter().map(|r| r.id).collect::<Vec<_>>(), [1, 2]);
        assert_eq!(f.regions[0].at, f.regions[1].at, "same paint index");
        let colour = |r: &Region| if r.id == 1 { 0xFF0000 } else { 0xFFFF00 };
        // What the app draws in a region, clipped to the region's clip.
        let mut draw = |r: &Region, p: &mut Pixmap| {
            let q = Item::Quad {
                rect: r.rect,
                radius: 0.0,
                color: colour(r),
            };
            Scene {
                items: vec![Item::Clip(r.clip), q, Item::Clip(None)],
            }
            .paint(p, &mut UiText::embedded().expect("fonts"));
        };
        let mut spans = Pixmap::new(30, 140, 0);
        in_spans(&f, &mut draw, &mut spans);
        // Reference: the same pictures painted in one submission, the region
        // quads spliced in where the tree puts them (in reverse, so indexes hold).
        let mut items = f.scene.items.clone();
        for r in f.regions.iter().rev() {
            items.insert(
                r.at,
                Item::Quad {
                    rect: r.rect,
                    radius: 0.0,
                    color: colour(r),
                },
            );
        }
        let mut whole = Pixmap::new(30, 140, 0);
        Scene { items }.paint(&mut whole, &mut UiText::embedded().expect("fonts"));
        assert_eq!(spans, whole, "the span traversal equals one submission");
        // And it really exercised the clip: nothing leaks below the view (y 125).
        assert!(spans.pixels()[125 * 30..].iter().all(|&c| c == 0));
        assert_eq!(spans.pixels()[107 * 30 + 5], 0xFF0000);
    }

    #[test]
    fn the_scene_after_a_region_keeps_the_clip_the_region_sat_in() {
        // A 30x25 view at y 100 scrolled so the custom box is half out of it,
        // then an ordinary sibling that also runs past the view's edge.
        let tree = Node::column()
            .height(25.0)
            .width(30.0)
            .scroll(10.0)
            .children([
                Node::custom(4).height(20.0),
                Node::row().height(40.0).fill(0x00FF00, 0.0),
            ]);
        let f = laid(&tree);
        let region = f.regions[0];
        assert_eq!(
            region.clip,
            Some(Rect {
                x: 0.0,
                y: 100.0,
                w: 30.0,
                h: 25.0
            })
        );
        let (before, after) = f.around(&region);
        assert_eq!(after.items[0], Item::Clip(region.clip));
        // Paint the second submission alone, as a backend does: the sibling
        // is cut at the view's bottom edge (y 125), not drawn past it.
        let mut p = Pixmap::new(30, 140, 0);
        after.paint(&mut p, &mut UiText::embedded().expect("fonts"));
        let at = |y: usize| p.pixels()[y * 30 + 5];
        assert_eq!(at(112), 0x00FF00, "inside the view");
        assert_eq!(at(124), 0x00FF00, "last row of the view");
        assert_eq!(at(125), 0, "outside the view");
        assert_eq!(at(135), 0, "well outside the view");
        assert_eq!(
            before.items,
            [Item::Clip(region.clip)],
            "only the scroll box's own clip"
        );
    }

    #[test]
    fn a_custom_box_gets_a_place_hits_focus_and_a_paint_position() {
        let tree = Node::column().height(60.0).children([
            Node::row().height(10.0).fill(1, 0.0),
            Node::custom(7).grow(1.0),
            Node::row().height(10.0).fill(2, 0.0),
        ]);
        let f = laid(&tree);
        let want = Rect {
            x: 0.0,
            y: 110.0,
            w: 30.0,
            h: 5.0,
        };
        assert_eq!(
            f.regions,
            [Region {
                id: 7,
                rect: want,
                clip: None,
                at: 1
            }]
        );
        assert_eq!(f.hit_test(5.0, 112.0), Some(7));
        assert_eq!(f.focus, [7]);
        // Scrolled out of its box, it is not listed.
        let hidden = Node::column()
            .height(10.0)
            .scroll(30.0)
            .child(Node::custom(3).height(10.0));
        assert!(laid(&hidden).regions.is_empty());
    }

    fn list(offset: f32) -> Node {
        let row = |i: u32| {
            Node::row()
                .height(10.0)
                .fill(0x100000 + i, 0.0)
                .id(i)
                .focusable()
        };
        Node::column()
            .height(25.0)
            .width(30.0)
            .scroll(offset)
            .children((0..10).map(row))
    }

    #[test]
    fn a_visible_target_with_a_role_is_listed_with_its_state_and_a_clipped_one_is_not() {
        let tree = Node::column()
            .child(
                Node::row()
                    .height(10.0)
                    .id(3)
                    .role(Role::Checkbox, "Mute")
                    .checked(true),
            )
            .child(Node::row().height(10.0).id(4))
            .child(
                Node::column().height(5.0).scroll(0.0).child(
                    Node::row()
                        .height(10.0)
                        .id(5)
                        .role(Role::Button, "in")
                        .selected(true),
                ),
            );
        let f = laid(&tree);
        let top = f.access.first().expect("first target");
        assert_eq!((top.id, top.what.role), (3, Role::Checkbox));
        assert_eq!(
            (top.what.name.as_str(), top.what.checked),
            ("Mute", Some(true))
        );
        assert!(f.access.iter().all(|a| a.id != 4), "no role, no entry");
        let clipped = f.access.iter().find(|a| a.id == 5).expect("partly visible");
        assert!(clipped.rect.h <= 5.0, "the rect is cut to the clip");
        assert_eq!(f.access.len(), 2);
    }

    #[test]
    fn state_without_a_role_is_dropped() {
        let f = laid(&Node::row().height(5.0).id(1).checked(true));
        assert!(f.access.is_empty());
    }

    fn laid(n: &Node) -> Frame {
        let b = Rect {
            x: 0.0,
            y: 100.0,
            w: 30.0,
            h: 25.0,
        };
        compose(n, b, &UiText::embedded().expect("fonts"))
    }

    #[test]
    fn a_scroll_box_clips_shifts_and_culls_its_children() {
        let f = laid(&list(15.0));
        let view = Rect {
            x: 0.0,
            y: 100.0,
            w: 30.0,
            h: 25.0,
        };
        assert_eq!(f.scene.items[0], Item::Clip(Some(view)));
        assert_eq!(f.scene.items.last(), Some(&Item::Clip(None)));
        // Rows 1..=3 reach into y 100..125; rows 0 and 4.. are culled.
        let quads: Vec<_> = f
            .scene
            .items
            .iter()
            .filter_map(|i| match i {
                Item::Quad { rect, .. } => Some(rect.y),
                _ => None,
            })
            .collect();
        assert_eq!(quads, [95.0, 105.0, 115.0]);
        // Hits are cut to the view; a click above or below it finds nothing.
        assert_eq!(f.hit_test(5.0, 101.0), Some(1));
        assert_eq!(f.hit_test(5.0, 124.0), Some(3));
        assert_eq!(f.hit_test(5.0, 99.0), None);
        assert_eq!(f.hits.iter().map(|h| h.id).collect::<Vec<_>>(), [1, 2, 3]);
        assert!(
            f.hits
                .iter()
                .all(|h| h.rect.y >= 100.0 && h.rect.y + h.rect.h <= 125.0)
        );
    }

    #[test]
    fn scroll_offset_zero_matches_an_unscrolled_prefix_and_nests() {
        let f = laid(&list(0.0));
        assert_eq!(f.hit_test(5.0, 101.0), Some(0));
        let inner = list(10.0).height(10.0);
        let outer = Node::column()
            .height(25.0)
            .width(30.0)
            .scroll(5.0)
            .child(inner);
        let f = laid(&outer);
        // The inner clip is the outer one cut by the inner box; ends restore the outer.
        let clips: Vec<_> = f
            .scene
            .items
            .iter()
            .filter_map(|i| match i {
                Item::Clip(c) => Some(*c),
                _ => None,
            })
            .collect();
        assert_eq!(clips.len(), 4);
        assert_eq!(
            clips[0],
            Some(Rect {
                x: 0.0,
                y: 100.0,
                w: 30.0,
                h: 25.0
            })
        );
        assert_eq!(
            clips[1],
            Some(Rect {
                x: 0.0,
                y: 100.0,
                w: 30.0,
                h: 5.0
            })
        );
        assert_eq!(clips[2], clips[0]);
        assert_eq!(clips[3], None);
    }

    #[test]
    fn with_flags_makes_glass_opaque_only_when_asked() {
        let m = Material {
            tint: 0x112233,
            opacity: 0.4,
            rim: 0xFFFFFF,
            blur: 8.0,
            refraction: 3.0,
        };
        let b = Rect {
            x: 0.0,
            y: 0.0,
            w: 40.0,
            h: 20.0,
        };
        let text = UiText::embedded().expect("fonts");
        let f = compose(&Node::stack().glass(m, 4.0).fill(0x000000, 4.0), b, &text);
        let glass = |f: &Frame| match f.scene.items[0] {
            Item::Glass { material, .. } => material,
            _ => panic!("glass first"),
        };
        assert_eq!(glass(&f.clone().with_flags(Flags::default())), m);
        for flags in [
            Flags {
                reduce_transparency: true,
                ..Flags::default()
            },
            Flags {
                high_contrast: true,
                ..Flags::default()
            },
        ] {
            let g = glass(&f.clone().with_flags(flags));
            assert_eq!((g.opacity, g.blur, g.refraction), (1.0, 0.0, 0.0));
            assert_eq!((g.tint, g.rim), (m.tint, m.rim));
        }
        // Non-glass items and the hit/focus lists are untouched.
        let o = f.clone().with_flags(Flags {
            high_contrast: true,
            ..Flags::default()
        });
        assert_eq!(o.scene.items[1], f.scene.items[1]);
        assert_eq!((&o.hits, &o.focus), (&f.hits, &f.focus));
    }

    const RED: Color = 0xFF0000;

    fn text() -> UiText {
        UiText::embedded().expect("embedded fonts")
    }

    fn at(frame: &Frame, i: usize) -> Rect {
        match &frame.scene.items[i] {
            Item::Quad { rect, .. } => *rect,
            other => panic!("not a quad: {other:?}"),
        }
    }

    fn quad(w: f32, h: f32) -> Node {
        Node::row().width(w).height(h).fill(RED, 0.0)
    }

    fn rect(x: f32, y: f32, w: f32, h: f32) -> Rect {
        Rect { x, y, w, h }
    }

    const B: Rect = Rect {
        x: 10.0,
        y: 20.0,
        w: 200.0,
        h: 100.0,
    };

    #[test]
    fn a_row_places_children_left_to_right_with_gap_and_padding() {
        let tree = Node::row()
            .pad(5.0)
            .gap(4.0)
            .child(quad(30.0, 10.0))
            .child(quad(20.0, 10.0));
        let f = compose(&tree, B, &text());
        // Cross axis stretches to the inner height unless the child fixes it.
        assert_eq!(at(&f, 0), rect(15.0, 25.0, 30.0, 10.0));
        assert_eq!(at(&f, 1), rect(49.0, 25.0, 20.0, 10.0));
    }

    #[test]
    fn a_column_stacks_children_top_to_bottom() {
        let tree = Node::column()
            .gap(2.0)
            .child(quad(50.0, 10.0))
            .child(quad(50.0, 30.0));
        let f = compose(&tree, B, &text());
        assert_eq!(at(&f, 0), rect(10.0, 20.0, 50.0, 10.0));
        assert_eq!(at(&f, 1), rect(10.0, 32.0, 50.0, 30.0));
    }

    #[test]
    fn free_space_goes_to_growers_by_weight() {
        let grow = |g| Node::row().grow(g).height(10.0).fill(RED, 0.0);
        // 200 wide: 20 fixed, 2 gaps of 10 leave 160 to share 1:3.
        let tree = Node::row()
            .gap(10.0)
            .child(quad(20.0, 10.0))
            .child(grow(1.0))
            .child(grow(3.0));
        let f = compose(&tree, B, &text());
        assert_eq!(at(&f, 1), rect(40.0, 20.0, 40.0, 10.0));
        assert_eq!(at(&f, 2), rect(90.0, 20.0, 120.0, 10.0));
    }

    #[test]
    fn boxes_do_not_shrink_below_their_content() {
        let tree = Node::row()
            .child(quad(150.0, 10.0))
            .child(quad(150.0, 10.0));
        let f = compose(&tree, B, &text());
        assert_eq!(at(&f, 1), rect(160.0, 20.0, 150.0, 10.0));
    }

    #[test]
    fn boxes_do_not_shrink_across_the_axis_either() {
        let img: Arc<[u32]> = vec![0; 100].into();
        let tall = Node::column().child(
            Node::column()
                .width(30.0)
                .child(Node::image(100, img.clone())),
        );
        let f = compose(&tall, B, &text());
        assert!(matches!(&f.scene.items[0], Item::Image { rect, .. } if rect.w == 100.0));
        let short = Node::column().child(Node::row().height(1.0).child(Node::image(10, img).id(5)));
        let f = compose(&short, B, &text());
        assert_eq!(
            f.hits[0].rect.h, 10.0,
            "a 1 px row cannot squash a 10 px image"
        );
    }

    #[test]
    fn a_stack_layers_children_and_insets_move_them() {
        let tree = Node::stack().child(quad(10.0, 10.0)).child(
            Node::row()
                .inset(5.0, -2.0, 7.0, 40.0)
                .fill(RED, 0.0)
                .border(1.0, 0),
        );
        let f = compose(&tree, B, &text());
        assert_eq!(at(&f, 0), rect(10.0, 20.0, 10.0, 10.0));
        // 200x100 inner box: 5 in from the left, 2 above the top, 7 and 40 in from right and bottom.
        assert_eq!(at(&f, 1), rect(15.0, 18.0, 188.0, 62.0));
        assert!(
            matches!(&f.scene.items[2], Item::Border { rect, width: 1.0, .. } if *rect == at(&f, 1))
        );
    }

    #[test]
    fn nested_boxes_size_from_their_content() {
        let inner = Node::column()
            .pad(3.0)
            .child(quad(20.0, 8.0))
            .fill(RED, 2.0);
        let tree = Node::row().child(inner).child(quad(5.0, 5.0));
        let f = compose(&tree, B, &text());
        // 20 + 2 * 3 wide; the next sibling starts right after.
        assert_eq!(at(&f, 0), rect(10.0, 20.0, 26.0, 100.0));
        assert_eq!(at(&f, 2), rect(36.0, 20.0, 5.0, 5.0));
    }

    #[test]
    fn text_is_a_run_on_a_baseline_inside_its_box() {
        let ui = text();
        let tree = Node::row().child(Node::text("Backlog", Weight::Medium, 13.0, 0xE6E8EC));
        let f = compose(&tree, B, &ui);
        let [Item::Text(t)] = &f.scene.items[..] else {
            panic!("one run")
        };
        assert_eq!((t.x, t.text.as_str(), t.px), (10.0, "Backlog", 13.0));
        assert_eq!(t.baseline, 20.0 + 100.0 / 2.0 + ui.centre_drop(13.0));
        // A text box is as wide as its text, so a grower after it starts there.
        let tree = Node::row()
            .child(Node::text("Backlog", Weight::Medium, 13.0, 0))
            .child(Node::row().id(1));
        let f = compose(&tree, B, &ui);
        assert_eq!(
            f.hits[0].rect.x,
            10.0 + ui.width("Backlog", Weight::Medium, 13.0)
        );
    }

    #[test]
    fn the_topmost_target_takes_the_hit() {
        let tree = Node::column()
            .id(1)
            .child(Node::row().id(2).height(30.0))
            .child(Node::row().id(3).height(30.0));
        let f = compose(&tree, B, &text());
        assert_eq!(f.hit_test(50.0, 25.0), Some(2));
        assert_eq!(f.hit_test(50.0, 55.0), Some(3));
        assert_eq!(f.hit_test(50.0, 100.0), Some(1));
        assert_eq!(f.hit_test(5.0, 25.0), None, "left of the bounds");
        assert_eq!(f.hit_test(210.0, 25.0), None, "the right edge is outside");
    }

    #[test]
    fn images_are_unscaled_and_report_their_size() {
        let px: Arc<[u32]> = vec![1, 2, 3, 4, 5, 6].into();
        let tree = Node::row()
            .child(Node::image(3, px.clone()))
            .child(Node::row().id(9));
        let f = compose(&tree, B, &text());
        assert_eq!(
            f.scene.items,
            vec![Item::Image {
                rect: rect(10.0, 20.0, 3.0, 100.0),
                width: 3,
                pixels: px
            }]
        );
        assert_eq!(f.hits[0].rect.x, 13.0);
    }
}
