//! The text segmentation of `Intl.Segmenter` (ECMA-402 §18.8.1
//! `FindBoundary`, <https://tc39.es/ecma402/#sec-findboundary>): graphemes,
//! words and sentences by UAX #29 with `icu_segmenter` (ADR 0166). Words
//! without spaces come from models (Thai, Lao, Khmer, Burmese) and from a
//! dictionary (Chinese, Japanese).
//!
//! A text is segmented in windows: a script that reads one segment of a
//! very long text does not pay for all of it, and the caller can charge
//! the work of each window. A window starts at a boundary, and the rules
//! of UAX #29 do not look back over a boundary, so the windows give the
//! boundaries of the whole text. The end of a window is not a boundary of
//! the text: the segments near it are dropped and found again in the next
//! window.

use icu_locale::LanguageIdentifier;
use icu_segmenter::options::{SentenceBreakOptions, WordBreakInvariantOptions, WordType};
use icu_segmenter::{GraphemeClusterSegmenter, SentenceSegmenter, WordSegmenter};
use swb_js_text::Str16;

/// `granularity`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Granularity {
    /// `"grapheme"`.
    Grapheme,
    /// `"word"`.
    Word,
    /// `"sentence"`.
    Sentence,
}

impl Granularity {
    /// The value of the option.
    pub(crate) fn name(self) -> &'static str {
        match self {
            Granularity::Grapheme => "grapheme",
            Granularity::Word => "word",
            Granularity::Sentence => "sentence",
        }
    }
}

/// An `Intl.Segmenter`.
#[derive(Clone, Debug)]
pub(crate) struct Segmenter {
    /// The locale of `resolvedOptions`.
    pub(crate) locale: String,
    /// The locale for the rules (Greek sentences).
    pub(crate) language: LanguageIdentifier,
    /// `granularity`.
    pub(crate) granularity: Granularity,
}

/// The code units of the first window.
pub(crate) const WINDOW: usize = 4096;

/// The code units at the end of a window whose boundaries are not used:
/// more than the rules look ahead in ordinary text.
const MARGIN: usize = 256;

/// One segment: its end and whether it is like a word (a letter, a number
/// or an ideograph is in it; only for the words).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Segment {
    /// The index of the code unit after the segment.
    pub(crate) end: usize,
    /// `isWordLike`.
    pub(crate) word_like: bool,
}

/// Segments that follow each other, from the boundary `start` on.
#[derive(Clone, Debug, Default)]
pub(crate) struct Window {
    /// The start of the first segment.
    start: usize,
    /// The segments, in order.
    segments: Vec<Segment>,
}

impl Window {
    /// The segment that has the code unit `index`, with its start.
    pub(crate) fn containing(&self, index: usize) -> Option<(usize, Segment)> {
        if index < self.start {
            return None;
        }
        let at = self.segments.partition_point(|s| s.end <= index);
        let segment = *self.segments.get(at)?;
        let start = match at.checked_sub(1) {
            Some(before) => self.segments[before].end,
            None => self.start,
        };
        Some((start, segment))
    }

    /// The end of the last segment.
    pub(crate) fn end(&self) -> usize {
        self.segments.last().map_or(self.start, |s| s.end)
    }

    /// Whether the boundary `index` is in the window, so that the search
    /// for a later index can go on from [`Window::end`].
    pub(crate) fn starts_before(&self, index: usize) -> bool {
        !self.segments.is_empty() && self.start <= index
    }

    /// The bytes on the heap.
    pub(crate) fn heap_size(&self) -> usize {
        self.segments.capacity() * size_of::<Segment>()
    }
}

/// A boundary before `index` from which a segmentation can start, and the
/// number of code units that were read: the index after a line feed, which
/// ends a grapheme, a word and a sentence (rules `GB4`, `WB3a`, `SB4`), or
/// the start of the text. Between two characters of ASCII there is always a
/// boundary of graphemes, and between a space and a letter or digit one of
/// words. It is half a window before `index`, so that a script that asks
/// for one segment after the other from the end finds most in the window.
pub(crate) fn restart_before(
    text: Str16<'_>,
    index: usize,
    granularity: Granularity,
) -> (usize, usize) {
    let ascii = |unit: u16, test: fn(&u8) -> bool| u8::try_from(unit).is_ok_and(|b| test(&b));
    let printable = |b: &u8| (0x20..0x7f).contains(b);
    let ends = |at: usize| {
        let (Some(before), Some(after)) = (text.get(at - 1), text.get(at)) else {
            return false;
        };
        before == 0x0a
            || match granularity {
                Granularity::Grapheme => ascii(before, printable) && ascii(after, printable),
                Granularity::Word => before == 0x20 && ascii(after, u8::is_ascii_alphanumeric),
                Granularity::Sentence => false,
            }
    };
    let last = index.saturating_sub(WINDOW / 2);
    let start = (1..=last).rev().find(|&at| ends(at)).unwrap_or(0);
    (start, last - start)
}

