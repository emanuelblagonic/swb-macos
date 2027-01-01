//! Justified lines (`text-align: justify`, CSS Text 3 §7.3,
//! <https://drafts.csswg.org/css-text-3/#text-justify-property>).
//!
//! The specification leaves the places where a line grows to the browser. These are the places
//! of Chromium, measured: a space, a no-break space and a tab grow at their end. An ideograph or
//! a symbol as wide as one grows at its end too, and at its start if nothing before it grew
//! (behind a letter or an atomic inline). The last character of the line does not grow at its
//! end. Each place gets
//! the same part of the free space. `text-justify: inter-character` lets every character grow.

use std::ops::Range;

use swb_style::{TextAlign, TextAlignLast, TextJustify};

use super::shaping::{Glyph, Run};
use super::{Cut, Group, Line, LineBuilder, Piece};

/// The places where one line grows, and by how much.
#[derive(Debug, Default)]
pub(super) struct Stretch {
    /// The places, in the order of the line.
    places: Vec<Place>,
    /// The px that each place gets.
    each: f32,
}

/// A cluster that grows at its start (the glyphs move) or at its end, or at both.
#[derive(Debug, PartialEq)]
struct Place {
    piece: usize,
    /// The first glyph of the cluster, and the one after its last.
    glyphs: Range<usize>,
    start: bool,
    end: bool,
}

impl Place {
    fn count(&self) -> usize {
        usize::from(self.start) + usize::from(self.end)
    }
}

impl Stretch {
    /// Glyphs `part` of text piece `piece` with the line's space added: a run of its own with
    /// these glyphs only, and the px that they grow together. `None` if nothing grows there.
    pub(super) fn apply(&self, piece: usize, run: &Run, part: &Range<usize>) -> Option<(Run, f32)> {
        let from = self.places.partition_point(|p| p.piece < piece);
        let places = self.places.get(from..)?;
        let places = places.iter().take_while(|p| p.piece == piece);
        let mut run = run.part(part)?;
        let mut added = 0;
        for place in places {
            let local = place.glyphs.start.checked_sub(part.start)?
                ..place.glyphs.end.checked_sub(part.start)?;
            let Some(cluster) = run.glyphs.get_mut(local) else {
                continue;
            };
            added += place.count();
            let each = self.each * run.scale;
            if place.start {
                for glyph in &mut *cluster {
                    glyph.x_offset += each;
                }
            }
            if let Some(last) = cluster.last_mut() {
                #[expect(clippy::cast_precision_loss, reason = "at most 2")]
                let count = place.count() as f32;
                last.advance += each * count;
            }
        }
        if added == 0 {
            return None;
        }
        #[expect(clippy::cast_precision_loss, reason = "the places of a line")]
        let width = self.each * added as f32;
        Some((run, width))
    }
}

/// What a character does in a justified line.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Class {
    /// Grows at its end.
    Space,
    /// Grows at its end, and at its start behind a letter or an atomic inline.
    Wide,
    Letter,
    /// Has no width: the characters around it are neighbors.
    Invisible,
}

fn class(c: char) -> Class {
    match c {
        ' ' | '\u{a0}' | '\t' => Class::Space,
        '\u{ad}'
        | '\u{200b}'..='\u{200f}'
        | '\u{202a}'..='\u{202e}'
        | '\u{2060}'..='\u{2069}'
        | '\u{feff}' => Class::Invisible,
        c if is_wide(c) => Class::Wide,
        _ => Class::Letter,
    }
}

/// Collects the places of a line, character by character.
#[derive(Debug)]
struct Places {
    places: Vec<Place>,
    /// True at the start of the line and behind a place.
    grown: bool,
}

