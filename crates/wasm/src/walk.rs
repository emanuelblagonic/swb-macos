//! The walk over a function body: validation (core specification section
//! 3.3 with the algorithm of its appendix, "Validation Algorithm",
//! <https://webassembly.github.io/spec/core/appendix/algorithm.html>) and,
//! with `EMIT`, the compilation to the code of the interpreter
//! (ADR 0170 section 3). One walk does both, so the compiler never sees a
//! type that the validator did not check.
//!
//! The operand stack of the walk holds for each value its type and where it
//! is ([`Place`]): in its own slot, still in a local (after `local.get`), or
//! a constant. An operator takes its operands from there. A value goes to
//! its own slot when it must: before a block, a call or a jump that carries
//! several values, and before a write to the local that it is in.
//!
//! The work is linear in the size of the body: the values that wait in a
//! local are in a list for the local, so a write finds exactly them.

use crate::code::{Catch, Code, Handler, Instr, MAX_REGISTERS, NULL, Reg, type_name};
use crate::error::{Result, fail};
use crate::module::{Module, value_type};
use crate::names::opcode_name;
use crate::ops::{self, Operator};
use crate::reader::Reader;
use crate::simd::{self, Shape};
use crate::types::{FuncType, ValType, slots_of};

use ValType::{ExnRef, FuncRef, I32, V128};

/// The most locals of a function (the limit of the JavaScript API).
const MAX_LOCALS: u64 = 50_000;
/// The most targets of a `br_table`.
const MAX_BR_TABLE: u32 = 65_520;
/// The deepest nesting of blocks. (No limit of Chromium; the walk does not
/// recurse. It bounds the lists of jumps.)
const MAX_NESTING: usize = 1_000_000;
/// The message for a body whose lists of types are too much work.
pub(crate) const TOO_MUCH_WORK: &str =
    "implementation limit: too many values in block types and calls";

/// Where a value of the operand stack is.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Place {
    /// In its own slot.
    Slot,
    /// In a local, which has not changed since.
    Local(Reg),
    /// Nowhere yet: a constant with this slot value.
    Const(u64),
}

/// A value of the operand stack.
#[derive(Clone, Copy, Debug)]
struct Operand {
    /// The type; `None` for a value of unreachable code.
    ty: Option<ValType>,
    place: Place,
    /// Its own slot.
    slot: Reg,
    /// The operand below it that waits in the same local.
    next: u32,
    /// The offset of the instruction that made it, for the messages.
    at: u32,
}

/// The end of a list of operands.
const NONE: u32 = u32::MAX;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Function,
    Block,
    Loop,
    If,
    Else,
    Try,
    Catch,
    CatchAll,
    TryTable,
}

/// The type of a block.
#[derive(Clone, Copy, Debug)]
enum BlockType {
    Empty,
    Value(ValType),
    Function(u32),
}

/// A place in the code that jumps go to.
#[derive(Debug, Default)]
struct Label {
    /// The position, when it is known.
    position: Option<u32>,
    /// The jumps to it that wait for the position; with [`HANDLER`] the
    /// index of a handler.
    jumps: Vec<u32>,
}

/// Marks a handler in [`Label::jumps`].
const HANDLER: u32 = 1 << 31;

/// A block.
#[derive(Debug)]
struct Control {
    kind: Kind,
    /// The offset of the instruction that starts it.
    at: usize,
    ty: BlockType,
    /// The operands below the block (its parameters are above).
    height: usize,
    /// The slot of the first operand of the block.
    slot: u32,
    /// The slot where the results go (`slot`, but for a handler of `try`,
    /// which keeps the exception in that slot).
    result_slot: u32,
    /// The rest of the block cannot run.
    unreachable: bool,
    /// Whether the code around the block makes instructions.
    live: bool,
    /// The target of a jump to the block.
    label: Label,
    /// The jump over the first part of an `if`.
    otherwise: Label,
    /// The first instruction that a `try` covers.
    start: u32,
    /// The end of the range that a `try` covers, once a handler began.
    covered: Option<u32>,
    /// The handlers of a `try_table`.
    catches: Vec<TableCatch>,
    /// The offset of the last `br_table` that checked its values against the
    /// label.
    checked: usize,
}

/// A handler of a `try_table`.
#[derive(Clone, Copy, Debug)]
struct TableCatch {
    catch: Catch,
    /// The control to which it jumps.
    target: usize,
    /// The slots of the values, and whether a reference comes after them.
    values: u32,
    reference: bool,
}

/// Why a compilation stopped.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Fault {
    /// An offset of a jump does not fit; the wide form does.
    Far,
}

/// The walk over the body of one function.
struct Walk<'m, const EMIT: bool> {
    module: &'m Module,
    bytes: &'m [u8],
    reader: Reader<'m>,
    ty: &'m FuncType,
    /// The locals as runs of one type: the index after the run, the type,
    /// the first index and the first slot.
    locals: Vec<(u32, ValType, u32, u32)>,
    locals_end: u32,
    operands: Vec<Operand>,
    controls: Vec<Control>,
    /// The first free slot.
    top: u32,
    /// The most slots.
    registers: u32,
    /// The values that were checked or moved in lists (block types and calls):
    /// a few bytes can stand for a thousand of them.
    work: u64,
    /// The most of [`Walk::work`]; the walk stops there.
    work_limit: u64,
    /// The opcode and its offset, for the messages.
    op: u32,
    at: usize,
    // The code.
    live: bool,
    /// Without the compare-and-jump instructions, whose offsets have 16
    /// bits.
    wide: bool,
    fault: Option<Fault>,
    code: Vec<Instr>,
    pool: Vec<u64>,
    handlers: Vec<Handler>,
    /// The handlers that jump to the end of the function.
    returns: Label,
    /// The start of the last instruction, if the next may change it.
    last: Option<usize>,
    /// The position of the last label: an earlier instruction stays.
    barrier: usize,
    /// The operands below this index are all in their slots.
    settled: usize,
    /// For each local slot the last operand that waits in it.
    waiting: Vec<u32>,
}

/// Checks a function body. Returns the values that the checks of block types
/// and calls visited ([`Walk::work`]), at most `work_limit`.
pub(crate) fn validate(
    module: &Module,
    bytes: &[u8],
    index: usize,
    work_limit: u64,
) -> Result<u64> {
    walk::<false>(module, bytes, index, false, work_limit).map(|walked| walked.work)
}

/// Compiles a function body (which was validated).
pub(crate) fn compile(module: &Module, index: usize) -> std::result::Result<Code, &'static str> {
    let bytes = &module.bytes;
    let walked = match walk::<true>(module, bytes, index, false, u64::MAX) {
        Ok(walked) if walked.fault.is_some() => walk::<true>(module, bytes, index, true, u64::MAX),
        other => other,
    };
    match walked {
        Ok(walked) if walked.fault.is_none() => Ok(walked.code),
        Ok(_) => Err("a jump that does not fit"),
        Err(_) => Err("a function that is not valid"),
    }
}

/// What a walk gives.
struct Walked {
    code: Code,
    fault: Option<Fault>,
    work: u64,
}

fn walk<const EMIT: bool>(
    module: &Module,
    bytes: &[u8],
    index: usize,
    wide: bool,
    work_limit: u64,
) -> Result<Walked> {
    let function = index as u32 + module.imported_functions;
    let (Some(body), Some(ty)) = (module.bodies.get(index), module.function_type(function)) else {
        return fail(0, "a function without a body");
    };
    let mut walk = Walk::<EMIT> {
        module,
        bytes,
        reader: Reader::new(bytes, body.start, body.end),
        ty,
        locals: Vec::new(),
        locals_end: 0,
        operands: Vec::new(),
        controls: Vec::new(),
        top: 0,
        registers: 0,
        work: 0,
        work_limit,
        op: 0,
        at: body.start,
        live: EMIT,
        wide,
        fault: None,
        code: Vec::new(),
        pool: Vec::new(),
        handlers: Vec::new(),
        returns: Label::default(),
        last: None,
        barrier: 0,
        settled: 0,
        waiting: Vec::new(),
    };
    walk.run()?;
    let params = slots_of(&ty.params);
    let locals = walk.locals_end;
    let code = Code {
        cost: 4 + locals + walk.code.len() as u32,
        instrs: walk.code.into_boxed_slice(),
        pool: walk.pool.into_boxed_slice(),
        handlers: walk.handlers.into_boxed_slice(),
        params,
        locals,
        registers: walk.registers,
    };
    Ok(Walked {
        code,
        fault: walk.fault,
        work: walk.work,
    })
}

impl<'m, const EMIT: bool> Walk<'m, EMIT> {
    fn run(&mut self) -> Result<()> {
        self.read_locals()?;
        self.top = self.locals_end;
        self.registers = self.top;
        if EMIT {
            self.waiting = vec![NONE; self.locals_end as usize];
        }
        self.controls.push(Control {
            kind: Kind::Function,
            at: self.at,
            ty: BlockType::Empty,
            height: 0,
            slot: self.top,
            result_slot: self.top,
            unreachable: false,
            live: EMIT,
            label: Label::default(),
            otherwise: Label::default(),
            start: 0,
            covered: None,
            catches: Vec::new(),
            checked: usize::MAX,
        });
        while !self.controls.is_empty() {
            self.at = self.reader.pos();
            if self.reader.at_end() {
                return fail(self.at, "function body must end with \"end\" opcode");
            }
            let op = self.reader.u8("opcode")?;
            self.op = u32::from(op);
            self.step(op)?;
            if EMIT && self.fault.is_some() {
                return Ok(());
            }
        }
        if !self.reader.at_end() {
            return fail(self.reader.pos(), "trailing code after function end");
        }
        Ok(())
    }

