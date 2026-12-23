//! `Intl.DisplayNames` without the object plumbing (ECMA-402 §12,
//! <https://tc39.es/ecma402/#intl-displaynames-objects>; UTS #35 part 2,
//! "Display Name Elements"): the names of languages, regions, scripts,
//! currencies, calendars and date fields in the pack (ADR 0066).

use icu_locale::LanguageIdentifier;

use super::cldr::{Locale, Section};
use super::regions;
use super::tags;

/// `type`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum NameType {
    /// `"language"`.
    Language,
    /// `"region"`.
    Region,
    /// `"script"`.
    Script,
    /// `"currency"`.
    Currency,
    /// `"calendar"`.
    Calendar,
    /// `"dateTimeField"`.
    DateTimeField,
}

impl NameType {
    /// The names of the options, in the order of the variants.
    pub(crate) const NAMES: [&'static str; 6] = [
        "language",
        "region",
        "script",
        "currency",
        "calendar",
        "dateTimeField",
    ];

    /// The type with a name of [`NameType::NAMES`].
    pub(crate) fn from_name(name: &str) -> Option<NameType> {
        Some(match name {
            "language" => NameType::Language,
            "region" => NameType::Region,
            "script" => NameType::Script,
            "currency" => NameType::Currency,
            "calendar" => NameType::Calendar,
            "dateTimeField" => NameType::DateTimeField,
            _ => return None,
        })
    }
}

/// `Intl.DisplayNames`.
#[derive(Debug)]
pub(crate) struct DisplayNames {
    /// The locale of `resolvedOptions`.
    pub(crate) locale: String,
    /// The data.
    pub(crate) data: &'static Locale,
    /// `type`.
    pub(crate) kind: NameType,
    /// `style`: `long`, `short` or `narrow`.
    pub(crate) style: &'static str,
    /// Whether `fallback` is `"code"`.
    pub(crate) code: bool,
    /// Whether `languageDisplay` is `"dialect"`.
    pub(crate) dialect: bool,
}

/// The code is not of the form that the type needs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct InvalidCode;

/// The fields of a date in the options and in the pack.
const FIELDS: [(&str, &str); 12] = [
    ("era", "era"),
    ("year", "year"),
    ("quarter", "quarter"),
    ("month", "month"),
    ("weekOfYear", "week"),
    ("weekday", "weekday"),
    ("day", "day"),
    ("dayPeriod", "dayperiod"),
    ("hour", "hour"),
    ("minute", "minute"),
    ("second", "second"),
    ("timeZoneName", "zone"),
];

impl DisplayNames {
    /// The name of a code (`Intl.DisplayNames.prototype.of`, §12.3.3);
    /// `None` if the data has none and `fallback` is `"none"`.
    pub(crate) fn of(&self, code: &str) -> Result<Option<String>, InvalidCode> {
        let letters = |text: &str| text.bytes().all(|b| b.is_ascii_alphabetic());
        let (name, shown) = match self.kind {
            NameType::Language => {
                let id = language_id(code).ok_or(InvalidCode)?;
                return Ok(self.language(&id));
            }
            NameType::Region => {
                let digits = code.len() == 3 && code.bytes().all(|b| b.is_ascii_digit());
                if !(digits || code.len() == 2 && letters(code)) {
                    return Err(InvalidCode);
                }
                // Chromium 159 has no names for the other groups of regions.
                let known = !digits || code == "419";
                (self.region(code).filter(|_| known), code.to_owned())
            }
            NameType::Script => {
                if code.len() != 4 || !letters(code) {
                    return Err(InvalidCode);
                }
                (self.styled("s.", code), code.to_owned())
            }
            NameType::Currency => {
                if code.len() != 3 || !letters(code) {
                    return Err(InvalidCode);
                }
                let code = code.to_ascii_uppercase();
                let known = regions::supported_values("currency")
                    .is_some_and(|mut known| known.any(|listed| listed == code));
                let fields = self.data.fields::<3>(Section::Currencies, &code);
                (
                    fields.map(|fields| fields[2]).filter(|_| known),
                    code.clone(),
                )
            }
            NameType::Calendar => {
                let part = |part: &str| {
                    (3..=8).contains(&part.len()) && part.bytes().all(|b| b.is_ascii_alphanumeric())
                };
                if !code.split('-').all(part) {
                    return Err(InvalidCode);
                }
                let key = format!("c.{code}");
                (self.data.get(Section::Names, &key), code.to_owned())
            }
            NameType::DateTimeField => {
                let field = FIELDS.iter().find(|(name, _)| *name == code);
                let (_, field) = field.ok_or(InvalidCode)?;
                let width = self.style.get(..1).unwrap_or("l");
                let key = format!("field.{width}.{field}");
                (self.data.get(Section::Dates, &key), code.to_owned())
            }
        };
        Ok(match name {
            Some(name) if !name.is_empty() => Some(name.to_owned()),
            _ => self.code.then_some(shown),
        })
    }

