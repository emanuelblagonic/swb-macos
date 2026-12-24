//! The semantic checks (ADR 0061 section 2, "Semantic rules" and
//! "Counting"; GLSL ES 3.00 chapters 4 to 8, 10 and 11).
//!
//! The parser calls the hooks of [`Sema`] as it completes each expression
//! node, declarator, declaration, statement and function, and when it
//! opens and closes scopes, loops, switches and the branches of `if`, so
//! that the first error in source order stops the compile (ADR 0061
//! section 2, "Order of work"). Each hook checks one unit with the
//! results of the units before it: the type, precision and constant value
//! of each expression are computed when its node is complete, from those
//! of its operands. Nothing here recurses over the tree: the checks that
//! walk a chain of nodes (l-values) use loops, and the call graph is
//! checked with an explicit stack. The checks that need the whole shader
//! (a missing `main`, functions without a definition, recursion through
//! several functions, static use and the counting of GLSL §11) run in
//! [`Sema::finish`].
//!
//! The modules: `expr.rs` (expressions and calls), `decl.rs` (declarations,
//! qualifiers, precision, structs, functions), `stmt.rs` (statements),
//! `count.rs` (the checks at the end and the counting), `builtins.rs` (the
//! built-in functions and variables), `value.rs` (constant folding).
//!
//! <https://registry.khronos.org/OpenGL/specs/es/3.0/GLSL_ES_Specification_3.00.pdf>

mod blocks;
pub(crate) mod builtins;
pub(crate) use builtins::builtin_constant;
mod builtins_essl1;
mod count;
mod decl;
mod essl1;
mod expr;
pub(crate) use essl1::At;
mod stmt;
mod value;

use std::collections::HashMap;
use std::fmt::Write as _;

use crate::diag::{Diagnostic, Location};
use crate::limits::Limits;
use crate::names::{NameId, Names};
use crate::tree::{BasicType, ExprId, Precision, StructId};
use crate::types::{
    BUILTIN_DEPTH_RANGE, Base, ExprType, FunctionInfo, Info, Scalar, Storage, Target, Type,
    Variable,
};
use crate::{Stage, Version};
pub(crate) use blocks::BlockParse;
pub(crate) use decl::DeclType;
use value::Const;
pub(crate) use value::Value;

/// What a name of a scope is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Symbol {
    /// A struct type.
    Type(StructId),
    /// A variable or parameter: an index of `Sema::vars`.
    Variable(u32),
    /// A function (its overloads are in `Sema::fn_names`).
    Function,
    /// The name of a uniform block: it names no value and no type.
    Block,
}

/// A name being declared, with its place.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Declared {
    pub(crate) name: NameId,
    pub(crate) loc: Location,
    pub(crate) offset: usize,
}

/// The kinds of default precision (GLSL §4.5.4): float, int, and each
/// sampler type.
const PRECISION_KINDS: usize = 17;

/// One scope: its names and its default precisions.
struct Scope {
    names: HashMap<NameId, Symbol>,
    precision: [Option<Precision>; PRECISION_KINDS],
}

impl Scope {
    fn new() -> Self {
        Self {
            names: HashMap::new(),
            precision: [None; PRECISION_KINDS],
        }
    }
}

/// A variable with what the checks need beyond [`Variable`].
pub(crate) struct Var {
    public: Variable,
    /// The value of a constant variable.
    value: Option<Const>,
    /// Named anywhere after its declaration (for `invariant`).
    referenced: bool,
    /// The byte offset of the declaration.
    offset: usize,
}

/// A parameter of a function signature.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Param {
    pub(crate) ty: Type,
    pub(crate) precision: Option<Precision>,
    pub(crate) is_const: bool,
    /// `in` (also no qualifier), `out`, `inout`.
    pub(crate) input: bool,
    pub(crate) output: bool,
}

/// A call of a user function, for the call graph.
#[derive(Clone, Copy, Debug)]
struct Call {
    callee: u32,
    /// Not inside a branch that a constant condition excludes.
    live: bool,
}

/// A user function signature.
struct Func {
    public: FunctionInfo,
    params: Vec<Param>,
    ret_precision: Option<Precision>,
    calls: Vec<Call>,
    /// The globals that the body uses outside excluded branches, with the
    /// expression that names them.
    uses: Vec<(u32, ExprId)>,
    /// The place of the definition among the definitions.
    definition: Option<usize>,
}

