//! Linear gradients for the rasterizer (CSS Images 3 §3,
//! <https://www.w3.org/TR/css-images-3/#gradients>): the gradient line,
//! the color stop fixup, the shader for tiny-skia and the premultiplied
//! interpolation of stops with different alpha. [`gradient_tile`] renders
//! one tile into a pixmap.

use swb_layout::{Point, Rect};
use swb_style::Rgba;
use tiny_skia::{
    GradientStop, IntSize, LinearGradient, Paint, Pixmap, Shader, SpreadMode, Transform,
};

use super::ramp::hint_points;
use super::shaded::PointShader;
use super::{solid_paint, to_skia_color};

/// A gradient to draw: the shared drawing code (tiles, clips, masks) takes
/// each kind.
#[derive(Clone, Copy)]
pub(super) enum GradientRef<'a> {
    /// `linear-gradient()`: tiny-skia's shader, or the pixels of `linear.rs`.
    Linear(&'a swb_style::LinearGradient),
    /// `radial-gradient()`: the pixels of `radial.rs`.
    Radial(&'a swb_style::RadialGradient),
    /// `conic-gradient()`: the pixels of `conic.rs`.
    Conic(&'a swb_style::ConicGradient),
}

impl GradientRef<'_> {
    /// True if swb computes the pixels itself ([`PointShader`]).
    pub(super) fn is_shaded(self) -> bool {
        match self {
            GradientRef::Linear(g) => is_shaded(g),
            GradientRef::Radial(_) | GradientRef::Conic(_) => true,
        }
    }

    /// One tile of the gradient rendered at `size` (the tile is the
    /// gradient's box).
    pub(super) fn tile(self, current: Rgba, tile: Rect, size: IntSize) -> Option<Pixmap> {
        match self {
            GradientRef::Linear(g) if !self.is_shaded() => gradient_tile(g, current, tile, size),
            _ => {
                let shader = PointShader::new(self, current, tile.width, tile.height)?;
                let step = (
                    f64::from(tile.width) / f64::from(size.width()),
                    f64::from(tile.height) / f64::from(size.height()),
                );
                shader.render((size.width(), size.height()), (0.0, 0.0), step)
            }
        }
    }
}

/// The most color stops of a linear gradient that tiny-skia's shader paints: it looks for the
/// place of each pixel among them one after the other (100,000 stops: 16 s for a page).
const MAX_SHADER_STOPS: usize = 64;

/// True if swb computes the pixels of `gradient` itself (`linear.rs`): its colors do not mix as 8-bit
/// colors in sRGB, or it has many stops.
pub(crate) fn is_shaded(gradient: &swb_style::LinearGradient) -> bool {
    gradient.stops.len() > MAX_SHADER_STOPS || gradient.mixes_in().is_some()
}

/// The gradient line of a linear gradient whose box is `rect`: its start
/// and end points and its length. The line goes through the center of
/// `rect` at the gradient angle, with the length that CSS Images 3 §3.1.1
/// defines (<https://www.w3.org/TR/css-images-3/#linear-gradient-syntax>).
pub(crate) fn gradient_line(rect: Rect, angle_deg: f32) -> (Point, Point, f32) {
    let (sin, cos) = angle_deg.to_radians().sin_cos();
    let half_len = f32::midpoint(rect.width * sin.abs(), rect.height * cos.abs());
    let cx = rect.x + rect.width / 2.0;
    let cy = rect.y + rect.height / 2.0;
    (
        Point::new(cx - sin * half_len, cy + cos * half_len),
        Point::new(cx + sin * half_len, cy - cos * half_len),
        half_len * 2.0,
    )
}

/// The positions of the color stops along the gradient line as fractions
/// of its length (CSS Images 3 §3.4.3,
/// <https://drafts.csswg.org/css-images-3/#color-stop-fixup>): a first
/// stop without a position is at 0 and a last one at 100%, a position
/// before an earlier one is moved up to it, and the stops without a
/// position between two with one are spread evenly. They are not limited
/// to 0..1.
pub(super) fn stop_positions(
    gradient: &swb_style::LinearGradient,
    line_len: f32,
) -> (Vec<f32>, Vec<(usize, f32)>) {
    let fraction = |p: &swb_style::LengthPercentage| {
        if line_len > 0.0 {
            p.resolve(line_len) / line_len
        } else {
            0.0
        }
    };
    let mut positions: Vec<Option<f32>> = gradient
        .stops
        .iter()
        .map(|(_, pos)| pos.as_ref().map(fraction))
        .collect();
    if let Some(first) = positions.first_mut() {
        first.get_or_insert(0.0);
    }
    if let Some(last) = positions.last_mut() {
        last.get_or_insert(1.0);
    }
    // A position before an earlier stop or hint moves up to it.
    let mut highest = f32::NEG_INFINITY;
    let mut given_hints = gradient.hints.iter().peekable();
    let mut hints = Vec::with_capacity(gradient.hints.len());
    for (i, slot) in positions.iter_mut().enumerate() {
        if let Some(p) = slot {
            highest = highest.max(*p);
            *p = highest;
        }
        if let Some((_, hint)) = given_hints.next_if(|(before, _)| *before == i) {
            highest = highest.max(fraction(hint));
            hints.push((i, highest));
        }
    }
    let given: Vec<Option<f64>> = positions.iter().map(|p| p.map(f64::from)).collect();
    let stops = spread(&given).into_iter().map(|p| p as f32).collect();
    (stops, hints)
}

/// The positions of all stops: a run of stops without a position is spread
/// evenly between the stops next to it (CSS Images 3 §3.4.3, the last step
/// of the fixup). Shared by the linear and the radial gradient.
pub(super) fn spread(given: &[Option<f64>]) -> Vec<f64> {
    let n = given.len();
    let mut out = vec![0.0; n];
    let mut i = 0;
    while i < n {
        if let Some(p) = given.get(i).copied().flatten() {
            out[i] = p;
            i += 1;
            continue;
        }
        let before = i
            .checked_sub(1)
            .and_then(|j| out.get(j))
            .copied()
            .unwrap_or(0.0);
        let end = (i..n)
            .find(|&j| given.get(j).copied().flatten().is_some())
            .unwrap_or(n);
        let after = given.get(end).copied().flatten().unwrap_or(before);
        let steps = (end - i + 1) as f64;
        for (k, slot) in out.iter_mut().enumerate().take(end).skip(i) {
            *slot = before + (after - before) * (k - i + 1) as f64 / steps;
        }
        i = end;
    }
    out
}

/// The color of a gradient that has no shader ([`gradient_shader`] gives
/// `None`): the last stop of a repeating gradient whose stops are at one
/// position (Chromium 148 paints the last color, where CSS Images 3
/// asks for the average of the colors: measured in
/// `tools/probes/gradients.json`), else the first stop.
pub(super) fn degenerate_color(gradient: &swb_style::LinearGradient) -> Option<&swb_style::Color> {
    let stop = if gradient.repeating {
        gradient.stops.last()
    } else {
        gradient.stops.first()
    };
    stop.map(|(color, _)| color)
}

/// The shader of a linear gradient whose gradient line goes from
/// `line.0` to `line.1` (mapped by `transform` to device px) and is
/// `line_len` CSS px long; `None` for a degenerate gradient (a single stop
/// or a zero-length line, or a repeating one whose stops are at one
/// position). The shader's own line goes from the first to the last stop,
/// so that a repeating gradient repeats that part of the line and stops
/// outside 0..1 are right.
pub(super) fn gradient_shader(
    gradient: &swb_style::LinearGradient,
    current: Rgba,
    line_len: f32,
    (start, end): (Point, Point),
    transform: Transform,
) -> Option<Shader<'static>> {
    let (positions, hints) = stop_positions(gradient, line_len);
    let first = *positions.first()?;
    let last = *positions.last()?;
    let span = last - first;
    let repeating = gradient.repeating;
    if !(span.is_finite() && first.is_finite()) || (repeating && span <= 1e-6) {
        return None;
    }
    // Stops at one position make a step: a shorter line is enough.
    let span = span.max(1e-6);
    let along = |t: f32| ((t - first) / span).clamp(0.0, 1.0);
    let mut hints = hints.into_iter().peekable();
    let mut stops: Vec<(f32, tiny_skia::Color)> = Vec::with_capacity(positions.len());
    for (i, ((color, _), &t)) in gradient.stops.iter().zip(&positions).enumerate() {
        let color = color.resolve(current);
        stops.push((along(t), to_skia_color(color)));
        let Some((_, hint)) = hints.next_if(|&(before, _)| before == i) else {
            continue;
        };
        let (Some((next, _)), Some(&end)) = (gradient.stops.get(i + 1), positions.get(i + 1))
        else {
            continue;
        };
        hint_stops(
            (color, t),
            (next.resolve(current), end),
            hint,
            &mut |at, color| stops.push((along(at), color)),
        );
    }
    let stops: Vec<GradientStop> = premultiplied_stops(stops)
        .into_iter()
        .map(|(t, color)| GradientStop::new(t, color))
        .collect();
    let spread = if repeating {
        SpreadMode::Repeat
    } else {
        SpreadMode::Pad
    };
    let at = |t: f32| {
        tiny_skia::Point::from_xy(
            start.x + (end.x - start.x) * t,
            start.y + (end.y - start.y) * t,
        )
    };
    LinearGradient::new(at(first), at(first + span), stops, spread, transform)
}

