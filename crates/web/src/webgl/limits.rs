//! The limits that a context reports (ADR 0060 section 6): swb's caps,
//! lowered by the driver's values when the sink gives them (`Ready`). A cap
//! is the lower of Chromium's two values on the software renderers
//! (`SwiftShader`, llvmpipe; probe cases `limits` and `parameters` of
//! `tools/probes/webgl-design.json`), never below the OpenGL ES 3.0 minimum;
//! the texture, renderbuffer and viewport sizes are 16384, Chromium's value
//! on both EGL renderers. So a page never sees more than in Chromium, and
//! every driver gives the same values unless it has less.

use swb_gpu_ipc::{LimitValues, PRECISION_TYPES, Ready, RenderbufferFormat, ShaderKind};

/// How the driver's value lowers a cap.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Rule {
    /// The smaller value (most limits).
    Min,
    /// The larger value: a negative minimum (`MIN_PROGRAM_TEXEL_OFFSET`) or
    /// an alignment, where the larger value allows less.
    Max,
    /// A range `[low, high]`: the larger low and the smaller high.
    Range,
}

/// A value of a limit.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum LimitValue {
    /// One integer (`GLint` or `GLint64`).
    Int(i64),
    /// Two integers (`MAX_VIEWPORT_DIMS`, an `Int32Array`).
    IntPair([i64; 2]),
    /// One float (`MAX_TEXTURE_LOD_BIAS`).
    Float(f64),
    /// Two floats (the `ALIASED_*_RANGE`s, a `Float32Array`).
    FloatPair([f64; 2]),
}

/// One cap: the `getParameter` name, swb's value and the rule.
struct Cap {
    pname: u32,
    value: LimitValue,
    rule: Rule,
}

const fn int(pname: u32, value: i64) -> Cap {
    Cap {
        pname,
        value: LimitValue::Int(value),
        rule: Rule::Min,
    }
}

/// `MAX_VIEWPORT_DIMS`.
pub(crate) const MAX_VIEWPORT_DIMS: u32 = 0x0D3A;
/// `MAX_VERTEX_ATTRIBS`.
pub(crate) const MAX_VERTEX_ATTRIBS: u32 = 0x8869;
/// `MAX_SAMPLES`.
pub(crate) const MAX_SAMPLES: u32 = 0x8D57;
/// `MAX_DRAW_BUFFERS`.
pub(crate) const MAX_DRAW_BUFFERS: u32 = 0x8824;
/// `MAX_COLOR_ATTACHMENTS`.
pub(crate) const MAX_COLOR_ATTACHMENTS: u32 = 0x8CDF;
/// `MAX_COMBINED_TEXTURE_IMAGE_UNITS`.
pub(crate) const MAX_COMBINED_TEXTURE_IMAGE_UNITS: u32 = 0x8B4D;
/// `MAX_TEXTURE_SIZE`.
pub(crate) const MAX_TEXTURE_SIZE: u32 = 0x0D33;
/// `MAX_3D_TEXTURE_SIZE`.
pub(crate) const MAX_3D_TEXTURE_SIZE: u32 = 0x8073;
/// `MAX_ARRAY_TEXTURE_LAYERS`.
pub(crate) const MAX_ARRAY_TEXTURE_LAYERS: u32 = 0x88FF;
/// `MAX_CUBE_MAP_TEXTURE_SIZE`.
pub(crate) const MAX_CUBE_MAP_TEXTURE_SIZE: u32 = 0x851C;
/// `MAX_ELEMENT_INDEX`.
pub(crate) const MAX_ELEMENT_INDEX: u32 = 0x8D6B;
/// `MAX_RENDERBUFFER_SIZE`.
pub(crate) const MAX_RENDERBUFFER_SIZE: u32 = 0x84E8;
const MAX_UNIFORM_BLOCK_SIZE: u32 = 0x8A30;
const MAX_VERTEX_UNIFORM_BLOCKS: u32 = 0x8A2B;
const MAX_FRAGMENT_UNIFORM_BLOCKS: u32 = 0x8A2D;
const MAX_VERTEX_UNIFORM_COMPONENTS: u32 = 0x8B4A;
const MAX_FRAGMENT_UNIFORM_COMPONENTS: u32 = 0x8B49;
/// `MAX_COMBINED_VERTEX_UNIFORM_COMPONENTS` (derived, not in `Ready`).
const MAX_COMBINED_VERTEX_UNIFORM_COMPONENTS: u32 = 0x8A31;
/// `MAX_COMBINED_FRAGMENT_UNIFORM_COMPONENTS` (derived, not in `Ready`).
const MAX_COMBINED_FRAGMENT_UNIFORM_COMPONENTS: u32 = 0x8A33;
/// `MAX_CLIENT_WAIT_TIMEOUT_WEBGL` (WebGL 2 §5.38): 0, as in Chromium.
const MAX_CLIENT_WAIT_TIMEOUT_WEBGL: u32 = 0x9247;

