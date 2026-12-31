//! Form controls: text fields, text areas, buttons, checkboxes, radio
//! buttons and drop-down selects.
//!
//! The engine knows the state of each control (its value, checkedness,
//! caret) and supplies it through [`FormControls`]. A control is an atomic
//! box with its own formatting context, like a replaced element (also
//! with `display: inline` or `block`). Box construction gives it generated
//! content:
//!
//! - text fields, buttons and selects: one line of text (the value or the
//!   placeholder, the label, the selected option) in an inline formatting
//!   context; text areas: the value, wrapped;
//! - `<button>` elements: their DOM content (as flex or grid items with
//!   `display: flex` or `display: grid`);
//! - checkboxes, radio buttons, sliders, `<progress>` and `<meter>`:
//!   nothing (paint draws them).
//!
//! The text of a text field or a text area has caret stops: byte offsets
//! in [`Control::text`]. Its text fragments belong to the control element.
//!
//! Sizes follow Chromium 148 (measured; see `tests/layout/forms-*.html`):
//!
//! - A text field is `size` characters wide (default 20): with the average
//!   character width `a` of the primary font and its maximum character
//!   width `m` (the bounding box width, rounded), `ceil(a * size + m - a)`.
//!   `a` is OS/2 `xAvgCharWidth`, rounded up when its fraction is 0.5 or
//!   more (a value that would round down is used as it is), both at the
//!   font size in 26.6 fixed point. When the first family of
//!   `font-family` is one of `ZERO_WIDTH_FAMILIES` (`Courier`, `Times`,
//!   `Helvetica` and others), `a` is the width of `0` and `m` is not
//!   added. The height is the line height.
//! - A text area is `ceil(a * cols)` plus a scroll bar (15 px) wide and
//!   `rows` lines high.
//! - Buttons and `<button>` elements are as wide as their content; their
//!   flow content is centered vertically. The content of a `<button>`
//!   with `display: flex` or `display: grid` is not centered: the button
//!   is an ordinary flex or grid container (its height, `align-items`,
//!   `align-content` and track sizes apply; measured in Chromium 148,
//!   `tools/probes/grid-button.json`).
//! - A select is as wide as its widest option (indented by four spaces in
//!   an `optgroup`, measured with the select's font, rounded up) plus 4 px
//!   of padding on the left and 16 px on the right (the arrow), and one
//!   line plus 1 px above and below high. With `appearance: none` there is
//!   no such padding and no arrow: the box is the CSS padding around one
//!   line.
//! - On macOS (Chrome 159) `a` is the width of `x` and `m` the ascent
//!   ([`mac_char_width`]), the scroll bar of a text area is 16 px and the
//!   right padding of a select 12 px wide.
//! - Checkboxes and radio buttons are 13 × 13 px; their baseline is the
//!   bottom of the border box.
//! - A slider is 129 × 16 px with the same baseline (Chrome 159 on macOS).
//! - The parts of number, date, time and color fields: see [`parts`].
//!
//! The baseline of a text field, a button or a select is the baseline of
//! its text (the bottom of the content box for an empty `<button>`); a
//! text area has none (it is a scroll container).

use std::borrow::Cow;
use std::sync::Arc;

use swb_dom::NodeId;
use swb_style::{
    Appearance, BackgroundBox, BorderStyle, BoxSizing, ComputedStyle, Display, FieldSizing,
    LineHeight, Overflow, PseudoKind, Rgba, TextOverflow, WhiteSpace,
};

use crate::LayoutContext;
use crate::aspect::GivenHeight;
use crate::block::{
    Baselines, BoxEdges, ContainingBlock, ContentHeight, SizeLimits, clamp_height, finish_fragment,
    layout_flow_root,
};
use crate::box_tree::{
    BlockContainer, BoxBase, BuildContext, BuildState, IndependentBox, IndependentContents,
    InlineFormattingContext, build_block_container, build_item_boxes, control_text,
};
use crate::fonts;
use crate::fragment::{BoxContent, BoxFragment, ControlContent, Fragment};
use crate::geom::{Edges, Point, Rect, clamp_length};
use crate::inline;
use crate::intrinsic::{self, ContentSizes};
use crate::keywords::definite_height;

mod parts;

pub use parts::{ControlPart, DateField, DatePiece};
pub(crate) use parts::{DateCell, PartStyles};

/// The states of form controls, supplied by the engine.
pub trait FormControls {
    /// True if element `node` is a form control. Cheaper than
    /// [`FormControls::control`].
    fn is_control(&self, node: NodeId) -> bool;

    /// The control that element `node` renders, or `None` if it is not a
    /// form control (it then gets an ordinary box).
    fn control(&self, node: NodeId) -> Option<Control>;
}

/// A [`FormControls`] without controls: every element gets an ordinary
/// box.
pub struct NoFormControls;

impl FormControls for NoFormControls {
    fn is_control(&self, _node: NodeId) -> bool {
        false
    }

    fn control(&self, _node: NodeId) -> Option<Control> {
        None
    }
}

/// How a form control is laid out and painted.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ControlKind {
    /// A one-line text field, `size` characters wide.
    TextField {
        /// The `size` attribute (at least 1).
        size: u32,
    },
    /// A text area of `cols` × `rows` characters.
    TextArea {
        /// The `cols` attribute (at least 1).
        cols: u32,
        /// The `rows` attribute (at least 1).
        rows: u32,
    },
    /// An `input` button (submit, reset, button): its label.
    Button,
    /// A `<button>` element: its content.
    ButtonElement,
    /// A checkbox.
    Checkbox,
    /// A radio button.
    Radio,
    /// A drop-down `<select>`: the selected option and an arrow.
    Select,
    /// A date or time field ([`Control::date`]).
    Date,
    /// A color field: its color.
    Color(Rgba),
    /// A file field: a button ([`Control::button`]) and the text, for example the name of
    /// the file.
    File,
    /// A slider (`<input type=range>`).
    Range {
        /// Where the thumb is, from 0 (the start) to 1.
        position: f32,
    },
    /// A `<progress>` bar.
    Progress {
        /// The part that is done, from 0 to 1; `None` if nobody knows.
        done: Option<f32>,
    },
    /// A `<meter>`.
    Meter {
        /// The filled part, from 0 to 1.
        filled: f32,
        /// How good the value is.
        level: MeterLevel,
    },
}

/// The region of a `<meter>` that its value is in.
/// <https://html.spec.whatwg.org/multipage/form-elements.html#the-meter-element>
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MeterLevel {
    /// The region of the optimum.
    Optimum,
    /// The region next to it.
    Suboptimal,
    /// The region beyond that.
    Poor,
}

impl ControlKind {
    /// True for the controls without text or content: paint draws them.
    fn is_drawn(self) -> bool {
        matches!(
            self,
            ControlKind::Checkbox
                | ControlKind::Radio
                | ControlKind::Range { .. }
                | ControlKind::Progress { .. }
                | ControlKind::Meter { .. }
                | ControlKind::Color(_)
        )
    }
}