/// A struct type: its members with their types and precisions.
pub(crate) struct StructInfo {
    pub(crate) name: Option<NameId>,
    pub(crate) members: Vec<(NameId, Type, Option<Precision>)>,
    index: HashMap<NameId, usize>,
    /// Holds an array, at any depth.
    pub(crate) has_array: bool,
    /// Holds a struct member.
    pub(crate) has_struct: bool,
    /// Holds a sampler, at any depth.
    pub(crate) has_sampler: bool,
    /// Holds an integer, at any depth.
    pub(crate) has_integer: bool,
    /// Holds a `bool`, at any depth.
    pub(crate) has_bool: bool,
    /// Holds a matrix, at any depth.
    pub(crate) has_matrix: bool,
    /// Scalar components of one value.
    pub(crate) components: u64,
}

/// What an expression is, as the checks see it.
#[derive(Clone, Debug)]
pub(crate) struct ExprInfo {
    pub(crate) ty: Type,
    pub(crate) precision: Option<Precision>,
    /// The value of a constant expression (GLSL §4.3.3).
    pub(crate) value: Option<Const>,
    pub(crate) target: Option<Target>,
}

impl ExprInfo {
    fn new(ty: Type, precision: Option<Precision>) -> Self {
        Self {
            ty,
            precision,
            value: None,
            target: None,
        }
    }
}

/// A construct that statements nest in.
#[derive(Clone, Debug)]
enum Ctx {
    Loop,
    Switch(SwitchState),
    /// A branch of `if`; `dead` when a constant condition excludes it.
    Branch {
        dead: bool,
    },
}

/// The state of a `switch` whose body is being parsed.
#[derive(Clone, Debug)]
struct SwitchState {
    selector: Type,
    /// The statement depth of the direct statements of the body.
    depth: usize,
    labels: Vec<i64>,
    default: bool,
}

/// The state of the checks while the parser runs.
pub(crate) struct Sema<'a> {
    limits: &'a Limits,
    stage: Stage,
    scopes: Vec<Scope>,
    /// The nesting level of each struct of the tree.
    struct_depth: Vec<usize>,
    structs: Vec<StructInfo>,
    /// The uniform blocks in declaration order.
    blocks: Vec<blocks::BlockInfo>,
    /// The matrix packing of the blocks that follow (`layout(row_major)
    /// uniform;`, GLSL §4.3.8.2).
    default_row_major: bool,
    definitions: usize,
    exprs: Vec<ExprInfo>,
    vars: Vec<Var>,
    builtin_vars: HashMap<&'static str, u32>,
    fns: Vec<Func>,
    /// The names of user functions.
    fn_names: HashMap<NameId, Vec<u32>>,
    /// The user functions by name and parameter types (GLSL §6.1: calls
    /// match exactly).
    fn_sigs: HashMap<(NameId, Vec<Type>), u32>,
    /// The function whose body is being parsed.
    current: Option<u32>,
    /// The parameters of the function being declared.
    pending_params: Vec<Param>,
    ctx: Vec<Ctx>,
    /// Branches excluded by a constant condition, open now.
    dead: usize,
    stmt_depth: usize,
    /// Components processed by constant folding (bounded).
    fold_work: u64,
    private_components: u64,
    /// The fragment outputs declared so far.
    outputs: Vec<u32>,
    /// The names that only `length()` reads: not a static use.
    length_objects: std::collections::HashSet<ExprId>,
    /// The globals that global initializers use.
    global_uses: Vec<(u32, ExprId)>,
    /// Whether the function that is being defined has a `return`
    /// statement.
    returns: bool,
    /// Warnings of the checks (constant folding).
    pub(crate) warnings: Vec<Diagnostic>,
    /// The language version of the source.
    version: Version,
    /// GLSL ES 1.00: what `#extension` said last about each extension.
    pub(crate) behaviors: crate::pp::Behaviors,
    /// GLSL ES 1.00: the state of its own rules (`essl1.rs`).
    essl1: essl1::State,
}

/// The work that constant folding may do in one shader, in components: it
/// bounds a shader that compares or copies large constant arrays again and
/// again.
const FOLD_WORK_LIMIT: u64 = 1 << 24;

/// An error at a place.
pub(crate) fn error(
    loc: Location,
    offset: usize,
    token: impl Into<String>,
    message: impl Into<String>,
) -> Diagnostic {
    Diagnostic::error(loc, offset, token, message)
}

