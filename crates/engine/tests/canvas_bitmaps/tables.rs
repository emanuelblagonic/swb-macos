//! The departures and bounds of `canvas_bitmaps.rs` (ADR 0071 sections 8 to 10).

/// A bound may exceed the measured difference by this many levels before the test calls it out
/// of date.
pub(crate) const LEVEL_SLACK: i32 = 6;

/// No WebGL context, no `bitmaprenderer` and no `webgpu` on an `OffscreenCanvas` (ADR 0071
/// section 8; Chromium has them).
const NO_OTHER_CONTEXTS: &str = "swb has no WebGL, ImageBitmapRenderingContext or WebGPU context on an OffscreenCanvas: getContext answers null";

/// An SVG image without a `viewBox` and without both sizes.
const UNSIZED: &str = "an SVG image without a `viewBox` and without a width and a height: usvg takes 100 px as the viewport of the percentages in its content, not the size at which the canvas draws it (ADR 0071 section 9); the cases are the quarters of the image";

/// The last row or column of the box of an anti-aliased edge.
const EDGE: &str = "the box of the visible pixels of a rotated or fractionally sized SVG rendering differs by 1 px at an anti-aliased edge";

/// No CORS request of an image.
const NO_CORS_IMAGES: &str = "an image with crossorigin does not make a CORS request, so a cross-origin image stays tainted (backlog)";

/// A bitmap of a whole SVG image that no bitmap of swb can have.
const NO_HUGE_BITMAPS: &str = "the bitmap of a whole SVG image has its natural size, which is past the limits of a bitmap here (32,767 per side, 64 Mpx): swb refuses it before it draws the image (InvalidStateError); Chromium 148 makes bitmaps of 100000 x 100 and 20000 x 20000 (ADR 0071 section 9)";

/// An SVG image of less than half a pixel.
const ROUNDS_TO_NOTHING: &str = "a crop of an SVG image whose natural size rounds to 0: swb finds no pixels (InvalidStateError), Chromium 148 draws the crop (ADR 0071 section 9)";

/// Parts that differ from Chromium 148 for good: (case, key, reason).
pub(crate) const DEPARTURES: &[(&str, &str, &str)] = &[
    ("bm-interface", "getctx", NO_OTHER_CONTEXTS),
    ("bm-interface", "getctx_webgl_first", NO_OTHER_CONTEXTS),
    ("oc-worker", "getctx", NO_OTHER_CONTEXTS),
    (
        "bm-interface",
        "only_ctx",
        "drawFocusIfNeeded is not in swb (ADR 0051 section 14)",
    ),
    (
        "oc-window",
        "p3",
        "a fill color is not converted to the display-p3 canvas (ADR 0051)",
    ),
    ("svg-bitmap", "units__rw", EDGE),
    ("svg-bitmap-size", "0.4x0.4__crop", ROUNDS_TO_NOTHING),
    ("svg-bitmap-size", "100000x100__flip", NO_HUGE_BITMAPS),
    ("svg-bitmap-size", "100000x100__plain", NO_HUGE_BITMAPS),
    ("svg-bitmap-size", "20000x20000__flip", NO_HUGE_BITMAPS),
    ("svg-bitmap-size", "20000x20000__plain", NO_HUGE_BITMAPS),
    ("svg-bitmap-size", "32768x1__flip", NO_HUGE_BITMAPS),
    ("svg-bitmap-size", "32768x1__plain", NO_HUGE_BITMAPS),
    ("svg-bitmap-size", "40000x10__flip", NO_HUGE_BITMAPS),
    ("svg-bitmap-size", "40000x10__plain", NO_HUGE_BITMAPS),
    (
        "svg-sources",
        "foreign",
        "a foreignObject of an SVG image is not drawn (resvg has no foreignObject)",
    ),
    (
        "svg-sources",
        "text_svg",
        "text in an SVG image is not drawn (ADR 0011)",
    ),
    ("svg-taint", "corsimg", NO_CORS_IMAGES),
    ("svg-taint", "bitmap_cors", NO_CORS_IMAGES),
    ("svg-draw", "height__alpha", UNSIZED),
    ("svg-draw", "height__five", UNSIZED),
    ("svg-draw", "height__neg_dest", UNSIZED),
    ("svg-draw", "height__pattern", UNSIZED),
    ("svg-draw", "height__pattern_repeat", UNSIZED),
    ("svg-draw", "height__rotate", UNSIZED),
    ("svg-draw", "height__scaled", UNSIZED),
    ("svg-draw", "height__smooth_off", UNSIZED),
    ("svg-draw", "height__three", UNSIZED),
    ("svg-draw", "height__tiny_dest", UNSIZED),
    ("svg-draw", "none__alpha", UNSIZED),
    ("svg-draw", "none__five", UNSIZED),
    ("svg-draw", "none__neg_dest", UNSIZED),
    ("svg-draw", "none__pattern", UNSIZED),
    ("svg-draw", "none__pattern_repeat", UNSIZED),
    ("svg-draw", "none__rotate", UNSIZED),
    ("svg-draw", "none__scaled", UNSIZED),
    ("svg-draw", "none__small__five", UNSIZED),
    ("svg-draw", "none__small__pattern", UNSIZED),
    ("svg-draw", "none__small__three", UNSIZED),
    ("svg-draw", "none__smooth_off", UNSIZED),
    ("svg-draw", "none__three", UNSIZED),
    ("svg-draw", "none__tiny_dest", UNSIZED),
    ("svg-draw", "width__alpha", UNSIZED),
    ("svg-draw", "width__five", UNSIZED),
    ("svg-draw", "width__neg_dest", UNSIZED),
    ("svg-draw", "width__pattern", UNSIZED),
    ("svg-draw", "width__pattern_repeat", UNSIZED),
    ("svg-draw", "width__rotate", UNSIZED),
    ("svg-draw", "width__scaled", UNSIZED),
    ("svg-draw", "width__smooth_off", UNSIZED),
    ("svg-draw", "width__three", UNSIZED),
    ("svg-draw", "width__tiny_dest", UNSIZED),
    ("svg-draw", "both__rotate", EDGE),
    ("svg-draw", "box__rotate", EDGE),
    ("svg-draw", "height-box__rotate", EDGE),
    ("svg-draw", "percent__rotate", EDGE),
    ("svg-draw", "units__rotate", EDGE),
    ("svg-draw", "wide-box__rotate", EDGE),
    ("svg-draw", "width-box__rotate", EDGE),
    ("svg-draw", "units__pattern", EDGE),
    ("svg-draw", "units__pattern_repeat", EDGE),
    ("svg-draw", "units__scaled", EDGE),
];

