//! Hyphens at the ends of lines (CSS Text 3 §5.4, <https://drafts.csswg.org/css-text-3/#hyphenation>).
//!
//! A line that ends behind a soft hyphen (U+00AD) shows a hyphen there. Measured in Chrome 159:
//!
//! - The hyphen has the font of the text that holds the U+00AD, without its letter spacing.
//!   `hyphenate-character` gives the text; with `auto` it is U+2010, or `-` in a font without it.
//! - It takes space: a line may end there only if the text fits with its hyphen. If it does not,
//!   the line goes on up to an end that fits, or else ends at an earlier one
//!   ([`LineBuilder::end_behind`]). If no end fits, it takes the first one.
//! - It stands directly behind the text, in front of the end edges of its inline box, and is a
//!   rectangle of its own in the client rectangles of a range that touches the end of the text.
//! - Space behind the U+00AD in the same element does not take the hyphen away. The start of
//!   another element with a space does.
//!
//! The hyphens of `hyphens: auto` come from `divided.rs`. Where a line may end with one is a
//! question of more than its width ([`LineBuilder::may_end`]).

use std::borrow::Cow;
use std::sync::Arc;

use swb_style::{ComputedStyle, Hyphens};
use swb_text::{FontContext, FontId, ShapeOptions};

use super::divided::{Division, width_to};
use super::overflow::Cut;
use super::shaping::{Piece, Run};
use super::{FIT_TOLERANCE, Group, Line, LineBuilder, LineState};
use crate::box_tree::{InlineFormattingContext, InlineItem};
use crate::fonts::{self, LineMetrics};
use crate::fragment::{Caret, Fragment, PositionedGlyph, TextFragment};
use crate::geom::Rect;

const SOFT_HYPHEN: char = '\u{ad}';
const HYPHEN: &str = "\u{2010}";
const HYPHEN_MINUS: &str = "-";

/// The most characters of `hyphenate-character` that a line shows.
const MAX_CHARS: usize = 64;

/// The most groups behind a hyphen that does not fit where a line looks for an end that fits.
/// Groups without a width can make a line as long as the text.
pub(super) const MAX_GROUPS_BEHIND: usize = 256;

/// A shaped hyphen.
#[derive(Debug)]
pub(crate) struct Hyphen {
    parts: Vec<Part>,
    pub(super) width: f32,
}

/// The characters of a hyphen in one font.
#[derive(Debug)]
struct Part {
    font: FontId,
    metrics: LineMetrics,
    glyphs: Arc<[PositionedGlyph]>,
    text: Arc<str>,
    width: f32,
}

/// A place where a line can end with a hyphen.
#[derive(Debug)]
pub(crate) struct HyphenPlace {
    /// The text piece with the end of the line, and the piece that starts the next line.
    pub(super) piece: usize,
    next: usize,
    /// The end of the text in front of the hyphen, in the context's text.
    pub(super) end: usize,
    /// The text item goes on behind it.
    inside: bool,
    /// Set if it comes from a dictionary and not from a soft hyphen.
    pub(super) in_word: Option<InWord>,
    pub(super) hyphen: Arc<Hyphen>,
}

/// The hyphen at the end of a [`Group`].
#[derive(Clone, Copy, Debug)]
pub(super) struct GroupHyphen {
    /// The text piece that it follows.
    pub(super) piece: usize,
    pub(super) width: f32,
    /// The U+00AD is inside a text node and not at its end: only then the plan of `text-wrap`
    /// knows the hyphen (Chrome 159).
    pub(super) inside: bool,
    /// Set if it comes from a dictionary and not from a soft hyphen.
    pub(super) in_word: Option<InWord>,
}

/// A [`Division`] on a line.
#[derive(Clone, Copy, Debug)]
pub(super) struct InWord {
    pub(super) division: Division,
    /// The width of the word from the place on, as far as it is in the same text item.
    rest: f32,
    /// The same of the text up to the next ordinary line break.
    rest_of_part: f32,
    /// The piece that starts the part of the text behind the last ordinary line break, if the
    /// word is in it and the part does not start its text item.
    pub(super) last_part: Option<usize>,
}

