//! The steps of an SVG `filter` element (Filter Effects 1 §9,
//! <https://drafts.fxtf.org/filter-effects-1/#FilterPrimitivesOverview>; ADR 0215) on the
//! premultiplied RGBA8 layer of a group.
//!
//! A [`Graph`] has its distances in device px. Each step makes a picture of the size of
//! the layer, in sRGB or in linear RGB with 8 bits per channel, which the later steps
//! read; a picture goes away after its last use. What is outside of the subregion of the
//! step is transparent. The step kinds that need a loop of their own are in `noise.rs`
//! (turbulence), `light.rs` (lighting) and `window.rs` (morphology and convolution).

use std::hash::Hasher;

use swb_layout::{Point, Rect};
use swb_style::{
    CompositeStep, FilterArea, FilterColor, FilterGraph, FilterInput, FilterPrimitive, Light,
    Lighting, MixBlendMode, TransferFunction,
};
use tiny_skia::{BlendMode, IntSize, Pixmap, PixmapPaint, Transform};

use super::space::{self, Space};
use super::{Edge, MAX_SIGMA, Margins, blur_reach, box_blur, light, noise, window};

/// The distance that stands for "everything": what a tile or a displacement reads.
const EVERYTHING: u32 = 1 << 20;

/// The largest coordinate of an area, in device px.
const MAX_COORDINATE: f32 = 16_777_216.0;

/// A rectangle of whole device px: left, top, right, bottom.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Area {
    pub(super) x0: i32,
    pub(super) y0: i32,
    pub(super) x1: i32,
    pub(super) y1: i32,
}

/// The steps of a `filter` element in device px.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Graph {
    steps: Vec<Step>,
    /// From user units to device px: the scale of each axis (negative for a mirrored
    /// one) and the origin.
    scale: [f32; 2],
    origin: [f32; 2],
    /// How far the noise is from its place, in user units (Chrome 159): half a unit, or
    /// half a device px for a box of HTML.
    noise_shift: [f32; 2],
}

/// One step. The distances of the primitive are in device px, its places in those of the
/// target.
#[derive(Clone, Debug, PartialEq)]
struct Step {
    area: Area,
    space: Space,
    primitive: FilterPrimitive,
}

impl Area {
    /// The whole px that `r` touches.
    fn around(r: &Rect) -> Area {
        // A rounding error must not take one more px.
        const SLACK: f32 = 1.0 / 256.0;
        if !(r.width > 0.0 && r.height > 0.0) {
            return Area::default();
        }
        let whole = |v: f32| v.clamp(-MAX_COORDINATE, MAX_COORDINATE) as i32;
        Area {
            x0: whole((r.x + SLACK).floor()),
            y0: whole((r.y + SLACK).floor()),
            x1: whole((r.right() - SLACK).ceil()),
            y1: whole((r.bottom() - SLACK).ceil()),
        }
    }

    fn of_size(width: usize, height: usize) -> Area {
        Area {
            x0: 0,
            y0: 0,
            x1: i32::try_from(width).unwrap_or(i32::MAX),
            y1: i32::try_from(height).unwrap_or(i32::MAX),
        }
    }

    pub(super) fn is_empty(&self) -> bool {
        self.x1 <= self.x0 || self.y1 <= self.y0
    }

    fn intersection(&self, other: &Area) -> Area {
        let both = Area {
            x0: self.x0.max(other.x0),
            y0: self.y0.max(other.y0),
            x1: self.x1.min(other.x1),
            y1: self.y1.min(other.y1),
        };
        if both.is_empty() {
            Area::default()
        } else {
            both
        }
    }

    fn union(&self, other: &Area) -> Area {
        if self.is_empty() {
            return *other;
        }
        if other.is_empty() {
            return *self;
        }
        Area {
            x0: self.x0.min(other.x0),
            y0: self.y0.min(other.y0),
            x1: self.x1.max(other.x1),
            y1: self.y1.max(other.y1),
        }
    }

    fn grown(&self, by: Margins) -> Area {
        Area {
            x0: self.x0.saturating_sub_unsigned(by.left),
            y0: self.y0.saturating_sub_unsigned(by.top),
            x1: self.x1.saturating_add_unsigned(by.right),
            y1: self.y1.saturating_add_unsigned(by.bottom),
        }
    }

