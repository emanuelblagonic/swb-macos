//! `-webkit-line-clamp` on a vertical `-webkit-box` (ADR 0046).
//!
//! Chromium 148 (`tools/probes/webkit-line-clamp.json`) lays out the box as
//! a block formatting context root with `display: flow-root` (see
//! `swb_style::LegacyBox`). The lines of its block formatting context, in
//! document order and through nested blocks (not through nested formatting
//! contexts: inline blocks, floats, flex items, nested clamp boxes), are
//! counted. When content follows line N (more lines in its inline
//! formatting context, or an in-flow child after the block that holds it,
//! even an empty one), the box ends at the bottom of line N: floats and
//! the margins after line N do not count. Otherwise the box has its normal
//! height. The blocks after the block that holds line N are laid out in
//! normal flow, below it (the margin of the holder itself stays before the
//! first; the margins of its last descendants are lost); the block that
//! holds line N and the blocks above it end at the bottom of line N, so
//! the next block starts there. The lines after line N are painted where
//! they are (clipped by `overflow`; `overflow: visible` shows them). If
//! any line follows line N, the line ends in `…` (U+2026), as
//! `text-overflow: ellipsis` does, whatever `text-overflow` says. The clamp
//! does not count lines in nested boxes that have their own formatting
//! context.

use crate::box_tree::{BlockContainer, BlockLevelBox};

/// The state of the clamp of one block formatting context during layout.
#[derive(Clone, Copy, Debug)]
pub(crate) struct LineClamp {
    /// The number of lines that the clamp still allows (0: line N is done).
    pub(crate) remaining: usize,
    /// The inline formatting context that has the last line of the box in
    /// document order (`None` if there is no line): its last line has no
    /// content after it.
    pub(crate) last_ifc: Option<usize>,
    /// True once the clamp cut content: more lines in the context of line
    /// N, or an in-flow child after the block that holds line N. Then the
    /// content height of the box is the bottom of line N, without floats
    /// and trailing margins.
    pub(crate) capped: bool,
}

impl LineClamp {
    /// A clamp of `lines` lines (at least 1) for the box with `contents`.
    pub(crate) fn new(contents: &BlockContainer, lines: i32) -> Self {
        LineClamp {
            remaining: usize::try_from(lines).unwrap_or(0).max(1),
            last_ifc: last_ifc(contents),
            capped: false,
        }
    }

    /// True once the clamp's line has been laid out: content from here on
    /// does not add to the box's height.
    pub(crate) fn is_done(&self) -> bool {
        self.remaining == 0
    }
}

/// The id of the last inline formatting context with a line box (not
/// empty) in `contents` and the blocks in it that have no formatting
/// context of their own. Iterative: nesting can be deep.
fn last_ifc(contents: &BlockContainer) -> Option<usize> {
    let mut stack = vec![contents];
    while let Some(container) = stack.pop() {
        match container {
            BlockContainer::Inline(ifc) => {
                if !ifc.is_empty() {
                    return Some(ifc.id);
                }
            }
            BlockContainer::Blocks(children) => {
                for child in children {
                    let block = match child {
                        BlockLevelBox::InInline(b) => &b.block,
                        other => other,
                    };
                    if let BlockLevelBox::Block { contents, .. } = block {
                        stack.push(contents);
                    }
                }
            }
        }
    }
    None
}
