//! Properties whose values are single keywords.

/// Defines an enum of CSS keywords with `from_ident` and `as_str`.
///
/// Each variant lists its CSS keyword and optional aliases. The last
/// argument names the initial value (used for `Default`).
macro_rules! keyword_enum {
    (
        $(#[$meta:meta])*
        $name:ident {
            $($variant:ident = $css:literal $(| $alias:literal)*),+ $(,)?
        }
        default $default:ident
    ) => {
        $(#[$meta])*
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
        pub enum $name {
            $(
                #[doc = concat!("`", $css, "`")]
                $variant
            ),+
        }

        impl Default for $name {
            fn default() -> Self {
                Self::$default
            }
        }

        impl $name {
            /// Parses the keyword (ASCII case-insensitive).
            pub fn from_ident(ident: &str) -> Option<Self> {
                $(
                    if ident.eq_ignore_ascii_case($css)
                        $(|| ident.eq_ignore_ascii_case($alias))*
                    {
                        return Some(Self::$variant);
                    }
                )+
                None
            }

            /// The CSS keyword.
            pub fn as_str(self) -> &'static str {
                match self {
                    $(Self::$variant => $css),+
                }
            }
        }
    };
}

keyword_enum! {
    /// The `display` property. Two-value syntax is mapped to these values.
    Display {
        None = "none",
        Contents = "contents",
        Block = "block",
        Inline = "inline",
        InlineBlock = "inline-block",
        FlowRoot = "flow-root",
        ListItem = "list-item",
        Flex = "flex",
        InlineFlex = "inline-flex",
        Grid = "grid",
        InlineGrid = "inline-grid",
        Table = "table",
        InlineTable = "inline-table",
        TableRowGroup = "table-row-group",
        TableHeaderGroup = "table-header-group",
        TableFooterGroup = "table-footer-group",
        TableRow = "table-row",
        TableCell = "table-cell",
        TableColumnGroup = "table-column-group",
        TableColumn = "table-column",
        TableCaption = "table-caption",
        WebkitBox = "-webkit-box",
        WebkitInlineBox = "-webkit-inline-box",
    }
    default Inline
}

/// What a computed `display` that came from `-webkit-box` or
/// `-webkit-inline-box` was (the computed `display` of the box is the
/// layout type, see `cascade::adjust_legacy_box`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum LegacyBox {
    /// The `display` was another value.
    #[default]
    None,
    /// `-webkit-box`: the computed `display` is `-webkit-box`; the box is
    /// laid out as `flex` (a horizontal box) or `flow-root` (a vertical
    /// box).
    Box,
    /// `-webkit-inline-box`: as `Box`, the inline-level kind.
    InlineBox,
    /// A vertical `-webkit-box` or `-webkit-inline-box` with a
    /// `-webkit-line-clamp` number: the computed `display` is `flow-root`
    /// or `inline-block` and the box clamps its lines (measured in Chromium
    /// 148, `tools/probes/webkit-line-clamp.json`).
    LineClamp,
}

impl Display {
    /// True if the outer display type is inline (the box takes part in an
    /// inline formatting context).
    pub fn is_inline_level(self) -> bool {
        matches!(
            self,
            Display::Inline
                | Display::InlineBlock
                | Display::WebkitInlineBox
                | Display::InlineFlex
                | Display::InlineGrid
                | Display::InlineTable
        )
    }

    /// True for the internal table display types (rows, cells, groups,
    /// columns, captions).
    pub fn is_table_internal(self) -> bool {
        matches!(
            self,
            Display::TableRowGroup
                | Display::TableHeaderGroup
                | Display::TableFooterGroup
                | Display::TableRow
                | Display::TableCell
                | Display::TableColumnGroup
                | Display::TableColumn
                | Display::TableCaption
        )
    }

    /// The "blockified" value: the display of a box that must be
    /// block-level (floats, absolutely positioned boxes, flex items, the
    /// root). <https://www.w3.org/TR/css-display-3/#blockify>
    #[must_use]
    pub fn blockify(self) -> Display {
        match self {
            Display::Inline
            | Display::InlineBlock
            | Display::TableRowGroup
            | Display::TableHeaderGroup
            | Display::TableFooterGroup
            | Display::TableRow
            | Display::TableCell
            | Display::TableColumnGroup
            | Display::TableColumn
            | Display::TableCaption => Display::Block,
            Display::InlineFlex => Display::Flex,
            Display::WebkitInlineBox => Display::WebkitBox,
            Display::InlineGrid => Display::Grid,
            Display::InlineTable => Display::Table,
            other => other,
        }
    }
}

keyword_enum! {
    /// The `position` property.
    Position {
        Static = "static",
        Relative = "relative",
        Absolute = "absolute",
        Fixed = "fixed",
        Sticky = "sticky" | "-webkit-sticky",
    }
    default Static
}

impl Position {
    /// True for `absolute` and `fixed`.
    pub fn is_absolutely_positioned(self) -> bool {
        matches!(self, Position::Absolute | Position::Fixed)
    }
}

keyword_enum! {
    /// The `float` property.
    Float {
        None = "none",
        Left = "left" | "inline-start",
        Right = "right" | "inline-end",
    }
    default None
}

keyword_enum! {
    /// The `clear` property.
    Clear {
        None = "none",
        Left = "left" | "inline-start",
        Right = "right" | "inline-end",
        Both = "both",
    }
    default None
}

keyword_enum! {
    /// Border and outline styles.
    BorderStyle {
        None = "none",
        Hidden = "hidden",
        Dotted = "dotted",
        Dashed = "dashed",
        Solid = "solid",
        Double = "double",
        Groove = "groove",
        Ridge = "ridge",
        Inset = "inset",
        Outset = "outset",
    }
    default None
}

impl BorderStyle {
    /// True if a border with this style has zero computed width.
    pub fn has_no_width(self) -> bool {
        matches!(self, BorderStyle::None | BorderStyle::Hidden)
    }
}

keyword_enum! {
    /// The `outline-style` property: `auto` or a border style other than
    /// `hidden`.
    OutlineStyle {
        Auto = "auto",
        None = "none",
        Dotted = "dotted",
        Dashed = "dashed",
        Solid = "solid",
        Double = "double",
        Groove = "groove",
        Ridge = "ridge",
        Inset = "inset",
        Outset = "outset",
    }
    default None
}

