//! The computed style of an element: one value per supported longhand
//! property.

use std::sync::{Arc, LazyLock};

use swb_dom::NodeId;

use crate::custom::CustomProperties;

use crate::font_settings::{FontFeatureSettings, FontVariationSettings};

use crate::animation::properties::AnimationStyle;
use crate::animation::transition_properties::TransitionStyle;
use crate::counter_style::ListStyleType;
use crate::properties::inert::InertStyle;
use crate::properties::rare::{self, RareInherited, RareStyle};
use crate::properties::set::LonghandSet;
use crate::properties::svg_geometry::SvgGeometry;
use crate::properties::tab_size::TabSize;
use crate::values::{
    Alignment, Appearance, AspectRatio, BackgroundAttachment, BackgroundBox,
    BackgroundRepeatKeyword, BackgroundSize, BorderCollapse, BorderStyle, BoxSizing, CaptionSide,
    Clear, ClipPath, Color, ColorId, CompositeOperator, Contain, ContainIntrinsic, ContainerName,
    ContainerType, Content, ContentVisibility, CornerRadius, CounterList, Cursor, Direction,
    Display, DominantBaseline, EmptyCells, FieldSizing, FillRule, Filter, FlexBasis, FlexDirection,
    FlexWrap, Float, FontFamily, FontSizeOrigin, FontStyle, FontVariantCaps, Gap, GenericFamily,
    GridAutoFlow, GridLine, GridTemplateAreas, Hyphens, Image, ImageRendering, Interactivity,
    LengthContext, LengthPercentage, LengthPercentageOrAuto, LineHeight, ListStylePosition,
    MaskClip, MaskImage, MaskMode, MaxSize, MixBlendMode, ObjectFit, OutlineStyle, Overflow,
    OverflowWrap, Overlay, PointerEvents, Position, PositionComponent, Resize, Rgba,
    ScrollbarWidth, ShapeRendering, Size, StrokeLinecap, StrokeLinejoin, SvgPaint, TableLayout,
    TextAlign, TextAnchor, TextDecorationLine, TextDecorationStyle, TextOverflow, TextTransform,
    TextWrapStyle, TrackBreadth, TrackList, TrackSize, UnicodeBidi, UserSelect, VectorEffect,
    VerticalAlign, Visibility, WhiteSpace, WordBreak, ZIndex,
};
use crate::values::{
    BackfaceVisibility, BoxOrient, BoxShadow, ClipRect, CornerShape, FontSmoothing,
    FontVariantLigatures, FontVariantNumeric, InterpolateSize, Isolation, LegacyBox, LineBreak,
    OverflowAnchor, OverscrollBehavior, Rotate, Scale, TextRendering, TextShadow, TextSizeAdjust,
    TransformFunction, TransformOrigin, TransformStyle, Translate,
};

/// What a style with values of the effects of scripts is without them
/// (`Element.animate()`, ADR 0076).
#[derive(Clone, Debug)]
pub struct Unscripted {
    /// The style without the effects, before its fix-ups.
    pub(crate) style: Arc<ComputedStyle>,
    /// The longhands that the effects drive.
    pub(crate) longhands: LonghandSet,
    /// The custom properties that they drive, sorted.
    pub(crate) custom: Vec<Arc<str>>,
}

impl PartialEq for Unscripted {
    fn eq(&self, other: &Self) -> bool {
        self.longhands == other.longhands
            && self.custom == other.custom
            && (Arc::ptr_eq(&self.style, &other.style) || self.style == other.style)
    }
}

