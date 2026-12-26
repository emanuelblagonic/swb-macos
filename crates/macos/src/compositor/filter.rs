//! The passes of the filter of a backdrop.
//!
//! A blur is a Gaussian (Filter Effects 1,
//! <https://drafts.fxtf.org/filter-effects-1/#feGaussianBlurElement>) in two
//! passes, one for each direction, up to 3 standard deviations. The result of a
//! wide blur has only low frequencies, so it is computed at fewer places: one
//! for each quarter of the standard deviation. Each of them weighs all px of the
//! source. Between them the result is drawn bilinear; this is less than half a
//! level (of 255) off.
//!
//! Color steps after a blur run when the result is drawn, at full size.

use super::CompositorError;
use super::gpu::Texture;
use super::memory::Surface;
use super::picture::{ColorStep, FilterStep};
use super::plan::{FilterPass, Pass, Planner, StepRange};

/// The largest standard deviation, as in the CPU version (`swb-paint`).
const MAX_SIGMA: f32 = 256.0;

/// A blur with a smaller standard deviation changes no level.
const MIN_SIGMA: f32 = 0.15;

/// The places of a blur's result for one standard deviation.
const PLACES: f32 = 4.0;

/// The most functions of a filter, and the most color steps in one of them. Each
/// costs time in the graphics card for all px.
const MAX_STEPS: usize = 32;
const MAX_COLOR_STEPS: usize = 64;

/// A box of px in a texture.
pub(super) struct Image {
    pub(super) texture: Texture,
    pub(super) origin: (u32, u32),
    pub(super) size: (u32, u32),
}

/// The result of a filter.
pub(super) struct Filtered {
    pub(super) surface: Surface,
    /// The px that are used, from the top-left corner. Fewer than the box has:
    /// the result must be stretched.
    pub(super) surface_size: (u32, u32),
    /// The color steps that are left to do when it is drawn.
    pub(super) steps: StepRange,
}

/// A step that is left after the checks.
#[derive(Clone, Debug, PartialEq)]
enum Op {
    Blur(f32),
    Colors(Vec<ColorStep>),
}

/// The steps with usable numbers. Two blurs in a row are one: the variances
/// add up, also with mirrored edges.
fn usable(steps: &[FilterStep]) -> Vec<Op> {
    let mut ops: Vec<Op> = Vec::new();
    if steps.len() > MAX_STEPS {
        log::warn!("compositor: a filter with {} functions", steps.len());
    }
    for step in steps.iter().take(MAX_STEPS) {
        match step {
            FilterStep::Blur(sigma) if *sigma >= MIN_SIGMA => {
                let sigma = sigma.min(MAX_SIGMA);
                match ops.last_mut() {
                    Some(Op::Blur(before)) => *before = before.hypot(sigma).min(MAX_SIGMA),
                    _ => ops.push(Op::Blur(sigma)),
                }
            }
            FilterStep::Blur(_) => {}
            FilterStep::Colors(colors) => {
                let good = colors.iter().filter(|c| is_finite(c)).copied();
                match ops.last_mut() {
                    Some(Op::Colors(before)) => before.extend(good),
                    _ => ops.push(Op::Colors(good.collect())),
                }
                if let Some(Op::Colors(all)) = ops.last_mut() {
                    all.truncate(MAX_COLOR_STEPS);
                }
            }
        }
    }
    ops
}

fn is_finite(step: &ColorStep) -> bool {
    match step {
        ColorStep::Linear { slope, intercept } => slope.is_finite() && intercept.is_finite(),
        ColorStep::Matrix(m) => m.iter().all(|v| v.is_finite()),
        ColorStep::Opacity(factor) => factor.is_finite(),
    }
}

/// How many places a blur computes for `len` px.
fn places(len: u32, sigma: f32) -> u32 {
    let step = (sigma / PLACES).floor().max(1.0) as u32;
    len.div_ceil(step)
}