    fn translated(&self, x: i32, y: i32) -> Area {
        Area {
            x0: self.x0.saturating_add(x),
            y0: self.y0.saturating_add(y),
            x1: self.x1.saturating_add(x),
            y1: self.y1.saturating_add(y),
        }
    }

    /// As a rectangle, if it has an area.
    pub(crate) fn rect(&self) -> Option<Rect> {
        (!self.is_empty()).then(|| {
            Rect::new(
                self.x0 as f32,
                self.y0 as f32,
                (self.x1 - self.x0) as f32,
                (self.y1 - self.y0) as f32,
            )
        })
    }
}

/// The rectangle that `area`, in user units, covers where a unit has the size `scale` and
/// the user space the origin `origin`.
fn placed(area: FilterArea, scale: [f32; 2], origin: [f32; 2]) -> Rect {
    let [x, y, width, height] = area;
    let [across, down] = scale;
    let (x0, y0) = (origin[0] + x * across, origin[1] + y * down);
    let (x1, y1) = (x0 + width * across, y0 + height * down);
    Rect::new(x0.min(x1), y0.min(y1), (x1 - x0).abs(), (y1 - y0).abs())
}

/// Where the result of `graph` can have ink, in the px of the list.
pub(super) fn output(graph: &FilterGraph) -> Rect {
    let area = graph.steps.last().map_or([0.0; 4], |step| step.area);
    let r = placed(area, graph.scale, graph.origin);
    if r.width > 0.0 && r.height > 0.0 {
        r.outset(1.0)
    } else {
        Rect::default()
    }
}

/// How far the steps of `graph` move ink in a target of `scale` px for each px of the list.
/// Generous.
pub(super) fn reach_at(graph: &FilterGraph, scale: f32) -> f32 {
    let at = |scale: f32| {
        let reach = Graph::new(graph, scale, Point::default()).reach();
        reach.left.max(reach.top).max(reach.right).max(reach.bottom) as f32
    };
    // A group can have been drawn at a smaller scale, where a limit in device px is longer.
    at(scale).max(at(scale / 4.0) * 4.0) + 8.0
}

impl Graph {
    /// `graph` for a target where the list px `p` are at `p · scale + origin`.
    pub(super) fn new(graph: &FilterGraph, scale: f32, origin: Point) -> Graph {
        let k = graph.scale.map(|k| k * scale);
        let from = [
            graph.origin[0] * scale + origin.x,
            graph.origin[1] * scale + origin.y,
        ];
        let from = if graph.snapped {
            from.map(|v| (v + 0.5).floor())
        } else {
            from
        };
        let device = |area: FilterArea| Area::around(&placed(area, k, from));
        let steps = graph.steps.iter().map(|step| Step {
            area: device(step.area),
            space: if step.linear {
                Space::Linear
            } else {
                Space::Srgb
            },
            primitive: in_device_px(&step.primitive, k, from, &device),
        });
        Graph {
            steps: steps.collect(),
            scale: k,
            origin: from,
            noise_shift: if graph.snapped {
                k.map(|k| if k == 0.0 { 0.0 } else { 0.5 / k })
            } else {
                [0.5; 2]
            },
        }
    }

    /// Where the result can have ink.
    pub(crate) fn output(&self) -> Area {
        self.steps.last().map(|step| step.area).unwrap_or_default()
    }

    /// Everything that the steps can draw for a source with ink in `content`, with the
    /// passes of a blur that the next one needs beyond the result.
    pub(crate) fn room(&self, content: Option<Rect>) -> Option<Rect> {
        let source = content.map(|r| Area::around(&r)).unwrap_or_default();
        let mut room = Area::default();
        for step in &self.steps {
            room = room.union(&step.area);
            let (FilterPrimitive::Blur(input, _) | FilterPrimitive::Shadow { input, .. }) =
                &step.primitive
            else {
                continue;
            };
            let reach = step_reach(&step.primitive);
            let input = match input {
                FilterInput::Step(from) => self.steps.get(*from).map(|from| from.area),
                _ => Some(source),
            };
            let ink = input.filter(|area| !area.is_empty());
            let passes = ink.map(|ink| ink.grown(reach).intersection(&step.area.grown(reach)));
            room = room.union(&passes.unwrap_or_default());
        }
        room.rect()
    }