/// What the line that is filled has found out about hyphens.
#[derive(Debug, Default)]
pub(super) struct LineHyphens {
    /// The line reaches the end of this group: no hyphen in front of it has to fit.
    reached: usize,
    /// The line goes on to the end of this group and ends there, however wide it is.
    pub(super) forced: Option<usize>,
    /// The line starts inside the word that ends at this offset: then the places of the whole
    /// word do not count (see [`super::divided`]).
    pub(super) inside_word: Option<usize>,
}

impl LineHyphens {
    pub(super) fn at_start(start: usize) -> LineHyphens {
        LineHyphens {
            reached: start,
            ..LineHyphens::default()
        }
    }
}

/// The hyphen of a line that ends at a cut.
#[derive(Clone, Copy, Debug)]
pub(super) struct HyphenAtCut {
    /// The index of a [`HyphenPlace`] with the same hyphen.
    pub(super) index: usize,
    /// The end of the text in front of it, in the context's text.
    pub(super) end: usize,
}

/// The start of a line that is filled.
#[derive(Clone, Copy, Debug)]
pub(super) struct FilledTo {
    /// The first group of the line.
    pub(super) start: usize,
    /// The width of the groups so far, and the distance of the line from the content edge.
    pub(super) used: f32,
    pub(super) left: f32,
    pub(super) available: f32,
}

/// What a line does behind a group.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Behind {
    /// It goes on if the next group fits.
    GoesOn,
    /// It ends there although it is too wide.
    Ends,
    /// It ends in front of the group.
    EndsBefore,
}

/// The places of `pieces` where a line can end with a hyphen, in order: behind a soft hyphen, or
/// at one of `divisions`.
pub(super) fn places(
    fonts: &mut FontContext,
    ifc: &InlineFormattingContext,
    (runs, pieces): (&[Run], &[Piece]),
    break_before: &[bool],
    divisions: &[Division],
    scale: f32,
) -> Vec<HyphenPlace> {
    if divisions.is_empty() && !ifc.text.contains(SOFT_HYPHEN) {
        return Vec::new();
    }
    let mut out: Vec<HyphenPlace> = Vec::new();
    // The piece that starts the text behind the last ordinary line break.
    let mut part = 0;
    let mut new_line = false;
    let mut shaped: Option<(usize, Arc<Hyphen>)> = None;
    let mut last = None;
    for (next, piece) in pieces.iter().enumerate() {
        let is_text = matches!(piece, Piece::Text { .. });
        if is_text && std::mem::take(&mut new_line) {
            part = next;
        }
        if (is_text || matches!(piece, Piece::Atomic(_)))
            && break_before.get(next).copied().unwrap_or(false)
            && let Some(piece) = last
            && let Some((item, style, end)) = hyphenated_end(ifc, runs, pieces, piece, divisions)
        {
            let hyphen = match &shaped {
                Some((of, hyphen)) if *of == item => Arc::clone(hyphen),
                _ => Arc::new(shape(fonts, style, scale)),
            };
            shaped = Some((item, Arc::clone(&hyphen)));
            if end.division.is_none() {
                part = next;
            }
            out.push(HyphenPlace {
                piece,
                next,
                end: end.offset,
                inside: end.inside,
                in_word: end.division.map(|division| InWord {
                    division,
                    rest: width_to(runs, pieces, next, item, division.end),
                    rest_of_part: 0.0,
                    last_part: Some(part),
                }),
                hyphen,
            });
        } else if break_before.get(next).copied().unwrap_or(false) {
            part = next;
        }
        match piece {
            Piece::Text { .. } => last = Some(next),
            Piece::Atomic(_) => last = None,
            Piece::LineBreak(_) => {
                last = None;
                new_line = true;
            }
            _ => {}
        }
    }
    // Only the last part is of interest, if it does not start its text item.
    let starts_item = |piece: usize| match pieces.get(piece) {
        Some(Piece::Text { run, text, .. }) => (runs.get(*run))
            .and_then(|run| ifc.items.get(run.item))
            .is_none_or(
                |item| matches!(item, InlineItem::Text { range, .. } if range.start == text.start),
            ),
        _ => true,
    };
    let mut places = out.iter_mut().rev().peekable();
    let (mut rest, mut ends_part) = (0.0, true);
    for (i, piece) in pieces.iter().enumerate().rev() {
        let Piece::Text { width, .. } = piece else {
            (rest, ends_part) = (0.0, true);
            continue;
        };
        rest = width + if ends_part { 0.0 } else { rest };
        ends_part = break_before.get(i).copied().unwrap_or(false);
        let Some(place) = places.next_if(|p| p.next == i) else {
            continue;
        };
        if let Some(in_word) = &mut place.in_word {
            ends_part = false;
            in_word.rest_of_part = rest;
            in_word.last_part = (in_word.last_part).filter(|&p| p == part && !starts_item(p));
        }
    }
    out
}

