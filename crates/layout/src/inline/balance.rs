//! `text-wrap: balance` and `text-wrap: pretty` (CSS Text 4 §5.2,
//! <https://www.w3.org/TR/css-text-4/#text-wrap-style>): where the lines of
//! a paragraph break, which is the text between two forced breaks here. The
//! specification leaves the algorithm open. The rules are fitted to the line
//! breaks of Chromium 148 (213 paragraph and width pairs of
//! `tools/probes/css-videojs-2a.json`, cases `wrap-*`) and of Chrome 159 (about 12,000 paragraphs, most of them random and
//! beside floats; ADR 0221), and are not Chromium's algorithm:
//!
//! - `balance`: a paragraph of two to [`MAX_BALANCED_LINES`] lines (as
//!   greedy breaking gives them) breaks where the sum of the squares of the
//!   free space of its lines is smallest; a single word on the last line
//!   costs [`ONE_WORD_COST`] more. A longer paragraph breaks as with `auto`.
//!   Only the text up to the first forced break is balanced, and with
//!   `-webkit-line-clamp` only the lines that show.
//! - `pretty`: only if the last line of the greedy breaks is one word
//!   narrower than a third of the available width (an orphan), or if the two
//!   lines in front of it end with a hyphen, the last
//!   [`PRETTY_LINES`] lines break again in the same way, but the free space
//!   of the last line does not count, and a single word on it costs
//!   [`ORPHAN_COST`]. Beside floats that leave more than one width, only
//!   the lines from the last of these widths on break again.
//! - A hyphen at the end of a line costs something in both ([`HYPHEN_COST`],
//!   [`LAST_HYPHEN`]; the fit of 800 paragraphs, 95 % of them as in Chrome),
//!   but one behind the last character of an element is not known to the
//!   plan. The parts of a word between soft hyphens are words of their own
//!   for the orphan and for [`MIN_WORDS`], but not for the cost of a single
//!   word.
//! - A line that goes below the floats because its first word does not fit
//!   beside them: both keep the greedy breaks of that paragraph.
//!
//! The search keeps one best way to each break position, with its number
//! of lines: the lines beside a float have less space ([`Room`]), and which
//! ones those are follows from the best way so far. An exact search over
//! positions and numbers of lines gives other breaks than Chrome.
//!
//! Both work on the unbreakable groups of the line builder and plan the
//! groups that start a line. A paragraph of more than [`MAX_GROUPS`]
//! groups, or a line of more than [`MAX_LINE_GROUPS`], is not planned (the
//! work is bounded by their product).

use swb_style::TextWrapStyle;

use super::FIT_TOLERANCE;

/// The most lines that `balance` balances.
pub(super) const MAX_BALANCED_LINES: usize = 6;
/// The number of lines at the end of a paragraph that `pretty` breaks
/// again.
const PRETTY_LINES: usize = 4;
/// What one word on the last line costs in `balance`, in square px: as much
/// as 100 px of free space on a line (Chrome 159, in all font sizes).
const ONE_WORD_COST: f64 = 10_000.0;
/// The same in `pretty`.
const ORPHAN_COST: f64 = 50_000.0;
/// What a hyphen at the end of a line costs, in square px for each px of the available width.
const HYPHEN_COST: f64 = 40.0;
/// What a hyphen in front of the last line costs more in `pretty`, in hyphens.
const LAST_HYPHEN: f64 = 3.0;
/// A paragraph of fewer words may end with one word on its last line. The
/// floats at its start count as words.
const MIN_WORDS: usize = 4;
/// The most groups of a paragraph that are planned.
pub(super) const MAX_GROUPS: usize = 4096;
/// The most groups on one line that are planned.
const MAX_LINE_GROUPS: usize = 256;
/// A last line narrower than this part of the width is an orphan.
const ORPHAN_FRACTION: f32 = 1.0 / 3.0;