    /// The graph for a target whose corner is at (`x`, `y`) of this one's.
    pub(crate) fn moved_to(&mut self, x: i32, y: i32) {
        let by = [-x as f32, -y as f32];
        self.origin = [self.origin[0] + by[0], self.origin[1] + by[1]];
        for step in &mut self.steps {
            step.area = step.area.translated(-x, -y);
            match &mut step.primitive {
                FilterPrimitive::Tile(_, tile) => {
                    tile[0] += by[0];
                    tile[1] += by[1];
                }
                FilterPrimitive::Lighting(_, lighting) => {
                    let moved = |p: [f32; 3]| [p[0] + by[0], p[1] + by[1], p[2]];
                    move_light(&mut lighting.light, moved);
                }
                _ => {}
            }
        }
    }

    /// What the steps read of the source for the part `shown` of the result, and all that
    /// they have to draw for it.
    pub(crate) fn needs(&self, shown: &Rect) -> (Option<Rect>, Option<Rect>) {
        let mut needs = vec![Area::default(); self.steps.len()];
        if let Some(last) = needs.last_mut() {
            *last = Area::around(shown);
        }
        let (mut source, mut drawn) = (Area::default(), Area::default());
        for (i, step) in self.steps.iter().enumerate().rev() {
            let here = needs.get(i).copied().unwrap_or_default();
            let here = here.intersection(&step.area);
            if here.is_empty() {
                continue;
            }
            let around = here.grown(step_reach(&step.primitive));
            let read = match &step.primitive {
                FilterPrimitive::Tile(_, [x, y, width, height]) => {
                    Area::around(&Rect::new(*x, *y, *width, *height))
                }
                // These take the edge of the subregion for that of the picture.
                FilterPrimitive::Convolve(..) | FilterPrimitive::Lighting(..) => {
                    around.intersection(&step.area)
                }
                _ => around,
            };
            // The passes of a blur leave ink around the result that the next one needs.
            let passes = matches!(
                step.primitive,
                FilterPrimitive::Blur(..) | FilterPrimitive::Shadow { .. }
            );
            drawn = drawn.union(if passes { &around } else { &here });
            for input in step.primitive.inputs() {
                match input {
                    FilterInput::Step(from) => {
                        if let Some(need) = needs.get_mut(from) {
                            *need = need.union(&read);
                        }
                    }
                    _ => source = source.union(&read),
                }
            }
        }
        (source.rect(), drawn.rect())
    }

    /// How far from a pixel of the result the steps read.
    pub(crate) fn reach(&self) -> Margins {
        let mut needs = vec![Margins::default(); self.steps.len()];
        let mut most = Margins::default();
        for (i, step) in self.steps.iter().enumerate().rev() {
            let here = needs.get(i).copied().unwrap_or_default();
            most = most.max(here);
            let read = here.add(step_reach(&step.primitive));
            for input in step.primitive.inputs() {
                match input {
                    FilterInput::Step(from) => {
                        if let Some(need) = needs.get_mut(from) {
                            *need = need.max(read);
                        }
                    }
                    _ => most = most.max(read),
                }
            }
        }
        most
    }

    /// The work for each pixel, in units of one color pass.
    pub(super) fn work(&self) -> u64 {
        self.steps
            .iter()
            .map(|step| step_work(&step.primitive))
            .fold(2, u64::saturating_add)
    }

    /// Writes what tells graphs apart at little cost into `hasher`: not the numbers of the
    /// steps, which can be many.
    pub(crate) fn hash_roughly(&self, hasher: &mut impl Hasher) {
        hasher.write_usize(self.steps.len());
        for v in self.scale.iter().chain(&self.origin) {
            hasher.write_u32(v.to_bits());
        }
    }

    /// The most pictures that the steps hold at one time, besides the layer.
    pub(super) fn pictures(&self) -> u64 {
        let last = self.last_uses();
        let mut held = vec![false; self.steps.len()];
        let mut most = 0;
        for (i, step) in self.steps.iter().enumerate() {
            // A step has copies of at most two inputs at a time.
            let copies = step.primitive.inputs().len().min(2);
            let now = held.iter().filter(|h| **h).count() + copies;
            // One for the result or for the passes of a blur.
            most = most.max(now + 1);
            if let Some(held) = held.get_mut(i) {
                *held = true;
            }
            for (held, last) in held.iter_mut().zip(&last) {
                *held = *held && *last > i;
            }
        }
        most as u64
    }

