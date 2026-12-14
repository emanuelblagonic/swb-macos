//! Type conversions and the operators of the subset (ECMA-262 §7.1,
//! §7.2, §13.5 to §13.15, §6.1.6.1).
//!
//! The interpreter handles numbers in its fast paths; the general paths
//! here run when an operand needs a conversion or is a `BigInt` (the
//! `BigInt` operations and `ToNumeric` are in `vm/bigint.rs`). Conversions that can run
//! script code (`ToPrimitive` calls `valueOf` and `toString` through
//! re-entry) record their intermediate results in the current handle
//! scope, which the caller opened.

use swb_js_text::Str16;

use crate::heap::Gc;
use crate::object::{INVALID_ARRAY_LENGTH, Object, ObjectKind};
use crate::runtime::Runtime;
use crate::string::rope::MAX_DEPTH;
use crate::string::{JsString, PropertyKey};
use crate::value::{Equality, Value};
use crate::vm::bigint::{MIXED_TYPES, NOT_A_NUMBER, Numeric};
use crate::vm::function::{is_callable_kind, is_constructor_kind};
use crate::vm::number::number_to_string;
use crate::vm::time::UNITS_PER_STEP;
use crate::vm::{Intrinsic, VmError, VmResult, WellKnown};

/// The longest string (V8's limit: 2^29 − 24 code units).
pub(crate) const MAX_STRING_LENGTH: usize = (1 << 29) - 24;

/// The preferred type of `ToPrimitive`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Hint {
    Default,
    Number,
    String,
}

/// The numeric binary operators (`Add` only for its numeric part, after
/// `ApplyStringOrNumericBinaryOperator` ruled out strings).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum NumberOp {
    Add,
    Sub,
    Mul,
    Div,
    Rem,
    Exp,
    BitAnd,
    BitOr,
    BitXor,
    Shl,
    Shr,
    UShr,
}

/// The largest integer that `ToLength` gives (2^53 − 1).
pub(crate) const MAX_SAFE_INTEGER: f64 = 9_007_199_254_740_991.0;

/// `ToIntegerOrInfinity` (§7.1.5) of a Number.
pub(crate) fn to_integer_or_infinity(x: f64) -> f64 {
    if x.is_nan() {
        return 0.0;
    }
    // `trunc` keeps infinities; `+ 0.0` turns -0 into +0.
    x.trunc() + 0.0
}

/// A relative index (an integer or an infinity) as an absolute one: a
/// negative value counts from the end, and the result is clamped to
/// `0..=length` (the start and end of `slice`, `splice`, `fill` and the
/// like).
pub(crate) fn clamp_from_end(relative: f64, length: f64) -> f64 {
    if relative < 0.0 {
        (length + relative).max(0.0)
    } else {
        relative.min(length)
    }
}

/// The first index of `indexOf` and `includes` from `fromIndex` (an
/// integer, not +∞): a negative value counts from the end; a large value
/// is not clamped.
pub(crate) fn from_index_start(from_index: f64, length: f64) -> f64 {
    if from_index >= 0.0 {
        from_index
    } else {
        (length + from_index).max(0.0)
    }
}

/// `ToLength` (§7.1.20) of a Number.
pub(crate) fn to_length(x: f64) -> f64 {
    to_integer_or_infinity(x).clamp(0.0, MAX_SAFE_INTEGER)
}

/// The length of a new array for a Number: an integer from 0 to 2^32 − 1,
/// else a `RangeError` (`ArrayCreate`, §10.4.2.2, and `Array(len)`).
pub(crate) fn checked_array_length(length: f64) -> VmResult<u32> {
    if (0.0..=f64::from(u32::MAX)).contains(&length) && length.fract() == 0.0 {
        Ok(length as u32)
    } else {
        Err(VmError::range_error(INVALID_ARRAY_LENGTH))
    }
}

/// `ToInt32` (§7.1.6).
pub(crate) fn to_int32(x: f64) -> i32 {
    to_uint32(x) as i32
}

/// `ToUint32` (§7.1.7).
pub(crate) fn to_uint32(x: f64) -> u32 {
    if !x.is_finite() {
        return 0;
    }
    let truncated = x.trunc();
    if truncated.abs() < 2_147_483_648.0 {
        return truncated as i32 as u32;
    }
    truncated.rem_euclid(4_294_967_296.0) as u32
}

/// `Number::exponentiate` (§6.1.6.1.3): differs from `powf` for a base of
/// ±1 with an infinite exponent and for a NaN exponent.
pub(crate) fn exponentiate(base: f64, exponent: f64) -> f64 {
    if exponent.is_nan() {
        return f64::NAN;
    }
    if exponent == 0.0 {
        return 1.0;
    }
    if base.abs() == 1.0 && exponent.is_infinite() {
        return f64::NAN;
    }
    base.powf(exponent)
}

