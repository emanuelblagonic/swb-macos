//! The execution of functions (core specification section 4,
//! <https://webassembly.github.io/spec/core/exec/index.html>), ADR 0170
//! section 3.
//!
//! The code runs in steps. [`Store::run`] returns to its caller, the driver,
//! when the function returns, traps or throws, and also when it needs
//! something that only the driver has: a call of a function of the host, the
//! bytes of a memory that are with the host, or a look at the clock. The
//! state is in the store (the value stack and the list of frames), so nothing
//! of the store is borrowed while scripts run, and scripts can call back into
//! the store.
//!
//! A call uses no stack of Rust. The arguments are in a row in the frame of
//! the caller; the frame of the callee begins at the first of them, and the
//! results replace them.

use crate::arena::Arena;
use crate::code::{Catch, Code, Instr, MemOp, NULL, Reg};
use crate::error::Trap;
use crate::numeric::{
    f32_max, f32_min, f64_max, f64_min, i32_sat_f32, i32_sat_f64, i32_trunc_f32, i32_trunc_f64,
    i64_sat_f32, i64_sat_f64, i64_trunc_f32, i64_trunc_f64, u32_sat_f32, u32_sat_f64,
    u32_trunc_f32, u32_trunc_f64, u64_sat_f32, u64_sat_f64, u64_trunc_f32, u64_trunc_f64,
};
use crate::reference::Reference;
use crate::simd;
use crate::store::{
    Exception, Global, HostFunction, Instance, Memory, Store, Table, function_slot,
};
use crate::types::slots_of;

/// The slots that a frame sees: any 16-bit register is in the window.
const WINDOW: usize = 1 << 16;
/// The slots of the value stack, without the window of the last frame.
const STACK: usize = 1 << 20;
/// The most nested calls.
const MAX_FRAMES: usize = 100_000;
/// The steps (about one for an instruction) between two looks at the clock.
pub(crate) const FUEL: i64 = 1 << 19;
/// The bytes of new exceptions after which the host should collect.
const EXCEPTIONS: usize = 8 << 20;

/// A function that waits for the end of a call, or that stopped.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Frame {
    pub(crate) instance: u32,
    /// The index of the function in the module without the imported ones.
    function: u32,
    /// The next instruction.
    pc: u32,
    /// The first slot of the frame.
    base: u32,
}

/// A call from the host that runs.
#[derive(Debug)]
#[must_use = "the call must end with `Store::end`"]
pub struct Activation {
    /// The frames below it.
    depth: usize,
    /// Its first slot: the arguments and then the results.
    base: usize,
    /// The first slot of the values that go between the code and the driver.
    exchange: usize,
    /// The number of a host function that is called directly.
    host: Option<u32>,
}

/// Why [`Store::run`] returned.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// The function returned; [`Store::values`] are its results.
    Done,
    /// The code calls a function of the host. [`Store::values`] are the
    /// arguments; [`Store::set_values`] takes the results, and then
    /// [`Store::run`] goes on.
    Host(u32),
    /// The code needs the bytes of the memory, which are away
    /// ([`Store::put_bytes`]).
    Memory(u32),
    /// The code has run for some time: the steps since the last look at the
    /// clock, about one for an instruction. [`Store::run`] goes on.
    Poll(u64),
    /// The code trapped.
    Trap(Trap),
    /// The code threw an exception that no handler caught.
    Exception(u32),
}

/// Why the inner loop stopped.
#[derive(Clone, Copy)]
enum Exit {
    /// The first function returned.
    Done,
    /// The state now names a function of another instance.
    Switch,
    /// A host function, with the slot of its arguments.
    Host(u32, usize),
    /// An access outside the bytes of the memory, by the instruction at the
    /// program counter.
    Bounds,
    Poll,
    Trap(Trap),
    /// An instruction that needs more than the inner loop has.
    Slow(Instr, u32),
}

/// What the inner loop uses of the store and the current instance.
struct Machine<'a> {
    instances: &'a Arena<Instance>,
    instance: &'a Instance,
    /// The bytes of the memory of the instance; empty while they are away.
    bytes: &'a mut [u8],
    /// The size of the memory in pages.
    pages: u32,
    hosts: &'a Arena<HostFunction>,
    globals: &'a mut Arena<Global>,
    tables: &'a mut Arena<Table>,
    stack: &'a mut [u64],
    frames: &'a mut Vec<Frame>,
    /// The frames below the activation.
    depth: usize,
    fuel: &'a mut i64,
}

impl Store {
    /// Starts a call of a function with the slots of its arguments. The caller
    /// must call [`Store::end`] with the result.
    pub fn begin(&mut self, function: Reference, arguments: &[u64]) -> Result<Activation, Trap> {
        if self.stack.is_empty() {
            self.stack = vec![0; STACK + WINDOW];
        }
        let base = self.top;
        if self.frames.len() >= MAX_FRAMES || base + arguments.len() > STACK {
            return Err(Trap::StackOverflow);
        }
        let mut activation = Activation {
            depth: self.frames.len(),
            base,
            exchange: base,
            host: None,
        };
        if let Some(slots) = self.stack.get_mut(base..base + arguments.len()) {
            slots.copy_from_slice(arguments);
        }
        self.top = base + arguments.len();
        match function {
            Reference::Function { instance, index } => {
                let module = &self
                    .instances
                    .get(instance)
                    .ok_or(Trap::Internal("no instance"))?
                    .module;
                let own = index.wrapping_sub(module.imported_functions);
                let code = module.code(own).map_err(Trap::Internal)?;
                self.fuel -= i64::from(code.cost);
                let (params, locals) = (code.params as usize, code.locals as usize);
                if let Some(slots) = self.stack.get_mut(base + params..base + locals) {
                    slots.fill(0);
                }
                self.frames.push(Frame {
                    instance,
                    function: own,
                    pc: 0,
                    base: base as u32,
                });
            }
            Reference::HostFunction(host) => activation.host = Some(host),
            Reference::Extern(_) | Reference::Exception(_) => {
                return Err(Trap::Internal("not a function"));
            }
        }
        Ok(activation)
    }

    /// Ends a call.
    pub fn end(&mut self, activation: &Activation) {
        self.frames.truncate(activation.depth);
        self.top = activation.base;
        self.starved.set(false);
    }

    /// The first `count` slots of the arguments or the results, which
    /// [`Outcome`] names.
    pub fn values(&self, activation: &Activation, count: usize) -> &[u64] {
        self.stack
            .get(activation.exchange..activation.exchange + count)
            .unwrap_or_default()
    }

    /// Writes the slots of the results of a host function.
    pub fn set_values(&mut self, activation: &Activation, values: &[u64]) {
        if let Some(slots) = self
            .stack
            .get_mut(activation.exchange..activation.exchange + values.len())
        {
            slots.copy_from_slice(values);
        }
    }

    /// Runs the code of a call until something happens. Other calls that
    /// began after it have ended.
    pub fn run(&mut self, activation: &mut Activation) -> Outcome {
        if let Some(host) = activation.host.take() {
            activation.exchange = activation.base;
            return Outcome::Host(host);
        }
        let Some(mut frame) = self.pop_frame(activation) else {
            // After a direct call of a host function.
            return Outcome::Done;
        };
        loop {
            let exit = self.interpret(activation.depth, &mut frame);
            match self.after(exit, activation, &mut frame) {
                Ok(()) => {}
                Err(outcome) => return outcome,
            }
        }
    }

    /// Throws an exception at the place where a call stopped: a host function
    /// threw it. Then runs the code on.
    pub fn throw(&mut self, activation: &mut Activation, exception: u32) -> Outcome {
        activation.host = None;
        let Some(mut frame) = self.pop_frame(activation) else {
            return Outcome::Exception(exception);
        };
        if !self.unwind(activation.depth, &mut frame, exception) {
            return Outcome::Exception(exception);
        }
        self.frames.push(frame);
        self.run(activation)
    }

    fn pop_frame(&mut self, activation: &Activation) -> Option<Frame> {
        if self.frames.len() > activation.depth {
            self.frames.pop()
        } else {
            None
        }
    }

    /// Does what the inner loop left over. `Err` returns to the driver.
    fn after(
        &mut self,
        exit: Exit,
        activation: &mut Activation,
        frame: &mut Frame,
    ) -> Result<(), Outcome> {
        match exit {
            Exit::Switch => Ok(()),
            Exit::Done => {
                activation.exchange = activation.base;
                Err(Outcome::Done)
            }
            Exit::Host(host, base) => {
                let count = self
                    .function_type(Reference::HostFunction(host))
                    .map_or(0, |ty| slots_of(&ty.params).max(slots_of(&ty.results)));
                self.stop(*frame);
                activation.exchange = base;
                self.top = base + count as usize;
                Err(Outcome::Host(host))
            }
            Exit::Bounds => {
                let memory = self.memory_of(frame);
                match memory {
                    Some(memory) if self.memories.get(memory).is_some_and(|it| it.away) => {
                        self.stop(*frame);
                        Err(Outcome::Memory(memory))
                    }
                    _ => Err(Outcome::Trap(Trap::MemoryOutOfBounds)),
                }
            }
            Exit::Poll => Err(self.poll(*frame)),
            Exit::Trap(trap) => Err(Outcome::Trap(trap)),
            Exit::Slow(instr, data) => {
                self.slow(instr, data, activation, frame)?;
                if self.fuel < 0 {
                    return Err(self.poll(*frame));
                }
                Ok(())
            }
        }
    }

