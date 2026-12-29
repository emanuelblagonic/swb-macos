//! `border-image` (M28 step 6, ADR 0077 section 10): every case of the Chromium probe
//! `tools/probes/border-image.json`, with the answers of Chromium 148 in
//! `tests/data/border-image.json` (`swbtools probe --json --compact`, three equal runs).
//!
//! - `g-*` cases: the grammar, `element.style`, `cssText`, `getComputedStyle` and `CSS.supports`
//!   of the five longhands, `border-image` and `-webkit-border-image`, the rows where `border`
//!   resets them, inheritance, units, interpolation and `mask-border`.
//! - `px-*` cases: the colors at points of boxes with a border image of a 30 x 30 px picture
//!   (nine cells with two-colored edges, so that the copies of `repeat`, `round` and `space`
//!   show), of gradients and of an SVG, at the scales 1, 1.25 and 2, with outsets, fills,
//!   inline boxes that wrap, table cells and replaced elements.
//!
//! A point of Chromium's whose color is not one of the colors of the picture (the edge of a
//! scaled cell, a seam that the two browsers resample in another way) is not compared; the
//! points of gradients are compared within a few levels.
//!
//! [`DEPARTURES`] lists the answers of the `js` rows where swb differs (case, key in the answer,
//! Chromium's value, swb's value, reason); [`OTHER_DEPARTURES`] the `boxes`, `rects` and `pixels`
//! rows (case, row, the number of points that differ, reason).

// Test helpers outside `#[test]` functions unwrap too.
#![allow(clippy::unwrap_used)]

mod common;

use std::sync::Arc;
use std::time::Duration;

use serde_json::Value;
use swb_engine::{Page, Pixmap, Size, Url};

use common::probe_rows::{CaseSite, box_row, load_cases, number, viewport_of};
use common::{answer, new_page_at_scale, on_page_threads, rgb, settle};