/// `x * y` on integers: an integer unless it overflows or is `-0`.
pub(crate) fn int_mul(x: i32, y: i32) -> Value {
    match x.checked_mul(y) {
        Some(0) if x < 0 || y < 0 => Value::Double(-0.0),
        Some(product) => Value::Int(product),
        None => Value::Double(f64::from(x) * f64::from(y)),
    }
}

/// `x / y` on integers: an integer when exact and not `-0`.
pub(crate) fn int_div(x: i32, y: i32) -> Value {
    if y != 0 && !(x == i32::MIN && y == -1) && x % y == 0 && !(x == 0 && y < 0) {
        Value::Int(x / y)
    } else {
        Value::Double(f64::from(x) / f64::from(y))
    }
}

/// `x % y` on integers (the sign of the dividend; `-0` for a negative
/// dividend with a zero result).
pub(crate) fn int_rem(x: i32, y: i32) -> Value {
    if y == 0 || (x == i32::MIN && y == -1) {
        return Value::Double(f64::from(x) % f64::from(y));
    }
    match x % y {
        0 if x < 0 => Value::Double(-0.0),
        r => Value::Int(r),
    }
}

/// A numeric operator on two Numbers.
fn number_op(op: NumberOp, x: f64, y: f64) -> Value {
    match op {
        NumberOp::Add => Value::Double(x + y),
        NumberOp::Sub => Value::Double(x - y),
        NumberOp::Mul => Value::Double(x * y),
        NumberOp::Div => Value::Double(x / y),
        NumberOp::Rem => Value::Double(x % y),
        NumberOp::Exp => Value::Double(exponentiate(x, y)),
        NumberOp::BitAnd => Value::Int(to_int32(x) & to_int32(y)),
        NumberOp::BitOr => Value::Int(to_int32(x) | to_int32(y)),
        NumberOp::BitXor => Value::Int(to_int32(x) ^ to_int32(y)),
        NumberOp::Shl => Value::Int(to_int32(x).wrapping_shl(to_uint32(y) & 31)),
        NumberOp::Shr => Value::Int(to_int32(x) >> (to_uint32(y) & 31)),
        NumberOp::UShr => Value::number(f64::from(to_uint32(x) >> (to_uint32(y) & 31))),
    }
}

// The conversions keep the specification's names (`ToString` and others);
// they need the runtime mutably because they can run script code.
#[allow(clippy::wrong_self_convention)]
impl Runtime {
    /// `ToPrimitive` (§7.1.1): `@@toPrimitive` if the object has one,
    /// else `OrdinaryToPrimitive` (§7.1.1.1).
    pub(crate) fn to_primitive(&mut self, value: Value, hint: Hint) -> VmResult<Value> {
        let Value::Object(object) = value else {
            return Ok(value);
        };
        let key = self.symbol_key(WellKnown::ToPrimitive);
        if let Some(method) = self.get_method(value, key)? {
            let atoms = &self.vm.atoms;
            let hint = match hint {
                Hint::Default => atoms.default,
                Hint::Number => atoms.number,
                Hint::String => atoms.string,
            };
            let result = self.call(method, value, &[hint.into()])?;
            if matches!(result, Value::Object(_)) {
                return Err(VmError::type_error(
                    "Cannot convert object to primitive value",
                ));
            }
            return Ok(result);
        }
        self.ordinary_to_primitive(object, hint)
    }

    /// `OrdinaryToPrimitive(object, hint)` (§7.1.1.1): `toString` then
    /// `valueOf` for the hint String, else the other order. `Date`'s
    /// `@@toPrimitive` calls it.
    pub(crate) fn ordinary_to_primitive(
        &mut self,
        object: Gc<Object>,
        hint: Hint,
    ) -> VmResult<Value> {
        let value = Value::Object(object);
        let atoms = &self.vm.atoms;
        let order = if hint == Hint::String {
            [atoms.to_string, atoms.value_of]
        } else {
            [atoms.value_of, atoms.to_string]
        };
        for name in order {
            let method = self.get_value(value, PropertyKey::String(name))?;
            if self.is_callable(method)? {
                let result = self.call(method, object.into(), &[])?;
                if !matches!(result, Value::Object(_)) {
                    return Ok(result);
                }
            }
        }
        Err(VmError::type_error(
            "Cannot convert object to primitive value",
        ))
    }

