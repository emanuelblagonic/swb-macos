//! From the steps of a [`Picture`] to the passes of the graphics card.
//!
//! Each open group has a list of draws. A list becomes a pass only when
//! something reads the group's surface: the end of the group, a backdrop, or
//! the end of the frame. So the target keeps one pass when a group opens over
//! it: the group's pass comes first, then the pass that draws the group.
//!
//! The passes run in the order of the plan. A surface goes back to the pool
//! when the last pass that reads it is in the plan; a later pass may then draw
//! to it.

use std::collections::HashMap;

use objc2_metal::MTLPixelFormat;

use super::CompositorError;
use super::filter::{self, Image};
use super::geometry::{Edges, NEAREST_W, Placed, Weld, intersect, rounded_in};
use super::gpu::{Device, FILTER_FORMAT, TARGET_FORMAT, Texture};
use super::memory::{Pool, Surface};
use super::picture::{Backdrop, Clip, ColorStep, Picture, Quad, Step, TargetArea, TextureId};

/// The most open groups. A deeper one draws nothing.
const MAX_DEPTH: usize = 32;

/// The flags of a quad in the shaders.
const EXACT: u32 = 1;
const NEAREST: u32 = 2;

/// The bytes of `Quad` in the shaders.
const QUAD_BYTES: usize = 144;

/// The passes of a frame and the data that they read.
#[derive(Debug, Default)]
pub(super) struct Plan {
    pub(super) passes: Vec<Pass>,
    /// The structs `Quad`, `RoundedBox` and `ColorStep` of the shaders.
    pub(super) quads: Vec<u8>,
    pub(super) boxes: Vec<u8>,
    pub(super) steps: Vec<u8>,
    box_count: u32,
    step_count: u32,
}

/// One pass.
#[derive(Debug)]
pub(super) enum Pass {
    Draw(DrawPass),
    Filter(FilterPass),
}

/// Draws quads to a surface.
#[derive(Debug)]
pub(super) struct DrawPass {
    pub(super) target: Texture,
    /// The color that the surface starts with (`None`: it keeps its pixels).
    pub(super) clear: Option<[f64; 4]>,
    pub(super) draws: Vec<Draw>,
}

/// One quad of a pass.
#[derive(Debug)]
pub(super) struct Draw {
    /// The number of the quad in [`Plan::quads`].
    pub(super) quad: usize,
    pub(super) texture: Texture,
    /// In px of the surface, inside it.
    pub(super) scissor: Edges,
}

/// Draws a filtered box of `source` to the first `size` px of `target`.
#[derive(Debug)]
pub(super) struct FilterPass {
    pub(super) source: Texture,
    pub(super) target: Texture,
    pub(super) size: (u32, u32),
    pub(super) blur: bool,
    /// `Pass` in the shaders.
    pub(super) words: [u32; 12],
}

/// The number of the first color step in [`Plan::steps`] and their count.
pub(super) type StepRange = (u32, u32);

impl Plan {
    /// Adds color steps.
    pub(super) fn add_steps(&mut self, steps: &[ColorStep]) -> StepRange {
        let first = self.step_count;
        for step in steps {
            let mut values = [0.0_f32; 9];
            let kind: u32 = match *step {
                ColorStep::Linear { slope, intercept } => {
                    values[..2].copy_from_slice(&[slope, intercept]);
                    0
                }
                ColorStep::Matrix(m) => {
                    values = m;
                    1
                }
                ColorStep::Opacity(factor) => {
                    values[0] = factor;
                    2
                }
            };
            self.steps.extend(kind.to_ne_bytes());
            put(&mut self.steps, &values);
            self.steps.extend([0; 8]);
        }
        let count = steps.len() as u32;
        self.step_count += count;
        (first, count)
    }

    /// Adds the rounded boxes of a clip, in px of a surface at `origin`.
    /// Returns the number of the first one.
    fn add_boxes(&mut self, boxes: &[super::RoundedBox], origin: (i32, i32)) -> u32 {
        let first = self.box_count;
        let (dx, dy) = (origin.0 as f32, origin.1 as f32);
        for b in boxes {
            let [left, top, right, bottom] = b.rect;
            put(
                &mut self.boxes,
                &[left - dx, top - dy, right - dx, bottom - dy],
            );
            put(&mut self.boxes, &b.radii.map(|r| r.0));
            put(&mut self.boxes, &b.radii.map(|r| r.1));
        }
        self.box_count += boxes.len() as u32;
        first
    }
}

fn put(bytes: &mut Vec<u8>, values: &[f32]) {
    bytes.extend(values.iter().flat_map(|v| v.to_ne_bytes()));
}

