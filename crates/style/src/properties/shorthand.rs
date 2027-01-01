//! Shorthand properties: parsing into longhand declarations.
//!
//! Each shorthand sets all of its longhands; omitted parts get their
//! initial values. Logical shorthands (`margin-block`, `border-inline`,
//! ...) map to physical sides for horizontal, left-to-right text.

use std::sync::Arc;

use swb_css::{ParseError, Parser};

use super::effects;
use super::ids::{LonghandId, LonghandValue};
use super::inert::{scroll_margin, scroll_padding};
use super::longhand::{
    AlignKind, keyword, lp_or_auto, non_negative_length, padding, parse_alignment,
    parse_background_repeat, parse_background_size, parse_bg_position, parse_border_style,
    parse_box, parse_clip_box, parse_column_count, parse_column_width, parse_contain_intrinsic,
    parse_container_name, parse_flex_basis, parse_font_family, parse_font_size, parse_font_stretch,
    parse_font_style, parse_font_weight, parse_gap, parse_image_or_none, parse_line_height,
    parse_line_width, parse_list_style_type, parse_outline_color, parse_outline_style,
    parse_text_decoration_line, parse_text_wrap_mode, parse_white_space_collapse,
};
use super::specified::{
    SpecifiedBackgroundSize, SpecifiedFlexBasis, SpecifiedFontSize, SpecifiedFontWeight,
    SpecifiedLineHeight, SpecifiedPosition, SpecifiedSize,
};
use crate::animation::timeline::values as timelines;
use crate::parse::color::parse_color;
use crate::parse::grid;
use crate::parse::image::{SpecifiedImage, looks_like_image, parse_image};
use crate::parse::length::{LengthOptions, parse_length_percentage};
use crate::parse::{ParseResult, ParserContext, parse_non_negative_number};
use crate::values::{
    BackgroundAttachment, BackgroundBox, BackgroundRepeatKeyword, BorderStyle, Color,
    ContainerType, FlexDirection, FlexWrap, FontFamily, FontKerning, FontStyle, FontVariantCaps,
    GenericFamily, Length, ListStylePosition, ListStyleType, OutlineStyle, Overflow, Rgba,
    SpecifiedLengthPercentage as Lp, TextDecorationLine, TextDecorationStyle, TextWrapStyle,
    WhiteSpace,
};

macro_rules! shorthands {
    ($($id:ident $name:literal [$($longhand:ident),+];)+) => {
        /// A shorthand property.
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
        pub(crate) enum ShorthandId {
            $($id),+
        }

        impl ShorthandId {
            /// Looks up a shorthand by its CSS name (lowercase).
            pub(crate) fn from_name(name: &str) -> Option<Self> {
                match name {
                    $($name => Some(ShorthandId::$id),)+
                    _ => None,
                }
            }

            /// The longhands that this shorthand sets.
            pub(crate) fn longhands(self) -> &'static [LonghandId] {
                match self {
                    $(ShorthandId::$id => &[$(LonghandId::$longhand),+]),+
                }
            }
        }
    };
}

shorthands! {
    Margin "margin" [MarginTop, MarginRight, MarginBottom, MarginLeft];
    MarginBlock "margin-block" [MarginTop, MarginBottom];
    MarginInline "margin-inline" [MarginLeft, MarginRight];
    Padding "padding" [PaddingTop, PaddingRight, PaddingBottom, PaddingLeft];
    PaddingBlock "padding-block" [PaddingTop, PaddingBottom];
    PaddingInline "padding-inline" [PaddingLeft, PaddingRight];
    Inset "inset" [Top, Right, Bottom, Left];
    InsetBlock "inset-block" [Top, Bottom];
    InsetInline "inset-inline" [Left, Right];
    ScrollMargin "scroll-margin" [
        ScrollMarginTop, ScrollMarginRight, ScrollMarginBottom, ScrollMarginLeft
    ];
    ScrollMarginBlock "scroll-margin-block" [ScrollMarginTop, ScrollMarginBottom];
    ScrollMarginInline "scroll-margin-inline" [ScrollMarginLeft, ScrollMarginRight];
    ScrollPadding "scroll-padding" [
        ScrollPaddingTop, ScrollPaddingRight, ScrollPaddingBottom, ScrollPaddingLeft
    ];
    ScrollPaddingBlock "scroll-padding-block" [ScrollPaddingTop, ScrollPaddingBottom];
    ScrollPaddingInline "scroll-padding-inline" [ScrollPaddingLeft, ScrollPaddingRight];
    Border "border" [
        BorderTopWidth, BorderRightWidth, BorderBottomWidth, BorderLeftWidth,
        BorderTopStyle, BorderRightStyle, BorderBottomStyle, BorderLeftStyle,
        BorderTopColor, BorderRightColor, BorderBottomColor, BorderLeftColor,
        BorderImageSource, BorderImageSlice, BorderImageWidth, BorderImageOutset, BorderImageRepeat
    ];
    BorderImage "border-image" [
        BorderImageSource, BorderImageSlice, BorderImageWidth, BorderImageOutset, BorderImageRepeat
    ];
    WebkitBorderImage "-webkit-border-image" [
        BorderImageSource, BorderImageSlice, BorderImageWidth, BorderImageOutset, BorderImageRepeat
    ];
    BorderTop "border-top" [BorderTopWidth, BorderTopStyle, BorderTopColor];
    BorderRight "border-right" [BorderRightWidth, BorderRightStyle, BorderRightColor];
    BorderBottom "border-bottom" [BorderBottomWidth, BorderBottomStyle, BorderBottomColor];
    BorderLeft "border-left" [BorderLeftWidth, BorderLeftStyle, BorderLeftColor];
    BorderBlock "border-block" [
        BorderTopWidth, BorderBottomWidth, BorderTopStyle, BorderBottomStyle,
        BorderTopColor, BorderBottomColor
    ];
    BorderInline "border-inline" [
        BorderLeftWidth, BorderRightWidth, BorderLeftStyle, BorderRightStyle,
        BorderLeftColor, BorderRightColor
    ];
    BorderWidth "border-width" [BorderTopWidth, BorderRightWidth, BorderBottomWidth, BorderLeftWidth];
    BorderStyle "border-style" [BorderTopStyle, BorderRightStyle, BorderBottomStyle, BorderLeftStyle];
    BorderColor "border-color" [BorderTopColor, BorderRightColor, BorderBottomColor, BorderLeftColor];
    BorderBlockWidth "border-block-width" [BorderTopWidth, BorderBottomWidth];
    BorderBlockStyle "border-block-style" [BorderTopStyle, BorderBottomStyle];
    BorderBlockColor "border-block-color" [BorderTopColor, BorderBottomColor];
    BorderInlineWidth "border-inline-width" [BorderLeftWidth, BorderRightWidth];
    BorderInlineStyle "border-inline-style" [BorderLeftStyle, BorderRightStyle];
    BorderInlineColor "border-inline-color" [BorderLeftColor, BorderRightColor];
    BorderRadius "border-radius" [
        BorderTopLeftRadius, BorderTopRightRadius, BorderBottomRightRadius, BorderBottomLeftRadius
    ];
    BorderSpacing "border-spacing" [BorderSpacingHorizontal, BorderSpacingVertical];
    Outline "outline" [OutlineColor, OutlineStyle, OutlineWidth];
    Background "background" [
        BackgroundColor, BackgroundImage, BackgroundPositionX, BackgroundPositionY,
        BackgroundSize, BackgroundRepeat, BackgroundAttachment, BackgroundOrigin, BackgroundClip
    ];
    BackgroundPosition "background-position" [BackgroundPositionX, BackgroundPositionY];
    Mask "mask" [
        MaskImage, MaskPositionX, MaskPositionY, MaskSize, MaskRepeat, MaskOrigin, MaskClip,
        MaskComposite, MaskMode
    ];
    WebkitMask "-webkit-mask" [
        MaskImage, MaskPositionX, MaskPositionY, MaskSize, MaskRepeat, MaskOrigin, MaskClip,
        MaskComposite, MaskMode
    ];
    MaskPosition "mask-position" [MaskPositionX, MaskPositionY];
    WebkitMaskPosition "-webkit-mask-position" [MaskPositionX, MaskPositionY];
    WebkitMaskOrigin "-webkit-mask-origin" [MaskOrigin];
    WebkitMaskClip "-webkit-mask-clip" [MaskClip];
    WebkitMaskComposite "-webkit-mask-composite" [MaskComposite];
    Font "font" [
        FontStyle, FontVariantCaps, FontVariantLigatures, FontVariantNumeric, FontWeight,
        FontStretch, FontSize, LineHeight, FontFamily, FontVariationSettings, FontFeatureSettings,
        FontKerning, FontOpticalSizing
    ];
    FontVariant "font-variant" [FontVariantLigatures, FontVariantCaps, FontVariantNumeric];
    Marker "marker" [MarkerStart, MarkerMid, MarkerEnd];
    ListStyle "list-style" [ListStyleType, ListStylePosition, ListStyleImage];
    TextDecoration "text-decoration" [TextDecorationLine, TextDecorationStyle, TextDecorationColor];
    TextWrap "text-wrap" [TextWrapMode, TextWrapStyle];
    WhiteSpace "white-space" [WhiteSpaceCollapse, TextWrapMode];
    WebkitTextStroke "-webkit-text-stroke" [TextStrokeWidth, TextStrokeColor];
    CornerShape "corner-shape" [
        CornerTopLeftShape, CornerTopRightShape, CornerBottomRightShape, CornerBottomLeftShape
    ];
    Flex "flex" [FlexGrow, FlexShrink, FlexBasis];
    FlexFlow "flex-flow" [FlexDirection, FlexWrap];
    Gap "gap" [RowGap, ColumnGap];
    Columns "columns" [ColumnWidth, ColumnCount];
    ColumnRule "column-rule" [ColumnRuleWidth, ColumnRuleStyle, ColumnRuleColor];
    Overflow "overflow" [OverflowX, OverflowY];
    OverscrollBehavior "overscroll-behavior" [OverscrollBehaviorX, OverscrollBehaviorY];
    ContainIntrinsicSize "contain-intrinsic-size" [ContainIntrinsicWidth, ContainIntrinsicHeight];
    Container "container" [ContainerName, ContainerType];
    PlaceContent "place-content" [AlignContent, JustifyContent];
    PlaceItems "place-items" [AlignItems, JustifyItems];
    PlaceSelf "place-self" [AlignSelf, JustifySelf];
    GridRow "grid-row" [GridRowStart, GridRowEnd];
    GridColumn "grid-column" [GridColumnStart, GridColumnEnd];
    GridArea "grid-area" [GridRowStart, GridColumnStart, GridRowEnd, GridColumnEnd];
    Transition "transition" [
        TransitionProperty, TransitionDuration, TransitionTimingFunction, TransitionDelay,
        TransitionBehavior
    ];
    Animation "animation" [
        AnimationDuration, AnimationTimingFunction, AnimationDelay, AnimationIterationCount,
        AnimationDirection, AnimationFillMode, AnimationPlayState, AnimationName,
        AnimationTimeline, AnimationRangeStart, AnimationRangeEnd
    ];
    AnimationRange "animation-range" [AnimationRangeStart, AnimationRangeEnd];
    ScrollTimeline "scroll-timeline" [ScrollTimelineName, ScrollTimelineAxis];
    ViewTimeline "view-timeline" [ViewTimelineName, ViewTimelineAxis, ViewTimelineInset];
    GridTemplate "grid-template" [GridTemplateRows, GridTemplateColumns, GridTemplateAreas];
    Grid "grid" [
        GridTemplateRows, GridTemplateColumns, GridTemplateAreas, GridAutoRows, GridAutoColumns,
        GridAutoFlow
    ];
}

