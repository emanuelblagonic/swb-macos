//! The types of the semantic checks and the results that later steps use
//! (GLSL ES 3.00 §4.1;
//! <https://registry.khronos.org/OpenGL/specs/es/3.0/GLSL_ES_Specification_3.00.pdf>).
//!
//! A scalar, a vector and a matrix are one kind of type, [`Base::Num`],
//! with a column and a row count: a scalar has 1 column of 1 row, a vector
//! 1 column of N rows, `matCxR` C columns of R rows. Arrays are
//! one-dimensional (GLSL ES 3.00 §4.1.9).

use std::collections::HashMap;
use std::sync::Arc;

use crate::diag::Location;
use crate::sema::Value;
use crate::tree::{BasicType, Interpolation, Precision, StructId};

/// The scalar kind of a numeric or Boolean type.
#[allow(missing_docs)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Scalar {
    Bool,
    Int,
    Uint,
    Float,
}

impl Scalar {
    /// The keyword of the scalar type.
    pub fn name(self) -> &'static str {
        match self {
            Self::Bool => "bool",
            Self::Int => "int",
            Self::Uint => "uint",
            Self::Float => "float",
        }
    }

    /// `int` or `uint`.
    pub fn is_integer(self) -> bool {
        matches!(self, Self::Int | Self::Uint)
    }
}

/// A type without its array size.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Base {
    /// `void`.
    Void,
    /// A scalar, vector or matrix.
    Num {
        /// The component kind.
        scalar: Scalar,
        /// Columns: 1 for scalars and vectors.
        cols: u8,
        /// Rows: the size of a vector, 1 for scalars.
        rows: u8,
    },
    /// A sampler type (the keyword's type).
    Sampler(BasicType),
    /// A struct of the tree, or [`BUILTIN_DEPTH_RANGE`].
    Struct(StructId),
    /// An instance of a uniform block: an index of [`Info::blocks`]. Only
    /// the variable of an instance name has this type; an expression of it
    /// takes a member (`b.m`), an element (`b[1]`) or `length()`.
    Block(u32),
}

/// The struct id of `gl_DepthRangeParameters` (GLSL ES 3.00 §7.4).
pub const BUILTIN_DEPTH_RANGE: StructId = StructId(u32::MAX);

/// A type: a base and, for arrays, the number of elements.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Type {
    /// The element type.
    pub base: Base,
    /// The array size.
    pub array: Option<u32>,
}

impl Type {
    /// `void`.
    pub const VOID: Self = Self::of(Base::Void);
    /// `bool`.
    pub const BOOL: Self = Self::scalar(Scalar::Bool);
    /// `int`.
    pub const INT: Self = Self::scalar(Scalar::Int);
    /// `uint`.
    pub const UINT: Self = Self::scalar(Scalar::Uint);
    /// `float`.
    pub const FLOAT: Self = Self::scalar(Scalar::Float);

    /// A type that is not an array.
    pub const fn of(base: Base) -> Self {
        Self { base, array: None }
    }

    /// A numeric type.
    pub const fn num(scalar: Scalar, cols: u8, rows: u8) -> Self {
        Self::of(Base::Num { scalar, cols, rows })
    }

    /// A scalar type.
    pub const fn scalar(scalar: Scalar) -> Self {
        Self::num(scalar, 1, 1)
    }

    /// A vector type (a scalar for `n` = 1).
    pub const fn vector(scalar: Scalar, n: u8) -> Self {
        Self::num(scalar, 1, n)
    }

    /// The type of a basic type keyword.
    pub fn basic(t: BasicType) -> Self {
        Self::of(Base::basic(t))
    }

    /// The element type of an array; the type itself otherwise.
    #[must_use]
    pub fn element(self) -> Self {
        Self::of(self.base)
    }

    /// The scalar kind, columns and rows of a numeric type that is not an
    /// array.
    pub fn as_num(self) -> Option<(Scalar, u8, u8)> {
        match (self.base, self.array) {
            (Base::Num { scalar, cols, rows }, None) => Some((scalar, cols, rows)),
            _ => None,
        }
    }

    /// The scalar kind of a scalar type that is not an array.
    pub fn as_scalar(self) -> Option<Scalar> {
        self.as_num()
            .and_then(|(s, c, r)| (c == 1 && r == 1).then_some(s))
    }

    /// A scalar or vector (not an array): its kind and size.
    pub fn as_vector(self) -> Option<(Scalar, u8)> {
        self.as_num()
            .and_then(|(s, c, r)| (c == 1).then_some((s, r)))
    }

    /// A matrix (not an array).
    pub fn is_matrix(self) -> bool {
        self.as_num().is_some_and(|(_, c, _)| c > 1)
    }

    /// `void`.
    pub fn is_void(self) -> bool {
        self.base == Base::Void
    }

    /// The scalar kind of a numeric type or array of one.
    pub fn scalar_kind(self) -> Option<Scalar> {
        match self.base {
            Base::Num { scalar, .. } => Some(scalar),
            _ => None,
        }
    }
}

