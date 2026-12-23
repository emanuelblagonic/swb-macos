//! The store (core specification section 4.2.3,
//! <https://webassembly.github.io/spec/core/exec/runtime.html#store>): the
//! instances, functions, tables, memories, globals, tags and exceptions of
//! one JavaScript runtime.
//!
//! Things are named by numbers, and the store owns them. They live as long as
//! the collector of the host reaches them (ADR 0170 section 5):
//! [`Store::begin_marking`] starts an epoch, [`Store::mark`] marks a thing and
//! all that it refers to, and [`Store::sweep`] frees the rest.
//!
//! The bytes of a memory can be away: while scripts run, the `ArrayBuffer`
//! that shows the memory holds them ([`Store::take_bytes`],
//! [`Store::put_bytes`]), and code that needs them stops with
//! [`Outcome::Memory`](crate::Outcome::Memory).

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;

use crate::arena::Arena;
use crate::budget::{Budget, Reservation};
use crate::code::NULL;
use crate::const_expr::{Cell as GlobalValue, ConstContext, ConstExpr};
use crate::error::{LinkError, Trap};
use crate::exec::Frame;
use crate::module::{Elements, Export, MAX_TABLE_SIZE, Module, NULL_FUNCTION, PAGE, SegmentMode};
use crate::reference::Reference;
use crate::types::{ExternKind, FuncType, GlobalType, ImportType, Limits, TableType, ValType};

/// The most pages of a memory: 1 GiB. A module can name a larger maximum; the
/// growth to it fails, as when the memory is not available.
pub const MAX_MEMORY_PAGES: u32 = 16_384;

/// A thing of the store.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Entity {
    /// An instance.
    Instance(u32),
    /// A function, a value of the host or an exception.
    Reference(Reference),
    /// A table.
    Table(u32),
    /// A memory.
    Memory(u32),
    /// A global.
    Global(u32),
    /// A tag.
    Tag(u32),
}

/// An instance of a module.
#[derive(Debug)]
pub(crate) struct Instance {
    pub(crate) module: Arc<Module>,
    /// The number of each type of the module in the list of the store.
    pub(crate) types: Box<[u32]>,
    /// The imported functions.
    pub(crate) functions: Box<[u64]>,
    pub(crate) tables: Box<[u32]>,
    pub(crate) memory: Option<u32>,
    pub(crate) globals: Box<[u32]>,
    pub(crate) tags: Box<[u32]>,
    pub(crate) dropped_data: Box<[Cell<bool>]>,
    pub(crate) dropped_elements: Box<[Cell<bool>]>,
    /// The values of the element segments that are expressions.
    pub(crate) element_values: HashMap<u32, Box<[u64]>>,
    _reservation: Option<Reservation>,
}

impl Instance {
    /// The number of the type of a function of the module.
    #[inline]
    pub(crate) fn type_of(&self, function: u32) -> Option<u32> {
        let ty = *self.module.functions.get(function as usize)?;
        self.types.get(ty as usize).copied()
    }
}

/// A memory.
#[derive(Debug)]
pub(crate) struct Memory {
    pub(crate) bytes: Vec<u8>,
    /// The bytes are in the `ArrayBuffer` of the host.
    pub(crate) away: bool,
    /// `memory.grow` ran: the `ArrayBuffer` that showed the memory is
    /// detached.
    pub(crate) grown: bool,
    pub(crate) pages: u32,
    pub(crate) max: Option<u32>,
    reservation: Rc<Reservation>,
}

impl Memory {
    /// `memory.grow` (core specification section 4.5.3.9): the old size in
    /// pages, or `None` when the memory cannot grow. The bytes are here.
    pub(crate) fn grow(&mut self, pages: u32) -> Option<u32> {
        let old = self.pages;
        let limit = self.max.unwrap_or(MAX_MEMORY_PAGES).min(MAX_MEMORY_PAGES);
        let new = old
            .checked_add(pages)
            .filter(|&new| new <= limit.max(old))?;
        if new != old {
            let length = new as usize * PAGE;
            if !self.reservation.grow(length) {
                return None;
            }
            if length > self.bytes.capacity() {
                // Room for more, so that a loop that grows by one page is not
                // quadratic. The room is not touched.
                let room = (length + self.bytes.len() / 2).min(limit as usize * PAGE);
                let more = room.max(length) - self.bytes.len();
                if self.bytes.try_reserve_exact(more).is_err()
                    && self
                        .bytes
                        .try_reserve_exact(length - self.bytes.len())
                        .is_err()
                {
                    return None;
                }
            }
            self.bytes.resize(length, 0);
            self.pages = new;
        }
        self.grown = true;
        Some(old)
    }
}