/// The answers of the `js` rows where swb differs from Chromium 148: (case, key of the answer
/// object or the row number, Chromium's value, swb's value, why). The values are JSON text.
const DEPARTURES: &[(&str, &str, &str, &str, &str)] = &[
    (
        "g-source-forms",
        "border-image-source: -webkit-gradient(linear, left top, right top, from(red), to(blue))",
        "[true,\"-webkit-gradient(linear, 0% 0%, 100% 0%, from(red), to(blue))\",\"border-image-source: -webkit-gradient(linear, 0% 0%, 100% 0%, from(red), to(blue));\",\"-webkit-gradient(linear, 0% 0%, 100% 0%, from(rgb(255, 0, 0)), to(rgb(0, 0, 255)))\"]",
        "[true,\"-webkit-gradient(linear, left top, right top, from(red), to(blue))\",\"border-image-source: -webkit-gradient(linear, left top, right top, from(red), to(blue));\",\"none\"]",
        "swb parses the prefixed gradient as a valid value without an image; Chromium draws it and writes it with percentages",
    ),
    (
        "g-source-forms",
        "border-image-source: -webkit-image-set(url(a.png) 1x)",
        "[true,\"image-set(url(\\\"a.png\\\") 1x)\",\"border-image-source: image-set(url(\\\"a.png\\\") 1x);\",\"image-set(url(\\\"BASE/a.png\\\") 1dppx)\"]",
        "[true,\"-webkit-image-set(url(\\\"a.png\\\") 1x)\",\"border-image-source: -webkit-image-set(url(\\\"a.png\\\") 1x);\",\"url(\\\"BASE/a.png\\\")\"]",
        "swb keeps the chosen candidate as `url()` in the computed value; Chromium keeps `image-set()` with the resolution in `dppx` (the same for `background-image`)",
    ),
    (
        "g-source-forms",
        "border-image-source: -webkit-linear-gradient(red, blue)",
        "[true,\"-webkit-linear-gradient(top, red, blue)\",\"border-image-source: -webkit-linear-gradient(top, red, blue);\",\"-webkit-linear-gradient(top, rgb(255, 0, 0), rgb(0, 0, 255))\"]",
        "[true,\"-webkit-linear-gradient(red, blue)\",\"border-image-source: -webkit-linear-gradient(red, blue);\",\"linear-gradient(rgb(255, 0, 0), rgb(0, 0, 255))\"]",
        "swb takes the prefixed linear gradient as the standard one; Chromium keeps the prefixed text and the direction `top`",
    ),
    (
        "g-source-forms",
        "border-image-source: -webkit-radial-gradient(red, blue)",
        "[true,\"-webkit-radial-gradient(center, red, blue)\",\"border-image-source: -webkit-radial-gradient(center, red, blue);\",\"-webkit-radial-gradient(center, rgb(255, 0, 0), rgb(0, 0, 255))\"]",
        "[true,\"-webkit-radial-gradient(red, blue)\",\"border-image-source: -webkit-radial-gradient(red, blue);\",\"none\"]",
        "swb parses it as a valid value without an image; Chromium draws it",
    ),
    (
        "g-source-forms",
        "border-image-source: cross-fade(url(a.png), url(b.png), 50%)",
        "[false,\"\",\"\",\"none\"]",
        "[true,\"cross-fade(url(\\\"a.png\\\"), url(\\\"b.png\\\"), 50%)\",\"border-image-source: cross-fade(url(\\\"a.png\\\"), url(\\\"b.png\\\"), 50%);\",\"none\"]",
        "swb parses `cross-fade()` as a valid image that it does not draw; Chromium 148 does not know it",
    ),
    (
        "g-source-forms",
        "border-image-source: element(#x)",
        "[false,\"\",\"\",\"none\"]",
        "[true,\"element(#x)\",\"border-image-source: element(#x);\",\"none\"]",
        "as `cross-fade()`",
    ),
    (
        "g-source-forms",
        "border-image-source: image-set(\"a.png\" 2x)",
        "[true,\"image-set(url(\\\"a.png\\\") 2x)\",\"border-image-source: image-set(url(\\\"a.png\\\") 2x);\",\"image-set(url(\\\"BASE/a.png\\\") 2dppx)\"]",
        "[true,\"image-set(\\\"a.png\\\" 2x)\",\"border-image-source: image-set(\\\"a.png\\\" 2x);\",\"url(\\\"BASE/a.png\\\")\"]",
        "swb keeps the chosen candidate as `url()` in the computed value; Chromium keeps `image-set()` with the resolution in `dppx` (the same for `background-image`)",
    ),
    (
        "g-source-forms",
        "border-image-source: image-set(url(a.png) 1x)",
        "[true,\"image-set(url(\\\"a.png\\\") 1x)\",\"border-image-source: image-set(url(\\\"a.png\\\") 1x);\",\"image-set(url(\\\"BASE/a.png\\\") 1dppx)\"]",
        "[true,\"image-set(url(\\\"a.png\\\") 1x)\",\"border-image-source: image-set(url(\\\"a.png\\\") 1x);\",\"url(\\\"BASE/a.png\\\")\"]",
        "swb keeps the chosen candidate as `url()` in the computed value; Chromium keeps `image-set()` with the resolution in `dppx` (the same for `background-image`)",
    ),
    (
        "g-source-forms",
        "border-image-source: linear-gradient(currentcolor, blue)",
        "[true,\"linear-gradient(currentcolor, blue)\",\"border-image-source: linear-gradient(currentcolor, blue);\",\"linear-gradient(rgb(1, 2, 3), rgb(0, 0, 255))\"]",
        "[true,\"linear-gradient(currentcolor, blue)\",\"border-image-source: linear-gradient(currentcolor, blue);\",\"linear-gradient(currentcolor, rgb(0, 0, 255))\"]",
        "swb writes `currentcolor` in the computed gradient; Chromium writes the color of the element (the same for `background-image`)",
    ),
    (
        "g-source-forms",
        "border-image-source: paint(foo)",
        "[true,\"paint(foo)\",\"border-image-source: paint(foo);\",\"paint(foo)\"]",
        "[true,\"paint(foo)\",\"border-image-source: paint(foo);\",\"none\"]",
        "swb parses `paint()` as a valid image that it does not draw, and computes it to `none`; Chromium keeps the text",
    ),
    (
        "g-source-forms",
        "border-image-source: url('')",
        "[true,\"url(\\\"\\\")\",\"border-image-source: url(\\\"\\\");\",\"url(\\\"\\\")\"]",
        "[true,\"url(\\\"\\\")\",\"border-image-source: url(\\\"\\\");\",\"none\"]",
        "as `url()`",
    ),
    (
        "g-source-forms",
        "border-image-source: url()",
        "[true,\"url(\\\"\\\")\",\"border-image-source: url(\\\"\\\");\",\"url(\\\"\\\")\"]",
        "[true,\"url(\\\"\\\")\",\"border-image-source: url(\\\"\\\");\",\"none\"]",
        "swb reads an empty `url()` as no image; Chromium keeps `url(\"\")` in the computed value (the same for `background-image`)",
    ),
    (
        "g-shorthand",
        "border-image: image-set(url(a.png) 1x) 5 round",
        "[true,\"image-set(url(\\\"a.png\\\") 1x) 5 / 1 / 0 round\",\"border-image: image-set(url(\\\"a.png\\\") 1x) 5 / 1 / 0 round;\",\"image-set(url(\\\"BASE/a.png\\\") 1dppx) 5 / 1 / 0 round\"]",
        "[true,\"image-set(url(\\\"a.png\\\") 1x) 5 / 1 / 0 round\",\"border-image: image-set(url(\\\"a.png\\\") 1x) 5 / 1 / 0 round;\",\"url(\\\"BASE/a.png\\\") 5 / 1 / 0 round\"]",
        "as `g-source-forms`: the computed `image-set()` keeps its text in Chromium",
    ),
    (
        "g-shorthand-rows",
        "border-block:1px solid red;border-image:linear-gradient(red, blue) 1",
        "[\"border-block-start: 1px solid red; border-block-end: 1px solid red; border-image: linear-gradient(red, blue) 1 / 1 / 0 stretch;\",\"\",\"linear-gradient(red, blue) 1 / 1 / 0 stretch\",\"\",\"linear-gradient(rgb(255, 0, 0), rgb(0, 0, 255)) 1 / 1 / 0 stretch\",11,\"1\",\"1\",\"0\",\"stretch\",\"linear-gradient(red, blue)\"]",
        "[\"border-block: 1px solid red; border-image: linear-gradient(red, blue) 1 / 1 / 0 stretch;\",\"\",\"linear-gradient(red, blue) 1 / 1 / 0 stretch\",\"\",\"linear-gradient(rgb(255, 0, 0), rgb(0, 0, 255)) 1 / 1 / 0 stretch\",11,\"1\",\"1\",\"0\",\"stretch\",\"linear-gradient(red, blue)\"]",
        "Chromium writes `border-block-start` and `border-block-end` in `cssText` when `border-image` is set too; swb writes `border-block`",
    ),
    (
        "g-shorthand-rows",
        "border-image:url(a.png) 10;border:none",
        "[\"border-width: medium; border-style: none; border-color: currentcolor; border-image: initial;\",\"\",\"initial\",\"0px none rgb(0, 0, 0)\",\"none\",17,\"initial\",\"initial\",\"initial\",\"initial\",\"initial\"]",
        "[\"border-image: initial; border-width: medium; border-style: none; border-color: currentcolor;\",\"\",\"initial\",\"0px none rgb(0, 0, 0)\",\"none\",17,\"initial\",\"initial\",\"initial\",\"initial\",\"initial\"]",
        "after `border`, Chromium moves the reset `border-image` longhands behind the others in `cssText`; swb keeps their places",
    ),
    (
        "g-shorthand-rows",
        "border:1px solid;border-image:initial",
        "[\"border: 1px solid;\",\"1px solid\",\"initial\",\"1px solid rgb(0, 0, 0)\",\"none\",17,\"initial\",\"initial\",\"initial\",\"initial\",\"initial\"]",
        "[\"border-width: 1px; border-style: solid; border-color: currentcolor; border-image: initial;\",\"\",\"initial\",\"1px solid rgb(0, 0, 0)\",\"none\",17,\"initial\",\"initial\",\"initial\",\"initial\",\"initial\"]",
        "an explicit `border-image: initial` after `border` is joined into `border` in Chromium (`border: 1px solid;`); swb keeps the five longhands apart",
    ),
    (
        "g-webkit-border-image",
        "inherit",
        "[true,\"-webkit-border-image: inherit;\",\"inherit\",\"\",\"none\",\"none\",\"100%\",\"0\"]",
        "[true,\"border-image: inherit;\",\"inherit\",\"inherit\",\"none\",\"none\",\"100%\",\"0\"]",
        "swb takes `-webkit-border-image` as another name of `border-image` for `element.style` (the text of the longhands and the shorthand); Chromium has a shorthand of its own that writes `fill` after the slice and omits the parts that are initial (the painting follows Chromium: `px-webkit*`)",
    ),
    (
        "g-webkit-border-image",
        "none",
        "[true,\"-webkit-border-image: none;\",\"none\",\"\",\"none\",\"none\",\"100%\",\"0\"]",
        "[true,\"border-image: none 100% / 1 / 0 stretch;\",\"none 100% / 1 / 0 stretch\",\"none 100% / 1 / 0 stretch\",\"none\",\"none\",\"100%\",\"0\"]",
        "swb takes `-webkit-border-image` as another name of `border-image` for `element.style` (the text of the longhands and the shorthand); Chromium has a shorthand of its own that writes `fill` after the slice and omits the parts that are initial (the painting follows Chromium: `px-webkit*`)",
    ),
    (
        "g-webkit-border-image",
        "url(x.png)",
        "[true,\"-webkit-border-image: url(\\\"x.png\\\");\",\"url(\\\"x.png\\\")\",\"\",\"url(\\\"BASE/x.png\\\") 100% / 1 / 0 stretch\",\"url(\\\"BASE/x.png\\\") 100% / 1 / 0 stretch\",\"100%\",\"0\"]",
        "[true,\"border-image: url(\\\"x.png\\\") 100% / 1 / 0 stretch;\",\"url(\\\"x.png\\\") 100% / 1 / 0 stretch\",\"url(\\\"x.png\\\") 100% / 1 / 0 stretch\",\"url(\\\"BASE/x.png\\\") 100% / 1 / 0 stretch\",\"url(\\\"BASE/x.png\\\") 100% / 1 / 0 stretch\",\"100%\",\"0\"]",
        "swb takes `-webkit-border-image` as another name of `border-image` for `element.style` (the text of the longhands and the shorthand); Chromium has a shorthand of its own that writes `fill` after the slice and omits the parts that are initial (the painting follows Chromium: `px-webkit*`)",
    ),
    (
        "g-webkit-border-image",
        "url(x.png) 10 / 5px / 2px round",
        "[true,\"-webkit-border-image: url(\\\"x.png\\\") 10 fill / 5px / 2px round;\",\"url(\\\"x.png\\\") 10 fill / 5px / 2px round\",\"\",\"url(\\\"BASE/x.png\\\") 10 fill / 5px / 2px round\",\"url(\\\"BASE/x.png\\\") 10 fill / 5px / 2px round\",\"10 fill\",\"2px\"]",
        "[true,\"border-image: url(\\\"x.png\\\") 10 / 5px / 2px round;\",\"url(\\\"x.png\\\") 10 / 5px / 2px round\",\"url(\\\"x.png\\\") 10 / 5px / 2px round\",\"url(\\\"BASE/x.png\\\") 10 / 5px / 2px round\",\"url(\\\"BASE/x.png\\\") 10 / 5px / 2px round\",\"10\",\"2px\"]",
        "swb takes `-webkit-border-image` as another name of `border-image` for `element.style` (the text of the longhands and the shorthand); Chromium has a shorthand of its own that writes `fill` after the slice and omits the parts that are initial (the painting follows Chromium: `px-webkit*`)",
    ),
    (
        "g-webkit-border-image",
        "url(x.png) 10 / 5px round",
        "[true,\"-webkit-border-image: url(\\\"x.png\\\") 10 fill / 5px round;\",\"url(\\\"x.png\\\") 10 fill / 5px round\",\"\",\"url(\\\"BASE/x.png\\\") 10 fill / 5px / 0 round\",\"url(\\\"BASE/x.png\\\") 10 fill / 5px / 0 round\",\"10 fill\",\"0\"]",
        "[true,\"border-image: url(\\\"x.png\\\") 10 / 5px / 0 round;\",\"url(\\\"x.png\\\") 10 / 5px / 0 round\",\"url(\\\"x.png\\\") 10 / 5px / 0 round\",\"url(\\\"BASE/x.png\\\") 10 / 5px / 0 round\",\"url(\\\"BASE/x.png\\\") 10 / 5px / 0 round\",\"10\",\"0\"]",
        "swb takes `-webkit-border-image` as another name of `border-image` for `element.style` (the text of the longhands and the shorthand); Chromium has a shorthand of its own that writes `fill` after the slice and omits the parts that are initial (the painting follows Chromium: `px-webkit*`)",
    ),
    (
        "g-webkit-border-image",
        "url(x.png) 10 fill",
        "[true,\"-webkit-border-image: url(\\\"x.png\\\") 10 fill;\",\"url(\\\"x.png\\\") 10 fill\",\"\",\"url(\\\"BASE/x.png\\\") 10 fill / 1 / 0 stretch\",\"url(\\\"BASE/x.png\\\") 10 fill / 1 / 0 stretch\",\"10 fill\",\"0\"]",
        "[true,\"border-image: url(\\\"x.png\\\") 10 fill / 1 / 0 stretch;\",\"url(\\\"x.png\\\") 10 fill / 1 / 0 stretch\",\"url(\\\"x.png\\\") 10 fill / 1 / 0 stretch\",\"url(\\\"BASE/x.png\\\") 10 fill / 1 / 0 stretch\",\"url(\\\"BASE/x.png\\\") 10 fill / 1 / 0 stretch\",\"10 fill\",\"0\"]",
        "swb takes `-webkit-border-image` as another name of `border-image` for `element.style` (the text of the longhands and the shorthand); Chromium has a shorthand of its own that writes `fill` after the slice and omits the parts that are initial (the painting follows Chromium: `px-webkit*`)",
    ),
    (
        "g-mask-box-image",
        "-webkit-mask-box-image-outset: 1",
        "[true,true]",
        "[false,false]",
        "swb does not know `-webkit-mask-box-image` (Chromium 148 has it and not `mask-border`; backlog)",
    ),
    (
        "g-mask-box-image",
        "-webkit-mask-box-image-repeat: round",
        "[true,true]",
        "[false,false]",
        "swb does not know `-webkit-mask-box-image` (Chromium 148 has it and not `mask-border`; backlog)",
    ),
    (
        "g-mask-box-image",
        "-webkit-mask-box-image-slice: 10",
        "[true,true]",
        "[false,false]",
        "swb does not know `-webkit-mask-box-image` (Chromium 148 has it and not `mask-border`; backlog)",
    ),
    (
        "g-mask-box-image",
        "-webkit-mask-box-image-source: url(a.png)",
        "[true,true]",
        "[false,false]",
        "swb does not know `-webkit-mask-box-image` (Chromium 148 has it and not `mask-border`; backlog)",
    ),
    (
        "g-mask-box-image",
        "-webkit-mask-box-image-width: 10px",
        "[true,true]",
        "[false,false]",
        "swb does not know `-webkit-mask-box-image` (Chromium 148 has it and not `mask-border`; backlog)",
    ),
    (
        "g-mask-box-image",
        "-webkit-mask-box-image: url(a.png) 10",
        "[true,true]",
        "[false,false]",
        "swb does not know `-webkit-mask-box-image` (Chromium 148 has it and not `mask-border`; backlog)",
    ),
    (
        "g-interpolation",
        "border-image",
        "\"linear-gradient(rgb(255, 0, 0), rgb(0, 0, 255)) 20 / 3 / 10px stretch\"",
        "\"linear-gradient(rgb(255, 0, 0), rgb(0, 0, 255)) 30 / 4 / 10px stretch\"",
        "swb does not interpolate `border-image`: a value changes at the middle of an animation. Chromium 148 interpolates the numbers of a slice, and the widths and outsets that are all numbers or all lengths, and cross-fades the source (the fork has the same departure)",
    ),
    (
        "g-interpolation",
        "border-image-slice",
        "\"20\"",
        "\"30\"",
        "swb does not interpolate `border-image`: a value changes at the middle of an animation. Chromium 148 interpolates the numbers of a slice, and the widths and outsets that are all numbers or all lengths, and cross-fades the source (the fork has the same departure)",
    ),
    (
        "g-interpolation",
        "border-image-source",
        "\"cross-fade(linear-gradient(rgb(255, 0, 0), rgb(0, 0, 255)) 50%, linear-gradient(rgb(0, 0, 255), rgb(255, 0, 0)))\"",
        "\"linear-gradient(rgb(0, 0, 255), rgb(255, 0, 0))\"",
        "swb does not interpolate `border-image`: a value changes at the middle of an animation. Chromium 148 interpolates the numbers of a slice, and the widths and outsets that are all numbers or all lengths, and cross-fades the source (the fork has the same departure)",
    ),
    (
        "g-interpolation",
        "border-image-width ",
        "\"2 3\"",
        "\"3 4\"",
        "swb does not interpolate `border-image`: a value changes at the middle of an animation. Chromium 148 interpolates the numbers of a slice, and the widths and outsets that are all numbers or all lengths, and cross-fades the source (the fork has the same departure)",
    ),
];

