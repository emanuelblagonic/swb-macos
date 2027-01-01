//! Pages of small drawings in cells, compared with Chrome at points of each cell.

#![allow(clippy::unwrap_used)] // Test code.

use std::sync::Arc;
use std::time::Duration;

use swb_engine::Size;

use super::{CASE_PAGE, OnePage, new_page_at_scale, on_page_thread, rgb, settle};

/// The largest difference of a channel. At the faint end of a blur one step of its 8-bit linear
/// color is that large in sRGB.
const TOLERANCE: u8 = 6;

/// The size of a cell in px of the picture, which has the scale 2, and the cells in a row.
const CELL: (usize, usize) = (248, 188);
const COLUMNS: usize = 8;

/// Compares the colors at the points of each cell of a page with those of Chrome. The points lie
/// where the color changes slowly, so that the edges of shapes do not count.
pub(crate) fn compare_points(html: &'static str, chrome: &'static str) {
    on_page_thread(move || {
        let rows = chrome.lines().count().div_ceil(COLUMNS);
        let size = Size::new((COLUMNS * CELL.0 / 2) as f32, (rows * CELL.1 / 2) as f32);
        let mut page = new_page_at_scale(Arc::new(OnePage::with_data_urls(html)), 1, size, 2.0);
        page.navigate(CASE_PAGE.parse().unwrap());
        assert!(page.wait_until_loaded(Duration::from_secs(20)));
        settle(&mut page);
        let shot = page.screenshot(false).unwrap();
        let mut wrong = Vec::new();
        for (cell, line) in chrome.lines().enumerate() {
            let (name, points) = line.split_once(" = ").unwrap();
            let (left, top) = (cell % COLUMNS * CELL.0, cell / COLUMNS * CELL.1);
            for point in points.split(' ') {
                let [x, y, color] = point.split(',').collect::<Vec<_>>()[..] else {
                    panic!("{point}");
                };
                let (x, y) = (x.parse::<usize>().unwrap(), y.parse::<usize>().unwrap());
                let got: [u8; 3] = rgb(&shot, (left + x) as u32, (top + y) as u32).into();
                let want = u32::from_str_radix(color, 16).unwrap().to_be_bytes();
                let mut channels = got.iter().zip(&want[1..]);
                if channels.any(|(got, want)| got.abs_diff(*want) > TOLERANCE) {
                    wrong.push(format!("{name} at {x},{y}: {got:02x?}, Chrome {color}"));
                }
            }
        }
        assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    });
}