/// A form control as layout sees it.
#[derive(Clone, Debug, PartialEq)]
pub struct Control {
    /// The kind.
    pub kind: ControlKind,
    /// The text that the control shows: the value of a text field (one
    /// bullet per character for a password), the placeholder, the label
    /// of a button, the selected option of a select. Empty for the other
    /// kinds.
    pub text: String,
    /// True if `text` is the placeholder, which has the `::placeholder`
    /// style and no caret stops.
    pub placeholder: bool,
    /// The labels of all options of a select (indented in an `optgroup`),
    /// for its width.
    pub options: Vec<String>,
    /// The caret offset in `text` (a character boundary), if the control
    /// is focused and editable and the selection is collapsed.
    pub caret: Option<usize>,
    /// The moving end of the selection (the caret position, also with a
    /// selection or in a read-only field) as an offset in `text`, if the
    /// control is focused. Layout scrolls the text so that it is visible.
    pub focus: Option<usize>,
    /// The scroll offset of the text (from the previous layout, see
    /// [`ControlContent::scroll`]).
    pub scroll: Point,
    /// True if `text-overflow: ellipsis` does not cut the text: a field with the focus or
    /// a read-only one (measured in Chrome 159).
    pub uncut: bool,
    /// True for a checked checkbox or radio button.
    pub checked: bool,
    /// True if the control is disabled.
    pub disabled: bool,
    /// `Some` if the control takes `field-sizing: content` (text fields of
    /// the text-like types, text areas and selects): the width of the inner
    /// buttons that the field keeps while it shows a value or nothing (the
    /// spin buttons of a number field, the cancel button of a search field).
    pub content_fit: Option<f32>,
    /// True for a number field with arrows ([`ControlPart::Spin`]).
    pub spin: bool,
    /// What a [`ControlKind::Date`] shows.
    pub date: Option<DateField>,
    /// The label of the button in a [`ControlKind::File`].
    pub button: String,
}

/// The box of a form control.
#[derive(Debug)]
pub(crate) struct ControlBox {
    pub(crate) control: Control,
    pub(crate) contents: ControlContents,
    /// The styles of the boxes of its pseudo-elements.
    pub(crate) parts: PartStyles,
}

/// The content of a control box.
#[derive(Debug)]
pub(crate) enum ControlContents {
    /// Nothing (checkboxes and radio buttons).
    None,
    /// Generated text in the style `style`.
    Text {
        ifc: InlineFormattingContext,
        style: Arc<ComputedStyle>,
    },
    /// The pieces of a date field, and the style of the box around them.
    Date {
        cells: Vec<DateCell>,
        area: Arc<ComputedStyle>,
    },
    /// The button of a file field and the text after it, and the style of the lines.
    File {
        container: BlockContainer,
        style: Arc<ComputedStyle>,
    },
    /// The DOM content of a `<button>`.
    Flow(BlockContainer),
    /// The DOM content of a `<button>` with `display: flex`: flex items.
    Flex(Vec<IndependentBox>),
    /// The DOM content of a `<button>` with `display: grid`: grid items.
    Grid(Vec<IndependentBox>),
}

/// The size of checkboxes and radio buttons (Chromium's theme).
const CHECKBOX_SIZE: f32 = 13.0;

/// The content size of a slider (measured in Chrome 159 on macOS).
const RANGE_SIZE: (f32, f32) = (129.0, 16.0);

/// The width that Chromium reserves for the scroll bar of a text area, on
/// Linux and on macOS.
const SCROLLBAR_WIDTH: f32 = 15.0;
const MAC_SCROLLBAR_WIDTH: f32 = 16.0;

/// The space around the label of a select.
#[derive(Clone, Copy)]
struct SelectPadding {
    left: f32,
    /// Includes the arrow.
    right: f32,
    top: f32,
    bottom: f32,
}

impl SelectPadding {
    fn vertical(self) -> f32 {
        self.top + self.bottom
    }
}

/// The space around the label of a select with `appearance: auto`.
const SELECT_PADDING: SelectPadding = SelectPadding {
    left: 4.0,
    right: 16.0,
    top: 1.0,
    bottom: 1.0,
};

/// The space on the right of the label on macOS.
const MAC_SELECT_RIGHT: f32 = 12.0;

/// The space around the label of the select with `style`: none with
/// `appearance: none`, where only the CSS padding counts (measured in
/// Chromium 148, `tools/probes/svg-symbol.json`, cases `select-*`).
fn select_padding(ctx: &LayoutContext<'_>, style: &ComputedStyle) -> SelectPadding {
    if style.appearance == Appearance::None {
        SelectPadding {
            left: 0.0,
            right: 0.0,
            top: 0.0,
            bottom: 0.0,
        }
    } else if ctx.fonts.mac_rules() {
        SelectPadding {
            right: MAC_SELECT_RIGHT,
            ..SELECT_PADDING
        }
    } else {
        SELECT_PADDING
    }
}

/// At most this many options count for the width of a select (the engine
/// sends at most this many labels).
pub const MAX_SELECT_OPTIONS: usize = 10_000;

/// The families whose text fields and text areas Chromium measures with
/// the width of `0` instead of the average character width, when the
/// family is the first one of `font-family`. Names match case-sensitively.
/// In byte order, for binary search.
///
/// Measured with Chromium 148 (`swbtools measure text-field-families`,
/// docs/testing.md): of about 450 candidate families (generic families
/// and common Windows, macOS and Linux family names), these are the ones
/// whose text field has the width of `size` zeros. A family that the
/// measurement did not try can be missing.
const ZERO_WIDTH_FAMILIES: [&str; 34] = [
    "#GungSeo",
    "#HeadLineA",
    "#PCMyungjo",
    "#PilGi",
    "American Typewriter",
    "Apple Braille",
    "Apple LiGothic",
    "Apple LiSung",
    "Apple Symbols",
    "AppleGothic",
    "AppleMyungjo",
    "Arial Hebrew",
    "Chalkboard",
    "Cochin",
    "Corsiva Hebrew",
    "Courier",
    "Euphemia UCAS",
    "Geneva",
    "Gill Sans",
    "Hei",
    "Helvetica",
    "Hoefler Text",
    "InaiMathi",
    "Kai",
    "Lucida Grande",
    "Marker Felt",
    "Monaco",
    "Mshtakan",
    "New Peninim MT",
    "Osaka",
    "Raanana",
    "STHeiti",
    "Symbol",
    "Times",
];

/// Builds the contents of the box of control element `node`, if it is a
/// control.
pub(crate) fn build(
    ctx: &BuildContext<'_>,
    node: NodeId,
    base: &BoxBase,
    state: &mut BuildState,
) -> Option<IndependentContents> {
    let control = ctx.controls.control(node)?;
    let contents = match control.kind {
        kind if kind.is_drawn() => ControlContents::None,
        ControlKind::ButtonElement => match base.style.display {
            Display::Flex | Display::InlineFlex => {
                ControlContents::Flex(build_item_boxes(ctx, base, state))
            }
            Display::Grid | Display::InlineGrid => {
                ControlContents::Grid(build_item_boxes(ctx, base, state))
            }
            _ => ControlContents::Flow(build_block_container(ctx, base, state)),
        },
        ControlKind::Date => match &control.date {
            Some(field) => parts::build_date(node, &base.style, field, state),
            None => ControlContents::None,
        },
        ControlKind::File => parts::build_file(ctx, node, &base.style, &control, state),
        _ => {
            let style = text_style(ctx, node, &base.style, &control);
            let selectable = !control.placeholder
                && matches!(
                    control.kind,
                    ControlKind::TextField { .. } | ControlKind::TextArea { .. }
                );
            let ifc = control_text(node, &style, &control.text, selectable, state);
            ControlContents::Text { ifc, style }
        }
    };
    let parts = PartStyles::of(ctx, node, &base.style, &control);
    Some(IndependentContents::Control(Box::new(ControlBox {
        control,
        contents,
        parts,
    })))
}