/// A table.
#[derive(Debug)]
pub(crate) struct Table {
    pub(crate) elements: Vec<u64>,
    pub(crate) ty: ValType,
    pub(crate) max: Option<u32>,
    reservation: Reservation,
}

impl Table {
    /// `table.grow`: the old size, or `None`.
    pub(crate) fn grow(&mut self, count: u32, value: u64) -> Option<u32> {
        let old = self.elements.len() as u32;
        let limit = self.max.unwrap_or(MAX_TABLE_SIZE).min(MAX_TABLE_SIZE);
        let new = old.checked_add(count).filter(|&new| new <= limit)?;
        if !self.reservation.grow(new as usize * size_of::<u64>())
            || self.elements.try_reserve(count as usize).is_err()
        {
            return None;
        }
        self.elements.resize(new as usize, value);
        Some(old)
    }
}

/// A global.
#[derive(Debug)]
pub(crate) struct Global {
    pub(crate) value: GlobalValue,
    ty: GlobalType,
}

/// A function of the host.
#[derive(Debug)]
pub(crate) struct HostFunction {
    /// The number of the type.
    pub(crate) ty: u32,
    /// The callable value, in the host's list.
    callee: u32,
}

/// An exception.
#[derive(Debug)]
pub(crate) struct Exception {
    pub(crate) tag: u32,
    /// The slots of the values.
    pub(crate) values: Box<[u64]>,
}

/// The bytes that an exception with these many slots counts in the budget.
fn exception_bytes(slots: usize) -> usize {
    64 + 8 * slots
}

/// What the host holds while scripts can run.
#[derive(Clone, Copy, Debug)]
enum Held {
    /// The value of a slot.
    Slot(u64),
    Entity(Entity),
}

/// The types of the functions of all modules, each once.
#[derive(Debug, Default)]
struct Types {
    list: Vec<FuncType>,
    numbers: HashMap<FuncType, u32>,
}

impl Types {
    fn number(&mut self, ty: &FuncType) -> u32 {
        if let Some(&number) = self.numbers.get(ty) {
            return number;
        }
        let number = self.list.len() as u32;
        self.list.push(ty.clone());
        self.numbers.insert(ty.clone(), number);
        number
    }
}

/// The marks of the collector.
#[derive(Debug, Default)]
struct Marking {
    epoch: Cell<u32>,
    /// The things that are marked and whose references are not.
    work: RefCell<Vec<Entity>>,
    /// The epoch of the last sweep.
    swept: Cell<u32>,
}

/// The store.
#[derive(Debug)]
pub struct Store {
    pub(crate) instances: Arena<Instance>,
    pub(crate) memories: Arena<Memory>,
    pub(crate) tables: Arena<Table>,
    pub(crate) globals: Arena<Global>,
    /// The types of the tags.
    tags: Arena<FuncType>,
    pub(crate) hosts: Arena<HostFunction>,
    pub(crate) exceptions: Arena<Exception>,
    externs: Arena<()>,
    types: Types,
    /// The tag of the exceptions that scripts throw (`WebAssembly.JSTag`).
    js_tag: u32,
    budget: Budget,
    marking: Marking,
    held: Vec<Held>,
    /// The part of the budget for the exceptions, and the bytes of it that
    /// they use.
    exception_room: Reservation,
    exception_bytes: usize,
    /// The bytes of the exceptions since the last sweep.
    pub(crate) new_exception_bytes: usize,
    /// Whether an instruction waits for a collection to make its exception.
    pub(crate) starved: Cell<bool>,
    // The state of the running code (`exec.rs`).
    pub(crate) stack: Vec<u64>,
    pub(crate) frames: Vec<Frame>,
    /// The first free slot of the stack.
    pub(crate) top: usize,
    /// The steps until the next look at the clock.
    pub(crate) fuel: i64,
}

/// What the constant expressions of an instance read.
struct Context<'a> {
    globals: &'a Arena<Global>,
    numbers: &'a [u32],
    instance: u32,
    functions: &'a [u64],
}

impl ConstContext for Context<'_> {
    fn global(&self, index: u32) -> GlobalValue {
        self.numbers
            .get(index as usize)
            .and_then(|&number| self.globals.get(number))
            .map_or([NULL; 2], |global| global.value)
    }

    fn function(&self, index: u32) -> u64 {
        function_slot(self.instance, self.functions, index)
    }
}

/// The reference to a function of an instance with these imported functions.
#[inline]
pub(crate) fn function_slot(instance: u32, imported: &[u64], index: u32) -> u64 {
    match imported.get(index as usize) {
        Some(&slot) => slot,
        None => Reference::Function { instance, index }.slot(),
    }
}

