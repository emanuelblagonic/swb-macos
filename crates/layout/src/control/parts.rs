//! The parts of number, date, time, color and file fields that have boxes of their
//! own (ADR 0195): the parts of a date, the picker icon, the arrows of a number,
//! the swatch of a color and the button of a file field. The engine asks for them on macOS only.
//!
//! The icon, the arrows and the swatch are boxes of pseudo-elements, with their
//! styles: `::-webkit-calendar-picker-indicator`, `::-webkit-inner-spin-button`,
//! `::-webkit-color-swatch-wrapper` and `::-webkit-color-swatch`. Pages hide them,
//! stretch the icon over the whole field and round the swatch.
//!
//! Sizes follow Chrome 159 on macOS (measured):
//!
//! - A part of a date has a padding of 1 px; the texts between the parts have
//!   none. The field has room for the widest text of each part, but the parts
//!   follow each other without gaps, so the room that is left is at the end (at
//!   the start with `text-align: right`). What does not fit is clipped.
//! - The icon is at the right edge, also from right to left, in the middle of the
//!   height. An absolutely positioned icon takes no room; its containing block is
//!   the padding box of the field.
//! - The arrows are as high as the content, at most 27.5 px, and take 12 px from
//!   the width of the number.
//! - A file field is as wide as 34 zeros. Its button is a box in the lines of the field, also a
//!   float or a block if a page asks for it, and the text follows. A text that is longer than
//!   the space beside the button loses its middle.

use std::sync::Arc;

use swb_dom::NodeId;
use swb_style::{
    Appearance, ClipPath, ComputedStyle, Direction, Display, OutlineStyle, Overflow, Position,
    PseudoKind, Rgba, TextAlign, TextDecorationLine, TextOverflow, WhiteSpace,
};

use super::{Control, ControlBox, ControlContents, ControlKind, Inner, options_width, strut};
use crate::LayoutContext;
use crate::block::{
    Baselines, BoxEdges, ContainingBlock, finish_fragment, layout_flow_root, resolve_size,
};
use crate::box_tree::{
    BlockContainer, BoxBase, BuildContext, BuildState, ContainerBuilder, InlineFormattingContext,
    control_text,
};
use crate::fragment::{BoxContent, BoxFragment, Fragment};
use crate::geom::{Edges, Rect, clamp_length};
use crate::inline;

/// What a date or time field shows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DateField {
    /// The parts and the texts between them.
    pub pieces: Vec<DatePiece>,
    /// The part that the user changes (an index of the parts, without the texts), if
    /// the field has the focus.
    pub active: Option<usize>,
    /// True for a clock as the icon, false for a calendar.
    pub clock: bool,
}

/// A piece of a [`DateField`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DatePiece {
    /// What it shows.
    pub text: String,
    /// For a part: the texts that it has room for. Empty for the text between two
    /// parts.
    pub widest: Vec<String>,
}

impl DatePiece {
    /// True for a part that the user can change.
    pub fn is_part(&self) -> bool {
        !self.widest.is_empty()
    }
}

/// What a box inside of a form control shows.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ControlPart {
    /// The icon of a date field.
    Calendar,
    /// The icon of a time field.
    Clock,
    /// The two arrows of a number field.
    Spin,
    /// The color of a color field, instead of the background.
    Swatch(Rgba),
}

/// The background of the part that the user changes.
const ACTIVE_BACKGROUND: Rgba = Rgba::rgb(179, 215, 254);

/// The padding of a part of a date.
const PART_PADDING: f32 = 1.0;

/// The width of a file field, in zeros.
const FILE_CHARS: usize = 34;

/// The most height of the arrows of a number field.
const MAX_SPIN_HEIGHT: f32 = 27.5;

/// The styles of the boxes in a control; `None` for one that it does not have or
/// that a page hides.
#[derive(Debug, Default)]
pub(crate) struct PartStyles {
    icon: Option<Arc<ComputedStyle>>,
    spin: Option<Arc<ComputedStyle>>,
    wrapper: Option<Arc<ComputedStyle>>,
    swatch: Option<Arc<ComputedStyle>>,
    /// The style of the box of `::placeholder`, if it does more than hold the text.
    placeholder: Option<Arc<ComputedStyle>>,
}