    /// `GetMethod` (§7.3.11): `None` for `undefined` and `null`, a
    /// `TypeError` for a value that is not callable. The method is
    /// recorded in the current handle scope.
    pub(crate) fn get_method(&mut self, value: Value, key: PropertyKey) -> VmResult<Option<Value>> {
        let method = self.get_value(value, key)?;
        if method.is_nullish() {
            return Ok(None);
        }
        if !self.is_callable(method)? {
            return Err(self.not_callable(method));
        }
        Ok(Some(method))
    }

    /// `IsCallable` (§7.2.3).
    pub(crate) fn is_callable(&self, value: Value) -> VmResult<bool> {
        match value {
            Value::Object(object) => Ok(is_callable_kind(&self.heap.object(object)?.kind)),
            _ => Ok(false),
        }
    }

    /// `IsConstructor` (§7.2.4).
    pub fn is_constructor(&self, value: Value) -> VmResult<bool> {
        match value {
            Value::Object(object) => Ok(is_constructor_kind(&self.heap.object(object)?.kind)),
            _ => Ok(false),
        }
    }

    /// `ToNumber` (§7.1.4). `ToNumeric` is in `vm/bigint.rs`.
    #[inline]
    pub(crate) fn to_number(&mut self, value: Value) -> VmResult<f64> {
        match value {
            Value::Int(i) => Ok(f64::from(i)),
            Value::Double(d) => Ok(d),
            _ => self.to_number_slow(value),
        }
    }

    #[inline(never)]
    fn to_number_slow(&mut self, value: Value) -> VmResult<f64> {
        let primitive = self.to_primitive(value, Hint::Number)?;
        match primitive {
            Value::Undefined => Ok(f64::NAN),
            Value::Null => Ok(0.0),
            Value::Bool(b) => Ok(f64::from(u8::from(b))),
            Value::Int(i) => Ok(f64::from(i)),
            Value::Double(d) => Ok(d),
            Value::String(s) => self.string_to_number(s),
            Value::Symbol(_) => Err(VmError::type_error(
                "Cannot convert a Symbol value to a number",
            )),
            Value::BigInt(_) => Err(VmError::type_error(NOT_A_NUMBER)),
            Value::Object(_) | Value::Empty | Value::Cell(_) | Value::Lazy(_) => {
                Err(VmError::invariant("ToPrimitive returned an object"))
            }
        }
    }

    /// `ToString` (§7.1.17). The result is recorded in the current handle
    /// scope.
    pub(crate) fn to_string(&mut self, value: Value) -> VmResult<Gc<JsString>> {
        let primitive = self.to_primitive(value, Hint::String)?;
        let atoms = &self.vm.atoms;
        let string = match primitive {
            Value::String(s) => return Ok(s),
            Value::Undefined => atoms.undefined,
            Value::Null => atoms.null,
            Value::Bool(true) => atoms.true_,
            Value::Bool(false) => atoms.false_,
            Value::Int(i) => self.heap.alloc_str(&i.to_string())?,
            Value::Double(d) => self.heap.alloc_str(&number_to_string(d))?,
            Value::Symbol(_) => {
                return Err(VmError::type_error(
                    "Cannot convert a Symbol value to a string",
                ));
            }
            Value::BigInt(b) => self.bigint_to_string(b, 10)?,
            Value::Object(_) | Value::Empty | Value::Cell(_) | Value::Lazy(_) => {
                return Err(VmError::invariant("ToPrimitive returned an object"));
            }
        };
        self.heap.record(string);
        Ok(string)
    }

    /// The property key of a string value (`Heap::key_from_string`); a
    /// rope is flattened first with the time charged
    /// ([`Runtime::flatten_no_gc`]: no collection).
    pub(crate) fn string_key(&mut self, string: Gc<JsString>) -> VmResult<PropertyKey> {
        if self.heap.string(string)?.is_rope() {
            self.flatten_no_gc(string)?;
        }
        Ok(self.heap.key_from_string(string)?)
    }

    /// `ToPropertyKey` (§7.1.19).
    pub(crate) fn to_property_key(&mut self, value: Value) -> VmResult<PropertyKey> {
        match value {
            Value::Int(i) if i >= 0 => return Ok(PropertyKey::Index(i as u32)),
            Value::Symbol(symbol) => return Ok(PropertyKey::Symbol(symbol)),
            Value::String(string) => return self.string_key(string),
            _ => {}
        }
        let primitive = self.to_primitive(value, Hint::String)?;
        if let Value::Symbol(symbol) = primitive {
            return Ok(PropertyKey::Symbol(symbol));
        }
        let string = self.to_string(primitive)?;
        self.string_key(string)
    }