impl OutlineStyle {
    /// The border style that draws the outline. `auto` (a focus ring) has
    /// none.
    pub fn border_style(self) -> Option<BorderStyle> {
        Some(match self {
            OutlineStyle::Auto => return None,
            OutlineStyle::None => BorderStyle::None,
            OutlineStyle::Dotted => BorderStyle::Dotted,
            OutlineStyle::Dashed => BorderStyle::Dashed,
            OutlineStyle::Solid => BorderStyle::Solid,
            OutlineStyle::Double => BorderStyle::Double,
            OutlineStyle::Groove => BorderStyle::Groove,
            OutlineStyle::Ridge => BorderStyle::Ridge,
            OutlineStyle::Inset => BorderStyle::Inset,
            OutlineStyle::Outset => BorderStyle::Outset,
        })
    }
}

keyword_enum! {
    /// The `text-align` property.
    TextAlign {
        Start = "start",
        End = "end",
        Left = "left",
        Right = "right",
        Center = "center",
        Justify = "justify",
        MatchParent = "match-parent",
        WebkitLeft = "-webkit-left",
        WebkitRight = "-webkit-right",
        WebkitCenter = "-webkit-center",
    }
    default Start
}

keyword_enum! {
    /// The computed value of `white-space`: the pair of
    /// `white-space-collapse` and `text-wrap-mode` (CSS Text 4 §4.1,
    /// `white-space` is their shorthand). The keywords are the shorthand's
    /// serialization; the two pairs with no legacy keyword use the long form.
    WhiteSpace {
        Normal = "normal",
        Pre = "pre",
        Nowrap = "nowrap",
        PreWrap = "pre-wrap",
        PreLine = "pre-line",
        BreakSpaces = "break-spaces",
        PreLineNowrap = "preserve-breaks nowrap",
        BreakSpacesNowrap = "break-spaces nowrap",
    }
    default Normal
}

keyword_enum! {
    /// The `white-space-collapse` property.
    /// <https://www.w3.org/TR/css-text-4/#white-space-collapsing>
    SpaceCollapse {
        Collapse = "collapse",
        Preserve = "preserve",
        PreserveBreaks = "preserve-breaks",
        BreakSpaces = "break-spaces",
    }
    default Collapse
}

impl WhiteSpace {
    /// The value of the pair `white-space-collapse` and `text-wrap-mode`
    /// (`wrap` is true for `wrap`).
    pub fn from_parts(collapse: SpaceCollapse, wrap: bool) -> WhiteSpace {
        match (collapse, wrap) {
            (SpaceCollapse::Collapse, true) => WhiteSpace::Normal,
            (SpaceCollapse::Collapse, false) => WhiteSpace::Nowrap,
            (SpaceCollapse::Preserve, true) => WhiteSpace::PreWrap,
            (SpaceCollapse::Preserve, false) => WhiteSpace::Pre,
            (SpaceCollapse::PreserveBreaks, true) => WhiteSpace::PreLine,
            (SpaceCollapse::PreserveBreaks, false) => WhiteSpace::PreLineNowrap,
            (SpaceCollapse::BreakSpaces, true) => WhiteSpace::BreakSpaces,
            (SpaceCollapse::BreakSpaces, false) => WhiteSpace::BreakSpacesNowrap,
        }
    }

    /// The `white-space-collapse` half.
    pub fn collapse(self) -> SpaceCollapse {
        match self {
            WhiteSpace::Normal | WhiteSpace::Nowrap => SpaceCollapse::Collapse,
            WhiteSpace::Pre | WhiteSpace::PreWrap => SpaceCollapse::Preserve,
            WhiteSpace::PreLine | WhiteSpace::PreLineNowrap => SpaceCollapse::PreserveBreaks,
            WhiteSpace::BreakSpaces | WhiteSpace::BreakSpacesNowrap => SpaceCollapse::BreakSpaces,
        }
    }

    /// True if sequences of white space collapse.
    pub fn collapses_spaces(self) -> bool {
        matches!(
            self.collapse(),
            SpaceCollapse::Collapse | SpaceCollapse::PreserveBreaks
        )
    }

    /// True for `preserve-breaks`: spaces collapse, segment breaks stay.
    pub fn is_pre_line(self) -> bool {
        self.collapse() == SpaceCollapse::PreserveBreaks
    }

    /// True if lines may wrap at soft wrap opportunities (`text-wrap-mode`
    /// is `wrap`).
    pub fn wraps(self) -> bool {
        matches!(
            self,
            WhiteSpace::Normal
                | WhiteSpace::PreWrap
                | WhiteSpace::PreLine
                | WhiteSpace::BreakSpaces
        )
    }

    /// The value with another `white-space-collapse` and the same
    /// `text-wrap-mode`.
    #[must_use]
    pub fn with_collapse(self, collapse: SpaceCollapse) -> WhiteSpace {
        WhiteSpace::from_parts(collapse, self.wraps())
    }

    /// The value with another `text-wrap-mode` and the same
    /// `white-space-collapse`.
    #[must_use]
    pub fn with_wrap(self, wrap: bool) -> WhiteSpace {
        WhiteSpace::from_parts(self.collapse(), wrap)
    }
}

keyword_enum! {
    /// The `font-style` property.
    FontStyle {
        Normal = "normal",
        Italic = "italic",
        Oblique = "oblique",
    }
    default Normal
}

keyword_enum! {
    /// The `visibility` property.
    Visibility {
        Visible = "visible",
        Hidden = "hidden",
        Collapse = "collapse",
    }
    default Visible
}

keyword_enum! {
    /// The `overflow-x` and `overflow-y` properties.
    Overflow {
        Visible = "visible",
        Hidden = "hidden",
        Clip = "clip",
        Scroll = "scroll",
        Auto = "auto" | "overlay",
    }
    default Visible
}

impl Overflow {
    /// True if the box clips its content (anything but `visible`).
    pub fn clips(self) -> bool {
        self != Overflow::Visible
    }

