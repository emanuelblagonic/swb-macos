//! `Intl.Collator` (ECMA-402 §10,
//! <https://tc39.es/ecma402/#collator-objects>) and the arguments of
//! `String.prototype.localeCompare` (§19.1.1). The comparison is in
//! `crate::intl::collator`.

use std::cmp::Ordering;
use std::rc::Rc;

use super::intl::{
    Options, bound_format, canonical_locales, constructor_on, is_type_sequence, new_object,
    plain_object, set, set_bound_format, set_text, supported_locales_of_service, this_format,
};
use swb_js_text::Str16;

use crate::heap::Gc;
use crate::intl::IntlData;
use crate::intl::collator::{Collator, CollatorCache, Sensitivity, Settings};
use crate::intl::regions;
use crate::intl::tags::{self, Negotiated, Service};
use crate::object::{Object, ObjectKind};
use crate::runtime::Runtime;
use crate::string::JsString;
use crate::value::Value;
use crate::vm::{NativeCall, NativeReturn, VmError, VmResult};

const CONSTRUCTOR: &str = "Intl.Collator";

/// The code units that cost one step of the time limit.
const UNITS_PER_STEP: usize = 16;

pub(super) fn install(rt: &mut Runtime, realm: u32, intl: Gc<Object>) -> VmResult<()> {
    let (constructor, proto) = constructor_on(rt, realm, intl, "Collator", constructor_fn)?;
    let name = "supportedLocalesOf";
    super::method(rt, realm, constructor, name, 1, supported_locales_of_fn)?;
    super::method(rt, realm, proto, "resolvedOptions", 0, resolved_options)?;
    super::getter(rt, realm, proto, "compare", compare_getter)?;
    super::to_string_tag(rt, proto, "Intl.Collator")
}

/// `Intl.Collator.supportedLocalesOf(locales [, options])`.
fn supported_locales_of_fn(rt: &mut Runtime, call: &NativeCall) -> VmResult<NativeReturn> {
    let site = "Intl.Collator.supportedLocalesOf";
    supported_locales_of_service(rt, call, Service::Collator, site)
}

/// `Intl.Collator([locales [, options]])` (§10.1.1), also without `new`.
fn constructor_fn(rt: &mut Runtime, call: &NativeCall) -> VmResult<NativeReturn> {
    let requested = canonical_locales(rt, rt.arg(call, 0))?;
    let negotiated = tags::negotiate(Service::Collator, &requested);
    let settings = read_settings(rt, &negotiated, rt.arg(call, 1), CONSTRUCTOR)?;
    let collator = Rc::new(Collator::new(settings));
    let object = new_object(rt, call, IntlData::Collator(collator))?;
    Ok(NativeReturn::Value(object.into()))
}

/// The options as they were read.
struct Requested {
    collation: Option<String>,
    numeric: Option<bool>,
    case_first: Option<String>,
}

/// The settings for the options of the constructor or of `localeCompare`;
/// `site` is the name in the messages.
fn read_settings(
    rt: &mut Runtime,
    negotiated: &Negotiated,
    options: Value,
    site: &'static str,
) -> VmResult<Settings> {
    let null_message = format!("{site} called on null or undefined");
    let options = Options::new(rt, options, site, &null_message)?;
    let search = options.string(rt, "usage", &["sort", "search"])?.as_deref() == Some("search");
    options.locale_matcher(rt)?;
    let collation = options.string(rt, "collation", &[])?;
    if let Some(name) = &collation
        && !is_type_sequence(name)
    {
        return Err(VmError::range_error(format!("Invalid collation : {name}")));
    }
    let numeric = options.boolean(rt, "numeric")?;
    let case_first = options.string(rt, "caseFirst", &["upper", "lower", "false"])?;
    let sensitivity = match options
        .string(rt, "sensitivity", &["base", "accent", "case", "variant"])?
        .as_deref()
    {
        Some("base") => Sensitivity::Base,
        Some("accent") => Sensitivity::Accent,
        Some("case") => Sensitivity::Case,
        _ => Sensitivity::Variant,
    };
    let ignore_punctuation = options.boolean(rt, "ignorePunctuation")?;
    let requested = Requested {
        collation,
        numeric,
        case_first,
    };
    let mut settings = settings(negotiated, requested, search);
    settings.sensitivity = sensitivity;
    if let Some(ignore) = ignore_punctuation {
        settings.ignore_punctuation = ignore;
    }
    Ok(settings)
}

