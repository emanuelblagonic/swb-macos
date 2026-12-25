//! The emitted shader (ADR 0061 section 5): new GLSL ES 3.00 text from the
//! checked tree, never the page's text. (For the OpenGL of macOS the text
//! is GLSL 4.10: `apple.rs` says what differs.)
//!
//! - **Header:** `#version 300 es`, a default float precision in fragment
//!   shaders (for expressions whose precision nothing gives), the
//!   `invariant` redeclarations of built-in outputs. Then the struct
//!   definitions, all at global scope, and the helper functions; then the
//!   page's declarations and functions in their order. No other
//!   directive; macros are expanded in the tree.
//! - **Precision** on every declaration, from the checks (`types::Info`).
//! - **Names:** uniforms, the members and the instance names of uniform
//!   blocks, vertex outputs, fragment inputs, the structs that their types
//!   use and all struct fields become `_u` + the page's name; the name of
//!   a uniform block becomes `_b` + the page's name
//!   (`_h` + 16 hex digits of the FNV-1a hash for names over 1,000
//!   characters); vertex inputs `_a0`, `_a1`, ... and fragment outputs
//!   `_o0`, ... in declaration order, with `layout(location = N)`; other
//!   variables `_lN` (N: the variable's index in `Info::variables`), user
//!   functions `_fN`, other structs `_tN`. Helpers are `_zN` (zero values)
//!   and `_xN` (texel fetches); their locals start with `_` and one other
//!   letter that no other name uses. The GLSL 4.10 text also has the
//!   temporaries `_wN` of expressions that are written as statements
//!   (`lower.rs`).
//! - **Defensive transforms:** dynamic indices of arrays, vectors and
//!   matrices clamped (`clamp(i, 0, N - 1)`, `min(i, N - 1u)`; the index is
//!   evaluated once); zero for locals and globals without an initializer
//!   and, at the start of `main`, for `gl_Position`, the statically used
//!   outputs and `gl_FragDepth` when the shader names it; a `return` of
//!   zero at the end of every function with a result; `texelFetch` and
//!   `texelFetchOffset` through a helper per sampler type that gives 0
//!   outside the texture (WebGL 2 §6.12); `invariant` on the declaration
//!   (WebGL 1 §4.5, §6.32, §6.39; WebGL 2 §6.4, §6.33).
//!
//! Expressions are written with an explicit stack (`expr.rs`), so a chain
//! of operators of any length needs no recursion; statements recurse at
//! most as deep as the parser's nesting limit. The text is linear in the
//! size of the tree: each node adds a bounded amount, each distinct type a
//! helper of the size of its definition, indentation is capped.

mod apple;
mod blocks;
mod effects;
mod essl1;
mod expr;
mod lower;

pub use apple::Dialect;
pub(crate) use apple::Target;
pub(crate) use blocks::block_name;

use std::collections::HashMap;
use std::fmt::Write as _;

use crate::Stage;
use crate::tree::{
    BasicType, Condition, DeclId, DeclKind, Direction, External, Function, Precision, StmtId,
    StmtKind, StructId, Tree, TypeBase,
};
use crate::types::{BUILTIN_DEPTH_RANGE, Base, Info, Scalar, Storage, Type, Variable};

/// The emitted text of one shader and its interface map.
#[derive(Clone, Debug, PartialEq)]
pub struct Emitted {
    /// The text for the driver: GLSL ES 3.00, or the GLSL of the dialect
    /// ([`Dialect`]).
    pub text: String,
    /// The interface variables (uniforms, inputs, outputs) in declaration
    /// order.
    pub interface: Vec<InterfaceVariable>,
}

/// What an interface variable is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InterfaceKind {
    /// `uniform`.
    Uniform,
    /// `in`.
    Input,
    /// `out`.
    Output,
    /// The name of a uniform block.
    Block,
}

/// One interface variable of a shader (ADR 0061 section 5, "Maps").
#[derive(Clone, Debug, PartialEq)]
pub struct InterfaceVariable {
    /// The page's name.
    pub name: String,
    /// The emitted name.
    pub emitted: String,
    /// Uniform, input or output.
    pub kind: InterfaceKind,
    /// The type (struct ids of this shader's tree).
    pub ty: Type,
    /// The precision.
    pub precision: Option<Precision>,
    /// The array size.
    pub array: Option<u32>,
    /// Statically used.
    pub used: bool,
    /// The location: vertex inputs and fragment outputs.
    pub location: Option<u32>,
}

/// The emitted name of an interface name (ADR 0061 section 5).
pub(crate) fn interface_name(name: &str) -> String {
    if name.len() <= 1000 {
        format!("_u{name}")
    } else {
        format!("_h{:016x}", fnv1a(name))
    }
}

