//! The ellipsis at the end of the line that a `-webkit-line-clamp` ends
//! at (see `line_clamp.rs`). Measured in Chromium 148
//! (`tools/probes/webkit-line-clamp.json`): the line keeps the glyphs that
//! fit before `…` (U+2026, in the font and style of the last text that
//! stays on the line), and `…` follows. A line that has room for `…` keeps
//! all its text. The ellipsis belongs to the inline box of that text.
//! `text-align` applies to the line with the ellipsis. The cut keeps all
//! fragments: what does not fit is marked `ellipsized` and not painted
//! (see `cut_to`). Not done:
//! `direction: rtl` (swb does not lay out right-to-left lines), the
//! decoration of boxes that end inside the cut.

use std::sync::Arc;

use super::{BoxFragment, Fragment, LineBuilder, LineState, PositionedGlyph, TextFragment};
use crate::LayoutContext;
use crate::fonts;
use crate::fragment::DecorationBase;
use crate::geom::Rect;

/// The text of the ellipsis.
const ELLIPSIS: &str = "\u{2026}";

impl LineBuilder<'_, '_> {
    /// Cuts the content of the line (`state`, in a line box of `width`) so
    /// that `…` fits, and appends the ellipsis after the last text.
    pub(super) fn apply_ellipsis(&mut self, state: &mut LineState, width: f32) {
        let Some(host) = last_text(&state.top_level) else {
            return;
        };
        let Some(ellipsis) = shape_ellipsis(self.ctx, &host) else {
            return;
        };
        let content_end = state.x - state.trailing_space;
        let limit = width - ellipsis.rect.width;
        if content_end > limit + super::FIT_TOLERANCE {
            cut_to(&mut state.top_level, 0.0, limit, &mut false);
        }
        let mut ellipsis = Some(ellipsis);
        let mut at = None;
        if !place_after_last(&mut state.top_level, 0.0, &mut ellipsis, &mut at)
            && let Some(e) = ellipsis.take()
        {
            at = Some(state.top_level.len());
            state.top_level.push(Fragment::Text(e));
        }
        // `top_level_pieces` has one entry per fragment of the top level.
        if let Some(index) = at
            && index <= state.top_level_pieces.len()
        {
            state.top_level_pieces.insert(index, usize::MAX);
        }
        // The line now ends at the ellipsis.
        let end = line_end(&state.top_level, 0.0);
        state.x = end;
        state.trailing_space = 0.0;
    }
}

/// The ellipsis in the style and font of `host`, at x = 0 and with
/// the vertical position of `host`'s text.
fn shape_ellipsis(ctx: &mut LayoutContext<'_>, host: &TextFragment) -> Option<TextFragment> {
    let style = &host.style;
    let families = fonts::family_names(&style.font_family);
    let query = fonts::query(style, &families);
    let run = ctx.fonts.itemize(ELLIPSIS, &query).into_iter().next()?;
    let glyph_run = fonts::shape(
        ctx.fonts,
        run.font,
        style.font_size,
        ctx.scale,
        ELLIPSIS,
        &swb_text::ShapeOptions::default(),
    );
    let metrics = fonts::line_metrics(ctx.fonts, run.font, style.font_size, ctx.scale);
    let baseline_y = host.rect.y + host.baseline;
    let top = baseline_y - metrics.ascent;
    Some(TextFragment {
        node: host.node,
        style: Arc::clone(style),
        rect: Rect::new(
            0.0,
            top,
            glyph_run.advance,
            metrics.ascent + metrics.descent,
        ),
        baseline: metrics.ascent,
        font: run.font,
        font_size: style.font_size,
        glyphs: fonts::positioned_glyphs(&glyph_run).into(),
        text: Arc::from(ELLIPSIS),
        carets: Arc::from([]),
        line_top: host.line_top + host.rect.y - top,
        line_height: host.line_height,
        root: host.root.map(|root| DecorationBase {
            baseline: root.baseline + host.rect.y - top,
            ..root
        }),
        symbol: None,
        ellipsized: false,
        hyphen: false,
    })
}

