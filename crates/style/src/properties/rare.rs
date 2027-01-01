//! The properties that few elements set. Their computed values are in two optional, shared
//! records of [`ComputedStyle`]: [`RareStyle`] for the properties that are not inherited,
//! [`RareInherited`] for the inherited ones (ADR 0077 section 2). A style that sets none of
//! them pays two `None`.
//!
//! - A record is made when a value differs from the initial one ([`update`]).
//! - It stays shared while it is equal: a rule such as `* { caret-color: red }` makes one
//!   record, not one per element, and a child that inherits shares the record of its parent.
//! - It is dropped when every value is initial again, so that two styles with the same values
//!   are equal.
//!
//! A new property is one line in the fourth group of `longhands!` (`ids.rs`) and, in this
//! module, its field in a record (with its initial value in `Default`), its grammar in
//! [`parse_longhand`], its computed value in [`apply`] (a `match` on [`RareValue`] without a
//! wildcard, so that a missing arm does not compile) and its text in [`text`], and its variant in
//! the list of rare values in `apply` of `compute.rs` (that `match` is exhaustive). The macro in
//! `ids.rs` generates the copy, the comparison, the transition slot, `RareValue` and
//! `LonghandId::is_rare` for each property. The geometry properties of SVG are in a third record
//! (`svg_geometry.rs`).
//!
//! The values come from Chromium 148 (`tools/probes/css-second-set-small.json`).

use std::sync::{Arc, LazyLock};

use swb_css::{ComponentValue, ParseError, Parser};

use super::border_image;
use super::compute::{ComputeContext, snap_border_width};
use super::decoration::{self, DecorationThickness, UnderlinePosition};
use super::ids::{LonghandId, LonghandValue, RareValue};
use super::longhand::{keyword, list, parse_border_style, parse_line_width};
use super::svg::BaselineShift;
use super::svg_geometry as geometry;
use crate::ComputedStyle;
use crate::animation::timeline::values as timelines;
use crate::animation::timeline::{TimelineAxis, TimelineInset};
use crate::cssom::resolved::{image_text, length_percentage_text, px, url_text};
use crate::cssom::value::format_number;
use crate::parse::color::parse_color;
use crate::parse::{ParseResult, ParserContext, parse_positive_integer};
use crate::values::{
    AlignmentBaseline, BackfaceVisibility, BorderImageRepeat, BorderImageSide, BorderImageSlice,
    BorderStyle, BreakBetween, BreakInside, Color, ColorInterpolationFilters, ColumnFill,
    ColumnSpan, FontKerning, FontOpticalSizing, ForcedColorAdjust, Image, LengthContext,
    LengthPercentage, MaskType, MixBlendMode, PaintOrder, PrintColorAdjust, Quotes, Rgba,
    ScrollBehavior, ScrollbarGutter, SliceEdge, SnapAlign, SnapAxis, SnapStop,
    SpecifiedLengthPercentage as Lp, TextAlignLast, TextDecorationSkipInk, TextJustify,
    TextRendering, TransformBox, TransformStyle, TreeReference,
};

/// The largest value of `orphans` and `widows` that the computed value keeps (Chromium 148
/// writes `32767` for a larger one; the specified value keeps the integer).
const MAX_LINES: i32 = 32767;

/// The value of `scroll-snap-type` other than `none` (CSS Scroll Snap 1 §4.1,
/// <https://drafts.csswg.org/css-scroll-snap-1/#scroll-snap-type>).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SnapType {
    /// The axes that snap.
    pub axis: SnapAxis,
    /// `mandatory`; false is `proximity`.
    pub mandatory: bool,
}

/// The computed values of the not inherited properties of this module.
#[derive(Clone, Debug, PartialEq)]
pub struct RareStyle {
    /// `border-image-source`; `None` is `none`.
    pub border_image_source: Option<Image>,
    /// `border-image-slice`.
    pub border_image_slice: BorderImageSlice,
    /// `border-image-width`: top, right, bottom, left.
    pub border_image_width: [BorderImageSide; 4],
    /// `border-image-outset`: top, right, bottom, left.
    pub border_image_outset: [BorderImageSide; 4],
    /// `border-image-repeat`: horizontal, vertical.
    pub border_image_repeat: [BorderImageRepeat; 2],
    /// `background-blend-mode`: a value per layer of the background, from the top. The list
    /// repeats or is cut to the layers (`getComputedStyle` shows it so).
    pub background_blend_mode: Arc<[MixBlendMode]>,
    /// `scrollbar-gutter`: no effect, the scroll indicators are overlays.
    pub scrollbar_gutter: ScrollbarGutter,
    /// `break-before`: only the column breaks have an effect (ADR 0079).
    pub break_before: BreakBetween,
    /// `break-after`: as `break-before`.
    pub break_after: BreakBetween,
    /// `break-inside`: `avoid-page` has no effect.
    pub break_inside: BreakInside,
    /// `column-fill`.
    pub column_fill: ColumnFill,
    /// `column-span`.
    pub column_span: ColumnSpan,
    /// `column-rule-width` in px, also without a rule (Chrome 159 gives the width with the style
    /// `none`, as for `outline-width`).
    pub column_rule_width: f32,
    /// `column-rule-style`.
    pub column_rule_style: BorderStyle,
    /// `column-rule-color`.
    pub column_rule_color: Color,
    /// `backface-visibility`.
    pub backface_visibility: BackfaceVisibility,
    /// `transform-style` (the used value can be `flat`: `preserves_3d` of `swb-layout`).
    pub transform_style: TransformStyle,
    /// `scroll-behavior`: smooth scrolls of scripts, links and the history (the root element's
    /// value counts for the viewport).
    pub scroll_behavior: ScrollBehavior,
    /// `scroll-snap-type`; `None` is `none` (ADR 0077 section 13).
    pub scroll_snap_type: Option<SnapType>,
    /// `scroll-snap-align`: the block axis, then the inline axis.
    pub scroll_snap_align: [SnapAlign; 2],
    /// `scroll-snap-stop`.
    pub scroll_snap_stop: SnapStop,
    /// `scroll-timeline-name`; `None` is `none` (ADR 0210).
    pub scroll_timeline_name: Arc<[Option<Arc<str>>]>,
    /// `scroll-timeline-axis`, repeated to the names.
    pub scroll_timeline_axis: Arc<[TimelineAxis]>,
    /// `view-timeline-name`; `None` is `none`.
    pub view_timeline_name: Arc<[Option<Arc<str>>]>,
    /// `view-timeline-axis`, repeated to the names.
    pub view_timeline_axis: Arc<[TimelineAxis]>,
    /// `view-timeline-inset`, repeated to the names.
    pub view_timeline_inset: Arc<[TimelineInset]>,
    /// `timeline-scope`; empty is `none`.
    pub timeline_scope: Arc<[Arc<str>]>,
    /// `stop-color` of a gradient stop of inline SVG (SVG 2 §14.2.4.2).
    pub stop_color: Color,
    /// `stop-opacity`, 0 to 1.
    pub stop_opacity: f32,
    /// `mask-type` of an SVG `<mask>` element (CSS Masking 1 §8.4).
    pub mask_type: MaskType,
    /// `baseline-shift` of text in SVG.
    pub baseline_shift: BaselineShift,
    /// `alignment-baseline` of text in SVG.
    pub alignment_baseline: AlignmentBaseline,
    /// `flood-color` of a filter primitive (Filter Effects 1 §9.9).
    pub flood_color: Color,
    /// `flood-opacity`, 0 to 1.
    pub flood_opacity: f32,
    /// `lighting-color` of a filter primitive (Filter Effects 1 §11.3).
    pub lighting_color: Color,
    /// `transform-box`: only elements inside inline SVG use it.
    pub transform_box: TransformBox,
    /// `text-decoration-thickness`.
    pub text_decoration_thickness: DecorationThickness,
}

