//! Dividing a display list into layers (see the module documentation of
//! `scene`).
//!
//! One walk goes over the list with the open groups. A group without a mover
//! inside is one piece of content; a clip, and a transform that only moves its
//! content, are walked into, so that their parts can go to different layers
//! (each layer's list opens them again).
//!
//! A video or a canvas is a layer of its own, so that a new frame of it draws nothing else
//! ([`live_items`], ADR 0212). One that overlaps another one is content above it, so that a
//! stack of canvases does not take a layer for each of them.
//!
//! A piece of content goes to the lowest layer of its space so that nothing
//! that the walk placed above that layer overlaps it. Boxes that move against
//! each other when the page scrolls down count as overlapping if their columns
//! overlap (all of them do if it scrolls in both directions), so a scroll does not
//! change the division. Boxes that an
//! animation moves count where they are now: when they come to new content, that
//! content changes its layer and is drawn once more.

use std::sync::Arc;

use swb_dom::NodeId;
use swb_layout::svg::PathSegment;
use swb_layout::{GroupTransform, Matrix, Point, Rect, StickyCache, StickyConstraints};
use swb_style::{FilterFunction, MixBlendMode, Rgba};

use super::{MAX_ROUNDED, Scrolls};
use crate::damage::group_ends;
use crate::display_list::{DisplayItem, DisplayList, Radii};
use crate::raster::{ImageSource, group_layer_scale, own_opacity};

/// The most steps of a scene: a list with more is drawn as one picture.
const MAX_STEPS: usize = 400;

/// The most groups inside each other that are drawn into a surface of their own.
const MAX_GROUPS: usize = 8;

/// The most pixels of a group at a scale that is rounded up to a power of two
/// ([`Build::layer_scale`]).
const MAX_COARSE: f32 = 2048.0 * 1024.0;

/// The most boxes that a layer keeps for the overlap test, before they become
/// their bounding box.
const MAX_AREAS: usize = 48;

/// The most videos and canvases that get a layer of their own.
const MAX_LIVE: usize = 32;

/// The smallest area of such a box (CSS px): a small one is cheap to draw with the page.
const MIN_LIVE_AREA: f32 = 10_000.0;

/// Coordinates that move against those of other spaces.
#[derive(Clone, Debug)]
pub(super) struct Space {
    /// The space around it (the first one is its own parent).
    parent: usize,
    /// From the coordinates in which `transform` stands to those of `parent`.
    local: Matrix,
    transform: GroupTransform,
    /// The nearest space around, or this one, that moves with the scroll offset
    /// in its own way (the first one: the page).
    anchor: usize,
    /// True if its pixels can be scaled and rotated (a composited transform that
    /// is no translation, and all spaces inside).
    pub(super) resampled: bool,
    /// What names the space in the next frame: the first node inside.
    node: Option<NodeId>,
    /// The bounds of its content (its coordinates).
    bounds: Rect,
}

/// A clip around a layer or a step.
#[derive(Clone, Copy, Debug)]
pub(super) struct SceneClip {
    pub(super) outer: Option<usize>,
    pub(super) space: usize,
    /// From its coordinates to those of the space.
    pub(super) local: Matrix,
    pub(super) rect: Rect,
    /// `None` for a rectangle with hard edges.
    pub(super) radii: Option<Radii>,
    /// How many rounded clips it stands in, itself included.
    rounded: usize,
}

/// The content of a layer.
#[derive(Debug)]
pub(super) struct Layer {
    /// What it draws, in the coordinates of its space.
    pub(super) list: Arc<DisplayList>,
    pub(super) space: usize,
    pub(super) clip: Option<usize>,
    /// Layer px for each unit of the space's coordinates.
    pub(super) scale: f32,
    /// What it draws is inside this (the coordinates of its space).
    pub(super) bounds: Rect,
    /// The name of the layer in the next frame.
    pub(super) key: LayerKey,
}

/// The name of a layer: the kind and the first node of its space, how many
/// spaces with this name came before, and the number of the layer in its space.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) struct LayerKey {
    kind: u8,
    node: Option<NodeId>,
    twin: u32,
    number: u32,
}

/// A step of a scene.
#[derive(Clone, Debug)]
pub(super) enum SceneStep {
    Layer { layer: usize, opacity: f32 },
    Push,
    Pop(f32),
    Backdrop(SceneBackdrop),
}

/// A `backdrop-filter`.
#[derive(Clone, Debug)]
pub(super) struct SceneBackdrop {
    pub(super) filter: Arc<[FilterFunction]>,
    pub(super) current_color: Rgba,
    pub(super) rect: Rect,
    pub(super) radii: Option<Radii>,
    pub(super) opacity: f32,
    pub(super) below: u32,
    pub(super) space: usize,
    pub(super) local: Matrix,
    pub(super) clip: Option<usize>,
}

