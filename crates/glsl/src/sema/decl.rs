//! Declarations (GLSL ES 3.00 §4.1 to §4.7, §6.1; WebGL 2 §5.3;
//! <https://registry.khronos.org/OpenGL/specs/es/3.0/GLSL_ES_Specification_3.00.pdf>).
//!
//! A variable declaration is checked in two parts, so that its errors come
//! in source order: [`Sema::begin_variables`] checks the qualifiers and
//! the type when the parser has read them, [`Sema::declare_variable`] each
//! declarator after its initializer. Struct definitions, parameters,
//! function signatures, `precision` and `invariant` statements have their
//! own hooks.

use super::builtins;
use super::{Declared, Func, Param, Sema, StructInfo, Symbol, Var, error, precision_kind};
use crate::Stage;
use crate::diag::{Diagnostic, Location};
use crate::names::Names;
use crate::tree::{
    ArraySize, BasicType, Decl, DeclId, DeclKind, Direction, FullType, Interpolation, Qualifiers,
    StructId, Tree, TypeBase, TypeSpec, VarDecl,
};
use crate::types::{Base, FunctionInfo, Scalar, Storage, Type, Variable};
use std::collections::HashMap;

/// The checked qualifiers and type of a variable declaration, for its
/// declarators.
#[derive(Clone, Copy, Debug)]
pub(crate) struct DeclType {
    /// The type, with the array size of the type specifier.
    ty: Type,
    /// Where the type specifier is.
    spec_loc: Location,
    /// `float[] a = ...`: the specifier's array is sized by the initializer.
    open_size: bool,
    precision: Option<crate::tree::Precision>,
    storage: Storage,
    interpolation: Option<Interpolation>,
    centroid: bool,
    invariant: bool,
    location: Option<u32>,
    /// Where `location` is written.
    location_loc: Option<Location>,
    /// GLSL ES 1.00: the storage qualifier as the source has it
    /// (`attribute`, `varying`, ...), for messages; "" in GLSL ES 3.00.
    pub(super) word: &'static str,
}

