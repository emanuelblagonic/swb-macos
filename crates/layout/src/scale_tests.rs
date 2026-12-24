//! Layout at a page scale other than 1 (M24 step 4a, ADR 0063 section 5):
//! the roundings that copy Chromium's are made in device px. The rules are
//! the ones that Chromium 148 showed with a real device scale (the `z4-*`
//! cases of `tools/probes/zoom-scale.json`); these tests check them against
//! swb's own layout at scale 1 of the device sizes, so that they hold for
//! the test fonts too.

use crate::test_support::{body, layout_html, layout_html_at};

/// The height and width of `#t` (a line of text in `font` with `line-height:
/// normal`) at the page scale `scale`, in device px.
fn text_box(font: &str, scale: f32) -> (f32, f32) {
    let l = layout_html_at(
        &body(&format!(
            "<div style='font:{font};line-height:normal'><span id=t \
             style='white-space:nowrap'>The quick brown fox jumps over the lazy dog</span></div>"
        )),
        scale,
    );
    let r = l.rect("t");
    (r.height * scale, r.width * scale)
}

#[test]
fn text_is_shaped_and_measured_at_the_device_size() {
    // 14 px at 0.9 is 12.6 device px: the same line height and width as
    // 12.6 px at scale 1 (Chromium: 14 px text is 15.56 CSS px high at 90 %).
    for (size, scale) in [
        (14.0_f32, 0.9_f32),
        (16.0, 1.1),
        (13.0, 1.25),
        (16.0, 0.666_667),
    ] {
        let device = size * scale;
        let (height, width) = text_box(&format!("{size}px sans-serif"), scale);
        let (height_1, width_1) = text_box(&format!("{device}px sans-serif"), 1.0);
        assert!(
            (height - height_1).abs() < 1e-3,
            "{size} px at {scale}: {height} {height_1}"
        );
        assert!(
            (width - width_1).abs() < 1e-2,
            "{size} px at {scale}: {width} {width_1}"
        );
        // Whole device px for the line height, 1/64 device px for the width.
        assert!(
            (height - height.round()).abs() < 1e-3,
            "{size} px at {scale}: {height}"
        );
        assert!((width * 64.0 - (width * 64.0).round()).abs() < 1e-2);
    }
}

#[test]
fn scale_one_lays_out_as_before() {
    let html = body("<p id=p style='border:1px solid;height:10.3px'>Text</p>");
    assert_eq!(
        layout_html(&html).rect("p"),
        layout_html_at(&html, 1.0).rect("p")
    );
}

#[test]
fn borders_are_whole_device_px() {
    // Chromium 148: 1 px is 1.11 CSS px at 0.9 and 0.667 at 1.5; 3 px is
    // 2.22 at 0.9; 0.3 px is 0.5 at 2.
    let html = body(
        "<div id=a style='border:1px solid;width:10px;height:10px'></div>\
         <div id=b style='border:3px solid;width:10px;height:10px'></div>\
         <div id=c style='border:0.3px solid;width:10px;height:10px'></div>",
    );
    let width = |l: &crate::test_support::TestLayout, id: &str| l.rect(id).width - 10.0;
    let l = layout_html_at(&html, 0.9);
    assert!((width(&l, "a") - 2.0 / 0.9).abs() < 1e-4);
    assert!((width(&l, "b") - 4.0 / 0.9).abs() < 1e-4);
    let l = layout_html_at(&html, 1.5);
    assert!((width(&l, "a") - 2.0 / 1.5).abs() < 1e-4);
    let l = layout_html_at(&html, 2.0);
    assert!((width(&l, "c") - 1.0).abs() < 1e-4);
}

#[test]
fn sizes_are_layout_units_of_device_px() {
    // Chromium 148: `height: 24px` is 1689/64 device px at 1.1; 1000 of
    // them are 23,991.5 CSS px.
    let html = body(&format!(
        "<div id=s>{}</div>",
        "<div style='height:24px'></div>".repeat(1000)
    ));
    let l = layout_html_at(&html, 1.1);
    let height = l.rect("s").height;
    assert!(
        (height - 1000.0 * 1689.0 / 64.0 / 1.1).abs() < 0.5,
        "{height}"
    );
}

#[test]
fn flex_lines_break_in_layout_units_of_device_px() {
    // Chromium 148: four items of 25.001 % of 1000 px fit one line at
    // scale 1 (250.01 px is 250 in units of 1/64 px) but not at 2 (500.02
    // device px is 500.015625).
    let html = body(&format!(
        "<div style='display:flex;flex-wrap:wrap;width:1000px'>{}</div>",
        "<div style='width:25.001%;height:4px;flex:none' id=i></div>".repeat(3)
            + "<div style='width:25.001%;height:4px;flex:none' id=last></div>"
    ));
    assert_eq!(layout_html_at(&html, 1.0).rect("last").y, 0.0);
    assert_eq!(layout_html_at(&html, 2.0).rect("last").y, 4.0);
}

#[test]
fn text_fields_are_whole_device_px_wide() {
    // Chromium 148 (`z4-controls-*`): the content box of a text field is
    // whole device px, from the character widths at the device size.
    let field = |size: f32, scale: f32| {
        let html = body(&format!(
            "<input id=i size=20 style='font:{size}px sans-serif;padding:0;border:0'>"
        ));
        layout_html_at(&html, scale).rect("i").width * scale
    };
    for scale in [0.9_f32, 1.1, 1.25] {
        let width = field(13.0, scale);
        assert!((width - width.round()).abs() < 1e-3, "{width} at {scale}");
        assert!(
            (width - field(13.0 * scale, 1.0)).abs() < 1e-3,
            "{width} at {scale}"
        );
    }
}
