//! The grammar and the texts of the values of scroll-driven animations: `animation-timeline`,
//! `animation-range`, `scroll-timeline`, `view-timeline` and `timeline-scope`, as Chrome 159
//! reads and writes them.
//!
//! <https://drafts.csswg.org/scroll-animations-1/#scroll-timelines-named>,
//! <https://drafts.csswg.org/scroll-animations-1/#view-timelines-named>,
//! <https://drafts.csswg.org/scroll-animations-1/#propdef-timeline-scope>.

use std::sync::Arc;

use swb_css::{ComponentValue, ParseError, Parser, serialize_identifier};

use super::{AnimationTimeline, RangeBound, RangeName, TimelineAxis, TimelineScroller};
use crate::animation::list_support::list;
use crate::cssom::{ValueStyle, serialize_value, split_commas};
use crate::parse::ParseResult;
use crate::parse::length::{LengthOptions, parse_length_percentage};
use crate::values::{LengthPercentage, SpecifiedLengthPercentage as Lp};

/// The specified `animation-timeline` item.
pub(crate) type SpecifiedTimeline = AnimationTimeline<Lp>;

/// The specified item of `animation-range-start` or `-end`.
pub(crate) type SpecifiedBound = RangeBound<Lp>;

/// The specified item of `view-timeline-inset`.
pub(crate) type SpecifiedInset = [Option<Lp>; 2];

// ----- Grammar -----

/// `<dashed-ident>`; its case counts.
fn dashed_ident(p: &mut Parser<'_>) -> ParseResult<Arc<str>> {
    p.try_parse(|p| {
        let ident = p.expect_ident()?;
        if ident.starts_with("--") {
            Ok(Arc::from(ident))
        } else {
            Err(ParseError::Unexpected)
        }
    })
}

/// `block | inline | x | y`.
fn axis(p: &mut Parser<'_>) -> ParseResult<TimelineAxis> {
    p.expect_one_of(&[
        ("block", TimelineAxis::Block),
        ("inline", TimelineAxis::Inline),
        ("x", TimelineAxis::X),
        ("y", TimelineAxis::Y),
    ])
}

/// `none | <dashed-ident>`: one item of `scroll-timeline-name` and `view-timeline-name`.
fn name(p: &mut Parser<'_>) -> ParseResult<Option<Arc<str>>> {
    if p.try_parse(|p| p.expect_ident_matching("none")).is_ok() {
        return Ok(None);
    }
    dashed_ident(p).map(Some)
}

/// `[ auto | <length-percentage> ]{1,2}`: one item of `view-timeline-inset`.
fn inset(p: &mut Parser<'_>) -> ParseResult<SpecifiedInset> {
    let side = |p: &mut Parser<'_>| {
        if p.try_parse(|p| p.expect_ident_matching("auto")).is_ok() {
            return Ok(None);
        }
        p.try_parse(|p| parse_length_percentage(p, LengthOptions::LENGTH_PERCENTAGE))
            .map(Some)
    };
    let start = side(p)?;
    let end = side(p).unwrap_or_else(|_| start.clone());
    Ok([start, end])
}

/// `scroll-timeline-name` and `view-timeline-name`.
pub(crate) fn parse_names(p: &mut Parser<'_>) -> ParseResult<Arc<[Option<Arc<str>>]>> {
    list(p, name)
}

/// `scroll-timeline-axis` and `view-timeline-axis`.
pub(crate) fn parse_axes(p: &mut Parser<'_>) -> ParseResult<Arc<[TimelineAxis]>> {
    list(p, axis)
}

/// `view-timeline-inset`.
pub(crate) fn parse_insets(p: &mut Parser<'_>) -> ParseResult<Arc<[SpecifiedInset]>> {
    list(p, inset)
}

/// `timeline-scope`: `none | <dashed-ident>#`; `none` is the empty list. Chrome 159 does not take
/// `all`.
pub(crate) fn parse_scope(p: &mut Parser<'_>) -> ParseResult<Arc<[Arc<str>]>> {
    if p.try_parse(|p| p.expect_ident_matching("none")).is_ok() {
        return Ok(Arc::from([]));
    }
    list(p, dashed_ident)
}

/// One item of `scroll-timeline`: the name, then an axis.
pub(crate) fn parse_scroll_timeline(
    p: &mut Parser<'_>,
) -> ParseResult<(Option<Arc<str>>, TimelineAxis)> {
    let name = name(p)?;
    Ok((name, p.try_parse(axis).unwrap_or_default()))
}

