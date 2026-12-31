//! The colors of gradients (ADR 0206) against Chrome 159 at 24 points of each box: the direction toward
//! corners, the color spaces of `in <color space>`, and stops that are not legacy colors.

mod common;

use std::sync::Arc;
use std::time::Duration;

use common::{CASE_PAGE, OnePage, new_page, on_page_thread, rgb, settle};
use swb_engine::Size;

/// The largest difference of a channel: Chrome dithers.
const TOLERANCE: u8 = 3;

/// The points of a box that may differ: Chrome has a hue for white and grays in `lch` and
/// `oklch`, where CSS Color 4 section 12.2 takes the hue of the other color.
const GRAY_HUES: [&str; 5] = [
    "linear-gradient(90deg in lch, #1a7f37, #ffd54f80 60%, white)",
    "linear-gradient(90deg in oklch, #1a7f37, #ffd54f80 60%, white)",
    "linear-gradient(90deg in oklch, white, blue)",
    "linear-gradient(90deg in oklch, gray, red)",
    "linear-gradient(90deg in lch, black, red)",
];

#[test]
fn colors_match_chrome() {
    on_page_thread(|| {
        let chrome = include_str!("data/gradient-spaces.txt");
        let count = chrome.lines().count() as u32;
        let source = Arc::new(OnePage::new(include_str!("data/gradient-spaces.html")));
        let mut page = new_page(source, 1, Size::new(128.0, 48.0 * count as f32));
        page.navigate(CASE_PAGE.parse().unwrap());
        assert!(page.wait_until_loaded(Duration::from_secs(20)));
        settle(&mut page);
        let shot = page.screenshot(true).unwrap();
        let mut wrong = Vec::new();
        for (row, line) in chrome.lines().enumerate() {
            let (css, colors) = line.split_once(" = ").unwrap();
            let mut off = Vec::new();
            for (i, want) in colors.split(' ').enumerate() {
                let (x, y) = (3 + 17 * (i as u32 % 8), 7 + 17 * (i as u32 / 8));
                let got: [u8; 3] = rgb(&shot, x, 48 * row as u32 + y).into();
                let want = u32::from_str_radix(want, 16).unwrap().to_be_bytes();
                let mut channels = got.iter().zip(&want[1..]);
                if channels.any(|(got, want)| got.abs_diff(*want) > TOLERANCE) {
                    off.push(format!("({x}, {y}) {got:02x?}"));
                }
            }
            if !off.is_empty() && !GRAY_HUES.contains(&css) {
                wrong.push(format!("{css}: {}", off.join(" ")));
            }
        }
        assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    });
}
