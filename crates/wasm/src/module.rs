//! Decoding of a module (core specification section 5.5,
//! <https://webassembly.github.io/spec/core/binary/modules.html>) with the
//! checks of everything but the function bodies (section 3.4), which
//! `validate.rs` checks.
//!
//! A [`Module`] does not change after [`Module::new`] and can go to other
//! threads. A function body compiles at the first call of the function, in
//! any instance and thread of the module.

use std::collections::HashMap;
use std::ops::Range;
use std::sync::{Arc, OnceLock};

use crate::code::Code;
use crate::const_expr::{self, ConstExpr, ConstOp};
use crate::error::{LinkError, ModuleError, Result, fail};
use crate::reader::Reader;
use crate::types::{ExternKind, FuncType, GlobalType, ImportType, Limits, TableType, ValType};
use crate::validate;
use crate::walk;

/// The limits of the JavaScript API (its section "Implementation-defined
/// Limits", <https://webassembly.github.io/spec/js-api/#limits>).
const MAX_ITEMS: u32 = 1_000_000;
const MAX_PARAMS: u32 = 1_000;
const MAX_RESULTS: u32 = 1_000;
const MAX_TABLES: u32 = 100_000;
const MAX_DATA_SEGMENTS: u32 = 100_000;
pub(crate) const MAX_BODY: u32 = 7_654_321;
/// The most elements of a table.
pub const MAX_TABLE_SIZE: u32 = 10_000_000;
/// The most pages of a memory that a type can name.
pub const MAX_PAGES: u32 = 65_536;
/// The bytes of a page.
pub const PAGE: usize = 65_536;

/// An import.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Import {
    /// The name of the module.
    pub module: Box<str>,
    /// The name in the module.
    pub name: Box<str>,
    /// What is imported.
    pub ty: ImportType,
}

impl Import {
    /// The error of a value that does not fit the import, which is the import
    /// `index` of its module.
    pub fn error(&self, index: usize, text: &str) -> LinkError {
        LinkError::Import(format!(
            "Import #{index} \"{}\" \"{}\": {text}",
            self.module, self.name
        ))
    }
}

/// An export.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Export {
    /// The name.
    pub name: Box<str>,
    /// What is exported.
    pub kind: ExternKind,
    /// The index of the thing among those of its kind.
    pub index: u32,
}

/// A global of the module, not an imported one.
#[derive(Clone, Debug)]
pub(crate) struct Global {
    pub(crate) ty: GlobalType,
    /// `None` for an imported global.
    pub(crate) init: Option<ConstExpr>,
}

/// A table, with the expression for its elements.
#[derive(Clone, Debug)]
pub(crate) struct Table {
    pub(crate) ty: TableType,
    pub(crate) init: Option<ConstExpr>,
}

/// Where a segment goes.
#[derive(Clone, Debug)]
pub(crate) enum SegmentMode {
    /// To a table or memory when the module is instantiated.
    Active { index: u32, offset: ConstExpr },
    /// Nowhere: an instruction copies it.
    Passive,
    /// Nowhere: it only declares functions for `ref.func`.
    Declared,
}

/// The function index that stands for null in [`Elements::Functions`].
pub(crate) const NULL_FUNCTION: u32 = u32::MAX;

/// The elements of a segment.
#[derive(Clone, Debug)]
pub(crate) enum Elements {
    Functions(Vec<u32>),
    Expressions(Vec<ConstExpr>),
}

impl Elements {
    pub(crate) fn len(&self) -> usize {
        match self {
            Elements::Functions(functions) => functions.len(),
            Elements::Expressions(expressions) => expressions.len(),
        }
    }
}

/// An element segment.
#[derive(Clone, Debug)]
pub(crate) struct ElemSegment {
    pub(crate) ty: ValType,
    pub(crate) mode: SegmentMode,
    pub(crate) elements: Elements,
}

/// A data segment.
#[derive(Clone, Debug)]
pub(crate) struct DataSegment {
    pub(crate) mode: SegmentMode,
    /// The bytes, as a range of the module's bytes.
    pub(crate) bytes: Range<usize>,
}

/// The message for a byte that is missing.
const END: &str = "expected 1 bytes, fell off end";