    /// True if a box with this overflow value is a scroll container
    /// (`hidden`, `scroll`, `auto`; not `clip`). Scroll containers
    /// establish a block formatting context and have no automatic minimum
    /// size or line-box baseline.
    /// <https://www.w3.org/TR/css-overflow-3/#scroll-container>
    pub fn is_scroll_container(self) -> bool {
        matches!(self, Overflow::Hidden | Overflow::Scroll | Overflow::Auto)
    }
}

keyword_enum! {
    /// The `box-sizing` property.
    BoxSizing {
        ContentBox = "content-box",
        BorderBox = "border-box",
    }
    default ContentBox
}

keyword_enum! {
    /// The `text-transform` property.
    TextTransform {
        None = "none",
        Capitalize = "capitalize",
        Uppercase = "uppercase",
        Lowercase = "lowercase",
        FullWidth = "full-width",
    }
    default None
}

keyword_enum! {
    /// The `list-style-type` property (keyword values only).
    ListStyleType {
        Disc = "disc",
        Circle = "circle",
        Square = "square",
        Decimal = "decimal",
        DecimalLeadingZero = "decimal-leading-zero",
        LowerRoman = "lower-roman",
        UpperRoman = "upper-roman",
        LowerAlpha = "lower-alpha" | "lower-latin",
        UpperAlpha = "upper-alpha" | "upper-latin",
        LowerGreek = "lower-greek",
        DisclosureOpen = "disclosure-open",
        DisclosureClosed = "disclosure-closed",
        None = "none",
    }
    default Disc
}

keyword_enum! {
    /// The `list-style-position` property.
    ListStylePosition {
        Outside = "outside",
        Inside = "inside",
    }
    default Outside
}

keyword_enum! {
    /// The `direction` property.
    Direction {
        Ltr = "ltr",
        Rtl = "rtl",
    }
    default Ltr
}

keyword_enum! {
    /// The `border-collapse` property.
    BorderCollapse {
        Separate = "separate",
        Collapse = "collapse",
    }
    default Separate
}

keyword_enum! {
    /// The `table-layout` property.
    TableLayout {
        Auto = "auto",
        Fixed = "fixed",
    }
    default Auto
}

keyword_enum! {
    /// The `caption-side` property.
    CaptionSide {
        Top = "top",
        Bottom = "bottom",
    }
    default Top
}

keyword_enum! {
    /// The `empty-cells` property.
    EmptyCells {
        Show = "show",
        Hide = "hide",
    }
    default Show
}

keyword_enum! {
    /// The `flex-direction` property.
    FlexDirection {
        Row = "row",
        RowReverse = "row-reverse",
        Column = "column",
        ColumnReverse = "column-reverse",
    }
    default Row
}

impl FlexDirection {
    /// True for `row` and `row-reverse`.
    pub fn is_row(self) -> bool {
        matches!(self, FlexDirection::Row | FlexDirection::RowReverse)
    }

    /// True for the reversed directions.
    pub fn is_reverse(self) -> bool {
        matches!(
            self,
            FlexDirection::RowReverse | FlexDirection::ColumnReverse
        )
    }
}

keyword_enum! {
    /// The `flex-wrap` property.
    FlexWrap {
        Nowrap = "nowrap",
        Wrap = "wrap",
        WrapReverse = "wrap-reverse",
    }
    default Nowrap
}

keyword_enum! {
    /// Box alignment keywords, shared by `justify-content`, `align-items`,
    /// `align-self`, `align-content`, `justify-items` and `justify-self`.
    /// `first baseline` is mapped to `baseline`, and `unsafe` is left out.
    /// Layout asks for the [`position`](Alignment::position) and for
    /// [`is_safe`](Alignment::is_safe).
    Alignment {
        Auto = "auto",
        Normal = "normal",
        Stretch = "stretch",
        Start = "start",
        End = "end",
        FlexStart = "flex-start",
        FlexEnd = "flex-end",
        SelfStart = "self-start",
        SelfEnd = "self-end",
        Center = "center",
        Left = "left",
        Right = "right",
        Baseline = "baseline",
        LastBaseline = "last baseline",
        SafeStart = "safe start",
        SafeEnd = "safe end",
        SafeFlexStart = "safe flex-start",
        SafeFlexEnd = "safe flex-end",
        SafeSelfStart = "safe self-start",
        SafeSelfEnd = "safe self-end",
        SafeCenter = "safe center",
        SafeLeft = "safe left",
        SafeRight = "safe right",
        SpaceBetween = "space-between",
        SpaceAround = "space-around",
        SpaceEvenly = "space-evenly",
    }
    default Normal
}

/// Each position that `safe` can stand before, and the pair.
const SAFE_ALIGNMENTS: [(Alignment, Alignment); 9] = [
    (Alignment::Start, Alignment::SafeStart),
    (Alignment::End, Alignment::SafeEnd),
    (Alignment::FlexStart, Alignment::SafeFlexStart),
    (Alignment::FlexEnd, Alignment::SafeFlexEnd),
    (Alignment::SelfStart, Alignment::SafeSelfStart),
    (Alignment::SelfEnd, Alignment::SafeSelfEnd),
    (Alignment::Center, Alignment::SafeCenter),
    (Alignment::Left, Alignment::SafeLeft),
    (Alignment::Right, Alignment::SafeRight),
];

impl Alignment {
    /// The value without `safe`.
    #[must_use]
    pub fn position(self) -> Alignment {
        SAFE_ALIGNMENTS
            .iter()
            .find(|(_, safe)| *safe == self)
            .map_or(self, |(position, _)| *position)
    }

    /// True with `safe`: what is too large for its container is aligned at
    /// the start.
    pub fn is_safe(self) -> bool {
        SAFE_ALIGNMENTS.iter().any(|(_, safe)| *safe == self)
    }

    /// The value with `safe`; `self` if `safe` cannot stand before it.
    pub(crate) fn with_safe(self) -> Alignment {
        SAFE_ALIGNMENTS
            .iter()
            .find(|(position, _)| *position == self)
            .map_or(self, |(_, safe)| *safe)
    }
}

keyword_enum! {
    /// The `text-decoration-style` property.
    TextDecorationStyle {
        Solid = "solid",
        Double = "double",
        Dotted = "dotted",
        Dashed = "dashed",
        Wavy = "wavy",
    }
    default Solid
}