/// What the planner needs of a group.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Item {
    /// The width of the group with its trailing space.
    pub(super) width: f32,
    /// The width of the trailing space, which a line end removes.
    pub(super) trailing: f32,
    /// The width of the hyphen that a line end adds.
    pub(super) hyphen: f32,
    /// The plan knows the hyphen: it counts its width and [`HYPHEN_COST`].
    pub(super) planned: bool,
    /// A dictionary divides a word behind the group.
    pub(super) divided: Option<Divided>,
}

/// A word that a dictionary divides.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Divided {
    /// Any word but the last one: a line ends at the last place that fits, if the whole word does
    /// not fit.
    Word,
    /// The last word: it goes to the next line first.
    LastWord,
}

impl Item {
    /// The width of the group at the end of a line.
    pub(super) fn at_end(&self) -> f32 {
        self.width - self.trailing + self.hyphen
    }
}

/// The space that the lines of a paragraph have.
#[derive(Clone, Debug)]
pub(super) struct Room {
    /// The width of the container.
    pub(super) width: f32,
    /// The text indent of the first line.
    pub(super) indent: f32,
    /// The widths of the lines at the start that are beside floats.
    pub(super) beside: Vec<f32>,
    /// The first line from which on the floats leave only one width.
    pub(super) one_width: usize,
    /// The number of floats at the start, if the container starts here.
    pub(super) leading_floats: usize,
    /// True if floats were there before the container: then a text of few
    /// words is not balanced beside them.
    pub(super) earlier_floats: bool,
    /// The number of lines that `-webkit-line-clamp` shows from here on.
    pub(super) clamp: Option<usize>,
}

impl Room {
    /// The width for the content of line `line`.
    fn of_line(&self, line: usize) -> f32 {
        let width = self.beside.get(line).copied().unwrap_or(self.width);
        width - if line == 0 { self.indent } else { 0.0 }
    }

    /// The place of a line that starts with `first`, at `line` or below:
    /// where the floats leave enough space for that group.
    fn place(&self, first: Item, line: usize) -> usize {
        let need = first.at_end() - FIT_TOLERANCE;
        (line..self.beside.len())
            .find(|&l| need <= self.of_line(l))
            .unwrap_or(line.max(self.beside.len()))
    }
}

/// True if the greedy lines of `items` go on below the lines beside floats
/// in `room`, and not because a word fits beside no float.
pub(super) fn goes_on_below(items: &[Item], room: &Room) -> bool {
    let base = greedy(items, room);
    !goes_around(&base) && base.last().is_some_and(|s| s.1 >= room.beside.len())
}

/// The groups that start the later lines of the paragraph `items`, in a
/// container with the style `style`: none where the greedy breaks stay.
pub(super) fn plan(items: &[Item], room: &Room, style: TextWrapStyle) -> Vec<usize> {
    let base = greedy(items, room);
    if items.len() > MAX_GROUPS || goes_around(&base) {
        return Vec::new();
    }
    let planned = match style {
        TextWrapStyle::Balance => balance(items, &base, room),
        TextWrapStyle::Pretty => pretty(items, &base, room),
        _ => None,
    };
    (planned.into_iter().flatten()).filter(|&s| s > 0).collect()
}

/// True if a line goes below the floats because its first word does not fit
/// beside them: then the greedy breaks stay.
fn goes_around(base: &[Start]) -> bool {
    base.windows(2).any(|w| w[1].1 != w[0].1 + 1)
}

/// Where a line starts: the index of its first group, and its place
/// ([`Room::place`]).
type Start = (usize, usize);

/// The greedy lines of `items`.
fn greedy(items: &[Item], room: &Room) -> Vec<Start> {
    let mut starts = Vec::new();
    let mut used = 0.0;
    let mut place = 0;
    // The line reaches the end of this group: no hyphen in front of it has to fit.
    let mut reached = 0;
    for (i, item) in items.iter().enumerate() {
        let available = room.of_line(place) + FIT_TOLERANCE;
        let last_word = starts_last_word(items, i);
        let mut fits = if last_word {
            let word = items.get(i..).unwrap_or_default();
            used + word.iter().map(|i| i.width).sum::<f32>() <= available
        } else {
            i < reached || used + item.at_end() <= available
        };
        if !fits
            && item.hyphen > 0.0
            && !last_word
            && let Some(end) = end_behind(items, i, used, available)
        {
            (fits, reached) = (true, end);
        }
        if i == 0 || !fits {
            place = room.place(*item, if i == 0 { 0 } else { place + 1 });
            starts.push((i, place));
            used = 0.0;
        }
        used += item.width;
    }
    starts
}