/// The 64-bit FNV-1a hash.
fn fnv1a(text: &str) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in text.bytes() {
        h ^= u64::from(b);
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
    }
    h
}

/// The location of a vertex input that has none: an attribute of a GLSL ES
/// 1.00 shader that is not active. The text has a variable for it, no input.
pub(crate) const NO_LOCATION: u32 = u32::MAX;

/// The deepest indentation, in levels of two spaces: deeper statements
/// keep it, so the text stays linear in the tree.
const MAX_INDENT: usize = 8;

/// Writes the shader. `input_locations` holds the location of each
/// declared vertex input in declaration order (the link decides them).
/// Fails when two page names give one emitted name, and (fail closed)
/// when an index or a texel fetch could not be written with its clamp or
/// helper, which a checked shader never causes.
pub(crate) fn emit(
    tree: &Tree,
    info: &Info,
    stage: Stage,
    input_locations: &[u32],
    target: Target<'_>,
) -> Result<Emitted, EmitError> {
    let mut e = Emitter::new(tree, info, stage, target).ok_or(EmitError::Collision)?;
    let interface = e.interface(input_locations);
    e.externals(input_locations);
    let mut text = String::from(target.dialect.version_line());
    if stage == Stage::Fragment {
        text.push_str("precision mediump float;\n");
    }
    for v in &info.variables {
        let vertex_output = matches!(v.name.as_str(), "gl_Position" | "gl_PointSize");
        if v.builtin && v.invariant && v.storage == Storage::Out && vertex_output {
            let _ = writeln!(text, "invariant {};", v.name);
        }
    }
    text.push_str(&e.dialect_helpers());
    text.push_str(&e.structs());
    text.push_str(&e.essl1_outputs());
    text.push_str(&e.helpers);
    text.push_str(&e.out);
    text.push_str(&e.essl1_main());
    if e.unsafe_access.get() {
        return Err(EmitError::UnsafeAccess);
    }
    if e.essl1.sampler_index.get() {
        return Err(EmitError::SamplerIndex);
    }
    Ok(Emitted { text, interface })
}

/// Why an emission failed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum EmitError {
    /// Two page names give one emitted name.
    Collision,
    /// An index or a texel fetch whose size or type is not known: the
    /// emitter writes none unclamped, and the emission fails.
    UnsafeAccess,
    /// An element of a sampler array at an index that is no constant
    /// expression, in a place where the emitter cannot write it for GLSL
    /// ES 3.00 (`essl1.rs`).
    SamplerIndex,
}

impl EmitError {
    /// The line of a failed link's log.
    pub(crate) fn log_line(self) -> &'static str {
        match self {
            Self::Collision => "swb: name collision",
            Self::UnsafeAccess => "swb: internal error: an index without a known size",
            Self::SamplerIndex => {
                "swb: a sampler array with a variable index is supported only as the sampler of a texture function"
            }
        }
    }
}

/// The state of one emission.
struct Emitter<'a> {
    tree: &'a Tree,
    info: &'a Info,
    stage: Stage,
    /// The emitted name of each variable of `info.variables`.
    var_names: Vec<String>,
    /// The emitted name of each struct of the tree.
    struct_names: Vec<String>,
    /// The emitted name of each user function of `info.functions`.
    fn_names: Vec<String>,
    /// For each variable, its position among the vertex inputs.
    input_slots: Vec<Option<usize>>,
    /// Set when an index or a texel fetch could not be made safe.
    unsafe_access: std::cell::Cell<bool>,
    /// The helper functions, in the order they were made.
    helpers: String,
    /// The zero helper of each array or struct type.
    zero_helpers: HashMap<Type, String>,
    /// The texel fetch helper of each sampler type.
    texel_helpers: HashMap<(BasicType, Option<Precision>), String>,
    /// The page's declarations and functions.
    out: String,
    depth: usize,
    /// The dialect and what it needs.
    target: Target<'a>,
    /// The state of [`Dialect::AppleGl410`].
    apple: apple::State,
    /// The state of a GLSL ES 1.00 shader.
    essl1: essl1::State,
    /// The expressions that are written as statements
    /// ([`Dialect::AppleGl410`], `lower.rs`); `None` when the shader has
    /// none.
    effects: Option<effects::Effects>,
}

