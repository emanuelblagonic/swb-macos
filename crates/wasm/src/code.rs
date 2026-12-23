//! The code that the interpreter runs (ADR 0070 section 3).
//!
//! A function compiles to a list of [`Instr`], values of 8 bytes that need
//! no decoding. The operands are registers: 64-bit slots of the frame of the
//! function, first the parameters and locals, then one slot (two for a
//! vector) for each position of the operand stack of WebAssembly. So a
//! `local.get` is no instruction, and an operator reads locals and writes a
//! local directly.
//!
//! An `i32` or `f32` is in the low half of its slot and the high half is
//! zero; the loads, the operators and the constants keep this rule.
//! Therefore `i64.extend_i32_u` and the reinterpretations need no
//! instruction. A `v128` is in two slots, the low half first.
//!
//! Jump offsets are relative to the jump itself.

use crate::types::ValType;

/// The number of a slot in the frame.
pub(crate) type Reg = u16;

/// The number of registers that a frame may have. The interpreter gives each
/// frame a window of 65,536 slots, so that an index of 16 bits needs no
/// check; the calls and the bulk operations use a few slots above the
/// registers of the frame.
pub(crate) const MAX_REGISTERS: u32 = 65_000;

/// Defines [`Instr`] from two lists: the instructions whose first operand is
/// the register that they write, and the others.
macro_rules! instructions {
    (
        writes { $($w:ident($($wt:ty),*)),* $(,)? }
        others { $($o:ident($($ot:ty),*)),* $(,)? }
    ) => {
        /// An instruction (see the module documentation).
        #[derive(Clone, Copy, Debug, PartialEq)]
        pub(crate) enum Instr {
            $($w(Reg $(, $wt)*),)*
            $($o($($ot),*),)*
        }

        impl Instr {
            /// The register that the instruction writes, if it is the first
            /// operand: the compiler lets an operator write to a local.
            pub(crate) fn dst_mut(&mut self) -> Option<&mut Reg> {
                match self {
                    $(Instr::$w(dst, ..) => Some(dst),)*
                    _ => None,
                }
            }
        }
    };
}

