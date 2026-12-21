//! Constant values and the folding of operators and constructors (GLSL ES
//! 3.00 §4.3.3, §5.4, §5.9, §5.10;
//! <https://registry.khronos.org/OpenGL/specs/es/3.0/GLSL_ES_Specification_3.00.pdf>).
//!
//! A constant is the list of its scalar components: a matrix in column
//! order, an array element after element, a struct member after member.
//! Integers are 32 bits and wrap; floats are single precision. A division
//! by zero gives an unspecified value (GLSL §5.9), here 0 for integers and
//! the IEEE result for floats, without a diagnostic.

use std::sync::Arc;

use crate::tree::{BinaryOp, UnaryOp};
use crate::types::{Scalar, Type};

/// One scalar component of a constant.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Value {
    Bool(bool),
    Int(i32),
    Uint(u32),
    Float(f32),
}

/// A folded constant, shared between the expressions that refer to it.
pub(crate) type Const = Arc<[Value]>;

impl Value {
    /// The zero of a scalar kind.
    pub(crate) fn zero(s: Scalar) -> Self {
        match s {
            Scalar::Bool => Self::Bool(false),
            Scalar::Int => Self::Int(0),
            Scalar::Uint => Self::Uint(0),
            Scalar::Float => Self::Float(0.0),
        }
    }

    /// The one of a scalar kind.
    pub(crate) fn one(s: Scalar) -> Self {
        match s {
            Scalar::Bool => Self::Bool(true),
            Scalar::Int => Self::Int(1),
            Scalar::Uint => Self::Uint(1),
            Scalar::Float => Self::Float(1.0),
        }
    }

    /// The conversion of a constructor (GLSL §5.4.1).
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    pub(crate) fn convert(self, to: Scalar) -> Self {
        match (self, to) {
            (Self::Bool(b), _) => {
                if b {
                    Self::one(to)
                } else {
                    Self::zero(to)
                }
            }
            (Self::Int(v), Scalar::Bool) => Self::Bool(v != 0),
            (Self::Int(v), Scalar::Int) => Self::Int(v),
            (Self::Int(v), Scalar::Uint) => Self::Uint(v as u32),
            (Self::Int(v), Scalar::Float) => Self::Float(v as f32),
            (Self::Uint(v), Scalar::Bool) => Self::Bool(v != 0),
            (Self::Uint(v), Scalar::Int) => Self::Int(v as i32),
            (Self::Uint(v), Scalar::Uint) => Self::Uint(v),
            (Self::Uint(v), Scalar::Float) => Self::Float(v as f32),
            (Self::Float(v), Scalar::Bool) => Self::Bool(v != 0.0),
            (Self::Float(v), Scalar::Int) => Self::Int(v as i32),
            (Self::Float(v), Scalar::Uint) => {
                Self::Uint(if v < 0.0 { (v as i32) as u32 } else { v as u32 })
            }
            (Self::Float(v), Scalar::Float) => Self::Float(v),
        }
    }

    /// The value as a float (for the float built-ins).
    pub(crate) fn f(self) -> f32 {
        match self {
            Self::Float(v) => v,
            other => match other.convert(Scalar::Float) {
                Self::Float(v) => v,
                _ => 0.0,
            },
        }
    }

    /// The value as an int (indices, sizes, offsets).
    pub(crate) fn as_i64(self) -> i64 {
        match self {
            Self::Bool(b) => i64::from(b),
            Self::Int(v) => i64::from(v),
            Self::Uint(v) => i64::from(v),
            #[allow(clippy::cast_possible_truncation)]
            Self::Float(v) => v as i64,
        }
    }

    /// The value as a Boolean.
    pub(crate) fn truth(self) -> bool {
        matches!(self, Self::Bool(true))
    }
}