/// The end of a text piece without the spaces there.
struct TextEnd {
    offset: usize,
    /// The text item goes on behind it.
    inside: bool,
    /// Set if the hyphen comes from a dictionary.
    division: Option<Division>,
}

/// The text item of text piece `piece` and the end of its text, if a line that ends there shows
/// a hyphen.
fn hyphenated_end<'a>(
    ifc: &'a InlineFormattingContext,
    runs: &[Run],
    pieces: &[Piece],
    piece: usize,
    divisions: &[Division],
) -> Option<(usize, &'a ComputedStyle, TextEnd)> {
    let Piece::Text { run, text, .. } = pieces.get(piece)? else {
        return None;
    };
    let item = runs.get(*run)?.item;
    let Some(InlineItem::Text { style, range, .. }) = ifc.items.get(item) else {
        return None;
    };
    let shown = ifc.text.get(text.clone())?.trim_end_matches(' ');
    let end = text.start + shown.len();
    let end = TextEnd {
        offset: end,
        inside: end < range.end,
        division: (divisions.binary_search_by_key(&end, |d| d.place).ok())
            .and_then(|i| divisions.get(i).copied()),
    };
    let soft =
        shown.ends_with(SOFT_HYPHEN) && style.hyphens != Hyphens::None && style.white_space.wraps();
    (soft || end.division.is_some()).then_some((item, &**style, end))
}

/// The hyphen of text in `style`.
fn shape(fonts: &mut FontContext, style: &ComputedStyle, scale: f32) -> Hyphen {
    let families = fonts::family_names(&style.font_family);
    let query = fonts::query(style, &families);
    let given = style.rare_inherited().hyphenate_character.as_deref();
    let text: Cow<'_, str> = if let Some(text) = given {
        // A control character has no glyph: Chrome shows an empty space for it.
        let shown = |c: char| if c.is_control() { ' ' } else { c };
        Cow::Owned(text.chars().take(MAX_CHARS).map(shown).collect())
    } else {
        let primary = fonts.select(&query);
        let has_hyphen = (fonts.itemize(HYPHEN, &query))
            .first()
            .is_some_and(|r| r.font == primary);
        Cow::Borrowed(if has_hyphen { HYPHEN } else { HYPHEN_MINUS })
    };
    let size = style.font_size;
    let mut parts = Vec::new();
    for run in fonts.itemize(&text, &query) {
        let text = text.get(run.range.clone()).unwrap_or_default();
        let options = ShapeOptions::default();
        let shaped = fonts::shape(fonts, run.font, size, scale, text, &options);
        let advance = f64::from(shaped.advance) * f64::from(scale);
        parts.push(Part {
            font: run.font,
            metrics: fonts::line_metrics(fonts, run.font, size, scale),
            glyphs: fonts::positioned_glyphs(&shaped).into(),
            text: Arc::from(text),
            width: super::snapped_width(0.0, advance, scale),
        });
    }
    Hyphen {
        width: parts.iter().map(|p| p.width).sum(),
        parts,
    }
}