    /// Stops for a look at the clock.
    fn poll(&mut self, frame: Frame) -> Outcome {
        let steps = (FUEL - self.fuel).max(0) as u64;
        self.fuel = FUEL;
        self.stop(frame);
        Outcome::Poll(steps)
    }

    /// Keeps the current frame for the next [`Store::run`].
    fn stop(&mut self, frame: Frame) {
        let registers = self
            .instances
            .get(frame.instance)
            .and_then(|instance| instance.module.code(frame.function).ok())
            .map_or(0, |code| code.registers);
        self.top = frame.base as usize + registers as usize;
        self.frames.push(frame);
    }

    fn memory_of(&self, frame: &Frame) -> Option<u32> {
        self.instances.get(frame.instance)?.memory
    }

    /// Runs the inner loop with the parts of the store that it needs.
    fn interpret(&mut self, depth: usize, frame: &mut Frame) -> Exit {
        let Some(instance) = self.instances.get(frame.instance) else {
            return Exit::Trap(Trap::Internal("no instance"));
        };
        let memory = instance
            .memory
            .and_then(|memory| self.memories.get_mut(memory));
        let (bytes, pages): (&mut [u8], u32) = match memory {
            Some(Memory { bytes, pages, .. }) => (bytes, *pages),
            None => (&mut [], 0),
        };
        Machine {
            instances: &self.instances,
            instance,
            bytes,
            pages,
            hosts: &self.hosts,
            globals: &mut self.globals,
            tables: &mut self.tables,
            stack: &mut self.stack,
            frames: &mut self.frames,
            depth,
            fuel: &mut self.fuel,
        }
        .run(frame)
    }

    /// A slot of the current frame.
    fn slot(&self, frame: &Frame, register: u32) -> u64 {
        let slot = frame.base as usize + register as usize;
        self.stack.get(slot).copied().unwrap_or_default()
    }

    fn set_slot(&mut self, frame: &Frame, register: u32, value: u64) {
        if let Some(slot) = self.stack.get_mut(frame.base as usize + register as usize) {
            *slot = value;
        }
    }

    /// The instructions that change the size of a memory or table, use a
    /// segment or throw. The program counter is after them.
    fn slow(
        &mut self,
        instr: Instr,
        data: u32,
        activation: &Activation,
        frame: &mut Frame,
    ) -> Result<(), Outcome> {
        let trap = |trap: Trap| Err(Outcome::Trap(trap));
        let row = |store: &Store, base: Reg| -> [u32; 3] {
            std::array::from_fn(|index| store.slot(frame, u32::from(base) + index as u32) as u32)
        };
        match instr {
            Instr::MemoryGrow(dst, pages) => {
                let pages = self.slot(frame, u32::from(pages)) as u32;
                let Some(memory) = self.memory_of(frame) else {
                    return trap(Trap::Internal("no memory"));
                };
                if self.memories.get(memory).is_some_and(|it| it.away) {
                    frame.pc -= 1;
                    self.stop(*frame);
                    return Err(Outcome::Memory(memory));
                }
                self.fuel -= i64::from(pages.min(1 << 14)) << 8;
                let old = self.grow_memory(memory, pages);
                self.set_slot(frame, u32::from(dst), u64::from(old.unwrap_or(u32::MAX)));
            }
            Instr::MemoryInit(base, segment) => {
                let args = row(self, base);
                let Some(memory) = self.memory_of(frame) else {
                    return trap(Trap::Internal("no memory"));
                };
                let Some(target) = self.memories.get_mut(memory) else {
                    return trap(Trap::Internal("no memory"));
                };
                if target.away {
                    frame.pc -= 1;
                    self.stop(*frame);
                    return Err(Outcome::Memory(memory));
                }
                self.fuel -= i64::from(args[2]) >> 4;
                let instance = self.instances.get(frame.instance);
                if let Err(error) = memory_init(instance, segment, &mut target.bytes, args) {
                    return trap(error);
                }
            }
            Instr::DataDrop(segment) | Instr::ElemDrop(segment) => {
                let Some(instance) = self.instances.get(frame.instance) else {
                    return trap(Trap::Internal("no instance"));
                };
                let list = if matches!(instr, Instr::DataDrop(_)) {
                    &instance.dropped_data
                } else {
                    &instance.dropped_elements
                };
                if let Some(dropped) = list.get(segment as usize) {
                    dropped.set(true);
                }
            }
            Instr::TableGrow(base, table) => {
                let value = self.slot(frame, u32::from(base));
                let count = self.slot(frame, u32::from(base) + 1) as u32;
                self.fuel -= i64::from(count) >> 2;
                let old = self
                    .table_of(frame, table)
                    .and_then(|table| self.table_grow(table, count, value));
                self.set_slot(frame, u32::from(base), u64::from(old.unwrap_or(u32::MAX)));
            }
            Instr::TableInit(base, segment) => {
                let args = row(self, base);
                self.fuel -= i64::from(args[2]) >> 2;
                if let Err(error) = self.table_init(frame.instance, data, segment, args) {
                    return trap(error);
                }
            }
            Instr::Throw(base, tag) => return self.throw_tag(base, tag, activation, frame),
            Instr::ThrowRef(register) => {
                let slot = self.slot(frame, u32::from(register));
                let Some(Reference::Exception(exception)) = Reference::from_slot(slot) else {
                    return trap(Trap::NullReference);
                };
                return self.unwind_from(activation, frame, exception);
            }
            _ => return trap(Trap::Internal("an instruction without a meaning")),
        }
        Ok(())
    }

    /// Throws an exception with the values from the register `base` on.
    fn throw_tag(
        &mut self,
        base: Reg,
        tag: u32,
        activation: &Activation,
        frame: &mut Frame,
    ) -> Result<(), Outcome> {
        let tag = self
            .instances
            .get(frame.instance)
            .and_then(|instance| instance.tags.get(tag as usize).copied());
        let Some(tag) = tag else {
            return Err(Outcome::Trap(Trap::Internal("no tag")));
        };
        let first = frame.base as usize + usize::from(base);
        let count = slots_of(self.tag_params(tag)) as usize;
        let values: Vec<u64> = self
            .stack
            .get(first..first + count)
            .unwrap_or_default()
            .to_vec();
        self.fuel -= count as i64;
        let Some(exception) = self.new_exception(tag, &values) else {
            if self.starved.replace(true) {
                self.starved.set(false);
                return Err(Outcome::Trap(Trap::OutOfMemory));
            }
            // Runs again after a collection of the host.
            frame.pc -= 1;
            return Err(self.poll(*frame));
        };
        self.starved.set(false);
        self.unwind_from(activation, frame, exception)
    }

    /// Goes to the handler of an exception that the current frame throws.
    fn unwind_from(
        &mut self,
        activation: &Activation,
        frame: &mut Frame,
        exception: u32,
    ) -> Result<(), Outcome> {
        self.fuel -= 64;
        if self.unwind(activation.depth, frame, exception) {
            Ok(())
        } else {
            Err(Outcome::Exception(exception))
        }
    }

    fn table_of(&self, frame: &Frame, index: u32) -> Option<u32> {
        let instance = self.instances.get(frame.instance)?;
        instance.tables.get(index as usize).copied()
    }

    /// Looks for a handler of an exception from the current frame down to the
    /// first of the activation. Then `frame` is where the code goes on.
    fn unwind(&mut self, depth: usize, frame: &mut Frame, exception: u32) -> bool {
        loop {
            self.fuel -= 8;
            if self.handle(frame, exception) {
                return true;
            }
            if self.frames.len() <= depth {
                return false;
            }
            match self.frames.pop() {
                Some(caller) => *frame = caller,
                None => return false,
            }
        }
    }

    /// Looks for a handler in the function of `frame`, whose program counter
    /// is after the instruction that threw.
    fn handle(&mut self, frame: &mut Frame, exception: u32) -> bool {
        let (Some(instance), Some(Exception { tag, values })) = (
            self.instances.get(frame.instance),
            self.exceptions.get(exception),
        ) else {
            return false;
        };
        let Ok(code) = instance.module.code(frame.function) else {
            return false;
        };
        self.fuel -= code.handlers.len() as i64 / 2;
        let at = frame.pc.saturating_sub(1);
        let mut nesting = u32::MAX;
        for handler in &code.handlers {
            if !(handler.start..handler.end).contains(&at) || handler.depth > nesting {
                continue;
            }
            let values: &[u64] = match handler.catch {
                Catch::Delegate(target) => {
                    nesting = target;
                    continue;
                }
                Catch::Tag(index) if instance.tags.get(index as usize) == Some(tag) => values,
                Catch::Tag(_) => continue,
                Catch::All => &[],
            };
            let first = frame.base as usize + usize::from(handler.values);
            if let Some(slots) = self.stack.get_mut(first..first + values.len()) {
                slots.copy_from_slice(values);
            }
            if let Some(register) = handler.reference {
                let slot = frame.base as usize + usize::from(register);
                if let Some(slot) = self.stack.get_mut(slot) {
                    *slot = Reference::Exception(exception).slot();
                }
            }
            frame.pc = handler.target;
            return true;
        }
        false
    }

    /// Whether the host should collect: the code waits for the room of an
    /// exception, or made many since the last sweep.
    pub fn wants_collection(&self) -> bool {
        self.starved.get() || self.new_exception_bytes > EXCEPTIONS
    }
}