/// Zero bytes, or `None` when they are not available. The system gives the
/// pages at their first use.
fn zeroed(length: usize) -> Option<Vec<u8>> {
    let mut probe: Vec<u8> = Vec::new();
    probe.try_reserve_exact(length).ok()?;
    drop(probe);
    Some(vec![0; length])
}

impl Store {
    /// An empty store whose memories and tables count in `budget`.
    pub fn new(budget: Budget) -> Store {
        let exception_room = budget.empty();
        let mut store = Store {
            instances: Arena::default(),
            memories: Arena::default(),
            tables: Arena::default(),
            globals: Arena::default(),
            tags: Arena::default(),
            hosts: Arena::default(),
            exceptions: Arena::default(),
            externs: Arena::default(),
            types: Types::default(),
            js_tag: 0,
            budget,
            marking: Marking::default(),
            held: Vec::new(),
            exception_room,
            exception_bytes: 0,
            new_exception_bytes: 0,
            starved: Cell::new(false),
            stack: Vec::new(),
            frames: Vec::new(),
            top: 0,
            fuel: crate::exec::FUEL,
        };
        store.js_tag = store.new_tag(&[ValType::ExternRef]);
        store
    }

    fn epoch(&self) -> u32 {
        self.marking.epoch.get()
    }

    // --- Memories ---

    /// A new memory; `None` when its size is over the limits or the memory is
    /// not available.
    pub fn new_memory(&mut self, limits: Limits) -> Option<u32> {
        if limits.min > MAX_MEMORY_PAGES {
            return None;
        }
        let length = limits.min as usize * PAGE;
        let reservation = Rc::new(self.budget.reserve(length)?);
        let memory = Memory {
            bytes: zeroed(length)?,
            away: false,
            grown: false,
            pages: limits.min,
            max: limits.max,
            reservation,
        };
        Some(self.memories.insert(memory, self.epoch()))
    }

    /// The size of a memory in pages and its declared maximum.
    pub fn memory_limits(&self, memory: u32) -> Option<Limits> {
        let memory = self.memories.get(memory)?;
        Some(Limits {
            min: memory.pages,
            max: memory.max,
        })
    }

    /// Takes the bytes of a memory out for the `ArrayBuffer` of the host, with
    /// the part of the budget that they use; `None` when they are away.
    pub fn take_bytes(&mut self, memory: u32) -> Option<(Vec<u8>, Rc<Reservation>)> {
        let memory = self.memories.get_mut(memory)?;
        if memory.away {
            return None;
        }
        memory.away = true;
        Some((
            std::mem::take(&mut memory.bytes),
            Rc::clone(&memory.reservation),
        ))
    }

    /// Returns the bytes of [`Store::take_bytes`].
    pub fn put_bytes(&mut self, memory: u32, bytes: Vec<u8>) {
        if let Some(memory) = self.memories.get_mut(memory) {
            memory.away = false;
            memory.bytes = bytes;
        }
    }

    /// Whether the memory grew since the last call: the `ArrayBuffer` that
    /// showed it is detached (JavaScript API, "refresh the memory buffer").
    pub fn take_grown(&mut self, memory: u32) -> bool {
        self.memories
            .get_mut(memory)
            .is_some_and(|memory| std::mem::take(&mut memory.grown))
    }

    /// Grows a memory whose bytes are here: the old size in pages, or `None`.
    pub fn grow_memory(&mut self, memory: u32, pages: u32) -> Option<u32> {
        let memory = self.memories.get_mut(memory)?;
        if memory.away {
            return None;
        }
        memory.grow(pages)
    }

    // --- Tables ---

    /// A new table filled with a slot value.
    pub fn new_table(&mut self, ty: TableType, value: u64) -> Option<u32> {
        let count = ty.limits.min;
        if count > MAX_TABLE_SIZE {
            return None;
        }
        let reservation = self.budget.reserve(count as usize * size_of::<u64>())?;
        let mut elements = Vec::new();
        elements.try_reserve_exact(count as usize).ok()?;
        elements.resize(count as usize, value);
        let table = Table {
            elements,
            ty: ty.element,
            max: ty.limits.max,
            reservation,
        };
        Some(self.tables.insert(table, self.epoch()))
    }

    /// The type of a table, with its size as the minimum.
    pub fn table_type(&self, table: u32) -> Option<TableType> {
        let table = self.tables.get(table)?;
        Some(TableType {
            element: table.ty,
            limits: Limits {
                min: table.elements.len() as u32,
                max: table.max,
            },
        })
    }

    /// The slot value of an element.
    pub fn table_get(&self, table: u32, index: u32) -> Option<u64> {
        self.tables
            .get(table)?
            .elements
            .get(index as usize)
            .copied()
    }

