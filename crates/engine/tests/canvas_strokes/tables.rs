//! The departures of `canvas_strokes.rs` (ADR 0052, "Departures").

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

/// Curves: swb strokes a fine polygon of the curve's offset (ADR 0052
/// section 2), Chromium its own curves; the dashes of arcs are measured on
/// Chromium's polygon of 8 times a power of two sides per turn, a fit
/// within about 0.1 px; the sloped edges of the rings (Chromium's coverage
/// is not the exact area).
const CURVES: &str = "curves: the edges of the offset curves and the ends of dashes on them";

/// Hairlines of curves: the polygon of 8 times a power of two sides per turn
/// fits Chromium's circles of radius 12 to 30 within a few levels; ellipses,
/// smaller circles and Bezier curves less.
const HAIRLINE_CURVES: &str = "hairlines of curves: Chromium's polygons of ellipses and arcs";

/// Hairlines with round or square caps on closed subpaths: Chromium lengthens
/// the start of the first segment and moves the closing segment back by the
/// cap's length (`stroke-close-degenerate`); swb draws no caps there.
const CLOSED_HAIRLINE_CAPS: &str =
    "hairlines with round or square caps on closed subpaths: Chromium moves the closing segment";

/// Sloped edges of strokes wider than one pixel: Chromium's coverage is not
/// the exact area (a 45 degree line of width 3 is about 3 % thinner), and so
/// are thin strokes just above the hairline width.
const EDGES: &str = "anti-aliased sloped edges: Chromium's coverage is not the exact area";

/// Round caps, joins and dots: Chromium's are squarer than the polygon of
/// the circle.
const ROUND: &str = "round caps, joins and dots: Chromium's are squarer than a circle";

/// Hairlines of circles and polygons: their corners and Chromium's own
/// polygon of a circle.
const HAIRLINE: &str = "hairlines of curves, corners and ends";

/// Why the pixel lists of a case differ from Chromium's (the bounds are in
/// `tests/data/canvas-strokes-tolerances.tsv`).
const CASE_REASONS: &[(&str, &str)] = &[
    ("stroke-arcs", CURVES),
    ("stroke-ellipses", CURVES),
    ("stroke-curves", CURVES),
    ("stroke-dash-shapes", CURVES),
    ("stroke-dash-offset", CURVES),
    ("stroke-transforms", EDGES),
    ("stroke-styles", CURVES),
    ("stroke-canvas-element", EDGES),
    ("stroke-clip-composite", EDGES),
    (
        "stroke-close-degenerate",
        "sloped edges, round dots and the rings of the closed arcs",
    ),
    ("stroke-line-diagonal", EDGES),
    ("stroke-line-shallow", EDGES),
    ("stroke-line-horizontal", EDGES),
    ("stroke-line-vertical", EDGES),
    ("stroke-joins-miter", EDGES),
    ("stroke-joins-bevel", EDGES),
    (
        "stroke-miter-cutoff",
        "sloped edges, and the miter at the exact cutoff of limit 3 (float rounding)",
    ),
    (
        "stroke-vs-fill",
        "sloped edges and curves (both of swb's fill and stroke)",
    ),
    (
        "stroke-subpaths",
        "sloped edges and round joins, and the corners of hairlines",
    ),
    ("stroke-joins-round", ROUND),
    ("stroke-caps", ROUND),
    ("stroke-zero-length", ROUND),
    ("stroke-opaque", ROUND),
    ("stroke-hairlines", HAIRLINE),
    (
        "stroke-rect",
        "hairline corners of `strokeRect` below width 1, frame edges at fractions",
    ),
    (
        "stroke-dash-patterns",
        "dash ends at fractions and sloped edges",
    ),
    (
        "stroke-dash-degenerate",
        "dashes thinner than a pixel: swb gives their exact area, Chromium less",
    ),
];