impl PartStyles {
    /// The styles for the element `node` with `style`.
    pub(super) fn of(
        ctx: &BuildContext<'_>,
        node: NodeId,
        style: &ComputedStyle,
        control: &Control,
    ) -> PartStyles {
        let part = |kind| {
            let style = ctx.styles.pseudo(node, kind);
            style.filter(|s| s.display != Display::None).cloned()
        };
        let mut parts = PartStyles::default();
        if control.placeholder {
            let style = ctx.styles.pseudo(node, PseudoKind::Placeholder);
            parts.placeholder = style.and_then(|s| placeholder_style(s));
        }
        match control.kind {
            ControlKind::Date => parts.icon = part(PseudoKind::PickerIndicator),
            ControlKind::Color(_) => {
                parts.wrapper = part(PseudoKind::SwatchWrapper);
                parts.swatch = part(PseudoKind::Swatch);
            }
            // `appearance: textfield` on the field and `none` on the arrows both take
            // them away.
            ControlKind::TextField { .. }
                if control.spin
                    && !matches!(style.appearance, Appearance::None | Appearance::Textfield) =>
            {
                parts.spin =
                    part(PseudoKind::SpinButton).filter(|s| s.appearance != Appearance::None);
            }
            _ => {}
        }
        parts
    }

    /// True if the styles are the same objects.
    pub(crate) fn same(&self, old: &PartStyles) -> bool {
        let PartStyles {
            icon,
            spin,
            wrapper,
            swatch,
            placeholder,
        } = self;
        // The style of the placeholder is a copy for each layout.
        if *placeholder != old.placeholder {
            return false;
        }
        let pairs = [
            (icon, &old.icon),
            (spin, &old.spin),
            (wrapper, &old.wrapper),
            (swatch, &old.swatch),
        ];
        pairs.into_iter().all(|pair| match pair {
            (Some(new), Some(old)) => Arc::ptr_eq(new, old),
            (new, old) => new.is_none() && old.is_none(),
        })
    }

    /// The width that the boxes take from the text of a control whose content is
    /// `width` px wide.
    pub(super) fn room(&self, width: f32) -> f32 {
        let part = self.icon.as_ref().or(self.spin.as_ref());
        part.filter(|style| !is_out_of_flow(style))
            .map_or(0.0, |style| {
                let part = PartBox::resolve(style, width, None);
                clamp_length(part.width + part.margin.horizontal())
            })
    }

    /// The width that the boxes around the color of a color field need.
    pub(super) fn swatch_width(&self) -> f32 {
        let width = |style: &Arc<ComputedStyle>| {
            let part = PartBox::resolve(style, 0.0, None);
            part.width + part.margin.horizontal()
        };
        let Some(wrapper) = &self.wrapper else {
            return 0.0;
        };
        clamp_length(width(wrapper) + self.swatch.as_ref().map_or(0.0, width))
    }

    /// The least height of the content of a date field.
    pub(super) fn height(&self) -> f32 {
        let icon = self.icon.as_ref().filter(|style| !is_out_of_flow(style));
        icon.map_or(0.0, |style| {
            let part = PartBox::resolve(style, 0.0, None);
            clamp_length(part.height.unwrap_or(0.0) + part.margin.vertical())
        })
    }
}

fn is_out_of_flow(style: &ComputedStyle) -> bool {
    matches!(style.position, Position::Absolute | Position::Fixed)
}

/// The sizes of the box of a part: the border box, and what is around it.
struct PartBox {
    margin: Edges,
    width: f32,
    /// `None` for `auto`.
    height: Option<f32>,
}

impl PartBox {
    fn resolve(style: &ComputedStyle, width: f32, height: Option<f32>) -> PartBox {
        let edges = BoxEdges::resolve(style, width);
        let sum = edges.sum();
        let margin = |m: &swb_style::LengthPercentageOrAuto| m.resolve(width).unwrap_or(0.0);
        let own_width = resolve_size(
            &style.width,
            Some(width),
            style.box_sizing,
            sum.horizontal(),
        );
        let own_height = resolve_size(&style.height, height, style.box_sizing, sum.vertical());
        PartBox {
            margin: Edges::new(
                margin(&style.margin_top),
                margin(&style.margin_right),
                margin(&style.margin_bottom),
                margin(&style.margin_left),
            ),
            width: clamp_length(own_width.unwrap_or(0.0) + sum.horizontal()),
            height: own_height.map(|h| clamp_length(h + sum.vertical())),
        }
    }
}

