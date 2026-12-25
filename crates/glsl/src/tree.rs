//! The parse tree of a shader (ADR 0061 section 2, "Parser").
//!
//! All nodes live in vectors of the [`Tree`] and refer to each other by
//! index, so a tree of any depth drops without recursion. Each node keeps
//! its location (for the log) and the byte offset of its first token (for
//! source order). The tree holds what the macro-expanded tokens say (names,
//! literal values, operators), not the page's text, so that the emitter can
//! write the shader again from it.
//!
//! The node kinds follow the grammar of GLSL ES 3.00 §9
//! (<https://registry.khronos.org/OpenGL/specs/es/3.0/GLSL_ES_Specification_3.00.pdf>).

use crate::diag::Location;
use crate::names::{NameId, Names};

macro_rules! id_type {
    ($(#[$doc:meta])* $name:ident) => {
        $(#[$doc])*
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
        pub struct $name(pub(crate) u32);

        impl $name {
            /// The index in its vector of the tree.
            pub fn index(self) -> usize {
                self.0 as usize
            }
        }
    };
}

id_type!(
    /// An expression of [`Tree::exprs`].
    ExprId
);
id_type!(
    /// A statement of [`Tree::stmts`].
    StmtId
);
id_type!(
    /// A declaration of [`Tree::decls`].
    DeclId
);
id_type!(
    /// A function of [`Tree::functions`].
    FunctionId
);
id_type!(
    /// A struct definition of [`Tree::structs`].
    StructId
);

/// A parsed shader.
#[derive(Clone, Debug, Default)]
pub struct Tree {
    /// Identifier and number spellings.
    pub names: Names,
    /// Expressions.
    pub exprs: Vec<Expr>,
    /// Statements.
    pub stmts: Vec<Stmt>,
    /// Declarations.
    pub decls: Vec<Decl>,
    /// Function prototypes and definitions.
    pub functions: Vec<Function>,
    /// Struct definitions.
    pub structs: Vec<StructDef>,
    /// The external declarations, in source order.
    pub external: Vec<External>,
    /// `#pragma STDGL invariant(all)` was given (GLSL ES 3.00 §4.6.1).
    pub invariant_all: bool,
}

impl Tree {
    /// An expression.
    pub fn expr(&self, id: ExprId) -> &Expr {
        &self.exprs[id.index()]
    }

    /// A statement.
    pub fn stmt(&self, id: StmtId) -> &Stmt {
        &self.stmts[id.index()]
    }

    /// A declaration.
    pub fn decl(&self, id: DeclId) -> &Decl {
        &self.decls[id.index()]
    }

    /// A function.
    pub fn function(&self, id: FunctionId) -> &Function {
        &self.functions[id.index()]
    }

    /// A struct definition.
    pub fn struct_def(&self, id: StructId) -> &StructDef {
        &self.structs[id.index()]
    }

    /// The spelling of a name.
    pub fn name(&self, id: NameId) -> &str {
        self.names.text(id)
    }

    pub(crate) fn add_expr(&mut self, kind: ExprKind, loc: Location, offset: usize) -> ExprId {
        self.exprs.push(Expr { kind, loc, offset });
        ExprId(self.exprs.len() as u32 - 1)
    }

    pub(crate) fn add_stmt(&mut self, kind: StmtKind, loc: Location, offset: usize) -> StmtId {
        self.stmts.push(Stmt { kind, loc, offset });
        StmtId(self.stmts.len() as u32 - 1)
    }

    pub(crate) fn add_decl(&mut self, kind: DeclKind, loc: Location, offset: usize) -> DeclId {
        self.decls.push(Decl { kind, loc, offset });
        DeclId(self.decls.len() as u32 - 1)
    }

    pub(crate) fn add_function(&mut self, f: Function) -> FunctionId {
        self.functions.push(f);
        FunctionId(self.functions.len() as u32 - 1)
    }

    pub(crate) fn add_struct(&mut self, s: StructDef) -> StructId {
        self.structs.push(s);
        StructId(self.structs.len() as u32 - 1)
    }
}

/// An external declaration (GLSL ES 3.00 §9 `external_declaration`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum External {
    /// A declaration at global scope.
    Decl(DeclId),
    /// A function definition.
    Function(FunctionId),
}

/// The basic types of GLSL ES 3.00 §4.1 that keywords name. `mat2x2`,
/// `mat3x3` and `mat4x4` are `Mat2`, `Mat3` and `Mat4`.
#[allow(missing_docs)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum BasicType {
    Void,
    Bool,
    Int,
    Uint,
    Float,
    Vec2,
    Vec3,
    Vec4,
    BVec2,
    BVec3,
    BVec4,
    IVec2,
    IVec3,
    IVec4,
    UVec2,
    UVec3,
    UVec4,
    Mat2,
    Mat3,
    Mat4,
    Mat2x3,
    Mat2x4,
    Mat3x2,
    Mat3x4,
    Mat4x2,
    Mat4x3,
    Sampler2D,
    Sampler3D,
    SamplerCube,
    Sampler2DShadow,
    SamplerCubeShadow,
    Sampler2DArray,
    Sampler2DArrayShadow,
    ISampler2D,
    ISampler3D,
    ISamplerCube,
    ISampler2DArray,
    USampler2D,
    USampler3D,
    USamplerCube,
    USampler2DArray,
}