/// swb's caps, by name. The comments give Chromium's values on `SwiftShader`
/// and llvmpipe where the cap is the lower one.
const CAPS: &[Cap] = &[
    int(0x0D50, 4),               // SUBPIXEL_BITS
    int(MAX_TEXTURE_SIZE, 16384), // (8192, 16384)
    int(MAX_3D_TEXTURE_SIZE, 2048),
    int(MAX_ARRAY_TEXTURE_LAYERS, 2048),
    int(MAX_CUBE_MAP_TEXTURE_SIZE, 16384),
    int(0x84E8, 16384), // MAX_RENDERBUFFER_SIZE (8192, 16384)
    Cap {
        pname: MAX_VIEWPORT_DIMS,
        value: LimitValue::IntPair([16384, 16384]),
        rule: Rule::Min,
    },
    int(MAX_SAMPLES, 4),
    int(MAX_ELEMENT_INDEX, (1 << 30) - 1), // (2^30-1, 2^32-1)
    int(0x80E8, 3000),                     // MAX_ELEMENTS_VERTICES (2^31-1, 3000)
    int(0x80E9, 3000),                     // MAX_ELEMENTS_INDICES (2^31-1, 3000)
    int(MAX_VERTEX_ATTRIBS, 16),
    int(0x8DFB, 1024), // MAX_VERTEX_UNIFORM_VECTORS (4096, 1024)
    int(0x8DFD, 1024), // MAX_FRAGMENT_UNIFORM_VECTORS (4096, 1024)
    int(0x8DFC, 31),   // MAX_VARYING_VECTORS (31, 32)
    int(MAX_VERTEX_UNIFORM_COMPONENTS, 4096),
    int(MAX_FRAGMENT_UNIFORM_COMPONENTS, 4096),
    int(0x9122, 128), // MAX_VERTEX_OUTPUT_COMPONENTS
    int(0x9125, 128), // MAX_FRAGMENT_INPUT_COMPONENTS
    int(0x8B4B, 124), // MAX_VARYING_COMPONENTS (124, 128)
    int(0x8872, 32),  // MAX_TEXTURE_IMAGE_UNITS
    int(0x8B4C, 32),  // MAX_VERTEX_TEXTURE_IMAGE_UNITS
    int(MAX_COMBINED_TEXTURE_IMAGE_UNITS, 64),
    int(MAX_DRAW_BUFFERS, 6),      // (6, 8)
    int(MAX_COLOR_ATTACHMENTS, 6), // (6, 8)
    int(0x8A2F, 72),               // MAX_UNIFORM_BUFFER_BINDINGS
    int(MAX_UNIFORM_BLOCK_SIZE, 65536),
    int(MAX_VERTEX_UNIFORM_BLOCKS, 14),   // (14, 15)
    int(MAX_FRAGMENT_UNIFORM_BLOCKS, 14), // (14, 15)
    int(0x8A2E, 45),                      // MAX_COMBINED_UNIFORM_BLOCKS (60, 45)
    Cap {
        pname: 0x8A34, // UNIFORM_BUFFER_OFFSET_ALIGNMENT (256, 16)
        value: LimitValue::Int(256),
        rule: Rule::Max,
    },
    int(0x8C8B, 4),  // MAX_TRANSFORM_FEEDBACK_SEPARATE_ATTRIBS
    int(0x8C8A, 64), // MAX_TRANSFORM_FEEDBACK_INTERLEAVED_COMPONENTS (128, 64)
    int(0x8C80, 4),  // MAX_TRANSFORM_FEEDBACK_SEPARATE_COMPONENTS
    Cap {
        pname: 0x8904, // MIN_PROGRAM_TEXEL_OFFSET (-8, -32)
        value: LimitValue::Int(-8),
        rule: Rule::Max,
    },
    int(0x8905, 7), // MAX_PROGRAM_TEXEL_OFFSET (7, 31)
    int(0x9111, 0), // MAX_SERVER_WAIT_TIMEOUT (0, 2^63)
    Cap {
        pname: 0x84FD, // MAX_TEXTURE_LOD_BIAS (15, 16)
        value: LimitValue::Float(15.0),
        rule: Rule::Min,
    },
    Cap {
        pname: 0x846E, // ALIASED_LINE_WIDTH_RANGE ([1, 1], [1, 255])
        value: LimitValue::FloatPair([1.0, 1.0]),
        rule: Rule::Range,
    },
    Cap {
        pname: 0x846D, // ALIASED_POINT_SIZE_RANGE ([1, 1023], [1, 256])
        value: LimitValue::FloatPair([1.0, 256.0]),
        rule: Rule::Range,
    },
];