/// The computed values of all supported properties for one element (or
/// pseudo-element).
///
/// Lengths are in CSS px. Percentages are kept where layout resolves them.
/// Each field is the CSS property of the same name (with `_` for `-`),
/// unless its documentation says otherwise.
#[derive(Clone, Debug, PartialEq)]
pub struct ComputedStyle {
    // ----- Inherited properties -----
    pub color: Rgba,
    /// The `color` as `getComputedStyle` shows it when it came from a
    /// `color-mix()` (float coordinates, not 8-bit); inherited with `color`.
    pub color_exact: Option<ColorId>,
    /// `color-scheme`: `None` for `normal`, else the words of the value. See
    /// [`crate::used_color_scheme`].
    pub color_scheme: Option<Arc<str>>,
    pub font_family: Arc<[FontFamily]>,
    pub font_size: f32,
    /// How `font_size` was derived (not a CSS property). Inherited with
    /// `font-size`. It implements Chromium's monospace font size quirk:
    /// when the family changes between the single generic `monospace` and
    /// anything else, a keyword-derived size is recomputed for the default
    /// fixed font size (13px instead of 16px). See
    /// `crate::cascade::adjust_font_size_for_family`.
    pub font_size_origin: FontSizeOrigin,
    pub font_weight: f32,
    pub font_style: FontStyle,
    pub font_stretch: f32,
    pub font_variant_caps: FontVariantCaps,
    /// `font-variant-ligatures`.
    pub font_variant_ligatures: FontVariantLigatures,
    /// `font-variant-numeric`.
    pub font_variant_numeric: FontVariantNumeric,
    /// `accent-color`; `None` is `auto`.
    pub accent_color: Option<Color>,
    /// `-webkit-tap-highlight-color` (no effect).
    pub tap_highlight_color: Color,
    /// `text-size-adjust` (no effect).
    pub text_size_adjust: TextSizeAdjust,
    /// `-webkit-font-smoothing`. Read it with [`ComputedStyle::used_font_smoothing`].
    pub font_smoothing: FontSmoothing,
    /// `line-break`.
    pub line_break: LineBreak,
    /// `overflow-anchor` (no effect).
    pub overflow_anchor: OverflowAnchor,
    /// `overscroll-behavior-x` (no effect).
    pub overscroll_behavior_x: OverscrollBehavior,
    /// `overscroll-behavior-y` (no effect).
    pub overscroll_behavior_y: OverscrollBehavior,
    /// `overscroll-behavior-inline` (no effect).
    pub overscroll_behavior_inline: OverscrollBehavior,
    /// `overscroll-behavior-block` (no effect).
    pub overscroll_behavior_block: OverscrollBehavior,
    /// `-webkit-line-clamp`: the number of lines, `None` for `none`.
    pub line_clamp: Option<i32>,
    /// `-webkit-box-orient`.
    pub box_orient: BoxOrient,
    /// `font-variation-settings`: sorted by tag (see `font_settings`).
    pub font_variation_settings: FontVariationSettings,
    /// `font-feature-settings`: sorted by tag.
    pub font_feature_settings: FontFeatureSettings,
    pub line_height: LineHeight,
    pub text_align: TextAlign,
    pub text_indent: LengthPercentage,
    pub text_transform: TextTransform,
    pub white_space: WhiteSpace,
    /// `text-wrap-style`.
    pub text_wrap_style: TextWrapStyle,
    /// `-webkit-text-stroke-width` in px.
    pub text_stroke_width: f32,
    /// `-webkit-text-stroke-color`.
    pub text_stroke_color: Color,
    /// `-webkit-text-fill-color`.
    pub text_fill_color: Color,
    /// `text-shadow`; empty for `none`.
    pub text_shadow: Arc<[TextShadow]>,
    pub letter_spacing: f32,
    pub word_spacing: f32,
    pub word_break: WordBreak,
    pub overflow_wrap: OverflowWrap,
    pub hyphens: Hyphens,
    pub tab_size: TabSize,
    pub visibility: Visibility,
    pub list_style_type: ListStyleType,
    pub list_style_position: ListStylePosition,
    pub list_style_image: Option<Image>,
    pub cursor: Cursor,
    pub direction: Direction,
    pub border_collapse: BorderCollapse,
    /// The horizontal part of `border-spacing`.
    pub border_spacing_horizontal: f32,
    /// The vertical part of `border-spacing`.
    pub border_spacing_vertical: f32,
    pub caption_side: CaptionSide,
    pub empty_cells: EmptyCells,
    pub pointer_events: PointerEvents,
    pub interactivity: Interactivity,
    /// `fill` (SVG). `currentColor` stays a keyword, as CSS Color 4 says,
    /// and is resolved by the element that paints.
    pub fill: SvgPaint,
    pub fill_rule: FillRule,
    /// `clip-rule` (SVG): the fill rule of the shapes in a `clipPath`.
    pub clip_rule: FillRule,
    /// `shape-rendering` (SVG).
    pub shape_rendering: ShapeRendering,
    /// `image-rendering`: how images and canvases scale.
    pub image_rendering: ImageRendering,
    /// `text-anchor` (SVG text).
    pub text_anchor: TextAnchor,
    /// `dominant-baseline` (SVG text).
    pub dominant_baseline: DominantBaseline,
    /// `clip-path`: `none` or a reference to a `clipPath` element.
    pub clip_path: ClipPath,
    /// `filter`: `none` or a list of filter functions (Filter Effects 1).
    pub filter: Filter,
    /// `backdrop-filter`: `none` or a list of filter functions (Filter
    /// Effects 2).
    pub backdrop_filter: Filter,
    /// `fill-opacity`, 0 to 1.
    pub fill_opacity: f32,
    /// `stroke` (SVG).
    pub stroke: SvgPaint,
    /// `stroke-width`; percentages refer to the normalized diagonal of the
    /// SVG viewport.
    pub stroke_width: LengthPercentage,
    pub stroke_linecap: StrokeLinecap,
    pub stroke_linejoin: StrokeLinejoin,
    pub stroke_miterlimit: f32,
    /// `stroke-dasharray`; empty for `none`.
    pub stroke_dasharray: Arc<[LengthPercentage]>,
    pub stroke_dashoffset: LengthPercentage,
    /// `stroke-opacity`, 0 to 1.
    pub stroke_opacity: f32,
    /// The custom properties (`--*`), `None` if there are none.
    pub custom_properties: Option<Arc<CustomProperties>>,
    /// The set values of the properties that swb keeps only for
    /// `getComputedStyle` (`crate::set_keywords`; inherited by the ones
    /// that inherit), `None` if there are none.
    pub set_keywords: Option<Arc<crate::SetKeywords>>,
    /// True if the element is inert (HTML "inert"): it gets no hit region, no
    /// focus and no `:hover`, and the user cannot select its text. Not a CSS
    /// property. It is inherited, also past `interactivity: auto`, and
    /// starts at an element with `interactivity: inert` (the attribute `inert`)
    /// or one that a transition or an animation shows although its
    /// `display` is `none` (ADR 0211). While a modal dialog blocks the
    /// document (ADR 0037 section 7) it starts at the root element and ends
    /// at the dialog.
    pub is_inert: bool,

