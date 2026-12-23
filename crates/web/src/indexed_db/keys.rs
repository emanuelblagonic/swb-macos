//! Keys (<https://w3c.github.io/IndexedDB/#key-construct>) as values of JavaScript, and
//! `IDBKeyRange`.
//!
//! The walks over arrays are iterative: a key can be 2,000 arrays deep. An array that is its
//! own member ends there too, and arrays that are members more than once end at the most
//! bytes of a key.

use swb_idb::{Key, KeyPart, KeyPath, KeyRange, KeyWriter};
use swb_js::{
    Gc, GenericData, HostData, Object, Property, PropertyKey, Runtime, Slots, Tracer, Value,
    VmResult,
};

use super::illegal;
use crate::bindings::{self as b, Cx, Exception, Platform};
use crate::generated as g;
use crate::state::WebState;
use crate::structured::MAX_KEY;

pub(super) fn data_error(message: &'static str) -> Exception {
    Exception::dom("DataError", message)
}

/// "Convert a value to a key" (<https://w3c.github.io/IndexedDB/#convert-value-to-key>);
/// `None` for an invalid key.
pub(super) fn to_key(rt: &mut Runtime, value: Value) -> b::Result<Option<Key>> {
    let mut writer = KeyWriter::default();
    // The arrays that are open, with their length and the member that comes next.
    let mut open: Vec<(Gc<Object>, u32, u32)> = Vec::new();
    let mut next = Some(value);
    let mut steps = 0_u32;
    loop {
        if let Some(value) = next.take() {
            match write_key(rt, &mut writer, value)? {
                Written::Invalid => return Ok(None),
                Written::Key => {}
                Written::Array(array, length) => open.push((array, length, 0)),
            }
            if writer.len() > MAX_KEY {
                return Ok(None);
            }
        }
        steps = steps.wrapping_add(1);
        if steps.is_multiple_of(1024) {
            rt.check_time()?;
        }
        let Some((array, length, at)) = open.last_mut() else {
            break;
        };
        if at == length {
            writer.end_array();
            open.pop();
            continue;
        }
        let (array, key) = (*array, PropertyKey::Index(*at));
        *at += 1;
        next = match rt.own_property_of(array, key)? {
            Some(Property::Data { value, .. }) => Some(value),
            Some(Property::Accessor { .. }) => Some(rt.get_key(array.into(), key)?),
            None => return Ok(None),
        };
    }
    Ok(writer.finish())
}

enum Written {
    Key,
    Invalid,
    Array(Gc<Object>, u32),
}

fn write_key(rt: &mut Runtime, writer: &mut KeyWriter, value: Value) -> b::Result<Written> {
    let valid = match value {
        Value::Int(number) => writer.number(f64::from(number)),
        Value::Double(number) => writer.number(number),
        Value::String(string) => {
            if rt.string_unit_count(string)? > MAX_KEY {
                return Ok(Written::Invalid);
            }
            writer.string(&rt.string_units(string)?);
            true
        }
        Value::Object(object) if rt.host_object(value).is_none() => match rt.slots_of(object)? {
            Slots::Date(time) => writer.date(time),
            Slots::Array { length } => {
                // A getter can take the array out of its parent.
                b::keep(rt, value);
                if !writer.start_array() {
                    return Ok(Written::Invalid);
                }
                return Ok(Written::Array(object, length));
            }
            Slots::ArrayBuffer { .. } => match buffer_part(rt, object, 0, None)? {
                Some(bytes) => {
                    writer.binary(&bytes);
                    true
                }
                None => false,
            },
            Slots::View {
                buffer,
                byte_offset,
                byte_length,
                ..
            } => match buffer_part(rt, buffer, byte_offset, byte_length)? {
                Some(bytes) => {
                    writer.binary(&bytes);
                    true
                }
                None => false,
            },
            _ => false,
        },
        _ => false,
    };
    Ok(if valid {
        Written::Key
    } else {
        Written::Invalid
    })
}

/// The bytes of a part of a buffer; `None` if it has more than a key may have.
fn buffer_part(
    rt: &mut Runtime,
    buffer: Gc<Object>,
    offset: usize,
    length: Option<usize>,
) -> b::Result<Option<Vec<u8>>> {
    let Slots::ArrayBuffer {
        byte_length,
        detached,
        ..
    } = rt.slots_of(buffer)?
    else {
        return Err(illegal().into());
    };
    if detached {
        return Err(data_error("The ArrayBuffer is detached."));
    }
    let length = length.unwrap_or(byte_length.saturating_sub(offset));
    if length > MAX_KEY {
        return Ok(None);
    }
    Ok(Some(rt.buffer_range(buffer, offset, length)?))
}