/// The settings from the keywords of the locale and the options
/// (`ResolveLocale` with the keys `co`, `kn` and `kf`): an option wins over
/// a keyword, and the reported tag keeps the keywords that are in effect.
fn settings(negotiated: &Negotiated, options: Requested, search: bool) -> Settings {
    let found = negotiated.found.as_str();
    let listed = regions::of_language("co", found).unwrap_or("emoji eor");
    let known = |name: &String| listed.split(' ').any(|item| item == name);
    let by_keyword = negotiated.keyword("co").filter(known);
    let by_option = options.collation.filter(known);
    let mut keywords: Vec<(&str, &str)> = Vec::new();
    let collation = by_option.clone().or_else(|| by_keyword.clone());
    if let Some(name) = &collation
        && (by_option.is_none() || by_keyword.is_none() || by_option == by_keyword)
    {
        // A search has its own order; Chromium reports the keyword of the
        // tag for it but not the option.
        if !search || by_keyword.is_some() {
            keywords.push(("co", name));
        }
    }
    let default_collation = match found {
        "zh-TW" | "zh-HK" | "zh-MO" => "stroke",
        tag if tag.starts_with("zh-Hant") => "stroke",
        tag if tag.starts_with("zh") => "pinyin",
        _ => "default",
    };
    let case_keyword = negotiated
        .keyword("kf")
        .filter(|value| matches!(value.as_str(), "upper" | "lower" | "false"));
    let default_case = if found == "da" { "upper" } else { "false" };
    let case_first = options
        .case_first
        .clone()
        .or_else(|| case_keyword.clone())
        .unwrap_or_else(|| default_case.to_owned());
    if case_keyword.as_deref() == Some(case_first.as_str()) {
        keywords.push(("kf", &case_first));
    }
    let numeric_keyword = match negotiated.keyword("kn").as_deref() {
        Some("") => Some(true),
        Some("false") => Some(false),
        _ => None,
    };
    let numeric = options.numeric.or(numeric_keyword).unwrap_or(false);
    if numeric_keyword == Some(numeric) {
        keywords.push(("kn", if numeric { "" } else { "false" }));
    }
    let locale = negotiated.tag_with(&keywords);
    let collation = match collation {
        Some(name) if !search => name,
        _ if search => "default".to_owned(),
        _ => default_collation.to_owned(),
    };
    Settings {
        locale,
        found: found.to_owned(),
        search,
        sensitivity: Sensitivity::Variant,
        ignore_punctuation: found == "th",
        collation,
        numeric,
        case_first,
    }
}

/// `Intl.Collator.prototype.resolvedOptions()` (§10.3.4).
fn resolved_options(rt: &mut Runtime, call: &NativeCall) -> VmResult<NativeReturn> {
    let accept = |d: &IntlData| matches!(d, IntlData::Collator(_));
    let Some((_, IntlData::Collator(collator))) = this_format(rt, call.this(), accept) else {
        let name = "Intl.Collator.prototype.resolvedOptions";
        return Err(rt.incompatible_receiver(name, call.this()));
    };
    let settings = &collator.settings;
    let object = plain_object(rt, call.realm())?;
    set_text(rt, object, "locale", &settings.locale)?;
    let usage = if settings.search { "search" } else { "sort" };
    set_text(rt, object, "usage", usage)?;
    let sensitivity = match settings.sensitivity {
        Sensitivity::Base => "base",
        Sensitivity::Accent => "accent",
        Sensitivity::Case => "case",
        Sensitivity::Variant => "variant",
    };
    set_text(rt, object, "sensitivity", sensitivity)?;
    let ignore = Value::Bool(settings.ignore_punctuation);
    set(rt, object, "ignorePunctuation", ignore)?;
    set_text(rt, object, "collation", &settings.collation)?;
    set(rt, object, "numeric", Value::Bool(settings.numeric))?;
    set_text(rt, object, "caseFirst", &settings.case_first)?;
    Ok(NativeReturn::Value(object.into()))
}

/// `get Intl.Collator.prototype.compare` (§10.3.3): the bound function.
fn compare_getter(rt: &mut Runtime, call: &NativeCall) -> VmResult<NativeReturn> {
    let accept = |d: &IntlData| matches!(d, IntlData::Collator(_));
    let Some((object, _)) = this_format(rt, call.this(), accept) else {
        let name = "get Intl.Collator.prototype.compare";
        return Err(rt.incompatible_receiver(name, call.this()));
    };
    if let Some(bound) = bound_format(rt, object)? {
        return Ok(NativeReturn::Value(bound.into()));
    }
    let slots = Box::new([Value::Object(object)]) as Box<[Value]>;
    let function = rt.new_builtin_with_slots(call.realm(), 2, compare, slots)?;
    set_bound_format(rt, object, function)?;
    Ok(NativeReturn::Value(function.into()))
}

