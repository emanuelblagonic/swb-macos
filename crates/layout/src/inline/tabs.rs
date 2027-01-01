//! Preserved tabs (CSS Text 3 §4.1.3 and §7.1, <https://drafts.csswg.org/css-text-3/#tab-size-property>).
//!
//! A tab is as wide as the way to the next tab stop, so its width depends on where it is on its
//! line. Shaping gives it no advance and a text piece of its own ([`super::shaping::Split`]);
//! line breaking and line building ask here for its width.

use swb_style::{ComputedStyle, TabSize};
use swb_text::ShapeOptions;

use super::shaping::{Piece, Run, ShapedText};
use super::{Cut, Group, InlineFormattingContext};
use crate::box_tree::InlineItem;
use crate::geom::clamp_length;
use crate::{LayoutContext, fonts};

/// The tabs of an inline formatting context, in the order of their pieces.
#[derive(Debug, Default)]
pub(super) struct Tabs(Vec<Tab>);

#[derive(Clone, Copy, Debug)]
struct Tab {
    piece: usize,
    /// The distance between two tab stops, in px. The first one is at the content edge of the
    /// block container.
    every: f32,
    /// A stop that is nearer than this is skipped: half a space of the block container.
    least: f32,
    /// True if the tab hangs at the end of a line.
    hangs: bool,
}

impl Tab {
    /// The width of the tab if it starts `at` px from the content edge.
    fn width(self, at: f32) -> f32 {
        if self.every <= 0.0 {
            return 0.0;
        }
        let way = self.every - at.rem_euclid(self.every);
        if way < self.least {
            way + self.every
        } else {
            way
        }
    }
}

impl Tabs {
    /// The tabs in `shaped`, the text of `ifc`, whose block container has the style `container`.
    /// Its font and spacing give the width of a space, each tab's own style its `tab-size`
    /// (Chrome 159).
    pub(super) fn new(
        ctx: &mut LayoutContext<'_>,
        ifc: &InlineFormattingContext,
        shaped: &ShapedText,
        container: &ComputedStyle,
    ) -> Tabs {
        if !ifc.text.contains('\t') {
            return Tabs::default();
        }
        let font = fonts::primary_font(ctx.fonts, container);
        let (size, options) = (container.font_size, ShapeOptions::default());
        let space = fonts::shape(ctx.fonts, font, size, ctx.scale, " ", &options).advance;
        let spaced = space + container.letter_spacing + container.word_spacing;
        let mut tabs = Vec::new();
        for (piece, content) in shaped.pieces.iter().enumerate() {
            let Piece::Text { run, glyphs, .. } = content else {
                continue;
            };
            let Some(run) = shaped.runs.get(*run) else {
                continue;
            };
            let first = run.glyphs.get(glyphs.start);
            let text = first.and_then(|g| ifc.text.get(g.cluster..));
            if let Some(InlineItem::Text { style, .. }) = ifc.items.get(run.item)
                && text.is_some_and(|t| t.starts_with('\t'))
            {
                let every = match style.tab_size {
                    TabSize::Number(spaces) => spaces * spaced,
                    TabSize::Length(length) => length,
                };
                tabs.push(Tab {
                    piece,
                    every: clamp_length(every),
                    least: space / 2.0,
                    hangs: super::shaping::hangs(style),
                });
            }
        }
        Tabs(tabs)
    }

    fn get(&self, piece: usize) -> Option<&Tab> {
        let index = self.0.binary_search_by_key(&piece, |tab| tab.piece).ok()?;
        self.0.get(index)
    }

    /// The width of text piece `piece` if it is a tab, and the part of it that hangs at the end
    /// of a line. `at` is its distance from the content edge of the block container.
    pub(super) fn extent(&self, piece: usize, at: f32) -> Option<(f32, f32)> {
        let tab = self.get(piece)?;
        let width = tab.width(at);
        Some((width, if tab.hangs { width } else { 0.0 }))
    }

