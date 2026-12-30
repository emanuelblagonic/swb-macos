//! `quotes` and the language marks of `quotes: auto` (CSS Generated Content 3 §3.1,
//! <https://drafts.csswg.org/css-content-3/#quotes-property>).
//!
//! The marks of `auto` follow the language of the element. The table is Chromium 148's, read
//! from its rendering of 59 language tags (`tools/probes/css-second-set-small.json`, the
//! case `quotes-lang-table`: the 30 languages of the table, `fr-CA`, `fr-CH`, `zh-Hant`,
//! `pt-PT`, tags with a singleton subtag and tags without marks of their own, each at levels
//! 0 and 1): a short list of languages has its own marks, every other tag has
//! the English ones. Only the first two levels have marks; deeper levels repeat the second.

use std::sync::Arc;

use super::QuoteKind;

/// `quotes`. Two values with the same list (the elements of one rule share it) are equal at
/// once: a list can have thousands of pairs.
#[derive(Clone, Debug, Default)]
pub enum Quotes {
    /// The marks of the language of the element ([`QuoteLang`]).
    #[default]
    Auto,
    /// No marks.
    None,
    /// The opening and closing mark of each level; deeper levels use the last pair.
    Pairs(Arc<[[Arc<str>; 2]]>),
}

impl PartialEq for Quotes {
    fn eq(&self, other: &Self) -> bool {
        match (self, other) {
            (Quotes::Auto, Quotes::Auto) | (Quotes::None, Quotes::None) => true,
            (Quotes::Pairs(a), Quotes::Pairs(b)) => Arc::ptr_eq(a, b) || a == b,
            _ => false,
        }
    }
}

/// The set of marks that `quotes: auto` gives an element: an index into the table of
/// languages. The default is the English marks.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct QuoteLang(u8);