/// The keys (a `*` in a name stands for any text, as in `*_circle_*`) whose
/// pixel lists differ for another reason than the rest of their case.
const KEY_REASONS: &[(&str, &str, &str)] = &[
    ("stroke-arcs", "circle_r*_w0.6", HAIRLINE_CURVES),
    ("stroke-arcs", "circle_r9_w1", HAIRLINE_CURVES),
    ("stroke-arcs", "circle_r12_w1", HAIRLINE_CURVES),
    ("stroke-arcs", "circle_r16_w1", HAIRLINE_CURVES),
    ("stroke-arcs", "circle_r20_w1", HAIRLINE_CURVES),
    ("stroke-arcs", "circle_r30_w1", HAIRLINE_CURVES),
    ("stroke-arcs", "circle_half_r*_w1", HAIRLINE_CURVES),
    ("stroke-arcs", "circle_opaque_*", HAIRLINE_CURVES),
    ("stroke-arcs", "arc_small_*", HAIRLINE_CURVES),
    ("stroke-arcs", "arc_tiny_sweep*", ROUND),
    ("stroke-ellipses", "sel_rx*_w1", HAIRLINE_CURVES),
    ("stroke-ellipses", "small_rx*", HAIRLINE_CURVES),
    ("stroke-ellipses", "half_ellipse_rows", HAIRLINE_CURVES),
    ("stroke-ellipses", "partial_round_caps", ROUND),
    (
        "stroke-curves",
        "bezier_*",
        "cubic curves: no cut of the parameter fits Chromium's S curve and loop together",
    ),
    ("stroke-curves", "rrect_round_join", ROUND),
    ("stroke-curves", "rrect_*_0.8", HAIRLINE_CURVES),
    ("stroke-curves", "rrect_*_1", HAIRLINE_CURVES),
    ("stroke-curves", "rrect_half", HAIRLINE_CURVES),
    ("stroke-curves", "rrect_fill_stroke", HAIRLINE_CURVES),
    ("stroke-curves", "quad_game_w1", HAIRLINE_CURVES),
    ("stroke-curves", "quad_sharp_cusp*", ROUND),
    ("stroke-dash-shapes", "rect_path_p44", EDGES),
    ("stroke-dash-shapes", "strokeRect_p44_game", EDGES),
    ("stroke-dash-shapes", "poly_*", EDGES),
    ("stroke-dash-shapes", "two_subpaths_restart", EDGES),
    ("stroke-dash-shapes", "range_line_p55_game", EDGES),
    ("stroke-dash-shapes", "p33_diag_steep", EDGES),
    ("stroke-dash-shapes", "square_dashes_rect", EDGES),
    ("stroke-dash-shapes", "closed_dash_wraps_start", EDGES),
    ("stroke-dash-shapes", "round_dots_circle", ROUND),
    ("stroke-dash-offset", "p*", EDGES),
    ("stroke-dash-offset", "odd5_*", EDGES),
    ("stroke-dash-offset", "closed_rect_*", EDGES),
    ("stroke-transforms", "scale2_circle", HAIRLINE_CURVES),
    (
        "stroke-transforms",
        "scale1x0.48_circle_w1",
        HAIRLINE_CURVES,
    ),
    ("stroke-transforms", "scale1x0.48_circle_w4", CURVES),
    ("stroke-transforms", "scale2x1_circle_w3", CURVES),
    ("stroke-transforms", "rotate_neg_0.35_rrect", CURVES),
    ("stroke-transforms", "rotate_game_pickaxe", CURVES),
    ("stroke-transforms", "*round*", ROUND),
    ("stroke-styles", "lin_grad_diag_line", EDGES),
    ("stroke-styles", "alpha_unpremul_noise_edge", EDGES),
    ("stroke-styles", "colors_on_opaque", EDGES),
    ("stroke-styles", "globalAlpha_edge", EDGES),
    ("stroke-opaque", "*_circle_*", CURVES),
    ("stroke-opaque", "*_d_w3", EDGES),
    ("stroke-opaque", "*_h_w1.4", EDGES),
    ("stroke-opaque", "*_rect_w2.2", EDGES),
    ("stroke-opaque", "*_dash_p33", EDGES),
    ("stroke-clip-composite", "clip_circle", CURVES),
    (
        "stroke-vs-fill",
        "circle_ring_r10_w3",
        "the fill of two circles (93 levels, 155 pixels; the stroke part is 62, 154): the polygon \
         of fills (ADR 0051 section 10), as `path-arc` in `canvas_2d.rs` (up to 81 at radius 3.5)",
    ),
    ("stroke-vs-fill", "round_cap_h_w6", ROUND),
    ("stroke-hairlines", "*_circle", HAIRLINE_CURVES),
    ("stroke-hairlines", "*_dd", HAIRLINE_CURVES),
    ("stroke-hairlines", "thr_w1.*", EDGES),
    ("stroke-hairlines", "scaled_*", EDGES),
    (
        "stroke-close-degenerate",
        "round_w1_*",
        CLOSED_HAIRLINE_CAPS,
    ),
    (
        "stroke-close-degenerate",
        "square_w1_*",
        CLOSED_HAIRLINE_CAPS,
    ),
    ("stroke-close-degenerate", "butt_w1_*", HAIRLINE),
    ("stroke-zero-length", "*_w1_*", HAIRLINE),
];

/// A key whose numbers count the pixels of anti-aliased edges (`[tip, count]`
/// or `[count, opaque]`).
const COUNTS: &str = "the pixels of anti-aliased edges (sloped edges, spike tips)";

/// A hash of a canvas whose pixels differ at anti-aliased edges.
const HASH: &str = "the hash of a canvas with anti-aliased edges";

