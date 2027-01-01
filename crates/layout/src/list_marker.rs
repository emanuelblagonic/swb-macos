//! List item markers: their shaping and their placement. Their text
//! comes from style (`StyleMap::list_marker_text`).
//!
//! Placement (as in Chromium): a marker sits on the first line box in its
//! list item's subtree. If the list item's first in-flow child before any
//! line box is a box with its own formatting context that has a baseline
//! (a flex container, a block with `overflow: hidden`), the marker is
//! aligned with that baseline. Otherwise, if the list item has no line
//! box, the marker sits in a line box at the list item's top. An outside
//! marker is placed to the left of its list item's content box.

use std::sync::Arc;

use crate::LayoutContext;
use crate::box_tree::Marker;
use crate::fonts;
use crate::fragment::{Fragment, TextFragment};
use crate::geom::Rect;
use crate::list_symbol;

/// The width of the marker of `disclosure-open` and `disclosure-closed`
/// (the symbol and the space after it) in em, measured in Chromium 148:
/// the text of an inside marker starts 16.94 px (16 px font), 33.91 px
/// (32 px), 10.59 px (10 px) and 25.42 px (24 px) from the left edge. On macOS
/// they are shapes ([`list_symbol`]).
const DISCLOSURE_WIDTH: f32 = 1.0592;

/// A marker that waits for the first line box of its list item.
#[derive(Clone, Copy, Debug)]
pub(crate) struct PendingMarker<'a> {
    pub(crate) marker: &'a Marker,
    /// The distance from the left edge of the list item's content box to
    /// the left edge of the content box of the container being laid out.
    pub(crate) inset: f32,
}

impl PendingMarker<'_> {
    /// The x of the marker's left edge, relative to the content box of the
    /// container being laid out, for a marker of `width`. An outside marker
    /// ends at the list item's content edge; an inside marker that is not
    /// on a line starts there.
    pub(crate) fn x(&self, width: f32) -> f32 {
        if self.marker.outside {
            -self.inset - width
        } else {
            -self.inset
        }
    }
}