/// The segments from the boundary `start` on: at least one if `start` is
/// before the end of the text. `charge` gets the code units of each try and
/// can stop the search.
pub(crate) fn window<E>(
    text: Str16<'_>,
    start: usize,
    granularity: Granularity,
    language: &LanguageIdentifier,
    charge: &mut impl FnMut(usize) -> Result<(), E>,
) -> Result<Window, E> {
    let mut size = WINDOW;
    loop {
        let end = start.saturating_add(size).min(text.len());
        let whole = end == text.len();
        let Some(slice) = text.slice(start, end) else {
            return Ok(Window::default());
        };
        charge(end - start + model_work(slice, granularity))?;
        let mut segments = segments(slice, granularity, language);
        for segment in &mut segments {
            segment.end += start;
        }
        if !whole {
            let limit = end - MARGIN;
            segments.truncate(segments.partition_point(|s| s.end <= limit));
        }
        // A window that grew for a long segment can have very many short
        // ones after it.
        segments.truncate(WINDOW);
        segments.shrink_to_fit();
        if whole || !segments.is_empty() {
            return Ok(Window { start, segments });
        }
        // One segment is longer than the window.
        size = size.saturating_mul(4);
    }
}

/// The work of finding words without spaces, in code units of other text:
/// the models for Thai, Lao, Burmese and Khmer take about 2 µs for a code
/// unit, the dictionary for Chinese and Japanese 0.3 µs (measured).
fn model_work(text: Str16<'_>, granularity: Granularity) -> usize {
    const MODEL: usize = 1000;
    const DICTIONARY: usize = 200;
    let Str16::Wide(units) = text else {
        return 0;
    };
    if granularity != Granularity::Word {
        return 0;
    }
    let cost = |unit: &u16| match unit {
        0x0e00..=0x0eff | 0x1000..=0x109f | 0x1780..=0x17ff => MODEL,
        0x3040..=0x30ff | 0x3400..=0x9fff => DICTIONARY,
        _ => 0,
    };
    units.iter().map(cost).sum()
}

/// The segments of a text without its context, at most [`WINDOW`] unless
/// one word has more.
fn segments(
    text: Str16<'_>,
    granularity: Granularity,
    language: &LanguageIdentifier,
) -> Vec<Segment> {
    let plain = |end| Segment {
        end,
        word_like: false,
    };
    match granularity {
        Granularity::Grapheme => {
            let segmenter = GraphemeClusterSegmenter::new();
            match text {
                Str16::Latin1(bytes) => collect(segmenter.segment_latin1(bytes).map(plain)),
                Str16::Wide(units) => collect(segmenter.segment_utf16(units).map(plain)),
            }
        }
        Granularity::Word => words(text),
        Granularity::Sentence => {
            let mut options = SentenceBreakOptions::default();
            options.content_locale = Some(language);
            let Ok(segmenter) = SentenceSegmenter::try_new(options) else {
                return vec![plain(text.len())];
            };
            let segmenter = segmenter.as_borrowed();
            match text {
                Str16::Latin1(bytes) => collect(segmenter.segment_latin1(bytes).map(plain)),
                Str16::Wide(units) => collect(segmenter.segment_utf16(units).map(plain)),
            }
        }
    }
}

/// The words of a text. Chromium differs from the segmenter in two points,
/// which are applied here (both measured): a full stop does not join
/// letters (`a.b` is three segments, `1.5` is one), and a colon does not
/// join anything, also in Swedish and Finnish. So the language does not
/// matter.
fn words(text: Str16<'_>) -> Vec<Segment> {
    let segmenter = WordSegmenter::new_auto(WordBreakInvariantOptions::default());
    let mut words = Vec::new();
    let mut start = 0;
    // Whether there is room for more.
    let mut add = |(end, kind): (usize, WordType)| {
        if end > start {
            split_at_stops(text, start, end, kind.is_word_like(), &mut words);
        }
        start = end;
        words.len() < WINDOW
    };
    match text {
        Str16::Latin1(bytes) => segmenter
            .segment_latin1(bytes)
            .iter_with_word_type()
            .all(&mut add),
        Str16::Wide(units) => segmenter
            .segment_utf16(units)
            .iter_with_word_type()
            .all(&mut add),
    };
    words
}

