//! The list of supported longhand properties.
//!
//! The `longhands!` macro generates [`LonghandId`] with its name lookup,
//! the "inherited" flag and a function that copies the computed value
//! between two styles (used for inheritance and for `inherit`/`initial`).
//! It also generates [`LonghandValue`], the parsed (specified) value of a
//! declaration of each longhand.

use std::sync::Arc;

use super::border_image;
use super::clip_path::SpecifiedClipPath;
use super::decoration::{DecorationThickness, UnderlinePosition};
use super::effects::{SpecifiedShadows, SpecifiedTranslate};
use super::filter::SpecifiedFilter;
use super::mask::SpecifiedMaskImage;
use super::rare::{self, SnapType};
use super::specified::{
    SpecifiedBackgroundSize, SpecifiedContainIntrinsic, SpecifiedContent, SpecifiedFlexBasis,
    SpecifiedFontSize, SpecifiedFontWeight, SpecifiedLineHeight, SpecifiedPosition, SpecifiedSize,
    SpecifiedTextAlign, SpecifiedVerticalAlign,
};
use super::svg::BaselineShift;
use super::svg_geometry::PathValue;
use super::tab_size::TabSize;
use super::transform::{SpecifiedClip, SpecifiedTransform, SpecifiedTransformOrigin};
use crate::ComputedStyle;
use crate::animation::properties::{AnimationName, Composition, IterationCount, PlayState};
use crate::animation::timeline::TimelineAxis;
use crate::animation::timeline::values::{SpecifiedBound, SpecifiedInset, SpecifiedTimeline};
use crate::animation::transition_properties::TransitionName;
use crate::animation::{Easing, FillMode, PlaybackDirection, Time};
use crate::counter_style::ListStyleType;
use crate::font_settings::{FontFeatureSettings, FontVariationSettings};
use crate::parse::image::SpecifiedImage;
use crate::values::{
    Alignment, AlignmentBaseline, Appearance, AspectRatio, BackfaceVisibility,
    BackgroundAttachment, BackgroundBox, BackgroundRepeatKeyword, BorderCollapse,
    BorderImageRepeat, BorderImageSlice, BorderStyle, BoxOrient, BoxSizing, BreakBetween,
    BreakInside, CaptionSide, Clear, Color, ColorInterpolationFilters, ColumnFill, ColumnSpan,
    CompositeOperator, Contain, ContainerName, ContainerType, ContentVisibility, CornerShape,
    CounterList, Cursor, Direction, Display, DominantBaseline, EmptyCells, FieldSizing, FillRule,
    FlexDirection, FlexWrap, Float, FontFamily, FontKerning, FontOpticalSizing, FontSmoothing,
    FontStyle, FontVariantCaps, FontVariantLigatures, FontVariantNumeric, ForcedColorAdjust,
    GridAutoFlow, GridLine, GridTemplateAreas, Hyphens, ImageRendering, Interactivity,
    InterpolateSize, Isolation, LineBreak, ListStylePosition, MaskClip, MaskMode, MaskType,
    MixBlendMode, ObjectFit, OutlineStyle, Overflow, OverflowAnchor, OverflowWrap, Overlay,
    OverscrollBehavior, PaintOrder, PointerEvents, Position, PrintColorAdjust, Quotes, Resize,
    Rotate, Scale, ScrollBehavior, ScrollbarGutter, ScrollbarWidth, ShapeRendering, SnapAlign,
    SnapStop, SpaceCollapse, SpecifiedLengthPercentage as Lp, SpecifiedTrackList,
    SpecifiedTrackSize, StrokeLinecap, StrokeLinejoin, SvgPaint, TableLayout, TextAlignLast,
    TextAnchor, TextDecorationLine, TextDecorationSkipInk, TextDecorationStyle, TextJustify,
    TextOverflow, TextRendering, TextSizeAdjust, TextTransform, TextWrapStyle, TransformBox,
    TransformStyle, TreeReference, UnicodeBidi, UserSelect, VectorEffect, Visibility, WordBreak,
    ZIndex,
};

/// The computed value of one longhand alone ([`LonghandId::value_of`]):
/// the field or fields of [`ComputedStyle`] that hold it, shared.
#[derive(Clone)]
pub(crate) struct ComputedSlot(Arc<dyn std::any::Any + Send + Sync>);

impl ComputedSlot {
    /// True if both are the same object (so the same value).
    pub(crate) fn ptr_eq(&self, other: &ComputedSlot) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

impl std::fmt::Debug for ComputedSlot {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("ComputedSlot")
    }
}