impl<'a> Sema<'a> {
    pub(crate) fn new(limits: &'a Limits, stage: Stage) -> Self {
        let mut global = Scope::new();
        // The predeclared defaults of GLSL §4.5.4.
        if stage == Stage::Vertex {
            global.precision[0] = Some(Precision::High);
            global.precision[1] = Some(Precision::High);
        } else {
            global.precision[1] = Some(Precision::Medium);
        }
        for t in [BasicType::Sampler2D, BasicType::SamplerCube] {
            if let Some(k) = precision_kind(Base::Sampler(t)) {
                global.precision[k] = Some(Precision::Low);
            }
        }
        Self {
            limits,
            stage,
            scopes: vec![global],
            struct_depth: Vec::new(),
            structs: Vec::new(),
            blocks: Vec::new(),
            default_row_major: false,
            definitions: 0,
            exprs: Vec::new(),
            vars: Vec::new(),
            builtin_vars: HashMap::new(),
            fns: Vec::new(),
            fn_names: HashMap::new(),
            fn_sigs: HashMap::new(),
            current: None,
            pending_params: Vec::new(),
            ctx: Vec::new(),
            dead: 0,
            stmt_depth: 0,
            fold_work: 0,
            private_components: 0,
            outputs: Vec::new(),
            length_objects: std::collections::HashSet::new(),
            global_uses: Vec::new(),
            returns: false,
            warnings: Vec::new(),
            version: Version::Es300,
            behaviors: crate::pp::Behaviors::default(),
            essl1: essl1::State::default(),
        }
    }

    /// Sets the language version, before the first declaration.
    pub(crate) fn set_version(&mut self, version: Version) {
        self.version = version;
    }

    /// The source is GLSL ES 1.00.
    pub(crate) fn essl1(&self) -> bool {
        self.version == Version::Es100
    }

    // ----- Scopes and names -----

    pub(crate) fn push_scope(&mut self) {
        self.scopes.push(Scope::new());
    }

    pub(crate) fn pop_scope(&mut self) {
        if self.scopes.len() > 1 {
            self.scopes.pop();
        }
    }

    /// At global scope.
    fn global(&self) -> bool {
        self.scopes.len() == 1
    }

    /// The innermost declaration of a name.
    fn lookup(&self, name: NameId) -> Option<Symbol> {
        self.scopes
            .iter()
            .rev()
            .find_map(|s| s.names.get(&name).copied())
    }

    /// The struct that `name` names here, if it names a type: the innermost
    /// declaration of the name decides (a variable hides a type).
    pub(crate) fn type_name(&self, name: NameId) -> Option<StructId> {
        match self.lookup(name) {
            Some(Symbol::Type(id)) => Some(id),
            _ => None,
        }
    }

    /// Records a name in the current scope (functions: in the global one).
    pub(crate) fn declare(&mut self, name: NameId, symbol: Symbol) {
        let scope = if symbol == Symbol::Function {
            self.scopes.first_mut()
        } else {
            self.scopes.last_mut()
        };
        if let Some(scope) = scope {
            scope.names.insert(name, symbol);
        }
    }

    /// A name that the current scope already has (GLSL §4.2.3: one name
    /// space per scope) is an error.
    fn check_redefinition(&self, names: &Names, d: Declared) -> Result<(), Diagnostic> {
        let in_scope = self
            .scopes
            .last()
            .and_then(|s| s.names.get(&d.name))
            .is_some();
        if in_scope {
            return Err(error(d.loc, d.offset, names.text(d.name), "redefinition"));
        }
        Ok(())
    }

    /// The names that a shader may not declare: `gl_` (GLSL ES 3.00 §3.9),
    /// `webgl_` and `_webgl_` (WebGL 2 §5.3), and any name with `__`
    /// (Chromium, measured). Chromium's messages; the token is the prefix.
    pub(crate) fn check_declared_name(
        names: &Names,
        d: Declared,
        essl1: bool,
    ) -> Result<(), Diagnostic> {
        let text = names.text(d.name);
        let fail = |token: &str, message: &str| error(d.loc, d.offset, token, message);
        for prefix in ["gl_", "webgl_", "_webgl_"] {
            if text.starts_with(prefix) {
                // Chrome 159 names the whole identifier (measured for GLSL
                // ES 1.00); the token of GLSL ES 3.00 is that of Chromium
                // 148 (ADR 0061 section 6).
                let token = if essl1 { text } else { prefix };
                return Err(fail(token, "reserved built-in name"));
            }
        }
        if text.contains("__") {
            return Err(fail(
                text,
                "identifiers containing two consecutive underscores (__) are reserved as possible future keywords",
            ));
        }
        Ok(())
    }

    // ----- Structs -----

    /// The nesting level of a struct.
    pub(crate) fn struct_depth(&self, id: StructId) -> usize {
        self.struct_depth.get(id.index()).copied().unwrap_or(1)
    }