/// Plans the passes that filter `source`.
pub(super) fn plan(
    planner: &mut Planner<'_>,
    source: &Image,
    steps: &[FilterStep],
) -> Result<Filtered, CompositorError> {
    let full = source.size;
    let mut filtered: Option<Filtered> = None;
    for op in usable(steps) {
        match op {
            Op::Colors(colors) => {
                let steps = planner.plan.add_steps(&colors);
                if let Some(done) = &mut filtered {
                    done.steps = steps;
                } else {
                    filtered = Some(copy(planner, source, steps, full)?);
                }
            }
            Op::Blur(sigma) => {
                // The blur reads the px at full size.
                let mut before = filtered.take();
                if let Some(done) = before.take_if(|d| d.steps.1 > 0 || d.surface_size != full) {
                    let copied = copy(planner, &image(&done), done.steps, full);
                    planner.pool.give_back(done.surface);
                    before = Some(copied?);
                }
                let blurred = match &before {
                    Some(done) => blur(planner, &image(done), sigma),
                    None => blur(planner, source, sigma),
                };
                if let Some(done) = before {
                    planner.pool.give_back(done.surface);
                }
                filtered = Some(blurred?);
            }
        }
    }
    match filtered {
        Some(filtered) => Ok(filtered),
        None => copy(planner, source, (0, 0), full),
    }
}

fn image(filtered: &Filtered) -> Image {
    Image {
        texture: filtered.surface.texture.clone(),
        origin: (0, 0),
        size: filtered.surface_size,
    }
}

/// Draws `source` to a new surface of `size` px, with color steps.
fn copy(
    planner: &mut Planner<'_>,
    source: &Image,
    steps: StepRange,
    size: (u32, u32),
) -> Result<Filtered, CompositorError> {
    let surface = add_pass(planner, source, size, None, steps)?;
    Ok(Filtered {
        surface,
        surface_size: size,
        steps: (0, 0),
    })
}

fn blur(
    planner: &mut Planner<'_>,
    source: &Image,
    sigma: f32,
) -> Result<Filtered, CompositorError> {
    let (width, height) = source.size;
    let size = (places(width, sigma), places(height, sigma));
    let rows = (size.0, height);
    let first = add_pass(planner, source, rows, Some((sigma, false)), (0, 0))?;
    let between = Image {
        texture: first.texture.clone(),
        origin: (0, 0),
        size: rows,
    };
    let second = add_pass(planner, &between, size, Some((sigma, true)), (0, 0));
    planner.pool.give_back(first);
    Ok(Filtered {
        surface: second?,
        surface_size: size,
        steps: (0, 0),
    })
}

/// Adds a pass that draws `source` to `size` px of a new surface. `blur` is the
/// standard deviation and whether the direction is vertical.
fn add_pass(
    planner: &mut Planner<'_>,
    source: &Image,
    size: (u32, u32),
    blur: Option<(f32, bool)>,
    steps: StepRange,
) -> Result<Surface, CompositorError> {
    let target = planner.filter_surface(size)?;
    let (sigma, vertical) = blur.unwrap_or((0.0, false));
    let floats = [
        source.origin.0 as f32,
        source.origin.1 as f32,
        source.size.0 as f32,
        source.size.1 as f32,
        source.size.0 as f32 / size.0 as f32,
        source.size.1 as f32 / size.1 as f32,
        sigma,
    ];
    let mut words = [0; 12];
    words[..7].copy_from_slice(&floats.map(f32::to_bits));
    words[7..10].copy_from_slice(&[u32::from(vertical), steps.0, steps.1]);
    planner.plan.passes.push(Pass::Filter(FilterPass {
        source: source.texture.clone(),
        target: target.texture.clone(),
        size,
        blur: blur.is_some(),
        words,
    }));
    Ok(target)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blurs_and_colors_in_a_row_are_joined() {
        let opacity = ColorStep::Opacity(0.5);
        let ops = usable(&[
            FilterStep::Blur(3.0),
            FilterStep::Blur(f32::NAN),
            FilterStep::Blur(-1.0),
            FilterStep::Blur(4.0),
            FilterStep::Colors(vec![opacity, ColorStep::Opacity(f32::NAN)]),
            FilterStep::Colors(vec![opacity]),
            FilterStep::Blur(f32::INFINITY),
        ]);
        let expected = [
            Op::Blur(5.0),
            Op::Colors(vec![opacity, opacity]),
            Op::Blur(MAX_SIGMA),
        ];
        assert_eq!(ops, expected);
    }

    #[test]
    fn a_wide_blur_has_fewer_places() {
        assert_eq!(places(100, 1.0), 100);
        assert_eq!(places(100, 7.9), 100);
        assert_eq!(places(6016, 46.0), 547);
        assert_eq!(places(3, 200.0), 1);
    }
}
