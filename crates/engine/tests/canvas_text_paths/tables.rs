//! The departures of `canvas_text_paths.rs` (ADR 0071, "Departures").

/// A bound may exceed the measured difference by this much before the test
/// calls it out of date.
pub(crate) const TOLERANCE_SLACK: i32 = 4;

/// The pixels by which a bound of `pixels` may exceed the measured count
/// before the test calls it out of date: a tenth, and at least 4.
pub(crate) fn pixel_slack(pixels: usize) -> usize {
    (pixels / 10).max(4)
}

/// The reason why the pixel lists of `key` in `case` differ: the first
/// entry of [`KEY_REASONS`] whose pattern matches `key`, else the case's
/// reason in [`CASE_REASONS`].
pub(crate) fn reason(case: &str, key: &str) -> Option<&'static str> {
    let by_key = KEY_REASONS
        .iter()
        .find(|(c, k, _)| *c == case && matches(k, key))
        .map(|(_, _, r)| *r);
    by_key.or_else(|| {
        CASE_REASONS
            .iter()
            .find(|(c, _)| *c == case)
            .map(|(_, r)| *r)
    })
}

/// True if `key` matches `pattern`, in which `*` stands for any text.
fn matches(pattern: &str, key: &str) -> bool {
    let mut parts = pattern.split('*');
    let first = parts.next().unwrap_or("");
    let Some(mut rest) = key.strip_prefix(first) else {
        return false;
    };
    let parts: Vec<&str> = parts.collect();
    let Some((last, middle)) = parts.split_last() else {
        return rest.is_empty();
    };
    for part in middle {
        match rest.find(part) {
            Some(i) => rest = &rest[i + part.len()..],
            None => return false,
        }
    }
    rest.len() >= last.len() && rest.ends_with(last)
}

/// Why the pixel lists of a case differ from Chromium's (the bounds are in
/// `data/canvas-2d-text-paths-tolerances.tsv`).
const CASE_REASONS: &[(&str, &str)] = &[
    ("path2d-draw", CURVES),
    ("roundrect-geometry", CURVES),
    ("stroke-text-pixel-font", STROKE_COVERAGE),
    ("text-style-pixel-font", TEXT_COVERAGE),
    ("pattern-repetition", PATTERN_SAMPLING),
    ("pattern-image-sources", PATTERN_SAMPLING),
];

/// Why the pixel lists of single keys differ (`*` matches any text).
const KEY_REASONS: &[(&str, &str, &str)] = &[
    ("path2d-draw", "hairline", EDGES),
    ("path2d-draw", "stroke_rounded", EDGES),
    ("pattern-repetition", "smoothing_off", TIES),
    ("pattern-repetition", "fill_circle", CURVES),
    ("pattern-repetition", "stroke_path", EDGES),
    ("pattern-repetition", "text", TEXT_COVERAGE),
    ("stroke-text-pixel-font", "tiny_scale", NARROW_STROKES),
    ("stroke-text-pixel-font", "width_half", NARROW_STROKES),
    ("stroke-text-pixel-font", "width_0", EDGES),
];

/// Arcs, ellipses, Bezier curves and rounded corners: swb fills a polygon
/// of 8 times a power of two sides per turn, Chromium its own curves (ADR
/// 0051 section 10).
const CURVES: &str = "curves: the edge pixels of swb's polygons of arcs and Beziers";

/// The coverage of anti-aliased edges: Chromium's rasterizer rounds the
/// coverage up by a level (`0xc0` for swb's `0xbf`), and where two half-covered
/// stroke edges share one pixel its coverage is `1 - (1 - a)(1 - b)` (0.75 for
/// two halves), not the exact area (swb: `0xff`). Measured for
/// `stroke-text-pixel-font`: 114 of 121 pixels of `plain` are the rounding, 7 are
/// such overlaps (ADR 0071, "Departures").
const STROKE_COVERAGE: &str = "stroke coverage: Chromium's rounding and its overlaps in one pixel";

/// Sloped edges: Chromium's coverage is not the exact area.
const EDGES: &str = "anti-aliased sloped edges: Chromium's coverage is not the exact area";

/// Strokes narrower than a device pixel, many in one pixel: swb draws a
/// hairline of the alpha of the width, Chromium adds the hairlines up.
const NARROW_STROKES: &str =
    "strokes narrower than a pixel: Chromium's hairlines add up in one pixel";