impl ShorthandId {
    /// The shorthand for an alias name (`grid-gap`, logical border
    /// shorthands, prefixed names).
    pub(crate) fn from_alias(name: &str) -> Option<Self> {
        Some(match name {
            "grid-gap" => ShorthandId::Gap,
            "border-block-start" => ShorthandId::BorderTop,
            "border-block-end" => ShorthandId::BorderBottom,
            "border-inline-start" => ShorthandId::BorderLeft,
            "border-inline-end" => ShorthandId::BorderRight,
            "-webkit-columns" => ShorthandId::Columns,
            "-webkit-column-rule" => ShorthandId::ColumnRule,
            "-webkit-flex" => ShorthandId::Flex,
            "-webkit-flex-flow" => ShorthandId::FlexFlow,
            "-webkit-transition" => ShorthandId::Transition,
            "-webkit-animation" => ShorthandId::Animation,
            "-webkit-border-image" => ShorthandId::BorderImage,
            "-webkit-border-radius" | "-moz-border-radius" => ShorthandId::BorderRadius,
            _ => return None,
        })
    }

    /// Parses the whole value and appends the longhand values to `out`.
    pub(crate) fn parse(
        self,
        p: &mut Parser<'_>,
        cx: &ParserContext,
        out: &mut Vec<LonghandValue>,
    ) -> ParseResult<()> {
        p.parse_entirely(|p| {
            use ShorthandId as S;
            match self {
                S::Margin
                | S::MarginBlock
                | S::MarginInline
                | S::Padding
                | S::PaddingBlock
                | S::PaddingInline
                | S::Inset
                | S::InsetBlock
                | S::InsetInline => parse_box_shorthand(self, p, cx, out),
                S::ScrollMargin
                | S::ScrollMarginBlock
                | S::ScrollMarginInline
                | S::ScrollPadding
                | S::ScrollPaddingBlock
                | S::ScrollPaddingInline => parse_scroll_shorthand(self, p, out),
                S::Border
                | S::BorderTop
                | S::BorderRight
                | S::BorderBottom
                | S::BorderLeft
                | S::BorderBlock
                | S::BorderInline
                | S::BorderWidth
                | S::BorderStyle
                | S::BorderColor
                | S::BorderBlockWidth
                | S::BorderBlockStyle
                | S::BorderBlockColor
                | S::BorderInlineWidth
                | S::BorderInlineStyle
                | S::BorderInlineColor
                | S::BorderImage
                | S::WebkitBorderImage => parse_border_shorthand(self, p, cx, out),
                S::GridRow | S::GridColumn | S::GridArea | S::GridTemplate | S::Grid => {
                    parse_grid_shorthand(self, p, out)
                }
                S::Flex
                | S::FlexFlow
                | S::Gap
                | S::Columns
                | S::ColumnRule
                | S::Overflow
                | S::OverscrollBehavior
                | S::ContainIntrinsicSize
                | S::Container
                | S::PlaceContent
                | S::PlaceItems
                | S::PlaceSelf => parse_layout_shorthand(self, p, out),
                // No `_` arm: a new shorthand must be added to a group.
                S::BorderRadius
                | S::BorderSpacing
                | S::Outline
                | S::Background
                | S::BackgroundPosition
                | S::Mask
                | S::WebkitMask
                | S::MaskPosition
                | S::WebkitMaskPosition
                | S::WebkitMaskOrigin
                | S::WebkitMaskClip
                | S::WebkitMaskComposite
                | S::Font
                | S::FontVariant
                | S::ListStyle
                | S::TextDecoration
                | S::TextWrap
                | S::WhiteSpace
                | S::WebkitTextStroke
                | S::CornerShape => parse_paint_shorthand(self, p, cx, out),
                S::Transition => crate::animation::transition_properties::parse_transition(p, out),
                S::Animation => crate::animation::properties::parse_animation(p, out),
                S::AnimationRange => crate::animation::properties::parse_animation_range(p, out),
                S::Marker => parse_marker_shorthand(p, out),
                S::ScrollTimeline => {
                    let items = p.parse_comma_separated(timelines::parse_scroll_timeline)?;
                    let (names, axes): (Vec<_>, Vec<_>) = items.into_iter().unzip();
                    out.push(LonghandValue::ScrollTimelineName(names.into()));
                    out.push(LonghandValue::ScrollTimelineAxis(axes.into()));
                    Ok(())
                }
                S::ViewTimeline => {
                    let items = p.parse_comma_separated(timelines::parse_view_timeline)?;
                    out.push(LonghandValue::ViewTimelineName(
                        items.iter().map(|i| i.0.clone()).collect(),
                    ));
                    out.push(LonghandValue::ViewTimelineAxis(
                        items.iter().map(|i| i.1).collect(),
                    ));
                    out.push(LonghandValue::ViewTimelineInset(
                        items.into_iter().map(|i| i.2).collect(),
                    ));
                    Ok(())
                }
            }
        })
    }
}

