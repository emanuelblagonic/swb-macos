//! `Intl.PluralRules` (ECMA-402 §17,
//! <https://tc39.es/ecma402/#pluralrules-objects>). The rules are in
//! `crate::intl::plural`.

use std::rc::Rc;

use super::intl::{
    Options, canonical_locales, constructor_on, new_object, plain_object, requires_new, set,
    set_text, string_value, supported_locales_of_service, this_format,
};
use super::intl_number::{Digits, digit_options, intl_value, set_digits, set_rounding};
use crate::heap::Gc;
use crate::intl::IntlData;
use crate::intl::number::Number;
use crate::intl::plural::PluralRules;
use crate::intl::tags::{self, Service};
use crate::object::Object;
use crate::runtime::Runtime;
use crate::string::PropertyKey;
use crate::vm::{NativeCall, NativeReturn, VmError, VmResult};

const CONSTRUCTOR: &str = "Intl.PluralRules";

pub(super) fn install(rt: &mut Runtime, realm: u32, intl: Gc<Object>) -> VmResult<()> {
    let (constructor, proto) = constructor_on(rt, realm, intl, "PluralRules", constructor_fn)?;
    let name = "supportedLocalesOf";
    super::method(rt, realm, constructor, name, 1, supported_locales_of_fn)?;
    super::method(rt, realm, proto, "resolvedOptions", 0, resolved_options)?;
    super::method(rt, realm, proto, "select", 1, select)?;
    super::method(rt, realm, proto, "selectRange", 2, select_range)?;
    super::to_string_tag(rt, proto, "Intl.PluralRules")
}

/// `Intl.PluralRules.supportedLocalesOf(locales [, options])`.
fn supported_locales_of_fn(rt: &mut Runtime, call: &NativeCall) -> VmResult<NativeReturn> {
    let site = "Intl.PluralRules.supportedLocalesOf";
    supported_locales_of_service(rt, call, Service::PluralRules, site)
}

/// `Intl.PluralRules([locales [, options]])` (§17.1.1).
fn constructor_fn(rt: &mut Runtime, call: &NativeCall) -> VmResult<NativeReturn> {
    requires_new(call, CONSTRUCTOR)?;
    let requested = canonical_locales(rt, rt.arg(call, 0))?;
    let options = Options::new(
        rt,
        rt.arg(call, 1),
        CONSTRUCTOR,
        "Intl.PluralRules called on null or undefined",
    )?;
    options.locale_matcher(rt)?;
    let kind = options.string(rt, "type", &["cardinal", "ordinal"])?;
    let notations = ["standard", "scientific", "engineering", "compact"];
    let notation = options.string(rt, "notation", &notations)?;
    let display = options.string(rt, "compactDisplay", &["short", "long"])?;
    let compact = notation.as_deref() == Some("compact");
    let digits = digit_options(
        rt,
        &options,
        Digits {
            min: 0,
            max: 3,
            compact,
        },
    )?;
    let negotiated = tags::negotiate(Service::PluralRules, &requested);
    let language = negotiated.identifier();
    let ordinal = kind.as_deref() == Some("ordinal");
    let mut rules = PluralRules::new(negotiated.found, &language, ordinal, digits);
    if let Some(notation) = notation {
        rules.notation = notation;
    }
    if let Some(display) = display {
        rules.compact_display = display;
    }
    let object = new_object(rt, call, IntlData::Plural(Rc::new(rules)))?;
    Ok(NativeReturn::Value(object.into()))
}

fn this_rules(rt: &Runtime, call: &NativeCall, method: &str) -> VmResult<Rc<PluralRules>> {
    match this_format(rt, call.this(), |d| matches!(d, IntlData::Plural(_))) {
        Some((_, IntlData::Plural(rules))) => Ok(rules),
        _ => Err(
            rt.incompatible_receiver(&format!("Intl.PluralRules.prototype.{method}"), call.this())
        ),
    }
}

/// `Intl.PluralRules.prototype.resolvedOptions()` (§17.3.5).
fn resolved_options(rt: &mut Runtime, call: &NativeCall) -> VmResult<NativeReturn> {
    let rules = this_rules(rt, call, "resolvedOptions")?;
    let object = plain_object(rt, call.realm())?;
    set_text(rt, object, "locale", &rules.locale)?;
    let kind = if rules.ordinal { "ordinal" } else { "cardinal" };
    set_text(rt, object, "type", kind)?;
    set_text(rt, object, "notation", &rules.notation)?;
    let compact = rules.notation == "compact";
    if compact {
        set_text(rt, object, "compactDisplay", &rules.compact_display)?;
    }
    // Chromium reports only the significant digits if both are in use.
    set_digits(rt, object, &rules.digits, !rules.digits.is_significant())?;
    let array = rt.new_array()?;
    for (index, name) in rules.categories().into_iter().enumerate() {
        let value = string_value(rt, name)?;
        rt.create_data_property_or_throw(array, PropertyKey::Index(index as u32), value)?;
    }
    set(rt, object, "pluralCategories", array.into())?;
    set_rounding(rt, object, &rules.digits)?;
    Ok(NativeReturn::Value(object.into()))
}

/// `Intl.PluralRules.prototype.select(value)` (§17.3.3).
fn select(rt: &mut Runtime, call: &NativeCall) -> VmResult<NativeReturn> {
    let rules = this_rules(rt, call, "select")?;
    let number = Number::from_f64(rt.to_number(rt.arg(call, 0))?);
    let value = string_value(rt, rules.select(&number))?;
    Ok(NativeReturn::Value(value))
}

/// `Intl.PluralRules.prototype.selectRange(start, end)` (§17.3.4).
fn select_range(rt: &mut Runtime, call: &NativeCall) -> VmResult<NativeReturn> {
    let rules = this_rules(rt, call, "selectRange")?;
    let (start, end) = range_values(rt, call)?;
    if start.has_too_many_digits() || end.has_too_many_digits() {
        return Err(VmError::range_error("Invalid string length"));
    }
    let value = string_value(rt, rules.select_range(&start, &end))?;
    Ok(NativeReturn::Value(value))
}

/// The two numbers of a range: neither may be `undefined` or NaN.
pub(super) fn range_values(rt: &mut Runtime, call: &NativeCall) -> VmResult<(Number, Number)> {
    let names = ["startRange", "endRange"];
    for (index, name) in names.into_iter().enumerate() {
        if rt.arg(call, index).is_undefined() {
            return Err(VmError::type_error(format!("Invalid {name} : undefined")));
        }
    }
    let start = intl_value(rt, rt.arg(call, 0))?;
    let end = intl_value(rt, rt.arg(call, 1))?;
    for (number, name) in [&start, &end].into_iter().zip(names) {
        if *number == Number::Nan {
            return Err(VmError::range_error(format!("Invalid {name} : NaN")));
        }
    }
    Ok((start, end))
}
