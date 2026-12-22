//! The limits that the GPU process reports in `Ready` (ADR 0060 section
//! 6): the queries of the probe case `limits` of
//! `tools/probes/webgl-design.json` that OpenGL ES answers, and the
//! shader precision formats. The browser takes the smaller of each value
//! and swb's cap.

use crate::enums::ShaderKind;

/// How a limit is queried.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LimitKind {
    /// `glGetInteger64v`.
    Integer,
    /// `glGetFloatv`.
    Float,
}

/// One limit query: the OpenGL ES name, its value, the query and the
/// number of values (1 or 2).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LimitQuery {
    /// The name without `GL_`.
    pub name: &'static str,
    /// The OpenGL ES value of the name.
    pub pname: u32,
    /// The query.
    pub kind: LimitKind,
    /// The number of values.
    pub count: usize,
}

const fn integer(name: &'static str, pname: u32, count: usize) -> LimitQuery {
    LimitQuery {
        name,
        pname,
        kind: LimitKind::Integer,
        count,
    }
}

const fn float(name: &'static str, pname: u32, count: usize) -> LimitQuery {
    LimitQuery {
        name,
        pname,
        kind: LimitKind::Float,
        count,
    }
}

/// The limits of `Ready`.
pub const LIMITS: &[LimitQuery] = &[
    integer("SUBPIXEL_BITS", 0x0D50, 1),
    integer("MAX_TEXTURE_SIZE", 0x0D33, 1),
    integer("MAX_3D_TEXTURE_SIZE", 0x8073, 1),
    integer("MAX_ARRAY_TEXTURE_LAYERS", 0x88FF, 1),
    integer("MAX_CUBE_MAP_TEXTURE_SIZE", 0x851C, 1),
    integer("MAX_RENDERBUFFER_SIZE", 0x84E8, 1),
    integer("MAX_VIEWPORT_DIMS", 0x0D3A, 2),
    integer("MAX_SAMPLES", 0x8D57, 1),
    integer("MAX_ELEMENT_INDEX", 0x8D6B, 1),
    integer("MAX_ELEMENTS_VERTICES", 0x80E8, 1),
    integer("MAX_ELEMENTS_INDICES", 0x80E9, 1),
    integer("MAX_VERTEX_ATTRIBS", 0x8869, 1),
    integer("MAX_VERTEX_UNIFORM_VECTORS", 0x8DFB, 1),
    integer("MAX_FRAGMENT_UNIFORM_VECTORS", 0x8DFD, 1),
    integer("MAX_VARYING_VECTORS", 0x8DFC, 1),
    integer("MAX_VERTEX_UNIFORM_COMPONENTS", 0x8B4A, 1),
    integer("MAX_FRAGMENT_UNIFORM_COMPONENTS", 0x8B49, 1),
    integer("MAX_VERTEX_OUTPUT_COMPONENTS", 0x9122, 1),
    integer("MAX_FRAGMENT_INPUT_COMPONENTS", 0x9125, 1),
    integer("MAX_VARYING_COMPONENTS", 0x8B4B, 1),
    integer("MAX_TEXTURE_IMAGE_UNITS", 0x8872, 1),
    integer("MAX_VERTEX_TEXTURE_IMAGE_UNITS", 0x8B4C, 1),
    integer("MAX_COMBINED_TEXTURE_IMAGE_UNITS", 0x8B4D, 1),
    integer("MAX_DRAW_BUFFERS", 0x8824, 1),
    integer("MAX_COLOR_ATTACHMENTS", 0x8CDF, 1),
    integer("MAX_UNIFORM_BUFFER_BINDINGS", 0x8A2F, 1),
    integer("MAX_UNIFORM_BLOCK_SIZE", 0x8A30, 1),
    integer("MAX_VERTEX_UNIFORM_BLOCKS", 0x8A2B, 1),
    integer("MAX_FRAGMENT_UNIFORM_BLOCKS", 0x8A2D, 1),
    integer("MAX_COMBINED_UNIFORM_BLOCKS", 0x8A2E, 1),
    integer("UNIFORM_BUFFER_OFFSET_ALIGNMENT", 0x8A34, 1),
    integer("MAX_TRANSFORM_FEEDBACK_SEPARATE_ATTRIBS", 0x8C8B, 1),
    integer("MAX_TRANSFORM_FEEDBACK_INTERLEAVED_COMPONENTS", 0x8C8A, 1),
    integer("MAX_TRANSFORM_FEEDBACK_SEPARATE_COMPONENTS", 0x8C80, 1),
    integer("MIN_PROGRAM_TEXEL_OFFSET", 0x8904, 1),
    integer("MAX_PROGRAM_TEXEL_OFFSET", 0x8905, 1),
    integer("MAX_SERVER_WAIT_TIMEOUT", 0x9111, 1),
    float("MAX_TEXTURE_LOD_BIAS", 0x84FD, 1),
    float("ALIASED_LINE_WIDTH_RANGE", 0x846E, 2),
    float("ALIASED_POINT_SIZE_RANGE", 0x846D, 2),
];

/// The query of `pname`, if it is a limit of [`LIMITS`].
pub fn limit_query(pname: u32) -> Option<&'static LimitQuery> {
    LIMITS.iter().find(|query| query.pname == pname)
}

/// The values of one limit (the second is 0 for a limit with one value).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum LimitValues {
    /// Of a [`LimitKind::Integer`] query.
    Integer([i64; 2]),
    /// Of a [`LimitKind::Float`] query.
    Float([f64; 2]),
}

/// One limit of `Ready`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Limit {
    /// The OpenGL ES name of a [`LIMITS`] query.
    pub pname: u32,
    /// The driver's values.
    pub values: LimitValues,
}

/// The precision types of `getShaderPrecisionFormat`.
pub const PRECISION_TYPES: [u32; 6] = [0x8DF0, 0x8DF1, 0x8DF2, 0x8DF3, 0x8DF4, 0x8DF5];

/// One shader precision format of `Ready` (`glGetShaderPrecisionFormat`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Precision {
    /// The shader stage.
    pub shader: ShaderKind,
    /// One of [`PRECISION_TYPES`] (`LOW_FLOAT` to `HIGH_INT`).
    pub precision: u32,
    /// `rangeMin`, `rangeMax`.
    pub range: [i32; 2],
    /// `precision`.
    pub bits: i32,
}

#[cfg(test)]
mod tests {
    use super::{LIMITS, limit_query};

    #[test]
    fn the_table_has_no_duplicates() {
        for (i, a) in LIMITS.iter().enumerate() {
            assert!(
                LIMITS[i + 1..].iter().all(|b| b.pname != a.pname),
                "{}",
                a.name
            );
            assert!((1..=2).contains(&a.count));
        }
        assert_eq!(
            limit_query(0x0D3A).map(|q| q.name),
            Some("MAX_VIEWPORT_DIMS")
        );
        assert!(limit_query(0x86A3).is_none());
    }
}