/// The text of a part of a date, or between two parts.
#[derive(Debug)]
pub(crate) struct DateCell {
    pub(crate) ifc: InlineFormattingContext,
    /// The style of the box around the text and of the text.
    pub(crate) style: Arc<ComputedStyle>,
}

/// Builds the text of the date field `node` with `style`.
pub(super) fn build_date(
    node: NodeId,
    style: &ComputedStyle,
    field: &DateField,
    state: &mut BuildState,
) -> ControlContents {
    let mut text = ComputedStyle::anonymous_from(style);
    text.white_space = WhiteSpace::Pre;
    // `layout_date` aligns the text as a whole. The order of the parts does not
    // depend on the direction.
    text.text_align = TextAlign::Start;
    text.direction = Direction::Ltr;
    let mut active = text.clone();
    active.background_color = swb_style::Color::Rgba(ACTIVE_BACKGROUND);
    let (text, active) = (Arc::new(text), Arc::new(active));
    let mut part = 0;
    let cells = field.pieces.iter().map(|piece| {
        let is_active = piece.is_part() && field.active == Some(part);
        part += usize::from(piece.is_part());
        let style = Arc::clone(if is_active { &active } else { &text });
        DateCell {
            ifc: control_text(node, &style, &piece.text, false, state),
            style,
        }
    });
    ControlContents::Date {
        cells: cells.collect(),
        area: area_style(style),
    }
}

/// Builds the button and the text of the file field `node` with `style`.
pub(super) fn build_file(
    ctx: &BuildContext<'_>,
    node: NodeId,
    style: &Arc<ComputedStyle>,
    control: &Control,
    state: &mut BuildState,
) -> ControlContents {
    // `layout_file` cuts the text itself.
    let mut lines = (**style).clone();
    lines.white_space = WhiteSpace::Pre;
    lines.text_overflow = TextOverflow::Clip;
    let lines = Arc::new(lines);
    let mut builder = ContainerBuilder::new(Arc::clone(&lines));
    let button = ctx.styles.pseudo(node, PseudoKind::FileButton);
    if let Some(style) = button.and_then(button_style) {
        let base = state.numbered(BoxBase {
            node: Some(node),
            pseudo: Some(PseudoKind::FileButton),
            style,
            id: 0,
        });
        builder.push_box(ctx, base, state);
    }
    let text = Arc::new(ComputedStyle::anonymous_from(&lines));
    builder.push_generated(node, &text, &control.text);
    ControlContents::File {
        container: builder.finish(state),
        style: lines,
    }
}

/// The style of the button of a file field, a box of its own whatever its `display` is; `None`
/// without a box.
fn button_style(style: &Arc<ComputedStyle>) -> Option<Arc<ComputedStyle>> {
    let display = match style.display {
        Display::None => return None,
        Display::Block | Display::ListItem => Display::FlowRoot,
        Display::Flex | Display::Grid | Display::FlowRoot | Display::InlineBlock => {
            return Some(Arc::clone(style));
        }
        _ => Display::InlineBlock,
    };
    let mut style = (**style).clone();
    style.display = display;
    Some(Arc::new(style))
}

/// The content width of a file field with `style`: 34 zeros, in whole device px.
pub(super) fn file_width(ctx: &mut LayoutContext<'_>, style: &ComputedStyle) -> f32 {
    let zeros = [str::repeat("0", FILE_CHARS)];
    let width = options_width(ctx, style, &zeros, false) + FILE_CHARS as f32 * style.letter_spacing;
    super::ceil_px(width * ctx.scale) / ctx.scale
}

/// Lays out the button and the text of a file field in `cb`.
pub(super) fn layout_file(
    ctx: &mut LayoutContext<'_>,
    container: &BlockContainer,
    style: &Arc<ComputedStyle>,
    cb: ContainingBlock,
) -> Inner {
    let width = cb.width;
    let mut lines = layout_flow_root(ctx, container, style, cb, &mut Vec::new());
    let button = button_width(&lines.fragments, width);
    inline::cut_middle(ctx, &mut lines.fragments, width - button);
    let baseline = lines.baselines.first;
    Inner::boxes(lines.fragments, width, lines.content_height, baseline)
}

