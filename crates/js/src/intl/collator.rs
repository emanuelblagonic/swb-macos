//! The comparison of `Intl.Collator` (ECMA-402 §10.3.3.2 `CompareStrings`,
//! <https://tc39.es/ecma402/#sec-collator-comparestrings>) with the
//! collation data of CLDR in `icu_collator` (ADR 0166).

use std::cmp::Ordering;
use std::rc::Rc;

use icu_collator::CollatorBorrowed;
use icu_collator::options::{AlternateHandling, CaseLevel, CollatorOptions, MaxVariable, Strength};
use icu_locale::Locale;
use swb_js_text::Str16;

use super::collator_long::{self, SHORT};
use super::tags::Negotiated;

/// `sensitivity`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Sensitivity {
    /// `"base"`: only different letters.
    Base,
    /// `"accent"`: letters and accents.
    Accent,
    /// `"case"`: letters and their case.
    Case,
    /// `"variant"`: letters, accents, case and other differences.
    Variant,
}

/// The values of the options and the locale (`resolvedOptions`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Settings {
    /// The reported locale, with the keywords that were used.
    pub(crate) locale: String,
    /// The locale that was found, without keywords.
    pub(crate) found: String,
    /// Whether `usage` is `"search"`.
    pub(crate) search: bool,
    /// `sensitivity`.
    pub(crate) sensitivity: Sensitivity,
    /// `ignorePunctuation`.
    pub(crate) ignore_punctuation: bool,
    /// `collation`; `"default"` for the usual order of the locale.
    pub(crate) collation: String,
    /// `numeric`.
    pub(crate) numeric: bool,
    /// `caseFirst`.
    pub(crate) case_first: String,
}

/// A collator.
#[derive(Debug)]
pub(crate) struct Collator {
    /// The settings.
    pub(crate) settings: Settings,
    /// The comparison; `None` if there is no data (then the code units
    /// are compared).
    rules: Option<CollatorBorrowed<'static>>,
}

/// The collator of the last call of `localeCompare` with arguments: a sort
/// compares many texts with the same ones, and a collator is not cheap to
/// make.
#[derive(Debug)]
pub(crate) struct CollatorCache {
    /// The text of the argument `locales`; `None` is `undefined`.
    pub(crate) locales: Option<String>,
    /// The result of the negotiation for it.
    pub(crate) negotiated: Rc<Negotiated>,
    /// The collator, and whether the argument `options` was `undefined`.
    pub(crate) collator: Option<(Rc<Collator>, bool)>,
}

/// The code units after the equal prefix that are compared at most: the
/// crate cannot stop in the middle of a comparison. Chromium has no limit;
/// texts that are equal for more than a million units after an accent or a
/// letter of another case see it.
const LONG: usize = 1 << 20;

/// The work of the comparison of a code unit, in units of a scan (measured:
/// 10 to 25 ns and 1 ns).
const COMPARE_COST: usize = 16;

impl Collator {
    /// The collator for the settings.
    pub(crate) fn new(settings: Settings) -> Collator {
        let language = settings.found.as_str();
        // `icu_collator` has no data for the usage `search`. In CLDR the
        // German one is the order of the telephone book, the Chinese one
        // is the root order, and the others are close to the usual order.
        let (language, collation) = match settings.collation.as_str() {
            _ if settings.search && language.starts_with("zh") => ("und", String::new()),
            _ if settings.search && language.starts_with("de") => {
                (language, "-co-phonebk".to_owned())
            }
            "default" => (language, String::new()),
            name => (language, format!("-co-{name}")),
        };
        let tag = format!(
            "{language}-u{collation}-kf-{}-kn-{}",
            settings.case_first, settings.numeric
        );
        let mut options = CollatorOptions::default();
        options.strength = Some(match settings.sensitivity {
            Sensitivity::Base | Sensitivity::Case => Strength::Primary,
            Sensitivity::Accent => Strength::Secondary,
            Sensitivity::Variant => Strength::Tertiary,
        });
        options.case_level = Some(match settings.sensitivity {
            Sensitivity::Case => CaseLevel::On,
            _ => CaseLevel::Off,
        });
        options.alternate_handling = Some(if settings.ignore_punctuation {
            AlternateHandling::Shifted
        } else {
            AlternateHandling::NonIgnorable
        });
        options.max_variable = Some(MaxVariable::Punctuation);
        let rules = Locale::try_from_str(&tag)
            .ok()
            .and_then(|locale| CollatorBorrowed::try_new(locale.into(), options).ok());
        Collator { settings, rules }
    }