keyword_enum! {
    /// The `cursor` property (keyword values only).
    Cursor {
        Auto = "auto",
        Default = "default",
        None = "none",
        Pointer = "pointer",
        Text = "text",
        VerticalText = "vertical-text",
        Help = "help",
        Wait = "wait",
        Progress = "progress",
        Crosshair = "crosshair",
        Move = "move",
        Grab = "grab",
        Grabbing = "grabbing",
        NotAllowed = "not-allowed",
        NoDrop = "no-drop",
        ContextMenu = "context-menu",
        Cell = "cell",
        Copy = "copy",
        Alias = "alias",
        ColResize = "col-resize",
        RowResize = "row-resize",
        EwResize = "ew-resize",
        NsResize = "ns-resize",
        NeswResize = "nesw-resize",
        NwseResize = "nwse-resize",
        NResize = "n-resize",
        EResize = "e-resize",
        SResize = "s-resize",
        WResize = "w-resize",
        NeResize = "ne-resize",
        NwResize = "nw-resize",
        SeResize = "se-resize",
        SwResize = "sw-resize",
        AllScroll = "all-scroll",
        ZoomIn = "zoom-in",
        ZoomOut = "zoom-out",
    }
    default Auto
}

keyword_enum! {
    /// The `word-break` property.
    WordBreak {
        Normal = "normal",
        BreakAll = "break-all",
        KeepAll = "keep-all",
        BreakWord = "break-word",
    }
    default Normal
}

keyword_enum! {
    /// The `overflow-wrap` (and legacy `word-wrap`) property.
    OverflowWrap {
        Normal = "normal",
        BreakWord = "break-word",
        Anywhere = "anywhere",
    }
    default Normal
}

keyword_enum! {
    /// The `text-overflow` property (single-value form).
    TextOverflow {
        Clip = "clip",
        Ellipsis = "ellipsis",
    }
    default Clip
}

keyword_enum! {
    /// The `object-fit` property.
    ObjectFit {
        Fill = "fill",
        Contain = "contain",
        Cover = "cover",
        None = "none",
        ScaleDown = "scale-down",
    }
    default Fill
}

keyword_enum! {
    /// The `resize` property (CSS Basic UI 4 §6.1). swb draws the resize
    /// handle of a box with any value but `none`, and does not resize.
    Resize {
        None = "none",
        Both = "both",
        Horizontal = "horizontal",
        Vertical = "vertical",
        Block = "block",
        Inline = "inline",
    }
    default None
}

keyword_enum! {
    /// The `mix-blend-mode` property (CSS Compositing and Blending 1
    /// §3.2). `plus-lighter` is the `Plus` operator.
    MixBlendMode {
        Normal = "normal",
        Multiply = "multiply",
        Screen = "screen",
        Overlay = "overlay",
        Darken = "darken",
        Lighten = "lighten",
        ColorDodge = "color-dodge",
        ColorBurn = "color-burn",
        HardLight = "hard-light",
        SoftLight = "soft-light",
        Difference = "difference",
        Exclusion = "exclusion",
        Hue = "hue",
        Saturation = "saturation",
        Color = "color",
        Luminosity = "luminosity",
        PlusLighter = "plus-lighter",
    }
    default Normal
}

keyword_enum! {
    /// The `interpolate-size` property (CSS Values 5 §11.2,
    /// <https://drafts.csswg.org/css-values-5/#interpolate-size>):
    /// `allow-keywords` lets a length interpolate with an intrinsic size
    /// keyword. swb parses and inherits it; the interpolation itself is not
    /// done (ADR 0044, "Done in feature 5").
    InterpolateSize {
        NumericOnly = "numeric-only",
        AllowKeywords = "allow-keywords",
    }
    default NumericOnly
}

keyword_enum! {
    /// The `isolation` property (CSS Compositing and Blending 1 §3.1,
    /// <https://www.w3.org/TR/compositing-1/#isolation>): `isolate` makes
    /// a stacking context.
    Isolation {
        Auto = "auto",
        Isolate = "isolate",
    }
    default Auto
}

keyword_enum! {
    /// The `text-wrap-style` property (CSS Text 4 §5.2,
    /// <https://www.w3.org/TR/css-text-4/#text-wrap-style>).
    TextWrapStyle {
        Auto = "auto",
        Balance = "balance",
        Stable = "stable",
        Pretty = "pretty",
    }
    default Auto
}

keyword_enum! {
    /// The `overflow-anchor` property (CSS Scroll Anchoring 1 §3.1).
    /// Chromium 148 also accepts `visible` (measured; the computed value is
    /// `visible`). swb has no scroll anchoring.
    OverflowAnchor {
        Auto = "auto",
        None = "none",
        Visible = "visible",
    }
    default Auto
}

keyword_enum! {
    /// `overscroll-behavior-x`, `-y`, `-inline` and `-block` (CSS
    /// Overscroll Behavior 1 §3). swb scrolls no chain of containers, so the
    /// value has no effect.
    OverscrollBehavior {
        Auto = "auto",
        Contain = "contain",
        None = "none",
    }
    default Auto
}

keyword_enum! {
    /// `-webkit-font-smoothing` (no effect: swb has one anti-aliasing mode).
    FontSmoothing {
        Auto = "auto",
        None = "none",
        Antialiased = "antialiased",
        SubpixelAntialiased = "subpixel-antialiased",
    }
    default Auto
}

keyword_enum! {
    /// The `line-break` property (CSS Text 3 §5.3). Only `anywhere` changes
    /// the breaks of Latin text in Chromium 148; the others differ for CJK
    /// text and punctuation only.
    LineBreak {
        Auto = "auto",
        Loose = "loose",
        Normal = "normal",
        Strict = "strict",
        Anywhere = "anywhere",
    }
    default Auto
}

keyword_enum! {
    /// `-webkit-box-orient` (the legacy flexible box). `inline-axis` and
    /// `block-axis` are the old names of `horizontal` and `vertical`.
    BoxOrient {
        Horizontal = "horizontal" | "inline-axis",
        Vertical = "vertical" | "block-axis",
    }
    default Horizontal
}