/// A component-wise operation of two scalars of one kind.
fn scalar_binary(op: BinaryOp, a: Value, b: Value) -> Value {
    use BinaryOp as B;
    use Value as V;
    // Shifts: the operands may differ in signedness (GLSL §5.9). A count
    // outside 0..32 is undefined; it is taken modulo 32.
    if is_shift(op) {
        return match a {
            V::Int(x) => V::Int(shift_i(op, x, b)),
            V::Uint(x) => V::Uint(shift_u(op, x, b)),
            _ => a,
        };
    }
    match (a, b) {
        (V::Int(x), V::Int(y)) => match op {
            B::Add => V::Int(x.wrapping_add(y)),
            B::Sub => V::Int(x.wrapping_sub(y)),
            B::Mul => V::Int(x.wrapping_mul(y)),
            B::Div => V::Int(if y == 0 { 0 } else { x.wrapping_div(y) }),
            B::Mod => V::Int(if y == 0 { 0 } else { x.wrapping_rem(y) }),
            B::BitAnd => V::Int(x & y),
            B::BitOr => V::Int(x | y),
            B::BitXor => V::Int(x ^ y),
            B::Lt => V::Bool(x < y),
            B::Gt => V::Bool(x > y),
            B::Le => V::Bool(x <= y),
            B::Ge => V::Bool(x >= y),
            _ => a,
        },
        (V::Uint(x), V::Uint(y)) => match op {
            B::Add => V::Uint(x.wrapping_add(y)),
            B::Sub => V::Uint(x.wrapping_sub(y)),
            B::Mul => V::Uint(x.wrapping_mul(y)),
            B::Div => V::Uint(x.checked_div(y).unwrap_or(0)),
            B::Mod => V::Uint(x.checked_rem(y).unwrap_or(0)),
            B::BitAnd => V::Uint(x & y),
            B::BitOr => V::Uint(x | y),
            B::BitXor => V::Uint(x ^ y),
            B::Lt => V::Bool(x < y),
            B::Gt => V::Bool(x > y),
            B::Le => V::Bool(x <= y),
            B::Ge => V::Bool(x >= y),
            _ => a,
        },
        (V::Float(x), V::Float(y)) => match op {
            B::Add => V::Float(x + y),
            B::Sub => V::Float(x - y),
            B::Mul => V::Float(x * y),
            B::Div => V::Float(x / y),
            B::Lt => V::Bool(x < y),
            B::Gt => V::Bool(x > y),
            B::Le => V::Bool(x <= y),
            B::Ge => V::Bool(x >= y),
            _ => a,
        },
        (V::Bool(x), V::Bool(y)) => match op {
            B::And => V::Bool(x && y),
            B::Or => V::Bool(x || y),
            B::Xor => V::Bool(x != y),
            _ => a,
        },
        _ => a,
    }
}

fn is_shift(op: BinaryOp) -> bool {
    matches!(op, BinaryOp::Shl | BinaryOp::Shr)
}

#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
fn shift_count(b: Value) -> u32 {
    (b.as_i64() as u32) & 31
}

fn shift_i(op: BinaryOp, x: i32, b: Value) -> i32 {
    let n = shift_count(b);
    if op == BinaryOp::Shl { x << n } else { x >> n }
}

fn shift_u(op: BinaryOp, x: u32, b: Value) -> u32 {
    let n = shift_count(b);
    if op == BinaryOp::Shl { x << n } else { x >> n }
}

/// Folds a binary operator whose operand types the checks accepted.
/// `result` is the type of the result.
pub(crate) fn binary(
    op: BinaryOp,
    lt: Type,
    l: &[Value],
    rt: Type,
    r: &[Value],
    result: Type,
) -> Vec<Value> {
    match op {
        BinaryOp::Eq => return vec![Value::Bool(l == r)],
        BinaryOp::Ne => return vec![Value::Bool(l != r)],
        BinaryOp::Comma => return r.to_vec(),
        _ => {}
    }
    if op == BinaryOp::Mul
        && (lt.is_matrix() || rt.is_matrix())
        && lt.as_scalar().is_none()
        && rt.as_scalar().is_none()
    {
        return linear_multiply(lt, l, rt, r, result);
    }
    match (l.len(), r.len()) {
        (1, _) => r.iter().map(|&b| scalar_binary(op, l[0], b)).collect(),
        (_, 1) => l.iter().map(|&a| scalar_binary(op, a, r[0])).collect(),
        _ => l
            .iter()
            .zip(r)
            .map(|(&a, &b)| scalar_binary(op, a, b))
            .collect(),
    }
}

