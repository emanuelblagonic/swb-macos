//! The color stop list of the gradients that compute each pixel themselves
//! (`radial.rs`, `conic.rs`): the color stop fixup
//! (<https://www.w3.org/TR/css-images-3/#color-stop-fixup>), the transition
//! hints, repeating, and the interpolation in premultiplied space
//! (<https://www.w3.org/TR/css-images-3/#coloring-gradient-line>).
//!
//! The pixel colors are not dithered (Chromium dithers CSS gradients; the
//! linear gradient does not either).

use swb_style::Rgba;

use super::gradient::spread;

/// A color with premultiplied float channels, 0 to 255.
type Premultiplied = [f64; 4];

/// A color stop: the position along the gradient (1 is the full ray or turn) and the
/// color.
#[derive(Clone, Copy, Debug)]
struct Stop {
    at: f64,
    color: Premultiplied,
    /// The color as given, for a solid fill.
    rgba: Rgba,
}

/// The number of steps of a [`Table`].
const TABLE_STEPS: usize = 4096;

/// The colors of a smooth stop list (no hints, no stops closer than a
/// sixteenth of the list) at [`TABLE_STEPS`] equal steps from the first to
/// the last stop, in premultiplied float channels, so that a pixel needs two
/// reads and a mix instead of a search. The pieces of the list are at least
/// 256 steps long, so the straight lines between the steps stay within half
/// a level of the list.
#[derive(Debug)]
struct Table {
    first: f64,
    steps_per_unit: f64,
    colors: Vec<[f32; 4]>,
}

impl Table {
    fn color(&self, t: f64, repeating: bool) -> [u8; 4] {
        let steps = TABLE_STEPS as f64;
        let position = (t - self.first) * self.steps_per_unit;
        let position = if repeating {
            fract_euclid(position / steps) * steps
        } else {
            position.clamp(0.0, steps)
        };
        let step = (position as usize).min(TABLE_STEPS - 1);
        let along = (position - step as f64) as f32;
        let (Some(from), Some(to)) = (self.colors.get(step), self.colors.get(step + 1)) else {
            return [0; 4];
        };
        let mix = |k: usize| from[k] + (to[k] - from[k]) * along;
        let alpha = ((mix(3) + 0.5) as u32).min(255);
        let channel = |k: usize| ((mix(k) + 0.5) as u32).min(alpha) as u8;
        [channel(0), channel(1), channel(2), alpha as u8]
    }
}

/// `value` minus the largest whole number that is at most `value`, in 0 to 1
/// (`f64::floor` is a call of the C library on the baseline x86-64 target).
pub(super) fn fract_euclid(value: f64) -> f64 {
    let fraction = value - (value as i64) as f64;
    if fraction < 0.0 {
        fraction + 1.0
    } else {
        fraction
    }
}

/// The fixed-up color stops and hints of a gradient.
#[derive(Debug)]
pub(super) struct Ramp {
    stops: Vec<Stop>,
    /// For each pair of stops, the transition hint between them, if any,
    /// with its curve made once (see [`Hint`]).
    hints: Vec<Option<Hint>>,
    repeating: bool,
    /// The colors of a smooth stop list at equal steps (see [`Table`]).
    table: Option<Table>,
}

impl Ramp {
    /// The stop list of the colors with their given positions (`hints` holds
    /// the hint after each), or `None` without color stops.
    pub(super) fn new(
        colors: &[(Rgba, Option<f64>)],
        mut hints: Vec<Option<f64>>,
        repeating: bool,
    ) -> Option<Ramp> {
        let count = colors.len();
        if count == 0 {
            return None;
        }
        let mut at: Vec<Option<f64>> = colors.iter().map(|(_, p)| *p).collect();
        if let Some(first) = at.first_mut() {
            first.get_or_insert(0.0);
        }
        if let Some(last) = at.last_mut() {
            last.get_or_insert(1.0);
        }
        // A position before an earlier stop or hint moves up to it.
        let mut highest = f64::NEG_INFINITY;
        for (slot, hint) in at.iter_mut().zip(&mut hints) {
            if let Some(p) = slot {
                highest = highest.max(*p);
                *p = highest;
            }
            if let Some(h) = hint {
                highest = highest.max(*h);
                *h = highest;
            }
        }
        let at = spread(&at);
        let stops: Vec<Stop> = colors
            .iter()
            .zip(&at)
            .map(|(&(rgba, _), &at)| Stop {
                at,
                color: premultiply(rgba),
                rgba,
            })
            .collect();
        // The hint after stop `i`, relative to the pair of stops `i` and `i + 1`.
        let hints = hints
            .iter()
            .enumerate()
            .map(|(i, hint)| {
                let (from, to) = (stops.get(i)?, stops.get(i + 1)?);
                Hint::between(hint.as_ref().copied()?, from.at, to.at)
            })
            .collect();
        let mut ramp = Ramp {
            stops,
            hints,
            repeating,
            table: None,
        };
        ramp.table = ramp.smooth_table();
        Some(ramp)
    }

