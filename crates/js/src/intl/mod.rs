//! `Intl` (ECMA-402, <https://tc39.es/ecma402/>) without the objects (ADR
//! 0027 section 10, ADR 0066). The code does not depend on the heap or the
//! interpreter; the built-in objects are in `builtins/intl*.rs`.
//!
//! - `tags`, `regions`: language tags, which locales a constructor has, and
//!   what is measured for each region; `locale`: the locale of a format.
//! - `pattern`: date-time patterns, skeletons and their matching; `digits`:
//!   the rounding of numbers.
//! - `datetime`, `range` (of dates), `number`, `relative`, `duration`,
//!   `names`: the formats of swb.
//! - `collator`, `list`, `plural`, `segment`: over the ICU4X crates.
//! - `cldr`: the pack of locale data; `info`: the tables of a locale.
//! - `data` (English; generated from CLDR 48 by `swbtools js-intl-data`)
//!   and `tables` (its types).

#[rustfmt::skip]
mod data;
pub(crate) mod cldr;
pub(crate) mod collator;
mod collator_long;
pub(crate) mod datetime;
pub(crate) mod digits;
pub(crate) mod duration;
pub(crate) mod info;
pub(crate) mod list;
pub(crate) mod locale;
pub(crate) mod names;
pub(crate) mod number;
pub(crate) mod pattern;
pub(crate) mod plural;
pub(crate) mod range;
pub(crate) mod regions;
pub(crate) mod relative;
pub(crate) mod segment;
mod tables;
pub(crate) mod tags;

use std::rc::Rc;

use crate::heap::Gc;
use crate::object::Object;
use crate::string::JsString;

/// The canonical identifier of CLDR for a time zone name in any case
/// (`US/Eastern` and `Asia/Kolkata` give `America/New_York` and
/// `Asia/Calcutta`), `None` for a name that CLDR does not have.
pub(crate) fn canonical_zone(name: &str) -> Option<&'static str> {
    if let Some((_, canonical)) = data::ZONE_CANONICAL
        .iter()
        .find(|(alias, _)| alias.eq_ignore_ascii_case(name))
    {
        return Some(canonical);
    }
    crate::date::canonical_case(name)
}

/// The format that an `Intl` object holds.
#[derive(Clone, Debug)]
pub(crate) enum IntlData {
    /// `Intl.DateTimeFormat`.
    DateTime(datetime::DateTimeFormat),
    /// `Intl.NumberFormat`.
    Number(number::NumberFormat),
    /// `Intl.RelativeTimeFormat`.
    Relative(relative::RelativeTimeFormat),
    /// `Intl.Collator`.
    Collator(Rc<collator::Collator>),
    /// `Intl.PluralRules`.
    Plural(Rc<plural::PluralRules>),
    /// `Intl.ListFormat`.
    List(Rc<list::ListFormat>),
    /// `Intl.DisplayNames`.
    Names(Rc<names::DisplayNames>),
    /// `Intl.DurationFormat`.
    Duration(Rc<duration::DurationFormat>),
    /// `Intl.Locale`.
    Locale(Rc<icu_locale::Locale>),
    /// `Intl.Segmenter`.
    Segmenter(Rc<segment::Segmenter>),
    /// The object of `Intl.Segmenter.prototype.segment` and its iterator:
    /// the segmenter, the segments found last and the index of the next
    /// segment of the iterator. The text is [`IntlObject::text`].
    Segments(Rc<segment::Segmenter>, Rc<segment::Window>),
    /// See `Segments`.
    SegmentIterator(Rc<segment::Segmenter>, Rc<segment::Window>, usize),
}

/// The payload of an `Intl` object.
#[derive(Debug)]
pub struct IntlObject {
    /// The format.
    pub(crate) data: IntlData,
    /// The bound `format` or `compare` function of a format or collator
    /// (`[[BoundFormat]]`), made at the first read of `format`.
    pub(crate) bound_format: Option<Gc<Object>>,
    /// The text of a `Segments` object or a segment iterator.
    pub(crate) text: Option<Gc<JsString>>,
}

impl IntlObject {
    /// The bytes that the payload owns, for the accounting of the heap.
    pub(crate) fn heap_size(&self) -> usize {
        let pattern = match &self.data {
            IntlData::DateTime(format) => {
                format.pattern.len() * size_of::<pattern::Token>() + format.zone_id.len()
            }
            IntlData::Segments(_, window) | IntlData::SegmentIterator(_, window, _) => {
                window.heap_size()
            }
            IntlData::Locale(locale) => tags::heap_size(locale),
            _ => 0,
        };
        size_of::<IntlObject>() + pattern
    }
}
