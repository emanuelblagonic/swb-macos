//! The damage of a frame after a scroll of the viewport (ADR 0044 section
//! 23): the caller moves the pixels of the last frame by
//! the scroll distance ([`Shift::apply`]) and draws only what a full raster
//! at the new offset would draw differently.
//!
//! The walk of the diff compares the old list with the new one as before,
//! both at the new scroll offset: what moves with the page has moved with
//! the pixels. On top of the changes it adds damage for what is equal in the
//! two lists and still has other pixels:
//!
//! - fixed boxes, and sticky boxes whose offset changed: every item at its
//!   old place (moved with the pixels) and at its new place;
//! - what the edge of the viewport cuts. The *kept area* is the part of the
//!   viewport whose pixels moved inside it. An anti-aliased path that
//!   reaches out of it was cut by the edge of the old pixmap, or is cut by
//!   the edge of the new one, and tiny-skia gives its curves other coverage
//!   then: the corners of rounded boxes, borders and clips, and other paths
//!   as a whole. Groups whose layer or work depends on the visible part (a
//!   transform that is not a translation, a mask, a `backdrop-filter`,
//!   tiled gradients, frames) are damage as a whole when they are cut. In a
//!   filter group the layer reaches beyond the viewport by what the filter
//!   reads, so the edge is that much farther out;
//! - items whose rectangle snaps to other device pixels at the new offset
//!   (coordinates that the scale puts between two pixels);
//! - gradients with hard stops, whose edge depends on the rounding of the
//!   position.
//!
//! What stays different, and is accepted: the positions of curves, scaled
//! images and gradients are `f32` device px, so the same drawing at another
//! row can round differently. A kept pixel of such a drawing can be off by
//! what the oracles allow (`tests/common/damage.rs` of the engine). The
//! errors do not add up: a kept pixel is the pixel of a full raster at the
//! offset at which it was drawn.

use swb_layout::svg::PathSegment;
use swb_layout::{Matrix, Point, PositionedGlyph, Rect, has_rounded_corner};
use swb_style::BorderStyle;
use tiny_skia::Pixmap;

use super::{
    Damage, ListDamage, MAX_BACKDROP_ROUNDS, MAX_LOOSE_RECTS, Side, State, Walk, Which, contains,
    hold_boxes, merge_pairs, on_grid, overlaps, pixel_rect, walk_lists,
};
use crate::display_list::{DisplayItem, DisplayList};
use crate::filter;
use crate::raster::{
    MAX_GRADIENT_TILES, PixelRect, RasterParams, has_hard_stop, is_tiled, snap, snap_by_size,
    snap_out, subpixel_position,
};

/// The most rectangles of damage after a scroll: they are cut into disjoint
/// pieces (a sidebar and the exposed strip below it), not merged into their
/// bounding box.
pub const MAX_SCROLL_RECTS: usize = 48;

/// The most boxes of curves of a clip path that count one by one; with
/// more, the whole group is damage.
const MAX_CURVES: usize = 16;

/// How far the pixels of the last frame move, in whole device px: the pixel
/// at (`x + dx`, `y + dy`) goes to (`x`, `y`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Shift {
    /// The columns (positive after a scroll to the right).
    pub dx: i32,
    /// The rows (positive after a scroll down).
    pub dy: i32,
}

impl Shift {
    /// The shift between two rasters of a viewport whose parameters differ
    /// in the scroll offset only, if it is a whole number of device px on
    /// both axes.
    pub fn between(from: RasterParams, to: RasterParams) -> Option<Shift> {
        // Far below the snapping of any coordinate, and above the error of
        // the product of an offset and a scale like 1.1.
        const EPSILON: f64 = 1e-4;
        let viewports = from.scroll == from.viewport_scroll && to.scroll == to.viewport_scroll;
        if !viewports || from.scale.to_bits() != to.scale.to_bits() {
            return None;
        }
        let whole = |from: f32, to_: f32| {
            let d = (f64::from(to_) - f64::from(from)) * f64::from(to.scale);
            let rounded = d.round();
            ((d - rounded).abs() < EPSILON && rounded.abs() < 1e6).then_some(rounded as i32)
        };
        Some(Shift {
            dx: whole(from.scroll.x, to.scroll.x)?,
            dy: whole(from.scroll.y, to.scroll.y)?,
        })
    }

    /// True if pixels of a target of `size` stay inside it.
    pub fn keeps_pixels(self, (width, height): (u32, u32)) -> bool {
        self.dx.unsigned_abs() < width && self.dy.unsigned_abs() < height
    }