    /// The positions of the stops.
    #[cfg(test)]
    pub(super) fn positions(&self) -> Vec<f64> {
        self.stops.iter().map(|s| s.at).collect()
    }

    /// The [`Table`] of the stop list, if it is smooth.
    fn smooth_table(&self) -> Option<Table> {
        let (first, last) = (self.stops.first()?, self.stops.last()?);
        let span = last.at - first.at;
        let smooth = self.stops.len() >= 2
            && span.is_finite()
            && span > 1e-9
            && self.hints.iter().all(Option::is_none)
            && self
                .stops
                .windows(2)
                .all(|w| w[1].at - w[0].at >= span / 16.0);
        if !smooth {
            return None;
        }
        let colors = (0..=TABLE_STEPS)
            .map(|i| {
                let c = self.interpolate(first.at + span * i as f64 / TABLE_STEPS as f64);
                [c[0] as f32, c[1] as f32, c[2] as f32, c[3] as f32]
            })
            .collect();
        Some(Table {
            first: first.at,
            steps_per_unit: TABLE_STEPS as f64 / span,
            colors,
        })
    }

    /// The color that paints the whole box, if there is one: a single stop,
    /// or a repeating list whose stops are at one position (Chromium 148
    /// paints the last color, as for the linear gradient: see
    /// `degenerate_color` in `gradient.rs`).
    pub(super) fn solid(&self) -> Option<Rgba> {
        let last = self.stops.last()?;
        let flat = self.stops.len() == 1
            || (self.repeating
                && self
                    .stops
                    .first()
                    .is_some_and(|first| last.at - first.at <= 1e-9));
        flat.then_some(last.rgba)
    }

    /// The premultiplied color at position `t` along the gradient.
    pub(super) fn color_of(&self, t: f64) -> [u8; 4] {
        if let Some(table) = &self.table {
            return table.color(t, self.repeating);
        }
        let (Some(first), Some(last)) = (self.stops.first(), self.stops.last()) else {
            return [0; 4];
        };
        let t = if self.repeating {
            let span = (last.at - first.at).max(1e-9);
            first.at + span * fract_euclid((t - first.at) / span)
        } else {
            t
        };
        bytes(self.interpolate(t))
    }

    /// The color between the stops at `t`, interpolated in premultiplied
    /// space; before the first and after the last stop their colors.
    fn interpolate(&self, t: f64) -> Premultiplied {
        // The number of stops at or before `t`: a hard stop at `t` already
        // has the color after it.
        let after = self.stops.partition_point(|s| s.at <= t);
        let (Some(from), Some(to)) = (
            after.checked_sub(1).and_then(|i| self.stops.get(i)),
            self.stops.get(after),
        ) else {
            return match after {
                0 => self.stops.first().map_or([0.0; 4], |s| s.color),
                _ => self.stops.last().map_or([0.0; 4], |s| s.color),
            };
        };
        let width = to.at - from.at;
        let mut u = ((t - from.at) / width).clamp(0.0, 1.0);
        let hint = after
            .checked_sub(1)
            .and_then(|i| self.hints.get(i))
            .and_then(Option::as_ref);
        if let Some(hint) = hint {
            u = hint.apply(u);
        }
        let mut out = [0.0; 4];
        for (o, (a, b)) in out.iter_mut().zip(from.color.iter().zip(&to.color)) {
            *o = a + (b - a) * u;
        }
        out
    }
}