    /// The key of a value that `ToKey` produced (no script code runs).
    pub(crate) fn key_from_converted(&mut self, value: Value) -> VmResult<PropertyKey> {
        match value {
            Value::Int(i) if i >= 0 => Ok(PropertyKey::Index(i as u32)),
            Value::Double(d) if (0.0..4_294_967_295.0).contains(&d) && d.fract() == 0.0 => {
                Ok(PropertyKey::Index(d as u32))
            }
            Value::String(string) => self.string_key(string),
            Value::Symbol(symbol) => Ok(PropertyKey::Symbol(symbol)),
            _ => Err(VmError::invariant("a key register without a converted key")),
        }
    }

    /// `ToBoolean` (§7.1.2).
    pub(crate) fn to_boolean(&self, value: Value) -> VmResult<bool> {
        Ok(match value {
            Value::Undefined | Value::Null => false,
            Value::Bool(b) => b,
            Value::Int(i) => i != 0,
            Value::Double(d) => !(d == 0.0 || d.is_nan()),
            Value::String(s) => !self.heap.string(s)?.is_empty(),
            Value::Symbol(_) => true,
            // Annex B.3.6: an object with `[[IsHTMLDDA]]` is false.
            Value::Object(object) => !self.heap.is_html_dda(object),
            Value::BigInt(b) => !self.heap.bigint(b)?.is_zero(),
            Value::Empty | Value::Cell(_) | Value::Lazy(_) => {
                return Err(VmError::invariant("ToBoolean of an internal value"));
            }
        })
    }

    /// `ToObject` (§7.1.18): a wrapper object for a primitive. The result
    /// is not recorded in a handle scope: the caller roots it before the
    /// next allocation (`coerce_this` stores it in `Frame::this`).
    pub(crate) fn to_object(&mut self, value: Value) -> VmResult<Gc<Object>> {
        let realm = self.current_realm();
        let (kind, proto) = match value {
            Value::Object(object) => return Ok(object),
            Value::Undefined | Value::Null => {
                return Err(VmError::type_error(crate::vm::messages::NULLISH_TO_OBJECT));
            }
            Value::String(s) => {
                // The string of a String object is flat (`object/ops.rs`).
                self.flatten_no_gc(s)?;
                (ObjectKind::StringWrapper(s), Intrinsic::StringPrototype)
            }
            Value::Int(i) => (
                ObjectKind::NumberWrapper(f64::from(i)),
                Intrinsic::NumberPrototype,
            ),
            Value::Double(d) => (ObjectKind::NumberWrapper(d), Intrinsic::NumberPrototype),
            Value::Bool(b) => (ObjectKind::BooleanWrapper(b), Intrinsic::BooleanPrototype),
            Value::Symbol(s) => (ObjectKind::SymbolWrapper(s), Intrinsic::SymbolPrototype),
            Value::BigInt(b) => (ObjectKind::BigIntWrapper(b), Intrinsic::BigIntPrototype),
            Value::Empty | Value::Cell(_) | Value::Lazy(_) => {
                return Err(VmError::type_error("Cannot convert value to object"));
            }
        };
        let proto = self.intrinsic(realm, proto)?;
        let object = self.heap.new_object_with_kind(Some(proto), kind)?;
        if let Value::String(s) = value {
            let length = self.heap.string(s)?.len();
            let key = PropertyKey::String(self.heap.length_atom());
            self.define(
                object,
                key,
                Value::number(length as f64),
                false,
                false,
                false,
            )?;
        }
        Ok(object)
    }

    /// `typeof` (§13.5.3).
    pub(crate) fn typeof_value(&self, value: Value) -> VmResult<Gc<JsString>> {
        let atoms = &self.vm.atoms;
        Ok(match value {
            Value::Undefined => atoms.undefined,
            Value::Null => atoms.object,
            Value::Bool(_) => atoms.boolean,
            Value::Int(_) | Value::Double(_) => atoms.number,
            Value::String(_) => atoms.string,
            Value::Symbol(_) => atoms.symbol,
            Value::BigInt(_) => atoms.bigint,
            Value::Object(object) => {
                // Annex B.3.6: `[[IsHTMLDDA]]` before the callable test.
                if self.heap.is_html_dda(object) {
                    atoms.undefined
                } else if is_callable_kind(&self.heap.object(object)?.kind) {
                    atoms.function
                } else {
                    atoms.object
                }
            }
            Value::Empty | Value::Cell(_) | Value::Lazy(_) => {
                return Err(VmError::invariant("typeof of an internal value"));
            }
        })
    }

