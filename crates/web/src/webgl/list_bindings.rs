//! The list arguments of the members (WebGL 2 §5.14.10): the window of a
//! list from `srcOffset` for `srcLength` elements, the elements of a typed
//! array or of a sequence, and the cap on what a list gives.

use swb_js::{Gc, Object, Runtime, Slots};

use crate::bindings::{self as b, Exception};
use crate::generated::types as t;

/// The first element and the number of elements of a list argument of
/// `len` elements from `src_offset` for `src_length` elements (0: the
/// rest); `None` past the end (WebGL 2 §5.14.10).
pub(super) fn list_bounds(len: usize, src_offset: u64, src_length: u32) -> Option<(usize, usize)> {
    let len = len as u64;
    if src_offset > len {
        return None;
    }
    let take = if src_length == 0 {
        len - src_offset
    } else {
        u64::from(src_length)
    };
    if src_offset + take > len {
        return None;
    }
    Some((
        usize::try_from(src_offset).ok()?,
        usize::try_from(take).ok()?,
    ))
}

/// The list values of a list argument: at most `cap` of them, and how many
/// the range holds.
pub(super) type Listed<T> = Option<(Vec<T>, usize)>;

/// The values of a sequence argument in the range, at most `cap`.
pub(super) fn sequence_range<T: Clone>(values: &[T], range: (u64, u32), cap: usize) -> Listed<T> {
    let (start, take) = list_bounds(values.len(), range.0, range.1)?;
    let part = values.get(start..start + take.min(cap))?;
    Some((part.to_vec(), take))
}

/// The reader of one element (its bytes) as a number.
pub(super) type ElementReader = fn(&[u8]) -> f64;

/// The size and the reader of a typed array's elements as numbers.
pub(super) fn element_reader(element: &str) -> Option<(usize, ElementReader)> {
    fn le<const N: usize>(b: &[u8]) -> [u8; N] {
        b.try_into().unwrap_or([0; N])
    }
    Some(match element {
        "Int8" => (1, |b| {
            f64::from(b.first().copied().unwrap_or(0).cast_signed())
        }),
        "Uint8" | "Uint8Clamped" => (1, |b| f64::from(b.first().copied().unwrap_or(0))),
        "Int16" => (2, |b| f64::from(i16::from_le_bytes(le(b)))),
        "Uint16" => (2, |b| f64::from(u16::from_le_bytes(le(b)))),
        "Int32" => (4, |b| f64::from(i32::from_le_bytes(le(b)))),
        "Uint32" => (4, |b| f64::from(u32::from_le_bytes(le(b)))),
        "Float32" => (4, |b| f64::from(f32::from_le_bytes(le(b)))),
        "Float64" => (8, |b| f64::from_le_bytes(le(b))),
        // BigInt elements do not convert to numbers.
        _ => return None,
    })
}

/// The values of a list argument that is an object: a typed array, from
/// `range` and at most `cap` values, converted once with `convert` (the
/// range and the cap apply to the view before any copy). The typed array
/// of the IDL type is read as it is; another typed array is iterated as a
/// sequence (Web IDL §3.2.25: it is not of the union's typed array type;
/// Chromium, measured: `uniform3fv` with an `Int32Array` sets the values),
/// so its elements are numbers; other objects are a `TypeError`.
pub(super) fn view_list<T>(
    rt: &mut Runtime,
    object: Gc<Object>,
    list: &'static str,
    range: (u64, u32),
    cap: usize,
    convert: fn(f64) -> T,
) -> b::Result<Listed<T>> {
    let Slots::View {
        element: Some(element),
        ..
    } = rt.slots_of(object)?
    else {
        return Err(Exception::NotOfType(list.into()));
    };
    let Some((size, read)) = element_reader(element) else {
        return Err(Exception::NotOfType(list.into()));
    };
    let (buffer, offset, length) = crate::text_codec::byte_range(rt, object)?;
    let Some((start, take)) = list_bounds(length / size, range.0, range.1) else {
        return Ok(None);
    };
    let bytes = rt.buffer_range(buffer, offset + start * size, take.min(cap) * size)?;
    let values = bytes.chunks_exact(size).map(|c| convert(read(c))).collect();
    Ok(Some((values, take)))
}

/// Web IDL's `ToInt32`-style wrap of a number (`long`, `unsigned long`).
#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "the modulo of Web IDL §3.2.4"
)]
pub(super) fn wrap_u32(x: f64) -> u32 {
    if !x.is_finite() {
        return 0;
    }
    x.trunc().rem_euclid(4_294_967_296.0) as u32
}

#[allow(
    clippy::cast_possible_truncation,
    reason = "unrestricted float: the nearest f32"
)]
pub(super) fn float_list(
    rt: &mut Runtime,
    data: t::ObjectOrUnrestrictedFloatSequence,
    range: (u64, u32),
    cap: usize,
) -> b::Result<Listed<f32>> {
    match data {
        t::ObjectOrUnrestrictedFloatSequence::UnrestrictedFloatSequence(v) => {
            Ok(sequence_range(&v, range, cap))
        }
        t::ObjectOrUnrestrictedFloatSequence::Object(object) => view_list(
            rt,
            object,
            "(Float32Array or sequence<unrestricted float>)",
            range,
            cap,
            |x| x as f32,
        ),
    }
}

pub(super) fn int_list(
    rt: &mut Runtime,
    data: t::ObjectOrLongSequence,
    range: (u64, u32),
    cap: usize,
) -> b::Result<Listed<i32>> {
    match data {
        t::ObjectOrLongSequence::LongSequence(v) => Ok(sequence_range(&v, range, cap)),
        t::ObjectOrLongSequence::Object(object) => view_list(
            rt,
            object,
            "(Int32Array or sequence<long>)",
            range,
            cap,
            |x| wrap_u32(x).cast_signed(),
        ),
    }
}

pub(super) fn uint_list(
    rt: &mut Runtime,
    data: t::ObjectOrUnsignedLongSequence,
    range: (u64, u32),
    cap: usize,
) -> b::Result<Listed<u32>> {
    match data {
        t::ObjectOrUnsignedLongSequence::UnsignedLongSequence(v) => {
            Ok(sequence_range(&v, range, cap))
        }
        t::ObjectOrUnsignedLongSequence::Object(object) => view_list(
            rt,
            object,
            "(Uint32Array or sequence<unsigned long>)",
            range,
            cap,
            wrap_u32,
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn list_ranges() {
        assert_eq!(list_bounds(4, 0, 0), Some((0, 4)));
        assert_eq!(list_bounds(4, 1, 2), Some((1, 2)));
        assert_eq!(list_bounds(4, 4, 0), Some((4, 0)));
        assert_eq!(list_bounds(4, 5, 0), None);
        assert_eq!(list_bounds(4, 3, 2), None);
        // The cap cuts the values, not the count.
        let v = [1, 2, 3, 4];
        assert_eq!(sequence_range(&v, (0, 0), 2), Some((vec![1, 2], 4)));
        assert_eq!(sequence_range(&v, (1, 2), 8), Some((vec![2, 3], 2)));
    }
}
