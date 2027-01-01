//! HTML in SVG: the `foreignObject` element (ADR 0225). The boxes, hits and texts come from
//! Chrome 159; the pictures are compared with the same HTML without an SVG around it.

#![allow(clippy::unwrap_used)] // Test code.

use std::sync::Arc;
use std::time::Duration;

use swb_engine::{Page, Size};

mod common;
use common::script_lines::compare_within;
use common::{CASE_PAGE, OnePage, new_page, on_page_thread, render_viewport, value};

/// `Arial` is Liberation Sans here, which has the same widths.
const PAGE: &str = "<!DOCTYPE html><meta charset=utf-8>\
    <style>body{margin:8px;font:16px/20px Arial}</style><body>";

/// Widths of text differ by rounded advance widths.
const TOLERANCE: f64 = 0.1;

#[test]
fn boxes_are_as_in_chrome() {
    compare_within(
        PAGE,
        include_str!("data/foreign-object.js"),
        include_str!("data/foreign-object.txt"),
        TOLERANCE,
        &[],
    );
}

#[test]
fn hits_scrolling_and_changes_are_as_in_chrome() {
    compare_within(
        PAGE,
        include_str!("data/foreign-object-changes.js"),
        include_str!("data/foreign-object-changes.txt"),
        TOLERANCE,
        // Chrome clips hits in other coordinates than the picture; `width.baseVal`.
        &["clipped", "interfaces"],
    );
}

#[test]
fn hits_at_corners_and_clip_paths_are_as_in_chrome() {
    compare_within(
        PAGE,
        include_str!("data/foreign-object-hits.js"),
        include_str!("data/foreign-object-hits.txt"),
        TOLERANCE,
        // The corners of a `border-radius` are hit, of every box.
        &[
            "div",
            "div bg",
            "child",
            "svg",
            "fo",
            "fo bg",
            "fo visible",
            "fo child",
        ],
    );
}

/// Elements of SVG outside of an `<svg>`, `transform-origin` in HTML and SVG, hits through clip
/// paths, and what a scroll container around an `<svg>` scrolls to.
#[test]
fn svg_elements_without_a_root_have_no_boxes() {
    compare_within(
        PAGE,
        include_str!("data/svg-without-root.js"),
        include_str!("data/svg-without-root.txt"),
        TOLERANCE,
        // The computed `display` of such `title` and `style` elements (`inline`); clipped hits and
        // corners as above.
        &[
            "alone title",
            "alone style",
            "clip circle",
            "clip circle 2",
            "clip inset",
            "clip url",
            "clip url rect",
            "rounded",
        ],
    );
}

#[test]
fn inner_text_has_the_text_of_svg_as_in_chrome() {
    compare_within(
        PAGE,
        include_str!("data/svg-inner-text.js"),
        include_str!("data/svg-inner-text.txt"),
        TOLERANCE,
        &[],
    );
}

/// The rules of the user agent for the elements of SVG do not match HTML with the same names.
#[test]
fn links_and_pseudo_elements_are_as_in_chrome() {
    compare_within(
        PAGE,
        include_str!("data/foreign-object-rules.js"),
        include_str!("data/foreign-object-rules.txt"),
        TOLERANCE,
        // The computed `display` of a marker, and `revert` on an SVG `a`, whose rules are hints.
        &["list item", "revert"],
    );
}

/// The caret moves over the lines of the HTML; it does not leave it, and an `<svg>` is one
/// character for the text around it.
#[test]
fn the_caret_moves_in_html_in_svg() {
    compare_within(
        PAGE,
        include_str!("data/foreign-object-caret.js"),
        include_str!("data/foreign-object-caret.txt"),
        TOLERANCE,
        &[
            // The anchor stays at the boundary point of the element.
            "html 8", "fo 8", "text 8", //
            // At the edges of the HTML.
            "fo 5", "fo 10", "fo 11", "text 5", "text 10", "text 11",
        ],
    );
}

/// Edits in the HTML of an SVG that is in an editing host stay in that HTML.
#[test]
fn edits_in_an_editing_host_stay_in_the_html_in_svg() {
    compare_within(
        PAGE,
        include_str!("data/foreign-object-editing.js"),
        include_str!("data/foreign-object-editing.txt"),
        TOLERANCE,
        // The caret does not go from the text around an `<svg>` into it, and back.
        &["move forward line", "from p 6 forward", "from q 0 backward"],
    );
}

fn page(html: &str) -> Page {
    let mut page = new_page(
        Arc::new(OnePage::with_data_urls(html)),
        1,
        Size::new(300.0, 200.0),
    );
    page.set_javascript(true);
    page.navigate(CASE_PAGE.parse().unwrap());
    assert!(page.wait_until_loaded(Duration::from_secs(20)));
    page
}

const STYLE: &str = "<!DOCTYPE html><style>body{margin:0;font:16px/20px Arial}svg{display:block}\
    .b{position:absolute;overflow:hidden;box-sizing:border-box}</style>";