/// `marker`: one value for the three longhands.
fn parse_marker_shorthand(p: &mut Parser<'_>, out: &mut Vec<LonghandValue>) -> ParseResult<()> {
    let marker = super::svg::parse_marker(p)?;
    out.push(LonghandValue::MarkerStart(marker.clone()));
    out.push(LonghandValue::MarkerMid(marker.clone()));
    out.push(LonghandValue::MarkerEnd(marker));
    Ok(())
}

/// Parses the margin, padding and inset shorthands.
fn parse_box_shorthand(
    id: ShorthandId,
    p: &mut Parser<'_>,
    cx: &ParserContext,
    out: &mut Vec<LonghandValue>,
) -> ParseResult<()> {
    use ShorthandId as S;
    let quirks = cx.quirks;
    match id {
        S::Margin => four_sides(p, out, |p| lp_or_auto(p, quirks), margin_values),
        S::MarginBlock => two_sides(
            p,
            out,
            |p| lp_or_auto(p, false),
            |[a, b]| vec![LonghandValue::MarginTop(a), LonghandValue::MarginBottom(b)],
        ),
        S::MarginInline => two_sides(
            p,
            out,
            |p| lp_or_auto(p, false),
            |[a, b]| vec![LonghandValue::MarginLeft(a), LonghandValue::MarginRight(b)],
        ),
        S::Padding => four_sides(
            p,
            out,
            |p| padding(p, quirks),
            |[t, r, b, l]| {
                vec![
                    LonghandValue::PaddingTop(t),
                    LonghandValue::PaddingRight(r),
                    LonghandValue::PaddingBottom(b),
                    LonghandValue::PaddingLeft(l),
                ]
            },
        ),
        S::PaddingBlock => two_sides(
            p,
            out,
            |p| padding(p, false),
            |[a, b]| {
                vec![
                    LonghandValue::PaddingTop(a),
                    LonghandValue::PaddingBottom(b),
                ]
            },
        ),
        S::PaddingInline => two_sides(
            p,
            out,
            |p| padding(p, false),
            |[a, b]| {
                vec![
                    LonghandValue::PaddingLeft(a),
                    LonghandValue::PaddingRight(b),
                ]
            },
        ),
        S::Inset => four_sides(
            p,
            out,
            |p| lp_or_auto(p, false),
            |[t, r, b, l]| {
                vec![
                    LonghandValue::Top(t),
                    LonghandValue::Right(r),
                    LonghandValue::Bottom(b),
                    LonghandValue::Left(l),
                ]
            },
        ),
        S::InsetBlock => two_sides(
            p,
            out,
            |p| lp_or_auto(p, false),
            |[a, b]| vec![LonghandValue::Top(a), LonghandValue::Bottom(b)],
        ),
        S::InsetInline => two_sides(
            p,
            out,
            |p| lp_or_auto(p, false),
            |[a, b]| vec![LonghandValue::Left(a), LonghandValue::Right(b)],
        ),
        _ => Err(ParseError::Invalid),
    }
}

/// Parses the scroll margin and scroll padding shorthands.
fn parse_scroll_shorthand(
    id: ShorthandId,
    p: &mut Parser<'_>,
    out: &mut Vec<LonghandValue>,
) -> ParseResult<()> {
    use ShorthandId as S;
    match id {
        S::ScrollMargin => four_sides(p, out, scroll_margin, |[t, r, b, l]| {
            vec![
                LonghandValue::ScrollMarginTop(t),
                LonghandValue::ScrollMarginRight(r),
                LonghandValue::ScrollMarginBottom(b),
                LonghandValue::ScrollMarginLeft(l),
            ]
        }),
        S::ScrollMarginBlock => two_sides(p, out, scroll_margin, |[a, b]| {
            vec![
                LonghandValue::ScrollMarginTop(a),
                LonghandValue::ScrollMarginBottom(b),
            ]
        }),
        S::ScrollMarginInline => two_sides(p, out, scroll_margin, |[a, b]| {
            vec![
                LonghandValue::ScrollMarginLeft(a),
                LonghandValue::ScrollMarginRight(b),
            ]
        }),
        S::ScrollPadding => four_sides(p, out, scroll_padding, |[t, r, b, l]| {
            vec![
                LonghandValue::ScrollPaddingTop(t),
                LonghandValue::ScrollPaddingRight(r),
                LonghandValue::ScrollPaddingBottom(b),
                LonghandValue::ScrollPaddingLeft(l),
            ]
        }),
        S::ScrollPaddingBlock => two_sides(p, out, scroll_padding, |[a, b]| {
            vec![
                LonghandValue::ScrollPaddingTop(a),
                LonghandValue::ScrollPaddingBottom(b),
            ]
        }),
        S::ScrollPaddingInline => two_sides(p, out, scroll_padding, |[a, b]| {
            vec![
                LonghandValue::ScrollPaddingLeft(a),
                LonghandValue::ScrollPaddingRight(b),
            ]
        }),
        _ => Err(ParseError::Invalid),
    }
}

/// Parses the border shorthands.
fn parse_border_shorthand(
    id: ShorthandId,
    p: &mut Parser<'_>,
    cx: &ParserContext,
    out: &mut Vec<LonghandValue>,
) -> ParseResult<()> {
    use ShorthandId as S;
    let quirks = cx.quirks;
    match id {
        S::Border => {
            let (w, s, c) = parse_border_side(p)?;
            for side in Side::ALL {
                out.extend(side.border(w.clone(), s, c));
            }
            out.extend(super::border_image::initial_values());
            Ok(())
        }
        S::BorderImage => super::border_image::parse_shorthand(p, cx, false, out),
        S::WebkitBorderImage => super::border_image::parse_shorthand(p, cx, true, out),
        S::BorderTop | S::BorderRight | S::BorderBottom | S::BorderLeft => {
            let side = match id {
                S::BorderTop => Side::Top,
                S::BorderRight => Side::Right,
                S::BorderBottom => Side::Bottom,
                _ => Side::Left,
            };
            let (w, s, c) = parse_border_side(p)?;
            out.extend(side.border(w, s, c));
            Ok(())
        }
        S::BorderBlock | S::BorderInline => {
            let sides = if id == S::BorderBlock {
                [Side::Top, Side::Bottom]
            } else {
                [Side::Left, Side::Right]
            };
            let (w, s, c) = parse_border_side(p)?;
            for side in sides {
                out.extend(side.border(w.clone(), s, c));
            }
            Ok(())
        }
        S::BorderWidth => four_sides(
            p,
            out,
            |p| parse_line_width(p, quirks),
            |v| Side::zip(v, Side::width),
        ),
        S::BorderStyle => four_sides(p, out, parse_border_style, |v| Side::zip(v, Side::style)),
        S::BorderColor => four_sides(p, out, parse_color, |v| Side::zip(v, Side::color)),
        S::BorderBlockWidth => two_sides(
            p,
            out,
            |p| parse_line_width(p, false),
            |[a, b]| vec![Side::Top.width(a), Side::Bottom.width(b)],
        ),
        S::BorderBlockStyle => two_sides(p, out, parse_border_style, |[a, b]| {
            vec![Side::Top.style(a), Side::Bottom.style(b)]
        }),
        S::BorderBlockColor => two_sides(p, out, parse_color, |[a, b]| {
            vec![Side::Top.color(a), Side::Bottom.color(b)]
        }),
        S::BorderInlineWidth => two_sides(
            p,
            out,
            |p| parse_line_width(p, false),
            |[a, b]| vec![Side::Left.width(a), Side::Right.width(b)],
        ),
        S::BorderInlineStyle => two_sides(p, out, parse_border_style, |[a, b]| {
            vec![Side::Left.style(a), Side::Right.style(b)]
        }),
        S::BorderInlineColor => two_sides(p, out, parse_color, |[a, b]| {
            vec![Side::Left.color(a), Side::Right.color(b)]
        }),
        _ => Err(ParseError::Invalid),
    }
}