/// A texture of the caller.
#[derive(Debug)]
pub(super) struct Tile {
    pub(super) texture: Texture,
    pub(super) size: (u32, u32),
    /// Nothing was written yet: it is transparent, but its memory is undefined.
    pub(super) fresh: bool,
}

/// How a texture is drawn.
struct Paint<'a> {
    texture: &'a Texture,
    placed: Placed,
    nearest: bool,
    /// Where the texture may be sampled.
    limits: [f32; 4],
    opacity: f32,
    clip: &'a Clip,
    steps: StepRange,
}

/// Limits that do not limit.
const EVERYWHERE: [f32; 4] = [-1e9, -1e9, 1e9, 1e9];

/// The surface of a group, or the target.
struct Layer {
    texture: Texture,
    /// The px of the target that the surface holds.
    area: Edges,
    /// The size of the texture, which can be larger than the area.
    texture_size: (u32, u32),
    /// The color that it starts with, until a pass draws to it.
    clear: Option<[f64; 4]>,
    draws: Vec<Draw>,
    /// The surfaces that the draws read.
    held: Vec<Surface>,
    /// The surface itself (`None`: the target).
    own: Option<Surface>,
    weld: Weld,
}

/// Makes a plan.
pub(super) struct Planner<'a> {
    pub(super) device: &'a Device,
    pub(super) pool: &'a mut Pool,
    pub(super) tiles: &'a HashMap<TextureId, Tile>,
    pub(super) max_side: u32,
    pub(super) plan: Plan,
    layers: Vec<Layer>,
    /// The open groups that draw nothing: too deep or without pixels. While
    /// there are any, all steps draw nothing.
    hidden: usize,
}

impl<'a> Planner<'a> {
    /// Plans `picture` on `target`, a texture of `target_size` px, which is at
    /// least the picture's size.
    pub(super) fn plan(
        device: &'a Device,
        pool: &'a mut Pool,
        tiles: &'a HashMap<TextureId, Tile>,
        max_side: u32,
        picture: &Picture,
        target: &Texture,
        target_size: (u32, u32),
    ) -> Result<Plan, CompositorError> {
        let [red, green, blue] = picture.background.map(|v| f64::from(share(v)));
        let base = Layer {
            texture: target.clone(),
            area: [0, 0, picture.size.0 as i32, picture.size.1 as i32],
            texture_size: target_size,
            clear: Some([red, green, blue, 1.0]),
            draws: Vec::new(),
            held: Vec::new(),
            own: None,
            weld: Weld::default(),
        };
        let mut planner = Planner {
            device,
            pool,
            tiles,
            max_side,
            plan: Plan::default(),
            layers: vec![base],
            hidden: 0,
        };
        let done = planner.steps(&picture.steps);
        planner.finish();
        done.map(|()| planner.plan)
    }

    fn steps(&mut self, steps: &[Step]) -> Result<(), CompositorError> {
        for step in steps {
            match step {
                Step::Push { bounds } => self.push(*bounds)?,
                Step::Pop { .. } if self.hidden > 0 => self.hidden -= 1,
                Step::Pop { opacity, clip } => self.pop(*opacity, clip),
                _ if self.hidden > 0 => {}
                Step::Quad(quad) => self.quad(quad),
                Step::Backdrop(backdrop) => self.backdrop(backdrop)?,
            }
        }
        self.hidden = 0;
        while self.layers.len() > 1 {
            log::debug!("compositor: a group without an end");
            self.pop(1.0, &everything());
        }
        self.flush(0);
        Ok(())
    }

    /// Gives all surfaces back, also after an error.
    fn finish(&mut self) {
        for layer in self.layers.drain(..) {
            for surface in layer.held.into_iter().chain(layer.own) {
                self.pool.give_back(surface);
            }
        }
    }

    fn quad(&mut self, quad: &Quad) {
        let Some(tile) = self.tiles.get(&quad.texture) else {
            log::debug!("compositor: no texture {}", quad.texture);
            return;
        };
        if tile.fresh {
            return;
        }
        let Some(placed) = Placed::new(quad.source, quad.matrix, tile.size) else {
            return;
        };
        self.paint(Paint {
            texture: &tile.texture,
            placed,
            nearest: quad.nearest,
            limits: EVERYWHERE,
            opacity: quad.opacity,
            clip: &quad.clip,
            steps: (0, 0),
        });
    }