/// A decoded and valid module.
#[derive(Debug, Default)]
pub struct Module {
    pub(crate) bytes: Vec<u8>,
    pub(crate) types: Vec<FuncType>,
    imports: Vec<Import>,
    /// The types of the functions, the imported ones first.
    pub(crate) functions: Vec<u32>,
    pub(crate) imported_functions: u32,
    pub(crate) tables: Vec<Table>,
    pub(crate) imported_tables: u32,
    pub(crate) memories: Vec<Limits>,
    pub(crate) imported_memories: u32,
    pub(crate) globals: Vec<Global>,
    pub(crate) imported_globals: u32,
    /// The types of the tags, the imported ones first.
    pub(crate) tags: Vec<u32>,
    pub(crate) imported_tags: u32,
    exports: Vec<Export>,
    pub(crate) start: Option<u32>,
    pub(crate) elements: Vec<ElemSegment>,
    pub(crate) data: Vec<DataSegment>,
    pub(crate) data_count: Option<u32>,
    /// The bodies of the functions that are not imported: ranges of
    /// `bytes`.
    pub(crate) bodies: Vec<Range<usize>>,
    /// The code of the bodies, made at the first call.
    pub(crate) code: Vec<OnceLock<std::result::Result<Code, &'static str>>>,
    customs: Vec<(Box<str>, Range<usize>)>,
    /// The functions that `ref.func` in a body may name.
    declared: Vec<bool>,
}

/// The name of a section in the messages.
fn section_name(id: u8) -> &'static str {
    match id {
        0 => "Unknown",
        1 => "Type",
        2 => "Import",
        3 => "Function",
        4 => "Table",
        5 => "Memory",
        6 => "Global",
        7 => "Export",
        8 => "Start",
        9 => "Element",
        10 => "Code",
        11 => "Data",
        12 => "DataCount",
        _ => "Tag",
    }
}

/// The place of a section in the order of the sections.
fn section_order(id: u8) -> u8 {
    match id {
        1..=5 => id,
        13 => 6,
        6..=9 => id + 1,
        12 => 11,
        10 => 12,
        _ => 13,
    }
}

impl Module {
    /// Decodes and validates a module (`WebAssembly.compile`, "compile a
    /// WebAssembly module"). A large module validates its functions on
    /// several threads.
    pub fn new(bytes: Vec<u8>) -> std::result::Result<Arc<Module>, ModuleError> {
        let mut module = Module::default();
        module.decode(&bytes).map_err(|error| *error)?;
        validate::bodies(&module, &bytes).map_err(|error| *error)?;
        module.bytes = bytes;
        Ok(Arc::new(module))
    }

    /// The imports in their order.
    pub fn imports(&self) -> &[Import] {
        &self.imports
    }

    /// The exports in their order.
    pub fn exports(&self) -> &[Export] {
        &self.exports
    }

    /// The bytes of the module.
    pub fn bytes(&self) -> &[u8] {
        &self.bytes
    }

