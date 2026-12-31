//! The specified and the computed text of gradients (ADR 0206): directions, color interpolation
//! methods, shapes, positions and stops.

mod common;

/// ADR 0206, "Departures".
const DEPARTURES: &[(&str, &str, &str)] = &[
    // The text keeps `in srgb` if it would mix in another space without it. A `color-mix()`
    // has the second percentage only if it is needed.
    (
        "linear-gradient(in srgb, rgb(255, 255, 255) 39.9%, color-mix(in srgb, #f8f8f8 100%, #fff 0%) 100%)",
        "linear-gradient(rgb(255, 255, 255) 39.9%, color-mix(in srgb, rgb(248, 248, 248) 100%, rgb(255, 255, 255) 0%) 100%)",
        "linear-gradient(in srgb, rgb(255, 255, 255) 39.9%, color-mix(in srgb, rgb(248, 248, 248) 100%, rgb(255, 255, 255)) 100%)",
    ),
    (
        "linear-gradient(in srgb, color-mix(in srgb, currentcolor, red), blue)",
        "linear-gradient(color-mix",
        "linear-gradient(in srgb, color-mix",
    ),
    (
        "linear-gradient(in srgb, rgb(none 0 0), blue)",
        "linear-gradient(color(srgb",
        "linear-gradient(in srgb, color(srgb",
    ),
    (
        "linear-gradient(in srgb, hsl(from red h s l), blue)",
        "linear-gradient(hsl(from",
        "linear-gradient(in srgb, hsl(from",
    ),
];

#[test]
fn gradients_are_written_as_chrome_writes_them() {
    common::script_lines::compare(
        include_str!("data/gradient-text.html"),
        include_str!("data/gradient-text.js"),
        include_str!("data/gradient-text.txt"),
        DEPARTURES,
    );
}