    /// `IsStrictlyEqual` (§7.2.15).
    pub(crate) fn strictly_equal(&self, a: Value, b: Value) -> VmResult<bool> {
        Ok(self.heap.equal(Equality::Strict, a, b)?)
    }

    /// `IsLooselyEqual` (§7.2.14). No script code runs unless an operand
    /// is an object.
    pub(crate) fn loosely_equal(&mut self, a: Value, b: Value) -> VmResult<bool> {
        let mut a = a;
        let mut b = b;
        // Each round removes one conversion, so the loop ends.
        loop {
            match (a, b) {
                (Value::Undefined | Value::Null, Value::Undefined | Value::Null) => {
                    return Ok(true);
                }
                // Steps 5 and 6: an object with `[[IsHTMLDDA]]` equals
                // `undefined` and `null`.
                (Value::Undefined | Value::Null, Value::Object(object))
                | (Value::Object(object), Value::Undefined | Value::Null) => {
                    return Ok(self.heap.is_html_dda(object));
                }
                (Value::Undefined | Value::Null, _) | (_, Value::Undefined | Value::Null) => {
                    return Ok(false);
                }
                (x, y) if same_type(x, y) => return self.strictly_equal(x, y),
                (Value::Int(_) | Value::Double(_), Value::String(_)) => {
                    b = Value::Double(self.to_number(b)?);
                }
                (Value::String(_), Value::Int(_) | Value::Double(_)) => {
                    a = Value::Double(self.to_number(a)?);
                }
                // Steps 7 and 8: StringToBigInt of the string; undefined
                // is not equal.
                (Value::BigInt(x), Value::String(y)) | (Value::String(y), Value::BigInt(x)) => {
                    let order = self.compare_bigint_string(x, y)?;
                    return Ok(order == Some(std::cmp::Ordering::Equal));
                }
                (Value::Bool(x), _) => a = Value::Int(i32::from(x)),
                (_, Value::Bool(y)) => b = Value::Int(i32::from(y)),
                (
                    Value::String(_)
                    | Value::Int(_)
                    | Value::Double(_)
                    | Value::BigInt(_)
                    | Value::Symbol(_),
                    Value::Object(_),
                ) => {
                    b = self.to_primitive(b, Hint::Default)?;
                    self.heap.record(b);
                }
                (
                    Value::Object(_),
                    Value::String(_)
                    | Value::Int(_)
                    | Value::Double(_)
                    | Value::BigInt(_)
                    | Value::Symbol(_),
                ) => {
                    a = self.to_primitive(a, Hint::Default)?;
                    self.heap.record(a);
                }
                // Step 13: the mathematical values; NaN and the infinities
                // equal no BigInt.
                (Value::BigInt(x), Value::Int(_) | Value::Double(_))
                | (Value::Int(_) | Value::Double(_), Value::BigInt(x)) => {
                    let y = a.as_number().or(b.as_number()).unwrap_or(f64::NAN);
                    let order = self.compare_bigint_number(x, y)?;
                    return Ok(order == Some(std::cmp::Ordering::Equal));
                }
                _ => return Ok(false),
            }
        }
    }

    /// The relational operators through `IsLessThan` (§7.2.13). With
    /// `left_first` false, `y` is converted before `x` (for `>` and `<=`,
    /// whose operands are swapped). With `or_equal`, the result is true
    /// when `IsLessThan` is false (not undefined): `<=` and `>=`.
    pub(crate) fn compare_values(
        &mut self,
        x: Value,
        y: Value,
        swapped: bool,
        or_equal: bool,
    ) -> VmResult<bool> {
        let (px, py) = if swapped {
            let py = self.to_primitive(y, Hint::Number)?;
            self.heap.record(py);
            let px = self.to_primitive(x, Hint::Number)?;
            (px, py)
        } else {
            let px = self.to_primitive(x, Hint::Number)?;
            self.heap.record(px);
            let py = self.to_primitive(y, Hint::Number)?;
            (px, py)
        };
        let less = self.primitives_less_than(px, py, swapped)?;
        Ok(if or_equal {
            less == Some(false)
        } else {
            less == Some(true)
        })
    }

