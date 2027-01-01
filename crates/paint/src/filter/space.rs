//! The color spaces of the filter primitives: sRGB and linear RGB
//! (<https://drafts.fxtf.org/filter-effects-1/#propdef-color-interpolation-filters>),
//! both with 8 bits per channel, as in Chrome 159.

use std::sync::LazyLock;

use swb_style::FilterColor;

/// The color space of a picture.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Space {
    Srgb,
    Linear,
}

/// A table for the values 0 to 255 of a channel.
struct Table {
    /// The results, 0 to 1.
    fine: [f32; 256],
    /// The same, 0 to 255.
    coarse: [u8; 256],
}

impl Table {
    fn new(f: impl Fn(f32) -> f32) -> Table {
        let mut table = Table {
            fine: [0.0; 256],
            coarse: [0; 256],
        };
        for (i, (fine, coarse)) in table.fine.iter_mut().zip(&mut table.coarse).enumerate() {
            *fine = f(i as f32 / 255.0);
            *coarse = (*fine * 255.0 + 0.5) as u8;
        }
        table
    }
}

static TO_LINEAR: LazyLock<Table> = LazyLock::new(|| {
    Table::new(|v| {
        if v <= 0.04045 {
            v / 12.92
        } else {
            ((v + 0.055) / 1.055).powf(2.4)
        }
    })
});

static TO_SRGB: LazyLock<Table> = LazyLock::new(|| {
    Table::new(|v| {
        if v <= 0.003_130_8 {
            v * 12.92
        } else {
            1.055 * v.powf(1.0 / 2.4) - 0.055
        }
    })
});

impl Space {
    /// The premultiplied pixel of `color`, which is in sRGB.
    pub(super) fn premultiplied(self, color: FilterColor) -> [u8; 4] {
        let alpha = f32::from(color.color.a) / 255.0 * color.opacity;
        let channel = |v: u8| (self.channel(v) * alpha * 255.0 + 0.5) as u8;
        let c = color.color;
        [
            channel(c.r),
            channel(c.g),
            channel(c.b),
            (alpha * 255.0 + 0.5) as u8,
        ]
    }

    /// The sRGB value `v` in this space, 0 to 1.
    pub(super) fn channel(self, v: u8) -> f32 {
        match self {
            Space::Srgb => f32::from(v) / 255.0,
            Space::Linear => TO_LINEAR.fine[usize::from(v)],
        }
    }
}

/// Converts the premultiplied pixels of `data`.
pub(super) fn convert(data: &mut [u8], from: Space, to: Space) {
    let table = match (from, to) {
        (Space::Srgb, Space::Linear) => &*TO_LINEAR,
        (Space::Linear, Space::Srgb) => &*TO_SRGB,
        _ => return,
    };
    let (pixels, _) = data.as_chunks_mut::<4>();
    for px in pixels {
        match px[3] {
            0 => {}
            255 => {
                for v in &mut px[..3] {
                    *v = table.coarse[usize::from(*v)];
                }
            }
            alpha => {
                let (alpha, half) = (u32::from(alpha), u32::from(alpha) / 2);
                for v in &mut px[..3] {
                    let straight = (u32::from(*v) * 255 + half) / alpha;
                    let value = table.fine.get(straight as usize).copied().unwrap_or(1.0);
                    *v = (value * alpha as f32 + 0.5) as u8;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_color_comes_back_from_linear_rgb() {
        let mut data = vec![153, 102, 204, 255, 60, 30, 120, 128, 0, 0, 0, 0];
        convert(&mut data, Space::Srgb, Space::Linear);
        assert_eq!(data[..4], [81, 34, 154, 255]);
        convert(&mut data, Space::Linear, Space::Srgb);
        for (new, old) in data
            .iter()
            .zip([153_u8, 102, 204, 255, 60, 30, 120, 128, 0, 0, 0, 0])
        {
            assert!(new.abs_diff(old) <= 2, "{data:?}");
        }
    }
}
