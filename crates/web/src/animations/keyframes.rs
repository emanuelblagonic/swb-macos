//! The `keyframes` argument of `Element.animate()`, `KeyframeEffect` and
//! `setKeyframes()` (Web Animations 1 §6.6.3, "process a keyframes
//! argument",
//! <https://drafts.csswg.org/web-animations-1/#processing-a-keyframes-argument>):
//! a list of keyframe objects (any iterable), or one object with a list of
//! values for each property. The reads run script (getters, iterators,
//! `toString`), so nothing here holds a state of the document while it reads.
//! The order of the reads and the messages are those of Chromium 148.

use std::collections::HashMap;
use std::sync::Arc;

use swb_js::{Gc, Object, Property, PropertyKey, Runtime, Value};
use swb_style::animation::{
    Composition, Easing, KeyframeSet, ScriptKeyframe, easing_of_text, member_of_property,
    property_of_member,
};

use crate::KeyframeInfo;
use crate::bindings::{self as b, Exception, convert};
use crate::state::engine_mut;

/// The keyframes of an effect of a script.
#[derive(Clone, Debug, Default)]
pub(super) struct Keyframes {
    /// What `getKeyframes()` gives.
    pub(super) infos: Arc<[KeyframeInfo]>,
    /// What the cascade uses.
    pub(super) set: Arc<KeyframeSet>,
}

/// A keyframe as a script gave it.
#[derive(Debug, Default)]
struct Raw {
    offset: Option<f64>,
    easing: Option<String>,
    composite: Option<Composition>,
    /// CSS property name and text.
    values: Vec<(String, String)>,
}

/// The names of `CompositeOperationOrAuto`.
const COMPOSITES: [&str; 4] = ["auto", "replace", "add", "accumulate"];

/// The keyframes of the argument `keyframes` (`None` for null).
pub(super) fn process(rt: &mut Runtime, keyframes: Option<Gc<Object>>) -> b::Result<Keyframes> {
    let Some(object) = keyframes else {
        return Ok(Keyframes::default());
    };
    let value = Value::Object(object);
    let (raw, unused) = match convert::iterator_method(rt, value)? {
        Some(method) => {
            let list = convert::sequence_from_method(rt, value, method, |rt, item| match item {
                Value::Undefined | Value::Null => Ok(Raw::default()),
                Value::Object(object) => read_keyframe(rt, object),
                _ => Err(Exception::type_error(
                    "Keyframes must be objects, or null or undefined",
                )),
            })?;
            (list, Vec::new())
        }
        None => read_property_lists(rt, object)?,
    };
    resolve(rt, raw, &unused)
}

/// Checks the offsets and the easings, computes the missing offsets and
/// parses the values. `unused` are the easings without a keyframe: they must
/// be valid too.
fn resolve(rt: &mut Runtime, raw: Vec<Raw>, unused: &[String]) -> b::Result<Keyframes> {
    let given = || raw.iter().filter_map(|k| k.offset);
    if given().any(|o| !(0.0..=1.0).contains(&o)) {
        return Err(Exception::type_error(
            "Offsets must be null or in the range [0,1].",
        ));
    }
    if given().zip(given().skip(1)).any(|(a, b)| a > b) {
        return Err(Exception::type_error(
            "Offsets must be monotonically non-decreasing.",
        ));
    }
    let offsets = computed_offsets(&raw.iter().map(|k| k.offset).collect::<Vec<_>>());
    let mut keyframes = Vec::with_capacity(raw.len());
    let mut given = Vec::with_capacity(raw.len());
    for (keyframe, offset) in raw.into_iter().zip(offsets) {
        given.push(keyframe.offset);
        keyframes.push(ScriptKeyframe {
            offset,
            easing: match &keyframe.easing {
                Some(text) => easing(text)?,
                None => Easing::Linear,
            },
            composite: keyframe.composite,
            values: keyframe.values,
        });
    }
    for text in unused {
        easing(text)?;
    }
    let parsed = engine_mut(rt)?.parse_keyframes(&keyframes);
    let infos = keyframes
        .iter()
        .zip(given)
        .zip(parsed.values)
        .map(|((keyframe, offset), values)| KeyframeInfo {
            offset,
            computed_offset: keyframe.offset,
            easing: keyframe.easing.computed_text(),
            composite: keyframe.composite.map_or("auto", composite_text),
            values: values
                .into_iter()
                .map(|(name, value)| (member_of_property(&name), value))
                .collect(),
        })
        .collect();
    Ok(Keyframes {
        infos,
        set: Arc::new(parsed.set),
    })
}

/// The easing of a script's text, or Chrome's `TypeError`.
pub(super) fn easing(text: &str) -> b::Result<Easing> {
    if text.is_empty() {
        return Err(Exception::type_error("Easing may not be the empty string"));
    }
    easing_of_text(text)
        .ok_or_else(|| Exception::type_error(format!("'{text}' is not a valid value for easing")))
}

/// The IDL name of a composite operation.
pub(super) fn composite_text(composite: Composition) -> &'static str {
    match composite {
        Composition::Replace => "replace",
        Composition::Add => "add",
        Composition::Accumulate => "accumulate",
    }
}