    /// The contents of the custom sections with this name.
    pub fn custom_sections<'a>(&'a self, name: &'a str) -> impl Iterator<Item = &'a [u8]> + 'a {
        self.customs
            .iter()
            .filter(move |(own, _)| &**own == name)
            .map(|(_, range)| self.bytes.get(range.clone()).unwrap_or_default())
    }

    /// The function type with an index.
    pub fn ty(&self, index: u32) -> Option<&FuncType> {
        self.types.get(index as usize)
    }

    /// The type of a function.
    pub(crate) fn function_type(&self, index: u32) -> Option<&FuncType> {
        self.ty(*self.functions.get(index as usize)?)
    }

    /// The type of a tag.
    pub(crate) fn tag_type(&self, index: u32) -> Option<&FuncType> {
        self.ty(*self.tags.get(index as usize)?)
    }

    /// Whether `ref.func` may name the function in a body.
    pub(crate) fn is_declared(&self, index: u32) -> bool {
        self.declared.get(index as usize).copied().unwrap_or(false)
    }

    /// Lets `ref.func` in a body name the function.
    pub(crate) fn declare(&mut self, index: u32) {
        let index = index as usize;
        if index < self.functions.len() {
            if self.declared.len() < self.functions.len() {
                self.declared.resize(self.functions.len(), false);
            }
            if let Some(flag) = self.declared.get_mut(index) {
                *flag = true;
            }
        }
    }

    /// The code of the function `index` without the imported ones, which the
    /// first call compiles.
    #[inline]
    pub(crate) fn code(&self, index: u32) -> std::result::Result<&Code, &'static str> {
        let cell = self.code.get(index as usize).ok_or("no function")?;
        cell.get_or_init(|| walk::compile(self, index as usize))
            .as_ref()
            .map_err(|message| *message)
    }

    fn decode(&mut self, bytes: &[u8]) -> Result<()> {
        let mut reader = Reader::new(bytes, 0, bytes.len());
        let magic: [u8; 4] = reader.array()?;
        if magic != *b"\0asm" {
            return fail(
                0,
                format!("expected magic word 00 61 73 6d, found {}", hex(magic)),
            );
        }
        let version: [u8; 4] = reader.array()?;
        if version != [1, 0, 0, 0] {
            return fail(
                4,
                format!("expected version 01 00 00 00, found {}", hex(version)),
            );
        }
        let mut last = 0;
        while !reader.at_end() {
            let start = reader.pos();
            let id = reader.u8("section kind")?;
            let length = reader.u32("section length")? as usize;
            let body = reader.pos();
            if id > 13 {
                return fail(body, format!("unknown section code #0x{id:02x}"));
            }
            if length > reader.remaining() {
                return fail(
                    start,
                    format!(
                        "section (code {id}, \"{}\") extends past end of the module (length {length}, remaining bytes {})",
                        section_name(id),
                        reader.remaining()
                    ),
                );
            }
            let mut section = Reader::new(bytes, body, body + length);
            if id == 0 {
                self.custom(&mut section)?;
            } else {
                if section_order(id) <= last {
                    return fail(body, format!("unexpected section <{}>", section_name(id)));
                }
                last = section_order(id);
                self.section(id, &mut section)?;
                if !section.at_end() {
                    return fail(
                        section.pos(),
                        format!(
                            "section was shorter than expected size ({length} bytes expected, {} decoded)",
                            section.pos() - body
                        ),
                    );
                }
            }
            reader.seek(body + length);
        }
        self.finish(bytes.len())
    }

    /// The checks after the last section.
    fn finish(&mut self, end: usize) -> Result<()> {
        let functions = self.functions.len() - self.imported_functions as usize;
        if self.bodies.is_empty() && functions != 0 {
            return fail(
                end,
                format!("function count is {functions}, but code section is absent"),
            );
        }
        if let Some(count) = self.data_count
            && count as usize != self.data.len()
        {
            return fail(
                end,
                format!(
                    "data segments count {} mismatch ({count} expected)",
                    self.data.len()
                ),
            );
        }
        self.code.resize_with(self.bodies.len(), OnceLock::new);
        Ok(())
    }

    fn custom(&mut self, reader: &mut Reader<'_>) -> Result<()> {
        let name = reader.name("section name")?;
        self.customs.push((name.into(), reader.pos()..reader.end()));
        Ok(())
    }

    fn section(&mut self, id: u8, reader: &mut Reader<'_>) -> Result<()> {
        match id {
            1 => self.each(reader, "types", MAX_ITEMS, Module::type_item),
            2 => self.each(reader, "imports", MAX_ITEMS, Module::import_item),
            3 => self.each(reader, "functions", MAX_ITEMS, Module::function_item),
            4 => self.each(reader, "tables", MAX_TABLES, Module::table_item),
            5 => self.each(reader, "memories", MAX_ITEMS, |module, reader| {
                let limits = memory_type(reader)?;
                module.add_memory(limits, reader.pos())
            }),
            6 => self.each(reader, "globals", MAX_ITEMS, |module, reader| {
                let ty = Module::global_type(reader)?;
                let init = Some(const_expr::read(reader, module, ty.value)?);
                module.globals.push(Global { ty, init });
                Ok(())
            }),
            7 => self.exports_section(reader),
            8 => self.start_section(reader),
            9 => self.each(reader, "element segments", MAX_ITEMS, Module::element_item),
            10 => self.code_section(reader),
            11 => self.each(
                reader,
                "data segments",
                MAX_DATA_SEGMENTS,
                Module::data_item,
            ),
            12 => {
                self.data_count = Some(count(reader, "data segments", MAX_DATA_SEGMENTS)?);
                Ok(())
            }
            _ => self.each(reader, "tags", MAX_ITEMS, |module, reader| {
                let ty = module.tag_type_index(reader)?;
                module.tags.push(ty);
                Ok(())
            }),
        }
    }

    /// Reads a vector: a count and the items.
    fn each(
        &mut self,
        reader: &mut Reader<'_>,
        what: &str,
        limit: u32,
        item: impl Fn(&mut Module, &mut Reader<'_>) -> Result<()>,
    ) -> Result<()> {
        for _ in 0..count(reader, what, limit)? {
            item(self, reader)?;
        }
        Ok(())
    }

    fn type_item(&mut self, reader: &mut Reader<'_>) -> Result<()> {
        let at = reader.pos();
        let form = reader.u8("type kind")?;
        if form != 0x60 {
            return fail(at, format!("unknown type form: {form}"));
        }
        let mut list = |what: &str, limit: u32| -> Result<Arc<[ValType]>> {
            (0..count(reader, what, limit)?)
                .map(|_| value_type(reader))
                .collect()
        };
        let params = list("param count", MAX_PARAMS)?;
        let results = list("return count", MAX_RESULTS)?;
        self.types.push(FuncType { params, results });
        Ok(())
    }

    /// The index of a type that exists.
    fn type_index(&self, reader: &mut Reader<'_>) -> Result<u32> {
        let at = reader.pos();
        let index = reader.u32("signature index")?;
        if index as usize >= self.types.len() {
            return fail(
                at,
                format!("no signature at index {index} ({} types)", self.types.len()),
            );
        }
        Ok(index)
    }

    fn import_item(&mut self, reader: &mut Reader<'_>) -> Result<()> {
        let module = reader.name("module name")?;
        let name = reader.name("field name")?;
        let at = reader.pos();
        let ty = match reader.u8(END)? {
            0 => {
                let ty = self.type_index(reader)?;
                self.functions.push(ty);
                self.imported_functions += 1;
                ImportType::Function(ty)
            }
            1 => {
                let ty = Module::table_type(reader)?;
                self.tables.push(Table { ty, init: None });
                self.imported_tables += 1;
                ImportType::Table(ty)
            }
            2 => {
                let limits = memory_type(reader)?;
                self.add_memory(limits, reader.pos())?;
                self.imported_memories += 1;
                ImportType::Memory(limits)
            }
            3 => {
                let ty = Module::global_type(reader)?;
                self.globals.push(Global { ty, init: None });
                self.imported_globals += 1;
                ImportType::Global(ty)
            }
            4 => {
                let ty = self.tag_type_index(reader)?;
                self.tags.push(ty);
                self.imported_tags += 1;
                ImportType::Tag(ty)
            }
            kind => return fail(at, format!("unknown import kind 0x{kind:02x}")),
        };
        self.imports.push(Import {
            module: module.into(),
            name: name.into(),
            ty,
        });
        Ok(())
    }

    fn function_item(&mut self, reader: &mut Reader<'_>) -> Result<()> {
        let ty = self.type_index(reader)?;
        self.functions.push(ty);
        Ok(())
    }

    /// A reference type.
    pub(crate) fn ref_type(reader: &mut Reader<'_>, what: &str) -> Result<ValType> {
        let at = reader.pos();
        match value_type(reader)? {
            ty if ty.is_ref() => Ok(ty),
            _ => fail(
                at,
                format!("{what}: Unexpected type, expected reference type"),
            ),
        }
    }

    fn table_type(reader: &mut Reader<'_>) -> Result<TableType> {
        let at = reader.pos();
        let element = value_type(reader)?;
        if !element.is_ref() {
            return fail(at, "Only reference types can be used as table types");
        }
        let at = reader.pos();
        let flags = reader.u8(END)?;
        if flags > 1 {
            return fail(
                at,
                format!("invalid table elements limits flags 0x{flags:x}"),
            );
        }
        let at = reader.pos();
        let min = reader.u32("initial size")?;
        if min > MAX_TABLE_SIZE {
            return fail(
                at,
                format!(
                    "initial table size ({min} elements) is larger than implementation limit ({MAX_TABLE_SIZE} elements)"
                ),
            );
        }
        let max = maximum(reader, flags & 1 != 0, min, "table", "elements", None)?;
        Ok(TableType {
            element,
            limits: Limits { min, max },
        })
    }

    fn table_item(&mut self, reader: &mut Reader<'_>) -> Result<()> {
        let with_init = reader.peek() == Some(0x40);
        if with_init {
            reader.u8(END)?;
            let at = reader.pos();
            if reader.u8(END)? != 0 {
                return fail(at, "invalid table flags");
            }
        }
        let ty = Module::table_type(reader)?;
        let init = if with_init {
            Some(const_expr::read(reader, self, ty.element)?)
        } else {
            None
        };
        self.tables.push(Table { ty, init });
        Ok(())
    }

    fn add_memory(&mut self, limits: Limits, at: usize) -> Result<()> {
        if !self.memories.is_empty() {
            return fail(at, "multiple memories are not supported");
        }
        self.memories.push(limits);
        Ok(())
    }

    fn global_type(reader: &mut Reader<'_>) -> Result<GlobalType> {
        let value = value_type(reader)?;
        let at = reader.pos();
        let flags = reader.u8(END)?;
        if flags > 1 {
            return fail(at, format!("invalid global flags 0x{flags:x}"));
        }
        Ok(GlobalType {
            value,
            mutable: flags == 1,
        })
    }

    /// The type of a tag: a function type without results.
    fn tag_type_index(&self, reader: &mut Reader<'_>) -> Result<u32> {
        let at = reader.pos();
        let attribute = reader.u8("reached end while decoding exception attribute")?;
        if attribute != 0 {
            return fail(at, format!("exception attribute {attribute} not supported"));
        }
        let at = reader.pos();
        let index = self.type_index(reader)?;
        if self.ty(index).is_some_and(|ty| !ty.results.is_empty()) {
            return fail(at, format!("tag signature {index} has non-void return"));
        }
        Ok(index)
    }

    fn exports_section(&mut self, reader: &mut Reader<'_>) -> Result<()> {
        let total = count(reader, "exports", MAX_ITEMS)?;
        let mut seen: HashMap<Box<str>, u32> = HashMap::new();
        for number in 0..total {
            let name: Box<str> = reader.name("field name")?.into();
            let at = reader.pos();
            let kind = match reader.u8(END)? {
                0 => ExternKind::Function,
                1 => ExternKind::Table,
                2 => ExternKind::Memory,
                3 => ExternKind::Global,
                4 => ExternKind::Tag,
                kind => return fail(at, format!("invalid export kind 0x{kind:02x}")),
            };
            let at = reader.pos();
            let index = reader.u32("item index")?;
            let limit = match kind {
                ExternKind::Function => self.functions.len(),
                ExternKind::Table => self.tables.len(),
                ExternKind::Memory => self.memories.len(),
                ExternKind::Global => self.globals.len(),
                ExternKind::Tag => self.tags.len(),
            };
            if index as usize >= limit {
                return fail(
                    at,
                    format!(
                        "{} index {index} out of bounds ({limit} entries)",
                        kind.name()
                    ),
                );
            }
            if kind == ExternKind::Function {
                self.declare(index);
            }
            if let Some(first) = seen.insert(name.clone(), number) {
                let other = self.exports.get(first as usize);
                return fail(
                    reader.pos(),
                    format!(
                        "Duplicate export name '{name}' for {} {} and {} {index}",
                        other.map_or("", |export| export.kind.name()),
                        other.map_or(0, |export| export.index),
                        kind.name()
                    ),
                );
            }
            self.exports.push(Export { name, kind, index });
        }
        Ok(())
    }

    fn start_section(&mut self, reader: &mut Reader<'_>) -> Result<()> {
        let at = reader.pos();
        let index = reader.u32("start index")?;
        let Some(ty) = self.function_type(index) else {
            return fail(
                at,
                format!(
                    "function index {index} out of bounds ({} entries)",
                    self.functions.len()
                ),
            );
        };
        if !ty.params.is_empty() || !ty.results.is_empty() {
            return fail(
                at,
                "invalid start function: non-zero parameter or return count",
            );
        }
        self.start = Some(index);
        Ok(())
    }

    fn element_item(&mut self, reader: &mut Reader<'_>) -> Result<()> {
        let at = reader.pos();
        let flags = reader.u32("flag")?;
        if flags > 7 {
            return fail(at, format!("illegal flag value {flags}"));
        }
        let (passive, explicit, expressions) = (flags & 1 != 0, flags & 2 != 0, flags & 4 != 0);
        let mode = if passive {
            if explicit {
                SegmentMode::Declared
            } else {
                SegmentMode::Passive
            }
        } else {
            let at = reader.pos();
            let index = if explicit {
                reader.u32("table index")?
            } else {
                0
            };
            if index as usize >= self.tables.len() {
                let kind = if explicit { "table" } else { "implicit table" };
                return fail(at, format!("out of bounds {kind} index {index}"));
            }
            SegmentMode::Active {
                index,
                offset: const_expr::read(reader, self, ValType::I32)?,
            }
        };
        let ty = if passive || explicit {
            if expressions {
                Module::ref_type(reader, "element segment")?
            } else {
                let at = reader.pos();
                if reader.u8(END)? != 0 {
                    return fail(at, "illegal element kind. Must be 0x00");
                }
                ValType::FuncRef
            }
        } else {
            ValType::FuncRef
        };
        if let SegmentMode::Active { index, .. } = &mode {
            let table = self
                .tables
                .get(*index as usize)
                .map(|table| table.ty.element);
            if table != Some(ty) {
                return fail(
                    at,
                    format!(
                        "Element segment of type {ty} is not a subtype of referenced table {index}"
                    ),
                );
            }
        }
        let elements = self.elements_of(reader, ty, expressions)?;
        self.elements.push(ElemSegment { ty, mode, elements });
        Ok(())
    }

    fn elements_of(
        &mut self,
        reader: &mut Reader<'_>,
        ty: ValType,
        expressions: bool,
    ) -> Result<Elements> {
        let total = count(reader, "number of elements", MAX_TABLE_SIZE)?;
        let mut functions: Vec<u32> = Vec::new();
        let mut list: Vec<ConstExpr> = Vec::new();
        for _ in 0..total {
            if !expressions {
                let at = reader.pos();
                let index = reader.u32("function index")?;
                if index as usize >= self.functions.len() {
                    return fail(
                        at,
                        format!(
                            "function index {index} out of bounds ({} entries)",
                            self.functions.len()
                        ),
                    );
                }
                self.declare(index);
                functions.push(index);
                continue;
            }
            // Functions and nulls stay a short list as long as nothing else
            // comes.
            match const_expr::read(reader, self, ty)? {
                ConstExpr::One(ConstOp::RefFunc(index)) if list.is_empty() => functions.push(index),
                ConstExpr::One(ConstOp::Value(_)) if list.is_empty() => {
                    functions.push(NULL_FUNCTION);
                }
                other => {
                    if list.is_empty() {
                        list = functions.drain(..).map(expression_of).collect();
                    }
                    list.push(other);
                }
            }
        }
        Ok(if list.is_empty() {
            Elements::Functions(functions)
        } else {
            Elements::Expressions(list)
        })
    }

    fn code_section(&mut self, reader: &mut Reader<'_>) -> Result<()> {
        let at = reader.pos();
        let total = count(reader, "functions", MAX_ITEMS)?;
        let expected = self.functions.len() - self.imported_functions as usize;
        if total as usize != expected {
            return fail(
                at,
                format!("function body count {total} mismatch ({expected} expected)"),
            );
        }
        for _ in 0..total {
            let at = reader.pos();
            let size = reader.u32("body size")?;
            if size > MAX_BODY {
                return fail(
                    at,
                    format!("size {size} > maximum function size {MAX_BODY}"),
                );
            }
            let start = reader.pos();
            reader.take(size as usize)?;
            self.bodies.push(start..start + size as usize);
        }
        Ok(())
    }

    fn data_item(&mut self, reader: &mut Reader<'_>) -> Result<()> {
        let at = reader.pos();
        let flag = reader.u32("flag")?;
        let mode = match flag {
            1 => SegmentMode::Passive,
            0 | 2 => {
                let index = if flag == 2 {
                    reader.u32("memory index")?
                } else {
                    0
                };
                if index as usize >= self.memories.len() {
                    return fail(
                        at,
                        format!(
                            "invalid memory index {index} for data section (having {} memories)",
                            self.memories.len()
                        ),
                    );
                }
                SegmentMode::Active {
                    index,
                    offset: const_expr::read(reader, self, ValType::I32)?,
                }
            }
            _ => return fail(at, format!("illegal flag value {flag}")),
        };
        let length = reader.u32("source size")? as usize;
        let start = reader.pos();
        reader.take(length)?;
        self.data.push(DataSegment {
            mode,
            bytes: start..start + length,
        });
        Ok(())
    }
}