/// Asserts that two pages look the same, and not like an empty one.
fn assert_same_pictures(name: &str, a: &str, b: &str) {
    let draw = |body: &str| {
        let picture = render_viewport(&mut page(&format!("{STYLE}{body}")));
        picture.data().to_vec()
    };
    let (first, second) = (draw(a), draw(b));
    assert!(first == second, "{name}: the pictures differ");
    assert!(first != draw(""), "{name}: nothing is drawn");
}

#[test]
fn html_in_svg_is_painted_as_outside() {
    on_page_thread(|| {
        let inner = "<div style='background:#fc8;margin:4px'>some <b>text</b></div>\
            <div style='position:absolute;right:3px;bottom:3px;width:20px;height:10px;\
            background:navy'></div><div style='width:300px;height:9px;background:red'></div>";
        let box_style = "background:#def;border:2px solid teal;padding:3px;border-radius:9px";
        let html = |more: &str| {
            format!(
                "<div class=b style='left:10px;top:20px;width:150px;height:100px;{box_style};\
                 {more}'>{inner}</div>"
            )
        };
        let svg = |before: &str, attributes: &str, more: &str, after: &str| {
            format!(
                "<svg width=300 height=200>{before}<foreignObject x=10 y=20 width=150 height=100 \
                 {attributes} style='{box_style};{more}'>{inner}</foreignObject>{after}</svg>"
            )
        };
        assert_same_pictures("plain", &svg("", "", "", ""), &html(""));
        assert_same_pictures(
            "a group",
            &svg("<g opacity=.5>", "", "", "</g>"),
            &html("opacity:.5"),
        );
        assert_same_pictures(
            "opacity",
            &svg("", "opacity=.5", "", ""),
            &html("opacity:.5"),
        );
        assert_same_pictures(
            "a transform",
            &svg("", "transform='translate(20 10) scale(1.5)'", "", ""),
            &html("transform-origin:-10px -20px;transform:translate(20px,10px) scale(1.5)"),
        );
        assert_same_pictures(
            "the order of painting",
            &svg(
                "<rect width=50 height=50 fill=lime />",
                "",
                "",
                "<rect x=100 y=60 width=90 height=90 fill=purple />",
            ),
            &format!(
                "<div class=b style='left:0;top:0;width:50px;height:50px;background:lime'></div>\
                 {}<div class=b style='left:100px;top:60px;width:90px;height:90px;\
                 background:purple'></div>",
                html("")
            ),
        );
    });
}

/// A change of a style, of an attribute and of the HTML gives the picture of a fresh page; the
/// check mode compares each kept layout with a full one.
#[test]
fn changes_reach_the_html_in_svg() {
    on_page_thread(|| {
        swb_engine::set_restyle_check(true);
        let svg = |fo: &str, div: &str, text: &str| {
            format!(
                "{STYLE}<svg id=s width=300 height=200><foreignObject id=f x=10 y=20 {fo}>\
                 <div id=d {div}>{text}</div></foreignObject></svg>"
            )
        };
        let changes = [
            (
                "d.style.color = 'red'",
                "width=150 height=90",
                "style='color:red'",
                "one",
            ),
            (
                "f.style.background = 'yellow'",
                "width=150 height=90 style='background:yellow'",
                "style='color:red'",
                "one",
            ),
            (
                "f.setAttribute('width', 40)",
                "width=40 height=90 style='background:yellow'",
                "style='color:red'",
                "one",
            ),
            (
                "d.textContent = 'two words'",
                "width=40 height=90 style='background:yellow'",
                "style='color:red'",
                "two words",
            ),
            (
                "f.setAttribute('transform', 'rotate(10)')",
                "width=40 height=90 style='background:yellow' transform='rotate(10)'",
                "style='color:red'",
                "two words",
            ),
            (
                "d.style.transform = 'scale(2)'",
                "width=40 height=90 style='background:yellow' transform='rotate(10)'",
                "style='color:red;transform:scale(2)'",
                "two words",
            ),
        ];
        let mut changed = page(&svg("width=150 height=90", "", "one"));
        for (script, fo, div, text) in changes {
            value(
                &mut changed,
                &format!(
                    "{{ const f = document.getElementById('f'), d = document.getElementById('d'); \
                     {script}; }} 1"
                ),
            );
            let picture = render_viewport(&mut changed);
            let fresh = render_viewport(&mut page(&svg(fo, div, text)));
            assert!(picture.data() == fresh.data(), "after {script}");
        }
    });
}

/// An SVG image with HTML in it looks as the same HTML in the page.
#[test]
fn svg_images_show_their_html() {
    on_page_thread(|| {
        let content = "<div xmlns='http://www.w3.org/1999/xhtml' style='background:%23fc8;\
            display:flex;gap:5px'><i style='flex:1;background:lime'></i>\
            <i style='flex:2;height:30px;background:navy'></i></div>";
        let image = format!(
            "<img style='display:block' src=\"data:image/svg+xml,\
             <svg xmlns='http://www.w3.org/2000/svg' width='200' height='100'>\
             <foreignObject x='10' y='20' width='150' height='70'>{content}</foreignObject>\
             </svg>\">"
        );
        let inline = format!(
            "<svg width=200 height=100><foreignObject x=10 y=20 width=150 height=70>{}\
             </foreignObject></svg>",
            content.replace("%23", "#")
        );
        assert_same_pictures("an image", &image, &inline);
    });
}