impl<'a> Emitter<'a> {
    fn new(tree: &'a Tree, info: &'a Info, stage: Stage, target: Target<'a>) -> Option<Self> {
        let mut seen: HashMap<String, &str> = HashMap::new();
        let mut unique = |emitted: &String, page: &'a str| -> bool {
            if let Some(&p) = seen.get(emitted) {
                return p == page;
            }
            seen.insert(emitted.clone(), page);
            true
        };
        let copied = essl1::copies_color(tree, info, stage, target);
        let (mut inputs, mut outputs) = (0usize, 0usize);
        let mut var_names = Vec::with_capacity(info.variables.len());
        let mut input_slots = Vec::with_capacity(info.variables.len());
        for (i, v) in info.variables.iter().enumerate() {
            let is_input =
                !v.builtin && v.global && v.storage == Storage::In && stage == Stage::Vertex;
            input_slots.push(is_input.then_some(inputs));
            let name = match (v.builtin, v.global, v.storage, stage) {
                (true, ..) => essl1::builtin_name(info, v, target, copied)
                    .or_else(|| target.constant(&v.name))
                    .unwrap_or_else(|| v.name.clone()),
                (false, true, Storage::In, Stage::Vertex) => {
                    inputs += 1;
                    format!("_a{}", inputs - 1)
                }
                (false, true, Storage::Out, Stage::Fragment) => {
                    outputs += 1;
                    format!("_o{}", outputs - 1)
                }
                (
                    false,
                    true,
                    Storage::Uniform | Storage::In | Storage::Out | Storage::Block,
                    _,
                ) => {
                    let n = interface_name(&v.name);
                    if !unique(&n, &v.name) {
                        return None;
                    }
                    n
                }
                _ => format!("_l{i}"),
            };
            var_names.push(name);
        }
        let interface_structs = interface_structs(info);
        let mut struct_names = Vec::with_capacity(info.structs.len());
        for (i, s) in info.structs.iter().enumerate() {
            let name = match &s.name {
                Some(n) if interface_structs.get(i).copied().unwrap_or(false) => {
                    let e = interface_name(n);
                    if !unique(&e, n) {
                        return None;
                    }
                    e
                }
                _ => format!("_t{i}"),
            };
            struct_names.push(name);
            for m in &s.members {
                if !unique(&interface_name(&m.name), &m.name) {
                    return None;
                }
            }
        }
        for b in &info.blocks {
            let members = b.members.iter().map(|m| (interface_name(&m.name), &m.name));
            for (emitted, page) in std::iter::once((block_name(&b.name), &b.name)).chain(members) {
                if !unique(&emitted, page) {
                    return None;
                }
            }
        }
        let fn_names = essl1::function_names(info, stage, copied);
        Some(Self {
            tree,
            info,
            stage,
            var_names,
            input_slots,
            struct_names,
            fn_names,
            unsafe_access: std::cell::Cell::new(false),
            helpers: String::new(),
            zero_helpers: HashMap::new(),
            texel_helpers: HashMap::new(),
            out: String::new(),
            depth: 0,
            target,
            apple: apple::State::default(),
            essl1: essl1::State::new(copied),
            effects: (target.dialect == Dialect::AppleGl410)
                .then(|| effects::Effects::new(tree, info))
                .flatten(),
        })
    }

    /// The interface map.
    fn interface(&self, input_locations: &[u32]) -> Vec<InterfaceVariable> {
        let mut out = Vec::new();
        let mut inputs = 0usize;
        for (i, v) in self.info.variables.iter().enumerate() {
            if v.builtin || !v.global {
                continue;
            }
            let kind = match v.storage {
                Storage::Uniform => InterfaceKind::Uniform,
                Storage::In => InterfaceKind::Input,
                Storage::Out => InterfaceKind::Output,
                _ => continue,
            };
            let location = match (kind, self.stage) {
                (InterfaceKind::Input, Stage::Vertex) => {
                    inputs += 1;
                    let location = input_locations.get(inputs - 1).copied();
                    location.filter(|&l| l != NO_LOCATION)
                }
                (InterfaceKind::Output, Stage::Fragment) => Some(v.location.unwrap_or(0)),
                _ => None,
            };
            out.push(InterfaceVariable {
                name: v.name.clone(),
                emitted: self.var_names[i].clone(),
                kind,
                ty: v.ty,
                precision: v.precision,
                array: v.ty.array,
                used: v.used,
                location,
            });
        }
        out.extend(self.block_interface());
        out
    }

    // ----- Types and values -----

    /// The keyword or struct name of a type without its array size.
    fn type_name(&self, base: Base) -> String {
        match base {
            Base::Void => "void".to_owned(),
            Base::Num { scalar, cols, rows } => num_name(scalar, cols, rows),
            Base::Sampler(s) => crate::token::basic_type_name(s).to_owned(),
            Base::Struct(id) if id == BUILTIN_DEPTH_RANGE => "gl_DepthRangeParameters".to_owned(),
            Base::Struct(id) => self
                .struct_names
                .get(id.index())
                .cloned()
                .unwrap_or_default(),
            // A block is no type of a declaration that the emitter writes.
            Base::Block(_) => String::new(),
        }
    }

    /// `precision type`, the precision explicit where the type has one.
    fn full_type(&self, base: Base, precision: Option<Precision>) -> String {
        format!("{}{}", precision_word(precision), self.type_name(base))
    }

    /// The struct definitions, all at global scope, in the order of the
    /// tree (a member's type is always defined earlier). Array sizes are
    /// the folded values.
    fn structs(&self) -> String {
        let mut out = String::new();
        for (i, s) in self.info.structs.iter().enumerate() {
            let _ = write!(out, "struct {} {{", self.struct_names[i]);
            for m in &s.members {
                let _ = write!(
                    out,
                    " {} {}{};",
                    self.full_type(m.ty.base, m.precision),
                    interface_name(&m.name),
                    array_suffix(m.ty)
                );
            }
            out.push_str(" };\n");
        }
        out
    }

    /// The zero value of a type: a constructor for scalars, vectors and
    /// matrices, else a call of a helper.
    fn zero(&mut self, ty: Type) -> String {
        match (ty.base, ty.array) {
            (Base::Num { scalar, cols, rows }, None) => zero_literal(scalar, cols, rows),
            _ => format!("{}()", self.zero_helper(ty)),
        }
    }

    /// The helper that returns the zero value of an array or struct type
    /// (made once per type; its dependencies first, at most as deep as the
    /// struct nesting).
    fn zero_helper(&mut self, ty: Type) -> String {
        if let Some(name) = self.zero_helpers.get(&ty) {
            return name.clone();
        }
        // The helpers that this one calls come first, so the name is made
        // after them.
        let (ret, body) = if let Some(n) = ty.array {
            let element = ty.element();
            let z = self.zero(element);
            let t = self.full_type(element.base, helper_precision(element.base));
            (
                format!("{t}[{n}]"),
                format!(
                    "{t} _r[{n}]; for (highp int _i = 0; _i < {n}; ++_i) {{ _r[_i] = {z}; }} return _r;"
                ),
            )
        } else {
            let t = self.type_name(ty.base);
            let mut body = format!("{t} _r;");
            if let Base::Struct(id) = ty.base
                && let Some(s) = self.info.struct_type(id)
            {
                for m in &s.members {
                    let z = self.zero(m.ty);
                    let _ = write!(body, " _r.{} = {z};", interface_name(&m.name));
                }
            }
            body.push_str(" return _r;");
            (t, body)
        };
        let name = format!("_z{}", self.zero_helpers.len());
        let _ = writeln!(self.helpers, "{ret} {name}() {{ {body} }}");
        self.zero_helpers.insert(ty, name.clone());
        name
    }

    /// The helper for `texelFetch` on a sampler type: zero for a level or
    /// coordinates outside the texture (WebGL 2 §6.12), else the fetch.
    /// The level count comes from the size of level 0.
    fn texel_helper(&mut self, sampler: BasicType, precision: Option<Precision>) -> String {
        if let Some(name) = self.texel_helpers.get(&(sampler, precision)) {
            return name.clone();
        }
        let name = format!("_x{}", self.texel_helpers.len());
        let (scalar, _) = crate::types::sampler_kind(sampler);
        let (coords, largest) = match sampler {
            BasicType::Sampler3D | BasicType::ISampler3D | BasicType::USampler3D => {
                ("ivec3", "max(max(_y.x, _y.y), _y.z)")
            }
            BasicType::Sampler2DArray | BasicType::ISampler2DArray | BasicType::USampler2DArray => {
                ("ivec3", "max(_y.x, _y.y)")
            }
            _ => ("ivec2", "max(_y.x, _y.y)"),
        };
        let ret = num_name(scalar, 1, 4);
        let zero = zero_literal(scalar, 1, 4);
        let s = crate::token::basic_type_name(sampler);
        let sp = precision_word(precision);
        let _ = writeln!(
            self.helpers,
            "highp {ret} {name}({sp}{s} _s, highp {coords} _p, highp int _q) {{ \
             highp {coords} _y = textureSize(_s, 0); highp int _m = {largest}; highp int _n = 0; \
             for (highp int _k = 1; _k < 32; ++_k) {{ if ((_m >> _k) == 0) {{ break; }} _n = _k; }} \
             if (_q < 0 || _q > _n) {{ return {zero}; }} _y = textureSize(_s, _q); \
             if (any(lessThan(_p, {coords}(0))) || any(greaterThanEqual(_p, _y))) {{ return {zero}; }} \
             return texelFetch(_s, _p, _q); }}"
        );
        self.texel_helpers
            .insert((sampler, precision), name.clone());
        name
    }

    // ----- Declarations -----

    fn line(&mut self, text: &str) {
        for _ in 0..self.depth.min(MAX_INDENT) {
            self.out.push_str("  ");
        }
        self.out.push_str(text);
        self.out.push('\n');
    }

    /// The page's external declarations in order.
    fn externals(&mut self, input_locations: &[u32]) {
        let tree = self.tree;
        let mut initialized = std::collections::HashSet::new();
        for d in &tree.decls {
            if let DeclKind::Variables { vars, .. } = &d.kind {
                let now = |x: &&crate::tree::VarDecl| x.init.is_some() && !self.late_initializer(x);
                initialized.extend(vars.iter().filter(now).map(|x| x.var));
            }
        }
        let mut prologue = Vec::new();
        for (i, v) in self.info.variables.iter().enumerate() {
            if v.builtin || !v.global || v.storage != Storage::Temporary {
                continue;
            }
            if needs_helper_zero(v) && !self.has_sampler(v.ty) && !initialized.contains(&(i as u32))
            {
                prologue.push(i);
            }
        }
        for &ext in &tree.external {
            match ext {
                External::Decl(d) => self.global_decl(d, input_locations),
                External::Function(f) => {
                    self.essl1.function_start = Some(self.out.len());
                    self.function(tree.function(f), &prologue);
                }
            }
        }
    }

    /// Whether a value of the type holds a sampler (the table of the
    /// struct types answers: no walk over the members of the value).
    fn has_sampler(&self, ty: Type) -> bool {
        self.info.facts().samplers(ty) > 0
    }

    /// A declaration at global scope: each declarator on its own.
    fn global_decl(&mut self, d: DeclId, input_locations: &[u32]) {
        let tree = self.tree;
        match &tree.decl(d).kind {
            DeclKind::Variables { vars, .. } => {
                for x in vars {
                    let v = x.var as usize;
                    let Some(var) = self.info.variables.get(v) else {
                        continue;
                    };
                    let qualifiers = self.qualifiers(var, v, input_locations);
                    let mut text = format!(
                        "{qualifiers}{} {}{}",
                        self.full_type(var.ty.base, var.precision),
                        self.var_names[v],
                        array_suffix(var.ty)
                    );
                    if let Some(init) = x.init.filter(|_| !self.late_initializer(x)) {
                        let _ = write!(text, " = {}", self.expr(init, 2));
                    } else if var.storage == Storage::Temporary && !needs_helper_zero(var) {
                        let _ = write!(text, " = {}", self.zero(var.ty));
                    }
                    text.push(';');
                    self.line(&text);
                }
            }
            DeclKind::Precision { precision, spec } => {
                if let TypeBase::Basic(b) = spec.base {
                    let text = format!(
                        "precision {}{};",
                        precision_word(Some(*precision)),
                        crate::token::basic_type_name(b)
                    );
                    self.line(&text);
                }
            }
            DeclKind::Prototype(f) => {
                let text = format!("{};", self.signature(tree.function(*f), false));
                self.line(&text);
            }
            DeclKind::Block(b) => self.block(*b),
            // `invariant` is on the declarations; qualifiers alone give
            // the default matrix packing, which each block member has in
            // the checks' results.
            DeclKind::Invariant { .. } | DeclKind::Qualifiers(_) => {}
        }
    }

    /// The qualifiers of a global variable before its type.
    fn qualifiers(&self, var: &Variable, v: usize, input_locations: &[u32]) -> String {
        let mut q = String::new();
        let interpolation = |q: &mut String| match var.interpolation {
            Some(crate::tree::Interpolation::Flat) => q.push_str("flat "),
            Some(crate::tree::Interpolation::Smooth) => q.push_str("smooth "),
            None => {}
        };
        let centroid = if var.centroid { "centroid " } else { "" };
        match (var.storage, self.stage) {
            (Storage::Const, _) => q.push_str("const "),
            (Storage::Uniform, _) => q.push_str("uniform "),
            (Storage::In, Stage::Vertex) => {
                let slot = self.input_slots.get(v).copied().flatten();
                match slot.and_then(|k| input_locations.get(k)) {
                    // Nothing reads it. As an input it would need a free location
                    // in the driver (Mesa), so it is a variable of the shader.
                    Some(&NO_LOCATION) => {}
                    Some(location) => {
                        let _ = write!(q, "layout(location = {location}) in ");
                    }
                    None => q.push_str("in "),
                }
            }
            (Storage::Out, Stage::Fragment) => {
                // GLSL ES 3.00 has no grammar for `invariant` with
                // `layout`; `invariant` does not concern fragment outputs.
                let _ = write!(q, "layout(location = {}) out ", var.location.unwrap_or(0));
            }
            (Storage::In, Stage::Fragment) => {
                if self.target.invariant_inputs.contains(&var.name.as_str()) {
                    q.push_str("invariant ");
                }
                interpolation(&mut q);
                let _ = write!(q, "{centroid}in ");
            }
            (Storage::Out, Stage::Vertex) => {
                if var.invariant {
                    q.push_str("invariant ");
                }
                interpolation(&mut q);
                let _ = write!(q, "{centroid}out ");
            }
            _ => {}
        }
        q
    }

    /// `precision type name(params)` of a function; `names` writes the
    /// parameter names (definitions).
    fn signature(&self, f: &Function, names: bool) -> String {
        let fi = self.info.functions.get(f.info as usize);
        let name = self
            .fn_names
            .get(f.info as usize)
            .cloned()
            .unwrap_or_default();
        let Some(fi) = fi else {
            return String::new();
        };
        let mut text = format!(
            "{}{} {name}(",
            self.full_type(fi.ret.base, fi.ret_precision),
            array_suffix(fi.ret)
        );
        let params = f.params.iter().filter(|p| {
            !(p.name.is_none()
                && p.array.is_none()
                && matches!(p.spec.base, TypeBase::Basic(BasicType::Void)))
        });
        for (k, p) in params.enumerate() {
            let (Some(&ty), Some(&precision)) = (fi.params.get(k), fi.param_precisions.get(k))
            else {
                continue;
            };
            if k > 0 {
                text.push_str(", ");
            }
            if p.is_const {
                text.push_str("const ");
            }
            text.push_str(match p.direction {
                Direction::Default => "",
                Direction::In => "in ",
                Direction::Out => "out ",
                Direction::InOut => "inout ",
            });
            text.push_str(&self.full_type(ty.base, precision));
            if names && let Some(v) = p.var {
                let _ = write!(text, " {}", self.var_names[v as usize]);
            }
            text.push_str(&array_suffix(ty));
        }
        text.push(')');
        text
    }

    /// A function definition, or a prototype.
    fn function(&mut self, f: &Function, prologue: &[usize]) {
        let Some(body) = f.body else {
            let text = format!("{};", self.signature(f, false));
            self.line(&text);
            return;
        };
        let header = format!("{} {{", self.signature(f, true));
        self.line(&header);
        self.depth += 1;
        let is_main = self
            .info
            .functions
            .get(f.info as usize)
            .is_some_and(|fi| fi.name == "main");
        if is_main {
            self.main_prologue(prologue);
        }
        let tree = self.tree;
        if let StmtKind::Block { stmts, .. } = &tree.stmt(body).kind {
            for &s in stmts {
                self.stmt(s);
            }
        }
        let ret = self.info.functions.get(f.info as usize).map(|fi| fi.ret);
        if let Some(ret) = ret
            && !ret.is_void()
        {
            let text = format!("return {};", self.zero(ret));
            self.line(&text);
        }
        self.depth -= 1;
        self.line("}");
    }

    /// The start of `main`: `gl_Position`, the outputs (all declared ones in the
    /// vertex stage, the statically used ones in the fragment stage) and
    /// `gl_FragDepth` (when the shader names it) at zero, and the globals
    /// whose zero value is not a constant expression.
    fn main_prologue(&mut self, globals: &[usize]) {
        if self.stage == Stage::Vertex {
            self.line("gl_Position = vec4(0.0);");
        }
        let info = self.info;
        for (i, v) in info.variables.iter().enumerate() {
            // Every declared user output of the vertex stage, so that a
            // fragment shader never reads an undefined varying; the
            // fragment stage zeroes the outputs that it uses.
            let wanted = self.stage == Stage::Vertex || v.used;
            if v.global && v.storage == Storage::Out && wanted && !v.builtin {
                let name = self.var_names[i].clone();
                // Fragment output arrays by element (at most
                // MAX_DRAW_BUFFERS).
                if let (Stage::Fragment, Some(n)) = (self.stage, v.ty.array) {
                    for k in 0..n {
                        let z = self.zero(v.ty.element());
                        self.line(&format!("{name}[{k}] = {z};"));
                    }
                } else {
                    let z = self.zero(v.ty);
                    self.line(&format!("{name} = {z};"));
                }
            }
        }
        if self.stage == Stage::Fragment
            && info
                .variables
                .iter()
                .any(|v| v.builtin && v.name == "gl_FragDepth")
        {
            self.line("gl_FragDepth = 0.0;");
        }
        for &i in globals {
            let z = self.zero(info.variables[i].ty);
            let text = format!("{} = {z};", self.var_names[i]);
            self.line(&text);
        }
        self.essl1_prologue();
    }

    // ----- Statements -----

    /// A local declaration without the `;`: all declarators in one
    /// declaration, so that it can be the init of `for` or a condition.
    fn local_decl(&mut self, d: DeclId) -> Option<String> {
        let tree = self.tree;
        match &tree.decl(d).kind {
            DeclKind::Variables { vars, ty } if vars.is_empty() => {
                // `int;` and a struct definition alone: the type alone, so
                // that a `case` keeps its statement (Khronos `switch-case`).
                Some(match ty.spec.base {
                    TypeBase::Basic(b) => crate::token::basic_type_name(b).to_owned(),
                    TypeBase::StructDef(id) | TypeBase::StructRef(id) => {
                        self.type_name(Base::Struct(id))
                    }
                })
            }
            DeclKind::Variables { vars, .. } => {
                let first = vars.first()?;
                let var = self.info.variables.get(first.var as usize)?;
                let mut text = String::new();
                if var.storage == Storage::Const {
                    text.push_str("const ");
                }
                text.push_str(&self.full_type(var.ty.base, var.precision));
                for (k, x) in vars.iter().enumerate() {
                    let v = x.var as usize;
                    let Some(var) = self.info.variables.get(v) else {
                        continue;
                    };
                    let _ = write!(
                        text,
                        "{}{}{}",
                        if k == 0 { " " } else { ", " },
                        self.var_names[v],
                        array_suffix(var.ty)
                    );
                    if let Some(init) = x.init {
                        let _ = write!(text, " = {}", self.expr(init, 2));
                    } else if !self.has_sampler(var.ty) {
                        let _ = write!(text, " = {}", self.zero(var.ty));
                    }
                }
                Some(text)
            }
            DeclKind::Precision { precision, spec } => match spec.base {
                TypeBase::Basic(b) => Some(format!(
                    "precision {}{}",
                    precision_word(Some(*precision)),
                    crate::token::basic_type_name(b)
                )),
                _ => None,
            },
            _ => None,
        }
    }

    /// A statement as the body of `if` or of a loop: always in braces, so
    /// that an `else` stays with its `if`.
    fn body(&mut self, s: StmtId) {
        if matches!(self.tree.stmt(s).kind, StmtKind::Block { .. }) {
            self.stmt(s);
        } else {
            self.line("{");
            self.depth += 1;
            self.stmt(s);
            self.depth -= 1;
            self.line("}");
        }
    }

    /// One statement. Recursion is bounded by the parser's nesting limit.
    fn stmt(&mut self, s: StmtId) {
        let tree = self.tree;
        match &tree.stmt(s).kind {
            StmtKind::Block { stmts, .. } => {
                self.line("{");
                self.depth += 1;
                for &x in stmts {
                    self.stmt(x);
                }
                self.depth -= 1;
                self.line("}");
            }
            StmtKind::Decl(d) => {
                if !self.lowered_decl(*d)
                    && let Some(text) = self.local_decl(*d)
                {
                    self.line(&format!("{text};"));
                }
            }
            StmtKind::Expr(Some(e)) if self.unfolds(*e) => self.lowered_stmt(*e),
            StmtKind::Expr(e) => {
                let text = e.map_or(String::new(), |e| self.expr(e, 1));
                self.line(&format!("{text};"));
            }
            StmtKind::If {
                cond,
                then,
                otherwise,
            } => {
                let c = self.lowered(*cond, 1);
                self.line(&format!("if ({c})"));
                self.body(*then);
                if let Some(o) = otherwise {
                    self.line("else");
                    self.body(*o);
                }
            }
            StmtKind::Switch { selector, body } => {
                let c = self.lowered(*selector, 1);
                if self.target.dialect == Dialect::AppleGl410 {
                    return self.apple_switch(s, &c, body);
                }
                self.line(&format!("switch ({c}) {{"));
                self.depth += 1;
                for &x in body {
                    self.stmt(x);
                }
                self.depth -= 1;
                self.line("}");
            }
            StmtKind::Case(label) => {
                let text = match label {
                    Some(e) => format!("case {}:", self.expr(*e, 1)),
                    None => "default:".to_owned(),
                };
                self.line(&text);
            }
            StmtKind::While { .. } | StmtKind::DoWhile { .. } | StmtKind::For { .. } => {
                self.loop_stmt(s);
            }
            StmtKind::Continue => self.continue_stmt(),
            StmtKind::Break => self.line("break;"),
            StmtKind::Discard => self.line("discard;"),
            StmtKind::Return(e) => {
                let text = match e {
                    Some(e) => format!("return {};", self.lowered(*e, 1)),
                    None => "return;".to_owned(),
                };
                self.line(&text);
            }
        }
    }

    /// A loop. One whose condition or third expression needs statements
    /// is written by `lower.rs`.
    fn loop_stmt(&mut self, s: StmtId) {
        let tree = self.tree;
        match &tree.stmt(s).kind {
            StmtKind::While { cond, body } => {
                if self.lowered_while(*cond, *body) {
                    return;
                }
                let c = self.condition(*cond);
                self.line(&format!("while ({c})"));
                self.loop_body(*body);
            }
            StmtKind::DoWhile { body, cond } => {
                if self.lowered_do(*body, *cond) {
                    return;
                }
                self.line("do");
                self.loop_body(*body);
                let c = self.expr(*cond, 1);
                self.line(&format!("while ({c});"));
            }
            StmtKind::For {
                init,
                cond,
                step,
                body,
            } => {
                if self.lowered_for(*init, *cond, *step, *body) {
                    return;
                }
                let init = match &tree.stmt(*init).kind {
                    StmtKind::Decl(d) => self.local_decl(*d).unwrap_or_default(),
                    StmtKind::Expr(Some(e)) => self.expr(*e, 1),
                    _ => String::new(),
                };
                let c = cond.map_or(String::new(), |c| self.condition(c));
                let st = step.map_or(String::new(), |e| self.expr(e, 1));
                self.line(&format!("for ({init}; {c}; {st})"));
                self.loop_body(*body);
            }
            _ => {}
        }
    }

    fn condition(&mut self, c: Condition) -> String {
        match c {
            Condition::Expr(e) => self.expr(e, 1),
            Condition::Decl(d) => self.local_decl(d).unwrap_or_default(),
        }
    }
}