instructions! {
    writes {
        // Moves and constants.
        Copy(Reg), Copy128(Reg),
        Const32(u32), ConstI64(i32), ConstPool(u32), Const128(u32),
        // `Select(dst, a, b)`, then `Data(condition register)`.
        Select(Reg, Reg), Select128(Reg, Reg),
        GlobalGet(u32), GlobalGet128(u32),
        RefFunc(u32), RefIsNull(Reg),
        MemorySize(), MemoryGrow(Reg),
        TableGet(Reg, u16), TableSize(u32),
        // `i32`.
        I32Add(Reg, Reg), I32Sub(Reg, Reg), I32Mul(Reg, Reg),
        I32DivS(Reg, Reg), I32DivU(Reg, Reg), I32RemS(Reg, Reg), I32RemU(Reg, Reg),
        I32And(Reg, Reg), I32Or(Reg, Reg), I32Xor(Reg, Reg),
        I32Shl(Reg, Reg), I32ShrS(Reg, Reg), I32ShrU(Reg, Reg),
        I32Rotl(Reg, Reg), I32Rotr(Reg, Reg),
        I32AddI(Reg, i16), I32MulI(Reg, i16), I32AndI(Reg, i16), I32OrI(Reg, i16), I32XorI(Reg, i16),
        I32ShlI(Reg, i16), I32ShrSI(Reg, i16), I32ShrUI(Reg, i16), I32RotlI(Reg, i16),
        I32Eq(Reg, Reg), I32Ne(Reg, Reg), I32LtS(Reg, Reg), I32LtU(Reg, Reg),
        I32LeS(Reg, Reg), I32LeU(Reg, Reg),
        I32EqI(Reg, i16), I32NeI(Reg, i16), I32LtSI(Reg, i16), I32LtUI(Reg, i16),
        I32LeSI(Reg, i16), I32LeUI(Reg, i16),
        I32GtSI(Reg, i16), I32GtUI(Reg, i16), I32GeSI(Reg, i16), I32GeUI(Reg, i16),
        I32Clz(Reg), I32Ctz(Reg), I32Popcnt(Reg), I32Extend8S(Reg), I32Extend16S(Reg),
        // `i64`.
        I64Add(Reg, Reg), I64Sub(Reg, Reg), I64Mul(Reg, Reg),
        I64DivS(Reg, Reg), I64DivU(Reg, Reg), I64RemS(Reg, Reg), I64RemU(Reg, Reg),
        I64And(Reg, Reg), I64Or(Reg, Reg), I64Xor(Reg, Reg),
        I64Shl(Reg, Reg), I64ShrS(Reg, Reg), I64ShrU(Reg, Reg),
        I64Rotl(Reg, Reg), I64Rotr(Reg, Reg),
        I64AddI(Reg, i16), I64MulI(Reg, i16), I64AndI(Reg, i16), I64OrI(Reg, i16), I64XorI(Reg, i16),
        I64ShlI(Reg, i16), I64ShrSI(Reg, i16), I64ShrUI(Reg, i16), I64RotlI(Reg, i16),
        I64Eq(Reg, Reg), I64Ne(Reg, Reg), I64LtS(Reg, Reg), I64LtU(Reg, Reg),
        I64LeS(Reg, Reg), I64LeU(Reg, Reg),
        I64EqI(Reg, i16), I64NeI(Reg, i16), I64LtSI(Reg, i16), I64LtUI(Reg, i16),
        I64LeSI(Reg, i16), I64LeUI(Reg, i16),
        I64GtSI(Reg, i16), I64GtUI(Reg, i16), I64GeSI(Reg, i16), I64GeUI(Reg, i16),
        I64Clz(Reg), I64Ctz(Reg), I64Popcnt(Reg),
        I64Extend8S(Reg), I64Extend16S(Reg), I64Extend32S(Reg), I32WrapI64(Reg),
        // `f32` and `f64`.
        F32Add(Reg, Reg), F32Sub(Reg, Reg), F32Mul(Reg, Reg), F32Div(Reg, Reg),
        F32Min(Reg, Reg), F32Max(Reg, Reg), F32Copysign(Reg, Reg),
        F32Abs(Reg), F32Neg(Reg), F32Ceil(Reg), F32Floor(Reg), F32Trunc(Reg),
        F32Nearest(Reg), F32Sqrt(Reg),
        F32Eq(Reg, Reg), F32Ne(Reg, Reg), F32Lt(Reg, Reg), F32Le(Reg, Reg),
        F64Add(Reg, Reg), F64Sub(Reg, Reg), F64Mul(Reg, Reg), F64Div(Reg, Reg),
        F64Min(Reg, Reg), F64Max(Reg, Reg), F64Copysign(Reg, Reg),
        F64Abs(Reg), F64Neg(Reg), F64Ceil(Reg), F64Floor(Reg), F64Trunc(Reg),
        F64Nearest(Reg), F64Sqrt(Reg),
        F64Eq(Reg, Reg), F64Ne(Reg, Reg), F64Lt(Reg, Reg), F64Le(Reg, Reg),
        // Conversions.
        I32TruncF32S(Reg), I32TruncF32U(Reg), I32TruncF64S(Reg), I32TruncF64U(Reg),
        I64TruncF32S(Reg), I64TruncF32U(Reg), I64TruncF64S(Reg), I64TruncF64U(Reg),
        I32TruncSatF32S(Reg), I32TruncSatF32U(Reg), I32TruncSatF64S(Reg), I32TruncSatF64U(Reg),
        I64TruncSatF32S(Reg), I64TruncSatF32U(Reg), I64TruncSatF64S(Reg), I64TruncSatF64U(Reg),
        F32ConvertI32S(Reg), F32ConvertI32U(Reg), F32ConvertI64S(Reg), F32ConvertI64U(Reg),
        F64ConvertI32S(Reg), F64ConvertI32U(Reg), F64ConvertI64S(Reg), F64ConvertI64U(Reg),
        F32DemoteF64(Reg), F64PromoteF32(Reg),
        // Loads: `(dst, address, offset)`.
        Load8U(Reg, u16), Load16U(Reg, u16), Load32(Reg, u16), Load64(Reg, u16),
        I32Load8S(Reg, u16), I32Load16S(Reg, u16),
        I64Load8S(Reg, u16), I64Load16S(Reg, u16), I64Load32S(Reg, u16),
        // Loads of a constant address.
        Load32At(u32), Load64At(u32), Load8UAt(u32),
        // `i32.load` of `base + (index << shift)` with a shift from 0 to 3 and
        // an offset: `(dst, base, index)`, then `Data(offset << 2 | shift)`.
        Load32Scaled(Reg, Reg), Load64Scaled(Reg, Reg), Load8UScaled(Reg, Reg),
        // `a + (b << shift)`: `(dst, a, b)`, then `Data(shift)`.
        I32AddShl(Reg, Reg),
        // Vector operators: `(dst, a, operator)`, then `Args(b, c, lane)`; with
        // a vector or a number as the result.
        Simd(Reg, u16), SimdNumber(Reg, u16),
        // `(dst, a, b)`, then `Data(index of the lanes in the pool)`.
        Shuffle(Reg, Reg),
        // `(dst, address, operator)`, then `Args(vector, 0, lane)` and
        // `Data(offset)`.
        SimdLoad(Reg, u16),
    }
    others {
        // The words that follow an instruction.
        Data(u32), Args(Reg, Reg, u16),
        // `count` slots from the second register to the first.
        CopyRange(Reg, Reg, u16),
        GlobalSet(Reg, u32), GlobalSet128(Reg, u32),
        // Stores: `(address, value, offset)`.
        Store8(Reg, Reg, u16), Store16(Reg, Reg, u16), Store32(Reg, Reg, u16), Store64(Reg, Reg, u16),
        // `(address, vector, operator)`, then `Args(0, 0, lane)` and
        // `Data(offset)`.
        SimdStore(Reg, Reg, u16),
        // `i32` constants: `(address, value, offset)`.
        Store32I(Reg, i16, u16), Store8I(Reg, i16, u16),
        Store32At(Reg, u32),
        // A load or store whose offset has more than 16 bits:
        // `(operation, register, address)`, then `Data(offset)`.
        MemWide(MemOp, Reg, Reg),
        // Jumps.
        Br(i32), BrIf(Reg, i32), BrIfZ(Reg, i32),
        BrI32Eq(Reg, Reg, i16), BrI32Ne(Reg, Reg, i16),
        BrI32LtS(Reg, Reg, i16), BrI32LtU(Reg, Reg, i16),
        BrI32LeS(Reg, Reg, i16), BrI32LeU(Reg, Reg, i16),
        BrI32EqI(Reg, i16, i16), BrI32NeI(Reg, i16, i16),
        BrI32LtSI(Reg, i16, i16), BrI32LtUI(Reg, i16, i16),
        BrI32LeSI(Reg, i16, i16), BrI32LeUI(Reg, i16, i16),
        BrI32GtSI(Reg, i16, i16), BrI32GtUI(Reg, i16, i16),
        BrI32GeSI(Reg, i16, i16), BrI32GeUI(Reg, i16, i16),
        // `i32.and` with a constant, compared with zero.
        BrI32AndI(Reg, i16, i16), BrI32AndIZ(Reg, i16, i16),
        BrI64Eq(Reg, Reg, i16), BrI64Ne(Reg, Reg, i16),
        BrI64LtS(Reg, Reg, i16), BrI64LtU(Reg, Reg, i16),
        BrI64LeS(Reg, Reg, i16), BrI64LeU(Reg, Reg, i16),
        BrI64EqI(Reg, i16, i16), BrI64NeI(Reg, i16, i16),
        BrF64Lt(Reg, Reg, i16), BrF64Le(Reg, Reg, i16),
        BrF64NotLt(Reg, Reg, i16), BrF64NotLe(Reg, Reg, i16),
        // `i32.add` of a constant to a register, then a jump if the result
        // is less than a register (signed or not equal): the end of a
        // counting loop, `(counter, limit, step)` then `Data(offset)`.
        LoopLtS(Reg, Reg, i16), LoopLtU(Reg, Reg, i16), LoopNe(Reg, Reg, i16),
        // A jump by the index in a register: the `count` instructions that
        // follow are `Br`, the last for an index past the others.
        BrTable(Reg, u32),
        // Calls: the first register is the first argument and the first
        // result; the arguments and the results are in one row.
        Call(Reg, u32), CallImport(Reg, u32),
        // `(base, index, table)`, then `Data(type)`.
        CallIndirect(Reg, Reg, u16),
        // Tail calls: `(first argument, function)`; the instruction after
        // them returns the results of a function of the host.
        ReturnCall(Reg, u32), ReturnCallIndirect(Reg, Reg, u16),
        Return0(), Return1(Reg), ReturnN(Reg, u32),
        Unreachable(),
        // Bulk operations: the operands are in one row from the register on.
        MemoryFill(Reg), MemoryCopy(Reg), MemoryInit(Reg, u32), DataDrop(u32),
        TableSet(Reg, Reg, u16), TableGrow(Reg, u32), TableFill(Reg, u32),
        TableCopy(Reg, u16, u16), TableInit(Reg, u32), ElemDrop(u32),
        // Exceptions.
        Throw(Reg, u32), ThrowRef(Reg),
    }
}