    /// Adds a draw to the innermost surface. False if nothing is visible.
    fn paint(&mut self, mut paint: Paint<'_>) -> bool {
        let Some(layer) = self.layers.last_mut() else {
            return false;
        };
        let opacity = share(paint.opacity);
        let Some(scissor) = intersect(paint.clip.rect, layer.area) else {
            return false;
        };
        let Some(visible) = intersect(scissor, paint.placed.bounds()) else {
            return false;
        };
        let Some(boxes) = rounded_in(paint.clip, visible) else {
            return false;
        };
        if opacity <= 0.0 {
            return false;
        }
        layer.weld.join(&mut paint.placed);
        let origin = (layer.area[0], layer.area[1]);
        let first_box = self.plan.add_boxes(&boxes, origin);
        let quad = self.plan.quads.len() / QUAD_BYTES;
        let count = boxes.len() as u32;
        let words = quad_words(
            &paint,
            opacity,
            origin,
            layer.texture_size,
            first_box,
            count,
        );
        self.plan
            .quads
            .extend(words.iter().flat_map(|w| w.to_ne_bytes()));
        layer.draws.push(Draw {
            quad,
            texture: paint.texture.clone(),
            scissor: moved(scissor, origin),
        });
        true
    }

    /// Draws a surface, and keeps it until the pass that reads it is planned.
    fn paint_surface(&mut self, surface: Surface, paint: Paint<'_>) {
        if !self.paint(paint) {
            self.pool.give_back(surface);
            return;
        }
        let top = self.layers.len() - 1;
        let layer = &mut self.layers[top];
        layer.held.push(surface);
        // Many groups one after the other would each need a surface.
        let held: u64 = layer.held.iter().map(Surface::pixels).sum();
        let base = self.layers[0].texture_size;
        if held > 2 * u64::from(base.0) * u64::from(base.1) {
            self.flush(top);
        }
    }

    /// Makes a pass of the draws of a surface, so that later passes can read it.
    fn flush(&mut self, index: usize) {
        let layer = &mut self.layers[index];
        if layer.draws.is_empty() && layer.clear.is_none() {
            return;
        }
        self.plan.passes.push(Pass::Draw(DrawPass {
            target: layer.texture.clone(),
            clear: layer.clear.take(),
            draws: std::mem::take(&mut layer.draws),
        }));
        for surface in layer.held.drain(..) {
            self.pool.give_back(surface);
        }
    }

    fn push(&mut self, bounds: TargetArea) -> Result<(), CompositorError> {
        let outer = self.layers.last().map_or([0; 4], |l| l.area);
        let area = (self.hidden == 0 && self.layers.len() <= MAX_DEPTH)
            .then(|| intersect(edges(bounds), outer))
            .flatten();
        let Some(area) = area else {
            self.hidden += 1;
            return Ok(());
        };
        let surface = self.surface(TARGET_FORMAT, extent(area))?;
        self.layers.push(Layer {
            texture: surface.texture.clone(),
            area,
            texture_size: surface.size,
            clear: Some([0.0; 4]),
            draws: Vec::new(),
            held: Vec::new(),
            own: Some(surface),
            weld: Weld::default(),
        });
        Ok(())
    }

    fn pop(&mut self, opacity: f32, clip: &Clip) {
        if self.layers.len() < 2 {
            log::debug!("compositor: the end of a group that is not open");
            return;
        }
        let top = self.layers.len() - 1;
        let layer = &self.layers[top];
        // `clear` is still there: no pass drew to the surface.
        let empty = layer.draws.is_empty() && layer.clear.is_some();
        let visible = share(opacity) > 0.0 && intersect(clip.rect, layer.area).is_some();
        if !empty && visible {
            self.flush(top);
        }
        let Some(layer) = self.layers.pop() else {
            return;
        };
        for surface in layer.held {
            self.pool.give_back(surface);
        }
        let Some(own) = layer.own else { return };
        if empty || !visible {
            self.pool.give_back(own);
            return;
        }
        let origin = (layer.area[0], layer.area[1]);
        self.paint_surface(
            own,
            Paint {
                texture: &layer.texture,
                placed: Placed::copied(layer.area, origin),
                nearest: false,
                limits: EVERYWHERE,
                opacity,
                clip,
                steps: (0, 0),
            },
        );
    }