impl Sema<'_> {
    /// The type of a specifier without its array part.
    pub(crate) fn spec_base(spec: &TypeSpec) -> Base {
        match spec.base {
            TypeBase::Basic(b) => Base::basic(b),
            TypeBase::StructDef(id) | TypeBase::StructRef(id) => Base::Struct(id),
        }
    }

    /// The array size of a declarator or specifier; `Ok(None)` for `[]`.
    fn declared_size(&self, tree: &Tree, a: ArraySize) -> Result<Option<u32>, Diagnostic> {
        match a {
            ArraySize::Unsized => Ok(None),
            ArraySize::Sized(e) => self.array_size(tree, e).map(Some),
        }
    }

    /// The precision of a declaration of type `t` with the explicit
    /// precision `explicit` (GLSL §4.5.3, §4.5.4): an error for a type that
    /// takes none, and for a type without a default here.
    pub(super) fn declared_precision(
        &self,
        names: &Names,
        t: Type,
        explicit: Option<crate::tree::Precision>,
        loc: Location,
        offset: usize,
    ) -> Result<Option<crate::tree::Precision>, Diagnostic> {
        let kind = precision_kind(t.base);
        if explicit.is_some() {
            if kind.is_none() {
                // Chromium's message (probe `semantics`).
                let token = match t.base {
                    Base::Num { scalar, .. } => scalar.name().to_owned(),
                    Base::Struct(_) if self.essl1() => "structure".to_owned(),
                    other => type_token(names, self, other),
                };
                return Err(error(
                    loc,
                    offset,
                    token,
                    "illegal type for precision qualifier",
                ));
            }
            return Ok(explicit);
        }
        if kind.is_none() {
            return Ok(None);
        }
        match self.default_precision(t.base) {
            Some(p) => Ok(Some(p)),
            // Chromium's messages (probe `no-precision`, Khronos
            // `sampler-no-precision`).
            None => Err(match t.base {
                Base::Sampler(s) => error(
                    loc,
                    offset,
                    crate::token::basic_type_name(s),
                    "No precision specified",
                ),
                Base::Num { scalar, .. } => error(
                    loc,
                    offset,
                    "",
                    format!("No precision specified for ({})", scalar.name()),
                ),
                _ => error(loc, offset, "", "No precision specified"),
            }),
        }
    }

    // ----- Variables -----

    /// The qualifiers and type of a variable declaration (GLSL §4.3, §4.5,
    /// §4.6, §4.7), before its declarators.
    pub(crate) fn begin_variables(
        &mut self,
        tree: &Tree,
        names: &Names,
        full: &FullType,
        loc: Location,
        offset: usize,
    ) -> Result<DeclType, Diagnostic> {
        let q = &full.qualifiers;
        let qloc = q.loc.unwrap_or(loc);
        let fail = |token: &str, message: &str| Err(error(qloc, offset, token, message));
        if self.essl1() {
            let (storage, word) = self.essl1_storage(full, loc, offset)?;
            return self.variables_type(tree, names, full, (storage, word), (loc, offset));
        }
        let (storage, centroid) = match q.storage {
            None => (Storage::Temporary, false),
            Some(crate::tree::Storage::Const) => (Storage::Const, false),
            Some(crate::tree::Storage::Uniform) => (Storage::Uniform, false),
            Some(crate::tree::Storage::In | crate::tree::Storage::Attribute) => {
                (Storage::In, false)
            }
            Some(crate::tree::Storage::Out | crate::tree::Storage::Varying) => {
                (Storage::Out, false)
            }
            Some(crate::tree::Storage::CentroidIn) => (Storage::In, true),
            Some(crate::tree::Storage::CentroidOut) => (Storage::Out, true),
        };
        let vertex = self.stage == Stage::Vertex;
        if !self.global() && matches!(storage, Storage::In | Storage::Out | Storage::Uniform) {
            // Chromium's message (probe `semantics`).
            return fail(
                storage_word(storage),
                "Local variables can only use the const storage qualifier.",
            );
        }
        if q.interpolation.is_some() || centroid {
            let word = match q.interpolation {
                Some(Interpolation::Flat) => "flat",
                Some(Interpolation::Smooth) => "smooth",
                None => "centroid",
            };
            let interface = matches!(storage, Storage::In | Storage::Out);
            let vertex_in = vertex && storage == Storage::In;
            let fragment_out = !vertex && storage == Storage::Out;
            if !interface || vertex_in || fragment_out {
                return fail(
                    word,
                    "interpolation qualifiers are only allowed on vertex outputs and fragment inputs",
                );
            }
        }
        if q.invariant && storage != Storage::Out {
            // Chromium's message (Khronos `invalid-invariant`).
            return fail("invariant", "Cannot be qualified as invariant.");
        }
        let (location, location_loc) = self.check_layout(names, q, storage, offset)?;
        let mut dt = self.variables_type(tree, names, full, (storage, ""), (loc, offset))?;
        dt.centroid = centroid;
        dt.location = location;
        dt.location_loc = location_loc;
        Ok(dt)
    }

    /// The type and precision of a variable declaration with the storage
    /// `storage` (and its word in GLSL ES 1.00).
    fn variables_type(
        &mut self,
        tree: &Tree,
        names: &Names,
        full: &FullType,
        storage: (Storage, &'static str),
        at: (Location, usize),
    ) -> Result<DeclType, Diagnostic> {
        let (storage, word) = storage;
        let (loc, offset) = at;
        let q = &full.qualifiers;
        let base = Self::spec_base(&full.spec);
        let (spec_array, open_size) = match full.spec.array {
            None => (None, false),
            Some(a) => match self.declared_size(tree, a)? {
                Some(n) => (Some(n), false),
                None => (None, true),
            },
        };
        let ty = Type {
            base,
            array: spec_array,
        };
        let tloc = full.spec.loc;
        if self.has_sampler(ty) && storage != Storage::Uniform {
            // Chromium's message for samplers (probe `semantics`; GLSL ES
            // 1.00: probe cases `essl1-compile-*`).
            let token = type_token(names, self, base);
            return Err(match base {
                Base::Sampler(_) => {
                    let message = format!("{token}s must be uniform");
                    error(tloc, offset, token, message)
                }
                _ if self.essl1() => error(
                    tloc,
                    offset,
                    "structure",
                    "structures must be uniform (structure contains a sampler)",
                ),
                _ => error(
                    tloc,
                    offset,
                    token,
                    "structures that hold samplers must be uniform",
                ),
            });
        }
        let precision = self.declared_precision(names, ty, full.spec.precision, loc, offset)?;
        Ok(DeclType {
            ty,
            spec_loc: tloc,
            open_size,
            precision,
            storage,
            interpolation: q.interpolation,
            centroid: false,
            invariant: q.invariant,
            location: None,
            location_loc: None,
            word,
        })
    }

    /// `layout` on a variable (GLSL §4.3.8): only `location`, and only on
    /// vertex inputs and fragment outputs.
    fn check_layout(
        &self,
        names: &Names,
        q: &Qualifiers,
        storage: Storage,
        offset: usize,
    ) -> Result<(Option<u32>, Option<Location>), Diagnostic> {
        let mut location = None;
        let vertex = self.stage == Stage::Vertex;
        for id in &q.layout {
            let name = names.text(id.name);
            let fail = |m: &str| Err(error(id.loc, offset, name, m));
            match name {
                "location" => {
                    let interface =
                        (vertex && storage == Storage::In) || (!vertex && storage == Storage::Out);
                    if !interface {
                        return fail(
                            "invalid layout qualifier: only valid on vertex shader inputs and fragment shader outputs",
                        );
                    }
                    let Some(v) = id.value else {
                        return fail("invalid layout qualifier: location needs a value");
                    };
                    let Ok(v) = u32::try_from(v) else {
                        return fail("invalid layout qualifier: location must be non-negative");
                    };
                    // Chromium rejects a repeated fragment output location
                    // (probe `semantics`) and keeps the last vertex input one.
                    if location.is_some() && !vertex {
                        return Err(error(
                            id.loc,
                            offset,
                            "qualifier sequence",
                            "Output layout location specified multiple times.",
                        ));
                    }
                    location = Some((v, id.loc));
                }
                // WebGL 2 §6.25 (Chromium's messages, probe case
                // `uniform-block-compile`).
                "shared" | "packed" => return fail("Only std140 layout is allowed in WebGL"),
                "std140" | "row_major" | "column_major" => {
                    return fail("layout qualifier only valid for interface blocks");
                }
                _ => return fail("invalid layout qualifier"),
            }
        }
        Ok((location.map(|l| l.0), location.map(|l| l.1)))
    }

    /// The types that each interface allows (GLSL §4.3.4, §4.3.6).
    fn check_interface_type(
        &self,
        ty: Type,
        dt: &DeclType,
        loc: Location,
        offset: usize,
    ) -> Result<(), Diagnostic> {
        if self.essl1() {
            return Self::essl1_interface_type(ty, dt, loc, offset);
        }
        let storage = dt.storage;
        let vertex = self.stage == Stage::Vertex;
        let word = storage_word(storage);
        // Chromium's tokens and messages where measured (probe
        // `semantics`): the token is the storage qualifier.
        let fail = |m: &str| Err(error(loc, offset, word, m));
        let is_array = ty.array.is_some();
        let st = match ty.base {
            Base::Struct(id) => self.struct_info(id),
            _ => None,
        };
        let has = |f: fn(&StructInfo) -> bool, direct: bool| direct || st.is_some_and(f);
        let scalar = ty.scalar_kind();
        let is_bool = has(|s| s.has_bool, scalar == Some(Scalar::Bool));
        let is_integer = has(|s| s.has_integer, scalar.is_some_and(Scalar::is_integer));
        let interface = matches!(storage, Storage::In | Storage::Out);
        if interface && is_bool {
            return fail("cannot be bool");
        }
        match (storage, vertex) {
            (Storage::In, true) => {
                if is_array {
                    return fail("cannot declare arrays of this qualifier");
                }
                if st.is_some() {
                    return fail("cannot be used with a structure");
                }
            }
            (Storage::Out, true) | (Storage::In, false) => {
                if st.is_some() && is_array {
                    return fail("cannot be an array of structures");
                }
                if st.is_some_and(|s| s.has_array || s.has_struct) {
                    return fail("cannot be a structure that holds arrays or structures");
                }
                if is_integer && dt.interpolation != Some(Interpolation::Flat) {
                    return fail("must use 'flat' interpolation here");
                }
            }
            (Storage::Out, false) => {
                if st.is_some() {
                    return fail("cannot be used with a structure");
                }
                if matches!(ty.base, Base::Num { cols: 2.., .. }) {
                    return fail("cannot be a matrix");
                }
            }
            _ => {}
        }
        Ok(())
    }

    /// One declarator, after its initializer (GLSL §4.1.9, §4.3).
    pub(crate) fn declare_variable(
        &mut self,
        tree: &Tree,
        names: &Names,
        dt: &DeclType,
        var: &VarDecl,
    ) -> Result<u32, Diagnostic> {
        let d = Declared {
            name: var.name,
            loc: var.loc,
            offset: var.offset,
        };
        let name = names.text(var.name);
        let fail = |m: &str| Err(error(var.loc, var.offset, name, m));
        self.check_redefinition(names, d)?;
        let init = var.init.map(|i| self.info(i));
        if dt.ty.is_void() {
            // Chromium's token and message (probe `semantics`).
            return fail("illegal use of type 'void'");
        }
        let mut ty = dt.ty;
        let mut open_size = dt.open_size;
        if let Some(a) = var.array {
            if ty.array.is_some() || open_size {
                return fail("arrays of arrays are not allowed");
            }
            match self.declared_size(tree, a)? {
                Some(n) => ty.array = Some(n),
                None => open_size = true,
            }
        }
        if open_size {
            match &init {
                Some(i) if i.ty.array.is_some() && i.ty.base == ty.base => ty.array = i.ty.array,
                _ => return fail("implicitly sized arrays need an initializer of an array type"),
            }
        }
        let storage = dt.storage;
        self.check_interface_type(ty, dt, dt.spec_loc, var.offset)?;
        self.check_initializer(tree, names, dt, ty, var, init.as_ref())?;
        if matches!(storage, Storage::Temporary | Storage::Const) {
            self.private_components = self.private_components.saturating_add(self.components(ty));
            if self.private_components > u64::from(self.limits.private_components) {
                let message = format!(
                    "the variables of the shader have more than {} components",
                    self.limits.private_components
                );
                return fail(&message);
            }
        }
        if storage == Storage::Out || storage == Storage::In {
            self.check_location(dt, ty, var)?;
        }
        let value = if storage == Storage::Const {
            init.and_then(|i| i.value)
        } else {
            None
        };
        let v = self.add_var(Var {
            public: Variable {
                name: name.to_owned(),
                ty,
                precision: dt.precision,
                storage,
                global: self.global(),
                builtin: false,
                interpolation: dt.interpolation,
                centroid: dt.centroid,
                invariant: dt.invariant,
                location: dt.location,
                used: false,
                referenced: false,
                loc: var.loc,
            },
            value,
            referenced: false,
            offset: var.offset,
        });
        if storage == Storage::Out && self.stage == Stage::Fragment {
            self.outputs.push(v);
        }
        self.declare(var.name, Symbol::Variable(v));
        Ok(v)
    }

    /// The initializer of a declarator (GLSL §4.3, §4.3.2, §4.3.3;
    /// Chromium's tokens and messages, probe `semantics`).
    fn check_initializer(
        &mut self,
        tree: &Tree,
        names: &Names,
        dt: &DeclType,
        ty: Type,
        var: &VarDecl,
        init: Option<&super::ExprInfo>,
    ) -> Result<(), Diagnostic> {
        let storage = dt.storage;
        let fail = |m: &str| Err(error(var.loc, var.offset, names.text(var.name), m));
        if let Some(i) = init {
            if matches!(storage, Storage::In | Storage::Out | Storage::Uniform) {
                // Chromium's token and message (probe `semantics`).
                let word = if self.essl1() {
                    dt.word
                } else {
                    storage_word(storage)
                };
                let message = " cannot initialize this type of qualifier ";
                return Err(error(var.loc, var.offset, word, message));
            }
            if self.essl1()
                && i.ty == ty
                && matches!(ty.base, Base::Struct(_))
                && self.has_array(ty)
            {
                // GLSL ES 1.00 §5.7 (Chromium's message, measured).
                let m = "undefined operation for structs containing arrays";
                return Err(error(var.loc, var.offset, "=", m));
            }
            if i.ty != ty {
                let message = format!(
                    "cannot convert from '{}' to '{}'",
                    self.describe_expr(names, i),
                    self.describe(
                        names,
                        if storage == Storage::Const {
                            "const"
                        } else {
                            ""
                        },
                        ty,
                        dt.precision
                    )
                );
                return Err(error(var.loc, var.offset, "=", message));
            }
            if i.value.is_none() && storage == Storage::Const {
                let message = format!(
                    "assigning non-constant to '{}'",
                    self.describe(names, "const", ty, dt.precision)
                );
                return Err(error(var.loc, var.offset, "=", message));
            }
            if i.value.is_none() && self.global() && self.essl1() {
                if let Some(e) = var.init {
                    self.essl1_global_initializer(tree, e, var.loc, var.offset)?;
                }
            } else if i.value.is_none() && self.global() {
                return Err(error(
                    var.loc,
                    var.offset,
                    "=",
                    "global variable initializers must be constant expressions",
                ));
            }
        } else if storage == Storage::Const {
            return fail("variables with qualifier 'const' must be initialized");
        }
        Ok(())
    }

    /// The location range of a vertex input or fragment output (GLSL
    /// §4.3.8; Chromium's message for inputs, probe `semantics`). Missing
    /// and conflicting output locations are checked at the end.
    fn check_location(&self, dt: &DeclType, ty: Type, var: &VarDecl) -> Result<(), Diagnostic> {
        let Some(start) = dt.location else {
            return Ok(());
        };
        let (slots, limit, message) = if self.stage == Stage::Vertex {
            // A matrix whose columns pass the limit compiles and fails at
            // link (Chromium, probe `link-rules`); its first column must
            // be in range.
            let _ = ty;
            (
                1,
                self.limits.max_vertex_attribs,
                "Attribute location out of range",
            )
        } else {
            let limit = self.limits.max_draw_buffers;
            (
                ty.array.unwrap_or(1),
                limit,
                "output location out of range: the outputs must be below MAX_DRAW_BUFFERS",
            )
        };
        if u64::from(start) + u64::from(slots) > u64::from(limit) {
            let loc = dt.location_loc.unwrap_or(var.loc);
            return Err(error(loc, var.offset, "location", message));
        }
        Ok(())
    }

    /// Adds a variable.
    pub(crate) fn add_var(&mut self, var: Var) -> u32 {
        self.vars.push(var);
        u32::try_from(self.vars.len() - 1).unwrap_or(u32::MAX)
    }

    // ----- Whole declarations -----

    /// A declaration is complete.
    pub(crate) fn decl(
        &mut self,
        tree: &Tree,
        names: &Names,
        id: DeclId,
    ) -> Result<(), Diagnostic> {
        let d = tree.decl(id);
        match &d.kind {
            DeclKind::Precision { precision, spec } => {
                self.precision_statement(d, *precision, spec)
            }
            DeclKind::Invariant { names: list } => self.invariant_statement(names, d, list),
            DeclKind::Qualifiers(q) => self.qualifier_statement(names, d, q),
            DeclKind::Variables { .. } | DeclKind::Prototype(_) | DeclKind::Block(_) => Ok(()),
        }
    }

    /// `precision P T;` (GLSL §4.5.4): `float`, `int` or a sampler type.
    fn precision_statement(
        &mut self,
        d: &Decl,
        precision: crate::tree::Precision,
        spec: &TypeSpec,
    ) -> Result<(), Diagnostic> {
        let base = Self::spec_base(spec);
        let allowed = matches!(
            spec.base,
            TypeBase::Basic(BasicType::Float | BasicType::Int)
        ) || matches!(base, Base::Sampler(_));
        let kind = precision_kind(base);
        if let (true, Some(k)) = (allowed && spec.array.is_none(), kind) {
            if let Some(scope) = self.scopes.last_mut() {
                scope.precision[k] = Some(precision);
            }
            Ok(())
        } else {
            let token = match (spec.base, base) {
                // Chrome 159 names the component type (measured).
                (_, Base::Num { scalar, .. }) if self.essl1() => scalar.name(),
                (TypeBase::Basic(b), _) => crate::token::basic_type_name(b),
                _ => "",
            };
            // Chromium's message (Khronos `invalid-default-precision`).
            Err(error(
                spec.loc,
                d.offset,
                token,
                "illegal type argument for default precision qualifier",
            ))
        }
    }

    /// `invariant a, b;` (GLSL §4.6.1): at global scope, on outputs that
    /// were declared and not used yet.
    fn invariant_statement(
        &mut self,
        names: &Names,
        d: &Decl,
        list: &[(crate::names::NameId, Location)],
    ) -> Result<(), Diagnostic> {
        if !self.global() {
            return Err(error(
                d.loc,
                d.offset,
                "invariant",
                "invariant declarations must be at global scope",
            ));
        }
        for &(n, loc) in list {
            let text = names.text(n);
            let v = match self.lookup(n) {
                Some(Symbol::Variable(v)) => Some(v),
                _ => self.builtin_variable(text),
            };
            let Some(v) = v else {
                return Err(error(loc, d.offset, text, "undeclared identifier"));
            };
            let fragment_input = self.essl1()
                && self.stage == Stage::Fragment
                && self.vars[v as usize].public.storage == Storage::In
                && self.vars[v as usize].public.name != "gl_FrontFacing";
            let var = &mut self.vars[v as usize];
            if var.public.storage != Storage::Out && !fragment_input {
                // Chromium's token (Khronos `invalid-invariant`, probe
                // `semantics`).
                return Err(error(
                    loc,
                    d.offset,
                    "invariant",
                    "Cannot be qualified as invariant.",
                ));
            }
            if var.referenced {
                return Err(error(
                    loc,
                    d.offset,
                    text,
                    "invariant declarations must come before the use of the variable",
                ));
            }
            var.public.invariant = true;
        }
        Ok(())
    }

    /// `layout(...) uniform;` and other qualifiers without a type
    /// (Chromium's messages, probe case `uniform-block-compile`).
    fn qualifier_statement(
        &mut self,
        names: &Names,
        d: &Decl,
        q: &Qualifiers,
    ) -> Result<(), Diagnostic> {
        if q.layout.is_empty() {
            return Ok(());
        }
        if q.storage != Some(crate::tree::Storage::Uniform) {
            return Err(error(
                q.loc.unwrap_or(d.loc),
                d.offset,
                "layout",
                "in type qualifier without variable declaration supported in GLSL ES 3.10 and after",
            ));
        }
        self.default_block_layout(names, q)
    }

    // ----- Structs -----

    /// A struct definition is complete (GLSL §4.1.8): its members' types,
    /// names and precisions. `depth` is its nesting level.
    pub(crate) fn struct_defined(
        &mut self,
        tree: &Tree,
        names: &Names,
        id: StructId,
        depth: usize,
    ) -> Result<(), Diagnostic> {
        if self.struct_depth.len() <= id.index() {
            self.struct_depth.resize(id.index() + 1, 1);
        }
        self.struct_depth[id.index()] = depth;
        let def = tree.struct_def(id);
        if let Some(n) = def.name {
            let d = Declared {
                name: n,
                loc: def.loc,
                offset: 0,
            };
            self.check_redefinition(names, d)?;
        }
        let mut info = StructInfo {
            name: def.name,
            members: Vec::with_capacity(def.members.len()),
            index: HashMap::with_capacity(def.members.len()),
            has_array: false,
            has_struct: false,
            has_sampler: false,
            has_integer: false,
            has_bool: false,
            has_matrix: false,
            components: 0,
        };
        for m in &def.members {
            let name = names.text(m.name);
            let fail = |msg: &str| Err(error(m.loc, 0, name, msg));
            if !m.qualifiers.is_empty() {
                return fail("only precision qualifiers are allowed on structure members");
            }
            let base = Self::spec_base(&m.spec);
            if base == Base::Void {
                return fail("illegal use of type 'void'");
            }
            let mut array = None;
            for a in [m.spec.array, m.array].into_iter().flatten() {
                if array.is_some() {
                    return fail("arrays of arrays are not allowed");
                }
                match self.declared_size(tree, a)? {
                    Some(n) => array = Some(n),
                    None => return fail("structure members must have a size"),
                }
            }
            let ty = Type { base, array };
            let precision = self.declared_precision(names, ty, m.spec.precision, m.loc, 0)?;
            if info.index.insert(m.name, info.members.len()).is_some() {
                return fail("duplicate field name in structure");
            }
            info.has_array |= array.is_some();
            match base {
                Base::Struct(s) => {
                    info.has_struct = true;
                    if let Some(inner) = self.struct_info(s) {
                        info.has_array |= inner.has_array;
                        info.has_sampler |= inner.has_sampler;
                        info.has_integer |= inner.has_integer;
                        info.has_bool |= inner.has_bool;
                        info.has_matrix |= inner.has_matrix;
                    }
                }
                Base::Sampler(_) => info.has_sampler = true,
                Base::Num { scalar, cols, .. } => {
                    info.has_integer |= scalar.is_integer();
                    info.has_bool |= scalar == Scalar::Bool;
                    info.has_matrix |= cols > 1;
                }
                Base::Void | Base::Block(_) => {}
            }
            info.components = info.components.saturating_add(self.components(ty));
            info.members.push((m.name, ty, precision));
        }
        if self.structs.len() < id.index() {
            // Struct ids come in order; this keeps the vector aligned.
            while self.structs.len() < id.index() {
                self.structs.push(empty_struct());
            }
        }
        self.structs.truncate(id.index());
        self.structs.push(info);
        Ok(())
    }

    // ----- Functions -----

    /// One parameter of a function being declared (GLSL §6.1, §6.1.1).
    pub(crate) fn param(
        &mut self,
        tree: &Tree,
        names: &Names,
        p: &crate::tree::Param,
        offset: usize,
    ) -> Result<Option<u32>, Diagnostic> {
        let base = Self::spec_base(&p.spec);
        let token = p.name.map_or("", |n| names.text(n));
        let fail = |m: &str| Err(error(p.loc, offset, token, m));
        let mut array = None;
        for a in [p.spec.array, p.array].into_iter().flatten() {
            if array.is_some() {
                return fail("arrays of arrays are not allowed");
            }
            match self.declared_size(tree, a)? {
                Some(n) => array = Some(n),
                None => return fail("function parameters must have a size"),
            }
        }
        let ty = Type { base, array };
        let output = matches!(p.direction, Direction::Out | Direction::InOut);
        if base == Base::Void {
            if p.name.is_some()
                || array.is_some()
                || p.is_const
                || p.direction != Direction::Default
            {
                return fail("illegal use of type 'void'");
            }
            // `f(void)`: no parameter (checked in the signature).
            self.pending_params.push(Param {
                ty,
                precision: None,
                is_const: false,
                input: true,
                output: false,
            });
            return Ok(None);
        }
        if self.essl1() && output {
            // Chromium's tokens and messages (measured).
            let word = if p.direction == Direction::Out {
                "out"
            } else {
                "inout"
            };
            if p.is_const {
                return Err(error(p.loc, offset, word, "invalid parameter qualifier"));
            }
            if self.has_sampler(ty) {
                let token = type_token(names, self, base);
                let m = "opaque types cannot be output parameters";
                return Err(error(p.loc, offset, token, m));
            }
        }
        if p.is_const && output {
            return fail("const qualifier cannot be used with out or inout");
        }
        if output && self.has_sampler(ty) {
            return fail("samplers cannot be out or inout parameters");
        }
        let precision = self.declared_precision(names, ty, p.spec.precision, p.loc, offset)?;
        let sig = Param {
            ty,
            precision,
            is_const: p.is_const,
            input: p.direction != Direction::Out,
            output,
        };
        self.pending_params.push(sig);
        let Some(n) = p.name else {
            return Ok(None);
        };
        {
            self.check_redefinition(
                names,
                Declared {
                    name: n,
                    loc: p.loc,
                    offset,
                },
            )?;
            let v = self.add_var(Var {
                public: Variable {
                    name: names.text(n).to_owned(),
                    ty,
                    precision,
                    storage: Storage::Param {
                        is_const: p.is_const,
                        output,
                    },
                    global: false,
                    builtin: false,
                    interpolation: None,
                    centroid: false,
                    invariant: false,
                    location: None,
                    used: false,
                    referenced: false,
                    loc: p.loc,
                },
                value: None,
                referenced: false,
                offset,
            });
            self.declare(n, Symbol::Variable(v));
            Ok(Some(v))
        }
    }

    /// A declaration of a function that has an earlier declaration `f`
    /// with the same parameter types (GLSL §6.1): the same return type and
    /// parameter qualifiers, one body.
    #[allow(clippy::too_many_arguments, reason = "the parts of one header")]
    fn check_redeclaration(
        &self,
        f: u32,
        ret_ty: Type,
        ret_token: &str,
        params: &[Param],
        d: Declared,
        name: &str,
        definition: bool,
    ) -> Result<(), Diagnostic> {
        let fail = |m: &str| Err(error(d.loc, d.offset, name, m));
        let old = &self.fns[f as usize];
        if old.public.ret != ret_ty {
            // Chromium's token and message (probe `semantics`).
            return Err(error(
                d.loc,
                d.offset,
                ret_token,
                "function must have the same return type in all of its declarations",
            ));
        }
        let quals = |p: &Param| (p.is_const, p.input, p.output);
        if !old.params.iter().map(quals).eq(params.iter().map(quals)) {
            if self.essl1() {
                // Chromium's token (measured): the qualifier of the
                // first parameter that differs.
                let differs = old
                    .params
                    .iter()
                    .zip(params)
                    .find(|(a, b)| quals(a) != quals(b));
                let word = match differs {
                    Some((_, p)) if p.output && p.input => "inout",
                    Some((_, p)) if p.output => "out",
                    Some((_, p)) if p.is_const => "const",
                    _ => "in",
                };
                let m =
                    "function must have the same parameter qualifiers in all of its declarations";
                return Err(error(d.loc, d.offset, word, m));
            }
            return fail("parameter qualifiers do not match the earlier declaration");
        }
        if definition && old.public.defined {
            return fail("function already has a body");
        }
        Ok(())
    }

    /// A function signature, after its parameters (GLSL §6.1): the return
    /// type, `main`, built-in names, overloads, prototypes against
    /// definitions. For a definition, the body starts.
    pub(crate) fn function_header(
        &mut self,
        tree: &Tree,
        names: &Names,
        ret: &FullType,
        d: Declared,
        definition: bool,
    ) -> Result<u32, Diagnostic> {
        let mut params = std::mem::take(&mut self.pending_params);
        if params.len() == 1 && params[0].ty.is_void() {
            params.clear();
        }
        let name = names.text(d.name);
        let fail = |m: &str| Err(error(d.loc, d.offset, name, m));
        if !ret.qualifiers.is_empty() {
            return fail("no qualifiers allowed for function return");
        }
        let base = Self::spec_base(&ret.spec);
        let ret_ty = Type {
            base,
            array: match ret.spec.array {
                Some(ArraySize::Sized(e)) => Some(self.array_size(tree, e)?),
                Some(ArraySize::Unsized) => return fail("function return types must have a size"),
                None => None,
            },
        };
        if self.has_sampler(ret_ty) {
            return fail("functions cannot return samplers");
        }
        let ret_precision =
            self.declared_precision(names, ret_ty, ret.spec.precision, d.loc, d.offset)?;
        if self.essl1() {
            // GLSL ES 1.00 §6.1: a shader may overload a built-in function
            // but not redefine it (Chromium's messages, measured).
            let types: Vec<Type> = params.iter().map(|p| p.ty).collect();
            if self.builtin_overload(name, &types).is_some() {
                return fail("built-in functions cannot be redefined");
            }
            if self.has_array(ret_ty) && matches!(ret_ty.base, Base::Struct(_)) {
                return fail("structures containing arrays can't be function return values");
            }
            if matches!(self.scopes[0].names.get(&d.name), Some(Symbol::Variable(_))) {
                return fail("redefinition of a function");
            }
        } else if builtins::is_builtin_function(name) {
            return fail("Name of a built-in function cannot be redeclared as function");
        }
        if matches!(
            self.scopes[0].names.get(&d.name),
            Some(Symbol::Variable(_) | Symbol::Type(_) | Symbol::Block)
        ) {
            return fail("redefinition");
        }
        let ret_token = match ret.spec.base {
            TypeBase::Basic(b) => crate::token::basic_type_name(b).to_owned(),
            _ => type_token(names, self, base),
        };
        if name == "main" && !ret_ty.is_void() {
            // Chromium's token and message (probe `semantics`).
            return Err(error(
                d.loc,
                d.offset,
                ret_token,
                "main function cannot return a value",
            ));
        }
        if name == "main" && !params.is_empty() {
            return fail("function cannot take any parameter(s)");
        }
        let key = (d.name, params.iter().map(|p| p.ty).collect::<Vec<Type>>());
        let existing = self.fn_sigs.get(&key).copied();
        let f = if let Some(f) = existing {
            self.check_redeclaration(f, ret_ty, &ret_token, &params, d, name, definition)?;
            f
        } else {
            self.fns.push(Func {
                public: FunctionInfo {
                    name: name.to_owned(),
                    ret: ret_ty,
                    ret_precision,
                    params: params.iter().map(|p| p.ty).collect(),
                    param_precisions: params.iter().map(|p| p.precision).collect(),
                    defined: false,
                    used: false,
                },
                params,
                ret_precision,
                calls: Vec::new(),
                uses: Vec::new(),
                definition: None,
            });
            let f = u32::try_from(self.fns.len() - 1).unwrap_or(u32::MAX);
            self.fn_names.entry(d.name).or_default().push(f);
            self.fn_sigs.insert(key, f);
            f
        };
        self.declare(d.name, Symbol::Function);
        if definition {
            self.fns[f as usize].public.defined = true;
            self.fns[f as usize].definition = Some(self.definitions);
            self.current = Some(f);
        }
        Ok(f)
    }
}

fn empty_struct() -> StructInfo {
    StructInfo {
        name: None,
        members: Vec::new(),
        index: HashMap::new(),
        has_array: false,
        has_struct: false,
        has_sampler: false,
        has_integer: false,
        has_bool: false,
        has_matrix: false,
        components: 0,
    }
}

/// The keyword of a storage qualifier.
fn storage_word(s: Storage) -> &'static str {
    match s {
        Storage::Const => "const",
        Storage::Uniform | Storage::Block => "uniform",
        Storage::In => "in",
        Storage::Out => "out",
        Storage::Temporary | Storage::Param { .. } => "",
    }
}

/// The type name as a token of a message.
fn type_token(names: &Names, sema: &Sema<'_>, base: Base) -> String {
    match base {
        Base::Num { .. } | Base::Void | Base::Block(_) => String::new(),
        Base::Sampler(s) => crate::token::basic_type_name(s).to_owned(),
        Base::Struct(id) => sema
            .struct_info(id)
            .and_then(|s| s.name)
            .map_or(String::new(), |n| names.text(n).to_owned()),
    }
}
