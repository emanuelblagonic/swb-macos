//! Images without a picture: an `img` whose picture failed to load shows an icon and its text in
//! an ordinary box instead of a replaced one, and an `img` without a source an outline (ADR
//! 0224). HTML leaves the looks to the browser
//! (<https://html.spec.whatwg.org/multipage/rendering.html#images-3>); these follow Chrome 159.

use std::collections::HashMap;
use std::sync::Arc;

use swb_dom::{ElementData, NodeId, QuirksMode, local_name};
use swb_style::{
    AspectRatio, BorderStyle, BoxSizing, Color, ComputedStyle, Contain, Direction, Display, Float,
    LengthPercentage, Overflow, PseudoKind, Rgba, Size, SizeKeyword,
};

use crate::box_tree::{
    BlockLevelBox, BoxBase, BuildContext, BuildState, ContainerBuilder, IndependentBox,
    IndependentContents, Replaced, ReplacedKind,
};
use crate::replaced::{Natural, NaturalSize};

/// Why an image element has no picture.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MissingImage {
    /// The picture failed to load, or is no picture.
    Failed,
    /// No source is selected: the element names none, or none that is a URL.
    NoSource,
}

/// The width and the height of the icon, in CSS px.
pub(crate) const ICON_SIZE: f32 = 16.0;

/// The color of the frame and of the outline.
pub const FRAME_COLOR: Rgba = Rgba::rgb(0xc0, 0xc0, 0xc0);

/// What an image without a picture shows.
pub(crate) struct Look<'a> {
    icon: bool,
    /// A frame of the size of the box around the icon and the text.
    frame: bool,
    text: &'a str,
}

impl<'a> Look<'a> {
    /// The look of `element` with the style `style`, or `None` for a replaced box without a
    /// picture, as while it loads.
    fn of(
        element: &'a ElementData,
        style: &ComputedStyle,
        missing: MissingImage,
        quirks: bool,
    ) -> Option<Look<'a>> {
        let alt = element.attr("alt");
        let button = element.is_image_button();
        let text = alt.or_else(|| element.attr("title"));
        let text = match text {
            Some(text) => text,
            None if button => element.attr("value").unwrap_or("Submit"),
            None => "",
        };
        let described = alt.is_some_and(|alt| !alt.is_empty());
        let given = [&style.width, &style.height].map(|size| !size.is_auto());
        let sized = match given {
            [true, true] => true,
            [false, false] => false,
            _ => quirks || style.aspect_ratio.ratio.is_some(),
        };
        let sized = sized && (quirks || !described);
        let named = |name| element.attr(name).is_some();
        if missing == MissingImage::NoSource && !button && !named("src") && !named("srcset") {
            return (!text.is_empty()).then_some(Look {
                icon: true,
                frame: sized,
                text,
            });
        }
        // Without a text and a size, an image with an empty text or an empty source takes no
        // place.
        let source = element.attr("src").unwrap_or_default();
        let icon = sized || !text.is_empty() || alt.is_none() && !source.trim_ascii().is_empty();
        Some(Look {
            icon,
            frame: sized,
            text,
        })
    }
}

/// True for the elements that show a picture of a URL and a text in its place.
pub(crate) fn is_image(element: &ElementData) -> bool {
    element.is_html_named(&local_name!("img")) || element.is_image_button()
}

/// The look of the image element with the base `base` if it has no picture and is not a replaced
/// box for that.
pub(crate) fn look<'a>(ctx: &BuildContext<'a>, base: &BoxBase) -> Option<(NodeId, Look<'a>)> {
    let node = base.element()?;
    let element = ctx.doc.element(node).filter(|e| is_image(e))?;
    let missing = ctx.replaced.missing(node)?;
    let quirks = ctx.doc.quirks_mode == QuirksMode::Quirks;
    Some((node, Look::of(element, &base.style, missing, quirks)?))
}

