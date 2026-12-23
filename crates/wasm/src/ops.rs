//! The operators as data: the types of their operands and the
//! instructions that they compile to.

use crate::code::{Instr, MemOp, Reg};
use crate::types::ValType;

use ValType::{F32, F64, I32, I64};

/// An operator on numbers.
#[derive(Clone, Copy)]
pub(crate) enum Operator {
    /// Two operands of a type.
    Binary(ValType, ValType, fn(Reg, Reg, Reg) -> Instr),
    /// Two operands of a type, which the instruction takes in the other
    /// order.
    Swapped(ValType, ValType, fn(Reg, Reg, Reg) -> Instr),
    /// One operand.
    Unary(ValType, ValType, fn(Reg, Reg) -> Instr),
    /// One operand, compared with zero.
    Eqz(ValType),
    /// One operand whose slot does not change (`i64.extend_i32_u` and the
    /// reinterpretations).
    Same(ValType, ValType),
}

/// The operator of an opcode from 0x45 to 0xC4.
#[rustfmt::skip]
#[allow(clippy::too_many_lines, reason = "a table")]
pub(crate) fn operator(op: u32) -> Option<Operator> {
    use Instr as I;
    use Operator::{Binary, Eqz, Same, Swapped, Unary};
    Some(match op {
        0x45 => Eqz(I32),
        0x46 => Binary(I32, I32, I::I32Eq),
        0x47 => Binary(I32, I32, I::I32Ne),
        0x48 => Binary(I32, I32, I::I32LtS),
        0x49 => Binary(I32, I32, I::I32LtU),
        0x4A => Swapped(I32, I32, I::I32LtS),
        0x4B => Swapped(I32, I32, I::I32LtU),
        0x4C => Binary(I32, I32, I::I32LeS),
        0x4D => Binary(I32, I32, I::I32LeU),
        0x4E => Swapped(I32, I32, I::I32LeS),
        0x4F => Swapped(I32, I32, I::I32LeU),
        0x50 => Eqz(I64),
        0x51 => Binary(I64, I32, I::I64Eq),
        0x52 => Binary(I64, I32, I::I64Ne),
        0x53 => Binary(I64, I32, I::I64LtS),
        0x54 => Binary(I64, I32, I::I64LtU),
        0x55 => Swapped(I64, I32, I::I64LtS),
        0x56 => Swapped(I64, I32, I::I64LtU),
        0x57 => Binary(I64, I32, I::I64LeS),
        0x58 => Binary(I64, I32, I::I64LeU),
        0x59 => Swapped(I64, I32, I::I64LeS),
        0x5A => Swapped(I64, I32, I::I64LeU),
        0x5B => Binary(F32, I32, I::F32Eq),
        0x5C => Binary(F32, I32, I::F32Ne),
        0x5D => Binary(F32, I32, I::F32Lt),
        0x5E => Swapped(F32, I32, I::F32Lt),
        0x5F => Binary(F32, I32, I::F32Le),
        0x60 => Swapped(F32, I32, I::F32Le),
        0x61 => Binary(F64, I32, I::F64Eq),
        0x62 => Binary(F64, I32, I::F64Ne),
        0x63 => Binary(F64, I32, I::F64Lt),
        0x64 => Swapped(F64, I32, I::F64Lt),
        0x65 => Binary(F64, I32, I::F64Le),
        0x66 => Swapped(F64, I32, I::F64Le),
        0x67 => Unary(I32, I32, I::I32Clz),
        0x68 => Unary(I32, I32, I::I32Ctz),
        0x69 => Unary(I32, I32, I::I32Popcnt),
        0x6A => Binary(I32, I32, I::I32Add),
        0x6B => Binary(I32, I32, I::I32Sub),
        0x6C => Binary(I32, I32, I::I32Mul),
        0x6D => Binary(I32, I32, I::I32DivS),
        0x6E => Binary(I32, I32, I::I32DivU),
        0x6F => Binary(I32, I32, I::I32RemS),
        0x70 => Binary(I32, I32, I::I32RemU),
        0x71 => Binary(I32, I32, I::I32And),
        0x72 => Binary(I32, I32, I::I32Or),
        0x73 => Binary(I32, I32, I::I32Xor),
        0x74 => Binary(I32, I32, I::I32Shl),
        0x75 => Binary(I32, I32, I::I32ShrS),
        0x76 => Binary(I32, I32, I::I32ShrU),
        0x77 => Binary(I32, I32, I::I32Rotl),
        0x78 => Binary(I32, I32, I::I32Rotr),
        0x79 => Unary(I64, I64, I::I64Clz),
        0x7A => Unary(I64, I64, I::I64Ctz),
        0x7B => Unary(I64, I64, I::I64Popcnt),
        0x7C => Binary(I64, I64, I::I64Add),
        0x7D => Binary(I64, I64, I::I64Sub),
        0x7E => Binary(I64, I64, I::I64Mul),
        0x7F => Binary(I64, I64, I::I64DivS),
        0x80 => Binary(I64, I64, I::I64DivU),
        0x81 => Binary(I64, I64, I::I64RemS),
        0x82 => Binary(I64, I64, I::I64RemU),
        0x83 => Binary(I64, I64, I::I64And),
        0x84 => Binary(I64, I64, I::I64Or),
        0x85 => Binary(I64, I64, I::I64Xor),
        0x86 => Binary(I64, I64, I::I64Shl),
        0x87 => Binary(I64, I64, I::I64ShrS),
        0x88 => Binary(I64, I64, I::I64ShrU),
        0x89 => Binary(I64, I64, I::I64Rotl),
        0x8A => Binary(I64, I64, I::I64Rotr),
        0x8B => Unary(F32, F32, I::F32Abs),
        0x8C => Unary(F32, F32, I::F32Neg),
        0x8D => Unary(F32, F32, I::F32Ceil),
        0x8E => Unary(F32, F32, I::F32Floor),
        0x8F => Unary(F32, F32, I::F32Trunc),
        0x90 => Unary(F32, F32, I::F32Nearest),
        0x91 => Unary(F32, F32, I::F32Sqrt),
        0x92 => Binary(F32, F32, I::F32Add),
        0x93 => Binary(F32, F32, I::F32Sub),
        0x94 => Binary(F32, F32, I::F32Mul),
        0x95 => Binary(F32, F32, I::F32Div),
        0x96 => Binary(F32, F32, I::F32Min),
        0x97 => Binary(F32, F32, I::F32Max),
        0x98 => Binary(F32, F32, I::F32Copysign),
        0x99 => Unary(F64, F64, I::F64Abs),
        0x9A => Unary(F64, F64, I::F64Neg),
        0x9B => Unary(F64, F64, I::F64Ceil),
        0x9C => Unary(F64, F64, I::F64Floor),
        0x9D => Unary(F64, F64, I::F64Trunc),
        0x9E => Unary(F64, F64, I::F64Nearest),
        0x9F => Unary(F64, F64, I::F64Sqrt),
        0xA0 => Binary(F64, F64, I::F64Add),
        0xA1 => Binary(F64, F64, I::F64Sub),
        0xA2 => Binary(F64, F64, I::F64Mul),
        0xA3 => Binary(F64, F64, I::F64Div),
        0xA4 => Binary(F64, F64, I::F64Min),
        0xA5 => Binary(F64, F64, I::F64Max),
        0xA6 => Binary(F64, F64, I::F64Copysign),
        0xA7 => Unary(I64, I32, I::I32WrapI64),
        0xA8 => Unary(F32, I32, I::I32TruncF32S),
        0xA9 => Unary(F32, I32, I::I32TruncF32U),
        0xAA => Unary(F64, I32, I::I32TruncF64S),
        0xAB => Unary(F64, I32, I::I32TruncF64U),
        0xAC => Unary(I32, I64, I::I64Extend32S),
        0xAD => Same(I32, I64),
        0xAE => Unary(F32, I64, I::I64TruncF32S),
        0xAF => Unary(F32, I64, I::I64TruncF32U),
        0xB0 => Unary(F64, I64, I::I64TruncF64S),
        0xB1 => Unary(F64, I64, I::I64TruncF64U),
        0xB2 => Unary(I32, F32, I::F32ConvertI32S),
        0xB3 => Unary(I32, F32, I::F32ConvertI32U),
        0xB4 => Unary(I64, F32, I::F32ConvertI64S),
        0xB5 => Unary(I64, F32, I::F32ConvertI64U),
        0xB6 => Unary(F64, F32, I::F32DemoteF64),
        0xB7 => Unary(I32, F64, I::F64ConvertI32S),
        0xB8 => Unary(I32, F64, I::F64ConvertI32U),
        0xB9 => Unary(I64, F64, I::F64ConvertI64S),
        0xBA => Unary(I64, F64, I::F64ConvertI64U),
        0xBB => Unary(F32, F64, I::F64PromoteF32),
        0xBC => Same(F32, I32),
        0xBD => Same(F64, I64),
        0xBE => Same(I32, F32),
        0xBF => Same(I64, F64),
        0xC0 => Unary(I32, I32, I::I32Extend8S),
        0xC1 => Unary(I32, I32, I::I32Extend16S),
        0xC2 => Unary(I64, I64, I::I64Extend8S),
        0xC3 => Unary(I64, I64, I::I64Extend16S),
        0xC4 => Unary(I64, I64, I::I64Extend32S),
        _ => return None,
    })
}

