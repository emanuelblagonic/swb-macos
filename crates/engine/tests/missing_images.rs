//! Images without a picture, image buttons and the attribute `align` (ADR 0224). The boxes come
//! from Chrome 159.

#![allow(clippy::unwrap_used)] // Test code.

use std::sync::Arc;
use std::time::Duration;

use swb_engine::Size;

mod common;
use common::script_lines::compare_within;
use common::{CASE_PAGE, OnePage, new_page, on_page_thread, render_viewport, rgb, value};

/// The page in standards mode. `Arial` is Liberation Sans here, which has the same widths.
const PAGE: &str = "<!DOCTYPE html><html lang=\"en\"><meta charset=\"utf-8\">\
    <style>body{margin:0;font:16px/20px Arial}#r{position:relative}</style><div id=\"r\"></div>";

/// The same in quirks mode.
const QUIRKS: &str = "<html lang=\"en\"><meta charset=\"utf-8\">\
    <style>body{margin:0;font:16px/20px Arial}#r{position:relative}</style><div id=\"r\"></div>";

/// Widths of text differ by rounded advance widths, and the middle of a line by the x height.
const TOLERANCE: f64 = 0.08;

#[test]
fn boxes_of_missing_images_are_as_in_chrome() {
    compare_within(
        PAGE,
        include_str!("data/missing-images.js"),
        include_str!("data/missing-images.txt"),
        TOLERANCE,
        &[],
    );
}

#[test]
fn boxes_of_missing_images_in_quirks_mode_are_as_in_chrome() {
    compare_within(
        QUIRKS,
        include_str!("data/missing-images.js"),
        include_str!("data/missing-images-quirks.txt"),
        TOLERANCE,
        // A percentage as the only length: Chrome takes it of the window for the height.
        &[
            "noalt pct",
            "empty pct",
            "space pct",
            "alt pct",
            "long pct",
            "title pct",
            "titlealt pct",
        ],
    );
}

#[test]
fn missing_images_in_other_boxes_are_as_in_chrome() {
    compare_within(
        PAGE,
        include_str!("data/missing-images-in-boxes.js"),
        include_str!("data/missing-images-in-boxes.txt"),
        TOLERANCE,
        // Baselines of boxes with `contain: size`, and an icon beside text without a size.
        &[
            "alt attr csize",
            "alt attr csizea",
            "alt attr fs0",
            "title attr csizea",
        ],
    );
}

#[test]
fn styles_and_changes_of_missing_images_are_as_in_chrome() {
    compare_within(
        PAGE,
        include_str!("data/missing-images-styles.js"),
        include_str!("data/missing-images-styles.txt"),
        TOLERANCE,
        // Right-to-left text, a failed `object`, the indent of an icon alone, a baseline, a font
        // for Chinese, and what Chrome only updates at the next change.
        &[
            "alt rtl",
            "noalt rtl",
            "alt object",
            "noalt object",
            "noalt ti",
            "noalt css bs",
            "text 漢字",
            "alt empty",
            "title alone",
            "broken again sync",
        ],
    );
}

#[test]
fn image_buttons_are_as_in_chrome() {
    compare_within(
        PAGE,
        include_str!("data/image-buttons.js"),
        include_str!("data/image-buttons.txt"),
        TOLERANCE,
        // `display: inline`, the second `load` event of each picture, the old picture while a
        // URL that fails at once "loads", and the width of a text field.
        &[
            "broken inline",
            "broken inline w",
            "events",
            "sync",
            "events 3",
            "text",
            "detached src first",
        ],
    );
}

#[test]
fn the_attribute_align_is_as_in_chrome() {
    compare_within(
        PAGE,
        include_str!("data/image-align.js"),
        include_str!("data/image-align.txt"),
        TOLERANCE,
        &[],
    );
}

/// The colors of the icon (the icon is a picture of this project, not that of Chrome).
const SKY: (u8, u8, u8) = (0xdc, 0xe9, 0xfa);
const HILLS: (u8, u8, u8) = (0x4f, 0x9d, 0x5b);

/// The icon, the frame, the outline, and the line of a link in the text. A script then changes
/// the color of the texts: the check mode compares the frame with a page laid out again.
#[test]
fn icons_frames_and_lines_are_drawn() {
    on_page_thread(|| {
        swb_engine::set_restyle_check(true);
        let html = "<!DOCTYPE html><style>body{margin:0;font:20px/40px monospace}\
            div{height:40px}a{color:#00f}.r{color:#f00;background:#ff0}</style>\
            <div><a href=x><img id=a src='x-none:1' alt=MMM></a></div>\
            <div><img id=b src='x-none:1' width=100 height=40></div>\
            <div><img id=c width=100 height=40></div>\
            <div><svg width=100 height=40 style='display:block'><image href='x-none:1' \
                width=80 height=32 /></svg></div>\
            <div><a href=x><img src='x-none:1' alt=MMM style='display:inline-block'></a></div>";
        let mut page = new_page(Arc::new(OnePage::new(html)), 1, Size::new(200.0, 200.0));
        page.set_javascript(true);
        page.navigate(CASE_PAGE.parse().unwrap());
        assert!(page.wait_until_loaded(Duration::from_secs(20)));
        let picture = render_viewport(&mut page);
        let has = |picture, x0, x1, y0, y1, color| {
            (y0..y1).any(|y| (x0..x1).all(|x| rgb(picture, x, y) == color))
        };
        let (blue, white) = ((0, 0, 255), (255, 255, 255));
        // The sky and the hills of the icon at the start of the line, before the text.
        assert_eq!(rgb(&picture, 12, 4), SKY);
        assert_eq!(rgb(&picture, 11, 11), HILLS);
        // The line of the link goes through under the text, but not in an inline block.
        assert!(has(&picture, 18, 50, 20, 40, blue));
        assert!(!has(&picture, 18, 50, 180, 200, blue));
        // The frame of 1 px with the icon 2 px inside, and the outline without an icon.
        let gray = (0xc0, 0xc0, 0xc0);
        assert_eq!(rgb(&picture, 0, 60), gray);
        assert_eq!(rgb(&picture, 99, 60), gray);
        assert_eq!(rgb(&picture, 14, 46), SKY);
        assert_eq!(rgb(&picture, 0, 100), gray);
        assert_eq!(rgb(&picture, 50, 80), gray);
        assert_eq!(rgb(&picture, 14, 86), white);
        // The icon in the middle of the image of the SVG, in the size of its height.
        assert_eq!(rgb(&picture, 48, 130), SKY);
        assert_eq!(rgb(&picture, 46, 142), HILLS);
        assert_eq!(rgb(&picture, 10, 130), white);

        value(
            &mut page,
            "for (const i of ['a', 'b', 'c']) document.getElementById(i).className = 'r'; 1",
        );
        let picture = render_viewport(&mut page);
        let yellow = (255, 255, 0);
        assert_eq!(rgb(&picture, 0, 1), yellow);
        assert_eq!(rgb(&picture, 60, 60), yellow);
        assert_eq!(rgb(&picture, 60, 100), yellow);
        assert!((18..50).any(|x| (12..30).any(|y| rgb(&picture, x, y) == (255, 0, 0))));
    });
}