/// The computed `text-size-adjust` (also `-webkit-text-size-adjust`): swb
/// does not adjust text, so only the value is kept. `none` is `100%`
/// (measured in Chromium 148).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum TextSizeAdjust {
    /// `auto`.
    #[default]
    Auto,
    /// A percentage (`none` is 100).
    Percent(f32),
}

keyword_enum! {
    /// The `pointer-events` property. The values other than `auto` and
    /// `none` are for SVG shapes (SVG 2 §16.4); on HTML content they
    /// behave as `auto`. HTML boxes and text with `none` have no hit
    /// region (paint's display list).
    PointerEvents {
        Auto = "auto",
        None = "none",
        VisiblePainted = "visiblepainted",
        VisibleFill = "visiblefill",
        VisibleStroke = "visiblestroke",
        Visible = "visible",
        Painted = "painted",
        Fill = "fill",
        Stroke = "stroke",
        All = "all",
    }
    default Auto
}

keyword_enum! {
    /// The `shape-rendering` property (SVG 2 §13.4.1). `optimizeSpeed`
    /// and `crispEdges` draw without anti-aliasing (measured in
    /// Chromium 148); `auto` and `geometricPrecision` are anti-aliased.
    ShapeRendering {
        Auto = "auto",
        OptimizeSpeed = "optimizespeed",
        CrispEdges = "crispedges",
        GeometricPrecision = "geometricprecision",
    }
    default Auto
}

keyword_enum! {
    /// The `image-rendering` property (CSS Images 3 §7.6) with the values
    /// that Chromium 148 accepts (measured, case
    /// `canvas-css-image-rendering-values`: `smooth`, `high-quality` and the
    /// SVG names are invalid there). `pixelated` and `crisp-edges` scale
    /// images by the nearest pixel; `-webkit-optimize-contrast` is kept and
    /// scales as `auto` (not measured).
    ImageRendering {
        Auto = "auto",
        Pixelated = "pixelated",
        CrispEdges = "crisp-edges",
        WebkitOptimizeContrast = "-webkit-optimize-contrast",
    }
    default Auto
}

impl ImageRendering {
    /// True if images scale by the nearest pixel (the sample at the center
    /// of each device pixel).
    pub fn nearest(self) -> bool {
        matches!(self, ImageRendering::Pixelated | ImageRendering::CrispEdges)
    }
}

keyword_enum! {
    /// The `scrollbar-width` property (CSS Scrollbars 1 §3). `thin` draws
    /// as `auto` in swb's overlay indicators; `none` hides them.
    ScrollbarWidth {
        Auto = "auto",
        Thin = "thin",
        None = "none",
    }
    default Auto
}

keyword_enum! {
    /// The `overlay` property (CSS Position 4 §3.6): `auto` while the
    /// element is rendered in the top layer. The user-agent sheet sets it
    /// for open popovers and modal dialogs. The top layer has the element from
    /// its flag; an element that left it stays drawn there while a transition
    /// keeps this value `auto` (ADR 0211).
    Overlay {
        None = "none",
        Auto = "auto",
    }
    default None
}

keyword_enum! {
    /// The `interactivity` property (CSS UI 4 §5.1): `inert` makes the element and its flat tree
    /// descendants inert ([`crate::ComputedStyle::is_inert`]).
    Interactivity {
        Auto = "auto",
        Inert = "inert",
    }
    default Auto
}

keyword_enum! {
    /// The `container-type` property (CSS Containment 3, ADR 0038).
    /// `scroll-state` parses, as in Chromium's `CSS.supports`, and acts as
    /// `normal`: swb has no scroll-state queries.
    ContainerType {
        Normal = "normal",
        Size = "size",
        InlineSize = "inline-size",
        ScrollState = "scroll-state",
    }
    default Normal
}

keyword_enum! {
    /// The `appearance` property (CSS UI 4), also as `-webkit-appearance`.
    /// The initial value is `none`; the user-agent style sheet gives `auto`
    /// to the controls. `none` takes the native look and the native padding
    /// away from form controls. The other keywords, the compat values too,
    /// compute to themselves (as in Chromium) and have the native look of
    /// the control: swb has one look per kind of control. The keyword set
    /// is Chromium's (`tools/probes/appearance.json`).
    Appearance {
        None = "none",
        Auto = "auto",
        Button = "button",
        Checkbox = "checkbox",
        Radio = "radio",
        Menulist = "menulist",
        MenulistButton = "menulist-button",
        Textfield = "textfield",
        Searchfield = "searchfield",
        Textarea = "textarea",
        Listbox = "listbox",
        Meter = "meter",
        ProgressBar = "progress-bar",
        SliderVertical = "slider-vertical",
    }
    default None
}

keyword_enum! {
    /// The `field-sizing` property (CSS Sizing 4): `content` sizes text
    /// fields, text areas and selects by their content (M10 7b, ADR 0038).
    FieldSizing {
        Fixed = "fixed",
        Content = "content",
    }
    default Fixed
}

keyword_enum! {
    /// The `content-visibility` property (CSS Containment 2). `hidden`
    /// skips the contents of the box. `auto` has layout, paint and style
    /// containment; swb never skips the contents of an `auto` box (they
    /// would be skipped while off-screen; ADR 0038, section "7b").
    ContentVisibility {
        Visible = "visible",
        Auto = "auto",
        Hidden = "hidden",
    }
    default Visible
}

keyword_enum! {
    /// The `user-select` property.
    UserSelect {
        Auto = "auto",
        Text = "text",
        None = "none",
        All = "all",
        Contain = "contain",
    }
    default Auto
}

keyword_enum! {
    /// A `background-repeat` keyword for one axis, or a shorthand form.
    BackgroundRepeatKeyword {
        Repeat = "repeat",
        RepeatX = "repeat-x",
        RepeatY = "repeat-y",
        NoRepeat = "no-repeat",
        Space = "space",
        Round = "round",
    }
    default Repeat
}

keyword_enum! {
    /// `background-clip` and `background-origin` boxes.
    BackgroundBox {
        BorderBox = "border-box",
        PaddingBox = "padding-box",
        ContentBox = "content-box",
        Text = "text",
    }
    default BorderBox
}

keyword_enum! {
    /// The `background-attachment` property.
    BackgroundAttachment {
        Scroll = "scroll",
        Fixed = "fixed",
        Local = "local",
    }
    default Scroll
}