    /// Moves the pixels of `target`. The pixels of the exposed strips keep
    /// old values.
    pub fn apply(self, target: &mut Pixmap) {
        let size = (target.width(), target.height());
        if !self.keeps_pixels(size) {
            return;
        }
        let (width, height) = (size.0 as usize * 4, size.1 as usize);
        let rows = height - self.dy.unsigned_abs() as usize;
        // The rows that move, first at the source and at the target.
        let (from, to) = if self.dy >= 0 {
            (self.dy as usize, 0)
        } else {
            (0, self.dy.unsigned_abs() as usize)
        };
        let data = target.data_mut();
        if self.dx == 0 {
            data.copy_within(from * width..(from + rows) * width, to * width);
            return;
        }
        let columns = width - self.dx.unsigned_abs() as usize * 4;
        let (left_from, left_to) = if self.dx >= 0 {
            (self.dx as usize * 4, 0)
        } else {
            (0, self.dx.unsigned_abs() as usize * 4)
        };
        let mut copy = |row: usize| {
            let start = (from + row) * width + left_from;
            data.copy_within(start..start + columns, (to + row) * width + left_to);
        };
        if self.dy >= 0 {
            (0..rows).for_each(&mut copy);
        } else {
            (0..rows).rev().for_each(&mut copy);
        }
    }

    /// The strips of a target of `size` that the shift exposes.
    fn exposed(self, (width, height): (u32, u32)) -> [PixelRect; 2] {
        let (dx, dy) = (self.dx.unsigned_abs(), self.dy.unsigned_abs());
        let (top, left) = (height.saturating_sub(dy), width.saturating_sub(dx));
        [
            if self.dy >= 0 {
                PixelRect::from_edges(0, top, width, height)
            } else {
                PixelRect::from_edges(0, 0, width, dy.min(height))
            },
            if self.dx >= 0 {
                PixelRect::from_edges(left, 0, width, height)
            } else {
                PixelRect::from_edges(0, 0, dx.min(width), height)
            },
        ]
    }
}

/// The scroll between the two lists of a walk.
#[derive(Clone, Copy, Debug)]
pub(super) struct Scrolled {
    /// The viewport scroll offsets of the old and of the new list.
    scroll: [Point; 2],
    scale: f32,
    /// The [`Shift`] in device px.
    shift: Point,
    /// The part of the viewport whose pixels were inside it before the
    /// scroll (device px at the new offset).
    kept: Rect,
}

/// Where the edges of the viewport cut the content of a group.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Cut {
    /// How far the layers of the enclosing filter groups reach beyond the
    /// viewport (device px): left, top, right, bottom.
    reach: [f32; 4],
    /// True inside a layer that both frames draw in the same way,
    /// independent of the edges of the viewport.
    whole: bool,
}

/// What a scroll does to a group that is equal in both lists.
pub(super) enum Group {
    /// It moves with the page: the walk goes on inside, in this state.
    Moves(State),
    /// Its items are damage at their old and new places.
    Items,
    /// The whole group is damage.
    Whole,
}

/// Where a rectangle is relative to the kept area.
#[derive(PartialEq, Eq)]
enum Part {
    /// No kept pixel shows it.
    Outside,
    /// The edges of the viewport do not cut it, before and after.
    Inside,
    Cut,
}

/// The device rectangles in which a full raster of `new` with `to` can
/// differ from the raster of `old` with `from` moved by `shift` (from
/// [`Shift::between`]), without the exposed strips
/// ([`merge_scroll_damage`] adds them), for a target of `size` px.
pub fn scroll_damage(
    old: Side<'_>,
    new: Side<'_>,
    (from, to): (RasterParams, RasterParams),
    shift: Shift,
    size: (u32, u32),
) -> ListDamage {
    let viewport = Rect::new(0.0, 0.0, size.0 as f32, size.1 as f32);
    let shift = Point::new(shift.dx as f32, shift.dy as f32);
    let kept = viewport
        .translate(Point::new(-shift.x, -shift.y))
        .intersection(&viewport)
        .unwrap_or_default();
    let scrolled = Scrolled {
        scroll: [from.scroll, to.scroll],
        scale: to.scale,
        shift,
        kept,
    };
    walk_lists(old, new, to, from.viewport_scroll, Some(scrolled))
}