/// The limits of a context.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Limits {
    values: Vec<(u32, LimitValue)>,
    /// `getShaderPrecisionFormat` answers: the shader stage, the precision
    /// type, `[rangeMin, rangeMax]` and `precision`.
    precisions: Vec<(ShaderKind, u32, [i32; 2], i32)>,
    /// The driver's sample counts of each renderbuffer format (`Ready`),
    /// largest first; `None` without a driver.
    samples: Option<Vec<(RenderbufferFormat, Vec<u32>)>>,
    /// The extensions that the driver can serve (`Ready`); without a
    /// driver (tests with a recorder) every one that needs a driver.
    pub(crate) extensions: swb_gpu_ipc::ExtensionSet,
    /// `MAX_TEXTURE_MAX_ANISOTROPY_EXT`; 16 without a driver.
    pub(crate) max_anisotropy: f32,
}

/// The precision formats without a driver (tests with a recorder):
/// Chromium's answers on `SwiftShader` (probe case `sampler-calls`), the
/// same for both stages: `LOW_FLOAT`, `MEDIUM_FLOAT`, `HIGH_FLOAT`,
/// `LOW_INT`, `MEDIUM_INT`, `HIGH_INT`.
const DEFAULT_PRECISIONS: [([i32; 2], i32); 6] = [
    ([15, 15], 10),
    ([15, 15], 10),
    ([127, 127], 23),
    ([15, 14], 0),
    ([15, 14], 0),
    ([31, 30], 0),
];

