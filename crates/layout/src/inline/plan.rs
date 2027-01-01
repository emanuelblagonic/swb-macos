//! Plans the breaks of `text-wrap: balance` and `text-wrap: pretty` for the
//! line builder (ADR 0221): which space each line has beside floats, before
//! the lines break. The rules for the breaks are in `balance.rs`.
//!
//! The text between two forced breaks is a paragraph here. Its breaks are
//! planned at its first line, when the floats in front of the content of
//! that line are placed. Where the place of the later lines is not known
//! then, `balance` keeps the greedy breaks, and `pretty` is planned at the
//! first line from which on it is known ([`Unplanned`]).

use std::ops::Range;

use swb_style::TextWrapStyle;

use super::balance::{self, Divided, Item, MAX_BALANCED_LINES, MAX_GROUPS, Room};
use super::{Display, EPSILON, FIT_TOLERANCE, Group, Line, LineBuilder, MAX_LINE_ATTEMPTS, Piece};

/// The floats at the first line of a container.
#[derive(Clone, Copy)]
pub(super) struct FloatsAtStart {
    /// True if floats from before the container reach below its top.
    pub(super) earlier: bool,
    /// The number of floats in front of the content of the first line.
    pub(super) leading: usize,
}

/// The text whose breaks are not planned yet.
#[derive(Clone, Copy)]
pub(super) struct Unplanned {
    /// The first group of it. No later group has a float that is not placed.
    from: usize,
    /// The first group from which on all lines have one height, when it is
    /// known. In front of it, breaks beside floats are not planned.
    even_from: Option<usize>,
}

/// The lines beside floats, as far as the floats are placed.
struct Beside {
    /// The first place where the first word fits.
    top: f32,
    /// The widths of the lines from there on, down to the last float or to
    /// the largest number of lines that was asked for.
    widths: Vec<f32>,
    /// The first of these lines from which on the floats leave one width.
    one_width: usize,
}

impl LineBuilder<'_, '_> {
    /// Plans the breaks of the paragraph at group `next`, if it is not
    /// planned yet. Its first line is at or below `line_top`, and the floats
    /// in front of the content of that line are placed. `floats` is given at
    /// the first line of the container.
    pub(super) fn plan_breaks(
        &mut self,
        groups: &[Group],
        next: usize,
        indent: f32,
        line_top: f32,
        floats: Option<FloatsAtStart>,
    ) {
        let style = self.container_style.text_wrap_style;
        let balance = style == TextWrapStyle::Balance;
        if floats.is_some()
            && (balance || style == TextWrapStyle::Pretty)
            && self.container_style.white_space.wraps()
            && groups.len() <= MAX_GROUPS
        {
            let float = groups.iter().rposition(|g| self.has_waiting_float(g));
            self.unplanned = Some(Unplanned {
                from: float.map_or(0, |i| i + 1),
                even_from: None,
            });
        }
        // `balance` works on the first paragraph only.
        let Some(unplanned) = (if balance {
            self.unplanned.take()
        } else {
            self.unplanned
        })
        .filter(|u| u.from <= next) else {
            return;
        };
        let free = (self.ctx.bfc().exclusions)
            .clearance(swb_style::Clear::Both)
            .is_none_or(|bottom| bottom <= line_top);
        if !free {
            let even_from = (unplanned.even_from).unwrap_or_else(|| self.even_from(groups, next));
            if let Some(u) = &mut self.unplanned {
                u.even_from = Some(even_from);
            }
            if next < even_from {
                return;
            }
        }
        let rest = groups.get(next..).unwrap_or_default();
        let length = (rest.iter().position(|g| g.forced_break_after)).map_or(rest.len(), |i| i + 1);
        let text = rest.get(..length).unwrap_or_default();
        let starts = self.planned_starts(text, indent, line_top, floats);
        if let Some(u) = &mut self.unplanned {
            u.from = next + if starts.is_some() { length } else { 1 };
        }
        self.planned = (starts.into_iter().flatten()).map(|s| next + s).collect();
    }

    /// The first group from `start` on from which on the lines have the height
    /// of the strut ([`Self::has_even_lines`]).
    fn even_from(&mut self, groups: &[Group], start: usize) -> usize {
        // If it is so from one group on, it is so from each later one on.
        let (mut low, mut high) = (start, groups.len());
        while low < high {
            let middle = low + (high - low) / 2;
            if self.has_even_lines(groups, middle..groups.len()) {
                high = middle;
            } else {
                low = middle + 1;
            }
        }
        low
    }