impl Base {
    /// The base of a basic type keyword.
    pub fn basic(t: BasicType) -> Self {
        use BasicType as T;
        use Scalar::{Bool, Float, Int, Uint};
        let num = |scalar, cols, rows| Self::Num { scalar, cols, rows };
        match t {
            T::Void => Self::Void,
            T::Bool => num(Bool, 1, 1),
            T::Int => num(Int, 1, 1),
            T::Uint => num(Uint, 1, 1),
            T::Float => num(Float, 1, 1),
            T::Vec2 => num(Float, 1, 2),
            T::Vec3 => num(Float, 1, 3),
            T::Vec4 => num(Float, 1, 4),
            T::BVec2 => num(Bool, 1, 2),
            T::BVec3 => num(Bool, 1, 3),
            T::BVec4 => num(Bool, 1, 4),
            T::IVec2 => num(Int, 1, 2),
            T::IVec3 => num(Int, 1, 3),
            T::IVec4 => num(Int, 1, 4),
            T::UVec2 => num(Uint, 1, 2),
            T::UVec3 => num(Uint, 1, 3),
            T::UVec4 => num(Uint, 1, 4),
            T::Mat2 => num(Float, 2, 2),
            T::Mat3 => num(Float, 3, 3),
            T::Mat4 => num(Float, 4, 4),
            T::Mat2x3 => num(Float, 2, 3),
            T::Mat2x4 => num(Float, 2, 4),
            T::Mat3x2 => num(Float, 3, 2),
            T::Mat3x4 => num(Float, 3, 4),
            T::Mat4x2 => num(Float, 4, 2),
            T::Mat4x3 => num(Float, 4, 3),
            sampler => Self::Sampler(sampler),
        }
    }
}

/// The scalar kind of the values that a sampler type returns, and whether
/// it is a shadow sampler.
pub fn sampler_kind(t: BasicType) -> (Scalar, bool) {
    use BasicType as T;
    match t {
        T::Sampler2DShadow | T::SamplerCubeShadow | T::Sampler2DArrayShadow => {
            (Scalar::Float, true)
        }
        T::ISampler2D | T::ISampler3D | T::ISamplerCube | T::ISampler2DArray => {
            (Scalar::Int, false)
        }
        T::USampler2D | T::USampler3D | T::USamplerCube | T::USampler2DArray => {
            (Scalar::Uint, false)
        }
        _ => (Scalar::Float, false),
    }
}

/// How a variable is stored (GLSL ES 3.00 §4.3, §6.1.1).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Storage {
    /// A global or local variable without a storage qualifier.
    Temporary,
    /// `const`.
    Const,
    /// `uniform`.
    Uniform,
    /// `in` or `centroid in` at global scope (and the built-in inputs).
    In,
    /// `out` or `centroid out` at global scope (and the built-in outputs).
    Out,
    /// In a uniform block (GLSL ES 3.00 §4.3.7): a member of a block
    /// without an instance name, or the instance of a block.
    Block,
    /// A function parameter.
    Param {
        /// `const` parameter.
        is_const: bool,
        /// Copied out (`out` or `inout`).
        output: bool,
    },
}

/// A declared variable: user variables, parameters and the built-in
/// variables that the shader uses.
#[derive(Clone, Debug, PartialEq)]
pub struct Variable {
    /// The name.
    pub name: String,
    /// The type.
    pub ty: Type,
    /// The precision; `None` for `bool` and structs.
    pub precision: Option<Precision>,
    /// The storage.
    pub storage: Storage,
    /// Declared at global scope.
    pub global: bool,
    /// A built-in variable (`gl_`).
    pub builtin: bool,
    /// `flat` or `smooth` (inputs and outputs).
    pub interpolation: Option<Interpolation>,
    /// `centroid`.
    pub centroid: bool,
    /// `invariant`, by the qualifier, a redeclaration or the pragma.
    pub invariant: bool,
    /// `layout(location = N)`.
    pub location: Option<u32>,
    /// Statically used: read or written in code reachable from `main`,
    /// without the branches of `if` statements whose condition is a
    /// constant expression that excludes them (ADR 0061 section 4).
    pub used: bool,
    /// Named somewhere in the shader after its declaration, also in code
    /// that `main` does not reach.
    pub referenced: bool,
    /// Where the name is declared.
    pub loc: Location,
}

/// What a name or a call of an expression refers to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Target {
    /// A variable: an index of [`Info::variables`].
    Variable(u32),
    /// A user function: an index of [`Info::functions`].
    Function(u32),
    /// A built-in function.
    Builtin(&'static str),
}

/// The type of an expression.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ExprType {
    /// The type.
    pub ty: Type,
    /// The precision (GLSL ES 3.00 §4.5.2); `None` where no operand has one.
    pub precision: Option<Precision>,
    /// The variable of a name, the function of a call.
    pub target: Option<Target>,
    /// A constant expression (GLSL ES 3.00 §4.3.3).
    pub constant: bool,
}