impl Limits {
    /// swb's caps, lowered by the driver's values of `ready`.
    pub(crate) fn new(ready: Option<&Ready>) -> Limits {
        let values: Vec<(u32, LimitValue)> = CAPS
            .iter()
            .map(|cap| {
                let driver = ready.and_then(|r| r.limits.iter().find(|l| l.pname == cap.pname));
                let value = match driver {
                    Some(limit) => lower(cap, limit.values),
                    None => cap.value,
                };
                (cap.pname, value)
            })
            .collect();
        let precisions = match ready.filter(|r| !r.precisions.is_empty()) {
            Some(ready) => ready
                .precisions
                .iter()
                .map(|p| (p.shader, p.precision, p.range, p.bits))
                .collect(),
            None => [ShaderKind::Vertex, ShaderKind::Fragment]
                .iter()
                .flat_map(|&shader| {
                    PRECISION_TYPES
                        .iter()
                        .zip(DEFAULT_PRECISIONS)
                        .map(move |(&kind, (range, bits))| (shader, kind, range, bits))
                })
                .collect(),
        };
        let samples = ready.filter(|r| !r.samples.is_empty()).map(|ready| {
            ready
                .samples
                .iter()
                .map(|s| {
                    let counts = s
                        .counts
                        .iter()
                        .filter_map(|&c| u32::try_from(c).ok())
                        .filter(|&c| c > 0)
                        .collect();
                    (s.format, counts)
                })
                .collect()
        });
        let mut limits = Limits {
            values,
            precisions,
            samples,
            extensions: ready.map_or_else(
                || swb_gpu_ipc::ExtensionSet::from_bits(u64::MAX),
                |r| r.extensions,
            ),
            max_anisotropy: ready.map_or(16.0, |r| r.max_anisotropy),
        };
        // OpenGL ES 3.0.6 Table 6.32: the combined uniform components are
        // the blocks' words plus the default block's components; Chromium
        // reports this sum (SwiftShader: 14 x 65536 / 4 + 16384 = 245760).
        let block_words = limits.int(MAX_UNIFORM_BLOCK_SIZE) / 4;
        for (combined, blocks, own) in [
            (
                MAX_COMBINED_VERTEX_UNIFORM_COMPONENTS,
                MAX_VERTEX_UNIFORM_BLOCKS,
                MAX_VERTEX_UNIFORM_COMPONENTS,
            ),
            (
                MAX_COMBINED_FRAGMENT_UNIFORM_COMPONENTS,
                MAX_FRAGMENT_UNIFORM_BLOCKS,
                MAX_FRAGMENT_UNIFORM_COMPONENTS,
            ),
        ] {
            let value = limits
                .int(blocks)
                .saturating_mul(block_words)
                .saturating_add(limits.int(own));
            limits.values.push((combined, LimitValue::Int(value)));
        }
        limits
            .values
            .push((MAX_CLIENT_WAIT_TIMEOUT_WEBGL, LimitValue::Int(0)));
        limits
    }

    /// The value of `pname`, if it is a limit.
    pub(crate) fn get(&self, pname: u32) -> Option<LimitValue> {
        self.values
            .iter()
            .find(|(p, _)| *p == pname)
            .map(|(_, value)| *value)
    }

    /// An integer limit (the first value of a pair); 0 for another name.
    pub(crate) fn int(&self, pname: u32) -> i64 {
        match self.get(pname) {
            Some(LimitValue::Int(v) | LimitValue::IntPair([v, _])) => v,
            _ => 0,
        }
    }

    /// `MAX_VIEWPORT_DIMS`.
    pub(crate) fn viewport_dims(&self) -> [u32; 2] {
        match self.get(MAX_VIEWPORT_DIMS) {
            Some(LimitValue::IntPair([w, h])) => [clamp_u32(w), clamp_u32(h)],
            _ => [1, 1],
        }
    }

    /// The precision format of `shader` and `precision` (the driver's,
    /// `Ready`; ADR 0060 section 6), if both are valid names.
    pub(crate) fn precision(&self, shader: u32, precision: u32) -> Option<([i32; 2], i32)> {
        let shader = ShaderKind::from_gl(shader)?;
        self.precisions
            .iter()
            .find(|p| p.0 == shader && p.1 == precision)
            .map(|p| (p.2, p.3))
    }

    /// The sample counts of a renderbuffer format (WebGL 2 §5.14.7,
    /// `getInternalformatParameter`): the driver's counts up to
    /// `MAX_SAMPLES`, largest first; none for the integer formats (OpenGL
    /// ES 3.0.6 §4.4.2.2: an OpenGL ES 3.2 driver has some, ES 3.0 none);
    /// without a driver (tests with a recorder) `[MAX_SAMPLES]`, as
    /// Chromium on `SwiftShader` and llvmpipe (probe case
    /// `internalformat-calls`).
    pub(crate) fn sample_counts(&self, format: RenderbufferFormat) -> Vec<u32> {
        if format.integer().is_some() {
            return Vec::new();
        }
        let max = self.count(MAX_SAMPLES);
        match &self.samples {
            Some(all) => all
                .iter()
                .find(|(f, _)| *f == format)
                .map(|(_, counts)| counts.iter().copied().filter(|&c| c <= max).collect())
                .unwrap_or_default(),
            None => vec![max],
        }
    }

