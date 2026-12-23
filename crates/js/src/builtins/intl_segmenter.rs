//! `Intl.Segmenter` (ECMA-402 §18,
//! <https://tc39.es/ecma402/#segmenter-objects>), its Segments objects and
//! the segment iterator. The boundaries are found in windows
//! (`crate::intl::segment`), and each window is charged.

use std::rc::Rc;

use super::intl::{
    Options, canonical_locales, constructor_on, new_object, object_with_prototype, plain_object,
    requires_new, set, set_text, supported_locales_of_service, this_format,
};
use crate::heap::Gc;
use crate::intl::IntlData;
use crate::intl::segment::{self, Granularity, Segment, Segmenter, Window};
use crate::intl::tags::{self, Service};
use crate::object::{Object, ObjectKind};
use crate::runtime::Runtime;
use crate::string::JsString;
use crate::value::Value;
use crate::vm::convert::to_integer_or_infinity;
use crate::vm::{Intrinsic, NativeCall, NativeReturn, VmError, VmResult, WellKnown};

const CONSTRUCTOR: &str = "Intl.Segmenter";

/// The code units that cost one step of the time limit: the segmentation
/// of a unit is slower than the copy of one.
const UNITS_PER_STEP: usize = 8;

pub(super) fn install(rt: &mut Runtime, realm: u32, intl: Gc<Object>) -> VmResult<()> {
    let (constructor, proto) = constructor_on(rt, realm, intl, "Segmenter", constructor_fn)?;
    let name = "supportedLocalesOf";
    super::method(rt, realm, constructor, name, 1, supported_locales_of_fn)?;
    super::method(rt, realm, proto, "resolvedOptions", 0, resolved_options)?;
    super::method(rt, realm, proto, "segment", 1, segment_fn)?;
    super::to_string_tag(rt, proto, "Intl.Segmenter")?;

    let object_proto = rt.intrinsic(realm, Intrinsic::ObjectPrototype)?;
    let segments = rt.heap.new_object(Some(object_proto))?;
    rt.heap.record(segments);
    super::method(rt, realm, segments, "containing", 1, containing)?;
    let iterator = WellKnown::Iterator;
    super::symbol_method(rt, realm, segments, iterator, 0, iterator_fn, (true, true))?;
    rt.set_intrinsic(realm, Intrinsic::IntlSegmentsPrototype, segments);

    let iterator_proto = rt.intrinsic(realm, Intrinsic::IteratorPrototype)?;
    let iterator = rt.heap.new_object(Some(iterator_proto))?;
    rt.heap.record(iterator);
    super::method(rt, realm, iterator, "next", 0, next)?;
    super::to_string_tag(rt, iterator, "Segmenter String Iterator")?;
    rt.set_intrinsic(realm, Intrinsic::IntlSegmentIteratorPrototype, iterator);
    Ok(())
}

/// `Intl.Segmenter.supportedLocalesOf(locales [, options])`.
fn supported_locales_of_fn(rt: &mut Runtime, call: &NativeCall) -> VmResult<NativeReturn> {
    let site = "Intl.Segmenter.supportedLocalesOf";
    supported_locales_of_service(rt, call, Service::Segmenter, site)
}

/// `Intl.Segmenter([locales [, options]])` (§18.1.1).
fn constructor_fn(rt: &mut Runtime, call: &NativeCall) -> VmResult<NativeReturn> {
    requires_new(call, CONSTRUCTOR)?;
    let requested = canonical_locales(rt, rt.arg(call, 0))?;
    let options = Options::strict(rt.arg(call, 1), CONSTRUCTOR)?;
    options.locale_matcher(rt)?;
    let granularity = match options
        .string(rt, "granularity", &["grapheme", "word", "sentence"])?
        .as_deref()
    {
        Some("word") => Granularity::Word,
        Some("sentence") => Granularity::Sentence,
        _ => Granularity::Grapheme,
    };
    let negotiated = tags::negotiate(Service::Segmenter, &requested);
    let segmenter = Segmenter {
        language: negotiated.identifier(),
        locale: negotiated.found,
        granularity,
    };
    let object = new_object(rt, call, IntlData::Segmenter(Rc::new(segmenter)))?;
    Ok(NativeReturn::Value(object.into()))
}

