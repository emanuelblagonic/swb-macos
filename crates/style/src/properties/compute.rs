//! Computing specified values: [`apply`] stores the computed value of one
//! longhand declaration in a [`ComputedStyle`].
//!
//! <https://www.w3.org/TR/css-cascade-4/#computed>

use std::sync::Arc;

use swb_dom::ElementData;

use super::ids::LonghandValue;
use super::specified::clamp_non_negative;
use super::{effects, transform};
use crate::ComputedStyle;
use crate::values::{
    CornerRadius, FontFamily, Gap, GenericFamily, LengthContext, LengthPercentage,
    LengthPercentageOrAuto, Size, SpecifiedLengthPercentage as Lp, SpecifiedTrackSize, TrackSize,
};

/// What computing a value depends on.
#[derive(Clone, Copy, Debug)]
pub(crate) struct ComputeContext<'a> {
    /// The parent's computed style (the initial style for the root).
    pub(crate) parent: &'a ComputedStyle,
    /// Font sizes and viewport for relative lengths. While `font-size` is
    /// computed, `font_size` is the parent's font size; afterwards it is
    /// the element's.
    pub(crate) lengths: LengthContext,
    /// The element, for `attr()`. `None` in tests.
    pub(crate) element: Option<&'a ElementData>,
    /// True in quirks mode.
    pub(crate) quirks: bool,
    /// The page scale: device px per CSS px (ADR 0063 section 5). Border
    /// and outline widths are snapped in device px.
    pub(crate) scale: f32,
}

impl ComputeContext<'_> {
    /// Computes a length-percentage.
    pub(crate) fn lp(&self, value: &Lp) -> LengthPercentage {
        value.compute(&self.lengths)
    }

    /// Computes a length-percentage that cannot be negative.
    pub(crate) fn non_negative(&self, value: &Lp) -> LengthPercentage {
        clamp_non_negative(value.compute(&self.lengths))
    }

    /// Computes a length (no percentages) to px.
    pub(crate) fn px(&self, value: &Lp) -> f32 {
        value.compute(&self.lengths).resolve(0.0)
    }

    fn lp_or_auto(&self, value: Option<&Lp>) -> LengthPercentageOrAuto {
        match value {
            None => LengthPercentageOrAuto::Auto,
            Some(lp) => LengthPercentageOrAuto::LengthPercentage(self.lp(lp)),
        }
    }
}

/// True if the font family list is exactly the generic `monospace`. This
/// selects the 13px default font size (Blink's `IsMonospace()`).
pub(crate) fn is_monospace(families: &[FontFamily]) -> bool {
    matches!(families, [FontFamily::Generic(GenericFamily::Monospace)])
}

/// Snaps a border or outline width as Chromium does, in device px at the
/// page scale `scale` (ADR 0063 section 5): widths between 0 and 1 device
/// px become 1 device px, larger widths are floored to whole device px.
/// Measured in Chromium 148 with a real device scale (`z4-borders-*` of
/// `tools/probes/zoom-scale.json`): a 1 px border is 1.11 CSS px at 0.9 and
/// 0.667 at 1.5; 3 px is 2.22 at 0.9. At scale 1 the widths are whole px.
pub(crate) fn snap_border_width(px: f32, scale: f32) -> f32 {
    let scale = sane_scale(scale);
    if px <= 0.0 || !px.is_finite() {
        return 0.0;
    }
    if scale == 1.0 {
        return snap_whole(px);
    }
    let device = px * scale;
    if !device.is_finite() {
        return snap_whole(px);
    }
    snap_whole(device) / scale
}

/// The largest computed `column-count` (measured in Chromium 148; the
/// specified value keeps the integer).
const MAX_COLUMN_COUNT: u32 = 65_535;

/// The page scale as layout and style use it: a scale that is not finite or
/// not above 0 counts as 1.
pub fn sane_scale(scale: f32) -> f32 {
    if scale.is_finite() && scale > 0.0 {
        scale
    } else {
        1.0
    }
}

/// Snaps a positive width to whole px: below 1 is 1, else floored.
fn snap_whole(px: f32) -> f32 {
    if px < 1.0 { 1.0 } else { px.floor() }
}