    // ----- Non-inherited properties -----
    pub display: Display,
    /// The `display` value before blockification (not a CSS property).
    /// The static position of an absolutely positioned box depends on it
    /// (CSS Position 3 §4.1, Chromium's `IsOriginalDisplayInlineType`).
    pub original_display: Display,
    /// Whether `display` was `-webkit-box` or `-webkit-inline-box` (not a
    /// CSS property).
    pub legacy_box: LegacyBox,
    pub position: Position,
    pub float: Float,
    pub clear: Clear,
    pub top: LengthPercentageOrAuto,
    pub right: LengthPercentageOrAuto,
    pub bottom: LengthPercentageOrAuto,
    pub left: LengthPercentageOrAuto,
    pub z_index: ZIndex,
    /// True if the element is a flex or grid item (a child of a flex or
    /// grid container's box). `z-index` applies to such an item although
    /// it is not positioned (CSS Flexbox 1 §4.3, CSS Grid 2 §6.4; measured
    /// in Chromium 148, `tools/probes/svg-symbol.json`, cases `grid-item-*`
    /// and `flex-item-*`). Not a CSS property.
    pub flex_or_grid_item: bool,
    /// True if a non-inherited property of the element takes the parent's
    /// value through a CSS-wide keyword (`inherit`). Not a CSS property
    /// and not inherited: a transition of such a property can follow a
    /// transitioning parent, so the element keeps a parent style for it
    /// (`TransitionStyle::may_transition_inherited`).
    pub inherits_reset: bool,
    /// The transform functions in order; empty for `none`.
    pub transform: Arc<[TransformFunction]>,
    pub transform_origin: TransformOrigin,
    /// `translate`; `None` for `none`. The individual transform properties
    /// apply before `transform`, in the order translate, rotate, scale.
    pub translate: Option<Translate>,
    /// `rotate`; `None` for `none`.
    pub rotate: Option<Rotate>,
    /// `scale`; `None` for `none`.
    pub scale: Option<Scale>,
    /// `isolation`.
    pub isolation: Isolation,
    /// `interpolate-size` (inherited; parsed and inherited only).
    pub interpolate_size: InterpolateSize,
    /// `box-shadow`; empty for `none`.
    pub box_shadow: Arc<[BoxShadow]>,
    /// `corner-top-left-shape`.
    pub corner_top_left_shape: CornerShape,
    /// `corner-top-right-shape`.
    pub corner_top_right_shape: CornerShape,
    /// `corner-bottom-right-shape`.
    pub corner_bottom_right_shape: CornerShape,
    /// `corner-bottom-left-shape`.
    pub corner_bottom_left_shape: CornerShape,
    /// `None` for `auto`.
    pub clip: Option<ClipRect>,
    pub width: Size,
    pub height: Size,
    pub min_width: Size,
    pub min_height: Size,
    pub max_width: MaxSize,
    pub max_height: MaxSize,
    pub box_sizing: BoxSizing,
    pub aspect_ratio: AspectRatio,
    pub margin_top: LengthPercentageOrAuto,
    pub margin_right: LengthPercentageOrAuto,
    pub margin_bottom: LengthPercentageOrAuto,
    pub margin_left: LengthPercentageOrAuto,
    pub padding_top: LengthPercentage,
    pub padding_right: LengthPercentage,
    pub padding_bottom: LengthPercentage,
    pub padding_left: LengthPercentage,
    pub border_top_width: f32,
    pub border_right_width: f32,
    pub border_bottom_width: f32,
    pub border_left_width: f32,
    pub border_top_style: BorderStyle,
    pub border_right_style: BorderStyle,
    pub border_bottom_style: BorderStyle,
    pub border_left_style: BorderStyle,
    pub border_top_color: Color,
    pub border_right_color: Color,
    pub border_bottom_color: Color,
    pub border_left_color: Color,
    pub border_top_left_radius: CornerRadius,
    pub border_top_right_radius: CornerRadius,
    pub border_bottom_right_radius: CornerRadius,
    pub border_bottom_left_radius: CornerRadius,
    pub outline_width: f32,
    pub outline_style: OutlineStyle,
    pub outline_color: Color,
    pub outline_offset: f32,
    pub background_color: Color,
    pub background_image: Arc<[Option<Image>]>,
    pub background_position_x: Arc<[PositionComponent]>,
    pub background_position_y: Arc<[PositionComponent]>,
    pub background_size: Arc<[BackgroundSize]>,
    pub background_repeat: Arc<[(BackgroundRepeatKeyword, BackgroundRepeatKeyword)]>,
    pub background_origin: Arc<[BackgroundBox]>,
    pub background_clip: Arc<[BackgroundBox]>,
    pub background_attachment: Arc<[BackgroundAttachment]>,
    pub mask_image: Arc<[MaskImage]>,
    pub mask_mode: Arc<[MaskMode]>,
    /// `-webkit-mask-position-x` (`mask-position` is a shorthand, as in
    /// Chromium).
    pub mask_position_x: Arc<[PositionComponent]>,
    /// `-webkit-mask-position-y`.
    pub mask_position_y: Arc<[PositionComponent]>,
    pub mask_size: Arc<[BackgroundSize]>,
    pub mask_repeat: Arc<[(BackgroundRepeatKeyword, BackgroundRepeatKeyword)]>,
    pub mask_origin: Arc<[BackgroundBox]>,
    pub mask_clip: Arc<[MaskClip]>,
    pub mask_composite: Arc<[CompositeOperator]>,
    pub overflow_x: Overflow,
    pub overflow_y: Overflow,
    pub text_overflow: TextOverflow,
    pub opacity: f32,
    pub vertical_align: VerticalAlign,
    pub text_decoration_line: TextDecorationLine,
    pub text_decoration_color: Color,
    pub text_decoration_style: TextDecorationStyle,
    pub flex_direction: FlexDirection,
    pub flex_wrap: FlexWrap,
    pub flex_grow: f32,
    pub flex_shrink: f32,
    pub flex_basis: FlexBasis,
    pub order: i32,
    pub justify_content: Alignment,
    pub align_items: Alignment,
    pub align_self: Alignment,
    pub align_content: Alignment,
    pub row_gap: Gap,
    pub column_gap: Gap,
    /// `column-width` in px; `None` for `auto`.
    pub column_width: Option<f32>,
    /// `column-count`; `None` for `auto`.
    pub column_count: Option<u32>,
    /// `justify-items`. `legacy` computes to `normal` and `legacy center`
    /// to `center` (the inheritance of `legacy` is not supported).
    pub justify_items: Alignment,
    pub justify_self: Alignment,
    pub grid_template_columns: TrackList,
    pub grid_template_rows: TrackList,
    /// `grid-template-areas`; `None` for `none`.
    pub grid_template_areas: Option<Arc<GridTemplateAreas>>,
    pub grid_auto_columns: Arc<[TrackSize]>,
    pub grid_auto_rows: Arc<[TrackSize]>,
    pub grid_auto_flow: GridAutoFlow,
    pub grid_row_start: GridLine,
    pub grid_row_end: GridLine,
    pub grid_column_start: GridLine,
    pub grid_column_end: GridLine,
    pub table_layout: TableLayout,
    pub content: Content,
    pub counter_reset: CounterList,
    pub counter_increment: CounterList,
    pub counter_set: CounterList,
    pub contain: Contain,
    /// `container-type` (not inherited; ADR 0038).
    pub container_type: ContainerType,
    pub field_sizing: FieldSizing,
    /// `appearance`: `none` removes the native look of form controls.
    pub appearance: Appearance,
    pub content_visibility: ContentVisibility,
    /// `container-name` (not inherited).
    pub container_name: ContainerName,
    /// `contain-intrinsic-width`.
    pub contain_intrinsic_width: ContainIntrinsic,
    /// `contain-intrinsic-height`.
    pub contain_intrinsic_height: ContainIntrinsic,
    pub object_fit: ObjectFit,
    /// `mix-blend-mode` (not inherited): the element and its descendants
    /// are a stacking context and blend with what is painted below.
    pub mix_blend_mode: MixBlendMode,
    /// `vector-effect` (SVG, not inherited).
    pub vector_effect: VectorEffect,
    /// `resize` (not inherited): a box with a value other than `none` that
    /// is a scroll container (`overflow` other than `visible` and `clip`)
    /// or a text area shows a resize handle (`paint/src/scroll_indicator.rs`).
    pub resize: Resize,
    /// `scrollbar-width` (not inherited).
    pub scrollbar_width: ScrollbarWidth,
    /// `overlay` (not inherited).
    pub overlay: Overlay,
    /// `object-position`: x and y.
    pub object_position: [PositionComponent; 2],
    pub user_select: UserSelect,
    pub unicode_bidi: UnicodeBidi,
    /// The properties that have no effect on layout or paint (`transition`
    /// and its longhands, `will-change`, `touch-action`, `perspective`,
    /// `perspective-origin`; `properties/inert.rs`). `None` while all are
    /// initial, so an element that sets none pays one pointer.
    pub inert: Option<Arc<InertStyle>>,
    /// The not inherited properties that few elements set (`None`: all
    /// initial). Read it with [`ComputedStyle::rare`].
    pub(crate) rare: Option<Arc<RareStyle>>,
    /// The inherited properties that few elements set (`None`: all initial).
    /// Read it with [`ComputedStyle::rare_inherited`].
    pub(crate) rare_inherited: Option<Arc<RareInherited>>,
    /// The geometry properties of SVG elements (`None`: all initial). Read it with
    /// [`ComputedStyle::svg_geometry`].
    pub(crate) svg_geometry: Option<Arc<SvgGeometry>>,
    /// The `animation-*` properties (`animation/properties.rs`). `None`
    /// while all are initial, so an element without animations pays one
    /// pointer.
    pub animations: Option<Arc<AnimationStyle>>,
    /// The `transition-*` properties (`animation/transition_properties.rs`).
    /// `None` while all are initial.
    pub transitions: Option<Arc<TransitionStyle>>,
    /// True for the `::details-content` box of a closed `details`. Not a
    /// CSS property: it stands for Chromium's `content-visibility: hidden`
    /// on that box. The box has size, layout, paint and style
    /// containment, and its contents are laid out but not rendered (not
    /// painted, hit tested or selected, and not part of the scrollable
    /// overflow of the boxes around).
    pub contents_hidden: bool,
    /// The style without the effects of scripts, if some of them have a
    /// value now. Not a CSS property and not inherited: the before-change
    /// style of the transitions (ADR 0076).
    pub unscripted: Option<Arc<Unscripted>>,
}

