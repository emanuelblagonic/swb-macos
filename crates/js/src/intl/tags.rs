//! Canonical language tags and the negotiation of the constructors that
//! have the data of all locales (ADR 0166): `Intl.Segmenter`, `Locale`,
//! `Collator`, `PluralRules`, `ListFormat` and `DisplayNames`, and on macOS
//! `NumberFormat`, `DateTimeFormat`, `RelativeTimeFormat` and
//! `DurationFormat` too (`locale::resolve`; elsewhere these four have
//! English only).
//!
//! The aliases, the likely subtags and the direction of the text come from
//! `icu_locale`. `available.txt` lists the locales that each constructor of
//! Chromium 159 resolves to themselves (measured with
//! `resolvedOptions().locale`): a tag and a letter for each group of
//! constructors ([`Service`]).

use std::collections::HashMap;
use std::fmt::Write as _;
use std::sync::LazyLock;

use icu_locale::extensions::unicode::{Key, Value};
use icu_locale::subtags::Variants;
use icu_locale::{LanguageIdentifier, Locale, LocaleCanonicalizer, LocaleExpander};

use super::locale::{self, DEFAULT_TAG, InvalidTag};

/// The constructors that have the same list of locales.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Service {
    /// `NumberFormat`, `DateTimeFormat`, `RelativeTimeFormat`,
    /// `DisplayNames` and `DurationFormat`.
    Formats,
    /// `Collator`.
    Collator,
    /// `PluralRules`.
    PluralRules,
    /// `ListFormat`.
    ListFormat,
    /// `Segmenter`.
    Segmenter,
}

impl Service {
    /// The letter in `available.txt`.
    fn letter(self) -> char {
        match self {
            Service::Formats => 'n',
            Service::Collator => 'c',
            Service::PluralRules => 'p',
            Service::ListFormat => 'l',
            Service::Segmenter => 's',
        }
    }
}

/// The letters of each tag of `available.txt`.
static AVAILABLE: LazyLock<HashMap<&'static str, &'static str>> = LazyLock::new(|| {
    include_str!("available.txt")
        .lines()
        .filter_map(|line| line.split_once(' '))
        .collect()
});

/// The most bytes of the language, the script, the region and the variants
/// of a tag (measured in Chromium 159).
pub(crate) const MAX_LANGUAGE: usize = 182;

/// The most subtags after a singleton or a key: the parsers of ICU4X need
/// time in proportion to the square of their number.
const MAX_LIST: usize = 1000;

/// The bytes that the keywords and variants of a locale take on the heap,
/// at most: a subtag takes 8 bytes and has 3 characters or more, with the
/// hyphen.
pub(crate) fn heap_size(locale: &Locale) -> usize {
    struct Length(usize);
    impl std::fmt::Write for Length {
        fn write_str(&mut self, text: &str) -> std::fmt::Result {
            self.0 += text.len();
            Ok(())
        }
    }
    let mut length = Length(0);
    // `Length` never fails, and what is counted before an error is right.
    let _ = write!(length, "{locale}");
    length.0 * 3
}

/// Whether a tag has more subtags in one list than the parser should sort:
/// its time grows with the square of their number. Chromium 159 has the
/// first limit (measured), and is slow for lists of 100,000 attributes.
fn is_too_long(tag: &str) -> bool {
    let (mut bytes, mut list) = (0, 0);
    let mut extension = false;
    for subtag in tag.split('-') {
        match subtag.len() {
            // Private use: the subtags keep their order.
            1 if subtag.eq_ignore_ascii_case("x") => return false,
            1 => (extension, list) = (true, 0),
            2 => list = 0,
            _ => list += 1,
        }
        bytes += subtag.len() + 1;
        if list > MAX_LIST || !extension && bytes > MAX_LANGUAGE + 1 {
            return true;
        }
    }
    false
}