/// A display list divided into layers.
#[derive(Debug)]
pub struct Scene {
    pub(super) spaces: Vec<Space>,
    pub(super) clips: Vec<SceneClip>,
    pub(super) layers: Vec<Layer>,
    pub(super) steps: Vec<SceneStep>,
    /// A video or a canvas has a layer of its own.
    pub(super) live: bool,
}

/// Why a list is not divided.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Undivided {
    /// The groups do not nest.
    Groups,
    /// A box that moves with the scroll offset is inside a group that is drawn as
    /// one (a filter, a mask, a clip path, a rotation).
    MovesInGroup,
    /// Something reads the pixels below it, which are in several layers.
    ReadsBelow,
    /// Too many steps, nested groups or nested rounded clips.
    TooMany,
}

impl Undivided {
    /// For the log.
    pub(super) fn reason(self) -> &'static str {
        match self {
            Undivided::Groups => "the groups do not nest",
            Undivided::MovesInGroup => "a box that moves inside a group that is drawn as one",
            Undivided::ReadsBelow => "content that reads several layers",
            Undivided::TooMany => "too many layers, groups or rounded clips",
        }
    }
}

impl Scene {
    /// Divides `list`, drawn at `scale` with the viewport at `scroll`. In a
    /// direction in which the page does not scroll ([`Scrolls`]), fixed boxes stay
    /// where they are against the page. The items `live` ([`live_items`]) get layers of their own
    /// if the list can be divided so.
    pub(super) fn build(
        list: &DisplayList,
        scale: f32,
        scroll: Point,
        scrolls: Scrolls,
        live: &[usize],
    ) -> Result<Scene, Undivided> {
        let divided = Scene::divide(list, scale, scroll, scrolls, live);
        if divided.is_err() && !live.is_empty() {
            return Scene::divide(list, scale, scroll, scrolls, &[]);
        }
        divided
    }

    fn divide(
        list: &DisplayList,
        scale: f32,
        scroll: Point,
        scrolls: Scrolls,
        live: &[usize],
    ) -> Result<Scene, Undivided> {
        let items = &list.items;
        let ends = group_ends(items).ok_or(Undivided::Groups)?;
        let movers = find_movers(items, live)?;
        let mut before = Vec::with_capacity(items.len() + 1);
        let mut count = 0u32;
        before.push(0);
        for mover in &movers {
            count += u32::from(*mover);
            before.push(count);
        }
        let root = Space {
            parent: 0,
            local: Matrix::IDENTITY,
            transform: GroupTransform::Matrix(Matrix::IDENTITY),
            anchor: 0,
            resampled: false,
            node: None,
            bounds: Rect::default(),
        };
        let mut build = Build {
            items,
            ends: &ends,
            movers: &movers,
            before: &before,
            scale,
            scroll,
            scrolls,
            sticky: StickyCache::default(),
            placed_at: vec![Matrix::IDENTITY],
            scene: Scene {
                spaces: vec![root],
                clips: Vec::new(),
                layers: Vec::new(),
                steps: Vec::new(),
                live: false,
            },
            surfaces: vec![Vec::new()],
            open: Vec::new(),
        };
        let state = State {
            space: 0,
            local: Matrix::IDENTITY,
            wraps: Vec::new(),
            clip: None,
            outer_clip: None,
        };
        // The page is there also when nothing is drawn below a mover.
        build.new_layer(&state)?;
        build.walk(0..items.len(), &state)?;
        build.finish();
        Ok(build.scene)
    }

    /// The transforms from the coordinates of the spaces to those of the page's
    /// list, at the viewport scroll offset `scroll`.
    pub(super) fn places(&self, scroll: Point) -> Vec<Matrix> {
        let mut sticky = StickyCache::default();
        let mut places: Vec<Matrix> = Vec::with_capacity(self.spaces.len());
        for space in &self.spaces {
            let around = places
                .get(space.parent)
                .copied()
                .unwrap_or(Matrix::IDENTITY);
            places.push(space.place(&around, scroll, &mut sticky));
        }
        places
    }
}

impl Space {
    fn place(&self, around: &Matrix, scroll: Point, sticky: &mut StickyCache) -> Matrix {
        let outer = around.multiply(&self.local);
        self.transform.resolve_with(&outer, scroll, sticky)
    }
}

/// True if the offset of a sticky box depends on the scroll offset of the
/// viewport.
fn follows_viewport(sticky: &StickyConstraints) -> bool {
    let shifts = [&sticky.shift_box, &sticky.shift_containing_block];
    sticky.scrollport.is_none() || shifts.into_iter().flatten().any(|s| follows_viewport(s))
}

/// A group around a place in the list, for [`find_movers`].
#[derive(Clone, Copy, Default)]
struct Around {
    /// Inside a transform that does not only move its content.
    resampled: bool,
    /// Inside such a transform, and inside a clip there.
    clipped: bool,
    /// Inside a sticky box of a scroll container in the page, which is one piece of
    /// content.
    piece: bool,
    /// The number of groups around that a `backdrop-filter` counts.
    groups: u32,
    /// The number of the outermost group that is drawn as one (from 1 on), as
    /// `groups` counts them; 0 for none.
    solid: u32,
}