/// The damage of a list that is drawn over the viewport and does not move
/// with the page (the scroll indicators): the items of `old` at the place
/// that their pixels moved to by `shift`, and those of `new`, in device px
/// for lists in viewport coordinates at `scale`.
pub fn overlay_damage(old: &DisplayList, new: &DisplayList, shift: Shift, scale: f32) -> Vec<Rect> {
    let areas = |list: &DisplayList, dx: f32, dy: f32| -> Vec<Rect> {
        let map = Matrix::new(scale, 0.0, 0.0, scale, -dx, -dy);
        let bounds = list.items.iter().filter_map(DisplayItem::bounds);
        bounds.map(|b| map.map_visible(&b)).collect()
    };
    let mut rects = areas(old, shift.dx as f32, shift.dy as f32);
    rects.extend(areas(new, 0.0, 0.0));
    rects
}

impl Scrolled {
    /// The kept area for content with `cut`: the pixels that the layers of
    /// both frames hold.
    fn kept(&self, cut: &Cut) -> Rect {
        let [left, top, right, bottom] = cut.reach;
        let k = self.kept;
        Rect::new(
            k.x - left,
            k.y - top,
            k.width + left + right,
            k.height + top + bottom,
        )
    }

    /// `rect` (the coordinates of `state`, a translation) in device px, as
    /// the rasterizer computes it: in the old frame, before its pixels
    /// moved, and in the new one. Coordinates between two pixels must round
    /// as they did there, so the move comes after the rounding.
    fn placed(&self, state: &State, rect: Rect) -> [Rect; 2] {
        let s = self.scale;
        let at = |scroll: Point| {
            Rect::new(
                (rect.x + state.list.e - scroll.x) * s,
                (rect.y + state.list.f - scroll.y) * s,
                rect.width * s,
                rect.height * s,
            )
        };
        self.scroll.map(at)
    }

    /// True if `rect` (the coordinates of `state`) snaps to the same pixels
    /// of `kept` before and after the scroll. A tie rounds away from zero,
    /// so an edge between two pixels can snap to the other one when it
    /// passes the edge of the viewport.
    fn snaps_alike(&self, state: &State, kept: &Rect, rect: Rect) -> bool {
        let [old, new] = self.placed(state, rect);
        snapped(old, self.shift, snap).intersection(kept) == snap(new).intersection(kept)
    }

    /// True if the device position of a path that `transform` maps to the
    /// coordinates of `state` moves by exactly the shift. Paths on the pixel
    /// grid (icons) have edges at the ties of the scan conversion, where
    /// the smallest difference changes a row of pixels. At scales 1 and 2
    /// the positions of visible paths are exact, at other scales often not.
    fn moves_exactly(&self, state: &State, transform: &Matrix) -> bool {
        let s = self.scale;
        let [old, new] = self.scroll.map(|scroll| {
            let (x, y) = (state.list.e - scroll.x, state.list.f - scroll.y);
            let m = Matrix::new(s, 0.0, 0.0, s, x * s, y * s).multiply(transform);
            Point::new(m.e, m.f)
        });
        Point::new(old.x - self.shift.x, old.y - self.shift.y) == new
    }

    /// Where the layer of a group is that covers `rect` (device px) inside
    /// the clip of `state`.
    fn part(&self, state: &State, rect: Rect) -> Part {
        let kept = self.kept(&state.cut);
        let shown = match &state.clip {
            Some(clip) => rect.intersection(clip),
            None => Some(rect),
        };
        match shown {
            Some(r) if r.intersection(&kept).is_some() => {
                if self.cuts(&kept, &r) {
                    Part::Cut
                } else {
                    Part::Inside
                }
            }
            _ => Part::Outside,
        }
    }

    /// The visible copies of the `tile` of a gradient that fills `area`, cut
    /// to it (one copy if `area` is inside the tile), if the raster draws
    /// them one by one at every scroll offset ([`MAX_GRADIENT_TILES`]).
    /// `None` if it can draw a rendered tile, which depends on the visible
    /// part.
    fn copies(&self, state: &State, (area, tile): (Rect, Rect)) -> Option<Vec<Rect>> {
        if !is_tiled(area, tile) {
            return Some(vec![area]);
        }
        let kept = self.kept(&state.cut);
        let [_, first] = self.placed(state, tile);
        let most = |kept: f32, shift: f32, tile: f32| ((kept + shift.abs()) / tile).ceil() + 1.0;
        let most = most(kept.width, self.shift.x, first.width)
            * most(kept.height, self.shift.y, first.height);
        // False for NaN.
        let few = most <= MAX_GRADIENT_TILES as f32;
        if !few {
            return None;
        }
        let index = |v: f32| v.floor() as i64;
        let columns =
            index((kept.x - first.x) / first.width)..=index((kept.right() - first.x) / first.width);
        let rows = index((kept.y - first.y) / first.height)
            ..=index((kept.bottom() - first.y) / first.height);
        let copy = |column: i64, row: i64| {
            Rect::new(
                tile.x + column as f32 * tile.width,
                tile.y + row as f32 * tile.height,
                tile.width,
                tile.height,
            )
        };
        let copies = rows.flat_map(|row| columns.clone().map(move |column| copy(column, row)));
        Some(copies.filter_map(|c| c.intersection(&area)).collect())
    }