/// The other rows where swb differs: (case, row, points that differ, why). `rects` and `boxes`
/// rows have 0 points.
const OTHER_DEPARTURES: &[(&str, usize, usize, &str)] = &[
    (
        "px-slice-percent-fractional",
        0,
        8,
        "a slice of `33.3% 16.7%` with `round`: a fractional vertical percentage slice (top 33.3%, 31%, 34%) gives Chromium copies at another period (about 23.5 px at 33.3%) than swb's 20 px; slices in numbers (`9.99 5.01`) and `10 16.7%` give the same 3 copies of 20 px in both (backlog)",
    ),
    (
        "px-grad-conic-repeat",
        0,
        3,
        "a conic gradient with `repeat`: three points at one column differ by up to 40 levels (the seam where a cycle of the gradient ends)",
    ),
    (
        "px-grad-width-odd",
        0,
        5,
        "a hard color stop in copies 17 px wide: Chromium blends the one column at the stop, swb draws the second color",
    ),
    (
        "px-inline-wrapped",
        2,
        82,
        "an inline box that wraps: Chromium cuts one border image over the line fragments (`box-decoration-break: slice`: the top left corner on the first line, the bottom right one on the last, the sides stretched over the whole length); swb draws the whole image around each fragment (backlog with `box-decoration-break: clone`)",
    ),
];

