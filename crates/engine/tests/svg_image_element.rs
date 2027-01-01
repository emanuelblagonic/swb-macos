//! The `image` element of SVG (ADR 0216) against Chrome 159: how the picture fits, loading and
//! events, hits and sizes. And images of HTML whose source a script changes.

mod common;

use common::cell_points::compare_points;
use common::script_lines::compare;

/// Images of pixels and SVG images with every kind of `preserveAspectRatio`, sizes, transforms,
/// clips, masks, patterns and copies.
#[test]
fn pictures() {
    compare_points(
        include_str!("data/svg-image-cells.html"),
        include_str!("data/svg-image-cells.txt"),
    );
}

/// When `load` and `error` come, which attribute is the source, `decode()` and canvases.
#[test]
fn loading() {
    compare(
        include_str!("data/svg-image-loading.html"),
        include_str!("data/svg-image-loading.js"),
        include_str!("data/svg-image-loading.txt"),
        &[
            // The copy of a `use` shares the image of its element.
            ("use copy", "| 2", "| 1"),
            // `set` animates no references.
            ("smil href", "0,0,23,1", "0,0,22,1"),
        ],
    );
}

/// The box of an image, and the values of `pointer-events`.
#[test]
fn hits_and_sizes() {
    compare(
        include_str!("data/svg-image-hits.html"),
        include_str!("data/svg-image-hits.js"),
        include_str!("data/svg-image-hits.txt"),
        // The value `bounding-box` is not known.
        &[("bounding-box hidden", "a a a s s", "s s s s s")],
    );
}

/// The old picture of an `img` stays until the next one has loaded, and goes if there is none.
#[test]
fn changes_of_the_source() {
    compare(
        include_str!("data/image-source-changes.html"),
        include_str!("data/image-source-changes.js"),
        include_str!("data/image-source-changes.txt"),
        // A broken image has neither an icon nor its alternative text.
        &[
            ("first broken", "16x16", "0x0"),
            ("then broken", "16x16", "0x0"),
            ("after relayout", "16x16", "0x0"),
            ("first broken png", "16x16", "0x0"),
            ("alt", "true", "false"),
            ("srcset broken", "16x16", "0x0"),
        ],
    );
}

/// The natural sizes of SVG images: `preserveAspectRatio="none"` takes the ratio away.
#[test]
fn natural_sizes() {
    compare(
        include_str!("data/svg-natural-sizes.html"),
        include_str!("data/svg-natural-sizes.js"),
        include_str!("data/svg-natural-sizes.txt"),
        &[],
    );
}