/// Builds the contents of the button in a file field, `base`.
pub(crate) fn build_file_button(
    ctx: &BuildContext<'_>,
    base: &BoxBase,
    state: &mut BuildState,
) -> Option<IndependentContents> {
    let node = base.node?;
    let mut field = ctx.controls.control(node)?;
    let control = Control {
        kind: ControlKind::Button,
        text: std::mem::take(&mut field.button),
        ..field
    };
    let style = text_style(ctx, node, &base.style, &control);
    let ifc = control_text(node, &style, &control.text, false, state);
    Some(IndependentContents::Control(Box::new(ControlBox {
        control,
        contents: ControlContents::Text { ifc, style },
        parts: PartStyles::default(),
    })))
}

/// The style of the text of a control: the control's style (or its
/// `::placeholder` style) inherited by an anonymous box. Text fields,
/// buttons and selects do not wrap.
fn text_style(
    ctx: &BuildContext<'_>,
    node: NodeId,
    style: &Arc<ComputedStyle>,
    control: &Control,
) -> Arc<ComputedStyle> {
    let source = if control.placeholder {
        ctx.styles
            .pseudo(node, PseudoKind::Placeholder)
            .unwrap_or(style)
    } else {
        style
    };
    let mut text = ComputedStyle::anonymous_from(source);
    text.white_space = match control.kind {
        ControlKind::TextArea { .. } if control.placeholder => WhiteSpace::PreWrap,
        ControlKind::TextArea { .. } => style.white_space,
        _ => WhiteSpace::Pre,
    };
    let in_field = matches!(control.kind, ControlKind::TextField { .. });
    if in_field && control.placeholder || ignores_line_height(control.kind, style) {
        text.line_height = LineHeight::Normal;
    }
    if style.text_overflow == TextOverflow::Ellipsis
        && !control.uncut
        && !matches!(control.kind, ControlKind::TextArea { .. })
    {
        text.text_overflow = TextOverflow::Ellipsis;
        text.overflow_x = Overflow::Clip;
    }
    Arc::new(text)
}

/// True if a control has the normal line height although its style has another one: a
/// text field whose line height, in whole px, is not greater than the font size (measured in
/// Chrome 159 with ten line heights in four fonts).
fn ignores_line_height(kind: ControlKind, style: &ComputedStyle) -> bool {
    matches!(kind, ControlKind::TextField { .. })
        && style
            .line_height
            .resolve(style.font_size)
            .is_some_and(|line| line.floor() <= style.font_size)
}

/// The min-content and max-content widths of a control's content box.
pub(crate) fn content_sizes(
    ctx: &mut LayoutContext<'_>,
    base: &BoxBase,
    control: &ControlBox,
) -> ContentSizes {
    let style = &*base.style;
    if fits_content(style, control) {
        let width = clamp_length(fitted_width(ctx, style, control));
        return ContentSizes {
            min: width,
            max: width,
        };
    }
    let pad = select_padding(ctx, style);
    let width = match (&control.control.kind, &control.contents) {
        (ControlKind::TextField { size }, _) => text_field_width(ctx, style, *size),
        (ControlKind::TextArea { cols, .. }, _) => text_area_width(ctx, style, *cols),
        (ControlKind::Checkbox | ControlKind::Radio, _) => checkbox_content_size(style, true),
        (ControlKind::Range { .. }, _) => RANGE_SIZE.0,
        (ControlKind::File, _) => parts::file_width(ctx, style),
        (ControlKind::Select, _) => {
            options_width(ctx, style, &control.control.options, true) + pad.left + pad.right
        }
        (ControlKind::Button, ControlContents::Text { ifc, style }) => {
            inline::content_sizes(ctx, ifc, style).max
        }
        (ControlKind::Color(_), _) => control.parts.swatch_width(),
        (ControlKind::Date, _) => {
            let text = control.control.date.as_ref();
            let text = text.map_or(0.0, |date| parts::date_width(ctx, style, date));
            text + control.parts.room(0.0)
        }
        (ControlKind::ButtonElement, ControlContents::Flow(container)) => {
            return intrinsic::container_content_sizes(ctx, container, style);
        }
        (ControlKind::ButtonElement, ControlContents::Flex(items)) => {
            return intrinsic::flex_content_sizes(ctx, style, items);
        }
        (ControlKind::ButtonElement, ControlContents::Grid(items)) => {
            return crate::grid::content_sizes(ctx, base, items);
        }
        _ => 0.0,
    };
    let width = clamp_length(width);
    ContentSizes {
        min: width,
        max: width,
    }
}

/// True if a percentage in `width` does not keep the control from getting
/// narrower than its content in a container that is as narrow as possible: a
/// compressible replaced element (CSS Sizing 3 §5.2.2,
/// <https://drafts.csswg.org/css-sizing-3/#min-content-zero>; the kinds are
/// those of Chrome 159, where `max-width` does not count).
pub(crate) fn is_compressible(control: &ControlBox) -> bool {
    matches!(
        control.control.kind,
        ControlKind::TextField { .. }
            | ControlKind::TextArea { .. }
            | ControlKind::Select
            | ControlKind::Range { .. }
            | ControlKind::File
    )
}

/// True if the control is sized by its content: `field-sizing: content` on
/// a control that takes it.
fn fits_content(style: &ComputedStyle, control: &ControlBox) -> bool {
    style.field_sizing == FieldSizing::Content && control.control.content_fit.is_some()
}

/// The content-box width of a control with `field-sizing: content`
/// (CSS Sizing 4 section 6.1; measured in Chromium 148, `fs-*`): the width
/// of the text it shows (the value, else the placeholder) and at least
/// 1 px, plus the inner buttons of a number or search field that shows a
/// value or nothing; for a select, the selected option; for a file field, the button and
/// the text. `size`, `cols` and `rows` do not count.
fn fitted_width(ctx: &mut LayoutContext<'_>, style: &ComputedStyle, control: &ControlBox) -> f32 {
    let text = match &control.contents {
        ControlContents::Text { ifc, style } => inline::content_sizes(ctx, ifc, style).max,
        ControlContents::File { container, style } => {
            return intrinsic::container_content_sizes(ctx, container, style).max;
        }
        _ => 0.0,
    };
    let buttons = if control.control.placeholder {
        0.0
    } else {
        control.control.content_fit.unwrap_or(0.0)
    };
    let around = parts::placeholder_edges(&control.parts, 0.0).unwrap_or_default();
    let text = text + around.sum().horizontal();
    let pad = select_padding(ctx, style);
    match control.control.kind {
        ControlKind::TextField { .. } => text.max(1.0) + buttons,
        ControlKind::TextArea { .. } => text.max(1.0),
        ControlKind::Select => {
            options_width(
                ctx,
                style,
                std::slice::from_ref(&control.control.text),
                false,
            ) + pad.left
                + pad.right
        }
        _ => 0.0,
    }
}

/// The laid-out content of a control, relative to the top left of the area
/// it is placed in.
struct Inner {
    fragments: Vec<Fragment>,
    /// The width of the text (the right edge of its last glyph).
    width: f32,
    /// The height of the content: the line boxes, or one line if there is
    /// no text.
    height: f32,
    /// The baseline of the first line.
    baseline: Option<f32>,
    /// The baseline of the last line: the same, except for the content of a
    /// `<button>` (see [`layout_content`]).
    last_baseline: Option<f32>,
    /// The caret, if the control has one.
    caret: Option<Rect>,
    /// The position of the moving end of the selection, which scrolling
    /// keeps visible.
    focus: Option<Rect>,
}