/// Parses the border radius and spacing, outline, background, mask, font,
/// list style and text decoration shorthands.
fn parse_paint_shorthand(
    id: ShorthandId,
    p: &mut Parser<'_>,
    cx: &ParserContext,
    out: &mut Vec<LonghandValue>,
) -> ParseResult<()> {
    use ShorthandId as S;
    let quirks = cx.quirks;
    match id {
        S::BorderRadius => parse_border_radius(p, out),
        S::BorderSpacing => {
            let h = non_negative_length(p, quirks)?;
            let v = non_negative_length(p, quirks).unwrap_or_else(|_| h.clone());
            out.push(LonghandValue::BorderSpacingHorizontal(h));
            out.push(LonghandValue::BorderSpacingVertical(v));
            Ok(())
        }
        S::Outline => parse_outline(p, out),
        S::Background => parse_background(p, cx, out),
        S::BackgroundPosition => {
            let positions: Vec<(SpecifiedPosition, SpecifiedPosition)> =
                p.parse_comma_separated(|p| parse_bg_position(p, quirks))?;
            let (x, y): (Vec<_>, Vec<_>) = positions.into_iter().unzip();
            out.push(LonghandValue::BackgroundPositionX(Arc::from(x)));
            out.push(LonghandValue::BackgroundPositionY(Arc::from(y)));
            Ok(())
        }
        S::Mask
        | S::WebkitMask
        | S::MaskPosition
        | S::WebkitMaskPosition
        | S::WebkitMaskOrigin
        | S::WebkitMaskClip
        | S::WebkitMaskComposite => super::mask::parse_shorthand(id, p, cx, out),
        S::Font => parse_font(p, out),
        S::FontVariant => parse_font_variant(p, out),
        S::ListStyle => parse_list_style(p, cx, out),
        S::TextDecoration => parse_text_decoration(p, out),
        S::TextWrap => parse_text_wrap(p, out),
        S::WhiteSpace => parse_white_space(p, out),
        S::WebkitTextStroke => parse_text_stroke(p, out),
        S::CornerShape => four_sides(p, out, effects::parse_corner_shape, |[a, b, c, d]| {
            vec![
                LonghandValue::CornerTopLeftShape(a),
                LonghandValue::CornerTopRightShape(b),
                LonghandValue::CornerBottomRightShape(c),
                LonghandValue::CornerBottomLeftShape(d),
            ]
        }),
        _ => Err(ParseError::Invalid),
    }
}

/// Parses the flex, gap, columns, overflow and alignment shorthands.
fn parse_layout_shorthand(
    id: ShorthandId,
    p: &mut Parser<'_>,
    out: &mut Vec<LonghandValue>,
) -> ParseResult<()> {
    use ShorthandId as S;
    match id {
        S::Flex => parse_flex(p, out),
        S::FlexFlow => parse_flex_flow(p, out),
        S::Gap => {
            let row = parse_gap(p)?;
            let column = if p.is_exhausted() {
                row.clone()
            } else {
                parse_gap(p)?
            };
            out.push(LonghandValue::RowGap(row));
            out.push(LonghandValue::ColumnGap(column));
            Ok(())
        }
        S::Columns => parse_columns(p, out),
        S::ColumnRule => parse_column_rule(p, out),
        // `<'container-name'> [ / <'container-type'> ]?`
        // <https://www.w3.org/TR/css-contain-3/#container-shorthand>
        S::Container => {
            let name = parse_container_name(p)?;
            let ty = if p.expect_delim('/').is_ok() {
                keyword(p, ContainerType::from_ident)?
            } else {
                ContainerType::Normal
            };
            out.push(LonghandValue::ContainerName(name));
            out.push(LonghandValue::ContainerType(ty));
            Ok(())
        }
        S::ContainIntrinsicSize => {
            let quirky = false;
            let width = parse_contain_intrinsic(p, quirky)?;
            // A lone `auto` after the first value is accepted and ignored,
            // as in Chromium 148 (`10px auto` is `10px 10px`).
            let height = if p.is_exhausted() {
                width.clone()
            } else if let Ok(height) = p.try_parse(|p| parse_contain_intrinsic(p, quirky)) {
                height
            } else if p.expect_ident_matching("auto").is_ok() {
                width.clone()
            } else {
                return Err(ParseError::Invalid);
            };
            out.push(LonghandValue::ContainIntrinsicWidth(width));
            out.push(LonghandValue::ContainIntrinsicHeight(height));
            Ok(())
        }
        S::Overflow => {
            let x = keyword(p, Overflow::from_ident)?;
            let y = keyword(p, Overflow::from_ident).unwrap_or(x);
            out.push(LonghandValue::OverflowX(x));
            out.push(LonghandValue::OverflowY(y));
            Ok(())
        }
        S::OverscrollBehavior => {
            let x = keyword(p, crate::values::OverscrollBehavior::from_ident)?;
            let y = keyword(p, crate::values::OverscrollBehavior::from_ident).unwrap_or(x);
            out.push(LonghandValue::OverscrollBehaviorX(x));
            out.push(LonghandValue::OverscrollBehaviorY(y));
            Ok(())
        }
        S::PlaceContent => {
            let align = parse_alignment(p, AlignKind::AlignContent)?;
            let justify = if p.is_exhausted() {
                if align == crate::values::Alignment::Baseline {
                    crate::values::Alignment::Start
                } else {
                    align
                }
            } else {
                parse_alignment(p, AlignKind::JustifyContent)?
            };
            out.push(LonghandValue::AlignContent(align));
            out.push(LonghandValue::JustifyContent(justify));
            Ok(())
        }
        // An omitted second value copies the first (CSS Align 3
        // §6.3, §6.1).
        S::PlaceItems => {
            let align = parse_alignment(p, AlignKind::AlignItems)?;
            let justify = if p.is_exhausted() {
                align
            } else {
                parse_alignment(p, AlignKind::JustifyItems)?
            };
            out.push(LonghandValue::AlignItems(align));
            out.push(LonghandValue::JustifyItems(justify));
            Ok(())
        }
        S::PlaceSelf => {
            let align = parse_alignment(p, AlignKind::AlignSelf)?;
            let justify = if p.is_exhausted() {
                align
            } else {
                parse_alignment(p, AlignKind::JustifySelf)?
            };
            out.push(LonghandValue::AlignSelf(align));
            out.push(LonghandValue::JustifySelf(justify));
            Ok(())
        }
        _ => Err(ParseError::Invalid),
    }
}

/// Parses the grid shorthands.
fn parse_grid_shorthand(
    id: ShorthandId,
    p: &mut Parser<'_>,
    out: &mut Vec<LonghandValue>,
) -> ParseResult<()> {
    use ShorthandId as S;
    match id {
        S::GridRow => {
            let (start, end) = grid::parse_grid_line_pair(p)?;
            out.push(LonghandValue::GridRowStart(start));
            out.push(LonghandValue::GridRowEnd(end));
            Ok(())
        }
        S::GridColumn => {
            let (start, end) = grid::parse_grid_line_pair(p)?;
            out.push(LonghandValue::GridColumnStart(start));
            out.push(LonghandValue::GridColumnEnd(end));
            Ok(())
        }
        S::GridArea => {
            let [row_start, column_start, row_end, column_end] = grid::parse_grid_area(p)?;
            out.push(LonghandValue::GridRowStart(row_start));
            out.push(LonghandValue::GridColumnStart(column_start));
            out.push(LonghandValue::GridRowEnd(row_end));
            out.push(LonghandValue::GridColumnEnd(column_end));
            Ok(())
        }
        S::GridTemplate => {
            push_grid_template(grid::parse_grid_template(p)?, out);
            Ok(())
        }
        S::Grid => {
            let g = grid::parse_grid(p)?;
            push_grid_template(g.template, out);
            out.push(LonghandValue::GridAutoRows(g.auto_rows));
            out.push(LonghandValue::GridAutoColumns(g.auto_columns));
            out.push(LonghandValue::GridAutoFlow(g.auto_flow));
            Ok(())
        }
        _ => Err(ParseError::Invalid),
    }
}