/// Which structs the interface variables' types use (uniforms, the
/// members of uniform blocks, vertex outputs, fragment inputs): their
/// names must be the same in both stages.
fn interface_structs(info: &Info) -> Vec<bool> {
    let mut marked = vec![false; info.structs.len()];
    let mut stack: Vec<StructId> = info
        .variables
        .iter()
        .filter(|v| v.global && !v.builtin)
        .filter(|v| matches!(v.storage, Storage::Uniform | Storage::In | Storage::Out))
        .map(|v| v.ty.base)
        .chain(
            info.blocks
                .iter()
                .flat_map(|b| b.members.iter().map(|m| m.ty.base)),
        )
        .filter_map(|base| match base {
            Base::Struct(id) => Some(id),
            _ => None,
        })
        .collect();
    while let Some(id) = stack.pop() {
        let Some(m) = marked.get_mut(id.index()) else {
            continue;
        };
        if *m {
            continue;
        }
        *m = true;
        if let Some(s) = info.struct_type(id) {
            stack.extend(s.members.iter().filter_map(|m| match m.ty.base {
                Base::Struct(id) => Some(id),
                _ => None,
            }));
        }
    }
    marked
}

/// A global whose zero value needs a helper call, which is not a constant
/// expression: it gets the value at the start of `main`.
fn needs_helper_zero(v: &Variable) -> bool {
    v.ty.array.is_some() || matches!(v.ty.base, Base::Struct(_))
}

