//! Words that a dictionary divides at the ends of lines (`hyphens: auto`, CSS Text 3 §5.4,
//! <https://drafts.csswg.org/css-text-3/#hyphenation>, ADR 0223). Only macOS has dictionaries
//! ([`FontContext::hyphenates`]).
//!
//! The places in the words of a text are break opportunities with a hyphen: the text is cut into
//! pieces and groups there, as behind soft hyphens (`hyphen.rs`). The rest of a word on the next
//! line is a word of its own for the dictionary, with other places where macOS has others
//! ("in-ternational", but "ter-na-tion-al"): that line ends at a cut inside a group.

use std::ops::Range;

use swb_style::Hyphens;
use swb_text::FontContext;
use unicode_segmentation::UnicodeSegmentation;

use super::hyphen::{HyphenAtCut, MAX_GROUPS_BEHIND};
use super::overflow::Cut;
use super::shaping::{Piece, Run};
use super::{FIT_TOLERANCE, Group, LineBuilder};
use crate::box_tree::{InlineFormattingContext, InlineItem};

/// A place where a dictionary divides a word.
#[derive(Clone, Copy, Debug)]
pub(super) struct Division {
    /// Its offset and the range of the word, in the context's text.
    pub(super) place: usize,
    pub(super) word: (usize, usize),
    /// Less than two characters are behind the word up to the next ordinary line break. One of
    /// them counts as part of the word (Chrome 159).
    pub(super) alone: bool,
    /// The end of the word with that character.
    pub(super) end: usize,
    /// The next ordinary line break or the end of the text item, without spaces in front of it.
    part_end: usize,
}

/// The rest of a word with which a line starts.
#[derive(Clone, Copy, Debug)]
pub(super) struct RestOfWord {
    from: usize,
    /// The index of a [`HyphenPlace`] in the word.
    index: usize,
    /// The end of the word.
    pub(super) end: usize,
    division: Division,
}

/// A line with a part of a word and nothing else.
#[derive(Clone, Copy, Debug)]
pub(super) struct PartOfWord {
    /// The group with the cut, and the width of that group in front of it.
    pub(super) group: usize,
    pub(super) cut: (Cut, f32),
    pub(super) hyphen: HyphenAtCut,
    pub(super) too_wide: bool,
}

/// The offsets in the text of `ifc` where `hyphens: auto` allows a line to end with a hyphen, in
/// order, without those in `opportunities`.
///
/// A word can go on in the next text item, but what is in front of the item does not count: as
/// in Chrome, `con<b>siderations</b>` is divided as the words "considerations" and
/// "siderations", and not at the ends of an item.
pub(super) fn divisions(
    fonts: &mut FontContext,
    ifc: &InlineFormattingContext,
    opportunities: &[usize],
) -> Vec<Division> {
    let mut out = Vec::new();
    for item in &ifc.items {
        let InlineItem::Text { style, range, .. } = item else {
            continue;
        };
        let language = &*style.rare_inherited().language;
        if style.hyphens != Hyphens::Auto
            || !style.white_space.wraps()
            || !fonts.hyphenates(language)
        {
            continue;
        }
        let end = (range.end.saturating_add(swb_text::MAX_WORD + 1)).min(ifc.text.len());
        let text = (ifc.text.get(range.start..ifc.text.floor_char_boundary(end))).unwrap_or("");
        let mut item = TextItem {
            range,
            language,
            segment: (0, 0),
        };
        for (at, word) in text.split_word_bound_indices() {
            let start = range.start + at;
            if start >= range.end {
                break;
            }
            if !word.contains(char::is_alphanumeric) {
                continue;
            }
            let word = (start, start + word.len());
            item.divide(fonts, &ifc.text, opportunities, word, &mut out);
        }
    }
    out
}

/// A text item whose words are divided.
struct TextItem<'a> {
    range: &'a Range<usize>,
    language: &'a str,
    /// The last ordinary line break behind a word, and the end of the text in front of it without
    /// its spaces: many words can have the same one.
    segment: (usize, usize),
}