/// Appends the longhands of the `grid-template` shorthand.
fn push_grid_template(t: grid::GridTemplate, out: &mut Vec<LonghandValue>) {
    out.push(LonghandValue::GridTemplateRows(t.rows));
    out.push(LonghandValue::GridTemplateColumns(t.columns));
    out.push(LonghandValue::GridTemplateAreas(t.areas));
}

/// Parses one to four values and expands them to four (top, right,
/// bottom, left, or the corners from top-left), as the box shorthands do.
#[allow(clippy::many_single_char_names)]
pub(crate) fn one_to_four<'i, T: Clone>(
    p: &mut Parser<'i>,
    mut item: impl FnMut(&mut Parser<'i>) -> ParseResult<T>,
) -> ParseResult<[T; 4]> {
    let mut values = vec![item(p)?];
    while values.len() < 4 {
        match item(p) {
            Ok(v) => values.push(v),
            Err(_) => break,
        }
    }
    Ok(match values.as_slice() {
        [a] => [a.clone(), a.clone(), a.clone(), a.clone()],
        [a, b] => [a.clone(), b.clone(), a.clone(), b.clone()],
        [a, b, c] => [a.clone(), b.clone(), c.clone(), b.clone()],
        [a, b, c, d] => [a.clone(), b.clone(), c.clone(), d.clone()],
        _ => return Err(ParseError::Invalid),
    })
}

/// Parses one to four values and expands them to top, right, bottom,
/// left.
fn four_sides<'i, T: Clone>(
    p: &mut Parser<'i>,
    out: &mut Vec<LonghandValue>,
    item: impl FnMut(&mut Parser<'i>) -> ParseResult<T>,
    build: impl FnOnce([T; 4]) -> Vec<LonghandValue>,
) -> ParseResult<()> {
    out.extend(build(one_to_four(p, item)?));
    Ok(())
}

/// Parses one or two values (start and end).
fn two_sides<'i, T: Clone>(
    p: &mut Parser<'i>,
    out: &mut Vec<LonghandValue>,
    mut item: impl FnMut(&mut Parser<'i>) -> ParseResult<T>,
    build: impl FnOnce([T; 2]) -> Vec<LonghandValue>,
) -> ParseResult<()> {
    let a = item(p)?;
    let b = if p.is_exhausted() {
        a.clone()
    } else {
        item(p)?
    };
    out.extend(build([a, b]));
    Ok(())
}

fn margin_values([t, r, b, l]: [Option<Lp>; 4]) -> Vec<LonghandValue> {
    vec![
        LonghandValue::MarginTop(t),
        LonghandValue::MarginRight(r),
        LonghandValue::MarginBottom(b),
        LonghandValue::MarginLeft(l),
    ]
}

/// A physical side of a box, for the border shorthands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Side {
    Top,
    Right,
    Bottom,
    Left,
}

impl Side {
    const ALL: [Side; 4] = [Side::Top, Side::Right, Side::Bottom, Side::Left];

    fn width(self, v: Lp) -> LonghandValue {
        match self {
            Side::Top => LonghandValue::BorderTopWidth(v),
            Side::Right => LonghandValue::BorderRightWidth(v),
            Side::Bottom => LonghandValue::BorderBottomWidth(v),
            Side::Left => LonghandValue::BorderLeftWidth(v),
        }
    }

    fn style(self, v: BorderStyle) -> LonghandValue {
        match self {
            Side::Top => LonghandValue::BorderTopStyle(v),
            Side::Right => LonghandValue::BorderRightStyle(v),
            Side::Bottom => LonghandValue::BorderBottomStyle(v),
            Side::Left => LonghandValue::BorderLeftStyle(v),
        }
    }

    fn color(self, v: Color) -> LonghandValue {
        match self {
            Side::Top => LonghandValue::BorderTopColor(v),
            Side::Right => LonghandValue::BorderRightColor(v),
            Side::Bottom => LonghandValue::BorderBottomColor(v),
            Side::Left => LonghandValue::BorderLeftColor(v),
        }
    }

    fn border(self, w: Lp, s: BorderStyle, c: Color) -> [LonghandValue; 3] {
        [self.width(w), self.style(s), self.color(c)]
    }

    fn zip<T>(values: [T; 4], f: impl Fn(Side, T) -> LonghandValue) -> Vec<LonghandValue> {
        Side::ALL
            .into_iter()
            .zip(values)
            .map(|(s, v)| f(s, v))
            .collect()
    }
}

/// `<line-width> || <line-style> || <color>`, with initial values for the
/// omitted parts (`medium`, `none`, `currentColor`).
fn parse_border_side(p: &mut Parser<'_>) -> ParseResult<(Lp, BorderStyle, Color)> {
    let mut width = None;
    let mut style = None;
    let mut color = None;
    while !p.is_exhausted() {
        if width.is_none()
            && let Ok(w) = parse_line_width(p, false)
        {
            width = Some(w);
        } else if style.is_none()
            && let Ok(s) = parse_border_style(p)
        {
            style = Some(s);
        } else if color.is_none()
            && let Ok(c) = parse_color(p)
        {
            color = Some(c);
        } else {
            return Err(ParseError::Unexpected);
        }
    }
    if width.is_none() && style.is_none() && color.is_none() {
        return Err(ParseError::EndOfInput);
    }
    Ok((
        width.unwrap_or(Lp::Length(Length::px(3.0))),
        style.unwrap_or(BorderStyle::None),
        color.unwrap_or(Color::CurrentColor),
    ))
}

/// `outline`: `<color> || <style> || <width>`.
fn parse_outline(p: &mut Parser<'_>, out: &mut Vec<LonghandValue>) -> ParseResult<()> {
    let mut width = None;
    let mut style = None;
    let mut color = None;
    while !p.is_exhausted() {
        if width.is_none()
            && let Ok(w) = parse_line_width(p, false)
        {
            width = Some(w);
        } else if style.is_none()
            && let Ok(s) = parse_outline_style(p)
        {
            style = Some(s);
        } else if color.is_none()
            && let Ok(c) = parse_outline_color(p)
        {
            color = Some(c);
        } else {
            return Err(ParseError::Unexpected);
        }
    }
    if width.is_none() && style.is_none() && color.is_none() {
        return Err(ParseError::EndOfInput);
    }
    out.push(LonghandValue::OutlineColor(
        color.unwrap_or(Color::CurrentColor),
    ));
    out.push(LonghandValue::OutlineStyle(
        style.unwrap_or(OutlineStyle::None),
    ));
    out.push(LonghandValue::OutlineWidth(
        width.unwrap_or(Lp::Length(Length::px(3.0))),
    ));
    Ok(())
}

/// `border-radius`: `<length-percentage [0,∞]>{1,4} [ / <length-percentage
/// [0,∞]>{1,4} ]?`.
fn parse_border_radius(p: &mut Parser<'_>, out: &mut Vec<LonghandValue>) -> ParseResult<()> {
    let [r0, r1, r2, r3] = parse_radii(p)?;
    out.push(LonghandValue::BorderTopLeftRadius(r0));
    out.push(LonghandValue::BorderTopRightRadius(r1));
    out.push(LonghandValue::BorderBottomRightRadius(r2));
    out.push(LonghandValue::BorderBottomLeftRadius(r3));
    Ok(())
}

/// The value of `border-radius`, also the `round` part of the basic
/// shapes of `clip-path`: the (horizontal, vertical) radius of the top
/// left, top right, bottom right and bottom left corner.
pub(crate) fn parse_radii(p: &mut Parser<'_>) -> ParseResult<[(Lp, Lp); 4]> {
    fn corners(p: &mut Parser<'_>) -> ParseResult<[Lp; 4]> {
        one_to_four(p, |p| {
            parse_length_percentage(p, LengthOptions::NON_NEGATIVE)
        })
    }
    let horizontal = corners(p)?;
    let vertical = if p.expect_delim('/').is_ok() {
        corners(p)?
    } else {
        horizontal.clone()
    };
    let [h0, h1, h2, h3] = horizontal;
    let [v0, v1, v2, v3] = vertical;
    Ok([(h0, v0), (h1, v1), (h2, v2), (h3, v3)])
}

