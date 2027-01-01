//! The filter primitives that take the pixels of other places (Filter Effects 1 §9):
//! `feOffset`, `feMorphology`, `feConvolveMatrix`, `feDisplacementMap` and `feTile`.

use swb_style::{Convolution, ConvolveEdge};
use tiny_skia::Pixmap;

use super::graph::Area;

/// The number of columns that a vertical pass of a morphology takes at a time.
const STRIP: usize = 16;

/// The pixels of a picture with their places.
struct Pixels<'a> {
    data: &'a [[u8; 4]],
    width: i32,
    height: i32,
}

impl<'a> Pixels<'a> {
    fn of(picture: &'a Pixmap) -> Self {
        Pixels {
            data: picture.data().as_chunks::<4>().0,
            width: i32::try_from(picture.width()).unwrap_or(i32::MAX),
            height: i32::try_from(picture.height()).unwrap_or(i32::MAX),
        }
    }

    /// The pixel at (`x`, `y`); transparent outside.
    fn at(&self, x: i32, y: i32) -> [u8; 4] {
        if x < 0 || y < 0 || x >= self.width || y >= self.height {
            return [0; 4];
        }
        let index = y as usize * self.width as usize + x as usize;
        self.data.get(index).copied().unwrap_or_default()
    }
}

/// A picture of the size of `like` with what `f` gives for each place.
fn draw(like: &Pixmap, mut f: impl FnMut(i32, i32) -> [u8; 4]) -> Option<Pixmap> {
    let mut out = Pixmap::new(like.width(), like.height())?;
    let width = like.width() as usize;
    let (pixels, _) = out.data_mut().as_chunks_mut::<4>();
    for (y, row) in pixels.chunks_exact_mut(width).enumerate() {
        for (x, px) in row.iter_mut().enumerate() {
            *px = f(x as i32, y as i32);
        }
    }
    Some(out)
}

/// `picture` moved by `by` px, with a linear interpolation for a fraction.
pub(super) fn offset(picture: Pixmap, by: [f32; 2]) -> Option<Pixmap> {
    // A fraction of less than 1/256 changes no value.
    let split = |v: f32| {
        let (whole, part) = (v.floor(), v - v.floor());
        let part = (part * 256.0).round() as u32;
        (whole as i32 + i32::from(part == 256), part % 256)
    };
    let ((dx, fx), (dy, fy)) = (split(by[0]), split(by[1]));
    if (dx, fx, dy, fy) == (0, 0, 0, 0) {
        return Some(picture);
    }
    let from = Pixels::of(&picture);
    if fx == 0 && fy == 0 {
        return draw(&picture, |x, y| {
            from.at(x.saturating_sub(dx), y.saturating_sub(dy))
        });
    }
    draw(&picture, |x, y| {
        let (x, y) = (x.saturating_sub(dx), y.saturating_sub(dy));
        let (left, up) = (x.saturating_sub(1), y.saturating_sub(1));
        let corners = [
            (from.at(x, y), (256 - fx) * (256 - fy)),
            (from.at(left, y), fx * (256 - fy)),
            (from.at(x, up), (256 - fx) * fy),
            (from.at(left, up), fx * fy),
        ];
        let mut sum = [1_u32 << 15; 4];
        for (px, weight) in corners {
            for (sum, v) in sum.iter_mut().zip(px) {
                *sum += u32::from(v) * weight;
            }
        }
        sum.map(|v| (v >> 16) as u8)
    })
}