/// The linear algebraic product of a matrix and a matrix or vector (GLSL
/// §5.10). Components are in column order: column `c`, row `r` is at
/// `c * rows + r`.
fn linear_multiply(lt: Type, l: &[Value], rt: Type, r: &[Value], result: Type) -> Vec<Value> {
    let (lc, lr) = shape(lt, true);
    let (rc, rr) = shape(rt, false);
    let Some((_, out_c, out_r)) = result.as_num() else {
        return Vec::new();
    };
    let mut out = Vec::with_capacity(usize::from(out_c) * usize::from(out_r));
    for c in 0..usize::from(rc) {
        for row in 0..usize::from(lr) {
            let mut sum = 0.0f32;
            for k in 0..usize::from(lc.min(rr)) {
                let a = l.get(k * usize::from(lr) + row).map_or(0.0, |v| v.f());
                let b = r.get(c * usize::from(rr) + k).map_or(0.0, |v| v.f());
                sum += a * b;
            }
            out.push(Value::Float(sum));
        }
    }
    out
}

/// Columns and rows of an operand of a product: a left vector is a row
/// (N columns, 1 row), a right vector a column.
fn shape(t: Type, left: bool) -> (u8, u8) {
    match t.as_num() {
        Some((_, 1, n)) if left => (n, 1),
        Some((_, c, r)) => (c, r),
        None => (0, 0),
    }
}

/// Folds a prefix operator.
pub(crate) fn unary(op: UnaryOp, v: &[Value]) -> Vec<Value> {
    v.iter()
        .map(|&x| match (op, x) {
            (UnaryOp::Minus, Value::Int(a)) => Value::Int(a.wrapping_neg()),
            (UnaryOp::Minus, Value::Uint(a)) => Value::Uint(a.wrapping_neg()),
            (UnaryOp::Minus, Value::Float(a)) => Value::Float(-a),
            (UnaryOp::Not, Value::Bool(a)) => Value::Bool(!a),
            (UnaryOp::BitNot, Value::Int(a)) => Value::Int(!a),
            (UnaryOp::BitNot, Value::Uint(a)) => Value::Uint(!a),
            _ => x,
        })
        .collect()
}

/// Folds a constructor of a numeric type from numeric arguments (GLSL
/// §5.4.1, §5.4.2). The checks made sure that the arguments fit.
pub(crate) fn construct_num(target: Type, args: &[(Type, &[Value])]) -> Vec<Value> {
    let Some((scalar, cols, rows)) = target.as_num() else {
        return Vec::new();
    };
    let (cols, rows) = (usize::from(cols), usize::from(rows));
    let size = cols * rows;
    if let [(t, v)] = args {
        if t.as_scalar().is_some() && size > 1 {
            let x = v.first().copied().unwrap_or(Value::Int(0)).convert(scalar);
            if cols == 1 {
                return vec![x; size];
            }
            let zero = Value::zero(scalar);
            return (0..size)
                .map(|i| if i / rows == i % rows { x } else { zero })
                .collect();
        }
        if let (Some((_, ac, ar)), true) = (t.as_num(), cols > 1 && t.is_matrix()) {
            let (ac, ar) = (usize::from(ac), usize::from(ar));
            return (0..size)
                .map(|i| {
                    let (c, r) = (i / rows, i % rows);
                    if c < ac && r < ar {
                        v.get(c * ar + r)
                            .copied()
                            .unwrap_or(Value::Float(0.0))
                            .convert(scalar)
                    } else if c == r {
                        Value::one(scalar)
                    } else {
                        Value::zero(scalar)
                    }
                })
                .collect();
        }
    }
    args.iter()
        .flat_map(|(_, v)| v.iter())
        .take(size)
        .map(|v| v.convert(scalar))
        .collect()
}

