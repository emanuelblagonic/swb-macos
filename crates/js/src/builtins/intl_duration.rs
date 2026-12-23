//! `Intl.DurationFormat` (ECMA-402 §13,
//! <https://tc39.es/ecma402/#durationformat-objects>). The formatting is in
//! `crate::intl::duration`. There is no `Temporal` in the engine, so a
//! duration is a plain object or an ISO 8601 text.

use std::rc::Rc;

use icu_locale::LanguageIdentifier;

use super::intl::{
    Options, constructor_on, new_object, parts_array, plain_object, requires_new, resolve_locale,
    set, set_text, string_value, supported_locales_of, this_format, to_text,
};
use crate::heap::Gc;
use crate::intl::IntlData;
use crate::intl::duration::{
    Duration, DurationFormat, DurationPart, HOURS, MILLISECONDS, MINUTES, SECONDS, UNITS, UnitStyle,
};
use crate::intl::list::{ListFormat, ListStyle, ListType};
use crate::intl::number::UnitDisplay;
use crate::intl::tags;
use crate::object::Object;
use crate::runtime::Runtime;
use crate::value::Value;
use crate::vm::{NativeCall, NativeReturn, VmError, VmResult};

const CONSTRUCTOR: &str = "Intl.DurationFormat";

pub(super) fn install(rt: &mut Runtime, realm: u32, intl: Gc<Object>) -> VmResult<()> {
    let (constructor, proto) = constructor_on(rt, realm, intl, "DurationFormat", constructor_fn)?;
    let name = "supportedLocalesOf";
    super::method(rt, realm, constructor, name, 1, supported_locales_of_fn)?;
    super::method(rt, realm, proto, "resolvedOptions", 0, resolved_options)?;
    super::method(rt, realm, proto, "format", 1, format)?;
    super::method(rt, realm, proto, "formatToParts", 1, format_to_parts)?;
    super::to_string_tag(rt, proto, "Intl.DurationFormat")
}

/// `Intl.DurationFormat.supportedLocalesOf(locales [, options])`.
fn supported_locales_of_fn(rt: &mut Runtime, call: &NativeCall) -> VmResult<NativeReturn> {
    supported_locales_of(rt, call, "Intl.DurationFormat.supportedLocalesOf")
}

/// `Intl.DurationFormat([locales [, options]])` (§13.1.1).
fn constructor_fn(rt: &mut Runtime, call: &NativeCall) -> VmResult<NativeReturn> {
    requires_new(call, CONSTRUCTOR)?;
    let mut locale = resolve_locale(rt, rt.arg(call, 0))?;
    let options = Options::strict(rt.arg(call, 1), CONSTRUCTOR)?;
    options.locale_matcher(rt)?;
    let numbering = options.numbering_system(rt)?;
    locale.settle(numbering.as_deref(), false, false);
    let styles = ["long", "short", "narrow", "digital"];
    let style = options.string(rt, "style", &styles)?;
    let style = style.unwrap_or_else(|| "short".to_owned());
    let mut units = [(UnitStyle::Numeric, false); 10];
    let mut before = None;
    for (index, unit) in units.iter_mut().enumerate() {
        *unit = unit_options(rt, &options, index, &style, before)?;
        before = Some(unit.0);
    }
    let fraction = options.number(rt, "fractionalDigits", 0.0, 9.0)?;
    let list_style = match style.as_str() {
        "long" => ListStyle::Long,
        "narrow" => ListStyle::Narrow,
        _ => ListStyle::Short,
    };
    let language = tags::parse(&locale.found).map_or(LanguageIdentifier::UNKNOWN, |found| found.id);
    let found = locale.found.clone();
    let format = DurationFormat {
        list: ListFormat::new(found, &language, ListType::Unit, list_style),
        locale,
        style,
        units,
        fraction: fraction.map(|digits| digits as u8),
    };
    let object = new_object(rt, call, IntlData::Duration(Rc::new(format)))?;
    Ok(NativeReturn::Value(object.into()))
}

/// The style of a name.
fn text_style(name: &str) -> UnitStyle {
    match name {
        "long" => UnitStyle::Text(UnitDisplay::Long),
        "narrow" => UnitStyle::Text(UnitDisplay::Narrow),
        "numeric" => UnitStyle::Numeric,
        "2-digit" => UnitStyle::TwoDigit,
        _ => UnitStyle::Text(UnitDisplay::Short),
    }
}