/// The canonical locale of a tag (`CanonicalizeUnicodeLocaleId`, ECMA-402
/// §6.2.1): the structure is checked as [`locale::canonicalize`] does, then
/// the aliases of UTS #35 are replaced (`iw` gives `he`).
pub(crate) fn parse(tag: &str) -> Result<Locale, InvalidTag> {
    if is_too_long(tag) {
        return Err(InvalidTag { lowercase: false });
    }
    let checked = locale::canonical_case(tag)?;
    let mut parsed = Locale::try_from_str(&checked).map_err(|_| InvalidTag { lowercase: false })?;
    canonicalize(&mut parsed);
    Ok(parsed)
}

/// The aliases of keyword values that `icu_locale` does not replace (UTS #35
/// annex C, `alias` in the BCP 47 data of CLDR; each measured in Chromium
/// 159): key, alias, value.
const VALUE_ALIASES: [(&str, &str, &str); 8] = [
    ("ca", "ethiopic-amete-alem", "ethioaa"),
    ("ca", "islamicc", "islamic-civil"),
    ("ks", "primary", "level1"),
    ("ks", "secondary", "level2"),
    ("ks", "tertiary", "level3"),
    ("ks", "quaternary", "level4"),
    ("ks", "identical", "identic"),
    ("ms", "imperial", "uksystem"),
];

/// The keys whose value `yes` is an alias of `true`.
const BOOLEAN_KEYS: [&str; 6] = ["kb", "kc", "kf", "kh", "kk", "kn"];

/// Replaces the aliases of the subtags and of the keyword values.
pub(crate) fn canonicalize(locale: &mut Locale) {
    LocaleCanonicalizer::new_extended().canonicalize(locale);
    for (key, alias, value) in VALUE_ALIASES {
        if keyword(locale, key).as_deref() == Some(alias) {
            set_keyword(locale, key, value);
        }
    }
    for key in BOOLEAN_KEYS {
        if keyword(locale, key).as_deref() == Some("yes") {
            set_keyword(locale, key, "true");
        }
    }
    // The variant `posix` alone is a keyword (UTS #35 §3.2.1).
    if locale.id.variants.len() == 1 && locale.id.variants.iter().any(|v| v.as_str() == "posix") {
        locale.id.variants = Variants::default();
        if keyword(locale, "va").is_none() {
            set_keyword(locale, "va", "posix");
        }
    }
}

/// `maximize` (UTS #35 "Likely Subtags", ECMA-402 §15.3.13). For a tag
/// without a language `icu_locale` looks at the script before the region;
/// Chromium takes the language of the region if it is written in the
/// script (`und-Latn-HR` gives `hr-Latn-HR`), and `und` gives `en-Latn-US`.
pub(crate) fn maximize(id: &mut LanguageIdentifier) {
    let expander = LocaleExpander::new_extended();
    if id.language.is_unknown() && (id.script.is_none() || id.region.is_some()) {
        let mut likely = LanguageIdentifier::UNKNOWN;
        likely.region = id.region;
        expander.maximize(&mut likely);
        if likely.language.is_unknown()
            && let Ok(default) = LanguageIdentifier::try_from_str("en-Latn-US")
        {
            likely = default;
        }
        if id.script.is_none() || id.script == likely.script {
            likely.variants = id.variants.clone();
            *id = likely;
            return;
        }
    }
    expander.maximize(id);
}

/// `minimize` (UTS #35 "Likely Subtags", ECMA-402 §15.3.14).
pub(crate) fn minimize(id: &mut LanguageIdentifier) {
    maximize(id);
    LocaleExpander::new_extended().minimize(id);
}

/// The result of the negotiation.
#[derive(Clone, Debug)]
pub(crate) struct Negotiated {
    /// The locale that was found, without extensions.
    pub(crate) found: String,
    /// The locale of the request that found it, with its keywords.
    requested: Option<Locale>,
}