/// Takes the middle out of the text of a file field (the only line in `fragments`, after its
/// button), if it is wider than `room`, and puts `…` there. The start gets half of the
/// space, and the end what is then left. A text that has not even room for `…` stays whole.
/// Measured in Chrome 159. A name with a line break has several lines, as there, and stays
/// whole too.
pub(crate) fn cut_middle(ctx: &mut LayoutContext<'_>, fragments: &mut Vec<Fragment>, room: f32) {
    let texts: Vec<TextFragment> = fragments
        .iter()
        .filter_map(|fragment| match fragment {
            Fragment::Text(text) => Some(text.clone()),
            Fragment::Box(_) => None,
        })
        .collect();
    let (Some(first), Some(last)) = (texts.first(), texts.last()) else {
        // The line is in an anonymous box if the button is a block.
        for fragment in fragments {
            if let Fragment::Box(b) = fragment
                && b.node.is_none()
            {
                cut_middle(ctx, Arc::make_mut(&mut b.children), room);
            }
        }
        return;
    };
    if last.rect.y >= first.rect.bottom() {
        return;
    }
    let (start, end) = (first.rect.x, last.rect.right());
    if end - start <= room + super::FIT_TOLERANCE {
        return;
    }
    let Some(mut ellipsis) = shape_ellipsis(ctx, first) else {
        return;
    };
    let space = room - ellipsis.rect.width;
    if space < 0.0 {
        return;
    }
    let mut head = Vec::new();
    let mut head_end = start;
    let limit = start + space / 2.0;
    for text in &texts {
        let whole = text.rect.right() <= limit;
        let kept = if whole {
            Some(text.clone())
        } else {
            cut_text(text, limit - text.rect.x)
        };
        head_end = kept.as_ref().map_or(head_end, |t| t.rect.right());
        head.extend(kept);
        if !whole {
            break;
        }
    }
    let mut tail = Vec::new();
    let limit = end - (space - (head_end - start));
    for text in texts.iter().rev() {
        let whole = text.rect.x >= limit;
        tail.extend(if whole {
            Some(text.clone())
        } else {
            cut_text_start(text, text.rect.right() - limit)
        });
        if !whole {
            break;
        }
    }
    ellipsis.rect.x = head_end;
    let tail_start = tail.last().map_or(end, |t| t.rect.x);
    let dx = ellipsis.rect.right() - tail_start;
    for text in &mut tail {
        text.rect.x += dx;
    }
    fragments.retain(|fragment| matches!(fragment, Fragment::Box(_)));
    let line = head.into_iter().chain([ellipsis]);
    fragments.extend(line.chain(tail.into_iter().rev()).map(Fragment::Text));
}

/// The last text fragment in the fragments of a line (depth first).
fn last_text(fragments: &[Fragment]) -> Option<TextFragment> {
    for fragment in fragments.iter().rev() {
        match fragment {
            Fragment::Text(t) => return Some(t.clone()),
            Fragment::Box(b) if b.is_inline => {
                if let Some(t) = last_text(&b.children) {
                    return Some(t);
                }
            }
            Fragment::Box(_) => {}
        }
    }
    None
}

/// True for a float or an absolutely positioned box: the ellipsis does not
/// move or hide it, and it does not count as inline content.
fn is_out_of_flow(b: &BoxFragment) -> bool {
    b.style.is_floating() || b.style.is_absolutely_positioned()
}

/// Hides what is beyond `limit` (an x in the coordinates of the line;
/// `origin` is the x of the fragments' parent), as CSS Overflow 4 asks
/// (<https://drafts.csswg.org/css-overflow-4/#text-overflow>): text is cut
/// after the last glyph that fits (never inside a cluster that has zero
/// advance after its base), text that starts beyond the limit and atomic
/// inlines that do not fit whole are marked `ellipsized`. Every fragment
/// stays in the tree with its geometry, as in Chromium 148 (the boxes and
/// client rects of the elements do not change; only paint skips what is
/// hidden). Inline boxes keep their width and their own painting
/// (background, border) and hide what they contain. Out-of-flow boxes are
/// not touched. An atomic inline that starts the line stays visible even
/// if it is wider than the limit (measured in Chromium 148). `seen` is
/// true once visible text or an atomic inline precedes.
fn cut_to(fragments: &mut [Fragment], origin: f32, limit: f32, seen: &mut bool) {
    for fragment in fragments.iter_mut() {
        match fragment {
            Fragment::Text(t) => {
                let x = origin + t.rect.x;
                if x + t.rect.width <= limit {
                    *seen |= t.rect.width > 0.0;
                } else if let Some(cut) = cut_text(t, limit - x) {
                    *t = cut;
                    *seen = true;
                } else {
                    t.ellipsized = true;
                }
            }
            Fragment::Box(b) if b.is_inline => {
                let x = origin + b.border_rect.x;
                if x + b.border_rect.width > limit || b.border_rect.width == 0.0 {
                    cut_to(
                        Arc::make_mut(&mut b.children).as_mut_slice(),
                        x,
                        limit,
                        seen,
                    );
                }
            }
            Fragment::Box(b) if is_out_of_flow(b) => {}
            Fragment::Box(b) => {
                if origin + b.border_rect.x + b.border_rect.width <= limit || !*seen {
                    *seen = true;
                } else {
                    b.ellipsized = true;
                }
            }
        }
    }
}