/// The saturating conversions, 0xFC 0 to 7.
pub(crate) fn saturating(op: u32) -> Option<Operator> {
    use Instr as I;
    use Operator::Unary;
    Some(match op {
        0 => Unary(F32, I32, I::I32TruncSatF32S),
        1 => Unary(F32, I32, I::I32TruncSatF32U),
        2 => Unary(F64, I32, I::I32TruncSatF64S),
        3 => Unary(F64, I32, I::I32TruncSatF64U),
        4 => Unary(F32, I64, I::I64TruncSatF32S),
        5 => Unary(F32, I64, I::I64TruncSatF32U),
        6 => Unary(F64, I64, I::I64TruncSatF64S),
        7 => Unary(F64, I64, I::I64TruncSatF64U),
        _ => return None,
    })
}

/// An instruction with a constant as its second operand.
type Immediate = fn(Reg, Reg, i16) -> Instr;

/// The form of an operator whose second operand is the constant `value`
/// (the slot value), if there is one.
#[rustfmt::skip]
pub(crate) fn immediate(op: u32, value: u64) -> Option<(Immediate, i16)> {
    use Instr as I;
    let narrow = op < 0x50 || (0x67..0x79).contains(&op);
    let number = if narrow {
        i64::from(value as u32 as i32)
    } else {
        value as i64
    };
    // `a - c` is `a + -c`.
    let number = match op {
        0x6B | 0x7D => number.wrapping_neg(),
        0x74..=0x77 => number & 31,
        0x78 => (32 - (number & 31)) & 31,
        0x86..=0x89 => number & 63,
        0x8A => (64 - (number & 63)) & 63,
        _ => number,
    };
    let make: Immediate = match op {
        0x46 => I::I32EqI, 0x47 => I::I32NeI,
        0x48 => I::I32LtSI, 0x49 => I::I32LtUI, 0x4A => I::I32GtSI, 0x4B => I::I32GtUI,
        0x4C => I::I32LeSI, 0x4D => I::I32LeUI, 0x4E => I::I32GeSI, 0x4F => I::I32GeUI,
        0x51 => I::I64EqI, 0x52 => I::I64NeI,
        0x53 => I::I64LtSI, 0x54 => I::I64LtUI, 0x55 => I::I64GtSI, 0x56 => I::I64GtUI,
        0x57 => I::I64LeSI, 0x58 => I::I64LeUI, 0x59 => I::I64GeSI, 0x5A => I::I64GeUI,
        0x6A | 0x6B => I::I32AddI, 0x6C => I::I32MulI,
        0x71 => I::I32AndI, 0x72 => I::I32OrI, 0x73 => I::I32XorI,
        0x74 => I::I32ShlI, 0x75 => I::I32ShrSI, 0x76 => I::I32ShrUI, 0x77 | 0x78 => I::I32RotlI,
        0x7C | 0x7D => I::I64AddI, 0x7E => I::I64MulI,
        0x83 => I::I64AndI, 0x84 => I::I64OrI, 0x85 => I::I64XorI,
        0x86 => I::I64ShlI, 0x87 => I::I64ShrSI, 0x88 => I::I64ShrUI, 0x89 | 0x8A => I::I64RotlI,
        _ => return None,
    };
    Some((make, i16::try_from(number).ok()?))
}