impl Inner {
    /// Content without text: block, flex or grid children (or none).
    fn boxes(fragments: Vec<Fragment>, width: f32, height: f32, baseline: Option<f32>) -> Inner {
        Inner {
            fragments,
            width,
            height,
            baseline,
            last_baseline: baseline,
            caret: None,
            focus: None,
        }
    }
}

/// Lays out a control with a content-box width of `content_width`. The
/// height is `content_height` if given, else the specified height, else the
/// one from the `aspect-ratio`, else the intrinsic height; then clamped. The
/// fragment is at (0, 0).
pub(crate) fn layout(
    ctx: &mut LayoutContext<'_>,
    base: &BoxBase,
    control: &ControlBox,
    content_width: f32,
    given: ContentHeight,
    cb: ContainingBlock,
) -> BoxFragment {
    let style = &base.style;
    let edges = BoxEdges::resolve(style, cb.width);
    let edge_sum = edges.sum();
    let kind = control.control.kind;
    let (content_height, is_base) = match given {
        ContentHeight::Own => (None, true),
        ContentHeight::Definite(h) => (Some(h), true),
        ContentHeight::Fixed(h) => (Some(h), false),
    };
    let pad = select_padding(ctx, style);
    let text_width = match kind {
        ControlKind::Select => (content_width - pad.left - pad.right).max(0.0),
        _ => (content_width - control.parts.room(content_width)).max(0.0),
    };
    let ratio_height = match content_height {
        None => crate::aspect::auto_height(style, &edges, content_width, cb),
        Some(_) => None,
    };
    let heights = ContainerHeights {
        given: content_height,
        from_ratio: ratio_height,
        is_base,
    };
    let container = layout_container(ctx, base, control, content_width, heights, cb);
    let is_container = container.is_some();
    let gap = select_line_gap(ctx, style, kind);
    let (inner, height) = container.unwrap_or_else(|| {
        let area = ContainingBlock {
            width: text_width,
            height: heights.base(style, cb),
        };
        let mut inner = layout_inner(ctx, base, control, area);
        inner.height = (inner.height - gap).max(0.0);
        let least = control.parts.height().max(inner.height);
        let height = content_height
            .unwrap_or_else(|| own_height(ctx, style, control, (least, ratio_height), cb));
        (inner, height)
    });
    // Flex and grid containers fill their box: nothing to center.
    let (x, y) = if is_container {
        (0.0, 0.0)
    } else {
        content_position(pad, kind, height, inner.height)
    };
    let scroll = scroll_offset(&control.control, &inner, text_width, height);
    let dx = x - scroll.x;
    let dy = y - scroll.y - (gap / 2.0 * ctx.scale).floor() / ctx.scale;
    let mut children = inner.fragments;
    for child in &mut children {
        child.move_by(dx, dy);
    }
    let clips = match kind {
        ControlKind::TextField { .. } => inner.width > text_width || scroll.x > 0.0,
        ControlKind::Select => inner.width > text_width,
        _ => false,
    };
    if clips {
        let area = (x, text_width, height);
        children = parts::clip_text(style, children, area, &edges.padding);
    }
    children.extend(parts::boxes(
        base,
        control,
        (content_width, height),
        &edges.padding,
    ));
    let border_box = Rect::new(
        0.0,
        0.0,
        content_width + edge_sum.horizontal(),
        height + edge_sum.vertical(),
    );
    let of_text = Baselines {
        first: inner.baseline.map(|b| b + dy),
        last: inner.last_baseline.map(|b| b + dy),
    };
    let baselines = baselines(style, kind, of_text, (height, &edge_sum));
    let mut fragment = finish_fragment(base, border_box, &edges, children, baselines);
    fragment.content = BoxContent::Control(ControlContent {
        kind,
        checked: control.control.checked,
        disabled: control.control.disabled,
        native: has_native_look(kind, style),
        caret: inner
            .caret
            .map(|c| c.translate(Point::new(dx + edge_sum.left, dy + edge_sum.top))),
        scroll,
    });
    fragment
}

/// The content height of a control that is given none. `least` is that of its content.
fn own_height(
    ctx: &mut LayoutContext<'_>,
    style: &ComputedStyle,
    control: &ControlBox,
    (least, ratio_height): (f32, Option<f32>),
    cb: ContainingBlock,
) -> f32 {
    let fit = fits_content(style, control).then(|| {
        (
            control.control.text.is_empty(),
            control.control.text.matches('\n').count() + 1,
        )
    });
    let intrinsic = intrinsic_height(ctx, style, control.control.kind, least, fit);
    let vertical = BoxEdges::resolve(style, cb.width).sum().vertical();
    let specified = definite_height(style, cb, vertical);
    let height = match ratio_height {
        Some(h) if crate::aspect::grows_to_content(style) => h.max(intrinsic),
        Some(h) => h,
        None => specified.unwrap_or(intrinsic),
    };
    SizeLimits::of_content_height(style, cb, vertical, intrinsic).clamp(height)
}

/// The baselines of a control from its top border edge. `text` are those of its
/// text from the content box, which is `height` high in the padding and border `edges`.
fn baselines(
    style: &ComputedStyle,
    kind: ControlKind,
    text: Baselines,
    (height, edges): (f32, &Edges),
) -> Baselines {
    // As for block containers (`block::compute_sized`).
    if style.has_layout_containment() || style.skips_contents() {
        return Baselines::default();
    }
    if kind.is_drawn() {
        let bottom = Some(height + edges.vertical());
        return Baselines {
            first: bottom,
            last: bottom,
        };
    }
    let text = text.offset(edges.top);
    // In a line (`inline::layout_atomic`), a text area is at its bottom margin
    // edge, and a button without text at the bottom of its content box. As flex
    // and grid items they have their first line and the bottom of the border
    // box (measured in Chrome 159).
    let last = match kind {
        ControlKind::TextArea { .. } => None,
        ControlKind::ButtonElement => text.last.or(Some(edges.top + height)),
        _ => text.last,
    };
    Baselines { last, ..text }
}

/// Puts the text `inner` of a control, `width` px wide, on the line that the control has
/// whatever the text's own line is (measured in Chrome 159):
///
/// - A text field and a select have the line of their first font, also if the text has
///   characters of another one. The placeholder of a text field is on the same
///   baseline, whatever its font, padding and border are. With
///   `field-sizing: content` a text field is at least as high as its text or the box of its placeholder.
/// - A select has the normal line height on macOS, unless its `appearance` is `none`.
fn place_on_line(
    ctx: &mut LayoutContext<'_>,
    style: &ComputedStyle,
    control: &ControlBox,
    width: f32,
    inner: &mut Inner,
) {
    let kind = control.control.kind;
    let in_field = matches!(kind, ControlKind::TextField { .. });
    if !in_field && kind != ControlKind::Select {
        return;
    }
    let mut line = Cow::Borrowed(style);
    if !in_field && has_mac_line(ctx, style) || ignores_line_height(kind, style) {
        line.to_mut().line_height = LineHeight::Normal;
    }
    let (above, below, ascent, descent) = strut(ctx, &line);
    let grows = in_field && fits_content(style, control) && inner.height > above + below;
    let baseline = if grows {
        inner.baseline.unwrap_or(above)
    } else {
        let dy = above - inner.baseline.unwrap_or(above);
        for fragment in &mut inner.fragments {
            fragment.move_by(0.0, dy);
        }
        for rect in [&mut inner.caret, &mut inner.focus].into_iter().flatten() {
            rect.y += dy;
        }
        inner.height = above + below;
        (inner.baseline, inner.last_baseline) = (Some(above), Some(above));
        above
    };
    // The caret of an empty field is that of the value.
    if in_field && control.control.placeholder {
        let caret = Rect::new(
            empty_line_x(style, width),
            baseline - ascent,
            1.0,
            ascent + descent,
        );
        inner.caret = inner.caret.map(|_| caret);
        inner.focus = inner.focus.map(|_| caret);
    }
}