keyword_enum! {
    /// The `font-variant-caps` property (and the CSS 2 `font-variant`).
    FontVariantCaps {
        Normal = "normal",
        SmallCaps = "small-caps",
        AllSmallCaps = "all-small-caps",
        PetiteCaps = "petite-caps",
        AllPetiteCaps = "all-petite-caps",
        Unicase = "unicase",
        TitlingCaps = "titling-caps",
    }
    default Normal
}

keyword_enum! {
    /// The `unicode-bidi` property.
    UnicodeBidi {
        Normal = "normal",
        Embed = "embed",
        Isolate = "isolate",
        BidiOverride = "bidi-override",
        IsolateOverride = "isolate-override",
        Plaintext = "plaintext",
    }
    default Normal
}

keyword_enum! {
    /// The `hyphens` property.
    Hyphens {
        None = "none",
        Manual = "manual",
        Auto = "auto",
    }
    default Manual
}

keyword_enum! {
    /// The `vertical-align` keyword values.
    VerticalAlignKeyword {
        Baseline = "baseline",
        Sub = "sub",
        Super = "super",
        TextTop = "text-top",
        TextBottom = "text-bottom",
        Middle = "middle",
        Top = "top",
        Bottom = "bottom",
    }
    default Baseline
}

keyword_enum! {
    /// An absolute-size keyword of `font-size`.
    /// <https://www.w3.org/TR/css-fonts-4/#absolute-size-value>
    FontSizeKeyword {
        XxSmall = "xx-small",
        XSmall = "x-small",
        Small = "small",
        Medium = "medium",
        Large = "large",
        XLarge = "x-large",
        XxLarge = "xx-large",
        XxxLarge = "xxx-large" | "-webkit-xxx-large",
    }
    default Medium
}

/// Font sizes in px for the absolute-size keywords, `xx-small` to
/// `xxx-large`, for a medium size of 16px (proportional fonts) and 13px
/// (monospace), in standards mode and in quirks mode. The values are the
/// computed font sizes in Chromium 148 (`swbtools measure
/// font-size-keywords`, docs/testing.md). With 16px, quirks mode has the
/// same sizes as standards mode. They differ from the scale factors in
/// CSS Fonts 4 (Chromium computes `small` as 13px, not 14.2px).
const KEYWORD_SIZES_16: [f32; 8] = [9.0, 10.0, 13.0, 16.0, 18.0, 24.0, 32.0, 48.0];
const KEYWORD_SIZES_13_STRICT: [f32; 8] = [9.0, 10.0, 12.0, 13.0, 16.0, 20.0, 26.0, 39.0];
const KEYWORD_SIZES_13_QUIRKS: [f32; 8] = [9.0, 9.0, 10.0, 13.0, 16.0, 20.0, 26.0, 40.0];

impl FontSizeKeyword {
    /// The keyword for a legacy HTML font size (`<font size>`), 1 to 7.
    /// <https://html.spec.whatwg.org/multipage/rendering.html#rules-for-parsing-a-legacy-font-size>
    pub fn from_legacy_size(size: i32) -> Self {
        match size.clamp(1, 7) {
            1 => Self::XSmall,
            2 => Self::Small,
            3 => Self::Medium,
            4 => Self::Large,
            5 => Self::XLarge,
            6 => Self::XxLarge,
            _ => Self::XxxLarge,
        }
    }

    /// The font size in px. `monospace` selects the 13px medium size used
    /// for the `monospace` generic family; `quirks` selects the quirks mode
    /// table.
    pub fn to_px(self, monospace: bool, quirks: bool) -> f32 {
        let index = self as usize;
        let table = match (monospace, quirks) {
            (false, _) => &KEYWORD_SIZES_16,
            (true, false) => &KEYWORD_SIZES_13_STRICT,
            (true, true) => &KEYWORD_SIZES_13_QUIRKS,
        };
        table.get(index).copied().unwrap_or(16.0)
    }
}

/// How a computed font size was derived. The monospace font size quirk
/// needs it: see [`crate::ComputedStyle::font_size_origin`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FontSizeOrigin {
    /// An absolute-size keyword (`medium` is the initial value).
    Keyword(FontSizeKeyword),
    /// A size relative (`em`, `%`, `larger`, `smaller`) to a size that
    /// came from a keyword.
    RelativeToKeyword,
    /// An absolute length (`px`, `pt`, `rem`, `calc()`), or a size relative
    /// to one.
    Absolute,
}

impl Default for FontSizeOrigin {
    fn default() -> Self {
        FontSizeOrigin::Keyword(FontSizeKeyword::Medium)
    }
}

keyword_enum! {
    /// The `fill-rule` property (SVG 2 §13.4.2).
    FillRule {
        NonZero = "nonzero",
        EvenOdd = "evenodd",
    }
    default NonZero
}

keyword_enum! {
    /// The `stroke-linecap` property (SVG 2 §13.5.4).
    StrokeLinecap {
        Butt = "butt",
        Round = "round",
        Square = "square",
    }
    default Butt
}

keyword_enum! {
    /// The `stroke-linejoin` property (SVG 2 §13.5.5). `miter-clip` and
    /// `arcs` are not supported (invalid), as in Chromium 148.
    StrokeLinejoin {
        Miter = "miter",
        Round = "round",
        Bevel = "bevel",
    }
    default Miter
}

keyword_enum! {
    /// The `text-anchor` property (SVG 2 §11.5.3): which point of a text
    /// chunk sits at the `x` of the chunk.
    TextAnchor {
        Start = "start",
        Middle = "middle",
        End = "end",
    }
    default Start
}

keyword_enum! {
    /// The `dominant-baseline` property (SVG 2 §11.10.2.2). `text-top` and
    /// `text-bottom` are not valid in Chromium 148 (they compute to `auto`,
    /// measured, `tools/probes/svg-text.json`).
    DominantBaseline {
        Auto = "auto",
        Alphabetic = "alphabetic",
        Ideographic = "ideographic",
        Middle = "middle",
        Central = "central",
        Mathematical = "mathematical",
        Hanging = "hanging",
        TextBeforeEdge = "text-before-edge",
        TextAfterEdge = "text-after-edge",
        UseScript = "use-script",
        NoChange = "no-change",
        ResetSize = "reset-size",
    }
    default Auto
}