/// The first group behind `items[index]` where a line can end and fits in `available`. `used` is
/// the width in front of `items[index]`.
fn end_behind(items: &[Item], index: usize, mut used: f32, available: f32) -> Option<usize> {
    for (i, item) in items.iter().enumerate().skip(index).take(MAX_LINE_GROUPS) {
        if used + item.width - item.trailing > available {
            return None;
        }
        if used + item.at_end() <= available {
            return Some(i);
        }
        used += item.width;
    }
    None
}

/// True if group `index` is the first part of a divided last word.
fn starts_last_word(items: &[Item], index: usize) -> bool {
    let in_last_word =
        |i: usize| (items.get(i)).is_some_and(|item| item.divided == Some(Divided::LastWord));
    in_last_word(index) && !index.checked_sub(1).is_some_and(in_last_word)
}

/// True if the groups from `from` on are parts of one word.
fn is_one_word(items: &[Item], from: usize) -> bool {
    let inside = from..items.len().saturating_sub(1);
    (items.get(inside)).is_some_and(|parts| parts.iter().all(|i| i.hyphen > 0.0))
}

/// The new breaks of `balance`, for the paragraph at the start of the
/// container.
fn balance(items: &[Item], base: &[Start], room: &Room) -> Option<Vec<usize>> {
    // The lines after a clamped one keep their breaks.
    let shown = room.clamp.filter(|&n| n < base.len());
    let (items, lines) = match shown {
        Some(n) => (items.get(..base.get(n)?.0)?, n),
        None => (items, base.len()),
    };
    if !(2..=MAX_BALANCED_LINES).contains(&lines) {
        return None;
    }
    let few = items.len() + room.leading_floats < MIN_WORDS;
    if few && room.earlier_floats && !room.beside.is_empty() {
        return None;
    }
    let last = LastLine {
        counts: true,
        one_word: if few { 0.0 } else { ONE_WORD_COST },
        hyphen_before: 0.0,
        own_line: false,
    };
    let first = base.first()?.1;
    let mut starts = split(items, room, first, last)?;
    if starts.len() < lines {
        // Possible only if the last word is divided. It starts a line then, as in greedy breaks.
        let last = LastLine {
            own_line: true,
            ..last
        };
        starts = split(items, room, first, last)?;
    }
    if starts.len() > lines {
        return None;
    }
    if shown.is_some() {
        starts.push(items.len());
    }
    Some(starts)
}

/// The new breaks of `pretty`, if the last greedy line is an orphan and all
/// lines show.
fn pretty(items: &[Item], base: &[Start], room: &Room) -> Option<Vec<usize>> {
    let lines = base.len();
    let (last, place) = *base.last()?;
    if lines < 2 || items.len() < MIN_WORDS || room.clamp.is_some_and(|n| n < lines) {
        return None;
    }
    let (end, parts) = items.get(last..)?.split_last()?;
    let one_word = parts.iter().all(|i| i.divided.is_some());
    let width = parts.iter().map(|i| i.width).sum::<f32>() + end.at_end();
    let orphan = one_word && width < room.of_line(place) * ORPHAN_FRACTION;
    let hyphen_before =
        |start: &Start| (start.0.checked_sub(1)).is_some_and(|i| items[i].hyphen > 0.0);
    let two_hyphens = lines > 2 && base.iter().rev().take(2).all(hyphen_before);
    if !orphan && !two_hyphens {
        return None;
    }
    let changed = base.partition_point(|&(_, place)| place < room.one_width);
    let first = lines.saturating_sub(PRETTY_LINES).max(changed);
    let (from, place) = *base.get(first)?;
    let last = LastLine {
        counts: false,
        one_word: ORPHAN_COST,
        hyphen_before: LAST_HYPHEN,
        own_line: false,
    };
    let tail = split(items.get(from..)?, room, place, last).filter(|s| s.len() <= lines - first)?;
    let mut starts: Vec<usize> = base.iter().take(first).map(|s| s.0).collect();
    starts.extend(tail.into_iter().map(|s| s + from));
    Some(starts)
}