    /// True if the glyphs of a text at `origin` have the same masks at the
    /// same pixels before and after the scroll: the baseline and the
    /// subpixel positions round at each offset.
    fn text_moves(&self, state: &State, origin: Point, glyphs: &[PositionedGlyph]) -> bool {
        let [old, new] = self.placed(state, Rect::new(origin.x, origin.y, 0.0, 0.0));
        let shift = self.shift;
        let column_moves = |g: &PositionedGlyph| {
            let (before, after) = (old.x + g.x * self.scale, new.x + g.x * self.scale);
            let (column, part) = subpixel_position(before);
            (column - shift.x, part) == subpixel_position(after)
                // Pictures (emoji) start on whole pixels.
                && before.round() - shift.x == after.round()
        };
        old.y.round() - shift.y == new.y.round()
            && (shift.x == 0.0 || glyphs.iter().all(column_moves))
    }

    /// True if `p` (the coordinates of `state`) moves by exactly the shift.
    fn point_moves(&self, state: &State, p: Point) -> bool {
        let [old, new] = self.placed(state, Rect::new(p.x, p.y, 0.0, 0.0));
        (old.x - self.shift.x, old.y - self.shift.y) == (new.x, new.y)
    }

    /// True if the edges of the viewport cut `rect` (device px) before or
    /// after the scroll in a way that the shift changes: it reaches out of
    /// `kept` on an axis of the scroll.
    fn cuts(&self, kept: &Rect, rect: &Rect) -> bool {
        (self.shift.y != 0.0 && (rect.y < kept.y || rect.bottom() > kept.bottom()))
            || (self.shift.x != 0.0 && (rect.x < kept.x || rect.right() > kept.right()))
    }
}