    /// Writes an element; false when the index is past the end.
    pub fn table_set(&mut self, table: u32, index: u32, value: u64) -> bool {
        let slot = self
            .tables
            .get_mut(table)
            .and_then(|table| table.elements.get_mut(index as usize));
        match slot {
            Some(slot) => {
                *slot = value;
                true
            }
            None => false,
        }
    }

    /// Grows a table: the old size, or `None`.
    pub fn table_grow(&mut self, table: u32, count: u32, value: u64) -> Option<u32> {
        self.tables.get_mut(table)?.grow(count, value)
    }

    // --- Globals, tags, functions, exceptions ---

    /// A new global with the slots of its value.
    pub fn new_global(&mut self, ty: GlobalType, value: [u64; 2]) -> u32 {
        self.globals.insert(Global { value, ty }, self.epoch())
    }

    /// The type and the slots of a global.
    pub fn global(&self, global: u32) -> Option<(GlobalType, [u64; 2])> {
        let global = self.globals.get(global)?;
        Some((global.ty, global.value))
    }

    /// Writes a global.
    pub fn set_global(&mut self, global: u32, value: [u64; 2]) {
        if let Some(global) = self.globals.get_mut(global) {
            global.value = value;
        }
    }

    /// A new tag for exceptions with values of these types.
    pub fn new_tag(&mut self, params: &[ValType]) -> u32 {
        self.tags.insert(FuncType::new(params, &[]), self.epoch())
    }

    /// The types of the values of the exceptions with a tag.
    pub fn tag_params(&self, tag: u32) -> &[ValType] {
        self.tags.get(tag).map_or(&[], |ty| &ty.params)
    }

    /// The tag of the exceptions that scripts throw, with one `externref`.
    pub fn js_tag(&self) -> u32 {
        self.js_tag
    }

    /// A new function of the host. `callee` is the number of its value in the
    /// host's list ([`Store::new_extern`]).
    pub fn new_host_function(&mut self, ty: &FuncType, callee: u32) -> Reference {
        let ty = self.types.number(ty);
        Reference::HostFunction(self.hosts.insert(HostFunction { ty, callee }, self.epoch()))
    }

    /// The number of the callable value of a function of the host.
    pub fn host_callee(&self, function: u32) -> Option<u32> {
        Some(self.hosts.get(function)?.callee)
    }

    /// The type of a function.
    pub fn function_type(&self, function: Reference) -> Option<&FuncType> {
        match function {
            Reference::Function { instance, index } => {
                self.instances.get(instance)?.module.function_type(index)
            }
            Reference::HostFunction(host) => self.types.list.get(self.hosts.get(host)?.ty as usize),
            Reference::Extern(_) | Reference::Exception(_) => None,
        }
    }

    /// A new exception with the slots of its values, or `None` when the budget
    /// has no room.
    pub fn new_exception(&mut self, tag: u32, values: &[u64]) -> Option<u32> {
        let bytes = exception_bytes(values.len());
        if !self.exception_room.grow(self.exception_bytes + bytes) {
            return None;
        }
        self.exception_bytes += bytes;
        self.new_exception_bytes += bytes;
        Some(self.exceptions.insert(
            Exception {
                tag,
                values: values.into(),
            },
            self.epoch(),
        ))
    }

    /// The tag and the slots of the values of an exception.
    pub fn exception(&self, exception: u32) -> Option<(u32, &[u64])> {
        let exception = self.exceptions.get(exception)?;
        Some((exception.tag, &exception.values))
    }

    /// A new number in the host's list of values (or one whose value died).
    pub fn new_extern(&mut self) -> u32 {
        self.externs.insert((), self.epoch())
    }

    // --- Instances ---

    /// Whether `value` fits the import `index` of `module` ("match" of the
    /// core specification section 3.4.12); the error says why not.
    pub fn check_import(
        &self,
        module: &Module,
        index: usize,
        value: Entity,
    ) -> Result<(), LinkError> {
        let Some(import) = module.imports().get(index) else {
            return Err(LinkError::Import("a value without an import".to_owned()));
        };
        if let (ImportType::Table(expected), Entity::Table(table)) = (import.ty, value)
            && let Some(found) = self.table_type(table)
        {
            check_table_limits(found.limits, expected.limits, index)?;
        }
        self.match_import(module, import.ty, value)
            .map_err(|text| import.error(index, &text))
    }

