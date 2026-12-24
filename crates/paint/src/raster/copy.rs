//! Images that are drawn pixel for pixel: a canvas, a video or a picture at
//! its own size in device pixels. The general path samples the image with
//! floating point numbers for each pixel; here whole rows are copied, with
//! the same result.
//!
//! A WebGL canvas that fills the window has a new image in every frame, so
//! this is most of the work of such a frame.

use tiny_skia::{PixmapMut, PixmapRef, Rect, Transform};

use super::parallel;

/// The pixels that are tested for opacity and copied together.
const RUN: usize = 16;

/// `v` as a whole number of pixels, if it is one.
pub(super) fn whole(v: f32) -> Option<i64> {
    // Every whole f32 of this size is exact.
    (v.fract() == 0.0 && v.abs() < 1e7).then_some(v as i64)
}

/// Draws `image` with its upper left corner at `origin` into `rect`, both
/// in the coordinates that `transform` moves into `target`. With `over` the
/// image is composited (`SourceOver`), else its pixels replace the target's
/// (`Source`). Returns false, and draws nothing, if the numbers are not
/// whole pixels or if `rect` reaches outside the image: then the caller
/// samples.
pub(super) fn copy_image(
    target: &mut PixmapMut<'_>,
    rect: Rect,
    image: PixmapRef<'_>,
    origin: (f32, f32),
    transform: Transform,
    over: bool,
) -> bool {
    if !transform.is_identity() && !transform.is_translate() {
        return false;
    }
    let edges = [
        whole(rect.left() + transform.tx),
        whole(rect.top() + transform.ty),
        whole(rect.right() + transform.tx),
        whole(rect.bottom() + transform.ty),
        whole(origin.0 + transform.tx),
        whole(origin.1 + transform.ty),
    ];
    let [
        Some(left),
        Some(top),
        Some(right),
        Some(bottom),
        Some(x),
        Some(y),
    ] = edges
    else {
        return false;
    };
    let (image_width, image_height) = (i64::from(image.width()), i64::from(image.height()));
    if left < x || top < y || right > x + image_width || bottom > y + image_height {
        return false;
    }
    let width = i64::from(target.width());
    let (left, right) = (left.max(0), right.min(width));
    let (top, bottom) = (top.max(0), bottom.min(i64::from(target.height())));
    if left >= right || top >= bottom {
        return true;
    }
    // All values are between 0 and the size of a pixmap now.
    let (columns, rows) = ((right - left) as usize, (bottom - top) as usize);
    let stride = width as usize * 4;
    let from = |row: usize| {
        ((top - y) as usize + row) * image_width as usize * 4 + (left - x) as usize * 4
    };
    let data = image.data();
    let first = top as usize * stride;
    let Some(lines) = target.data_mut().get_mut(first..first + rows * stride) else {
        return false;
    };
    parallel::for_rows(lines, stride, columns * rows, |row, line| {
        let start = left as usize * 4;
        let (Some(out), Some(pixels)) = (
            line.get_mut(start..start + columns * 4),
            data.get(from(row)..from(row) + columns * 4),
        ) else {
            return;
        };
        if over {
            composite_row(out, pixels);
        } else {
            out.copy_from_slice(pixels);
        }
    });
    true
}

