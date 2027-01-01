//! The damage of a frame after a scroll of the viewport (ADR 0075): the
//! caller moves the pixels of the last frame by the scroll distance
//! ([`Shift::apply`]) and draws only what a full raster at the new offset
//! draws differently. The result must equal a full raster byte for byte.
//!
//! The walk of the diff compares the old list with the new one as before,
//! both at the new scroll offset: what moves with the page has moved with
//! the pixels. On top of the changes it adds damage for what is equal in the
//! two lists and still has other pixels:
//!
//! - fixed boxes, and sticky boxes whose offset changed: every item at its
//!   old place (moved with the pixels) and at its new place;
//! - what the edge of the viewport cuts. The *kept area* is the part of the
//!   viewport whose pixels moved inside it. A path that reaches out of it
//!   was cut by the edge of the old pixmap, or is cut by the edge of the new
//!   one, and tiny-skia gives its curves other coverage then;
//! - what the rasterizer does not draw the same at two offsets that differ
//!   by whole device px. The rasterizer subtracts the offset (whole device
//!   px) after it has scaled the list coordinates
//!   (`RasterParams::whole_device_scroll`), so the device coordinates of an
//!   item differ by exactly the shift where they are visible. Then:
//!   - rectangles, borders without rounded corners, clips and images snap
//!     to whole pixels: they move if their snapped edges move by the shift
//!     (checked with the arithmetic of the rasterizer);
//!   - glyphs are masks at whole pixels: they move if the baseline and the
//!     subpixel positions round alike (checked in the same way);
//!   - paths (rounded corners, SVG, clip paths) are filled by tiny-skia in
//!     `f32`: the same path with coordinates exactly n px apart gives the
//!     same coverage moved by n px when all its coordinates stay in one
//!     binade of `f32` (between two powers of two) at both offsets
//!     (measured as a black box, ADR 0075). Elsewhere the rounding of a sum
//!     can differ: the curves are damage;
//!   - images scale by a power of two (1, 2, 4, ...) or are damage: the
//!     sample positions of other scales round differently at each offset
//!     (measured); so are linear gradients (tiny-skia's shader), strokes
//!     that the rasterizer builds in device px (dashed borders, the marks of
//!     controls), transforms that are not translations (their layer is
//!     resampled), masks and frames;
//!   - a border image is damage: the scales of its parts and the starts of their copies are
//!     fractions of a pixel;
//!   - radial and conic gradients compute each pixel from the distance to
//!     the gradient's origin: they move if the origin moves exactly and the
//!     viewport does not cut them.

use swb_layout::svg::{DrawPaint, PathSegment};
use swb_layout::{Matrix, Point, PositionedGlyph, Rect, has_rounded_corner};
use swb_style::BorderStyle;
use tiny_skia::Pixmap;

use super::{
    Damage, ListDamage, MAX_BACKDROP_ROUNDS, MAX_LOOSE_RECTS, Side, State, Walk, Which, contains,
    hold_boxes, merge_pairs, on_grid, overlaps, pixel_rect, walk_lists,
};
use crate::display_list::{DisplayItem, DisplayList, ImageRef};
use crate::filter;
use crate::image::ImageKind;
use crate::raster::{
    Edges, ImageSource, PixelRect, RasterParams, SHADER_BAND, draws_rings, gradient_line,
    is_shaded, is_tiled, round_half_up, snap, snap_by_size, snap_out, subpixel_position,
    vector_render_size,
};

/// The most rectangles of damage after a scroll: they are cut into disjoint
/// pieces (a sidebar and the exposed strip below it), not merged into their
/// bounding box.
pub const MAX_SCROLL_RECTS: usize = 48;

/// The most boxes of curves of a clip path that count one by one; with
/// more, the whole group is damage.
const MAX_CURVES: usize = 16;

/// How far (device px) the coordinates that tiny-skia computes for a path
/// reach beyond the bounds of its item: anti-aliasing and the outset of
/// the rounding.
const FLOAT_MARGIN: f32 = 2.0;