/// The opcode that gives the same result with the operands exchanged.
pub(crate) fn mirrored(op: u32) -> Option<u32> {
    Some(match op {
        0x46 | 0x47 | 0x51 | 0x52 | 0x6A | 0x6C | 0x71..=0x73 | 0x7C | 0x7E | 0x83..=0x85 => op,
        // `a < b` is `b > a`, `a <= b` is `b >= a`.
        0x48 | 0x49 | 0x4C | 0x4D | 0x53 | 0x54 | 0x57 | 0x58 => op + 2,
        0x4A | 0x4B | 0x4E | 0x4F | 0x55 | 0x56 | 0x59 | 0x5A => op - 2,
        _ => return None,
    })
}

/// The comparison that gives the opposite result.
#[rustfmt::skip]
pub(crate) fn negated(compare: Instr) -> Option<Instr> {
    use Instr as I;
    Some(match compare {
        I::I32Eq(d, a, b) => I::I32Ne(d, a, b),
        I::I32Ne(d, a, b) => I::I32Eq(d, a, b),
        I::I32LtS(d, a, b) => I::I32LeS(d, b, a),
        I::I32LtU(d, a, b) => I::I32LeU(d, b, a),
        I::I32LeS(d, a, b) => I::I32LtS(d, b, a),
        I::I32LeU(d, a, b) => I::I32LtU(d, b, a),
        I::I32EqI(d, a, c) => I::I32NeI(d, a, c),
        I::I32NeI(d, a, c) => I::I32EqI(d, a, c),
        I::I32LtSI(d, a, c) => I::I32GeSI(d, a, c),
        I::I32LtUI(d, a, c) => I::I32GeUI(d, a, c),
        I::I32LeSI(d, a, c) => I::I32GtSI(d, a, c),
        I::I32LeUI(d, a, c) => I::I32GtUI(d, a, c),
        I::I32GtSI(d, a, c) => I::I32LeSI(d, a, c),
        I::I32GtUI(d, a, c) => I::I32LeUI(d, a, c),
        I::I32GeSI(d, a, c) => I::I32LtSI(d, a, c),
        I::I32GeUI(d, a, c) => I::I32LtUI(d, a, c),
        I::I64Eq(d, a, b) => I::I64Ne(d, a, b),
        I::I64Ne(d, a, b) => I::I64Eq(d, a, b),
        I::I64LtS(d, a, b) => I::I64LeS(d, b, a),
        I::I64LtU(d, a, b) => I::I64LeU(d, b, a),
        I::I64LeS(d, a, b) => I::I64LtS(d, b, a),
        I::I64LeU(d, a, b) => I::I64LtU(d, b, a),
        I::I64EqI(d, a, c) => I::I64NeI(d, a, c),
        I::I64NeI(d, a, c) => I::I64EqI(d, a, c),
        I::I64LtSI(d, a, c) => I::I64GeSI(d, a, c),
        I::I64LtUI(d, a, c) => I::I64GeUI(d, a, c),
        I::I64LeSI(d, a, c) => I::I64GtSI(d, a, c),
        I::I64LeUI(d, a, c) => I::I64GtUI(d, a, c),
        I::I64GtSI(d, a, c) => I::I64LeSI(d, a, c),
        I::I64GtUI(d, a, c) => I::I64LeUI(d, a, c),
        I::I64GeSI(d, a, c) => I::I64LtSI(d, a, c),
        I::I64GeUI(d, a, c) => I::I64LtUI(d, a, c),
        I::F32Eq(d, a, b) => I::F32Ne(d, a, b),
        I::F32Ne(d, a, b) => I::F32Eq(d, a, b),
        I::F64Eq(d, a, b) => I::F64Ne(d, a, b),
        I::F64Ne(d, a, b) => I::F64Eq(d, a, b),
        _ => return None,
    })
}