    /// The groups of the paragraph `text` that start its later lines: none
    /// where the greedy breaks stay. `None` if the first word goes below
    /// floats of its own paragraph: then the plan starts at the second line.
    fn planned_starts(
        &mut self,
        text: &[Group],
        indent: f32,
        line_top: f32,
        floats: Option<FloatsAtStart>,
    ) -> Option<Vec<usize>> {
        let style = self.container_style.text_wrap_style;
        let balance = style == TextWrapStyle::Balance;
        let items: Vec<Item> = text
            .iter()
            .map(|g| Item {
                width: g.width,
                trailing: g.trailing_space,
                hyphen: g.hyphen_width(),
                planned: g.hyphen.is_some_and(|h| h.inside),
                divided: (g.hyphen.and_then(|h| h.in_word)).map(|word| {
                    if word.last_part.is_some() {
                        Divided::LastWord
                    } else {
                        Divided::Word
                    }
                }),
            })
            .collect();
        let leading_floats = floats.map_or(0, |f| f.leading);
        let mut room = Room {
            width: self.width,
            indent,
            beside: Vec::new(),
            one_width: 0,
            leading_floats,
            earlier_floats: floats.is_some_and(|f| f.earlier),
            clamp: (self.clamp).map(|c| c.line.saturating_sub(self.line_count)),
        };
        // The floats can be much longer than the text.
        let mut most = MAX_BALANCED_LINES + 1;
        loop {
            let beside = self.beside_floats(&items, indent, line_top, most);
            if beside.top > line_top && leading_floats > 0 {
                return None;
            }
            if balance && beside.one_width > 0 {
                return Some(Vec::new());
            }
            let all = beside.widths.len() < most;
            room.beside = beside.widths;
            room.one_width = beside.one_width;
            if all || balance || !balance::goes_on_below(&items, &room) {
                return Some(balance::plan(&items, &room, style));
            }
            most *= 2;
        }
    }

    /// True if the group has a float that is not placed yet.
    fn has_waiting_float(&self, group: &Group) -> bool {
        group.pieces.clone().any(|i| self.float_at(i).is_some())
    }

    /// True if all lines of the groups `text` have the height of the strut: then it is known
    /// which lines are beside a float before they break. An atomic inline
    /// counts as higher (Chrome 159). In quirks mode, a line with only the
    /// text of inline boxes has no strut.
    fn has_even_lines(&mut self, groups: &[Group], text: Range<usize>) -> bool {
        let strut = self.root_metrics.above + self.root_metrics.below;
        let quirky =
            self.ctx.line_height_quirks && self.container_style.display != Display::ListItem;
        let changes = |p: &Piece| match p {
            Piece::Atomic(_) => true,
            Piece::StartBox(_) => quirky,
            _ => false,
        };
        let pieces =
            (groups.get(text.clone()).into_iter().flatten()).flat_map(|g| g.pieces.clone());
        if strut <= 0.0
            || pieces
                .filter_map(|i| self.shaped.pieces.get(i))
                .any(changes)
        {
            return false;
        }
        let all = Line {
            groups: text,
            ..Line::default()
        };
        let (line, _) = self.build_line(groups, &all, 0.0, &[], &[]);
        line.height() <= strut + EPSILON
    }

    /// The space of up to `most` lines beside the floats at or below
    /// `line_top`.
    fn beside_floats(&mut self, items: &[Item], indent: f32, line_top: f32, most: usize) -> Beside {
        let (cx0, cx1) = (self.flow_x, self.flow_x + self.width);
        let height = self.root_metrics.above + self.root_metrics.below;
        let need = items.first().map_or(0.0, Item::at_end) + indent - FIT_TOLERANCE;
        let bfc = self.ctx.bfc();
        let mut beside = Beside {
            top: line_top,
            widths: Vec::new(),
            one_width: 0,
        };
        for _ in 0..MAX_LINE_ATTEMPTS {
            let next = match bfc.opportunity_of(beside.top, height, cx0, cx1) {
                Some(o) if o.last => return beside,
                Some(o) if o.full_width || need <= o.width() => break,
                _ => bfc.next_top(beside.top),
            };
            let Some(next) = next else {
                return beside;
            };
            beside.top = next;
        }
        let mut top = beside.top;
        let mut one_width = None;
        while beside.widths.len() < most {
            let line = bfc.opportunity_of(top, height, cx0, cx1);
            if line.as_ref().is_some_and(|o| o.last) {
                break;
            }
            if one_width.is_none()
                && let Some(o) = &line
                && bfc.end_of_narrowing(o, cx0, cx1).is_some()
            {
                one_width = Some(beside.widths.len());
            }
            beside.widths.push(line.map_or(0.0, |o| o.width()));
            top += height;
        }
        beside.one_width = one_width.unwrap_or(beside.widths.len());
        beside
    }
}