/// True if a select has the line height `normal` whatever its style says.
fn has_mac_line(ctx: &LayoutContext<'_>, style: &ComputedStyle) -> bool {
    ctx.fonts.mac_rules() && style.appearance != Appearance::None
}

/// The content-box height of a control without a specified height, for
/// content `inner_height` px high.
fn intrinsic_height(
    ctx: &mut LayoutContext<'_>,
    style: &ComputedStyle,
    kind: ControlKind,
    inner_height: f32,
    fit: Option<(bool, usize)>,
) -> f32 {
    let pad = select_padding(ctx, style);
    match (kind, fit) {
        // With `field-sizing: content` the lines of the text count (also an
        // empty last line); a select without text has no line.
        (ControlKind::TextArea { .. }, Some((_, lines))) => {
            clamp_length(inner_height.max(lines as f32 * line_height(ctx, style)))
        }
        (ControlKind::TextArea { rows, .. }, None) => {
            clamp_length(rows as f32 * line_height(ctx, style))
        }
        (ControlKind::Checkbox | ControlKind::Radio, _) => checkbox_content_size(style, false),
        (ControlKind::Range { .. }, _) => RANGE_SIZE.1,
        (ControlKind::Select, Some((true, _))) => pad.vertical(),
        (ControlKind::Select, _) => inner_height + pad.top + pad.bottom,
        // A text field whose `height` does not count (it is a percentage of
        // nothing, or a flex container asks for the height of the content) has
        // the normal line height (measured in Chrome 159).
        (ControlKind::TextField { .. }, None) if !style.height.is_auto() => {
            let mut line = style.clone();
            line.line_height = LineHeight::Normal;
            let (above, below, ..) = strut(ctx, &line);
            above + below
        }
        _ => inner_height,
    }
}

/// The part of the line of a select that does not count for its height: on
/// macOS the line gap of a font with a normal line height (measured in Chrome
/// 159 with ten fonts at 13 sizes; only Arial has a gap).
fn select_line_gap(ctx: &mut LayoutContext<'_>, style: &ComputedStyle, kind: ControlKind) -> f32 {
    if !ctx.fonts.mac_rules()
        || kind != ControlKind::Select
        || (style.line_height != LineHeight::Normal && !has_mac_line(ctx, style))
    {
        return 0.0;
    }
    let font = fonts::primary_font(ctx.fonts, style);
    let metrics = ctx.fonts.metrics(font, style.font_size * ctx.scale);
    metrics.rounded_line_gap() / ctx.scale
}

/// Where content `inner_height` px high goes in a content box `height` px
/// high, before scrolling: text areas start at the top, other controls
/// center their content vertically (buttons only if it fits).
fn content_position(
    pad: SelectPadding,
    kind: ControlKind,
    height: f32,
    inner_height: f32,
) -> (f32, f32) {
    match kind {
        ControlKind::TextArea { .. } | ControlKind::File => (0.0, 0.0),
        ControlKind::Select => (
            pad.left,
            pad.top + (height - pad.top - pad.bottom - inner_height) / 2.0,
        ),
        // Content that is higher than the button starts at the top (Chromium 148, probe
        // `btn-overflow-baseline-height`): it overflows at the bottom only.
        ControlKind::Button | ControlKind::ButtonElement => {
            (0.0, ((height - inner_height) / 2.0).max(0.0))
        }
        _ => (0.0, (height - inner_height) / 2.0),
    }
}

/// Lays out the content of a control in `area`, with the box of the placeholder.
fn layout_inner(
    ctx: &mut LayoutContext<'_>,
    base: &BoxBase,
    control: &ControlBox,
    area: ContainingBlock,
) -> Inner {
    let width = area.width;
    let around = parts::placeholder_edges(&control.parts, width).unwrap_or_default();
    let line_width = (width - around.sum().horizontal()).max(0.0);
    let area = ContainingBlock {
        width: line_width,
        ..area
    };
    let mut inner = layout_content(ctx, base.node, control, &base.style, area);
    parts::placeholder_box(base, &control.parts, &mut inner, width, &around);
    place_on_line(ctx, &base.style, control, width, &mut inner);
    inner
}

/// Lays out the text or the boxes of a control in `cb`.
fn layout_content(
    ctx: &mut LayoutContext<'_>,
    node: Option<NodeId>,
    control: &ControlBox,
    style: &Arc<ComputedStyle>,
    cb: ContainingBlock,
) -> Inner {
    let width = cb.width;
    match &control.contents {
        // Containers are laid out by `layout_container`; this is never
        // reached for them.
        ControlContents::None | ControlContents::Flex(_) | ControlContents::Grid(_) => {
            Inner::boxes(Vec::new(), 0.0, 0.0, None)
        }
        ControlContents::Flow(container) => {
            let children = if crate::columns::is_multicol(style) {
                crate::columns::layout(ctx, style, cb, SizeLimits::NONE, |ctx, column| {
                    layout_flow_root(ctx, container, style, column, &mut Vec::new())
                })
            } else {
                layout_flow_root(ctx, container, style, cb, &mut Vec::new())
            };
            let mut inner = Inner::boxes(
                children.fragments,
                width,
                children.content_height,
                children.baselines.first,
            );
            // An inline-level button has the baseline of an inline-block: its last
            // line box (CSS 2 section 10.8.1,
            // <https://www.w3.org/TR/CSS2/visudet.html#propdef-vertical-align>), or
            // the block-end margin edge of a last child that is a scroll container
            // (CSS Align 3 section 9.1, "Determining the Baselines of a Box",
            // <https://www.w3.org/TR/css-align-3/#baseline-rules>; measured in
            // Chromium 148, `inline-block-baseline-scroll-child`).
            inner.last_baseline = children.baselines.last;
            inner
        }
        ControlContents::File { container, style } => parts::layout_file(ctx, container, style, cb),
        ControlContents::Date { cells, area } => match &control.control.date {
            Some(field) => parts::layout_date(ctx, (cells, area), (field, style), width),
            None => Inner::boxes(Vec::new(), 0.0, 0.0, None),
        },
        ControlContents::Text { ifc, style } => {
            layout_text(ctx, node, &control.control, ifc, style, width)
        }
    }
}

/// The heights that [`layout`] passes to [`layout_container`].
#[derive(Clone, Copy)]
struct ContainerHeights {
    /// The content-box height that the caller gives (a stretched flex item).
    given: Option<f32>,
    /// The height from the `aspect-ratio`, if the control has one and no height is given.
    from_ratio: Option<f32>,
    /// False if percentages do not resolve against the given height ([`ContentHeight::Fixed`]).
    is_base: bool,
}