impl Walk<'_> {
    /// What the scroll does to the group or clip that `item` starts, which
    /// is in both lists. Without a scroll, every group is entered.
    pub(super) fn scrolled_group(&mut self, item: &DisplayItem, state: State) -> Group {
        let inside = self.enter(item, state, Which::New);
        let Some(scrolled) = self.scrolled else {
            return Group::Moves(inside);
        };
        if let DisplayItem::PushTransform {
            transform,
            bounds,
            fixed_bounds,
            ..
        } = item
        {
            // A fixed box, or a sticky box whose offset changed.
            if self.resolve(transform, &state, Which::Old) != inside.list {
                return Group::Items;
            }
            if inside.list.is_translation() || state.cut.whole {
                return Group::Moves(inside);
            }
            // The layer holds the visible part of the group, and content
            // fixed to the viewport moves in it.
            let device = self.device(&inside).map_visible(bounds).outset(4.0);
            let whole_group = match scrolled.part(&state, device) {
                Part::Outside => false,
                Part::Inside => {
                    let own = self.resolve(transform, &no_offset(state), Which::New);
                    !scrolled.moves_exactly(&state, &own)
                }
                Part::Cut => true,
            };
            if whole_group || fixed_bounds.is_some() {
                return Group::Whole;
            }
            return Group::Moves(whole(inside));
        }
        if state.cut.whole {
            return Group::Moves(inside);
        }
        match item {
            DisplayItem::PushClip(rect) => {
                let kept = scrolled.kept(&state.cut);
                if scrolled.snaps_alike(&state, &kept, *rect) {
                    Group::Moves(inside)
                } else {
                    Group::Items
                }
            }
            DisplayItem::PushOpacity {
                bounds,
                fixed_bounds: Some(fixed),
                escapes_clips,
                ..
            } => {
                let clip = state.clip.filter(|_| !escapes_clips);
                if self.same_layer(&scrolled, &state, (*bounds, *fixed), clip) {
                    Group::Moves(inside)
                } else {
                    Group::Whole
                }
            }
            DisplayItem::PushFilter {
                filter,
                current_color,
                fixed_bounds,
                ..
            } => {
                if fixed_bounds.is_some() {
                    return Group::Whole;
                }
                let ops = filter::device_ops(filter, *current_color, scrolled.scale);
                let m = filter::backward_reach(&ops);
                let more = [m.left, m.top, m.right, m.bottom].map(|v| v as f32);
                let mut inside = inside;
                for (reach, more) in inside.cut.reach.iter_mut().zip(more) {
                    *reach += more;
                }
                Group::Moves(inside)
            }
            DisplayItem::PushMask { bounds, .. } => {
                let device = self.device(&state).map_visible(bounds);
                match scrolled.part(&state, device) {
                    Part::Cut => Group::Whole,
                    Part::Inside | Part::Outside => Group::Moves(inside),
                }
            }
            DisplayItem::PushSvgClip { .. } => self.scrolled_clip(&scrolled, item, state, inside),
            _ => Group::Moves(inside),
        }
    }

    /// True if the layer of an opacity group with content fixed to the
    /// viewport has the same edges inside the kept area at both offsets:
    /// `bounds` moves with the page, `fixed` (viewport coordinates) does
    /// not.
    fn same_layer(
        &self,
        scrolled: &Scrolled,
        state: &State,
        (bounds, fixed): (Rect, Rect),
        clip: Option<Rect>,
    ) -> bool {
        let kept = scrolled.kept(&state.cut);
        let s = scrolled.scale;
        let empty = |r: &Rect| r.width <= 0.0 || r.height <= 0.0;
        let page = Some(self.device(state).map_visible(&bounds)).filter(|r| !empty(r));
        let fixed = Rect::new(fixed.x * s, fixed.y * s, fixed.width * s, fixed.height * s);
        let layer = |moved: Point| {
            let fixed = Some(fixed.translate(moved)).filter(|r| !empty(r));
            let area = crate::group_bounds::union_areas(page, fixed).map(snap_out)?;
            let area = match &clip {
                Some(clip) => area.intersection(clip)?,
                None => area,
            };
            area.intersection(&kept)
        };
        layer(Point::new(-scrolled.shift.x, -scrolled.shift.y)) == layer(Point::default())
    }

    /// [`Walk::scrolled_group`] for a clip path: where the edges of the
    /// viewport cut it, its curves are damage, and the walk goes on inside
    /// (state `inside`).
    fn scrolled_clip(
        &mut self,
        scrolled: &Scrolled,
        item: &DisplayItem,
        state: State,
        inside: State,
    ) -> Group {
        let DisplayItem::PushSvgClip {
            clip,
            transform,
            bounds,
            ..
        } = item
        else {
            return Group::Moves(inside);
        };
        let device = self.device(&state);
        match scrolled.part(&state, device.map_visible(bounds)) {
            Part::Outside => return Group::Moves(inside),
            _ if !scrolled.moves_exactly(&state, transform) => return Group::Whole,
            Part::Inside => return Group::Moves(inside),
            Part::Cut => {}
        }
        if clip.outer.is_some() || clip.shapes.iter().any(|s| s.clip.is_some()) {
            return Group::Whole;
        }
        let mut curves = Vec::new();
        for shape in &clip.shapes {
            let to_device = device.multiply(transform).multiply(&shape.transform);
            curve_boxes(shape.path.segments(), &to_device, &mut curves);
            if curves.len() > MAX_CURVES {
                return Group::Whole;
            }
        }
        self.add_kept(scrolled, &state, &curves);
        Group::Moves(inside)
    }

    /// Adds the parts of `rects` (device px) that touch the kept area.
    fn add_kept(&mut self, scrolled: &Scrolled, state: &State, rects: &[Rect]) {
        let kept = scrolled.kept(&state.cut);
        for r in rects {
            let r = r.outset(1.0);
            if r.intersection(&kept).is_some() {
                self.add(r, state.clip, state.resampled);
            }
        }
    }

    /// Adds the damage of a drawing item that is equal in both lists, if the
    /// scroll changes its pixels (see the module documentation).
    pub(super) fn scrolled_item(&mut self, item: &DisplayItem, state: State) {
        let Some(scrolled) = self.scrolled else {
            return;
        };
        if state.cut.whole {
            return;
        }
        let Some(bounds) = item.bounds() else {
            return;
        };
        let kept = scrolled.kept(&state.cut);
        let placed = |r: Rect| scrolled.placed(&state, r);
        let [_, device] = placed(bounds);
        let shown = match &state.clip {
            Some(clip) => device.outset(2.0).intersection(&clip.outset(1.0)),
            None => Some(device.outset(2.0)),
        };
        if shown.and_then(|r| r.intersection(&kept)).is_none() {
            return;
        }
        let cut = scrolled.cuts(&kept, &device);
        let same = |r: Rect| scrolled.snaps_alike(&state, &kept, r);
        let exact = |p: Point| scrolled.point_moves(&state, p);
        let moves = match item {
            DisplayItem::Rect { rect, radii, .. } => {
                if same(*rect) && has_rounded_corner(radii) {
                    let sizes = radii.map(|(h, v)| (h * scrolled.scale, v * scrolled.scale));
                    self.corners(&scrolled, &state, placed(*rect)[1], sizes);
                }
                same(*rect)
            }
            // The scales of the parts follow from the snapped area.
            DisplayItem::BorderImage { image, .. } => same(image.area) && !cut,
            DisplayItem::Border { rect, .. } => {
                if same(*rect) {
                    self.scrolled_border(&scrolled, &state, item, placed(*rect)[1]);
                }
                same(*rect)
            }
            DisplayItem::Text { origin, glyphs, .. }
            | DisplayItem::TextStroke { origin, glyphs, .. } => {
                scrolled.text_moves(&state, *origin, glyphs)
            }
            DisplayItem::Image {
                rect, tile, clip, ..
            } => rect.intersection(clip).is_none_or(|area| {
                // The scale of a single image follows from its snapped
                // rectangle, so the parts outside the viewport count too.
                let [old, new] = placed(*tile);
                same(area)
                    && ((is_tiled(area, *tile) && exact(tile.origin()))
                        || (snapped(old, scrolled.shift, snap) == snap(new)
                            && snapped(old, scrolled.shift, snap_by_size) == snap_by_size(new)))
            }),
            DisplayItem::LinearGradient {
                rect,
                tile,
                clip,
                gradient,
                ..
            } => rect.intersection(clip).is_none_or(|area| {
                let copies = scrolled.copies(&state, (area, *tile));
                !has_hard_stop(gradient, *tile)
                    && match copies {
                        // Each copy is a rectangle with its own gradient.
                        Some(copies) => copies.into_iter().all(same),
                        None => !cut && same(area) && exact(tile.origin()),
                    }
            }),
            DisplayItem::RadialGradient {
                rect, tile, clip, ..
            }
            | DisplayItem::ConicGradient {
                rect, tile, clip, ..
            } => rect.intersection(clip).is_none_or(|area| {
                let copies = scrolled.copies(&state, (area, *tile));
                exact(tile.origin())
                    && match copies {
                        Some(copies) => copies.into_iter().all(same),
                        None => !cut && same(area),
                    }
            }),
            DisplayItem::Frame { rect, .. } => {
                // The document of the frame is placed relative to the
                // viewport: exact only for a scale that is a power of two.
                let exact = scrolled.scale.log2().fract() == 0.0;
                same(*rect) && !cut && exact
            }
            DisplayItem::BackdropFilter { rect, .. } => same(*rect) && !cut,
            DisplayItem::FillPath { transform, .. } | DisplayItem::StrokePath { transform, .. } => {
                !cut && scrolled.moves_exactly(&state, transform)
            }
            DisplayItem::Polyline { points, .. } | DisplayItem::Polygon { points, .. } => {
                !cut && points.iter().all(|p| exact(*p))
            }
            _ => !cut,
        };
        if !moves {
            self.item(item, state);
        }
    }

    /// Adds the corners of a box (`rect`, device px, the coordinates before
    /// snapping) with the corner sizes `sizes` (top-left, top-right,
    /// bottom-right, bottom-left) if the edges of the viewport cut the box.
    fn corners(&mut self, scrolled: &Scrolled, state: &State, rect: Rect, sizes: [(f32, f32); 4]) {
        let kept = scrolled.kept(&state.cut);
        let r = snap(rect);
        if !scrolled.cuts(&kept, &r) {
            return;
        }
        let [tl, tr, br, bl] = sizes;
        let boxes = [
            Rect::new(r.x, r.y, tl.0, tl.1),
            Rect::new(r.right() - tr.0, r.y, tr.0, tr.1),
            Rect::new(r.right() - br.0, r.bottom() - br.1, br.0, br.1),
            Rect::new(r.x, r.bottom() - bl.1, bl.0, bl.1),
        ];
        self.add_kept(scrolled, state, &boxes);
    }

    /// Adds what the edges of the viewport change of a border: the corners
    /// (rounded, or cut along the diagonal between two different sides),
    /// and dashed and dotted sides.
    fn scrolled_border(
        &mut self,
        scrolled: &Scrolled,
        state: &State,
        item: &DisplayItem,
        rect: Rect,
    ) {
        let DisplayItem::Border {
            widths,
            colors,
            styles,
            radii,
            ..
        } = item
        else {
            return;
        };
        let kept = scrolled.kept(&state.cut);
        let r = snap(rect);
        if !scrolled.cuts(&kept, &r) {
            return;
        }
        let [top, right, bottom, left] = widths.map(|w| w.max(0.0) * scrolled.scale + 1.0);
        let dashed = |s: &BorderStyle| matches!(s, BorderStyle::Dashed | BorderStyle::Dotted);
        if styles.iter().any(dashed) {
            let sides = [
                Rect::new(r.x, r.y, r.width, top),
                Rect::new(r.right() - right, r.y, right, r.height),
                Rect::new(r.x, r.bottom() - bottom, r.width, bottom),
                Rect::new(r.x, r.y, left, r.height),
            ];
            self.add_kept(scrolled, state, &sides);
        }
        let plain = !has_rounded_corner(radii)
            && colors.iter().all(|c| *c == colors[0])
            && styles.iter().all(|s| *s == styles[0])
            && matches!(styles[0], BorderStyle::Solid | BorderStyle::Double);
        if plain {
            return;
        }
        let s = scrolled.scale;
        let [tl, tr, br, bl] = radii.map(|(h, v)| (h * s, v * s));
        let sizes = [
            (tl.0.max(left), tl.1.max(top)),
            (tr.0.max(right), tr.1.max(top)),
            (br.0.max(right), br.1.max(bottom)),
            (bl.0.max(left), bl.1.max(bottom)),
        ];
        self.corners(scrolled, state, rect, sizes);
    }
}