    /// [`Store::check_import`] without the name of the import and the limits
    /// of tables.
    fn match_import(&self, module: &Module, ty: ImportType, value: Entity) -> Result<(), String> {
        match (ty, value) {
            (ImportType::Function(ty), Entity::Reference(function)) => {
                if self.function_type(function) == module.ty(ty) {
                    Ok(())
                } else {
                    Err("imported function does not match the expected type".to_owned())
                }
            }
            (ImportType::Table(expected), Entity::Table(table)) => {
                if self.table_type(table).map(|ty| ty.element) == Some(expected.element) {
                    Ok(())
                } else {
                    Err("imported table does not match the expected type".to_owned())
                }
            }
            (ImportType::Memory(expected), Entity::Memory(memory)) => {
                match self.memory_limits(memory) {
                    Some(found) => check_memory_limits(found, expected),
                    None => Err("memory import must be a WebAssembly.Memory object".to_owned()),
                }
            }
            (ImportType::Global(expected), Entity::Global(global)) => {
                let found = self.global(global).map(|(ty, _)| ty);
                if found.map(|ty| ty.mutable) != Some(expected.mutable) {
                    Err("imported global does not match the expected mutability".to_owned())
                } else if found == Some(expected) {
                    Ok(())
                } else {
                    Err("imported global does not match the expected type".to_owned())
                }
            }
            (ImportType::Tag(ty), Entity::Tag(tag)) => {
                if Some(self.tag_params(tag)) == module.ty(ty).map(|ty| &*ty.params) {
                    Ok(())
                } else {
                    Err("imported tag does not match the expected type".to_owned())
                }
            }
            _ => Err("the import has another kind".to_owned()),
        }
    }

    /// Instantiates a module (core specification section 4.5.4) with one value
    /// for each import, which [`Store::check_import`] accepted. The caller
    /// calls the start function ([`Store::start_function`]). The bytes of an
    /// imported memory must be here.
    pub fn instantiate(
        &mut self,
        module: &Arc<Module>,
        imports: &[Entity],
    ) -> Result<u32, LinkError> {
        if imports.len() != module.imports().len() {
            return Err(LinkError::Import("an import without a value".to_owned()));
        }
        for (index, &value) in imports.iter().enumerate() {
            self.check_import(module, index, value)?;
        }
        let bytes = instance_bytes(module);
        let reservation = Some(
            self.budget
                .reserve(bytes)
                .ok_or(LinkError::Memory("Out of memory: instance"))?,
        );
        let types: Box<[u32]> = module
            .types
            .iter()
            .map(|ty| self.types.number(ty))
            .collect();
        let mut instance = Instance {
            module: Arc::clone(module),
            types,
            functions: Box::default(),
            tables: Box::default(),
            memory: None,
            globals: Box::default(),
            tags: Box::default(),
            dropped_data: vec![Cell::new(false); module.data.len()].into(),
            dropped_elements: vec![Cell::new(false); module.elements.len()].into(),
            element_values: HashMap::new(),
            _reservation: reservation,
        };
        let mut functions = Vec::new();
        let mut tables = Vec::new();
        let mut globals = Vec::new();
        let mut tags = Vec::new();
        for &value in imports {
            match value {
                Entity::Reference(function) => functions.push(function.slot()),
                Entity::Table(table) => tables.push(table),
                Entity::Memory(memory) => instance.memory = Some(memory),
                Entity::Global(global) => globals.push(global),
                Entity::Tag(tag) => tags.push(tag),
                Entity::Instance(_) => {}
            }
        }
        for &tag in module.tags.iter().skip(tags.len()) {
            let params = module.ty(tag).map_or(&[][..], |ty| &ty.params);
            tags.push(self.new_tag(params));
        }
        // The number of the instance, for the references to its functions; the
        // rest follows below. Nothing marks or sweeps before that.
        let number = self.instances.insert(instance, self.epoch());
        for global in module.globals.iter().skip(globals.len()) {
            let value = self.evaluate(number, &functions, &globals, global.init.as_ref());
            globals.push(self.new_global(global.ty, value));
        }
        for table in module.tables.iter().skip(tables.len()) {
            let [value, _] = self.evaluate(number, &functions, &globals, table.init.as_ref());
            let table = self
                .new_table(table.ty, value)
                .ok_or(LinkError::Memory("Out of memory: table"))?;
            tables.push(table);
        }
        if module.imported_memories == 0
            && let Some(&limits) = module.memories.first()
        {
            let memory = self.new_memory(limits).ok_or(LinkError::Memory(
                "Out of memory: Cannot allocate Wasm memory for new instance",
            ))?;
            if let Some(instance) = self.instances.get_mut(number) {
                instance.memory = Some(memory);
            }
        }
        let mut element_values = HashMap::new();
        for (index, segment) in module.elements.iter().enumerate() {
            if let Elements::Expressions(list) = &segment.elements {
                let values = list
                    .iter()
                    .map(|item| self.evaluate(number, &functions, &globals, Some(item))[0])
                    .collect();
                element_values.insert(index as u32, values);
            }
        }
        if let Some(instance) = self.instances.get_mut(number) {
            instance.functions = functions.into();
            instance.tables = tables.into();
            instance.globals = globals.into();
            instance.tags = tags.into();
            instance.element_values = element_values;
        }
        self.run_segments(module, number)?;
        Ok(number)
    }