fn this_segmenter(rt: &Runtime, call: &NativeCall, method: &str) -> VmResult<Rc<Segmenter>> {
    match this_format(rt, call.this(), |d| matches!(d, IntlData::Segmenter(_))) {
        Some((_, IntlData::Segmenter(segmenter))) => Ok(segmenter),
        _ => Err(rt.incompatible_receiver(method, call.this())),
    }
}

/// `Intl.Segmenter.prototype.resolvedOptions()` (§18.3.4).
fn resolved_options(rt: &mut Runtime, call: &NativeCall) -> VmResult<NativeReturn> {
    let segmenter = this_segmenter(rt, call, "Intl.Segmenter.prototype.resolvedOptions")?;
    let object = plain_object(rt, call.realm())?;
    set_text(rt, object, "locale", &segmenter.locale)?;
    set_text(rt, object, "granularity", segmenter.granularity.name())?;
    Ok(NativeReturn::Value(object.into()))
}

/// `Intl.Segmenter.prototype.segment(string)` (§18.3.3): the Segments
/// object (`CreateSegmentsObject`, §18.5.1).
fn segment_fn(rt: &mut Runtime, call: &NativeCall) -> VmResult<NativeReturn> {
    let segmenter = this_segmenter(rt, call, "Intl.Segmenter.prototype.segment")?;
    let text = rt.string_arg(call, 0)?;
    let proto = rt.intrinsic(call.realm(), Intrinsic::IntlSegmentsPrototype)?;
    let data = IntlData::Segments(segmenter, Rc::default());
    Ok(NativeReturn::Value(with_text(rt, proto, data, text)?))
}

/// A new object of a prototype with data and a text.
fn with_text(
    rt: &mut Runtime,
    proto: Gc<Object>,
    data: IntlData,
    text: Gc<JsString>,
) -> VmResult<Value> {
    rt.flatten(text)?;
    let object = object_with_prototype(rt, proto, data)?;
    if let ObjectKind::Intl(intl) = &mut rt.heap.object_mut(object)?.kind {
        intl.text = Some(text);
    }
    Ok(object.into())
}

/// The text of a Segments object or an iterator.
fn text_of(rt: &Runtime, object: Gc<Object>) -> VmResult<Gc<JsString>> {
    match &rt.heap.object(object)?.kind {
        ObjectKind::Intl(intl) => intl.text,
        _ => None,
    }
    .ok_or(VmError::invariant("a Segments object without its text"))
}

/// The window of segments from the boundary `start` on, charged.
fn window(
    rt: &mut Runtime,
    segmenter: &Segmenter,
    text: Gc<JsString>,
    start: usize,
) -> VmResult<Window> {
    let units = rt.heap.text(text)?;
    let vm = &mut rt.vm;
    let mut charge = |count: usize| vm.charge(count / UNITS_PER_STEP);
    let found = segment::window(
        units,
        start,
        segmenter.granularity,
        &segmenter.language,
        &mut charge,
    )?;
    Ok(found)
}

/// `CreateSegmentDataObject` (§18.7.1).
fn segment_object(
    rt: &mut Runtime,
    realm: u32,
    segmenter: &Segmenter,
    text: Gc<JsString>,
    (start, segment): (usize, Segment),
) -> VmResult<Gc<Object>> {
    let object = plain_object(rt, realm)?;
    let part = rt.substring(text, start, segment.end)?;
    rt.heap.record(part);
    set(rt, object, "segment", part.into())?;
    set(rt, object, "index", Value::number(start as f64))?;
    set(rt, object, "input", text.into())?;
    if segmenter.granularity == Granularity::Word {
        set(rt, object, "isWordLike", Value::Bool(segment.word_like))?;
    }
    Ok(object)
}