    /// The order of two texts. `charge` gets the work before it is done, in
    /// code units of a scan, and can stop the comparison.
    pub(crate) fn compare<E>(
        &self,
        left: Str16<'_>,
        right: Str16<'_>,
        charge: &mut impl FnMut(usize) -> Result<(), E>,
    ) -> Result<Ordering, E> {
        if left.len().max(right.len()) <= SHORT {
            charge((left.len() + right.len()) * COMPARE_COST / 4)?;
            return Ok(self.compare_short(left, right));
        }
        let common = left.len().min(right.len());
        let mut at = 0;
        while at < common {
            let end = (at + LONG).min(common);
            // `starts` reads the prefix again in the worst case.
            charge((end - at) / 4)?;
            let same = collator_long::same_units(left, right, at, end);
            charge(same * 2)?;
            at += same;
            if at < end {
                break;
            }
        }
        if at == left.len() && at == right.len() {
            return Ok(Ordering::Equal);
        }
        let numeric = self.settings.numeric;
        let (left_start, right_start) = collator_long::starts(left, right, at, numeric);
        let (Some(left), Some(right)) = (
            left.slice(left_start, left.len()),
            right.slice(right_start, right.len()),
        ) else {
            return Ok(left.units().cmp(right.units()));
        };
        self.compare_rest(left, right, charge)
    }

    /// [`Collator::compare`] after the equal prefix.
    fn compare_rest<E>(
        &self,
        left: Str16<'_>,
        right: Str16<'_>,
        charge: &mut impl FnMut(usize) -> Result<(), E>,
    ) -> Result<Ordering, E> {
        if left.len().max(right.len()) > 4 * SHORT {
            charge(4 * SHORT * COMPARE_COST)?;
            let compare = |left: Str16<'_>, right: Str16<'_>| self.compare_short(left, right);
            if let Some(order) =
                collator_long::decided(left, right, self.settings.numeric, &compare)
            {
                return Ok(order);
            }
        }
        let cut = |text: Str16<'_>| text.len().min(LONG);
        let (left_end, right_end) = (cut(left), cut(right));
        charge((left_end + right_end) * COMPARE_COST)?;
        let (Some(left_part), Some(right_part)) =
            (left.slice(0, left_end), right.slice(0, right_end))
        else {
            return Ok(left.units().cmp(right.units()));
        };
        let (left_part, right_part) = (
            collator_long::thin(left_part),
            collator_long::thin(right_part),
        );
        let order = self.compare_short(Str16::Wide(&left_part), Str16::Wide(&right_part));
        if left_end == left.len() && right_end == right.len() {
            return Ok(order);
        }
        Ok(order.then(left.len().cmp(&right.len())))
    }