/// The largest difference of a box coordinate from Chromium's, in px.
const TOLERANCE: f64 = 0.5;

/// The largest difference of a channel at a point of a picture: the browsers sample a scaled
/// picture at positions that differ by up to 0.03 of a source pixel (the colors are the same: the
/// scales are where the browsers resample).
const PIXEL_TOLERANCE: i32 = 8;

/// The largest difference of a channel at a point of a gradient or of a decoded JPEG.
const GRADIENT_TOLERANCE: i32 = 4;

/// The colors of the picture of the cases, the white page and the brown border style.
const PALETTE: [[i32; 3]; 17] = [
    [255, 255, 255],
    [150, 75, 0],
    [255, 0, 0],
    [0, 0, 255],
    [255, 0, 255],
    [255, 255, 0],
    [0, 255, 0],
    [0, 120, 0],
    [0, 255, 255],
    [0, 120, 120],
    [255, 128, 0],
    [120, 60, 0],
    [128, 128, 255],
    [60, 60, 120],
    [200, 200, 200],
    [128, 128, 128],
    [255, 204, 0],
];

fn open(case: &Value, size: Size, scale: f32) -> Page {
    let site = CaseSite::of_case(case).typed("image/jpeg").with_data_urls();
    let mut page = new_page_at_scale(Arc::new(site), 2, size, scale);
    page.set_javascript(true);
    page.set_animations(true);
    page.navigate(Url::parse(common::CASE_PAGE).unwrap());
    assert!(page.wait_until_loaded(Duration::from_secs(20)));
    settle(&mut page);
    page
}