/// The points of the curve that a transition hint gives between two stops:
/// (position, parameter of the colors), both relative to the pair, for a
/// hint at `hint` (above 0, below 1). CSS Images 3 §3.5.3 asks for the
/// exponent that makes the color at the hint the average of the two stops.
///
/// Chromium 148 draws the curve as straight pieces through nine of its
/// points, which differ from it where it is steep (before an early hint). The
/// points are fitted to the conic gradients of `tools/probes/css-conic-gradient.json`
/// (hints at 10, 65 and 80% of the interval: within 3 levels at every point of
/// the boxes) and to the radial gradients of `css-radial-gradient.json`: for a
/// hint after the middle, 7/13 to 12/13 of the way to the hint, the hint, and
/// the thirds after it; for an early hint the mirror image. The rule is a fit
/// to those measurements, not Chromium's algorithm.
pub(super) fn hint_points(hint: f64) -> [(f64, f64); 9] {
    let exponent = 0.5_f64.ln() / hint.ln();
    let rest = 1.0 - hint;
    std::array::from_fn(|i| {
        let k = f64::from(i as u32 + 1);
        let x = match (hint > 0.5, k <= 6.0) {
            (true, true) => hint * (k + 6.0) / 13.0,
            (true, false) => hint + rest * (k - 7.0) / 3.0,
            (false, _) if k <= 3.0 => hint * k / 3.0,
            (false, _) => hint + rest * (k - 3.0) / 13.0,
        };
        (x, x.powf(exponent))
    })
}

/// A transition hint between two stops, made once per gradient: the points
/// of [`hint_points`] cost a logarithm and nine powers, too much for each
/// pixel.
#[derive(Clone, Copy, Debug)]
enum Hint {
    /// At the first stop or before it: the color of the second stop.
    AtStart,
    /// At the second stop or after it: the color of the first stop.
    AtEnd,
    /// The straight pieces through these points.
    Curve([(f64, f64); 9]),
}

impl Hint {
    /// The hint at `at` between the stops at `from` and `to`; `None` for a
    /// pair without width, whose colors no pixel mixes.
    fn between(at: f64, from: f64, to: f64) -> Option<Hint> {
        let width = to - from;
        if !width.is_finite() || width <= 0.0 {
            return None;
        }
        let hint = ((at - from) / width).clamp(0.0, 1.0);
        Some(if hint <= 0.0 {
            Hint::AtStart
        } else if hint >= 1.0 {
            Hint::AtEnd
        } else {
            Hint::Curve(hint_points(hint))
        })
    }

    /// The interpolation parameter after the hint, for the parameter `u`
    /// (0 to 1) without it.
    fn apply(&self, u: f64) -> f64 {
        let points = match self {
            Hint::AtStart => return 1.0,
            Hint::AtEnd => return 0.0,
            Hint::Curve(points) => points,
        };
        // The piece of `u`: from the last point before it to the first after it.
        let (mut a, mut b) = ((0.0, 0.0), (1.0, 1.0));
        for &point in points {
            if point.0 <= u {
                a = point;
            } else {
                b = point;
                break;
            }
        }
        a.1 + (b.1 - a.1) * (u - a.0) / (b.0 - a.0)
    }
}

/// The premultiplied color as bytes: each channel rounded (the values are
/// not negative; `as` saturates), and not above the alpha. (`f64::round`
/// is a call of the C library on the baseline x86-64 target and costs more
/// than the rest of the shading.)
fn bytes(c: Premultiplied) -> [u8; 4] {
    let a = ((c[3] + 0.5) as u32).min(255);
    let channel = |v: f64| ((v + 0.5) as u32).min(a) as u8;
    [channel(c[0]), channel(c[1]), channel(c[2]), a as u8]
}

fn premultiply(c: Rgba) -> Premultiplied {
    let a = f64::from(c.a);
    [
        f64::from(c.r) * a / 255.0,
        f64::from(c.g) * a / 255.0,
        f64::from(c.b) * a / 255.0,
        a,
    ]
}
