//! Value types for CSS properties: specified values (as parsed) and computed
//! values (as stored in [`crate::ComputedStyle`]).

mod border_image;
mod color;
pub(crate) mod color_mix;
mod effects;
pub use color_mix::{ColorId, reset_color_table_warnings};
mod filter;
mod font_variant;
mod grid;
#[macro_use]
mod keywords;
mod conic;
mod length;
mod mask;
pub(crate) mod matrix4;
mod radial;
mod shape;
mod svg;
mod transform;

use std::sync::Arc;

pub use border_image::{BorderImageSide, BorderImageSlice, SliceEdge};
pub use color::{Color, Rgba};
pub(crate) use color::{named_color, system_color};
pub use conic::{ConicGradient, ConicItem, ConicPosition};
pub use effects::{BoxShadow, CornerShape, Rotate, Scale, TextShadow, Translate};
pub use filter::{DropShadow, Filter, FilterFunction, MAX_FILTER_BLUR, MAX_FILTER_FUNCTIONS};
pub use font_variant::{FeatureSetting, FontVariantLigatures, FontVariantNumeric};
pub use grid::{
    GenericTrackBreadth, GenericTrackList, GenericTrackListEntry, GenericTrackListValue,
    GenericTrackRepeat, GenericTrackSize, GridAutoFlow, GridLine, GridTemplateAreas, LineName,
    LineNameTable, LineNames, NamePosition, NamedArea, RepeatCount, TrackBreadth, TrackList,
    TrackListEntry, TrackListValue, TrackRepeat, TrackSize,
};
pub(crate) use grid::{SpecifiedTrackList, SpecifiedTrackSize};
pub use keywords::*;
pub use length::{
    CalcNode, ComputedCalc, ContainerBasis, Length, LengthContext, LengthPercentage,
    LengthPercentageOrAuto, LengthUnit, MaxSize, Size, SpecifiedLengthPercentage,
    take_container_units_read,
};
pub use mask::{CompositeOperator, MAX_MASK_LAYERS, MaskClip, MaskImage, MaskMode};
pub use matrix4::Matrix4;
pub use radial::{GradientItem, RadialExtent, RadialGradient, RadialShape, RadialSize};
pub use shape::{
    BasicShape, GeometryBox, Inset, MAX_PATH_DATA_BYTES, MAX_RELATIVE_SHAPE_POINTS,
    MAX_SHAPE_POINTS, ShapeClip, ShapePosition, ShapeRadius,
};
pub use svg::{ClipPath, SvgPaint};
pub use transform::{ClipRect, InterpolatedTransform, TransformFunction, TransformOrigin};

/// A generic font family keyword.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum GenericFamily {
    /// `serif`
    Serif,
    /// `sans-serif`
    SansSerif,
    /// `monospace`
    Monospace,
    /// `cursive`
    Cursive,
    /// `fantasy`
    Fantasy,
    /// `system-ui`
    SystemUi,
    /// `math`
    Math,
    /// `emoji`
    Emoji,
}

/// True if `-apple-system` is `system-ui`. In Chrome 159 on macOS it is the name
/// of a family that does not exist, so the next family of the list counts;
/// `BlinkMacSystemFont` is the system font.
const APPLE_SYSTEM_IS_GENERIC: bool = !cfg!(target_os = "macos");

impl GenericFamily {
    /// Parses a generic family keyword (ASCII case-insensitive).
    pub fn from_ident(ident: &str) -> Option<Self> {
        let g = match ident.to_ascii_lowercase().as_str() {
            "serif" => Self::Serif,
            "sans-serif" => Self::SansSerif,
            "monospace" => Self::Monospace,
            "cursive" => Self::Cursive,
            "fantasy" => Self::Fantasy,
            "system-ui" | "blinkmacsystemfont" => Self::SystemUi,
            "-apple-system" if APPLE_SYSTEM_IS_GENERIC => Self::SystemUi,
            "math" => Self::Math,
            "emoji" => Self::Emoji,
            _ => return None,
        };
        Some(g)
    }