/// The parts of `R` that differ from Chromium in another way, with the
/// reason (by key, or by the path of a part).
pub(crate) const DEPARTURES: &[(&str, &str, &str)] = &[
    // Whether Chromium's stroke equals its fill of the same outline: swb
    // fills both with one rasterizer.
    (
        "stroke-vs-fill",
        "circle_ring_r10_w3#same",
        "swb's stroke of a circle is not its fill of two circles (the polygons)",
    ),
    ("stroke-vs-fill", "hline_w0.6#same", "a hairline is no fill"),
    (
        "stroke-vs-fill",
        "hline_xfrac_w3#same",
        "Chromium's fractional edge of a stroke is 1 level off its fill",
    ),
    (
        "stroke-vs-fill",
        "rect_w2_frac#same",
        "Chromium's even-odd fill of two rectangles has quarter steps",
    ),
    (
        "stroke-vs-fill",
        "rect_w3_whole#same",
        "Chromium's rectangle fill is 1 level off its stroke",
    ),
    (
        "stroke-vs-fill",
        "round_cap_h_w6#same",
        "swb's round cap is not its fill of the arc (the polygons)",
    ),
    ("stroke-miter-cutoff", "sweep_l1", COUNTS),
    ("stroke-miter-cutoff", "sweep_l1.0000001", COUNTS),
    ("stroke-miter-cutoff", "sweep_l1.5", COUNTS),
    ("stroke-miter-cutoff", "sweep_l2", COUNTS),
    ("stroke-miter-cutoff", "sweep_l3", COUNTS),
    ("stroke-miter-cutoff", "sweep_l5", COUNTS),
    ("stroke-miter-cutoff", "sweep_l10", COUNTS),
    (
        "stroke-miter-cutoff",
        "sweep_l100",
        "the miter at the exact cutoff (float rounding) and edge pixels",
    ),
    (
        "stroke-miter-cutoff",
        "full_l3_d0",
        "the miter at the exact cutoff of limit 3: Chromium's float rounding draws the bevel",
    ),
    (
        "stroke-arcs",
        "arc_wide_stroke_r2_w9",
        "a circle of radius 2 stroked 9 wide: Chromium leaves a hole in the middle",
    ),
    (
        "stroke-clip-composite",
        "shadow_offset",
        "no shadows (not in M19)",
    ),
    ("stroke-miter-cutoff", "width_indep_l2_w8", COUNTS),
    ("stroke-miter-cutoff", "width_indep_l2_w20", COUNTS),
    ("stroke-extremes", "line_nan_end", HASH),
    ("stroke-extremes", "line_inf_end", HASH),
    ("stroke-extremes", "lw1e6_diag_miter", HASH),
    ("stroke-extremes", "miter10_a1", COUNTS),
    ("stroke-extremes", "miter1000000000_a5", COUNTS),
    (
        "stroke-extremes",
        "miter1e9_a1",
        "a spike of 1 degree: Chromium's is shorter (float32 arithmetic)",
    ),
    (
        "stroke-extremes",
        "miter1e9_a0.01",
        "a spike of 0.01 degrees: Chromium's is shorter (float32 arithmetic)",
    ),
    (
        "stroke-extremes",
        "lw1e6_circle",
        "a circle stroked wider than its diameter: Chromium's has a hole that covers it",
    ),
    (
        "stroke-extremes",
        "line_1e30",
        "a line from -1e30 to 1e30: Chromium's float32 path loses the slope",
    ),
    (
        "stroke-extremes",
        "arc_r1e9_w2",
        "an arc of radius 1e9: swb cuts it into at most 4,096 chords",
    ),
    (
        "stroke-extremes",
        "dash_1_1_circle_r1e6",
        "a circle of radius 1e6: swb cuts it into at most 4,096 chords",
    ),
    (
        "stroke-extremes",
        "dash_1e-3_long_line_40",
        "dashes of 0.001: swb gives their exact area, Chromium less",
    ),
    (
        "stroke-extremes",
        "dash_1e-3_long_line_1e4",
        "dashes of 0.001: swb gives their exact area, Chromium less",
    ),
    (
        "stroke-extremes",
        "dash_1e-2_line_1e5",
        "dashes of 0.01: swb gives their exact area, Chromium less",
    ),
    ("stroke-extremes", "dash_1_1_round_line_2e4", HASH),
    (
        "stroke-extremes",
        "path_100k_arcs",
        "100,000 hairline circles: the polygons of curves",
    ),
    (
        "stroke-extremes",
        "path_100k_segments_w1",
        "100,000 hairline segments: lines at exactly 45 degrees",
    ),
    (
        "stroke-extremes",
        "path_100k_segments_w1_dashed",
        "100,000 hairline segments: lines at exactly 45 degrees",
    ),
    ("stroke-extremes", "path_100k_segments_w1_round", HASH),
    (
        "stroke-extremes",
        "path_100k_tiny_segments",
        "100,000 segments of 0.002 px with miter spikes: Chromium's coverage is not the exact area",
    ),
];