/// True if the values are equal, numbers within 0.05.
fn close(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Number(x), Value::Number(y)) => {
            (x.as_f64().unwrap_or(f64::NAN) - y.as_f64().unwrap_or(f64::NAN)).abs() <= 0.05
        }
        (Value::Array(x), Value::Array(y)) => {
            x.len() == y.len() && x.iter().zip(y).all(|(a, b)| close(a, b))
        }
        _ => a == b,
    }
}

/// The failures of a `js` row: the whole value, or each key of an object.
fn check_js(case: &str, row: usize, page: &mut Page, result: &Value) -> Vec<String> {
    let query = result["label"].as_str().unwrap();
    let want = &result["value"];
    let got = answer(page, query);
    let pairs: Vec<(String, &Value, Value)> = match want {
        Value::Object(map) => map
            .iter()
            .map(|(k, w)| (k.clone(), w, got.get(k).cloned().unwrap_or(Value::Null)))
            .collect(),
        _ => vec![(row.to_string(), want, got.clone())],
    };
    let mut failures = Vec::new();
    for (key, want, got) in pairs {
        let listed = DEPARTURES.iter().find(|d| d.0 == case && d.1 == key);
        let differs = !close(want, &got);
        let texts = (want.to_string(), got.to_string());
        match (differs, listed) {
            (true, None) => failures.push(format!("{case} [{key}]: swb {got}, Chromium {want}")),
            (true, Some(d)) if d.2 != texts.0 || d.3 != texts.1 => {
                failures.push(format!(
                    "{case} [{key}]: the departure says Chromium {} and swb {}, but they are {want} and {got}",
                    d.2, d.3
                ));
            }
            (false, Some(_)) => failures.push(format!(
                "{case} [{key}] matches Chromium now: remove it from DEPARTURES"
            )),
            _ => {}
        }
    }
    failures
}