    /// The name of a code, in the short form if the style asks for it and
    /// the data has one.
    fn styled(&self, kind: &str, code: &str) -> Option<&'static str> {
        let get = |key: String| self.data.get(Section::Names, &key);
        let short = (self.style != "long").then(|| get(format!("{kind}{code}-alt-short")));
        short.flatten().or_else(|| get(format!("{kind}{code}")))
    }

    /// The name of a region; an old code has the name of its successor.
    fn region(&self, code: &str) -> Option<&'static str> {
        self.styled("t.", code).or_else(|| {
            let locale = tags::parse(&format!("und-{code}")).ok()?;
            let region = locale.id.region?;
            // The canonical form has capital letters: `us` has no name.
            let is_other = !region.as_str().eq_ignore_ascii_case(code);
            is_other.then(|| self.styled("t.", region.as_str()))?
        })
    }

    /// The name of a language identifier: a dialect has a name of its own
    /// (`American English`); else the language with the rest in
    /// parentheses (UTS #35 part 2, "Locale Display Name Algorithm").
    fn language(&self, id: &LanguageIdentifier) -> Option<String> {
        let tag = LanguageIdentifier {
            variants: icu_locale::subtags::Variants::new(),
            ..id.clone()
        }
        .to_string();
        if id.is_unknown() && id.variants.is_empty() {
            // Chromium 159 has this in all locales.
            return Some("root".to_owned());
        }
        let is_plain = id.script.is_none() && id.region.is_none();
        let mut complete = true;
        let dialect = (self.dialect || is_plain)
            .then(|| self.styled("l.", &tag))
            .flatten();
        let mut rest: Vec<String> = Vec::new();
        let name = if let Some(name) = dialect {
            name.to_owned()
        } else {
            let language = id.language.as_str();
            let name = self.styled("l.", language);
            complete = name.is_some() && language != "und";
            if let Some(script) = id.script {
                let name = self.styled("s.", script.as_str());
                complete &= name.is_some();
                rest.push(name.unwrap_or(script.as_str()).to_owned());
            }
            if let Some(region) = id.region {
                let name = self.region(region.as_str());
                complete &= name.is_some();
                rest.push(name.unwrap_or(region.as_str()).to_owned());
            }
            name.unwrap_or(language).to_owned()
        };
        for variant in id.variants.iter() {
            rest.push(variant.as_str().to_ascii_uppercase());
        }
        if !complete && !self.code {
            return None;
        }
        if rest.is_empty() {
            return Some(name);
        }
        let pattern = self.data.get(Section::Names, "p.locale");
        let pattern = pattern.unwrap_or("{0} ({1}, {2})");
        let (open, after) = pattern.split_once("{1}").unwrap_or(("{0} (", ", {2})"));
        let (between, close) = after.split_once("{2}").unwrap_or((", ", ")"));
        let rest = rest.join(between);
        Some(format!("{}{rest}{close}", open.replace("{0}", &name)))
    }
}

/// The canonical form of a language identifier without extensions.
fn language_id(code: &str) -> Option<LanguageIdentifier> {
    let singleton = code.split('-').any(|part| part.len() == 1);
    if singleton || code.contains('_') || code.eq_ignore_ascii_case("root") {
        return None;
    }
    // `tags::parse` first: it has the limit of the length.
    let mut id = tags::parse(code).ok()?.id;
    // Not the `-u-va-posix` of the canonical locale.
    id.variants = LanguageIdentifier::try_from_str(code).ok()?.variants;
    Some(id)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::intl::cldr;

    fn of(tag: &str, kind: NameType, dialect: bool, code: &str) -> String {
        let names = DisplayNames {
            locale: tag.to_owned(),
            data: cldr::find(tag).unwrap(),
            kind,
            style: "long",
            code: true,
            dialect,
        };
        names.of(code).unwrap().unwrap()
    }

    #[test]
    fn names_of_codes() {
        use NameType::{Language, Region};
        assert_eq!(of("hr", Region, true, "HR"), "Hrvatska");
        assert_eq!(of("en", Region, true, "XX"), "XX");
        assert_eq!(of("en", Region, true, "SU"), "Russia");
        assert_eq!(of("en", Language, true, "en-US"), "American English");
        let standard = of("en", Language, false, "en-US");
        assert_eq!(standard, "English (United States)");
        let serbian = of("hr", Language, true, "sr-Latn-RS");
        assert_eq!(serbian, "srpski (latinica, Srbija)");
        let catalan = of("en", Language, true, "ca-valencia");
        assert_eq!(catalan, "Catalan (VALENCIA)");
    }
}