/// `SourceOver` of premultiplied pixels: opaque runs are copied.
pub(super) fn composite_row(out: &mut [u8], pixels: &[u8]) {
    for (out, pixels) in out.chunks_mut(RUN * 4).zip(pixels.chunks(RUN * 4)) {
        let (source, _) = pixels.as_chunks::<4>();
        // All alphas of the run in one value, without a branch per pixel.
        if source.iter().fold(255, |all, p| all & p[3]) == 255 {
            out.copy_from_slice(pixels);
            continue;
        }
        let (out, _) = out.as_chunks_mut::<4>();
        for (d, s) in out.iter_mut().zip(source) {
            let rest = 255 - u32::from(s[3]);
            for (d, s) in d.iter_mut().zip(s) {
                // The nearest level. A tie is not possible: 255 is odd.
                let kept = (u32::from(*d) * rest * 2 + 255) / 510;
                *d = (u32::from(*s) + kept).min(255) as u8;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tiny_skia::{BlendMode, FilterQuality, Paint, Pattern, Pixmap, SpreadMode};

    /// The general path of the raster.
    fn sampled(
        target: &mut Pixmap,
        rect: Rect,
        image: &Pixmap,
        origin: (f32, f32),
        transform: Transform,
        over: bool,
    ) {
        let paint = Paint {
            shader: Pattern::new(
                image.as_ref(),
                SpreadMode::Pad,
                FilterQuality::Nearest,
                1.0,
                Transform::from_translate(origin.0, origin.1),
            ),
            blend_mode: if over {
                BlendMode::SourceOver
            } else {
                BlendMode::Source
            },
            anti_alias: false,
            ..Paint::default()
        };
        target.as_mut().fill_rect(rect, &paint, transform, None);
    }

    fn pixmap(width: u32, height: u32, pixel: impl Fn(u32, u32) -> [u8; 4]) -> Pixmap {
        let mut pixmap = Pixmap::new(width, height).unwrap();
        let (pixels, _) = pixmap.data_mut().as_chunks_mut::<4>();
        for (k, p) in pixels.iter_mut().enumerate() {
            *p = pixel(k as u32 % width, k as u32 / width);
        }
        pixmap
    }

    /// Every alpha over every level of the target, with colors from 0 to
    /// the alpha.
    #[test]
    fn composited_pixels_equal_the_sampled_ones() {
        let image = pixmap(256, 256, |a, y| {
            let c = |k: u32| (a * ((y * 7 + k) % 256) / 255) as u8;
            [c(0), c(85), c(170), a as u8]
        });
        let back = pixmap(256, 256, |_, y| [y as u8, y as u8, (255 - y) as u8, 255]);
        let clear = pixmap(256, 256, |x, y| {
            let v = (x * y / 255) as u8;
            [v, v / 2, 0, y.max(u32::from(v)) as u8]
        });
        let rect = Rect::from_xywh(0.0, 0.0, 256.0, 256.0).unwrap();
        for back in [back, clear] {
            for over in [true, false] {
                let (mut one, mut two) = (back.clone(), back.clone());
                let at = Transform::identity();
                sampled(&mut one, rect, &image, (0.0, 0.0), at, over);
                let done = copy_image(
                    &mut two.as_mut(),
                    rect,
                    image.as_ref(),
                    (0.0, 0.0),
                    at,
                    over,
                );
                assert!(done);
                assert!(one.data() == two.data(), "over: {over}");
            }
        }
    }

    /// Parts of an image, also ones that leave the target.
    #[test]
    fn parts_equal_the_sampled_ones() {
        let image = pixmap(300, 200, |x, y| {
            let a = if x % 40 < 25 { 255 } else { (y % 256) as u8 };
            [a / 2, a / 3, a, a]
        });
        let back = pixmap(250, 180, |x, y| [x as u8, y as u8, 9, 255]);
        for (rect, origin, shift) in [
            ((10.0, 20.0, 100.0, 50.0), (10.0, 20.0), (0.0, 0.0)),
            ((33.0, 41.0, 117.0, 59.0), (5.0, 7.0), (-20.0, -30.0)),
            ((-40.0, -30.0, 300.0, 200.0), (-40.0, -30.0), (0.0, 0.0)),
            ((100.0, 100.0, 300.0, 200.0), (100.0, 100.0), (3.0, 5.0)),
            ((400.0, 0.0, 20.0, 20.0), (400.0, 0.0), (0.0, 0.0)),
        ] {
            let rect = Rect::from_xywh(rect.0, rect.1, rect.2, rect.3).unwrap();
            let at = Transform::from_translate(shift.0, shift.1);
            let (mut one, mut two) = (back.clone(), back.clone());
            sampled(&mut one, rect, &image, origin, at, true);
            assert!(copy_image(
                &mut two.as_mut(),
                rect,
                image.as_ref(),
                origin,
                at,
                true
            ));
            assert!(one.data() == two.data(), "{rect:?}");
        }
    }

    #[test]
    fn other_positions_are_left_to_the_sampler() {
        let image = pixmap(20, 20, |_, _| [255; 4]);
        let mut target = Pixmap::new(40, 40).unwrap();
        let mut refused = |rect: (f32, f32, f32, f32), origin, at| {
            let rect = Rect::from_xywh(rect.0, rect.1, rect.2, rect.3).unwrap();
            !copy_image(&mut target.as_mut(), rect, image.as_ref(), origin, at, true)
        };
        let still = Transform::identity();
        assert!(refused((0.5, 0.0, 10.0, 10.0), (0.0, 0.0), still));
        assert!(refused((0.0, 0.0, 10.0, 10.0), (0.0, 0.25), still));
        assert!(refused((0.0, 0.0, 21.0, 10.0), (0.0, 0.0), still));
        assert!(refused((0.0, 0.0, 10.0, 10.0), (1.0, 0.0), still));
        assert!(refused(
            (0.0, 0.0, 10.0, 10.0),
            (0.0, 0.0),
            Transform::from_scale(2.0, 2.0)
        ));
        assert!(refused((0.0, 0.0, 10.0, 10.0), (f32::NAN, 0.0), still));
        assert!(target.data().iter().all(|v| *v == 0));
    }
}