/// The coverage of a glyph at a fractional position or size.
const TEXT_COVERAGE: &str =
    "glyph coverage at a fractional position or size: a level or two off in some pixels";

/// The sampling of a pattern under a scale, a rotation or a fractional
/// offset: Chromium's filters (and their rounding) are not swb's bilinear
/// sampling (ADR 0071 section 4).
const PATTERN_SAMPLING: &str = "pattern sampling: Chromium's filter is not swb's bilinear one";

/// A device pixel whose center lies on the edge between two image pixels:
/// swb takes the upper or left one, Chromium the other in some of them (the
/// `PIXEL_DEPARTURES` of `canvas_2d.rs`).
const TIES: &str = "a sample on a source pixel edge";

/// The parts of the results that differ from Chromium in swb, with the
/// reason: (case, key or path, reason). A key matches its parts.
pub(crate) const DEPARTURES: &[(&str, &str, &str)] = &[
    (
        "tm-interface",
        "pattern",
        "the own property names of `Path2D.prototype` come in alphabetical order; Chromium has `roundRect` after `addPath`",
    ),
    ("path2d-constructor", "svg_arc", GRID_CURVES),
    ("path2d-constructor", "svg_arc_flags", GRID_CURVES),
    ("path2d-constructor", "svg_curves", GRID_CURVES),
    (
        "path2d-constructor",
        "svg_numbers",
        "the SVG path parser (`svgtypes`) accepts a number with a trailing dot (`10.`); Chromium ends the path before it",
    ),
    ("path2d-members", "arc", GRID_CURVES),
    ("path2d-members", "arcTo", GRID_CURVES),
    ("path2d-members", "arc_half", GRID_CURVES),
    ("path2d-members", "arc_over", GRID_CURVES),
    ("path2d-members", "ellipse", GRID_CURVES),
    ("path2d-members", "ellipse_rot", GRID_CURVES),
    ("path2d-members", "quad", GRID_CURVES),
    ("path-point-in-stroke", "bezier", GRID_CURVES),
    ("path-point-in-stroke", "circle", GRID_CURVES),
    ("path-point-in-stroke", "quad", GRID_CURVES),
    ("roundrect-geometry", "grid_ellipse", GRID_CURVES),
    ("roundrect-geometry", "grid_scaled", GRID_CURVES),
    ("roundrect-geometry", "grid_uniform", GRID_CURVES),
    ("stroke-text-system-fonts", "16px monospace w1", HINTED),
    ("stroke-text-system-fonts", "16px monospace w3", HINTED),
    ("stroke-text-system-fonts", "ls_fill", HINTED),
    ("stroke-text-system-fonts", "ls_neg_fill", HINTED),
    ("stroke-text-system-fonts", "scaled", HINTED),
    ("stroke-text-system-fonts", "small_caps_fill", HINTED),
    ("stroke-text-system-fonts", "ws_fill", HINTED),
];

/// A point of a grid that lies within a pixel of the edge of a curve: swb's
/// polygon and Chromium's curve decide differently for one or two of the
/// points (the grid has 121 points).
const GRID_CURVES: &str = "curves: a point within a pixel of the edge of an arc or a Bezier curve";

/// Text in the system fonts: Chromium hints the glyphs, swb does not (the
/// ink differs by up to 5 %, the bounding box by a pixel).
const HINTED: &str = "system fonts: Chromium hints the glyphs";

/// The numbers that may differ from Chromium's: (case, key pattern,
/// absolute tolerance, relative tolerance, reason). The test compares the
/// numbers inside the texts of a key too.
const NUMBER_TOLERANCES: &[(&str, &str, f64, f64, &str)] = &[
    (
        "tm-press-start",
        "8|*",
        0.002,
        0.0,
        "the advance of 8 px Press Start 2P: Chromium adds up 39.999",
    ),
    ("stroke-text-system-fonts", "*", 0.0, 0.05, HINTED),
];

/// The tolerance `(absolute, relative)` of the numbers of `key` in `case`.
pub(crate) fn number_tolerance(case: &str, key: &str) -> (f64, f64) {
    NUMBER_TOLERANCES
        .iter()
        .find(|(c, k, ..)| *c == case && matches(k, key))
        .map_or((0.0, 0.0), |t| (t.2, t.3))
}