/// The key of an argument.
pub(super) fn key_of(rt: &mut Runtime, value: Value) -> b::Result<Key> {
    to_key(rt, value)?.ok_or_else(|| data_error("The parameter is not a valid key."))
}

/// "Convert a key to a value" (<https://w3c.github.io/IndexedDB/#convert-key-to-value>).
pub(super) fn from_key(rt: &mut Runtime, realm: u32, key: &Key) -> VmResult<Value> {
    let mut open: Vec<Vec<Value>> = Vec::new();
    let mut result = Value::Undefined;
    for part in key.parts() {
        let value = match part {
            KeyPart::Number(number) => Value::number(number),
            KeyPart::Date(time) => rt.create_date(realm, time)?.into(),
            KeyPart::String(units) => rt.string_from_units(&units)?,
            KeyPart::Binary(bytes) => rt.create_array_buffer(realm, bytes, None)?.into(),
            KeyPart::ArrayStart => {
                open.push(Vec::new());
                continue;
            }
            KeyPart::ArrayEnd => {
                let members = open.pop().unwrap_or_default();
                rt.new_array_of(realm, &members)?.into()
            }
        };
        b::keep(rt, value);
        match open.last_mut() {
            Some(members) => members.push(value),
            None => result = value,
        }
    }
    Ok(result)
}

/// The value of a `keyPath` attribute.
pub(super) fn path_value(rt: &mut Runtime, realm: u32, path: Option<&KeyPath>) -> VmResult<Value> {
    let value = match path {
        None => Value::Null,
        Some(KeyPath::One(path)) => rt.string_from_units(path)?,
        Some(KeyPath::Many(paths)) => {
            let mut values = Vec::with_capacity(paths.len());
            for path in paths {
                values.push(rt.string_from_units(path)?);
            }
            rt.new_array_of(realm, &values)?.into()
        }
    };
    b::keep(rt, value);
    Ok(value)
}

/// "Valid key path" (<https://w3c.github.io/IndexedDB/#valid-key-path>) for one path:
/// identifiers with periods between them, or nothing.
pub(super) fn is_valid_path(path: &[u16]) -> bool {
    path.is_empty()
        || path.split(|&unit| unit == u16::from(b'.')).all(|name| {
            !name.is_empty()
                && char::decode_utf16(name.iter().copied())
                    .enumerate()
                    .all(|(at, unit)| {
                        unit.is_ok_and(|unit| {
                            swb_js_text::unicode::is_identifier_char(unit.into(), at == 0)
                        })
                    })
        })
}

// ----- IDBKeyRange -----

/// The data of an `IDBKeyRange`.
struct RangeData(KeyRange);

