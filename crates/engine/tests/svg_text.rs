//! The places of the characters of SVG text (ADR 0217), as scripts see them in Chrome 159
//! with the fonts of the tests (`data/svg_text/`).

mod common;

use common::script_lines::compare_within;

const PAGE: &str = include_str!("data/svg_text/page.html");

/// Lengths in CSS px: Chrome rounds places to 1/64 px and sizes to hundredths.
const PLACES: f64 = 0.1;
/// On curves: Chrome measures the distance along a curve less exactly, and is up to
/// 0.27 px off on an arc with a radius of 100 px.
const ON_PATHS: f64 = 0.3;

macro_rules! data {
    ($name:literal) => {
        (
            include_str!(concat!("data/svg_text/", $name, ".js")),
            include_str!(concat!("data/svg_text/", $name, ".txt")),
        )
    };
}

#[test]
fn lists_lengths_and_anchors() {
    let (script, chrome) = data!("lists");
    // Chrome answers for a text that is not drawn as if it were.
    compare_within(PAGE, script, chrome, ON_PATHS, &["in defs"]);
}

#[test]
fn text_on_paths() {
    let (script, chrome) = data!("paths");
    // The text after a path without a length is farther on in Chrome.
    let known = [
        "zero length",
        "zero length / textPath 0",
        "empty path",
        "no ref",
        "no href",
    ];
    compare_within(PAGE, script, chrome, ON_PATHS, &known);
}

#[test]
fn baselines_and_directions() {
    let (script, chrome) = data!("baselines");
    let known = [
        // No text from right to left.
        "rtl punctuation",
        "hebrew",
        "hebrew rtl",
        "hebrew mixed",
        "hebrew x",
        "bidi override",
        // No vertical text.
        "vertical",
        "vertical tb",
        "vertical upright",
        "vertical middle",
    ];
    compare_within(PAGE, script, chrome, PLACES, &known);
}

#[test]
fn combinations_of_attributes() {
    let (script, chrome) = data!("combinations");
    let known = [
        // The end of a turned and stretched character.
        "length and rotate",
        // A path that does not exist: the text after it is farther on in Chrome.
        "no ref other text",
        "no ref one",
        "no ref first",
    ];
    compare_within(PAGE, script, chrome, ON_PATHS, &known);
}

#[test]
fn baselines_in_baselines() {
    let (script, chrome) = data!("nested_baselines");
    compare_within(PAGE, script, chrome, PLACES, &[]);
}

#[test]
fn ligatures_and_white_space() {
    let (script, chrome) = data!("ligatures");
    let known = [
        // Properties that swb does not have.
        "baseline-source auto",
        "baseline-source inherit",
        "text-orientation inherit",
        "text-orientation mixed",
        "writing-mode inherit",
        "writing-mode tb",
        "writing-mode vertical-rl",
        "vertical-align 5",
        "vertical-align 90",
    ];
    compare_within(PAGE, script, chrome, ON_PATHS, &known);
}

#[test]
fn boxes_of_characters() {
    let (script, chrome) = data!("extents");
    let known = ["hebrew", "hebrew dx", "rotate length", "path hidden"];
    compare_within(PAGE, script, chrome, ON_PATHS, &known);
}

#[test]
fn the_space_attribute() {
    let (script, chrome) = data!("space");
    compare_within(PAGE, script, chrome, PLACES, &[]);
}

#[test]
fn turned_characters() {
    let (script, chrome) = data!("turned");
    compare_within(PAGE, script, chrome, ON_PATHS, &[]);
}