/// The stops that stand for a transition hint at `hint` between the stops
/// `from` and `to` (color and position): the points of [`hint_points`], with
/// their colors mixed in premultiplied space. A hint at an end makes a step.
fn hint_stops(
    from: (Rgba, f32),
    to: (Rgba, f32),
    hint: f32,
    push: &mut dyn FnMut(f32, tiny_skia::Color),
) {
    let width = to.1 - from.1;
    if hint <= from.1 {
        push(from.1, to_skia_color(to.0));
        return;
    }
    if hint >= to.1 {
        push(to.1, to_skia_color(from.0));
        return;
    }
    for (x, mix) in hint_points(f64::from((hint - from.1) / width)) {
        let mix = mix as f32;
        let (a0, a1) = (f32::from(from.0.a) / 255.0, f32::from(to.0.a) / 255.0);
        let alpha = a0 + (a1 - a0) * mix;
        let channel = |c0: u8, c1: u8| {
            let (c0, c1) = (f32::from(c0) / 255.0, f32::from(c1) / 255.0);
            if alpha > 0.0 {
                ((c0 * a0 * (1.0 - mix) + c1 * a1 * mix) / alpha).clamp(0.0, 1.0)
            } else {
                c0
            }
        };
        let color = tiny_skia::Color::from_rgba(
            channel(from.0.r, to.0.r),
            channel(from.0.g, to.0.g),
            channel(from.0.b, to.0.b),
            alpha.clamp(0.0, 1.0),
        );
        if let Some(color) = color {
            push(from.1 + width * x as f32, color);
        }
    }
}