    fn backdrop(&mut self, backdrop: &Backdrop) -> Result<(), CompositorError> {
        let top = self.layers.len() - 1;
        let Some(below) = top.checked_sub(backdrop.below as usize) else {
            log::debug!("compositor: a backdrop below the target");
            return Ok(());
        };
        let Some(area) = intersect(backdrop.rect, self.layers[below].area) else {
            return Ok(());
        };
        let visible = intersect(backdrop.clip.rect, self.layers[top].area)
            .is_some_and(|v| intersect(v, area).is_some());
        if !visible || share(backdrop.opacity) <= 0.0 {
            return Ok(());
        }
        self.flush(below);
        let layer = &self.layers[below];
        let source = Image {
            texture: layer.texture.clone(),
            origin: (
                (area[0] - layer.area[0]) as u32,
                (area[1] - layer.area[1]) as u32,
            ),
            size: extent(area),
        };
        let filtered = filter::plan(self, &source, &backdrop.steps)?;
        let size = filtered.surface_size;
        let placed = if size == extent(area) {
            Placed::copied(area, (area[0], area[1]))
        } else {
            Placed::stretched(area, size)
        };
        let texture = filtered.surface.texture.clone();
        self.paint_surface(
            filtered.surface,
            Paint {
                texture: &texture,
                placed,
                nearest: false,
                limits: [0.5, 0.5, size.0 as f32 - 0.5, size.1 as f32 - 0.5],
                opacity: backdrop.opacity,
                clip: &backdrop.clip,
                steps: filtered.steps,
            },
        );
        Ok(())
    }

    /// A surface for the result of a filter.
    pub(super) fn filter_surface(&mut self, size: (u32, u32)) -> Result<Surface, CompositorError> {
        self.surface(FILTER_FORMAT, size)
    }

    fn surface(
        &mut self,
        format: MTLPixelFormat,
        size: (u32, u32),
    ) -> Result<Surface, CompositorError> {
        self.pool
            .take(self.device, format, size, self.max_side)
            .ok_or(CompositorError::NoMemory(size.0, size.1))
    }
}

/// A quad with the layout of the shaders, on a surface whose top-left px is
/// `origin` of the target.
fn quad_words(
    paint: &Paint<'_>,
    opacity: f32,
    origin: (i32, i32),
    texture_size: (u32, u32),
    first_box: u32,
    box_count: u32,
) -> [u32; QUAD_BYTES / 4] {
    let mut words = [0; QUAD_BYTES / 4];
    let (width, height) = (f64::from(texture_size.0), f64::from(texture_size.1));
    for (k, c) in paint.placed.corners.iter().enumerate() {
        let x = c.x - f64::from(origin.0) * c.w;
        let y = c.y - f64::from(origin.1) * c.w;
        // The clip to 0 <= z cuts what is too close to the viewer.
        let clip = [
            2.0 * x / width - c.w,
            c.w - 2.0 * y / height,
            c.w - NEAREST_W,
            c.w,
        ];
        words[4 * k..4 * k + 4].copy_from_slice(&clip.map(|v| (v as f32).to_bits()));
        let texel = paint.placed.texels[k].map(|v| (v as f32).to_bits());
        words[16 + 2 * k..18 + 2 * k].copy_from_slice(&texel);
    }
    words[24..28].copy_from_slice(&paint.limits.map(f32::to_bits));
    let mut flags = if paint.nearest { NEAREST } else { 0 };
    if let Some((x, y)) = paint.placed.exact {
        flags |= EXACT;
        words[28] = (x - origin.0).cast_unsigned();
        words[29] = (y - origin.1).cast_unsigned();
    }
    let (first_step, step_count) = paint.steps;
    words[30..].copy_from_slice(&[
        opacity.to_bits(),
        flags,
        first_box,
        box_count,
        first_step,
        step_count,
    ]);
    words
}

/// A value from 0 to 1; NaN is 0.
fn share(v: f32) -> f32 {
    if v.is_nan() { 0.0 } else { v.clamp(0.0, 1.0) }
}

/// A clip that cuts nothing.
fn everything() -> Clip {
    Clip {
        rect: [i32::MIN, i32::MIN, i32::MAX, i32::MAX],
        rounded: Vec::new(),
    }
}

fn edges(area: TargetArea) -> Edges {
    let end = |start: i32, size: u32| start.saturating_add(i32::try_from(size).unwrap_or(i32::MAX));
    [
        area.x,
        area.y,
        end(area.x, area.width),
        end(area.y, area.height),
    ]
}

/// The width and height of a rectangle that is not empty.
fn extent(area: Edges) -> (u32, u32) {
    ((area[2] - area[0]) as u32, (area[3] - area[1]) as u32)
}

fn moved(area: Edges, origin: (i32, i32)) -> Edges {
    [
        area[0] - origin.0,
        area[1] - origin.1,
        area[2] - origin.0,
        area[3] - origin.1,
    ]
}