/// `memory.init`.
fn memory_init(
    instance: Option<&Instance>,
    segment: u32,
    bytes: &mut [u8],
    [target, source, count]: [u32; 3],
) -> Result<(), Trap> {
    let instance = instance.ok_or(Trap::Internal("no instance"))?;
    let range = |start: u32| start as usize..start as usize + count as usize;
    let dropped = instance
        .dropped_data
        .get(segment as usize)
        .is_none_or(std::cell::Cell::get);
    let data = instance
        .module
        .data
        .get(segment as usize)
        .filter(|_| !dropped)
        .and_then(|segment| instance.module.bytes.get(segment.bytes.clone()))
        .unwrap_or_default();
    let target = bytes
        .get_mut(range(target))
        .ok_or(Trap::MemoryOutOfBounds)?;
    let source = data.get(range(source)).ok_or(Trap::MemoryOutOfBounds)?;
    target.copy_from_slice(source);
    Ok(())
}

/// The window of a frame.
#[inline]
fn window(stack: &mut [u64], base: usize) -> Option<&mut [u64; WINDOW]> {
    stack.get_mut(base..)?.first_chunk_mut()
}

#[inline]
fn vector(regs: &[u64; WINDOW], register: Reg) -> u128 {
    u128::from(regs[usize::from(register)])
        | u128::from(regs[usize::from(register.wrapping_add(1))]) << 64
}

#[inline]
fn set_vector(regs: &mut [u64; WINDOW], register: Reg, value: u128) {
    regs[usize::from(register)] = value as u64;
    regs[usize::from(register.wrapping_add(1))] = (value >> 64) as u64;
}

/// `N` bytes of the memory.
#[inline]
fn read<const N: usize>(bytes: &[u8], address: u64, offset: u32) -> Option<[u8; N]> {
    let at = address as u32 as usize + offset as usize;
    bytes.get(at..at + N)?.try_into().ok()
}

#[inline]
fn write<const N: usize>(
    bytes: &mut [u8],
    address: u64,
    offset: u32,
    value: [u8; N],
) -> Option<()> {
    let at = address as u32 as usize + offset as usize;
    let target: &mut [u8; N] = bytes.get_mut(at..at + N)?.try_into().ok()?;
    *target = value;
    Some(())
}

/// The slot value of a load.
fn load(op: MemOp, bytes: &[u8], address: u64, offset: u32) -> Option<u64> {
    Some(match op {
        MemOp::Load8U => u64::from(read::<1>(bytes, address, offset)?[0]),
        MemOp::Load16U => u64::from(u16::from_le_bytes(read(bytes, address, offset)?)),
        MemOp::Load32 => u64::from(u32::from_le_bytes(read(bytes, address, offset)?)),
        MemOp::Load64 => u64::from_le_bytes(read(bytes, address, offset)?),
        MemOp::I32Load8S => {
            u64::from(i32::from(i8::from_le_bytes(read(bytes, address, offset)?)) as u32)
        }
        MemOp::I32Load16S => {
            u64::from(i32::from(i16::from_le_bytes(read(bytes, address, offset)?)) as u32)
        }
        MemOp::I64Load8S => i64::from(i8::from_le_bytes(read(bytes, address, offset)?)) as u64,
        MemOp::I64Load16S => i64::from(i16::from_le_bytes(read(bytes, address, offset)?)) as u64,
        MemOp::I64Load32S => i64::from(i32::from_le_bytes(read(bytes, address, offset)?)) as u64,
        MemOp::Store8 | MemOp::Store16 | MemOp::Store32 | MemOp::Store64 => 0,
    })
}

/// A store of a slot value.
fn store(op: MemOp, bytes: &mut [u8], address: u64, offset: u32, value: u64) -> Option<()> {
    match op {
        MemOp::Store8 => write(bytes, address, offset, (value as u8).to_le_bytes()),
        MemOp::Store16 => write(bytes, address, offset, (value as u16).to_le_bytes()),
        MemOp::Store32 => write(bytes, address, offset, (value as u32).to_le_bytes()),
        _ => write(bytes, address, offset, value.to_le_bytes()),
    }
}