static INITIAL: LazyLock<Arc<ComputedStyle>> =
    LazyLock::new(|| Arc::new(ComputedStyle::new_initial()));

impl ComputedStyle {
    /// The style with every property at its initial value (shared).
    pub fn initial() -> Arc<ComputedStyle> {
        Arc::clone(&INITIAL)
    }

    /// The initial style of a document whose root has the dark used color
    /// scheme: the text is white.
    pub(crate) fn initial_dark() -> Arc<ComputedStyle> {
        Arc::new(ComputedStyle {
            color: Rgba::WHITE,
            ..ComputedStyle::new_initial()
        })
    }

    /// Gives the references of the style to SVG elements that have no tree yet, those that
    /// the element itself declares, the tree `tree` ([`TreeReference`]).
    pub(crate) fn enter_tree(&mut self, tree: NodeId) {
        for paint in [&mut self.fill, &mut self.stroke] {
            if let SvgPaint::Url { url, .. } = paint {
                url.enter(tree);
            }
        }
        if let ClipPath::Url(url) = &mut self.clip_path {
            url.enter(tree);
        }
        self.filter.enter_tree(tree);
        self.backdrop_filter.enter_tree(tree);
        let inherited = self.rare_inherited();
        if (inherited.markers().into_iter().flatten()).any(|m| !m.has_tree()) {
            rare::update(&mut self.rare_inherited, |r| {
                let markers = [&mut r.marker_start, &mut r.marker_mid, &mut r.marker_end];
                for marker in markers.into_iter().flatten() {
                    marker.enter(tree);
                }
            });
        }
        let new = |layer: &MaskImage| matches!(layer, MaskImage::Reference(m) if !m.has_tree());
        if self.mask_image.iter().any(new) {
            for layer in Arc::make_mut(&mut self.mask_image) {
                if let MaskImage::Reference(mask) = layer {
                    mask.enter(tree);
                }
            }
        }
    }

    /// True if the style refers to SVG elements: it depends on the tree of the element.
    pub(crate) fn has_references(&self) -> bool {
        let paint = |paint: &SvgPaint| matches!(paint, SvgPaint::Url { .. });
        paint(&self.fill)
            || paint(&self.stroke)
            || matches!(self.clip_path, ClipPath::Url(_))
            || self.filter.references().next().is_some()
            || self.backdrop_filter.references().next().is_some()
            || (self.mask_image.iter()).any(|layer| matches!(layer, MaskImage::Reference(_)))
            || self.rare_inherited().markers().iter().any(Option::is_some)
    }

    /// True if `z-index` applies to the element: it is positioned, or it is
    /// a flex or grid item (CSS Positioned Layout 3, `z-index`).
    pub fn z_index_applies(&self) -> bool {
        self.position != Position::Static || self.flex_or_grid_item
    }