    /// Steps 3 and 4 of `IsLessThan` (§7.2.13) for two primitives: `None`
    /// for undefined. With `swapped`, `py` converts before `px`.
    fn primitives_less_than(
        &mut self,
        px: Value,
        py: Value,
        swapped: bool,
    ) -> VmResult<Option<bool>> {
        use std::cmp::Ordering;
        match (px, py) {
            (Value::String(a), Value::String(b)) => {
                return Ok(Some(self.heap.compare_strings(a, b)? == Ordering::Less));
            }
            (Value::BigInt(x), Value::String(y)) => {
                let order = self.compare_bigint_string(x, y)?;
                return Ok(order.map(|order| order == Ordering::Less));
            }
            (Value::String(x), Value::BigInt(y)) => {
                let order = self.compare_bigint_string(y, x)?;
                return Ok(order.map(|order| order == Ordering::Greater));
            }
            _ => {}
        }
        let (nx, ny) = if swapped {
            let ny = self.to_numeric(py)?;
            (self.to_numeric(px)?, ny)
        } else {
            let nx = self.to_numeric(px)?;
            (nx, self.to_numeric(py)?)
        };
        Ok(match (nx, ny) {
            (Numeric::Number(x), Numeric::Number(y)) => {
                (!x.is_nan() && !y.is_nan()).then_some(x < y)
            }
            (Numeric::BigInt(x), Numeric::BigInt(y)) => {
                Some(self.compare_bigints(x, y)? == Ordering::Less)
            }
            (Numeric::BigInt(x), Numeric::Number(y)) => self
                .compare_bigint_number(x, y)?
                .map(|order| order == Ordering::Less),
            (Numeric::Number(x), Numeric::BigInt(y)) => self
                .compare_bigint_number(y, x)?
                .map(|order| order == Ordering::Greater),
        })
    }

    /// The `+` operator for operands that are not both Numbers (§13.15.3
    /// `ApplyStringOrNumericBinaryOperator`).
    pub(crate) fn add_slow(&mut self, a: Value, b: Value) -> VmResult<Value> {
        let pa = self.to_primitive(a, Hint::Default)?;
        self.heap.record(pa);
        let pb = self.to_primitive(b, Hint::Default)?;
        self.heap.record(pb);
        if matches!(pa, Value::String(_)) || matches!(pb, Value::String(_)) {
            let sa = self.to_string(pa)?;
            let sb = self.to_string(pb)?;
            return Ok(Value::String(self.concat(sa, sb)?));
        }
        self.arith_slow(NumberOp::Add, pa, pb)
    }

    /// A numeric binary operator for operands that are not both Numbers
    /// (steps 3 to 7 of `ApplyStringOrNumericBinaryOperator`, §13.15.3):
    /// `ToNumeric` of both, the Number or the `BigInt` operation, a
    /// `TypeError` for a Number and a `BigInt`.
    pub(crate) fn arith_slow(&mut self, op: NumberOp, a: Value, b: Value) -> VmResult<Value> {
        let x = self.to_numeric(a)?;
        let y = self.to_numeric(b)?;
        match (x, y) {
            (Numeric::Number(x), Numeric::Number(y)) => Ok(number_op(op, x, y)),
            (Numeric::BigInt(x), Numeric::BigInt(y)) => self.bigint_binary(op, x, y),
            _ => Err(VmError::type_error(MIXED_TYPES)),
        }
    }

    /// The concatenation of two strings (ADR 0026 section 7; the rules are
    /// in `string/rope.rs`): a flat copy of a short result, otherwise a
    /// rope. An operand at the depth limit of ropes is rebalanced first.
    /// Never collects: every allocation is a node, a short leaf or a chunk
    /// of a rebalance, which checks the heap limit.
    pub(crate) fn concat(&mut self, a: Gc<JsString>, b: Gc<JsString>) -> VmResult<Gc<JsString>> {
        let (len_a, depth_a) = self.len_and_depth(a)?;
        let (len_b, depth_b) = self.len_and_depth(b)?;
        if len_a == 0 {
            return Ok(b);
        }
        if len_b == 0 {
            return Ok(a);
        }
        if len_a + len_b > MAX_STRING_LENGTH {
            return Err(VmError::range_error("Invalid string length"));
        }
        if depth_a >= MAX_DEPTH {
            self.rebalance(a)?;
        }
        // `b` can be `a` (`s + s`), rebalanced just now.
        if depth_b >= MAX_DEPTH && self.len_and_depth(b)?.1 >= MAX_DEPTH {
            self.rebalance(b)?;
        }
        let done = self.heap.concat_strings(a, b)?;
        // Charged after the copy; the result is not rooted, so a check
        // that ends the script is the only thing that can follow.
        self.charge_units(done.copied)?;
        Ok(done.string)
    }

    fn len_and_depth(&self, string: Gc<JsString>) -> VmResult<(usize, u16)> {
        let string = self.heap.string(string)?;
        Ok((string.len(), string.depth()))
    }