/// The width that the button of a file field takes, with its margins.
fn button_width(fragments: &[Fragment], width: f32) -> f32 {
    let button = fragments.iter().find_map(|fragment| match fragment {
        Fragment::Box(b) if b.pseudo == Some(PseudoKind::FileButton) => Some(b),
        _ => None,
    });
    button.map_or(0.0, |b| {
        let margin = PartBox::resolve(&b.style, width, None).margin;
        b.border_rect.width + margin.horizontal()
    })
}

/// The style of a box that clips the text of a control with `style`.
fn area_style(style: &ComputedStyle) -> Arc<ComputedStyle> {
    let mut area = ComputedStyle::anonymous_from(style);
    (area.overflow_x, area.overflow_y) = (Overflow::Clip, Overflow::Clip);
    Arc::new(area)
}

/// The style of the box around a placeholder with the style `style`; `None` if the
/// box would neither show nor move anything.
///
/// The placeholder is a block in the field, as wide as the text can be. Its opacity,
/// transforms, filter, background, border, padding, shadow, outline and text decoration
/// apply as on each box (measured in Chrome 159). Departure: its size, margins and position
/// do not.
fn placeholder_style(style: &ComputedStyle) -> Option<Arc<ComputedStyle>> {
    let padding = [
        &style.padding_top,
        &style.padding_right,
        &style.padding_bottom,
        &style.padding_left,
    ];
    let border = style.border_top_width
        + style.border_right_width
        + style.border_bottom_width
        + style.border_left_width;
    let is_seen = style.opacity < 1.0
        || !style.transform.is_empty()
        || style.translate.is_some()
        || style.rotate.is_some()
        || style.scale.is_some()
        || style.has_filter_effect()
        || crate::has_background(style)
        || !style.box_shadow.is_empty()
        || (style.outline_style != OutlineStyle::None && style.outline_width > 0.0)
        || style.clip_path != ClipPath::None
        || style.text_decoration_line != TextDecorationLine::default()
        || border > 0.0
        || padding.iter().any(|p| p.resolve(100.0) != 0.0);
    is_seen.then(|| {
        let mut boxed = style.clone();
        boxed.display = Display::Block;
        boxed.position = Position::Static;
        Arc::new(boxed)
    })
}

/// The padding and the border of the box of the placeholder, in a field with room for a
/// text `width` px wide.
pub(super) fn placeholder_edges(parts: &PartStyles, width: f32) -> Option<BoxEdges> {
    let style = parts.placeholder.as_ref()?;
    Some(BoxEdges::resolve(style, width))
}

/// Puts the lines `inner` of a placeholder into its box, `width` px wide with `edges`.
pub(super) fn placeholder_box(
    base: &BoxBase,
    parts: &PartStyles,
    inner: &mut Inner,
    width: f32,
    edges: &BoxEdges,
) {
    let Some(style) = &parts.placeholder else {
        return;
    };
    let sum = edges.sum();
    inner.height += sum.vertical();
    inner.width += sum.horizontal();
    for baseline in [&mut inner.baseline, &mut inner.last_baseline] {
        *baseline = baseline.map(|b| b + sum.top);
    }
    let base = BoxBase {
        node: base.node,
        pseudo: Some(PseudoKind::Placeholder),
        style: Arc::clone(style),
        id: base.id,
    };
    let rect = Rect::new(0.0, 0.0, width, inner.height);
    let lines = std::mem::take(&mut inner.fragments);
    let fragment = finish_fragment(&base, rect, edges, lines, Baselines::default());
    inner.fragments.push(Fragment::Box(fragment));
}

/// Clips the text `children` of a field or a select at the edges of its content box, from
/// `start` on and `width` px wide: a long text does not go under what a page or the
/// field shows in the padding and under the arrows (measured in Chrome 159). `height` is that
/// of the content box, in the padding `padding`.
pub(super) fn clip_text(
    style: &ComputedStyle,
    mut children: Vec<Fragment>,
    (start, width, height): (f32, f32, f32),
    padding: &Edges,
) -> Vec<Fragment> {
    if children.is_empty() {
        return children;
    }
    // Above and below, the box of the field clips.
    let rect = Rect::new(start, -padding.top, width, height + padding.vertical());
    for child in &mut children {
        child.move_by(-start, padding.top);
    }
    let area = finish_fragment(
        &anonymous(&area_style(style)),
        rect,
        &BoxEdges::default(),
        children,
        Baselines::default(),
    );
    vec![Fragment::Box(area)]
}