/// The precision of helper declarations: `highp` where the type has one.
fn helper_precision(base: Base) -> Option<Precision> {
    match base {
        Base::Num {
            scalar: Scalar::Bool,
            ..
        }
        | Base::Struct(_)
        | Base::Block(_)
        | Base::Void => None,
        _ => Some(Precision::High),
    }
}

fn precision_word(p: Option<Precision>) -> &'static str {
    match p {
        Some(Precision::Low) => "lowp ",
        Some(Precision::Medium) => "mediump ",
        Some(Precision::High) => "highp ",
        None => "",
    }
}

/// `[N]` after a declarator or the type of an array result.
fn array_suffix(ty: Type) -> String {
    ty.array.map_or(String::new(), |n| format!("[{n}]"))
}

/// The keyword of a scalar, vector or matrix type.
fn num_name(scalar: Scalar, cols: u8, rows: u8) -> String {
    if cols > 1 {
        return if cols == rows {
            format!("mat{cols}")
        } else {
            format!("mat{cols}x{rows}")
        };
    }
    if rows == 1 {
        return scalar.name().to_owned();
    }
    let prefix = match scalar {
        Scalar::Float => "",
        Scalar::Int => "i",
        Scalar::Uint => "u",
        Scalar::Bool => "b",
    };
    format!("{prefix}vec{rows}")
}

/// The zero value of a scalar, vector or matrix type as a constant
/// expression.
fn zero_literal(scalar: Scalar, cols: u8, rows: u8) -> String {
    let s = match scalar {
        Scalar::Float => "0.0",
        Scalar::Int => "0",
        Scalar::Uint => "0u",
        Scalar::Bool => "false",
    };
    if cols == 1 && rows == 1 {
        s.to_owned()
    } else {
        format!("{}({s})", num_name(scalar, cols, rows))
    }
}

#[cfg(test)]
mod tests;