    /// Rebalances a rope in place (`Heap::rebalance_with`), with the time
    /// charged during the work. No collection.
    fn rebalance(&mut self, string: Gc<JsString>) -> VmResult<()> {
        let vm = &mut self.vm;
        self.heap
            .rebalance_with(string, &mut |units| Ok(vm.charge(units / UNITS_PER_STEP)?))?;
        Ok(())
    }

    /// Flattens a rope in place ([`Heap::flatten`]); nothing happens to a
    /// flat string. A safepoint: it reserves the bytes of the flat text
    /// first, so the caller roots `string` and every other handle that it
    /// holds. The time is charged in proportion to the copy, during it.
    ///
    /// [`Heap::flatten`]: crate::heap::Heap::flatten
    pub(crate) fn flatten(&mut self, string: Gc<JsString>) -> VmResult<()> {
        let record = self.heap.string(string)?;
        if !record.is_rope() {
            return Ok(());
        }
        let bytes = record.len() * if record.is_latin1() { 1 } else { 2 };
        self.heap.reserve(bytes, &self.vm)?;
        let vm = &mut self.vm;
        self.heap
            .flatten_with(string, &mut |units| Ok(vm.charge(units / UNITS_PER_STEP)?))?;
        Ok(())
    }

    /// [`Runtime::flatten`] without the reservation: no collection, so the
    /// caller need not root anything; a flat text that does not fit under
    /// the heap limit ends the script ([`Heap::flatten`]). For paths that
    /// must not be a safepoint.
    ///
    /// [`Heap::flatten`]: crate::heap::Heap::flatten
    pub(crate) fn flatten_no_gc(&mut self, string: Gc<JsString>) -> VmResult<()> {
        let vm = &mut self.vm;
        self.heap
            .flatten_with(string, &mut |units| Ok(vm.charge(units / UNITS_PER_STEP)?))?;
        Ok(())
    }

    /// The code units of a string: [`Runtime::flatten`] (a safepoint),
    /// then the flat view. The view borrows the runtime; copy what must
    /// outlive the next allocation.
    pub(crate) fn flat_text(&mut self, string: Gc<JsString>) -> VmResult<Str16<'_>> {
        self.flatten(string)?;
        Ok(self.heap.text(string)?)
    }

    /// `x instanceof target` (§13.10.2 `InstanceofOperator`): the
    /// `@@hasInstance` method of the target, else `OrdinaryHasInstance`.
    pub(crate) fn instance_of(&mut self, value: Value, target: Value) -> VmResult<bool> {
        self.has_instance_loop(value, target, false)
    }

    /// `OrdinaryHasInstance` (§7.3.21).
    pub(crate) fn ordinary_has_instance(
        &mut self,
        constructor: Value,
        value: Value,
    ) -> VmResult<bool> {
        self.has_instance_loop(value, constructor, true)
    }

    /// `InstanceofOperator` and `OrdinaryHasInstance` as one loop: a bound
    /// function asks its target, which is the operator again (step 3 of
    /// §7.3.21), so a chain of bound functions needs no Rust recursion.
    /// `ordinary` skips the `@@hasInstance` lookup of the first target.
    fn has_instance_loop(
        &mut self,
        value: Value,
        mut target: Value,
        mut ordinary: bool,
    ) -> VmResult<bool> {
        loop {
            if !ordinary {
                if !matches!(target, Value::Object(_)) {
                    return Err(VmError::type_error(
                        "Right-hand side of 'instanceof' is not an object",
                    ));
                }
                let key = self.symbol_key(WellKnown::HasInstance);
                match self.get_method(target, key)? {
                    // Function.prototype[@@hasInstance] is
                    // OrdinaryHasInstance: no call needed.
                    Some(handler) if !self.is_default_has_instance(handler) => {
                        let result = self.call(handler, target, &[value])?;
                        return self.to_boolean(result);
                    }
                    None if !self.is_callable(target)? => {
                        return Err(VmError::type_error(
                            "Right-hand side of 'instanceof' is not callable",
                        ));
                    }
                    Some(_) | None => {}
                }
            }
            // OrdinaryHasInstance.
            let Value::Object(constructor) = target else {
                return Ok(false);
            };
            if !self.is_callable(target)? {
                return Ok(false);
            }
            if let ObjectKind::Bound(bound) = &self.heap.object(constructor)?.kind {
                target = bound.target.into();
                self.tick()?;
                ordinary = false;
                continue;
            }
            return self.ordinary_has_instance_tail(constructor, value);
        }
    }

    /// Steps 4 to 8 of `OrdinaryHasInstance`: the prototype chain walk.
    fn ordinary_has_instance_tail(
        &mut self,
        constructor: Gc<Object>,
        value: Value,
    ) -> VmResult<bool> {
        let Value::Object(object) = value else {
            return Ok(false);
        };
        let key = PropertyKey::String(self.vm.atoms.prototype);
        let proto = self.get_value(constructor.into(), key)?;
        let Value::Object(proto) = proto else {
            return Err(VmError::type_error(format!(
                "Function has non-object prototype '{}' in instanceof check",
                self.value_text(proto)
            )));
        };
        // A proxy's `getPrototypeOf` trap can make the chain endless; each
        // step is a step of the countdown.
        let mut current = self.get_prototype_of(object)?;
        while let Some(p) = current {
            if p == proto {
                return Ok(true);
            }
            self.tick()?;
            current = self.get_prototype_of(p)?;
        }
        Ok(false)
    }

    /// Whether `handler` is `Function.prototype[@@hasInstance]` of the
    /// current realm.
    fn is_default_has_instance(&self, handler: Value) -> bool {
        matches!(handler, Value::Object(h) if self
            .intrinsic(self.current_realm(), Intrinsic::FunctionHasInstance)
            .is_ok_and(|default| default == h))
    }
}