    fn evaluate(
        &self,
        instance: u32,
        functions: &[u64],
        globals: &[u32],
        expression: Option<&ConstExpr>,
    ) -> GlobalValue {
        let context = Context {
            globals: &self.globals,
            numbers: globals,
            instance,
            functions,
        };
        expression.map_or([NULL; 2], |expression| expression.run(&context))
    }

    /// Copies the active segments to the tables and the memory.
    fn run_segments(&mut self, module: &Module, number: u32) -> Result<(), LinkError> {
        let offset_of = |store: &Store, offset: &ConstExpr| -> u32 {
            let Some(instance) = store.instances.get(number) else {
                return 0;
            };
            store.evaluate(number, &instance.functions, &instance.globals, Some(offset))[0] as u32
        };
        for (index, segment) in module.elements.iter().enumerate() {
            let (table, offset) = match &segment.mode {
                SegmentMode::Active { index, offset } => (*index, offset_of(self, offset)),
                SegmentMode::Declared => (0, 0),
                SegmentMode::Passive => continue,
            };
            let count = segment.elements.len() as u32;
            let done = if matches!(segment.mode, SegmentMode::Declared) {
                Ok(())
            } else {
                self.table_init(number, table, index as u32, [offset, 0, count])
            };
            if let Some(instance) = self.instances.get(number)
                && let Some(dropped) = instance.dropped_elements.get(index)
            {
                dropped.set(true);
            }
            if done.is_err() {
                return Err(LinkError::Segment(Trap::TableOutOfBounds.to_string()));
            }
        }
        for (index, segment) in module.data.iter().enumerate() {
            let SegmentMode::Active { offset, .. } = &segment.mode else {
                continue;
            };
            let offset = offset_of(self, offset);
            let bytes = module.bytes.get(segment.bytes.clone()).unwrap_or_default();
            let Some(instance) = self.instances.get(number) else {
                return Ok(());
            };
            if let Some(dropped) = instance.dropped_data.get(index) {
                dropped.set(true);
            }
            let memory = instance
                .memory
                .and_then(|memory| self.memories.get_mut(memory));
            let size = memory.as_ref().map_or(0, |memory| memory.bytes.len());
            let target = memory.and_then(|memory| {
                memory
                    .bytes
                    .get_mut(offset as usize..offset as usize + bytes.len())
            });
            match target {
                Some(target) => target.copy_from_slice(bytes),
                None => {
                    return Err(LinkError::Segment(format!(
                        "data segment {index} is out of bounds (offset {offset}, length {}, memory size {size})",
                        bytes.len()
                    )));
                }
            }
        }
        Ok(())
    }

    /// `table.init`: copies `count` elements from `source` on of a segment to
    /// `target`.
    pub(crate) fn table_init(
        &mut self,
        number: u32,
        table: u32,
        segment: u32,
        [target, source, count]: [u32; 3],
    ) -> Result<(), Trap> {
        let instance = self
            .instances
            .get(number)
            .ok_or(Trap::Internal("no instance"))?;
        let elements = instance
            .tables
            .get(table as usize)
            .and_then(|&table| self.tables.get_mut(table))
            .ok_or(Trap::Internal("no table"))?;
        let dropped = instance
            .dropped_elements
            .get(segment as usize)
            .is_none_or(Cell::get);
        let range = |start: u32| start as usize..start as usize + count as usize;
        let target = elements
            .elements
            .get_mut(range(target))
            .ok_or(Trap::TableOutOfBounds)?;
        let list = instance.module.elements.get(segment as usize);
        let list = list.filter(|_| !dropped).map(|segment| &segment.elements);
        match list {
            None if count == 0 && source == 0 => {}
            None => return Err(Trap::ElementSegmentOutOfBounds),
            Some(Elements::Functions(functions)) => {
                let source = functions
                    .get(range(source))
                    .ok_or(Trap::ElementSegmentOutOfBounds)?;
                for (slot, &function) in target.iter_mut().zip(source) {
                    *slot = if function == NULL_FUNCTION {
                        NULL
                    } else {
                        function_slot(number, &instance.functions, function)
                    };
                }
            }
            Some(Elements::Expressions(_)) => {
                let source = instance
                    .element_values
                    .get(&segment)
                    .and_then(|values| values.get(range(source)))
                    .ok_or(Trap::ElementSegmentOutOfBounds)?;
                target.copy_from_slice(source);
            }
        }
        Ok(())
    }

    /// The start function of an instance.
    pub fn start_function(&self, instance: u32) -> Option<Reference> {
        let start = self.instances.get(instance)?.module.start?;
        self.function(instance, start)
    }

