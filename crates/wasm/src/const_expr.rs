//! Constant expressions (core specification section 3.3.13,
//! <https://webassembly.github.io/spec/core/valid/instructions.html#constant-expressions>),
//! with the integer operators of the extended constant expressions.

use crate::code::type_name;
use crate::error::{Result, fail};
use crate::module::Module;
use crate::names::opcode_name;
use crate::reader::Reader;
use crate::types::ValType;

/// One step of a constant expression.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum ConstOp {
    /// The slot value of a number, or null.
    Value(u64),
    V128(u128),
    GlobalGet(u32),
    RefFunc(u32),
    I32Add,
    I32Sub,
    I32Mul,
    I64Add,
    I64Sub,
    I64Mul,
}

/// A constant expression: mostly one constant.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum ConstExpr {
    One(ConstOp),
    Many(Box<[ConstOp]>),
}

/// The value of a global: its slots, the low one first.
pub(crate) type Cell = [u64; 2];

/// What an expression reads when it runs.
pub(crate) trait ConstContext {
    /// The value of the global with this index.
    fn global(&self, index: u32) -> Cell;
    /// The reference to the function with this index.
    fn function(&self, index: u32) -> u64;
}

impl ConstExpr {
    /// The value.
    pub(crate) fn run(&self, context: &impl ConstContext) -> Cell {
        let ops = match self {
            ConstExpr::One(op) => std::slice::from_ref(op),
            ConstExpr::Many(ops) => ops,
        };
        let mut stack: Vec<Cell> = Vec::new();
        for op in ops {
            let value = match *op {
                ConstOp::Value(value) => [value, 0],
                ConstOp::V128(value) => [value as u64, (value >> 64) as u64],
                ConstOp::GlobalGet(index) => context.global(index),
                ConstOp::RefFunc(index) => [context.function(index), 0],
                operator => {
                    let b = stack.pop().unwrap_or_default()[0];
                    let a = stack.pop().unwrap_or_default()[0];
                    [binary(operator, a, b), 0]
                }
            };
            stack.push(value);
        }
        stack.pop().unwrap_or_default()
    }
}

fn binary(op: ConstOp, a: u64, b: u64) -> u64 {
    let (x, y) = (a as u32, b as u32);
    match op {
        ConstOp::I32Add => u64::from(x.wrapping_add(y)),
        ConstOp::I32Sub => u64::from(x.wrapping_sub(y)),
        ConstOp::I32Mul => u64::from(x.wrapping_mul(y)),
        ConstOp::I64Add => a.wrapping_add(b),
        ConstOp::I64Sub => a.wrapping_sub(b),
        _ => a.wrapping_mul(b),
    }
}

/// The operator of an opcode of the extended constant expressions.
fn operator(opcode: u8) -> (ConstOp, ValType) {
    match opcode {
        0x6A => (ConstOp::I32Add, ValType::I32),
        0x6B => (ConstOp::I32Sub, ValType::I32),
        0x6C => (ConstOp::I32Mul, ValType::I32),
        0x7C => (ConstOp::I64Add, ValType::I64),
        0x7D => (ConstOp::I64Sub, ValType::I64),
        _ => (ConstOp::I64Mul, ValType::I64),
    }
}

/// Reads and checks an expression that gives a value of type `expected`.
/// The functions that it refers to count as declared
/// ([`Module::declare`]).
pub(crate) fn read(
    reader: &mut Reader<'_>,
    module: &mut Module,
    expected: ValType,
) -> Result<ConstExpr> {
    let start = reader.pos();
    let mut ops: Vec<ConstOp> = Vec::new();
    let mut stack: Vec<ValType> = Vec::new();
    loop {
        let at = reader.pos();
        let opcode = reader.u8("opcode")?;
        let (op, ty) = match opcode {
            0x0B => break,
            0x23 => {
                let index = reader.u32("global index")?;
                let Some(global) = module.globals.get(index as usize) else {
                    return fail(at + 1, format!("Invalid global index: {index}"));
                };
                if global.ty.mutable {
                    return fail(
                        at + 1,
                        "mutable globals cannot be used in constant expressions",
                    );
                }
                (ConstOp::GlobalGet(index), global.ty.value)
            }
            0x41 => {
                let value = reader.i32("i32.const")?;
                (ConstOp::Value(u64::from(value as u32)), ValType::I32)
            }
            0x42 => {
                let value = reader.i64("i64.const")?;
                (ConstOp::Value(value as u64), ValType::I64)
            }
            0x43 => {
                let bits = u32::from_le_bytes(reader.array()?);
                (ConstOp::Value(u64::from(bits)), ValType::F32)
            }
            0x44 => {
                let bits = reader.array()?;
                (ConstOp::Value(u64::from_le_bytes(bits)), ValType::F64)
            }
            0x6A..=0x6C | 0x7C..=0x7E => {
                let (op, ty) = operator(opcode);
                let (b, a) = (stack.pop(), stack.pop());
                if a != Some(ty) || b != Some(ty) {
                    return fail(
                        at,
                        format!("type error in constant expression operands (expected {ty})"),
                    );
                }
                (op, ty)
            }
            0xD0 => {
                let ty = Module::ref_type(reader, "ref.null")?;
                (ConstOp::Value(crate::code::NULL), ty)
            }
            0xD2 => {
                let index = reader.u32("function index")?;
                if index as usize >= module.functions.len() {
                    return fail(at + 1, format!("function index #{index} is out of bounds"));
                }
                module.declare(index);
                (ConstOp::RefFunc(index), ValType::FuncRef)
            }
            0xFD if reader.peek() == Some(12) => {
                reader.u8("opcode")?;
                let value = u128::from_le_bytes(reader.array()?);
                (ConstOp::V128(value), ValType::V128)
            }
            _ => {
                return fail(
                    at,
                    format!(
                        "opcode {} is not allowed in constant expressions",
                        opcode_name(u32::from(opcode))
                    ),
                );
            }
        };
        ops.push(op);
        stack.push(ty);
    }
    check_result(&mut stack, expected, start, reader.pos() - 1)?;
    Ok(match <[ConstOp; 1]>::try_from(ops) {
        Ok([op]) => ConstExpr::One(op),
        Err(ops) => ConstExpr::Many(ops.into_boxed_slice()),
    })
}

/// The expression, from `start` to `end`, must leave one value of type
/// `expected`.
fn check_result(
    stack: &mut Vec<ValType>,
    expected: ValType,
    start: usize,
    end: usize,
) -> Result<()> {
    if stack.len() != 1 {
        return fail(
            end,
            format!(
                "expected 1 elements on the stack for constant expression, found {}",
                stack.len()
            ),
        );
    }
    let found = stack.pop();
    if found != Some(expected) {
        return fail(
            start,
            format!(
                "type error in constant expression[0] (expected {expected}, got {})",
                type_name(found)
            ),
        );
    }
    Ok(())
}