    fn read_locals(&mut self) -> Result<()> {
        let mut index = 0u32;
        let mut slot = 0u32;
        let ty = self.ty;
        for &param in &*ty.params {
            self.add_locals(&mut index, &mut slot, 1, param);
        }
        let groups = self.reader.u32("local decls count")?;
        for _ in 0..groups {
            let at = self.reader.pos();
            let count = self.reader.u32("local count")?;
            if u64::from(index) + u64::from(count) > MAX_LOCALS {
                return fail(at, "local count too large");
            }
            let local = value_type(&mut self.reader)?;
            self.add_locals(&mut index, &mut slot, count, local);
        }
        if slot > MAX_REGISTERS {
            return fail(self.at, "implementation limit: too many vector locals");
        }
        self.locals_end = slot;
        Ok(())
    }

    fn add_locals(&mut self, index: &mut u32, slot: &mut u32, count: u32, ty: ValType) {
        if count == 0 {
            return;
        }
        match self.locals.last_mut() {
            Some(run) if run.1 == ty => run.0 += count,
            _ => self.locals.push((*index + count, ty, *index, *slot)),
        }
        *index += count;
        *slot += count * ty.slots();
    }

    /// The type and the slot of the local that the instruction names.
    #[inline]
    fn local(&mut self) -> Result<(ValType, Reg)> {
        let at = self.reader.pos();
        let index = self.reader.u32("local index")?;
        let run = match self.locals.first() {
            Some(run) if index < run.0 => Some(run),
            _ => {
                let place = self.locals.partition_point(|run| run.0 <= index);
                self.locals.get(place)
            }
        };
        match run {
            Some(&(_, ty, first, slot)) => Ok((ty, (slot + (index - first) * ty.slots()) as Reg)),
            None => fail(at, format!("invalid local index: {index}")),
        }
    }

    /// Counts a visit of `values` values in a list.
    #[inline]
    fn spend(&mut self, values: usize) -> Result<()> {
        self.work += values as u64;
        if self.work > self.work_limit {
            return fail(self.at, TOO_MUCH_WORK);
        }
        Ok(())
    }

    // --- The operand stack ---

    /// Pushes a value that is in its own slot, which it returns.
    #[inline]
    fn push(&mut self, ty: ValType) -> Result<Reg> {
        self.push_operand(Some(ty), Place::Slot)
    }

    #[inline]
    fn push_operand(&mut self, ty: Option<ValType>, place: Place) -> Result<Reg> {
        let slot = self.top as Reg;
        self.top += ty.map_or(1, ValType::slots);
        if self.top > MAX_REGISTERS {
            return fail(self.at, "implementation limit: too many operands");
        }
        self.registers = self.registers.max(self.top);
        self.operands.push(Operand {
            ty,
            place,
            slot,
            next: NONE,
            at: self.at as u32,
        });
        Ok(slot)
    }

    /// The height of the current block.
    #[inline]
    fn floor(&self) -> (usize, bool) {
        self.controls
            .last()
            .map_or((0, false), |control| (control.height, control.unreachable))
    }

    /// Checks that the top operands have these types.
    #[inline]
    fn need(&self, types: &[ValType]) -> Result<()> {
        self.need_count(types.len())?;
        let (height, _) = self.floor();
        let first = self.operands.len() as isize - types.len() as isize;
        for (index, &ty) in types.iter().enumerate() {
            let place = first + index as isize;
            // The operands that unreachable code does not have fit any type.
            if place >= height as isize
                && let Some(operand) = self.operands.get(place as usize)
                && let Some(found) = operand.ty
                && found != ty
            {
                return self.wrong_type(index, ty.name(), operand);
            }
        }
        Ok(())
    }

    /// Checks that the block has `count` operands.
    #[inline]
    fn need_count(&self, count: usize) -> Result<()> {
        let (height, unreachable) = self.floor();
        let found = self.operands.len() - height;
        if found < count && !unreachable {
            return self.too_few(count, found);
        }
        Ok(())
    }

    /// Takes the top operand off after [`Self::need`]; one without a type for
    /// an operand that unreachable code does not have.
    #[inline]
    fn pop(&mut self) -> Operand {
        if self.operands.len() <= self.floor().0 {
            return Operand {
                ty: None,
                place: Place::Slot,
                slot: self.top as Reg,
                next: NONE,
                at: self.at as u32,
            };
        }
        self.take_top()
    }

    /// Removes the top operand, which exists.
    #[inline]
    fn take_top(&mut self) -> Operand {
        let operand = self.operands.pop().unwrap_or(Operand {
            ty: None,
            place: Place::Slot,
            slot: self.top as Reg,
            next: NONE,
            at: 0,
        });
        self.top = u32::from(operand.slot);
        if EMIT {
            self.settled = self.settled.min(self.operands.len());
            if let Place::Local(local) = operand.place
                && let Some(head) = self.waiting.get_mut(usize::from(local))
            {
                *head = operand.next;
            }
        }
        operand
    }

    #[cold]
    #[inline(never)]
    fn too_few<T>(&self, need: usize, got: usize) -> Result<T> {
        fail(
            self.at,
            format!(
                "not enough arguments on the stack for {} (need {need}, got {got})",
                opcode_name(self.op)
            ),
        )
    }

    #[cold]
    #[inline(never)]
    fn wrong_type<T>(&self, index: usize, expected: &str, operand: &Operand) -> Result<T> {
        let mut reader = Reader::new(self.bytes, operand.at as usize, self.reader.end());
        let mut producer = u32::from(reader.u8("opcode")?);
        if matches!(producer, 0xFC | 0xFD) {
            producer = producer << 16 | reader.u32("opcode")?;
        }
        fail(
            operand.at as usize,
            format!(
                "{}[{index}] expected type {expected}, found {} of type {}",
                opcode_name(self.op),
                opcode_name(producer),
                type_name(operand.ty)
            ),
        )
    }

    /// Takes off the only operand of an instruction.
    #[inline]
    fn pop1(&mut self, ty: ValType) -> Result<Operand> {
        self.need(&[ty])?;
        Ok(self.pop())
    }

    /// Takes off the two operands of an instruction.
    #[inline]
    fn pop2(&mut self, a: ValType, b: ValType) -> Result<(Operand, Operand)> {
        self.need(&[a, b])?;
        let b = self.pop();
        Ok((self.pop(), b))
    }

    /// Takes off values of these types and forgets them.
    fn pop_types(&mut self, types: &[ValType]) -> Result<()> {
        self.spend(types.len())?;
        self.need(types)?;
        for _ in types {
            self.pop();
        }
        Ok(())
    }

    fn push_types(&mut self, types: &[ValType]) -> Result<()> {
        self.spend(types.len())?;
        for &ty in types {
            self.push(ty)?;
        }
        Ok(())
    }

    /// Takes off the operands above `height`.
    fn drop_to(&mut self, height: usize) {
        while self.operands.len() > height {
            self.take_top();
        }
    }

    /// The rest of the block cannot run.
    fn set_unreachable(&mut self) {
        let (height, _) = self.floor();
        self.drop_to(height);
        if let Some(control) = self.controls.last_mut() {
            control.unreachable = true;
        }
        self.live = false;
    }

    // --- The code ---

    #[inline]
    fn emit(&mut self, instr: Instr) {
        if EMIT && self.live {
            self.last = Some(self.code.len());
            self.code.push(instr);
        }
    }

    /// Adds a word that belongs to the last instruction.
    #[inline]
    fn emit_data(&mut self, data: Instr) {
        if EMIT && self.live {
            self.code.push(data);
        }
    }

    /// Adds an instruction with one word after it.
    fn emit_with(&mut self, instr: Instr, data: u32) {
        self.emit(instr);
        self.emit_data(Instr::Data(data));
    }

    /// The index of a value in the pool.
    fn pooled(&mut self, value: u64) -> u32 {
        self.pool.push(value);
        self.pool.len() as u32 - 1
    }

    /// Writes a constant to a register.
    fn emit_const(&mut self, dst: Reg, value: u64) {
        if !(EMIT && self.live) {
            return;
        }
        let instr = if let Ok(value) = u32::try_from(value) {
            Instr::Const32(dst, value)
        } else if let Ok(value) = i32::try_from(value as i64) {
            Instr::ConstI64(dst, value)
        } else {
            let index = self.pooled(value);
            Instr::ConstPool(dst, index)
        };
        self.emit(instr);
    }

    /// Copies a value of the type from one register to another.
    fn emit_copy(&mut self, ty: Option<ValType>, dst: Reg, src: Reg) {
        if dst != src {
            self.emit(if ty == Some(V128) {
                Instr::Copy128(dst, src)
            } else {
                Instr::Copy(dst, src)
            });
        }
    }