/// Concatenates the values of the arguments of an array or struct
/// constructor.
pub(crate) fn concat(args: &[&[Value]]) -> Vec<Value> {
    args.iter().flat_map(|v| v.iter().copied()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::Scalar::{Float, Int, Uint};

    fn f(v: &[f32]) -> Vec<Value> {
        v.iter().map(|&x| Value::Float(x)).collect()
    }

    #[test]
    fn integers_wrap() {
        let max = [Value::Int(i32::MAX)];
        let one = [Value::Int(1)];
        let t = Type::INT;
        assert_eq!(
            binary(BinaryOp::Add, t, &max, t, &one, t),
            [Value::Int(i32::MIN)]
        );
        let min = [Value::Int(i32::MIN)];
        let m1 = [Value::Int(-1)];
        assert_eq!(
            binary(BinaryOp::Div, t, &min, t, &m1, t),
            [Value::Int(i32::MIN)]
        );
        assert_eq!(
            binary(BinaryOp::Div, t, &one, t, &[Value::Int(0)], t),
            [Value::Int(0)]
        );
        assert_eq!(unary(UnaryOp::Minus, &min), [Value::Int(i32::MIN)]);
        let u = Type::UINT;
        assert_eq!(
            binary(BinaryOp::Sub, u, &[Value::Uint(0)], u, &[Value::Uint(1)], u),
            [Value::Uint(u32::MAX)]
        );
        assert_eq!(
            binary(BinaryOp::Shl, t, &one, u, &[Value::Uint(33)], t),
            [Value::Int(2)]
        );
        assert_eq!(
            binary(BinaryOp::Shr, t, &[Value::Int(-8)], t, &one, t),
            [Value::Int(-4)]
        );
    }

    #[test]
    fn floats_are_single_precision() {
        let t = Type::FLOAT;
        let r = binary(BinaryOp::Add, t, &f(&[16_777_216.0]), t, &f(&[1.0]), t);
        assert_eq!(r, f(&[16_777_216.0]));
        let r = binary(BinaryOp::Div, t, &f(&[1.0]), t, &f(&[0.0]), t);
        assert_eq!(r, f(&[f32::INFINITY]));
    }

    #[test]
    fn matrix_products() {
        let m2 = Type::num(Float, 2, 2);
        // Columns (1, 2) and (3, 4): [[1, 3], [2, 4]].
        let m = f(&[1.0, 2.0, 3.0, 4.0]);
        let v = f(&[1.0, 1.0]);
        let v2 = Type::vector(Float, 2);
        assert_eq!(binary(BinaryOp::Mul, m2, &m, v2, &v, v2), f(&[4.0, 6.0]));
        assert_eq!(binary(BinaryOp::Mul, v2, &v, m2, &m, v2), f(&[3.0, 7.0]));
        assert_eq!(
            binary(BinaryOp::Mul, m2, &m, m2, &m, m2),
            f(&[7.0, 10.0, 15.0, 22.0])
        );
        // mat2x3 (2 columns of 3) * mat2 = mat2x3.
        let m23 = Type::num(Float, 2, 3);
        let a = f(&[1.0, 2.0, 3.0, 4.0, 5.0, 6.0]);
        let id = f(&[1.0, 0.0, 0.0, 1.0]);
        assert_eq!(binary(BinaryOp::Mul, m23, &a, m2, &id, m23), a);
    }

    #[test]
    fn constructors() {
        let v3 = Type::vector(Float, 3);
        let i = [Value::Int(2)];
        assert_eq!(construct_num(v3, &[(Type::INT, &i)]), f(&[2.0, 2.0, 2.0]));
        let m2 = Type::num(Float, 2, 2);
        assert_eq!(
            construct_num(m2, &[(Type::FLOAT, &f(&[3.0]))]),
            f(&[3.0, 0.0, 0.0, 3.0])
        );
        let m3 = Type::num(Float, 3, 3);
        let id3 = construct_num(m3, &[(m2, &f(&[1.0, 2.0, 3.0, 4.0]))]);
        assert_eq!(id3, f(&[1.0, 2.0, 0.0, 3.0, 4.0, 0.0, 0.0, 0.0, 1.0]));
        let u = Type::UINT;
        assert_eq!(
            construct_num(u, &[(Type::FLOAT, &f(&[3.7]))]),
            [Value::Uint(3)]
        );
        let iv2 = Type::vector(Int, 2);
        assert_eq!(
            construct_num(iv2, &[(v3, &f(&[1.5, -2.5, 9.0]))]),
            [Value::Int(1), Value::Int(-2)]
        );
        assert_eq!(Value::Int(-1).convert(Uint), Value::Uint(u32::MAX));
    }
}