    #[allow(clippy::too_many_lines)] // One line per property.
    fn new_initial() -> Self {
        let medium_border = 3.0;
        ComputedStyle {
            color: Rgba::BLACK,
            color_exact: None,
            color_scheme: None,
            font_family: Arc::from([FontFamily::Generic(GenericFamily::Serif)]),
            font_size: 16.0,
            font_size_origin: FontSizeOrigin::default(),
            font_weight: 400.0,
            font_style: FontStyle::Normal,
            font_stretch: 100.0,
            font_variant_caps: FontVariantCaps::Normal,
            font_variant_ligatures: FontVariantLigatures::default(),
            font_variant_numeric: FontVariantNumeric::default(),
            accent_color: None,
            tap_highlight_color: Color::Rgba(Rgba::new(0, 0, 0, 46)),
            text_size_adjust: TextSizeAdjust::Auto,
            font_smoothing: FontSmoothing::Auto,
            line_break: LineBreak::Auto,
            overflow_anchor: OverflowAnchor::Auto,
            overscroll_behavior_x: OverscrollBehavior::Auto,
            overscroll_behavior_y: OverscrollBehavior::Auto,
            overscroll_behavior_inline: OverscrollBehavior::Auto,
            overscroll_behavior_block: OverscrollBehavior::Auto,
            line_clamp: None,
            box_orient: BoxOrient::Horizontal,
            font_variation_settings: Arc::from([]),
            font_feature_settings: Arc::from([]),
            line_height: LineHeight::Normal,
            text_align: TextAlign::Start,
            text_indent: LengthPercentage::ZERO,
            text_transform: TextTransform::None,
            white_space: WhiteSpace::Normal,
            text_wrap_style: TextWrapStyle::Auto,
            text_stroke_width: 0.0,
            text_stroke_color: Color::CurrentColor,
            text_fill_color: Color::CurrentColor,
            text_shadow: Arc::from([]),
            letter_spacing: 0.0,
            word_spacing: 0.0,
            word_break: WordBreak::Normal,
            overflow_wrap: OverflowWrap::Normal,
            hyphens: Hyphens::Manual,
            tab_size: TabSize::EIGHT,
            visibility: Visibility::Visible,
            list_style_type: ListStyleType::Disc,
            list_style_position: ListStylePosition::Outside,
            list_style_image: None,
            cursor: Cursor::Auto,
            direction: Direction::Ltr,
            border_collapse: BorderCollapse::Separate,
            border_spacing_horizontal: 0.0,
            border_spacing_vertical: 0.0,
            caption_side: CaptionSide::Top,
            empty_cells: EmptyCells::Show,
            pointer_events: PointerEvents::Auto,
            interactivity: Interactivity::Auto,
            fill: SvgPaint::BLACK,
            fill_rule: FillRule::NonZero,
            clip_rule: FillRule::NonZero,
            shape_rendering: ShapeRendering::Auto,
            image_rendering: ImageRendering::Auto,
            text_anchor: TextAnchor::Start,
            dominant_baseline: DominantBaseline::Auto,
            clip_path: ClipPath::None,
            filter: Filter::NONE,
            backdrop_filter: Filter::NONE,
            fill_opacity: 1.0,
            stroke: SvgPaint::None,
            stroke_width: LengthPercentage::Px(1.0),
            stroke_linecap: StrokeLinecap::Butt,
            stroke_linejoin: StrokeLinejoin::Miter,
            stroke_miterlimit: 4.0,
            stroke_dasharray: Arc::from([]),
            stroke_dashoffset: LengthPercentage::ZERO,
            stroke_opacity: 1.0,
            custom_properties: None,
            set_keywords: None,
            is_inert: false,

            display: Display::Inline,
            original_display: Display::Inline,
            legacy_box: LegacyBox::None,
            position: Position::Static,
            float: Float::None,
            clear: Clear::None,
            top: LengthPercentageOrAuto::Auto,
            right: LengthPercentageOrAuto::Auto,
            bottom: LengthPercentageOrAuto::Auto,
            left: LengthPercentageOrAuto::Auto,
            z_index: ZIndex::Auto,
            flex_or_grid_item: false,
            transform: Arc::from([]),
            transform_origin: TransformOrigin::default(),
            translate: None,
            rotate: None,
            scale: None,
            isolation: Isolation::Auto,
            interpolate_size: InterpolateSize::NumericOnly,
            box_shadow: Arc::from([]),
            corner_top_left_shape: CornerShape::ROUND,
            corner_top_right_shape: CornerShape::ROUND,
            corner_bottom_right_shape: CornerShape::ROUND,
            corner_bottom_left_shape: CornerShape::ROUND,
            clip: None,
            width: Size::Auto,
            height: Size::Auto,
            min_width: Size::Auto,
            min_height: Size::Auto,
            max_width: MaxSize::None,
            max_height: MaxSize::None,
            box_sizing: BoxSizing::ContentBox,
            aspect_ratio: AspectRatio::AUTO,
            margin_top: LengthPercentageOrAuto::ZERO,
            margin_right: LengthPercentageOrAuto::ZERO,
            margin_bottom: LengthPercentageOrAuto::ZERO,
            margin_left: LengthPercentageOrAuto::ZERO,
            padding_top: LengthPercentage::ZERO,
            padding_right: LengthPercentage::ZERO,
            padding_bottom: LengthPercentage::ZERO,
            padding_left: LengthPercentage::ZERO,
            border_top_width: medium_border,
            border_right_width: medium_border,
            border_bottom_width: medium_border,
            border_left_width: medium_border,
            border_top_style: BorderStyle::None,
            border_right_style: BorderStyle::None,
            border_bottom_style: BorderStyle::None,
            border_left_style: BorderStyle::None,
            border_top_color: Color::CurrentColor,
            border_right_color: Color::CurrentColor,
            border_bottom_color: Color::CurrentColor,
            border_left_color: Color::CurrentColor,
            border_top_left_radius: CornerRadius::default(),
            border_top_right_radius: CornerRadius::default(),
            border_bottom_right_radius: CornerRadius::default(),
            border_bottom_left_radius: CornerRadius::default(),
            outline_width: medium_border,
            outline_style: OutlineStyle::None,
            outline_color: Color::CurrentColor,
            outline_offset: 0.0,
            background_color: Color::TRANSPARENT,
            background_image: Arc::from([None]),
            background_position_x: Arc::from([PositionComponent::default()]),
            background_position_y: Arc::from([PositionComponent::default()]),
            background_size: Arc::from([BackgroundSize::Auto]),
            background_repeat: Arc::from([(
                BackgroundRepeatKeyword::Repeat,
                BackgroundRepeatKeyword::Repeat,
            )]),
            background_origin: Arc::from([BackgroundBox::PaddingBox]),
            background_clip: Arc::from([BackgroundBox::BorderBox]),
            background_attachment: Arc::from([BackgroundAttachment::Scroll]),
            mask_image: Arc::from([MaskImage::None]),
            mask_mode: Arc::from([MaskMode::MatchSource]),
            mask_position_x: Arc::from([PositionComponent::default()]),
            mask_position_y: Arc::from([PositionComponent::default()]),
            mask_size: Arc::from([BackgroundSize::Auto]),
            mask_repeat: Arc::from([(
                BackgroundRepeatKeyword::Repeat,
                BackgroundRepeatKeyword::Repeat,
            )]),
            mask_origin: Arc::from([BackgroundBox::BorderBox]),
            mask_clip: Arc::from([MaskClip::BorderBox]),
            mask_composite: Arc::from([CompositeOperator::SourceOver]),
            overflow_x: Overflow::Visible,
            overflow_y: Overflow::Visible,
            text_overflow: TextOverflow::Clip,
            opacity: 1.0,
            vertical_align: VerticalAlign::default(),
            text_decoration_line: TextDecorationLine::empty(),
            text_decoration_color: Color::CurrentColor,
            text_decoration_style: TextDecorationStyle::Solid,
            flex_direction: FlexDirection::Row,
            flex_wrap: FlexWrap::Nowrap,
            flex_grow: 0.0,
            flex_shrink: 1.0,
            flex_basis: FlexBasis::default(),
            order: 0,
            justify_content: Alignment::Normal,
            align_items: Alignment::Normal,
            align_self: Alignment::Auto,
            align_content: Alignment::Normal,
            row_gap: Gap::Normal,
            column_gap: Gap::Normal,
            column_width: None,
            column_count: None,
            justify_items: Alignment::Normal,
            justify_self: Alignment::Auto,
            grid_template_columns: TrackList::default(),
            grid_template_rows: TrackList::default(),
            grid_template_areas: None,
            grid_auto_columns: Arc::from([TrackSize::Breadth(TrackBreadth::Auto)]),
            grid_auto_rows: Arc::from([TrackSize::Breadth(TrackBreadth::Auto)]),
            grid_auto_flow: GridAutoFlow::default(),
            grid_row_start: GridLine::Auto,
            grid_row_end: GridLine::Auto,
            grid_column_start: GridLine::Auto,
            grid_column_end: GridLine::Auto,
            table_layout: TableLayout::Auto,
            content: Content::Normal,
            counter_reset: CounterList::default(),
            counter_increment: CounterList::default(),
            counter_set: CounterList::default(),
            contain: Contain::NONE,
            container_type: ContainerType::Normal,
            field_sizing: FieldSizing::Fixed,
            appearance: Appearance::None,
            content_visibility: ContentVisibility::Visible,
            container_name: None,
            contain_intrinsic_width: ContainIntrinsic::NONE,
            contain_intrinsic_height: ContainIntrinsic::NONE,
            object_fit: ObjectFit::Fill,
            mix_blend_mode: MixBlendMode::Normal,
            vector_effect: VectorEffect::None,
            resize: Resize::None,
            scrollbar_width: ScrollbarWidth::Auto,
            overlay: Overlay::None,
            object_position: [PositionComponent::CENTER, PositionComponent::CENTER],
            user_select: UserSelect::Auto,
            unicode_bidi: UnicodeBidi::Normal,
            inert: None,
            rare: None,
            rare_inherited: None,
            svg_geometry: None,
            animations: None,
            transitions: None,
            contents_hidden: false,
            inherits_reset: false,
            unscripted: None,
        }
    }

    /// A new style for a child of `parent`: inherited properties come from
    /// the parent, all others are initial.
    pub fn inherit_from(parent: &ComputedStyle) -> ComputedStyle {
        let mut style = (*INITIAL).as_ref().clone();
        style.copy_inherited_from(parent);
        style
    }