impl ContainerHeights {
    /// The height that a percentage in a box of the control is one of, if it is definite.
    fn base(&self, style: &ComputedStyle, cb: ContainingBlock) -> Option<f32> {
        let vertical = BoxEdges::resolve(style, cb.width).sum().vertical();
        let own = self
            .from_ratio
            .or_else(|| definite_height(style, cb, vertical))
            .map(|h| clamp_height(style, h, cb, vertical));
        self.given.or(own).filter(|_| self.is_base)
    }
}

/// Lays out the content of a `<button>` with `display: flex` or `display:
/// grid` as the container that it is: the content box has the specified
/// height (or the height of the content), clamped by `min-height` and
/// `max-height`. Returns the content and the content-box height, or `None`
/// for other controls.
fn layout_container(
    ctx: &mut LayoutContext<'_>,
    base: &BoxBase,
    control: &ControlBox,
    width: f32,
    heights: ContainerHeights,
    cb: ContainingBlock,
) -> Option<(Inner, f32)> {
    let style = &base.style;
    let ContainerHeights {
        given: given_height,
        from_ratio: ratio_height,
        is_base,
    } = heights;
    let vertical = BoxEdges::resolve(style, cb.width).sum().vertical();
    let grows = crate::aspect::grows(style, ratio_height);
    let limits = match given_height {
        Some(_) => SizeLimits::NONE,
        None => SizeLimits::of_height(style, cb, vertical).growing(grows),
    };
    match &control.contents {
        ControlContents::Flex(items) => {
            let specified = given_height
                .or(ratio_height)
                .or_else(|| definite_height(style, cb, vertical));
            let item_cb = ContainingBlock {
                width,
                height: specified.filter(|_| is_base).map(|h| limits.clamp(h)),
            };
            let flex = crate::flex::layout_flex(ctx, style, items, item_cb, limits);
            let limits = match given_height {
                Some(_) => limits,
                None => SizeLimits::of_content_height(style, cb, vertical, flex.content_height),
            };
            let height = match specified {
                Some(h) if !grows => limits.clamp(h),
                _ => limits.clamp(flex.content_height),
            };
            let inner = Inner::boxes(flex.fragments, width, height, flex.baselines.first);
            Some((inner, height))
        }
        ControlContents::Grid(items) => {
            let grid = {
                let height = match given_height {
                    Some(h) if !is_base => GivenHeight::fixed(h),
                    _ => GivenHeight::new(given_height.or(ratio_height), grows),
                };
                crate::grid::layout_contents(ctx, base, items, width, height, cb)
            };
            let height = grid.content_height;
            let inner = Inner::boxes(grid.fragments, width, height, grid.baselines.first);
            Some((inner, height))
        }
        _ => None,
    }
}

/// Lays out the generated text of a control, with its caret and the
/// position of the moving end of its selection.
fn layout_text(
    ctx: &mut LayoutContext<'_>,
    node: Option<NodeId>,
    control: &Control,
    ifc: &InlineFormattingContext,
    style: &Arc<ComputedStyle>,
    width: f32,
) -> Inner {
    let lines = inline::layout_inline_root(ctx, ifc, style, width);
    let (above, below, ascent, descent) = strut(ctx, style);
    let text_width = lines
        .fragments
        .iter()
        .map(|f| match f {
            Fragment::Text(t) => t.rect.right(),
            Fragment::Box(b) => b.border_rect.right(),
        })
        .fold(0.0, f32::max);
    let (height, baseline) = if lines.line_count == 0 {
        (above + below, Some(above))
    } else {
        (lines.height, lines.first_baseline)
    };
    let empty_line = EmptyLine {
        x: empty_line_x(style, width),
        height: above + below,
        caret_top: above - ascent,
        caret_height: ascent + descent,
    };
    let rect_at = |offset| caret_rect(&lines.fragments, node, offset, &control.text, &empty_line);
    let caret = control.caret.map(rect_at);
    let focus = control.focus.map(rect_at);
    Inner {
        fragments: lines.fragments,
        width: text_width,
        height,
        baseline,
        last_baseline: baseline,
        caret,
        focus,
    }
}

/// The x of the caret on an empty line of `width`, for `text-align`.
fn empty_line_x(style: &ComputedStyle, width: f32) -> f32 {
    use swb_style::TextAlign;
    match style.text_align {
        TextAlign::Center | TextAlign::WebkitCenter => width / 2.0,
        TextAlign::Right | TextAlign::WebkitRight | TextAlign::End => (width - 1.0).max(0.0),
        _ => 0.0,
    }
}

/// The geometry of the caret on a line without text.
struct EmptyLine {
    /// The x of the caret (for `text-align`).
    x: f32,
    /// The height of a line.
    height: f32,
    /// The top of the caret below the top of the line, and its height.
    caret_top: f32,
    caret_height: f32,
}

/// The caret at byte offset `offset` of `text`, from the caret stops of
/// the text fragments: the last stop at the offset (at a wrapped line end,
/// the start of the next line), or else the last stop before it (inside a
/// cluster). At the start of an empty line (no text, between two line
/// breaks, after a final line break), the caret is at the start of that
/// line: below the line of the last stop before it, one line per line
/// break.
fn caret_rect(
    fragments: &[Fragment],
    node: Option<NodeId>,
    offset: usize,
    text: &str,
    empty: &EmptyLine,
) -> Rect {
    let target = u32::try_from(offset).unwrap_or(u32::MAX);
    // The last stop at or before the offset, and its fragment.
    let mut best: Option<(u32, Rect, f32, f32)> = None;
    for fragment in fragments {
        let Fragment::Text(t) = fragment else {
            continue;
        };
        if Some(t.node) != node {
            continue;
        }
        for stop in t.carets.iter().filter(|c| c.offset <= target) {
            if best.is_none_or(|(o, ..)| stop.offset >= o) {
                let rect = Rect::new(t.rect.x + stop.x, t.rect.y, 1.0, t.rect.height);
                best = Some((stop.offset, rect, t.rect.y + t.line_top, t.line_height));
            }
        }
    }
    let at_empty_line = text
        .get(..offset)
        .is_none_or(|before| before.is_empty() || before.ends_with('\n'))
        && text
            .get(offset..)
            .is_none_or(|after| after.is_empty() || after.starts_with('\n'));
    match best {
        Some((_, rect, ..)) if !at_empty_line => rect,
        Some((stop, _, line_top, line_height)) => {
            let breaks = text
                .get(stop as usize..offset)
                .map_or(0, |between| between.matches('\n').count());
            let top = line_top + line_height + breaks.saturating_sub(1) as f32 * empty.height;
            Rect::new(empty.x, top + empty.caret_top, 1.0, empty.caret_height)
        }
        None => {
            let breaks = text
                .get(..offset)
                .map_or(0, |before| before.matches('\n').count());
            let top = breaks as f32 * empty.height;
            Rect::new(empty.x, top + empty.caret_top, 1.0, empty.caret_height)
        }
    }
}

