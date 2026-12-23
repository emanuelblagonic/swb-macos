//! The bounds of the comparison of long texts (ADR 0066 section 8).
//!
//! `icu_collator` takes time in proportion to the square of the length in
//! three cases: an equal prefix without a place where it can start (marks,
//! or digits with `numeric`), a long run of combining marks, and it cannot
//! stop in the middle of a comparison. So long texts get here first:
//!
//! - [`starts`] skips the equal prefix up to a boundary near the first
//!   difference. The weights of the skipped text are the same on both
//!   sides, so the order does not change.
//! - [`decided`] compares only the first units after that, if the letters
//!   there differ.
//! - [`thin`] drops the marks of a run after the first [`MARKS`]. Chromium
//!   compares all of them.

use std::borrow::Cow;
use std::cmp::Ordering;

use swb_js_text::unicode::normalize::is_non_starter;
use swb_js_text::{Str16, String16, is_lead_surrogate, is_trail_surrogate};

/// The code units of texts that the crate compares as they are.
pub(super) const SHORT: usize = 256;

/// The code units of the texts that [`decided`] looks at.
const PROBE: usize = 512;

/// The combining marks of one character that are compared.
const MARKS: usize = 256;

/// The code units before the first difference that [`near_boundary`] looks
/// at.
const CONTEXT: usize = 128;

/// The code units before the first difference where a comparison can start
/// at any letter: more than the longest contraction. If the start is in the
/// middle of a contraction (`j` of the Croatian `lj`), both texts have the
/// same wrong weights there and the right ones long before the difference.
const MARGIN: usize = 32;

/// The digits that `icu_collator` compares as one number with `numeric`.
const NUMBER: usize = 254;

/// The number of equal code units in the ranges `from..to` of two texts,
/// before the first difference.
pub(super) fn same_units(left: Str16<'_>, right: Str16<'_>, from: usize, to: usize) -> usize {
    fn count<A: Copy + Into<u16>, B: Copy + Into<u16>>(left: &[A], right: &[B]) -> usize {
        let pairs = left.iter().zip(right);
        pairs
            .take_while(|(a, b)| -> bool { (**a).into() == (**b).into() })
            .count()
    }
    match (left.slice(from, to), right.slice(from, to)) {
        (Some(Str16::Latin1(a)), Some(Str16::Latin1(b))) => count(a, b),
        (Some(Str16::Latin1(a)), Some(Str16::Wide(b))) => count(a, b),
        (Some(Str16::Wide(a)), Some(Str16::Latin1(b))) => count(a, b),
        (Some(Str16::Wide(a)), Some(Str16::Wide(b))) => count(a, b),
        _ => 0,
    }
}

/// The code units from which two texts are compared, whose first difference
/// is at `at`.
pub(super) fn starts(
    left: Str16<'_>,
    right: Str16<'_>,
    at: usize,
    numeric: bool,
) -> (usize, usize) {
    // Not in the middle of a surrogate pair.
    let split = at > 0 && left.get(at - 1).is_some_and(is_lead_surrogate);
    let at = at - usize::from(split);
    let mark = |text: Str16<'_>| {
        text.code_point_at(at)
            .is_some_and(|(cp, _)| is_non_starter(cp))
    };
    let (mut base, mut marks) = (at, 0);
    while let Some((cp, start)) = left.code_point_before(base)
        && is_non_starter(cp)
    {
        (base, marks) = (start, marks + 1);
    }
    if marks >= MARKS {
        // The other marks of the character do not count (`thin`).
        return (after_marks(left, at), after_marks(right, at));
    }
    if (marks > 0 || mark(left) || mark(right))
        && let Some((_, start)) = left.code_point_before(base)
    {
        base = start;
    }
    let start = if numeric && digit_before(left, base) {
        number_start(left, base)
    } else {
        near_boundary(left, base)
    };
    (start, start)
}

/// The index after the marks that start at `at`.
fn after_marks(text: Str16<'_>, mut at: usize) -> usize {
    while let Some((cp, next)) = text.code_point_at(at)
        && is_non_starter(cp)
    {
        at = next;
    }
    at
}

/// Whether the code unit before `at` is a digit of any script (or another
/// number sign, which the crate does not read as a digit).
fn digit_before(text: Str16<'_>, at: usize) -> bool {
    let unit = at.checked_sub(1).and_then(|before| text.get(before));
    let char = unit.and_then(|unit| char::from_u32(unit.into()));
    char.is_some_and(char::is_numeric)
}