impl TextItem<'_> {
    /// Adds the places of the word at `word` in the item, in the context's text `text`, to `out`.
    fn divide(
        &mut self,
        fonts: &mut FontContext,
        text: &str,
        opportunities: &[usize],
        word: (usize, usize),
        out: &mut Vec<Division>,
    ) {
        let item = self.range;
        let (mut start, word_end) = word;
        let first = opportunities.partition_point(|&o| o <= start);
        let inside = opportunities.get(first..).unwrap_or_default().iter();
        // A soft hyphen starts a word of its own.
        let mut inside = inside.copied().take_while(|&o| o < word_end).peekable();
        let next = opportunities.partition_point(|&o| o < word_end);
        let next = (opportunities.get(next)).map_or(item.end, |&o| o.min(item.end));
        if self.segment.0 != next {
            let in_front = text.get(..next).unwrap_or_default();
            self.segment = (next, in_front.trim_end_matches(' ').len());
        }
        let segment_end = self.segment.1.max(word_end);
        let behind = text.get(word_end..segment_end).unwrap_or_default();
        let alone = behind.chars().take(2).count() < 2;
        let end = if alone { segment_end } else { word_end };
        // What is in front of the word, such as a quotation mark, decides with it about capitals.
        let in_front = (first.checked_sub(1)).and_then(|i| opportunities.get(i));
        let mut segment = in_front.map_or(item.start, |&o| o.max(item.start));
        loop {
            let part_end = inside.peek().copied().unwrap_or(word_end).min(item.end);
            let rest = text.get(start..word_end).unwrap_or_default();
            let capital =
                (text.get(segment..word_end)).is_some_and(|t| t.starts_with(char::is_uppercase));
            // No place is in front of the second character: `word-break: break-all` has a break
            // behind each one.
            let second = start + rest.chars().next().map_or(0, char::len_utf8);
            if second < part_end && (!capital || swb_text::hyphenates_capitals(self.language)) {
                let places = fonts.hyphenation(rest, self.language);
                let places = places.iter().map(|place| start + place);
                out.extend(
                    places
                        .take_while(|&place| place < part_end)
                        .map(|place| Division {
                            place,
                            word,
                            alone,
                            end,
                            part_end: segment_end,
                        }),
                );
            }
            let Some(part) = inside.next().filter(|&o| o < item.end) else {
                break;
            };
            (start, segment) = (part, part);
        }
    }
}

/// The width of the text from piece `from` on up to the offset `end`, as far as it is in the text
/// item `item`.
pub(super) fn width_to(
    runs: &[Run],
    pieces: &[Piece],
    from: usize,
    item: usize,
    end: usize,
) -> f32 {
    let mut width = 0.0;
    for piece in pieces.iter().skip(from) {
        let Piece::Text {
            run,
            glyphs,
            text,
            offset,
            width: whole,
            ..
        } = piece
        else {
            break;
        };
        let Some(run) = runs
            .get(*run)
            .filter(|r| r.item == item && text.start < end)
        else {
            break;
        };
        if text.end <= end {
            width += whole;
            continue;
        }
        let glyphs = run.glyphs.get(glyphs.clone()).unwrap_or_default();
        let inside = glyphs.iter().filter(|g| g.cluster < end);
        let advance = inside.map(|g| f64::from(g.advance)).sum();
        width += super::snapped_width(*offset, advance, run.scale);
        break;
    }
    width
}

impl LineBuilder<'_, '_> {
    /// The rest of a word with which the line that starts with `groups[start]` starts, if a
    /// dictionary has places in the word.
    pub(super) fn rest_of_word(&self, groups: &[Group], start: usize) -> Option<RestOfWord> {
        if self.shaped.hyphens.is_empty() {
            return None;
        }
        let group = groups.get(start)?;
        let (_, from) = self.text_from(group)?;
        let hyphens = &self.shaped.hyphens;
        let behind = hyphens.partition_point(|p| p.end <= from);
        [behind.checked_sub(1), Some(behind)]
            .into_iter()
            .flatten()
            .find_map(|index| {
                let division = hyphens.get(index)?.in_word?.division;
                let (word_start, end) = division.word;
                (word_start < from && from < end).then_some(RestOfWord {
                    from,
                    index,
                    end,
                    division,
                })
            })
    }

    /// The first text piece of `group`, and the offset in the context's text where it starts.
    fn text_from(&self, group: &Group) -> Option<(usize, usize)> {
        let mut pieces = group.pieces.clone();
        pieces.find_map(|i| match self.shaped.pieces.get(i) {
            Some(Piece::Text { run, text, .. }) => {
                let glyph = Cut::glyph_in(group.head, i).map(|(g, _)| g);
                let cut = glyph.and_then(|g| self.shaped.runs.get(*run)?.glyphs.get(g));
                Some((i, cut.map_or(text.start, |g| g.cluster)))
            }
            _ => None,
        })
    }