/// The failure of a `rects` row: the client rectangle `k` of the `n`th match of the selector.
fn rects_row(case: &str, row: usize, page: &mut Page, result: &Value) -> Option<String> {
    let label = result["label"].as_str().unwrap();
    let (selector, rest) = label.rsplit_once('[').unwrap();
    let (n, k) = rest.split_once("]#").unwrap();
    let (n, k): (usize, usize) = (n.parse().unwrap(), k.parse().unwrap());
    let expression = format!(
        "(() => {{ const r = document.querySelectorAll({selector:?})[{}].getClientRects()[{}]; return r ? [r.x + scrollX, r.y + scrollY, r.width, r.height] : null; }})()",
        n - 1,
        k - 1
    );
    let got = answer(page, &expression);
    let want: Vec<f64> = result["rect"]
        .as_array()
        .unwrap()
        .iter()
        .map(number)
        .collect();
    let ok = got.as_array().is_some_and(|g| {
        g.iter()
            .zip(&want)
            .all(|(a, b)| (a.as_f64().unwrap_or(f64::NAN) - b).abs() <= TOLERANCE)
    });
    (!ok).then(|| format!("{case} #{row} {label}: swb {got:?}, Chromium {want:?}"))
}

/// The color of the device pixel under the point (`x`, `y`) of CSS px of an area that starts at
/// (`left`, `top`) CSS px, at `scale` (as the probe tool takes it).
fn pixel_at(shot: &Pixmap, area: [f64; 2], point: [i64; 2], scale: f64) -> [i32; 3] {
    let device = |origin: f64, p: i64| {
        let start = (origin * scale).round() as i64;
        if scale == 1.0 {
            start + p
        } else {
            start + ((p as f64 + 0.5) * scale).floor() as i64
        }
    };
    let (x, y) = (device(area[0], point[0]), device(area[1], point[1]));
    let c = match (u32::try_from(x), u32::try_from(y)) {
        (Ok(x), Ok(y)) => rgb(shot, x, y),
        _ => (255, 255, 255),
    };
    [i32::from(c.0), i32::from(c.1), i32::from(c.2)]
}