/// The hyphen of a group in front of piece `next`, which starts a line.
pub(super) fn in_front_of(places: &[HyphenPlace], next: usize) -> Option<GroupHyphen> {
    let index = places.binary_search_by_key(&next, |p| p.next).ok()?;
    let place = places.get(index)?;
    Some(GroupHyphen {
        piece: place.piece,
        width: place.hyphen.width,
        inside: place.inside,
        in_word: place.in_word,
    })
}

impl Group {
    /// The width of the hyphen for the smallest width of the text, or `None` if the text does not
    /// end there. A dictionary divides a word only if at most one character is behind it, and its
    /// hyphen needs no space where the text can be cut anywhere (Chrome 159).
    pub(super) fn smallest_hyphen(&self) -> Option<f32> {
        match self.hyphen.and_then(|h| h.in_word) {
            Some(word) if !word.division.alone => None,
            Some(_) if self.cuttable => Some(0.0),
            _ => Some(self.hyphen_width()),
        }
    }

    /// What a line that ends behind the group needs more than the text.
    pub(super) fn hyphen_width(&self) -> f32 {
        self.hyphen.map_or(0.0, |h| h.width)
    }

    /// The same for the question whether the line fits: with a hyphen, a line gets no tolerance
    /// (Chrome 159).
    pub(super) fn hyphen_need(&self) -> f32 {
        self.hyphen.map_or(0.0, |h| h.width + FIT_TOLERANCE)
    }
}

impl LineBuilder<'_, '_> {
    /// True if the line may end behind `groups[index]`, apart from the width of the hyphen;
    /// `end` is its width there without the hyphen. The places of dictionaries have
    /// conditions (Chrome 159):
    ///
    /// - The word itself does not fit. If only the text behind it does not, such as a comma, it
    ///   moves to the next line. This does not count if an inline box ends behind it.
    /// - The last word of a paragraph moves to the next line first. This does not count if an
    ///   inline box or an image starts in front of it.
    /// - A soft hyphen in the same word comes first (CSS Text 3 §5.4).
    fn may_end(
        &self,
        groups: &[Group],
        index: usize,
        line: &FilledTo,
        hyphens: &LineHyphens,
        end: f32,
    ) -> bool {
        let in_word = |i: usize| groups.get(i).and_then(|g| g.hyphen).map(|h| h.in_word);
        let Some(Some(place)) = in_word(index) else {
            return true;
        };
        if self.planned.binary_search(&(index + 1)).is_ok() {
            return true;
        }
        let starts =
            |piece: usize| (groups.get(line.start)).is_some_and(|g| g.pieces.start >= piece);
        let fits = |rest: f32| end + rest <= line.available;
        hyphens.inside_word != Some(place.division.word.1)
            && (!fits(place.rest) || fits(place.rest_of_part))
            && place.last_part.is_none_or(starts)
            && !(index > line.start && matches!(in_word(index - 1), Some(None)))
    }

