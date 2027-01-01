//! `feDiffuseLighting` and `feSpecularLighting` (Filter Effects 1 §11,
//! <https://drafts.fxtf.org/filter-effects-1/#LightSourcesDefinition>): the alpha of the
//! input is a height map that a light shines on.

use swb_style::{Light, Lighting};
use tiny_skia::Pixmap;

use super::graph::Area;
use super::space::Space;

type Vector = [f32; 3];

fn dot(a: Vector, b: Vector) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn normalized(v: Vector) -> Vector {
    let length = dot(v, v).sqrt();
    if length > 0.0 {
        v.map(|c| c / length)
    } else {
        v
    }
}

/// The cosine of the angle over which the edge of a light cone fades in (measured in
/// Chrome 159; the specification leaves the smoothing open).
const CONE_EDGE: f32 = 0.016;

/// The heights of the input in `area`.
struct Heights<'a> {
    alpha: &'a [[u8; 4]],
    width: usize,
    area: &'a Area,
    surface: f32,
}

impl Heights<'_> {
    fn at(&self, x: i32, y: i32) -> f32 {
        let index = usize::try_from(y)
            .ok()
            .zip(usize::try_from(x).ok())
            .filter(|(_, x)| *x < self.width)
            .map(|(y, x)| y * self.width + x);
        let px = index.and_then(|i| self.alpha.get(i));
        px.map_or(0.0, |px| f32::from(px[3]) / 255.0)
    }

    /// The normal of the surface at (`x`, `y`): a Sobel filter, with the kernels of the
    /// specification at the edges of the area.
    fn normal(&self, x: i32, y: i32) -> Vector {
        let (left, right) = (x > self.area.x0, x + 1 < self.area.x1);
        let (up, down) = (y > self.area.y0, y + 1 < self.area.y1);
        // The difference along one axis, in three lines across.
        let slope = |along: (bool, bool), across: (bool, bool), at: &dyn Fn(i32, i32) -> f32| {
            let (from, to) = (-i32::from(along.0), i32::from(along.1));
            if from == to {
                return 0.0;
            }
            let mut sum = 0.0;
            let mut weights = 0.0;
            for (line, weight) in [(-1, 1.0), (0, 2.0), (1, 1.0)] {
                if line < 0 && !across.0 || line > 0 && !across.1 {
                    continue;
                }
                sum += weight * (at(to, line) - at(from, line));
                weights += weight;
            }
            // The factors of the specification: 1/4 inside, 1/2 and 1/3 at an edge, 2/3 in a
            // corner.
            2.0 * sum / (weights * (to - from) as f32)
        };
        let dx = slope((left, right), (up, down), &|a, b| self.at(x + a, y + b));
        let dy = slope((up, down), (left, right), &|a, b| self.at(x + b, y + a));
        normalized([-self.surface * dx, -self.surface * dy, 1.0])
    }
}

/// Draws the light that `lighting` gives for the picture `from` into the px `area` of
/// `data`, which has the same size.
pub(super) fn draw(data: &mut [u8], from: &Pixmap, area: &Area, lighting: &Lighting, space: Space) {
    let width = from.width() as usize;
    let heights = Heights {
        alpha: from.data().as_chunks::<4>().0,
        width,
        area,
        surface: lighting.surface,
    };
    let color = [lighting.color.r, lighting.color.g, lighting.color.b].map(|v| space.channel(v));
    let (pixels, _) = data.as_chunks_mut::<4>();
    for (y, row) in (0i32..).zip(pixels.chunks_exact_mut(width.max(1))) {
        if y < area.y0 || y >= area.y1 {
            continue;
        }
        for (x, px) in (0i32..).zip(row) {
            if x < area.x0 || x >= area.x1 {
                continue;
            }
            let at = [
                x as f32 + 0.5,
                y as f32 + 0.5,
                lighting.surface * heights.at(x, y),
            ];
            let (to_light, strength) = light_at(&lighting.light, at);
            let normal = heights.normal(x, y);
            let lit_by = |light: f32| color.map(|v| channel(v * lighting.constant * light));
            *px = match lighting.specular {
                None => {
                    let [r, g, b] = lit_by(dot(normal, to_light).max(0.0) * strength);
                    [r, g, b, 255]
                }
                Some(exponent) => {
                    let half = normalized([to_light[0], to_light[1], to_light[2] + 1.0]);
                    let shine = dot(normal, half).max(0.0).powf(exponent);
                    let [r, g, b] = lit_by(shine * strength);
                    // The result is premultiplied.
                    [r, g, b, r.max(g).max(b)]
                }
            };
        }
    }
}

fn channel(v: f32) -> u8 {
    (v.clamp(0.0, 1.0) * 255.0 + 0.5) as u8
}

/// The direction from the point `at` to the light, and how much of it arrives.
fn light_at(light: &Light, at: Vector) -> (Vector, f32) {
    let towards = |from: &Vector| normalized([from[0] - at[0], from[1] - at[1], from[2] - at[2]]);
    match light {
        Light::Distant(direction) => (*direction, 1.0),
        Light::Point(from) => (towards(from), 1.0),
        Light::Spot {
            from,
            at: target,
            exponent,
            cone,
        } => {
            let to_light = towards(from);
            let axis = normalized([
                target[0] - from[0],
                target[1] - from[1],
                target[2] - from[2],
            ]);
            let along = -dot(to_light, axis);
            if along <= 0.0 {
                return (to_light, 0.0);
            }
            let inside = cone.map_or(1.0, |cone| ((along - cone) / CONE_EDGE).clamp(0.0, 1.0));
            (to_light, along.powf(*exponent) * inside)
        }
    }
}