/// The start of the number before `at` as the crate reads a run of digits:
/// zeros are skipped, then [`NUMBER`] digits are one number, and so on. The
/// zeros of other scripts are not known here: a number of more than
/// [`NUMBER`] digits that starts with them can be cut at another place.
fn number_start(text: Str16<'_>, at: usize) -> usize {
    let mut start = at;
    while digit_before(text, start) {
        start -= 1;
    }
    loop {
        while start < at && text.get(start) == Some(0x30) {
            start += 1;
        }
        if start == at {
            // Only zeros: the last one stays, because a number with no
            // other digit is a zero, not nothing.
            return at - 1;
        }
        // At the end of a number the next one can be empty.
        if at - start < NUMBER {
            return start;
        }
        start += NUMBER;
        if start == at {
            return at;
        }
    }
}

/// A boundary before `at`: a space or a comma near it, which no language
/// contracts with other characters, or a letter more than [`MARGIN`] units
/// before it.
fn near_boundary(text: Str16<'_>, at: usize) -> usize {
    let first = at.saturating_sub(CONTEXT);
    let separator = |unit: Option<u16>| matches!(unit, Some(0x20 | 0x0a | 0x2c | 0x3b));
    if let Some(found) = (first..at).rev().find(|&i| separator(text.get(i))) {
        return found;
    }
    let Some(last) = at.checked_sub(MARGIN) else {
        return 0;
    };
    let starter = |index: usize| {
        let trail = index > 0
            && text.get(index).is_some_and(is_trail_surrogate)
            && text.get(index - 1).is_some_and(is_lead_surrogate);
        !trail
            && text
                .code_point_at(index)
                .is_some_and(|(cp, _)| !is_non_starter(cp))
    };
    let Some(found) = (first..=last).rev().find(|&i| starter(i)) else {
        return at;
    };
    // A run of one letter can be a run of contractions of two (`aa` in
    // Danish): start at the first letter of one.
    let unit = text.get(found);
    let mut run = found;
    while run > 0 && text.get(run - 1) == unit {
        run -= 1;
    }
    found - (found - run) % 2
}

/// The order of two long texts if the letters in their first units decide
/// it. `compare` is the comparison.
pub(super) fn decided(
    left: Str16<'_>,
    right: Str16<'_>,
    numeric: bool,
    compare: &impl Fn(Str16<'_>, Str16<'_>) -> Ordering,
) -> Option<Ordering> {
    // The last units of a part can be a piece of a contraction: two parts
    // of different length must give the same order.
    let order = decided_by(left, right, PROBE, numeric, compare)?;
    let other = decided_by(left, right, PROBE - MARGIN, numeric, compare)?;
    (order == other).then_some(order)
}

/// The order that the first `length` units decide, whatever follows them.
/// U+FFFF sorts after all characters, U+FFFE before them (UTS #35 part 5,
/// "Root Collation"), and a part of a text sorts before the whole text.
fn decided_by(
    left: Str16<'_>,
    right: Str16<'_>,
    length: usize,
    numeric: bool,
    compare: &impl Fn(Str16<'_>, Str16<'_>) -> Ordering,
) -> Option<Ordering> {
    let bounds = |text: Str16<'_>| -> Option<(String16, String16)> {
        let mut end = length.min(text.len());
        let whole = end == text.len();
        // Not in the middle of a surrogate pair or of a number.
        if !whole && text.get(end - 1).is_some_and(is_lead_surrogate) {
            end -= 1;
        }
        while !whole && numeric && digit_before(text, end) {
            end -= 1;
        }
        let low = text.slice(0, end)?.to_string16();
        let mut high = low.clone();
        high.push(if whole { 0xfffe } else { 0xffff });
        Some((low, high))
    };
    let (left, right) = (bounds(left)?, bounds(right)?);
    if compare(left.1.as_str16(), right.0.as_str16()) == Ordering::Less {
        return Some(Ordering::Less);
    }
    if compare(left.0.as_str16(), right.1.as_str16()) == Ordering::Greater {
        return Some(Ordering::Greater);
    }
    None
}

/// The text without the marks of each run after the first [`MARKS`]. The
/// text starts with a character that is not a mark, or the marks at its
/// start are a run.
pub(super) fn thin(text: Str16<'_>) -> Cow<'_, [u16]> {
    let Str16::Wide(units) = text else {
        // Latin-1 has no combining marks.
        return Cow::Owned(text.units().collect());
    };
    let mut out: Option<Vec<u16>> = None;
    let (mut at, mut marks) = (0, 0);
    while let Some((cp, next)) = text.code_point_at(at) {
        marks = if is_non_starter(cp) { marks + 1 } else { 0 };
        if marks > MARKS {
            out.get_or_insert_with(|| units[..at].to_vec());
        } else if let Some(out) = &mut out {
            out.extend_from_slice(&units[at..next]);
        }
        at = next;
    }
    out.map_or(Cow::Borrowed(units), Cow::Owned)
}