keyword_enum! {
    /// The `alignment-baseline` property (SVG 2 §11.10.2.3): the baseline of an element that
    /// sits on the baseline of its parent. Only inline SVG reads it.
    AlignmentBaseline {
        Auto = "auto",
        Baseline = "baseline",
        BeforeEdge = "before-edge",
        TextBeforeEdge = "text-before-edge",
        Middle = "middle",
        Central = "central",
        AfterEdge = "after-edge",
        TextAfterEdge = "text-after-edge",
        Ideographic = "ideographic",
        Alphabetic = "alphabetic",
        Hanging = "hanging",
        Mathematical = "mathematical",
    }
    default Auto
}

keyword_enum! {
    /// The `vector-effect` property (SVG 2 §13.8, Chromium 148's keywords):
    /// `non-scaling-stroke` strokes in the screen space.
    VectorEffect {
        None = "none",
        NonScalingStroke = "non-scaling-stroke",
    }
    default None
}

keyword_enum! {
    /// `text-align-last` (CSS Text 3 §7.2,
    /// <https://drafts.csswg.org/css-text-3/#text-align-last-property>). Chromium 148
    /// has no `match-parent` here.
    TextAlignLast {
        Auto = "auto",
        Start = "start",
        End = "end",
        Left = "left",
        Right = "right",
        Center = "center",
        Justify = "justify",
    }
    default Auto
}

keyword_enum! {
    /// The `backface-visibility` property (CSS Transforms 2 §6,
    /// <https://drafts.csswg.org/css-transforms-2/#backface-visibility-property>).
    BackfaceVisibility {
        Visible = "visible",
        Hidden = "hidden",
    }
    default Visible
}

keyword_enum! {
    /// The `transform-style` property (CSS Transforms 2 §4,
    /// <https://drafts.csswg.org/css-transforms-2/#transform-style-property>).
    TransformStyle {
        Flat = "flat",
        Preserve3d = "preserve-3d",
    }
    default Flat
}

keyword_enum! {
    /// `scrollbar-gutter` (CSS Overflow 4 §3.2,
    /// <https://drafts.csswg.org/css-overflow-4/#scrollbar-gutter-property>). The scroll
    /// indicators of swb lie over the content, so it has no effect.
    ScrollbarGutter {
        Auto = "auto",
        Stable = "stable",
        StableBothEdges = "stable both-edges",
    }
    default Auto
}

keyword_enum! {
    /// `paint-order` (SVG 2 §13.5, <https://svgwg.org/svg2-draft/painting.html#PaintOrder>)
    /// in the shortest form that Chromium 148 writes: the parts that are not named follow
    /// in the order fill, stroke, markers (`fill stroke markers` is `fill`, not `normal`).
    PaintOrder {
        Normal = "normal",
        Fill = "fill",
        FillMarkers = "fill markers",
        Stroke = "stroke",
        StrokeMarkers = "stroke markers",
        Markers = "markers",
        MarkersStroke = "markers stroke",
    }
    default Normal
}

/// What of a shape paints: the values of `paint-order`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ShapePart {
    /// The fill.
    Fill,
    /// The stroke.
    Stroke,
    /// The markers.
    Markers,
}

impl PaintOrder {
    /// The parts of a shape from the first that paints to the last.
    pub fn parts(self) -> [ShapePart; 3] {
        use ShapePart::{Fill, Markers, Stroke};
        match self {
            PaintOrder::Normal | PaintOrder::Fill => [Fill, Stroke, Markers],
            PaintOrder::FillMarkers => [Fill, Markers, Stroke],
            PaintOrder::Stroke => [Stroke, Fill, Markers],
            PaintOrder::StrokeMarkers => [Stroke, Markers, Fill],
            PaintOrder::Markers => [Markers, Fill, Stroke],
            PaintOrder::MarkersStroke => [Markers, Stroke, Fill],
        }
    }

    /// True if the stroke paints before the fill.
    pub fn stroke_first(self) -> bool {
        matches!(
            self,
            PaintOrder::Stroke | PaintOrder::StrokeMarkers | PaintOrder::MarkersStroke
        )
    }
}

keyword_enum! {
    /// `break-before` and `break-after` (CSS Fragmentation 3 §3.1,
    /// <https://drafts.csswg.org/css-break-3/#break-between>). Only the breaks between
    /// columns act (swb does not print). `page-break-before: always` is `page`,
    /// `-webkit-column-break-before: always` is `column`.
    BreakBetween {
        Auto = "auto",
        Avoid = "avoid",
        AvoidPage = "avoid-page",
        Page = "page",
        Left = "left",
        Right = "right",
        Recto = "recto",
        Verso = "verso",
        AvoidColumn = "avoid-column",
        Column = "column",
    }
    default Auto
}

keyword_enum! {
    /// `column-fill` (CSS Multicol 1 §7.1,
    /// <https://www.w3.org/TR/css-multicol-1/#cf>).
    ColumnFill {
        Balance = "balance",
        Auto = "auto",
    }
    default Balance
}

keyword_enum! {
    /// `column-span` (CSS Multicol 1 §6.1,
    /// <https://www.w3.org/TR/css-multicol-1/#column-span>).
    ColumnSpan {
        None = "none",
        All = "all",
    }
    default None
}

impl BreakBetween {
    /// The value of the legacy property `page-break-before` or `-after` that
    /// writes this break (CSS Fragmentation 3 §3.4); `None` for a break that
    /// the legacy name does not have.
    pub fn legacy(self) -> Option<&'static str> {
        match self {
            BreakBetween::Auto => Some("auto"),
            BreakBetween::Avoid => Some("avoid"),
            BreakBetween::Page => Some("always"),
            BreakBetween::Left => Some("left"),
            BreakBetween::Right => Some("right"),
            _ => None,
        }
    }
}

keyword_enum! {
    /// `scroll-behavior` (CSSOM View 1 §10,
    /// <https://drafts.csswg.org/cssom-view/#smooth-scrolling>): how the scrolls of scripts,
    /// links, the history and `focus()` move a scroll container. Not inherited. Chromium 148
    /// has no `instant` here (the keyword is only a value of the `behavior` option).
    ScrollBehavior {
        Auto = "auto",
        Smooth = "smooth",
    }
    default Auto
}