/// `%IntlSegmentsPrototype%.containing(index)` (§18.5.2.1).
fn containing(rt: &mut Runtime, call: &NativeCall) -> VmResult<NativeReturn> {
    let accept = |d: &IntlData| matches!(d, IntlData::Segments(..));
    let Some((object, IntlData::Segments(segmenter, mut found))) =
        this_format(rt, call.this(), accept)
    else {
        let name = "%Segments.prototype%.containing";
        return Err(rt.incompatible_receiver(name, call.this()));
    };
    let position = to_integer_or_infinity(rt.to_number(rt.arg(call, 0))?);
    let text = text_of(rt, object)?;
    let length = rt.string_len(text)?;
    if position < 0.0 || position >= length as f64 {
        return Ok(NativeReturn::Value(Value::Undefined));
    }
    let index = position as usize;
    let mut segment = found.containing(index);
    if segment.is_none() {
        let mut start = found.end();
        if !found.starts_before(index) || index - start > segment::WINDOW {
            let (restart, read) =
                segment::restart_before(rt.heap.text(text)?, index, segmenter.granularity);
            rt.charge_units(read)?;
            if !found.starts_before(index) || restart > start {
                start = restart;
            }
        }
        let before = found.heap_size();
        while segment.is_none() {
            found = Rc::new(window(rt, &segmenter, text, start)?);
            segment = found.containing(index);
            if segment.is_none() && found.end() <= start {
                return Err(VmError::invariant("a window without a segment"));
            }
            start = found.end();
        }
        rt.charge_host_growth(found.heap_size().saturating_sub(before))?;
        if let ObjectKind::Intl(intl) = &mut rt.heap.object_mut(object)?.kind {
            intl.data = IntlData::Segments(segmenter.clone(), found);
        }
    }
    let Some(segment) = segment else {
        return Ok(NativeReturn::Value(Value::Undefined));
    };
    let result = segment_object(rt, call.realm(), &segmenter, text, segment)?;
    Ok(NativeReturn::Value(result.into()))
}

/// `%IntlSegmentsPrototype%[@@iterator]()` (§18.5.2.2).
fn iterator_fn(rt: &mut Runtime, call: &NativeCall) -> VmResult<NativeReturn> {
    let accept = |d: &IntlData| matches!(d, IntlData::Segments(..));
    let Some((object, IntlData::Segments(segmenter, _))) = this_format(rt, call.this(), accept)
    else {
        let name = "%SegmentIsPrototype%[@@iterator]";
        return Err(rt.incompatible_receiver(name, call.this()));
    };
    let text = text_of(rt, object)?;
    let proto = rt.intrinsic(call.realm(), Intrinsic::IntlSegmentIteratorPrototype)?;
    let data = IntlData::SegmentIterator(segmenter, Rc::default(), 0);
    Ok(NativeReturn::Value(with_text(rt, proto, data, text)?))
}

/// The iterator, its segmenter, its position and the segment there.
/// The bytes of its window are last.
type IteratorState = (
    Gc<Object>,
    Rc<Segmenter>,
    usize,
    Option<(usize, Segment)>,
    usize,
);

/// The segmenter of an iterator and the segment at its position, if the
/// segment is in the window.
fn iterator_state(rt: &Runtime, value: Value) -> Option<IteratorState> {
    let Value::Object(object) = value else {
        return None;
    };
    let ObjectKind::Intl(intl) = &rt.heap.object(object).ok()?.kind else {
        return None;
    };
    let IntlData::SegmentIterator(segmenter, window, position) = &intl.data else {
        return None;
    };
    let found = window.containing(*position);
    let bytes = window.heap_size();
    Some((object, segmenter.clone(), *position, found, bytes))
}

/// `%IntlSegmentIteratorPrototype%.next()` (§18.6.2.1).
fn next(rt: &mut Runtime, call: &NativeCall) -> VmResult<NativeReturn> {
    let Some((object, segmenter, position, mut found, bytes)) = iterator_state(rt, call.this())
    else {
        let name = "%SegmentIterator.prototype%.next";
        return Err(rt.incompatible_receiver(name, call.this()));
    };
    let text = text_of(rt, object)?;
    if position >= rt.string_len(text)? {
        let result = rt.iter_result(Value::Undefined, true)?;
        return Ok(NativeReturn::Value(result.into()));
    }
    let mut fresh = None;
    if found.is_none() {
        let next = window(rt, &segmenter, text, position)?;
        found = next.containing(position);
        rt.charge_host_growth(next.heap_size().saturating_sub(bytes))?;
        fresh = Some(Rc::new(next));
    }
    let Some(segment) = found else {
        return Err(VmError::invariant("a window without a segment"));
    };
    if let ObjectKind::Intl(intl) = &mut rt.heap.object_mut(object)?.kind
        && let IntlData::SegmentIterator(_, window, position) = &mut intl.data
    {
        *position = segment.1.end;
        if let Some(fresh) = fresh {
            *window = fresh;
        }
    }
    let value = segment_object(rt, call.realm(), &segmenter, text, segment)?;
    let result = rt.iter_result(value.into(), false)?;
    Ok(NativeReturn::Value(result.into()))
}