impl<'a> Machine<'a> {
    /// The code of a function of the instance.
    #[inline]
    fn code(&self, function: u32) -> Result<&'a Code, Trap> {
        self.instance.module.code(function).map_err(Trap::Internal)
    }

    /// The inner loop.
    #[allow(clippy::too_many_lines, reason = "one arm for each instruction")]
    #[allow(clippy::redundant_closure_call, reason = "the operators in the macros")]
    #[allow(clippy::float_cmp, reason = "the comparisons of WebAssembly are exact")]
    fn run(mut self, frame: &mut Frame) -> Exit {
        let mut code = match self.code(frame.function) {
            Ok(code) => code,
            Err(trap) => return Exit::Trap(trap),
        };
        let mut pc = frame.pc as usize;
        // Each round is a function that begins or goes on.
        'function: loop {
            let instrs: &[Instr] = &code.instrs;
            let base = frame.base as usize;
            let Some(regs) = window(self.stack, base) else {
                return Exit::Trap(Trap::StackOverflow);
            };

            macro_rules! r {
                ($register:expr) => {
                    regs[usize::from($register)]
                };
            }
            macro_rules! exit {
                ($exit:expr) => {{
                    frame.pc = pc as u32;
                    return $exit;
                }};
            }
            macro_rules! trap {
                ($trap:expr) => {
                    return Exit::Trap($trap)
                };
            }
            macro_rules! data {
                () => {{
                    let word = match instrs.get(pc) {
                        Some(&Instr::Data(word)) => word,
                        _ => 0,
                    };
                    pc += 1;
                    word
                }};
            }
            // The access failed: the instruction runs again when the bytes
            // are here. `$size` is its length.
            macro_rules! bounds {
                ($size:expr) => {{
                    pc -= $size;
                    exit!(Exit::Bounds)
                }};
            }
            macro_rules! jump {
                ($offset:expr) => {{
                    let offset = $offset as isize;
                    pc = (pc - 1).wrapping_add_signed(offset);
                    if offset <= 0 {
                        *self.fuel += offset as i64 - 1;
                        if *self.fuel < 0 {
                            exit!(Exit::Poll);
                        }
                    }
                }};
            }
            macro_rules! op32 {
                ($dst:expr, $a:expr, $b:expr, $f:expr) => {{
                    let f: fn(u32, u32) -> u32 = $f;
                    r!($dst) = u64::from(f(r!($a) as u32, r!($b) as u32));
                }};
            }
            macro_rules! op32i {
                ($dst:expr, $a:expr, $c:expr, $f:expr) => {{
                    let f: fn(u32, u32) -> u32 = $f;
                    r!($dst) = u64::from(f(r!($a) as u32, i32::from($c) as u32));
                }};
            }
            macro_rules! un32 {
                ($dst:expr, $a:expr, $f:expr) => {{
                    let f: fn(u32) -> u32 = $f;
                    r!($dst) = u64::from(f(r!($a) as u32));
                }};
            }
            macro_rules! op64 {
                ($dst:expr, $a:expr, $b:expr, $f:expr) => {{
                    let f: fn(u64, u64) -> u64 = $f;
                    r!($dst) = f(r!($a), r!($b));
                }};
            }
            macro_rules! op64i {
                ($dst:expr, $a:expr, $c:expr, $f:expr) => {{
                    let f: fn(u64, u64) -> u64 = $f;
                    r!($dst) = f(r!($a), i64::from($c) as u64);
                }};
            }
            macro_rules! un64 {
                ($dst:expr, $a:expr, $f:expr) => {{
                    let f: fn(u64) -> u64 = $f;
                    r!($dst) = f(r!($a));
                }};
            }
            macro_rules! opf32 {
                ($dst:expr, $a:expr, $b:expr, $f:expr) => {{
                    let f: fn(f32, f32) -> f32 = $f;
                    let (a, b) = (f32::from_bits(r!($a) as u32), f32::from_bits(r!($b) as u32));
                    r!($dst) = u64::from(f(a, b).to_bits());
                }};
            }
            macro_rules! cmpf32 {
                ($dst:expr, $a:expr, $b:expr, $f:expr) => {{
                    let f: fn(&f32, &f32) -> bool = $f;
                    let (a, b) = (f32::from_bits(r!($a) as u32), f32::from_bits(r!($b) as u32));
                    r!($dst) = u64::from(f(&a, &b));
                }};
            }
            macro_rules! unf32 {
                ($dst:expr, $a:expr, $f:expr) => {{
                    let f: fn(f32) -> f32 = $f;
                    r!($dst) = u64::from(f(f32::from_bits(r!($a) as u32)).to_bits());
                }};
            }
            macro_rules! opf64 {
                ($dst:expr, $a:expr, $b:expr, $f:expr) => {{
                    let f: fn(f64, f64) -> f64 = $f;
                    r!($dst) = f(f64::from_bits(r!($a)), f64::from_bits(r!($b))).to_bits();
                }};
            }
            macro_rules! cmpf64 {
                ($a:expr, $b:expr, $f:expr) => {{
                    let f: fn(&f64, &f64) -> bool = $f;
                    f(&f64::from_bits(r!($a)), &f64::from_bits(r!($b)))
                }};
            }
            macro_rules! unf64 {
                ($dst:expr, $a:expr, $f:expr) => {{
                    let f: fn(f64) -> f64 = $f;
                    r!($dst) = f(f64::from_bits(r!($a))).to_bits();
                }};
            }
            // A conversion of a float to an integer that may trap.
            macro_rules! truncate {
                ($dst:expr, $value:expr) => {
                    match $value {
                        Ok(value) => r!($dst) = u64::from(value),
                        Err(trap) => trap!(trap),
                    }
                };
            }
            macro_rules! f32_of {
                ($a:expr) => {
                    f32::from_bits(r!($a) as u32)
                };
            }
            macro_rules! f64_of {
                ($a:expr) => {
                    f64::from_bits(r!($a))
                };
            }
            macro_rules! mem_load {
                ($dst:expr, $address:expr, $offset:expr, $ty:ty, $convert:expr) => {{
                    match read(self.bytes, r!($address), u32::from($offset)) {
                        Some(found) => {
                            let convert: fn($ty) -> u64 = $convert;
                            r!($dst) = convert(<$ty>::from_le_bytes(found));
                        }
                        None => bounds!(1),
                    }
                }};
            }
            macro_rules! mem_at {
                ($dst:expr, $address:expr, $ty:ty) => {{
                    match read(self.bytes, u64::from($address), 0) {
                        Some(found) => r!($dst) = u64::from(<$ty>::from_le_bytes(found)),
                        None => bounds!(1),
                    }
                }};
            }
            macro_rules! mem_scaled {
                ($dst:expr, $a:expr, $b:expr, $ty:ty) => {{
                    let word = data!();
                    let address =
                        (r!($a) as u32).wrapping_add((r!($b) as u32).wrapping_shl(word & 3));
                    match read(self.bytes, u64::from(address), word >> 2) {
                        Some(found) => r!($dst) = u64::from(<$ty>::from_le_bytes(found)),
                        None => bounds!(2),
                    }
                }};
            }
            macro_rules! mem_store {
                ($address:expr, $value:expr, $offset:expr) => {{
                    let value = $value;
                    let done = write(
                        self.bytes,
                        r!($address),
                        u32::from($offset),
                        value.to_le_bytes(),
                    );
                    if done.is_none() {
                        bounds!(1);
                    }
                }};
            }
            macro_rules! jump32 {
                ($a:expr, $b:expr, $offset:expr, $f:expr) => {{
                    let f: fn(u32, u32) -> bool = $f;
                    if f(r!($a) as u32, r!($b) as u32) {
                        jump!($offset);
                    }
                }};
            }
            macro_rules! jump32i {
                ($a:expr, $c:expr, $offset:expr, $f:expr) => {{
                    let f: fn(u32, u32) -> bool = $f;
                    if f(r!($a) as u32, i32::from($c) as u32) {
                        jump!($offset);
                    }
                }};
            }
            macro_rules! jump64 {
                ($a:expr, $b:expr, $offset:expr, $f:expr) => {{
                    let f: fn(u64, u64) -> bool = $f;
                    if f(r!($a), r!($b)) {
                        jump!($offset);
                    }
                }};
            }
            macro_rules! count_loop {
                ($counter:expr, $limit:expr, $step:expr, $f:expr) => {{
                    let f: fn(u32, u32) -> bool = $f;
                    let value = (r!($counter) as u32).wrapping_add(i32::from($step) as u32);
                    r!($counter) = u64::from(value);
                    if f(value, r!($limit) as u32) {
                        let offset = match instrs.get(pc) {
                            Some(&Instr::Data(word)) => word as i32,
                            _ => 0,
                        };
                        jump!(offset);
                    } else {
                        pc += 1;
                    }
                }};
            }
            // Begins a function of the instance whose arguments are at the
            // register.
            macro_rules! enter {
                ($function:expr, $first:expr) => {{
                    let function: u32 = $function;
                    let callee = match self.code(function) {
                        Ok(callee) => callee,
                        Err(trap) => trap!(trap),
                    };
                    let first = base + usize::from($first);
                    if self.frames.len() >= MAX_FRAMES || first >= STACK {
                        trap!(Trap::StackOverflow);
                    }
                    let Some(locals) = self
                        .stack
                        .get_mut(first + callee.params as usize..first + callee.locals as usize)
                    else {
                        trap!(Trap::StackOverflow);
                    };
                    locals.fill(0);
                    frame.function = function;
                    frame.base = first as u32;
                    code = callee;
                    pc = 0;
                    *self.fuel -= i64::from(callee.cost);
                    if *self.fuel < 0 {
                        exit!(Exit::Poll);
                    }
                    continue 'function;
                }};
            }
            // Calls the function that a slot refers to.
            macro_rules! call_slot {
                ($slot:expr, $first:expr) => {{
                    match Reference::from_slot($slot) {
                        Some(Reference::Function { instance, index }) => {
                            let Some(target) = self.instances.get(instance) else {
                                trap!(Trap::Internal("no instance"));
                            };
                            let own = index.wrapping_sub(target.module.imported_functions);
                            self.frames.push(Frame {
                                pc: pc as u32,
                                ..*frame
                            });
                            if instance == frame.instance {
                                enter!(own, $first);
                            }
                            let first = base + usize::from($first);
                            return switch(&mut self, target, frame, instance, own, first);
                        }
                        Some(Reference::HostFunction(host)) => {
                            exit!(Exit::Host(host, base + usize::from($first)))
                        }
                        _ => trap!(Trap::Internal("not a function")),
                    }
                }};
            }
            // The function in a table that `call_indirect` names.
            macro_rules! table_slot {
                ($index:expr, $table:expr, $ty:expr) => {{
                    let index = r!($index) as u32 as usize;
                    let ty = $ty;
                    let Some(&slot) = self
                        .instance
                        .tables
                        .get(usize::from($table))
                        .and_then(|&table| self.tables.get(table))
                        .and_then(|table| table.elements.get(index))
                    else {
                        trap!(Trap::TableOutOfBounds);
                    };
                    let expected = self.instance.types.get(ty as usize).copied();
                    let found = match Reference::from_slot(slot) {
                        Some(Reference::Function { instance, index }) => self
                            .instances
                            .get(instance)
                            .and_then(|instance| instance.type_of(index)),
                        Some(Reference::HostFunction(host)) => {
                            self.hosts.get(host).map(|host| host.ty)
                        }
                        _ => None,
                    };
                    if found.is_none() {
                        trap!(Trap::NullFunction);
                    }
                    if found != expected {
                        trap!(Trap::SignatureMismatch);
                    }
                    slot
                }};
            }
            // Ends the function, whose results are in its first slots.
            macro_rules! leave {
                () => {{
                    if self.frames.len() <= self.depth {
                        return Exit::Done;
                    }
                    let Some(caller) = self.frames.pop() else {
                        return Exit::Done;
                    };
                    let same = caller.instance == frame.instance;
                    *frame = caller;
                    if !same {
                        return Exit::Switch;
                    }
                    code = match self.code(frame.function) {
                        Ok(code) => code,
                        Err(trap) => trap!(trap),
                    };
                    pc = frame.pc as usize;
                    continue 'function;
                }};
            }
            // Moves the arguments of a tail call to the first slots of the
            // frame, which the callee takes over.
            macro_rules! tail_call {
                ($slot:expr, $first:expr) => {{
                    let slot = $slot;
                    let first = usize::from($first);
                    let count = match Reference::from_slot(slot) {
                        Some(Reference::Function { instance, index }) => self
                            .instances
                            .get(instance)
                            .and_then(|instance| instance.module.function_type(index))
                            .map_or(0, |ty| slots_of(&ty.params)),
                        // The type of the host function is that of the call.
                        _ => code.registers.saturating_sub(first as u32),
                    } as usize;
                    if first + count <= WINDOW {
                        regs.copy_within(first..first + count, 0);
                    }
                    match Reference::from_slot(slot) {
                        Some(Reference::Function { instance, index }) => {
                            let Some(target) = self.instances.get(instance) else {
                                trap!(Trap::Internal("no instance"));
                            };
                            let own = index.wrapping_sub(target.module.imported_functions);
                            if instance == frame.instance {
                                enter!(own, 0u16);
                            }
                            return switch(&mut self, target, frame, instance, own, base);
                        }
                        Some(Reference::HostFunction(host)) => exit!(Exit::Host(host, base)),
                        _ => trap!(Trap::Internal("not a function")),
                    }
                }};
            }

            loop {
                let Some(&instr) = instrs.get(pc) else {
                    trap!(Trap::Internal("the end of the code"));
                };
                pc += 1;
                match instr {
                    // Moves and constants.
                    Instr::Copy(d, a) => r!(d) = r!(a),
                    Instr::Copy128(d, a) => {
                        let value = vector(regs, a);
                        set_vector(regs, d, value);
                    }
                    Instr::Const32(d, value) => r!(d) = u64::from(value),
                    Instr::ConstI64(d, value) => r!(d) = i64::from(value) as u64,
                    Instr::ConstPool(d, index) => {
                        r!(d) = code.pool.get(index as usize).copied().unwrap_or_default();
                    }
                    Instr::Const128(d, index) => set_vector(regs, d, pooled(code, index)),
                    Instr::Select(d, a, b) => {
                        let condition = data!() as u16;
                        r!(d) = if r!(condition) as u32 != 0 {
                            r!(a)
                        } else {
                            r!(b)
                        };
                    }
                    Instr::Select128(d, a, b) => {
                        let condition = data!() as u16;
                        let chosen = if r!(condition) as u32 != 0 { a } else { b };
                        let value = vector(regs, chosen);
                        set_vector(regs, d, value);
                    }
                    Instr::CopyRange(d, a, count) => {
                        let (d, a) = (usize::from(d), usize::from(a));
                        let count = usize::from(count);
                        if a + count <= WINDOW && d + count <= WINDOW {
                            regs.copy_within(a..a + count, d);
                        }
                    }
                    Instr::GlobalGet(d, index) => {
                        r!(d) = global_of(self.instance, self.globals, index)
                            .map_or(0, |global| global.value[0]);
                    }
                    Instr::GlobalGet128(d, index) => {
                        let value = global_of(self.instance, self.globals, index)
                            .map_or([0; 2], |global| global.value);
                        r!(d) = value[0];
                        r!(d.wrapping_add(1)) = value[1];
                    }
                    Instr::GlobalSet(a, index) => {
                        let value = r!(a);
                        if let Some(global) = global_of(self.instance, self.globals, index) {
                            global.value[0] = value;
                        }
                    }
                    Instr::GlobalSet128(a, index) => {
                        let value = [r!(a), r!(a.wrapping_add(1))];
                        if let Some(global) = global_of(self.instance, self.globals, index) {
                            global.value = value;
                        }
                    }
                    Instr::RefFunc(d, index) => {
                        r!(d) = function_slot(frame.instance, &self.instance.functions, index);
                    }
                    Instr::RefIsNull(d, a) => r!(d) = u64::from(r!(a) == NULL),
                    Instr::MemorySize(d) => r!(d) = u64::from(self.pages),
                    // `i32`.
                    Instr::I32Add(d, a, b) => op32!(d, a, b, u32::wrapping_add),
                    Instr::I32Sub(d, a, b) => op32!(d, a, b, u32::wrapping_sub),
                    Instr::I32Mul(d, a, b) => op32!(d, a, b, u32::wrapping_mul),
                    Instr::I32DivS(d, a, b) => {
                        let (a, b) = (r!(a) as i32, r!(b) as i32);
                        match a.checked_div(b) {
                            Some(value) => r!(d) = u64::from(value as u32),
                            None if b == 0 => trap!(Trap::DivideByZero),
                            None => trap!(Trap::DivideUnrepresentable),
                        }
                    }
                    Instr::I32DivU(d, a, b) => match (r!(a) as u32).checked_div(r!(b) as u32) {
                        Some(value) => r!(d) = u64::from(value),
                        None => trap!(Trap::DivideByZero),
                    },
                    Instr::I32RemS(d, a, b) => {
                        let (a, b) = (r!(a) as i32, r!(b) as i32);
                        if b == 0 {
                            trap!(Trap::RemainderByZero);
                        }
                        r!(d) = u64::from(a.wrapping_rem(b) as u32);
                    }
                    Instr::I32RemU(d, a, b) => match (r!(a) as u32).checked_rem(r!(b) as u32) {
                        Some(value) => r!(d) = u64::from(value),
                        None => trap!(Trap::RemainderByZero),
                    },
                    Instr::I32And(d, a, b) => op32!(d, a, b, |a, b| a & b),
                    Instr::I32Or(d, a, b) => op32!(d, a, b, |a, b| a | b),
                    Instr::I32Xor(d, a, b) => op32!(d, a, b, |a, b| a ^ b),
                    Instr::I32Shl(d, a, b) => op32!(d, a, b, u32::wrapping_shl),
                    Instr::I32ShrS(d, a, b) => {
                        op32!(d, a, b, |a, b| (a as i32).wrapping_shr(b) as u32);
                    }
                    Instr::I32ShrU(d, a, b) => op32!(d, a, b, u32::wrapping_shr),
                    Instr::I32Rotl(d, a, b) => op32!(d, a, b, |a, b| a.rotate_left(b & 31)),
                    Instr::I32Rotr(d, a, b) => op32!(d, a, b, |a, b| a.rotate_right(b & 31)),
                    Instr::I32AddI(d, a, c) => op32i!(d, a, c, u32::wrapping_add),
                    Instr::I32MulI(d, a, c) => op32i!(d, a, c, u32::wrapping_mul),
                    Instr::I32AndI(d, a, c) => op32i!(d, a, c, |a, b| a & b),
                    Instr::I32OrI(d, a, c) => op32i!(d, a, c, |a, b| a | b),
                    Instr::I32XorI(d, a, c) => op32i!(d, a, c, |a, b| a ^ b),
                    Instr::I32ShlI(d, a, c) => op32i!(d, a, c, u32::wrapping_shl),
                    Instr::I32ShrSI(d, a, c) => {
                        op32i!(d, a, c, |a, b| (a as i32).wrapping_shr(b) as u32);
                    }
                    Instr::I32ShrUI(d, a, c) => op32i!(d, a, c, u32::wrapping_shr),
                    Instr::I32RotlI(d, a, c) => op32i!(d, a, c, |a, b| a.rotate_left(b & 31)),
                    Instr::I32Eq(d, a, b) => op32!(d, a, b, |a, b| u32::from(a == b)),
                    Instr::I32Ne(d, a, b) => op32!(d, a, b, |a, b| u32::from(a != b)),
                    Instr::I32LtS(d, a, b) => {
                        op32!(d, a, b, |a, b| u32::from((a as i32) < b as i32));
                    }
                    Instr::I32LtU(d, a, b) => op32!(d, a, b, |a, b| u32::from(a < b)),
                    Instr::I32LeS(d, a, b) => {
                        op32!(d, a, b, |a, b| u32::from(a as i32 <= b as i32));
                    }
                    Instr::I32LeU(d, a, b) => op32!(d, a, b, |a, b| u32::from(a <= b)),
                    Instr::I32EqI(d, a, c) => op32i!(d, a, c, |a, b| u32::from(a == b)),
                    Instr::I32NeI(d, a, c) => op32i!(d, a, c, |a, b| u32::from(a != b)),
                    Instr::I32LtSI(d, a, c) => {
                        op32i!(d, a, c, |a, b| u32::from((a as i32) < b as i32));
                    }
                    Instr::I32LtUI(d, a, c) => op32i!(d, a, c, |a, b| u32::from(a < b)),
                    Instr::I32LeSI(d, a, c) => {
                        op32i!(d, a, c, |a, b| u32::from(a as i32 <= b as i32));
                    }
                    Instr::I32LeUI(d, a, c) => op32i!(d, a, c, |a, b| u32::from(a <= b)),
                    Instr::I32GtSI(d, a, c) => {
                        op32i!(d, a, c, |a, b| u32::from(a as i32 > b as i32));
                    }
                    Instr::I32GtUI(d, a, c) => op32i!(d, a, c, |a, b| u32::from(a > b)),
                    Instr::I32GeSI(d, a, c) => {
                        op32i!(d, a, c, |a, b| u32::from(a as i32 >= b as i32));
                    }
                    Instr::I32GeUI(d, a, c) => op32i!(d, a, c, |a, b| u32::from(a >= b)),
                    Instr::I32Clz(d, a) => un32!(d, a, u32::leading_zeros),
                    Instr::I32Ctz(d, a) => un32!(d, a, u32::trailing_zeros),
                    Instr::I32Popcnt(d, a) => un32!(d, a, u32::count_ones),
                    Instr::I32Extend8S(d, a) => un32!(d, a, |a| i32::from(a as i8) as u32),
                    Instr::I32Extend16S(d, a) => un32!(d, a, |a| i32::from(a as i16) as u32),
                    // `i64`.
                    Instr::I64Add(d, a, b) => op64!(d, a, b, u64::wrapping_add),
                    Instr::I64Sub(d, a, b) => op64!(d, a, b, u64::wrapping_sub),
                    Instr::I64Mul(d, a, b) => op64!(d, a, b, u64::wrapping_mul),
                    Instr::I64DivS(d, a, b) => {
                        let (a, b) = (r!(a) as i64, r!(b) as i64);
                        match a.checked_div(b) {
                            Some(value) => r!(d) = value as u64,
                            None if b == 0 => trap!(Trap::DivideByZero),
                            None => trap!(Trap::DivideUnrepresentable),
                        }
                    }
                    Instr::I64DivU(d, a, b) => match r!(a).checked_div(r!(b)) {
                        Some(value) => r!(d) = value,
                        None => trap!(Trap::DivideByZero),
                    },
                    Instr::I64RemS(d, a, b) => {
                        let (a, b) = (r!(a) as i64, r!(b) as i64);
                        if b == 0 {
                            trap!(Trap::RemainderByZero);
                        }
                        r!(d) = a.wrapping_rem(b) as u64;
                    }
                    Instr::I64RemU(d, a, b) => match r!(a).checked_rem(r!(b)) {
                        Some(value) => r!(d) = value,
                        None => trap!(Trap::RemainderByZero),
                    },
                    Instr::I64And(d, a, b) => op64!(d, a, b, |a, b| a & b),
                    Instr::I64Or(d, a, b) => op64!(d, a, b, |a, b| a | b),
                    Instr::I64Xor(d, a, b) => op64!(d, a, b, |a, b| a ^ b),
                    Instr::I64Shl(d, a, b) => op64!(d, a, b, |a, b| a.wrapping_shl(b as u32)),
                    Instr::I64ShrS(d, a, b) => {
                        op64!(d, a, b, |a, b| (a as i64).wrapping_shr(b as u32) as u64);
                    }
                    Instr::I64ShrU(d, a, b) => op64!(d, a, b, |a, b| a.wrapping_shr(b as u32)),
                    Instr::I64Rotl(d, a, b) => {
                        op64!(d, a, b, |a, b| a.rotate_left(b as u32 & 63));
                    }
                    Instr::I64Rotr(d, a, b) => {
                        op64!(d, a, b, |a, b| a.rotate_right(b as u32 & 63));
                    }
                    Instr::I64AddI(d, a, c) => op64i!(d, a, c, u64::wrapping_add),
                    Instr::I64MulI(d, a, c) => op64i!(d, a, c, u64::wrapping_mul),
                    Instr::I64AndI(d, a, c) => op64i!(d, a, c, |a, b| a & b),
                    Instr::I64OrI(d, a, c) => op64i!(d, a, c, |a, b| a | b),
                    Instr::I64XorI(d, a, c) => op64i!(d, a, c, |a, b| a ^ b),
                    Instr::I64ShlI(d, a, c) => op64i!(d, a, c, |a, b| a.wrapping_shl(b as u32)),
                    Instr::I64ShrSI(d, a, c) => {
                        op64i!(d, a, c, |a, b| (a as i64).wrapping_shr(b as u32) as u64);
                    }
                    Instr::I64ShrUI(d, a, c) => {
                        op64i!(d, a, c, |a, b| a.wrapping_shr(b as u32));
                    }
                    Instr::I64RotlI(d, a, c) => {
                        op64i!(d, a, c, |a, b| a.rotate_left(b as u32 & 63));
                    }
                    Instr::I64Eq(d, a, b) => op64!(d, a, b, |a, b| u64::from(a == b)),
                    Instr::I64Ne(d, a, b) => op64!(d, a, b, |a, b| u64::from(a != b)),
                    Instr::I64LtS(d, a, b) => {
                        op64!(d, a, b, |a, b| u64::from((a as i64) < b as i64));
                    }
                    Instr::I64LtU(d, a, b) => op64!(d, a, b, |a, b| u64::from(a < b)),
                    Instr::I64LeS(d, a, b) => {
                        op64!(d, a, b, |a, b| u64::from(a as i64 <= b as i64));
                    }
                    Instr::I64LeU(d, a, b) => op64!(d, a, b, |a, b| u64::from(a <= b)),
                    Instr::I64EqI(d, a, c) => op64i!(d, a, c, |a, b| u64::from(a == b)),
                    Instr::I64NeI(d, a, c) => op64i!(d, a, c, |a, b| u64::from(a != b)),
                    Instr::I64LtSI(d, a, c) => {
                        op64i!(d, a, c, |a, b| u64::from((a as i64) < b as i64));
                    }
                    Instr::I64LtUI(d, a, c) => op64i!(d, a, c, |a, b| u64::from(a < b)),
                    Instr::I64LeSI(d, a, c) => {
                        op64i!(d, a, c, |a, b| u64::from(a as i64 <= b as i64));
                    }
                    Instr::I64LeUI(d, a, c) => op64i!(d, a, c, |a, b| u64::from(a <= b)),
                    Instr::I64GtSI(d, a, c) => {
                        op64i!(d, a, c, |a, b| u64::from(a as i64 > b as i64));
                    }
                    Instr::I64GtUI(d, a, c) => op64i!(d, a, c, |a, b| u64::from(a > b)),
                    Instr::I64GeSI(d, a, c) => {
                        op64i!(d, a, c, |a, b| u64::from(a as i64 >= b as i64));
                    }
                    Instr::I64GeUI(d, a, c) => op64i!(d, a, c, |a, b| u64::from(a >= b)),
                    Instr::I64Clz(d, a) => un64!(d, a, |a| u64::from(a.leading_zeros())),
                    Instr::I64Ctz(d, a) => un64!(d, a, |a| u64::from(a.trailing_zeros())),
                    Instr::I64Popcnt(d, a) => un64!(d, a, |a| u64::from(a.count_ones())),
                    Instr::I64Extend8S(d, a) => un64!(d, a, |a| i64::from(a as i8) as u64),
                    Instr::I64Extend16S(d, a) => un64!(d, a, |a| i64::from(a as i16) as u64),
                    Instr::I64Extend32S(d, a) => un64!(d, a, |a| i64::from(a as i32) as u64),
                    Instr::I32WrapI64(d, a) => un64!(d, a, |a| u64::from(a as u32)),
                    // `f32` and `f64`.
                    Instr::F32Add(d, a, b) => opf32!(d, a, b, |a, b| a + b),
                    Instr::F32Sub(d, a, b) => opf32!(d, a, b, |a, b| a - b),
                    Instr::F32Mul(d, a, b) => opf32!(d, a, b, |a, b| a * b),
                    Instr::F32Div(d, a, b) => opf32!(d, a, b, |a, b| a / b),
                    Instr::F32Min(d, a, b) => opf32!(d, a, b, f32_min),
                    Instr::F32Max(d, a, b) => opf32!(d, a, b, f32_max),
                    Instr::F32Copysign(d, a, b) => {
                        op32!(d, a, b, |a, b| a & 0x7FFF_FFFF | b & 0x8000_0000);
                    }
                    Instr::F32Abs(d, a) => un32!(d, a, |a| a & 0x7FFF_FFFF),
                    Instr::F32Neg(d, a) => un32!(d, a, |a| a ^ 0x8000_0000),
                    Instr::F32Ceil(d, a) => unf32!(d, a, f32::ceil),
                    Instr::F32Floor(d, a) => unf32!(d, a, f32::floor),
                    Instr::F32Trunc(d, a) => unf32!(d, a, f32::trunc),
                    Instr::F32Nearest(d, a) => unf32!(d, a, f32::round_ties_even),
                    Instr::F32Sqrt(d, a) => unf32!(d, a, f32::sqrt),
                    Instr::F32Eq(d, a, b) => cmpf32!(d, a, b, |a, b| a == b),
                    Instr::F32Ne(d, a, b) => cmpf32!(d, a, b, |a, b| a != b),
                    Instr::F32Lt(d, a, b) => cmpf32!(d, a, b, |a, b| a < b),
                    Instr::F32Le(d, a, b) => cmpf32!(d, a, b, |a, b| a <= b),
                    Instr::F64Add(d, a, b) => opf64!(d, a, b, |a, b| a + b),
                    Instr::F64Sub(d, a, b) => opf64!(d, a, b, |a, b| a - b),
                    Instr::F64Mul(d, a, b) => opf64!(d, a, b, |a, b| a * b),
                    Instr::F64Div(d, a, b) => opf64!(d, a, b, |a, b| a / b),
                    Instr::F64Min(d, a, b) => opf64!(d, a, b, f64_min),
                    Instr::F64Max(d, a, b) => opf64!(d, a, b, f64_max),
                    Instr::F64Copysign(d, a, b) => {
                        op64!(d, a, b, |a, b| a & (u64::MAX >> 1) | b & 1 << 63);
                    }
                    Instr::F64Abs(d, a) => un64!(d, a, |a| a & (u64::MAX >> 1)),
                    Instr::F64Neg(d, a) => un64!(d, a, |a| a ^ 1 << 63),
                    Instr::F64Ceil(d, a) => unf64!(d, a, f64::ceil),
                    Instr::F64Floor(d, a) => unf64!(d, a, f64::floor),
                    Instr::F64Trunc(d, a) => unf64!(d, a, f64::trunc),
                    Instr::F64Nearest(d, a) => unf64!(d, a, f64::round_ties_even),
                    Instr::F64Sqrt(d, a) => unf64!(d, a, f64::sqrt),
                    Instr::F64Eq(d, a, b) => r!(d) = u64::from(cmpf64!(a, b, |a, b| a == b)),
                    Instr::F64Ne(d, a, b) => r!(d) = u64::from(cmpf64!(a, b, |a, b| a != b)),
                    Instr::F64Lt(d, a, b) => r!(d) = u64::from(cmpf64!(a, b, |a, b| a < b)),
                    Instr::F64Le(d, a, b) => r!(d) = u64::from(cmpf64!(a, b, |a, b| a <= b)),
                    // Conversions.
                    Instr::I32TruncF32S(d, a) => truncate!(d, i32_trunc_f32(f32_of!(a))),
                    Instr::I32TruncF32U(d, a) => truncate!(d, u32_trunc_f32(f32_of!(a))),
                    Instr::I32TruncF64S(d, a) => truncate!(d, i32_trunc_f64(f64_of!(a))),
                    Instr::I32TruncF64U(d, a) => truncate!(d, u32_trunc_f64(f64_of!(a))),
                    Instr::I64TruncF32S(d, a) => truncate!(d, i64_trunc_f32(f32_of!(a))),
                    Instr::I64TruncF32U(d, a) => truncate!(d, u64_trunc_f32(f32_of!(a))),
                    Instr::I64TruncF64S(d, a) => truncate!(d, i64_trunc_f64(f64_of!(a))),
                    Instr::I64TruncF64U(d, a) => truncate!(d, u64_trunc_f64(f64_of!(a))),
                    Instr::I32TruncSatF32S(d, a) => r!(d) = u64::from(i32_sat_f32(f32_of!(a))),
                    Instr::I32TruncSatF32U(d, a) => r!(d) = u64::from(u32_sat_f32(f32_of!(a))),
                    Instr::I32TruncSatF64S(d, a) => r!(d) = u64::from(i32_sat_f64(f64_of!(a))),
                    Instr::I32TruncSatF64U(d, a) => r!(d) = u64::from(u32_sat_f64(f64_of!(a))),
                    Instr::I64TruncSatF32S(d, a) => r!(d) = i64_sat_f32(f32_of!(a)),
                    Instr::I64TruncSatF32U(d, a) => r!(d) = u64_sat_f32(f32_of!(a)),
                    Instr::I64TruncSatF64S(d, a) => r!(d) = i64_sat_f64(f64_of!(a)),
                    Instr::I64TruncSatF64U(d, a) => r!(d) = u64_sat_f64(f64_of!(a)),
                    Instr::F32ConvertI32S(d, a) => {
                        un32!(d, a, |a| (a as i32 as f32).to_bits());
                    }
                    Instr::F32ConvertI32U(d, a) => un32!(d, a, |a| (a as f32).to_bits()),
                    Instr::F32ConvertI64S(d, a) => {
                        un64!(d, a, |a| u64::from((a as i64 as f32).to_bits()));
                    }
                    Instr::F32ConvertI64U(d, a) => {
                        un64!(d, a, |a| u64::from((a as f32).to_bits()));
                    }
                    Instr::F64ConvertI32S(d, a) => {
                        un64!(d, a, |a| f64::from(a as i32).to_bits());
                    }
                    Instr::F64ConvertI32U(d, a) => {
                        un64!(d, a, |a| f64::from(a as u32).to_bits());
                    }
                    Instr::F64ConvertI64S(d, a) => {
                        un64!(d, a, |a| (a as i64 as f64).to_bits());
                    }
                    Instr::F64ConvertI64U(d, a) => un64!(d, a, |a| (a as f64).to_bits()),
                    Instr::F32DemoteF64(d, a) => {
                        un64!(d, a, |a| u64::from((f64::from_bits(a) as f32).to_bits()));
                    }
                    Instr::F64PromoteF32(d, a) => {
                        un64!(d, a, |a| f64::from(f32::from_bits(a as u32)).to_bits());
                    }
                    // Loads and stores.
                    Instr::Load8U(d, a, o) => mem_load!(d, a, o, u8, |v| u64::from(v)),
                    Instr::Load16U(d, a, o) => mem_load!(d, a, o, u16, |v| u64::from(v)),
                    Instr::Load32(d, a, o) => mem_load!(d, a, o, u32, |v| u64::from(v)),
                    Instr::Load64(d, a, o) => mem_load!(d, a, o, u64, |v| v),
                    Instr::I32Load8S(d, a, o) => {
                        mem_load!(d, a, o, i8, |v| u64::from(i32::from(v) as u32));
                    }
                    Instr::I32Load16S(d, a, o) => {
                        mem_load!(d, a, o, i16, |v| u64::from(i32::from(v) as u32));
                    }
                    Instr::I64Load8S(d, a, o) => mem_load!(d, a, o, i8, |v| i64::from(v) as u64),
                    Instr::I64Load16S(d, a, o) => mem_load!(d, a, o, i16, |v| i64::from(v) as u64),
                    Instr::I64Load32S(d, a, o) => mem_load!(d, a, o, i32, |v| i64::from(v) as u64),
                    Instr::Load32At(d, at) => mem_at!(d, at, u32),
                    Instr::Load64At(d, at) => mem_at!(d, at, u64),
                    Instr::Load8UAt(d, at) => mem_at!(d, at, u8),
                    Instr::Load32Scaled(d, a, b) => mem_scaled!(d, a, b, u32),
                    Instr::Load64Scaled(d, a, b) => mem_scaled!(d, a, b, u64),
                    Instr::Load8UScaled(d, a, b) => mem_scaled!(d, a, b, u8),
                    Instr::I32AddShl(d, a, b) => {
                        let shift = data!();
                        r!(d) = u64::from(
                            (r!(a) as u32).wrapping_add((r!(b) as u32).wrapping_shl(shift)),
                        );
                    }
                    Instr::Store8(a, v, o) => mem_store!(a, r!(v) as u8, o),
                    Instr::Store16(a, v, o) => mem_store!(a, r!(v) as u16, o),
                    Instr::Store32(a, v, o) => mem_store!(a, r!(v) as u32, o),
                    Instr::Store64(a, v, o) => mem_store!(a, r!(v), o),
                    Instr::Store32I(a, c, o) => mem_store!(a, i32::from(c), o),
                    Instr::Store8I(a, c, o) => mem_store!(a, c as u8, o),
                    Instr::Store32At(v, at) => {
                        let value = (r!(v) as u32).to_le_bytes();
                        if write(self.bytes, u64::from(at), 0, value).is_none() {
                            bounds!(1);
                        }
                    }
                    Instr::MemWide(op, register, address) => {
                        let offset = data!();
                        let address = r!(address);
                        if matches!(
                            op,
                            MemOp::Store8 | MemOp::Store16 | MemOp::Store32 | MemOp::Store64
                        ) {
                            if store(op, self.bytes, address, offset, r!(register)).is_none() {
                                bounds!(2);
                            }
                        } else {
                            let Some(value) = load(op, self.bytes, address, offset) else {
                                bounds!(2);
                            };
                            r!(register) = value;
                        }
                    }
                    // Vectors.
                    Instr::Simd(d, a, op) | Instr::SimdNumber(d, a, op) => {
                        let (b, c, lane) = args(instrs, pc);
                        pc += 1;
                        let value = simd::execute(
                            op,
                            vector(regs, a),
                            vector(regs, b),
                            vector(regs, c),
                            lane,
                        );
                        if matches!(instr, Instr::Simd(..)) {
                            set_vector(regs, d, value);
                        } else {
                            r!(d) = value as u64;
                        }
                    }
                    Instr::Shuffle(d, a, b) => {
                        let index = data!();
                        let value =
                            simd::shuffle(vector(regs, a), vector(regs, b), pooled(code, index));
                        set_vector(regs, d, value);
                    }
                    Instr::SimdLoad(d, address, op) => {
                        let (old, _, lane) = args(instrs, pc);
                        pc += 1;
                        let offset = data!();
                        let start = r!(address) as u32 as usize + offset as usize;
                        let size = simd::memory_size(op);
                        let Some(found) = self.bytes.get(start..start + size) else {
                            bounds!(3);
                        };
                        let mut bytes = [0; 16];
                        if let Some(bytes) = bytes.get_mut(..size) {
                            bytes.copy_from_slice(found);
                        }
                        let old = vector(regs, old);
                        let value = simd::load(op, u128::from_le_bytes(bytes), old, lane);
                        set_vector(regs, d, value);
                    }
                    Instr::SimdStore(address, value, op) => {
                        let (_, _, lane) = args(instrs, pc);
                        pc += 1;
                        let offset = data!();
                        let start = r!(address) as u32 as usize + offset as usize;
                        let size = simd::memory_size(op);
                        let value = simd::stored(op, vector(regs, value), lane).to_le_bytes();
                        let target = self.bytes.get_mut(start..start + size);
                        let (Some(target), Some(value)) = (target, value.get(..size)) else {
                            bounds!(3);
                        };
                        target.copy_from_slice(value);
                    }
                    // Jumps.
                    Instr::Br(o) => jump!(o),
                    Instr::BrIf(a, o) => {
                        if r!(a) as u32 != 0 {
                            jump!(o);
                        }
                    }
                    Instr::BrIfZ(a, o) => {
                        if r!(a) as u32 == 0 {
                            jump!(o);
                        }
                    }
                    Instr::BrI32Eq(a, b, o) => jump32!(a, b, o, |a, b| a == b),
                    Instr::BrI32Ne(a, b, o) => jump32!(a, b, o, |a, b| a != b),
                    Instr::BrI32LtS(a, b, o) => jump32!(a, b, o, |a, b| (a as i32) < b as i32),
                    Instr::BrI32LtU(a, b, o) => jump32!(a, b, o, |a, b| a < b),
                    Instr::BrI32LeS(a, b, o) => jump32!(a, b, o, |a, b| a as i32 <= b as i32),
                    Instr::BrI32LeU(a, b, o) => jump32!(a, b, o, |a, b| a <= b),
                    Instr::BrI32EqI(a, c, o) => jump32i!(a, c, o, |a, b| a == b),
                    Instr::BrI32NeI(a, c, o) => jump32i!(a, c, o, |a, b| a != b),
                    Instr::BrI32LtSI(a, c, o) => jump32i!(a, c, o, |a, b| (a as i32) < b as i32),
                    Instr::BrI32LtUI(a, c, o) => jump32i!(a, c, o, |a, b| a < b),
                    Instr::BrI32LeSI(a, c, o) => jump32i!(a, c, o, |a, b| a as i32 <= b as i32),
                    Instr::BrI32LeUI(a, c, o) => jump32i!(a, c, o, |a, b| a <= b),
                    Instr::BrI32GtSI(a, c, o) => jump32i!(a, c, o, |a, b| a as i32 > b as i32),
                    Instr::BrI32GtUI(a, c, o) => jump32i!(a, c, o, |a, b| a > b),
                    Instr::BrI32GeSI(a, c, o) => jump32i!(a, c, o, |a, b| a as i32 >= b as i32),
                    Instr::BrI32GeUI(a, c, o) => jump32i!(a, c, o, |a, b| a >= b),
                    Instr::BrI32AndI(a, c, o) => jump32i!(a, c, o, |a, b| a & b != 0),
                    Instr::BrI32AndIZ(a, c, o) => jump32i!(a, c, o, |a, b| a & b == 0),
                    Instr::BrI64Eq(a, b, o) => jump64!(a, b, o, |a, b| a == b),
                    Instr::BrI64Ne(a, b, o) => jump64!(a, b, o, |a, b| a != b),
                    Instr::BrI64LtS(a, b, o) => jump64!(a, b, o, |a, b| (a as i64) < b as i64),
                    Instr::BrI64LtU(a, b, o) => jump64!(a, b, o, |a, b| a < b),
                    Instr::BrI64LeS(a, b, o) => jump64!(a, b, o, |a, b| a as i64 <= b as i64),
                    Instr::BrI64LeU(a, b, o) => jump64!(a, b, o, |a, b| a <= b),
                    Instr::BrI64EqI(a, c, o) => {
                        if r!(a) == i64::from(c) as u64 {
                            jump!(o);
                        }
                    }
                    Instr::BrI64NeI(a, c, o) => {
                        if r!(a) != i64::from(c) as u64 {
                            jump!(o);
                        }
                    }
                    Instr::BrF64Lt(a, b, o) => {
                        if cmpf64!(a, b, |a, b| a < b) {
                            jump!(o);
                        }
                    }
                    Instr::BrF64Le(a, b, o) => {
                        if cmpf64!(a, b, |a, b| a <= b) {
                            jump!(o);
                        }
                    }
                    Instr::BrF64NotLt(a, b, o) => {
                        if !cmpf64!(a, b, |a, b| a < b) {
                            jump!(o);
                        }
                    }
                    Instr::BrF64NotLe(a, b, o) => {
                        if !cmpf64!(a, b, |a, b| a <= b) {
                            jump!(o);
                        }
                    }
                    Instr::LoopLtS(a, b, step) => {
                        count_loop!(a, b, step, |a, b| (a as i32) < b as i32);
                    }
                    Instr::LoopLtU(a, b, step) => count_loop!(a, b, step, |a, b| a < b),
                    Instr::LoopNe(a, b, step) => count_loop!(a, b, step, |a, b| a != b),
                    Instr::BrTable(a, count) => {
                        pc += (r!(a) as u32).min(count - 1) as usize;
                    }
                    // Calls.
                    Instr::Call(first, function) => {
                        self.frames.push(Frame {
                            pc: pc as u32,
                            ..*frame
                        });
                        enter!(function, first);
                    }
                    Instr::CallImport(first, index) => {
                        let slot = self
                            .instance
                            .functions
                            .get(index as usize)
                            .copied()
                            .unwrap_or(NULL);
                        call_slot!(slot, first);
                    }
                    Instr::CallIndirect(first, index, table) => {
                        let slot = table_slot!(index, table, data!());
                        call_slot!(slot, first);
                    }
                    Instr::ReturnCall(first, index) => {
                        let slot = function_slot(frame.instance, &self.instance.functions, index);
                        tail_call!(slot, first);
                    }
                    Instr::ReturnCallIndirect(first, index, table) => {
                        let slot = table_slot!(index, table, data!());
                        tail_call!(slot, first);
                    }
                    Instr::Return0() => leave!(),
                    Instr::Return1(a) => {
                        regs[0] = r!(a);
                        leave!();
                    }
                    Instr::ReturnN(a, count) => {
                        let (a, count) = (usize::from(a), count as usize);
                        if a + count <= WINDOW {
                            regs.copy_within(a..a + count, 0);
                        }
                        leave!();
                    }
                    Instr::Unreachable() => trap!(Trap::Unreachable),
                    // Bulk operations.
                    Instr::MemoryFill(base) => {
                        let start = r!(base) as u32 as usize;
                        let value = r!(base.wrapping_add(1)) as u8;
                        let count = r!(base.wrapping_add(2)) as u32 as usize;
                        let Some(target) = self.bytes.get_mut(start..start + count) else {
                            bounds!(1);
                        };
                        target.fill(value);
                        *self.fuel -= count as i64 / 16;
                        if *self.fuel < 0 {
                            exit!(Exit::Poll);
                        }
                    }
                    Instr::MemoryCopy(base) => {
                        let target = r!(base) as u32 as usize;
                        let source = r!(base.wrapping_add(1)) as u32 as usize;
                        let count = r!(base.wrapping_add(2)) as u32 as usize;
                        let size = self.bytes.len();
                        if source + count > size || target + count > size {
                            bounds!(1);
                        }
                        self.bytes.copy_within(source..source + count, target);
                        *self.fuel -= count as i64 / 16;
                        if *self.fuel < 0 {
                            exit!(Exit::Poll);
                        }
                    }
                    Instr::TableGet(d, index, table) => {
                        let index = r!(index) as u32 as usize;
                        let found = table_in(self.instance, self.tables, table)
                            .and_then(|table| table.elements.get(index));
                        match found {
                            Some(&slot) => r!(d) = slot,
                            None => trap!(Trap::TableOutOfBounds),
                        }
                    }
                    Instr::TableSet(index, value, table) => {
                        let (index, value) = (r!(index) as u32 as usize, r!(value));
                        let slot = table_in(self.instance, self.tables, table)
                            .and_then(|table| table.elements.get_mut(index));
                        match slot {
                            Some(slot) => *slot = value,
                            None => trap!(Trap::TableOutOfBounds),
                        }
                    }
                    Instr::TableSize(d, table) => {
                        r!(d) = table_in(self.instance, self.tables, table as u16)
                            .map_or(0, |table| table.elements.len() as u64);
                    }
                    Instr::TableFill(base, table) => {
                        let start = r!(base) as u32;
                        let value = r!(base.wrapping_add(1));
                        let count = r!(base.wrapping_add(2)) as u32;
                        *self.fuel -= i64::from(count) / 4;
                        let range = start as usize..start as usize + count as usize;
                        let slots = table_in(self.instance, self.tables, table as u16)
                            .and_then(|table| table.elements.get_mut(range));
                        match slots {
                            Some(slots) => slots.fill(value),
                            None => trap!(Trap::TableOutOfBounds),
                        }
                        if *self.fuel < 0 {
                            exit!(Exit::Poll);
                        }
                    }
                    Instr::TableCopy(base, to, from) => {
                        let row = [0, 1, 2].map(|at| r!(base.wrapping_add(at)) as u32);
                        *self.fuel -= i64::from(row[2]) / 4;
                        if let Err(trap) = copy_table(self.instance, self.tables, to, from, row) {
                            trap!(trap);
                        }
                        if *self.fuel < 0 {
                            exit!(Exit::Poll);
                        }
                    }
                    Instr::TableInit(..) => {
                        let table = data!();
                        exit!(Exit::Slow(instr, table));
                    }
                    Instr::MemoryGrow(..)
                    | Instr::MemoryInit(..)
                    | Instr::DataDrop(_)
                    | Instr::ElemDrop(_)
                    | Instr::TableGrow(..)
                    | Instr::Throw(..)
                    | Instr::ThrowRef(_) => exit!(Exit::Slow(instr, 0)),
                    Instr::Data(_) | Instr::Args(..) => {
                        trap!(Trap::Internal("a word that is no instruction"))
                    }
                }
            }
        }
    }
}