impl Places {
    /// Adds the clusters of `glyphs` (a part of `all`, whose first is `glyphs.start`).
    fn add_text(
        &mut self,
        piece: usize,
        glyphs: Range<usize>,
        all: &[Glyph],
        text: &str,
        how: TextJustify,
    ) {
        let mut at = glyphs.start;
        while at < glyphs.end
            && let Some(first) = all.get(at)
        {
            let same = |g: &&Glyph| g.cluster == first.cluster;
            let count = all.get(at..glyphs.end).unwrap_or_default();
            let end = at + count.iter().take_while(same).count().max(1);
            let c = text.get(first.cluster..).and_then(|t| t.chars().next());
            let class = c.map_or(Class::Letter, class);
            let (start, grows) = match (how, class) {
                (_, Class::Invisible) => {
                    at = end;
                    continue;
                }
                (TextJustify::None, _) => (false, false),
                (_, Class::Space) => (false, true),
                (TextJustify::InterCharacter, _) | (_, Class::Wide) => (!self.grown, true),
                (_, Class::Letter) => (false, false),
            };
            self.grown = grows;
            if grows {
                self.places.push(Place {
                    piece,
                    glyphs: at..end,
                    start,
                    end: true,
                });
            }
            at = end;
        }
    }
}

impl LineBuilder<'_, '_> {
    /// True if the line is justified: one that wraps with `text-align`, the last one (and one
    /// before a forced break) with `text-align-last`.
    fn is_justified(&self, soft_wrap: bool) -> bool {
        let style = self.container_style;
        if soft_wrap {
            style.text_align == TextAlign::Justify
        } else {
            style.rare_inherited().text_align_last == TextAlignLast::Justify
        }
    }

    /// How `line` fills `width` px. `used` is its width, and the part of it that is white space
    /// at its end: this hangs at a soft wrap, and elsewhere if it does not fit. `None` if the line
    /// does not grow.
    pub(super) fn stretch(
        &self,
        groups: &[Group],
        line: &Line,
        used: (f32, f32),
        width: f32,
    ) -> Option<Stretch> {
        let range = Self::piece_range(groups, line);
        let soft_wrap = self.ends_at_soft_wrap(groups, line);
        let hangs = soft_wrap || used.0 > width;
        let free = width - used.0 + if hangs { used.1 } else { 0.0 };
        if free <= 0.0 || !self.is_justified(soft_wrap) {
            return None;
        }
        let head = groups.get(line.groups.start).and_then(|g| g.head);
        let tail = line.tail.map(|(cut, _)| cut);
        let mut places = Places {
            places: Vec::new(),
            grown: true,
        };
        // The end of the last character that is not a space at the end of the line.
        let mut last = (0, 0);
        for i in range {
            match self.shaped.pieces.get(i)? {
                Piece::Text { run, glyphs, .. } => {
                    let run = self.shaped.runs.get(*run)?;
                    let from = Cut::glyph_in(head, i).map_or(glyphs.start, |(g, _)| g);
                    let to = Cut::glyph_in(tail, i).map_or(glyphs.end, |(g, _)| g);
                    let how = self.text_style(run).rare_inherited().text_justify;
                    places.add_text(i, from..to, &run.glyphs, &self.ifc.text, how);
                    let visible = (from..to).rev().find(|&g| {
                        let c = run
                            .glyphs
                            .get(g)
                            .and_then(|g| self.ifc.text.get(g.cluster..));
                        !c.is_some_and(|c| c.starts_with([' ', '\t', '\n']))
                    });
                    if let Some(glyph) = visible {
                        last = (i, glyph);
                    }
                }
                Piece::Atomic(_) => {
                    places.grown = false;
                    last = (i, 0);
                }
                _ => {}
            }
        }
        let mut places = places.places;
        // Nothing grows behind the last character, and not the spaces there.
        places.retain(|p| (p.piece, p.glyphs.start) <= last);
        if let Some(p) = places.last_mut()
            && p.piece == last.0
            && p.glyphs.contains(&last.1)
        {
            p.end = false;
        }
        let count: usize = places.iter().map(Place::count).sum();
        #[expect(clippy::cast_precision_loss, reason = "the places of a line")]
        let each = free / count as f32;
        (count > 0).then_some(Stretch { places, each })
    }
}

