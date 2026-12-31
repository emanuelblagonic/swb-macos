//! The math functions of CSS Values 4 (`sin()`, `round()`, `hypot()`, …), arithmetic with units, and the text
//! of both in specified and computed values (ADR 0208).

mod common;

#[test]
fn functions_have_chromes_values_and_text() {
    common::script_lines::compare(
        include_str!("data/math-functions.html"),
        include_str!("data/math-functions.js"),
        include_str!("data/math-functions.txt"),
        &[(
            "transitionDuration: calc(1s * (100ms / 1s))",
            "calc(1s * (0.1s / 1s)) |",
            "calc(0.1s) |",
        )],
    );
}

#[test]
fn units_multiply_and_divide() {
    common::script_lines::compare(
        include_str!("data/math-types.html"),
        include_str!("data/math-types.js"),
        include_str!("data/math-types.txt"),
        &[
            // A percentage of nothing has no size in swb; in Chrome 1% is 1px there.
            ("order: calc(10% / 1px)", "calc(10% / 1px) | 10", " | 0"),
            (
                "order: calc((10% + 1px) / 1px)",
                "calc((10% + 1px) / 1px) | 11",
                " | 0",
            ),
            ("order: sign(10% + 1px)", "sign(10% + 1px) | 1", " | 0"),
            ("opacity: calc(10% / 1px)", "calc(10% / 1px) | 1", " | 1"),
        ],
    );
}

#[test]
fn terms_stand_in_chromes_order() {
    common::script_lines::compare(
        include_str!("data/math-order.html"),
        include_str!("data/math-order.js"),
        include_str!("data/math-order.txt"),
        &[
            // swb keeps the value of a duration, not its terms.
            (
                "transitionDuration: calc(1s * (3s / 1s))",
                "calc(1s * (3s / 1s)) |",
                "calc(3s) |",
            ),
            (
                "transitionDuration: calc(1ms * (3s / 1ms))",
                "calc(0.001s * (3s / 0.001s)) |",
                "calc(3s) |",
            ),
            // The digits of an `f32`.
            (
                "rotate: calc(1deg * (1turn / 1rad))",
                "6.28319deg",
                "6.28318deg",
            ),
        ],
    );
}

#[test]
fn computed_values_with_percentages_are_simplified() {
    common::script_lines::compare(
        include_str!("data/math-computed.html"),
        include_str!("data/math-computed.js"),
        include_str!("data/math-computed.txt"),
        &[
            // Chrome computes functions of percentages, but not here.
            (
                "backgroundPosition: min(10%, 5px) abs(-10%)",
                "| min(10%, 5px) abs(-10%)",
                "| min(10%, 5px) 10%",
            ),
            // Chrome writes the difference as a sum (and paints the difference).
            (
                "clipPath: xywh(10% 1em min(10%, 5px) 20%)",
                "calc(100% - 10% + min(10%, 5px))",
                "calc(90% + (-1 * min(10%, 5px)))",
            ),
        ],
    );
}

#[test]
fn calculated_values_are_clamped_to_their_range() {
    common::script_lines::compare(
        include_str!("data/math-ranges.html"),
        include_str!("data/math-ranges.js"),
        include_str!("data/math-ranges.txt"),
        &[
            // swb keeps the quotient of the ratio, and none for a ratio with 0.
            ("aspect-ratio: calc(-1) / 2", "=0 / 2", "=auto"),
            ("aspect-ratio: calc(2) / 2", "=2 / 2", "=1 / 1"),
            // The computed value of `oblique` has no angle.
            (
                "font-style: oblique calc(200deg)",
                "=oblique 90deg",
                "=italic",
            ),
        ],
    );
}
