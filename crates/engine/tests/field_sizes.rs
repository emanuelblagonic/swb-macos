//! The sizes of number, date, time and color fields (ADR 0195). A test program of its own:
//! the format of dates is set once for all pages.
#![cfg(target_os = "macos")]

mod common;

use std::fmt::Write as _;
use std::sync::Arc;
use std::time::Duration;

use common::{OnePage, node, on_page_thread};
use swb_engine::{DateFormat, FontContext, Page, PageConfig, Size};

/// The sizes in Chrome 159 at 2 device pixels per CSS pixel, with the fonts of macOS. They do
/// not depend on the value, but on how the system writes dates: `01.01.2026.` there.
#[test]
fn the_sizes_of_the_fields() {
    const TYPES: [(&str, &str); 7] = [
        ("date", "2026-01-01"),
        ("time", "09:05"),
        ("datetime-local", "2026-01-01T09:05"),
        ("month", "2026-09"),
        ("week", "2026-W05"),
        ("number", "5"),
        ("color", "#ff8800"),
    ];
    const FONTS: [(&str, [(f32, f32); 7]); 3] = [
        (
            "",
            [
                (132.83, 21.5),
                (77.5, 24.0),
                (193.33, 21.5),
                (154.83, 21.5),
                (146.83, 21.5),
                (147.0, 21.5),
                (50.0, 27.0),
            ],
        ),
        (
            "20px Arial",
            [
                (174.0, 28.5),
                (94.5, 31.0),
                (239.5, 28.5),
                (203.5, 28.5),
                (189.5, 28.5),
                (216.0, 28.5),
                (50.0, 27.0),
            ],
        ),
        (
            "16px Times",
            [
                (132.0, 24.5),
                (76.3, 26.8),
                (180.5, 24.5),
                (149.5, 24.5),
                (141.5, 24.5),
                (168.0, 24.5),
                (50.0, 27.0),
            ],
        ),
    ];
    let format = DateFormat::from_patterns("dd.MM.yyyy.", "HH:mm").expect("a format");
    swb_engine::set_date_format(format);
    on_page_thread(|| {
        let mut html = "<!DOCTYPE html><style>input{display:block}</style>".to_owned();
        for (row, (font, _)) in FONTS.iter().enumerate() {
            for (ty, value) in TYPES {
                write!(
                    html,
                    "<input id={ty}{row} type={ty} value='{value}' style='font:{font}'>\
                     <input id=empty-{ty}{row} type={ty} style='font:{font}'>"
                )
                .expect("a string takes everything");
            }
        }
        let config = PageConfig {
            fetcher: Arc::new(OnePage::new(&html)),
            notify: Arc::new(|| {}),
            network_threads: 1,
            scripts_allowed: false,
        };
        let viewport = Size::new(800.0, 1200.0);
        let mut page = Page::new(config, FontContext::system(), viewport, 2.0);
        page.navigate(common::CASE_PAGE.parse().expect("a URL"));
        assert!(page.wait_until_loaded(Duration::from_secs(20)));
        let mut wrong = Vec::new();
        for (row, (font, sizes)) in FONTS.iter().enumerate() {
            for ((ty, _), (width, height)) in TYPES.iter().zip(sizes) {
                for id in [format!("{ty}{row}"), format!("empty-{ty}{row}")] {
                    let element = node(&page, &id);
                    let rect = page.element_box(element).expect("a box");
                    if (rect.width - width).abs() > 0.6 || (rect.height - height).abs() > 0.6 {
                        wrong.push(format!(
                            "{id} {font}: {} x {}, Chrome {width} x {height}",
                            rect.width, rect.height
                        ));
                    }
                }
            }
        }
        assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    });
}