/// True for the characters that Chromium treats like ideographs: East Asian ones, and symbols and
/// pictures that are as wide.
fn is_wide(c: char) -> bool {
    let c = u32::from(c);
    let after = WIDE.partition_point(|&(first, _)| first <= c);
    after
        .checked_sub(1)
        .and_then(|i| WIDE.get(i))
        .is_some_and(|&(_, last)| c <= last)
}

/// The characters behind which a justified line grows in Chrome 159: each code point was put
/// between two letters in a line to fill (measured, not copied).
#[rustfmt::skip]
const WIDE: &[(u32, u32)] = &[
    (0x2c7, 0x2c7), (0x2ca, 0x2cb), (0x2d9, 0x2d9), (0x2020, 0x2021), (0x2030, 0x2030),
    (0x203b, 0x203c), (0x2042, 0x2042), (0x2047, 0x2049), (0x2051, 0x2051), (0x2100, 0x2100),
    (0x2103, 0x2103), (0x2105, 0x2105), (0x2109, 0x210a), (0x2113, 0x2113), (0x2116, 0x2116),
    (0x2121, 0x2121), (0x212b, 0x212b), (0x213b, 0x213b), (0x2150, 0x2152), (0x2156, 0x215a),
    (0x2160, 0x216b), (0x2170, 0x217b), (0x217f, 0x217f), (0x2189, 0x2189), (0x2194, 0x2195),
    (0x2307, 0x2307), (0x2312, 0x2312), (0x231a, 0x231b), (0x23be, 0x23cc), (0x23ce, 0x23ce),
    (0x23e9, 0x23ec), (0x23f0, 0x23f0), (0x23f3, 0x23f3), (0x2423, 0x2423), (0x2460, 0x2492),
    (0x249c, 0x24ff), (0x25a0, 0x25a2), (0x25aa, 0x25ab), (0x25b1, 0x25b3), (0x25b6, 0x25b7),
    (0x25bc, 0x25bd), (0x25c0, 0x25c1), (0x25c6, 0x25c7), (0x25c9, 0x25c9), (0x25cb, 0x25cc),
    (0x25ce, 0x25d3), (0x25e2, 0x25e6), (0x25ef, 0x25ef), (0x25fd, 0x25fe), (0x2600, 0x2603),
    (0x2605, 0x2606), (0x260e, 0x260e), (0x2614, 0x2617), (0x261d, 0x261d), (0x2620, 0x2620),
    (0x2640, 0x2640), (0x2642, 0x2642), (0x2648, 0x2653), (0x2660, 0x266f), (0x2672, 0x267d),
    (0x267f, 0x267f), (0x2693, 0x2693), (0x2695, 0x2696), (0x26a0, 0x26a1), (0x26a7, 0x26a7),
    (0x26aa, 0x26ab), (0x26bd, 0x26be), (0x26c4, 0x26c5), (0x26ce, 0x26ce), (0x26d3, 0x26d4),
    (0x26ea, 0x26ea), (0x26f2, 0x26f3), (0x26f5, 0x26f5), (0x26f9, 0x26fa), (0x26fd, 0x26fd),
    (0x2705, 0x2705), (0x2708, 0x2708), (0x270a, 0x270d), (0x2713, 0x2713), (0x271a, 0x271a),
    (0x2728, 0x2728), (0x273f, 0x2740), (0x2744, 0x2744), (0x274c, 0x274c), (0x274e, 0x274e),
    (0x2753, 0x2757), (0x2763, 0x2764), (0x2776, 0x277f), (0x2795, 0x2797), (0x27a1, 0x27a1),
    (0x27b0, 0x27b0), (0x27bf, 0x27bf), (0x2b1a, 0x2b1c), (0x2b50, 0x2b50), (0x2b55, 0x2b55),
    (0x2e80, 0x2fdf), (0x2ff0, 0x3029), (0x3031, 0x3098), (0x309b, 0x312f), (0x3190, 0x31ef),
    (0x3200, 0x9fff), (0xf900, 0xfaff), (0xfe10, 0xfe12), (0xfe19, 0xfe19), (0xfe30, 0xfe6f),
    (0xff00, 0xff0c), (0xff0e, 0xff1a), (0xff1d, 0xff1d), (0xff1f, 0xff9d), (0xffa1, 0xffef),
    (0x16fe0, 0x16fe3), (0x16fe5, 0x16fef), (0x1b000, 0x1b2ff), (0x1f004, 0x1f004),
    (0x1f0cf, 0x1f0cf), (0x1f100, 0x1f100), (0x1f110, 0x1f129), (0x1f130, 0x1f149),
    (0x1f150, 0x1f169), (0x1f170, 0x1f189), (0x1f18e, 0x1f18e), (0x1f191, 0x1f19a),
    (0x1f1e6, 0x1f3fa), (0x1f400, 0x1f6ff), (0x1f7e0, 0x1f7eb), (0x1f7f0, 0x1f7f0),
    (0x1f900, 0x1f9ff), (0x1fa70, 0x1fa7c), (0x1fa80, 0x1fa8a), (0x1fa8e, 0x1fac6),
    (0x1fac8, 0x1fadc), (0x1fadf, 0x1faea), (0x1faef, 0x1faf8), (0x20000, 0x2ffff),
];