/// The marks of one language: the opening and closing mark of the first and of the second
/// level.
type Marks = [[&'static str; 2]; 2];

const ENGLISH: Marks = [["\u{201C}", "\u{201D}"], ["\u{2018}", "\u{2019}"]];

/// The sets of marks other than English, with the primary languages that use each. The
/// index of a set plus one is its [`QuoteLang`].
const SETS: &[(Marks, &[&str])] = &[
    // 1: « ‹ › »
    (
        [["\u{AB}", "\u{BB}"], ["\u{2039}", "\u{203A}"]],
        &["am", "fa"],
    ),
    // 2: ” ’ ‘ “
    (
        [["\u{201D}", "\u{201C}"], ["\u{2019}", "\u{2018}"]],
        &["ar", "ur"],
    ),
    // 3: „ „ “ “
    (
        [["\u{201E}", "\u{201C}"], ["\u{201E}", "\u{201C}"]],
        &["bg", "lt"],
    ),
    // 4: « “ ” »
    (
        [["\u{AB}", "\u{BB}"], ["\u{201C}", "\u{201D}"]],
        &["ca", "el", "it"],
    ),
    // 5: „ ‚ ‘ “
    (
        [["\u{201E}", "\u{201C}"], ["\u{201A}", "\u{2018}"]],
        &["cs", "de", "et", "hr", "sk", "sl"],
    ),
    // 6: ” ’ ’ ”
    (
        [["\u{201D}", "\u{201D}"], ["\u{2019}", "\u{2019}"]],
        &["fi", "he", "sv"],
    ),
    // 7: « « » »
    ([["\u{AB}", "\u{BB}"], ["\u{AB}", "\u{BB}"]], &["fr"]),
    // 8: „ » « ”
    ([["\u{201E}", "\u{201D}"], ["\u{BB}", "\u{AB}"]], &["hu"]),
    // 9: 「 」 『 』
    (
        [["\u{300C}", "\u{300D}"], ["\u{300E}", "\u{300F}"]],
        &["ja"],
    ),
    // 10: « ‘ ’ »
    (
        [["\u{AB}", "\u{BB}"], ["\u{2018}", "\u{2019}"]],
        &["nb", "nn", "no"],
    ),
    // 11: ‘ ‘ ’ ’
    (
        [["\u{2018}", "\u{2019}"], ["\u{2018}", "\u{2019}"]],
        &["nl"],
    ),
    // 12: „ « » ”
    (
        [["\u{201E}", "\u{201D}"], ["\u{AB}", "\u{BB}"]],
        &["pl", "ro"],
    ),
    // 13: « „ “ »
    (
        [["\u{AB}", "\u{BB}"], ["\u{201E}", "\u{201C}"]],
        &["ru", "uk"],
    ),
    // 14: „ ’ ’ ”
    (
        [["\u{201E}", "\u{201D}"], ["\u{2019}", "\u{2019}"]],
        &["sr"],
    ),
    // 15: « ” “ » (fr-CA)
    ([["\u{AB}", "\u{BB}"], ["\u{201D}", "\u{201C}"]], &[]),
    // 16: « ‹ › » (fr-CH)
    ([["\u{AB}", "\u{BB}"], ["\u{2039}", "\u{203A}"]], &[]),
];

/// The set of `fr-CA`.
const FRENCH_CANADA: u8 = 15;
/// The set of `fr-CH`.
const FRENCH_SWISS: u8 = 16;
/// The set of `fr`.
const FRENCH: u8 = 7;
/// The set of `ja`, also the one of Traditional Chinese.
const JAPANESE: u8 = 9;

impl QuoteLang {
    /// The marks for the language tag of the `lang` attribute: its primary language, `fr-CA`
    /// and `fr-CH`, and a Traditional Chinese script. A tag with a singleton subtag
    /// (`fr-x-foo`) or no primary language has the English marks, as in Chromium 148.
    pub fn of(tag: &str) -> QuoteLang {
        let tag = tag.trim().to_ascii_lowercase();
        let mut parts = tag.split(['-', '_']);
        let primary = parts.next().unwrap_or("");
        let rest: Vec<&str> = parts.take(8).collect();
        if rest.iter().any(|p| p.len() == 1) {
            return QuoteLang(0);
        }
        let set = match primary {
            "fr" => match rest.first().copied() {
                Some("ca") => FRENCH_CANADA,
                Some("ch") => FRENCH_SWISS,
                _ => FRENCH,
            },
            "zh" if rest.contains(&"hant") => JAPANESE,
            "pt" if rest.first() == Some(&"pt") => 4,
            _ => SETS
                .iter()
                .position(|(_, languages)| languages.contains(&primary))
                .and_then(|i| u8::try_from(i + 1).ok())
                .unwrap_or(0),
        };
        QuoteLang(set)
    }

    fn marks(self) -> &'static Marks {
        usize::from(self.0)
            .checked_sub(1)
            .and_then(|i| SETS.get(i))
            .map_or(&ENGLISH, |(marks, _)| marks)
    }
}

impl Quotes {
    /// The mark for `kind` at nesting `level` (0 is the outermost) for an element of
    /// language `lang`; empty for `none` and for the kinds that only count.
    pub fn mark(&self, kind: QuoteKind, level: Option<u32>, lang: QuoteLang) -> &str {
        let side = match kind {
            QuoteKind::Open => 0,
            QuoteKind::Close => 1,
            QuoteKind::NoOpen | QuoteKind::NoClose => return "",
        };
        let Some(level) = level.map(|l| usize::try_from(l).unwrap_or(usize::MAX)) else {
            return "";
        };
        match self {
            Quotes::None => "",
            Quotes::Auto => lang.marks().get(level.min(1)).map_or("", |pair| pair[side]),
            Quotes::Pairs(pairs) => pairs
                .get(level.min(pairs.len().saturating_sub(1)))
                .map_or("", |pair| &pair[side]),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn auto(tag: &str, kind: QuoteKind, level: u32) -> String {
        Quotes::Auto
            .mark(kind, Some(level), QuoteLang::of(tag))
            .to_owned()
    }

    #[test]
    fn languages_have_their_marks() {
        assert_eq!(auto("en", QuoteKind::Open, 0), "\u{201C}");
        assert_eq!(auto("", QuoteKind::Close, 5), "\u{2019}");
        assert_eq!(auto("de-CH", QuoteKind::Open, 0), "\u{201E}");
        assert_eq!(auto("DE_at", QuoteKind::Close, 1), "\u{2018}");
        assert_eq!(auto("fr", QuoteKind::Open, 1), "\u{AB}");
        assert_eq!(auto("fr-CH", QuoteKind::Open, 1), "\u{2039}");
        assert_eq!(auto("fr-ca", QuoteKind::Open, 1), "\u{201D}");
        assert_eq!(auto("pt-PT", QuoteKind::Open, 0), "\u{AB}");
        assert_eq!(auto("pt-BR", QuoteKind::Open, 0), "\u{201C}");
        assert_eq!(auto("zh-Hant", QuoteKind::Open, 0), "\u{300C}");
        assert_eq!(auto("zh-TW", QuoteKind::Open, 0), "\u{201C}");
        assert_eq!(auto("fr-x-foo", QuoteKind::Open, 0), "\u{201C}");
        assert_eq!(auto("-fr", QuoteKind::Open, 0), "\u{201C}");
    }

    #[test]
    fn nesting_follows_the_levels() {
        let pairs = Quotes::Pairs(Arc::from([
            [Arc::from("a"), Arc::from("b")],
            [Arc::from("c"), Arc::from("d")],
        ]));
        let lang = QuoteLang::default();
        assert_eq!(pairs.mark(QuoteKind::Open, Some(0), lang), "a");
        assert_eq!(pairs.mark(QuoteKind::Close, Some(1), lang), "d");
        assert_eq!(pairs.mark(QuoteKind::Open, Some(7), lang), "c");
        assert_eq!(pairs.mark(QuoteKind::Open, None, lang), "");
        assert_eq!(pairs.mark(QuoteKind::NoOpen, Some(0), lang), "");
        assert_eq!(Quotes::None.mark(QuoteKind::Open, Some(0), lang), "");
    }
}
