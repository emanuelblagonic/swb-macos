//! `feTurbulence` (Filter Effects 1 §9.21,
//! <https://drafts.fxtf.org/filter-effects-1/#feTurbulenceElement>): the noise function of
//! Ken Perlin with the random numbers that the specification gives, so that each browser
//! draws the same noise. This is its reference algorithm.

use swb_style::Turbulence;

use super::graph::Area;

/// The size of the lattice.
const SIZE: usize = 256;

/// What the specification adds to a coordinate, so that it is positive.
const SHIFT: f64 = 4096.0;

/// The most octaves that are summed.
pub(super) const MAX_OCTAVES: u32 = 10;

/// Where the noise is.
pub(super) struct Place {
    /// Device px per user unit, and the origin of the user space.
    pub(super) scale: [f32; 2],
    pub(super) origin: [f32; 2],
    /// How far beyond a px of the target its noise is, in user units.
    pub(super) shift: [f32; 2],
}

/// The tables of one seed.
struct Lattice {
    selector: Vec<usize>,
    /// By channel and place.
    gradient: [Vec<[f64; 2]>; 4],
}

/// The random numbers of the specification: a generator of Park and Miller.
struct Random(i64);

impl Random {
    fn new(seed: f32) -> Random {
        let seed = seed as i64;
        let seed = if seed <= 0 {
            -(seed % (M - 1)) + 1
        } else {
            seed
        };
        Random(seed.min(M - 1))
    }

    fn next(&mut self) -> i64 {
        const A: i64 = 16807;
        const Q: i64 = 127_773;
        const R: i64 = 2836;
        let result = A * (self.0 % Q) - R * (self.0 / Q);
        self.0 = if result <= 0 { result + M } else { result };
        self.0
    }
}

/// 2^31 - 1.
const M: i64 = 2_147_483_647;

impl Lattice {
    fn new(seed: f32) -> Lattice {
        let size = SIZE as i64;
        let mut random = Random::new(seed);
        let gradient = [(); 4].map(|()| {
            let mut row: Vec<[f64; 2]> = Vec::with_capacity(2 * SIZE + 2);
            for _ in 0..SIZE {
                let mut part = || ((random.next() % (2 * size)) - size) as f64 / size as f64;
                let (x, y) = (part(), part());
                let length = x.hypot(y);
                row.push(if length > 0.0 {
                    [x / length, y / length]
                } else {
                    [0.0; 2]
                });
            }
            row
        });
        let mut selector: Vec<usize> = (0..SIZE).collect();
        for i in (1..SIZE).rev() {
            let j = (random.next() % size) as usize;
            selector.swap(i, j);
        }
        // The specification repeats the tables, so that an index needs no remainder twice.
        selector.extend_from_within(..);
        selector.extend_from_within(..2);
        let gradient = gradient.map(|mut row| {
            row.extend_from_within(..);
            row.extend_from_within(..2);
            row
        });
        Lattice { selector, gradient }
    }

    fn select(&self, i: usize) -> usize {
        self.selector.get(i).copied().unwrap_or(0)
    }

    /// The noise of all four channels at `point`. It starts again after `tile` places of
    /// the lattice.
    fn noise(&self, point: [f64; 2], tile: Option<[i64; 2]>) -> [f64; 4] {
        let axis = |v: f64, axis: usize| {
            let t = v + SHIFT;
            // Numbers beyond an `i64` stay at its ends: nothing is left of their fractions.
            let mut low = t.floor() as i64;
            let mut high = low.saturating_add(1);
            if let Some(size) = tile.map(|tile| tile[axis]) {
                let end = (SHIFT as i64).saturating_add(size);
                if low >= end {
                    low -= size;
                }
                if high >= end {
                    high -= size;
                }
            }
            let mask = |v: i64| (v & (SIZE as i64 - 1)) as usize;
            let part = t - t.floor();
            (mask(low), mask(high), part)
        };
        let (x0, x1, dx) = axis(point[0], 0);
        let (y0, y1, dy) = axis(point[1], 1);
        let (left, right) = (self.select(x0), self.select(x1));
        let corners = [
            (self.select(left + y0), dx, dy),
            (self.select(right + y0), dx - 1.0, dy),
            (self.select(left + y1), dx, dy - 1.0),
            (self.select(right + y1), dx - 1.0, dy - 1.0),
        ];
        let curve = |t: f64| t * t * (3.0 - 2.0 * t);
        let mix = |t: f64, a: f64, b: f64| a + t * (b - a);
        let (across, down) = (curve(dx), curve(dy));
        let mut out = [0.0; 4];
        for (out, gradient) in out.iter_mut().zip(&self.gradient) {
            let [a, b, c, d] = corners.map(|(at, x, y)| {
                let g = gradient.get(at).copied().unwrap_or_default();
                x * g[0] + y * g[1]
            });
            *out = mix(down, mix(across, a, b), mix(across, c, d));
        }
        out
    }
}