    /// An integer limit as a count (0 for a negative value).
    pub(crate) fn count(&self, pname: u32) -> u32 {
        clamp_u32(self.int(pname))
    }
}

fn clamp_u32(v: i64) -> u32 {
    u32::try_from(v.max(0)).unwrap_or(u32::MAX)
}

/// The cap lowered by the driver's values.
fn lower(cap: &Cap, driver: LimitValues) -> LimitValue {
    let pick_int = |a: i64, b: i64| match cap.rule {
        Rule::Max => a.max(b),
        Rule::Min | Rule::Range => a.min(b),
    };
    match (cap.value, driver) {
        (LimitValue::Int(a), LimitValues::Integer([b, _])) => LimitValue::Int(pick_int(a, b)),
        (LimitValue::IntPair([a0, a1]), LimitValues::Integer([b0, b1])) => {
            LimitValue::IntPair([a0.min(b0), a1.min(b1)])
        }
        (LimitValue::Float(a), LimitValues::Float([b, _])) if b.is_finite() => {
            LimitValue::Float(a.min(b))
        }
        (LimitValue::FloatPair([lo, hi]), LimitValues::Float([b0, b1]))
            if b0.is_finite() && b1.is_finite() =>
        {
            let low = lo.max(b0);
            LimitValue::FloatPair([low, hi.min(b1).max(low)])
        }
        // A value of the other kind (a driver that the protocol let
        // through with a strange answer): the cap.
        (value, _) => value,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use swb_gpu_ipc::Limit;

    #[test]
    fn caps_without_a_driver() {
        let limits = Limits::new(None);
        assert_eq!(limits.viewport_dims(), [16384, 16384]);
        assert_eq!(limits.int(MAX_VERTEX_ATTRIBS), 16);
        assert_eq!(limits.int(0x8D6B), 1_073_741_823);
        assert_eq!(
            limits.get(0x846D),
            Some(LimitValue::FloatPair([1.0, 256.0]))
        );
        // 14 x 16384 + 4096.
        assert_eq!(limits.int(MAX_COMBINED_VERTEX_UNIFORM_COMPONENTS), 233_472);
        assert_eq!(limits.int(MAX_CLIENT_WAIT_TIMEOUT_WEBGL), 0);
        assert_eq!(limits.get(0x1234), None);
    }

    #[test]
    fn a_driver_lowers_the_caps_by_their_rules() {
        let limit = |pname, values| Limit { pname, values };
        let ready = Ready {
            limits: vec![
                limit(MAX_VIEWPORT_DIMS, LimitValues::Integer([8192, 32768])),
                limit(MAX_VERTEX_ATTRIBS, LimitValues::Integer([32, 0])),
                limit(0x8904, LimitValues::Integer([-32, 0])),
                limit(0x8A34, LimitValues::Integer([16, 0])),
                limit(0x846E, LimitValues::Float([1.0, 10.0])),
                limit(0x846D, LimitValues::Float([2.0, 64.0])),
                limit(MAX_VERTEX_UNIFORM_BLOCKS, LimitValues::Integer([12, 0])),
            ],
            ..Ready::default()
        };
        let limits = Limits::new(Some(&ready));
        assert_eq!(limits.viewport_dims(), [8192, 16384]);
        assert_eq!(limits.int(MAX_VERTEX_ATTRIBS), 16);
        assert_eq!(limits.int(0x8904), -8);
        assert_eq!(limits.int(0x8A34), 256);
        assert_eq!(limits.get(0x846E), Some(LimitValue::FloatPair([1.0, 1.0])));
        assert_eq!(limits.get(0x846D), Some(LimitValue::FloatPair([2.0, 64.0])));
        assert_eq!(
            limits.int(MAX_COMBINED_VERTEX_UNIFORM_COMPONENTS),
            12 * 16384 + 4096
        );
    }
}