/// The width of the text of a date field: room for the widest text of each part.
pub(super) fn date_width(
    ctx: &mut LayoutContext<'_>,
    style: &ComputedStyle,
    field: &DateField,
) -> f32 {
    let widths = field.pieces.iter().map(|piece| {
        if piece.is_part() {
            options_width(ctx, style, &piece.widest, false) + 2.0 * PART_PADDING
        } else {
            options_width(ctx, style, std::slice::from_ref(&piece.text), false)
        }
    });
    widths.sum()
}

/// Lays out the text of a date field in an area `width` px wide: a box that clips,
/// with a box for each piece.
pub(super) fn layout_date(
    ctx: &mut LayoutContext<'_>,
    (cells, area): (&[DateCell], &Arc<ComputedStyle>),
    (field, style): (&DateField, &ComputedStyle),
    width: f32,
) -> Inner {
    let (above, below, _, _) = strut(ctx, style);
    let height = above + below + 2.0 * PART_PADDING;
    let mut baseline = PART_PADDING + above;
    let mut boxes: Vec<BoxFragment> = Vec::with_capacity(cells.len());
    let mut x = 0.0;
    for (cell, piece) in cells.iter().zip(&field.pieces) {
        let lines = inline::layout_inline_root(ctx, &cell.ifc, &cell.style, width);
        let right = lines.fragments.iter().map(|f| match f {
            Fragment::Text(t) => t.rect.right(),
            Fragment::Box(b) => b.border_rect.right(),
        });
        let text_width = clamp_length(right.fold(0.0, f32::max));
        let padding = if piece.is_part() { PART_PADDING } else { 0.0 };
        if let Some(first) = lines.first_baseline {
            baseline = PART_PADDING + first;
        }
        let rect = Rect::new(x, 0.0, text_width + 2.0 * padding, height);
        x = rect.right();
        let edges = BoxEdges {
            padding: Edges::new(PART_PADDING, padding, PART_PADDING, padding),
            border: Edges::ZERO,
        };
        let base = anonymous(&cell.style);
        let baselines = Baselines {
            first: Some(baseline),
            last: Some(baseline),
        };
        boxes.push(finish_fragment(
            &base,
            rect,
            &edges,
            lines.fragments,
            baselines,
        ));
    }
    let start = match style.text_align {
        TextAlign::Center | TextAlign::WebkitCenter => (width - x) / 2.0,
        TextAlign::Right | TextAlign::WebkitRight | TextAlign::End => width - x,
        _ => 0.0,
    };
    for cell in &mut boxes {
        cell.border_rect.x += start.max(0.0);
    }
    let area = finish_fragment(
        &anonymous(area),
        Rect::new(0.0, 0.0, width, height),
        &BoxEdges::default(),
        boxes.into_iter().map(Fragment::Box).collect(),
        Baselines {
            first: Some(baseline),
            last: Some(baseline),
        },
    );
    Inner::boxes(vec![Fragment::Box(area)], x, height, Some(baseline))
}

/// The base of a box that only holds the text of a control.
fn anonymous(style: &Arc<ComputedStyle>) -> BoxBase {
    BoxBase {
        node: None,
        pseudo: None,
        style: Arc::clone(style),
        id: 0,
    }
}

