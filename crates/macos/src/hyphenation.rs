//! Where a word may be divided at the end of a line, from the dictionaries of macOS
//! (`hyphens: auto`, ADR 0223).

use std::ptr;

use objc2_core_foundation::{CFIndex, CFLocale, CFRange, CFRetained, CFString};

/// The dictionary of one language.
#[derive(Debug)]
pub struct Hyphenator {
    locale: CFRetained<CFLocale>,
}

impl Hyphenator {
    /// The dictionary for the language tag `language`, or `None` if macOS has none.
    pub fn new(language: &str) -> Option<Hyphenator> {
        let identifier = CFString::from_str(language);
        let locale = CFLocale::new(None, Some(&identifier))?;
        CFString::is_hyphenation_available_for_locale(Some(&locale))
            .then_some(Hyphenator { locale })
    }

    /// The byte offsets in `word` in front of which a hyphen may stand, in order.
    pub fn places(&self, word: &str) -> Vec<usize> {
        // The UTF-16 offset of each character, and behind the last one.
        let mut units: Vec<(usize, usize)> = Vec::new();
        let mut length = 0;
        for (at, c) in word.char_indices() {
            units.push((length, at));
            length += c.len_utf16();
        }
        let string = CFString::from_str(word);
        let range = CFRange::new(0, length as CFIndex);
        let mut out = Vec::new();
        let mut before = length as CFIndex;
        loop {
            // SAFETY: `range` is the whole string, `before` is in it or at its end, the locale
            // is valid and has a dictionary, and the null pointer says that the character of the
            // hyphen is not wanted.
            let place = unsafe {
                string.hyphenation_location_before_index(
                    before,
                    range,
                    0,
                    Some(&self.locale),
                    ptr::null_mut(),
                )
            };
            // `kCFNotFound` is -1. Each place is in front of the one before, so this ends.
            if place <= 0 || place >= before {
                break;
            }
            before = place;
            if let Ok(i) = units.binary_search_by_key(&(place as usize), |u| u.0) {
                out.push(units[i].1);
            }
        }
        out.reverse();
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn divided(word: &str, language: &str) -> String {
        let mut out = word.to_owned();
        for place in Hyphenator::new(language).unwrap().places(word).iter().rev() {
            out.insert(*place, '-');
        }
        out
    }

    #[test]
    fn words_are_divided_by_the_rules_of_their_language() {
        assert_eq!(divided("considerations", "en"), "con-sid-er-a-tions");
        assert_eq!(divided("about", "en"), "about");
        assert_eq!(divided("Straßenbahn", "de-AT"), "Stra-ßen-bahn");
        assert_eq!(divided("Čovječanstvo", "hr"), "Čo-vje-čans-tvo");
        assert_eq!(divided("", "en"), "");
        // A character of two UTF-16 units in front of the word.
        assert!(divided("𝒳considerations", "en").ends_with("con-sid-er-a-tions"));
    }

    #[test]
    fn languages_without_a_dictionary() {
        for language in ["", "sl", "sr", "tr", "mul", "english", "x", "\0", "-"] {
            assert!(Hyphenator::new(language).is_none(), "{language}");
        }
        for language in ["EN", "en_US", "en-x-foo", "de-1901", "hr-HR", "uk"] {
            assert!(Hyphenator::new(language).is_some(), "{language}");
        }
    }
}