    /// Writes an operand to a register.
    fn emit_move(&mut self, dst: Reg, operand: &Operand) {
        match operand.place {
            Place::Slot => self.emit_copy(operand.ty, dst, operand.slot),
            Place::Local(local) => self.emit_copy(operand.ty, dst, local),
            Place::Const(value) => self.emit_const(dst, value),
        }
    }

    /// The register of an operand that was taken off; a constant goes to
    /// its slot.
    #[inline]
    fn reg(&mut self, operand: &Operand) -> Reg {
        match operand.place {
            Place::Slot => operand.slot,
            Place::Local(local) => local,
            Place::Const(value) => {
                self.emit_const(operand.slot, value);
                operand.slot
            }
        }
    }

    /// Puts the top `count` operands into their slots.
    fn settle_top(&mut self, count: usize) {
        if !(EMIT && self.live) {
            return;
        }
        let first = self.operands.len().saturating_sub(count);
        for index in (first..self.operands.len()).rev() {
            let Some(&operand) = self.operands.get(index) else {
                break;
            };
            if operand.place == Place::Slot {
                continue;
            }
            if let Place::Local(local) = operand.place
                && let Some(head) = self.waiting.get_mut(usize::from(local))
            {
                *head = operand.next;
            }
            self.emit_move(operand.slot, &operand);
            if let Some(operand) = self.operands.get_mut(index) {
                operand.place = Place::Slot;
                operand.next = NONE;
            }
        }
    }

    /// Puts all operands into their slots.
    fn settle(&mut self) {
        if EMIT && self.live {
            self.settle_top(self.operands.len() - self.settled.min(self.operands.len()));
            self.settled = self.operands.len();
        }
    }

    /// Puts the operands that wait in a local into their slots, before the
    /// local changes.
    fn settle_local(&mut self, local: Reg) {
        if !(EMIT && self.live) {
            return;
        }
        let Some(head) = self.waiting.get_mut(usize::from(local)) else {
            return;
        };
        let mut index = std::mem::replace(head, NONE);
        while index != NONE {
            let Some(operand) = self.operands.get_mut(index as usize) else {
                return;
            };
            index = operand.next;
            operand.place = Place::Slot;
            operand.next = NONE;
            let (ty, slot) = (operand.ty, operand.slot);
            self.emit_copy(ty, slot, local);
        }
    }

    /// The last instruction, if it writes the slot of `operand` and the
    /// value was only made for it.
    fn producer(&self, operand: &Operand) -> Option<(usize, Instr)> {
        if !(EMIT && self.live) || operand.place != Place::Slot {
            return None;
        }
        let index = self.last?;
        let mut instr = *self.code.get(index)?;
        (*instr.dst_mut()? == operand.slot).then_some((index, instr))
    }

    /// Removes the last instruction (and its words).
    fn unemit(&mut self, index: usize) {
        self.code.truncate(index);
        self.last = None;
    }

    // --- Labels ---

    /// Here is a target of jumps.
    fn bind(&mut self, label: &mut Label) {
        if !EMIT {
            return;
        }
        let position = self.code.len() as u32;
        label.position = Some(position);
        for jump in std::mem::take(&mut label.jumps) {
            self.patch(jump, position);
        }
        self.last = None;
        self.barrier = self.code.len();
    }

    fn patch(&mut self, jump: u32, position: u32) {
        if jump & HANDLER != 0 {
            if let Some(handler) = self.handlers.get_mut((jump & !HANDLER) as usize) {
                handler.target = position;
            }
            return;
        }
        let offset = (i64::from(position) - i64::from(jump)) as i32;
        let Some(instr) = self.code.get_mut(jump as usize) else {
            return;
        };
        if matches!(
            instr,
            Instr::LoopLtS(..) | Instr::LoopLtU(..) | Instr::LoopNe(..)
        ) {
            if let Some(word) = self.code.get_mut(jump as usize + 1) {
                *word = Instr::Data(offset as u32);
            }
        } else if !ops::set_offset(instr, offset) {
            self.fault = Some(Fault::Far);
        }
    }

    /// Lets the instruction at `jump` go to a label.
    fn jump_to(&mut self, label: &mut Label, jump: u32) {
        match label.position {
            Some(position) => self.patch(jump, position),
            None => label.jumps.push(jump),
        }
    }

    /// Lets the instruction at `jump` go to the block `target` of the
    /// controls.
    fn jump_to_control(&mut self, target: usize, jump: u32) {
        let Some(control) = self.controls.get_mut(target) else {
            return;
        };
        let mut label = std::mem::take(&mut control.label);
        self.jump_to(&mut label, jump);
        if let Some(control) = self.controls.get_mut(target) {
            control.label = label;
        }
    }

    /// Emits the jump that depends on an operand that was taken off and
    /// returns its position.
    fn emit_condition(&mut self, condition: &Operand, negate: bool) -> u32 {
        if !(EMIT && self.live) {
            return 0;
        }
        if !self.wide
            && let Some((index, compare)) = self.producer(condition)
            && let Some(jump) = ops::compare_jump(compare, negate)
        {
            self.unemit(index);
            let position = self.fuse_before(jump);
            return position;
        }
        let register = self.reg(condition);
        self.emit(if negate {
            Instr::BrIfZ(register, 0)
        } else {
            Instr::BrIf(register, 0)
        });
        self.code.len() as u32 - 1
    }

    /// Emits a compare-and-jump, joined with the instruction before it where
    /// a joined form exists.
    fn fuse_before(&mut self, jump: Instr) -> u32 {
        let before = self
            .code
            .len()
            .checked_sub(1)
            .filter(|&index| index >= self.barrier)
            .and_then(|index| Some((index, *self.code.get(index)?)));
        if let Some((index, before)) = before {
            let joined = match (before, jump) {
                // The `and` wrote a slot that nothing else reads.
                (Instr::I32AndI(dst, a, mask), Instr::BrI32EqI(b, 0, _))
                    if dst == b && u32::from(dst) >= self.locals_end =>
                {
                    Some((Instr::BrI32AndIZ(a, mask, 0), false))
                }
                (Instr::I32AndI(dst, a, mask), Instr::BrI32NeI(b, 0, _))
                    if dst == b && u32::from(dst) >= self.locals_end =>
                {
                    Some((Instr::BrI32AndI(a, mask, 0), false))
                }
                (Instr::I32AddI(dst, a, step), Instr::BrI32LtS(b, limit, _))
                    if dst == a && a == b && limit != a =>
                {
                    Some((Instr::LoopLtS(a, limit, step), true))
                }
                (Instr::I32AddI(dst, a, step), Instr::BrI32LtU(b, limit, _))
                    if dst == a && a == b && limit != a =>
                {
                    Some((Instr::LoopLtU(a, limit, step), true))
                }
                (Instr::I32AddI(dst, a, step), Instr::BrI32Ne(b, limit, _))
                    if dst == a && (a == b) != (a == limit) =>
                {
                    let limit = if a == b { limit } else { b };
                    Some((Instr::LoopNe(a, limit, step), true))
                }
                _ => None,
            };
            if let Some((joined, with_data)) = joined {
                self.unemit(index);
                let position = self.code.len() as u32;
                self.emit(joined);
                if with_data {
                    self.emit_data(Instr::Data(0));
                }
                return position;
            }
        }
        let position = self.code.len() as u32;
        self.emit(jump);
        position
    }

    // --- Blocks ---

    fn block_type(&mut self) -> Result<BlockType> {
        let at = self.reader.pos();
        match self.reader.peek() {
            Some(0x40) => {
                self.reader.u8("block type")?;
                Ok(BlockType::Empty)
            }
            Some(byte) if byte & 0xC0 == 0x40 => {
                Ok(BlockType::Value(value_type(&mut self.reader)?))
            }
            _ => {
                let index = self.reader.i33("block type index")?;
                match u32::try_from(index) {
                    Ok(index) if self.module.ty(index).is_some() => Ok(BlockType::Function(index)),
                    Err(_) => fail(at, format!("invalid block type {index}")),
                    _ => fail(
                        at,
                        format!("block type index {index} is not a signature definition"),
                    ),
                }
            }
        }
    }