    /// The style of an anonymous box (generated by layout, not by an
    /// element) with the given parent: inherited properties from the
    /// parent, all others at their initial computed values. Unlike
    /// [`ComputedStyle::inherit_from`], border widths are zero, because the
    /// initial `border-style` is `none` (the cascade applies that rule for
    /// elements).
    pub fn anonymous_from(parent: &ComputedStyle) -> ComputedStyle {
        let mut style = Self::inherit_from(parent);
        style.border_top_width = 0.0;
        style.border_right_width = 0.0;
        style.border_bottom_width = 0.0;
        style.border_left_width = 0.0;
        style
    }

    /// Copies all inherited properties from `parent`.
    fn copy_inherited_from(&mut self, parent: &ComputedStyle) {
        for &id in crate::properties::LonghandId::ALL {
            if id.is_inherited() && !id.is_rare() {
                id.copy_value(parent, self);
            }
        }
        // The whole record at once: it holds only inherited properties.
        self.rare_inherited.clone_from(&parent.rare_inherited);
        self.custom_properties.clone_from(&parent.custom_properties);
        self.set_keywords = crate::SetKeywords::inherited(parent.set_keywords.as_ref());
        self.is_inert = parent.is_inert;
    }

    /// The computed values of the not inherited properties that few elements
    /// set.
    pub fn rare(&self) -> &RareStyle {
        rare::get(self.rare.as_ref())
    }

    /// The computed values of the inherited properties that few elements set.
    pub fn rare_inherited(&self) -> &RareInherited {
        rare::get(self.rare_inherited.as_ref())
    }

    /// The `-webkit-font-smoothing` that text has: with `text-rendering:
    /// geometricPrecision` it is not thickened (Chrome on macOS, measured).
    pub fn used_font_smoothing(&self) -> FontSmoothing {
        match self.rare_inherited().text_rendering {
            TextRendering::GeometricPrecision => FontSmoothing::Antialiased,
            _ => self.font_smoothing,
        }
    }

    /// The computed values of the geometry properties of SVG elements.
    pub fn svg_geometry(&self) -> &SvgGeometry {
        rare::get(self.svg_geometry.as_ref())
    }

    /// The used `caret-color`: the color of the caret of a text field or of
    /// editable content (`auto` is the `color` of the element).
    pub fn caret_color(&self) -> Rgba {
        let color = self.rare_inherited().caret_color;
        color.map_or(self.color, |c| c.resolve(self.color))
    }

    /// The used `scrollbar-color`: the thumb and the track; `None` for
    /// `auto`.
    pub fn scrollbar_colors(&self) -> Option<[Rgba; 2]> {
        let colors = self.rare_inherited().scrollbar_color?;
        Some(colors.map(|c| c.resolve(self.color)))
    }

    /// True if the user can select the element's text: `user-select` is not
    /// `none` and a modal dialog does not make the element inert (HTML
    /// "inert nodes": the user cannot select them).
    pub fn is_user_selectable(&self) -> bool {
        self.user_select != UserSelect::None && !self.is_inert
    }

    /// True if the box can be the target of a pointer event: `pointer-events`
    /// is not `none` and a modal dialog does not make the element inert.
    pub fn receives_pointer_events(&self) -> bool {
        self.pointer_events != PointerEvents::None && !self.is_inert
    }

    /// The border widths (top, right, bottom, left), for test assertions.
    #[cfg(test)]
    pub(crate) fn border_widths(&self) -> [f32; 4] {
        [
            self.border_top_width,
            self.border_right_width,
            self.border_bottom_width,
            self.border_left_width,
        ]
    }

    /// The used line height in CSS px at the page scale `scale`. `normal`
    /// uses `normal_line_height`, which the caller computes from font
    /// metrics. At a scale other than 1 the value is a whole number of
    /// 1/64 device px, as in Chromium (measured, probes `lh-x*`): a length
    /// `L` is round(L * scale * 64) / 64; a number `n` is
    /// floor(n * round(font-size * scale * 64) / 64 * 64) / 64. At scale 1
    /// the value is unrounded (backlog).
    pub fn used_line_height(&self, normal_line_height: f32, scale: f32) -> f32 {
        let Some(unrounded) = self.line_height.resolve(self.font_size) else {
            return normal_line_height;
        };
        let scale = crate::sane_scale(scale);
        if scale == 1.0 {
            return unrounded;
        }
        let (s, unit) = (f64::from(scale), 64.0_f64);
        // 1e-4 of a unit absorbs `f32` noise at exact values.
        let device = match self.line_height {
            LineHeight::Number(n) => {
                let fs = (f64::from(self.font_size) * s * unit + 0.5 + 1e-4).floor() / unit;
                (f64::from(n) * fs * unit + 1e-4).floor() / unit
            }
            _ => (f64::from(unrounded) * s * unit + 0.5 + 1e-4).floor() / unit,
        };
        crate::Length::clamp_px((device / s) as f32)
    }

    /// The computed line height in px, for `lh` and `rlh`: `normal` is
    /// [`LengthContext::normal_line_height`] of the font size (the style has
    /// no font metrics).
    pub fn line_height_px(&self) -> f32 {
        self.line_height
            .resolve(self.font_size)
            .unwrap_or_else(|| LengthContext::normal_line_height(self.font_size))
    }

    /// True if the box is a float.
    pub fn is_floating(&self) -> bool {
        self.float != Float::None
    }

    /// True if the box is absolutely positioned (`absolute` or `fixed`).
    pub fn is_absolutely_positioned(&self) -> bool {
        self.position.is_absolutely_positioned()
    }

    /// True if `mix-blend-mode` is not `normal`: the element is a stacking
    /// context and its group blends with the backdrop (CSS Compositing and
    /// Blending 1 §3.2, measured in Chromium 148).
    pub fn has_blend_mode(&self) -> bool {
        self.mix_blend_mode != MixBlendMode::Normal
    }

    /// True if the element is masked: a `mask-image` layer is not `none`
    /// (CSS Masking 1 §7.1). A masked element is a stacking context, as
    /// with `opacity` below 1; unlike in the specification of filters, it
    /// is not a containing block for positioned descendants (as in
    /// Chromium).
    pub fn has_mask(&self) -> bool {
        self.mask_image.iter().any(|i| *i != MaskImage::None)
    }

    /// True if `filter` is not `none`, whatever the functions are (also a
    /// `url()` and functions that change nothing). A filtered element is
    /// a stacking context and the containing block of its absolutely
    /// positioned and fixed descendants, like a transformed one, but not
    /// when it is an inline box (Filter Effects 1 §5, measured in
    /// Chromium 148).
    pub fn has_filter(&self) -> bool {
        !self.filter.is_none()
    }

    /// True if the element is a candidate in the query container lookup
    /// (ADR 0038): its `container-type` establishes a size container, or it
    /// has a `container-name` (a name alone matches `@container NAME`).
    pub fn is_query_container(&self) -> bool {
        self.size_container_axes().0 || self.container_name.is_some()
    }

