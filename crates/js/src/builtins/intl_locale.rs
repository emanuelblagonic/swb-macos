//! `Intl.Locale` (ECMA-402 §14,
//! <https://tc39.es/ecma402/#locale-objects>) with the methods of the
//! Intl Locale Info proposal (`getCalendars`, `getWeekInfo`, …) that
//! Chromium 159 has. The tags are in `crate::intl::tags`, the preferences
//! of the regions in `crate::intl::regions` (ADR 0166).

use std::rc::Rc;

use icu_locale::LocaleDirectionality;
use icu_locale::subtags::{Language, Region, Script, Variant, Variants};

use super::intl::{
    Options, constructor_with_length, new_object, object_with_prototype, plain_object,
    requires_new, set, set_text, string_value, this_format,
};
use crate::heap::Gc;
use crate::intl::{IntlData, regions, tags};
use crate::object::Object;
use crate::runtime::Runtime;
use crate::string::PropertyKey;
use crate::value::Value;
use crate::vm::{Intrinsic, NativeCall, NativeFn, NativeReturn, VmError, VmResult};

const CONSTRUCTOR: &str = "Intl.Locale";

pub(super) fn install(rt: &mut Runtime, realm: u32, intl: Gc<Object>) -> VmResult<()> {
    let (_, proto) = constructor_with_length(rt, realm, intl, "Locale", 1, constructor_fn)?;
    rt.set_intrinsic(realm, Intrinsic::IntlLocalePrototype, proto);
    let methods: [(&str, NativeFn); 3] = [
        ("toString", to_string),
        ("maximize", maximize),
        ("minimize", minimize),
    ];
    for (name, func) in methods {
        super::method(rt, realm, proto, name, 0, func)?;
    }
    let getters: [(&str, NativeFn); 12] = [
        ("language", language),
        ("script", script),
        ("region", region),
        ("variants", variants),
        ("baseName", base_name),
        ("calendar", calendar),
        ("caseFirst", case_first),
        ("collation", collation),
        ("firstDayOfWeek", first_day_of_week),
        ("hourCycle", hour_cycle),
        ("numeric", numeric),
        ("numberingSystem", numbering_system),
    ];
    for (name, func) in getters {
        super::getter(rt, realm, proto, name, func)?;
    }
    let methods: [(&str, NativeFn); 7] = [
        ("getCalendars", get_calendars),
        ("getCollations", get_collations),
        ("getHourCycles", get_hour_cycles),
        ("getNumberingSystems", get_numbering_systems),
        ("getTimeZones", get_time_zones),
        ("getTextInfo", get_text_info),
        ("getWeekInfo", get_week_info),
    ];
    for (name, func) in methods {
        super::method(rt, realm, proto, name, 0, func)?;
    }
    super::to_string_tag(rt, proto, "Intl.Locale")
}

/// The `RangeError` for a part that is not valid.
fn invalid() -> VmError {
    VmError::range_error("Incorrect locale information provided")
}

/// `Intl.Locale(tag [, options])` (§14.1.1).
fn constructor_fn(rt: &mut Runtime, call: &NativeCall) -> VmResult<NativeReturn> {
    requires_new(call, CONSTRUCTOR)?;
    let empty = "First argument to Intl.Locale constructor can't be empty or missing";
    let tag = rt.arg(call, 0);
    let mut locale = match tag {
        Value::Object(object) => match locale_of(rt, object) {
            Some(locale) => locale.as_ref().clone(),
            None => read_tag(rt, tag)?,
        },
        Value::String(_) => read_tag(rt, tag)?,
        _ => return Err(VmError::type_error(empty)),
    };
    let options = Options::new(
        rt,
        rt.arg(call, 1),
        "locale",
        "Intl.Locale called on null or undefined",
    )?;
    apply_language_options(rt, &options, &mut locale)?;
    apply_keyword_options(rt, &options, &mut locale)?;
    tags::canonicalize(&mut locale);
    new_locale(rt, call, locale)
}