/// One item of `view-timeline`: the name, then an axis and an inset in any order.
pub(crate) fn parse_view_timeline(
    p: &mut Parser<'_>,
) -> ParseResult<(Option<Arc<str>>, TimelineAxis, SpecifiedInset)> {
    let name = name(p)?;
    let (axis, inset) = axis_and_inset(p);
    Ok((name, axis, inset))
}

/// `<axis> || <inset>`, each optional.
fn axis_and_inset(p: &mut Parser<'_>) -> (TimelineAxis, SpecifiedInset) {
    let first = p.try_parse(axis).ok();
    let inset = p.try_parse(inset).unwrap_or([None, None]);
    let axis = first.or_else(|| p.try_parse(axis).ok()).unwrap_or_default();
    (axis, inset)
}

/// One item of `animation-timeline`: `auto | none | <dashed-ident> | scroll() | view()`.
pub(crate) fn parse_animation_timeline(p: &mut Parser<'_>) -> ParseResult<SpecifiedTimeline> {
    if let Ok(name) = dashed_ident(p) {
        return Ok(AnimationTimeline::Named(name));
    }
    p.try_parse(|p| match p.next() {
        Some(ComponentValue::Ident(ident)) if ident.eq_ignore_ascii_case("auto") => {
            Ok(AnimationTimeline::Auto)
        }
        Some(ComponentValue::Ident(ident)) if ident.eq_ignore_ascii_case("none") => {
            Ok(AnimationTimeline::None)
        }
        Some(ComponentValue::Function(f)) => {
            let mut args = Parser::new(&f.arguments);
            if f.name.eq_ignore_ascii_case("scroll") {
                args.parse_entirely(|p| Ok(parse_scroll_args(p)))
            } else if f.name.eq_ignore_ascii_case("view") {
                args.parse_entirely(|p| {
                    let (axis, inset) = axis_and_inset(p);
                    Ok(AnimationTimeline::View(axis, inset))
                })
            } else {
                Err(ParseError::Invalid)
            }
        }
        _ => Err(ParseError::Unexpected),
    })
}

/// `scroll([<scroller> || <axis>]?)`.
fn parse_scroll_args(p: &mut Parser<'_>) -> SpecifiedTimeline {
    let scroller = |p: &mut Parser<'_>| {
        p.try_parse(|p| {
            p.expect_one_of(&[
                ("nearest", TimelineScroller::Nearest),
                ("root", TimelineScroller::Root),
                ("self", TimelineScroller::Own),
            ])
        })
    };
    let first = p.try_parse(axis).ok();
    let scroller = scroller(p).unwrap_or_default();
    let axis = first.or_else(|| p.try_parse(axis).ok()).unwrap_or_default();
    AnimationTimeline::Scroll(scroller, axis)
}

/// One item of `animation-range-start` or `-end`: `normal | <length-percentage> |
/// <timeline-range-name> <length-percentage>?`.
pub(crate) fn parse_bound(p: &mut Parser<'_>) -> ParseResult<SpecifiedBound> {
    if p.try_parse(|p| p.expect_ident_matching("normal")).is_ok() {
        return Ok(RangeBound::normal());
    }
    let name = p
        .try_parse(|p| RangeName::of(p.expect_ident()?).ok_or(ParseError::Unexpected))
        .ok();
    let offset = p.try_parse(|p| parse_length_percentage(p, LengthOptions::LENGTH_PERCENTAGE));
    match (name, offset) {
        (None, Err(error)) => Err(error),
        (name, offset) => Ok(RangeBound {
            name,
            offset: offset.ok(),
        }),
    }
}

/// One item of `animation-range`: a start and an optional end. Without an end, a named start
/// gives the end the same name at 100%; else the end is `normal`.
pub(crate) fn parse_bounds(p: &mut Parser<'_>) -> ParseResult<(SpecifiedBound, SpecifiedBound)> {
    let start = parse_bound(p)?;
    let end = if p.is_exhausted() {
        RangeBound {
            name: start.name,
            offset: None,
        }
    } else {
        parse_bound(p)?
    };
    Ok((start, end))
}

// ----- Texts -----

/// The items joined with commas.
fn commas<T>(items: &[T], text: impl Fn(&T) -> String) -> String {
    items.iter().map(text).collect::<Vec<_>>().join(", ")
}

/// The text of an identifier.
fn ident_text(name: &str) -> String {
    let mut out = String::new();
    serialize_identifier(name, &mut out);
    out
}

/// The text of `scroll-timeline-name` or `view-timeline-name`.
pub(crate) fn names_text(names: &[Option<Arc<str>>]) -> String {
    commas(names, |name| {
        name.as_deref()
            .map_or_else(|| "none".to_owned(), ident_text)
    })
}