impl Default for RareStyle {
    fn default() -> Self {
        let sides = |n| [(); 4].map(|()| BorderImageSide::Number(n));
        RareStyle {
            border_image_source: None,
            border_image_slice: BorderImageSlice::default(),
            border_image_width: sides(1.0),
            border_image_outset: sides(0.0),
            border_image_repeat: [BorderImageRepeat::Stretch; 2],
            background_blend_mode: Arc::from([MixBlendMode::Normal]),
            scrollbar_gutter: ScrollbarGutter::default(),
            break_before: BreakBetween::default(),
            break_after: BreakBetween::default(),
            break_inside: BreakInside::default(),
            column_fill: ColumnFill::default(),
            column_span: ColumnSpan::default(),
            column_rule_width: 3.0,
            column_rule_style: BorderStyle::None,
            column_rule_color: Color::CurrentColor,
            backface_visibility: BackfaceVisibility::default(),
            transform_style: TransformStyle::default(),
            scroll_behavior: ScrollBehavior::default(),
            scroll_snap_type: None,
            scroll_snap_align: [SnapAlign::default(); 2],
            scroll_snap_stop: SnapStop::default(),
            scroll_timeline_name: Arc::from([None]),
            scroll_timeline_axis: Arc::from([TimelineAxis::Block]),
            view_timeline_name: Arc::from([None]),
            view_timeline_axis: Arc::from([TimelineAxis::Block]),
            view_timeline_inset: Arc::from([[None, None]]),
            timeline_scope: Arc::from([]),
            stop_color: Color::Rgba(Rgba::BLACK),
            stop_opacity: 1.0,
            mask_type: MaskType::default(),
            baseline_shift: BaselineShift::default(),
            alignment_baseline: AlignmentBaseline::default(),
            flood_color: Color::Rgba(Rgba::BLACK),
            flood_opacity: 1.0,
            lighting_color: Color::Rgba(Rgba::WHITE),
            transform_box: TransformBox::default(),
            text_decoration_thickness: DecorationThickness::Auto,
        }
    }
}

/// The computed values of the inherited properties of this module.
#[derive(Clone, Debug, PartialEq)]
pub struct RareInherited {
    /// `caret-color`; `None` is `auto` ([`ComputedStyle::caret_color`]).
    pub caret_color: Option<Color>,
    /// `scrollbar-color`: the thumb, then the track; `None` is `auto`.
    pub scrollbar_color: Option<[Color; 2]>,
    /// `text-align-last`.
    pub text_align_last: TextAlignLast,
    /// `quotes`.
    pub quotes: Quotes,
    /// `paint-order`.
    pub paint_order: PaintOrder,
    /// `color-interpolation-filters` of a filter primitive.
    pub color_interpolation_filters: ColorInterpolationFilters,
    /// `marker-start`: the marker at the first vertex of a shape of inline SVG; `None` is
    /// `none` (SVG 2 §13.7.2, ADR 0213).
    pub marker_start: Option<TreeReference>,
    /// `marker-mid`: the marker at the other vertices.
    pub marker_mid: Option<TreeReference>,
    /// `marker-end`: the marker at the last vertex.
    pub marker_end: Option<TreeReference>,
    /// `print-color-adjust`: no effect, swb does not print.
    pub print_color_adjust: PrintColorAdjust,
    /// `font-kerning`.
    pub font_kerning: FontKerning,
    /// `text-rendering`.
    pub text_rendering: TextRendering,
    /// `font-optical-sizing`: no effect.
    pub font_optical_sizing: FontOpticalSizing,
    /// `orphans`: the least lines before a column break.
    pub orphans: i32,
    /// `widows`: the least lines after a column break.
    pub widows: i32,
    /// `forced-color-adjust`: no effect, swb has no forced colors.
    pub forced_color_adjust: ForcedColorAdjust,
    /// `text-underline-offset`, of the font size of the element with the underline; `None` is
    /// `auto`.
    pub text_underline_offset: Option<LengthPercentage>,
    /// `text-underline-position`.
    pub text_underline_position: UnderlinePosition,
    /// `text-decoration-skip-ink`: the gaps of underlines and overlines around glyphs.
    pub text_decoration_skip_ink: TextDecorationSkipInk,
    /// `text-justify`: where a justified line may grow.
    pub text_justify: TextJustify,
    /// `hyphenate-character`: what a line shows at its end if it breaks inside a word; `None` is
    /// `auto`.
    pub hyphenate_character: Option<Arc<str>>,
    /// The language of the text, the `lang` attribute of the nearest element that has one; empty
    /// for an unknown one. Not a property: `cascade::compute` sets it.
    pub language: Arc<str>,
}

impl RareInherited {
    /// The markers at the start, the middle and the end of a shape.
    pub fn markers(&self) -> [Option<&TreeReference>; 3] {
        [&self.marker_start, &self.marker_mid, &self.marker_end].map(Option::as_ref)
    }
}

impl Default for RareInherited {
    fn default() -> Self {
        RareInherited {
            caret_color: None,
            scrollbar_color: None,
            text_align_last: TextAlignLast::default(),
            quotes: Quotes::default(),
            paint_order: PaintOrder::default(),
            color_interpolation_filters: ColorInterpolationFilters::default(),
            marker_start: None,
            marker_mid: None,
            marker_end: None,
            print_color_adjust: PrintColorAdjust::default(),
            font_kerning: FontKerning::default(),
            text_rendering: TextRendering::default(),
            font_optical_sizing: FontOpticalSizing::default(),
            orphans: 2,
            widows: 2,
            forced_color_adjust: ForcedColorAdjust::default(),
            text_underline_offset: None,
            text_underline_position: UnderlinePosition::default(),
            text_decoration_skip_ink: TextDecorationSkipInk::default(),
            text_justify: TextJustify::default(),
            hyphenate_character: None,
            language: Arc::default(),
        }
    }
}