/// The smallest or largest values of `line` in windows of `radius` px on both sides; the
/// px outside are transparent. `work` is scratch.
///
/// In blocks of the size of the window, a window is the end of one block and the start of
/// the next: two values for each place, whatever the radius is.
fn extreme(line: &mut [[u8; 4]], radius: usize, dilate: bool, work: &mut [Vec<[u8; 4]>; 2]) {
    let pick = |a: [u8; 4], b: [u8; 4]| {
        let mut out = a;
        for (out, b) in out.iter_mut().zip(b) {
            *out = if dilate { b.max(*out) } else { b.min(*out) };
        }
        out
    };
    let window = 2 * radius + 1;
    let len = line.len() + 2 * radius;
    let [starts, ends] = work;
    starts.clear();
    starts.resize(len, [0; 4]);
    if let Some(middle) = starts.get_mut(radius..radius + line.len()) {
        middle.copy_from_slice(line);
    }
    ends.clone_from(starts);
    // From the start of each block to each place.
    for block in starts.chunks_mut(window) {
        let mut before = None;
        for px in block {
            *px = before.map_or(*px, |before| pick(before, *px));
            before = Some(*px);
        }
    }
    // From each place to the end of its block.
    for block in ends.chunks_mut(window) {
        let mut behind = None;
        for px in block.iter_mut().rev() {
            *px = behind.map_or(*px, |behind| pick(behind, *px));
            behind = Some(*px);
        }
    }
    let windows = ends.iter().zip(starts.iter().skip(window - 1));
    for (px, (end, start)) in line.iter_mut().zip(windows) {
        *px = pick(*end, *start);
    }
}

/// `feMorphology` with the whole px `radius` of each axis. Two radii of 0 change nothing.
pub(super) fn morphology(
    data: &mut [u8],
    (width, height): (usize, usize),
    dilate: bool,
    radius: [f32; 2],
) {
    let (pixels, _) = data.as_chunks_mut::<4>();
    let mut work = [Vec::new(), Vec::new()];
    // A window of more than the line is all of it.
    let (across, down) = (
        (radius[0] as usize).min(width),
        (radius[1] as usize).min(height),
    );
    if across > 0 {
        for row in pixels.chunks_exact_mut(width) {
            extreme(row, across, dilate, &mut work);
        }
    }
    if down == 0 {
        return;
    }
    let mut columns = vec![[0_u8; 4]; STRIP * height];
    for left in (0..width).step_by(STRIP) {
        let count = STRIP.min(width - left);
        for (y, row) in pixels.chunks_exact(width).enumerate() {
            for (x, px) in row.iter().skip(left).take(count).enumerate() {
                if let Some(to) = columns.get_mut(x * height + y) {
                    *to = *px;
                }
            }
        }
        for column in columns.chunks_exact_mut(height).take(count) {
            extreme(column, down, dilate, &mut work);
        }
        for (y, row) in pixels.chunks_exact_mut(width).enumerate() {
            for (x, px) in row.iter_mut().skip(left).take(count).enumerate() {
                *px = columns.get(x * height + y).copied().unwrap_or_default();
            }
        }
    }
}

/// The pixels of `from` that the colors of `map` say: half a channel is no distance.
pub(super) fn displace(
    from: &Pixmap,
    map: &Pixmap,
    scale: [f32; 2],
    channels: [u8; 2],
) -> Option<Pixmap> {
    let (from, map_px) = (Pixels::of(from), Pixels::of(map));
    draw(map, |x, y| {
        let px = map_px.at(x, y);
        let value = |channel: u8| {
            let v = px.get(usize::from(channel)).copied().unwrap_or(0);
            match (channel, px[3]) {
                (_, 0) => 0.0,
                (3, alpha) => f32::from(alpha) / 255.0,
                (_, alpha) => f32::from(v) / f32::from(alpha),
            }
        };
        let moved = |at: i32, scale: f32, channel: u8| {
            (at as f32 + 0.5 + scale * (value(channel) - 0.5)).floor() as i32
        };
        from.at(
            moved(x, scale[0], channels[0]),
            moved(y, scale[1], channels[1]),
        )
    })
}

/// `from` repeated from the rectangle `tile` of whole px.
pub(super) fn tile(from: &Pixmap, tile: [f32; 4]) -> Option<Pixmap> {
    let [x0, y0, width, height] = tile.map(|v| v as i32);
    if width <= 0 || height <= 0 {
        return None;
    }
    let pixels = Pixels::of(from);
    let wrapped = |v: i32, from: i32, size: i32| from + v.saturating_sub(from).rem_euclid(size);
    draw(from, |x, y| {
        pixels.at(wrapped(x, x0, width), wrapped(y, y0, height))
    })
}