/// One layer of the `background` shorthand.
#[derive(Default)]
struct BackgroundLayer {
    color: Option<Color>,
    /// True once an image (or `none`) is given.
    has_image: bool,
    image: Option<SpecifiedImage>,
    position: Option<(SpecifiedPosition, SpecifiedPosition)>,
    size: Option<SpecifiedBackgroundSize>,
    repeat: Option<(BackgroundRepeatKeyword, BackgroundRepeatKeyword)>,
    attachment: Option<BackgroundAttachment>,
    origin: Option<BackgroundBox>,
    clip: Option<BackgroundBox>,
}

/// `background`. <https://www.w3.org/TR/css-backgrounds-3/#background>
fn parse_background(
    p: &mut Parser<'_>,
    cx: &ParserContext,
    out: &mut Vec<LonghandValue>,
) -> ParseResult<()> {
    let layers = p.parse_comma_separated(|p| parse_background_layer(p, cx))?;
    let last = layers.len().saturating_sub(1);
    if layers[..last].iter().any(|l| l.color.is_some()) {
        return Err(ParseError::Invalid);
    }
    let color = layers
        .last()
        .and_then(|l| l.color)
        .unwrap_or(Color::Rgba(Rgba::TRANSPARENT));
    let mut images = Vec::new();
    let mut xs = Vec::new();
    let mut ys = Vec::new();
    let mut sizes = Vec::new();
    let mut repeats = Vec::new();
    let mut attachments = Vec::new();
    let mut origins = Vec::new();
    let mut clips = Vec::new();
    for layer in layers {
        images.push(layer.image);
        let (x, y) = layer.position.unwrap_or_else(|| {
            (
                SpecifiedPosition::percent(0.0),
                SpecifiedPosition::percent(0.0),
            )
        });
        xs.push(x);
        ys.push(y);
        sizes.push(
            layer
                .size
                .unwrap_or(SpecifiedBackgroundSize::Explicit(None, None)),
        );
        repeats.push(layer.repeat.unwrap_or((
            BackgroundRepeatKeyword::Repeat,
            BackgroundRepeatKeyword::Repeat,
        )));
        attachments.push(layer.attachment.unwrap_or(BackgroundAttachment::Scroll));
        origins.push(layer.origin.unwrap_or(BackgroundBox::PaddingBox));
        clips.push(
            layer
                .clip
                .or(layer.origin)
                .unwrap_or(BackgroundBox::BorderBox),
        );
    }
    out.push(LonghandValue::BackgroundColor(color));
    out.push(LonghandValue::BackgroundImage(Arc::from(images)));
    out.push(LonghandValue::BackgroundPositionX(Arc::from(xs)));
    out.push(LonghandValue::BackgroundPositionY(Arc::from(ys)));
    out.push(LonghandValue::BackgroundSize(Arc::from(sizes)));
    out.push(LonghandValue::BackgroundRepeat(Arc::from(repeats)));
    out.push(LonghandValue::BackgroundAttachment(Arc::from(attachments)));
    out.push(LonghandValue::BackgroundOrigin(Arc::from(origins)));
    out.push(LonghandValue::BackgroundClip(Arc::from(clips)));
    Ok(())
}

fn parse_background_layer(p: &mut Parser<'_>, cx: &ParserContext) -> ParseResult<BackgroundLayer> {
    let mut layer = BackgroundLayer::default();
    // A layer must have at least one component (`background: ;` and a
    // trailing comma are invalid).
    if p.is_exhausted() {
        return Err(ParseError::EndOfInput);
    }
    while !p.is_exhausted() {
        let next = p.peek();
        if !layer.has_image && next.is_some_and(looks_like_image) {
            layer.image = parse_image(p, cx)?;
            layer.has_image = true;
        } else if !layer.has_image && p.expect_ident_matching("none").is_ok() {
            layer.has_image = true;
        } else if layer.position.is_none()
            && let Ok(pos) = parse_bg_position(p, false)
        {
            layer.position = Some(pos);
            if p.expect_delim('/').is_ok() {
                layer.size = Some(parse_background_size(p)?);
            }
        } else if layer.repeat.is_none()
            && let Ok(r) = parse_background_repeat(p)
        {
            layer.repeat = Some(r);
        } else if layer.attachment.is_none()
            && let Ok(a) = keyword(p, BackgroundAttachment::from_ident)
        {
            layer.attachment = Some(a);
        } else if layer.origin.is_none()
            && let Ok(b) = parse_box(p)
        {
            layer.origin = Some(b);
        } else if layer.clip.is_none()
            && let Ok(b) = parse_clip_box(p)
        {
            layer.clip = Some(b);
        } else if layer.color.is_none()
            && let Ok(c) = parse_color(p)
        {
            layer.color = Some(c);
        } else {
            return Err(ParseError::Unexpected);
        }
    }
    Ok(layer)
}

/// `font`. <https://www.w3.org/TR/css-fonts-4/#font-prop>
///
/// System font keywords (`caption`, `menu`, ...) set `system-ui` at 13px.
fn parse_font(p: &mut Parser<'_>, out: &mut Vec<LonghandValue>) -> ParseResult<()> {
    let system = p.try_parse(|p| {
        let k = p.expect_one_of(&[
            ("caption", ()),
            ("icon", ()),
            ("menu", ()),
            ("message-box", ()),
            ("small-caption", ()),
            ("status-bar", ()),
        ]);
        p.expect_exhausted()?;
        k
    });
    if system.is_ok() {
        out.extend([
            LonghandValue::FontStyle(FontStyle::Normal),
            LonghandValue::FontVariantCaps(FontVariantCaps::Normal),
            LonghandValue::FontVariantLigatures(crate::values::FontVariantLigatures::default()),
            LonghandValue::FontVariantNumeric(crate::values::FontVariantNumeric::default()),
            LonghandValue::FontWeight(SpecifiedFontWeight::Absolute(400.0)),
            LonghandValue::FontStretch(100.0),
            LonghandValue::FontSize(SpecifiedFontSize::Length(Lp::Length(Length::px(13.0)))),
            LonghandValue::LineHeight(SpecifiedLineHeight::Normal),
            LonghandValue::FontFamily(Arc::from([FontFamily::Generic(GenericFamily::SystemUi)])),
            LonghandValue::FontVariationSettings(Arc::from([])),
            LonghandValue::FontFeatureSettings(Arc::from([])),
            LonghandValue::FontKerning(FontKerning::Auto),
            LonghandValue::FontOpticalSizing(crate::values::FontOpticalSizing::Auto),
        ]);
        return Ok(());
    }
    let mut style = None;
    let mut caps = None;
    let mut weight = None;
    let mut stretch = None;
    for _ in 0..4 {
        if p.expect_ident_matching("normal").is_ok() {
            continue;
        }
        if style.is_none()
            && let Ok(s) = parse_font_style(p)
        {
            style = Some(s);
        } else if caps.is_none() && p.expect_ident_matching("small-caps").is_ok() {
            caps = Some(FontVariantCaps::SmallCaps);
        } else if weight.is_none()
            && let Ok(w) = parse_font_weight(p)
        {
            weight = Some(w);
        } else if stretch.is_none()
            && let Ok(s) = p.try_parse(|p| {
                // Only keywords: a percentage would be ambiguous with the
                // font size.
                if matches!(p.peek(), Some(swb_css::ComponentValue::Ident(_))) {
                    parse_font_stretch(p)
                } else {
                    Err(ParseError::Unexpected)
                }
            })
        {
            stretch = Some(s);
        } else {
            break;
        }
    }
    let size = parse_font_size(p, false)?;
    let line_height = if p.expect_delim('/').is_ok() {
        parse_line_height(p)?
    } else {
        SpecifiedLineHeight::Normal
    };
    let family = parse_font_family(p)?;
    out.extend([
        LonghandValue::FontStyle(style.unwrap_or(FontStyle::Normal)),
        LonghandValue::FontVariantCaps(caps.unwrap_or(FontVariantCaps::Normal)),
        LonghandValue::FontVariantLigatures(crate::values::FontVariantLigatures::default()),
        LonghandValue::FontVariantNumeric(crate::values::FontVariantNumeric::default()),
        LonghandValue::FontWeight(weight.unwrap_or(SpecifiedFontWeight::Absolute(400.0))),
        LonghandValue::FontStretch(stretch.unwrap_or(100.0)),
        LonghandValue::FontSize(size),
        LonghandValue::LineHeight(line_height),
        LonghandValue::FontFamily(family),
        // Measured in Chromium 148: `font` resets these too (also `font-optical-sizing` and
        // `font-kerning`).
        LonghandValue::FontVariationSettings(Arc::from([])),
        LonghandValue::FontFeatureSettings(Arc::from([])),
        LonghandValue::FontKerning(FontKerning::Auto),
        LonghandValue::FontOpticalSizing(crate::values::FontOpticalSizing::Auto),
    ]);
    Ok(())
}