    /// The order of two texts as the crate gives it.
    fn compare_short(&self, left: Str16<'_>, right: Str16<'_>) -> Ordering {
        let Some(rules) = &self.rules else {
            return left.units().cmp(right.units());
        };
        match (left, right) {
            (Str16::Latin1(left), Str16::Latin1(right)) => rules.compare_latin1(left, right),
            (Str16::Latin1(left), Str16::Wide(right)) => rules.compare_latin1_utf16(left, right),
            (Str16::Wide(left), Str16::Latin1(right)) => {
                rules.compare_latin1_utf16(right, left).reverse()
            }
            (Str16::Wide(left), Str16::Wide(right)) => rules.compare_utf16(left, right),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use swb_js_text::String16;

    fn settings(found: &str) -> Settings {
        Settings {
            locale: found.to_owned(),
            found: found.to_owned(),
            search: false,
            sensitivity: Sensitivity::Variant,
            ignore_punctuation: false,
            collation: "default".to_owned(),
            numeric: false,
            case_first: "false".to_owned(),
        }
    }

    fn order(collator: &Collator, left: &str, right: &str) -> Ordering {
        let units = |text: &str| String16::from_units(&text.encode_utf16().collect::<Vec<_>>());
        let (left, right) = (units(left), units(right));
        collator
            .compare(left.as_str16(), right.as_str16(), &mut |_| Ok::<(), ()>(()))
            .unwrap()
    }

    #[test]
    fn languages() {
        let croatian = Collator::new(settings("hr"));
        assert_eq!(order(&croatian, "ljubav", "luk"), Ordering::Greater);
        assert_eq!(order(&croatian, "dan", "džep"), Ordering::Less);
        let english = Collator::new(settings("en"));
        assert_eq!(order(&english, "ljubav", "luk"), Ordering::Less);
        let swedish = Collator::new(settings("sv"));
        assert_eq!(order(&swedish, "ä", "z"), Ordering::Greater);
    }

    #[test]
    fn options() {
        let mut base = settings("en");
        base.sensitivity = Sensitivity::Base;
        assert_eq!(order(&Collator::new(base), "a", "Á"), Ordering::Equal);
        let mut case = settings("en");
        case.sensitivity = Sensitivity::Case;
        let case = Collator::new(case);
        assert_eq!(order(&case, "a", "á"), Ordering::Equal);
        assert_eq!(order(&case, "a", "A"), Ordering::Less);
        let mut numeric = settings("en");
        numeric.numeric = true;
        let numeric = Collator::new(numeric);
        assert_eq!(order(&numeric, "a10", "a9"), Ordering::Greater);
        let mut upper = settings("en");
        upper.case_first = "upper".to_owned();
        assert_eq!(order(&Collator::new(upper), "a", "A"), Ordering::Greater);
        let mut shifted = settings("en");
        shifted.ignore_punctuation = true;
        assert_eq!(
            order(&Collator::new(shifted), "a-b!", "ab"),
            Ordering::Equal
        );
    }

    /// A generator of numbers for the texts below (xorshift).
    struct Random(u32);

    impl Random {
        fn below(&mut self, end: usize) -> usize {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 17;
            self.0 ^= self.0 << 5;
            self.0 as usize % end
        }

        fn text(&mut self, parts: &[&str], count: usize) -> String {
            (0..count).map(|_| parts[self.below(parts.len())]).collect()
        }
    }

    /// The bounds of long texts do not change the order: the result is the
    /// one of the crate for the whole texts.
    #[test]
    fn long_texts_have_the_order_of_the_crate() {
        let parts = [
            "a",
            "a",
            "A",
            "l",
            "j",
            "n",
            "d",
            "ž",
            "z\u{30c}",
            "\u{301}",
            "\u{323}",
            "0",
            "0",
            "0",
            "1",
            "9",
            " ",
            "-",
            ",",
            "ch",
            "å",
            "เ",
            "ก",
            "ー",
            "カ",
            "か",
            "\u{3099}",
            "\u{ad}",
            "\u{1f600}",
            "한",
            "東",
            "l·",
            "க\u{bcd}",
            "٣",
        ];
        let mut random = Random(2_463_534_242);
        for tag in [
            "en", "hr", "da", "cy", "hu", "ja", "th", "fr-CA", "zh", "ko", "ta", "lt", "ru",
        ] {
            for (numeric, shifted, base) in [
                (false, false, false),
                (true, false, false),
                (false, true, false),
                (true, true, true),
            ] {
                let mut options = settings(tag);
                options.numeric = numeric;
                options.ignore_punctuation = shifted;
                if base {
                    options.sensitivity = Sensitivity::Base;
                }
                let collator = Collator::new(options);
                for round in 0..100 {
                    // A few letters give runs, many give mixed texts.
                    let first = random.below(parts.len());
                    let last = parts.len().min(first + 1 + random.below(parts.len()));
                    let some = &parts[first..last];
                    let length = 1 + random.below(700);
                    let prefix = random.text(some, length);
                    let (short, long) = (random.below(6), random.below(900));
                    let end = random.text(some, long);
                    let mut texts = [
                        prefix.clone() + &random.text(some, short) + &end,
                        prefix + &random.text(&parts, short) + &end,
                    ];
                    if round % 4 == 0 {
                        texts[0].push_str(&random.text(&parts, 3));
                    }
                    let [left, right] = &texts;
                    let units = |text: &str| -> Vec<u16> { text.encode_utf16().collect() };
                    let (a, b) = (units(left), units(right));
                    let expected = collator.compare_short(Str16::Wide(&a), Str16::Wide(&b));
                    assert_eq!(
                        order(&collator, left, right),
                        expected,
                        "{tag} {numeric} {shifted} {left:?} {right:?}"
                    );
                }
            }
        }
    }

    #[test]
    fn long_numbers() {
        let mut numeric = settings("en");
        numeric.numeric = true;
        let collator = Collator::new(numeric);
        for (left, right) in [
            ("0".repeat(5000), "0".repeat(4000)),
            ("0".repeat(5000), "0".repeat(4000) + "1"),
            ("1".to_owned() + &"0".repeat(200), "9".repeat(199)),
            ("1".repeat(300) + "2", "1".repeat(300) + "12"),
            ("1".repeat(254), "1".repeat(254) + "0"),
            ("1".repeat(254) + "00", "1".repeat(254) + "0"),
            ("1".repeat(508) + "5", "1".repeat(508) + "a"),
            ("7".repeat(700) + "x", "7".repeat(701) + "x"),
        ] {
            let units = |text: &str| -> Vec<u16> { text.encode_utf16().collect() };
            let (a, b) = (units(&left), units(&right));
            let expected = collator.compare_short(Str16::Wide(&a), Str16::Wide(&b));
            assert_eq!(order(&collator, &left, &right), expected, "{left} {right}");
        }
    }

    /// The work of the comparison grows with the length, not with its
    /// square: the crate takes 16 s for the first pair.
    #[test]
    fn work_of_long_texts() {
        let mut numeric = settings("da");
        numeric.numeric = true;
        let collator = Collator::new(numeric);
        let count = 200_000;
        let marks = "\u{301}".repeat(count);
        for (left, right) in [
            ("a\u{301}".repeat(count), "x"),
            (marks.clone(), "x"),
            (format!("a{marks}"), "\u{300}"),
            ("\u{301}\u{323}".repeat(count), "\u{300}x"),
            ("0".repeat(count), "1"),
            ("1".repeat(count), "2"),
            ("a".repeat(count), "a"),
            ("เ".repeat(count), "ก"),
            ("ー".repeat(count), "ー"),
        ] {
            let start = std::time::Instant::now();
            let longer = format!("{left}{right}");
            // Without an equal prefix too: `e` and `E` differ at the end.
            for (left, right) in [
                (left.clone(), longer.clone()),
                (format!("e{left}"), format!("E{left}")),
                (format!("a\u{300}{left}"), format!("a\u{301}{left}")),
            ] {
                // Equal if the difference is in the marks that are dropped.
                let found = order(&collator, &left, &right);
                assert_eq!(found, order(&collator, &right, &left).reverse());
            }
            let name: String = longer.chars().take(3).collect();
            let elapsed = start.elapsed();
            assert!(elapsed.as_secs() < 5, "{name}: {elapsed:?}");
        }
    }

    #[test]
    fn long_texts_are_cut_at_the_first_difference() {
        let collator = Collator::new(settings("en"));
        let long = "x".repeat(LONG + 10);
        assert_eq!(
            order(&collator, &format!("{long}a"), &format!("{long}b")),
            Ordering::Less
        );
        assert_eq!(order(&collator, &long, &long), Ordering::Equal);
        assert_eq!(
            order(&collator, &format!("{long}a"), &long),
            Ordering::Greater
        );
        assert_eq!(order(&collator, "y", &long), Ordering::Greater);
    }
}