    /// The last step that reads each step; the number of the steps for the result.
    fn last_uses(&self) -> Vec<usize> {
        let mut last = vec![0; self.steps.len()];
        for (i, step) in self.steps.iter().enumerate() {
            for input in step.primitive.inputs() {
                if let FilterInput::Step(from) = input
                    && let Some(last) = last.get_mut(from)
                {
                    *last = i;
                }
            }
        }
        if let Some(last) = last.last_mut() {
            *last = self.steps.len();
        }
        last
    }

    /// Applies the steps to `data`, the layer of `width` by `height` px at the origin of
    /// the graph.
    pub(super) fn apply(&self, data: &mut [u8], width: usize, height: usize) {
        let Some(run) = Run::new(self, data, width, height) else {
            return;
        };
        match run.result() {
            Some(result) => data.copy_from_slice(result.data()),
            None => data.fill(0),
        }
    }
}

fn move_light(light: &mut Light, moved: impl Fn([f32; 3]) -> [f32; 3]) {
    match light {
        Light::Distant(_) => {}
        Light::Point(at) => *at = moved(*at),
        Light::Spot { from, at, .. } => {
            *from = moved(*from);
            *at = moved(*at);
        }
    }
}

/// `primitive` with its distances, in user units, in device px: `k` px per unit on each
/// axis, with the origin of the user space at `origin`.
fn in_device_px(
    primitive: &FilterPrimitive,
    k: [f32; 2],
    origin: [f32; 2],
    device: &impl Fn(FilterArea) -> Area,
) -> FilterPrimitive {
    let size = [k[0].abs(), k[1].abs()];
    let sigma = |s: [f32; 2]| {
        [
            (s[0] * size[0]).clamp(0.0, MAX_SIGMA),
            (s[1] * size[1]).clamp(0.0, MAX_SIGMA),
        ]
    };
    let limit = |v: f32| v.clamp(-MAX_COORDINATE, MAX_COORDINATE);
    let moved = |v: [f32; 2]| [limit(v[0] * k[0]), limit(v[1] * k[1])];
    match primitive {
        FilterPrimitive::Blur(input, s) => FilterPrimitive::Blur(*input, sigma(*s)),
        FilterPrimitive::Offset(input, by) => FilterPrimitive::Offset(*input, moved(*by)),
        FilterPrimitive::Shadow {
            input,
            offset,
            sigma: s,
            color,
        } => FilterPrimitive::Shadow {
            input: *input,
            offset: moved(*offset).map(f32::floor),
            sigma: sigma(*s),
            color: *color,
        },
        FilterPrimitive::Morphology(input, dilate, radius) => {
            let radius = [radius[0] * size[0], radius[1] * size[1]];
            FilterPrimitive::Morphology(*input, *dilate, radius.map(|r| limit(r).round().max(0.0)))
        }
        FilterPrimitive::Displacement {
            input,
            map,
            scale,
            channels,
        } => FilterPrimitive::Displacement {
            input: *input,
            map: *map,
            scale: moved(*scale),
            channels: *channels,
        },
        FilterPrimitive::Tile(input, tile) => {
            let a = device(*tile);
            let [x, y] = [a.x0, a.y0].map(|v| v as f32);
            let [width, height] = [a.x1 - a.x0, a.y1 - a.y0].map(|v| v as f32);
            FilterPrimitive::Tile(*input, [x, y, width, height])
        }
        FilterPrimitive::Lighting(input, lighting) => {
            let depth = f32::midpoint(size[0], size[1]);
            let mut lighting: Lighting = **lighting;
            move_light(&mut lighting.light, |p| {
                [
                    limit(origin[0] + p[0] * k[0]),
                    limit(origin[1] + p[1] * k[1]),
                    limit(p[2] * depth),
                ]
            });
            lighting.surface *= depth;
            FilterPrimitive::Lighting(*input, Box::new(lighting))
        }
        other => other.clone(),
    }
}