    /// The width of `group` if it starts `at` px from the content edge, and the part that hangs
    /// at its end. Ends where the part that does not hang is wider than `limit`. `width_of` gives
    /// the width of the pieces that are not text.
    pub(super) fn group_extent(
        &self,
        shaped: &ShapedText,
        group: &Group,
        at: f32,
        limit: f32,
        width_of: impl Fn(usize) -> f32,
    ) -> (f32, f32) {
        if !group.has_tab {
            return (group.width, group.trailing_space);
        }
        let (mut width, mut trailing) = (0.0_f32, 0.0_f32);
        for piece in group.pieces.clone() {
            if width - trailing > limit {
                break;
            }
            let extent = match shaped.pieces.get(piece) {
                Some(Piece::Text { .. }) => self
                    .extent(piece, at + width)
                    .or_else(|| text_extent(shaped, piece, group.head)),
                Some(Piece::StartBox(_) | Piece::EndBox { .. } | Piece::Atomic(_)) => {
                    let width = width_of(piece);
                    (width != 0.0).then_some((width, 0.0))
                }
                _ => None,
            };
            if let Some((w, t)) = extent {
                trailing = trailing_after(trailing, w, t);
                width += w;
            }
        }
        (width, trailing)
    }
}

/// The white space that hangs at the end of a line behind text that is `width` wide, of which
/// `hangs` px are such white space: text of white space only adds to the `before` in front of it.
pub(super) fn trailing_after(before: f32, width: f32, hangs: f32) -> f32 {
    if hangs > 0.0 && hangs >= width {
        before + width
    } else {
        hangs
    }
}

/// The width of text piece `piece` from the cut `head` (if that is in it), and the part that
/// hangs at its end.
fn text_extent(shaped: &ShapedText, piece: usize, head: Option<Cut>) -> Option<(f32, f32)> {
    let Piece::Text {
        run,
        glyphs,
        width,
        trailing_space,
        ..
    } = shaped.pieces.get(piece)?
    else {
        return None;
    };
    let Some((first, base)) = Cut::glyph_in(head, piece) else {
        return Some((*width, *trailing_space));
    };
    let run: &Run = shaped.runs.get(*run)?;
    let rest = run.glyphs.get(first..glyphs.end).unwrap_or_default();
    let rest = super::shaping::advance_of(rest);
    let width = super::snapped_width(base, rest, run.scale);
    Some((width, *trailing_space))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tab(every: f32, least: f32) -> Tab {
        Tab {
            piece: 0,
            every,
            least,
            hangs: true,
        }
    }

    #[test]
    fn a_tab_ends_at_the_next_stop_that_is_far_enough() {
        let tab = tab(32.0, 2.0);
        assert_eq!(tab.width(0.0), 32.0);
        assert_eq!(tab.width(10.0), 22.0);
        assert_eq!(tab.width(30.0), 2.0);
        assert_eq!(tab.width(30.5), 33.5);
        assert_eq!(tab.width(32.0), 32.0);
        // A negative indent: the next stop is the content edge.
        assert_eq!(tab.width(-10.0), 10.0);
    }

    #[test]
    fn tabs_without_stops_have_no_width() {
        assert_eq!(tab(0.0, 2.0).width(5.0), 0.0);
        assert_eq!(tab(-3.0, 2.0).width(5.0), 0.0);
        // Stops nearer than half a space: one is skipped, not more (Chrome 159).
        assert_eq!(tab(1.0, 2.0).width(0.0), 2.0);
    }

    #[test]
    fn white_space_behind_white_space_hangs_too() {
        assert_eq!(trailing_after(4.0, 10.0, 10.0), 14.0);
        assert_eq!(trailing_after(4.0, 10.0, 3.0), 3.0);
        assert_eq!(trailing_after(4.0, 0.0, 0.0), 0.0);
    }
}