/// A record with shared initial values.
pub(crate) trait Record: Clone + PartialEq + 'static {
    /// The record in which every value is initial.
    fn initial() -> &'static Self;
}

impl Record for RareStyle {
    fn initial() -> &'static Self {
        static INITIAL: LazyLock<RareStyle> = LazyLock::new(RareStyle::default);
        &INITIAL
    }
}

impl Record for RareInherited {
    fn initial() -> &'static Self {
        static INITIAL: LazyLock<RareInherited> = LazyLock::new(RareInherited::default);
        &INITIAL
    }
}

/// The values of a record, the initial ones without a record.
pub(crate) fn get<R: Record>(record: Option<&Arc<R>>) -> &R {
    record.map_or_else(|| R::initial(), |r| &**r)
}

/// Changes a record, made when the first value is set. A record that stays equal stays
/// shared; one that is initial again is dropped.
pub(crate) fn update<R: Record>(slot: &mut Option<Arc<R>>, f: impl FnOnce(&mut R)) {
    let old = get(slot.as_ref());
    let mut new = old.clone();
    f(&mut new);
    if new != *old {
        *slot = (new != *R::initial()).then(|| Arc::new(new));
    }
}

/// Parses the value of the longhand `id` (the caller parses the whole value).
pub(crate) fn parse_longhand(
    id: LonghandId,
    p: &mut Parser<'_>,
    cx: &ParserContext,
) -> ParseResult<LonghandValue> {
    use LonghandId as L;
    use LonghandValue as V;
    Ok(match id {
        L::BorderImageSource => V::BorderImageSource(border_image::parse_source(p, cx)?),
        L::BorderImageSlice => V::BorderImageSlice(border_image::parse_slice(p)?),
        L::BorderImageWidth => V::BorderImageWidth(border_image::parse_width(p)?),
        L::BorderImageOutset => V::BorderImageOutset(border_image::parse_outset(p)?),
        L::BorderImageRepeat => V::BorderImageRepeat(border_image::parse_repeat(p)?),
        L::BackgroundBlendMode => V::BackgroundBlendMode(list(p, |p| {
            match keyword(p, MixBlendMode::from_ident)? {
                // `plus-lighter` is a value of `mix-blend-mode` only (Chromium 148).
                MixBlendMode::PlusLighter => Err(ParseError::Invalid),
                mode => Ok(mode),
            }
        })?),
        L::ScrollbarGutter => V::ScrollbarGutter(parse_scrollbar_gutter(p)?),
        L::BreakBefore => V::BreakBefore(keyword(p, BreakBetween::from_ident)?),
        L::BreakAfter => V::BreakAfter(keyword(p, BreakBetween::from_ident)?),
        L::BreakInside => V::BreakInside(keyword(p, BreakInside::from_ident)?),
        L::ColumnFill => V::ColumnFill(keyword(p, ColumnFill::from_ident)?),
        L::ColumnSpan => V::ColumnSpan(keyword(p, ColumnSpan::from_ident)?),
        L::ColumnRuleWidth => V::ColumnRuleWidth(parse_line_width(p, false)?),
        L::ColumnRuleStyle => V::ColumnRuleStyle(parse_border_style(p)?),
        L::ColumnRuleColor => V::ColumnRuleColor(parse_color(p)?),
        L::BackfaceVisibility => V::BackfaceVisibility(keyword(p, BackfaceVisibility::from_ident)?),
        L::TransformStyle => V::TransformStyle(keyword(p, TransformStyle::from_ident)?),
        L::ScrollBehavior => V::ScrollBehavior(keyword(p, ScrollBehavior::from_ident)?),
        L::ScrollSnapType => V::ScrollSnapType(parse_snap_type(p)?),
        L::ScrollSnapAlign => {
            let block = keyword(p, SnapAlign::from_ident)?;
            let inline = keyword(p, SnapAlign::from_ident).unwrap_or(block);
            V::ScrollSnapAlign([block, inline])
        }
        L::ScrollSnapStop => V::ScrollSnapStop(keyword(p, SnapStop::from_ident)?),
        L::ScrollTimelineName => V::ScrollTimelineName(timelines::parse_names(p)?),
        L::ScrollTimelineAxis => V::ScrollTimelineAxis(timelines::parse_axes(p)?),
        L::ViewTimelineName => V::ViewTimelineName(timelines::parse_names(p)?),
        L::ViewTimelineAxis => V::ViewTimelineAxis(timelines::parse_axes(p)?),
        L::ViewTimelineInset => V::ViewTimelineInset(timelines::parse_insets(p)?),
        L::TimelineScope => V::TimelineScope(timelines::parse_scope(p)?),
        L::StopColor => V::StopColor(parse_color(p)?),
        L::FloodColor => V::FloodColor(parse_color(p)?),
        L::FloodOpacity => V::FloodOpacity(super::svg::parse_alpha(p)?),
        L::LightingColor => V::LightingColor(parse_color(p)?),
        L::StopOpacity => V::StopOpacity(super::svg::parse_alpha(p)?),
        L::MaskType => V::MaskType(keyword(p, MaskType::from_ident)?),
        L::BaselineShift => V::BaselineShift(super::svg::parse_baseline_shift(p)?),
        L::AlignmentBaseline => V::AlignmentBaseline(keyword(p, AlignmentBaseline::from_ident)?),
        L::TransformBox => V::TransformBox(keyword(p, TransformBox::from_ident)?),
        L::TextDecorationThickness => V::TextDecorationThickness(decoration::parse_thickness(p)?),
        L::X => V::X(geometry::parse_coordinate(p)?),
        L::Y => V::Y(geometry::parse_coordinate(p)?),
        L::Cx => V::Cx(geometry::parse_coordinate(p)?),
        L::Cy => V::Cy(geometry::parse_coordinate(p)?),
        L::R => V::R(geometry::parse_radius(p)?),
        L::Rx => V::Rx(geometry::parse_auto_radius(p)?),
        L::Ry => V::Ry(geometry::parse_auto_radius(p)?),
        L::D => V::D(geometry::parse_path_value(p)?),
        L::CaretColor => V::CaretColor(auto_or(p, parse_color)?),
        L::ScrollbarColor => {
            V::ScrollbarColor(auto_or(p, |p| Ok([parse_color(p)?, parse_color(p)?]))?)
        }
        L::TextAlignLast => V::TextAlignLast(keyword(p, TextAlignLast::from_ident)?),
        L::Quotes => V::Quotes(parse_quotes(p)?),
        L::PaintOrder => V::PaintOrder(parse_paint_order(p)?),
        L::ColorInterpolationFilters => {
            V::ColorInterpolationFilters(keyword(p, ColorInterpolationFilters::from_ident)?)
        }
        L::MarkerStart => V::MarkerStart(super::svg::parse_marker(p)?),
        L::MarkerMid => V::MarkerMid(super::svg::parse_marker(p)?),
        L::MarkerEnd => V::MarkerEnd(super::svg::parse_marker(p)?),
        L::PrintColorAdjust => V::PrintColorAdjust(keyword(p, PrintColorAdjust::from_ident)?),
        L::FontKerning => V::FontKerning(keyword(p, FontKerning::from_ident)?),
        L::TextRendering => V::TextRendering(keyword(p, TextRendering::from_ident)?),
        L::FontOpticalSizing => V::FontOpticalSizing(keyword(p, FontOpticalSizing::from_ident)?),
        L::Orphans => V::Orphans(parse_positive_integer(p)?),
        L::Widows => V::Widows(parse_positive_integer(p)?),
        L::HyphenateCharacter => {
            V::HyphenateCharacter(auto_or(p, |p| Ok(Arc::from(p.expect_string()?)))?)
        }
        L::ForcedColorAdjust => V::ForcedColorAdjust(keyword(p, ForcedColorAdjust::from_ident)?),
        L::TextUnderlineOffset => V::TextUnderlineOffset(decoration::parse_offset(p)?),
        L::TextUnderlinePosition => V::TextUnderlinePosition(decoration::parse_position(p)?),
        L::TextDecorationSkipInk => {
            V::TextDecorationSkipInk(keyword(p, TextDecorationSkipInk::from_ident)?)
        }
        L::TextJustify => V::TextJustify(keyword(p, |ident| {
            // `distribute` is an old name of `inter-character`.
            if ident.eq_ignore_ascii_case("distribute") {
                return Some(TextJustify::InterCharacter);
            }
            TextJustify::from_ident(ident)
        })?),
        _ => return Err(ParseError::Invalid),
    })
}