keyword_enum! {
    /// The axis of `scroll-snap-type` (CSS Scroll Snap 1 §4.1,
    /// <https://drafts.csswg.org/css-scroll-snap-1/#scroll-snap-type>).
    SnapAxis {
        X = "x",
        Y = "y",
        Block = "block",
        Inline = "inline",
        Both = "both",
    }
    default Both
}

keyword_enum! {
    /// One value of `scroll-snap-align` (CSS Scroll Snap 1 §5.1,
    /// <https://drafts.csswg.org/css-scroll-snap-1/#scroll-snap-align>).
    SnapAlign {
        None = "none",
        Start = "start",
        End = "end",
        Center = "center",
    }
    default None
}

keyword_enum! {
    /// `scroll-snap-stop` (CSS Scroll Snap 1 §5.2,
    /// <https://drafts.csswg.org/css-scroll-snap-1/#scroll-snap-stop>).
    SnapStop {
        Normal = "normal",
        Always = "always",
    }
    default Normal
}

keyword_enum! {
    /// `break-inside` (CSS Fragmentation 3 §3.2): `avoid` and `avoid-column` keep a box in
    /// one column.
    BreakInside {
        Auto = "auto",
        Avoid = "avoid",
        AvoidPage = "avoid-page",
        AvoidColumn = "avoid-column",
    }
    default Auto
}

keyword_enum! {
    /// `font-kerning`.
    FontKerning {
        Auto = "auto",
        Normal = "normal",
        None = "none",
    }
    default Auto
}

keyword_enum! {
    /// One axis of `border-image-repeat` (CSS Backgrounds 3 §6.4).
    BorderImageRepeat {
        Stretch = "stretch",
        Repeat = "repeat",
        Round = "round",
        Space = "space",
    }
    default Stretch
}

keyword_enum! {
    /// `print-color-adjust` (CSS Color Adjust 1 §2.1): no effect, swb does not print.
    PrintColorAdjust {
        Economy = "economy",
        Exact = "exact",
    }
    default Economy
}

keyword_enum! {
    /// `text-rendering` (SVG 1.1 §10.8). swb always kerns and shapes; `geometricPrecision`
    /// keeps the thickness of text as its font has it.
    TextRendering {
        Auto = "auto",
        OptimizeSpeed = "optimizespeed",
        OptimizeLegibility = "optimizelegibility",
        GeometricPrecision = "geometricprecision",
    }
    default Auto
}

keyword_enum! {
    /// `text-justify` (CSS Text 3 §7.3): where a justified line may grow.
    TextJustify {
        Auto = "auto",
        None = "none",
        InterWord = "inter-word",
        InterCharacter = "inter-character",
    }
    default Auto
}

keyword_enum! {
    /// `text-decoration-skip-ink` (CSS Text Decoration 4 §2.10): whether the lines have gaps
    /// around glyphs; `auto` has none around ideographs.
    TextDecorationSkipInk {
        Auto = "auto",
        None = "none",
        All = "all",
    }
    default Auto
}

keyword_enum! {
    /// `font-optical-sizing` (CSS Fonts 4 §9.5): no effect, swb has no `opsz` axis fonts.
    FontOpticalSizing {
        Auto = "auto",
        None = "none",
    }
    default Auto
}

keyword_enum! {
    /// `forced-color-adjust` (CSS Color Adjust 1 §3): no effect, swb has no forced colors.
    ForcedColorAdjust {
        Auto = "auto",
        None = "none",
        PreserveParentColor = "preserve-parent-color",
    }
    default Auto
}

keyword_enum! {
    /// `mask-type` (CSS Masking 1 §8.4,
    /// <https://www.w3.org/TR/css-masking-1/#the-mask-type>): what of an SVG `<mask>` element
    /// is the mask, for `mask-mode: match-source`.
    MaskType {
        Luminance = "luminance",
        Alpha = "alpha",
    }
    default Luminance
}

keyword_enum! {
    /// `color-interpolation-filters` (Filter Effects 1 §10,
    /// <https://drafts.fxtf.org/filter-effects-1/#propdef-color-interpolation-filters>):
    /// the color space of a filter primitive.
    ColorInterpolationFilters {
        LinearRgb = "linearrgb",
        Srgb = "srgb",
        Auto = "auto",
    }
    default LinearRgb
}

keyword_enum! {
    /// `transform-box` (CSS Transforms 1 §8,
    /// <https://drafts.csswg.org/css-transforms-1/#transform-box>): the reference box of the
    /// transform of an element inside inline SVG. The other boxes of an element without a CSS
    /// box are its two bounding boxes.
    TransformBox {
        ContentBox = "content-box",
        BorderBox = "border-box",
        FillBox = "fill-box",
        StrokeBox = "stroke-box",
        ViewBox = "view-box",
    }
    default ViewBox
}

keyword_enum! {
    /// The quote keywords of `content` (CSS Generated Content 3 §3.2,
    /// <https://drafts.csswg.org/css-content-3/#quote-values>).
    QuoteKind {
        Open = "open-quote",
        Close = "close-quote",
        NoOpen = "no-open-quote",
        NoClose = "no-close-quote",
    }
    default Open
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_and_print() {
        assert_eq!(
            Display::from_ident("INLINE-block"),
            Some(Display::InlineBlock)
        );
        assert_eq!(Display::InlineBlock.as_str(), "inline-block");
        assert_eq!(Float::from_ident("inline-start"), Some(Float::Left));
        assert_eq!(Overflow::from_ident("overlay"), Some(Overflow::Auto));
        assert_eq!(Display::from_ident("bogus"), None);
        assert_eq!(Display::default(), Display::Inline);
    }

    #[test]
    fn blockify() {
        assert_eq!(Display::Inline.blockify(), Display::Block);
        assert_eq!(Display::InlineFlex.blockify(), Display::Flex);
        assert_eq!(Display::TableCell.blockify(), Display::Block);
        assert_eq!(Display::ListItem.blockify(), Display::ListItem);
    }
}