    /// What the line does behind `groups[index]`, which is `extent` wide (with the part of it
    /// that hangs).
    pub(super) fn behind(
        &self,
        groups: &[Group],
        index: usize,
        line: &FilledTo,
        extent: (f32, f32),
        hyphens: &mut LineHyphens,
    ) -> Behind {
        let Some(group) = groups.get(index).filter(|g| g.hyphen.is_some()) else {
            return Behind::GoesOn;
        };
        if hyphens.forced == Some(index) {
            return Behind::Ends;
        }
        if index < hyphens.reached {
            return Behind::GoesOn;
        }
        let end = line.used + extent.0 - extent.1;
        let may_end = self.may_end(groups, index, line, hyphens, end);
        if may_end && end + group.hyphen_need() <= line.available {
            return Behind::GoesOn;
        }
        let from = FilledTo {
            used: line.used + extent.0,
            ..*line
        };
        if let Some(end) = self.end_from(groups, index + 1, &from, hyphens) {
            hyphens.reached = end;
            return Behind::GoesOn;
        }
        if index > line.start {
            return Behind::EndsBefore;
        }
        // The first group: the line ends at the first end, or is cut anywhere.
        let in_word = group.hyphen.is_some_and(|h| h.in_word.is_some());
        if may_end && !(in_word && group.cuttable) {
            return Behind::Ends;
        }
        let end = self.first_end(groups, index + 1, &from, hyphens, group.cuttable);
        hyphens.reached = end;
        hyphens.forced = Some(end);
        Behind::GoesOn
    }

    /// The first group from `groups[index]` on where a line can end and fits: then the groups in
    /// front of it need no end that fits.
    fn end_from(
        &self,
        groups: &[Group],
        index: usize,
        line: &FilledTo,
        hyphens: &LineHyphens,
    ) -> Option<usize> {
        let mut used = line.used;
        let behind = groups.iter().enumerate().skip(index);
        for (i, group) in behind.take(MAX_GROUPS_BEHIND) {
            let (width, trailing) =
                self.group_extent(group, line.left + used, line.available - used);
            let end = used + width - trailing;
            if end > line.available {
                return None;
            }
            if end + group.hyphen_need() <= line.available
                && self.may_end(groups, i, line, hyphens, end)
            {
                return Some(i);
            }
            used += width;
        }
        None
    }

    /// The first group from `groups[index]` on where a line can end, however wide it is. With
    /// `cut`, the line can be cut anywhere: no hyphen of a dictionary is an end then, and a
    /// group that does not fit is enough.
    fn first_end(
        &self,
        groups: &[Group],
        index: usize,
        line: &FilledTo,
        hyphens: &LineHyphens,
        cut: bool,
    ) -> usize {
        let mut used = line.used;
        let mut last = index.saturating_sub(1);
        let behind = groups.iter().enumerate().skip(index);
        for (i, group) in behind.take(MAX_GROUPS_BEHIND) {
            last = i;
            let (width, trailing) = self.group_extent(group, line.left + used, f32::INFINITY);
            let end = used + width - trailing;
            let automatic = group.hyphen.is_some_and(|h| h.in_word.is_some());
            if if cut {
                !automatic || end > line.available
            } else {
                self.may_end(groups, i, line, hyphens, end)
            } {
                break;
            }
            used += width;
        }
        last
    }

    /// Cuts the line of the groups `start..end`, which is `width` wide and does not fit in
    /// `room`, if it can be cut: at the last cut where its start fits, or else at the first
    /// one. Returns the new end of the line and the cut with the width of the last group in
    /// front of it, and whether the line is still too wide.
    pub(super) fn cut_line(
        &self,
        groups: &[Group],
        (start, end): (usize, usize),
        at: f32,
        width: f32,
        room: f32,
    ) -> Option<(usize, (Cut, f32), bool)> {
        let line = groups.get(start..end)?;
        let (first, last) = (line.first()?, line.last()?);
        let whole = Group {
            pieces: first.pieces.start..last.pieces.end,
            head: first.head,
            cuttable: line.iter().any(|g| g.cuttable),
            ..Group::default()
        };
        let cuts = self.cuts(&whole, at, room);
        let fits = room_for_cut(last, width, room);
        let cut = cuts.iter().rev().find(|(_, before)| *before <= fits);
        let &(cut, before) = cut.or(cuts.first())?;
        let index = line.iter().position(|g| cut.piece < g.pieces.end)?;
        let in_front: f32 = line.iter().take(index).map(|g| g.width).sum();
        Some((start + index + 1, (cut, before - in_front), before > room))
    }

