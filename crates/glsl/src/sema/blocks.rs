//! Uniform blocks (GLSL ES 3.00 §4.3.7, §4.3.8.2; WebGL 2 §6.25;
//! <https://registry.khronos.org/OpenGL/specs/es/3.0/GLSL_ES_Specification_3.00.pdf>).
//!
//! A block is checked in two parts, so that its errors come in source
//! order: [`Sema::begin_block`] checks the qualifiers and the block name
//! before the members, [`Sema::block_defined`] the members and the
//! instance name after the `}`.
//!
//! The names: the block name is in the global name space and names no
//! value. The members of a block without an instance name are global
//! variables (storage [`Storage::Block`]). The instance name of a block is
//! one variable of the type [`Base::Block`]; its members are not in scope.
//!
//! The layout is std140 always: WebGL 2 §6.25 has no `shared` and no
//! `packed`. The tokens and messages are Chromium's (probe cases
//! `uniform-block-compile` and `uniform-block-lines` of
//! `tools/probes/webgl-shaders.json`).

use std::collections::HashMap;

use super::{Declared, Sema, Symbol, Var, error};
use crate::diag::{Diagnostic, Location};
use crate::names::{NameId, Names};
use crate::tree::{
    ArraySize, Interpolation, Member, Precision, Qualifiers, Storage as Written, Tree,
};
use crate::types::{Base, BlockMember, BlockType, Storage, Type, Variable};

/// A uniform block as the parser read it.
pub(crate) struct BlockParse<'a> {
    /// The block name.
    pub(crate) name: Declared,
    /// The matrix packing that [`Sema::begin_block`] gave.
    pub(crate) row_major: bool,
    /// The members.
    pub(crate) members: &'a [Member],
    /// The instance name.
    pub(crate) instance: Option<Declared>,
    /// The array size after the instance name.
    pub(crate) array: Option<ArraySize>,
    /// The place of the `[` of that array size.
    pub(crate) array_loc: Location,
}

/// A member of a block, for the checks.
#[derive(Clone, Copy, Debug)]
pub(crate) struct MemberInfo {
    pub(crate) name: NameId,
    pub(crate) ty: Type,
    pub(crate) precision: Option<Precision>,
    pub(crate) row_major: bool,
    pub(crate) variable: Option<u32>,
}

/// A uniform block, for the checks.
#[derive(Debug)]
pub(crate) struct BlockInfo {
    pub(crate) name: NameId,
    pub(crate) instance: Option<NameId>,
    pub(crate) array: Option<u32>,
    pub(crate) row_major: bool,
    pub(crate) members: Vec<MemberInfo>,
    /// The members by name.
    index: HashMap<NameId, usize>,
    pub(crate) variable: Option<u32>,
}

impl BlockInfo {
    /// The member `name`.
    pub(crate) fn member(&self, name: NameId) -> Option<&MemberInfo> {
        self.index.get(&name).and_then(|&k| self.members.get(k))
    }

    /// The block for the callers of the checker.
    pub(crate) fn public(&self, names: &Names) -> BlockType {
        BlockType {
            name: names.text(self.name).to_owned(),
            instance: self.instance.map(|n| names.text(n).to_owned()),
            array: self.array,
            row_major: self.row_major,
            members: self
                .members
                .iter()
                .map(|m| BlockMember {
                    name: names.text(m.name).to_owned(),
                    ty: m.ty,
                    precision: m.precision,
                    row_major: m.row_major,
                    variable: m.variable,
                })
                .collect(),
            variable: self.variable,
        }
    }
}

/// The matrix packing that a list of layout qualifiers gives: the last of
/// `row_major` and `column_major`.
fn packing(names: &Names, q: &Qualifiers) -> Option<bool> {
    q.layout
        .iter()
        .rev()
        .find_map(|id| match names.text(id.name) {
            "row_major" => Some(true),
            "column_major" => Some(false),
            _ => None,
        })
}