/// Resampling of a scaled image or a blur: (case, key, largest channel difference, reason).
pub(crate) const BOUNDS: &[(&str, &str, i32, &str)] = &[
    (
        "bm-crops",
        "crop_resize",
        1,
        "bilinear sampling of an image scaled to another size: Chromium and swb round the weights differently",
    ),
    (
        "bm-options",
        "quality_low",
        2,
        "bilinear sampling of an image scaled to another size: Chromium and swb round the weights differently",
    ),
    (
        "bm-options",
        "quality_medium",
        2,
        "bilinear sampling of an image scaled to another size: Chromium and swb round the weights differently",
    ),
    (
        "bm-options",
        "resize_default",
        3,
        "bilinear sampling of an image scaled to another size: Chromium and swb round the weights differently",
    ),
    (
        "bm-options",
        "rs_frac",
        1,
        "bilinear sampling of an image scaled to another size: Chromium and swb round the weights differently",
    ),
    (
        "bm-options",
        "rs_h",
        1,
        "bilinear sampling of an image scaled to another size: Chromium and swb round the weights differently",
    ),
    (
        "bm-options",
        "rs_h1",
        1,
        "bilinear sampling of an image scaled to another size: Chromium and swb round the weights differently",
    ),
    (
        "bm-options",
        "rs_str",
        1,
        "bilinear sampling of an image scaled to another size: Chromium and swb round the weights differently",
    ),
    (
        "bm-options",
        "rs_w",
        1,
        "bilinear sampling of an image scaled to another size: Chromium and swb round the weights differently",
    ),
    (
        "bm-options",
        "rs_w7",
        3,
        "bilinear sampling of an image scaled to another size: Chromium and swb round the weights differently",
    ),
    (
        "bm-options",
        "up_low",
        3,
        "bilinear sampling of an image scaled to another size: Chromium and swb round the weights differently",
    ),
    (
        "bm-options",
        "up_medium",
        3,
        "bilinear sampling of an image scaled to another size: Chromium and swb round the weights differently",
    ),
    (
        "bm-close",
        "draw_dims",
        1,
        "bilinear sampling of an image scaled to another size: Chromium and swb round the weights differently",
    ),
    (
        "bm-close",
        "draw_forms",
        4,
        "bilinear sampling of an image scaled to another size: Chromium and swb round the weights differently",
    ),
    (
        "oc-window",
        "shadow",
        17,
        "the blur of a shadow differs from Chromium's for a thin shape (ADR 0071 section 5)",
    ),
    (
        "oc-worker",
        "shadow",
        17,
        "the blur of a shadow differs from Chromium's for a thin shape (ADR 0071 section 5)",
    ),
];