/// `state` at the origin of the list.
fn no_offset(state: State) -> State {
    State {
        list: Matrix::IDENTITY,
        ..state
    }
}

/// `state` inside a layer that both frames draw in the same way.
fn whole(state: State) -> State {
    State {
        cut: Cut {
            whole: true,
            ..state.cut
        },
        ..state
    }
}

/// `rect` of the old frame (device px) snapped by `how`, then moved with
/// the pixels by `shift`.
fn snapped(rect: Rect, shift: Point, how: impl Fn(Rect) -> Rect) -> Rect {
    how(rect).translate(Point::new(-shift.x, -shift.y))
}

/// Adds the boxes (device px) of the segments of a path that are not
/// horizontal or vertical lines: `to_device` maps the path to device px.
fn curve_boxes(segments: &[PathSegment], to_device: &Matrix, out: &mut Vec<Rect>) {
    let around = |points: &[Point]| {
        let mut device = points.iter().map(|p| to_device.apply(*p));
        let first = device.next().unwrap_or_default();
        let (mut low, mut high) = (first, first);
        for p in device {
            low = Point::new(low.x.min(p.x), low.y.min(p.y));
            high = Point::new(high.x.max(p.x), high.y.max(p.y));
        }
        Rect::new(low.x, low.y, high.x - low.x, high.y - low.y)
    };
    let (mut start, mut at) = (Point::default(), Point::default());
    for segment in segments {
        let (to, area, curve) = match *segment {
            PathSegment::MoveTo(p) => {
                (start, at) = (p, p);
                continue;
            }
            PathSegment::LineTo(p) => (p, around(&[at, p]), false),
            PathSegment::QuadTo(c, p) => (p, around(&[at, c, p]), true),
            PathSegment::CubicTo(c1, c2, p) => (p, around(&[at, c1, c2, p]), true),
            PathSegment::Close => (start, around(&[at, start]), false),
        };
        at = to;
        if curve || (area.width > 1e-3 && area.height > 1e-3) {
            out.push(area);
        }
    }
}