/// The most stops that [`premultiplied_stops`] adds to the two that each
/// pair of stops keeps (the sections beyond the first of each pair). The
/// result has at most `2 * (n - 1) + MAX_GRADIENT_STOPS` stops for `n`
/// input stops: linear in the input, which the parser does not limit.
pub(super) const MAX_GRADIENT_STOPS: usize = 1024;

/// The most sections that [`premultiplied_stops`] cuts a pair of stops
/// into: the error of the approximation is below 0.5 of a level.
pub(super) const MAX_STOP_SECTIONS: usize = 32;

/// The stops of a gradient for tiny-skia, which interpolates colors without
/// the alpha, so that the gradient is interpolated in premultiplied space
/// (CSS Images 3 §3.5.3, <https://drafts.csswg.org/css-images-3/#coloring-gradient-line>;
/// Chromium does the same, measured with `tools/probes/gradients.json`).
///
/// Between two stops of different alpha the color without alpha is
/// `(c0·a0·(1-t) + c1·a1·t) / (a0·(1-t) + a1·t)`, which is not linear:
/// the pair is cut into up to [`MAX_STOP_SECTIONS`] sections (in
/// proportion to the difference of the alphas) with the exact color at
/// their ends. A fully transparent stop has the color of the stop next to
/// it on each side (a stop at the position of both neighbors becomes two).
/// Stops with the same alpha or the same color need no change.
pub(super) fn premultiplied_stops(
    stops: Vec<(f32, tiny_skia::Color)>,
) -> Vec<(f32, tiny_skia::Color)> {
    let plain = |a: tiny_skia::Color, b: tiny_skia::Color| {
        a.alpha() == b.alpha()
            || (a.red() == b.red() && a.green() == b.green() && a.blue() == b.blue())
    };
    if stops.len() < 2 || stops.windows(2).all(|w| plain(w[0].1, w[1].1)) {
        return stops;
    }
    // The sections of each pair, scaled to the budget.
    let wanted: Vec<usize> = stops
        .windows(2)
        .map(|w| {
            let (a0, a1) = (w[0].1.alpha(), w[1].1.alpha());
            if plain(w[0].1, w[1].1) || a0 == 0.0 || a1 == 0.0 {
                1
            } else {
                ((a0 - a1).abs() * MAX_STOP_SECTIONS as f32).ceil().max(2.0) as usize
            }
        })
        .collect();
    let total: usize = wanted.iter().sum::<usize>() + 2 * stops.len();
    let scale = if total > MAX_GRADIENT_STOPS {
        MAX_GRADIENT_STOPS as f32 / total as f32
    } else {
        1.0
    };
    let mut out: Vec<(f32, tiny_skia::Color)> = Vec::with_capacity(total.min(MAX_GRADIENT_STOPS));
    let mut push = |t: f32, color: tiny_skia::Color| {
        if out.last().is_none_or(|(lt, lc)| *lt != t || *lc != color) {
            out.push((t, color));
        }
    };
    for (pair, sections) in stops.windows(2).zip(wanted) {
        let ((t0, c0), (t1, c1)) = ((pair[0].0, pair[0].1), (pair[1].0, pair[1].1));
        let (a0, a1) = (c0.alpha(), c1.alpha());
        if plain(c0, c1) {
            push(t0, c0);
            push(t1, c1);
            continue;
        }
        let with_alpha = |from: tiny_skia::Color, a: f32| {
            tiny_skia::Color::from_rgba(from.red(), from.green(), from.blue(), a).unwrap_or(from)
        };
        // A transparent end has the color of the other end.
        let start = if a0 == 0.0 { with_alpha(c1, 0.0) } else { c0 };
        let end = if a1 == 0.0 { with_alpha(c0, 0.0) } else { c1 };
        push(t0, start);
        let sections = ((sections as f32 * scale) as usize).max(1);
        for k in 1..sections {
            let u = k as f32 / sections as f32;
            let a = a0 + (a1 - a0) * u;
            if a <= 0.0 {
                continue;
            }
            let mix = |x0: f32, x1: f32| ((x0 * a0 * (1.0 - u) + x1 * a1 * u) / a).clamp(0.0, 1.0);
            let color = tiny_skia::Color::from_rgba(
                mix(c0.red(), c1.red()),
                mix(c0.green(), c1.green()),
                mix(c0.blue(), c1.blue()),
                a.clamp(0.0, 1.0),
            );
            if let Some(color) = color {
                push(t0 + (t1 - t0) * u, color);
            }
        }
        push(t1, end);
    }
    out
}