/// The locale of a tag that is a text or an object with a text.
fn read_tag(rt: &mut Runtime, value: Value) -> VmResult<icu_locale::Locale> {
    let text = super::intl::to_text(rt, value)?;
    if text.is_empty() {
        return Err(VmError::range_error(
            "First argument to Intl.Locale constructor can't be empty or missing",
        ));
    }
    tags::parse(&text).map_err(|_| invalid())
}

/// `UpdateLanguageId` (§14.1.2): `language`, `script`, `region` and
/// `variants`.
fn apply_language_options(
    rt: &mut Runtime,
    options: &Options,
    locale: &mut icu_locale::Locale,
) -> VmResult<()> {
    if let Some(text) = options.string(rt, "language", &[])? {
        let valid = matches!(text.len(), 2 | 3 | 5..=8);
        let language = Language::try_from_str(&text).ok().filter(|_| valid);
        locale.id.language = language.ok_or_else(invalid)?;
    }
    if let Some(text) = options.string(rt, "script", &[])? {
        locale.id.script = Some(Script::try_from_str(&text).map_err(|_| invalid())?);
    }
    if let Some(text) = options.string(rt, "region", &[])? {
        locale.id.region = Some(Region::try_from_str(&text).map_err(|_| invalid())?);
    }
    if let Some(text) = options.string(rt, "variants", &[])? {
        if text.len() > tags::MAX_LANGUAGE {
            return Err(invalid());
        }
        let mut variants = Vec::new();
        for part in text.split('-') {
            let variant = Variant::try_from_str(part).map_err(|_| invalid())?;
            if variants.contains(&variant) {
                return Err(invalid());
            }
            variants.push(variant);
        }
        variants.sort_unstable();
        locale.id.variants = Variants::from_vec_unchecked(variants);
        if locale.id.to_string().len() > tags::MAX_LANGUAGE {
            return Err(invalid());
        }
    }
    Ok(())
}

/// The options that set a keyword of the Unicode extension
/// (`MakeLocaleRecord`, §14.1.3).
fn apply_keyword_options(
    rt: &mut Runtime,
    options: &Options,
    locale: &mut icu_locale::Locale,
) -> VmResult<()> {
    let set = |locale: &mut icu_locale::Locale, key: &str, text: &str| {
        let valid = super::intl::is_type_sequence(text) && tags::set_keyword(locale, key, text);
        valid.then_some(()).ok_or_else(invalid)
    };
    if let Some(text) = options.string(rt, "calendar", &[])? {
        set(locale, "ca", &text)?;
    }
    if let Some(text) = options.string(rt, "collation", &[])? {
        set(locale, "co", &text)?;
    }
    if let Some(text) = options.string(rt, "firstDayOfWeek", &[])? {
        set(locale, "fw", weekday_name(&text))?;
    }
    let cycles = ["h11", "h12", "h23", "h24"];
    if let Some(text) = options.string(rt, "hourCycle", &cycles)? {
        set(locale, "hc", &text)?;
    }
    if let Some(text) = options.string(rt, "caseFirst", &["upper", "lower", "false"])? {
        set(locale, "kf", &text)?;
    }
    if let Some(numeric) = options.boolean(rt, "numeric")? {
        set(locale, "kn", if numeric { "true" } else { "false" })?;
    }
    if let Some(text) = options.string(rt, "numberingSystem", &[])? {
        set(locale, "nu", &text)?;
    }
    Ok(())
}

/// The days of the week as the keyword `fw` has them, Monday first.
const WEEKDAYS: [&str; 7] = ["mon", "tue", "wed", "thu", "fri", "sat", "sun"];

/// `WeekdayToString` (§14.5.12): 0 and 7 are Sunday.
fn weekday_name(text: &str) -> &str {
    match text {
        "0" => "sun",
        "1" | "2" | "3" | "4" | "5" | "6" | "7" => WEEKDAYS[usize::from(text.as_bytes()[0] - b'1')],
        _ => text,
    }
}