/// `outline-offset` as Chromium 148 computes it: snapped as a border
/// width, with its sign (`1.5px` is `1px`, `-0.75px` is `-1px`; measured
/// in `outline-offset-values` of `tools/probes/css-transitions.json`,
/// also for interpolated values), in device px at the page scale `scale`.
pub(crate) fn snap_outline_offset(px: f32, scale: f32) -> f32 {
    if px < 0.0 {
        -snap_border_width(-px, scale)
    } else {
        snap_border_width(px, scale)
    }
}

/// A `width` or `height` of a length in Chromium's layout units at a page
/// scale `scale` other than 1: truncated to 1/64 device px (ADR 0063 section
/// 5). Measured in Chromium 148 with a real device scale (`z4-lengths-*` of
/// `tools/probes/zoom-scale.json`): `height: 24px` is 21.59375 device px at
/// 0.9 and 26.390625 at 1.1, so 1000 such boxes are 23,991.5 CSS px high
/// at 1.1. At scale 1 the length stays as it is (swb does not truncate
/// lengths to 1/64 px there; layout units appear only where scripts read
/// them). Percentages, `calc()`, margins, paddings and the other lengths
/// are not truncated: their computed values are what scripts read.
fn snap_size(size: Size, scale: f32) -> Size {
    let scale = sane_scale(scale);
    match size {
        Size::LengthPercentage(LengthPercentage::Px(px)) if scale != 1.0 => {
            // The length in device px as Chromium has it (`f32`), in units.
            let snapped = (px * scale * 64.0).trunc() / (64.0 * scale);
            Size::LengthPercentage(LengthPercentage::Px(if snapped.is_finite() {
                snapped
            } else {
                px
            }))
        }
        other => other,
    }
}