macro_rules! longhands {
    ($($id:ident $name:literal $kind:ident $field:ident: $spec:ty;)+
     ;
     $($iid:ident $iname:literal: $ispec:ty;)+
     ;
     $($aid:ident $aname:literal: $aspec:ty;)+
     ;
     $($rid:ident $rname:literal $rkind:ident $rec:ident $rfield:ident: $rspec:ty;)+) => {
        /// A longhand property.
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
        pub(crate) enum LonghandId {
            $($id,)+
            $($iid,)+
            $($aid,)+
            $($rid),+
        }

        impl LonghandId {
            /// All longhands, in declaration order.
            pub(crate) const ALL: &'static [LonghandId] =
                &[$(LonghandId::$id,)+ $(LonghandId::$iid,)+ $(LonghandId::$aid,)+
                    $(LonghandId::$rid),+];

            /// The number of longhands.
            pub(crate) const COUNT: usize = Self::ALL.len();

            /// Looks up a longhand by its CSS name (already lowercase).
            pub(crate) fn from_name(name: &str) -> Option<Self> {
                match name {
                    $($name => Some(LonghandId::$id),)+
                    $($iname => Some(LonghandId::$iid),)+
                    $($aname => Some(LonghandId::$aid),)+
                    $($rname => Some(LonghandId::$rid),)+
                    _ => None,
                }
            }

            /// The CSS name.
            pub(crate) fn name(self) -> &'static str {
                match self {
                    $(LonghandId::$id => $name,)+
                    $(LonghandId::$iid => $iname,)+
                    $(LonghandId::$aid => $aname,)+
                    $(LonghandId::$rid => $rname),+
                }
            }

            /// True if the property is inherited by default.
            pub(crate) fn is_inherited(self) -> bool {
                match self {
                    $(LonghandId::$id => longhands!(@inherited $kind),)+
                    $(LonghandId::$iid => false,)+
                    $(LonghandId::$aid => false,)+
                    $(LonghandId::$rid => longhands!(@inherited $rkind)),+
                }
            }

            /// Copies this property's computed value from `from` to `to`.
            pub(crate) fn copy_value(self, from: &ComputedStyle, to: &mut ComputedStyle) {
                let white_space = to.white_space;
                match self {
                    $(LonghandId::$id => to.$field.clone_from(&from.$field),)+
                    $(LonghandId::$iid)|+ => super::inert::copy_value(self, from, to),
                    $(LonghandId::$aid)|+ => {
                        crate::animation::properties::copy_value(self, from, to);
                    }
                    $(LonghandId::$rid => {
                        if from.$rec.is_some() || to.$rec.is_some() {
                            let value = &rare::get(from.$rec.as_ref()).$rfield;
                            rare::update(&mut to.$rec, |r| r.$rfield.clone_from(value));
                        }
                    })+
                }
                // `white-space-collapse` and `text-wrap-mode` share one
                // computed field: each copies only its half.
                match self {
                    LonghandId::WhiteSpaceCollapse => {
                        to.white_space = white_space.with_collapse(from.white_space.collapse());
                    }
                    LonghandId::TextWrapMode => {
                        to.white_space = white_space.with_wrap(from.white_space.wraps());
                    }
                    _ => {}
                }
                if self == LonghandId::FontSize {
                    to.font_size_origin = from.font_size_origin;
                }
                if self == LonghandId::Color {
                    to.color_exact = from.color_exact;
                }
            }
        }

        impl LonghandId {
            /// True if the value is in one of the shared records of `rare.rs`.
            pub(crate) fn is_rare(self) -> bool {
                matches!(self, $(LonghandId::$rid)|+)
            }

            /// True if `a` and `b` have the same computed value of this
            /// property (the comparison of the before- and after-change
            /// styles of a transition).
            pub(crate) fn same_value(self, a: &ComputedStyle, b: &ComputedStyle) -> bool {
                // `white-space-collapse` and `text-wrap-mode` share one
                // field; `color` keeps its exact form next to it.
                match self {
                    LonghandId::WhiteSpaceCollapse => {
                        return a.white_space.collapse() == b.white_space.collapse();
                    }
                    LonghandId::TextWrapMode => {
                        return a.white_space.wraps() == b.white_space.wraps();
                    }
                    LonghandId::Color => {
                        return a.color == b.color && a.color_exact == b.color_exact;
                    }
                    _ => {}
                }
                match self {
                    $(LonghandId::$id => a.$field == b.$field,)+
                    $(LonghandId::$iid)|+ => super::inert::same_value(self, a, b),
                    $(LonghandId::$aid)|+ => {
                        a.animations == b.animations && a.transitions == b.transitions
                    }
                    $(LonghandId::$rid => {
                        rare::get(a.$rec.as_ref()).$rfield == rare::get(b.$rec.as_ref()).$rfield
                    })+
                }
            }
        }

        impl LonghandId {
            /// The computed value of this property in `style` alone: a copy
            /// of the field or fields that hold it (the start and end values
            /// of a transition, ADR 0044 section 20; a few dozen bytes where
            /// the style is a few kilobytes).
            pub(crate) fn value_of(self, style: &ComputedStyle) -> ComputedSlot {
                match self {
                    LonghandId::Color => {
                        return ComputedSlot(Arc::new((style.color, style.color_exact)));
                    }
                    LonghandId::FontSize => {
                        return ComputedSlot(Arc::new((style.font_size, style.font_size_origin)));
                    }
                    _ => {}
                }
                ComputedSlot(match self {
                    $(LonghandId::$id => Arc::new(style.$field.clone()),)+
                    $(LonghandId::$iid)|+ => Arc::new(style.inert.clone()),
                    $(LonghandId::$aid)|+ => {
                        Arc::new((style.animations.clone(), style.transitions.clone()))
                    }
                    $(LonghandId::$rid => Arc::new(rare::get(style.$rec.as_ref()).$rfield.clone()),)+
                })
            }

            /// Stores the value `slot` of this property (from
            /// [`LonghandId::value_of`] of the same property) in `style`: the
            /// fields that hold it, whole (both halves of `white-space` too).
            /// A slot of another type is a bug: it changes nothing, and a
            /// debug build stops at it.
            pub(crate) fn put_value(self, slot: &ComputedSlot, style: &mut ComputedStyle) {
                let value: &(dyn std::any::Any + Send + Sync) = &*slot.0;
                let fits = |found: bool| {
                    debug_assert!(found, "a slot of another type for {}", self.name());
                };
                match self {
                    LonghandId::Color => {
                        let v = value.downcast_ref();
                        fits(v.is_some());
                        if let Some((color, exact)) = v {
                            style.color = *color;
                            style.color_exact = *exact;
                        }
                        return;
                    }
                    LonghandId::FontSize => {
                        let v = value.downcast_ref();
                        fits(v.is_some());
                        if let Some((size, origin)) = v {
                            style.font_size = *size;
                            style.font_size_origin = *origin;
                        }
                        return;
                    }
                    _ => {}
                }
                match self {
                    $(LonghandId::$id => {
                        let v = value.downcast_ref();
                        fits(v.is_some());
                        if let Some(v) = v {
                            style.$field.clone_from(v);
                        }
                    })+
                    $(LonghandId::$iid)|+ => {
                        let v = value.downcast_ref();
                        fits(v.is_some());
                        if let Some(v) = v {
                            style.inert.clone_from(v);
                        }
                    }
                    $(LonghandId::$aid)|+ => {
                        let v = value.downcast_ref();
                        fits(v.is_some());
                        if let Some((a, t)) = v {
                            style.animations.clone_from(a);
                            style.transitions.clone_from(t);
                        }
                    }
                    $(LonghandId::$rid => {
                        let v = value.downcast_ref();
                        fits(v.is_some());
                        if let Some(v) = v {
                            rare::update(&mut style.$rec, |r| r.$rfield.clone_from(v));
                        }
                    })+
                }
            }
        }

        /// The specified value of a longhand declaration.
        #[derive(Clone, Debug, PartialEq)]
        pub(crate) enum LonghandValue {
            $($id($spec),)+
            $($iid($ispec),)+
            $($aid($aspec),)+
            $($rid($rspec)),+
        }

        /// The specified value of a rare property (`rare.rs`), borrowed: the
        /// variants of the fourth group and no others, so that a `match` on it
        /// needs no wildcard and misses no property.
        #[derive(Clone, Copy, Debug)]
        pub(crate) enum RareValue<'a> {
            $($rid(&'a $rspec)),+
        }

        impl LonghandValue {
            /// This value as a [`RareValue`]; `None` unless the property is
            /// in the fourth group ([`LonghandId::is_rare`]).
            pub(crate) fn as_rare(&self) -> Option<RareValue<'_>> {
                match self {
                    $(LonghandValue::$rid(v) => Some(RareValue::$rid(v)),)+
                    _ => None,
                }
            }

            /// The property this value belongs to.
            pub(crate) fn id(&self) -> LonghandId {
                match self {
                    $(LonghandValue::$id(_) => LonghandId::$id,)+
                    $(LonghandValue::$iid(_) => LonghandId::$iid,)+
                    $(LonghandValue::$aid(_) => LonghandId::$aid,)+
                    $(LonghandValue::$rid(_) => LonghandId::$rid),+
                }
            }
        }
    };
    (@inherited inherited) => { true };
    (@inherited reset) => { false };
}