/// Stores the computed value of `value` in `s` (`apply` of `compute.rs`). The `match` has one arm
/// for each rare property and no wildcard: a property without an arm does not compile.
pub(crate) fn apply(value: &LonghandValue, cx: &ComputeContext<'_>, s: &mut ComputedStyle) {
    use RareValue as V;
    let Some(value) = value.as_rare() else {
        debug_assert!(false, "{:?} is not a rare property", value.id());
        return;
    };
    // Each `border` declaration resets the border image: most boxes have nothing to reset.
    if matches!(value, V::BorderImageSource(None)) && s.rare().border_image_source.is_none() {
        return;
    }
    let sides =
        |v: &border_image::Sides<Lp>| v.each_ref().map(|s| s.map(|l| l.compute(&cx.lengths)));
    match value {
        V::BorderImageSource(v) => update(&mut s.rare, |r| {
            r.border_image_source = v.as_ref().map(|i| i.compute(&cx.lengths));
        }),
        V::BorderImageSlice(v) => update(&mut s.rare, |r| r.border_image_slice = rounded_slice(*v)),
        V::BorderImageWidth(v) => update(&mut s.rare, |r| r.border_image_width = sides(v)),
        V::BorderImageOutset(v) => update(&mut s.rare, |r| r.border_image_outset = sides(v)),
        V::BorderImageRepeat(v) => update(&mut s.rare, |r| r.border_image_repeat = *v),
        V::BackgroundBlendMode(v) => {
            update(&mut s.rare, |r| r.background_blend_mode = Arc::clone(v));
        }
        V::ScrollbarGutter(v) => update(&mut s.rare, |r| r.scrollbar_gutter = *v),
        V::BreakBefore(v) => update(&mut s.rare, |r| r.break_before = *v),
        V::BreakAfter(v) => update(&mut s.rare, |r| r.break_after = *v),
        V::BreakInside(v) => update(&mut s.rare, |r| r.break_inside = *v),
        V::ColumnFill(v) => update(&mut s.rare, |r| r.column_fill = *v),
        V::ColumnSpan(v) => update(&mut s.rare, |r| r.column_span = *v),
        V::ColumnRuleWidth(v) => {
            let width = snap_border_width(cx.px(v), cx.scale);
            update(&mut s.rare, |r| r.column_rule_width = width);
        }
        V::ColumnRuleStyle(v) => update(&mut s.rare, |r| r.column_rule_style = *v),
        V::ColumnRuleColor(v) => update(&mut s.rare, |r| r.column_rule_color = *v),
        V::BackfaceVisibility(v) => update(&mut s.rare, |r| r.backface_visibility = *v),
        V::TransformStyle(v) => update(&mut s.rare, |r| r.transform_style = *v),
        V::ScrollBehavior(v) => update(&mut s.rare, |r| r.scroll_behavior = *v),
        V::ScrollSnapType(v) => update(&mut s.rare, |r| r.scroll_snap_type = *v),
        V::ScrollSnapAlign(v) => update(&mut s.rare, |r| r.scroll_snap_align = *v),
        V::ScrollSnapStop(v) => update(&mut s.rare, |r| r.scroll_snap_stop = *v),
        V::ScrollTimelineName(v) => {
            update(&mut s.rare, |r| r.scroll_timeline_name = Arc::clone(v));
        }
        V::ScrollTimelineAxis(v) => {
            update(&mut s.rare, |r| r.scroll_timeline_axis = Arc::clone(v));
        }
        V::ViewTimelineName(v) => update(&mut s.rare, |r| r.view_timeline_name = Arc::clone(v)),
        V::ViewTimelineAxis(v) => update(&mut s.rare, |r| r.view_timeline_axis = Arc::clone(v)),
        V::ViewTimelineInset(v) => update(&mut s.rare, |r| {
            r.view_timeline_inset = v
                .iter()
                .map(|i| i.each_ref().map(|side| side.as_ref().map(|l| cx.lp(l))))
                .collect();
        }),
        V::TimelineScope(v) => update(&mut s.rare, |r| r.timeline_scope = Arc::clone(v)),
        V::StopColor(v) => update(&mut s.rare, |r| r.stop_color = *v),
        V::FloodColor(v) => update(&mut s.rare, |r| r.flood_color = *v),
        V::FloodOpacity(v) => update(&mut s.rare, |r| r.flood_opacity = v.clamp(0.0, 1.0)),
        V::LightingColor(v) => update(&mut s.rare, |r| r.lighting_color = *v),
        V::StopOpacity(v) => update(&mut s.rare, |r| r.stop_opacity = v.clamp(0.0, 1.0)),
        V::MaskType(v) => update(&mut s.rare, |r| r.mask_type = *v),
        V::BaselineShift(v) => update(&mut s.rare, |r| r.baseline_shift = v.compute(cx)),
        V::AlignmentBaseline(v) => update(&mut s.rare, |r| r.alignment_baseline = *v),
        V::TransformBox(v) => update(&mut s.rare, |r| r.transform_box = *v),
        V::TextDecorationThickness(v) => {
            update(&mut s.rare, |r| r.text_decoration_thickness = v.compute(cx));
        }
        V::X(_) | V::Y(_) | V::Cx(_) | V::Cy(_) | V::R(_) | V::Rx(_) | V::Ry(_) | V::D(_) => {
            update(&mut s.svg_geometry, |g| apply_geometry(value, cx, g));
        }
        V::CaretColor(v) => update(&mut s.rare_inherited, |r| r.caret_color = *v),
        V::ScrollbarColor(v) => update(&mut s.rare_inherited, |r| r.scrollbar_color = *v),
        V::TextAlignLast(v) => update(&mut s.rare_inherited, |r| r.text_align_last = *v),
        V::Quotes(v) => update(&mut s.rare_inherited, |r| r.quotes = v.clone()),
        V::PaintOrder(v) => update(&mut s.rare_inherited, |r| r.paint_order = *v),
        V::ColorInterpolationFilters(v) => {
            update(&mut s.rare_inherited, |r| {
                r.color_interpolation_filters = *v;
            });
        }
        V::MarkerStart(v) => update(&mut s.rare_inherited, |r| r.marker_start.clone_from(v)),
        V::MarkerMid(v) => update(&mut s.rare_inherited, |r| r.marker_mid.clone_from(v)),
        V::MarkerEnd(v) => update(&mut s.rare_inherited, |r| r.marker_end.clone_from(v)),
        V::PrintColorAdjust(v) => update(&mut s.rare_inherited, |r| r.print_color_adjust = *v),
        V::FontKerning(v) => update(&mut s.rare_inherited, |r| r.font_kerning = *v),
        V::TextRendering(v) => update(&mut s.rare_inherited, |r| r.text_rendering = *v),
        V::FontOpticalSizing(v) => update(&mut s.rare_inherited, |r| r.font_optical_sizing = *v),
        V::Orphans(v) => update(&mut s.rare_inherited, |r| r.orphans = (*v).min(MAX_LINES)),
        V::Widows(v) => update(&mut s.rare_inherited, |r| r.widows = (*v).min(MAX_LINES)),
        V::HyphenateCharacter(v) => update(&mut s.rare_inherited, |r| {
            r.hyphenate_character.clone_from(v);
        }),
        V::ForcedColorAdjust(v) => update(&mut s.rare_inherited, |r| r.forced_color_adjust = *v),
        V::TextUnderlineOffset(_) | V::TextUnderlinePosition(_) | V::TextDecorationSkipInk(_) => {
            update(&mut s.rare_inherited, |r| apply_underline(value, cx, r));
        }
        V::TextJustify(v) => update(&mut s.rare_inherited, |r| r.text_justify = *v),
    }
}