/// Stores the computed value of `value` in `s`.
#[allow(clippy::too_many_lines)] // One arm per longhand.
pub(crate) fn apply(value: &LonghandValue, cx: &ComputeContext<'_>, s: &mut ComputedStyle) {
    use LonghandValue as V;
    match value {
        // `color: currentColor` is `color: inherit`.
        V::Color(c) => {
            s.color_exact = c.resolved_id(cx.parent.color, cx.parent.color_exact);
            s.color = match s.color_exact {
                Some(id) => id.resolve(cx.parent.color),
                None => c.resolve(cx.parent.color),
            };
        }
        V::ColorScheme(v) => s.color_scheme.clone_from(v),
        V::FontFamily(f) => s.font_family = Arc::clone(f),
        V::FontSize(v) => {
            let (size, origin) = v.compute(cx, is_monospace(&s.font_family));
            s.font_size = size;
            s.font_size_origin = origin;
        }
        V::FontWeight(v) => s.font_weight = v.compute(cx.parent.font_weight),
        V::FontStyle(v) => s.font_style = *v,
        V::FontStretch(v) => s.font_stretch = *v,
        V::FontVariantCaps(v) => s.font_variant_caps = *v,
        V::FontVariantLigatures(v) => s.font_variant_ligatures = *v,
        V::FontVariantNumeric(v) => s.font_variant_numeric = *v,
        V::AccentColor(v) => s.accent_color = *v,
        V::TapHighlightColor(v) => s.tap_highlight_color = *v,
        V::TextSizeAdjust(v) => s.text_size_adjust = *v,
        V::FontSmoothing(v) => s.font_smoothing = *v,
        V::LineBreak(v) => s.line_break = *v,
        V::OverflowAnchor(v) => s.overflow_anchor = *v,
        V::OverscrollBehaviorX(v) => s.overscroll_behavior_x = *v,
        V::OverscrollBehaviorY(v) => s.overscroll_behavior_y = *v,
        V::OverscrollBehaviorInline(v) => s.overscroll_behavior_inline = *v,
        V::OverscrollBehaviorBlock(v) => s.overscroll_behavior_block = *v,
        V::WebkitLineClamp(v) => s.line_clamp = *v,
        V::WebkitBoxOrient(v) => s.box_orient = *v,
        V::FontVariationSettings(v) => s.font_variation_settings = Arc::clone(v),
        V::FontFeatureSettings(v) => s.font_feature_settings = Arc::clone(v),
        V::LineHeight(v) => s.line_height = v.compute(cx),
        V::TextAlign(v) => s.text_align = v.compute(cx),
        V::TextIndent(v) => s.text_indent = cx.lp(v),
        V::TextTransform(v) => s.text_transform = *v,
        // Each longhand sets its half of the one computed `white_space`.
        V::WhiteSpaceCollapse(v) => s.white_space = s.white_space.with_collapse(*v),
        V::TextWrapMode(v) => s.white_space = s.white_space.with_wrap(*v),
        V::TextWrapStyle(v) => s.text_wrap_style = *v,
        V::TextStrokeWidth(v) => s.text_stroke_width = cx.px(v).max(0.0),
        V::TextStrokeColor(v) => s.text_stroke_color = *v,
        V::TextFillColor(v) => s.text_fill_color = *v,
        V::TextShadow(v) => s.text_shadow = effects::compute_text_shadows(v, cx),
        V::BoxShadow(v) => s.box_shadow = effects::compute_box_shadows(v, cx),
        V::Translate(v) => s.translate = effects::compute_translate(v, cx),
        V::Rotate(v) => s.rotate = *v,
        V::Scale(v) => s.scale = *v,
        V::Isolation(v) => s.isolation = *v,
        V::InterpolateSize(v) => s.interpolate_size = *v,
        V::CornerTopLeftShape(v) => s.corner_top_left_shape = *v,
        V::CornerTopRightShape(v) => s.corner_top_right_shape = *v,
        V::CornerBottomRightShape(v) => s.corner_bottom_right_shape = *v,
        V::CornerBottomLeftShape(v) => s.corner_bottom_left_shape = *v,
        V::LetterSpacing(v) => s.letter_spacing = cx.lp(v).resolve(cx.lengths.font_size),
        V::WordSpacing(v) => s.word_spacing = cx.px(v),
        V::WordBreak(v) => s.word_break = *v,
        V::OverflowWrap(v) => s.overflow_wrap = *v,
        V::Hyphens(v) => s.hyphens = *v,
        V::TabSize(v) => s.tab_size = v.compute(cx),
        V::Visibility(v) => s.visibility = *v,
        V::ListStyleType(v) => s.list_style_type = v.clone(),
        V::ListStylePosition(v) => s.list_style_position = *v,
        V::ListStyleImage(v) => {
            s.list_style_image = v.as_ref().map(|i| i.compute(&cx.lengths));
        }
        V::Cursor(v) => s.cursor = *v,
        V::Direction(v) => s.direction = *v,
        V::BorderCollapse(v) => s.border_collapse = *v,
        V::BorderSpacingHorizontal(v) => s.border_spacing_horizontal = cx.px(v).max(0.0),
        V::BorderSpacingVertical(v) => s.border_spacing_vertical = cx.px(v).max(0.0),
        V::CaptionSide(v) => s.caption_side = *v,
        V::EmptyCells(v) => s.empty_cells = *v,
        V::PointerEvents(v) => s.pointer_events = *v,
        V::Interactivity(v) => s.interactivity = *v,
        V::Fill(v) => s.fill = v.clone(),
        V::FillRule(v) => s.fill_rule = *v,
        V::ClipRule(v) => s.clip_rule = *v,
        V::ShapeRendering(v) => s.shape_rendering = *v,
        V::ImageRendering(v) => s.image_rendering = *v,
        V::TextAnchor(v) => s.text_anchor = *v,
        V::DominantBaseline(v) => s.dominant_baseline = *v,
        V::VectorEffect(v) => s.vector_effect = *v,
        V::ClipPath(v) => s.clip_path = v.compute(cx),
        V::Filter(v) => s.filter = v.compute(cx),
        V::BackdropFilter(v) => s.backdrop_filter = v.compute(cx),
        V::FillOpacity(v) => s.fill_opacity = v.clamp(0.0, 1.0),
        V::Stroke(v) => s.stroke = v.clone(),
        V::StrokeWidth(v) => s.stroke_width = cx.non_negative(v),
        V::StrokeLinecap(v) => s.stroke_linecap = *v,
        V::StrokeLinejoin(v) => s.stroke_linejoin = *v,
        V::StrokeMiterlimit(v) => s.stroke_miterlimit = *v,
        V::StrokeDasharray(v) => {
            s.stroke_dasharray = v.iter().map(|lp| cx.non_negative(lp)).collect();
        }
        V::StrokeDashoffset(v) => s.stroke_dashoffset = cx.lp(v),
        V::StrokeOpacity(v) => s.stroke_opacity = v.clamp(0.0, 1.0),
        V::Display(v) => s.display = *v,
        V::Position(v) => s.position = *v,
        V::Float(v) => s.float = *v,
        V::Clear(v) => s.clear = *v,
        V::Top(v) => s.top = cx.lp_or_auto(v.as_ref()),
        V::Right(v) => s.right = cx.lp_or_auto(v.as_ref()),
        V::Bottom(v) => s.bottom = cx.lp_or_auto(v.as_ref()),
        V::Left(v) => s.left = cx.lp_or_auto(v.as_ref()),
        V::ZIndex(v) => s.z_index = *v,
        V::Transform(v) => s.transform = transform::compute_transform(v, cx),
        V::TransformOrigin(v) => s.transform_origin = transform::compute_transform_origin(v, cx),
        V::Clip(v) => s.clip = transform::compute_clip(v, cx),
        V::Width(v) => s.width = snap_size(v.compute_size(cx), cx.scale),
        V::Height(v) => s.height = snap_size(v.compute_size(cx), cx.scale),
        V::MinWidth(v) => s.min_width = v.compute_size(cx),
        V::MinHeight(v) => s.min_height = v.compute_size(cx),
        V::MaxWidth(v) => s.max_width = v.compute_max_size(cx),
        V::MaxHeight(v) => s.max_height = v.compute_max_size(cx),
        V::BoxSizing(v) => s.box_sizing = *v,
        V::AspectRatio(v) => s.aspect_ratio = *v,
        V::MarginTop(v) => s.margin_top = cx.lp_or_auto(v.as_ref()),
        V::MarginRight(v) => s.margin_right = cx.lp_or_auto(v.as_ref()),
        V::MarginBottom(v) => s.margin_bottom = cx.lp_or_auto(v.as_ref()),
        V::MarginLeft(v) => s.margin_left = cx.lp_or_auto(v.as_ref()),
        V::PaddingTop(v) => s.padding_top = cx.non_negative(v),
        V::PaddingRight(v) => s.padding_right = cx.non_negative(v),
        V::PaddingBottom(v) => s.padding_bottom = cx.non_negative(v),
        V::PaddingLeft(v) => s.padding_left = cx.non_negative(v),
        V::BorderTopWidth(v) => {
            s.border_top_width = snap_border_width(cx.px(v), cx.scale);
        }
        V::BorderRightWidth(v) => {
            s.border_right_width = snap_border_width(cx.px(v), cx.scale);
        }
        V::BorderBottomWidth(v) => {
            s.border_bottom_width = snap_border_width(cx.px(v), cx.scale);
        }
        V::BorderLeftWidth(v) => {
            s.border_left_width = snap_border_width(cx.px(v), cx.scale);
        }
        V::BorderTopStyle(v) => s.border_top_style = *v,
        V::BorderRightStyle(v) => s.border_right_style = *v,
        V::BorderBottomStyle(v) => s.border_bottom_style = *v,
        V::BorderLeftStyle(v) => s.border_left_style = *v,
        V::BorderTopColor(v) => s.border_top_color = *v,
        V::BorderRightColor(v) => s.border_right_color = *v,
        V::BorderBottomColor(v) => s.border_bottom_color = *v,
        V::BorderLeftColor(v) => s.border_left_color = *v,
        V::BorderTopLeftRadius(v) => s.border_top_left_radius = radius(cx, v),
        V::BorderTopRightRadius(v) => s.border_top_right_radius = radius(cx, v),
        V::BorderBottomRightRadius(v) => s.border_bottom_right_radius = radius(cx, v),
        V::BorderBottomLeftRadius(v) => s.border_bottom_left_radius = radius(cx, v),
        V::OutlineWidth(v) => s.outline_width = snap_border_width(cx.px(v), cx.scale),
        V::OutlineStyle(v) => s.outline_style = *v,
        V::OutlineColor(v) => s.outline_color = *v,
        V::OutlineOffset(v) => s.outline_offset = snap_outline_offset(cx.px(v), cx.scale),
        V::BackgroundColor(v) => s.background_color = *v,
        V::BackgroundImage(v) => {
            s.background_image = v
                .iter()
                .map(|i| i.as_ref().map(|i| i.compute(&cx.lengths)))
                .collect();
        }
        V::BackgroundPositionX(v) => {
            s.background_position_x = v.iter().map(|p| p.compute(cx)).collect();
        }
        V::BackgroundPositionY(v) => {
            s.background_position_y = v.iter().map(|p| p.compute(cx)).collect();
        }
        V::BackgroundSize(v) => s.background_size = v.iter().map(|b| b.compute(cx)).collect(),
        V::BackgroundRepeat(v) => s.background_repeat = Arc::clone(v),
        V::BackgroundOrigin(v) => s.background_origin = Arc::clone(v),
        V::BackgroundClip(v) => s.background_clip = Arc::clone(v),
        V::BackgroundAttachment(v) => s.background_attachment = Arc::clone(v),
        V::MaskImage(_)
        | V::MaskMode(_)
        | V::MaskPositionX(_)
        | V::MaskPositionY(_)
        | V::MaskSize(_)
        | V::MaskRepeat(_)
        | V::MaskOrigin(_)
        | V::MaskClip(_)
        | V::MaskComposite(_) => super::mask::apply(value, cx, s),
        V::OverflowX(v) => s.overflow_x = *v,
        V::OverflowY(v) => s.overflow_y = *v,
        V::TextOverflow(v) => s.text_overflow = *v,
        V::Opacity(v) => s.opacity = v.clamp(0.0, 1.0),
        V::VerticalAlign(v) => s.vertical_align = v.compute(cx),
        V::TextDecorationLine(v) => s.text_decoration_line = *v,
        V::TextDecorationColor(v) => s.text_decoration_color = *v,
        V::TextDecorationStyle(v) => s.text_decoration_style = *v,
        V::FlexDirection(v) => s.flex_direction = *v,
        V::FlexWrap(v) => s.flex_wrap = *v,
        V::FlexGrow(v) => s.flex_grow = *v,
        V::FlexShrink(v) => s.flex_shrink = *v,
        V::FlexBasis(v) => s.flex_basis = v.compute(cx),
        V::Order(v) => s.order = *v,
        V::JustifyContent(v) => s.justify_content = *v,
        V::AlignItems(v) => s.align_items = *v,
        V::AlignSelf(v) => s.align_self = *v,
        V::AlignContent(v) => s.align_content = *v,
        V::RowGap(v) => s.row_gap = gap(cx, v.as_ref()),
        V::ColumnGap(v) => s.column_gap = gap(cx, v.as_ref()),
        V::ColumnWidth(v) => s.column_width = v.as_ref().map(|v| cx.px(v).max(0.0)),
        V::ColumnCount(v) => s.column_count = v.map(|n| n.min(MAX_COLUMN_COUNT)),
        V::JustifyItems(v) => s.justify_items = *v,
        V::JustifySelf(v) => s.justify_self = *v,
        V::GridTemplateColumns(v) => s.grid_template_columns = v.map(&|l| cx.non_negative(l)),
        V::GridTemplateRows(v) => s.grid_template_rows = v.map(&|l| cx.non_negative(l)),
        V::GridTemplateAreas(v) => s.grid_template_areas.clone_from(v),
        V::GridAutoColumns(v) => s.grid_auto_columns = track_sizes(cx, v),
        V::GridAutoRows(v) => s.grid_auto_rows = track_sizes(cx, v),
        V::GridAutoFlow(v) => s.grid_auto_flow = *v,
        V::GridRowStart(v) => s.grid_row_start.clone_from(v),
        V::GridRowEnd(v) => s.grid_row_end.clone_from(v),
        V::GridColumnStart(v) => s.grid_column_start.clone_from(v),
        V::GridColumnEnd(v) => s.grid_column_end.clone_from(v),
        V::TableLayout(v) => s.table_layout = *v,
        V::Content(v) => s.content = v.compute(cx),
        V::CounterReset(v) => s.counter_reset = v.clone(),
        V::CounterIncrement(v) => s.counter_increment = v.clone(),
        V::CounterSet(v) => s.counter_set = v.clone(),
        V::Contain(v) => s.contain = *v,
        V::ContainerType(v) => s.container_type = *v,
        V::Appearance(v) => s.appearance = *v,
        V::FieldSizing(v) => s.field_sizing = *v,
        V::ContentVisibility(v) => s.content_visibility = *v,
        V::ContainerName(v) => s.container_name.clone_from(v),
        V::ContainIntrinsicWidth(v) => s.contain_intrinsic_width = v.compute(cx),
        V::ContainIntrinsicHeight(v) => s.contain_intrinsic_height = v.compute(cx),
        V::ObjectFit(v) => s.object_fit = *v,
        V::Resize(v) => s.resize = *v,
        V::MixBlendMode(v) => s.mix_blend_mode = *v,
        V::ScrollbarWidth(v) => s.scrollbar_width = *v,
        V::Overlay(v) => s.overlay = *v,
        V::ObjectPosition([x, y]) => s.object_position = [x.compute(cx), y.compute(cx)],
        V::UserSelect(v) => s.user_select = *v,
        V::UnicodeBidi(v) => s.unicode_bidi = *v,
        V::WillChange(_)
        | V::TouchAction(_)
        | V::Perspective(_)
        | V::PerspectiveOrigin(_)
        | V::ScrollMarginTop(_)
        | V::ScrollMarginRight(_)
        | V::ScrollMarginBottom(_)
        | V::ScrollMarginLeft(_)
        | V::ScrollPaddingTop(_)
        | V::ScrollPaddingRight(_)
        | V::ScrollPaddingBottom(_)
        | V::ScrollPaddingLeft(_) => super::inert::apply(value, cx, s),
        V::AnimationName(_)
        | V::AnimationDuration(_)
        | V::AnimationTimingFunction(_)
        | V::AnimationDelay(_)
        | V::AnimationIterationCount(_)
        | V::AnimationDirection(_)
        | V::AnimationFillMode(_)
        | V::AnimationPlayState(_)
        | V::AnimationComposition(_)
        | V::AnimationTimeline(_)
        | V::AnimationRangeStart(_)
        | V::AnimationRangeEnd(_)
        | V::TransitionProperty(_)
        | V::TransitionDuration(_)
        | V::TransitionDelay(_)
        | V::TransitionTimingFunction(_)
        | V::TransitionBehavior(_) => crate::animation::properties::apply(value, cx, s),
        V::CaretColor(_)
        | V::ScrollbarColor(_)
        | V::TextAlignLast(_)
        | V::Quotes(_)
        | V::PaintOrder(_)
        | V::ColorInterpolationFilters(_)
        | V::PrintColorAdjust(_)
        | V::FontKerning(_)
        | V::TextRendering(_)
        | V::TextUnderlineOffset(_)
        | V::TextUnderlinePosition(_)
        | V::TextDecorationSkipInk(_)
        | V::TextJustify(_)
        | V::HyphenateCharacter(_)
        | V::TextDecorationThickness(_)
        | V::FontOpticalSizing(_)
        | V::Orphans(_)
        | V::Widows(_)
        | V::ForcedColorAdjust(_)
        | V::BackgroundBlendMode(_)
        | V::ScrollbarGutter(_)
        | V::BreakBefore(_)
        | V::BreakAfter(_)
        | V::BreakInside(_)
        | V::ColumnFill(_)
        | V::ColumnSpan(_)
        | V::ColumnRuleWidth(_)
        | V::ColumnRuleStyle(_)
        | V::ColumnRuleColor(_)
        | V::BackfaceVisibility(_)
        | V::TransformStyle(_)
        | V::ScrollBehavior(_)
        | V::ScrollSnapType(_)
        | V::ScrollSnapAlign(_)
        | V::ScrollSnapStop(_)
        | V::ScrollTimelineName(_)
        | V::ScrollTimelineAxis(_)
        | V::ViewTimelineName(_)
        | V::ViewTimelineAxis(_)
        | V::ViewTimelineInset(_)
        | V::TimelineScope(_)
        | V::StopColor(_)
        | V::FloodColor(_)
        | V::FloodOpacity(_)
        | V::LightingColor(_)
        | V::StopOpacity(_)
        | V::MaskType(_)
        | V::BaselineShift(_)
        | V::AlignmentBaseline(_)
        | V::TransformBox(_)
        | V::X(_)
        | V::Y(_)
        | V::Cx(_)
        | V::Cy(_)
        | V::R(_)
        | V::Rx(_)
        | V::Ry(_)
        | V::D(_)
        | V::MarkerStart(_)
        | V::MarkerMid(_)
        | V::MarkerEnd(_)
        | V::BorderImageSource(_)
        | V::BorderImageSlice(_)
        | V::BorderImageWidth(_)
        | V::BorderImageOutset(_)
        | V::BorderImageRepeat(_) => super::rare::apply(value, cx, s),
    }
}