    /// The keyword that serializes the family.
    pub fn css_name(self) -> &'static str {
        match self {
            Self::Serif => "serif",
            Self::SansSerif => "sans-serif",
            Self::Monospace => "monospace",
            Self::Cursive => "cursive",
            Self::Fantasy => "fantasy",
            Self::SystemUi => "system-ui",
            Self::Math => "math",
            Self::Emoji => "emoji",
        }
    }
}

/// One entry of `font-family`.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum FontFamily {
    /// A family name, for example "Times New Roman".
    Named(Arc<str>),
    /// A generic family.
    Generic(GenericFamily),
}

/// The computed `line-height`.
#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub enum LineHeight {
    /// `normal`: use the font's metrics.
    #[default]
    Normal,
    /// A multiple of the font size. Inherited as the number.
    Number(f32),
    /// A length in px. Percentages compute to this.
    Px(f32),
}

impl LineHeight {
    /// The used line height for a font size, or `None` for `normal`.
    pub fn resolve(self, font_size: f32) -> Option<f32> {
        match self {
            LineHeight::Normal => None,
            LineHeight::Number(n) => Some(n * font_size),
            LineHeight::Px(px) => Some(px),
        }
    }
}

/// The computed `vertical-align`.
#[derive(Clone, Debug, PartialEq)]
pub enum VerticalAlign {
    /// A keyword.
    Keyword(VerticalAlignKeyword),
    /// A length or a percentage of the line height.
    LengthPercentage(LengthPercentage),
}

impl Default for VerticalAlign {
    fn default() -> Self {
        VerticalAlign::Keyword(VerticalAlignKeyword::Baseline)
    }
}

bitflags::bitflags! {
    /// The `text-decoration-line` property.
    #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
    pub struct TextDecorationLine: u8 {
        /// `underline`
        const UNDERLINE = 1;
        /// `overline`
        const OVERLINE = 2;
        /// `line-through`
        const LINE_THROUGH = 4;
    }
}

/// An image reference (for backgrounds, list markers, `content`).
#[derive(Clone, Debug, PartialEq)]
pub enum Image {
    /// `url(...)`, already resolved against the stylesheet's base URL.
    Url(Arc<str>),
    /// A linear gradient.
    LinearGradient(Arc<LinearGradient>),
    /// A radial gradient.
    RadialGradient(Arc<RadialGradient>),
    /// A conic gradient.
    ConicGradient(Arc<ConicGradient>),
}

/// A computed `linear-gradient()`.
#[derive(Clone, Debug, PartialEq)]
pub struct LinearGradient {
    /// The gradient line angle in degrees (0 = to top, 90 = to right).
    pub angle_deg: f32,
    /// Color stops, positions as fractions of the gradient line (resolved
    /// at computed-value time when given as percentages; `None` means
    /// "distribute evenly").
    pub stops: Vec<(Color, Option<LengthPercentage>)>,
    /// The transition hints: the index of the color stop before each one,
    /// and its position. In order, at most one for each pair of stops.
    pub hints: Vec<(usize, LengthPercentage)>,
    /// True for `repeating-linear-gradient()`.
    pub repeating: bool,
}

/// One axis of a `background-position`.
#[derive(Clone, Debug, PartialEq)]
pub struct PositionComponent {
    /// The offset from the start edge (a percentage aligns the image's
    /// matching point with the box's matching point).
    pub offset: LengthPercentage,
    /// True if `offset` is measured from the end edge (`right 10px`).
    pub from_end: bool,
}

impl PositionComponent {
    /// `center` (50%).
    pub const CENTER: PositionComponent = PositionComponent {
        offset: LengthPercentage::Percent(0.5),
        from_end: false,
    };
}

impl Default for PositionComponent {
    fn default() -> Self {
        PositionComponent {
            offset: LengthPercentage::Percent(0.0),
            from_end: false,
        }
    }
}

/// The `background-size` of one layer.
#[derive(Clone, Debug, PartialEq, Default)]
pub enum BackgroundSize {
    /// Width and height; `Auto` keeps the aspect ratio.
    Explicit(LengthPercentageOrAuto, LengthPercentageOrAuto),
    /// `cover`.
    Cover,
    /// `contain`.
    Contain,
    /// `auto auto`.
    #[default]
    Auto,
}