    /// The axes (inline, block) that the element's `container-type` lets
    /// size queries and container units read: `inline-size` the inline
    /// axis, `size` both; `normal` and `scroll-state` none.
    pub fn size_container_axes(&self) -> (bool, bool) {
        match self.container_type {
            ContainerType::Size => (true, true),
            ContainerType::InlineSize => (true, false),
            ContainerType::Normal | ContainerType::ScrollState => (false, false),
        }
    }

    /// True if `container-name` lists `name` (case-sensitive).
    pub fn has_container_name(&self, name: &str) -> bool {
        self.container_name
            .as_ref()
            .is_some_and(|names| names.iter().any(|n| &**n == name))
    }

    /// True if size containment can apply to the element's box (CSS
    /// Containment 2 §3.1): it has a principal box that is not a
    /// non-atomic inline, a table (inner display `table`) or an internal
    /// table or ruby box. The container units skip containers without such
    /// a box, and their queries are unknown (measured in Chromium 148,
    /// `odd-container-boxes`, `units-odd-containers`).
    pub fn size_containment_applies(&self) -> bool {
        !matches!(
            self.display,
            Display::None
                | Display::Contents
                | Display::Inline
                | Display::Table
                | Display::InlineTable
                | Display::TableRowGroup
                | Display::TableHeaderGroup
                | Display::TableFooterGroup
                | Display::TableRow
                | Display::TableCell
                | Display::TableColumnGroup
                | Display::TableColumn
                | Display::TableCaption
        )
    }

    /// The effective size containment of the box: `contain: size` (also
    /// `strict`) or `container-type: size`, if it applies to the box
    /// ([`Self::size_containment_applies`]).
    pub fn has_size_containment(&self) -> bool {
        (self.contain.size || self.container_type == ContainerType::Size || self.skips_contents())
            && self.size_containment_applies()
    }

    /// True if the box skips its contents: `content-visibility: hidden`
    /// where containment applies, and the content of a closed `details`
    /// ([`ComputedStyle::contents_hidden`]). The contents are laid out when
    /// a script asks for their boxes, but not painted, hit, selected,
    /// focused or in `innerText` (CSS Containment 2 §4, measured in
    /// Chromium 148, `cv-hidden-*`). On a non-atomic inline box and on
    /// `display: contents` the value has no effect (measured, `cv-inline-*`
    /// and `cv-contents-*`). Every site that asks whether contents are
    /// skipped uses this method.
    pub fn skips_contents(&self) -> bool {
        self.contents_hidden
            || (self.content_visibility == ContentVisibility::Hidden
                && self.layout_containment_applies())
    }

    /// True if layout and paint containment can apply to the box (CSS
    /// Containment 2 §3.2, §3.3): not to non-atomic inline boxes and
    /// internal table or ruby boxes except table cells.
    pub fn layout_containment_applies(&self) -> bool {
        !matches!(
            self.display,
            Display::None
                | Display::Contents
                | Display::Inline
                | Display::TableRowGroup
                | Display::TableHeaderGroup
                | Display::TableFooterGroup
                | Display::TableRow
                | Display::TableColumnGroup
                | Display::TableColumn
                | Display::TableCaption
        )
    }

    /// The effective layout containment: `contain: layout` (also `content`
    /// and `strict`), or a `content-visibility` other than `visible`. The
    /// box is an independent formatting context, the containing block of
    /// absolutely positioned and fixed boxes, a stacking context and
    /// has no baseline (measured in Chromium 148, `ct-*`).
    pub fn has_layout_containment(&self) -> bool {
        (self.contain.layout
            || self.content_visibility != ContentVisibility::Visible
            || self.contents_hidden)
            && self.layout_containment_applies()
    }

    /// True if the box clips its content in the inline axis: `overflow-x`
    /// other than `visible`, or paint containment (the padding box).
    pub fn clips_x(&self) -> bool {
        self.overflow_x.clips() || self.has_paint_containment()
    }

    /// True if the box clips its content in the block axis (see
    /// [`ComputedStyle::clips_x`]).
    pub fn clips_y(&self) -> bool {
        self.overflow_y.clips() || self.has_paint_containment()
    }

    /// The effective paint containment: `contain: paint` (also `content`
    /// and `strict`), or a `content-visibility` other than `visible`. The
    /// box clips its content to its padding box and has the same effects
    /// as layout containment on formatting and positioning.
    pub fn has_paint_containment(&self) -> bool {
        (self.contain.paint
            || self.content_visibility != ContentVisibility::Visible
            || self.contents_hidden)
            && self.layout_containment_applies()
    }

    /// The effective inline-size containment (without size containment):
    /// `contain: inline-size` or `container-type: inline-size`, if it
    /// applies to the box. A box with size containment has both.
    pub fn has_inline_size_containment(&self) -> bool {
        self.has_size_containment()
            || ((self.contain.inline_size || self.container_type == ContainerType::InlineSize)
                && self.size_containment_applies())
    }

    /// True if `filter` or `backdrop-filter` is not `none`: the element is
    /// a stacking context and the containing block of its absolutely
    /// positioned and fixed descendants (unless it is an inline box or the
    /// root element).
    pub fn has_filter_effect(&self) -> bool {
        self.has_filter() || self.has_backdrop_filter()
    }

    /// True if the element is the containing block of its absolutely
    /// positioned and fixed descendants because of a filter: `filter` or
    /// `backdrop-filter` is not `none` ([`Self::has_filter_effect`]), or
    /// `will-change` names one of them (CSS Will Change 1 §3, measured in
    /// Chromium 148). The caller excludes inline boxes and the root
    /// element.
    pub fn is_filter_containing_block(&self) -> bool {
        self.has_filter_effect() || self.will_change_makes_containing_block()
    }

    /// True if `backdrop-filter` is not `none`, whatever the functions are.
    /// Such an element is a stacking context, the containing block of its
    /// absolutely positioned and fixed descendants (not when it is an
    /// inline box), and a backdrop root for its descendants (Filter
    /// Effects 2 §2, measured in Chromium 148).
    pub fn has_backdrop_filter(&self) -> bool {
        !self.backdrop_filter.is_none()
    }

    /// True if the element is a backdrop root (Filter Effects 2 §2,
    /// <https://drafts.fxtf.org/filter-effects-2/#BackdropRoot>): the
    /// `backdrop-filter` of a descendant sees only what is painted inside
    /// the element. Measured in Chromium 148: `opacity` below 1, a `filter`
    /// (any, also an identity or a missing `url()`), a mask, a `clip-path`
    /// shape, a `backdrop-filter`, and `will-change` with one of these
    /// properties, and a `mix-blend-mode` other than `normal`. The root
    /// element is the root of the page.
    pub fn is_backdrop_root(&self) -> bool {
        self.opacity < 1.0
            || self.has_blend_mode()
            || self.has_filter()
            || self.has_backdrop_filter()
            || self.has_mask()
            || !self.clip_path.is_none()
            || self.will_change_makes_stacking_context()
    }