/// Sets the language of the text if `element` has one of its own.
pub(crate) fn set_language(style: &mut ComputedStyle, element: Option<&swb_dom::ElementData>) {
    if let Some(language) = element.and_then(crate::element_kinds::language)
        && *language != *style.rare_inherited().language
    {
        update(&mut style.rare_inherited, |r| r.language = language.into());
    }
}

/// Stores the computed value of the properties of underlines.
fn apply_underline(value: RareValue<'_>, cx: &ComputeContext<'_>, r: &mut RareInherited) {
    use RareValue as V;
    match value {
        V::TextUnderlineOffset(v) => r.text_underline_offset = v.as_ref().map(|v| cx.lp(v)),
        V::TextUnderlinePosition(v) => r.text_underline_position = *v,
        V::TextDecorationSkipInk(v) => r.text_decoration_skip_ink = *v,
        _ => {}
    }
}

/// Stores the computed value of a geometry property of SVG.
fn apply_geometry(value: RareValue<'_>, cx: &ComputeContext<'_>, g: &mut geometry::SvgGeometry) {
    use RareValue as V;
    let size = |v: &Option<Lp>| v.as_ref().map(|v| geometry::compute(v, cx));
    match value {
        V::X(v) => g.x = geometry::compute(v, cx),
        V::Y(v) => g.y = geometry::compute(v, cx),
        V::Cx(v) => g.cx = geometry::compute(v, cx),
        V::Cy(v) => g.cy = geometry::compute(v, cx),
        V::R(v) => g.r = geometry::compute(v, cx),
        V::Rx(v) => g.rx = size(v),
        V::Ry(v) => g.ry = size(v),
        V::D(v) => g.d.clone_from(v),
        _ => {}
    }
}

/// The computed value of a geometry property of SVG.
fn geometry_text(s: &ComputedStyle, id: LonghandId) -> Option<String> {
    use LonghandId as L;
    let shape = s.svg_geometry();
    Some(match id {
        L::X => length_percentage_text(&shape.x),
        L::Y => length_percentage_text(&shape.y),
        L::Cx => length_percentage_text(&shape.cx),
        L::Cy => length_percentage_text(&shape.cy),
        L::R => length_percentage_text(&shape.r),
        L::Rx => geometry::auto_text(shape.rx.as_ref()),
        L::Ry => geometry::auto_text(shape.ry.as_ref()),
        L::D => shape.d.text(),
        _ => return None,
    })
}

/// Marks `d` as declared: a keyword such as `initial` or `inherit` wins over the attribute too.
pub(crate) fn declare_path(s: &mut ComputedStyle) {
    if s.svg_geometry().d == geometry::PathValue::Attribute {
        update(&mut s.svg_geometry, |g| g.d = geometry::PathValue::None);
    }
}

