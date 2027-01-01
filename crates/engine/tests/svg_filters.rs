//! The `filter` element (ADR 0215) against Chrome 159: the primitives, their inputs and areas, the
//! region, the color spaces, the box that a filter on HTML refers to, and filters with errors.

mod common;

use common::cell_points::compare_points;

/// Each primitive, its attributes and errors in them, and chains of primitives.
#[test]
fn primitives() {
    compare_points(
        include_str!("data/svg-filter-primitives.html"),
        include_str!("data/svg-filter-primitives.txt"),
    );
}

/// The region, the subregions, the units and definitions that are not displayed.
#[test]
fn regions() {
    compare_points(
        include_str!("data/svg-filter-regions.html"),
        include_str!("data/svg-filter-regions.txt"),
    );
}

/// The box that the units refer to, for elements of SVG and for boxes of HTML.
#[test]
fn reference_boxes() {
    compare_points(
        include_str!("data/svg-filter-boxes.html"),
        include_str!("data/svg-filter-boxes.txt"),
    );
}
