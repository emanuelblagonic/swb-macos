//! The content of inline SVG (ADR 0213) against Chrome 159: nested `svg` elements, `use` of an
//! `svg`, `switch` and the conditions, the geometry properties in CSS, `transform-box`, and the
//! computed values of the geometry properties and of the markers.

// Test helpers outside `#[test]` functions unwrap too.
#![allow(clippy::unwrap_used)]

mod common;

use std::sync::Arc;
use std::time::Duration;

use common::script_lines::compare;
use common::{CASE_PAGE, OnePage, new_page, on_page_thread, rgb, settle};
use swb_engine::Size;

/// The bounding boxes, the rectangles, the computed geometry and the elements at eight points.
#[test]
fn boxes_and_hits() {
    compare(
        include_str!("data/svg-content.html"),
        include_str!("data/svg-content.js"),
        include_str!("data/svg-content.txt"),
        &[],
    );
}

/// Declared and computed values, inheritance, the shorthand `marker`, and what the attributes
/// of each element set.
#[test]
fn values() {
    compare(
        include_str!("data/svg-values.html"),
        include_str!("data/svg-values.js"),
        include_str!("data/svg-values.txt"),
        &[(
            "d: revert",
            "| none",
            // The keyword takes the declaration away, and with it the reason to leave the attribute.
            "| path(\"M 0 0 L 5 5\")",
        )],
    );
}

/// Geometry attributes with values of every kind: errors, units, functions.
#[test]
fn attributes() {
    compare(
        include_str!("data/svg-attributes.html"),
        include_str!("data/svg-attributes.js"),
        include_str!("data/svg-attributes.txt"),
        &[],
    );
}

/// SMIL animations of the geometry against rules, `!important` and values with errors, and the
/// copies of elements that are not rendered.
#[test]
fn animated_geometry() {
    compare(
        include_str!("data/svg-animated-geometry.html"),
        include_str!("data/svg-animated-geometry.js"),
        include_str!("data/svg-animated-geometry.txt"),
        &[(
            "copy of a hidden one, class above",
            "20 20 | -10 -10 20 20 | -10 -10 20 20 | -10 -10 20 20",
            // Chrome matches the selectors in the tree of the copy, swb in that of the original.
            "20 20 | -10 -10 20 20 | -10 -10 20 20 | -25 -25 50 50",
        )],
    );
}

/// The largest difference of a channel.
const TOLERANCE: u8 = 3;

/// Compares the colors at the points of each cell of a page (124x94 px, eight in a row) with those of
/// Chrome. The points lie in areas of one color, so that no edge counts.
fn compare_points(html: &'static str, chrome: &'static str) {
    on_page_thread(move || {
        let rows = chrome.lines().count().div_ceil(8);
        let source = Arc::new(OnePage::new(html));
        let mut page = new_page(source, 1, Size::new(992.0, 94.0 * rows as f32));
        page.navigate(CASE_PAGE.parse().unwrap());
        assert!(page.wait_until_loaded(Duration::from_secs(20)));
        settle(&mut page);
        let shot = page.screenshot(false).unwrap();
        let mut wrong = Vec::new();
        for (cell, line) in chrome.lines().enumerate() {
            let (name, points) = line.split_once(" = ").unwrap();
            let (left, top) = (cell % 8 * 124, cell / 8 * 94);
            for point in points.split(' ') {
                let [x, y, color] = point.split(',').collect::<Vec<_>>()[..] else {
                    panic!("{point}");
                };
                let place = (
                    left + x.parse::<usize>().unwrap(),
                    top + y.parse::<usize>().unwrap(),
                );
                let got: [u8; 3] = rgb(&shot, place.0 as u32, place.1 as u32).into();
                let want = u32::from_str_radix(color, 16).unwrap().to_be_bytes();
                let mut channels = got.iter().zip(&want[1..]);
                if channels.any(|(got, want)| got.abs_diff(*want) > TOLERANCE) {
                    wrong.push(format!("{name} at {x},{y}: {got:02x?}, Chrome {color}"));
                }
            }
        }
        assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    });
}

/// Markers on paths of every kind, `paint-order`, `context-fill` and `context-stroke`.
#[test]
fn markers() {
    compare_points(
        include_str!("data/svg-markers.html"),
        include_str!("data/svg-markers.txt"),
    );
}

/// Conditions on elements outside a `switch`: groups, shapes of a clip, targets of a `use`.
#[test]
fn conditions() {
    compare_points(
        include_str!("data/svg-conditions.html"),
        include_str!("data/svg-conditions.txt"),
    );
}

/// Nested viewports, `use` of `svg` and `symbol`, `transform-box`, markers with errors.
#[test]
fn viewports_and_transform_boxes() {
    compare_points(
        include_str!("data/svg-boxes.html"),
        include_str!("data/svg-boxes.txt"),
    );
}