/// How far from a pixel of its result the step reads.
fn step_reach(primitive: &FilterPrimitive) -> Margins {
    let whole = |v: f32| v.abs().ceil().min(EVERYTHING as f32) as u32;
    let each = |x: u32, y: u32| Margins {
        left: x,
        top: y,
        right: x,
        bottom: y,
    };
    // The pixels before and behind that an offset takes.
    let along = |v: f32| (whole(v.max(0.0)), whole(v.min(0.0)));
    match primitive {
        FilterPrimitive::Blur(_, sigma) => each(blur_reach(sigma[0]), blur_reach(sigma[1])),
        FilterPrimitive::Offset(_, [x, y]) => {
            let ((left, right), (top, bottom)) = (along(*x), along(*y));
            Margins {
                left,
                top,
                right,
                bottom,
            }
        }
        FilterPrimitive::Shadow { offset, sigma, .. } => {
            let ((left, right), (top, bottom)) = (along(offset[0]), along(offset[1]));
            let blur = each(blur_reach(sigma[0]), blur_reach(sigma[1]));
            blur.add(Margins {
                left,
                top,
                right,
                bottom,
            })
        }
        FilterPrimitive::Morphology(_, _, [x, y]) => each(whole(*x), whole(*y)),
        FilterPrimitive::Displacement { scale, .. } => {
            each(whole(scale[0] / 2.0) + 1, whole(scale[1] / 2.0) + 1)
        }
        FilterPrimitive::Tile(..) => each(EVERYTHING, EVERYTHING),
        FilterPrimitive::Convolve(_, matrix) => match matrix.edge {
            swb_style::ConvolveEdge::Wrap => each(EVERYTHING, EVERYTHING),
            _ => each(matrix.order[0] as u32, matrix.order[1] as u32),
        },
        FilterPrimitive::Lighting(..) => each(2, 2),
        _ => Margins::default(),
    }
}

/// The work of the steps of `graph` for each pixel, in units of one color pass.
pub(super) fn list_work(graph: &FilterGraph) -> u64 {
    let steps = graph.steps.iter();
    (steps.map(|step| step_work(&step.primitive))).fold(2, u64::saturating_add)
}

/// The work of a step for each pixel, in units of one color pass.
fn step_work(primitive: &FilterPrimitive) -> u64 {
    match primitive {
        FilterPrimitive::Empty => 0,
        FilterPrimitive::Flood(_) | FilterPrimitive::Offset(..) | FilterPrimitive::Tile(..) => 1,
        FilterPrimitive::Blur(..) => 7,
        FilterPrimitive::Shadow { .. } => 10,
        FilterPrimitive::Blend(..) | FilterPrimitive::Composite(..) => 3,
        FilterPrimitive::Merge(inputs) => 2 * inputs.len() as u64,
        FilterPrimitive::Matrix(..) | FilterPrimitive::Transfer(..) => 2,
        FilterPrimitive::Displacement { .. } => 4,
        FilterPrimitive::Morphology(..) => 8,
        // Less than it takes: a page often covers itself with one.
        FilterPrimitive::Turbulence(t) => 4 * u64::from(t.octaves.min(noise::MAX_OCTAVES)),
        FilterPrimitive::Convolve(_, matrix) => 2 + matrix.kernel.len() as u64,
        FilterPrimitive::Lighting(..) => 12,
    }
}

/// A picture with its color space.
struct Picture {
    pixels: Pixmap,
    space: Space,
}

/// The pictures while the steps are applied.
struct Run<'a> {
    graph: &'a Graph,
    source: &'a [u8],
    size: IntSize,
    results: Vec<Option<Picture>>,
    last: Vec<usize>,
}

impl<'a> Run<'a> {
    fn new(graph: &'a Graph, source: &'a [u8], width: usize, height: usize) -> Option<Self> {
        let size = IntSize::from_wh(u32::try_from(width).ok()?, u32::try_from(height).ok()?)?;
        (source.len() == width * height * 4).then(|| Run {
            graph,
            source,
            size,
            results: Vec::with_capacity(graph.steps.len()),
            last: graph.last_uses(),
        })
    }

    fn dimensions(&self) -> (usize, usize) {
        (self.size.width() as usize, self.size.height() as usize)
    }

    /// The result of the last step, in sRGB; `None` for an empty one.
    fn result(mut self) -> Option<Pixmap> {
        let (width, height) = self.dimensions();
        let whole = Area::of_size(width, height);
        for (i, step) in self.graph.steps.iter().enumerate() {
            let area = step.area.intersection(&whole);
            let result = if area.is_empty() {
                None
            } else {
                self.step(i, step, &area)
            };
            self.results.push(result.map(|mut picture| {
                clear_outside(picture.pixels.data_mut(), width, &area);
                picture
            }));
            for (result, last) in self.results.iter_mut().zip(&self.last) {
                if *last <= i {
                    *result = None;
                }
            }
        }
        let mut picture = self.results.pop().flatten()?;
        space::convert(picture.pixels.data_mut(), picture.space, Space::Srgb);
        Some(picture.pixels)
    }