impl GenericData for RangeData {
    fn trace(&self, _tracer: &mut Tracer<'_>) {}

    fn heap_size(&self) -> usize {
        let size = |bound: &Option<(Key, bool)>| bound.as_ref().map_or(0, |(key, _)| key.size());
        size(&self.0.lower) + size(&self.0.upper)
    }
}

fn range_data(rt: &Runtime, object: Gc<Object>) -> Option<&RangeData> {
    match rt.host_object(object.into())? {
        (_, HostData::Generic(handle)) => rt.heap().generic::<RangeData>(handle).ok(),
        _ => None,
    }
}

/// The range of `value` if it is an `IDBKeyRange`.
fn range_of(rt: &Runtime, value: Value) -> Option<KeyRange> {
    let Value::Object(object) = value else {
        return None;
    };
    range_data(rt, object).map(|data| data.0.clone())
}

/// "Convert a value to a key range"
/// (<https://w3c.github.io/IndexedDB/#convert-a-value-to-a-key-range>). `required`: `null`
/// is no range.
pub(super) fn to_range(rt: &mut Runtime, value: Value, required: bool) -> b::Result<KeyRange> {
    if let Some(range) = range_of(rt, value) {
        return Ok(range);
    }
    if value.is_nullish() {
        return if required {
            Err(data_error("No key or key range specified."))
        } else {
            Ok(KeyRange::default())
        };
    }
    key_of(rt, value).map(KeyRange::only)
}

/// "Is a potentially valid key range"
/// (<https://w3c.github.io/IndexedDB/#is-a-potentially-valid-key-range>): whether the first
/// argument of `getAll()` is a range and no options.
pub(super) fn may_be_range(rt: &mut Runtime, value: Value) -> VmResult<bool> {
    Ok(match value {
        Value::Object(object) if rt.host_object(value).is_none() => matches!(
            rt.slots_of(object)?,
            Slots::Date(_) | Slots::Array { .. } | Slots::ArrayBuffer { .. } | Slots::View { .. }
        ),
        Value::Object(_) => range_of(rt, value).is_some(),
        _ => true,
    })
}

/// The bound of an argument.
fn bound_of(rt: &mut Runtime, value: Value, open: bool) -> b::Result<Option<(Key, bool)>> {
    Ok(Some((key_of(rt, value)?, open)))
}

fn new_range(cx: &mut Cx<'_>, range: KeyRange) -> b::Result<Gc<Object>> {
    if let (Some((from, from_open)), Some((to, to_open))) = (&range.lower, &range.upper) {
        if from > to {
            return Err(data_error("The lower key is greater than the upper key."));
        }
        if from == to && (*from_open || *to_open) {
            return Err(data_error(
                "The lower key and upper key are equal and one of the bounds is open.",
            ));
        }
    }
    let realm = cx.realm();
    let data = cx.rt.alloc_host_data(RangeData(range))?;
    Ok(cx.rt.new_host_object(realm, g::IDB_KEY_RANGE, data)?)
}

fn this_range<'a>(cx: &'a Cx<'_>, this: Platform) -> b::Result<&'a KeyRange> {
    let data = range_data(cx.rt, this.object);
    data.map(|data| &data.0).ok_or_else(|| illegal().into())
}

fn bound_value(cx: &mut Cx<'_>, bound: Option<(Key, bool)>) -> b::Result<Value> {
    let realm = cx.realm();
    Ok(match bound {
        Some((key, _)) => from_key(cx.rt, realm, &key)?,
        None => Value::Undefined,
    })
}

impl g::idb_key_range::IDBKeyRangeImpl for WebState {
    /// A new value at each read (measured).
    fn lower(cx: &mut Cx<'_>, this: Platform) -> b::Result<Value> {
        let bound = this_range(cx, this)?.lower.clone();
        bound_value(cx, bound)
    }

    fn upper(cx: &mut Cx<'_>, this: Platform) -> b::Result<Value> {
        let bound = this_range(cx, this)?.upper.clone();
        bound_value(cx, bound)
    }

    /// A range without a lower bound is open there (measured).
    fn lower_open(cx: &mut Cx<'_>, this: Platform) -> b::Result<bool> {
        let bound = &this_range(cx, this)?.lower;
        Ok(bound.as_ref().is_none_or(|(_, open)| *open))
    }

    fn upper_open(cx: &mut Cx<'_>, this: Platform) -> b::Result<bool> {
        let bound = &this_range(cx, this)?.upper;
        Ok(bound.as_ref().is_none_or(|(_, open)| *open))
    }

    fn bound(
        cx: &mut Cx<'_>,
        lower: Value,
        upper: Value,
        lower_open: bool,
        upper_open: bool,
    ) -> b::Result<Gc<Object>> {
        let lower = bound_of(cx.rt, lower, lower_open)?;
        let upper = bound_of(cx.rt, upper, upper_open)?;
        new_range(cx, KeyRange { lower, upper })
    }

    fn lower_bound(cx: &mut Cx<'_>, lower: Value, open: bool) -> b::Result<Gc<Object>> {
        let lower = bound_of(cx.rt, lower, open)?;
        new_range(cx, KeyRange { lower, upper: None })
    }

    fn only(cx: &mut Cx<'_>, value: Value) -> b::Result<Gc<Object>> {
        let key = key_of(cx.rt, value)?;
        new_range(cx, KeyRange::only(key))
    }

    fn upper_bound(cx: &mut Cx<'_>, upper: Value, open: bool) -> b::Result<Gc<Object>> {
        let upper = bound_of(cx.rt, upper, open)?;
        new_range(cx, KeyRange { lower: None, upper })
    }

    fn includes(cx: &mut Cx<'_>, this: Platform, key: Value) -> b::Result<bool> {
        let key = key_of(cx.rt, key)?;
        Ok(this_range(cx, this)?.includes(&key))
    }
}