impl Around {
    /// The innermost group is drawn as one.
    fn make_solid(&mut self) {
        if self.solid == 0 {
            self.solid = self.groups.max(1);
        }
    }
}

/// The videos and canvases of `items` that get a layer of their own, in order.
pub(super) fn live_items(items: &[DisplayItem], images: &dyn ImageSource) -> Vec<usize> {
    let live = items.iter().enumerate().filter(|(_, item)| match item {
        DisplayItem::Image { image, rect, .. } => {
            rect.width * rect.height >= MIN_LIVE_AREA && images.is_live(image)
        }
        _ => false,
    });
    live.map(|(i, _)| i).take(MAX_LIVE).collect()
}

/// The items that start a mover, and those of the items `live` that can be layers.
fn find_movers(items: &[DisplayItem], live: &[usize]) -> Result<Vec<bool>, Undivided> {
    let mut movers = vec![false; items.len()];
    let mut stack = vec![Around::default()];
    let mut live = live.iter().copied().peekable();
    for (i, (item, mover)) in items.iter().zip(&mut movers).enumerate() {
        let around = stack.last().copied().unwrap_or_default();
        let mut inside = around;
        match item {
            DisplayItem::PushTransform {
                transform,
                fixed_bounds,
                composited,
                ..
            } => {
                let follows = match transform {
                    GroupTransform::Matrix(_) => false,
                    GroupTransform::Fixed => true,
                    GroupTransform::Sticky(s) => follows_viewport(s),
                };
                if follows {
                    if around.solid > 0 || around.resampled || around.piece {
                        return Err(Undivided::MovesInGroup);
                    }
                    *mover = true;
                } else if let GroupTransform::Matrix(m) = transform {
                    *mover = *composited
                        && fixed_bounds.is_none()
                        && around.solid == 0
                        && !around.clipped
                        && m.is_finite();
                    if !m.is_translation() {
                        inside.resampled = true;
                        inside.clipped = false;
                    }
                } else {
                    inside.piece = true;
                }
            }
            DisplayItem::PushClip(_) => inside.clipped |= around.resampled,
            DisplayItem::PushOpacity { blend, .. } => {
                inside.groups += 1;
                if *blend != MixBlendMode::Normal {
                    inside.make_solid();
                }
            }
            DisplayItem::PushFilter { .. } | DisplayItem::PushMask { .. } => {
                inside.groups += 1;
                inside.make_solid();
            }
            DisplayItem::PushSvgClip { backdrop_root, .. } => {
                inside.groups += u32::from(*backdrop_root);
                inside.clipped |= around.resampled;
                if *backdrop_root || rounded_box(item).is_none() {
                    inside.make_solid();
                }
            }
            DisplayItem::BackdropFilter { layers, .. } => {
                // The group whose pixels it reads (0 for the page).
                let root = around.groups.saturating_sub(u32::from(*layers));
                let inside_solid = around.solid > 0 && root >= around.solid;
                *mover = !around.resampled && !inside_solid;
                if *mover && around.solid > 0 {
                    return Err(Undivided::ReadsBelow);
                }
            }
            DisplayItem::PushViewportClip => {}
            DisplayItem::Image { .. } => {
                if live.next_if_eq(&i).is_some() {
                    *mover = around.solid == 0 && !around.resampled && !around.piece;
                }
                continue;
            }
            DisplayItem::PopClip
            | DisplayItem::PopOpacity
            | DisplayItem::PopFilter
            | DisplayItem::PopMask
            | DisplayItem::PopSvgClip
            | DisplayItem::PopTransform => {
                stack.pop();
                continue;
            }
            _ => continue,
        }
        if !matches!(item, DisplayItem::BackdropFilter { .. }) {
            stack.push(inside);
        }
    }
    Ok(movers)
}

