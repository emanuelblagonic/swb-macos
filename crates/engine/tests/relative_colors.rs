//! Relative colors, `alpha()`, `contrast-color()` and colors with missing components (ADR 0208), compared
//! with Chrome 159.

mod common;

/// What swb has in place of a part of a line of Chrome.
type Departure = (&'static str, &'static str, &'static str);

/// Chrome 159 always writes both percentages of a mix; swb writes the second only if the first does not
/// give it, as Chromium 148 did.
const PERCENTAGES: [Departure; 9] = [
    (
        "rgb(from color-mix(in srgb, red 20%, blue) r g b / 0.5)",
        "blue 80%",
        "blue",
    ),
    (
        "color-mix(in oklab, oklch(from red l c h / 0.5) 30%, blue)",
        "blue 70%",
        "blue",
    ),
    (
        "color-mix(in srgb, rgb(from currentcolor r g b / 0.5) 20%, blue)",
        "blue 80%",
        "blue",
    ),
    (
        "color-mix(in srgb, color-mix(in oklch, currentcolor, red 30%) 40%, rgb(from currentcolor r g b / 0.5))",
        "red 30%) 40%, rgb(from currentcolor r g b / 0.5) 60%)",
        "red) 40%, rgb(from currentcolor r g b / 0.5))",
    ),
    (
        "color-mix(in srgb, currentcolor, color-mix(in srgb, currentcolor 10%, red))",
        "red 90%",
        "red",
    ),
    (
        "color-mix(in srgb, rgb(10.4 20.5 30.6) 100%, red)",
        "red 0%",
        "red",
    ),
    (
        "color-mix(in srgb, hsl(120 100% 25%) 100%, red)",
        "red 0%",
        "red",
    ),
    (
        "color-mix(in srgb, rgb(255 0 0 / 50%) 100%, red)",
        "red 0%",
        "red",
    ),
    (
        "color-mix(in srgb, hsla(120, 100%, 25%, 0.3) 100%, red)",
        "red 0%",
        "red",
    ),
];

/// Chrome converts through matrices with fewer digits: it finds a chroma of 0.011 in a gray, and another hue
/// in what is left of a chroma of 0.
const DIGITS: [Departure; 9] = [
    ("lch(from gray l c h)", "0.011285", "0"),
    (
        "color(from red a98-rgb r g b)",
        "-0.00641248 -0.0053992",
        "-0.000513081 -0.000107267",
    ),
    (
        "lab(from color(xyz 0.4 0.5 0.6) l a b)",
        "-5.60569",
        "-5.59896",
    ),
    (
        "lch(from rgb(128 128 129) l c h)",
        "0.567461 286.384",
        "0.563743 285.305",
    ),
    ("lab(from rgb(100 100 none) l a b)", "-7.91669", "-7.92576"),
    (
        "lab(from hsl(20 none 50%) l a b)",
        "0.0112355 -0.000667572",
        "0 0",
    ),
    ("hsl(from oklch(0.5 none 20) h s l)", "185.137", "330"),
    (
        "color-mix(in hsl, oklab(0.5 0 0), red)",
        "0.4633 0.222116 0.666444",
        "0.66643 0.222143 0.333215",
    ),
    (
        "color-mix(in hsl, lch(50 none 20), blue)",
        "0.629126",
        "0.483163",
    ),
];

const OTHERS: [Departure; 2] = [
    // The third digit after the point: 144.5 is 144.49998 here.
    (
        "hsl(from hsl(400 40% 50%) h s l)",
        "rgb(179, 145, 77)",
        "rgb(179, 144, 77)",
    ),
    // A math function that holds only a channel is a number in swb, also if the channel is `none`.
    (
        "rgb(from rgb(none 2 3) calc(r) g b)",
        "| color(srgb none 0.00784314 0.0117647)",
        "| color(srgb 0 0.00784314 0.0117647)",
    ),
];

#[test]
fn colors_made_of_colors_match_chrome() {
    let departures = [&PERCENTAGES[..], &DIGITS, &OTHERS].concat();
    common::script_lines::compare_near(
        include_str!("data/relative-colors.html"),
        include_str!("data/relative-colors.js"),
        include_str!("data/relative-colors.txt"),
        &departures,
    );
}

#[test]
fn relative_colors_in_the_cascade_match_chrome() {
    common::script_lines::compare_near(
        include_str!("data/relative-colors-cascade.html"),
        include_str!("data/relative-colors-cascade.js"),
        include_str!("data/relative-colors-cascade.txt"),
        &[
            (
                "--reg: color-mix(in srgb, rgb(from red r g b), currentcolor)",
                "rgb(255, 0, 0)",
                "color(srgb 1 0 0)",
            ),
            // `currentcolor` of a canvas is the color of its element (Chrome does so for the name alone).
            (
                "fillStyle rgb(from currentcolor r g b)",
                "0 0 0",
                "0 0.501961 0",
            ),
            // An animated color has 8-bit channels (`animation/interpolate/color.rs`).
            (
                "rgb(from red r g b) to rgb(from blue r g b)",
                "oklab(0.58397 0.160544 0.0165139)",
                "rgb(198, 73, 109)",
            ),
            (
                "red to rgb(from blue r g b / 0.5)",
                "oklab(0.602825 0.188117 0.0633763 / 0.875)",
                "rgba(222, 59, 80, 0.875)",
            ),
            (
                "oklch(from red l c h) to oklch(from blue l c h)",
                "oklab(0.58397 0.160544 0.0165139)",
                "rgb(198, 73, 109)",
            ),
            (
                "rgb(from currentcolor r g b) to red",
                "oklab(0.546803 -0.0489854 0.112223)",
                "rgb(113, 120, 0)",
            ),
        ],
    );
}