/// Draws the noise into the px `area` of `data`, which has rows of `width` px.
pub(super) fn draw(
    data: &mut [u8],
    width: usize,
    area: &Area,
    turbulence: &Turbulence,
    place: &Place,
) {
    let lattice = Lattice::new(turbulence.seed);
    let unit =
        |v: f32, axis: usize| f64::from(v - place.origin[axis]) / f64::from(place.scale[axis]);
    let middle = |v: i32, axis: usize| unit(v as f32 + 0.5, axis) + f64::from(place.shift[axis]);
    let mut frequency = turbulence.frequency.map(f64::from);
    let mut tile = None;
    if let Some(size) = turbulence.stitch {
        let size = size.map(f64::from);
        // A tile holds a whole number of periods.
        for (f, size) in frequency.iter_mut().zip(size) {
            if *f > 0.0 && size > 0.0 {
                let (low, high) = ((size * *f).floor() / size, (size * *f).ceil() / size);
                *f = if low > 0.0 && *f / low < high / *f {
                    low
                } else {
                    high
                };
            }
        }
        // Chrome 159 lets the tile begin at the origin of the user space, wherever the
        // subregion is.
        tile = Some([0, 1].map(|i: usize| (size[i] * frequency[i] + 0.5) as i64));
    }
    let octaves = turbulence.octaves.min(MAX_OCTAVES);
    let (pixels, _) = data.as_chunks_mut::<4>();
    for y in area.y0..area.y1 {
        let Some(row) = pixels.get_mut(y as usize * width..(y as usize + 1) * width) else {
            return;
        };
        let v = middle(y, 1) * frequency[1];
        for x in area.x0..area.x1 {
            let Some(px) = row.get_mut(x as usize) else {
                break;
            };
            let point = [middle(x, 0) * frequency[0], v];
            let sum = octaves_at(&lattice, point, octaves, turbulence.fractal, tile);
            let value = sum.map(|v| {
                let v = if turbulence.fractal {
                    f64::midpoint(v, 1.0)
                } else {
                    v
                };
                v.clamp(0.0, 1.0)
            });
            let channel = |v: f64| (v * value[3] * 255.0 + 0.5) as u8;
            *px = [
                channel(value[0]),
                channel(value[1]),
                channel(value[2]),
                (value[3] * 255.0 + 0.5) as u8,
            ];
        }
    }
}

/// The sum of the octaves at `point`, each with twice the frequency and half the weight.
fn octaves_at(
    lattice: &Lattice,
    mut point: [f64; 2],
    octaves: u32,
    fractal: bool,
    mut tile: Option<[i64; 2]>,
) -> [f64; 4] {
    let mut sum = [0.0; 4];
    let mut weight = 1.0;
    for _ in 0..octaves {
        let noise = lattice.noise(point, tile);
        for (sum, v) in sum.iter_mut().zip(noise) {
            *sum += if fractal { v } else { v.abs() } * weight;
        }
        point = point.map(|v| v * 2.0);
        weight /= 2.0;
        tile = tile.map(|tile| tile.map(|size| size.saturating_mul(2)));
    }
    sum
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_random_numbers_are_those_of_the_specification() {
        // "After 10000 iterations the result is 1043618065" for the seed 1.
        let mut random = Random::new(1.0);
        let mut last = 0;
        for _ in 0..10_000 {
            last = random.next();
        }
        assert_eq!(last, 1_043_618_065);
    }
}