/// The text of `scroll-timeline-axis` or `view-timeline-axis`.
pub(crate) fn axes_text(axes: &[TimelineAxis]) -> String {
    commas(axes, |axis| axis.as_str().to_owned())
}

/// The text of `timeline-scope`.
pub(crate) fn scope_text(names: &[Arc<str>]) -> String {
    if names.is_empty() {
        return "none".to_owned();
    }
    commas(names, |name| ident_text(name))
}

/// The text of the computed `view-timeline-inset`.
pub(crate) fn insets_text(insets: &[super::TimelineInset]) -> String {
    commas(insets, |inset| pair_text(&inset_words(inset)))
}

/// The two sides of a computed inset as texts.
fn inset_words(inset: &super::TimelineInset) -> [String; 2] {
    inset
        .each_ref()
        .map(|side| side.as_ref().map_or_else(|| "auto".to_owned(), length_text))
}

/// Two texts, or one if they are equal.
fn pair_text([start, end]: &[String; 2]) -> String {
    if start == end {
        start.clone()
    } else {
        format!("{start} {end}")
    }
}

/// The text of a computed length-percentage.
fn length_text(v: &LengthPercentage) -> String {
    crate::cssom::resolved::length_percentage_text(v)
}

/// The text of `view-timeline-inset` in `element.style`.
pub(crate) fn declared_insets(tokens: &[ComponentValue]) -> Option<String> {
    Parser::new(tokens).parse_entirely(parse_insets).ok()?;
    let items: Vec<&[ComponentValue]> = split_commas(tokens);
    Some(commas(&items, |item| pair_text(&declared_inset(item))))
}

/// The two sides of a written inset (an item of `view-timeline-inset`, `view-timeline` or the
/// arguments of `view()`, whose axis and name are left out), as texts.
fn declared_inset(item: &[ComponentValue]) -> [String; 2] {
    let mut sides = item
        .iter()
        .filter(|v| match v {
            ComponentValue::Whitespace => false,
            ComponentValue::Ident(i) => i.eq_ignore_ascii_case("auto"),
            _ => true,
        })
        .map(|v| serialize_value(std::slice::from_ref(v), ValueStyle::LENGTH));
    let start = sides.next().unwrap_or_else(|| "auto".to_owned());
    let end = sides.next().unwrap_or_else(|| start.clone());
    [start, end]
}

/// The text of the computed `animation-timeline`.
pub(crate) fn timelines_text(items: &[AnimationTimeline]) -> String {
    commas(items, |item| {
        let inset = match item {
            AnimationTimeline::View(_, inset) => inset_words(inset),
            _ => auto_inset(),
        };
        timeline_text(item, &inset)
    })
}

/// The text of the declared `animation-timeline` with the value `tokens`.
pub(crate) fn declared_timelines(items: &[SpecifiedTimeline], tokens: &[ComponentValue]) -> String {
    let written = split_commas(tokens);
    let texts: Vec<String> = items
        .iter()
        .enumerate()
        .map(|(i, item)| {
            let function = written
                .get(i)
                .copied()
                .unwrap_or(&[])
                .iter()
                .find_map(|v| match v {
                    ComponentValue::Function(f) => Some(declared_inset(&f.arguments)),
                    _ => None,
                });
            timeline_text(item, &function.unwrap_or_else(auto_inset))
        })
        .collect();
    texts.join(", ")
}

fn auto_inset() -> [String; 2] {
    ["auto".to_owned(), "auto".to_owned()]
}

/// The text of one timeline, without the defaults `nearest`, `block` and `auto`; `inset` holds
/// the texts of the insets of `view()`.
fn timeline_text<L>(item: &AnimationTimeline<L>, inset: &[String; 2]) -> String {
    let axis = |axis: &TimelineAxis| (*axis != TimelineAxis::Block).then(|| axis.as_str());
    let words =
        |words: [Option<&str>; 2]| words.into_iter().flatten().collect::<Vec<_>>().join(" ");
    match item {
        AnimationTimeline::Auto => "auto".to_owned(),
        AnimationTimeline::None => "none".to_owned(),
        AnimationTimeline::Named(name) => ident_text(name),
        AnimationTimeline::Scroll(scroller, a) => {
            let scroller = (*scroller != TimelineScroller::Nearest).then(|| scroller.as_str());
            format!("scroll({})", words([scroller, axis(a)]))
        }
        AnimationTimeline::View(a, _) => {
            let inset = pair_text(inset);
            let inset = (inset != "auto").then_some(inset.as_str());
            format!("view({})", words([axis(a), inset]))
        }
    }
}

