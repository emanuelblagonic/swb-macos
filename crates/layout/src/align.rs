//! Self-alignment helpers shared by flex, grid and positioned layout: `auto`
//! resolution, the margin-box edge that an item aligns to, and the baseline
//! that it aligns by.

use swb_style::Alignment;

use crate::fragment::{BoxContent, BoxFragment, Fragment};

/// A self-alignment value (`align-self` or `justify-self`) with `auto`
/// resolved to the container's default (`align-items` or
/// `justify-items`).
pub(crate) fn resolve_self_alignment(own: Alignment, container_default: Alignment) -> Alignment {
    match own {
        Alignment::Auto => container_default,
        a => a,
    }
}

/// The first or `last` baseline that a box aligns by, from the top of its
/// border box: the bottom of the border box if it has none (CSS Box
/// Alignment 3 §9.1, <https://www.w3.org/TR/css-align-3/#baseline-export>).
/// The baseline of a scroll container is not outside its border box
/// (measured in Chrome 159).
pub(crate) fn alignment_baseline(fragment: &BoxFragment, last: bool) -> f32 {
    let height = fragment.border_rect.height;
    // A button without text has only a last baseline, for the line that it is in.
    let own = fragment.first_baseline.and_then(|first| {
        if last {
            fragment
                .last_baseline
                .or_else(|| last_row_baseline(fragment))
        } else {
            Some(first)
        }
    });
    match own {
        Some(b) if crate::scroll::is_scroll_container(&fragment.style) => {
            b.clamp(0.0, height.max(0.0))
        }
        Some(b) => b,
        None => height,
    }
}

/// The baseline of the last row of a table with a first baseline. A table
/// has no last baseline of its own, which an inline block around it would
/// take (`table::fragments`); an item aligns by it (measured in Chrome 159).
fn last_row_baseline(fragment: &BoxFragment) -> Option<f32> {
    if !matches!(fragment.content, BoxContent::Table(_)) {
        return None;
    }
    fragment
        .children
        .iter()
        .rev()
        .find_map(|child| match child {
            Fragment::Box(section) if matches!(section.content, BoxContent::TablePart) => {
                section.last_baseline.map(|b| b + section.border_rect.y)
            }
            _ => None,
        })
}

/// The edge of an item's margin box that is placed at an alignment point
/// in one axis. `Baseline` and `LastBaseline` are only produced by grid
/// layout; for offsets they count as `Start` and `End`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Edge {
    Start,
    Center,
    End,
    Baseline,
    LastBaseline,
}

impl Edge {
    /// `start` plus the share of `size` before this edge: nothing for
    /// `Start`, half for `Center`, all for `End`.
    pub(crate) fn along(self, start: f32, size: f32) -> f32 {
        match self {
            Edge::Start | Edge::Baseline => start,
            Edge::Center => start + size / 2.0,
            Edge::End | Edge::LastBaseline => start + size,
        }
    }
}