/// The damage of a target of `size` device px after a scroll that moved its
/// pixels by `shift`: the exposed strips, the device rectangles `rects`
/// (from [`scroll_damage`] and [`overlay_damage`]) and the boxes of the
/// backdrop filters that they touch (`boxes`, from
/// [`super::backdrop_boxes`]), as at most [`MAX_SCROLL_RECTS`] rectangles that
/// do not overlap; a full raster if they cover more than three quarters of
/// the target.
pub fn merge_scroll_damage(
    rects: &[Rect],
    boxes: &[Rect],
    shift: Shift,
    size: (u32, u32),
) -> Damage {
    let Some(parts) = scroll_parts(rects, boxes, shift, size) else {
        return Damage::Full;
    };
    let area: u64 = parts.iter().map(PixelRect::area).sum();
    if area.saturating_mul(4) > u64::from(size.0) * u64::from(size.1) * 3 {
        return Damage::Full;
    }
    Damage::Rects(parts)
}

/// The rectangles of [`merge_scroll_damage`], however much they cover;
/// `None` if only a full raster is right.
fn scroll_parts(
    rects: &[Rect],
    boxes: &[Rect],
    shift: Shift,
    size: (u32, u32),
) -> Option<Vec<PixelRect>> {
    let finite = |r: &Rect| [r.x, r.y, r.width, r.height].iter().all(|v| v.is_finite());
    if !shift.keeps_pixels(size) || !rects.iter().all(finite) {
        return None;
    }
    let mut loose: Vec<PixelRect> = rects
        .iter()
        .filter_map(|r| pixel_rect(*r, 1.0, size))
        .collect();
    if loose.len() > MAX_LOOSE_RECTS {
        loose = on_grid(&loose, size);
    }
    loose.extend(shift.exposed(size).into_iter().filter(|r| !r.is_empty()));
    let mut boxes: Vec<PixelRect> = boxes
        .iter()
        .filter_map(|b| pixel_rect(*b, 1.0, size))
        .collect();
    // A backdrop filter reads its whole box: a box that the damage touches
    // is damage, and can touch the next one.
    let mut rounds = 0;
    loop {
        let before = boxes.len();
        let mut touched = Vec::new();
        boxes.retain(|b| {
            let touches = loose.iter().any(|r| overlaps(*r, *b));
            if touches && !loose.iter().any(|r| contains(*r, *b)) {
                touched.push(*b);
            }
            !touches
        });
        loose.extend(touched);
        if boxes.len() == before {
            break;
        }
        rounds += 1;
        if rounds > MAX_BACKDROP_ROUNDS || loose.len() > 4 * MAX_LOOSE_RECTS {
            return None;
        }
    }
    let mut parts = disjoint(&loose);
    if parts.len() > MAX_SCROLL_RECTS {
        // Bounding boxes hold every box that a part held.
        if loose.len() > MAX_LOOSE_RECTS {
            loose = on_grid(&loose, size);
        }
        merge_pairs(&mut loose);
        // They can reach a box that no part touched.
        let mut rounds = 0;
        while hold_boxes(&mut loose, &boxes) {
            rounds += 1;
            if rounds > MAX_BACKDROP_ROUNDS {
                return None;
            }
            merge_pairs(&mut loose);
        }
        parts = loose;
    }
    Some(parts)
}