    /// The function `index` of an instance.
    fn function(&self, number: u32, index: u32) -> Option<Reference> {
        let instance = self.instances.get(number)?;
        Reference::from_slot(function_slot(number, &instance.functions, index))
    }

    /// What an export of an instance is.
    pub fn export(&self, number: u32, export: &Export) -> Option<Entity> {
        let instance = self.instances.get(number)?;
        let index = export.index as usize;
        Some(match export.kind {
            ExternKind::Function => Entity::Reference(self.function(number, export.index)?),
            ExternKind::Table => Entity::Table(*instance.tables.get(index)?),
            ExternKind::Memory => Entity::Memory(instance.memory?),
            ExternKind::Global => Entity::Global(*instance.globals.get(index)?),
            ExternKind::Tag => Entity::Tag(*instance.tags.get(index)?),
        })
    }

    /// The memory of an instance.
    pub fn instance_memory(&self, instance: u32) -> Option<u32> {
        self.instances.get(instance)?.memory
    }

    // --- The collector ---

    /// Keeps a slot value alive until [`Store::release`] of the length that
    /// this returns: for a reference that is in no other place while scripts
    /// can run.
    pub fn hold(&mut self, slot: u64) -> usize {
        self.held.push(Held::Slot(slot));
        self.held.len() - 1
    }

    /// Holds a thing like [`Store::hold`].
    pub fn hold_entity(&mut self, entity: Entity) -> usize {
        self.held.push(Held::Entity(entity));
        self.held.len() - 1
    }

    /// Forgets the held values from `length` on.
    pub fn release(&mut self, length: usize) {
        self.held.truncate(length);
    }

    /// Starts a collection of the host: nothing is marked. Then marks what the
    /// running code and the held values refer to. `reached` gets each thing
    /// that is marked, once; the host marks its own objects for it.
    pub fn begin_marking(&self, reached: &mut dyn FnMut(Entity)) {
        self.marking.epoch.set(self.epoch().wrapping_add(1));
        self.marking.work.borrow_mut().clear();
        self.mark(Entity::Tag(self.js_tag), reached);
        for frame in &self.frames {
            self.mark(Entity::Instance(frame.instance), reached);
        }
        let used = self.stack.get(..self.top).unwrap_or(&self.stack);
        for &slot in used {
            self.mark_slot(slot, reached);
        }
        for &held in &self.held {
            match held {
                Held::Slot(slot) => self.mark_slot(slot, reached),
                Held::Entity(entity) => self.mark(entity, reached),
            }
        }
    }

    fn mark_slot(&self, slot: u64, reached: &mut dyn FnMut(Entity)) {
        if slot >> 63 != 0
            && let Some(reference) = Reference::from_slot(slot)
        {
            self.mark(Entity::Reference(reference), reached);
        }
    }

    /// Marks a thing and all that it refers to.
    pub fn mark(&self, entity: Entity, reached: &mut dyn FnMut(Entity)) {
        self.visit(entity, reached);
        loop {
            // The borrow ends before the visits, which add work.
            let next = self.marking.work.borrow_mut().pop();
            match next {
                Some(entity) => self.mark_children(entity, reached),
                None => return,
            }
        }
    }

    /// Marks a thing and puts it on the list of work.
    fn visit(&self, entity: Entity, reached: &mut dyn FnMut(Entity)) {
        let epoch = self.epoch();
        let new = match entity {
            Entity::Instance(index) => self.instances.mark(index, epoch),
            Entity::Table(index) => self.tables.mark(index, epoch),
            Entity::Memory(index) => self.memories.mark(index, epoch),
            Entity::Global(index) => self.globals.mark(index, epoch),
            Entity::Tag(index) => self.tags.mark(index, epoch),
            Entity::Reference(Reference::Function { instance, .. }) => {
                self.visit(Entity::Instance(instance), reached);
                return;
            }
            Entity::Reference(Reference::HostFunction(index)) => self.hosts.mark(index, epoch),
            Entity::Reference(Reference::Extern(index)) => self.externs.mark(index, epoch),
            Entity::Reference(Reference::Exception(index)) => self.exceptions.mark(index, epoch),
        };
        if new {
            reached(entity);
            self.marking.work.borrow_mut().push(entity);
        }
    }

