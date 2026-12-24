//! The std140 layout of the members of a uniform block (OpenGL ES 3.0.6
//! §2.12.6.4;
//! <https://registry.khronos.org/OpenGL/specs/es/3.0/es_spec_3.0.pdf>).
//!
//! The rules, by their numbers in the specification:
//!
//! 1. A scalar: 4 bytes, aligned to 4 (`bool` is 4 bytes too).
//! 2. and 3. A vector of 2 components: 8 bytes, aligned to 8; of 3 or 4:
//!    12 or 16 bytes, aligned to 16.
//! 4. An array of scalars or vectors: each element as the rules above,
//!    with the alignment and the stride rounded up to 16.
//! 5. to 8. A matrix: an array of its column vectors, or of its row
//!    vectors when it is `row_major`; an array of matrices: an array of all
//!    those vectors.
//! 9. A struct: its members in order, each at its alignment; the
//!    alignment of the struct is the largest of its members', rounded up to
//!    16, and its size is rounded up to its alignment.
//! 10. An array of structs: each element as rule 9.
//!
//! The data size of a block is the end of its last member: the value that
//! Chromium answers for `UNIFORM_BLOCK_DATA_SIZE` (probe cases
//! `uniform-block-link` and `uniform-block-draws` of
//! `tools/probes/webgl-shaders.json`: `{ vec4; float; vec3 }` is 44, not
//! 48). The sizes are 64-bit and saturate: a block that is too large fails
//! the link (`blocks.rs`).
//!
//! The layout of a struct type comes from the table of the shader
//! (`facts.rs`), which computes each type once with [`of_members`]: a
//! walk over the members at each use of a type grows with the power of
//! the struct nesting.

use super::facts::Facts;
use crate::types::{Base, Type};

/// The alignment of a `vec4`: the unit of rules 4 and 9.
const VEC4: u64 = 16;

/// The alignment and the size of a value in a block.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Layout {
    /// The base alignment.
    pub(crate) align: u64,
    /// The size: of an array, a matrix and a struct with the padding at
    /// its end.
    pub(crate) size: u64,
}

/// The layout of a struct without members.
pub(crate) const EMPTY_STRUCT: Layout = Layout {
    align: VEC4,
    size: 0,
};

/// `value` rounded up to a multiple of `align` (a power of two).
pub(crate) fn round_up(value: u64, align: u64) -> u64 {
    value.saturating_add(align - 1) & !(align - 1)
}

/// The vectors that store a matrix of `cols` columns and `rows` rows.
fn matrix_vectors(cols: u8, rows: u8, row_major: bool) -> u64 {
    u64::from(if row_major { rows } else { cols })
}

/// The layout of a struct whose members have these layouts, in order (rule
/// 9).
pub(crate) fn of_members(members: impl Iterator<Item = Layout>) -> Layout {
    let mut end = 0u64;
    let mut align = VEC4;
    for l in members {
        end = round_up(end, l.align).saturating_add(l.size);
        align = align.max(l.align);
    }
    Layout {
        align,
        size: round_up(end, align),
    }
}

/// The layout of one element of `ty` (rules 1 to 3, 5, 7 and 9).
pub(crate) fn element(facts: &Facts, ty: Type, row_major: bool) -> Layout {
    match ty.base {
        Base::Num { cols: 1, rows, .. } => match rows {
            1 => Layout { align: 4, size: 4 },
            2 => Layout { align: 8, size: 8 },
            3 => Layout {
                align: VEC4,
                size: 12,
            },
            _ => Layout {
                align: VEC4,
                size: 16,
            },
        },
        Base::Num { cols, rows, .. } => Layout {
            align: VEC4,
            size: VEC4 * matrix_vectors(cols, rows, row_major),
        },
        Base::Struct(id) => facts.layout(id, row_major),
        Base::Void | Base::Sampler(_) | Base::Block(_) => Layout { align: 4, size: 0 },
    }
}