/// A precision qualifier (GLSL ES 3.00 §4.5.3).
#[allow(missing_docs)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Precision {
    Low,
    Medium,
    High,
}

/// The size of an array declarator.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ArraySize {
    /// `[]`: sized by the initializer.
    Unsized,
    /// `[expression]`: a constant expression (the semantic checks fold it).
    Sized(ExprId),
}

/// What a type specifier names.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TypeBase {
    /// A keyword type.
    Basic(BasicType),
    /// A struct defined in this specifier (`struct S { ... }`).
    StructDef(StructId),
    /// A struct named by an earlier definition (`S`).
    StructRef(StructId),
}

/// A type specifier (GLSL ES 3.00 §9 `type_specifier`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TypeSpec {
    /// The precision qualifier, if given.
    pub precision: Option<Precision>,
    /// The type.
    pub base: TypeBase,
    /// `float[3]`: the array part of the specifier.
    pub array: Option<ArraySize>,
    /// Where the specifier starts.
    pub loc: Location,
}

/// A storage qualifier (GLSL ES 3.00 §4.3).
#[allow(missing_docs)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Storage {
    Const,
    In,
    Out,
    CentroidIn,
    CentroidOut,
    Uniform,
    /// GLSL ES 1.00 `attribute`: a vertex input.
    Attribute,
    /// GLSL ES 1.00 `varying`: a vertex output or a fragment input.
    Varying,
}

/// An interpolation qualifier (GLSL ES 3.00 §4.3.9).
#[allow(missing_docs)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Interpolation {
    Smooth,
    Flat,
}

/// One `layout` qualifier id (GLSL ES 3.00 §4.3.8).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LayoutId {
    /// The id, such as `location`.
    pub name: NameId,
    /// The value after `=`: an int literal as `i64` of its bits, a uint
    /// literal as its value.
    pub value: Option<i64>,
    /// Where the id is.
    pub loc: Location,
}

/// The qualifiers of a declaration, in the grammar's order (GLSL ES 3.00
/// §4.7, §9 `type_qualifier`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Qualifiers {
    /// `invariant`.
    pub invariant: bool,
    /// `smooth` or `flat`.
    pub interpolation: Option<Interpolation>,
    /// The storage qualifier.
    pub storage: Option<Storage>,
    /// The ids of `layout(...)`, empty without one.
    pub layout: Vec<LayoutId>,
    /// Where the first qualifier is.
    pub loc: Option<Location>,
}

impl Qualifiers {
    /// No qualifier at all.
    pub fn is_empty(&self) -> bool {
        self.loc.is_none()
    }
}

/// A type with its qualifiers (GLSL ES 3.00 §9 `fully_specified_type`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FullType {
    /// The qualifiers.
    pub qualifiers: Qualifiers,
    /// The type specifier.
    pub spec: TypeSpec,
}

/// A struct definition (GLSL ES 3.00 §4.1.8).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StructDef {
    /// The name; `None` for an anonymous struct (Chromium accepts them,
    /// measured).
    pub name: Option<NameId>,
    /// The members, in order.
    pub members: Vec<Member>,
    /// Where `struct` is.
    pub loc: Location,
}