/// The union of `rects` as rectangles that do not overlap: the rows between
/// two edges of rectangles have the same columns; equal rows are joined.
fn disjoint(rects: &[PixelRect]) -> Vec<PixelRect> {
    let mut edges: Vec<u32> = rects.iter().flat_map(|r| [r.y, r.bottom()]).collect();
    edges.sort_unstable();
    edges.dedup();
    let mut parts: Vec<PixelRect> = Vec::new();
    // The parts of the last rows, which the next rows can continue.
    let mut last = 0..0;
    for rows in edges.windows(2) {
        let (top, bottom) = (rows[0], rows[1]);
        let mut columns: Vec<(u32, u32)> = rects
            .iter()
            .filter(|r| r.y <= top && r.bottom() >= bottom)
            .map(|r| (r.x, r.right()))
            .collect();
        columns.sort_unstable();
        let mut joined: Vec<(u32, u32)> = Vec::new();
        for (from, to) in columns {
            match joined.last_mut() {
                Some(j) if from <= j.1 => j.1 = j.1.max(to),
                _ => joined.push((from, to)),
            }
        }
        let continues = parts.get(last.clone()).is_some_and(|open| {
            open.len() == joined.len()
                && open
                    .iter()
                    .zip(&joined)
                    .all(|(p, j)| p.bottom() == top && (p.x, p.right()) == *j)
        });
        if continues {
            for p in parts.get_mut(last.clone()).unwrap_or_default() {
                p.height = bottom - p.y;
            }
        } else {
            let start = parts.len();
            parts.extend(
                joined
                    .iter()
                    .map(|&(from, to)| PixelRect::from_edges(from, top, to, bottom)),
            );
            last = start..parts.len();
        }
    }
    parts
}

#[cfg(test)]
mod tests;