    fn mark_children(&self, entity: Entity, reached: &mut dyn FnMut(Entity)) {
        let mut slots = |slots: &[u64]| {
            for &slot in slots {
                if let Some(reference) = Reference::from_slot(slot) {
                    self.visit(Entity::Reference(reference), reached);
                }
            }
        };
        match entity {
            Entity::Instance(index) => {
                let Some(instance) = self.instances.get(index) else {
                    return;
                };
                slots(&instance.functions);
                for values in instance.element_values.values() {
                    slots(values);
                }
                for &table in &instance.tables {
                    self.visit(Entity::Table(table), reached);
                }
                for &global in &instance.globals {
                    self.visit(Entity::Global(global), reached);
                }
                for &tag in &instance.tags {
                    self.visit(Entity::Tag(tag), reached);
                }
                if let Some(memory) = instance.memory {
                    self.visit(Entity::Memory(memory), reached);
                }
            }
            Entity::Table(index) => {
                if let Some(table) = self.tables.get(index) {
                    slots(&table.elements);
                }
            }
            Entity::Global(index) => {
                if let Some(global) = self.globals.get(index)
                    && global.ty.value.is_ref()
                {
                    slots(&global.value);
                }
            }
            Entity::Reference(Reference::HostFunction(index)) => {
                if let Some(host) = self.hosts.get(index) {
                    self.visit(Entity::Reference(Reference::Extern(host.callee)), reached);
                }
            }
            Entity::Reference(Reference::Exception(index)) => {
                if let Some(exception) = self.exceptions.get(index) {
                    slots(&exception.values);
                    self.visit(Entity::Tag(exception.tag), reached);
                }
            }
            Entity::Memory(_) | Entity::Tag(_) | Entity::Reference(_) => {}
        }
    }

    /// Frees the things that the last collection of the host did not reach, if
    /// one ran since the last sweep. `freed` gets each of them.
    pub fn sweep(&mut self, freed: &mut dyn FnMut(Entity)) {
        let epoch = self.epoch();
        if self.marking.swept.replace(epoch) == epoch {
            return;
        }
        self.instances
            .sweep(epoch, |index| freed(Entity::Instance(index)));
        self.tables
            .sweep(epoch, |index| freed(Entity::Table(index)));
        self.memories
            .sweep(epoch, |index| freed(Entity::Memory(index)));
        self.globals
            .sweep(epoch, |index| freed(Entity::Global(index)));
        self.tags.sweep(epoch, |index| freed(Entity::Tag(index)));
        self.hosts.sweep(epoch, |index| {
            freed(Entity::Reference(Reference::HostFunction(index)));
        });
        self.externs.sweep(epoch, |index| {
            freed(Entity::Reference(Reference::Extern(index)));
        });
        self.exceptions.sweep(epoch, |index| {
            freed(Entity::Reference(Reference::Exception(index)));
        });
        self.exception_bytes = self
            .exceptions
            .iter()
            .map(|exception| exception_bytes(exception.values.len()))
            .sum();
        self.exception_room.shrink(self.exception_bytes);
        self.new_exception_bytes = 0;
    }

    /// The number of instances, memories and values of the host, for tests.
    pub fn counts(&self) -> [usize; 3] {
        [
            self.instances.len(),
            self.memories.len(),
            self.externs.len(),
        ]
    }
}

/// The size of the lists of an instance.
fn instance_bytes(module: &Module) -> usize {
    256 + 4 * module.types.len()
        + 8 * module.imported_functions as usize
        + 48 * (module.globals.len() + module.tables.len() + module.tags.len())
        + module.data.len()
        + module.elements.len()
        + module
            .elements
            .iter()
            .map(|segment| match &segment.elements {
                Elements::Functions(_) => 0,
                Elements::Expressions(list) => 8 * list.len() + 64,
            })
            .sum::<usize>()
}

/// Whether a memory with the limits `found` fits an import of `expected`.
fn check_memory_limits(found: Limits, expected: Limits) -> Result<(), String> {
    if found.min < expected.min {
        return Err(format!(
            "memory import has {} pages which is smaller than the declared initial of {}",
            found.min, expected.min
        ));
    }
    match (found.max, expected.max) {
        (None, Some(max)) => Err(format!(
            "memory import has no maximum limit, expected at most {max}"
        )),
        (Some(found), Some(max)) if found > max => Err(format!(
            "memory import has a larger maximum size {found} than the module's declared maximum {max}"
        )),
        _ => Ok(()),
    }
}

/// [`check_memory_limits`] for the table that is the import `index`.
fn check_table_limits(found: Limits, expected: Limits, index: usize) -> Result<(), LinkError> {
    let error = |text: String| Err(LinkError::Import(format!("table import {index} {text}")));
    if found.min < expected.min {
        return error(format!(
            "is smaller than initial {}, got {}",
            expected.min, found.min
        ));
    }
    match (found.max, expected.max) {
        (None, Some(max)) => error(format!("has no maximum length; required: {max}")),
        (Some(found), Some(max)) if found > max => error(format!(
            "has a larger maximum size {found} than the module's declared maximum {max}"
        )),
        _ => Ok(()),
    }
}