    /// What `input` of step `at` gives, in its own color space; `None` if it is empty.
    fn read(&mut self, input: FilterInput, at: usize, again: bool) -> Option<Picture> {
        if let FilterInput::Step(from) = input {
            let slot = self.results.get_mut(from)?;
            if !again && self.last.get(from) == Some(&at) {
                return slot.take();
            }
            let picture = slot.as_ref()?;
            Some(Picture {
                pixels: picture.pixels.clone(),
                space: picture.space,
            })
        } else {
            let mut pixels = Pixmap::from_vec(self.source.to_vec(), self.size)?;
            if input == FilterInput::SourceAlpha {
                let (px, _) = pixels.data_mut().as_chunks_mut::<4>();
                for px in px {
                    *px = [0, 0, 0, px[3]];
                }
            }
            Some(Picture {
                pixels,
                space: Space::Srgb,
            })
        }
    }

    /// [`Run::read`] in the color space `space`; a transparent picture for an empty one.
    /// `again` is true if the step reads the same input once more.
    fn input(
        &mut self,
        input: FilterInput,
        at: usize,
        space: Space,
        again: bool,
    ) -> Option<Pixmap> {
        let Some(mut picture) = self.read(input, at, again) else {
            return self.blank();
        };
        space::convert(picture.pixels.data_mut(), picture.space, space);
        Some(picture.pixels)
    }

    fn blank(&self) -> Option<Pixmap> {
        Pixmap::new(self.size.width(), self.size.height())
    }

    /// The result of `step`, the step `at`, in `area`; what is outside does not matter.
    fn step(&mut self, at: usize, step: &Step, area: &Area) -> Option<Picture> {
        let space = step.space;
        let (width, height) = self.dimensions();
        let pixels = match &step.primitive {
            FilterPrimitive::Empty => return None,
            FilterPrimitive::Flood(color) => {
                let mut out = self.blank()?;
                fill(out.data_mut(), space.premultiplied(*color));
                out
            }
            FilterPrimitive::Blur(input, sigma) => {
                let mut out = self.input(*input, at, space, false)?;
                blur(&mut out, *sigma);
                out
            }
            FilterPrimitive::Offset(input, by) => {
                let out = self.input(*input, at, space, false)?;
                window::offset(out, *by)?
            }
            FilterPrimitive::Shadow { .. }
            | FilterPrimitive::Blend(..)
            | FilterPrimitive::Composite(..)
            | FilterPrimitive::Merge(_) => self.combined(at, step)?,
            FilterPrimitive::Matrix(input, matrix) => {
                let mut out = self.input(*input, at, space, false)?;
                color_matrix(out.data_mut(), matrix);
                out
            }
            FilterPrimitive::Transfer(input, functions) => {
                let mut out = self.input(*input, at, space, false)?;
                transfer(out.data_mut(), functions);
                out
            }
            FilterPrimitive::Morphology(input, dilate, radius) => {
                let mut out = self.input(*input, at, space, false)?;
                window::morphology(out.data_mut(), (width, height), *dilate, *radius);
                out
            }
            FilterPrimitive::Displacement {
                input,
                map,
                scale,
                channels,
            } => {
                // The color space is that of the map; the pixels that move keep theirs.
                let map = self.input(*map, at, space, map == input)?;
                let moved = self.read(*input, at, false)?;
                return Some(Picture {
                    pixels: window::displace(&moved.pixels, &map, *scale, *channels)?,
                    space: moved.space,
                });
            }
            FilterPrimitive::Tile(input, tile) => {
                let from = self.input(*input, at, space, false)?;
                window::tile(&from, *tile)?
            }
            FilterPrimitive::Turbulence(turbulence) => {
                let mut out = self.blank()?;
                let place = noise::Place {
                    scale: self.graph.scale,
                    origin: self.graph.origin,
                    shift: self.graph.noise_shift,
                };
                noise::draw(out.data_mut(), width, area, turbulence, &place);
                out
            }
            FilterPrimitive::Convolve(input, matrix) => {
                let from = self.input(*input, at, space, false)?;
                window::convolve(&from, matrix, &step.area)?
            }
            FilterPrimitive::Lighting(input, lighting) => {
                let from = self.input(*input, at, space, false)?;
                let mut out = self.blank()?;
                light::draw(out.data_mut(), &from, &step.area, lighting, space);
                out
            }
        };
        Some(Picture { pixels, space })
    }