/// The expression of an entry of [`Elements::Functions`].
fn expression_of(function: u32) -> ConstExpr {
    ConstExpr::One(if function == NULL_FUNCTION {
        ConstOp::Value(crate::code::NULL)
    } else {
        ConstOp::RefFunc(function)
    })
}

/// A count of items, each of which takes at least one byte.
fn count(reader: &mut Reader<'_>, what: &str, limit: u32) -> Result<u32> {
    let at = reader.pos();
    let count = reader.u32(what)?;
    if count > limit {
        return fail(
            at,
            format!("{what} of {count} exceeds internal limit of {limit}"),
        );
    }
    Ok(count)
}

/// A value type.
pub(crate) fn value_type(reader: &mut Reader<'_>) -> Result<ValType> {
    let at = reader.pos();
    Ok(match reader.u8("value type opcode")? {
        0x7F => ValType::I32,
        0x7E => ValType::I64,
        0x7D => ValType::F32,
        0x7C => ValType::F64,
        0x7B => ValType::V128,
        0x70 => ValType::FuncRef,
        0x6F => ValType::ExternRef,
        0x69 => ValType::ExnRef,
        other => return fail(at, format!("invalid value type 0x{other:x}")),
    })
}

/// The maximum of limits.
fn maximum(
    reader: &mut Reader<'_>,
    present: bool,
    min: u32,
    what: &str,
    unit: &str,
    limit: Option<u32>,
) -> Result<Option<u32>> {
    if !present {
        return Ok(None);
    }
    let at = reader.pos();
    let max = reader.u32("maximum size")?;
    if let Some(limit) = limit
        && max > limit
    {
        return fail(
            at,
            format!(
                "maximum {what} size ({max} {unit}) is larger than implementation limit ({limit} {unit})"
            ),
        );
    }
    if max < min {
        return fail(
            at,
            format!("maximum {what} size ({max} {unit}) is less than initial ({min} {unit})"),
        );
    }
    Ok(Some(max))
}

fn memory_type(reader: &mut Reader<'_>) -> Result<Limits> {
    let at = reader.pos();
    let flags = reader.u8(END)?;
    match flags {
        0 | 1 => {}
        2 => return fail(at, "shared memory must have a maximum defined"),
        3 => return fail(at, "shared memories are not supported"),
        4..=7 => return fail(at, "memories with 64-bit addresses are not supported"),
        _ => return fail(at, format!("invalid memory limits flags 0x{flags:x}")),
    }
    let at = reader.pos();
    let min = reader.u32("initial size")?;
    if min > MAX_PAGES {
        return fail(
            at,
            format!(
                "initial memory size ({min} pages) is larger than implementation limit ({MAX_PAGES} pages)"
            ),
        );
    }
    let max = maximum(reader, flags == 1, min, "memory", "pages", Some(MAX_PAGES))?;
    Ok(Limits { min, max })
}

fn hex(bytes: [u8; 4]) -> String {
    let [a, b, c, d] = bytes;
    format!("{a:02x} {b:02x} {c:02x} {d:02x}")
}