fn radius(cx: &ComputeContext<'_>, (h, v): &(Lp, Lp)) -> CornerRadius {
    CornerRadius {
        horizontal: cx.non_negative(h),
        vertical: cx.non_negative(v),
    }
}

/// Computes `grid-auto-rows` or `grid-auto-columns`.
fn track_sizes(cx: &ComputeContext<'_>, sizes: &[SpecifiedTrackSize]) -> Arc<[TrackSize]> {
    sizes
        .iter()
        .map(|t| t.map(&|l| cx.non_negative(l)))
        .collect()
}

fn gap(cx: &ComputeContext<'_>, value: Option<&Lp>) -> Gap {
    match value {
        None => Gap::Normal,
        Some(lp) => Gap::LengthPercentage(cx.non_negative(lp)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn border_width_snapping() {
        assert_eq!(snap_border_width(0.0, 1.0), 0.0);
        assert_eq!(snap_border_width(-1.0, 1.0), 0.0);
        assert_eq!(snap_border_width(0.3, 1.0), 1.0);
        assert_eq!(snap_border_width(1.0, 1.0), 1.0);
        assert_eq!(snap_border_width(2.7, 1.0), 2.0);
        assert_eq!(snap_border_width(f32::NAN, 1.0), 0.0);
        assert_eq!(snap_outline_offset(1.5, 1.0), 1.0);
        assert_eq!(snap_outline_offset(-1.5, 1.0), -1.0);
        assert_eq!(snap_outline_offset(-0.75, 1.0), -1.0);
        assert_eq!(snap_outline_offset(2.7, 1.0), 2.0);
        assert_eq!(snap_outline_offset(0.0, 1.0), 0.0);
    }

    #[test]
    fn border_widths_are_whole_device_px_at_a_scale() {
        // Chromium 148 with a real device scale (`z4-borders-*`).
        assert_eq!(snap_border_width(1.0, 0.9), 1.0 / 0.9);
        assert_eq!(snap_border_width(3.0, 0.9), 2.0 / 0.9);
        assert_eq!(snap_border_width(1.0, 1.5), 1.0 / 1.5);
        assert_eq!(snap_border_width(1.5, 1.5), 2.0 / 1.5);
        assert_eq!(snap_border_width(0.3, 2.0), 0.5);
        assert_eq!(snap_outline_offset(-0.75, 0.8), -1.0 / 0.8);
        // A width whose device size is not finite keeps the rule at 1.
        assert_eq!(snap_border_width(3e38, 2.0), 3e38_f32.floor());
    }

    #[test]
    fn a_scale_that_is_not_positive_counts_as_1() {
        for scale in [0.0, -2.0, f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
            assert_eq!(snap_border_width(3.7, scale), 3.0, "{scale}");
            assert_eq!(snap_border_width(0.3, scale), 1.0, "{scale}");
            assert_eq!(snap_outline_offset(-1.5, scale), -1.0, "{scale}");
            let px = Size::LengthPercentage(LengthPercentage::Px(10.3));
            assert_eq!(snap_size(px.clone(), scale), px, "{scale}");
        }
    }

    #[test]
    fn sizes_are_layout_units_at_a_scale() {
        let px = |v: f32| Size::LengthPercentage(LengthPercentage::Px(v));
        let device = |size: Size, scale: f32| match size {
            Size::LengthPercentage(LengthPercentage::Px(v)) => v * scale * 64.0,
            _ => f32::NAN,
        };
        // Chromium 148: 24 px is 1382/64 device px at 0.9, 1689/64 at 1.1.
        assert!((device(snap_size(px(24.0), 0.9), 0.9) - 1382.0).abs() < 1e-3);
        assert!((device(snap_size(px(24.0), 1.1), 1.1) - 1689.0).abs() < 1e-3);
        assert_eq!(snap_size(px(10.3), 1.0), px(10.3));
        assert_eq!(snap_size(px(24.0), 1.25), px(24.0));
        let percent = Size::LengthPercentage(LengthPercentage::Percent(0.5));
        assert_eq!(snap_size(percent.clone(), 0.9), percent);
        assert_eq!(snap_size(Size::Auto, 0.9), Size::Auto);
    }

    #[test]
    fn monospace_detection() {
        let mono = [FontFamily::Generic(GenericFamily::Monospace)];
        assert!(is_monospace(&mono));
        let two = [
            FontFamily::Generic(GenericFamily::Monospace),
            FontFamily::Generic(GenericFamily::Monospace),
        ];
        assert!(!is_monospace(&two));
        assert!(!is_monospace(&[FontFamily::Named("Courier".into())]));
    }
}