/// The box and the radii of a rounded overflow clip, in the coordinates of the
/// list: a clip path that is one rounded rectangle.
fn rounded_box(item: &DisplayItem) -> Option<(Rect, Radii)> {
    use PathSegment::{Close, CubicTo, LineTo, MoveTo};
    /// The distance of the control points of a quarter of a circle.
    const KAPPA: f32 = 0.552_284_8;

    let DisplayItem::PushSvgClip {
        clip, transform, ..
    } = item
    else {
        return None;
    };
    let [shape] = clip.shapes.as_slice() else {
        return None;
    };
    let plain = clip.outer.is_none() && shape.clip.is_none();
    if !plain || !transform.is_translation() || !shape.transform.is_translation() {
        return None;
    }
    let &[
        MoveTo(start),
        LineTo(top),
        CubicTo(c1, _, right_top),
        LineTo(right),
        CubicTo(_, _, bottom_right),
        LineTo(bottom),
        CubicTo(_, _, left_bottom),
        LineTo(left),
        CubicTo(_, c2, end),
        Close,
    ] = shape.path.segments()
    else {
        return None;
    };
    let (x0, y0, x1, y1) = (left_bottom.x, start.y, right_top.x, bottom_right.y);
    let radii = [
        (start.x - x0, left.y - y0),
        (x1 - top.x, right_top.y - y0),
        (x1 - bottom_right.x, y1 - right.y),
        (bottom.x - x0, y1 - left_bottom.y),
    ];
    // The curves are those of ellipses: the control points of two of them, and
    // the straight sides.
    let near = |a: f32, b: f32| (a - b).abs() <= 0.01 + 1e-4 * (x1 - x0 + y1 - y0).abs();
    let ellipses = near(c1.x, top.x + radii[1].0 * KAPPA)
        && near(c1.y, y0)
        && near(c2.x, start.x - radii[0].0 * KAPPA)
        && near(c2.y, y0)
        && near(end.x, start.x)
        && near(top.y, y0)
        && near(right.x, x1)
        && near(bottom.y, y1)
        && near(left.x, x0);
    let sound = radii.iter().all(|(h, v)| *h >= 0.0 && *v >= 0.0) && x1 > x0 && y1 > y0;
    let moved = Point::new(
        transform.e + shape.transform.e,
        transform.f + shape.transform.f,
    );
    (ellipses && sound).then(|| (Rect::new(x0, y0, x1 - x0, y1 - y0).translate(moved), radii))
}

/// The open groups at a place of the walk.
#[derive(Clone)]
struct State {
    space: usize,
    /// From the current coordinates to those of the space.
    local: Matrix,
    /// The groups of the space that are open here and that a layer opens again:
    /// their items.
    wraps: Vec<usize>,
    /// All clips around, and those outside the space.
    clip: Option<usize>,
    outer_clip: Option<usize>,
}

/// Something in a surface: a step that content can not be moved below when it
/// overlaps.
struct Placed {
    /// The layer, if it is one.
    layer: Option<usize>,
    /// Where it draws, in the coordinates of the page's list.
    areas: Vec<Rect>,
    /// The anchor of its space.
    anchor: usize,
    /// It is a video or a canvas in a layer of its own.
    live: bool,
}

/// The list of a layer while the walk fills it.
#[derive(Default)]
struct Open {
    items: Vec<DisplayItem>,
    /// The groups that are open at its end.
    wraps: Vec<usize>,
}

struct Build<'a> {
    items: &'a [DisplayItem],
    ends: &'a [usize],
    movers: &'a [bool],
    /// The number of movers before each item.
    before: &'a [u32],
    scale: f32,
    scroll: Point,
    scrolls: Scrolls,
    sticky: StickyCache,
    /// The transform of each space to the page's list, now.
    placed_at: Vec<Matrix>,
    scene: Scene,
    /// What the open surfaces hold: the target first, then the open groups.
    surfaces: Vec<Vec<Placed>>,
    /// The lists of the layers.
    open: Vec<Open>,
}