impl Negotiated {
    /// The value of a Unicode extension keyword of the request (`true` is
    /// the empty text).
    pub(crate) fn keyword(&self, key: &str) -> Option<String> {
        keyword(self.requested.as_ref()?, key)
    }

    /// The tag of `resolvedOptions().locale`: the found locale with the
    /// keywords that were used, in alphabetical order.
    pub(crate) fn tag_with(&self, keywords: &[(&str, &str)]) -> String {
        let mut tag = self.found.clone();
        for (index, (key, value)) in keywords.iter().enumerate() {
            tag.push_str(if index == 0 { "-u-" } else { "-" });
            tag.push_str(key);
            if !value.is_empty() {
                tag.push('-');
                tag.push_str(value);
            }
        }
        tag
    }

    /// The found locale for the crates of ICU4X.
    pub(crate) fn identifier(&self) -> LanguageIdentifier {
        LanguageIdentifier::try_from_str(&self.found).unwrap_or(LanguageIdentifier::UNKNOWN)
    }
}

/// The value of a keyword of a locale (`true` is the empty text).
pub(crate) fn keyword(locale: &Locale, key: &str) -> Option<String> {
    let key = Key::try_from_str(key).ok()?;
    let value = locale.extensions.unicode.keywords.get(&key)?;
    Some(value.to_string())
}

/// Sets a keyword of a locale; `false` if the value is not a `type` of
/// UTS #35 or has more than [`MAX_LIST`] subtags.
pub(crate) fn set_keyword(locale: &mut Locale, key: &str, value: &str) -> bool {
    if value.split('-').count() > MAX_LIST {
        return false;
    }
    let (Ok(key), Ok(value)) = (Key::try_from_str(key), Value::try_from_str(value)) else {
        return false;
    };
    locale.extensions.unicode.keywords.set(key, value);
    true
}

/// Whether a service has the data of a tag without extensions. The formats
/// also need the data of the pack, which lacks a few languages of Chromium.
fn has(service: Service, tag: &str) -> bool {
    AVAILABLE
        .get(tag)
        .is_some_and(|letters| letters.contains(service.letter()))
        && (service != Service::Formats || super::cldr::find(tag).is_some())
}

/// The most bytes of the tag of a locale with data (`sr-Cyrl-ME` has 10).
const LONGEST: usize = 24;

/// The longest prefix of a tag that the service has (`LookupMatchingLocale
/// ByPrefix`, §9.2.3).
fn lookup(service: Service, id: &LanguageIdentifier) -> Option<String> {
    let tag = id.to_string();
    let mut candidate = tag.as_str();
    loop {
        if candidate.len() <= LONGEST && has(service, candidate) {
            return Some(candidate.to_owned());
        }
        candidate = &candidate[..candidate.rfind('-')?];
    }
}

/// `ResolveLocale` (§9.2.6) for canonical locales: the first one that the
/// service has, else the default locale.
pub(crate) fn negotiate(service: Service, requested: &[Locale]) -> Negotiated {
    for locale in requested {
        if let Some(found) = lookup(service, &locale.id) {
            return Negotiated {
                found,
                requested: Some(locale.clone()),
            };
        }
    }
    let default = LanguageIdentifier::try_from_str(DEFAULT_TAG).ok();
    let found = default.and_then(|id| lookup(service, &id));
    Negotiated {
        found: found.unwrap_or_else(|| DEFAULT_TAG.to_owned()),
        requested: None,
    }
}