/// The scroll offset that keeps the moving end of the selection visible:
/// the previous offset, moved as little as possible, and clamped to the
/// content.
fn scroll_offset(control: &Control, inner: &Inner, width: f32, height: f32) -> Point {
    let mut scroll = control.scroll;
    match control.kind {
        ControlKind::TextField { .. } => {
            if let Some(focus) = inner.focus {
                if focus.x < scroll.x {
                    scroll.x = focus.x;
                } else if focus.right() > scroll.x + width {
                    scroll.x = focus.right() - width;
                }
            }
            let max = (inner.width + 1.0 - width).max(0.0);
            Point::new(clamp_length(scroll.x.clamp(0.0, max)), 0.0)
        }
        ControlKind::TextArea { .. } => {
            if let Some(focus) = inner.focus {
                if focus.y < scroll.y {
                    scroll.y = focus.y;
                } else if focus.bottom() > scroll.y + height {
                    scroll.y = focus.bottom() - height;
                }
            }
            let bottom = inner
                .focus
                .map_or(inner.height, |c| c.bottom().max(inner.height));
            let max = (bottom - height).max(0.0);
            Point::new(0.0, clamp_length(scroll.y.clamp(0.0, max)))
        }
        _ => Point::default(),
    }
}

/// The ascent and descent with half-leading, and the font ascent and
/// descent, of the first available font of `style`.
fn strut(ctx: &mut LayoutContext<'_>, style: &ComputedStyle) -> (f32, f32, f32, f32) {
    let font = fonts::primary_font(ctx.fonts, style);
    let metrics = fonts::line_metrics(ctx.fonts, font, style.font_size, ctx.scale);
    let (above, below) = inline::text_extent(style, metrics, ctx.scale);
    (above, below, metrics.ascent, metrics.descent)
}

/// The used line height of `style`.
fn line_height(ctx: &mut LayoutContext<'_>, style: &ComputedStyle) -> f32 {
    let (above, below, _, _) = strut(ctx, style);
    above + below
}

/// The content width (or height) of a checkbox or radio button: 13 px for
/// the border box, as Chromium's theme sets.
fn checkbox_content_size(style: &ComputedStyle, horizontal: bool) -> f32 {
    if style.box_sizing == BoxSizing::ContentBox {
        return CHECKBOX_SIZE;
    }
    let edges = BoxEdges::resolve(style, 0.0).sum();
    let edges = if horizontal {
        edges.horizontal()
    } else {
        edges.vertical()
    };
    (CHECKBOX_SIZE - edges).max(0.0)
}

/// The character widths that text fields and text areas are measured in.
enum CharWidth {
    /// The average and the maximum character width.
    Average { average: f32, max: f32 },
    /// The width of `0`, for fonts without a usable average width.
    Zero(f32),
}

/// The character width of the primary font of `style` (see the module
/// documentation), in device px: at the font size times the page scale
/// (ADR 0063 section 5).
fn char_width(ctx: &mut LayoutContext<'_>, style: &ComputedStyle) -> CharWidth {
    let font = fonts::primary_font(ctx.fonts, style);
    let size = style.font_size * ctx.scale;
    let metrics = ctx.fonts.metrics(font, size);
    let zero_width_family = match style.font_family.first() {
        Some(swb_style::FontFamily::Named(name)) => {
            ZERO_WIDTH_FAMILIES.binary_search(&name.as_ref()).is_ok()
        }
        _ => false,
    };
    if ctx.fonts.mac_rules() && !zero_width_family {
        let options = swb_text::ShapeOptions {
            css_size: Some(style.font_size),
            ..swb_text::ShapeOptions::default()
        };
        let x = ctx.fonts.shape(font, size, "x", &options).advance;
        // Chrome measures `x` without the tracking of the system font.
        let tracking = ctx.fonts.tracking(font, style.font_size) * ctx.scale;
        return mac_char_width(x - tracking, &metrics);
    }
    if let Some(average) = metrics.avg_char_width.filter(|_| !zero_width_family) {
        // FreeType sizes are 26.6 fixed-point numbers.
        let scale = if size > 0.0 {
            (size * 64.0).round() / 64.0 / size
        } else {
            0.0
        };
        let average = average * scale;
        return CharWidth::Average {
            average: average.round().max(average),
            max: (metrics.max_char_width * scale).round(),
        };
    }
    let run = ctx
        .fonts
        .shape(font, size, "0", &swb_text::ShapeOptions::default());
    CharWidth::Zero(run.advance)
}

/// The character width on macOS, in device px: the average is the width of `x`,
/// rounded up when its fraction is 0.5 or more, and the maximum is the rounded
/// ascent (measured in Chrome 159 with six fonts at six sizes, at one and at two
/// device pixels per CSS px).
fn mac_char_width(x: f32, metrics: &swb_text::FontMetrics) -> CharWidth {
    let average = x.round().max(x);
    CharWidth::Average {
        average,
        max: metrics.line_ascent().max(average),
    }
}

/// The content width of a text field `size` characters wide: whole device
/// px (measured in Chromium 148, `z4-controls-*` of
/// `tools/probes/zoom-scale.json`).
fn text_field_width(ctx: &mut LayoutContext<'_>, style: &ComputedStyle, size: u32) -> f32 {
    let n = size.max(1) as f32;
    let width = match char_width(ctx, style) {
        CharWidth::Average { average, max } => average * n + max - average,
        CharWidth::Zero(zero) => zero * n,
    };
    ceil_px(width) / ctx.scale
}

/// The content width of a text area `cols` characters wide, with room
/// for a scroll bar.
fn text_area_width(ctx: &mut LayoutContext<'_>, style: &ComputedStyle, cols: u32) -> f32 {
    let n = cols.max(1) as f32;
    let width = match char_width(ctx, style) {
        CharWidth::Average { average, .. } => average * n,
        CharWidth::Zero(zero) => zero * n,
    };
    let scroll_bar = if ctx.fonts.mac_rules() {
        MAC_SCROLLBAR_WIDTH
    } else {
        SCROLLBAR_WIDTH
    };
    ceil_px(width) / ctx.scale + scroll_bar
}

/// Rounds up, ignoring float noise below 1/1000 px.
fn ceil_px(v: f32) -> f32 {
    clamp_length((v - 0.001).ceil().max(0.0))
}

/// The width of the widest option label in the select's font, rounded up
/// to whole device px. The labels are shaped at the device size.
fn options_width(
    ctx: &mut LayoutContext<'_>,
    style: &ComputedStyle,
    options: &[String],
    round_up: bool,
) -> f32 {
    let families = fonts::family_names(&style.font_family);
    let query = fonts::query(style, &families);
    let shape_options = swb_text::ShapeOptions {
        css_size: Some(style.font_size),
        ..swb_text::ShapeOptions::default()
    };
    let mut widest: f32 = 0.0;
    for label in options.iter().take(MAX_SELECT_OPTIONS) {
        let mut width = 0.0;
        for run in ctx.fonts.itemize(label, &query) {
            let Some(text) = label.get(run.range.clone()) else {
                continue;
            };
            let shaped =
                ctx.fonts
                    .shape(run.font, style.font_size * ctx.scale, text, &shape_options);
            width += shaped.advance;
        }
        widest = widest.max(width);
    }
    if round_up {
        ceil_px(widest) / ctx.scale
    } else {
        clamp_length(widest / ctx.scale)
    }
}

