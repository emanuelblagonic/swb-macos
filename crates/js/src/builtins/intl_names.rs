//! `Intl.DisplayNames` (ECMA-402 §12,
//! <https://tc39.es/ecma402/#intl-displaynames-objects>). The names are in
//! `crate::intl::names`.

use std::rc::Rc;

use super::intl::{
    Options, canonical_locales, constructor_with_length, new_object, plain_object, requires_new,
    set_text, string_value, supported_locales_of_service, this_format, to_text,
};
use crate::heap::Gc;
use crate::intl::names::{DisplayNames, NameType};
use crate::intl::tags::{self, Service};
use crate::intl::{IntlData, cldr};
use crate::object::Object;
use crate::runtime::Runtime;
use crate::value::Value;
use crate::vm::{NativeCall, NativeReturn, VmError, VmResult};

const CONSTRUCTOR: &str = "Intl.DisplayNames";

pub(super) fn install(rt: &mut Runtime, realm: u32, intl: Gc<Object>) -> VmResult<()> {
    let (constructor, proto) =
        constructor_with_length(rt, realm, intl, "DisplayNames", 2, constructor_fn)?;
    let name = "supportedLocalesOf";
    super::method(rt, realm, constructor, name, 1, supported_locales_of_fn)?;
    super::method(rt, realm, proto, "resolvedOptions", 0, resolved_options)?;
    super::method(rt, realm, proto, "of", 1, of)?;
    super::to_string_tag(rt, proto, "Intl.DisplayNames")
}

/// `Intl.DisplayNames.supportedLocalesOf(locales [, options])`.
fn supported_locales_of_fn(rt: &mut Runtime, call: &NativeCall) -> VmResult<NativeReturn> {
    let site = "Intl.DisplayNames.supportedLocalesOf";
    supported_locales_of_service(rt, call, Service::Formats, site)
}

/// The error of Chromium for a bad code and for missing options.
const INVALID: &str = "invalid_argument";

/// `Intl.DisplayNames(locales, options)` (§12.1.1).
fn constructor_fn(rt: &mut Runtime, call: &NativeCall) -> VmResult<NativeReturn> {
    requires_new(call, CONSTRUCTOR)?;
    let requested = canonical_locales(rt, rt.arg(call, 0))?;
    if !matches!(rt.arg(call, 1), Value::Object(_)) {
        return Err(VmError::type_error(INVALID));
    }
    let options = Options::strict(rt.arg(call, 1), CONSTRUCTOR)?;
    options.locale_matcher(rt)?;
    let style = match options
        .string(rt, "style", &["narrow", "short", "long"])?
        .as_deref()
    {
        Some("narrow") => "narrow",
        Some("short") => "short",
        _ => "long",
    };
    let kind = options.string(rt, "type", &NameType::NAMES)?;
    let Some(kind) = kind.as_deref().and_then(NameType::from_name) else {
        return Err(VmError::type_error(INVALID));
    };
    let fallback = options.string(rt, "fallback", &["code", "none"])?;
    let display = options.string(rt, "languageDisplay", &["dialect", "standard"])?;
    let locale = tags::negotiate(Service::Formats, &requested).found;
    let names = DisplayNames {
        data: cldr::find(&locale).unwrap_or_else(cldr::english),
        locale,
        kind,
        style,
        code: fallback.as_deref() != Some("none"),
        dialect: display.as_deref() != Some("standard"),
    };
    let object = new_object(rt, call, IntlData::Names(Rc::new(names)))?;
    Ok(NativeReturn::Value(object.into()))
}

fn this_names(rt: &Runtime, call: &NativeCall, method: &str) -> VmResult<Rc<DisplayNames>> {
    if let Some((_, IntlData::Names(names))) =
        this_format(rt, call.this(), |d| matches!(d, IntlData::Names(_)))
    {
        return Ok(names);
    }
    let name = format!("Intl.DisplayNames.prototype.{method}");
    Err(rt.incompatible_receiver(&name, call.this()))
}

/// `Intl.DisplayNames.prototype.of(code)` (§12.3.3).
fn of(rt: &mut Runtime, call: &NativeCall) -> VmResult<NativeReturn> {
    let names = this_names(rt, call, "of")?;
    let code = to_text(rt, rt.arg(call, 0))?;
    let name = names.of(&code).map_err(|_| VmError::range_error(INVALID))?;
    Ok(NativeReturn::Value(match name {
        Some(name) => string_value(rt, &name)?,
        None => Value::Undefined,
    }))
}

/// `Intl.DisplayNames.prototype.resolvedOptions()` (§12.3.4).
fn resolved_options(rt: &mut Runtime, call: &NativeCall) -> VmResult<NativeReturn> {
    let names = this_names(rt, call, "resolvedOptions")?;
    let object = plain_object(rt, call.realm())?;
    set_text(rt, object, "locale", &names.locale)?;
    set_text(rt, object, "style", names.style)?;
    set_text(rt, object, "type", NameType::NAMES[names.kind as usize])?;
    let fallback = if names.code { "code" } else { "none" };
    set_text(rt, object, "fallback", fallback)?;
    if names.kind == NameType::Language {
        let display = if names.dialect { "dialect" } else { "standard" };
        set_text(rt, object, "languageDisplay", display)?;
    }
    Ok(NativeReturn::Value(object.into()))
}