/// The stride of the elements of an array of `ty` (rules 4, 6, 8 and 10).
pub(crate) fn array_stride(facts: &Facts, ty: Type, row_major: bool) -> u64 {
    let e = element(facts, ty.element(), row_major);
    round_up(e.size, e.align.max(VEC4))
}

/// The layout of a value of `ty`, an array or not.
pub(crate) fn value(facts: &Facts, ty: Type, row_major: bool) -> Layout {
    match ty.array {
        None => element(facts, ty, row_major),
        Some(n) => Layout {
            align: element(facts, ty.element(), row_major).align.max(VEC4),
            size: array_stride(facts, ty, row_major).saturating_mul(u64::from(n)),
        },
    }
}

/// The stride of the vectors of a matrix, 0 for another type (rule 5).
pub(crate) fn matrix_stride(ty: Type) -> u32 {
    match ty.base {
        Base::Num { cols: 2.., .. } => VEC4 as u32,
        _ => 0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tree::BasicType as T;
    use crate::types::{Info, StructMember, StructType};

    fn basic(t: T) -> Type {
        Type::basic(t)
    }

    fn array(t: T, n: u32) -> Type {
        Type {
            array: Some(n),
            ..Type::basic(t)
        }
    }

    #[test]
    fn scalars_vectors_and_arrays() {
        let info = Info::default();
        let l = |ty| value(info.facts(), ty, false);
        assert_eq!(l(basic(T::Bool)), Layout { align: 4, size: 4 });
        assert_eq!(l(basic(T::IVec2)), Layout { align: 8, size: 8 });
        assert_eq!(
            l(basic(T::Vec3)),
            Layout {
                align: 16,
                size: 12
            }
        );
        assert_eq!(
            l(basic(T::UVec4)),
            Layout {
                align: 16,
                size: 16
            }
        );
        assert_eq!(
            l(array(T::Float, 3)),
            Layout {
                align: 16,
                size: 48
            }
        );
        assert_eq!(
            l(array(T::Vec3, 2)),
            Layout {
                align: 16,
                size: 32
            }
        );
    }

    #[test]
    fn matrices_by_columns_and_by_rows() {
        let info = Info::default();
        let facts = info.facts();
        assert_eq!(value(facts, basic(T::Mat3), false).size, 48);
        assert_eq!(value(facts, basic(T::Mat3x2), false).size, 48);
        // Row-major: 2 rows of 3 components.
        assert_eq!(value(facts, basic(T::Mat3x2), true).size, 32);
        assert_eq!(value(facts, array(T::Mat2, 3), false).size, 96);
        assert_eq!(array_stride(facts, array(T::Mat4x2, 3), true), 32);
        assert_eq!(matrix_stride(basic(T::Mat2)), 16);
        assert_eq!(matrix_stride(basic(T::Vec4)), 0);
    }

    #[test]
    fn structs_are_padded_to_16() {
        let member = |name: &str, ty| StructMember {
            name: name.to_owned(),
            ty,
            precision: None,
        };
        let info = Info {
            structs: vec![StructType {
                name: Some("S".to_owned()),
                members: vec![member("f", basic(T::Float)), member("v", basic(T::Vec2))],
            }],
            ..Info::default()
        };
        let s = Type::of(Base::Struct(crate::tree::StructId(0)));
        // f at 0, v at 8, end 16.
        assert_eq!(
            value(info.facts(), s, false),
            Layout {
                align: 16,
                size: 16
            }
        );
        let two = Type {
            array: Some(2),
            ..s
        };
        assert_eq!(value(info.facts(), two, false).size, 32);
    }

    #[test]
    fn sizes_saturate() {
        assert_eq!(round_up(u64::MAX - 3, 16), !15u64);
        assert_eq!(round_up(17, 16), 32);
        assert_eq!(round_up(0, 16), 0);
    }
}