    /// Divides the rest of a word with which the line that starts with `groups[start]` starts, if
    /// it does not fit in `room`: at the places of the rest as a word of its own, which can be
    /// others than those of the whole word (Chrome 159). `None` if the line does not end inside
    /// the word, or not with a hyphen of a dictionary.
    pub(super) fn divide_rest(
        &mut self,
        groups: &[Group],
        start: usize,
        rest: RestOfWord,
        room: f32,
    ) -> Option<PartOfWord> {
        let group = groups.get(start)?;
        let place = self.shaped.hyphens.get(rest.index)?;
        let Some(Piece::Text { run, .. }) = self.shaped.pieces.get(place.piece) else {
            return None;
        };
        let item = self.shaped.runs.get(*run)?.item;
        let Some(InlineItem::Text { style, range, .. }) = self.ifc.items.get(item) else {
            return None;
        };
        // The plan of `text-wrap` has an end in the word.
        let next = self.planned.partition_point(|&g| g <= start);
        let planned = (self.planned.get(next)).and_then(|&g| self.text_from(groups.get(g)?));
        if planned.is_some_and(|(_, at)| at < rest.end) {
            return None;
        }
        let word = self.ifc.text.get(rest.from..rest.end)?;
        let language = &*style.rare_inherited().language;
        let places = self.ctx.fonts.hyphenation(word, language);
        let hyphen = place.hyphen.width + FIT_TOLERANCE;
        // A soft hyphen in the word comes first.
        let later = self.shaped.hyphens.get(rest.index..).unwrap_or_default();
        let soft = (later.iter().take_while(|p| p.end < rest.end))
            .find(|p| p.end > rest.from && p.in_word.is_none())
            .map(|p| p.end);
        let before = soft.unwrap_or(rest.end).min(range.end);
        let places = places.iter().map(|place| rest.from + place);
        let mut offsets: Vec<usize> = places.take_while(|&place| place < before).collect();
        if offsets.is_empty() {
            return None;
        }
        let ends = match soft {
            Some(soft) => [soft; 2],
            None => [rest.division.end, rest.division.part_end].map(|end| end.min(range.end)),
        };
        offsets.extend(ends);
        let mut cuts = self.cuts_at(group, &offsets, ends[0], room);
        let (_, _, part) = cuts.pop()?;
        let (_, _, whole) = cuts.pop()?;
        let divided = match soft {
            Some(_) => whole + hyphen > room,
            // See `may_end`.
            None => whole > room || part <= room && !goes_beyond(groups, start, rest, room),
        };
        if !divided {
            return None;
        }
        let fits = |cut: &&(usize, Cut, f32)| cut.2 + hyphen <= room;
        let &(end, cut, width) = match cuts.iter().rev().find(fits) {
            Some(cut) => cut,
            None if group.cuttable => return None,
            None => cuts.first()?,
        };
        let line = groups.iter().enumerate().skip(start);
        let mut in_front = 0.0;
        for (i, group) in line {
            if cut.piece < group.pieces.end {
                return Some(PartOfWord {
                    group: i,
                    cut: (cut, width - in_front),
                    hyphen: HyphenAtCut {
                        index: rest.index,
                        end,
                    },
                    too_wide: width + hyphen > room,
                });
            }
            in_front += group.width;
        }
        None
    }

    /// The cuts at `offsets` (sorted) in the context's text, with the width of the line in front
    /// of each, for a line that starts with `first`. The offsets inside a glyph are left out
    /// if they are less than `ends`. Behind the first cut, the widths that are larger than
    /// `room` are infinite: the text there can be long.
    fn cuts_at(
        &self,
        first: &Group,
        offsets: &[usize],
        ends: usize,
        room: f32,
    ) -> Vec<(usize, Cut, f32)> {
        let mut out = Vec::new();
        let mut width = 0.0;
        let mut offsets = offsets.iter().copied().peekable();
        let pieces = self.shaped.pieces.iter().enumerate();
        for (i, piece) in pieces.skip(first.pieces.start) {
            let Piece::Text {
                run,
                glyphs,
                text,
                offset,
                ..
            } = piece
            else {
                width += self.piece_width(i);
                continue;
            };
            let Some(run) = self.shaped.runs.get(*run) else {
                break;
            };
            let (from, base) = Cut::glyph_in(first.head, i).unwrap_or((glyphs.start, *offset));
            let mut advance = 0.0;
            for k in from..glyphs.end {
                let Some(glyph) = run.glyphs.get(k) else {
                    break;
                };
                while let Some(at) = offsets.next_if(|&at| at <= glyph.cluster) {
                    let cut = Cut {
                        piece: i,
                        glyph: (k > glyphs.start).then_some(k),
                        offset: base + advance,
                    };
                    if at == glyph.cluster || at >= ends {
                        let in_piece = super::snapped_width(base, advance, run.scale);
                        out.push((at, cut, width + in_piece));
                    }
                }
                advance += f64::from(glyph.advance);
                let in_piece = super::snapped_width(base, advance, run.scale);
                if !out.is_empty() && width + in_piece > room {
                    let cut = Cut {
                        piece: i,
                        glyph: None,
                        offset: 0.0,
                    };
                    let rest = offsets.filter(|&at| at >= ends);
                    out.extend(rest.map(|at| (at, cut, f32::INFINITY)));
                    return out;
                }
            }
            width += super::snapped_width(base, advance, run.scale);
            while let Some(at) = offsets.next_if(|&at| at <= text.end) {
                let cut = Cut {
                    piece: i + 1,
                    glyph: None,
                    offset: 0.0,
                };
                if at == text.end || at >= ends {
                    out.push((at, cut, width));
                }
            }
            if offsets.peek().is_none() {
                break;
            }
        }
        out
    }
}

/// True if the line that starts with `groups[start]` reaches the first end behind `word`.
fn goes_beyond(groups: &[Group], start: usize, word: RestOfWord, room: f32) -> bool {
    let mut used = 0.0;
    for group in groups.iter().skip(start).take(MAX_GROUPS_BEHIND) {
        let end = used + group.width - group.trailing_space;
        let in_word = group.hyphen.and_then(|h| h.in_word);
        if end > room || in_word.is_none_or(|w| w.division.word.1 != word.end) {
            return end + group.hyphen_need() <= room;
        }
        used += group.width;
    }
    false
}