/// "Compute missing keyframe offsets": the first is 0, the last 1 (also the
/// only one), and those between two known offsets are spaced evenly.
/// <https://drafts.csswg.org/web-animations-1/#compute-missing-keyframe-offsets>
fn computed_offsets(given: &[Option<f64>]) -> Vec<f64> {
    let last = given.len().saturating_sub(1);
    let mut out: Vec<f64> = Vec::with_capacity(given.len());
    // The place and the offset of the last known one.
    let mut known = (0, 0.0);
    for (i, offset) in given.iter().enumerate() {
        let offset = match offset {
            Some(offset) => *offset,
            None if i == last => 1.0,
            None if i == 0 => 0.0,
            None => continue,
        };
        let step = (offset - known.1) / (i - known.0).max(1) as f64;
        for k in out.len()..i {
            out.push(known.1 + step * (k - known.0) as f64);
        }
        out.push(offset);
        known = (i, offset);
    }
    out
}

/// One keyframe object: `composite`, `easing` and `offset`, then its own
/// enumerable properties that name CSS properties, sorted by name.
fn read_keyframe(rt: &mut Runtime, object: Gc<Object>) -> b::Result<Raw> {
    let mut raw = Raw::default();
    let value = convert::member(rt, Some(object), "composite")?;
    if !value.is_undefined() {
        raw.composite = composite(rt, value).map_err(|e| e.member("composite", "BaseKeyframe"))?;
    }
    let value = convert::member(rt, Some(object), "easing")?;
    if !value.is_undefined() {
        let text =
            convert::dom_string(rt, value).map_err(|e| e.member("easing", "BaseKeyframe"))?;
        raw.easing = Some(text);
    }
    let value = convert::member(rt, Some(object), "offset")?;
    raw.offset = offset(rt, value, "BaseKeyframe")?;
    for (key, property) in animated_members(rt, object)? {
        let value = rt.get_key(object.into(), key)?;
        raw.values.push((property, convert::dom_string(rt, value)?));
    }
    Ok(raw)
}

/// The members of `object` that name properties: its own enumerable
/// properties, sorted by name (custom properties come first), with the CSS
/// names.
fn animated_members(rt: &mut Runtime, object: Gc<Object>) -> b::Result<Vec<(PropertyKey, String)>> {
    let mut members: Vec<(String, PropertyKey, String)> = Vec::new();
    for key in rt.own_keys_of(object)? {
        let enumerable = matches!(
            rt.own_property_of(object, key)?,
            Some(
                Property::Data {
                    enumerable: true,
                    ..
                } | Property::Accessor {
                    enumerable: true,
                    ..
                }
            )
        );
        if !enumerable {
            continue;
        }
        let name = rt
            .heap_mut()
            .key_to_value(key)
            .map_err(swb_js::VmError::from)?;
        let Value::String(_) = name else {
            continue;
        };
        let name = rt.to_rust_string(name)?;
        if let Some(property) = property_of_member(&name) {
            members.push((name, key, property));
        }
    }
    members.sort_by(|a, b| a.0.cmp(&b.0));
    Ok(members
        .into_iter()
        .map(|(_, key, property)| (key, property))
        .collect())
}

/// `CompositeOperationOrAuto`: `None` for `auto`.
fn composite(rt: &mut Runtime, value: Value) -> b::Result<Option<Composition>> {
    let index = convert::enumeration(rt, value, &COMPOSITES, "CompositeOperationOrAuto")?;
    Ok(match index {
        1 => Some(Composition::Replace),
        2 => Some(Composition::Add),
        3 => Some(Composition::Accumulate),
        _ => None,
    })
}

/// An offset: null, a number, or the text of a number or of a percentage.
/// The names of timeline ranges need a view timeline, which swb does not
/// have.
fn offset(rt: &mut Runtime, value: Value, dictionary: &'static str) -> b::Result<Option<f64>> {
    match value {
        Value::Undefined | Value::Null => Ok(None),
        Value::String(_) | Value::Object(_) => {
            let text = convert::dom_string(rt, value)?;
            let text = text.trim_matches(swb_dom::is_html_whitespace);
            let (number, scale) = match text.strip_suffix('%') {
                Some(number) => (number, 0.01),
                None => (text, 1.0),
            };
            // A CSS number: Rust also reads `inf`, `nan` and `1.`.
            let css = number.ends_with(|c: char| c.is_ascii_digit())
                && number
                    .chars()
                    .all(|c| c.is_ascii_digit() || matches!(c, '.' | '-' | '+' | 'e' | 'E'));
            match number.parse::<f64>() {
                Ok(value) if css && value.is_finite() => Ok(Some(value * scale)),
                _ => Err(Exception::type_error(
                    "timeline offset must be of the form [timeline-range-name] <percentage>",
                )),
            }
        }
        _ => convert::double(rt, value)
            .map(Some)
            .map_err(|e| e.member("offset", dictionary)),
    }
}