/// A new `Intl.Locale` for the constructor.
fn new_locale(
    rt: &mut Runtime,
    call: &NativeCall,
    locale: icu_locale::Locale,
) -> VmResult<NativeReturn> {
    let object = new_object(rt, call, IntlData::Locale(Rc::new(locale)))?;
    Ok(NativeReturn::Value(object.into()))
}

/// The locale of an object that is an `Intl.Locale`.
pub(super) fn locale_of(rt: &Runtime, object: Gc<Object>) -> Option<Rc<icu_locale::Locale>> {
    match this_format(rt, object.into(), |d| matches!(d, IntlData::Locale(_))) {
        Some((_, IntlData::Locale(locale))) => Some(locale),
        _ => None,
    }
}

/// The locale of `this`; `method` is the name in the message.
fn this_locale(rt: &Runtime, call: &NativeCall, method: &str) -> VmResult<Rc<icu_locale::Locale>> {
    match call.this() {
        Value::Object(object) => locale_of(rt, object),
        _ => None,
    }
    .ok_or_else(|| {
        rt.incompatible_receiver(&format!("Intl.Locale.prototype.{method}"), call.this())
    })
}

/// A text as the result of a function.
fn text_result(rt: &mut Runtime, text: Option<&str>) -> VmResult<NativeReturn> {
    Ok(NativeReturn::Value(match text {
        Some(text) => string_value(rt, text)?,
        None => Value::Undefined,
    }))
}

/// `Intl.Locale.prototype.toString()` (§14.3.15).
fn to_string(rt: &mut Runtime, call: &NativeCall) -> VmResult<NativeReturn> {
    let locale = this_locale(rt, call, "toString")?;
    text_result(rt, Some(&locale.to_string()))
}

/// A new locale with a changed language identifier (`maximize` and `minimize`).
fn derived(
    rt: &mut Runtime,
    call: &NativeCall,
    method: &str,
    change: fn(&mut icu_locale::LanguageIdentifier),
) -> VmResult<NativeReturn> {
    let locale = this_locale(rt, call, method)?;
    let mut locale = locale.as_ref().clone();
    change(&mut locale.id);
    let proto = rt.intrinsic(call.realm(), Intrinsic::IntlLocalePrototype)?;
    let object = object_with_prototype(rt, proto, IntlData::Locale(Rc::new(locale)))?;
    Ok(NativeReturn::Value(object.into()))
}

/// `Intl.Locale.prototype.maximize()` (§14.3.13).
fn maximize(rt: &mut Runtime, call: &NativeCall) -> VmResult<NativeReturn> {
    derived(rt, call, "maximize", tags::maximize)
}

/// `Intl.Locale.prototype.minimize()` (§14.3.14).
fn minimize(rt: &mut Runtime, call: &NativeCall) -> VmResult<NativeReturn> {
    derived(rt, call, "minimize", tags::minimize)
}

/// `get Intl.Locale.prototype.language`.
fn language(rt: &mut Runtime, call: &NativeCall) -> VmResult<NativeReturn> {
    let locale = this_locale(rt, call, "language")?;
    text_result(rt, Some(locale.id.language.as_str()))
}

/// `get Intl.Locale.prototype.script`.
fn script(rt: &mut Runtime, call: &NativeCall) -> VmResult<NativeReturn> {
    let locale = this_locale(rt, call, "script")?;
    text_result(rt, locale.id.script.as_ref().map(Script::as_str))
}

/// `get Intl.Locale.prototype.region`.
fn region(rt: &mut Runtime, call: &NativeCall) -> VmResult<NativeReturn> {
    let locale = this_locale(rt, call, "region")?;
    text_result(rt, locale.id.region.as_ref().map(Region::as_str))
}

/// `get Intl.Locale.prototype.variants`.
fn variants(rt: &mut Runtime, call: &NativeCall) -> VmResult<NativeReturn> {
    let locale = this_locale(rt, call, "variants")?;
    let parts: Vec<&str> = locale.id.variants.iter().map(Variant::as_str).collect();
    let text = parts.join("-");
    text_result(rt, (!parts.is_empty()).then_some(text.as_str()))
}