/// The keywords of the `font-variant-*` longhands that swb does not store
/// (east asian forms, position, alternates, emoji): accepted and ignored.
const OTHER_FONT_VARIANT_KEYWORDS: &[&str] = &[
    "jis78",
    "jis83",
    "jis90",
    "jis04",
    "simplified",
    "traditional",
    "full-width",
    "proportional-width",
    "ruby",
    "sub",
    "super",
    "historical-forms",
    "emoji",
    "text",
    "unicode",
];

/// `font-variant`: `normal | none | <keywords>`. The ligatures, caps and
/// numeric parts are stored; `none` is `font-variant-ligatures: none` and
/// the other longhands `normal` (measured in Chromium 148: `none` alone,
/// `normal` alone; both with another keyword are invalid).
/// <https://www.w3.org/TR/css-fonts-4/#font-variant-prop>
fn parse_font_variant(p: &mut Parser<'_>, out: &mut Vec<LonghandValue>) -> ParseResult<()> {
    use crate::values::{FontVariantLigatures, FontVariantNumeric};
    let mut ligatures = FontVariantLigatures::default();
    let mut numeric = FontVariantNumeric::default();
    let mut caps = FontVariantCaps::Normal;
    let single = p.try_parse(|p| {
        let k = p.expect_one_of(&[("normal", false), ("none", true)])?;
        p.expect_exhausted()?;
        Ok::<_, ParseError>(k)
    });
    if let Ok(none) = single {
        if none {
            ligatures = FontVariantLigatures::NONE;
        }
    } else {
        let (mut caps_set, mut any) = (false, false);
        while !p.is_exhausted() {
            let word = match p.peek() {
                Some(swb_css::ComponentValue::Ident(w)) => w.to_ascii_lowercase(),
                _ => return Err(ParseError::Unexpected),
            };
            let accepted = if let Some(r) = ligatures.add_keyword(&word) {
                r.is_ok()
            } else if let Some(r) = numeric.add_keyword(&word) {
                r.is_ok()
            } else if let Some(c) =
                FontVariantCaps::from_ident(&word).filter(|c| *c != FontVariantCaps::Normal)
            {
                !std::mem::replace(&mut caps_set, true) && {
                    caps = c;
                    true
                }
            } else {
                OTHER_FONT_VARIANT_KEYWORDS.contains(&word.as_str())
            };
            if !accepted {
                return Err(ParseError::Invalid);
            }
            p.expect_ident()?;
            any = true;
        }
        if !any {
            return Err(ParseError::EndOfInput);
        }
    }
    out.extend([
        LonghandValue::FontVariantLigatures(ligatures),
        LonghandValue::FontVariantCaps(caps),
        LonghandValue::FontVariantNumeric(numeric),
    ]);
    Ok(())
}

/// `list-style`: `<type> || <position> || <image>`, where `none` sets
/// whichever of type and image is not given otherwise.
/// <https://www.w3.org/TR/css-lists-3/#list-style-property>
fn parse_list_style(
    p: &mut Parser<'_>,
    cx: &ParserContext,
    out: &mut Vec<LonghandValue>,
) -> ParseResult<()> {
    let mut nones = 0;
    let mut position = None;
    let mut image: Option<Option<SpecifiedImage>> = None;
    let mut list_type = None;
    while !p.is_exhausted() {
        if p.expect_ident_matching("none").is_ok() {
            nones += 1;
        } else if position.is_none()
            && let Ok(pos) = keyword(p, ListStylePosition::from_ident)
        {
            position = Some(pos);
        } else if image.is_none() && p.peek().is_some_and(looks_like_image) {
            image = Some(parse_image_or_none(p, cx)?);
        } else if list_type.is_none()
            && let Ok(t) = parse_list_style_type(p)
        {
            list_type = Some(t);
        } else {
            return Err(ParseError::Unexpected);
        }
    }
    match nones {
        0 => {}
        1 if list_type.is_none() => list_type = Some(ListStyleType::None),
        1 if image.is_none() => image = Some(None),
        2 if list_type.is_none() && image.is_none() => {
            list_type = Some(ListStyleType::None);
            image = Some(None);
        }
        _ => return Err(ParseError::Invalid),
    }
    if nones == 0 && position.is_none() && image.is_none() && list_type.is_none() {
        return Err(ParseError::EndOfInput);
    }
    out.push(LonghandValue::ListStyleType(
        list_type.unwrap_or(ListStyleType::Disc),
    ));
    out.push(LonghandValue::ListStylePosition(
        position.unwrap_or(ListStylePosition::Outside),
    ));
    out.push(LonghandValue::ListStyleImage(image.unwrap_or(None)));
    Ok(())
}

/// `text-decoration`: `<line> || <style> || <color> || <thickness>`. The
/// thickness is accepted and ignored.
fn parse_text_decoration(p: &mut Parser<'_>, out: &mut Vec<LonghandValue>) -> ParseResult<()> {
    let mut line = None;
    let mut style = None;
    let mut color = None;
    let mut thickness = false;
    while !p.is_exhausted() {
        if line.is_none()
            && let Ok(l) = parse_text_decoration_line(p)
        {
            line = Some(l);
        } else if style.is_none()
            && let Ok(s) = keyword(p, TextDecorationStyle::from_ident)
        {
            style = Some(s);
        } else if color.is_none()
            && let Ok(c) = parse_color(p)
        {
            color = Some(c);
        } else if !thickness
            && (p.expect_one_of(&[("auto", ()), ("from-font", ())]).is_ok()
                || parse_length_percentage(p, LengthOptions::LENGTH_PERCENTAGE).is_ok())
        {
            thickness = true;
        } else {
            return Err(ParseError::Unexpected);
        }
    }
    if line.is_none() && style.is_none() && color.is_none() && !thickness {
        return Err(ParseError::EndOfInput);
    }
    out.push(LonghandValue::TextDecorationLine(
        line.unwrap_or(TextDecorationLine::empty()),
    ));
    out.push(LonghandValue::TextDecorationStyle(
        style.unwrap_or(TextDecorationStyle::Solid),
    ));
    out.push(LonghandValue::TextDecorationColor(
        color.unwrap_or(Color::CurrentColor),
    ));
    Ok(())
}