    /// The hyphen at the end of `line`, and the text piece that it stands behind.
    pub(super) fn hyphen_of(&self, groups: &[Group], line: &Line) -> Option<(usize, HyphenAtCut)> {
        let hyphens = &self.shaped.hyphens;
        if let Some((cut, _)) = line.tail {
            let is_text =
                |&i: &usize| matches!(self.shaped.pieces.get(i), Some(Piece::Text { .. }));
            let piece = match cut.glyph {
                Some(_) => cut.piece,
                None => (0..cut.piece).rev().find(is_text)?,
            };
            return Some((piece, line.hyphen?));
        }
        let last = groups.get(line.groups.end.checked_sub(1)?)?;
        let piece = last.hyphen?.piece;
        let index = hyphens.binary_search_by_key(&piece, |p| p.piece).ok()?;
        let end = hyphens.get(index)?.end;
        Some((piece, HyphenAtCut { index, end }))
    }

    /// Places `hyphen` at the end of a line.
    pub(super) fn place_hyphen(&mut self, state: &mut LineState, hyphen: HyphenAtCut) {
        let Some(place) = self.shaped.hyphens.get(hyphen.index) else {
            return;
        };
        let Some(Piece::Text { run, .. }) = self.shaped.pieces.get(place.piece) else {
            return;
        };
        let Some(run) = self.shaped.runs.get(*run) else {
            return;
        };
        let Some(InlineItem::Text {
            node,
            range,
            source,
            style,
        }) = self.ifc.items.get(run.item)
        else {
            return;
        };
        let (baseline, _) = state.parent();
        // Both edges are at the end of the text, so a range that touches it has the rectangle.
        let offset = (source.as_ref()).map(|map| map.node_offset(hyphen.end - range.start));
        for part in &place.hyphen.parts {
            let metrics = &part.metrics;
            let carets: Vec<Caret> = (offset.iter())
                .flat_map(|&offset| [0.0, part.width].map(|x| Caret { offset, x }))
                .collect();
            let height = metrics.ascent + metrics.descent;
            state.push_child(Fragment::Text(TextFragment {
                node: *node,
                style: Arc::clone(style),
                rect: Rect::new(state.x, baseline - metrics.ascent, part.width, height),
                baseline: metrics.ascent,
                font: part.font,
                font_size: style.font_size,
                glyphs: Arc::clone(&part.glyphs),
                symbol: None,
                text: Arc::clone(&part.text),
                carets: carets.into(),
                line_top: 0.0,
                line_height: height,
                root: Some(metrics.decoration_base(metrics.ascent)),
                ellipsized: false,
                hyphen: true,
            }));
            state.x += part.width;
        }
    }

    /// The least width of a line that starts with `groups[start]`, `indent` included, if that
    /// group ends with a hyphen: a later end of the text can need less.
    pub(super) fn least_width_with_hyphen(
        &self,
        groups: &[Group],
        start: usize,
        indent: f32,
    ) -> Option<f32> {
        groups.get(start)?.hyphen?;
        let mut used = indent;
        let mut least = f32::INFINITY;
        for group in groups.iter().skip(start).take(MAX_GROUPS_BEHIND) {
            let (width, trailing) = self.group_extent(group, used, f32::INFINITY);
            let end = used + width - trailing;
            if end >= least {
                break;
            }
            least = least.min(end + group.hyphen_width());
            used += width;
        }
        Some(least)
    }
}

/// The room for the text of a line that does not fit and is cut; `group` is its last group. If
/// only its soft hyphen does not fit, the text leaves room for it (Chrome 159).
fn room_for_cut(group: &Group, width: f32, room: f32) -> f32 {
    if width <= room && group.hyphen.is_some_and(|h| h.in_word.is_none()) {
        room - group.hyphen_need()
    } else {
        room
    }
}
