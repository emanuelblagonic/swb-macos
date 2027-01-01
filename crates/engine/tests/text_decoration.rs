//! The lines of `text-decoration` (ADR 0218) against Chrome 159, with the fonts of the repository: the
//! rows of pixels that each line covers, its ends, the gaps around letters, and shadows.

mod common;

use common::cell_points::compare_points;

/// Lines of HTML: thickness, offsets, styles, elements of several sizes, several lines of text,
/// shadows, and blocks in inline boxes.
#[test]
fn lines_of_html() {
    compare_points(
        include_str!("data/text-decoration-html.html"),
        include_str!("data/text-decoration-html.txt"),
    );
}

/// Lines of SVG text, scaled and with strokes.
#[test]
fn lines_of_svg_text() {
    compare_points(
        include_str!("data/text-decoration-svg.html"),
        include_str!("data/text-decoration-svg.txt"),
    );
}