#[cfg(test)]
mod tests {
    use super::*;

    /// The places of `text`, one glyph for each character, behind an atomic inline if `inline`:
    /// the characters that grow, with `<` at the start and `>` at the end.
    fn places(text: &str, how: TextJustify, inline: bool) -> String {
        let glyphs: Vec<Glyph> = (text.char_indices())
            .map(|(cluster, _)| Glyph {
                id: swb_text::GlyphId(1),
                cluster,
                advance: 10.0,
                x_offset: 0.0,
                y_offset: 0.0,
            })
            .collect();
        let mut places = Places {
            places: Vec::new(),
            grown: !inline,
        };
        places.add_text(0, 0..glyphs.len(), &glyphs, text, how);
        let mut out = String::new();
        for place in &places.places {
            let c = text[glyphs[place.glyphs.start].cluster..].chars().next();
            out.extend(place.start.then_some('<'));
            out.extend(c);
            out.extend(place.end.then_some('>'));
        }
        out
    }

    #[test]
    fn spaces_and_ideographs_grow() {
        let auto = |text| places(text, TextJustify::Auto, false);
        assert_eq!(auto("a b\u{a0}c\td"), " >\u{a0}>\t>");
        // Behind a letter an ideograph grows on both sides.
        assert_eq!(auto("漢字a漢字"), "漢>字><漢>字>");
        assert_eq!(auto("a 漢"), " >漢>");
        // Characters without a width do not separate their neighbors.
        assert_eq!(auto("漢\u{200b}字"), "漢>字>");
    }

    #[test]
    fn an_atomic_inline_is_like_a_letter() {
        assert_eq!(places("漢", TextJustify::Auto, true), "<漢>");
        assert_eq!(places(" a", TextJustify::Auto, true), " >");
        assert_eq!(places("a", TextJustify::InterCharacter, true), "<a>");
    }

    #[test]
    fn text_justify_chooses_the_places() {
        assert_eq!(places("a 漢", TextJustify::None, false), "");
        assert_eq!(
            places("a b漢", TextJustify::InterCharacter, false),
            "a> >b>漢>"
        );
        assert_eq!(places("a 漢", TextJustify::InterWord, false), " >漢>");
    }

    #[test]
    fn the_table_of_wide_characters_is_in_order() {
        let mut last = 0;
        for &(first, end) in WIDE {
            assert!(last < first && first <= end, "{first:#x}");
            last = end;
        }
        assert!(is_wide('漢') && is_wide('。') && is_wide('😀'));
        assert!(!is_wide('a') && !is_wide('한') && !is_wide('é'));
    }
}
