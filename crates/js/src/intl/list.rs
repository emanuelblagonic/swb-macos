//! `Intl.ListFormat` without the object plumbing (ECMA-402 §14,
//! <https://tc39.es/ecma402/#listformat-objects>): the text between the
//! elements of a list, by the patterns of CLDR in `icu_list` (ADR 0166).

use icu_list::ListFormatter;
use icu_list::options::{ListFormatterOptions, ListLength};
use icu_locale::LanguageIdentifier;

/// `type`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ListType {
    /// `"conjunction"`: a, b and c.
    Conjunction,
    /// `"disjunction"`: a, b or c.
    Disjunction,
    /// `"unit"`: 5 h, 6 min.
    Unit,
}

/// `style`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ListStyle {
    /// `"long"`.
    Long,
    /// `"short"`.
    Short,
    /// `"narrow"`.
    Narrow,
}

/// `Intl.ListFormat`.
#[derive(Debug)]
pub(crate) struct ListFormat {
    /// The locale of `resolvedOptions`.
    pub(crate) locale: String,
    /// `type`.
    pub(crate) kind: ListType,
    /// `style`.
    pub(crate) style: ListStyle,
    /// The patterns; `None` without data (then a comma is used).
    formatter: Option<ListFormatter>,
}

/// The characters of an element that a pattern can look at (Spanish `y`
/// before an `i`, Hebrew before a letter of another script).
pub(crate) const PREFIX: usize = 16;

/// The end of an element in the text of `icu_list`; the elements have no
/// such character.
const END: char = '\0';

impl ListFormat {
    /// The format of a locale.
    pub(crate) fn new(
        locale: String,
        language: &LanguageIdentifier,
        kind: ListType,
        style: ListStyle,
    ) -> ListFormat {
        let length = match style {
            ListStyle::Long => ListLength::Wide,
            ListStyle::Short => ListLength::Short,
            ListStyle::Narrow => ListLength::Narrow,
        };
        let options = ListFormatterOptions::default().with_length(length);
        let formatter = match kind {
            ListType::Conjunction => ListFormatter::try_new_and(language.into(), options),
            ListType::Disjunction => ListFormatter::try_new_or(language.into(), options),
            ListType::Unit => ListFormatter::try_new_unit(language.into(), options),
        };
        ListFormat {
            locale,
            kind,
            style,
            formatter: formatter.ok(),
        }
    }

    /// The texts around the elements of a list (`CreatePartsFromList`,
    /// §14.5.2): one before each element and one after the last. An element
    /// is given by its first [`PREFIX`] characters without U+0000.
    pub(crate) fn literals(&self, prefixes: &[String]) -> Vec<String> {
        let elements = prefixes.iter().map(|prefix| format!("{prefix}{END}"));
        let elements: Vec<String> = elements.collect();
        let Some(formatter) = &self.formatter else {
            let mut literals = vec![", ".to_owned(); elements.len() + 1];
            for edge in [0, elements.len()] {
                literals[edge].clear();
            }
            return literals;
        };
        let text = formatter
            .format(elements.iter().map(String::as_str))
            .to_string();
        // Every piece is a literal and the start of an element; the last
        // piece is the literal at the end.
        // Chromium 159 has an ordinary hyphen in the Hebrew patterns, where
        // CLDR 48 has the one without a line break.
        let hebrew = self.locale.starts_with("he");
        text.split(END)
            .enumerate()
            .map(|(index, piece)| match prefixes.get(index) {
                Some(prefix) => piece.strip_suffix(prefix.as_str()).unwrap_or(""),
                None => piece,
            })
            .map(|literal| {
                if hebrew {
                    literal.replace('\u{2011}', "-")
                } else {
                    literal.to_owned()
                }
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(tag: &str, kind: ListType, elements: &[&str]) -> String {
        let language = LanguageIdentifier::try_from_str(tag).unwrap();
        let format = ListFormat::new(tag.to_owned(), &language, kind, ListStyle::Long);
        let elements: Vec<String> = elements.iter().map(|e| (*e).to_owned()).collect();
        let literals = format.literals(&elements);
        assert_eq!(literals.len(), elements.len() + 1);
        let mut text = literals[0].clone();
        for (element, literal) in elements.iter().zip(&literals[1..]) {
            text.push_str(element);
            text.push_str(literal);
        }
        text
    }

    #[test]
    fn lists() {
        let and = ListType::Conjunction;
        assert_eq!(text("hr", and, &["a", "b", "c"]), "a, b i c");
        assert_eq!(text("en", and, &["a", "b", "c", "d"]), "a, b, c, and d");
        assert_eq!(text("es", and, &["a", "iglesia"]), "a e iglesia");
        assert_eq!(
            text("es", ListType::Disjunction, &["a", "ocho"]),
            "a u ocho"
        );
        assert_eq!(text("he", and, &["a", "b"]), "a \u{5d5}-b");
        assert_eq!(text("ja", and, &["a", "b", "c"]), "a\u{3001}b\u{3001}c");
        assert_eq!(text("en", and, &["a"]), "a");
        assert_eq!(text("en", and, &["", ""]), " and ");
        assert_eq!(text("en", and, &[]), "");
    }
}