/// Sets the state to the start of a function of another instance.
fn switch(
    machine: &mut Machine<'_>,
    target: &Instance,
    frame: &mut Frame,
    instance: u32,
    function: u32,
    first: usize,
) -> Exit {
    let code = match target.module.code(function) {
        Ok(code) => code,
        Err(message) => return Exit::Trap(Trap::Internal(message)),
    };
    if machine.frames.len() >= MAX_FRAMES || first >= STACK {
        return Exit::Trap(Trap::StackOverflow);
    }
    if let Some(locals) = machine
        .stack
        .get_mut(first + code.params as usize..first + code.locals as usize)
    {
        locals.fill(0);
    }
    *machine.fuel -= i64::from(code.cost);
    *frame = Frame {
        instance,
        function,
        pc: 0,
        base: first as u32,
    };
    if *machine.fuel < 0 {
        Exit::Poll
    } else {
        Exit::Switch
    }
}

/// The words of a vector instruction.
#[inline]
fn args(instrs: &[Instr], pc: usize) -> (Reg, Reg, u16) {
    match instrs.get(pc) {
        Some(&Instr::Args(b, c, lane)) => (b, c, lane),
        _ => (0, 0, 0),
    }
}

/// A vector constant.
#[inline]
fn pooled(code: &Code, index: u32) -> u128 {
    let word = |at: u32| u128::from(code.pool.get(at as usize).copied().unwrap_or_default());
    word(index) | word(index + 1) << 64
}

