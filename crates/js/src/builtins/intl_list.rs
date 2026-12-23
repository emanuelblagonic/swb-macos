//! `Intl.ListFormat` (ECMA-402 §14,
//! <https://tc39.es/ecma402/#listformat-objects>). The patterns are in
//! `crate::intl::list`.

use std::rc::Rc;

use super::intl::{
    Options, canonical_locales, constructor_on, new_object, plain_object, requires_new, set,
    set_text, supported_locales_of_service, this_format,
};
use crate::heap::Gc;
use crate::intl::IntlData;
use crate::intl::list::{ListFormat, ListStyle, ListType, PREFIX};
use crate::intl::tags::{self, Service};
use crate::object::Object;
use crate::runtime::Runtime;
use crate::string::{JsString, PropertyKey};
use crate::value::Value;
use crate::vm::{NativeCall, NativeReturn, VmError, VmResult};

const CONSTRUCTOR: &str = "Intl.ListFormat";

pub(super) fn install(rt: &mut Runtime, realm: u32, intl: Gc<Object>) -> VmResult<()> {
    let (constructor, proto) = constructor_on(rt, realm, intl, "ListFormat", constructor_fn)?;
    let name = "supportedLocalesOf";
    super::method(rt, realm, constructor, name, 1, supported_locales_of_fn)?;
    super::method(rt, realm, proto, "resolvedOptions", 0, resolved_options)?;
    super::method(rt, realm, proto, "format", 1, format)?;
    super::method(rt, realm, proto, "formatToParts", 1, format_to_parts)?;
    super::to_string_tag(rt, proto, "Intl.ListFormat")
}

/// `Intl.ListFormat.supportedLocalesOf(locales [, options])`.
fn supported_locales_of_fn(rt: &mut Runtime, call: &NativeCall) -> VmResult<NativeReturn> {
    let site = "Intl.ListFormat.supportedLocalesOf";
    supported_locales_of_service(rt, call, Service::ListFormat, site)
}

/// `Intl.ListFormat([locales [, options]])` (§14.1.1).
fn constructor_fn(rt: &mut Runtime, call: &NativeCall) -> VmResult<NativeReturn> {
    requires_new(call, CONSTRUCTOR)?;
    let requested = canonical_locales(rt, rt.arg(call, 0))?;
    let options = Options::strict(rt.arg(call, 1), CONSTRUCTOR)?;
    options.locale_matcher(rt)?;
    let kind = match options
        .string(rt, "type", &["conjunction", "disjunction", "unit"])?
        .as_deref()
    {
        Some("disjunction") => ListType::Disjunction,
        Some("unit") => ListType::Unit,
        _ => ListType::Conjunction,
    };
    let style = match options
        .string(rt, "style", &["long", "short", "narrow"])?
        .as_deref()
    {
        Some("short") => ListStyle::Short,
        Some("narrow") => ListStyle::Narrow,
        _ => ListStyle::Long,
    };
    let negotiated = tags::negotiate(Service::ListFormat, &requested);
    let language = negotiated.identifier();
    let format = ListFormat::new(negotiated.found, &language, kind, style);
    let object = new_object(rt, call, IntlData::List(Rc::new(format)))?;
    Ok(NativeReturn::Value(object.into()))
}

fn this_list(rt: &Runtime, call: &NativeCall, method: &str) -> VmResult<Rc<ListFormat>> {
    match this_format(rt, call.this(), |d| matches!(d, IntlData::List(_))) {
        Some((_, IntlData::List(format))) => Ok(format),
        _ => {
            Err(rt
                .incompatible_receiver(&format!("Intl.ListFormat.prototype.{method}"), call.this()))
        }
    }
}

/// `Intl.ListFormat.prototype.resolvedOptions()` (§14.3.5).
fn resolved_options(rt: &mut Runtime, call: &NativeCall) -> VmResult<NativeReturn> {
    let format = this_list(rt, call, "resolvedOptions")?;
    let object = plain_object(rt, call.realm())?;
    set_text(rt, object, "locale", &format.locale)?;
    let kind = match format.kind {
        ListType::Conjunction => "conjunction",
        ListType::Disjunction => "disjunction",
        ListType::Unit => "unit",
    };
    set_text(rt, object, "type", kind)?;
    let style = match format.style {
        ListStyle::Long => "long",
        ListStyle::Short => "short",
        ListStyle::Narrow => "narrow",
    };
    set_text(rt, object, "style", style)?;
    Ok(NativeReturn::Value(object.into()))
}

