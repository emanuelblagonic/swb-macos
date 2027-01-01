//! SMIL animation of inline SVG (ADR 0049, M17 steps 3a and 3b): `<animate>`,
//! `<set>` and `<animateTransform>`, with offset times (step 3a), and with
//! colors, lists, path data and the animation sandwich (`additive`,
//! `accumulate`; step 3b).
//!
//! - `clock`: the time values of the timing attributes.
//! - `timing`: the intervals of one animation element and the progress at
//!   a time.
//! - `values`: the animation function (`from`, `to`, `by`, `values`,
//!   `keyTimes`, `calcMode`) and the text of the value at a progress.
//! - `color`: the color values (`AnimColor`): the parse, the mix and the sum.
//! - `path`: the path data of `d`: the parse, the interpolation of paths of
//!   one shape and the text of the computed `d`.
//! - `document`: [`SmilDocument`], the timelines of the `svg` elements and
//!   the animated values of a document.
//!
//! The values enter the style system at two levels (ADR 0049 section 5): an
//! animated CSS property (a presentation attribute such as
//! `stroke-dashoffset`) is a declaration above the normal author
//! declarations and below `!important` ones (`cascade.rs`); an animated
//! `transform` attribute replaces the attribute's hint, so author rules
//! still win over it (`svg_attributes.rs`). Layout reads the animated
//! geometry attributes (`r`, `width`, ...) through
//! [`SmilDocument::attribute`].
//!
//! Specifications: [SVG Animations 2](https://svgwg.org/specs/animations/),
//! [SMIL 3.0 Animation](https://www.w3.org/TR/SMIL3/smil-animation.html)
//! and [Timing](https://www.w3.org/TR/SMIL3/smil-timing.html),
//! [SVG 2 §19.1](https://svgwg.org/svg2-draft/struct.html#InterfaceSVGSVGElement)
//! (the time control of `SVGSVGElement`).

mod clock;
mod color;
mod document;
mod path;
mod timing;
mod values;

pub use document::{ElementValues, SmilChanges, SmilDocument, is_smil_element};
pub use values::{mixed_text, parse_mixed};

/// The computed value of the property `d` for the path data `text`, as
/// Chromium's `getComputedStyle()` shows it (`path("M 10 10 L 50 10")`:
/// the segments with single spaces and absolute commands, up to the first
/// error; measured in Chrome 159); `none` for data without a segment.
pub fn computed_path(text: &str) -> String {
    let path = path::parse_start(text);
    if path.is_empty() {
        return "none".to_owned();
    }
    format!("path(\"{}\")", path::serialize(&path::absolute(&path)))
}

/// The path data between `a` and `b` at `t`, with absolute commands; `None` if they do not have
/// the same commands.
pub(crate) fn mixed_path(a: &str, b: &str, t: f64) -> Option<String> {
    let (a, b) = (path::parse(a)?, path::parse(b)?);
    let (a, b) = (path::absolute(&a), path::absolute(&b));
    path::compatible(&a, &b).then(|| path::serialize(&path::lerp(&a, &b, t)))
}