/// The radius of one border corner: horizontal and vertical.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct CornerRadius {
    /// Horizontal radius (percentages refer to the border box width).
    pub horizontal: LengthPercentage,
    /// Vertical radius (percentages refer to the border box height).
    pub vertical: LengthPercentage,
}

/// The computed `aspect-ratio`: `auto || <ratio>`
/// (<https://www.w3.org/TR/css-sizing-4/#aspect-ratio>).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AspectRatio {
    /// True if the value contains `auto`: a replaced element with a
    /// natural aspect ratio uses that ratio instead of `ratio`.
    pub auto: bool,
    /// The ratio (width / height); `None` if the value has none or it is
    /// degenerate (then the property behaves as `auto`).
    pub ratio: Option<f32>,
}

impl AspectRatio {
    /// `auto`, the initial value.
    pub const AUTO: AspectRatio = AspectRatio {
        auto: true,
        ratio: None,
    };

    /// The preferred aspect ratio of a box whose natural aspect ratio is
    /// `natural` (`None` for boxes without one, like non-replaced boxes).
    pub fn preferred(&self, natural: Option<f32>) -> Option<f32> {
        if self.auto {
            natural.or(self.ratio)
        } else {
            self.ratio.or(natural)
        }
    }
}

impl Default for AspectRatio {
    fn default() -> Self {
        AspectRatio::AUTO
    }
}

/// The computed `contain`: the containment types that apply to the box
/// (`strict` and `content` are expanded).
/// <https://www.w3.org/TR/css-contain-2/#contain-property>
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Contain {
    /// Size containment: the box is sized as if it had no content.
    pub size: bool,
    /// Inline-size containment (only the inline axis).
    pub inline_size: bool,
    /// Layout containment.
    pub layout: bool,
    /// Style containment.
    pub style: bool,
    /// Paint containment.
    pub paint: bool,
}

impl Contain {
    /// `none`, the initial value.
    pub const NONE: Contain = Contain {
        size: false,
        inline_size: false,
        layout: false,
        style: false,
        paint: false,
    };

    /// `content`: `layout paint style`.
    pub const CONTENT: Contain = Contain {
        layout: true,
        paint: true,
        style: true,
        ..Contain::NONE
    };

    /// `strict`: `size layout paint style`.
    pub const STRICT: Contain = Contain {
        size: true,
        ..Contain::CONTENT
    };
}

/// The computed `container-name`: the names in the order written
/// (duplicates kept, case-sensitive); `None` for `none`. Behind a thin
/// pointer (8 bytes in every computed style).
pub type ContainerName = Option<Arc<Vec<Arc<str>>>>;

/// The computed `contain-intrinsic-width` or `-height`:
/// `auto? [none | <length>]`
/// (<https://www.w3.org/TR/css-sizing-4/#intrinsic-size-override>).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ContainIntrinsic {
    /// True if the value starts with `auto`: a box that skips its content
    /// (`content-visibility: auto`) remembers its last size. swb has no
    /// such boxes, so the flag changes nothing.
    pub auto: bool,
    /// The length in px; `None` for `none`.
    pub length: Option<f32>,
}

impl ContainIntrinsic {
    /// `none`, the initial value.
    pub const NONE: ContainIntrinsic = ContainIntrinsic {
        auto: false,
        length: None,
    };

    /// The size that a box with size containment has in this axis:
    /// the length, or 0 for `none`.
    pub fn size(&self) -> f32 {
        self.length.unwrap_or(0.0)
    }
}

/// The computed `z-index`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum ZIndex {
    /// `auto`.
    #[default]
    Auto,
    /// An integer.
    Integer(i32),
}

/// The computed `flex-basis`.
#[derive(Clone, Debug, PartialEq)]
pub enum FlexBasis {
    /// `content`.
    Content,
    /// A `width`/`height` value (`auto` means "use the main size property").
    Size(Size),
}

impl Default for FlexBasis {
    fn default() -> Self {
        FlexBasis::Size(Size::Auto)
    }
}