/// The style of a unit and whether it is always displayed
/// (`GetDurationUnitOptions`, §13.5.6); `before` is the style of the
/// larger unit.
fn unit_options(
    rt: &mut Runtime,
    options: &Options,
    unit: usize,
    base: &str,
    before: Option<UnitStyle>,
) -> VmResult<(UnitStyle, bool)> {
    let allowed: &[&str] = match unit {
        0..HOURS => &["long", "short", "narrow"],
        HOURS..=SECONDS => &["long", "short", "narrow", "numeric", "2-digit"],
        _ => &["long", "short", "narrow", "numeric"],
    };
    let after_numeric = before.is_some_and(|style| !matches!(style, UnitStyle::Text(_)));
    let is_clock = matches!(unit, HOURS..=SECONDS);
    let (mut style, mut always) = match options.string(rt, UNITS[unit], allowed)? {
        Some(name) => (text_style(&name), true),
        None if base == "digital" && unit < HOURS => (text_style("short"), false),
        None if base == "digital" => (UnitStyle::Numeric, is_clock),
        None if after_numeric => (UnitStyle::Numeric, matches!(unit, MINUTES | SECONDS)),
        None => (text_style(base), false),
    };
    if style == UnitStyle::Numeric && unit >= MILLISECONDS {
        (style, always) = (UnitStyle::Fractional, false);
    }
    let display = format!("{}Display", UNITS[unit]);
    if let Some(display) = options.string(rt, &display, &["auto", "always"])? {
        always = display == "always";
    }
    let is_text = matches!(style, UnitStyle::Text(_));
    let bad = always && style == UnitStyle::Fractional
        || before == Some(UnitStyle::Fractional) && style != UnitStyle::Fractional
        || after_numeric && is_text;
    if bad {
        // The message of Chromium, where the options have no name.
        return Err(VmError::range_error("Invalid object : #<Object>"));
    }
    if matches!(unit, MINUTES | SECONDS) && before.is_some_and(UnitStyle::is_numeric) {
        style = UnitStyle::TwoDigit;
    }
    Ok((style, always))
}

fn this_duration(rt: &Runtime, call: &NativeCall, method: &str) -> VmResult<Rc<DurationFormat>> {
    if let Some((_, IntlData::Duration(format))) =
        this_format(rt, call.this(), |d| matches!(d, IntlData::Duration(_)))
    {
        return Ok(format);
    }
    let name = format!("Intl.DurationFormat.prototype.{method}");
    Err(rt.incompatible_receiver(&name, call.this()))
}

/// `Intl.DurationFormat.prototype.resolvedOptions()` (§13.3.5).
fn resolved_options(rt: &mut Runtime, call: &NativeCall) -> VmResult<NativeReturn> {
    let format = this_duration(rt, call, "resolvedOptions")?;
    let object = plain_object(rt, call.realm())?;
    set_text(rt, object, "locale", &format.locale.tag)?;
    set_text(rt, object, "numberingSystem", format.locale.system)?;
    set_text(rt, object, "style", &format.style)?;
    for (unit, (style, always)) in UNITS.iter().zip(format.units) {
        set_text(rt, object, unit, style.name())?;
        let display = if always { "always" } else { "auto" };
        set_text(rt, object, &format!("{unit}Display"), display)?;
    }
    if let Some(digits) = format.fraction {
        set(rt, object, "fractionalDigits", Value::Int(digits.into()))?;
    }
    Ok(NativeReturn::Value(object.into()))
}

/// `ToTemporalDuration` (Temporal §7.5.23) for an object or a string, with
/// the messages of Chromium 159.
fn to_duration(rt: &mut Runtime, value: Value) -> VmResult<Duration> {
    /// The most code units of a text that can be a duration.
    const LONGEST: usize = 1 << 10;
    let invalid = |_| VmError::range_error("Temporal error: Duration was not valid.");
    let object = match value {
        Value::Object(object) => object,
        Value::String(string) => {
            let duration = if rt.heap.string(string)?.len() <= LONGEST {
                Duration::parse(&to_text(rt, value)?)
            } else {
                None
            };
            return duration.ok_or_else(|| {
                VmError::range_error("Temporal error: Invalid duration designator.")
            });
        }
        _ => {
            return Err(VmError::type_error(
                "Temporal error: Duration argument must be Duration or string.",
            ));
        }
    };
    let options = Options::new(rt, object.into(), CONSTRUCTOR, "")?;
    // In the order of the names.
    let mut order: Vec<usize> = (0..UNITS.len()).collect();
    order.sort_by_key(|unit| UNITS[*unit]);
    let mut values = [0.0; 10];
    let mut any = false;
    for unit in order {
        let value = options.get(rt, UNITS[unit])?;
        if value.is_undefined() {
            continue;
        }
        let number = rt.to_number(value)?;
        if !number.is_finite() || number.fract() != 0.0 {
            return Err(VmError::range_error(
                "Temporal error: Expected finite integer.",
            ));
        }
        // No negative zero.
        values[unit] = number + 0.0;
        any = true;
    }
    if !any {
        return Err(VmError::type_error(
            "Temporal error: Did not provide any valid Duration fields.",
        ));
    }
    Duration::new(values).map_err(invalid)
}

fn parts(rt: &mut Runtime, call: &NativeCall, method: &str) -> VmResult<Vec<DurationPart>> {
    let format = this_duration(rt, call, method)?;
    let duration = to_duration(rt, rt.arg(call, 0))?;
    Ok(format.format(&duration))
}

/// `Intl.DurationFormat.prototype.format(duration)` (§13.3.3).
fn format(rt: &mut Runtime, call: &NativeCall) -> VmResult<NativeReturn> {
    let parts = parts(rt, call, "format")?;
    let text: String = parts.iter().map(|part| part.1.as_str()).collect();
    Ok(NativeReturn::Value(string_value(rt, &text)?))
}

/// `Intl.DurationFormat.prototype.formatToParts(duration)` (§13.3.4).
fn format_to_parts(rt: &mut Runtime, call: &NativeCall) -> VmResult<NativeReturn> {
    let parts = parts(rt, call, "formatToParts")?;
    Ok(NativeReturn::Value(parts_array(rt, call.realm(), &parts)?))
}