/// The computed value of the longhand `id` as `getComputedStyle` writes it; `None` for the
/// longhands of other modules.
pub(crate) fn text(s: &ComputedStyle, id: LonghandId) -> Option<String> {
    use LonghandId as L;
    let (r, i) = (s.rare(), s.rare_inherited());
    let color = |c: Color| c.resolved_text(s.color);
    let marker = |m: &Option<TreeReference>| {
        (m.as_ref()).map_or_else(|| "none".to_owned(), |m| url_text(m.text()))
    };
    Some(match id {
        L::BorderImageSource => r
            .border_image_source
            .as_ref()
            .map_or_else(|| "none".to_owned(), |i| image_text(i, s.color)),
        L::BorderImageSlice => border_image::slice_text(&r.border_image_slice),
        L::BorderImageWidth => border_image::side_text(&r.border_image_width),
        L::BorderImageOutset => border_image::side_text(&r.border_image_outset),
        L::BorderImageRepeat => {
            let [horizontal, vertical] = r.border_image_repeat;
            if horizontal == vertical {
                horizontal.as_str().to_owned()
            } else {
                format!("{} {}", horizontal.as_str(), vertical.as_str())
            }
        }
        L::BackgroundBlendMode => {
            let modes: Vec<_> = r.background_blend_mode.iter().map(|m| m.as_str()).collect();
            modes.join(", ")
        }
        L::ScrollbarGutter => r.scrollbar_gutter.as_str().to_owned(),
        L::BreakBefore => r.break_before.as_str().to_owned(),
        L::BreakAfter => r.break_after.as_str().to_owned(),
        L::BreakInside => r.break_inside.as_str().to_owned(),
        L::ColumnFill => r.column_fill.as_str().to_owned(),
        L::ColumnSpan => r.column_span.as_str().to_owned(),
        L::ColumnRuleWidth => px(r.column_rule_width),
        L::ColumnRuleStyle => r.column_rule_style.as_str().to_owned(),
        L::ColumnRuleColor => color(r.column_rule_color),
        L::BackfaceVisibility => r.backface_visibility.as_str().to_owned(),
        L::TransformStyle => r.transform_style.as_str().to_owned(),
        L::ScrollBehavior => r.scroll_behavior.as_str().to_owned(),
        L::ScrollSnapType => r
            .scroll_snap_type
            .map_or_else(|| "none".to_owned(), snap_type_text),
        L::ScrollSnapAlign => {
            let [block, inline] = r.scroll_snap_align;
            if block == inline {
                block.as_str().to_owned()
            } else {
                format!("{} {}", block.as_str(), inline.as_str())
            }
        }
        L::ScrollSnapStop => r.scroll_snap_stop.as_str().to_owned(),
        L::ScrollTimelineName => timelines::names_text(&r.scroll_timeline_name),
        L::ScrollTimelineAxis => timelines::axes_text(&r.scroll_timeline_axis),
        L::ViewTimelineName => timelines::names_text(&r.view_timeline_name),
        L::ViewTimelineAxis => timelines::axes_text(&r.view_timeline_axis),
        L::ViewTimelineInset => timelines::insets_text(&r.view_timeline_inset),
        L::TimelineScope => timelines::scope_text(&r.timeline_scope),
        L::StopColor => color(r.stop_color),
        L::FloodColor => color(r.flood_color),
        L::FloodOpacity => format_number(f64::from(r.flood_opacity)),
        L::LightingColor => color(r.lighting_color),
        L::StopOpacity => format_number(f64::from(r.stop_opacity)),
        L::MaskType => r.mask_type.as_str().to_owned(),
        L::BaselineShift => match &r.baseline_shift {
            BaselineShift::Sub => "sub".to_owned(),
            BaselineShift::Super => "super".to_owned(),
            BaselineShift::Length(l) => length_percentage_text(l),
        },
        L::AlignmentBaseline => r.alignment_baseline.as_str().to_owned(),
        L::TransformBox => r.transform_box.as_str().to_owned(),
        L::TextDecorationThickness => r.text_decoration_thickness.text(),
        L::X | L::Y | L::Cx | L::Cy | L::R | L::Rx | L::Ry | L::D => return geometry_text(s, id),
        L::CaretColor => color(i.caret_color.unwrap_or(Color::CurrentColor)),
        L::ScrollbarColor => i.scrollbar_color.map_or_else(
            || "auto".to_owned(),
            |[thumb, track]| format!("{} {}", color(thumb), color(track)),
        ),
        L::TextAlignLast => i.text_align_last.as_str().to_owned(),
        L::Quotes => quotes_text(&i.quotes),
        L::PaintOrder => i.paint_order.as_str().to_owned(),
        L::ColorInterpolationFilters => i.color_interpolation_filters.as_str().to_owned(),
        L::MarkerStart => marker(&i.marker_start),
        L::MarkerMid => marker(&i.marker_mid),
        L::MarkerEnd => marker(&i.marker_end),
        L::PrintColorAdjust => i.print_color_adjust.as_str().to_owned(),
        L::FontKerning => i.font_kerning.as_str().to_owned(),
        L::TextRendering => i.text_rendering.as_str().to_owned(),
        L::FontOpticalSizing => i.font_optical_sizing.as_str().to_owned(),
        L::Orphans => i.orphans.to_string(),
        L::Widows => i.widows.to_string(),
        L::HyphenateCharacter => {
            (i.hyphenate_character.as_deref()).map_or_else(|| "auto".to_owned(), quoted)
        }
        L::ForcedColorAdjust => i.forced_color_adjust.as_str().to_owned(),
        L::TextUnderlineOffset => (i.text_underline_offset.as_ref())
            .map_or_else(|| "auto".to_owned(), length_percentage_text),
        L::TextUnderlinePosition => i.text_underline_position.text(),
        L::TextDecorationSkipInk => i.text_decoration_skip_ink.as_str().to_owned(),
        L::TextJustify => i.text_justify.as_str().to_owned(),
        _ => return None,
    })
}

/// The value `tokens` of the longhand `name` as `element.style` writes it, for the
/// properties whose specified value has the text of the computed one (keywords, integers and
/// strings); `None` if `tokens` do not parse.
pub(crate) fn declared_text(name: &str, tokens: &[ComponentValue]) -> Option<String> {
    let id = LonghandId::from_name(name)?;
    let cx = ParserContext::author(None, false);
    let value = super::longhand::parse_longhand(id, &mut Parser::new(tokens), &cx).ok()?;
    // The specified integer is not cut at the largest computed one.
    if let LonghandValue::Orphans(n) | LonghandValue::Widows(n) = value {
        return Some(n.to_string());
    }
    let initial = ComputedStyle::initial();
    let cx = ComputeContext {
        parent: &initial,
        lengths: LengthContext::DEFAULT,
        element: None,
        quirks: false,
        scale: 1.0,
    };
    let mut style = initial.as_ref().clone();
    super::compute::apply(&value, &cx, &mut style);
    text(&style, id)
}