/// One item of the `content` property.
#[derive(Clone, Debug, PartialEq)]
pub enum ContentItem {
    /// A string (also the computed value of `attr()`, and of `counter()`
    /// and `counters()` after the counters of the document are resolved).
    String(Arc<str>),
    /// An image.
    Image(Image),
    /// `counter(name, style)` (no separator) or
    /// `counters(name, separator, style)`.
    Counter {
        /// The counter name.
        name: Arc<str>,
        /// The separator of `counters()`; `None` for `counter()`.
        separator: Option<Arc<str>>,
        /// The counter style.
        style: ListStyleType,
    },
    /// A quotation mark, or only its effect on the nesting.
    Quote {
        /// The keyword.
        kind: QuoteKind,
        /// The nesting level of the mark, from the style map
        /// (`counters.rs`); `None` for a `close-quote` without an open one.
        level: Option<u32>,
    },
}

keyword_enum! {
    /// The quote keywords of `content`.
    QuoteKind {
        Open = "open-quote",
        Close = "close-quote",
        NoOpen = "no-open-quote",
        NoClose = "no-close-quote",
    }
    default Open
}

/// `quotes` (CSS Generated Content 3 §3.1,
/// <https://drafts.csswg.org/css-content-3/#quotes>).
#[derive(Clone, Debug, PartialEq, Default)]
pub enum Quotes {
    /// The marks of the language; swb has the English ones only.
    #[default]
    Auto,
    /// No marks.
    None,
    /// The opening and closing mark of each level; deeper levels use the
    /// last pair.
    Pairs(Arc<[[Arc<str>; 2]]>),
}

impl Quotes {
    /// The mark for `kind` at `level`.
    pub(crate) fn mark(&self, kind: QuoteKind, level: Option<u32>) -> &str {
        const ENGLISH: [[&str; 2]; 2] = [["\u{201C}", "\u{201D}"], ["\u{2018}", "\u{2019}"]];
        let side = match kind {
            QuoteKind::Open => 0,
            QuoteKind::Close => 1,
            QuoteKind::NoOpen | QuoteKind::NoClose => return "",
        };
        let Some(level) = level.map(|l| l as usize) else {
            return "";
        };
        match self {
            Quotes::None => "",
            Quotes::Auto => ENGLISH[level.min(1)][side],
            Quotes::Pairs(pairs) => pairs
                .get(level.min(pairs.len().saturating_sub(1)))
                .map_or("", |pair| &pair[side]),
        }
    }
}

/// The computed `counter-reset`, `counter-increment` or `counter-set`:
/// counter names with their integers, in source order. `none` is empty.
/// <https://www.w3.org/TR/css-lists-3/#auto-numbering>
#[derive(Clone, Debug, PartialEq, Default)]
pub struct CounterList(Option<CounterEntries>);

/// The `(name, integer)` pairs of a [`CounterList`].
type CounterEntries = Arc<[(Arc<str>, i32)]>;

impl CounterList {
    /// A list of `(name, integer)` pairs.
    pub(crate) fn new(entries: Vec<(Arc<str>, i32)>) -> Self {
        if entries.is_empty() {
            CounterList(None)
        } else {
            CounterList(Some(Arc::from(entries)))
        }
    }

    /// True for `none`.
    pub fn is_empty(&self) -> bool {
        self.0.is_none()
    }

    /// The address of the shared list (0 for `none`): the copies of one
    /// computed value have the same address.
    pub(crate) fn address(&self) -> usize {
        self.0
            .as_ref()
            .map_or(0, |list| Arc::as_ptr(list).cast::<()>().addr())
    }

    /// The `(name, integer)` pairs in source order.
    pub fn iter(&self) -> impl Iterator<Item = (&Arc<str>, i32)> {
        self.0.iter().flat_map(|e| e.iter().map(|(n, v)| (n, *v)))
    }
}

/// The computed `content` property.
#[derive(Clone, Debug, PartialEq, Default)]
pub enum Content {
    /// `normal`.
    #[default]
    Normal,
    /// `none`.
    None,
    /// A list of items.
    Items(Arc<[ContentItem]>),
}

/// The `gap` value for one axis (`row-gap`, `column-gap`).
#[derive(Clone, Debug, PartialEq, Default)]
pub enum Gap {
    /// `normal` (zero for flex and grid).
    #[default]
    Normal,
    /// A length or percentage.
    LengthPercentage(LengthPercentage),
}