/// `t` cut to the glyphs that end within `room` px from its left edge, or
/// `None` if no glyph fits.
fn cut_text(t: &TextFragment, room: f32) -> Option<TextFragment> {
    let glyphs = &t.glyphs;
    // The cut before glyph `k` leaves `glyphs[k].x` of width.
    let mut k = glyphs.len();
    while k > 0 {
        let before = if k == glyphs.len() {
            t.rect.width
        } else {
            glyphs.get(k)?.x
        };
        let starts_cluster = k == glyphs.len() || k == 0 || glyphs.get(k)?.x > glyphs.get(k - 1)?.x;
        if before <= room && starts_cluster {
            break;
        }
        k -= 1;
    }
    if k == 0 {
        return None;
    }
    let width = glyphs.get(k)?.x;
    let mut cut = t.clone();
    cut.glyphs = glyphs.get(..k)?.into();
    cut.rect.width = width;
    // The caret stops that stay, and an end stop at the cut.
    let mut carets: Vec<_> = t.carets.iter().copied().filter(|c| c.x < width).collect();
    if let Some(end) = t.carets.iter().find(|c| c.x >= width) {
        carets.push(crate::fragment::Caret {
            offset: end.offset,
            x: width,
        });
    }
    let kept = carets.len().saturating_sub(1);
    cut.carets = carets.into();
    let chars = if t.carets.is_empty() { k } else { kept };
    let end = t
        .text
        .char_indices()
        .nth(chars)
        .map_or(t.text.len(), |(i, _)| i);
    cut.text = Arc::from(t.text.get(..end).unwrap_or(""));
    Some(cut)
}

/// The last glyphs of `t`, a generated text, that need at most `room` px; `None` if there are
/// none. Only the glyphs are painted; the text of the result is that of one character for each
/// glyph, which is not exact for ligatures and combined characters.
fn cut_text_start(t: &TextFragment, room: f32) -> Option<TextFragment> {
    let glyphs = &t.glyphs;
    // A cluster starts where the pen moved on.
    let first = (1..glyphs.len()).find(|&k| {
        let (Some(glyph), Some(before)) = (glyphs.get(k), glyphs.get(k - 1)) else {
            return false;
        };
        glyph.x > before.x && t.rect.width - glyph.x <= room
    })?;
    let from = glyphs.get(first)?.x;
    let mut cut = t.clone();
    let kept = glyphs.iter().skip(first);
    cut.glyphs = kept
        .map(|g| PositionedGlyph {
            x: g.x - from,
            ..*g
        })
        .collect();
    cut.rect.x += from;
    cut.rect.width -= from;
    cut.carets = Arc::from([]);
    let text: String = t.text.chars().skip(first).collect();
    cut.text = Arc::from(text);
    Some(cut)
}

/// Puts `ellipsis` after the last visible text or atomic inline of the
/// line, in the same parent; returns false if the line has none. `at`
/// gets the index where the ellipsis went in `fragments`.
fn place_after_last(
    fragments: &mut Vec<Fragment>,
    origin: f32,
    ellipsis: &mut Option<TextFragment>,
    at: &mut Option<usize>,
) -> bool {
    for i in (0..fragments.len()).rev() {
        let Some(fragment) = fragments.get_mut(i) else {
            continue;
        };
        match fragment {
            Fragment::Text(t) if t.ellipsized => {}
            Fragment::Text(t) => {
                let x = t.rect.x + t.rect.width;
                return insert_at(fragments, i + 1, x, ellipsis, at);
            }
            Fragment::Box(b) if b.is_inline => {
                let x = origin + b.border_rect.x;
                if place_after_last(Arc::make_mut(&mut b.children), x, ellipsis, &mut None) {
                    // The box grows to the ellipsis if that ends after it.
                    let end = line_end(&b.children, x);
                    b.border_rect.width = b.border_rect.width.max(end - x);
                    return true;
                }
            }
            Fragment::Box(b) if b.ellipsized || is_out_of_flow(b) => {}
            Fragment::Box(b) => {
                let x = b.border_rect.x + b.border_rect.width;
                return insert_at(fragments, i + 1, x, ellipsis, at);
            }
        }
    }
    false
}

fn insert_at(
    fragments: &mut Vec<Fragment>,
    index: usize,
    x: f32,
    ellipsis: &mut Option<TextFragment>,
    at: &mut Option<usize>,
) -> bool {
    let Some(mut e) = ellipsis.take() else {
        return true;
    };
    e.rect.x = x;
    fragments.insert(index, Fragment::Text(e));
    *at = Some(index);
    true
}

/// The largest end x of the visible text, boxes and atomic inlines of a
/// line.
fn line_end(fragments: &[Fragment], origin: f32) -> f32 {
    let mut end = origin;
    for fragment in fragments {
        match fragment {
            Fragment::Text(t) if t.ellipsized => {}
            Fragment::Text(t) => end = end.max(origin + t.rect.x + t.rect.width),
            Fragment::Box(b) if b.is_inline => {
                end = end.max(line_end(&b.children, origin + b.border_rect.x));
            }
            Fragment::Box(b) if b.ellipsized || is_out_of_flow(b) => {}
            Fragment::Box(b) => end = end.max(origin + b.border_rect.x + b.border_rect.width),
        }
    }
    end
}