/// The box of the image `node` with the base `base` and the look `look`.
// Never inlined: its frame has room for three styles, and the caller (`build_independent`) is on
// the stack once for each level of nesting.
#[inline(never)]
pub(crate) fn build(
    ctx: &BuildContext<'_>,
    base: &BoxBase,
    (node, look): (NodeId, Look<'_>),
    state: &mut BuildState,
) -> IndependentBox {
    ctx.note_image_state(node);
    let button = (ctx.doc.element(node)).is_some_and(ElementData::is_image_button)
        && !is_flex_or_grid_item(ctx, node);
    let quirks = ctx.doc.quirks_mode == QuirksMode::Quirks;
    let made = (state.missing).styles(&base.style, button, look.frame, quirks);
    let base = BoxBase {
        style: Arc::clone(&made.outer),
        ..*base
    };
    let mut outer = ContainerBuilder::new(Arc::clone(&base.style));
    outer.push_pseudo(ctx, node, PseudoKind::Before, state);
    if look.frame {
        let frame = anonymous(&made.inner, state);
        let mut inner = ContainerBuilder::new(Arc::clone(&frame.style));
        inner.push_float(icon(&made, node, state));
        inner.push_generated(node, &frame.style, look.text);
        let frame = IndependentBox {
            base: frame,
            contents: IndependentContents::Flow(inner.finish(state)),
            marker: None,
        };
        outer.push_block(BlockLevelBox::Independent(frame), state);
    } else {
        if look.icon {
            outer.push_float(icon(&made, node, state));
        }
        outer.push_generated(node, &base.style, look.text);
    }
    outer.push_pseudo(ctx, node, PseudoKind::After, state);
    IndependentBox {
        contents: IndependentContents::Flow(outer.finish(state)),
        base,
        marker: None,
    }
}

/// An anonymous box with the style `style`.
fn anonymous(style: &Arc<ComputedStyle>, state: &mut BuildState) -> BoxBase {
    BoxBase {
        node: None,
        pseudo: None,
        style: Arc::clone(style),
        id: state.next_id(),
    }
}

/// What the styles of the boxes of a missing image depend on.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
struct MadeFor {
    /// The address of the style of the element, which `Made::_of` keeps alive.
    style: usize,
    button: bool,
    framed: bool,
    quirks: bool,
}

/// The styles of the boxes of a missing image, made from the one of its element.
#[derive(Clone, Debug)]
struct Made {
    _of: Arc<ComputedStyle>,
    outer: Arc<ComputedStyle>,
    /// The style of the box around the icon and the text: the frame, if there is one.
    inner: Arc<ComputedStyle>,
    icon: Arc<ComputedStyle>,
}

impl Made {
    fn new(style: Arc<ComputedStyle>, button: bool, framed: bool, quirks: bool) -> Self {
        let outer = Arc::new(box_style(&style, button, framed, quirks));
        let inner = if framed {
            // A height that comes from the aspect ratio is not the one of the frame.
            let fills = !outer.height.is_auto() || outer.is_absolutely_positioned();
            Arc::new(frame_style(&outer, fills))
        } else {
            Arc::clone(&outer)
        };
        Made {
            _of: style,
            icon: Arc::new(icon_style(&inner)),
            outer,
            inner,
        }
    }
}

/// The styles of the missing images of a box tree. Images with the same style share them. The
/// boxes of two layouts are the same only if their text has the same style objects (`same.rs`),
/// so each box tree takes those of the one before.
#[derive(Debug, Default)]
pub(crate) struct MissingStyles {
    current: HashMap<MadeFor, Made>,
    before: HashMap<MadeFor, Made>,
}

impl MissingStyles {
    /// For the next box tree.
    pub(crate) fn next(self) -> Self {
        MissingStyles {
            before: self.current,
            current: HashMap::new(),
        }
    }

    /// The styles for an image with the style `style`, of this box tree, of the one before, or
    /// new.
    fn styles(
        &mut self,
        style: &Arc<ComputedStyle>,
        button: bool,
        framed: bool,
        quirks: bool,
    ) -> Made {
        let key = MadeFor {
            style: Arc::as_ptr(style).addr(),
            button,
            framed,
            quirks,
        };
        let before = &mut self.before;
        let made = self.current.entry(key).or_insert_with(|| {
            (before.remove(&key))
                .unwrap_or_else(|| Made::new(Arc::clone(style), button, framed, quirks))
        });
        made.clone()
    }
}

/// True if the box of `node` is an item of a flex or grid container, which can stretch it.
fn is_flex_or_grid_item(ctx: &BuildContext<'_>, node: NodeId) -> bool {
    let mut styles = (ctx.doc.flat_ancestors(node)).map_while(|n| ctx.styles.get(n));
    let parent = styles.find(|style| style.display != Display::Contents);
    matches!(
        parent.map(|style| style.display),
        Some(Display::Flex | Display::InlineFlex | Display::Grid | Display::InlineGrid)
    )
}

/// The style of the box of an image with the style `style`. `button`: an image button that is no
/// item of a flex or grid container.
fn box_style(style: &ComputedStyle, button: bool, sized: bool, quirks: bool) -> ComputedStyle {
    let mut out = style.clone();
    let text = !sized && style.display == Display::Inline;
    // Containment does not act on an inline box.
    let plain = text && style.contain == Contain::default();
    out.display = match style.display.is_inline_level() {
        // The lines of `text-decoration` go on in it, unlike in an inline block.
        true if plain => Display::Inline,
        true => Display::InlineBlock,
        false => Display::Block,
    };
    if text {
        (out.width, out.height) = (Size::Auto, Size::Auto);
        out.aspect_ratio = AspectRatio::AUTO;
    }
    if sized && quirks {
        // One length is the other one too: a square.
        if out.width.is_auto() {
            out.width = out.height.clone();
        } else if out.height.is_auto() {
            out.height = out.width.clone();
        }
    }
    if button && out.width.is_auto() {
        // The width of a button does not fill its container.
        out.width = Size::Keyword(SizeKeyword::FitContent);
    }
    out
}

/// The style of the frame in a box with the style `parent`, whose height it `fills`.
fn frame_style(parent: &ComputedStyle, fills: bool) -> ComputedStyle {
    let mut style = ComputedStyle::anonymous_from(parent);
    style.display = Display::Block;
    if fills {
        style.height = Size::LengthPercentage(LengthPercentage::Percent(1.0));
    }
    let color = Color::Rgba(FRAME_COLOR);
    style.box_sizing = BoxSizing::BorderBox;
    (style.overflow_x, style.overflow_y) = (Overflow::Hidden, Overflow::Hidden);
    (style.border_top_width, style.border_right_width) = (1.0, 1.0);
    (style.border_bottom_width, style.border_left_width) = (1.0, 1.0);
    (style.border_top_style, style.border_right_style) = (BorderStyle::Solid, BorderStyle::Solid);
    (style.border_bottom_style, style.border_left_style) = (BorderStyle::Solid, BorderStyle::Solid);
    (style.border_top_color, style.border_right_color) = (color, color);
    (style.border_bottom_color, style.border_left_color) = (color, color);
    let padding = || LengthPercentage::Px(1.0);
    (style.padding_top, style.padding_right) = (padding(), padding());
    (style.padding_bottom, style.padding_left) = (padding(), padding());
    style
}

/// The style of the icon, at the start of the lines in a box with the style `parent`.
fn icon_style(parent: &ComputedStyle) -> ComputedStyle {
    let mut style = ComputedStyle::anonymous_from(parent);
    style.display = Display::Block;
    let size = || Size::LengthPercentage(LengthPercentage::Px(ICON_SIZE));
    (style.width, style.height) = (size(), size());
    style.float = match parent.direction {
        Direction::Ltr => Float::Left,
        Direction::Rtl => Float::Right,
    };
    style
}

/// The box of the icon of `node`.
fn icon(made: &Made, node: NodeId, state: &mut BuildState) -> IndependentBox {
    IndependentBox {
        base: anonymous(&made.icon, state),
        contents: IndependentContents::Replaced(Replaced {
            node,
            natural: Natural::fixed(NaturalSize::fixed(ICON_SIZE, ICON_SIZE)),
            media: None,
            svg: None,
            kind: ReplacedKind::MissingIcon,
        }),
        marker: None,
    }
}