    /// The check of a struct member of struct type (WebGL 1 §6.22;
    /// Chromium's message, measured): the member makes its struct one level
    /// deeper than the member's type.
    pub(crate) fn check_member_nesting(
        &self,
        names: &Names,
        member: Declared,
        member_type: StructId,
        type_name: Option<NameId>,
    ) -> Result<usize, Diagnostic> {
        let depth = self.struct_depth(member_type) + 1;
        if depth > self.limits.struct_nesting {
            let type_name = type_name.map_or("", |n| names.text(n));
            let message = format!(
                "Reference of struct type {type_name} exceeds maximum allowed nesting level of {}",
                self.limits.struct_nesting
            );
            return Err(error(
                member.loc,
                member.offset,
                names.text(member.name),
                message,
            ));
        }
        Ok(depth)
    }

    /// The struct info of a struct type.
    pub(crate) fn struct_info(&self, id: StructId) -> Option<&StructInfo> {
        self.structs.get(id.index())
    }

    // ----- Types -----

    /// Scalar components of a type (arrays included), saturating.
    pub(crate) fn components(&self, t: Type) -> u64 {
        let one = match t.base {
            Base::Num { cols, rows, .. } => u64::from(cols) * u64::from(rows),
            Base::Struct(id) if id == BUILTIN_DEPTH_RANGE => 3,
            Base::Struct(id) => self.struct_info(id).map_or(0, |s| s.components),
            Base::Void | Base::Sampler(_) | Base::Block(_) => 1,
        };
        one.saturating_mul(u64::from(t.array.unwrap_or(1)))
    }

    /// Whether a type is or holds a sampler.
    pub(crate) fn has_sampler(&self, t: Type) -> bool {
        match t.base {
            Base::Sampler(_) => true,
            Base::Struct(id) => self.struct_info(id).is_some_and(|s| s.has_sampler),
            _ => false,
        }
    }

    /// Whether a type is an array or a struct that holds one.
    pub(crate) fn has_array(&self, t: Type) -> bool {
        t.array.is_some()
            || matches!(t.base, Base::Struct(id) if self.struct_info(id).is_some_and(|s| s.has_array))
    }

    /// The type as the log shows it (Chromium's form, measured):
    /// `[qualifier ][precision ]type`, such as `uniform mediump 2-component
    /// vector of float` or `const int`.
    pub(crate) fn describe(
        &self,
        names: &Names,
        qualifier: &str,
        t: Type,
        precision: Option<Precision>,
    ) -> String {
        let mut out = String::new();
        if !qualifier.is_empty() {
            out.push_str(qualifier);
            out.push(' ');
        }
        if let Some(p) = precision {
            out.push_str(precision_name(p));
            out.push(' ');
        }
        match t.base {
            Base::Void => out.push_str("void"),
            Base::Num {
                scalar,
                cols: 1,
                rows: 1,
            } => out.push_str(scalar.name()),
            Base::Num {
                scalar,
                cols: 1,
                rows,
            } => {
                let _ = write!(out, "{rows}-component vector of {}", scalar.name());
            }
            Base::Num { scalar, cols, rows } => {
                let _ = write!(out, "{cols}X{rows} matrix of {}", scalar.name());
            }
            Base::Sampler(s) => out.push_str(crate::token::basic_type_name(s)),
            Base::Struct(id) if id == BUILTIN_DEPTH_RANGE => {
                out.push_str("structure 'gl_DepthRangeParameters'");
            }
            Base::Struct(id) => {
                let name = self
                    .struct_info(id)
                    .and_then(|s| s.name)
                    .map_or("", |n| names.text(n));
                let _ = write!(out, "structure '{name}'");
            }
            Base::Block(_) => out.push_str("interface block"),
        }
        if let Some(n) = t.array {
            let _ = write!(out, "[{n}]");
        }
        out
    }