longhands! {
    // Inherited.
    Color "color" inherited color: Color;
    ColorScheme "color-scheme" inherited color_scheme: Option<Arc<str>>;
    FontFamily "font-family" inherited font_family: Arc<[FontFamily]>;
    FontSize "font-size" inherited font_size: SpecifiedFontSize;
    FontWeight "font-weight" inherited font_weight: SpecifiedFontWeight;
    FontStyle "font-style" inherited font_style: FontStyle;
    FontStretch "font-stretch" inherited font_stretch: f32;
    FontVariantCaps "font-variant-caps" inherited font_variant_caps: FontVariantCaps;
    FontVariantLigatures "font-variant-ligatures" inherited font_variant_ligatures: FontVariantLigatures;
    FontVariantNumeric "font-variant-numeric" inherited font_variant_numeric: FontVariantNumeric;
    AccentColor "accent-color" inherited accent_color: Option<Color>;
    TapHighlightColor "-webkit-tap-highlight-color" inherited tap_highlight_color: Color;
    TextSizeAdjust "text-size-adjust" inherited text_size_adjust: TextSizeAdjust;
    FontSmoothing "-webkit-font-smoothing" inherited font_smoothing: FontSmoothing;
    LineBreak "line-break" inherited line_break: LineBreak;
    InterpolateSize "interpolate-size" inherited interpolate_size: InterpolateSize;
    FontVariationSettings "font-variation-settings" inherited font_variation_settings: FontVariationSettings;
    FontFeatureSettings "font-feature-settings" inherited font_feature_settings: FontFeatureSettings;
    LineHeight "line-height" inherited line_height: SpecifiedLineHeight;
    TextAlign "text-align" inherited text_align: SpecifiedTextAlign;
    TextIndent "text-indent" inherited text_indent: Lp;
    TextTransform "text-transform" inherited text_transform: TextTransform;
    WhiteSpaceCollapse "white-space-collapse" inherited white_space: SpaceCollapse;
    LetterSpacing "letter-spacing" inherited letter_spacing: Lp;
    WordSpacing "word-spacing" inherited word_spacing: Lp;
    WordBreak "word-break" inherited word_break: WordBreak;
    OverflowWrap "overflow-wrap" inherited overflow_wrap: OverflowWrap;
    Hyphens "hyphens" inherited hyphens: Hyphens;
    TabSize "tab-size" inherited tab_size: TabSize<Lp>;
    Visibility "visibility" inherited visibility: Visibility;
    ListStyleType "list-style-type" inherited list_style_type: ListStyleType;
    ListStylePosition "list-style-position" inherited list_style_position: ListStylePosition;
    ListStyleImage "list-style-image" inherited list_style_image: Option<SpecifiedImage>;
    Cursor "cursor" inherited cursor: Cursor;
    Direction "direction" inherited direction: Direction;
    BorderCollapse "border-collapse" inherited border_collapse: BorderCollapse;
    BorderSpacingHorizontal "-swb-border-spacing-horizontal" inherited border_spacing_horizontal: Lp;
    BorderSpacingVertical "-swb-border-spacing-vertical" inherited border_spacing_vertical: Lp;
    CaptionSide "caption-side" inherited caption_side: CaptionSide;
    EmptyCells "empty-cells" inherited empty_cells: EmptyCells;
    PointerEvents "pointer-events" inherited pointer_events: PointerEvents;
    Interactivity "interactivity" inherited interactivity: Interactivity;
    Fill "fill" inherited fill: SvgPaint;
    FillRule "fill-rule" inherited fill_rule: FillRule;
    ClipRule "clip-rule" inherited clip_rule: FillRule;
    ShapeRendering "shape-rendering" inherited shape_rendering: ShapeRendering;
    ImageRendering "image-rendering" inherited image_rendering: ImageRendering;
    TextAnchor "text-anchor" inherited text_anchor: TextAnchor;
    FillOpacity "fill-opacity" inherited fill_opacity: f32;
    Stroke "stroke" inherited stroke: SvgPaint;
    StrokeWidth "stroke-width" inherited stroke_width: Lp;
    StrokeLinecap "stroke-linecap" inherited stroke_linecap: StrokeLinecap;
    StrokeLinejoin "stroke-linejoin" inherited stroke_linejoin: StrokeLinejoin;
    StrokeMiterlimit "stroke-miterlimit" inherited stroke_miterlimit: f32;
    StrokeDasharray "stroke-dasharray" inherited stroke_dasharray: Arc<[Lp]>;
    StrokeDashoffset "stroke-dashoffset" inherited stroke_dashoffset: Lp;
    StrokeOpacity "stroke-opacity" inherited stroke_opacity: f32;
    // `white-space` is the shorthand of `white-space-collapse` and
    // `text-wrap-mode`. `ComputedStyle::white_space` holds both halves;
    // each longhand sets and copies only its half (`copy_value`, `compute.rs`).
    TextWrapMode "text-wrap-mode" inherited white_space: bool;
    TextWrapStyle "text-wrap-style" inherited text_wrap_style: TextWrapStyle;
    TextStrokeWidth "-webkit-text-stroke-width" inherited text_stroke_width: Lp;
    TextStrokeColor "-webkit-text-stroke-color" inherited text_stroke_color: Color;
    TextFillColor "-webkit-text-fill-color" inherited text_fill_color: Color;
    TextShadow "text-shadow" inherited text_shadow: SpecifiedShadows;

    // Not inherited.
    Display "display" reset display: Display;
    Position "position" reset position: Position;
    Float "float" reset float: Float;
    Clear "clear" reset clear: Clear;
    Top "top" reset top: Option<Lp>;
    Right "right" reset right: Option<Lp>;
    Bottom "bottom" reset bottom: Option<Lp>;
    Left "left" reset left: Option<Lp>;
    ZIndex "z-index" reset z_index: ZIndex;
    Transform "transform" reset transform: SpecifiedTransform;
    TransformOrigin "transform-origin" reset transform_origin: SpecifiedTransformOrigin;
    Clip "clip" reset clip: SpecifiedClip;
    ClipPath "clip-path" reset clip_path: SpecifiedClipPath;
    Width "width" reset width: SpecifiedSize;
    Height "height" reset height: SpecifiedSize;
    MinWidth "min-width" reset min_width: SpecifiedSize;
    MinHeight "min-height" reset min_height: SpecifiedSize;
    MaxWidth "max-width" reset max_width: SpecifiedSize;
    MaxHeight "max-height" reset max_height: SpecifiedSize;
    BoxSizing "box-sizing" reset box_sizing: BoxSizing;
    AspectRatio "aspect-ratio" reset aspect_ratio: AspectRatio;
    MarginTop "margin-top" reset margin_top: Option<Lp>;
    MarginRight "margin-right" reset margin_right: Option<Lp>;
    MarginBottom "margin-bottom" reset margin_bottom: Option<Lp>;
    MarginLeft "margin-left" reset margin_left: Option<Lp>;
    PaddingTop "padding-top" reset padding_top: Lp;
    PaddingRight "padding-right" reset padding_right: Lp;
    PaddingBottom "padding-bottom" reset padding_bottom: Lp;
    PaddingLeft "padding-left" reset padding_left: Lp;
    BorderTopWidth "border-top-width" reset border_top_width: Lp;
    BorderRightWidth "border-right-width" reset border_right_width: Lp;
    BorderBottomWidth "border-bottom-width" reset border_bottom_width: Lp;
    BorderLeftWidth "border-left-width" reset border_left_width: Lp;
    BorderTopStyle "border-top-style" reset border_top_style: BorderStyle;
    BorderRightStyle "border-right-style" reset border_right_style: BorderStyle;
    BorderBottomStyle "border-bottom-style" reset border_bottom_style: BorderStyle;
    BorderLeftStyle "border-left-style" reset border_left_style: BorderStyle;
    BorderTopColor "border-top-color" reset border_top_color: Color;
    BorderRightColor "border-right-color" reset border_right_color: Color;
    BorderBottomColor "border-bottom-color" reset border_bottom_color: Color;
    BorderLeftColor "border-left-color" reset border_left_color: Color;
    BorderTopLeftRadius "border-top-left-radius" reset border_top_left_radius: (Lp, Lp);
    BorderTopRightRadius "border-top-right-radius" reset border_top_right_radius: (Lp, Lp);
    BorderBottomRightRadius "border-bottom-right-radius" reset border_bottom_right_radius: (Lp, Lp);
    BorderBottomLeftRadius "border-bottom-left-radius" reset border_bottom_left_radius: (Lp, Lp);
    OutlineWidth "outline-width" reset outline_width: Lp;
    OutlineStyle "outline-style" reset outline_style: OutlineStyle;
    OutlineColor "outline-color" reset outline_color: Color;
    OutlineOffset "outline-offset" reset outline_offset: Lp;
    BackgroundColor "background-color" reset background_color: Color;
    BackgroundImage "background-image" reset background_image: Arc<[Option<SpecifiedImage>]>;
    BackgroundPositionX "background-position-x" reset background_position_x: Arc<[SpecifiedPosition]>;
    BackgroundPositionY "background-position-y" reset background_position_y: Arc<[SpecifiedPosition]>;
    BackgroundSize "background-size" reset background_size: Arc<[SpecifiedBackgroundSize]>;
    BackgroundRepeat "background-repeat" reset background_repeat: Arc<[(BackgroundRepeatKeyword, BackgroundRepeatKeyword)]>;
    BackgroundOrigin "background-origin" reset background_origin: Arc<[BackgroundBox]>;
    BackgroundClip "background-clip" reset background_clip: Arc<[BackgroundBox]>;
    BackgroundAttachment "background-attachment" reset background_attachment: Arc<[BackgroundAttachment]>;
    MaskImage "mask-image" reset mask_image: Arc<[SpecifiedMaskImage]>;
    MaskMode "mask-mode" reset mask_mode: Arc<[MaskMode]>;
    MaskPositionX "-webkit-mask-position-x" reset mask_position_x: Arc<[SpecifiedPosition]>;
    MaskPositionY "-webkit-mask-position-y" reset mask_position_y: Arc<[SpecifiedPosition]>;
    MaskSize "mask-size" reset mask_size: Arc<[SpecifiedBackgroundSize]>;
    MaskRepeat "mask-repeat" reset mask_repeat: Arc<[(BackgroundRepeatKeyword, BackgroundRepeatKeyword)]>;
    MaskOrigin "mask-origin" reset mask_origin: Arc<[BackgroundBox]>;
    MaskClip "mask-clip" reset mask_clip: Arc<[MaskClip]>;
    MaskComposite "mask-composite" reset mask_composite: Arc<[CompositeOperator]>;
    OverflowX "overflow-x" reset overflow_x: Overflow;
    OverflowY "overflow-y" reset overflow_y: Overflow;
    TextOverflow "text-overflow" reset text_overflow: TextOverflow;
    Opacity "opacity" reset opacity: f32;
    VerticalAlign "vertical-align" reset vertical_align: SpecifiedVerticalAlign;
    TextDecorationLine "text-decoration-line" reset text_decoration_line: TextDecorationLine;
    TextDecorationColor "text-decoration-color" reset text_decoration_color: Color;
    TextDecorationStyle "text-decoration-style" reset text_decoration_style: TextDecorationStyle;
    FlexDirection "flex-direction" reset flex_direction: FlexDirection;
    FlexWrap "flex-wrap" reset flex_wrap: FlexWrap;
    FlexGrow "flex-grow" reset flex_grow: f32;
    FlexShrink "flex-shrink" reset flex_shrink: f32;
    FlexBasis "flex-basis" reset flex_basis: SpecifiedFlexBasis;
    Order "order" reset order: i32;
    JustifyContent "justify-content" reset justify_content: Alignment;
    AlignItems "align-items" reset align_items: Alignment;
    AlignSelf "align-self" reset align_self: Alignment;
    AlignContent "align-content" reset align_content: Alignment;
    RowGap "row-gap" reset row_gap: Option<Lp>;
    ColumnGap "column-gap" reset column_gap: Option<Lp>;
    ColumnWidth "column-width" reset column_width: Option<Lp>;
    ColumnCount "column-count" reset column_count: Option<u32>;
    JustifyItems "justify-items" reset justify_items: Alignment;
    JustifySelf "justify-self" reset justify_self: Alignment;
    GridTemplateColumns "grid-template-columns" reset grid_template_columns: SpecifiedTrackList;
    GridTemplateRows "grid-template-rows" reset grid_template_rows: SpecifiedTrackList;
    GridTemplateAreas "grid-template-areas" reset grid_template_areas: Option<Arc<GridTemplateAreas>>;
    GridAutoColumns "grid-auto-columns" reset grid_auto_columns: Arc<[SpecifiedTrackSize]>;
    GridAutoRows "grid-auto-rows" reset grid_auto_rows: Arc<[SpecifiedTrackSize]>;
    GridAutoFlow "grid-auto-flow" reset grid_auto_flow: GridAutoFlow;
    GridRowStart "grid-row-start" reset grid_row_start: GridLine;
    GridRowEnd "grid-row-end" reset grid_row_end: GridLine;
    GridColumnStart "grid-column-start" reset grid_column_start: GridLine;
    GridColumnEnd "grid-column-end" reset grid_column_end: GridLine;
    TableLayout "table-layout" reset table_layout: TableLayout;
    Content "content" reset content: SpecifiedContent;
    CounterReset "counter-reset" reset counter_reset: CounterList;
    CounterIncrement "counter-increment" reset counter_increment: CounterList;
    CounterSet "counter-set" reset counter_set: CounterList;
    Contain "contain" reset contain: Contain;
    ContainerType "container-type" reset container_type: ContainerType;
    Appearance "appearance" reset appearance: Appearance;
    FieldSizing "field-sizing" reset field_sizing: FieldSizing;
    ContentVisibility "content-visibility" reset content_visibility: ContentVisibility;
    ContainerName "container-name" reset container_name: ContainerName;
    ContainIntrinsicWidth "contain-intrinsic-width" reset contain_intrinsic_width: SpecifiedContainIntrinsic;
    ContainIntrinsicHeight "contain-intrinsic-height" reset contain_intrinsic_height: SpecifiedContainIntrinsic;
    ObjectFit "object-fit" reset object_fit: ObjectFit;
    MixBlendMode "mix-blend-mode" reset mix_blend_mode: MixBlendMode;
    DominantBaseline "dominant-baseline" inherited dominant_baseline: DominantBaseline;
    VectorEffect "vector-effect" reset vector_effect: VectorEffect;
    Resize "resize" reset resize: Resize;
    ScrollbarWidth "scrollbar-width" reset scrollbar_width: ScrollbarWidth;
    Overlay "overlay" reset overlay: Overlay;
    ObjectPosition "object-position" reset object_position: [SpecifiedPosition; 2];
    UserSelect "user-select" reset user_select: UserSelect;
    UnicodeBidi "unicode-bidi" reset unicode_bidi: UnicodeBidi;
    Filter "filter" reset filter: SpecifiedFilter;
    BackdropFilter "backdrop-filter" reset backdrop_filter: SpecifiedFilter;
    BoxShadow "box-shadow" reset box_shadow: SpecifiedShadows;
    Translate "translate" reset translate: SpecifiedTranslate;
    Rotate "rotate" reset rotate: Option<Rotate>;
    Scale "scale" reset scale: Option<Scale>;
    Isolation "isolation" reset isolation: Isolation;
    OverflowAnchor "overflow-anchor" reset overflow_anchor: OverflowAnchor;
    OverscrollBehaviorX "overscroll-behavior-x" reset overscroll_behavior_x: OverscrollBehavior;
    OverscrollBehaviorY "overscroll-behavior-y" reset overscroll_behavior_y: OverscrollBehavior;
    OverscrollBehaviorInline "overscroll-behavior-inline" reset overscroll_behavior_inline: OverscrollBehavior;
    OverscrollBehaviorBlock "overscroll-behavior-block" reset overscroll_behavior_block: OverscrollBehavior;
    WebkitLineClamp "-webkit-line-clamp" reset line_clamp: Option<i32>;
    WebkitBoxOrient "-webkit-box-orient" reset box_orient: BoxOrient;
    CornerTopLeftShape "corner-top-left-shape" reset corner_top_left_shape: CornerShape;
    CornerTopRightShape "corner-top-right-shape" reset corner_top_right_shape: CornerShape;
    CornerBottomRightShape "corner-bottom-right-shape" reset corner_bottom_right_shape: CornerShape;
    CornerBottomLeftShape "corner-bottom-left-shape" reset corner_bottom_left_shape: CornerShape;

    // Not inherited, without effect on layout or paint (the scroll margin
    // and padding only on scrolling to an element): the computed values are
    // in `ComputedStyle::inert` (see `inert.rs`).
    ;
    WillChange "will-change": Arc<str>;
    TouchAction "touch-action": Arc<str>;
    Perspective "perspective": Option<Lp>;
    PerspectiveOrigin "perspective-origin": [SpecifiedPosition; 2];
    ScrollMarginTop "scroll-margin-top": Lp;
    ScrollMarginRight "scroll-margin-right": Lp;
    ScrollMarginBottom "scroll-margin-bottom": Lp;
    ScrollMarginLeft "scroll-margin-left": Lp;
    ScrollPaddingTop "scroll-padding-top": Option<Lp>;
    ScrollPaddingRight "scroll-padding-right": Option<Lp>;
    ScrollPaddingBottom "scroll-padding-bottom": Option<Lp>;
    ScrollPaddingLeft "scroll-padding-left": Option<Lp>;

    // Not inherited: the animation properties, in one shared record
    // (`ComputedStyle::animations`, `animation/properties.rs`), and the
    // transition properties.
    ;
    AnimationName "animation-name": Arc<[AnimationName]>;
    AnimationDuration "animation-duration": Arc<[Option<Time>]>;
    AnimationTimingFunction "animation-timing-function": Arc<[Easing]>;
    AnimationDelay "animation-delay": Arc<[Time]>;
    AnimationIterationCount "animation-iteration-count": Arc<[IterationCount]>;
    AnimationDirection "animation-direction": Arc<[PlaybackDirection]>;
    AnimationFillMode "animation-fill-mode": Arc<[FillMode]>;
    AnimationPlayState "animation-play-state": Arc<[PlayState]>;
    AnimationComposition "animation-composition": Arc<[Composition]>;
    AnimationTimeline "animation-timeline": Arc<[SpecifiedTimeline]>;
    AnimationRangeStart "animation-range-start": Arc<[SpecifiedBound]>;
    AnimationRangeEnd "animation-range-end": Arc<[SpecifiedBound]>;
    // The transition properties, in their own shared record
    // (`ComputedStyle::transitions`, `animation/transition_properties.rs`).
    TransitionProperty "transition-property": Arc<[TransitionName]>;
    TransitionDuration "transition-duration": Arc<[Time]>;
    TransitionDelay "transition-delay": Arc<[Time]>;
    TransitionTimingFunction "transition-timing-function": Arc<[Easing]>;
    TransitionBehavior "transition-behavior": Arc<[bool]>;

    // The properties that few elements set, in the shared records
    // `ComputedStyle::rare` (not inherited) and `rare_inherited` (`rare.rs`).
    ;
    BorderImageSource "border-image-source" reset rare border_image_source: Option<SpecifiedImage>;
    BorderImageSlice "border-image-slice" reset rare border_image_slice: BorderImageSlice;
    BorderImageWidth "border-image-width" reset rare border_image_width: border_image::Sides<Lp>;
    BorderImageOutset "border-image-outset" reset rare border_image_outset: border_image::Sides<Lp>;
    BorderImageRepeat "border-image-repeat" reset rare border_image_repeat: [BorderImageRepeat; 2];
    BackgroundBlendMode "background-blend-mode" reset rare background_blend_mode: Arc<[MixBlendMode]>;
    ScrollbarGutter "scrollbar-gutter" reset rare scrollbar_gutter: ScrollbarGutter;
    BreakBefore "break-before" reset rare break_before: BreakBetween;
    BreakAfter "break-after" reset rare break_after: BreakBetween;
    BreakInside "break-inside" reset rare break_inside: BreakInside;
    ColumnFill "column-fill" reset rare column_fill: ColumnFill;
    ColumnSpan "column-span" reset rare column_span: ColumnSpan;
    ColumnRuleWidth "column-rule-width" reset rare column_rule_width: Lp;
    ColumnRuleStyle "column-rule-style" reset rare column_rule_style: BorderStyle;
    ColumnRuleColor "column-rule-color" reset rare column_rule_color: Color;
    BackfaceVisibility "backface-visibility" reset rare backface_visibility: BackfaceVisibility;
    TransformStyle "transform-style" reset rare transform_style: TransformStyle;
    ScrollBehavior "scroll-behavior" reset rare scroll_behavior: ScrollBehavior;
    ScrollSnapType "scroll-snap-type" reset rare scroll_snap_type: Option<SnapType>;
    ScrollSnapAlign "scroll-snap-align" reset rare scroll_snap_align: [SnapAlign; 2];
    ScrollSnapStop "scroll-snap-stop" reset rare scroll_snap_stop: SnapStop;
    ScrollTimelineName "scroll-timeline-name" reset rare scroll_timeline_name: Arc<[Option<Arc<str>>]>;
    ScrollTimelineAxis "scroll-timeline-axis" reset rare scroll_timeline_axis: Arc<[TimelineAxis]>;
    ViewTimelineName "view-timeline-name" reset rare view_timeline_name: Arc<[Option<Arc<str>>]>;
    ViewTimelineAxis "view-timeline-axis" reset rare view_timeline_axis: Arc<[TimelineAxis]>;
    ViewTimelineInset "view-timeline-inset" reset rare view_timeline_inset: Arc<[SpecifiedInset]>;
    TimelineScope "timeline-scope" reset rare timeline_scope: Arc<[Arc<str>]>;
    StopColor "stop-color" reset rare stop_color: Color;
    StopOpacity "stop-opacity" reset rare stop_opacity: f32;
    MaskType "mask-type" reset rare mask_type: MaskType;
    BaselineShift "baseline-shift" reset rare baseline_shift: BaselineShift<Lp>;
    AlignmentBaseline "alignment-baseline" reset rare alignment_baseline: AlignmentBaseline;
    FloodColor "flood-color" reset rare flood_color: Color;
    FloodOpacity "flood-opacity" reset rare flood_opacity: f32;
    LightingColor "lighting-color" reset rare lighting_color: Color;
    TransformBox "transform-box" reset rare transform_box: TransformBox;
    TextDecorationThickness "text-decoration-thickness" reset rare text_decoration_thickness: DecorationThickness<Lp>;
    X "x" reset svg_geometry x: Lp;
    Y "y" reset svg_geometry y: Lp;
    Cx "cx" reset svg_geometry cx: Lp;
    Cy "cy" reset svg_geometry cy: Lp;
    R "r" reset svg_geometry r: Lp;
    Rx "rx" reset svg_geometry rx: Option<Lp>;
    Ry "ry" reset svg_geometry ry: Option<Lp>;
    D "d" reset svg_geometry d: PathValue;
    CaretColor "caret-color" inherited rare_inherited caret_color: Option<Color>;
    ScrollbarColor "scrollbar-color" inherited rare_inherited scrollbar_color: Option<[Color; 2]>;
    TextAlignLast "text-align-last" inherited rare_inherited text_align_last: TextAlignLast;
    Quotes "quotes" inherited rare_inherited quotes: Quotes;
    PaintOrder "paint-order" inherited rare_inherited paint_order: PaintOrder;
    ColorInterpolationFilters "color-interpolation-filters" inherited rare_inherited color_interpolation_filters: ColorInterpolationFilters;
    MarkerStart "marker-start" inherited rare_inherited marker_start: Option<TreeReference>;
    MarkerMid "marker-mid" inherited rare_inherited marker_mid: Option<TreeReference>;
    MarkerEnd "marker-end" inherited rare_inherited marker_end: Option<TreeReference>;
    PrintColorAdjust "print-color-adjust" inherited rare_inherited print_color_adjust: PrintColorAdjust;
    FontKerning "font-kerning" inherited rare_inherited font_kerning: FontKerning;
    TextRendering "text-rendering" inherited rare_inherited text_rendering: TextRendering;
    FontOpticalSizing "font-optical-sizing" inherited rare_inherited font_optical_sizing: FontOpticalSizing;
    Orphans "orphans" inherited rare_inherited orphans: i32;
    Widows "widows" inherited rare_inherited widows: i32;
    ForcedColorAdjust "forced-color-adjust" inherited rare_inherited forced_color_adjust: ForcedColorAdjust;
    TextUnderlineOffset "text-underline-offset" inherited rare_inherited text_underline_offset: Option<Lp>;
    TextUnderlinePosition "text-underline-position" inherited rare_inherited text_underline_position: UnderlinePosition;
    TextDecorationSkipInk "text-decoration-skip-ink" inherited rare_inherited text_decoration_skip_ink: TextDecorationSkipInk;
    TextJustify "text-justify" inherited rare_inherited text_justify: TextJustify;
    HyphenateCharacter "hyphenate-character" inherited rare_inherited hyphenate_character: Option<Arc<str>>;
}