/// Adds the word `start..end`, split at the colons and at the full stops
/// that are not between two digits. `marked` is whether the segmenter marks it as a word (it
/// looks at the last character only, which can be a combining mark).
fn split_at_stops(
    text: Str16<'_>,
    start: usize,
    end: usize,
    marked: bool,
    words: &mut Vec<Segment>,
) {
    let Some(word) = text.slice(start, end) else {
        return;
    };
    let mut from = 0;
    let digit = |unit: Option<u16>| {
        unit.and_then(|unit| char::from_u32(unit.into()))
            .is_some_and(char::is_numeric)
    };
    let mut add = |from: usize, to: usize| {
        if let Some(part) = word.slice(from, to).filter(|part| !part.is_empty()) {
            words.push(Segment {
                end: start + to,
                word_like: is_word_like(part, marked),
            });
        }
    };
    if word.len() > 1 {
        for at in 0..word.len() {
            let before = at.checked_sub(1).and_then(|before| word.get(before));
            let splits = match word.get(at) {
                Some(0x3a | 0xfe55 | 0xff1a) => true,
                Some(0x2e | 0xff0e) => !(digit(before) && digit(word.get(at + 1))),
                _ => false,
            };
            if splits {
                add(from, at);
                add(at, at + 1);
                from = at + 1;
            }
        }
    }
    add(from, word.len());
}

/// Whether a segment has a letter or a digit.
fn is_word_like(part: Str16<'_>, marked: bool) -> bool {
    let letter =
        |point: u32| char::from_u32(point).is_some_and(|c| c.is_alphabetic() || c.is_ascii_digit());
    let sign = matches!(
        part.get(0),
        Some(0x2e | 0x3a | 0x5f | 0xfe55 | 0xff0e | 0xff1a)
    );
    marked && !(sign && part.len() == 1) || part.code_points().any(letter)
}

/// The segments without the boundary at the start of the text.
fn collect(iterator: impl Iterator<Item = Segment>) -> Vec<Segment> {
    iterator.filter(|s| s.end > 0).take(WINDOW).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use swb_js_text::String16;

    fn ends(text: &str, granularity: Granularity) -> Vec<usize> {
        let units: Vec<u16> = text.encode_utf16().collect();
        let text = String16::from_units(&units);
        let mut start = 0;
        let mut out = Vec::new();
        while start < text.len() {
            let found = window(
                text.as_str16(),
                start,
                granularity,
                &LanguageIdentifier::UNKNOWN,
                &mut |_| Ok::<(), ()>(()),
            )
            .unwrap();
            assert!(found.end() > start);
            out.extend(found.segments.iter().map(|s| s.end));
            start = found.end();
        }
        out
    }

    #[test]
    fn graphemes() {
        assert_eq!(ends("a\u{301}b", Granularity::Grapheme), [2, 3]);
        assert_eq!(ends("\r\na", Granularity::Grapheme), [2, 3]);
        assert_eq!(ends("", Granularity::Grapheme), Vec::<usize>::new());
    }

    #[test]
    fn windows_give_the_boundaries_of_the_whole_text() {
        // Flags are pairs of regional indicators: a window that starts in
        // the middle of a pair would shift all later ones.
        let flags = "\u{1f1ed}\u{1f1f7}".repeat(5000);
        let found = ends(&flags, Granularity::Grapheme);
        assert_eq!(found, (1..=5000).map(|n| n * 4).collect::<Vec<_>>());
        let words = "abc def, ".repeat(3000);
        assert_eq!(ends(&words, Granularity::Word).len(), 5 * 3000);
        let sentences = "One is here. Two? ".repeat(3000);
        assert_eq!(ends(&sentences, Granularity::Sentence).len(), 6000);
    }

    #[test]
    fn a_full_stop_joins_digits_only() {
        assert_eq!(ends("a.b 1.5", Granularity::Word), [1, 2, 3, 4, 7]);
        assert_eq!(ends("can't.", Granularity::Word), [5, 6]);
        assert_eq!(ends("EU:n", Granularity::Word), [2, 3, 4]);
    }

    #[test]
    fn a_segment_longer_than_the_window() {
        let word = "a".repeat(100_000);
        assert_eq!(ends(&word, Granularity::Word), [100_000]);
        let marks = format!("a{}", "\u{301}".repeat(50_000));
        assert_eq!(ends(&marks, Granularity::Grapheme), [50_001]);
    }

    #[test]
    fn restart_points() {
        let text = |start: &str, count| start.to_owned() + &"x".repeat(count);
        let half = WINDOW / 2;
        for (text, back, granularity, expected) in [
            (text("ab\ncd\n", half), 0, Granularity::Sentence, 6),
            (text("ab\ncd\n", half), 1, Granularity::Sentence, 3),
            (text("ab cd ", half), 0, Granularity::Sentence, 0),
            (text("ab cd ", half), 0, Granularity::Word, 6),
            (text("ab cd ", half), 1, Granularity::Word, 3),
            (text("ab cd ", half), 1, Granularity::Grapheme, 5),
            (text("a", 1), 0, Granularity::Word, 0),
        ] {
            let index = text.len() - back;
            let units = String16::from_latin1(text.into_bytes());
            let (start, read) = restart_before(units.as_str16(), index, granularity);
            assert_eq!(start, expected, "{granularity:?} {back}");
            assert_eq!(read, index.saturating_sub(half) - start);
        }
    }
}