impl Sema<'_> {
    /// The layout qualifiers of a block or of `layout(...) uniform;`:
    /// `std140`, `row_major` and `column_major`, without a value.
    fn check_block_layout(names: &Names, q: &Qualifiers) -> Result<(), Diagnostic> {
        for id in &q.layout {
            let name = names.text(id.name);
            let message = match name {
                "std140" | "row_major" | "column_major" if id.value.is_none() => continue,
                // WebGL 2 §6.25.
                "shared" | "packed" => "Only std140 layout is allowed in WebGL",
                "location" => "invalid layout qualifier: only valid on program inputs and outputs",
                "binding" => "invalid layout qualifier: not supported",
                _ => "invalid layout qualifier",
            };
            return Err(error(id.loc, 0, name, message));
        }
        Ok(())
    }

    /// `layout(...) uniform;` (GLSL §4.3.8.2): the default matrix packing
    /// of the blocks that follow.
    pub(crate) fn default_block_layout(
        &mut self,
        names: &Names,
        q: &Qualifiers,
    ) -> Result<(), Diagnostic> {
        Self::check_block_layout(names, q)?;
        if let Some(row_major) = packing(names, q) {
            self.default_row_major = row_major;
        }
        Ok(())
    }

    /// The qualifiers and the name of a uniform block, before its members.
    /// Gives the matrix packing of the block.
    pub(crate) fn begin_block(
        &mut self,
        names: &Names,
        q: &Qualifiers,
        name: Declared,
    ) -> Result<bool, Diagnostic> {
        let qloc = q.loc.unwrap_or(name.loc);
        if !self.global() {
            return Err(error(
                qloc,
                name.offset,
                "uniform",
                "only allowed at global scope",
            ));
        }
        let word = match (q.invariant, q.interpolation) {
            (true, _) => Some("invariant"),
            (_, Some(Interpolation::Flat)) => Some("flat"),
            (_, Some(Interpolation::Smooth)) => Some("smooth"),
            _ => None,
        };
        if let Some(word) = word {
            return Err(error(
                qloc,
                name.offset,
                word,
                "invalid qualifier on interface block",
            ));
        }
        Self::check_block_layout(names, q)?;
        if self.scopes[0].names.contains_key(&name.name) {
            return Err(error(
                name.loc,
                name.offset,
                names.text(name.name),
                "redefinition of an interface block name",
            ));
        }
        self.declare(name.name, Symbol::Block);
        Ok(packing(names, q).unwrap_or(self.default_row_major))
    }

    /// The qualifiers of a member of a block: `uniform`, a precision, and
    /// the layout qualifiers `row_major` and `column_major`. Gives the
    /// matrix packing of the member.
    fn block_member_qualifiers(
        names: &Names,
        m: &Member,
        block_row_major: bool,
    ) -> Result<bool, Diagnostic> {
        let q = &m.qualifiers;
        let storage = match q.storage {
            None | Some(Written::Uniform) => None,
            Some(Written::Const) => Some("const"),
            Some(Written::In) => Some("in"),
            Some(Written::Out) => Some("out"),
            Some(Written::CentroidIn | Written::CentroidOut) => Some("centroid"),
            // The grammar of GLSL ES 3.00 does not make these.
            Some(Written::Attribute) => Some("attribute"),
            Some(Written::Varying) => Some("varying"),
        };
        let word = match (q.invariant, q.interpolation) {
            (true, _) => Some("invariant"),
            (_, Some(Interpolation::Flat)) => Some("flat"),
            (_, Some(Interpolation::Smooth)) => Some("smooth"),
            _ => storage,
        };
        if let Some(word) = word {
            return Err(error(
                m.spec.loc,
                0,
                word,
                "invalid qualifier on interface block member",
            ));
        }
        for id in &q.layout {
            let name = names.text(id.name);
            let (loc, message) = match name {
                "row_major" | "column_major" if id.value.is_none() => continue,
                // Chromium takes a location here and gives it no meaning.
                "location" if id.value.is_some() => continue,
                "std140" => (m.spec.loc, "invalid layout qualifier: cannot be used here"),
                "shared" | "packed" => (id.loc, "Only std140 layout is allowed in WebGL"),
                _ => (id.loc, "invalid layout qualifier"),
            };
            return Err(error(loc, 0, name, message));
        }
        Ok(packing(names, q).unwrap_or(block_row_major))
    }

    /// The type of a member of a block: not `void`, no sampler, one array
    /// size.
    fn block_member_type(
        &self,
        tree: &Tree,
        names: &Names,
        block: Declared,
        m: &Member,
    ) -> Result<Type, Diagnostic> {
        let name = names.text(m.name);
        let base = Self::spec_base(&m.spec);
        if base == Base::Void {
            return Err(error(m.spec.loc, 0, name, "illegal use of type 'void'"));
        }
        let mut array = None;
        for a in [m.spec.array, m.array].into_iter().flatten() {
            if array.is_some() {
                return Err(error(
                    m.loc,
                    0,
                    "[]",
                    "arrays of arrays supported in GLSL ES 3.10 and above only",
                ));
            }
            match a {
                ArraySize::Sized(e) => array = Some(self.array_size(tree, e)?),
                ArraySize::Unsized => {
                    return Err(error(
                        m.loc,
                        0,
                        name,
                        "array members of interface blocks must specify a size",
                    ));
                }
            }
        }
        let ty = Type { base, array };
        if self.has_sampler(ty) {
            return Err(error(
                m.loc,
                0,
                names.text(block.name),
                "Opaque types are not allowed in interface blocks",
            ));
        }
        Ok(ty)
    }

    /// A uniform block is complete: its members, and its instance name or
    /// the names of its members. Gives the index of the block.
    pub(crate) fn block_defined(
        &mut self,
        tree: &Tree,
        names: &Names,
        b: &BlockParse<'_>,
    ) -> Result<u32, Diagnostic> {
        let mut info = BlockInfo {
            name: b.name.name,
            instance: b.instance.map(|d| d.name),
            array: None,
            row_major: b.row_major,
            members: Vec::with_capacity(b.members.len()),
            index: HashMap::with_capacity(b.members.len()),
            variable: None,
        };
        for m in b.members {
            let row_major = Self::block_member_qualifiers(names, m, b.row_major)?;
            let ty = self.block_member_type(tree, names, b.name, m)?;
            let precision = self.declared_precision(names, ty, m.spec.precision, m.spec.loc, 0)?;
            if info.index.insert(m.name, info.members.len()).is_some() {
                return Err(error(
                    b.name.loc,
                    b.name.offset,
                    names.text(m.name),
                    "Duplicate field name in structure",
                ));
            }
            info.members.push(MemberInfo {
                name: m.name,
                ty,
                precision,
                row_major,
                variable: None,
            });
        }
        let index = u32::try_from(self.blocks.len()).unwrap_or(u32::MAX);
        match b.instance {
            Some(instance) => {
                info.array = self.block_array(tree, names, instance, b)?;
                let ty = Type {
                    base: Base::Block(index),
                    array: info.array,
                };
                let message = "redefinition of an interface block instance name";
                info.variable = Some(self.block_variable(names, instance, ty, None, message)?);
            }
            None => {
                for (k, m) in b.members.iter().enumerate() {
                    let d = Declared {
                        name: m.name,
                        loc: m.loc,
                        offset: 0,
                    };
                    let (ty, precision) = (info.members[k].ty, info.members[k].precision);
                    let message = "redefinition of an interface block member name";
                    let v = self.block_variable(names, d, ty, precision, message)?;
                    info.members[k].variable = Some(v);
                }
            }
        }
        self.blocks.push(info);
        Ok(index)
    }

    /// The size of an array of blocks.
    fn block_array(
        &self,
        tree: &Tree,
        names: &Names,
        instance: Declared,
        b: &BlockParse<'_>,
    ) -> Result<Option<u32>, Diagnostic> {
        match b.array {
            None => Ok(None),
            // The place of an error is the `[` (Chromium, probe case
            // `uniform-block-lines`).
            Some(ArraySize::Sized(e)) => match self.array_size(tree, e) {
                Ok(n) => Ok(Some(n)),
                Err(mut error) => {
                    error.location = Some(b.array_loc);
                    Err(error)
                }
            },
            Some(ArraySize::Unsized) => Err(error(
                instance.loc,
                instance.offset,
                names.text(instance.name),
                "implicitly sized arrays only allowed for tessellation shaders or geometry shader inputs",
            )),
        }
    }

    /// Declares the variable of an instance name or of a member of a block
    /// without one: the name must be new at global scope (`clash` is the
    /// message otherwise).
    fn block_variable(
        &mut self,
        names: &Names,
        d: Declared,
        ty: Type,
        precision: Option<Precision>,
        clash: &str,
    ) -> Result<u32, Diagnostic> {
        let name = names.text(d.name);
        if self.scopes[0].names.contains_key(&d.name) {
            return Err(error(d.loc, d.offset, name, clash));
        }
        let v = self.add_var(Var {
            public: Variable {
                name: name.to_owned(),
                ty,
                precision,
                storage: Storage::Block,
                global: true,
                builtin: false,
                interpolation: None,
                centroid: false,
                invariant: false,
                location: None,
                used: false,
                referenced: false,
                loc: d.loc,
            },
            value: None,
            referenced: false,
            offset: d.offset,
        });
        self.declare(d.name, Symbol::Variable(v));
        Ok(v)
    }

    /// The block of an instance type.
    pub(crate) fn block_info(&self, index: u32) -> Option<&BlockInfo> {
        self.blocks.get(index as usize)
    }

    /// The place of a rule for expressions of a block instance: an
    /// expression with an operand of a block type is an error with
    /// `message`.
    pub(crate) fn no_blocks(
        types: &[Type],
        loc: Location,
        offset: usize,
        token: &str,
        message: &str,
    ) -> Result<(), Diagnostic> {
        if types.iter().any(|t| matches!(t.base, Base::Block(_))) {
            return Err(error(loc, offset, token, message));
        }
        Ok(())
    }
}