    /// The result of a step that draws pictures over each other.
    fn combined(&mut self, at: usize, step: &Step) -> Option<Pixmap> {
        let space = step.space;
        let out = match &step.primitive {
            FilterPrimitive::Shadow {
                input,
                offset,
                sigma,
                color,
            } => {
                let over = self.input(*input, at, space, true)?;
                let mut shadow = over.clone();
                tint(shadow.data_mut(), *color, space);
                blur(&mut shadow, *sigma);
                let mut out = window::offset(shadow, *offset)?;
                draw(&mut out, &over, BlendMode::SourceOver);
                out
            }
            FilterPrimitive::Blend(above, below, mode) => {
                let mut out = self.input(*below, at, space, above == below)?;
                let above = self.input(*above, at, space, false)?;
                draw(&mut out, &above, blend_mode(*mode));
                out
            }
            FilterPrimitive::Composite(above, below, operator) => {
                let mut out = self.input(*below, at, space, above == below)?;
                let above = self.input(*above, at, space, false)?;
                composite(&mut out, &above, *operator);
                out
            }
            FilterPrimitive::Merge(inputs) => {
                let mut out = self.blank()?;
                for (i, input) in inputs.iter().enumerate() {
                    let again = inputs.get(i + 1..).is_some_and(|rest| rest.contains(input));
                    let above = self.input(*input, at, space, again)?;
                    draw(&mut out, &above, BlendMode::SourceOver);
                }
                out
            }
            _ => return None,
        };
        Some(out)
    }
}

/// Makes what is outside of `area` transparent.
fn clear_outside(data: &mut [u8], width: usize, area: &Area) {
    let at = |v: i32| usize::try_from(v).unwrap_or(0);
    let (x0, x1) = (at(area.x0).min(width), at(area.x1).min(width));
    let inside = at(area.y0)..at(area.y1);
    for (y, row) in data.chunks_exact_mut(width.max(1) * 4).enumerate() {
        if inside.contains(&y) {
            if let Some(before) = row.get_mut(..x0 * 4) {
                before.fill(0);
            }
            if let Some(behind) = row.get_mut(x1 * 4..) {
                behind.fill(0);
            }
        } else {
            row.fill(0);
        }
    }
}

fn fill(data: &mut [u8], color: [u8; 4]) {
    let (pixels, _) = data.as_chunks_mut::<4>();
    pixels.fill(color);
}

/// The alpha of `data` in `color`.
fn tint(data: &mut [u8], color: FilterColor, space: Space) {
    let color = space.premultiplied(color).map(u32::from);
    let (pixels, _) = data.as_chunks_mut::<4>();
    for px in pixels {
        let alpha = u32::from(px[3]);
        *px = color.map(|c| ((c * alpha + 127) / 255) as u8);
    }
}

fn blur(picture: &mut Pixmap, sigma: [f32; 2]) {
    let (width, height) = (picture.width() as usize, picture.height() as usize);
    let mut scratch = vec![0_u8; picture.data().len()];
    let data = picture.data_mut();
    box_blur::<4>(data, &mut scratch, width, height, sigma, Edge::Transparent);
}

/// Draws `above` over `below`, which has the same size.
fn draw(below: &mut Pixmap, above: &Pixmap, blend_mode: BlendMode) {
    let paint = PixmapPaint {
        blend_mode,
        ..PixmapPaint::default()
    };
    below.draw_pixmap(0, 0, above.as_ref(), &paint, Transform::identity(), None);
}

fn blend_mode(mode: MixBlendMode) -> BlendMode {
    crate::raster::blend::blend_mode(mode)
}

fn composite(below: &mut Pixmap, above: &Pixmap, operator: CompositeStep) {
    let mode = match operator {
        CompositeStep::Over => BlendMode::SourceOver,
        CompositeStep::In => BlendMode::SourceIn,
        CompositeStep::Out => BlendMode::SourceOut,
        CompositeStep::Atop => BlendMode::SourceAtop,
        CompositeStep::Xor => BlendMode::Xor,
        CompositeStep::Lighter => BlendMode::Plus,
        CompositeStep::Arithmetic(k) => {
            arithmetic(below.data_mut(), above.data(), k);
            return;
        }
    };
    draw(below, above, mode);
}