/// A property key as a register value (`ToKey`): an integer for an array
/// index below 2^31, otherwise the string or symbol.
pub(crate) fn key_as_value(key: PropertyKey) -> Value {
    match key {
        PropertyKey::Index(index) => match i32::try_from(index) {
            Ok(index) => Value::Int(index),
            Err(_) => Value::Double(f64::from(index)),
        },
        PropertyKey::String(string) => Value::String(string),
        PropertyKey::Symbol(symbol) => Value::Symbol(symbol),
    }
}

/// Whether two values have the same language type (for `IsLooselyEqual`).
fn same_type(a: Value, b: Value) -> bool {
    matches!(
        (a, b),
        (
            Value::Int(_) | Value::Double(_),
            Value::Int(_) | Value::Double(_)
        ) | (Value::String(_), Value::String(_))
            | (Value::Bool(_), Value::Bool(_))
            | (Value::Symbol(_), Value::Symbol(_))
            | (Value::BigInt(_), Value::BigInt(_))
            | (Value::Object(_), Value::Object(_))
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn int32_conversions_wrap() {
        assert_eq!(to_int32(4_294_967_295.0), -1);
        assert_eq!(to_int32(2_147_483_648.0), i32::MIN);
        assert_eq!(to_int32(-1.5), -1);
        assert_eq!(to_int32(f64::NAN), 0);
        assert_eq!(to_int32(f64::INFINITY), 0);
        assert_eq!(to_uint32(-1.0), u32::MAX);
        assert_eq!(to_uint32(1e20), 1_661_992_960);
    }

    #[test]
    fn length_conversions() {
        assert_eq!(to_length(-5.0), 0.0);
        assert_eq!(to_length(f64::NAN), 0.0);
        assert_eq!(to_length(f64::INFINITY), MAX_SAFE_INTEGER);
        assert_eq!(to_length(3.9), 3.0);
        assert!(to_integer_or_infinity(-0.5).is_sign_positive());
        assert_eq!(to_integer_or_infinity(f64::NEG_INFINITY), f64::NEG_INFINITY);
    }

    #[test]
    fn array_lengths_are_uint32_integers() {
        assert_eq!(checked_array_length(0.0).ok(), Some(0));
        assert_eq!(checked_array_length(-0.0).ok(), Some(0));
        assert_eq!(checked_array_length(4_294_967_295.0).ok(), Some(u32::MAX));
        for bad in [-1.0, 1.5, 4_294_967_296.0, f64::NAN, f64::INFINITY] {
            assert!(checked_array_length(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn integer_paths_keep_minus_zero() {
        assert!(matches!(int_mul(-3, 0), Value::Double(d) if d.is_sign_negative()));
        assert_eq!(int_mul(6, 7), Value::Int(42));
        assert!(matches!(int_div(0, -5), Value::Double(d) if d.is_sign_negative()));
        assert_eq!(int_div(10, 5), Value::Int(2));
        assert_eq!(int_div(7, 2), Value::Double(3.5));
        assert!(matches!(int_rem(-4, 2), Value::Double(d) if d.is_sign_negative()));
        assert_eq!(int_rem(-8, 3), Value::Int(-2));
        assert!(matches!(int_rem(5, 0), Value::Double(d) if d.is_nan()));
        assert!(exponentiate(1.0, f64::INFINITY).is_nan());
        assert_eq!(exponentiate(f64::NAN, 0.0), 1.0);
    }
}