    /// True if `will-change` names a property that makes a stacking
    /// context and a backdrop root: `opacity`, `filter`,
    /// `backdrop-filter`, a mask or `clip-path` (CSS Will Change 1 §3: a
    /// property that would make a stacking context does so in
    /// `will-change` too; measured for the backdrop root in Chromium 148).
    /// `will-change: transform` does neither in swb (inert).
    pub fn will_change_makes_stacking_context(&self) -> bool {
        InertStyle::will_change_effects(self).stacking_context
    }

    /// True if `will-change` names `filter` or `backdrop-filter`, which
    /// makes the element the containing block of its absolutely positioned
    /// and fixed descendants (CSS Will Change 1 §3; `opacity`, `clip-path`
    /// and masks do not, measured in Chromium 148).
    pub fn will_change_makes_containing_block(&self) -> bool {
        InertStyle::will_change_effects(self).containing_block
    }

    /// True if `transform`, `translate`, `rotate` or `scale` is not `none`
    /// (also an identity value: it still makes a stacking context and a
    /// containing block). Transforms do not apply to inline boxes (only to
    /// block-level and atomic boxes); layout and paint check that.
    #[inline]
    pub fn has_transform(&self) -> bool {
        !self.transform.is_empty()
            || self.translate.is_some()
            || self.rotate.is_some()
            || self.scale.is_some()
    }

    /// The `perspective` in px, if it is not `none`.
    #[inline]
    pub fn perspective(&self) -> Option<f32> {
        self.inert.as_deref().and_then(|i| i.perspective)
    }

    /// The `perspective-origin` in a border box of `width` x `height` px,
    /// from its top left corner.
    pub fn perspective_origin(&self, width: f32, height: f32) -> (f32, f32) {
        let origin = self
            .inert
            .as_deref()
            .and_then(|i| i.perspective_origin.as_ref());
        let at = |i: usize, size: f32| {
            origin.map_or(size / 2.0, |o| {
                let offset = o[i].offset.resolve(size);
                if o[i].from_end { size - offset } else { offset }
            })
        };
        (at(0, width), at(1, height))
    }

    /// True for `transform-style: preserve-3d` (the used value can be
    /// `flat`: `preserves_3d` of `swb-layout`).
    #[inline]
    pub fn has_preserve_3d(&self) -> bool {
        // Most styles have no record: no look at the initial one.
        self.rare
            .as_ref()
            .is_some_and(|r| r.transform_style == TransformStyle::Preserve3d)
    }

    /// True for `backface-visibility: hidden`.
    #[inline]
    pub fn hides_back(&self) -> bool {
        self.rare
            .as_ref()
            .is_some_and(|r| r.backface_visibility == BackfaceVisibility::Hidden)
    }

    /// True if a property of CSS Transforms makes the box the containing
    /// block of its absolutely positioned and fixed descendants and a
    /// stacking context: a transform, `perspective`, or `transform-style:
    /// preserve-3d` (CSS Transforms 2 §4 and §5; measured in Chromium 148,
    /// `backface-visibility` does neither).
    #[inline]
    pub fn is_transform_containing_block(&self) -> bool {
        self.has_transform()
            // Most styles have neither record.
            || ((self.inert.is_some() || self.rare.is_some())
                && (self.perspective().is_some() || self.has_preserve_3d()))
    }

    /// True if the transform needs a 4 x 4 matrix also without a
    /// `perspective` or a 3D context around the box. (A `rotate` around
    /// another axis does not: its projection is a 2D matrix.)
    pub fn has_3d_functions(&self) -> bool {
        self.transform_origin.z != 0.0 || self.transform.iter().any(TransformFunction::is_3d)
    }
}

#[cfg(test)]
mod text_tests {
    use super::*;

    /// Chrome 159 on macOS: the same pixels as with `antialiased`.
    #[test]
    fn precise_text_is_not_thickened() {
        let used = |rendering| {
            let mut style = ComputedStyle::new_initial();
            rare::update(&mut style.rare_inherited, |r| r.text_rendering = rendering);
            style.used_font_smoothing()
        };
        assert_eq!(used(TextRendering::Auto), FontSmoothing::Auto);
        assert_eq!(used(TextRendering::OptimizeLegibility), FontSmoothing::Auto);
        let precise = used(TextRendering::GeometricPrecision);
        assert_eq!(precise, FontSmoothing::Antialiased);
    }

    fn lh(font_size: f32, line_height: LineHeight) -> ComputedStyle {
        ComputedStyle {
            font_size,
            line_height,
            ..ComputedStyle::new_initial()
        }
    }

    /// Chromium 148 (probes `lh-x*` of `tools/probes/wikipedia-widths.json`):
    /// the height of a `div` of 41 lines, in CSS px with 2 decimals.
    #[test]
    fn line_height_in_layout_units_at_a_scale() {
        // (scale, font size, line height, 41 lines)
        let cases: [(f32, f32, LineHeight, f32); 16] = [
            (1.1, 11.2, LineHeight::Number(1.2), 550.36),
            (1.1, 14.4, LineHeight::Number(1.625), 959.19),
            (1.1, 16.0, LineHeight::Number(1.625), 1065.18),
            (1.1, 12.8, LineHeight::Px(20.0), 820.0),
            (1.1, 14.0, LineHeight::Px(22.4), 918.42),
            (1.1, 17.6, LineHeight::Px(1.5 * 17.6), 1082.66),
            (1.5, 11.2, LineHeight::Number(1.2), 550.94),
            (1.5, 14.4, LineHeight::Number(1.625), 958.8),
            (1.5, 14.0, LineHeight::Px(22.4), 918.23),
            (2.0, 14.4, LineHeight::Number(1.625), 959.02),
            (2.0, 17.6, LineHeight::Px(1.5 * 17.6), 1082.34),
            (2.0, 14.0, LineHeight::Px(22.4), 918.34),
            (0.8, 11.2, LineHeight::Number(1.2), 550.14),
            (0.8, 14.4, LineHeight::Number(1.625), 958.54),
            (0.8, 16.0, LineHeight::Number(1.625), 1065.04),
            (0.8, 14.0, LineHeight::Px(22.4), 918.5),
        ];
        for (scale, font_size, line_height, want) in cases {
            let got = lh(font_size, line_height).used_line_height(9.0, scale) * 41.0;
            assert!(
                (got - want).abs() < 0.006,
                "scale {scale} font {font_size} {line_height:?}: {got} against {want}"
            );
        }
    }

    #[test]
    fn line_height_is_unrounded_at_scale_one_and_normal_is_the_callers() {
        let style = lh(14.4, LineHeight::Number(1.625));
        assert_eq!(style.used_line_height(9.0, 1.0), 1.625 * 14.4);
        let normal = lh(14.4, LineHeight::Normal);
        assert_eq!(normal.used_line_height(17.0, 1.5), 17.0);
    }
}