/// The number of points of a `pixels` row that differ, with a description of the first ones.
fn pixels_row(
    case: &str,
    row: usize,
    shot: &Pixmap,
    result: &Value,
    scale: f64,
) -> (usize, String) {
    let area: Vec<f64> = result["area"]
        .as_array()
        .unwrap()
        .iter()
        .map(number)
        .collect();
    let gradient = case.contains("grad") || case.contains("exif");
    let points = result["points"].as_array().unwrap();
    let want = result["pixels"].as_array().unwrap();
    let mut bad = Vec::new();
    let mut compared = 0;
    for (point, want) in points.iter().zip(want) {
        let want: Vec<i32> = want
            .as_array()
            .unwrap()
            .iter()
            .map(|v| v.as_i64().unwrap() as i32)
            .collect();
        let limit = if gradient {
            GRADIENT_TOLERANCE
        } else if PALETTE.iter().any(|c| c[..] == want[..]) {
            PIXEL_TOLERANCE
        } else {
            continue;
        };
        compared += 1;
        let p = [point[0].as_i64().unwrap(), point[1].as_i64().unwrap()];
        let got = pixel_at(shot, [area[0], area[1]], p, scale);
        if got.iter().zip(&want).any(|(a, b)| (a - b).abs() > limit) {
            bad.push(format!("{point} swb {got:?} Chromium {want:?}"));
        }
    }
    assert!(compared > 0, "{case} #{row}: no point is compared");
    let shown: Vec<String> = bad.iter().take(6).cloned().collect();
    let text = format!(
        "{case} #{row} pixels: {} of {compared} points differ: {}",
        bad.len(),
        shown.join("; ")
    );
    (bad.len(), text)
}

