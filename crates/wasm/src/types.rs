//! The types of WebAssembly (core specification section 2.3,
//! <https://webassembly.github.io/spec/core/syntax/types.html>).

use std::fmt;
use std::sync::Arc;

/// A value type. The references are those of WebAssembly 2.0 (nullable, to
/// any function or any host value) and `exnref` of the exception handling
/// proposal.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ValType {
    /// A 32-bit integer.
    I32,
    /// A 64-bit integer.
    I64,
    /// A 32-bit float.
    F32,
    /// A 64-bit float.
    F64,
    /// A 128-bit vector.
    V128,
    /// A reference to a function, or null.
    FuncRef,
    /// A reference to a value of the host, or null.
    ExternRef,
    /// A reference to an exception, or null.
    ExnRef,
}

impl ValType {
    /// The number of 64-bit slots that a value takes in a frame.
    pub(crate) const fn slots(self) -> u32 {
        match self {
            ValType::V128 => 2,
            _ => 1,
        }
    }

    /// Whether the type is a reference.
    pub const fn is_ref(self) -> bool {
        matches!(
            self,
            ValType::FuncRef | ValType::ExternRef | ValType::ExnRef
        )
    }

    /// The name in the text format.
    pub const fn name(self) -> &'static str {
        match self {
            ValType::I32 => "i32",
            ValType::I64 => "i64",
            ValType::F32 => "f32",
            ValType::F64 => "f64",
            ValType::V128 => "v128",
            ValType::FuncRef => "funcref",
            ValType::ExternRef => "externref",
            ValType::ExnRef => "exnref",
        }
    }

    /// The list of only this type.
    pub(crate) const fn single(self) -> &'static [ValType] {
        match self {
            ValType::I32 => &[ValType::I32],
            ValType::I64 => &[ValType::I64],
            ValType::F32 => &[ValType::F32],
            ValType::F64 => &[ValType::F64],
            ValType::V128 => &[ValType::V128],
            ValType::FuncRef => &[ValType::FuncRef],
            ValType::ExternRef => &[ValType::ExternRef],
            ValType::ExnRef => &[ValType::ExnRef],
        }
    }
}

impl fmt::Display for ValType {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.name())
    }
}

/// The slots that the values of `types` take in a frame.
pub fn slots_of(types: &[ValType]) -> u32 {
    types.iter().map(|ty| ty.slots()).sum()
}

/// A function type. A copy shares the lists.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct FuncType {
    /// The types of the parameters.
    pub params: Arc<[ValType]>,
    /// The types of the results.
    pub results: Arc<[ValType]>,
}

impl FuncType {
    /// A function type.
    pub fn new(params: &[ValType], results: &[ValType]) -> FuncType {
        FuncType {
            params: params.into(),
            results: results.into(),
        }
    }
}

/// The limits of a memory (in pages of 64 KiB) or a table (in elements).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Limits {
    /// The initial size.
    pub min: u32,
    /// The largest size, if there is one.
    pub max: Option<u32>,
}

/// The type of a table.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TableType {
    /// The type of the elements, a reference.
    pub element: ValType,
    /// The limits in elements.
    pub limits: Limits,
}

/// The type of a global.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GlobalType {
    /// The type of the value.
    pub value: ValType,
    /// Whether the value can change.
    pub mutable: bool,
}

/// The kind of an import or export.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ExternKind {
    /// A function.
    Function,
    /// A table.
    Table,
    /// A memory.
    Memory,
    /// A global.
    Global,
    /// A tag of the exception handling proposal.
    Tag,
}

impl ExternKind {
    /// The name in the JavaScript API (`ImportExportKind`).
    pub const fn name(self) -> &'static str {
        match self {
            ExternKind::Function => "function",
            ExternKind::Table => "table",
            ExternKind::Memory => "memory",
            ExternKind::Global => "global",
            ExternKind::Tag => "tag",
        }
    }
}

/// What a module imports.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ImportType {
    /// A function of the type with this index.
    Function(u32),
    /// A table.
    Table(TableType),
    /// A memory.
    Memory(Limits),
    /// A global.
    Global(GlobalType),
    /// A tag of the function type with this index.
    Tag(u32),
}

impl ImportType {
    /// The kind.
    pub const fn kind(self) -> ExternKind {
        match self {
            ImportType::Function(_) => ExternKind::Function,
            ImportType::Table(_) => ExternKind::Table,
            ImportType::Memory(_) => ExternKind::Memory,
            ImportType::Global(_) => ExternKind::Global,
            ImportType::Tag(_) => ExternKind::Tag,
        }
    }
}