/// A global of an instance.
#[inline]
fn global_of<'a>(
    instance: &Instance,
    globals: &'a mut Arena<Global>,
    index: u32,
) -> Option<&'a mut Global> {
    globals.get_mut(*instance.globals.get(index as usize)?)
}

/// A table of an instance.
#[inline]
fn table_in<'a>(
    instance: &Instance,
    tables: &'a mut Arena<Table>,
    index: u16,
) -> Option<&'a mut Table> {
    tables.get_mut(*instance.tables.get(usize::from(index))?)
}

/// `table.copy`.
fn copy_table(
    instance: &Instance,
    tables: &mut Arena<Table>,
    to: u16,
    from: u16,
    row: [u32; 3],
) -> Result<(), Trap> {
    let [target, source, count] = row.map(|word| word as usize);
    let error = Trap::TableOutOfBounds;
    let number = |index: u16| {
        let number = instance.tables.get(usize::from(index));
        number.copied().ok_or(Trap::Internal("no table"))
    };
    let (to, from) = (number(to)?, number(from)?);
    if to == from {
        let elements = &mut tables.get_mut(to).ok_or(error)?.elements;
        if source + count > elements.len() || target + count > elements.len() {
            return Err(error);
        }
        elements.copy_within(source..source + count, target);
        return Ok(());
    }
    let [to, from] = tables.get_two(to, from).ok_or(error)?;
    let source = from.elements.get(source..source + count).ok_or(error)?;
    let target = to.elements.get_mut(target..target + count).ok_or(error)?;
    target.copy_from_slice(source);
    Ok(())
}