impl Build<'_> {
    /// The number of movers inside the group that starts at `i`.
    fn movers_inside(&self, i: usize) -> bool {
        let end = self.ends.get(i).copied().unwrap_or(i);
        let at = |k: usize| self.before.get(k).copied().unwrap_or(0);
        end > i && at(end) > at(i + 1)
    }

    fn walk(&mut self, range: std::ops::Range<usize>, state: &State) -> Result<(), Undivided> {
        let mut i = range.start;
        while i < range.end {
            let Some(item) = self.items.get(i) else {
                break;
            };
            let end = self.ends.get(i).copied().unwrap_or(0).max(i);
            let mover = self.movers.get(i).copied().unwrap_or(false);
            let inside = i + 1..end;
            match item {
                DisplayItem::HitRegion { .. } | DisplayItem::HitShape { .. } => {}
                DisplayItem::PushTransform { .. } if mover => self.mover(i, inside, state)?,
                DisplayItem::PushTransform {
                    transform: GroupTransform::Matrix(m),
                    ..
                } if m.is_translation() || self.movers_inside(i) => {
                    let mut state = state.clone();
                    state.local = state.local.multiply(m);
                    state.wraps.push(i);
                    self.walk(inside, &state)?;
                }
                DisplayItem::PushClip(_) | DisplayItem::PushViewportClip => {
                    let mut state = state.clone();
                    state.wraps.push(i);
                    if self.movers_inside(i) {
                        self.add_clip(item, &mut state)?;
                    }
                    self.walk(inside, &state)?;
                }
                DisplayItem::PushSvgClip { .. } if self.movers_inside(i) => {
                    let mut state = state.clone();
                    state.wraps.push(i);
                    self.add_clip(item, &mut state)?;
                    self.walk(inside, &state)?;
                }
                DisplayItem::PushOpacity { opacity, .. } if self.movers_inside(i) => {
                    self.group(*opacity, inside, state)?;
                }
                DisplayItem::BackdropFilter { .. } if mover => self.backdrop(item, state)?,
                DisplayItem::Image { .. } if mover && self.can_live(i, state) => {
                    self.live(i, state)?;
                }
                _ => self.content(i..end + 1, state)?,
            }
            i = end + 1;
        }
        Ok(())
    }

    /// A transform group that starts a space of its own.
    fn mover(
        &mut self,
        i: usize,
        inside: std::ops::Range<usize>,
        state: &State,
    ) -> Result<(), Undivided> {
        let Some(DisplayItem::PushTransform {
            transform, bounds, ..
        }) = self.items.get(i)
        else {
            return Ok(());
        };
        let (composited, moves) = match transform {
            GroupTransform::Matrix(m) => (true, m.is_translation()),
            GroupTransform::Fixed | GroupTransform::Sticky(_) => (false, true),
        };
        let index = self.scene.spaces.len();
        let around = self.scene.spaces.get(state.space);
        let node = self.items.get(inside.clone()).and_then(|items| {
            items.iter().find_map(|item| match item {
                DisplayItem::HitRegion { node, .. }
                | DisplayItem::HitShape { node, .. }
                | DisplayItem::Frame { node, .. } => Some(*node),
                _ => None,
            })
        });
        let space = Space {
            parent: state.space,
            local: state.local,
            transform: transform.clone(),
            anchor: if composited {
                around.map_or(0, |s| s.anchor)
            } else {
                index
            },
            resampled: !moves
                || !state.local.is_translation()
                || around.is_some_and(|s| s.resampled),
            node,
            bounds: *bounds,
        };
        let at = self.placed_at.get(state.space).copied();
        let at = at.unwrap_or(Matrix::IDENTITY);
        self.placed_at
            .push(space.place(&at, self.scroll, &mut self.sticky));
        self.scene.spaces.push(space);
        let state = State {
            space: index,
            local: Matrix::IDENTITY,
            wraps: Vec::new(),
            clip: state.clip,
            outer_clip: state.clip,
        };
        if !composited {
            return self.walk(inside, &state);
        }
        // The opacity of the element is animated too: it applies to the layer.
        let (content, opacity) = own_opacity(self.items, inside.clone());
        if content == inside {
            self.walk(inside, &state)
        } else {
            self.group(opacity, content, &state)
        }
    }

    /// A group that is drawn with an opacity.
    fn group(
        &mut self,
        opacity: f32,
        inside: std::ops::Range<usize>,
        state: &State,
    ) -> Result<(), Undivided> {
        if self.surfaces.len() > MAX_GROUPS {
            return Err(Undivided::TooMany);
        }
        self.step(SceneStep::Push)?;
        self.surfaces.push(Vec::new());
        self.walk(inside, state)?;
        self.step(SceneStep::Pop(opacity.clamp(0.0, 1.0)))?;
        // What is painted later does not go below the group.
        let inner = self.surfaces.pop().unwrap_or_default();
        if let Some(outer) = self.surfaces.last_mut() {
            outer.extend(inner.into_iter().map(|p| Placed { layer: None, ..p }));
        }
        Ok(())
    }

    fn step(&mut self, step: SceneStep) -> Result<(), Undivided> {
        if self.scene.steps.len() >= MAX_STEPS {
            return Err(Undivided::TooMany);
        }
        self.scene.steps.push(step);
        Ok(())
    }

    /// Adds the clip that `item` starts to `state`.
    fn add_clip(&mut self, item: &DisplayItem, state: &mut State) -> Result<(), Undivided> {
        let (rect, radii) = match item {
            DisplayItem::PushClip(rect) => (*rect, None),
            DisplayItem::PushViewportClip => {
                // Only the rounded clips stay (they are groups, not clips).
                let mut kept = None;
                let mut at = state.clip;
                let mut rounded = Vec::new();
                while let Some(clip) = at.and_then(|c| self.scene.clips.get(c)).copied() {
                    if clip.radii.is_some() {
                        rounded.push(clip);
                    }
                    at = clip.outer;
                }
                for clip in rounded.into_iter().rev() {
                    self.scene.clips.push(SceneClip {
                        outer: kept,
                        ..clip
                    });
                    kept = Some(self.scene.clips.len() - 1);
                }
                state.clip = kept;
                return Ok(());
            }
            other => {
                let (rect, radii) = rounded_box(other).ok_or(Undivided::MovesInGroup)?;
                (rect, Some(radii))
            }
        };
        let outer = state.clip.and_then(|c| self.scene.clips.get(c));
        let rounded = outer.map_or(0, |c| c.rounded) + usize::from(radii.is_some());
        // One more for the box of a rounded backdrop.
        if rounded >= MAX_ROUNDED {
            return Err(Undivided::TooMany);
        }
        self.scene.clips.push(SceneClip {
            outer: state.clip,
            space: state.space,
            local: state.local,
            rect,
            radii,
            rounded,
        });
        state.clip = Some(self.scene.clips.len() - 1);
        Ok(())
    }

    /// Where `rect` (the coordinates of `state`) shows, in the coordinates of the
    /// page's list.
    fn area(&self, rect: Rect, state: &State) -> Rect {
        let to_page = |space: usize, local: &Matrix, rect: &Rect| {
            let place = self.placed_at.get(space).copied();
            place
                .unwrap_or(Matrix::IDENTITY)
                .multiply(local)
                .map_visible(rect)
        };
        let mut area = Some(to_page(state.space, &state.local, &rect));
        let mut clip = state.clip;
        while let Some(c) = clip.and_then(|c| self.scene.clips.get(c)) {
            let shown = to_page(c.space, &c.local, &c.rect);
            area = area.and_then(|a| a.intersection(&shown));
            clip = c.outer;
        }
        area.unwrap_or_default()
    }

    /// True if one of the boxes `placed` overlaps `area` of a space with the
    /// anchor `anchor`, now or after a scroll.
    fn overlaps(&self, placed: &Placed, area: &Rect, anchor: usize) -> bool {
        let apart = placed.anchor != anchor;
        placed.areas.iter().any(|a| {
            // One px more on each side: boxes grow when they are snapped.
            let columns = a.x < area.right() + 1.0 && area.x < a.right() + 1.0;
            let rows = a.y < area.bottom() + 1.0 && area.y < a.bottom() + 1.0;
            (columns || apart && self.scrolls.x) && (rows || apart && self.scrolls.y)
        })
    }

    fn anchor(&self, space: usize) -> usize {
        self.scene.spaces.get(space).map_or(0, |s| s.anchor)
    }

    /// Puts the items `range` (one item, or a group) into a layer.
    fn content(&mut self, range: std::ops::Range<usize>, state: &State) -> Result<(), Undivided> {
        let Some(items) = self.items.get(range) else {
            return Ok(());
        };
        let Some(bounds) = piece_bounds(items) else {
            return Ok(());
        };
        let area = self.area(bounds, state);
        let anchor = self.anchor(state.space);
        let surface = self.surfaces.last().map_or(&[][..], Vec::as_slice);
        let mut found = None;
        for (k, placed) in surface.iter().enumerate().rev() {
            let layer = placed.layer.and_then(|l| self.scene.layers.get(l));
            if layer.is_some_and(|l| l.space == state.space && l.clip == state.outer_clip) {
                found = Some(k);
            }
            if self.overlaps(placed, &area, anchor) {
                break;
            }
        }
        // It reads all that is below it: that must be in its layer. No other layer overlaps it if the
        // search came to the first one.
        if reads_below(items) && found != Some(0) {
            return Err(Undivided::ReadsBelow);
        }
        let at = match found {
            Some(k) => k,
            None => self.new_layer(state)?,
        };
        let surface = self.surfaces.last_mut();
        let Some(placed) = surface.and_then(|s| s.get_mut(at)) else {
            return Ok(());
        };
        if placed.areas.len() >= MAX_AREAS {
            let whole = placed.areas.drain(..).reduce(|a, b| a.union(&b));
            placed.areas.extend(whole);
        }
        placed.areas.push(area);
        if let Some(layer) = placed.layer {
            self.append(layer, items, bounds, state);
        }
        Ok(())
    }

    /// True if the video or canvas `i` does not overlap another one that is a layer.
    fn can_live(&self, i: usize, state: &State) -> bool {
        let items = self.items.get(i..=i).unwrap_or_default();
        let area = piece_bounds(items).map(|bounds| self.area(bounds, state));
        let anchor = self.anchor(state.space);
        let mut others = self.surfaces.iter().flatten().filter(|p| p.live);
        area.is_some_and(|area| !others.any(|p| self.overlaps(p, &area, anchor)))
    }

    /// The video or canvas `i`, in a layer that nothing else goes to.
    fn live(&mut self, i: usize, state: &State) -> Result<(), Undivided> {
        let items = self.items.get(i..=i).unwrap_or_default();
        let Some(bounds) = piece_bounds(items) else {
            return Ok(());
        };
        let area = self.area(bounds, state);
        let at = self.new_layer(state)?;
        let surface = self.surfaces.last_mut();
        let Some(placed) = surface.and_then(|s| s.get_mut(at)) else {
            return Ok(());
        };
        placed.areas.push(area);
        placed.live = true;
        self.scene.live = true;
        if let Some(layer) = placed.layer.take() {
            self.append(layer, items, bounds, state);
        }
        Ok(())
    }

    /// A new layer on top of the innermost surface; its place there.
    fn new_layer(&mut self, state: &State) -> Result<usize, Undivided> {
        let layer = self.scene.layers.len();
        self.step(SceneStep::Layer {
            layer,
            opacity: 1.0,
        })?;
        self.scene.layers.push(Layer {
            list: Arc::new(DisplayList { items: Vec::new() }),
            space: state.space,
            clip: state.outer_clip,
            scale: self.layer_scale(state.space),
            bounds: Rect::default(),
            key: self.key(state.space),
        });
        self.open.push(Open::default());
        let anchor = self.anchor(state.space);
        let Some(surface) = self.surfaces.last_mut() else {
            return Ok(0);
        };
        surface.push(Placed {
            layer: Some(layer),
            areas: Vec::new(),
            anchor,
            live: false,
        });
        Ok(surface.len() - 1)
    }

    /// The name of a new layer of `space`.
    fn key(&self, space: usize) -> LayerKey {
        let name = |s: &Space| {
            let kind = match &s.transform {
                GroupTransform::Matrix(_) => 0u8,
                GroupTransform::Fixed => 1,
                GroupTransform::Sticky(_) => 2,
            };
            (kind, s.node)
        };
        let spaces = &self.scene.spaces;
        let (kind, node) = spaces.get(space).map_or((0, None), name);
        let same = |s: &&Space| name(s) == (kind, node);
        LayerKey {
            // The page is not a composited group without nodes.
            kind: if space == 0 { 3 } else { kind },
            node,
            twin: spaces.iter().take(space).filter(same).count() as u32,
            number: self
                .scene
                .layers
                .iter()
                .filter(|l| l.space == space)
                .count() as u32,
        }
    }

    /// Layer px for each unit of the coordinates of `space`.
    ///
    /// An animation of the scale must not draw the layer again in each frame, so
    /// the scale is rounded up to a power of two. A large layer would have up to
    /// four times the pixels that show: it has four steps between these powers.
    /// With a perspective, the nearest corner decides, and the scale is at least
    /// that of the page, as for the layers of a raster.
    fn layer_scale(&self, space: usize) -> f32 {
        let resampled = self.scene.spaces.get(space).filter(|s| s.resampled);
        let place = self.placed_at.get(space);
        let Some((space, place)) = resampled.zip(place) else {
            return self.scale;
        };
        let factor = if place.is_affine() {
            place.max_scale()
        } else {
            place.max_scale_in(&space.bounds).max(1.0)
        };
        let even = Matrix::new(factor, 0.0, 0.0, factor, 0.0, 0.0);
        let Some(coarse) = group_layer_scale(self.scale, &even) else {
            return self.scale;
        };
        if space.bounds.width * space.bounds.height * coarse * coarse <= MAX_COARSE {
            return coarse;
        }
        // A little less, so that a scale of 1 with a rounding error stays 1.
        let steps = (factor.log2() * 4.0 - 0.01).ceil().max(0.0);
        (self.scale * (steps / 4.0).exp2()).min(coarse)
    }

    /// Adds `items` with the bounds `bounds` (the coordinates of `state`) to the
    /// list of `layer`.
    fn append(&mut self, layer: usize, items: &[DisplayItem], bounds: Rect, state: &State) {
        let Some(open) = self.open.get_mut(layer) else {
            return;
        };
        let same = open
            .wraps
            .iter()
            .zip(&state.wraps)
            .take_while(|(a, b)| a == b)
            .count();
        close(open, same, self.items);
        for &wrap in state.wraps.iter().skip(same) {
            open.items.extend(self.items.get(wrap).cloned());
            open.wraps.push(wrap);
        }
        open.items.extend_from_slice(items);
        if let Some(layer) = self.scene.layers.get_mut(layer) {
            let bounds = state.local.map_visible(&bounds);
            layer.bounds = if layer.bounds == Rect::default() {
                bounds
            } else {
                layer.bounds.union(&bounds)
            };
        }
    }

    /// Ends the lists of the layers, and draws a group that is one layer without
    /// a surface.
    fn finish(&mut self) {
        for (open, layer) in self.open.iter_mut().zip(&mut self.scene.layers) {
            close(open, 0, self.items);
            let mut items = std::mem::take(&mut open.items);
            // The groups hold less than those of the page's list.
            crate::group_bounds::finish_groups(&mut items);
            layer.list = Arc::new(DisplayList { items });
        }
        let steps = std::mem::take(&mut self.scene.steps);
        let mut folded: Vec<SceneStep> = Vec::with_capacity(steps.len());
        for step in steps {
            let SceneStep::Pop(group) = step else {
                folded.push(step);
                continue;
            };
            match folded.as_slice() {
                [.., SceneStep::Push, SceneStep::Layer { layer, opacity }] => {
                    let layer = SceneStep::Layer {
                        layer: *layer,
                        opacity: opacity * group,
                    };
                    folded.truncate(folded.len() - 2);
                    folded.push(layer);
                }
                [.., SceneStep::Push] => {
                    folded.pop();
                }
                _ => folded.push(step),
            }
        }
        self.scene.steps = folded;
    }

    /// A `backdrop-filter`.
    fn backdrop(&mut self, item: &DisplayItem, state: &State) -> Result<(), Undivided> {
        let DisplayItem::BackdropFilter {
            filter,
            current_color,
            rect,
            radii,
            alpha,
            layers,
        } = item
        else {
            return Ok(());
        };
        // Of the groups that the box started, those are surfaces here that are no
        // masks, filters or clip paths ([`find_movers`]): none.
        let below = u32::from(*layers).min(self.surfaces.len() as u32 - 1);
        self.step(SceneStep::Backdrop(SceneBackdrop {
            filter: Arc::clone(filter),
            current_color: *current_color,
            rect: *rect,
            radii: *radii,
            opacity: *alpha,
            below,
            space: state.space,
            local: state.local,
            clip: state.clip,
        }))?;
        let placed = Placed {
            layer: None,
            areas: vec![self.area(*rect, state)],
            anchor: self.anchor(state.space),
            live: false,
        };
        if let Some(surface) = self.surfaces.last_mut() {
            surface.push(placed);
        }
        Ok(())
    }
}