/// The boxes of the pseudo-elements of a control with a content box of `size` and
/// the padding `padding`, relative to the content box.
pub(super) fn boxes(
    base: &BoxBase,
    control: &ControlBox,
    size: (f32, f32),
    padding: &Edges,
) -> Vec<Fragment> {
    let ControlBox { control, parts, .. } = control;
    let mut boxes = Vec::new();
    let make = |kind, style: &Arc<ComputedStyle>| BoxBase {
        node: base.node,
        pseudo: Some(kind),
        style: Arc::clone(style),
        id: base.id,
    };
    if let Some(style) = &parts.icon {
        let clock = control.date.as_ref().is_some_and(|date| date.clock);
        let icon = if clock {
            ControlPart::Clock
        } else {
            ControlPart::Calendar
        };
        let part = PartBox::resolve(style, size.0, Some(size.1));
        let height = part.height.unwrap_or(0.0);
        let mut rect = Rect::new(
            size.0 - part.margin.right - part.width,
            (size.1 - height - part.margin.vertical()) / 2.0 + part.margin.top,
            part.width,
            height,
        );
        if is_out_of_flow(style) {
            let around = Rect::new(
                -padding.left,
                -padding.top,
                size.0 + padding.horizontal(),
                size.1 + padding.vertical(),
            );
            rect = positioned(style, rect, around);
        }
        let base = make(PseudoKind::PickerIndicator, style);
        boxes.push(part_box(&base, rect, icon, Vec::new()));
    }
    if let Some(style) = &parts.spin {
        let part = PartBox::resolve(style, size.0, Some(size.1));
        let height = part.height.unwrap_or(size.1.min(MAX_SPIN_HEIGHT));
        let rect = Rect::new(
            size.0 - part.margin.right - part.width,
            (size.1 - height) / 2.0,
            part.width,
            height,
        );
        let base = make(PseudoKind::SpinButton, style);
        boxes.push(part_box(&base, rect, ControlPart::Spin, Vec::new()));
    }
    if let ControlKind::Color(color) = control.kind
        && let Some(style) = &parts.wrapper
    {
        let rect = filling(style, size);
        let edges = BoxEdges::resolve(style, size.0);
        let inside = edges.sum();
        let inner = (
            (rect.width - inside.horizontal()).max(0.0),
            (rect.height - inside.vertical()).max(0.0),
        );
        let swatch = parts.swatch.iter().map(|style| {
            let base = make(PseudoKind::Swatch, style);
            let rect = filling(style, inner);
            part_box(&base, rect, ControlPart::Swatch(color), Vec::new())
        });
        let base = make(PseudoKind::SwatchWrapper, style);
        boxes.push(finish_fragment(
            &base,
            rect,
            &edges,
            swatch.map(Fragment::Box).collect(),
            Baselines::default(),
        ));
    }
    boxes.into_iter().map(Fragment::Box).collect()
}

/// The border box of a part that fills an area of `size` up to its margins; its
/// own width or height wins.
fn filling(style: &ComputedStyle, size: (f32, f32)) -> Rect {
    let part = PartBox::resolve(style, size.0, Some(size.1));
    let width = match style.width.as_length_percentage() {
        Some(_) => part.width,
        None => (size.0 - part.margin.horizontal()).max(0.0),
    };
    let height = (size.1 - part.margin.vertical()).max(0.0);
    Rect::new(
        part.margin.left,
        part.margin.top,
        width,
        part.height.unwrap_or(height),
    )
}

/// The place of the absolutely positioned box `rect` in the padding box `around`: an
/// inset that is `auto` on both sides leaves it where it is.
fn positioned(style: &ComputedStyle, rect: Rect, around: Rect) -> Rect {
    let part = PartBox::resolve(style, around.width, Some(around.height));
    let axis = |(start, end): (Option<f32>, Option<f32>),
                (own, is_auto): (f32, bool),
                (margin_start, margin_end): (f32, f32),
                (place, from, length): (f32, f32, f32)| {
        let stretched = length - margin_start - margin_end;
        match (start, end) {
            (Some(start), Some(end)) if is_auto => (
                from + start + margin_start,
                (stretched - start - end).max(0.0),
            ),
            (Some(start), _) => (from + start + margin_start, own),
            (None, Some(end)) => (from + length - end - margin_end - own, own),
            (None, None) => (place, own),
        }
    };
    let (x, width) = axis(
        (
            style.left.resolve(around.width),
            style.right.resolve(around.width),
        ),
        (part.width, style.width.as_length_percentage().is_none()),
        (part.margin.left, part.margin.right),
        (rect.x, around.x, around.width),
    );
    let (y, height) = axis(
        (
            style.top.resolve(around.height),
            style.bottom.resolve(around.height),
        ),
        (part.height.unwrap_or(0.0), part.height.is_none()),
        (part.margin.top, part.margin.bottom),
        (rect.y, around.y, around.height),
    );
    Rect::new(x, y, clamp_length(width), clamp_length(height))
}

fn part_box(
    base: &BoxBase,
    rect: Rect,
    content: ControlPart,
    children: Vec<Fragment>,
) -> BoxFragment {
    let edges = BoxEdges::resolve(&base.style, rect.width);
    let mut fragment = finish_fragment(base, rect, &edges, children, Baselines::default());
    fragment.content = BoxContent::Part(content);
    fragment
}