impl LonghandId {
    /// True for the `animation-*` longhands.
    pub(crate) fn is_animation(self) -> bool {
        use LonghandId as L;
        matches!(
            self,
            L::AnimationName
                | L::AnimationDuration
                | L::AnimationTimingFunction
                | L::AnimationDelay
                | L::AnimationIterationCount
                | L::AnimationDirection
                | L::AnimationFillMode
                | L::AnimationPlayState
                | L::AnimationComposition
                | L::AnimationTimeline
                | L::AnimationRangeStart
                | L::AnimationRangeEnd
        )
    }

    /// True for the `animation-*` and `transition-*` longhands.
    pub(crate) fn is_animation_or_transition(self) -> bool {
        self.is_animation() || self.is_transition()
    }

    /// True for the `transition-*` longhands.
    pub(crate) fn is_transition(self) -> bool {
        use LonghandId as L;
        matches!(
            self,
            L::TransitionProperty
                | L::TransitionDuration
                | L::TransitionDelay
                | L::TransitionTimingFunction
                | L::TransitionBehavior
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_round_trip() {
        for &id in LonghandId::ALL {
            assert_eq!(LonghandId::from_name(id.name()), Some(id));
        }
        assert_eq!(LonghandId::from_name("color"), Some(LonghandId::Color));
        assert!(LonghandId::Color.is_inherited());
        assert!(LonghandId::FontVariationSettings.is_inherited());
        assert!(LonghandId::FontFeatureSettings.is_inherited());
        assert!(!LonghandId::Display.is_inherited());
    }

    #[test]
    fn animation_and_transition_longhands_match_their_names() {
        for &id in LonghandId::ALL {
            assert_eq!(id.is_animation(), id.name().starts_with("animation-"));
            assert_eq!(id.is_transition(), id.name().starts_with("transition-"));
        }
    }
}