/// A member that is one value or a list of them.
fn one_or_list<T>(
    rt: &mut Runtime,
    value: Value,
    mut f: impl FnMut(&mut Runtime, Value) -> b::Result<T>,
) -> b::Result<Vec<T>> {
    if let Value::Object(_) = value
        && let Some(method) = convert::iterator_method(rt, value)?
    {
        return convert::sequence_from_method(rt, value, method, f);
    }
    Ok(vec![f(rt, value)?])
}

/// The property-indexed form: the keyframes, and the easings that no
/// keyframe takes.
fn read_property_lists(rt: &mut Runtime, object: Gc<Object>) -> b::Result<(Vec<Raw>, Vec<String>)> {
    const DICTIONARY: &str = "BasePropertyIndexedKeyframe";
    let value = convert::member(rt, Some(object), "composite")?;
    let composites = if value.is_undefined() {
        Vec::new()
    } else {
        one_or_list(rt, value, composite).map_err(|e| e.member("composite", DICTIONARY))?
    };
    let value = convert::member(rt, Some(object), "easing")?;
    let easings = if value.is_undefined() {
        Vec::new()
    } else {
        one_or_list(rt, value, convert::dom_string).map_err(|e| e.member("easing", DICTIONARY))?
    };
    let value = convert::member(rt, Some(object), "offset")?;
    let offsets = if value.is_undefined() {
        Vec::new()
    } else {
        one_or_list(rt, value, |rt, v| offset(rt, v, DICTIONARY))?
    };
    // Every value of every property with the offset that it has in its own
    // list; the values of one offset make one keyframe.
    let mut values: Vec<(f64, String, String)> = Vec::new();
    for (key, property) in animated_members(rt, object)? {
        let value = rt.get_key(object.into(), key)?;
        let list = one_or_list(rt, value, convert::dom_string)?;
        let places = computed_offsets(&vec![None; list.len()]);
        for (text, place) in list.into_iter().zip(places) {
            values.push((place, property.clone(), text));
        }
    }
    values.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut out: Vec<Raw> = Vec::new();
    let mut place = f64::NAN;
    for (at, property, text) in values {
        if at != place || out.is_empty() {
            out.push(Raw::default());
            place = at;
        }
        if let Some(raw) = out.last_mut() {
            raw.values.push((property, text));
        }
    }
    let repeated = |i: usize, len: usize| i.checked_rem(len);
    let count = out.len();
    for (i, raw) in out.iter_mut().enumerate() {
        raw.offset = offsets.get(i).copied().flatten();
        raw.easing = repeated(i, easings.len()).and_then(|k| easings.get(k).cloned());
        raw.composite = repeated(i, composites.len())
            .and_then(|k| composites.get(k).copied())
            .flatten();
    }
    Ok((out, easings.into_iter().skip(count).collect()))
}

/// The objects of `getKeyframes()`.
pub(super) fn objects(
    rt: &mut Runtime,
    realm: u32,
    frames: &[KeyframeInfo],
) -> b::Result<Vec<Gc<Object>>> {
    let mut out = Vec::with_capacity(frames.len());
    // Many keyframes have the same easing and values: one string for each.
    let mut texts: HashMap<&str, Value> = HashMap::new();
    for frame in frames {
        let object = rt.new_plain_object(realm)?;
        b::keep(rt, Value::Object(object));
        let mut text = |rt: &mut Runtime, text| -> b::Result<Value> {
            if let Some(value) = texts.get(text) {
                return Ok(*value);
            }
            let value = b::to_js::string(rt, text)?;
            b::keep(rt, value);
            texts.insert(text, value);
            Ok(value)
        };
        let offset = frame.offset.map_or(Value::Null, Value::number);
        b::to_js::dictionary_member(rt, object, "offset", offset)?;
        let easing = text(rt, &frame.easing)?;
        b::to_js::dictionary_member(rt, object, "easing", easing)?;
        let composite = text(rt, frame.composite)?;
        b::to_js::dictionary_member(rt, object, "composite", composite)?;
        for (name, value) in &frame.values {
            let value = text(rt, value)?;
            b::to_js::dictionary_member(rt, object, name, value)?;
        }
        let computed = Value::number(frame.computed_offset);
        b::to_js::dictionary_member(rt, object, "computedOffset", computed)?;
        out.push(object);
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::computed_offsets;

    #[test]
    fn missing_offsets_are_spaced_evenly() {
        assert_eq!(computed_offsets(&[]), Vec::<f64>::new());
        assert_eq!(computed_offsets(&[None]), [1.0]);
        assert_eq!(computed_offsets(&[None, None, None]), [0.0, 0.5, 1.0]);
        assert_eq!(
            computed_offsets(&[None, Some(0.8), None, None]),
            [0.0, 0.8, 0.9, 1.0]
        );
        assert_eq!(
            computed_offsets(&[Some(0.2), None, None, Some(0.8)])
                .iter()
                .map(|o| (o * 1e6).round() / 1e6)
                .collect::<Vec<_>>(),
            [0.2, 0.4, 0.6, 0.8]
        );
        assert_eq!(computed_offsets(&[Some(0.5), Some(0.5)]), [0.5, 0.5]);
    }
}