/// Renders a linear gradient whose box is `tile` (CSS px) into a pixmap of
/// `size`.
pub(super) fn gradient_tile(
    gradient: &swb_style::LinearGradient,
    current: Rgba,
    tile: Rect,
    size: IntSize,
) -> Option<Pixmap> {
    let mut pixmap = Pixmap::new(size.width(), size.height())?;
    let (width, height) = (size.width() as f32, size.height() as f32);
    // The gradient is computed in CSS px and scaled to the pixmap, so its
    // angle stays right when the pixmap has other proportions.
    let to_pixmap = Transform::from_scale(width / tile.width, height / tile.height);
    let (start, end, line_len) = gradient_line(
        Rect::new(0.0, 0.0, tile.width, tile.height),
        gradient.angle_in(tile.width, tile.height),
    );
    let paint = match gradient_shader(gradient, current, line_len, (start, end), to_pixmap) {
        Some(shader) => Paint {
            shader,
            anti_alias: false,
            ..Paint::default()
        },
        None => solid_paint(degenerate_color(gradient)?.resolve(current), false),
    };
    let rect = tiny_skia::Rect::from_xywh(0.0, 0.0, width, height)?;
    pixmap.fill_rect(rect, &paint, Transform::identity(), None);
    Some(pixmap)
}