    fn params_of(&self, ty: BlockType) -> &'m [ValType] {
        match ty {
            BlockType::Function(index) => {
                let module: &'m Module = self.module;
                module.ty(index).map_or(&[], |ty| &ty.params)
            }
            _ => &[],
        }
    }

    fn results_of(&self, ty: BlockType) -> &'m [ValType] {
        match ty {
            BlockType::Function(index) => {
                let module: &'m Module = self.module;
                module.ty(index).map_or(&[], |ty| &ty.results)
            }
            BlockType::Value(ty) => ty.single(),
            BlockType::Empty => &[],
        }
    }

    /// The results of a block of the controls.
    fn end_types(&self, control: &Control) -> &'m [ValType] {
        if control.kind == Kind::Function {
            &self.ty.results
        } else {
            self.results_of(control.ty)
        }
    }

    /// The values that a jump to a block carries.
    fn label_types(&self, target: usize) -> &'m [ValType] {
        match self.controls.get(target) {
            Some(control) if control.kind == Kind::Loop => self.params_of(control.ty),
            Some(control) => self.end_types(control),
            None => &[],
        }
    }

    /// The control that a branch depth names.
    fn depth(&mut self) -> Result<usize> {
        let at = self.reader.pos();
        let depth = self.reader.u32("branch depth")? as usize;
        match self.controls.len().checked_sub(depth + 1) {
            Some(target) => Ok(target),
            None => fail(at, format!("invalid branch depth: {depth}")),
        }
    }

    /// Starts a block whose parameters are on the stack.
    fn open(&mut self, kind: Kind, ty: BlockType) -> Result<()> {
        if self.controls.len() >= MAX_NESTING {
            return fail(self.at, "implementation limit: too many nested blocks");
        }
        self.settle();
        let params = self.params_of(ty);
        self.pop_types(params)?;
        let height = self.operands.len();
        let slot = self.top;
        self.push_types(params)?;
        self.settled = self.operands.len();
        self.controls.push(Control {
            kind,
            at: self.at,
            ty,
            height,
            slot,
            result_slot: slot,
            unreachable: false,
            live: self.live,
            label: Label::default(),
            otherwise: Label::default(),
            start: self.code.len() as u32,
            covered: None,
            catches: Vec::new(),
            checked: usize::MAX,
        });
        Ok(())
    }

    /// Checks that the stack holds exactly the results of the block, moves
    /// them to their slots and removes them.
    fn finish_part(&mut self) -> Result<()> {
        let Some(control) = self.controls.last() else {
            return fail(self.at, "no block");
        };
        let types = self.end_types(control);
        let (height, unreachable) = (control.height, control.unreachable);
        let (result_slot, slot) = (control.result_slot, control.slot);
        let is_function = control.kind == Kind::Function;
        let found = self.operands.len() - height;
        if found > types.len() || (found < types.len() && !unreachable) {
            return fail(
                self.at,
                format!(
                    "expected {} elements on the stack for fallthru, found {found}",
                    types.len()
                ),
            );
        }
        self.check_top(types, "fallthru")?;
        if is_function {
            self.emit_return(types);
        } else {
            self.settle_top(found);
            let count = slots_of(types);
            if result_slot != slot && count > 0 {
                self.emit(Instr::CopyRange(
                    result_slot as Reg,
                    slot as Reg,
                    count as u16,
                ));
            }
        }
        self.drop_to(height);
        Ok(())
    }

    /// Checks the types of the top operands without taking them off.
    fn check_top(&mut self, types: &[ValType], what: &str) -> Result<()> {
        self.spend(types.len())?;
        let (height, unreachable) = self.floor();
        let found = self.operands.len() - height;
        if found < types.len() && !unreachable {
            return fail(
                self.at,
                format!(
                    "expected {} elements on the stack for {what}, found {found}",
                    types.len()
                ),
            );
        }
        for (index, &expected) in types.iter().enumerate().rev() {
            let below = types.len() - index;
            if below > found {
                break;
            }
            let ty = self
                .operands
                .get(self.operands.len() - below)
                .and_then(|operand| operand.ty);
            if let Some(ty) = ty
                && ty != expected
            {
                return fail(
                    self.at,
                    format!("type error in {what}[{index}] (expected {expected}, got {ty})"),
                );
            }
        }
        Ok(())
    }

    fn end(&mut self) -> Result<()> {
        let Some(control) = self.controls.last() else {
            return fail(self.at, "no block");
        };
        let kind = control.kind;
        if kind == Kind::If && self.params_of(control.ty) != self.end_types(control) {
            return fail(
                control.at,
                "start-arity and end-arity of one-armed if must match",
            );
        }
        self.finish_part()?;
        let index = self.controls.len() - 1;
        let Some(mut control) = self.controls.pop() else {
            return fail(self.at, "no block");
        };
        if kind == Kind::Function {
            self.finish_function(&control);
            return Ok(());
        }
        if matches!(kind, Kind::Catch | Kind::CatchAll) {
            // The exception that the handler keeps.
            self.take_top();
        }
        self.live = control.live;
        self.top = control.result_slot;
        if kind == Kind::TryTable && EMIT && self.live {
            self.table_handlers(index, &control);
        }
        if kind == Kind::If {
            self.bind(&mut control.otherwise);
        }
        if kind == Kind::Loop {
            self.last = None;
            self.barrier = self.code.len();
        } else {
            self.bind(&mut control.label);
        }
        // The messages name the start of the block for its results.
        self.at = control.at;
        self.push_types(self.results_of(control.ty))?;
        self.settled = self.operands.len();
        Ok(())
    }

    /// The end of the code: the return of a handler that jumps to the end of
    /// the function, whose values are in the first slots of the operands.
    fn finish_function(&mut self, control: &Control) {
        if !EMIT || self.returns.jumps.is_empty() {
            return;
        }
        self.live = true;
        let mut label = std::mem::take(&mut self.returns);
        self.bind(&mut label);
        let count = slots_of(&self.ty.results);
        self.emit(Instr::ReturnN(control.slot as Reg, count));
    }

    fn else_(&mut self) -> Result<()> {
        match self.controls.last().map(|control| control.kind) {
            Some(Kind::If) => {}
            Some(Kind::Else) => return fail(self.at, "else already present for if"),
            _ => return fail(self.at, "else does not match an if"),
        }
        self.finish_part()?;
        if EMIT && self.live {
            let jump = self.code.len() as u32;
            self.emit(Instr::Br(0));
            self.jump_to_control(self.controls.len() - 1, jump);
        }
        let Some(control) = self.controls.last_mut() else {
            return fail(self.at, "no block");
        };
        control.kind = Kind::Else;
        control.unreachable = false;
        let mut otherwise = std::mem::take(&mut control.otherwise);
        let ty = control.ty;
        self.live = control.live;
        self.bind(&mut otherwise);
        self.push_types(self.params_of(ty))?;
        self.settled = self.operands.len();
        Ok(())
    }

    // --- Jumps ---

    /// Whether a jump to a block must move the values that it carries, which
    /// are the top `count` operands: it need not when they are in the slots
    /// of the block's values.
    fn needs_moves(&self, target: usize, count: usize) -> bool {
        let Some(control) = self.controls.get(target) else {
            return false;
        };
        if count == 0 {
            return false;
        }
        let first = self.operands.len().saturating_sub(count);
        let Some(operands) = self.operands.get(first..) else {
            return true;
        };
        operands
            .first()
            .is_none_or(|operand| u32::from(operand.slot) != control.result_slot)
            || operands.iter().any(|operand| operand.place != Place::Slot)
    }

    /// Emits the jump to a block with the values of `types`, which are the
    /// top operands and stay.
    fn emit_jump(&mut self, target: usize, types: &[ValType]) {
        if !(EMIT && self.live) {
            return;
        }
        if target == 0 {
            self.emit_return(types);
            return;
        }
        let slot = self
            .controls
            .get(target)
            .map_or(0, |control| control.result_slot as Reg);
        if self.needs_moves(target, types.len()) {
            self.emit_moves(slot, types);
        }
        let jump = self.code.len() as u32;
        self.emit(Instr::Br(0));
        self.jump_to_control(target, jump);
    }

    /// Copies the top operands, which have these types, to the slots from
    /// `slot` on. More than one operand must be settled.
    fn emit_moves(&mut self, slot: Reg, types: &[ValType]) {
        let first = self.operands.len().saturating_sub(types.len());
        let Some(&operand) = self.operands.get(first) else {
            return;
        };
        if types.len() == 1 {
            self.emit_move(slot, &operand);
        } else if operand.slot != slot {
            let count = slots_of(types) as u16;
            self.emit(Instr::CopyRange(slot, operand.slot, count));
        }
    }

    /// Emits the return of the top operands.
    fn emit_return(&mut self, types: &[ValType]) {
        if !(EMIT && self.live) {
            return;
        }
        if types.len() > 1 {
            self.settle_top(types.len());
        }
        let first = self.operands.len().saturating_sub(types.len());
        let operand = self.operands.get(first).copied();
        match (operand, types) {
            (_, []) => self.emit(Instr::Return0()),
            (Some(operand), [ty]) => {
                let register = self.reg(&operand);
                self.emit(if *ty == V128 {
                    Instr::ReturnN(register, 2)
                } else {
                    Instr::Return1(register)
                });
            }
            (Some(operand), _) => self.emit(Instr::ReturnN(operand.slot, slots_of(types))),
            (None, _) => {}
        }
    }

    fn br(&mut self) -> Result<()> {
        let target = self.depth()?;
        let types = self.label_types(target);
        self.check_top(types, "branch")?;
        if types.len() > 1 {
            self.settle_top(types.len());
        }
        self.emit_jump(target, types);
        self.set_unreachable();
        Ok(())
    }

    fn br_if(&mut self) -> Result<()> {
        let target = self.depth()?;
        let condition = self.pop1(I32)?;
        let types = self.label_types(target);
        self.check_top(types, "branch")?;
        if types.len() > 1 {
            self.settle_top(types.len());
        }
        if EMIT && self.live {
            if target != 0 && !self.needs_moves(target, types.len()) {
                let jump = self.emit_condition(&condition, false);
                self.jump_to_control(target, jump);
            } else {
                let mut skip = Label::default();
                let jump = self.emit_condition(&condition, true);
                self.jump_to(&mut skip, jump);
                self.emit_jump(target, types);
                self.bind(&mut skip);
            }
        }
        // In unreachable code the values that were not there now have the
        // types of the label.
        let (height, unreachable) = self.floor();
        if unreachable && self.operands.len() - height < types.len() {
            self.pop_types(types)?;
            self.push_types(types)?;
        }
        Ok(())
    }

    fn br_table(&mut self) -> Result<()> {
        let at = self.reader.pos();
        let count = self.reader.u32("table count")?;
        if count > MAX_BR_TABLE {
            return fail(
                at,
                format!("invalid table count (> max br_table size): {count}"),
            );
        }
        let index = self.pop1(I32)?;
        let index = self.reg(&index);
        let mut arity = None;
        // The jumps that need moves go to a common place for each target.
        let mut stubs: Vec<(usize, u32)> = Vec::new();
        let mut settled = false;
        for _ in 0..=count {
            let at = self.reader.pos();
            let target = self.depth()?;
            let types = self.label_types(target);
            match arity {
                None => arity = Some(types.len()),
                Some(arity) if arity != types.len() => {
                    return fail(
                        at,
                        format!("br_table: label arity inconsistent with previous arity {arity}"),
                    );
                }
                Some(_) => {}
            }
            if let Some(control) = self.controls.get_mut(target)
                && control.checked != self.at
            {
                control.checked = self.at;
                self.check_top(types, "branch")?;
            }
            if !(EMIT && self.live) {
                continue;
            }
            if !settled {
                settled = true;
                self.settle_top(types.len());
                self.emit(Instr::BrTable(index, count + 1));
            }
            let jump = self.code.len() as u32;
            self.emit(Instr::Br(0));
            if target == 0 || self.needs_moves(target, types.len()) {
                stubs.push((target, jump));
            } else {
                self.jump_to_control(target, jump);
            }
        }
        stubs.sort_unstable();
        let mut last = None;
        for (target, jump) in stubs {
            let position = match last {
                Some((same, position)) if same == target => position,
                _ => {
                    let position = self.code.len() as u32;
                    last = Some((target, position));
                    self.emit_jump(target, self.label_types(target));
                    position
                }
            };
            self.patch(jump, position);
        }
        self.set_unreachable();
        Ok(())
    }

    // --- Exceptions ---

    /// Adds a handler that jumps to a control.
    fn add_handler(&mut self, handler: Handler, target: usize) {
        let jump = self.handlers.len() as u32 | HANDLER;
        self.handlers.push(handler);
        if target == 0 {
            self.returns.jumps.push(jump);
        } else {
            self.jump_to_control(target, jump);
        }
    }

    /// The handlers of a `try_table` that ends here.
    fn table_handlers(&mut self, depth: usize, control: &Control) {
        let end = self.code.len() as u32;
        for catch in &control.catches {
            let slot = self
                .controls
                .get(catch.target)
                .map_or(0, |target| target.result_slot);
            let slots = slot + catch.values + u32::from(catch.reference);
            self.registers = self.registers.max(slots);
            self.add_handler(
                Handler {
                    start: control.start,
                    end,
                    catch: catch.catch,
                    target: 0,
                    values: slot as Reg,
                    reference: catch.reference.then_some((slot + catch.values) as Reg),
                    depth: depth as u32,
                },
                catch.target,
            );
        }
    }

    fn tag(&mut self) -> Result<(u32, &'m FuncType)> {
        let at = self.reader.pos();
        let index = self.reader.u32("tag index")?;
        let module: &'m Module = self.module;
        match module.tag_type(index) {
            Some(ty) => Ok((index, ty)),
            None => fail(at, format!("Invalid tag index: {index}")),
        }
    }

    fn try_table(&mut self) -> Result<()> {
        let ty = self.block_type()?;
        let count = self.reader.u32("catch table")?;
        let mut catches = Vec::new();
        for _ in 0..count {
            let at = self.reader.pos();
            let kind = self.reader.u8("catch kind")?;
            let (catch, values): (Catch, &[ValType]) = match kind {
                0 | 1 => {
                    let (index, ty) = self.tag()?;
                    (Catch::Tag(index), &ty.params)
                }
                2 | 3 => (Catch::All, &[]),
                _ => return fail(at, "invalid catch kind in try table"),
            };
            let target = self.depth()?;
            let reference = kind & 1 != 0;
            self.spend(values.len() + 1)?;
            let mut carried = values.to_vec();
            if reference {
                carried.push(ExnRef);
            }
            if carried != self.label_types(target) {
                return fail(at, "type error in the values of a catch clause");
            }
            // The values can go to slots above all operands of the function.
            let first = self.controls.get(target).map_or(0, |it| it.result_slot);
            if first + slots_of(&carried) > MAX_REGISTERS {
                return fail(at, "implementation limit: too many operands");
            }
            catches.push(TableCatch {
                catch,
                target,
                values: slots_of(values),
                reference,
            });
        }
        self.open(Kind::TryTable, ty)?;
        if let Some(control) = self.controls.last_mut() {
            control.catches = catches;
        }
        Ok(())
    }

    /// `catch` and `catch_all` of a `try`.
    fn catch(&mut self, all: bool) -> Result<()> {
        let kind = self.controls.last().map(|control| control.kind);
        if !matches!(kind, Some(Kind::Try | Kind::Catch)) {
            return fail(self.at, "catch does not match a try");
        }
        let (catch, values): (Catch, &[ValType]) = if all {
            (Catch::All, &[])
        } else {
            let (index, ty) = self.tag()?;
            (Catch::Tag(index), &ty.params)
        };
        self.finish_part()?;
        let target = self.controls.len() - 1;
        if EMIT && self.live {
            let jump = self.code.len() as u32;
            self.emit(Instr::Br(0));
            self.jump_to_control(target, jump);
        }
        let position = self.code.len() as u32;
        let first = kind == Some(Kind::Try);
        let Some(control) = self.controls.last_mut() else {
            return fail(self.at, "no block");
        };
        control.kind = if all { Kind::CatchAll } else { Kind::Catch };
        control.unreachable = false;
        let end = *control.covered.get_or_insert(position);
        let (start, slot, live) = (control.start, control.result_slot, control.live);
        self.live = live;
        self.top = slot;
        if first {
            // The exception stays in the first slot of the block, for
            // `rethrow`.
            self.push(ExnRef)?;
            let top = self.top;
            if let Some(control) = self.controls.last_mut() {
                control.height += 1;
                control.slot = top;
            }
        } else {
            self.top = slot + 1;
        }
        if EMIT && live {
            self.last = None;
            self.barrier = self.code.len();
            self.handlers.push(Handler {
                start,
                end,
                catch,
                target: position,
                values: (slot + 1) as Reg,
                reference: Some(slot as Reg),
                depth: target as u32,
            });
        }
        self.push_types(values)?;
        self.settled = self.operands.len();
        Ok(())
    }

    fn delegate(&mut self) -> Result<()> {
        if self.controls.last().map(|control| control.kind) != Some(Kind::Try) {
            return fail(self.at, "delegate does not match a try");
        }
        let at = self.reader.pos();
        let depth = self.reader.u32("branch depth")? as usize;
        let index = self.controls.len() - 1;
        let Some(target) = index.checked_sub(depth + 1) else {
            return fail(at, format!("invalid branch depth: {depth}"));
        };
        let start = self.controls.last().map_or(0, |control| control.start);
        let live = self.controls.last().is_some_and(|control| control.live);
        self.end()?;
        if EMIT && live {
            self.handlers.push(Handler {
                start,
                end: self.code.len() as u32,
                catch: Catch::Delegate(target as u32),
                target: 0,
                values: 0,
                reference: None,
                depth: index as u32,
            });
        }
        Ok(())
    }

    fn rethrow(&mut self) -> Result<()> {
        let at = self.reader.pos();
        let target = self.depth()?;
        let Some(control) = self
            .controls
            .get(target)
            .filter(|control| matches!(control.kind, Kind::Catch | Kind::CatchAll))
        else {
            return fail(at, "rethrow not targeting catch or catch-all");
        };
        let slot = control.result_slot as Reg;
        self.emit(Instr::ThrowRef(slot));
        self.set_unreachable();
        Ok(())
    }

    // --- Calls ---

    /// Takes the arguments of a call off; their slots, in one row, begin at
    /// the result.
    fn arguments(&mut self, params: &[ValType]) -> Result<Reg> {
        self.settle_top(params.len());
        self.pop_types(params)?;
        Ok(self.top as Reg)
    }

    fn call(&mut self, tail: bool) -> Result<()> {
        let at = self.reader.pos();
        let index = self.reader.u32("function index")?;
        let module: &'m Module = self.module;
        let Some(ty) = module.function_type(index) else {
            return fail(at, format!("function index #{index} is out of bounds"));
        };
        let base = self.arguments(&ty.params)?;
        if tail {
            self.check_tail(ty)?;
            self.emit(Instr::ReturnCall(base, index));
            self.after_tail_call(ty);
        } else {
            self.emit(match index.checked_sub(module.imported_functions) {
                Some(own) => Instr::Call(base, own),
                None => Instr::CallImport(base, index),
            });
            self.push_types(&ty.results)?;
        }
        Ok(())
    }

    fn call_indirect(&mut self, tail: bool) -> Result<()> {
        let at = self.reader.pos();
        let index = self.reader.u32("signature index")?;
        let module: &'m Module = self.module;
        let Some(ty) = module.ty(index) else {
            return fail(at, format!("invalid signature index: {index}"));
        };
        let table = self.table()?;
        if module
            .tables
            .get(usize::from(table))
            .map(|table| table.ty.element)
            != Some(FuncRef)
        {
            return fail(at, "call_indirect: immediate table of non-funcref type");
        }
        let callee = self.pop1(I32)?;
        let callee = self.reg(&callee);
        let base = self.arguments(&ty.params)?;
        if tail {
            self.check_tail(ty)?;
            self.emit_with(Instr::ReturnCallIndirect(base, callee, table), index);
            self.after_tail_call(ty);
        } else {
            self.emit_with(Instr::CallIndirect(base, callee, table), index);
            self.push_types(&ty.results)?;
        }
        Ok(())
    }

    fn check_tail(&mut self, ty: &FuncType) -> Result<()> {
        self.spend(ty.results.len())?;
        if ty.results != self.ty.results {
            return fail(
                self.at,
                format!("{}: tail call type error", opcode_name(self.op)),
            );
        }
        Ok(())
    }

    /// After a tail call of a function of the host, which returns here with
    /// its results in the first slots.
    fn after_tail_call(&mut self, ty: &FuncType) {
        self.emit(Instr::ReturnN(0, slots_of(&ty.results)));
        self.set_unreachable();
    }

    /// The table that an instruction names.
    fn table(&mut self) -> Result<u16> {
        let at = self.reader.pos();
        let index = self.reader.u32("table index")?;
        if index as usize >= self.module.tables.len() {
            return fail(
                at,
                format!(
                    "table index {index} exceeds number of tables ({})",
                    self.module.tables.len()
                ),
            );
        }
        match u16::try_from(index) {
            Ok(index) => Ok(index),
            Err(_) => fail(at, "implementation limit: too many tables"),
        }
    }

    /// The table that an instruction names and the type of its elements.
    fn typed_table(&mut self) -> Result<(u16, ValType)> {
        let index = self.table()?;
        let element = self.module.tables.get(usize::from(index));
        Ok((index, element.map_or(FuncRef, |table| table.ty.element)))
    }

    // --- Instructions ---

    #[allow(clippy::too_many_lines, reason = "one arm per kind of instruction")]
    fn step(&mut self, op: u8) -> Result<()> {
        match op {
            0x00 => {
                self.emit(Instr::Unreachable());
                self.set_unreachable();
            }
            0x01 => {}
            0x02 | 0x03 | 0x06 => {
                let ty = self.block_type()?;
                let kind = match op {
                    0x02 => Kind::Block,
                    0x03 => Kind::Loop,
                    _ => Kind::Try,
                };
                self.open(kind, ty)?;
                if op == 0x03 {
                    let target = self.controls.len() - 1;
                    let mut label = Label::default();
                    self.bind(&mut label);
                    if let Some(control) = self.controls.get_mut(target) {
                        control.label = label;
                    }
                }
            }
            0x04 => {
                let ty = self.block_type()?;
                let condition = self.pop1(I32)?;
                // The values below go to their slots before the jump, which
                // then does not join with the comparison.
                self.settle();
                let jump = self.emit_condition(&condition, true);
                self.open(Kind::If, ty)?;
                if EMIT && self.live {
                    let mut otherwise = Label::default();
                    self.jump_to(&mut otherwise, jump);
                    if let Some(control) = self.controls.last_mut() {
                        control.otherwise = otherwise;
                    }
                }
            }
            0x05 => self.else_()?,
            0x07 => self.catch(false)?,
            0x08 => {
                let (index, ty) = self.tag()?;
                let base = self.arguments(&ty.params)?;
                self.emit(Instr::Throw(base, index));
                self.set_unreachable();
            }
            0x09 => self.rethrow()?,
            0x0A => {
                let exception = self.pop1(ExnRef)?;
                let register = self.reg(&exception);
                self.emit(Instr::ThrowRef(register));
                self.set_unreachable();
            }
            0x0B => self.end()?,
            0x0C => self.br()?,
            0x0D => self.br_if()?,
            0x0E => self.br_table()?,
            0x0F => {
                let types: &[ValType] = &self.ty.results;
                self.check_top(types, "return")?;
                self.emit_return(types);
                self.set_unreachable();
            }
            0x10 => self.call(false)?,
            0x11 => self.call_indirect(false)?,
            0x12 => self.call(true)?,
            0x13 => self.call_indirect(true)?,
            0x18 => self.delegate()?,
            0x19 => self.catch(true)?,
            0x1A => {
                self.need_count(1)?;
                let operand = self.pop();
                if let Some((index, instr)) = self.producer(&operand)
                    && is_pure(instr)
                {
                    self.unemit(index);
                }
            }
            0x1B => self.select(None)?,
            0x1C => {
                let at = self.reader.pos();
                let count = self.reader.u32("number of select types")?;
                if count != 1 {
                    return fail(
                        at,
                        "Invalid number of types. Select accepts exactly one type",
                    );
                }
                let ty = value_type(&mut self.reader)?;
                self.select(Some(ty))?;
            }
            0x1F => self.try_table()?,
            0x20 => {
                let (ty, slot) = self.local()?;
                if EMIT && self.live {
                    let index = self.operands.len() as u32;
                    self.push_operand(Some(ty), Place::Local(slot))?;
                    if let Some(head) = self.waiting.get_mut(usize::from(slot))
                        && let Some(operand) = self.operands.last_mut()
                    {
                        operand.next = std::mem::replace(head, index);
                    }
                } else {
                    self.push(ty)?;
                }
            }
            0x21 | 0x22 => self.set_local(op == 0x22)?,
            0x23 => {
                let (index, ty) = self.global()?;
                let slot = self.push(ty.value)?;
                self.emit(if ty.value == V128 {
                    Instr::GlobalGet128(slot, index)
                } else {
                    Instr::GlobalGet(slot, index)
                });
            }
            0x24 => {
                let at = self.reader.pos();
                let (index, ty) = self.global()?;
                if !ty.mutable {
                    return fail(at, format!("immutable global #{index} cannot be assigned"));
                }
                let value = self.pop1(ty.value)?;
                let register = self.reg(&value);
                self.emit(if ty.value == V128 {
                    Instr::GlobalSet128(register, index)
                } else {
                    Instr::GlobalSet(register, index)
                });
            }
            0x25 => {
                let (table, ty) = self.typed_table()?;
                let index = self.pop1(I32)?;
                let index = self.reg(&index);
                let slot = self.push(ty)?;
                self.emit(Instr::TableGet(slot, index, table));
            }
            0x26 => {
                let (table, ty) = self.typed_table()?;
                let (index, value) = self.pop2(I32, ty)?;
                let (value, index) = (self.reg(&value), self.reg(&index));
                self.emit(Instr::TableSet(index, value, table));
            }
            0x28..=0x3E => self.access(u32::from(op))?,
            0x3F | 0x40 => {
                self.memory()?;
                if op == 0x3F {
                    let slot = self.push(I32)?;
                    self.emit(Instr::MemorySize(slot));
                } else {
                    let pages = self.pop1(I32)?;
                    let pages = self.reg(&pages);
                    let slot = self.push(I32)?;
                    self.emit(Instr::MemoryGrow(slot, pages));
                }
            }
            0x41 => {
                let value = self.reader.i32("immi32")?;
                self.constant(I32, u64::from(value as u32))?;
            }
            0x42 => {
                let value = self.reader.i64("immi64")?;
                self.constant(ValType::I64, value as u64)?;
            }
            0x43 => {
                let bits = u32::from_le_bytes(self.reader.array()?);
                self.constant(ValType::F32, u64::from(bits))?;
            }
            0x44 => {
                let bits = u64::from_le_bytes(self.reader.array()?);
                self.constant(ValType::F64, bits)?;
            }
            0x45..=0xC4 => match ops::operator(u32::from(op)) {
                Some(operator) => self.operator(operator)?,
                None => return self.invalid(op),
            },
            0xD0 => {
                let ty = Module::ref_type(&mut self.reader, "ref.null")?;
                self.constant(ty, NULL)?;
            }
            0xD1 => {
                self.need_count(1)?;
                let operand = self.pop();
                if operand.ty.is_some_and(|ty| !ty.is_ref()) {
                    return self.wrong_type(0, "reference type", &operand);
                }
                let register = self.reg(&operand);
                let slot = self.push(I32)?;
                self.emit(Instr::RefIsNull(slot, register));
            }
            0xD2 => {
                let at = self.reader.pos();
                let index = self.reader.u32("function index")?;
                if index as usize >= self.module.functions.len() {
                    return fail(at, format!("function index #{index} is out of bounds"));
                }
                if !self.module.is_declared(index) {
                    return fail(at, format!("undeclared reference to function #{index}"));
                }
                let slot = self.push(FuncRef)?;
                self.emit(Instr::RefFunc(slot, index));
            }
            0xFC => self.bulk()?,
            0xFD => self.simd()?,
            _ => return self.invalid(op),
        }
        Ok(())
    }

    #[cold]
    fn invalid<T>(&self, op: u8) -> Result<T> {
        fail(self.at, format!("Invalid opcode 0x{op:x}"))
    }

    fn constant(&mut self, ty: ValType, value: u64) -> Result<()> {
        let place = if EMIT && self.live {
            Place::Const(value)
        } else {
            Place::Slot
        };
        self.push_operand(Some(ty), place)?;
        Ok(())
    }

    fn select(&mut self, ty: Option<ValType>) -> Result<()> {
        if let Some(ty) = ty {
            self.need(&[ty, ty, I32])?;
        } else {
            self.need_count(3)?;
            self.need(&[I32])?;
        }
        let condition = self.pop();
        let b = self.pop();
        let a = self.pop();
        if ty.is_none() {
            if a.ty.or(b.ty).is_some_and(ValType::is_ref) {
                return fail(
                    self.at,
                    "select without type is only valid for value type inputs",
                );
            }
            if let (Some(first), Some(second)) = (a.ty, b.ty)
                && first != second
            {
                return self.wrong_type(1, first.name(), &b);
            }
        }
        let ty = ty.or(a.ty).or(b.ty);
        let condition = self.reg(&condition);
        let (a, b) = (self.reg(&a), self.reg(&b));
        let slot = self.push_operand(ty, Place::Slot)?;
        self.emit_with(
            if ty == Some(V128) {
                Instr::Select128(slot, a, b)
            } else {
                Instr::Select(slot, a, b)
            },
            u32::from(condition),
        );
        Ok(())
    }

    fn set_local(&mut self, tee: bool) -> Result<()> {
        let (ty, slot) = self.local()?;
        let value = self.pop1(ty)?;
        if EMIT && self.live {
            if value.place == Place::Local(slot) {
                // The local keeps its value.
            } else if self.waiting.get(usize::from(slot)) == Some(&NONE)
                && let Some((index, _)) = self.producer(&value)
            {
                if let Some(dst) = self.code.get_mut(index).and_then(Instr::dst_mut) {
                    *dst = slot;
                }
            } else {
                self.settle_local(slot);
                self.emit_move(slot, &value);
            }
        }
        if tee {
            if EMIT && self.live {
                let index = self.operands.len() as u32;
                self.push_operand(Some(ty), Place::Local(slot))?;
                if let Some(head) = self.waiting.get_mut(usize::from(slot))
                    && let Some(operand) = self.operands.last_mut()
                {
                    operand.next = std::mem::replace(head, index);
                }
            } else {
                self.push(ty)?;
            }
        }
        Ok(())
    }

    fn global(&mut self) -> Result<(u32, crate::types::GlobalType)> {
        let at = self.reader.pos();
        let index = self.reader.u32("global index")?;
        match self.module.globals.get(index as usize) {
            Some(global) => Ok((index, global.ty)),
            None => fail(at, format!("Invalid global index: {index}")),
        }
    }

    /// The memory that an instruction names.
    fn memory(&mut self) -> Result<()> {
        let at = self.reader.pos();
        let index = self.reader.u32("memory index")?;
        self.check_memory(at, index)
    }

    fn check_memory(&self, at: usize, index: u32) -> Result<()> {
        if index as usize >= self.module.memories.len() {
            return fail(
                at,
                format!(
                    "memory index {index} exceeds number of declared memories ({})",
                    self.module.memories.len()
                ),
            );
        }
        Ok(())
    }

    /// The offset of a memory access.
    fn mem_arg(&mut self, max_align: u32) -> Result<u32> {
        let at = self.reader.pos();
        let mut align = self.reader.u32("alignment")?;
        let mut memory = 0;
        if (0x40..0x80).contains(&align) {
            align -= 0x40;
            memory = self.reader.u32("memory index")?;
        }
        if align > max_align {
            return fail(
                at,
                format!(
                    "invalid alignment; expected maximum alignment is {max_align}, actual alignment is {align}"
                ),
            );
        }
        let offset = self.reader.u32("offset")?;
        self.check_memory(at, memory)?;
        Ok(offset)
    }

    fn access(&mut self, op: u32) -> Result<()> {
        let Some(access) = ops::access(op) else {
            return self.invalid(op as u8);
        };
        let offset = self.mem_arg(access.align)?;
        if access.store {
            let (address, value) = self.pop2(I32, access.ty)?;
            if EMIT && self.live {
                self.store(access.op, &address, &value, offset);
            }
            return Ok(());
        }
        let address = self.pop1(I32)?;
        let slot = self.push(access.ty)?;
        if EMIT && self.live {
            self.load(access.op, slot, &address, offset);
        }
        Ok(())
    }

    fn load(&mut self, op: crate::code::MemOp, dst: Reg, address: &Operand, offset: u32) {
        use crate::code::MemOp;
        if let Place::Const(address) = address.place
            && let Some(at) = (address as u32).checked_add(offset)
        {
            let instr = match op {
                MemOp::Load32 => Some(Instr::Load32At(dst, at)),
                MemOp::Load64 => Some(Instr::Load64At(dst, at)),
                MemOp::Load8U => Some(Instr::Load8UAt(dst, at)),
                _ => None,
            };
            if let Some(instr) = instr {
                self.emit(instr);
                return;
            }
        }
        if let Some((index, before)) = self.producer(address)
            && offset < 1 << 30
        {
            let scaled = match (before, self.code.get(index + 1)) {
                (Instr::I32AddShl(_, a, b), Some(&Instr::Data(shift))) if shift <= 3 => {
                    Some((a, b, shift))
                }
                (Instr::I32Add(_, a, b), _) => Some((a, b, 0)),
                _ => None,
            };
            if let Some((a, b, shift)) = scaled {
                let instr = match op {
                    MemOp::Load32 => Some(Instr::Load32Scaled(dst, a, b)),
                    MemOp::Load64 => Some(Instr::Load64Scaled(dst, a, b)),
                    MemOp::Load8U => Some(Instr::Load8UScaled(dst, a, b)),
                    _ => None,
                };
                if let Some(instr) = instr {
                    self.unemit(index);
                    self.emit_with(instr, offset << 2 | shift);
                    return;
                }
            }
        }
        let address = self.reg(address);
        match u16::try_from(offset) {
            Ok(offset) => self.emit(ops::access_instr(op, dst, address, offset)),
            Err(_) => self.emit_with(Instr::MemWide(op, dst, address), offset),
        }
    }

    fn store(&mut self, op: crate::code::MemOp, address: &Operand, value: &Operand, offset: u32) {
        use crate::code::MemOp;
        if let Place::Const(constant) = value.place
            && let Ok(constant) = i16::try_from(constant as u32 as i32)
            && let Ok(offset) = u16::try_from(offset)
            && matches!(op, MemOp::Store32 | MemOp::Store8)
        {
            let address = self.reg(address);
            self.emit(if op == MemOp::Store32 {
                Instr::Store32I(address, constant, offset)
            } else {
                Instr::Store8I(address, constant, offset)
            });
            return;
        }
        let register = self.reg(value);
        if let Place::Const(address) = address.place
            && op == MemOp::Store32
            && let Some(at) = (address as u32).checked_add(offset)
        {
            self.emit(Instr::Store32At(register, at));
            return;
        }
        let address = self.reg(address);
        match u16::try_from(offset) {
            Ok(offset) => self.emit(ops::access_instr(op, register, address, offset)),
            Err(_) => self.emit_with(Instr::MemWide(op, register, address), offset),
        }
    }

    fn operator(&mut self, operator: Operator) -> Result<()> {
        match operator {
            Operator::Binary(input, output, make) => {
                let (a, b) = self.pop2(input, input)?;
                let slot = self.push(output)?;
                if EMIT && self.live {
                    self.binary(slot, &a, &b, make);
                }
            }
            Operator::Swapped(input, output, make) => {
                let (a, b) = self.pop2(input, input)?;
                let slot = self.push(output)?;
                if EMIT && self.live {
                    self.binary(slot, &a, &b, |d, a, b| make(d, b, a));
                }
            }
            Operator::Unary(input, output, make) => {
                let a = self.pop1(input)?;
                let slot = self.push(output)?;
                if EMIT && self.live {
                    let a = self.reg(&a);
                    self.emit(make(slot, a));
                }
            }
            Operator::Eqz(input) => {
                let a = self.pop1(input)?;
                let slot = self.push(I32)?;
                if !(EMIT && self.live) {
                    return Ok(());
                }
                if let Some((index, compare)) = self.producer(&a)
                    && let Some(mut opposite) = ops::negated(compare)
                {
                    if let Some(dst) = opposite.dst_mut() {
                        *dst = slot;
                    }
                    self.unemit(index);
                    self.emit(opposite);
                    return Ok(());
                }
                let a = self.reg(&a);
                self.emit(if input == I32 {
                    Instr::I32EqI(slot, a, 0)
                } else {
                    Instr::I64EqI(slot, a, 0)
                });
            }
            Operator::Same(input, output) => {
                let mut a = self.pop1(input)?;
                a.ty = Some(output);
                let place = if EMIT && self.live {
                    a.place
                } else {
                    Place::Slot
                };
                let index = self.operands.len() as u32;
                self.push_operand(Some(output), place)?;
                if EMIT
                    && let Place::Local(local) = place
                    && let Some(head) = self.waiting.get_mut(usize::from(local))
                    && let Some(operand) = self.operands.last_mut()
                {
                    operand.next = std::mem::replace(head, index);
                }
            }
        }
        Ok(())
    }

    /// Emits a binary operator, with a constant in the instruction where
    /// that form exists.
    fn binary(
        &mut self,
        dst: Reg,
        a: &Operand,
        b: &Operand,
        make: impl Fn(Reg, Reg, Reg) -> Instr,
    ) {
        if let Place::Const(value) = b.place
            && let Some((form, constant)) = ops::immediate(self.op, value)
        {
            let a = self.reg(a);
            self.emit(form(dst, a, constant));
            return;
        }
        if let Place::Const(value) = a.place
            && let Some(op) = ops::mirrored(self.op)
            && let Some((form, constant)) = ops::immediate(op, value)
        {
            let b = self.reg(b);
            self.emit(form(dst, b, constant));
            return;
        }
        if self.op == 0x6A && self.add_shifted(dst, a, b) {
            return;
        }
        let (a, b) = (self.reg(a), self.reg(b));
        self.emit(make(dst, a, b));
    }

    /// `i32.add` of a value and a shifted one, joined with the shift before
    /// it: the address of an element of an array.
    fn add_shifted(&mut self, dst: Reg, a: &Operand, b: &Operand) -> bool {
        for (shifted, other) in [(b, a), (a, b)] {
            if matches!(other.place, Place::Const(_)) {
                continue;
            }
            if let Some((index, Instr::I32ShlI(_, value, shift))) = self.producer(shifted) {
                let other = self.reg(other);
                self.unemit(index);
                self.emit_with(Instr::I32AddShl(dst, other, value), u32::from(shift as u16));
                return true;
            }
        }
        false
    }

    /// The instructions with the prefix 0xFC.
    fn bulk(&mut self) -> Result<()> {
        let op = self.reader.u32("prefixed opcode index")?;
        self.op = 0xFC << 16 | op.min(0xFFFF);
        if let Some(operator) = ops::saturating(op) {
            return self.operator(operator);
        }
        match op {
            8 => {
                let segment = self.data_segment()?;
                self.memory()?;
                let base = self.arguments(&[I32; 3])?;
                self.emit(Instr::MemoryInit(base, segment));
            }
            9 => {
                let segment = self.data_segment()?;
                self.emit(Instr::DataDrop(segment));
            }
            10 => {
                self.memory()?;
                self.memory()?;
                let base = self.arguments(&[I32; 3])?;
                self.emit(Instr::MemoryCopy(base));
            }
            11 => {
                self.memory()?;
                let base = self.arguments(&[I32; 3])?;
                self.emit(Instr::MemoryFill(base));
            }
            12 => {
                let (segment, ty) = self.elem_segment()?;
                let at = self.reader.pos();
                let (table, element) = self.typed_table()?;
                if ty != element {
                    return fail(at, format!("table {table} is not a super-type of {ty}"));
                }
                let base = self.arguments(&[I32; 3])?;
                self.emit_with(Instr::TableInit(base, segment), u32::from(table));
            }
            13 => {
                let (segment, _) = self.elem_segment()?;
                self.emit(Instr::ElemDrop(segment));
            }
            14 => {
                let at = self.reader.pos();
                let (to, to_type) = self.typed_table()?;
                let (from, from_type) = self.typed_table()?;
                if to_type != from_type {
                    return fail(
                        at,
                        format!("table {to} is not a super-type of table {from}"),
                    );
                }
                let base = self.arguments(&[I32; 3])?;
                self.emit(Instr::TableCopy(base, to, from));
            }
            15 => {
                let (table, ty) = self.typed_table()?;
                let base = self.arguments(&[ty, I32])?;
                self.push(I32)?;
                self.emit(Instr::TableGrow(base, u32::from(table)));
            }
            16 => {
                let (table, _) = self.typed_table()?;
                let slot = self.push(I32)?;
                self.emit(Instr::TableSize(slot, u32::from(table)));
            }
            17 => {
                let (table, ty) = self.typed_table()?;
                let base = self.arguments(&[I32, ty, I32])?;
                self.emit(Instr::TableFill(base, u32::from(table)));
            }
            _ => {
                return fail(self.at, format!("invalid numeric opcode: 0xfc{op:02x}"));
            }
        }
        Ok(())
    }

    fn data_segment(&mut self) -> Result<u32> {
        let at = self.reader.pos();
        let index = self.reader.u32("data segment index")?;
        if index >= self.module.data_count.unwrap_or(0) {
            return fail(at, format!("invalid data segment index: {index}"));
        }
        Ok(index)
    }

    fn elem_segment(&mut self) -> Result<(u32, ValType)> {
        let at = self.reader.pos();
        let index = self.reader.u32("element segment index")?;
        match self.module.elements.get(index as usize) {
            Some(segment) => Ok((index, segment.ty)),
            None => fail(at, format!("invalid element segment index: {index}")),
        }
    }

    /// The instructions with the prefix 0xFD: vectors.
    fn simd(&mut self) -> Result<()> {
        let op = self.reader.u32("prefixed opcode index")?;
        self.op = 0xFD << 16 | op.min(0xFFFF);
        let Some((op, shape)) = u16::try_from(op)
            .ok()
            .and_then(|op| Some((op, simd::shape(op)?)))
        else {
            return fail(self.at, format!("invalid simd opcode: 0xfd{op:02x}"));
        };
        match shape {
            Shape::Const => {
                let value = u128::from_le_bytes(self.reader.array()?);
                let slot = self.push(V128)?;
                if EMIT && self.live {
                    let index = self.pooled_vector(value);
                    self.emit(Instr::Const128(slot, index));
                }
            }
            Shape::Op {
                params,
                result,
                lanes,
            } => self.simd_operator(op, params, result, lanes)?,
            Shape::Load { align } => {
                let offset = self.mem_arg(align)?;
                let [address, ..] = self.simd_args(&[I32])?;
                self.simd_load(op, [address, 0], 0, offset)?;
            }
            Shape::Store => {
                let offset = self.mem_arg(4)?;
                let [address, value, _] = self.simd_args(&[I32, V128])?;
                self.simd_store(op, [address, value], 0, offset);
            }
            Shape::LoadLane { align } | Shape::StoreLane { align } => {
                let offset = self.mem_arg(align)?;
                let lane = self.lane(16 >> align)?;
                let [address, value, _] = self.simd_args(&[I32, V128])?;
                if matches!(shape, Shape::LoadLane { .. }) {
                    self.simd_load(op, [address, value], lane, offset)?;
                } else {
                    self.simd_store(op, [address, value], lane, offset);
                }
            }
        }
        Ok(())
    }

    fn pooled_vector(&mut self, value: u128) -> u32 {
        let index = self.pooled(value as u64);
        self.pooled((value >> 64) as u64);
        index
    }

    fn simd_operator(
        &mut self,
        op: u16,
        params: &[ValType],
        result: ValType,
        lanes: u8,
    ) -> Result<()> {
        if op == simd::SHUFFLE {
            let at = self.reader.pos();
            let indices: [u8; 16] = self.reader.array()?;
            if indices.iter().any(|&lane| lane >= lanes) {
                return fail(at, "invalid shuffle mask");
            }
            let [a, b, _] = self.simd_args(params)?;
            let slot = self.push(result)?;
            if EMIT && self.live {
                let index = self.pooled_vector(u128::from_le_bytes(indices));
                self.emit_with(Instr::Shuffle(slot, a, b), index);
            }
            return Ok(());
        }
        let lane = if lanes > 0 { self.lane(lanes)? } else { 0 };
        let [a, b, c] = self.simd_args(params)?;
        let slot = self.push(result)?;
        self.emit(if result == V128 {
            Instr::Simd(slot, a, op)
        } else {
            Instr::SimdNumber(slot, a, op)
        });
        self.emit_data(Instr::Args(b, c, lane));
        Ok(())
    }

    fn simd_load(
        &mut self,
        op: u16,
        [address, value]: [Reg; 2],
        lane: u16,
        offset: u32,
    ) -> Result<()> {
        let slot = self.push(V128)?;
        self.emit(Instr::SimdLoad(slot, address, op));
        self.emit_data(Instr::Args(value, 0, lane));
        self.emit_data(Instr::Data(offset));
        Ok(())
    }

    fn simd_store(&mut self, op: u16, [address, value]: [Reg; 2], lane: u16, offset: u32) {
        self.emit(Instr::SimdStore(address, value, op));
        self.emit_data(Instr::Args(0, 0, lane));
        self.emit_data(Instr::Data(offset));
    }

    fn lane(&mut self, lanes: u8) -> Result<u16> {
        let at = self.reader.pos();
        let lane = self.reader.u8("lane")?;
        if lane >= lanes {
            return fail(at, "invalid lane index");
        }
        Ok(u16::from(lane))
    }

    /// Takes the operands off; their registers.
    fn simd_args(&mut self, params: &[ValType]) -> Result<[Reg; 3]> {
        let mut args = [0; 3];
        self.need(params)?;
        for arg in args.iter_mut().take(params.len()).rev() {
            let operand = self.pop();
            *arg = self.reg(&operand);
        }
        Ok(args)
    }
}

/// Whether the instruction only writes its register, so that it can go when
/// nothing reads the register.
fn is_pure(instr: Instr) -> bool {
    matches!(
        instr,
        Instr::Copy(..)
            | Instr::Copy128(..)
            | Instr::Const32(..)
            | Instr::ConstI64(..)
            | Instr::ConstPool(..)
            | Instr::Const128(..)
            | Instr::GlobalGet(..)
    )
}