/// Ends the open groups of a layer's list down to the first `keep`.
fn close(open: &mut Open, keep: usize, items: &[DisplayItem]) {
    while open.wraps.len() > keep {
        let Some(wrap) = open.wraps.pop() else {
            break;
        };
        open.items.push(match items.get(wrap) {
            Some(DisplayItem::PushTransform { .. }) => DisplayItem::PopTransform,
            Some(DisplayItem::PushSvgClip { .. }) => DisplayItem::PopSvgClip,
            _ => DisplayItem::PopClip,
        });
    }
}

/// True if a piece of content reads the pixels that are below it.
fn reads_below(items: &[DisplayItem]) -> bool {
    filters_backdrop(items) || blends(items)
}

/// True if a `backdrop-filter` in the piece reads more than the piece.
fn filters_backdrop(items: &[DisplayItem]) -> bool {
    // The groups that a `backdrop-filter` counts, as in `find_movers`.
    let mut groups = Vec::new();
    let mut depth = 0u32;
    for item in items {
        match item {
            DisplayItem::BackdropFilter { layers, .. } if u32::from(*layers) >= depth => {
                return true;
            }
            DisplayItem::PushOpacity { .. }
            | DisplayItem::PushFilter { .. }
            | DisplayItem::PushMask { .. } => depth += 1,
            DisplayItem::PopOpacity | DisplayItem::PopFilter | DisplayItem::PopMask => {
                depth = depth.saturating_sub(1);
            }
            DisplayItem::PushSvgClip { backdrop_root, .. } => {
                groups.push(*backdrop_root);
                depth += u32::from(*backdrop_root);
            }
            DisplayItem::PopSvgClip => {
                depth = depth.saturating_sub(u32::from(groups.pop().unwrap_or(false)));
            }
            _ => {}
        }
    }
    false
}