/// Adds `dx` to the inset of every pending marker (when the layout moves
/// into, or with a negative `dx` out of, a box whose content box is `dx`
/// to the right).
pub(crate) fn shift_markers(markers: &mut [PendingMarker<'_>], dx: f32) {
    for m in markers {
        m.inset += dx;
    }
}

/// A shaped marker: text fragments relative to the marker's left edge and
/// its baseline.
pub(crate) struct ShapedMarker {
    fragments: Vec<TextFragment>,
    /// The advance of the marker text.
    pub(crate) width: f32,
    /// The ascent and descent of the marker's line, with half-leading.
    pub(crate) above: f32,
    pub(crate) below: f32,
}

impl ShapedMarker {
    /// The fragments with the marker's left edge at `x` and its baseline
    /// at `baseline`.
    pub(crate) fn place(self, x: f32, baseline: f32) -> impl Iterator<Item = Fragment> {
        self.fragments.into_iter().map(move |mut t| {
            t.rect.x += x;
            t.rect.y += baseline;
            Fragment::Text(t)
        })
    }
}

/// Shapes the text of a marker.
pub(crate) fn shape_marker(ctx: &mut LayoutContext<'_>, marker: &Marker) -> ShapedMarker {
    let style = &marker.base.style;
    let families = fonts::family_names(&style.font_family);
    let query = fonts::query(style, &families);
    let runs = ctx.fonts.itemize(&marker.text, &query);
    let disclosure = matches!(
        style.list_style_type,
        swb_style::ListStyleType::DisclosureOpen | swb_style::ListStyleType::DisclosureClosed
    );
    if let Some(shaped) = shape_symbol(ctx, marker) {
        return shaped;
    }
    let options = swb_text::ShapeOptions::default();
    let mut shaped = ShapedMarker {
        fragments: Vec::new(),
        width: 0.0,
        above: 0.0,
        below: 0.0,
    };
    for run in runs {
        let text = &marker.text[run.range.clone()];
        let glyph_run = fonts::shape(
            ctx.fonts,
            run.font,
            style.font_size,
            ctx.scale,
            text,
            &options,
        );
        // Chromium draws the disclosure symbols without a font: they do not
        // change the height of the line (the symbol font here is a
        // fallback font with larger metrics).
        let metrics_font = if disclosure {
            ctx.fonts
                .itemize("x", &query)
                .first()
                .map_or(run.font, |r| r.font)
        } else {
            run.font
        };
        let metrics = fonts::line_metrics(ctx.fonts, metrics_font, style.font_size, ctx.scale);
        let (above, below) = crate::inline::text_extent(style, metrics, ctx.scale);
        shaped.above = shaped.above.max(above);
        shaped.below = shaped.below.max(below);
        let glyphs = fonts::positioned_glyphs(&glyph_run);
        shaped.fragments.push(TextFragment {
            node: marker.base.node.unwrap_or(swb_dom::NodeId::DOCUMENT),
            style: Arc::clone(style),
            rect: Rect::new(
                shaped.width,
                -metrics.ascent,
                glyph_run.advance,
                metrics.ascent + metrics.descent,
            ),
            baseline: metrics.ascent,
            font: run.font,
            font_size: style.font_size,
            glyphs: glyphs.into(),
            text: Arc::from(text),
            carets: Arc::from([]),
            line_top: 0.0,
            line_height: metrics.ascent + metrics.descent,
            root: (!marker.outside).then(|| metrics.decoration_base(metrics.ascent)),
            symbol: None,
            ellipsized: false,
            hyphen: false,
        });
        shaped.width += glyph_run.advance;
    }
    if disclosure {
        shaped.width = DISCLOSURE_WIDTH * style.font_size;
    }
    shaped
}

/// A marker that is drawn as a shape ([`list_symbol`]). Its line has the
/// metrics of the marker's own font.
fn shape_symbol(ctx: &mut LayoutContext<'_>, marker: &Marker) -> Option<ShapedMarker> {
    let style = &marker.base.style;
    // A marker with its own `content` is text, also when that is a bullet.
    if !ctx.fonts.mac_rules() || style.content != swb_style::Content::Normal {
        return None;
    }
    let font = fonts::primary_font(ctx.fonts, style);
    let metrics = fonts::line_metrics(ctx.fonts, font, style.font_size, ctx.scale);
    let (symbol, width) = list_symbol::symbol(
        &style.list_style_type,
        &metrics,
        style.font_size,
        marker.outside,
        ctx.scale,
    )?;
    let (above, below) = crate::inline::text_extent(style, metrics, ctx.scale);
    let height = metrics.ascent + metrics.descent;
    Some(ShapedMarker {
        fragments: vec![TextFragment {
            node: marker.base.node.unwrap_or(swb_dom::NodeId::DOCUMENT),
            style: Arc::clone(style),
            rect: Rect::new(0.0, -metrics.ascent, width, height),
            baseline: metrics.ascent,
            font,
            font_size: style.font_size,
            glyphs: Arc::from([]),
            symbol: Some(symbol),
            text: Arc::from(marker.text.as_str()),
            carets: Arc::from([]),
            line_top: 0.0,
            line_height: height,
            root: (!marker.outside).then(|| metrics.decoration_base(metrics.ascent)),
            ellipsized: false,
            hyphen: false,
        }],
        width,
        above,
        below,
    })
}

/// The fragments of pending markers aligned with a baseline at
/// `baseline` (relative to the content box of the container being laid
/// out).
pub(crate) fn markers_at_baseline(
    ctx: &mut LayoutContext<'_>,
    markers: &[PendingMarker<'_>],
    baseline: f32,
) -> Vec<Fragment> {
    let mut out = Vec::new();
    for pending in markers {
        let shaped = shape_marker(ctx, pending.marker);
        let x = pending.x(shaped.width);
        out.extend(shaped.place(x, baseline));
    }
    out
}