    /// The qualifier word of an expression for messages: the storage of a
    /// variable that it names, else `const` for a constant.
    fn qualifier_word(&self, info: &ExprInfo) -> &'static str {
        if let Some(Target::Variable(v)) = info.target
            && let Some(var) = self.vars.get(v as usize)
        {
            return match var.public.storage {
                Storage::Const | Storage::Param { is_const: true, .. } => "const",
                Storage::Uniform | Storage::Block => "uniform",
                Storage::In => "in",
                Storage::Out => "out",
                Storage::Param { .. } | Storage::Temporary => "",
            };
        }
        if info.value.is_some() { "const" } else { "" }
    }

    /// An expression's type as the log shows it.
    fn describe_expr(&self, names: &Names, info: &ExprInfo) -> String {
        self.describe(names, self.qualifier_word(info), info.ty, info.precision)
    }

    /// The default precision of a type here (GLSL §4.5.4), for the types
    /// that have one.
    fn default_precision(&self, base: Base) -> Option<Precision> {
        let k = precision_kind(base)?;
        self.scopes.iter().rev().find_map(|s| s.precision[k])
    }

    /// Counts folding work; an error past the limit.
    fn fold_budget(
        &mut self,
        components: u64,
        loc: Location,
        offset: usize,
    ) -> Result<(), Diagnostic> {
        self.fold_work = self.fold_work.saturating_add(components);
        if self.fold_work > FOLD_WORK_LIMIT {
            return Err(error(
                loc,
                offset,
                "",
                format!(
                    "the constant expressions of the shader need more than {FOLD_WORK_LIMIT} steps to fold"
                ),
            ));
        }
        Ok(())
    }

    // ----- Results -----

    /// The values of the constant calls of built-in functions, for the
    /// dialect that writes them in place of the calls (`emit/apple.rs`);
    /// nothing for the other dialect.
    fn folded_calls(&self) -> HashMap<u32, Const> {
        if self.limits.dialect != crate::Dialect::AppleGl410 {
            return HashMap::new();
        }
        let call = |e: &ExprInfo| matches!(e.target, Some(Target::Builtin(_)));
        (0u32..)
            .zip(&self.exprs)
            .filter(|(_, e)| call(e))
            .filter_map(|(i, e)| Some((i, e.value.clone()?)))
            .collect()
    }

    /// The results for the caller.
    pub(crate) fn into_info(self, names: &Names) -> Info {
        Info {
            version: self.version,
            broadcast: self.essl1() && self.essl1_broadcast(),
            frag_data_size: self.frag_data_size(),
            folded_calls: self.folded_calls(),
            facts: crate::link::FactsCache::default(),
            exprs: self
                .exprs
                .into_iter()
                .map(|e| ExprType {
                    ty: e.ty,
                    precision: e.precision,
                    target: e.target,
                    constant: e.value.is_some(),
                })
                .collect(),
            variables: self
                .vars
                .into_iter()
                .map(|v| Variable {
                    referenced: v.referenced,
                    ..v.public
                })
                .collect(),
            functions: self.fns.into_iter().map(|f| f.public).collect(),
            structs: self
                .structs
                .iter()
                .map(|s| crate::types::StructType {
                    name: s.name.map(|n| names.text(n).to_owned()),
                    members: s
                        .members
                        .iter()
                        .map(|&(n, ty, precision)| crate::types::StructMember {
                            name: names.text(n).to_owned(),
                            ty,
                            precision,
                        })
                        .collect(),
                })
                .collect(),
            blocks: self.blocks.iter().map(|b| b.public(names)).collect(),
        }
    }
}

/// The keyword of a precision.
pub(crate) fn precision_name(p: Precision) -> &'static str {
    match p {
        Precision::Low => "lowp",
        Precision::Medium => "mediump",
        Precision::High => "highp",
    }
}

/// The default precision slot of a type: float types, integer types, and
/// each sampler type (GLSL §4.5.4); `None` for types without precision.
fn precision_kind(base: Base) -> Option<usize> {
    use BasicType as T;
    match base {
        Base::Num {
            scalar: Scalar::Float,
            ..
        } => Some(0),
        Base::Num {
            scalar: Scalar::Int | Scalar::Uint,
            ..
        } => Some(1),
        Base::Sampler(s) => Some(
            2 + match s {
                T::Sampler2D => 0,
                T::Sampler3D => 1,
                T::SamplerCube => 2,
                T::Sampler2DShadow => 3,
                T::SamplerCubeShadow => 4,
                T::Sampler2DArray => 5,
                T::Sampler2DArrayShadow => 6,
                T::ISampler2D => 7,
                T::ISampler3D => 8,
                T::ISamplerCube => 9,
                T::ISampler2DArray => 10,
                T::USampler2D => 11,
                T::USampler3D => 12,
                T::USamplerCube => 13,
                _ => 14,
            },
        ),
        _ => None,
    }
}

/// The higher of two precisions (GLSL §4.5.2).
fn max_precision(a: Option<Precision>, b: Option<Precision>) -> Option<Precision> {
    let rank = |p: Option<Precision>| match p {
        None => 0,
        Some(Precision::Low) => 1,
        Some(Precision::Medium) => 2,
        Some(Precision::High) => 3,
    };
    if rank(b) > rank(a) { b } else { a }
}

#[cfg(test)]
mod tests;