/// The columns and rows of the grid of [`Covered`]: a power of two, so that
/// the edges of its cells are exact in `f64` (and `f32`) for every target.
const COVER_GRID: usize = 32;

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
    /// in the scroll offset only, if both offsets are whole device px
    /// ([`RasterParams::whole_device_scroll`]).
    pub fn between(from: RasterParams, to: RasterParams) -> Option<Shift> {
        let viewports = from.scroll == from.viewport_scroll && to.scroll == to.viewport_scroll;
        if !viewports || from.scale.to_bits() != to.scale.to_bits() {
            return None;
        }
        let (a, b) = (from.whole_device_scroll()?, to.whole_device_scroll()?);
        // Whole values below 1e7: the differences are exact.
        Some(Shift {
            dx: (b.x - a.x) as i32,
            dy: (b.y - a.y) as i32,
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
#[derive(Clone, Copy)]
pub(super) struct Scrolled<'a> {
    /// The whole device px that the rasterizer subtracts at the old and at
    /// the new offset.
    device: [Point; 2],
    scale: f32,
    /// The [`Shift`] in device px.
    shift: Point,
    /// The part of the viewport whose pixels were inside it before the
    /// scroll (device px at the new offset).
    kept: Rect,
    /// The images of the new list, for their sizes.
    images: &'a dyn ImageSource,
}

/// Where the edges of the viewport cut the content of a group.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Cut {
    /// How far the layers of the enclosing filter groups reach beyond the
    /// viewport (device px): left, top, right, bottom.
    reach: [f32; 4],
}

/// What a scroll does to a group that is equal in both lists.
pub(super) enum Group {
    /// It moves with the page: the walk goes on inside, in this state.
    Moves(State),
    /// Its items are damage at their old and new places.
    Items,
    /// The whole group is damage.
    Whole,
    /// No kept pixel shows it: nothing to add.
    Skip,
}

/// What the damage of a walk after a scroll surely covers: the cells of a
/// grid over the target that a rectangle of damage (or an exposed strip)
/// holds whole. Their area is at most the area of the union of the
/// damage, which only grows in [`merge_scroll_damage`] (whole pixels,
/// merged boxes, backdrop boxes): when the cells cover more than three
/// quarters of the target, so does the damage, and the frame is a full
/// raster. The walk then stops.
pub(super) struct Covered {
    /// The width and height of the target, device px.
    size: (f64, f64),
    /// One flag per cell, row by row.
    cells: Vec<bool>,
    /// The flags that are set.
    count: usize,
}

impl Covered {
    /// The grid of a target of `size` with the strips `exposed` covered.
    fn new(size: (u32, u32), exposed: &[PixelRect]) -> Covered {
        let mut covered = Covered {
            size: (f64::from(size.0), f64::from(size.1)),
            cells: vec![false; COVER_GRID * COVER_GRID],
            count: 0,
        };
        for strip in exposed {
            let (x, y) = (strip.x as f32, strip.y as f32);
            covered.add(&Rect::new(x, y, strip.width as f32, strip.height as f32));
        }
        covered
    }

    /// Covers the cells that `rect` (device px) holds whole.
    pub(super) fn add(&mut self, rect: &Rect) {
        // The cells `first..end` of an axis of `length` px whose edges are
        // inside `from..to`; cell `i` starts at `i * length / COVER_GRID`, exact.
        let range = |from: f32, to: f32, length: f64| {
            let cell = length / COVER_GRID as f64;
            let (from, to) = (f64::from(from), f64::from(to));
            // No cell for an empty rectangle or NaN.
            if from.partial_cmp(&to) != Some(std::cmp::Ordering::Less) {
                return 0..0;
            }
            let first = (from / cell).ceil().clamp(0.0, COVER_GRID as f64);
            let end = (to / cell).floor().clamp(0.0, COVER_GRID as f64);
            // A cell whose edge the division rounded past the rectangle.
            let first = first as usize + usize::from(first * cell < from);
            let end = (end as usize).saturating_sub(usize::from(end * cell > to));
            first..end.max(first)
        };
        let columns = range(rect.x, rect.right(), self.size.0);
        for row in range(rect.y, rect.bottom(), self.size.1) {
            for column in columns.clone() {
                if let Some(cell) = self.cells.get_mut(row * COVER_GRID + column)
                    && !*cell
                {
                    *cell = true;
                    self.count += 1;
                }
            }
        }
    }

    /// True if more than three quarters of the target are covered.
    pub(super) fn enough(&self) -> bool {
        self.count * 4 > COVER_GRID * COVER_GRID * 3
    }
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
/// `images` gives the sizes of the images of `new`. The result is `full`
/// as soon as the damage with the exposed strips surely covers more than
/// three quarters of the target (then [`merge_scroll_damage`] gives a full
/// raster): the walk stops there.
pub fn scroll_damage(
    old: Side<'_>,
    new: Side<'_>,
    params: (RasterParams, RasterParams),
    shift: (Shift, (u32, u32)),
    images: &dyn ImageSource,
) -> ListDamage {
    walk_scrolled(old, new, params, shift, (images, true))
}

/// [`scroll_damage`]; with `stop` false the walk goes to the end.
fn walk_scrolled(
    old: Side<'_>,
    new: Side<'_>,
    (from, to): (RasterParams, RasterParams),
    (shift, size): (Shift, (u32, u32)),
    (images, stop): (&dyn ImageSource, bool),
) -> ListDamage {
    let (Some(old_device), Some(new_device)) =
        (from.whole_device_scroll(), to.whole_device_scroll())
    else {
        return ListDamage {
            rects: Vec::new(),
            full: true,
        };
    };
    let covered = stop.then(|| Covered::new(size, &shift_strips(shift, size)));
    let viewport = Rect::new(0.0, 0.0, size.0 as f32, size.1 as f32);
    let shift = Point::new(shift.dx as f32, shift.dy as f32);
    let kept = viewport
        .translate(Point::new(-shift.x, -shift.y))
        .intersection(&viewport)
        .unwrap_or_default();
    let scrolled = Scrolled {
        device: [old_device, new_device],
        scale: to.scale,
        shift,
        kept,
        images,
    };
    walk_lists(
        old,
        new,
        to,
        from.viewport_scroll,
        (Some(scrolled), covered),
    )
}

/// The strips that `shift` exposes in a target of `size`, if it keeps
/// pixels (else the whole target is drawn anyway).
fn shift_strips(shift: Shift, size: (u32, u32)) -> Vec<PixelRect> {
    if !shift.keeps_pixels(size) {
        return Vec::new();
    }
    shift
        .exposed(size)
        .into_iter()
        .filter(|r| !r.is_empty())
        .collect()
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

impl Scrolled<'_> {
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
    /// the rasterizer computes it (`Rasterizer::to_device`): in the old
    /// frame, before its pixels moved, and in the new one.
    fn placed(&self, state: &State, rect: Rect) -> [Rect; 2] {
        let s = self.scale;
        self.device.map(|d| {
            Rect::new(
                (rect.x + state.list.e) * s - d.x,
                (rect.y + state.list.f) * s - d.y,
                rect.width * s,
                rect.height * s,
            )
        })
    }

    /// True if the device values `old` and `new` (old frame, new frame)
    /// differ by exactly the shift.
    fn exact(&self, old: Point, new: Point) -> bool {
        f64::from(old.x) - f64::from(new.x) == f64::from(self.shift.x)
            && f64::from(old.y) - f64::from(new.y) == f64::from(self.shift.y)
    }

    /// True if `rect` (the coordinates of `state`) snaps to the same pixels
    /// of `kept` before and after the scroll.
    fn snaps_alike(&self, state: &State, kept: &Rect, rect: Rect) -> bool {
        let [old, new] = self.placed(state, rect);
        snapped(old, self.shift, snap).intersection(kept) == snap(new).intersection(kept)
    }

    /// The translation of the matrix that the rasterizer gives tiny-skia
    /// for a path that `transform` maps to the coordinates of `state`
    /// (`Rasterizer::device_matrix`), in the old and in the new frame, if
    /// it keeps the axes. `None` for a rotation or a skew.
    fn path_origins(&self, state: &State, transform: &Matrix) -> Option<[Point; 2]> {
        let s = self.scale;
        let origins = self.device.map(|d| {
            let origin = Point::new(
                (0.0 + state.list.e) * s - d.x,
                (0.0 + state.list.f) * s - d.y,
            );
            let m = Matrix::new(s, 0.0, 0.0, s, origin.x, origin.y).multiply(transform);
            (Point::new(m.e, m.f), m.b == 0.0 && m.c == 0.0)
        });
        let [(old, axes), (new, _)] = origins;
        axes.then_some([old, new])
    }

    /// True if tiny-skia fills a path whose device bounds are `device` (new
    /// frame) with the same coverage, moved by the shift, at both offsets:
    /// on each axis of the scroll, all its coordinates stay in one binade of
    /// `f32` at both offsets (see the module documentation).
    fn floats_move(&self, device: &Rect) -> bool {
        let axis = |shift: f32, start: f32, end: f32| {
            if shift == 0.0 {
                return true;
            }
            let low = start.min(start + shift) - FLOAT_MARGIN;
            let high = end.max(end + shift) + FLOAT_MARGIN;
            // False for NaN.
            low >= 1.0 && high < 1e7 && low.log2().floor() == high.log2().floor()
        };
        axis(self.shift.x, device.x, device.right())
            && axis(self.shift.y, device.y, device.bottom())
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

    /// True if the glyphs of a text at `origin` have the same masks at the
    /// same pixels before and after the scroll: the baseline and the
    /// subpixel positions round at each offset (`Rasterizer::text`).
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
        round_half_up(old.y) - shift.y == round_half_up(new.y)
            && (old.x == new.x || glyphs.iter().all(column_moves))
    }

    /// The rows at the top of the viewport (new frame) in which a linear
    /// gradient can have other pixels after the scroll: the band of
    /// [`SHADER_BAND`] rows that the top of the viewport cut in either frame
    /// starts its coordinates at the top of the viewport, not at the band's
    /// first row (`Rasterizer::shader_bands`).
    fn unanchored_rows(&self) -> f32 {
        let [old, new] = self
            .device
            .map(|d| (d.y / SHADER_BAND).ceil() * SHADER_BAND);
        old.max(new) - self.device[1].y
    }

    /// True if `p` (the coordinates of `state`) moves by exactly the shift.
    fn point_moves(&self, state: &State, p: Point) -> bool {
        let [old, new] = self.placed(state, Rect::new(p.x, p.y, 0.0, 0.0));
        self.exact(old.origin(), new.origin())
    }

    /// True if the edges of the viewport cut `rect` (device px) before or
    /// after the scroll in a way that the shift changes: it reaches out of
    /// `kept` on an axis of the scroll.
    fn cuts(&self, kept: &Rect, rect: &Rect) -> bool {
        (self.shift.y != 0.0 && (rect.y < kept.y || rect.bottom() > kept.bottom()))
            || (self.shift.x != 0.0 && (rect.x < kept.x || rect.right() > kept.right()))
    }

    /// True if an image item (`image` drawn in `area` with tiles of
    /// `tile`, the coordinates of `state`) gives the same pixels moved by
    /// the shift: its snapped area moves exactly, a single image snaps to
    /// the same size, a tiled one starts at a moved origin, and it is
    /// sampled alike ([`Scrolled::samples_alike`]).
    fn image_moves(
        &self,
        state: &State,
        kept: &Rect,
        image: &ImageRef,
        (area, tile): (Rect, Rect),
        [pixelated, snaps]: [bool; 2],
    ) -> bool {
        let [old, new] = self.placed(state, tile);
        let tiled = is_tiled(area, tile);
        let edges = Edges::of(snaps, self.images.rounds_size(image));
        let alike = if tiled {
            self.point_moves(state, tile.origin())
        } else if edges == Edges::Soft {
            snapped(old, self.shift, |r| r) == new
        } else {
            // The scale of a single image follows from its snapped
            // rectangle, so the parts outside the viewport count too.
            snapped(old, self.shift, snap) == snap(new)
                && snapped(old, self.shift, snap_by_size) == snap_by_size(new)
        };
        let drawn = match edges {
            _ if tiled => new,
            Edges::Soft => new,
            Edges::SnappedBySize => snap_by_size(new),
            Edges::Snapped => snap(new),
        };
        self.snaps_alike(state, kept, area)
            && alike
            && self.samples_alike(image, new, drawn, pixelated)
    }

    /// True if a radial or conic gradient in `area` with tiles of `tile`
    /// (the coordinates of `state`), which the viewport does not cut, gives
    /// the same pixels moved by the shift: each pixel's color follows from
    /// its distance to the moved origin. Many visible tiles are rendered
    /// once and drawn as an image: at 1:1 only if a tile has whole device
    /// px.
    fn shaded_moves(&self, state: &State, kept: &Rect, (area, tile): (Rect, Rect)) -> bool {
        let whole = |v: f32| (v * self.scale).fract() == 0.0;
        self.point_moves(state, tile.origin())
            && self.snaps_alike(state, kept, area)
            && (!is_tiled(area, tile) || (whole(tile.width) && whole(tile.height)))
    }

    /// True if an image that fills `tile` (device px, as the rasterizer
    /// places it in the new frame) is sampled at the same source positions
    /// before and after the scroll: it is drawn at a scale of a power of
    /// two (1, 2, 4, ...; `Rasterizer::image`). A reduced level of a large
    /// reduction and the nudge of nearest-pixel scaling are not.
    fn samples_alike(
        &self,
        image: &ImageRef,
        device_tile: Rect,
        tile: Rect,
        pixelated: bool,
    ) -> bool {
        let Some(decoded) = self.images.image(image) else {
            // Nothing is drawn.
            return true;
        };
        let size = match decoded.kind() {
            ImageKind::Raster(pixmap) => (pixmap.width(), pixmap.height()),
            ImageKind::Vector(_) => match vector_render_size(device_tile) {
                Some(size) => (size.width(), size.height()),
                None => return true,
            },
        };
        let scales = [tile.width / size.0 as f32, tile.height / size.1 as f32];
        let power_of_two = |v: f32| (1.0..1e6).contains(&v) && v.log2().fract() == 0.0;
        scales.iter().all(|v| power_of_two(*v)) && (!pixelated || scales == [1.0, 1.0])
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
        match item {
            DisplayItem::PushTransform {
                transform,
                bounds,
                fixed_bounds,
                composited,
                ..
            } => {
                // A fixed box, or a sticky box whose offset changed.
                if self.resolve(transform, &state, Which::Old) != inside.list {
                    return Group::Items;
                }
                if inside.list.is_translation() && !composited {
                    return Group::Moves(inside);
                }
                // A transform that cannot be inverted draws nothing.
                if inside.list.invert().is_none() {
                    return Group::Skip;
                }
                // `bounds` leaves out what is fixed inside.
                if fixed_bounds.is_some() {
                    return Group::Whole;
                }
                // The layer is resampled into the target.
                let device = self.device(&inside).map_visible(bounds).outset(2.0);
                match scrolled.part(&state, device) {
                    Part::Outside => Group::Skip,
                    Part::Inside | Part::Cut => Group::Whole,
                }
            }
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
                let ops =
                    filter::device_ops(filter, *current_color, scrolled.scale, Point::default());
                let m = filter::backward_reach(&ops);
                let more = [m.left, m.top, m.right, m.bottom].map(|v| v as f32);
                let mut inside = inside;
                for (reach, more) in inside.cut.reach.iter_mut().zip(more) {
                    *reach += more;
                }
                Group::Moves(inside)
            }
            DisplayItem::PushMask { bounds, .. } => {
                // The layers of a mask are images and gradients.
                let device = self.device(&state).map_visible(bounds).outset(2.0);
                match scrolled.part(&state, device) {
                    Part::Outside => Group::Skip,
                    Part::Inside | Part::Cut => Group::Whole,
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
        scrolled: &Scrolled<'_>,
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

    /// [`Walk::scrolled_group`] for a clip path. Its coverage is computed
    /// in a layer: inside the kept area the layer moves with the page, and
    /// its coverage with it. Where the edges of the viewport cut the layer,
    /// the curves of the path are damage, and the walk goes on inside
    /// (state `inside`).
    fn scrolled_clip(
        &mut self,
        scrolled: &Scrolled<'_>,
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
        let part = scrolled.part(&state, device.map_visible(bounds).outset(1.0));
        if part == Part::Outside {
            return Group::Skip;
        }
        let moves = scrolled
            .path_origins(&state, transform)
            .is_some_and(|[old, new]| scrolled.exact(old, new));
        if !moves {
            return Group::Whole;
        }
        if part == Part::Inside {
            return Group::Moves(inside);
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
    fn add_kept(&mut self, scrolled: &Scrolled<'_>, state: &State, rects: &[Rect]) {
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
        let cut = scrolled.cuts(&kept, &device.outset(1.0));
        let same = |r: Rect| scrolled.snaps_alike(&state, &kept, r);
        let moves = match item {
            DisplayItem::Rect { rect, radii, .. } => {
                if same(*rect) && has_rounded_corner(radii) {
                    let sizes = radii.map(|(h, v)| (h * scrolled.scale, v * scrolled.scale));
                    self.corners(&scrolled, &state, placed(*rect)[1], sizes);
                }
                same(*rect)
            }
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
                image,
                rect,
                tile,
                clip,
                pixelated,
                snapped,
            } => rect.intersection(clip).is_none_or(|area| {
                scrolled.image_moves(&state, &kept, image, (area, *tile), [*pixelated, *snapped])
            }),
            DisplayItem::LinearGradient {
                rect,
                tile,
                clip,
                gradient,
                ..
            } if !is_shaded(gradient) => rect.intersection(clip).is_none_or(|area| {
                self.linear_moves(
                    &scrolled,
                    &state,
                    cut,
                    (area, *tile, gradient.angle_in(tile.width, tile.height)),
                )
            }),
            DisplayItem::LinearGradient {
                rect, tile, clip, ..
            }
            | DisplayItem::RadialGradient {
                rect, tile, clip, ..
            }
            | DisplayItem::ConicGradient {
                rect, tile, clip, ..
            } => rect
                .intersection(clip)
                .is_none_or(|area| !cut && scrolled.shaded_moves(&state, &kept, (area, *tile))),
            DisplayItem::BackdropFilter { rect, .. } => same(*rect) && !cut,
            // The colors of a gradient and the pixels of a pattern depend on
            // where the path is on the grid of the target.
            DisplayItem::FillPath {
                transform, paint, ..
            }
            | DisplayItem::StrokePath {
                transform, paint, ..
            } => {
                !cut && matches!(paint, DrawPaint::Color(_))
                    && scrolled.floats_move(&device)
                    && scrolled
                        .path_origins(&state, transform)
                        .is_some_and(|[old, new]| scrolled.exact(old, new))
            }
            DisplayItem::SvgText(text) => scrolled
                .path_origins(&state, &text.transform)
                .is_some_and(|[old, new]| scrolled.exact(old, new)),
            // The nine parts of a border image have scales of their own (the size of the snapped
            // area over the slice) and their copies start at fractions of a pixel, so their
            // samples are not those of a power of two scale (ADR 0077 section 10).
            // The document of a frame can draw anything; the rasterizer
            // strokes and fills the marks of controls in device px.
            DisplayItem::BorderImage { .. }
            | DisplayItem::Frame { .. }
            | DisplayItem::Polyline { .. }
            | DisplayItem::Polygon { .. } => false,
            _ => !cut,
        };
        if !moves {
            log::trace!("scroll damage: {} at {device:?}", item_kind(item));
            self.item(item, state);
        }
    }

    /// True if a linear gradient in `area` with tiles of `tile` (the
    /// coordinates of `state`) at `angle` degrees gives the same pixels
    /// moved by the shift (see `Rasterizer::shader_bands`), and adds the
    /// rows of the band at the top of the viewport. The rasterizer starts
    /// the coordinates of the shader at the columns of the target: a
    /// horizontal scroll moves them. Which tiles are drawn one by one
    /// depends on the visible part (`cut`).
    fn linear_moves(
        &mut self,
        scrolled: &Scrolled<'_>,
        state: &State,
        cut: bool,
        (area, tile, angle): (Rect, Rect, f32),
    ) -> bool {
        let kept = scrolled.kept(&state.cut);
        let exact = |p: Point| scrolled.point_moves(state, p);
        let origin = if is_tiled(area, tile) {
            let whole = |v: f32| (v * scrolled.scale).fract() == 0.0;
            !cut && exact(tile.origin()) && whole(tile.width) && whole(tile.height)
        } else {
            let (start, end, _) = gradient_line(tile, angle);
            exact(start) && exact(end)
        };
        let moves = origin && scrolled.shift.x == 0.0 && scrolled.snaps_alike(state, &kept, area);
        if moves {
            let [_, device] = scrolled.placed(state, area);
            let top = Rect::new(device.x, 0.0, device.width, scrolled.unanchored_rows());
            if let Some(top) = top.intersection(&device.outset(1.0)) {
                self.add_kept(scrolled, state, &[top]);
            }
        }
        moves
    }

    /// Adds the corners of a box (`rect`, device px of the new frame, the
    /// coordinates before snapping) with the corner sizes `sizes`
    /// (top-left, top-right, bottom-right, bottom-left): all of them if the
    /// edges of the viewport cut the box, else those whose curves do not
    /// move with the pixels ([`Scrolled::floats_move`]). The straight edges
    /// of a snapped box are on whole pixels.
    fn corners(
        &mut self,
        scrolled: &Scrolled<'_>,
        state: &State,
        rect: Rect,
        sizes: [(f32, f32); 4],
    ) {
        let kept = scrolled.kept(&state.cut);
        let r = snap(rect);
        let cut = scrolled.cuts(&kept, &r.outset(1.0));
        let [tl, tr, br, bl] = sizes;
        let boxes = [
            Rect::new(r.x, r.y, tl.0, tl.1),
            Rect::new(r.right() - tr.0, r.y, tr.0, tr.1),
            Rect::new(r.right() - br.0, r.bottom() - br.1, br.0, br.1),
            Rect::new(r.x, r.bottom() - bl.1, bl.0, bl.1),
        ];
        let moving: Vec<Rect> = boxes
            .into_iter()
            .filter(|b| cut || !scrolled.floats_move(b))
            .collect();
        self.add_kept(scrolled, state, &moving);
    }

    /// Adds what the scroll changes of a border whose edges snap alike
    /// (`rect`, device px of the new frame): dashed and dotted sides (the
    /// rasterizer strokes them in device px), and with rounded corners the
    /// bands of the sides across the axis of the scroll, whose inner edges
    /// and curves are between pixels (binades as [`Scrolled::floats_move`]).
    /// The rasterizer computes the inner edge at the bottom (right) from the
    /// one at the top (left): the bottom band moves only if the top band
    /// moves too. A border whose sides are filled one by one also has the
    /// middle of the box and the joins of the sides in it: its bands move
    /// only if the whole box stays in one binade. Without rounded corners
    /// every edge is on whole pixels.
    fn scrolled_border(
        &mut self,
        scrolled: &Scrolled<'_>,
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
        let r = snap(rect);
        let [top, right, bottom, left] = widths.map(|w| w.max(0.0) * scrolled.scale + 1.0);
        let sides = [
            Rect::new(r.x, r.y, r.width, top),
            Rect::new(r.right() - right, r.y, right, r.height),
            Rect::new(r.x, r.bottom() - bottom, r.width, bottom),
            Rect::new(r.x, r.y, left, r.height),
        ];
        let dashed = |s: &BorderStyle| matches!(s, BorderStyle::Dashed | BorderStyle::Dotted);
        let strokes: Vec<Rect> = sides
            .iter()
            .zip(styles)
            .filter(|(_, style)| dashed(style))
            .map(|(side, _)| *side)
            .collect();
        self.add_kept(scrolled, state, &strokes);
        let kept = scrolled.kept(&state.cut);
        let cut = scrolled.cuts(&kept, &r.outset(1.0));
        if !has_rounded_corner(radii) {
            // The sides of other colors or styles meet at a diagonal, which
            // tiny-skia cuts at the edge of the viewport.
            let plain = colors.iter().all(|c| *c == colors[0])
                && styles.iter().all(|s| *s == styles[0])
                && matches!(styles[0], BorderStyle::Solid | BorderStyle::Double);
            if cut && !plain {
                let sizes = [(left, top), (right, top), (right, bottom), (left, bottom)];
                self.corners(scrolled, state, rect, sizes);
            }
            return;
        }
        let s = scrolled.scale;
        let [tl, tr, br, bl] = radii.map(|(h, v)| (h * s, v * s));
        // The bands of the four sides as deep as their corners.
        let (top, bottom) = (top.max(tl.1).max(tr.1), bottom.max(bl.1).max(br.1));
        let (left, right) = (left.max(tl.0).max(bl.0), right.max(tr.0).max(br.0));
        // The edges along an axis keep their places across it: only the
        // bands across the axis of the scroll hold edges between pixels
        // that move.
        // The pairs of bands across an axis that moves: the near band (top,
        // left), whose edges the far one (bottom, right) is computed from.
        let mut pairs = Vec::new();
        if scrolled.shift.y != 0.0 {
            pairs.push([
                Rect::new(r.x, r.y, r.width, top),
                Rect::new(r.x, r.bottom() - bottom, r.width, bottom),
            ]);
        }
        if scrolled.shift.x != 0.0 {
            pairs.push([
                Rect::new(r.x, r.y, left, r.height),
                Rect::new(r.right() - right, r.y, right, r.height),
            ]);
        }
        let rings = draws_rings(*widths, *colors, *styles, radii);
        let whole = cut || (!rings && !scrolled.floats_move(&r));
        let mut moving = Vec::new();
        for [near, far] in pairs {
            let near_moves = !whole && scrolled.floats_move(&near);
            if !near_moves {
                moving.push(near);
            }
            if !near_moves || !scrolled.floats_move(&far) {
                moving.push(far);
            }
        }
        self.add_kept(scrolled, state, &moving);
    }
}

/// The name of the kind of `item`, for the log.
pub(super) fn item_kind(item: &DisplayItem) -> &'static str {
    match item {
        DisplayItem::Rect { .. } => "rectangle",
        DisplayItem::Border { .. } => "border",
        DisplayItem::Text { .. } | DisplayItem::TextStroke { .. } | DisplayItem::SvgText(_) => {
            "text"
        }
        DisplayItem::Image { .. } => "image",
        DisplayItem::LinearGradient { .. } => "linear gradient",
        DisplayItem::RadialGradient { .. } | DisplayItem::ConicGradient { .. } => "gradient",
        DisplayItem::Frame { .. } => "frame",
        DisplayItem::BackdropFilter { .. } => "backdrop filter",
        DisplayItem::FillPath { .. } | DisplayItem::StrokePath { .. } => "path",
        DisplayItem::Polyline { .. } | DisplayItem::Polygon { .. } => "polyline",
        DisplayItem::PushTransform { .. } => "transform group",
        DisplayItem::PushClip(_) => "clip",
        DisplayItem::PushOpacity { .. } => "opacity group",
        DisplayItem::PushFilter { .. } => "filter group",
        DisplayItem::PushMask { .. } => "mask group",
        DisplayItem::PushSvgClip { .. } => "clip path",
        _ => "other",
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
        merge_pairs(&mut loose, MAX_SCROLL_RECTS);
        // They can reach a box that no part touched.
        let mut rounds = 0;
        while hold_boxes(&mut loose, &boxes) {
            rounds += 1;
            if rounds > MAX_BACKDROP_ROUNDS {
                return None;
            }
            merge_pairs(&mut loose, MAX_SCROLL_RECTS);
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