/// A user function: one signature, with its prototypes and definition.
#[derive(Clone, Debug, PartialEq)]
pub struct FunctionInfo {
    /// The name.
    pub name: String,
    /// The return type.
    pub ret: Type,
    /// The precision of the return type.
    pub ret_precision: Option<Precision>,
    /// The parameter types.
    pub params: Vec<Type>,
    /// The precisions of the parameters.
    pub param_precisions: Vec<Option<Precision>>,
    /// Has a definition.
    pub defined: bool,
    /// Reachable from `main` (ADR 0061 section 4).
    pub used: bool,
}

/// A member of a struct type.
#[derive(Clone, Debug, PartialEq)]
pub struct StructMember {
    /// The name.
    pub name: String,
    /// The type.
    pub ty: Type,
    /// The precision; `None` for `bool`, structs and their arrays.
    pub precision: Option<Precision>,
}

/// A struct type of the tree, with the checked types of its members.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct StructType {
    /// The name; `None` for an anonymous struct.
    pub name: Option<String>,
    /// The members, in order.
    pub members: Vec<StructMember>,
}

/// The results of the semantic checks of a compiled shader.
/// A member of a uniform block (GLSL ES 3.00 §4.3.7).
#[derive(Clone, Debug, PartialEq)]
pub struct BlockMember {
    /// The name.
    pub name: String,
    /// The type.
    pub ty: Type,
    /// The precision.
    pub precision: Option<Precision>,
    /// The matrices of the member are stored by rows (`row_major`, from the
    /// member's layout qualifier, else the block's).
    pub row_major: bool,
    /// The variable of the member ([`Info::variables`]), for a block
    /// without an instance name.
    pub variable: Option<u32>,
}

/// A uniform block (GLSL ES 3.00 §4.3.7). Its layout is std140 (WebGL 2
/// §6.25 has no other).
#[derive(Clone, Debug, PartialEq)]
pub struct BlockType {
    /// The block name.
    pub name: String,
    /// The instance name.
    pub instance: Option<String>,
    /// The size of an array of blocks.
    pub array: Option<u32>,
    /// The matrix packing of the block: its layout qualifier, else the
    /// default of the shader at this place.
    pub row_major: bool,
    /// The members in declaration order.
    pub members: Vec<BlockMember>,
    /// The variable of the instance name ([`Info::variables`]).
    pub variable: Option<u32>,
}

impl BlockType {
    /// Statically used: the instance, or a member of a block without an
    /// instance name.
    pub fn used(&self, info: &Info) -> bool {
        let used = |v: Option<u32>| {
            v.and_then(|v| info.variables.get(v as usize))
                .is_some_and(|v| v.used)
        };
        used(self.variable) || self.members.iter().any(|m| used(m.variable))
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Info {
    /// The version of the language of the shader.
    pub version: crate::Version,
    /// GLSL ES 1.00: the fragment color (`gl_FragColor`, or
    /// `gl_FragData[0]` of a shader that does not enable
    /// `GL_EXT_draw_buffers`) goes to every draw buffer (ADR 0180 section
    /// 5).
    pub broadcast: bool,
    /// GLSL ES 1.00: the number of elements of `gl_FragData`.
    pub frag_data_size: u32,
    /// The type of each expression of the tree, by [`crate::tree::ExprId`].
    pub exprs: Vec<ExprType>,
    /// The variables, in the order of declaration (built-ins when first
    /// used).
    pub variables: Vec<Variable>,
    /// The user functions, in the order of their first declaration.
    pub functions: Vec<FunctionInfo>,
    /// The struct types, by [`crate::tree::StructId`].
    pub structs: Vec<StructType>,
    /// The uniform blocks, in declaration order.
    pub blocks: Vec<BlockType>,
    /// The values of the calls of built-in functions that are constant
    /// expressions, by the index of the call's expression. The checks fill
    /// it only for the dialect that writes those values
    /// ([`crate::Dialect::AppleGl410`], ADR 0179 section 6).
    pub(crate) folded_calls: HashMap<u32, Arc<[Value]>>,
    /// The facts of the struct types that the link and the emitter ask
    /// for at each use of a type (`link/facts.rs`), computed once.
    pub(crate) facts: crate::link::FactsCache,
}

impl Info {
    /// The struct type of an id of the tree; `None` for
    /// [`BUILTIN_DEPTH_RANGE`].
    pub fn struct_type(&self, id: StructId) -> Option<&StructType> {
        self.structs.get(id.index())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shapes() {
        let m = Type::basic(BasicType::Mat2x3);
        assert_eq!(m.as_num(), Some((Scalar::Float, 2, 3)));
        assert!(m.is_matrix());
        assert_eq!(
            Type::basic(BasicType::IVec3).as_vector(),
            Some((Scalar::Int, 3))
        );
        assert_eq!(Type::basic(BasicType::Uint).as_scalar(), Some(Scalar::Uint));
        let arr = Type {
            array: Some(3),
            ..Type::FLOAT
        };
        assert_eq!(arr.as_scalar(), None);
        assert_eq!(arr.element(), Type::FLOAT);
        assert_eq!(sampler_kind(BasicType::USampler3D), (Scalar::Uint, false));
    }
}