/// The bound `compare` function (§10.3.3.1 `Collator Compare Functions`).
fn compare(rt: &mut Runtime, call: &NativeCall) -> VmResult<NativeReturn> {
    let left = rt.string_arg(call, 0)?;
    let right = rt.string_arg(call, 1)?;
    let Value::Object(object) = rt.native_slot(call.callee(), 0)? else {
        return Err(VmError::invariant("a bound compare without its object"));
    };
    let ObjectKind::Intl(intl) = &rt.heap.object(object)?.kind else {
        return Err(VmError::invariant("a bound compare of another object"));
    };
    let IntlData::Collator(collator) = &intl.data else {
        return Err(VmError::invariant("a bound compare of another object"));
    };
    let collator = collator.clone();
    let order = compare_strings(rt, &collator, left, right)?;
    Ok(NativeReturn::Value(Value::Int(order)))
}

/// `CompareStrings` (§10.3.3.2): -1, 0 or 1.
fn compare_strings(
    rt: &mut Runtime,
    collator: &Collator,
    left: Gc<JsString>,
    right: Gc<JsString>,
) -> VmResult<i32> {
    if left == right {
        return Ok(0);
    }
    rt.flatten(left)?;
    rt.flatten(right)?;
    let vm = &mut rt.vm;
    let mut charge = |count: usize| vm.charge(count / UNITS_PER_STEP);
    let order = collator.compare(rt.heap.text(left)?, rt.heap.text(right)?, &mut charge)?;
    Ok(match order {
        Ordering::Less => -1,
        Ordering::Equal => 0,
        Ordering::Greater => 1,
    })
}

/// The collator for the arguments of `localeCompare`: the one of the last
/// call if the arguments give the same settings.
fn cached_collator(
    rt: &mut Runtime,
    locales: Value,
    options: Value,
    site: &'static str,
) -> VmResult<Rc<Collator>> {
    let key = match locales {
        Value::Undefined => None,
        Value::String(string) => {
            rt.flatten(string)?;
            Some(rt.heap.text(string)?)
        }
        _ => {
            let requested = canonical_locales(rt, locales)?;
            let negotiated = tags::negotiate(Service::Collator, &requested);
            let settings = read_settings(rt, &negotiated, options, site)?;
            return Ok(Rc::new(Collator::new(settings)));
        }
    };
    let cache = rt.vm.collator_cache.as_ref();
    let cached = cache.filter(|cache| match (&key, &cache.locales) {
        (None, None) => true,
        (Some(key), Some(locales)) => key.eq_str(locales),
        _ => false,
    });
    let negotiated = if let Some(cache) = cached {
        if let Some((collator, true)) = &cache.collator
            && options.is_undefined()
        {
            return Ok(collator.clone());
        }
        cache.negotiated.clone()
    } else {
        let locales_text = key.map(Str16::to_string_lossy);
        let requested = canonical_locales(rt, locales)?;
        let negotiated = Rc::new(tags::negotiate(Service::Collator, &requested));
        rt.vm.collator_cache = Some(Box::new(CollatorCache {
            locales: locales_text,
            negotiated: negotiated.clone(),
            collator: None,
        }));
        negotiated
    };
    let settings = read_settings(rt, &negotiated, options, site)?;
    // The options can run script code, which can change the cache: use it
    // only for the same negotiation.
    let Some(cache) = &mut rt.vm.collator_cache else {
        return Ok(Rc::new(Collator::new(settings)));
    };
    let collator = match &cache.collator {
        Some((collator, _)) if collator.settings == settings => collator.clone(),
        _ => Rc::new(Collator::new(settings)),
    };
    if Rc::ptr_eq(&cache.negotiated, &negotiated) {
        cache.collator = Some((collator.clone(), options.is_undefined()));
    }
    Ok(collator)
}

/// `String.prototype.localeCompare` with locales or options (§19.1.1).
pub(super) fn locale_compare(
    rt: &mut Runtime,
    call: &NativeCall,
    left: Gc<JsString>,
    right: Gc<JsString>,
) -> VmResult<NativeReturn> {
    let site = "String.prototype.localeCompare";
    let (locales, options) = (rt.arg(call, 1), rt.arg(call, 2));
    let collator = cached_collator(rt, locales, options, site)?;
    let order = compare_strings(rt, &collator, left, right)?;
    Ok(NativeReturn::Value(Value::Int(order)))
}