/// What a declaration of a legacy name is ([`legacy_break`]).
pub(crate) enum LegacyBreak {
    /// Not a legacy name.
    No,
    /// A legacy name with a value that it does not have.
    Invalid,
    /// The longhand and the tokens that it takes.
    Longhand(&'static str, Vec<ComponentValue>),
}

/// The longhand of a legacy name, the values that the legacy name has, and the break that
/// its `always` is. `None` for another name.
fn legacy_name(name: &str) -> Option<(&'static str, &'static [&'static str], &'static str)> {
    const PAGE: &[&str] = &["auto", "always", "avoid", "left", "right"];
    const COLUMN: &[&str] = &["auto", "always", "avoid"];
    const INSIDE: &[&str] = &["auto", "avoid"];
    Some(match name {
        "page-break-before" => ("break-before", PAGE, "page"),
        "page-break-after" => ("break-after", PAGE, "page"),
        "-webkit-column-break-before" => ("break-before", COLUMN, "column"),
        "-webkit-column-break-after" => ("break-after", COLUMN, "column"),
        "page-break-inside" | "-webkit-column-break-inside" => ("break-inside", INSIDE, ""),
        _ => return None,
    })
}

/// The legacy names `page-break-before`, `page-break-after` and `page-break-inside` (CSS
/// Fragmentation 3 §3.4, <https://drafts.csswg.org/css-break-3/#page-break-properties>) and the
/// same names with `-webkit-column-break-`. They are other names of `break-before`,
/// `break-after` and `break-inside` with fewer values: `always` is the break of the name's own
/// fragments (`page` or `column`), and a value that the legacy name does not have is invalid
/// (measured in Chromium 148).
pub(crate) fn legacy_break(name: &str, value: &[ComponentValue]) -> LegacyBreak {
    let Some((longhand, words, always)) = legacy_name(name) else {
        return LegacyBreak::No;
    };
    if crate::properties::CssWideKeyword::from_value(value).is_some()
        || crate::properties::has_references(value)
    {
        return LegacyBreak::Longhand(longhand, value.to_vec());
    }
    let tokens = swb_css::trim_whitespace(value);
    let [ComponentValue::Ident(word)] = tokens else {
        return LegacyBreak::Invalid;
    };
    let Some(word) = words.iter().find(|w| word.eq_ignore_ascii_case(w)) else {
        return LegacyBreak::Invalid;
    };
    let word = if *word == "always" { always } else { word };
    LegacyBreak::Longhand(longhand, vec![ComponentValue::Ident((*word).into())])
}

/// The value that `getPropertyValue` of the legacy name `name` gives when the value of the
/// longhand is `text`: `always` for `page`, the same for the other values that the legacy name
/// has, else empty. `computed` is true for a computed style, which also writes `avoid` for
/// `break-inside: avoid-page` (for the column names, `avoid-column`). A declared style gives no
/// value for the column names (all measured in Chromium 148). `None` if `name` is not a legacy
/// name.
pub(crate) fn legacy_break_text(name: &str, text: &str, computed: bool) -> Option<String> {
    let (longhand, ..) = legacy_name(name)?;
    let columns = name.starts_with("-webkit-");
    if crate::properties::CssWideKeyword::from_value(&swb_css::parse_component_values(text))
        .is_some()
    {
        return Some(text.to_owned());
    }
    let legacy = if columns {
        match text {
            _ if !computed => None,
            "auto" | "avoid" => Some(text),
            "avoid-column" => Some("avoid"),
            "column" => Some("always"),
            _ => None,
        }
    } else if longhand == "break-inside" {
        match text {
            "auto" | "avoid" => Some(text),
            "avoid-page" if computed => Some("avoid"),
            _ => None,
        }
    } else {
        BreakBetween::from_ident(text).and_then(BreakBetween::legacy)
    };
    Some(legacy.unwrap_or_default().to_owned())
}

/// `scroll-snap-type`: `none | [ x | y | block | inline | both ] [ mandatory | proximity ]?`
/// (CSS Scroll Snap 1 §4.1). Without a strictness the value is `proximity`.
fn parse_snap_type(p: &mut Parser<'_>) -> ParseResult<Option<SnapType>> {
    if p.expect_ident_matching("none").is_ok() {
        return Ok(None);
    }
    let axis = keyword(p, SnapAxis::from_ident)?;
    let strictness = p.try_parse(|p| p.expect_one_of(&[("mandatory", true), ("proximity", false)]));
    Ok(Some(SnapType {
        axis,
        mandatory: strictness.unwrap_or(false),
    }))
}

/// The computed text of `scroll-snap-type`: Chromium 148 leaves out `proximity`.
fn snap_type_text(v: SnapType) -> String {
    let axis = v.axis.as_str();
    if v.mandatory {
        format!("{axis} mandatory")
    } else {
        axis.to_owned()
    }
}

/// `auto` (`None`) or a value.
fn auto_or<T>(
    p: &mut Parser<'_>,
    f: impl FnOnce(&mut Parser<'_>) -> ParseResult<T>,
) -> ParseResult<Option<T>> {
    if p.expect_ident_matching("auto").is_ok() {
        return Ok(None);
    }
    f(p).map(Some)
}

/// `auto | stable && both-edges?` (CSS Overflow 4 §3.2).
fn parse_scrollbar_gutter(p: &mut Parser<'_>) -> ParseResult<ScrollbarGutter> {
    if p.expect_ident_matching("auto").is_ok() {
        return Ok(ScrollbarGutter::Auto);
    }
    let before = p.expect_ident_matching("both-edges").is_ok();
    p.expect_ident_matching("stable")?;
    let both = before || p.expect_ident_matching("both-edges").is_ok();
    Ok(if both {
        ScrollbarGutter::StableBothEdges
    } else {
        ScrollbarGutter::Stable
    })
}

/// `normal | [ fill || stroke || markers ]` (SVG 2 §13.5). The parts that are not named
/// follow in the order fill, stroke, markers.
fn parse_paint_order(p: &mut Parser<'_>) -> ParseResult<PaintOrder> {
    const PARTS: [(&str, u8); 3] = [("fill", 0), ("stroke", 1), ("markers", 2)];
    if p.expect_ident_matching("normal").is_ok() {
        return Ok(PaintOrder::Normal);
    }
    let mut order = vec![p.expect_one_of(&PARTS)?];
    while let Ok(part) = p.expect_one_of(&PARTS) {
        if order.contains(&part) {
            return Err(ParseError::Invalid);
        }
        order.push(part);
    }
    let missing: Vec<u8> = (0..3).filter(|part| !order.contains(part)).collect();
    order.extend(missing);
    Ok(match order.as_slice() {
        [0, 1, ..] => PaintOrder::Fill,
        [0, ..] => PaintOrder::FillMarkers,
        [1, 0, ..] => PaintOrder::Stroke,
        [1, ..] => PaintOrder::StrokeMarkers,
        [2, 0, ..] => PaintOrder::Markers,
        _ => PaintOrder::MarkersStroke,
    })
}

/// `auto | none | [ <string> <string> ]+`.
fn parse_quotes(p: &mut Parser<'_>) -> ParseResult<Quotes> {
    if p.expect_ident_matching("auto").is_ok() {
        return Ok(Quotes::Auto);
    }
    if p.expect_ident_matching("none").is_ok() {
        return Ok(Quotes::None);
    }
    let mut pairs: Vec<[Arc<str>; 2]> = Vec::new();
    while let Ok(open) = p.expect_string().map(Arc::from) {
        pairs.push([open, Arc::from(p.expect_string()?)]);
    }
    if pairs.is_empty() {
        return Err(ParseError::Invalid);
    }
    Ok(Quotes::Pairs(Arc::from(pairs)))
}

fn quoted(text: &str) -> String {
    let mut out = String::new();
    swb_css::serialize_string(text, &mut out);
    out
}

fn quotes_text(v: &Quotes) -> String {
    match v {
        Quotes::Auto => "auto".to_owned(),
        Quotes::None => "none".to_owned(),
        Quotes::Pairs(pairs) => {
            let mut out = String::new();
            for mark in pairs.iter().flatten() {
                if !out.is_empty() {
                    out.push(' ');
                }
                swb_css::serialize_string(mark, &mut out);
            }
            out
        }
    }
}

/// The computed slice: a number is a whole number of px, rounded half up (Chromium 148 writes
/// `1` for `.5`, `2` for `1.5` and `0` for `1e-9`).
fn rounded_slice(mut slice: BorderImageSlice) -> BorderImageSlice {
    for edge in &mut slice.edges {
        if let SliceEdge::Number(n) = edge {
            *n = (*n + 0.5).floor();
        }
    }
    slice
}

#[cfg(test)]
mod tests {
    use swb_css::parse_component_values;

    use super::*;

    fn initial() -> ComputedStyle {
        ComputedStyle::initial().as_ref().clone()
    }

    /// The computed text of the longhand `name` for the declaration `css`.
    fn computed(name: &str, css: &str) -> Option<String> {
        declared_text(name, &parse_component_values(css))
    }

    /// A longhand without a parser, a text or a computed value would be silent: the matches
    /// above end in `_`.
    #[test]
    fn every_longhand_has_a_grammar_and_a_text() {
        for &id in LonghandId::ALL.iter().filter(|id| id.is_rare()) {
            let initial = text(&initial(), id).unwrap_or_else(|| panic!("text of {}", id.name()));
            assert_eq!(
                computed(id.name(), &initial).as_deref(),
                Some(initial.as_str()),
                "{}",
                id.name()
            );
        }
    }

    #[test]
    fn equal_records_stay_shared() {
        let mut parent = initial();
        update(&mut parent.rare_inherited, |r| r.orphans = 5);
        let mut child = parent.clone();
        update(&mut child.rare_inherited, |r| r.orphans = 5);
        let (a, b) = (
            parent.rare_inherited.expect("a record"),
            child.rare_inherited.expect("a record"),
        );
        assert!(Arc::ptr_eq(&a, &b));
    }

    #[test]
    fn records_that_are_initial_again_are_dropped() {
        let mut a = initial();
        a.rare = Some(Arc::new(RareStyle {
            scrollbar_gutter: ScrollbarGutter::Stable,
            ..RareStyle::default()
        }));
        assert!(a.rare.is_some() && a != initial());
        LonghandId::ScrollbarGutter.copy_value(&initial(), &mut a);
        assert!(a.rare.is_none());
        assert_eq!(a, initial());
    }

    #[test]
    fn a_style_without_values_pays_two_empty_pointers() {
        let s = initial();
        assert!(s.rare.is_none() && s.rare_inherited.is_none());
        assert_eq!(s.rare(), &RareStyle::default());
        assert_eq!(s.rare_inherited(), &RareInherited::default());
    }

    #[test]
    fn grammar_as_in_chromium_148() {
        let is = |name: &str, css: &str, out: Option<&str>| {
            assert_eq!(computed(name, css).as_deref(), out, "{name}: {css}");
        };
        is("paint-order", "stroke fill", Some("stroke"));
        is("paint-order", "fill stroke markers", Some("fill"));
        is("paint-order", "markers stroke fill", Some("markers stroke"));
        is("paint-order", "normal fill", None);
        is(
            "scrollbar-gutter",
            "both-edges stable",
            Some("stable both-edges"),
        );
        is("scrollbar-gutter", "both-edges", None);
        is("quotes", "'a' \"b\"", Some("\"a\" \"b\""));
        is("quotes", "\"a\"", None);
        is("break-before", "always", None);
        is("break-inside", "page", None);
        is("text-align-last", "match-parent", None);
        is("scrollbar-color", "red", None);
        is(
            "scrollbar-color",
            "red blue",
            Some("rgb(255, 0, 0) rgb(0, 0, 255)"),
        );
        is("background-blend-mode", "plus-lighter", None);
        is(
            "background-blend-mode",
            "multiply,screen",
            Some("multiply, screen"),
        );
        // The grammar of the scroll snap properties (`tools/probes/scroll-snap.json`).
        is("scroll-snap-type", "x proximity", Some("x"));
        is("scroll-snap-type", "X MANDATORY", Some("x mandatory"));
        is(
            "scroll-snap-type",
            "inline mandatory",
            Some("inline mandatory"),
        );
        is("scroll-snap-type", "both mandatory", Some("both mandatory"));
        is("scroll-snap-type", "none", Some("none"));
        for invalid in [
            "mandatory x",
            "mandatory",
            "none mandatory",
            "x y",
            "x, y",
            "1px",
        ] {
            is("scroll-snap-type", invalid, None);
        }
        is("scroll-snap-align", "start start", Some("start"));
        is("scroll-snap-align", "center center", Some("center"));
        is("scroll-snap-align", "none center", Some("none center"));
        is("scroll-snap-align", "START", Some("start"));
        for invalid in ["start center end", "left", "top", "start, end", "1px"] {
            is("scroll-snap-align", invalid, None);
        }
        is("scroll-snap-stop", "always", Some("always"));
        is("scroll-snap-stop", "ALWAYS", Some("always"));
        is("scroll-snap-stop", "never", None);
        is("scroll-snap-stop", "normal always", None);
        is("orphans", "0", None);
        is("orphans", "99999999999", Some("2147483647"));
    }

    #[test]
    fn columns_as_in_chrome_159() {
        let is = |name: &str, css: &str, out: Option<&str>| {
            assert_eq!(computed(name, css).as_deref(), out, "{name}: {css}");
        };
        is("column-fill", "balance-all", None);
        is("column-fill", "AUTO", Some("auto"));
        is("column-span", "2", None);
        is("column-span", "all", Some("all"));
        is("column-rule-width", "2.5px", Some("2px"));
        is("column-rule-width", "thick", Some("5px"));
        is("column-rule-width", "-1px", None);
        is("column-rule-style", "double", Some("double"));
        is("column-rule-color", "auto", None);
        is("font-kerning", "none", Some("none"));
    }
}