/// A struct member declarator.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Member {
    /// The qualifiers written before the member's type (the semantic checks reject all
    /// but precision, which is part of `spec`).
    pub qualifiers: Qualifiers,
    /// The type specifier.
    pub spec: TypeSpec,
    /// The member name.
    pub name: NameId,
    /// `name[N]`.
    pub array: Option<ArraySize>,
    /// Where the name is.
    pub loc: Location,
}

/// One declarator of a variable declaration.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VarDecl {
    /// The name.
    pub name: NameId,
    /// `name[N]` or `name[]`.
    pub array: Option<ArraySize>,
    /// The initializer.
    pub init: Option<ExprId>,
    /// Where the name is.
    pub loc: Location,
    /// The byte offset of the name.
    pub offset: usize,
    /// The variable of [`crate::types::Info::variables`] that the checks
    /// made for it.
    pub var: u32,
}

/// A declaration (GLSL ES 3.00 §9 `declaration`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Decl {
    /// What it declares.
    pub kind: DeclKind,
    /// Where it starts.
    pub loc: Location,
    /// The byte offset of its first token.
    pub offset: usize,
}

/// The kinds of declarations.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DeclKind {
    /// `type a, b[2] = ...;`; `vars` is empty for `float;` and for a struct
    /// definition alone.
    Variables {
        /// The qualifiers and the type of all declarators.
        ty: FullType,
        /// The declarators.
        vars: Vec<VarDecl>,
    },
    /// `precision mediump float;`.
    Precision {
        /// The precision.
        precision: Precision,
        /// The type it applies to.
        spec: TypeSpec,
    },
    /// `invariant a, b;`: a redeclaration of outputs (GLSL ES 3.00 §4.6.1).
    Invariant {
        /// The names with their places.
        names: Vec<(NameId, Location)>,
    },
    /// `layout(...) uniform;` and other qualifiers without a type.
    Qualifiers(Qualifiers),
    /// A function prototype.
    Prototype(FunctionId),
    /// A uniform block (GLSL ES 3.00 §4.3.7): an index of
    /// [`crate::types::Info::blocks`], which has its members.
    Block(u32),
}

/// A parameter direction (GLSL ES 3.00 §4.4).
#[allow(missing_docs)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Direction {
    /// No qualifier: the same as `in`.
    Default,
    In,
    Out,
    InOut,
}

/// A function parameter (GLSL ES 3.00 §6.1).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Param {
    /// `const`.
    pub is_const: bool,
    /// `in`, `out`, `inout`.
    pub direction: Direction,
    /// The type specifier (`void` for `f(void)`).
    pub spec: TypeSpec,
    /// The name; a prototype may leave it out.
    pub name: Option<NameId>,
    /// `name[N]`.
    pub array: Option<ArraySize>,
    /// Where the parameter starts.
    pub loc: Location,
    /// The variable of [`crate::types::Info::variables`] of a named
    /// parameter.
    pub var: Option<u32>,
}

/// A function prototype or definition.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Function {
    /// The return type with its qualifiers.
    pub return_type: FullType,
    /// The name.
    pub name: NameId,
    /// The parameters.
    pub params: Vec<Param>,
    /// The body of a definition, a block.
    pub body: Option<StmtId>,
    /// Where the name is.
    pub loc: Location,
    /// The byte offset of the name.
    pub offset: usize,
    /// The signature of [`crate::types::Info::functions`].
    pub info: u32,
}

/// A statement.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Stmt {
    /// What it does.
    pub kind: StmtKind,
    /// Where it starts.
    pub loc: Location,
    /// The byte offset of its first token.
    pub offset: usize,
}

/// The condition of `while` and `for` (GLSL ES 3.00 §9 `condition`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Condition {
    /// An expression.
    Expr(ExprId),
    /// `type name = initializer`: a declaration with one declarator.
    Decl(DeclId),
}

