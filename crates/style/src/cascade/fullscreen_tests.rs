//! The style of a fullscreen element (ADR 0048 section 10, M15 step 5):
//! the user-agent rules of the Fullscreen API with `!important`, the
//! `::backdrop`, `:fullscreen` and `:-webkit-full-screen`, the `overflow` of
//! the root, and the inertness of the rest of the document. The values are
//! those that Chromium 148 measured in the cases `fullscreen-style` and
//! `fullscreen-style-rules` of `tools/probes/fullscreen-api.json` and in
//! `tools/probes/fullscreen-focus.json`.

use swb_css::MediaEnvironment;
use swb_dom::{Document, parse_html};

use super::test_util::node;
use super::*;
use crate::values::Position;
use crate::values::*;

/// Parses `html`, makes the elements `ids` fullscreen in order and styles the
/// document with the author sheet `css`.
fn render(html: &str, css: &str, ids: &[&str]) -> (Document, StyleMap) {
    let mut doc = parse_html(&format!("<!DOCTYPE html>{html}"));
    for id in ids {
        let element = node(&doc, id);
        assert!(doc.fullscreen_push(element));
    }
    let base = Url::parse("https://example.com/").expect("valid URL");
    let mut stylist = Stylist::new(doc.quirks_mode);
    stylist.add_author_sheet(&swb_css::parse_stylesheet(css), &base);
    let map = compute_styles(
        &doc,
        &stylist,
        &MediaEnvironment::default(),
        &ElementStates::default(),
        &base,
    );
    (doc, map)
}

fn style<'a>(doc: &Document, map: &'a StyleMap, id: &str) -> &'a ComputedStyle {
    map.get(node(doc, id))
        .unwrap_or_else(|| panic!("#{id} has no style"))
}

#[test]
fn the_user_agent_rules_win_over_author_sizes() {
    let (doc, map) = render(
        "<div id=box>b</div><p id=other>o</p>",
        "#box { width: 200px; height: 100px; margin: 50px; position: absolute; \
         transform: rotate(10deg); box-sizing: content-box; max-width: 10px; min-height: 90px; }",
        &["box"],
    );
    let s = style(&doc, &map, "box");
    assert_eq!(s.position, Position::Fixed);
    assert_eq!(s.box_sizing, BoxSizing::BorderBox);
    assert_eq!(s.margin_left, LengthPercentageOrAuto::ZERO);
    assert_eq!(
        s.width,
        Size::LengthPercentage(LengthPercentage::Percent(1.0))
    );
    assert_eq!(
        s.height,
        Size::LengthPercentage(LengthPercentage::Percent(1.0))
    );
    assert!(s.transform.is_empty());
    // The user-agent `object-fit` is not `!important`.
    assert_eq!(s.object_fit, ObjectFit::Contain);
    // The rest of the document keeps its style.
    assert_eq!(style(&doc, &map, "other").position, Position::Static);
}

#[test]
fn an_author_rule_for_the_state_and_the_backdrop_applies() {
    let (doc, map) = render(
        "<div id=box>b</div>",
        "#box:fullscreen { background-color: red; } #box::backdrop { opacity: .5; border: 3px solid } \
         #box:-webkit-full-screen { color: green }",
        &["box"],
    );
    let s = style(&doc, &map, "box");
    assert_eq!(s.background_color, Color::Rgba(Rgba::rgb(255, 0, 0)));
    assert_eq!(s.color, Rgba::rgb(0, 128, 0));
    let backdrop = map
        .pseudo(node(&doc, "box"), PseudoKind::Backdrop)
        .expect("a backdrop");
    assert_eq!(backdrop.background_color, Color::Rgba(Rgba::rgb(0, 0, 0)));
    assert_eq!(backdrop.opacity, 0.5);
    assert_eq!(backdrop.position, Position::Fixed);
}

#[test]
fn the_root_does_not_get_the_box_rules_and_its_overflow_is_hidden() {
    let (doc, map) = render("<div id=box>b</div>", "html { overflow: scroll }", &["box"]);
    let root = doc.document_element().expect("root");
    let s = map.get(root).expect("root style");
    assert_eq!(
        (s.overflow_x, s.overflow_y),
        (Overflow::Hidden, Overflow::Hidden)
    );
    // The root itself as the fullscreen element (M21 step 1; `YouTube`'s
    // player does it): it keeps its box (`position: static`, its own
    // `overflow`), gets `overlay: auto` and no backdrop (case
    // `root-fullscreen`).
    let mut doc = parse_html("<!DOCTYPE html><div id=box>b</div>");
    let root = doc.document_element().expect("root");
    assert!(doc.fullscreen_push(root));
    let base = Url::parse("https://example.com/").expect("valid URL");
    let stylist = Stylist::new(doc.quirks_mode);
    let map = compute_styles(
        &doc,
        &stylist,
        &MediaEnvironment::default(),
        &ElementStates::default(),
        &base,
    );
    let s = map.get(root).expect("root style");
    assert_eq!(s.position, Position::Static);
    assert_eq!(
        (s.overflow_x, s.overflow_y),
        (Overflow::Visible, Overflow::Visible)
    );
    assert_eq!(s.overlay, Overlay::Auto);
    assert!(map.pseudo(root, PseudoKind::Backdrop).is_none());
}

#[test]
fn the_fullscreen_element_blocks_the_rest_like_a_modal_dialog() {
    let (doc, map) = render(
        "<p id=outside>o</p><div id=box><span id=inside>i</span></div>",
        "",
        &["box"],
    );
    assert!(style(&doc, &map, "outside").modal_inert);
    assert!(!style(&doc, &map, "box").modal_inert);
    assert!(!style(&doc, &map, "inside").modal_inert);
}

#[test]
fn an_iframe_loses_its_border_and_padding() {
    let (doc, map) = render(
        "<iframe id=f style='border: 5px solid; padding: 7px'></iframe>",
        "",
        &["f"],
    );
    let s = style(&doc, &map, "f");
    assert_eq!(s.border_top_width, 0.0);
    assert_eq!(s.padding_top, LengthPercentage::Px(0.0));
}