/// True if the control has Chromium's native look: always for checkboxes
/// and radio buttons; for the others, if the border and the background are
/// the user-agent defaults (Chromium uses the native look unless the
/// author styles the border or the background). swb compares the computed
/// values: border styles and widths, background color and image, radius.
pub(crate) fn has_native_look(kind: ControlKind, style: &ComputedStyle) -> bool {
    // `appearance: none` takes the native look away from every control.
    if style.appearance == Appearance::None || kind == ControlKind::File {
        return false;
    }
    let (border_style, border_width, backgrounds): (BorderStyle, f32, &[Rgba]) = match kind {
        // Also with an author's border or background (measured for sliders).
        ControlKind::Checkbox | ControlKind::Radio | ControlKind::Range { .. } => return true,
        ControlKind::Progress { .. } | ControlKind::Meter { .. } | ControlKind::File => {
            (BorderStyle::None, 0.0, &[Rgba::TRANSPARENT])
        }
        ControlKind::TextField { .. } | ControlKind::Date => {
            (BorderStyle::Inset, 2.0, &FIELD_BACKGROUNDS)
        }
        ControlKind::Color(_) => (BorderStyle::Solid, 1.0, &BUTTON_BACKGROUNDS),
        ControlKind::TextArea { .. } | ControlKind::Select => {
            (BorderStyle::Solid, 1.0, &FIELD_BACKGROUNDS)
        }
        ControlKind::Button | ControlKind::ButtonElement => {
            (BorderStyle::Outset, 2.0, &BUTTON_BACKGROUNDS)
        }
    };
    let borders = [
        (style.border_top_style, style.border_top_width),
        (style.border_right_style, style.border_right_width),
        (style.border_bottom_style, style.border_bottom_width),
        (style.border_left_style, style.border_left_width),
    ];
    let radii = [
        &style.border_top_left_radius,
        &style.border_top_right_radius,
        &style.border_bottom_right_radius,
        &style.border_bottom_left_radius,
    ];
    borders
        .iter()
        .all(|&(s, w)| s == border_style && (w - border_width).abs() < 0.01)
        && radii
            .iter()
            .all(|r| r.horizontal.is_zero() && r.vertical.is_zero())
        && style.background_image.iter().all(Option::is_none)
        && style
            .background_clip
            .iter()
            .all(|c| *c == BackgroundBox::BorderBox)
        && backgrounds.contains(&style.background_color.resolve(style.color))
}

/// The user-agent backgrounds of text fields (`Field` and the disabled
/// color).
const FIELD_BACKGROUNDS: [Rgba; 2] = [Rgba::WHITE, Rgba::new(239, 239, 239, 77)];

/// The user-agent backgrounds of buttons (`ButtonFace` and the disabled
/// color).
const BUTTON_BACKGROUNDS: [Rgba; 2] = [Rgba::rgb(239, 239, 239), Rgba::new(239, 239, 239, 77)];

#[cfg(test)]
mod tests {
    use crate::test_support::{body, layout_html};

    #[test]
    fn text_field_widths_follow_the_average_character_width() {
        // Measured in Chromium 148 with the test fonts (content widths).
        let l = layout_html(&body(
            "<input id=a><input id=b size=1><input id=c size=17 style='font: 10pt monospace'>\
             <input id=d size=40 style='font: 20px monospace'><input id=e size=10 style='font: 13.333333px serif'>\
             <input id=f size=10 style='font: 13.333333px Times'>",
        ));
        let content = |id: &str| l.rect(id).width - 8.0;
        assert_eq!(content("a"), 177.0);
        assert_eq!(content("b"), 25.0);
        assert_eq!(content("c"), 144.0);
        assert_eq!(content("d"), 493.0);
        assert_eq!(content("e"), 90.0);
        assert_eq!(content("f"), 67.0);
        assert_eq!(l.rect("a").height, 21.0);
    }

    #[test]
    fn zero_width_families_match_the_first_family_case_sensitively() {
        // Measured in Chromium 148 with the test fonts (`swbtools measure
        // text-field-families`): content widths at 16px, size 20.
        let l = layout_html(&body(
            "<input id=a style='font: 16px Helvetica'><input id=b style='font: 16px helvetica'>\
             <input id=c style='font: 16px \"Lucida Grande\"'>\
             <input id=d style='font: 16px \".SF NS Text\"'>\
             <input id=e style='font: 16px Times, serif'><input id=f style='font: 16px serif, Times'>",
        ));
        let content = |id: &str| l.rect(id).width - 8.0;
        assert_eq!(content("a"), 178.0);
        assert_eq!(content("b"), 207.0);
        assert_eq!(content("c"), 160.0);
        assert_eq!(content("d"), 200.0);
        assert_eq!(content("e"), 160.0);
        assert_eq!(content("f"), 200.0);
    }

    #[test]
    fn zero_width_families_are_in_byte_order() {
        assert!(super::ZERO_WIDTH_FAMILIES.windows(2).all(|w| w[0] < w[1]));
    }

    #[test]
    fn checkbox_baseline_is_its_bottom() {
        let l = layout_html(&body("<div id=d>x<input id=c type=checkbox></div>"));
        let c = l.rect("c");
        assert_eq!((c.width, c.height), (13.0, 13.0));
        // The line's baseline is at 16 (Chromium: the checkbox's bottom).
        assert_eq!(c.bottom(), 16.0);
        assert_eq!(l.rect("d").height, 21.0);
    }

    #[test]
    fn a_button_has_the_baseline_of_an_inline_block() {
        // Chromium 148, `tools/probes/inline-block-baseline-scroll-child.json`: the
        // top of the `x` span after the button, relative to the line's top.
        let x_top = |button: &str| {
            let l = layout_html(&body(&format!(
                "<div id=d style='font:20px/24px Roboto, sans-serif'>\
                 <button id=p style='display:inline-block;border:0;padding:0;\
                 width:60px;font:20px/24px Roboto, sans-serif'>{button}</button>\
                 <span id=x>X</span></div>"
            )));
            l.rect("x").y - l.rect("d").y
        };
        let child = "height:30px;font:16px/30px Roboto, sans-serif";
        // The last child's text, or the bottom edge of a last child that is a scroll container.
        assert_eq!(x_top(&format!("<div style='{child}'>Text</div>")), 2.0);
        assert_eq!(
            x_top(&format!("<div style='overflow:hidden;{child}'>Text</div>")),
            12.0
        );
        // The last line of a text of two lines.
        assert_eq!(x_top("aaaa bbbb"), 25.0);
        // A line, then a child that is a scroll container.
        assert_eq!(
            x_top(&format!(
                "Line<div style='overflow:hidden;{child}'>Text</div>"
            )),
            36.0
        );
    }

    #[test]
    fn buttons_center_their_content() {
        let l = layout_html(&body(
            "<input id=s type=submit value=Go><button id=b style='height:50px'>x</button>",
        ));
        assert_eq!(l.rect("s").height, 21.0);
        assert_eq!(l.rect("b").height, 50.0);
        let texts = l.texts();
        let x = crate::test_support::rects_of_text(&texts, "x")[0];
        let b = l.rect("b");
        assert!((x.y + x.height / 2.0 - (b.y + 25.0)).abs() < 1.5);
    }

    #[test]
    fn controls_keep_their_width_as_blocks() {
        let l = layout_html(&body(
            "<input id=a style='display:block'><button id=b style='display:block'>b</button>",
        ));
        assert_eq!(l.rect("a").width, 185.0);
        assert!(l.rect("b").width < 100.0);
    }

    #[test]
    fn huge_sizes_give_finite_geometry() {
        let l = layout_html(&body(
            "<input id=a size=4294967295><textarea id=t cols=4294967295 rows=4294967295></textarea>",
        ));
        let a = l.rect("a");
        let t = l.rect("t");
        assert!(a.width.is_finite() && t.width.is_finite() && t.height.is_finite());
    }
}
