//! Math functions: angles from `calc()`, `min()`, `max()` and `clamp()` in the properties and
//! functions that take one, the text of sums with several units, and infinite values and NaN
//! (ADR 0206).

mod common;

#[test]
fn math_functions_give_angles() {
    common::script_lines::compare(
        include_str!("data/computed-angles.html"),
        include_str!("data/computed-angles.js"),
        include_str!("data/computed-angles.txt"),
        &[
            // swb has `normal`, `italic` and `oblique` without an angle.
            (
                "fontStyle: oblique calc(10deg + 5deg)",
                "| oblique 15deg",
                "| italic",
            ),
            // swb keeps the text of `offset-rotate` and does nothing with it.
            (
                "offsetRotate: calc(10deg + 5deg)",
                "calc(15deg) | 15deg",
                "calc(10deg + 5deg) | auto 0deg",
            ),
        ],
    );
}

#[test]
fn math_functions_are_written_in_canonical_units() {
    common::script_lines::compare(
        include_str!("data/math-text.html"),
        include_str!("data/math-text.js"),
        include_str!("data/math-text.txt"),
        &[],
    );
}

#[test]
fn infinite_values_and_nan_follow_ieee_arithmetic() {
    common::script_lines::compare(
        include_str!("data/math-values.html"),
        include_str!("data/math-values.js"),
        include_str!("data/math-values.txt"),
        &[
            // The line height is a length in swb, whose limit is that of Chrome's layout.
            (
                "line-height: calc(1% / 0)",
                "3.40282e+38px",
                "3.35544e+07px",
            ),
            // Factors, channels and amounts have a limit in swb.
            (
                "transform: scale(calc(1 / 0))",
                "infinity, 0, 0, infinity",
                "3.40282e+38, 0, 0, 3.40282e+38",
            ),
            (
                "filter: brightness(calc(1 / 0))",
                "1.79769e+308",
                "3.40282e+38",
            ),
            (
                "color: oklch(0.5 calc(1 / 0) 30)",
                "calc(infinity)",
                "3.40282e+38",
            ),
            (
                "color: color(srgb calc(1 / 0) 0 0)",
                "calc(infinity)",
                "3.40282e+38",
            ),
            // Angles far outside a turn: swb reduces them before the conversion to radians.
            (
                "transform: skewX(calc(infinity * 1deg))",
                "3.96468e-06",
                "0",
            ),
            ("transform: skewX(calc(1deg / 0))", "3.96468e-06", "0"),
            ("transform: skewX(calc(1rad / 0))", "3.96468e-06", "0"),
            ("transform: skewX(1e20deg)", "3.96468e-06", "0"),
        ],
    );
}