/// The kinds of statements (GLSL ES 3.00 §6).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum StmtKind {
    /// `{ ... }`. `scope` is false where the grammar uses
    /// `compound_statement_no_new_scope` (function bodies, loop bodies,
    /// the branches of `if`, which open their scope themselves).
    Block {
        /// The statements.
        stmts: Vec<StmtId>,
        /// The block opens its own scope.
        scope: bool,
    },
    /// A declaration.
    Decl(DeclId),
    /// `expression;` or the empty statement `;`.
    Expr(Option<ExprId>),
    /// `if (cond) then else otherwise`.
    If {
        /// The condition.
        cond: ExprId,
        /// The statement for true.
        then: StmtId,
        /// The statement for false.
        otherwise: Option<StmtId>,
    },
    /// `switch (selector) { body }`.
    Switch {
        /// The selector.
        selector: ExprId,
        /// The statements of the body, labels included.
        body: Vec<StmtId>,
    },
    /// `case expression:`, or `default:` with `None`.
    Case(Option<ExprId>),
    /// `while (cond) body`.
    While {
        /// The condition.
        cond: Condition,
        /// The body.
        body: StmtId,
    },
    /// `do body while (cond);`.
    DoWhile {
        /// The body.
        body: StmtId,
        /// The condition.
        cond: ExprId,
    },
    /// `for (init cond; step) body`.
    For {
        /// The init statement: an expression statement or a declaration.
        init: StmtId,
        /// The condition.
        cond: Option<Condition>,
        /// The step expression.
        step: Option<ExprId>,
        /// The body.
        body: StmtId,
    },
    /// `continue;`.
    Continue,
    /// `break;`.
    Break,
    /// `return;` or `return value;`.
    Return(Option<ExprId>),
    /// `discard;`.
    Discard,
}

/// An expression.
#[derive(Clone, Debug, PartialEq)]
pub struct Expr {
    /// What it computes.
    pub kind: ExprKind,
    /// Where its operator, or its first token, is.
    pub loc: Location,
    /// The byte offset of that token.
    pub offset: usize,
}

/// Prefix operators.
#[allow(missing_docs)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UnaryOp {
    Plus,
    Minus,
    Not,
    BitNot,
    PreInc,
    PreDec,
}

/// Binary operators, the comma included.
#[allow(missing_docs)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BinaryOp {
    Mul,
    Div,
    Mod,
    Add,
    Sub,
    Shl,
    Shr,
    Lt,
    Gt,
    Le,
    Ge,
    Eq,
    Ne,
    BitAnd,
    BitXor,
    BitOr,
    And,
    Xor,
    Or,
    Comma,
}

/// Assignment operators.
#[allow(missing_docs)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AssignOp {
    Assign,
    Mul,
    Div,
    Mod,
    Add,
    Sub,
    Shl,
    Shr,
    BitAnd,
    BitXor,
    BitOr,
}

/// What a call calls.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Callee {
    /// A function by name (user or built-in).
    Function(NameId),
    /// A constructor (GLSL ES 3.00 §5.4).
    Constructor(TypeSpec),
}

/// The kinds of expressions (GLSL ES 3.00 §5).
#[derive(Clone, Debug, PartialEq)]
pub enum ExprKind {
    /// A variable name.
    Ident(NameId),
    /// An int literal (its 32 bits; `3000000000` is -1294967296).
    Int(i32),
    /// A uint literal.
    Uint(u32),
    /// A float literal.
    Float(f32),
    /// `true` or `false`.
    Bool(bool),
    /// A prefix operator.
    Unary(UnaryOp, ExprId),
    /// `x++`.
    PostInc(ExprId),
    /// `x--`.
    PostDec(ExprId),
    /// A binary operator.
    Binary(BinaryOp, ExprId, ExprId),
    /// An assignment.
    Assign(AssignOp, ExprId, ExprId),
    /// `cond ? a : b`.
    Ternary(ExprId, ExprId, ExprId),
    /// `a[i]`.
    Index(ExprId, ExprId),
    /// `a.name`: a struct field or a swizzle.
    Field(ExprId, NameId),
    /// A function call or a constructor.
    Call {
        /// What is called.
        callee: Callee,
        /// The arguments (`f(void)` has none).
        args: Vec<ExprId>,
    },
    /// `a.name(args)`: in GLSL ES 3.00 only `length()` of arrays.
    Method {
        /// The object.
        object: ExprId,
        /// The method.
        name: NameId,
        /// The arguments.
        args: Vec<ExprId>,
    },
}