/// The text of a bound; the offset is left out when it is the default of the side (0% for the
/// start, 100% for the end).
pub(crate) fn bound_text(bound: &RangeBound, end: bool) -> String {
    let default = LengthPercentage::Percent(if end { 1.0 } else { 0.0 });
    let offset = bound
        .offset
        .as_ref()
        .filter(|v| bound.name.is_none() || **v != default);
    join_bound(bound.name, offset.map(length_text))
}

/// The text of the declared bound `bound`, whose written offset is `offset`.
fn declared_bound(bound: &SpecifiedBound, end: bool, offset: impl FnOnce() -> String) -> String {
    let default = Lp::Percentage(if end { 1.0 } else { 0.0 });
    let written = bound
        .offset
        .as_ref()
        .is_some_and(|v| bound.name.is_none() || *v != default);
    join_bound(bound.name, written.then(offset))
}

fn join_bound(name: Option<RangeName>, offset: Option<String>) -> String {
    match (name, offset) {
        (None, None) => "normal".to_owned(),
        (None, Some(offset)) => offset,
        (Some(name), None) => name.as_str().to_owned(),
        (Some(name), Some(offset)) => format!("{} {offset}", name.as_str()),
    }
}

/// The text of the declared `animation-range-start` or `-end` with the value `tokens`.
pub(crate) fn declared_bounds(
    items: &[SpecifiedBound],
    end: bool,
    tokens: &[ComponentValue],
) -> String {
    let written = split_commas(tokens);
    let texts: Vec<String> = items
        .iter()
        .enumerate()
        .map(|(i, item)| {
            let written = written.get(i).copied().unwrap_or(&[]);
            declared_bound(item, end, || {
                written_offsets(written).pop().unwrap_or_default()
            })
        })
        .collect();
    texts.join(", ")
}

/// The expansion of an `animation-range` value: the texts of the start and end lists. `None` if
/// the value is not valid.
pub(crate) fn expand_range(tokens: &[ComponentValue]) -> Option<Vec<String>> {
    let mut starts = Vec::new();
    let mut ends = Vec::new();
    for pair in split_commas(tokens) {
        let (start, end) = Parser::new(pair).parse_entirely(parse_bounds).ok()?;
        let offsets = written_offsets(pair);
        let first = offsets.first().cloned().unwrap_or_default();
        let last = offsets.last().cloned().unwrap_or_default();
        starts.push(declared_bound(&start, false, || first));
        ends.push(declared_bound(&end, true, || last));
    }
    Some(vec![starts.join(", "), ends.join(", ")])
}

/// The written offsets of the bounds in `value`, as texts.
fn written_offsets(value: &[ComponentValue]) -> Vec<String> {
    value
        .iter()
        .filter(|v| !matches!(v, ComponentValue::Whitespace | ComponentValue::Ident(_)))
        .map(|v| serialize_value(std::slice::from_ref(v), ValueStyle::LENGTH))
        .collect()
}

/// The expansion of a `scroll-timeline` or `view-timeline` (`view`) value: the texts of its
/// longhands. `None` if the value is not valid.
pub(crate) fn expand_timeline(view: bool, tokens: &[ComponentValue]) -> Option<Vec<String>> {
    let mut lists = [const { Vec::new() }; 3];
    for item in split_commas(tokens) {
        let mut p = Parser::new(item);
        let (name, axis) = if view {
            let (name, axis, _) = p.parse_entirely(parse_view_timeline).ok()?;
            (name, axis)
        } else {
            p.parse_entirely(parse_scroll_timeline).ok()?
        };
        let [names, axes, insets] = &mut lists;
        names.push(names_text(&[name]));
        axes.push(axis.as_str().to_owned());
        insets.push(pair_text(&declared_inset(item)));
    }
    let mut texts: Vec<String> = lists.iter().map(|list| list.join(", ")).collect();
    if !view {
        texts.pop();
    }
    Some(texts)
}

/// The value of `scroll-timeline` or `view-timeline` from the texts of its longhands: the
/// default axis and inset are left out. Empty when the lists differ in length.
pub(crate) fn timeline_value(texts: &[&str]) -> String {
    let lists: Vec<Vec<&str>> = texts
        .iter()
        .map(|t| crate::animation::transition_properties::split_list(t))
        .collect();
    let count = lists.first().map_or(0, Vec::len);
    if lists.iter().any(|list| list.len() != count) {
        return String::new();
    }
    let items: Vec<String> = (0..count)
        .map(|i| {
            let words = lists.iter().enumerate().filter_map(|(part, list)| {
                let word = list.get(i).copied()?;
                let default = ["", "block", "auto"].get(part).copied();
                (Some(word) != default).then_some(word)
            });
            words.collect::<Vec<_>>().join(" ")
        })
        .collect();
    items.join(", ")
}
