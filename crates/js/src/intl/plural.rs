//! `Intl.PluralRules` without the object plumbing (ECMA-402 §17,
//! <https://tc39.es/ecma402/#pluralrules-objects>): the rules of CLDR in
//! `icu_plurals` (ADR 0166) on the rounded digits.

use std::cell::RefCell;
use std::collections::HashMap;

use icu_locale::LanguageIdentifier;
use icu_plurals::{
    PluralCategory, PluralRuleType, PluralRules as Rules, PluralRulesOptions, PluralRulesWithRanges,
};

use super::digits::{DigitOptions, Rounded};
use super::number::{Decimal, Number};

/// `Intl.PluralRules`.
#[derive(Debug)]
pub(crate) struct PluralRules {
    /// The locale of `resolvedOptions`.
    pub(crate) locale: String,
    /// Whether `type` is `"ordinal"`.
    pub(crate) ordinal: bool,
    /// `notation`: `"standard"`, `"compact"`, …
    pub(crate) notation: String,
    /// `compactDisplay`.
    pub(crate) compact_display: String,
    /// The digit options.
    pub(crate) digits: DigitOptions,
    /// The rules; `None` without data (then every number is `other`).
    rules: Option<PluralRulesWithRanges<Rules>>,
}

/// The names of the categories in the order that Chromium reports.
pub(crate) const CATEGORIES: [&str; 6] = ["zero", "one", "two", "few", "many", "other"];

/// The name of a category.
pub(crate) fn name(category: PluralCategory) -> &'static str {
    match category {
        PluralCategory::Zero => "zero",
        PluralCategory::One => "one",
        PluralCategory::Two => "two",
        PluralCategory::Few => "few",
        PluralCategory::Many => "many",
        PluralCategory::Other => "other",
    }
}

type RangeRules = PluralRulesWithRanges<Rules>;

/// Calls `f` with the cardinal rules of a language. The rules are kept: a
/// format of numbers needs them for each number.
fn with_cardinal<T>(tag: &str, f: impl FnOnce(&RangeRules) -> T) -> Option<T> {
    thread_local! {
        static RULES: RefCell<HashMap<String, Option<RangeRules>>> = RefCell::default();
    }
    // The rules depend on the language only, except in Portugal.
    let key = match tag {
        "pt-PT" => tag,
        _ => tag.split('-').next().unwrap_or(tag),
    };
    RULES.with_borrow_mut(|cache| {
        if !cache.contains_key(key) {
            let language =
                LanguageIdentifier::try_from_str(key).unwrap_or(LanguageIdentifier::UNKNOWN);
            let options = PluralRulesOptions::default().with_type(PluralRuleType::Cardinal);
            let rules = PluralRulesWithRanges::try_new(language.into(), options).ok();
            cache.insert(key.to_owned(), rules);
        }
        cache.get(key)?.as_ref().map(f)
    })
}

/// The cardinal category of a shown number; `power` is the exponent of the
/// compact notation.
pub(crate) fn category(tag: &str, rounded: &Rounded, power: u8) -> PluralCategory {
    let operands = rounded.plural_operands(power);
    with_cardinal(tag, |rules| rules.rules().category_for(operands))
        .unwrap_or(PluralCategory::Other)
}

/// The category of a range from the categories of its ends.
pub(crate) fn range_category(
    tag: &str,
    start: PluralCategory,
    end: PluralCategory,
) -> PluralCategory {
    with_cardinal(tag, |rules| rules.resolve_range(start, end)).unwrap_or(end)
}

/// The exponent below which numbers have the same category.
const LEAST_EXPONENT: i32 = -200;

impl PluralRules {
    /// The rules of a locale.
    pub(crate) fn new(
        locale: String,
        language: &LanguageIdentifier,
        ordinal: bool,
        digits: DigitOptions,
    ) -> PluralRules {
        let kind = if ordinal {
            PluralRuleType::Ordinal
        } else {
            PluralRuleType::Cardinal
        };
        let options = PluralRulesOptions::default().with_type(kind);
        PluralRules {
            locale,
            ordinal,
            notation: "standard".to_owned(),
            compact_display: "short".to_owned(),
            digits,
            rules: PluralRulesWithRanges::try_new(language.into(), options).ok(),
        }
    }

    /// The names of the categories that the rules use.
    pub(crate) fn categories(&self) -> Vec<&'static str> {
        let Some(rules) = &self.rules else {
            return vec!["other"];
        };
        let used: Vec<&str> = rules.rules().categories().map(name).collect();
        CATEGORIES
            .into_iter()
            .filter(|name| used.contains(name))
            .collect()
    }

    /// The category of a number (`ResolvePlural`, §17.5.2).
    fn category(&self, number: &Number) -> PluralCategory {
        let (Some(rules), Number::Finite(value)) = (&self.rules, number) else {
            return PluralCategory::Other;
        };
        // The zeros after the point of a tiny number are not written out:
        // beyond the 100 places of the options their number does not matter.
        let value = &Decimal {
            exponent: value.exponent.max(LEAST_EXPONENT),
            ..value.clone()
        };
        let (rounded, exponent) = match self.notation.as_str() {
            "compact" => self.compact(value),
            _ => (self.digits.round(value), 0),
        };
        rules
            .rules()
            .category_for(rounded.plural_operands(exponent))
    }

    /// The digits and the exponent of a compact number: the plural rules
    /// see `1.2M` as 1.2 with the exponent 6.
    fn compact(&self, value: &Decimal) -> (Rounded, u8) {
        let mut exponent = (value.exponent - 1).div_euclid(3).clamp(0, 5) * 3;
        loop {
            let mut scaled = value.clone();
            scaled.exponent -= exponent;
            let rounded = self.digits.round(&scaled);
            if rounded.integer.len() > 3 && exponent < 15 {
                exponent += 3;
                continue;
            }
            return (rounded, exponent as u8);
        }
    }

    /// The name of the category of a number.
    pub(crate) fn select(&self, number: &Number) -> &'static str {
        name(self.category(number))
    }

    /// The name of the category of a range (`ResolvePluralRange`, §17.5.4).
    pub(crate) fn select_range(&self, start: &Number, end: &Number) -> &'static str {
        let (start, end) = (self.category(start), self.category(end));
        name(match &self.rules {
            Some(rules) => rules.resolve_range(start, end),
            None => PluralCategory::Other,
        })
    }
}