/// `StringListFromIterable(iterable)` (§14.5.5): the strings, recorded in
/// the handle scope through an internal array.
fn string_list(rt: &mut Runtime, iterable: Value) -> VmResult<Vec<Gc<JsString>>> {
    if iterable.is_undefined() {
        return Ok(Vec::new());
    }
    let mut record = rt.get_iterator(iterable)?;
    let kept = rt.heap.new_array(None, 0)?;
    rt.heap.record(kept);
    let mut list = Vec::new();
    loop {
        let next = rt.with_scope(|rt| {
            let Some(value) = rt.iterator_step_value(&mut record)? else {
                return Ok(None);
            };
            let Value::String(string) = value else {
                let shown = rt.value_text(value);
                let error =
                    VmError::type_error(format!("Iterable yielded {shown} which is not a string"));
                return Err(rt.iterator_close_after_error(&record, error));
            };
            rt.heap.push_element(kept, value)?;
            Ok(Some(string))
        })?;
        match next {
            Some(string) => list.push(string),
            None => return Ok(list),
        }
    }
}

/// The elements of the argument and the texts around them.
fn parts(
    rt: &mut Runtime,
    call: &NativeCall,
    method: &str,
) -> VmResult<(Vec<Gc<JsString>>, Vec<String>)> {
    let format = this_list(rt, call, method)?;
    let list = string_list(rt, rt.arg(call, 0))?;
    let mut prefixes = Vec::with_capacity(list.len());
    for string in &list {
        let text = rt.flat_text(*string)?;
        let start = text.slice(0, text.len().min(PREFIX)).unwrap_or(text);
        prefixes.push(start.to_string_lossy().replace('\0', " "));
    }
    let literals = format.literals(&prefixes);
    rt.charge(list.len())?;
    Ok((list, literals))
}

/// `Intl.ListFormat.prototype.format(list)` (§14.3.3).
fn format(rt: &mut Runtime, call: &NativeCall) -> VmResult<NativeReturn> {
    let (list, literals) = parts(rt, call, "format")?;
    let mut result = rt.vm.atoms.empty;
    let mut literals = literals.iter();
    for literal in literals.by_ref().take(1) {
        result = rt.heap.alloc_str(literal)?;
    }
    for (element, literal) in list.into_iter().zip(literals) {
        result = rt.with_scope(|rt| {
            rt.heap.record(result);
            let joined = rt.concat(result, element)?;
            if literal.is_empty() {
                return Ok(joined);
            }
            rt.heap.record(joined);
            let literal = rt.heap.alloc_str(literal)?;
            rt.heap.record(literal);
            rt.concat(joined, literal)
        })?;
    }
    Ok(NativeReturn::Value(result.into()))
}

/// `Intl.ListFormat.prototype.formatToParts(list)` (§14.3.4).
fn format_to_parts(rt: &mut Runtime, call: &NativeCall) -> VmResult<NativeReturn> {
    let (list, literals) = parts(rt, call, "formatToParts")?;
    let array = rt.new_array()?;
    let mut index = 0;
    for (at, literal) in literals.iter().enumerate() {
        if !literal.is_empty() {
            let part = plain_object(rt, call.realm())?;
            set_text(rt, part, "type", "literal")?;
            set_text(rt, part, "value", literal)?;
            rt.create_data_property_or_throw(array, PropertyKey::Index(index), part.into())?;
            index += 1;
        }
        if let Some(element) = list.get(at) {
            let part = plain_object(rt, call.realm())?;
            set_text(rt, part, "type", "element")?;
            set(rt, part, "value", (*element).into())?;
            rt.create_data_property_or_throw(array, PropertyKey::Index(index), part.into())?;
            index += 1;
        }
    }
    Ok(NativeReturn::Value(array.into()))
}
