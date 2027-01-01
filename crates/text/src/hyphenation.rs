//! Where words may be divided at the end of a line without a soft hyphen (`hyphens: auto`,
//! <https://www.w3.org/TR/css-text-3/#hyphenation>, ADR 0223). On macOS the dictionaries of the
//! system answer, as for Chromium; other systems have none, so no word is divided there.

use std::collections::HashMap;
use std::sync::Arc;

#[cfg(target_os = "macos")]
use swb_macos::Hyphenator;

use crate::FontContext;

/// A longer word is not divided: each place of a word costs a look at the whole word.
pub const MAX_WORD: usize = 128;
/// The longest language tag that is looked up.
const MAX_TAG: usize = 64;
/// The most languages and, for each, the most words that are kept.
const MAX_LANGUAGES: usize = 32;
const MAX_WORDS: usize = 20_000;
/// The most work of the dictionaries in one layout ([`Dictionaries::work`]): about 0.6 s, or
/// 20,000 different words of natural length. The words behind it are not divided.
const MAX_WORK: usize = 4_000_000;

/// The work to look up a word of `length` bytes that is not kept. The time of macOS grows with
/// the square of the length: 20 µs for an ordinary word, 2 ms for one of 120 letters.
const fn work_of(length: usize) -> usize {
    150 + length * length
}

/// The work to open the dictionary of a language.
const WORK_OF_LANGUAGE: usize = 1_000;

/// No language of another system has a dictionary.
#[cfg(not(target_os = "macos"))]
#[derive(Debug)]
enum Hyphenator {}

#[cfg(not(target_os = "macos"))]
impl Hyphenator {
    fn new(_language: &str) -> Option<Hyphenator> {
        None
    }

    fn places(&self, _word: &str) -> Vec<usize> {
        match *self {}
    }
}

/// The dictionary of a language, with the words that it has divided.
#[derive(Debug)]
struct Dictionary {
    hyphenator: Hyphenator,
    words: HashMap<Box<str>, Arc<[usize]>>,
}

/// The dictionaries by language tag; `None`: the system has none.
#[derive(Debug, Default)]
pub(crate) struct Dictionaries {
    languages: HashMap<Box<str>, Option<Dictionary>>,
    /// The work since the start of the layout ([`MAX_WORK`]).
    work: usize,
}

impl Dictionaries {
    fn get(&mut self, language: &str) -> Option<&mut Dictionary> {
        if language.is_empty() || language.len() > MAX_TAG {
            return None;
        }
        if !self.languages.contains_key(language) {
            if self.work >= MAX_WORK {
                return None;
            }
            self.work += WORK_OF_LANGUAGE;
            if self.languages.len() >= MAX_LANGUAGES {
                self.languages.clear();
            }
            let dictionary = Hyphenator::new(language).map(|hyphenator| Dictionary {
                hyphenator,
                words: HashMap::new(),
            });
            self.languages.insert(language.into(), dictionary);
        }
        self.languages.get_mut(language)?.as_mut()
    }
}

impl FontContext {
    /// A layout starts, with work of its own for the dictionaries.
    pub fn start_hyphenation(&mut self) {
        self.dictionaries.work = 0;
    }

    /// True if words of `language` (a BCP 47 tag) can be divided.
    pub fn hyphenates(&mut self, language: &str) -> bool {
        self.dictionaries.get(language).is_some()
    }

    /// The byte offsets in `word` where a line may end with a hyphen, in order. None if the
    /// word is too long or if the layout has used up its work.
    pub fn hyphenation(&mut self, word: &str, language: &str) -> Arc<[usize]> {
        if word.len() > MAX_WORD {
            return Arc::default();
        }
        let used = self.dictionaries.work;
        let Some(dictionary) = self.dictionaries.get(language) else {
            return Arc::default();
        };
        if let Some(places) = dictionary.words.get(word) {
            return Arc::clone(places);
        }
        if used >= MAX_WORK {
            return Arc::default();
        }
        if dictionary.words.len() >= MAX_WORDS {
            dictionary.words.clear();
        }
        let places: Arc<[usize]> = dictionary.hyphenator.places(word).into();
        dictionary.words.insert(word.into(), Arc::clone(&places));
        self.dictionaries.work += work_of(word.len());
        places
    }
}

/// True if words with a capital at their start are divided too. Not in English: they can be
/// names there (Chrome 159 on macOS).
pub fn hyphenates_capitals(language: &str) -> bool {
    let primary = language.split(['-', '_']).next().unwrap_or_default();
    !primary.eq_ignore_ascii_case("en")
}

#[cfg(all(test, target_os = "macos"))]
mod tests {
    use super::*;

    #[test]
    fn words_have_places_in_their_language() {
        let mut fonts = FontContext::for_tests();
        assert_eq!(*fonts.hyphenation("considerations", "en"), [3, 6, 8, 9]);
        assert_eq!(*fonts.hyphenation("considerations", "en"), [3, 6, 8, 9]);
        assert!(!hyphenates_capitals("en-GB") && hyphenates_capitals("hr"));
        assert_eq!(*fonts.hyphenation("Geschwindigkeit", "de"), [2, 8, 11]);
        assert_eq!(*fonts.hyphenation("considerations", "sl"), []);
        assert_eq!(*fonts.hyphenation(&"considerations".repeat(20), "en"), []);
        assert!(fonts.hyphenates("hr") && !fonts.hyphenates("") && !fonts.hyphenates("x"));
    }

    #[test]
    fn the_kept_languages_and_words_are_bounded() {
        let mut fonts = FontContext::for_tests();
        for i in 0..100 {
            assert!(fonts.hyphenates(&format!("en-x-{i}")));
        }
        assert!(fonts.dictionaries.languages.len() <= MAX_LANGUAGES);
        for i in 0..MAX_WORDS + 10 {
            fonts.start_hyphenation();
            fonts.hyphenation(&format!("w{i}"), "en");
        }
        let kept = fonts.dictionaries.languages.values().flatten();
        let words = kept.map(|d| d.words.len());
        assert!(words.max().is_some_and(|n| n <= MAX_WORDS));
    }

    #[test]
    fn a_layout_has_a_limit_of_work() {
        let mut fonts = FontContext::for_tests();
        let word = |i: usize| {
            format!(
                "{}{}",
                "considerations".repeat(8),
                char::from(b'a' + (i % 26) as u8)
            ) + &"x".repeat(i / 26)
        };
        let places = |fonts: &mut FontContext, i| fonts.hyphenation(&word(i), "en").len();
        let divided = (0..390).filter(|&i| places(&mut fonts, i) > 0).count();
        assert!((280..330).contains(&divided), "{divided}");
        // What is known stays so, and the next layout goes on.
        assert!(places(&mut fonts, 0) > 0 && places(&mut fonts, 389) == 0);
        fonts.start_hyphenation();
        assert!(places(&mut fonts, 389) > 0);
    }
}