/// `flex`: `none | [ <'flex-grow'> <'flex-shrink'>? || <'flex-basis'> ]`.
/// An omitted basis is `0%` (as in Chromium).
/// <https://www.w3.org/TR/css-flexbox-1/#flex-property>
fn parse_flex(p: &mut Parser<'_>, out: &mut Vec<LonghandValue>) -> ParseResult<()> {
    let auto_basis = SpecifiedFlexBasis::Size(SpecifiedSize::Auto);
    let (grow, shrink, basis) = if p.expect_ident_matching("none").is_ok() {
        (0.0, 0.0, auto_basis)
    } else {
        let mut grow = None;
        let mut shrink = None;
        let mut basis = None;
        while !p.is_exhausted() {
            if grow.is_none()
                && let Ok(g) = parse_non_negative_number(p)
            {
                grow = Some(g);
                if let Ok(s) = parse_non_negative_number(p) {
                    shrink = Some(s);
                }
            } else if basis.is_none()
                && let Ok(b) = parse_flex_basis(p)
            {
                basis = Some(b);
            } else {
                return Err(ParseError::Unexpected);
            }
        }
        if grow.is_none() && basis.is_none() {
            return Err(ParseError::EndOfInput);
        }
        let basis = basis.unwrap_or(SpecifiedFlexBasis::Size(SpecifiedSize::LengthPercentage(
            Lp::Percentage(0.0),
        )));
        (grow.unwrap_or(1.0), shrink.unwrap_or(1.0), basis)
    };
    out.push(LonghandValue::FlexGrow(grow));
    out.push(LonghandValue::FlexShrink(shrink));
    out.push(LonghandValue::FlexBasis(basis));
    Ok(())
}

/// `flex-flow`: `<'flex-direction'> || <'flex-wrap'>`.
fn parse_flex_flow(p: &mut Parser<'_>, out: &mut Vec<LonghandValue>) -> ParseResult<()> {
    let mut direction = None;
    let mut wrap = None;
    while !p.is_exhausted() {
        if direction.is_none()
            && let Ok(d) = keyword(p, FlexDirection::from_ident)
        {
            direction = Some(d);
        } else if wrap.is_none()
            && let Ok(w) = keyword(p, FlexWrap::from_ident)
        {
            wrap = Some(w);
        } else {
            return Err(ParseError::Unexpected);
        }
    }
    if direction.is_none() && wrap.is_none() {
        return Err(ParseError::EndOfInput);
    }
    out.push(LonghandValue::FlexDirection(
        direction.unwrap_or(FlexDirection::Row),
    ));
    out.push(LonghandValue::FlexWrap(wrap.unwrap_or(FlexWrap::Nowrap)));
    Ok(())
}

/// `columns`: `<'column-width'> || <'column-count'>` (CSS Multicol 1
/// §3.3). `auto` sets whichever value is not given.
fn parse_columns(p: &mut Parser<'_>, out: &mut Vec<LonghandValue>) -> ParseResult<()> {
    let mut width = None;
    let mut count = None;
    for _ in 0..2 {
        if p.is_exhausted() {
            break;
        }
        if p.try_parse(|p| p.expect_ident_matching("auto")).is_ok() {
            continue;
        }
        if count.is_none()
            && let Ok(value) = p.try_parse(parse_column_count)
        {
            count = Some(value);
            continue;
        }
        if width.is_none()
            && let Ok(value) = p.try_parse(parse_column_width)
        {
            width = Some(value);
            continue;
        }
        return Err(ParseError::Invalid);
    }
    out.push(LonghandValue::ColumnWidth(width.flatten()));
    out.push(LonghandValue::ColumnCount(count.flatten()));
    Ok(())
}

/// `column-rule`: `<'column-rule-width'> || <'column-rule-style'> ||
/// <'column-rule-color'>` (CSS Multicol 1 §5.4).
fn parse_column_rule(p: &mut Parser<'_>, out: &mut Vec<LonghandValue>) -> ParseResult<()> {
    let (mut width, mut style, mut color) = (None, None, None);
    while !p.is_exhausted() {
        if width.is_none()
            && let Ok(w) = parse_line_width(p, false)
        {
            width = Some(w);
        } else if style.is_none()
            && let Ok(s) = parse_border_style(p)
        {
            style = Some(s);
        } else if color.is_none()
            && let Ok(c) = parse_color(p)
        {
            color = Some(c);
        } else {
            return Err(ParseError::Unexpected);
        }
    }
    if width.is_none() && style.is_none() && color.is_none() {
        return Err(ParseError::EndOfInput);
    }
    out.push(LonghandValue::ColumnRuleWidth(
        width.unwrap_or(Lp::Length(Length::px(3.0))),
    ));
    out.push(LonghandValue::ColumnRuleStyle(style.unwrap_or_default()));
    out.push(LonghandValue::ColumnRuleColor(
        color.unwrap_or(Color::CurrentColor),
    ));
    Ok(())
}

/// `white-space`: `normal | pre | pre-wrap | pre-line | nowrap |
/// break-spaces`, or `<'white-space-collapse'> || <'text-wrap-mode'>`. The
/// longhand that the second form leaves out gets its initial value.
/// `white-space-trim` is not part of the shorthand (Chromium 148 does not
/// have it).
/// <https://www.w3.org/TR/css-text-4/#white-space-property>
fn parse_white_space(p: &mut Parser<'_>, out: &mut Vec<LonghandValue>) -> ParseResult<()> {
    let legacy = p.try_parse(|p| {
        let v = keyword(p, |i| match WhiteSpace::from_ident(i) {
            Some(
                v @ (WhiteSpace::Normal
                | WhiteSpace::Pre
                | WhiteSpace::Nowrap
                | WhiteSpace::PreWrap
                | WhiteSpace::PreLine
                | WhiteSpace::BreakSpaces),
            ) => Some(v),
            _ => None,
        })?;
        p.expect_exhausted()?;
        Ok::<_, ParseError>(v)
    });
    let (collapse, wrap) = if let Ok(v) = legacy {
        (v.collapse(), v.wraps())
    } else {
        let mut collapse = None;
        let mut wrap = None;
        while !p.is_exhausted() {
            if collapse.is_none()
                && let Ok(c) = parse_white_space_collapse(p)
            {
                collapse = Some(c);
            } else if wrap.is_none()
                && let Ok(w) = parse_text_wrap_mode(p)
            {
                wrap = Some(w);
            } else {
                return Err(ParseError::Unexpected);
            }
        }
        if collapse.is_none() && wrap.is_none() {
            return Err(ParseError::EndOfInput);
        }
        (collapse.unwrap_or_default(), wrap.unwrap_or(true))
    };
    out.push(LonghandValue::WhiteSpaceCollapse(collapse));
    out.push(LonghandValue::TextWrapMode(wrap));
    Ok(())
}

/// `text-wrap`: `<'text-wrap-mode'> || <'text-wrap-style'>`.
/// <https://www.w3.org/TR/css-text-4/#text-wrap-shorthand>
fn parse_text_wrap(p: &mut Parser<'_>, out: &mut Vec<LonghandValue>) -> ParseResult<()> {
    let mut mode = None;
    let mut style = None;
    while !p.is_exhausted() {
        if mode.is_none()
            && let Ok(m) = parse_text_wrap_mode(p)
        {
            mode = Some(m);
        } else if style.is_none()
            && let Ok(s) = keyword(p, TextWrapStyle::from_ident)
        {
            style = Some(s);
        } else {
            return Err(ParseError::Unexpected);
        }
    }
    if mode.is_none() && style.is_none() {
        return Err(ParseError::EndOfInput);
    }
    out.push(LonghandValue::TextWrapMode(mode.unwrap_or(true)));
    out.push(LonghandValue::TextWrapStyle(
        style.unwrap_or(TextWrapStyle::Auto),
    ));
    Ok(())
}

/// `-webkit-text-stroke`: `<'-webkit-text-stroke-width'> ||
/// <'-webkit-text-stroke-color'>`.
fn parse_text_stroke(p: &mut Parser<'_>, out: &mut Vec<LonghandValue>) -> ParseResult<()> {
    let mut width = None;
    let mut color = None;
    while !p.is_exhausted() {
        if width.is_none()
            && let Ok(w) = effects::parse_stroke_width(p)
        {
            width = Some(w);
        } else if color.is_none()
            && let Ok(c) = parse_color(p)
        {
            color = Some(c);
        } else {
            return Err(ParseError::Unexpected);
        }
    }
    if width.is_none() && color.is_none() {
        return Err(ParseError::EndOfInput);
    }
    out.push(LonghandValue::TextStrokeWidth(
        width.unwrap_or(Lp::Length(Length::px(0.0))),
    ));
    out.push(LonghandValue::TextStrokeColor(
        color.unwrap_or(Color::CurrentColor),
    ));
    Ok(())
}