/// `k1 · in · in2 + k2 · in + k3 · in2 + k4` of the premultiplied values.
fn arithmetic(below: &mut [u8], above: &[u8], [k1, k2, k3, k4]: [f32; 4]) {
    let (below, _) = below.as_chunks_mut::<4>();
    let (above, _) = above.as_chunks::<4>();
    for (b, a) in below.iter_mut().zip(above) {
        let mut out = [0.0_f32; 4];
        for ((out, a), b) in out.iter_mut().zip(a).zip(&*b) {
            let (a, b) = (f32::from(*a) / 255.0, f32::from(*b) / 255.0);
            *out = (k1 * a * b + k2 * a + k3 * b + k4).clamp(0.0, 1.0);
        }
        // No color is above its alpha.
        let alpha = out[3];
        *b = out.map(|v| (v.min(alpha) * 255.0 + 0.5) as u8);
    }
}

/// Replaces each pixel by what `f` gives for it. A row of equal pixels is computed once.
fn each_pixel(data: &mut [u8], mut f: impl FnMut([u8; 4]) -> [u8; 4]) {
    let (pixels, _) = data.as_chunks_mut::<4>();
    let mut known = ([0; 4], f([0; 4]));
    for px in pixels {
        if *px != known.0 {
            known = (*px, f(*px));
        }
        *px = known.1;
    }
}

/// The color and the alpha of a premultiplied pixel, 0 to 1.
fn straight(px: [u8; 4]) -> [f32; 4] {
    if px[3] == 0 {
        return [0.0; 4];
    }
    let scale = 1.0 / f32::from(px[3]);
    let color = |v: u8| f32::from(v) * scale;
    [
        color(px[0]),
        color(px[1]),
        color(px[2]),
        f32::from(px[3]) / 255.0,
    ]
}

fn premultiplied(color: [f32; 4]) -> [u8; 4] {
    let color = color.map(|v| v.clamp(0.0, 1.0));
    let alpha = color[3];
    let channel = |v: f32| (v * alpha * 255.0 + 0.5) as u8;
    [
        channel(color[0]),
        channel(color[1]),
        channel(color[2]),
        (alpha * 255.0 + 0.5) as u8,
    ]
}

fn color_matrix(data: &mut [u8], m: &[f32; 20]) {
    let (rows, _) = m.as_chunks::<5>();
    each_pixel(data, |px| {
        let color = straight(px);
        let mut out = [0.0; 4];
        for (out, row) in out.iter_mut().zip(rows) {
            let sum: f32 = row.iter().zip(&color).map(|(m, c)| m * c).sum();
            *out = sum + row[4];
        }
        premultiplied(out)
    });
}

fn transfer(data: &mut [u8], functions: &[TransferFunction; 4]) {
    let tables = functions.each_ref().map(|f| {
        let mut table = [0.0_f32; 256];
        for (i, v) in table.iter_mut().enumerate() {
            *v = transferred(f, i as f32 / 255.0);
        }
        table
    });
    each_pixel(data, |px| {
        let color = straight(px).map(|v| (v * 255.0 + 0.5) as u8);
        let mut out = [0.0; 4];
        for ((out, table), v) in out.iter_mut().zip(&tables).zip(color) {
            *out = table[usize::from(v)];
        }
        premultiplied(out)
    });
}

/// The value of `function` at `c`.
fn transferred(function: &TransferFunction, c: f32) -> f32 {
    let value = match function {
        TransferFunction::Identity => c,
        TransferFunction::Table(table) => {
            let steps = table.len().saturating_sub(1);
            let at = (c * steps as f32).floor().min(steps as f32);
            let value = |i: usize| table.get(i).or(table.last()).copied().unwrap_or(c);
            let (from, to) = (value(at as usize), value(at as usize + 1));
            from + (c * steps as f32 - at) * (to - from)
        }
        TransferFunction::Discrete(table) => {
            let at = (c * table.len() as f32).floor() as usize;
            table.get(at).or(table.last()).copied().unwrap_or(c)
        }
        TransferFunction::Linear(slope, intercept) => slope * c + intercept,
        TransferFunction::Gamma(amplitude, exponent, offset) => {
            amplitude * c.powf(*exponent) + offset
        }
    };
    if value.is_finite() {
        value.clamp(0.0, 1.0)
    } else {
        0.0
    }
}

#[cfg(test)]
mod tests;