/// `feConvolveMatrix`. The edges are those of `area`.
pub(super) fn convolve(from: &Pixmap, matrix: &Convolution, area: &Area) -> Option<Pixmap> {
    let pixels = Pixels::of(from);
    let columns = matrix.order[0] as i32;
    let [target_x, target_y] = matrix.target.map(|v| v as i32);
    let read = |x: i32, y: i32| {
        let inside = |v: i32, from: i32, to: i32| match matrix.edge {
            ConvolveEdge::Duplicate => Some(v.clamp(from, to - 1)),
            ConvolveEdge::Wrap => Some(from + (v - from).rem_euclid(to - from)),
            ConvolveEdge::None => (from..to).contains(&v).then_some(v),
        };
        let place = inside(x, area.x0, area.x1).zip(inside(y, area.y0, area.y1));
        let px = place.map_or([0; 4], |(x, y)| pixels.at(x, y));
        if matrix.preserve_alpha && px[3] > 0 {
            let scale = 255.0 / f32::from(px[3]);
            [0, 1, 2, 3].map(|c: usize| f32::from(px[c]) * scale)
        } else {
            px.map(f32::from)
        }
    };
    if area.is_empty() {
        return None;
    }
    draw(from, |x, y| {
        if x < area.x0 || x >= area.x1 || y < area.y0 || y >= area.y1 {
            return [0; 4];
        }
        let mut sum = [0.0_f32; 4];
        // The matrix is turned by 180 degrees.
        for (i, weight) in matrix.kernel.iter().rev().enumerate() {
            if *weight == 0.0 {
                continue;
            }
            let (i, j) = (i as i32 / columns, i as i32 % columns);
            let px = read(x - target_x + j, y - target_y + i);
            for (sum, v) in sum.iter_mut().zip(px) {
                *sum += v * weight;
            }
        }
        let bias = matrix.bias * 255.0;
        let whole = |v: f32| (v + 0.5).clamp(0.0, 255.0) as u8;
        if matrix.preserve_alpha {
            let alpha = pixels.at(x, y)[3];
            let scale = f32::from(alpha) / 255.0;
            let color = |v: f32| whole((v / matrix.divisor + bias).clamp(0.0, 255.0) * scale);
            return [color(sum[0]), color(sum[1]), color(sum[2]), alpha];
        }
        let out = sum.map(|v| whole(v / matrix.divisor + bias));
        out.map(|v| v.min(out[3]))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The values of a window one by one.
    fn slow(line: &[[u8; 4]], radius: usize, dilate: bool) -> Vec<[u8; 4]> {
        let at = |i: isize| {
            let index = usize::try_from(i).ok();
            index.and_then(|i| line.get(i)).copied().unwrap_or_default()
        };
        (0..line.len() as isize)
            .map(|i| {
                let mut out = at(i);
                for k in i - radius as isize..=i + radius as isize {
                    for (out, v) in out.iter_mut().zip(at(k)) {
                        *out = if dilate { v.max(*out) } else { v.min(*out) };
                    }
                }
                out
            })
            .collect()
    }

    #[test]
    fn the_extreme_values_are_those_of_each_window() {
        let mut state = 7_u32;
        let mut next = || {
            state = state.wrapping_mul(1_103_515_245).wrapping_add(12345);
            (state >> 16) as u8
        };
        for len in [1, 2, 7, 30] {
            let line: Vec<[u8; 4]> = (0..len).map(|_| [next(), next(), next(), next()]).collect();
            for radius in [1, 2, 5, 29] {
                for dilate in [false, true] {
                    let mut fast = line.clone();
                    extreme(&mut fast, radius, dilate, &mut [Vec::new(), Vec::new()]);
                    assert_eq!(fast, slow(&line, radius, dilate), "{len} {radius} {dilate}");
                }
            }
        }
    }

    #[test]
    fn a_half_pixel_offset_mixes_two_pixels() {
        let mut picture = Pixmap::new(4, 1).expect("a picture");
        picture.data_mut()[4..8].copy_from_slice(&[200, 100, 0, 200]);
        let moved = offset(picture, [0.5, 0.0]).expect("a picture");
        assert_eq!(moved.data()[4..8], [100, 50, 0, 100]);
        assert_eq!(moved.data()[8..12], [100, 50, 0, 100]);
        assert_eq!(moved.data()[12..], [0; 4]);
    }
}