/// `get Intl.Locale.prototype.baseName`: the tag without extensions.
fn base_name(rt: &mut Runtime, call: &NativeCall) -> VmResult<NativeReturn> {
    let locale = this_locale(rt, call, "baseName")?;
    text_result(rt, Some(&locale.id.to_string()))
}

/// The getter of a keyword.
fn keyword(rt: &mut Runtime, call: &NativeCall, name: &str, key: &str) -> VmResult<NativeReturn> {
    let locale = this_locale(rt, call, name)?;
    let value = tags::keyword(&locale, key).map(|value| match value.as_str() {
        "" if key != "kf" => "true".to_owned(),
        _ => value,
    });
    text_result(rt, value.as_deref())
}

/// `get Intl.Locale.prototype.calendar`.
fn calendar(rt: &mut Runtime, call: &NativeCall) -> VmResult<NativeReturn> {
    keyword(rt, call, "calendar", "ca")
}

/// `get Intl.Locale.prototype.caseFirst`.
fn case_first(rt: &mut Runtime, call: &NativeCall) -> VmResult<NativeReturn> {
    keyword(rt, call, "caseFirst", "kf")
}

/// `get Intl.Locale.prototype.collation`.
fn collation(rt: &mut Runtime, call: &NativeCall) -> VmResult<NativeReturn> {
    keyword(rt, call, "collation", "co")
}

/// `get Intl.Locale.prototype.firstDayOfWeek`.
fn first_day_of_week(rt: &mut Runtime, call: &NativeCall) -> VmResult<NativeReturn> {
    keyword(rt, call, "firstDayOfWeek", "fw")
}

/// `get Intl.Locale.prototype.hourCycle`.
fn hour_cycle(rt: &mut Runtime, call: &NativeCall) -> VmResult<NativeReturn> {
    keyword(rt, call, "hourCycle", "hc")
}

/// `get Intl.Locale.prototype.numberingSystem`.
fn numbering_system(rt: &mut Runtime, call: &NativeCall) -> VmResult<NativeReturn> {
    keyword(rt, call, "numberingSystem", "nu")
}

/// `get Intl.Locale.prototype.numeric`.
fn numeric(rt: &mut Runtime, call: &NativeCall) -> VmResult<NativeReturn> {
    let locale = this_locale(rt, call, "numeric")?;
    let numeric = tags::keyword(&locale, "kn").is_some_and(|value| value.is_empty());
    Ok(NativeReturn::Value(Value::Bool(numeric)))
}

/// The array of the texts that a method of the locale information gives.
fn text_array(rt: &mut Runtime, texts: &[&str]) -> VmResult<NativeReturn> {
    let array = rt.new_array()?;
    for (index, text) in texts.iter().enumerate() {
        let value = string_value(rt, text)?;
        rt.create_data_property_or_throw(array, PropertyKey::Index(index as u32), value)?;
    }
    Ok(NativeReturn::Value(array.into()))
}

/// The preferences of the region of a locale (the likely region if it has
/// none, or the one of the keyword `rg`, as in `en-u-rg-hrzzzz`).
fn region_of(locale: &icu_locale::Locale) -> regions::Region {
    let mut id = locale.id.clone();
    tags::maximize(&mut id);
    if let Some(value) = tags::keyword(locale, "rg")
        && let Some(region) = value.strip_suffix("zzzz")
        && let Ok(region) = Region::try_from_str(region)
    {
        id.region = Some(region);
    }
    regions::region(id.region.as_ref().map(Region::as_str))
}

/// `Intl.Locale.prototype.getCalendars()`.
fn get_calendars(rt: &mut Runtime, call: &NativeCall) -> VmResult<NativeReturn> {
    let locale = this_locale(rt, call, "getCalendars")?;
    if let Some(calendar) = tags::keyword(&locale, "ca") {
        return text_array(rt, &[&calendar]);
    }
    let calendars: Vec<&str> = region_of(&locale).calendars.split(' ').collect();
    text_array(rt, &calendars)
}