/// True if a piece of content blends with what is below it.
fn blends(items: &[DisplayItem]) -> bool {
    // Groups that blend inside an opacity group, a mask or a filter blend with
    // that group. Inside one of their own kind too.
    matches!(
        items.first(),
        Some(DisplayItem::PushOpacity { blend, .. }) if *blend != MixBlendMode::Normal
    ) || matches!(
        items.first(),
        Some(
            DisplayItem::PushTransform { .. }
                | DisplayItem::PushSvgClip {
                    backdrop_root: false,
                    ..
                }
        )
    ) && blends_inside(items)
}

/// True if a group inside the transform or the rounded clip `items` blends with
/// what is below it.
fn blends_inside(items: &[DisplayItem]) -> bool {
    let mut depth = 0usize;
    for item in items {
        match item {
            DisplayItem::PushOpacity { blend, .. } => {
                if depth == 0 && *blend != MixBlendMode::Normal {
                    return true;
                }
                depth += 1;
            }
            DisplayItem::PushFilter { .. } | DisplayItem::PushMask { .. } => depth += 1,
            DisplayItem::PopOpacity | DisplayItem::PopFilter | DisplayItem::PopMask => {
                depth = depth.saturating_sub(1);
            }
            _ => {}
        }
    }
    false
}

/// An area that holds what a piece of content draws (its own coordinates).
fn piece_bounds(items: &[DisplayItem]) -> Option<Rect> {
    let bounds = match items.first()? {
        DisplayItem::PushTransform {
            transform: GroupTransform::Matrix(m),
            bounds,
            ..
        } => m.map_visible(bounds),
        DisplayItem::PushTransform {
            transform: GroupTransform::Sticky(s),
            bounds,
            ..
        } => {
            let (low, high) = s.offset_range_with(&mut StickyCache::default());
            Rect::new(
                bounds.x + low.x,
                bounds.y + low.y,
                bounds.width + high.x - low.x,
                bounds.height + high.y - low.y,
            )
        }
        DisplayItem::PushOpacity { bounds, .. }
        | DisplayItem::PushMask { bounds, .. }
        | DisplayItem::PushSvgClip { bounds, .. } => *bounds,
        DisplayItem::PushFilter { bounds, filter, .. } => {
            crate::filter::css_output(*bounds, filter)
        }
        other => other.bounds()?,
    };
    let finite = [bounds.x, bounds.y, bounds.width, bounds.height]
        .iter()
        .all(|v| v.is_finite());
    (finite && bounds.width > 0.0 && bounds.height > 0.0).then_some(bounds)
}