/// The jump (with an offset of 0) that a comparison and a jump make when the
/// comparison is true, or false with `negate`.
#[rustfmt::skip]
pub(crate) fn compare_jump(compare: Instr, negate: bool) -> Option<Instr> {
    use Instr as I;
    if negate {
        match compare {
            I::F64Lt(_, a, b) => return Some(I::BrF64NotLt(a, b, 0)),
            I::F64Le(_, a, b) => return Some(I::BrF64NotLe(a, b, 0)),
            _ => return compare_jump(negated(compare)?, false),
        }
    }
    Some(match compare {
        I::I32Eq(_, a, b) => I::BrI32Eq(a, b, 0),
        I::I32Ne(_, a, b) => I::BrI32Ne(a, b, 0),
        I::I32LtS(_, a, b) => I::BrI32LtS(a, b, 0),
        I::I32LtU(_, a, b) => I::BrI32LtU(a, b, 0),
        I::I32LeS(_, a, b) => I::BrI32LeS(a, b, 0),
        I::I32LeU(_, a, b) => I::BrI32LeU(a, b, 0),
        I::I32EqI(_, a, c) => I::BrI32EqI(a, c, 0),
        I::I32NeI(_, a, c) => I::BrI32NeI(a, c, 0),
        I::I32LtSI(_, a, c) => I::BrI32LtSI(a, c, 0),
        I::I32LtUI(_, a, c) => I::BrI32LtUI(a, c, 0),
        I::I32LeSI(_, a, c) => I::BrI32LeSI(a, c, 0),
        I::I32LeUI(_, a, c) => I::BrI32LeUI(a, c, 0),
        I::I32GtSI(_, a, c) => I::BrI32GtSI(a, c, 0),
        I::I32GtUI(_, a, c) => I::BrI32GtUI(a, c, 0),
        I::I32GeSI(_, a, c) => I::BrI32GeSI(a, c, 0),
        I::I32GeUI(_, a, c) => I::BrI32GeUI(a, c, 0),
        I::I64Eq(_, a, b) => I::BrI64Eq(a, b, 0),
        I::I64Ne(_, a, b) => I::BrI64Ne(a, b, 0),
        I::I64LtS(_, a, b) => I::BrI64LtS(a, b, 0),
        I::I64LtU(_, a, b) => I::BrI64LtU(a, b, 0),
        I::I64LeS(_, a, b) => I::BrI64LeS(a, b, 0),
        I::I64LeU(_, a, b) => I::BrI64LeU(a, b, 0),
        I::I64EqI(_, a, c) => I::BrI64EqI(a, c, 0),
        I::I64NeI(_, a, c) => I::BrI64NeI(a, c, 0),
        I::F64Lt(_, a, b) => I::BrF64Lt(a, b, 0),
        I::F64Le(_, a, b) => I::BrF64Le(a, b, 0),
        _ => return None,
    })
}

