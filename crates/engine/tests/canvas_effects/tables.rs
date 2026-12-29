//! The departures of `canvas_effects.rs` (ADR 0071, "Departures").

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
/// `data/canvas-2d-effects-tolerances.tsv`).
const CASE_REASONS: &[(&str, &str)] = &[
    ("fx-blob-types", JPEG),
    ("fx-filter-functions", COLOR_ROUNDING),
    ("fx-filter-details", BOX_BLUR),
    ("fx-shadow-fill-blur", SHADOW_BLUR),
    ("fx-shadow-image", IMAGE_SAMPLING),
    ("fx-shadow-paths", EDGES),
    ("fx-shadow-state", SHADOW_BLUR),
    ("fx-shadow-text", SHADOW_BLUR),
];

/// Why the pixel lists of single keys differ (`*` matches any text).
const KEY_REASONS: &[(&str, &str, &str)] = &[
    ("fx-blob-types", "*webp*", LOSSY_WEBP),
    ("fx-filter-functions", "blur", BOX_BLUR),
    ("fx-filter-functions", "chain*", BOX_BLUR),
    ("fx-filter-functions", "dropshadow", BOX_BLUR),
    ("fx-shadow-fill-blur", "b1_*", TINY_BLUR),
    ("fx-shadow-image", "blur4", SHADOW_BLUR),
    ("fx-shadow-image", "rotated", EDGES),
    ("fx-shadow-paths", "arc_fill", CURVES),
    ("fx-shadow-paths", "arc_fill_blur", CURVES),
    ("fx-shadow-paths", "roundrect", CURVES),
    ("fx-shadow-paths", "gradient", SHADOW_BLUR),
    ("fx-shadow-paths", "path2d", SHADOW_BLUR),
    ("fx-shadow-paths", "fill_and_stroke", SHADOW_BLUR),
    ("fx-shadow-paths", "pattern", SHADOW_BLUR),
    ("fx-shadow-state", "clip_arc", CURVES),
    ("fx-shadow-state", "rotate", EDGES),
    ("fx-shadow-state", "skew", EDGES),
];

/// Arcs and rounded corners: swb fills a polygon, Chromium its own curves
/// (ADR 0051 section 10).
const CURVES: &str = "curves: the edge pixels of swb's polygons of arcs and rounded corners";

/// Sloped edges: Chromium's coverage is not the exact area.
const EDGES: &str = "anti-aliased sloped edges: Chromium's coverage is not the exact area";

/// The blur of a shadow: the edge of a wide shape follows the Gaussian
/// within 3 levels, but a thin or small shape keeps more of its peak in
/// Chromium (a 1 px point at `shadowBlur` 2: 57 against 37; a 2 px line:
/// `0xdb` against `0xce`), and the blur of a deviation below 4 is 4 to 8
/// levels off at the tails (ADR 0071 section 5). The cause is not known: the
/// point needs a deviation of about 0.8 where the edges of wide shapes need
/// 1, so no single linear kernel gives both (roadmap backlog).
const SHADOW_BLUR: &str = "shadow blur: Chromium keeps more of the peak of thin shapes";

/// `shadowBlur` 1 (deviation 0.5): Chromium keeps the pixels of the shape
/// at their alpha and puts 17 % of it in the next pixel outside; swb's
/// Gaussian takes from the inside too (ADR 0071 section 5).
const TINY_BLUR: &str = "shadowBlur 1: Chromium's kernel does not take from the shape's pixels";

/// `blur()` is three box blurs (the filter of CSS, ADR 0033 and 0071): 3
/// levels off against Chromium's Gaussian; the drop shadows too.
const BOX_BLUR: &str = "blur(): three box blurs against Chromium's Gaussian, up to 3 levels";

/// A color matrix of a filter rounds in one place where Chromium rounds in
/// another: one level in some pixels.
const COLOR_ROUNDING: &str = "filter color matrices: a level of rounding in some pixels";

/// `drawImage` under a rotation or a scale: Chromium's filters (and their
/// rounding) are not swb's samplers (ADR 0051 section 9).
const IMAGE_SAMPLING: &str = "drawImage sampling under a scale or a rotation";

/// JPEG: Chromium's encoder subsamples the chroma (4:2:0) at the default
/// quality, swb's encoder does not; the pixels of an image with sharp color
/// edges differ by up to 140 levels (ADR 0071 section 6).
const JPEG: &str = "JPEG: Chromium subsamples the chroma, swb's encoder does not";

/// Chromium's WebP is lossy at the default quality and under 1, lossless at
/// 1; swb's is always lossless (the pixels are exact).
const LOSSY_WEBP: &str = "WebP: Chromium is lossy below quality 1, swb is lossless";

/// The parts of the results that differ from Chromium in swb, with the
/// reason: (case, key or path, reason). A key matches its parts.
pub(crate) const DEPARTURES: &[(&str, &str, &str)] = &[
    ("fx-filter-details", "currentcolor", TAINT),
    ("fx-filter-details", "default_color", TAINT),
    (
        "fx-shadow-fill-blur",
        "b1_sum",
        "the total alpha of a shadow of blur 1: Chromium gains 2 % (TINY_BLUR)",
    ),
];

/// A canvas that drew a `drop-shadow()` with `currentcolor` (also its default
/// color) is tainted in Chromium 148: its pixels cannot be read. A
/// bug-like quirk of Chromium that swb does not copy (a script of the
/// page then gets its pixels): the color is the canvas element's `color`
/// (checked in the test `drop_shadow_currentcolor_is_the_color_of_the_canvas`).
const TAINT: &str = "Chromium taints the canvas; swb does not";

/// The numbers that may differ from Chromium's: (case, key pattern,
/// absolute tolerance, relative tolerance, reason).
const NUMBER_TOLERANCES: &[(&str, &str, f64, f64, &str)] = &[(
    "fx-shadow-fill-blur",
    "b*_sum",
    0.0,
    0.004,
    "the total alpha of a blurred shadow: the tails of the kernels",
)];

/// The tolerance `(absolute, relative)` of the numbers of `key` in `case`.
pub(crate) fn number_tolerance(case: &str, key: &str) -> (f64, f64) {
    NUMBER_TOLERANCES
        .iter()
        .find(|(c, k, ..)| *c == case && matches(k, key))
        .map_or((0.0, 0.0), |t| (t.2, t.3))
}