/// Checks the points that differ against the list of departures.
fn departure_check(
    case: &str,
    row: usize,
    differing: usize,
    text: impl FnOnce() -> String,
) -> Option<String> {
    let listed = OTHER_DEPARTURES
        .iter()
        .find(|&&(c, r, _, _)| c == case && r == row);
    match (differing, listed) {
        (0, None) => None,
        (0, Some(_)) => Some(format!(
            "{case} #{row} matches Chromium now: remove it from OTHER_DEPARTURES"
        )),
        (n, Some(&(_, _, count, _))) if n == count => None,
        (n, Some(&(_, _, count, _))) => Some(format!(
            "{case} #{row}: {n} points differ, the departure says {count}; {}",
            text()
        )),
        (_, None) => Some(text()),
    }
}

/// Runs a case: its rows against Chromium's answers.
fn run_case(case: &'static Value, results: &'static Value) -> Vec<String> {
    let name = case["name"].as_str().unwrap();
    let scale = case["scale"].as_f64().unwrap_or(1.0);
    let device = viewport_of(results);
    let size = Size::new(device.width / scale as f32, device.height / scale as f32);
    let mut page = open(case, size, scale as f32);
    let mut failures = Vec::new();
    for (row, result) in results["results"].as_array().unwrap().iter().enumerate() {
        match result["kind"].as_str().unwrap() {
            "js" => failures.extend(check_js(name, row, &mut page, result)),
            "boxes" => {
                let failure = box_row(name, row, &mut page, result, TOLERANCE);
                failures.extend(departure_check(
                    name,
                    row,
                    usize::from(failure.is_some()),
                    || failure.clone().unwrap_or_default(),
                ));
            }
            "rects" => {
                let failure = rects_row(name, row, &mut page, result);
                failures.extend(departure_check(
                    name,
                    row,
                    usize::from(failure.is_some()),
                    || failure.clone().unwrap_or_default(),
                ));
            }
            "pixels" => {
                let shot = page.screenshot(true).unwrap();
                let (differing, text) = pixels_row(name, row, &shot, result, scale);
                failures.extend(departure_check(name, row, differing, || text));
            }
            other => failures.push(format!("{name} #{row}: unknown kind {other}")),
        }
    }
    failures
}

#[test]
fn border_images_match_chromium() {
    let cases = load_cases(
        "tools/probes/border-image.json",
        include_str!("data/border-image.json"),
    );
    let runs = on_page_threads(
        cases
            .into_iter()
            .map(|(case, answer)| move || run_case(case, answer)),
    );
    let failures: Vec<String> = runs.into_iter().flatten().collect();
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}