/// Puts the offset into a jump; false when it does not fit.
#[rustfmt::skip]
pub(crate) fn set_offset(jump: &mut Instr, offset: i32) -> bool {
    use Instr as I;
    match jump {
        I::Br(o) | I::BrIf(_, o) | I::BrIfZ(_, o) => *o = offset,
        I::BrI32Eq(_, _, o) | I::BrI32Ne(_, _, o) | I::BrI32LtS(_, _, o) | I::BrI32LtU(_, _, o)
        | I::BrI32LeS(_, _, o) | I::BrI32LeU(_, _, o)
        | I::BrI32EqI(_, _, o) | I::BrI32NeI(_, _, o) | I::BrI32LtSI(_, _, o)
        | I::BrI32LtUI(_, _, o) | I::BrI32LeSI(_, _, o) | I::BrI32LeUI(_, _, o)
        | I::BrI32GtSI(_, _, o) | I::BrI32GtUI(_, _, o) | I::BrI32GeSI(_, _, o)
        | I::BrI32GeUI(_, _, o) | I::BrI32AndI(_, _, o) | I::BrI32AndIZ(_, _, o)
        | I::BrI64Eq(_, _, o) | I::BrI64Ne(_, _, o) | I::BrI64LtS(_, _, o) | I::BrI64LtU(_, _, o)
        | I::BrI64LeS(_, _, o) | I::BrI64LeU(_, _, o)
        | I::BrI64EqI(_, _, o) | I::BrI64NeI(_, _, o)
        | I::BrF64Lt(_, _, o) | I::BrF64Le(_, _, o)
        | I::BrF64NotLt(_, _, o) | I::BrF64NotLe(_, _, o) => match i16::try_from(offset) {
            Ok(offset) => *o = offset,
            Err(_) => return false,
        },
        _ => return false,
    }
    true
}