/// `Intl.Locale.prototype.getCollations()`.
fn get_collations(rt: &mut Runtime, call: &NativeCall) -> VmResult<NativeReturn> {
    let locale = this_locale(rt, call, "getCollations")?;
    if let Some(collation) = tags::keyword(&locale, "co") {
        return text_array(rt, &[&collation]);
    }
    let tag = locale.id.to_string();
    let list = regions::of_language("co", &tag).unwrap_or("emoji eor");
    let collations: Vec<&str> = list.split(' ').collect();
    text_array(rt, &collations)
}

/// `Intl.Locale.prototype.getHourCycles()`.
fn get_hour_cycles(rt: &mut Runtime, call: &NativeCall) -> VmResult<NativeReturn> {
    let locale = this_locale(rt, call, "getHourCycles")?;
    if let Some(cycle) = tags::keyword(&locale, "hc") {
        return text_array(rt, &[&cycle]);
    }
    let tag = locale.id.to_string();
    let cycle = regions::of_language("hc", &tag).unwrap_or_else(|| region_of(&locale).hour_cycle);
    text_array(rt, &[cycle])
}

/// `Intl.Locale.prototype.getNumberingSystems()`.
fn get_numbering_systems(rt: &mut Runtime, call: &NativeCall) -> VmResult<NativeReturn> {
    let locale = this_locale(rt, call, "getNumberingSystems")?;
    if let Some(system) = tags::keyword(&locale, "nu") {
        return text_array(rt, &[&system]);
    }
    let tag = locale.id.to_string();
    let system = regions::of_language("nu", &tag).unwrap_or("latn");
    text_array(rt, &[system])
}

/// `Intl.Locale.prototype.getTimeZones()`: `undefined` for a locale
/// without a region.
fn get_time_zones(rt: &mut Runtime, call: &NativeCall) -> VmResult<NativeReturn> {
    let locale = this_locale(rt, call, "getTimeZones")?;
    let Some(region) = locale.id.region else {
        return Ok(NativeReturn::Value(Value::Undefined));
    };
    let zones: Vec<&str> = regions::region(Some(region.as_str()))
        .zones
        .split(' ')
        .filter(|zone| !zone.is_empty())
        .collect();
    text_array(rt, &zones)
}

/// `Intl.Locale.prototype.getTextInfo()`.
fn get_text_info(rt: &mut Runtime, call: &NativeCall) -> VmResult<NativeReturn> {
    let locale = this_locale(rt, call, "getTextInfo")?;
    let right_to_left = LocaleDirectionality::new_extended().is_right_to_left(&locale.id);
    let info = plain_object(rt, call.realm())?;
    let direction = if right_to_left { "rtl" } else { "ltr" };
    set_text(rt, info, "direction", direction)?;
    Ok(NativeReturn::Value(info.into()))
}

/// `Intl.Locale.prototype.getWeekInfo()`.
fn get_week_info(rt: &mut Runtime, call: &NativeCall) -> VmResult<NativeReturn> {
    let locale = this_locale(rt, call, "getWeekInfo")?;
    let region = region_of(&locale);
    let first_day = tags::keyword(&locale, "fw")
        .and_then(|name| WEEKDAYS.iter().position(|day| *day == name))
        .map_or(i32::from(region.first_day), |at| at as i32 + 1);
    let info = plain_object(rt, call.realm())?;
    set(rt, info, "firstDay", Value::Int(first_day))?;
    let weekend = rt.new_array()?;
    for (index, digit) in region.weekend.bytes().enumerate() {
        let day = Value::Int(i32::from(digit.saturating_sub(b'0')));
        rt.create_data_property_or_throw(weekend, PropertyKey::Index(index as u32), day)?;
    }
    set(rt, info, "weekend", weekend.into())?;
    Ok(NativeReturn::Value(info.into()))
}