/// Whether the service has a locale (`FilterLocales`, §9.2.10).
pub(crate) fn is_supported(service: Service, locale: &Locale) -> bool {
    lookup(service, &locale.id).is_some()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn canonical(tag: &str) -> String {
        parse(tag).unwrap().to_string()
    }

    #[test]
    fn long_tags() {
        let variants = |count: usize| {
            let list: Vec<String> = (0..count).map(|i| format!("v{i:06}")).collect();
            format!("en-{}", list.join("-"))
        };
        // The longest one in Chromium 159.
        assert!(parse(&variants(22)).is_ok() && parse(&variants(23)).is_err());
        assert!(parse(&format!("en-x{}", "-a".repeat(5000))).is_ok());
        assert!(parse(&format!("en-u-nu{}", "-latn".repeat(5000))).is_err());
    }

    /// Values of Chromium 159.
    #[test]
    fn aliases() {
        for (tag, wanted) in [
            ("en-u-hc-h23-ca-gregory", "en-u-ca-gregory-hc-h23"),
            ("en-fonipa-1996", "en-1996-fonipa"),
            ("en-u-kn-true", "en-u-kn"),
            ("iw", "he"),
            ("eng", "en"),
            ("sr-ME", "sr-ME"),
            ("no", "no"),
            ("mo", "ro"),
            ("sh", "sr-Latn"),
            ("en-u-ca-gregory-ca-buddhist", "en-u-ca-gregory"),
            ("en-u-foo-bar-ca-islamicc", "en-u-bar-foo-ca-islamic-civil"),
            ("en-t-de-u-kn-a-bb-x-y", "en-a-bb-t-de-u-kn-x-y"),
            ("cmn", "zh"),
            ("ru-SU", "ru-RU"),
            ("hy-arevmda", "hyw"),
            ("en-us-posix", "en-US-u-va-posix"),
            ("en-u-kn-yes", "en-u-kn"),
            ("en-u-ks-primary", "en-u-ks-level1"),
        ] {
            assert_eq!(canonical(tag), wanted, "{tag}");
        }
        assert!(parse("i-klingon").is_err());
        assert!(parse("zh-cmn").is_err());
        assert!(parse("en_US").is_err());
    }

    #[test]
    fn negotiation() {
        let found = |service, tag: &str| negotiate(service, &[parse(tag).unwrap()]).found;
        assert_eq!(found(Service::Collator, "hr-HR"), "hr");
        assert_eq!(found(Service::Segmenter, "de-DE-u-ca-buddhist"), "de-DE");
        assert_eq!(found(Service::Segmenter, "sr-Latn-HR"), "sr-Latn");
        assert_eq!(found(Service::Formats, "zh-Hant-XX"), "zh-Hant");
        assert_eq!(found(Service::Formats, "sh"), "sr-Latn");
        assert_eq!(found(Service::Formats, "tl"), "fil");
        assert_eq!(found(Service::Formats, "xx"), "en-US");
        assert_eq!(found(Service::PluralRules, "xx"), "en");
        assert!(!is_supported(Service::Formats, &parse("nn").unwrap()));
    }

    #[test]
    fn likely_subtags() {
        let maximal = |tag: &str| {
            let mut id = parse(tag).unwrap().id;
            maximize(&mut id);
            id.to_string()
        };
        assert_eq!(maximal("und"), "en-Latn-US");
        assert_eq!(maximal("und-Latn-HR"), "hr-Latn-HR");
        assert_eq!(maximal("und-Cyrl"), "ru-Cyrl-RU");
        assert_eq!(maximal("zh-TW"), "zh-Hant-TW");
        assert_eq!(maximal("xx"), "xx");
        let mut id = parse("sr-Cyrl-RS").unwrap().id;
        minimize(&mut id);
        assert_eq!(id.to_string(), "sr");
    }

    #[test]
    fn keywords() {
        let locale = parse("de-u-co-phonebk-kn-kf-upper").unwrap();
        let negotiated = negotiate(Service::Collator, &[locale]);
        assert_eq!(negotiated.keyword("co").as_deref(), Some("phonebk"));
        assert_eq!(negotiated.keyword("kn").as_deref(), Some(""));
        assert_eq!(negotiated.keyword("ca"), None);
        assert_eq!(
            negotiated.tag_with(&[("co", "phonebk"), ("kn", "")]),
            "de-u-co-phonebk-kn"
        );
    }
}
