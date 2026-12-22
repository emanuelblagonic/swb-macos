//! The context creation attributes and the size of the drawing buffer
//! (WebGL 1 §2.2 and §5.2, WebGL 2 §3.2, ADR 0060 section 4).

use swb_gpu_ipc::ContextAttributes;

use crate::generated::types::WebGLPowerPreference;

/// The largest area of a drawing buffer: 2^25 pixels (128 MiB of RGBA).
pub(crate) const MAX_AREA: u64 = 1 << 25;

/// The samples of a multisampled drawing buffer (`min(4, MAX_SAMPLES)`).
pub(crate) const SAMPLES: u32 = 4;

/// The context creation parameters as `getContextAttributes()` gives them:
/// the requested values; `desynchronized`, `failIfMajorPerformanceCaveat`,
/// `powerPreference` and `xrCompatible` are kept and do nothing (as in
/// Chromium, probe case `contexts`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[allow(
    clippy::struct_excessive_bools,
    reason = "the boolean members of WebGLContextAttributes"
)]
pub(crate) struct Attributes {
    pub(crate) alpha: bool,
    pub(crate) depth: bool,
    pub(crate) stencil: bool,
    pub(crate) antialias: bool,
    pub(crate) premultiplied_alpha: bool,
    pub(crate) preserve_drawing_buffer: bool,
    pub(crate) power_preference: WebGLPowerPreference,
    pub(crate) fail_if_major_performance_caveat: bool,
    pub(crate) desynchronized: bool,
    pub(crate) xr_compatible: bool,
}

impl Default for Attributes {
    /// The defaults of `WebGLContextAttributes`.
    fn default() -> Attributes {
        Attributes {
            alpha: true,
            depth: true,
            stencil: false,
            antialias: true,
            premultiplied_alpha: true,
            preserve_drawing_buffer: false,
            power_preference: WebGLPowerPreference::Default,
            fail_if_major_performance_caveat: false,
            desynchronized: false,
            xr_compatible: false,
        }
    }
}

impl Attributes {
    /// What the GPU process needs.
    pub(crate) fn gpu(&self) -> ContextAttributes {
        ContextAttributes {
            alpha: self.alpha,
            depth: self.depth,
            stencil: self.stencil,
            antialias: self.antialias,
            preserve_drawing_buffer: self.preserve_drawing_buffer,
        }
    }

    /// The bytes per pixel of the drawing buffer (ADR 0060 section 4,
    /// "Memory rule"): 4 bytes for each buffer, the color buffer and the
    /// depth or stencil buffer each times the samples, the resolve target
    /// with `antialias`, the present target and the frame image.
    pub(crate) fn bytes_per_pixel(&self) -> u64 {
        let samples = if self.antialias {
            u64::from(SAMPLES)
        } else {
            1
        };
        let mut buffers = samples;
        if self.depth || self.stencil {
            buffers += samples;
        }
        if self.antialias {
            buffers += 1;
        }
        4 * (buffers + 2)
    }
}

/// The size of the drawing buffer of a canvas of `canvas` pixels: 0 as 1,
/// each side at most `max` (`MAX_VIEWPORT_DIMS`), the area at most
/// [`MAX_AREA`], and the cost at most `budget` bytes (each step scales
/// both sides down by the same factor, rounded down). `None` if not even
/// 1 x 1 fits the budget.
pub(crate) fn drawing_buffer_size(
    canvas: (u32, u32),
    max: [u32; 2],
    per_pixel: u64,
    budget: u64,
) -> Option<(u32, u32)> {
    let side = |v: u32, max: u32| u64::from(v.max(1).min(max.max(1)));
    let (w, h) = (side(canvas.0, max[0]), side(canvas.1, max[1]));
    let (w, h) = fit_area(w, h, MAX_AREA);
    if per_pixel == 0 || per_pixel > budget {
        return None;
    }
    let (w, h) = fit_area(w, h, budget / per_pixel);
    Some((
        u32::try_from(w).unwrap_or(u32::MAX),
        u32::try_from(h).unwrap_or(u32::MAX),
    ))
}

/// `w` x `h` scaled down by one factor so that the area is at most `area`
/// (at least 1 x 1).
fn fit_area(w: u64, h: u64, area: u64) -> (u64, u64) {
    if w * h <= area {
        return (w, h);
    }
    #[allow(
        clippy::cast_precision_loss,
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "sides below 2^15 and areas below 2^31: exact in f64; the result is checked below"
    )]
    let (mut w2, mut h2) = {
        let factor = (area as f64 / (w * h) as f64).sqrt();
        (
            ((w as f64 * factor).floor() as u64).clamp(1, w),
            ((h as f64 * factor).floor() as u64).clamp(1, h),
        )
    };
    // Rounding can leave the area a little over: shrink the larger side.
    for _ in 0..2 {
        if w2 * h2 <= area {
            break;
        }
        if w2 >= h2 {
            w2 = (area / h2).max(1);
        } else {
            h2 = (area / w2).max(1);
        }
    }
    (w2, h2)
}

#[cfg(test)]
mod tests {
    use super::*;

    const BIG: u64 = u64::MAX;

    #[test]
    fn zero_is_one_and_sides_are_clamped() {
        let max = [16384, 16384];
        assert_eq!(drawing_buffer_size((0, 0), max, 44, BIG), Some((1, 1)));
        assert_eq!(
            drawing_buffer_size((8193, 100), [8192, 8192], 44, BIG),
            Some((8192, 100))
        );
        assert_eq!(
            drawing_buffer_size((70000, 10), max, 44, BIG),
            Some((16384, 10))
        );
    }

    #[test]
    fn the_area_and_the_budget_scale_both_sides() {
        let (w, h) = drawing_buffer_size((16384, 16384), [16384, 16384], 4, BIG).unwrap();
        assert!(w * h <= 1 << 25 && w == h && w > 5790, "{w} x {h}");
        // 1 GiB at 44 bytes per pixel: about 24.4 million pixels.
        let (w, h) = drawing_buffer_size((5000, 5000), [16384, 16384], 44, 1 << 30).unwrap();
        assert!(u64::from(w) * u64::from(h) * 44 <= 1 << 30, "{w} x {h}");
        assert!(w >= 4900 && w == h, "{w} x {h}");
        assert_eq!(
            drawing_buffer_size((300, 150), [16384, 16384], 44, 43),
            None
        );
        assert_eq!(
            drawing_buffer_size((300, 150), [16384, 16384], 44, 44),
            Some((1, 1))
        );
        assert_eq!(
            drawing_buffer_size((300, 150), [16384, 16384], 44, 44 * 300),
            Some((24, 12))
        );
    }

    #[test]
    fn bytes_per_pixel_follow_the_attributes() {
        assert_eq!(Attributes::default().bytes_per_pixel(), 4 * (4 + 4 + 1 + 2));
        let plain = Attributes {
            antialias: false,
            depth: false,
            ..Attributes::default()
        };
        assert_eq!(plain.bytes_per_pixel(), 4 * 3);
    }
}