/// A load or store: the type of the value, the largest alignment (as a power
/// of two) and the operation.
pub(crate) struct Access {
    pub(crate) ty: ValType,
    pub(crate) align: u32,
    pub(crate) store: bool,
    pub(crate) op: MemOp,
}

/// The loads and stores, opcodes 0x28 to 0x3E.
pub(crate) fn access(op: u32) -> Option<Access> {
    use MemOp as M;
    let (ty, align, op) = match op {
        0x28 => (I32, 2, M::Load32),
        0x29 => (I64, 3, M::Load64),
        0x2A => (F32, 2, M::Load32),
        0x2B => (F64, 3, M::Load64),
        0x2C => (I32, 0, M::I32Load8S),
        0x2D => (I32, 0, M::Load8U),
        0x2E => (I32, 1, M::I32Load16S),
        0x2F => (I32, 1, M::Load16U),
        0x30 => (I64, 0, M::I64Load8S),
        0x31 => (I64, 0, M::Load8U),
        0x32 => (I64, 1, M::I64Load16S),
        0x33 => (I64, 1, M::Load16U),
        0x34 => (I64, 2, M::I64Load32S),
        0x35 => (I64, 2, M::Load32),
        0x36 => (I32, 2, M::Store32),
        0x37 => (I64, 3, M::Store64),
        0x38 => (F32, 2, M::Store32),
        0x39 => (F64, 3, M::Store64),
        0x3A => (I32, 0, M::Store8),
        0x3B => (I32, 1, M::Store16),
        0x3C => (I64, 0, M::Store8),
        0x3D => (I64, 1, M::Store16),
        0x3E => (I64, 2, M::Store32),
        _ => return None,
    };
    let store = matches!(op, M::Store8 | M::Store16 | M::Store32 | M::Store64);
    Some(Access {
        ty,
        align,
        store,
        op,
    })
}

/// The instruction of an access with an offset of 16 bits, `register` being
/// the target of a load or the value of a store.
pub(crate) fn access_instr(op: MemOp, register: Reg, address: Reg, offset: u16) -> Instr {
    match op {
        MemOp::Load8U => Instr::Load8U(register, address, offset),
        MemOp::Load16U => Instr::Load16U(register, address, offset),
        MemOp::Load32 => Instr::Load32(register, address, offset),
        MemOp::Load64 => Instr::Load64(register, address, offset),
        MemOp::I32Load8S => Instr::I32Load8S(register, address, offset),
        MemOp::I32Load16S => Instr::I32Load16S(register, address, offset),
        MemOp::I64Load8S => Instr::I64Load8S(register, address, offset),
        MemOp::I64Load16S => Instr::I64Load16S(register, address, offset),
        MemOp::I64Load32S => Instr::I64Load32S(register, address, offset),
        MemOp::Store8 => Instr::Store8(address, register, offset),
        MemOp::Store16 => Instr::Store16(address, register, offset),
        MemOp::Store32 => Instr::Store32(address, register, offset),
        MemOp::Store64 => Instr::Store64(address, register, offset),
    }
}
