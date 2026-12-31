//! `@starting-style` (CSS Transitions 2 §3, ADR 0211) against Chrome 159: which transitions
//! start and from which values, the exit of dialogs and popovers, and the rule objects.

#![allow(clippy::unwrap_used)] // Test code.

mod common;

use common::script_lines::compare;

/// 60 small pages: the cascade of the starting style, its inheritance, when an element has none.
#[test]
fn transitions_start_from_the_starting_style() {
    compare(
        include_str!("data/starting-style.html"),
        include_str!("data/starting-style.js"),
        include_str!("data/starting-style.txt"),
        &[
            // Chrome takes the end value of the keyframe from the starting style.
            ("keyframes in starting", "0.3>0", "0.3>0.3"),
            // The values are the same (the width in `em` is); only the keyframes' text is not.
            ("em both", "0px>0px", "10px>20px"),
            // `interpolate-size` is in the backlog.
            ("auto", "a height 0px>auto", "-"),
        ],
    );
}

/// Nesting, pseudo-elements, siblings with equal styles, dialogs and popovers.
#[test]
fn dialogs_enter_and_leave() {
    compare(
        include_str!("data/starting-style-more.html"),
        include_str!("data/starting-style-more.js"),
        include_str!("data/starting-style-more.txt"),
        &[
            // Contents that `content-visibility` skips have styles in swb.
            (
                "content-visibility",
                "- | a opacity 0>1",
                "a opacity 0>1 | -",
            ),
            // `CSSKeyframesRule.cssRules` is in the backlog.
            (
                r#""@starting-style{@font-face{font-family:x}@keyframes k{from{top:0}}@property --x{syntax:\"*\";inherits:false}@layer a;@layer b{}}""#,
                "CSSKeyframesRule[CSSKeyframeRule]",
                "CSSKeyframesRule",
            ),
        ],
    );
}

/// Only the browser sets `overlay`; `inert` counts on HTML elements, also inside SVG, and a modal
/// dialog in an inert element keeps the focus.
#[test]
fn authors_do_not_set_overlay() {
    compare(
        include_str!("data/overlay-and-inert.html"),
        include_str!("data/overlay-and-inert.js"),
        include_str!("data/overlay-and-inert.txt"),
        &[
            // swb does not lay out the content of a `foreignObject`: the shape below it is hit.
            ("inert on svg elements", "auto,y,c,c,y", "auto,c,c,c,y"),
            // Elements of MathML have no `focus()`.
            (
                "inert on mathml",
                "auto,auto,c",
                "throws TypeError: c.focus is not a function",
            ),
        ],
    );
}

/// An element in a query container gets its first style with the size of the container.
#[test]
fn the_first_style_in_a_container_starts_nothing() {
    compare(
        include_str!("data/transitions-in-containers.html"),
        include_str!("data/transitions-in-containers.js"),
        include_str!("data/transitions-in-containers.txt"),
        &[],
    );
}

/// An element that leaves the document and comes back starts anew, also in one task.
#[test]
fn a_moved_element_starts_anew() {
    compare(
        include_str!("data/animations-of-moved-elements.html"),
        include_str!("data/animations-of-moved-elements.js"),
        include_str!("data/animations-of-moved-elements.txt"),
        &[],
    );
}

/// `playState`, `pending` and `getTiming()` bring the styles up to date; the animations of an element
/// that left the document are idle at once.
#[test]
fn reads_of_an_animation_see_the_changes() {
    // swb forgets the timing of an animation that was cancelled (backlog).
    const TIMING: [(&str, &str, &str); 8] = [
        ("hidden timing", "10000", "0"),
        ("no name timing", "10000", "0"),
        ("removed timing", "10000", "0"),
        ("removed computed", "10000", "0"),
        ("parent removed timing", "10000", "0"),
        ("parent removed computed", "10000", "0"),
        ("moved timing", "10000", "0"),
        ("moved computed", "10000", "0"),
    ];
    compare(
        include_str!("data/animation-state-reads.html"),
        include_str!("data/animation-state-reads.js"),
        include_str!("data/animation-state-reads.txt"),
        &TIMING,
    );
}