/// The operation of [`Instr::MemWide`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum MemOp {
    Load8U,
    Load16U,
    Load32,
    Load64,
    I32Load8S,
    I32Load16S,
    I64Load8S,
    I64Load16S,
    I64Load32S,
    Store8,
    Store16,
    Store32,
    Store64,
}

/// What a handler catches.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Catch {
    /// An exception with the tag; its values go to the slots.
    Tag(u32),
    /// Any exception.
    All,
    /// Any exception, for the handlers of the `try` blocks whose nesting is
    /// at most this (`delegate`).
    Delegate(u32),
}

/// A handler of exceptions.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Handler {
    /// The instructions that the handler covers.
    pub(crate) start: u32,
    pub(crate) end: u32,
    pub(crate) catch: Catch,
    /// Where the code goes on.
    pub(crate) target: u32,
    /// The first slot for the values of the exception.
    pub(crate) values: Reg,
    /// The slot for the reference to the exception.
    pub(crate) reference: Option<Reg>,
    /// The nesting of the `try` block.
    pub(crate) depth: u32,
}

/// The code of a function.
#[derive(Debug, Default)]
pub(crate) struct Code {
    pub(crate) instrs: Box<[Instr]>,
    /// The constants that do not fit in an instruction.
    pub(crate) pool: Box<[u64]>,
    /// The handlers, the inner before the outer.
    pub(crate) handlers: Box<[Handler]>,
    /// The slots of the parameters.
    pub(crate) params: u32,
    /// The slots of the parameters and the other locals, which start as
    /// zero.
    pub(crate) locals: u32,
    /// The registers of the frame.
    pub(crate) registers: u32,
    /// The time steps of a call.
    pub(crate) cost: u32,
}

/// The slot value of null.
pub(crate) const NULL: u64 = 0;

/// The type of the operand of an operator that takes any type, for the
/// messages.
pub(crate) fn type_name(ty: Option<ValType>) -> &'static str {
    ty.map_or("<bot>", ValType::name)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_instruction_is_eight_bytes() {
        assert_eq!(size_of::<Instr>(), 8);
    }

    #[test]
    fn the_target_register() {
        let mut add = Instr::I32Add(3, 1, 2);
        *add.dst_mut().expect("an operator writes a register") = 9;
        assert_eq!(add, Instr::I32Add(9, 1, 2));
        assert!(Instr::Store8(1, 2, 3).dst_mut().is_none());
    }
}
