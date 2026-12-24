//! `ex` and `ch` from the font in the cascade (ADR 0053): which font an
//! element's lengths read, the fallback of an unmeasured font and the
//! pending list.

use std::sync::Arc;

use swb_css::MediaEnvironment;
use swb_dom::parse_html;

use super::test_util::*;
use super::*;
use crate::font_units::{FontUnitKey, FontUnitMeasure, FontUnitRatios, FontUnits};
use crate::values::{FontFamily, FontStyle};

fn key(name: &str, weight: f32) -> FontUnitKey {
    FontUnitKey {
        families: Arc::from([FontFamily::Named(name.into())]),
        weight,
        style: FontStyle::Normal,
        stretch: 100.0,
        sized: false,
    }
}

fn ratios(ex: f32, ch: f32) -> FontUnitRatios {
    FontUnitRatios { ex, ch }
}

/// The computed styles of `html` with `css` and the font measures `units`.
fn styled(html: &str, css: &str, units: &FontUnits) -> StyleMap {
    let doc = parse_html(html);
    let st = stylist(&doc, css);
    let sizes = ContainerSizes::new().with_font_units(units.clone());
    compute_styles_with_containers(
        &doc,
        &st,
        &MediaEnvironment::default(),
        &ElementStates::default(),
        &base(),
        &sizes,
    )
}

fn width_of(map: &StyleMap, doc_html: &str, id: &str) -> f32 {
    let doc = parse_html(doc_html);
    let node = node(&doc, id);
    match &map.get(node).expect("the element has a style").width {
        // Rounded to 0.01 px: the products are floats.
        crate::values::Size::LengthPercentage(lp) => (lp.resolve(0.0) * 100.0).round() / 100.0,
        other => panic!("not a length: {other:?}"),
    }
}

const HTML: &str = "<p id=a>x</p><p id=b>y</p>";

#[test]
fn an_unmeasured_font_gives_half_an_em_and_is_pending() {
    let units = FontUnits::new();
    let css = "#a{font:20px A;width:10ch;height:2ex}";
    let map = styled(HTML, css, &units);
    assert_eq!(width_of(&map, HTML, "a"), 100.0);
    assert_eq!(units.take_pending(), vec![key("A", 400.0)]);
}

#[test]
fn a_measured_font_gives_its_ex_and_ch() {
    let units = FontUnits::new();
    units.set(key("A", 400.0), ratios(0.4, 0.6));
    let css = "#a{font:20px A;width:10ch}#b{font:20px A;width:10ex}";
    let map = styled(HTML, css, &units);
    assert_eq!(width_of(&map, HTML, "a"), 120.0);
    assert_eq!(width_of(&map, HTML, "b"), 80.0);
    assert_eq!(units.take_pending().len(), 0);
}

#[test]
fn weight_selects_the_measured_font() {
    let units = FontUnits::new();
    units.set(key("A", 400.0), ratios(0.4, 0.6));
    units.set(key("A", 700.0), ratios(0.4, 0.7));
    // `bold` set after `width`: the element's own weight counts for every
    // length, whatever the order of the declarations.
    let css = "#a{width:10ch;font:20px A}#b{width:10ch;font:bold 20px A}";
    let map = styled(HTML, css, &units);
    assert_eq!(width_of(&map, HTML, "a"), 120.0);
    assert_eq!(width_of(&map, HTML, "b"), 140.0);
}

#[test]
fn the_font_of_the_parent_is_inherited() {
    let units = FontUnits::new();
    units.set(key("A", 400.0), ratios(0.4, 0.6));
    let html = "<div id=d><p id=a>x</p></div>";
    let css = "#d{font:20px A}#a{width:10ch}";
    let map = styled(html, css, &units);
    assert_eq!(width_of(&map, html, "a"), 120.0);
}

#[test]
fn font_size_reads_the_parents_font() {
    let units = FontUnits::new();
    units.set(key("A", 400.0), ratios(0.4, 0.6));
    units.set(key("B", 700.0), ratios(0.4, 0.8));
    let html = "<div id=d><p id=a>x</p></div>";
    // The size is 2ch of the parent's font (A: 2 * 10 * 0.6 = 12px); the
    // width is 1ch of the element's own font (B bold: 12 * 0.8).
    let css = "#d{font:10px A}#a{font:bold 2ch B;width:1ch}";
    let map = styled(html, css, &units);
    let doc = parse_html(html);
    let style = map.get(node(&doc, "a")).expect("the element has a style");
    assert!((style.font_size - 12.0).abs() < 1e-4, "{}", style.font_size);
    assert!((width_of(&map, html, "a") - 9.6).abs() < 1e-4);
}

#[test]
fn a_page_without_the_units_needs_no_measure() {
    let units = FontUnits::new();
    let css = "#a{font:20px A;width:10em}#b{font:bold 12px B;height:3px}";
    styled(HTML, css, &units);
    assert_eq!(units.take_pending().len(), 0);
}

#[test]
fn a_context_outside_the_cascade_keeps_half_an_em() {
    use crate::values::{Length, LengthContext, LengthUnit};
    let ctx = LengthContext {
        font_size: 20.0,
        ..LengthContext::DEFAULT
    };
    let ch = Length {
        value: 10.0,
        unit: LengthUnit::Ch,
    };
    assert_eq!(ch.to_px(&ctx), 100.0);
}

/// The size of an element does not make a new font: nested sizes in `ch` are
/// right after one measure.
#[test]
fn nested_sizes_need_one_measure() {
    let units = FontUnits::new();
    let html = "<div id=a><div id=b><div id=c>x</div></div></div>";
    let css = "body{font:17px system-ui}div{font-size:2ch}";
    let ratio = |ch| ratios(0.5, ch);
    let measure = FontUnitMeasure([ratio(0.6), ratio(0.55), ratio(0.5), ratio(0.5)]);
    styled(html, css, &units);
    let pending = units.take_pending();
    assert_eq!(pending.len(), 1);
    assert_eq!(pending[0].sized, cfg!(target_os = "macos"));
    assert!(units.set(pending[0].clone(), measure));
    let map = styled(html, css, &units);
    assert_eq!(units.take_pending().len(), 0);
    let doc = parse_html(html);
    let size = |id| map.get(node(&doc, id)).expect("a style").font_size;
    // 2ch at 17 px is 20.4 px; there 1ch is 0.536em; 21.869 px has 0.5213em.
    assert!((size("a") - 20.4).abs() < 1e-3, "{}", size("a"));
    assert!((size("b") - 21.869).abs() < 1e-3, "{}", size("b"));
    assert!((size("c") - 22.801).abs() < 1e-2, "{}", size("c"));
}