/// The best way to a break position.
#[derive(Clone, Copy)]
struct Way {
    cost: f64,
    /// The number of lines up to the position.
    lines: usize,
    /// The place of the line that starts there.
    place: usize,
    /// Where the last of them starts.
    from: usize,
}

/// What a last line costs: its free space or nothing, and something more if
/// it has one word.
#[derive(Clone, Copy)]
struct LastLine {
    counts: bool,
    one_word: f64,
    /// The hyphens that one in front of it costs more.
    hyphen_before: f64,
    /// A dictionary divides the last word only if the word starts a line.
    own_line: bool,
}

/// Splits `items` into lines, the first at the place `place`, with the
/// smallest sum of the squares of the free space. A line of one group may be
/// too wide. The result holds the group where each line starts.
fn split(items: &[Item], room: &Room, place: usize, last: LastLine) -> Option<Vec<usize>> {
    let end = items.len();
    let hyphen_cost = HYPHEN_COST * f64::from(room.width);
    let mut ways: Vec<Option<Way>> = vec![None; end + 1];
    ways[0] = Some(Way {
        cost: 0.0,
        lines: 0,
        place,
        from: 0,
    });
    for to in 1..=end {
        let Item {
            trailing,
            hyphen,
            planned,
            divided,
            ..
        } = items[to - 1];
        let in_last_word = last.own_line && divided == Some(Divided::LastWord);
        let mut width = if planned { f64::from(hyphen) } else { 0.0 } - f64::from(trailing);
        let mut best: Option<Way> = None;
        for from in (0..to).rev().take(MAX_LINE_GROUPS) {
            width += f64::from(items[from].width);
            if to - from > 1 && width > f64::from(room.width + FIT_TOLERANCE - room.indent.min(0.0))
            {
                break;
            }
            let Some(way) = ways[from] else {
                continue;
            };
            let free = f64::from(room.of_line(way.place)) - width;
            // Chrome takes a line that only its unplanned hyphen makes too wide, and shows none.
            let least = if planned {
                -FIT_TOLERANCE
            } else {
                hyphen - FIT_TOLERANCE
            };
            if to - from > 1 && free < f64::from(least) {
                continue;
            }
            if in_last_word && items[from].divided != divided {
                continue;
            }
            let mut total = way.cost;
            if to < end || last.counts {
                total += free * free;
            }
            if planned {
                total += hyphen_cost;
            }
            if to == end && from > 0 && items[from - 1].planned {
                total += last.hyphen_before * hyphen_cost;
            }
            if to == end && is_one_word(items, from) {
                total += last.one_word;
            }
            if best.is_none_or(|b| total < b.cost) {
                best = Some(Way {
                    cost: total,
                    lines: way.lines + 1,
                    place: way.place + 1,
                    from,
                });
            }
        }
        if let (Some(way), Some(next)) = (best.as_mut(), items.get(to)) {
            way.place = room.place(*next, way.place);
        }
        ways[to] = best;
    }
    let mut starts = Vec::new();
    let mut at = end;
    while at > 0 {
        at = ways[at]?.from;
        starts.push(at);
    }
    starts.reverse();
    Some(starts)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The groups of a text: each word with a space of 4.453125 px after it
    /// (Arial 16 px as Chromium measured it), the last one without.
    fn words(list: &[(&str, f32)]) -> Vec<Item> {
        const SPACE: f32 = 4.453_125;
        list.iter()
            .enumerate()
            .map(|(i, (_, w))| {
                let last = i + 1 == list.len();
                Item {
                    width: w + if last { 0.0 } else { SPACE },
                    trailing: if last { 0.0 } else { SPACE },
                    hyphen: 0.0,
                    planned: false,
                    divided: None,
                }
            })
            .collect()
    }

    /// Lines of `width` without floats.
    fn room(width: f32) -> Room {
        Room {
            width,
            indent: 0.0,
            beside: Vec::new(),
            one_width: 0,
            leading_floats: 0,
            earlier_floats: false,
            clamp: None,
        }
    }

    /// Words of 50 px with spaces of 10 px.
    fn even_words(count: usize) -> Vec<Item> {
        let mut items = vec![
            Item {
                width: 60.0,
                trailing: 10.0,
                hyphen: 0.0,
                planned: false,
                divided: None,
            };
            count
        ];
        if let Some(last) = items.last_mut() {
            (last.width, last.trailing) = (50.0, 0.0);
        }
        items
    }

    #[test]
    fn lines_beside_a_float_have_its_width() {
        // Two lines of three words, then lines of five.
        let beside = Room {
            beside: vec![180.0, 180.0],
            one_width: 2,
            earlier_floats: true,
            ..room(300.0)
        };
        let places = greedy(&even_words(12), &beside);
        assert_eq!(places, [(0, 0), (3, 1), (6, 2), (11, 3)]);
        assert!(goes_on_below(&even_words(12), &beside));
        assert!(!goes_on_below(&even_words(6), &beside));
        // The last word is alone: of the four lines only those below the
        // float may break again.
        let pretty = plan(&even_words(12), &beside, TextWrapStyle::Pretty);
        assert_eq!(sizes(&pretty, 12), [3, 3, 4, 2]);
    }

    #[test]
    fn a_word_that_is_too_wide_goes_below_the_float() {
        let mut items = even_words(8);
        items[3].width = 200.0;
        let beside = Room {
            beside: vec![180.0; 3],
            earlier_floats: true,
            ..room(300.0)
        };
        assert_eq!(beside.place(items[3], 1), 3);
        // Then the greedy breaks stay, and longer floats do not matter.
        assert!(!goes_on_below(&items, &beside));
        for style in [TextWrapStyle::Balance, TextWrapStyle::Pretty] {
            assert_eq!(plan(&items, &beside, style), Vec::<usize>::new());
        }
    }

    #[test]
    fn few_words_beside_an_earlier_float_are_not_balanced() {
        let of = |count, earlier_floats| {
            let beside = Room {
                beside: vec![130.0; 3],
                earlier_floats,
                ..room(300.0)
            };
            plan(&even_words(count), &beside, TextWrapStyle::Balance)
        };
        assert_eq!(of(3, true), Vec::<usize>::new());
        assert_eq!(of(5, true), of(5, false));
    }

    #[test]
    fn balance_takes_the_lines_that_a_clamp_shows() {
        let clamped = Room {
            clamp: Some(2),
            ..room(300.0)
        };
        // The ten words of the two greedy lines that show stay there.
        let lines = |room| sizes(&plan(&even_words(13), room, TextWrapStyle::Balance), 13);
        assert_eq!(lines(&clamped), [5, 5, 3]);
        assert_ne!(lines(&room(300.0)), [5, 5, 3]);
    }

    fn title() -> Vec<Item> {
        words(&[
            ("The", 27.578_125),
            ("Open", 39.140_625),
            ("Source", 50.703_125),
            ("Player", 45.359_375),
            ("for", 18.6875),
            ("the", 22.25),
            ("Web", 32.609_375),
        ])
    }

    /// The lines as the number of words in each.
    fn sizes(starts: &[usize], total: usize) -> Vec<usize> {
        let mut at = vec![0];
        at.extend_from_slice(starts);
        at.push(total);
        at.windows(2).map(|w| w[1] - w[0]).collect()
    }

    #[test]
    fn balance_matches_chromium_on_the_title() {
        // Chromium, 16 px Arial: width 260 gives "The Open Source|Player
        // for the Web"; width 120 three lines "The Open|Source Player|for
        // the Web".
        let items = title();
        let two = plan(&items, &room(260.0), TextWrapStyle::Balance);
        assert_eq!(sizes(&two, 7), [3, 4]);
        let three = plan(&items, &room(120.0), TextWrapStyle::Balance);
        assert_eq!(sizes(&three, 7), [2, 2, 3]);
        assert_eq!(
            plan(&items, &room(260.0), TextWrapStyle::Auto),
            Vec::<usize>::new()
        );
    }

    #[test]
    fn pretty_moves_a_word_down_from_an_orphan() {
        // Width 240: greedy gives "The Open Source Player for the|Web";
        // Chromium gives "...for|the Web". Width 200 keeps the greedy
        // breaks.
        let items = title();
        let moved = plan(&items, &room(240.0), TextWrapStyle::Pretty);
        assert_eq!(sizes(&moved, 7), [5, 2]);
        assert_eq!(
            plan(&items, &room(220.0), TextWrapStyle::Pretty),
            Vec::<usize>::new()
        );
    }

    #[test]
    fn a_wide_last_word_is_no_orphan() {
        // 94 px of 200 px: Chromium keeps "performance." alone.
        let items = words(&[("aaaa", 150.0), ("bbbb", 20.0), ("cccc", 94.0)]);
        assert_eq!(
            plan(&items, &room(200.0), TextWrapStyle::Pretty),
            Vec::<usize>::new()
        );
    }

    /// Parts of words of 50 px, each with a hyphen of 10 px behind it.
    fn parts(count: usize, planned: bool) -> Vec<Item> {
        let part = Item {
            width: 50.0,
            trailing: 0.0,
            hyphen: 10.0,
            planned,
            divided: None,
        };
        let mut items = vec![part; count];
        if let Some(last) = items.last_mut() {
            (last.hyphen, last.planned) = (0.0, false);
        }
        items
    }

    #[test]
    fn a_line_needs_space_for_its_hyphen() {
        // Two parts with a hyphen are 110 px wide, without one 100 px.
        let starts = |width| -> Vec<usize> {
            let lines = greedy(&parts(4, true), &room(width));
            lines.iter().map(|s| s.0).collect()
        };
        assert_eq!(starts(110.0), [0, 2]);
        assert_eq!(starts(105.0), [0, 1, 2]);
        // The end of the text needs no hyphen: the line goes on to it.
        assert_eq!(starts(150.0), [0, 2]);
        assert_eq!(starts(200.0), [0]);
    }

    #[test]
    fn hyphens_cost_something_if_the_plan_knows_them() {
        let style = TextWrapStyle::Balance;
        // "aa bb cc-cc dd" in two lines: the even lines are cut in the word.
        let text = |planned| {
            let mut items = even_words(5);
            items[2] = Item {
                width: 50.0,
                trailing: 0.0,
                hyphen: 10.0,
                planned,
                divided: None,
            };
            items
        };
        assert_eq!(plan(&text(true), &room(200.0), style), [2]);
        assert_eq!(plan(&text(false), &room(200.0), style), [3]);
    }

    #[test]
    fn long_paragraphs_are_not_balanced_and_huge_ones_not_planned() {
        let many = vec![
            Item {
                width: 50.0,
                trailing: 4.0,
                hyphen: 0.0,
                planned: false,
                divided: None,
            };
            40
        ];
        // 40 groups of 50 px in 100 px lines: 20 lines, over the limit.
        assert_eq!(
            plan(&many, &room(100.0), TextWrapStyle::Balance),
            Vec::<usize>::new()
        );
        let huge = vec![
            Item {
                width: 10.0,
                trailing: 4.0,
                hyphen: 0.0,
                planned: false,
                divided: None,
            };
            MAX_GROUPS + 1
        ];
        assert_eq!(
            plan(&huge, &room(100.0), TextWrapStyle::Pretty),
            Vec::<usize>::new()
        );
    }
}
