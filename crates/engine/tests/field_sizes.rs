//! The sizes of number, date, time and color fields (ADR 0195). A test program of its own:
//! the format of dates is set once for all pages.
#![cfg(target_os = "macos")]

mod common;

use std::fmt::Write as _;
use std::sync::Arc;
use std::time::Duration;

use common::{OnePage, node, on_page_thread};
use swb_engine::{DateFormat, FontContext, Page, PageConfig, Size};

/// A loaded page with `html`, at 2 device pixels per CSS pixel and with the fonts of the system.
fn open(html: &str) -> Page {
    let config = PageConfig {
        fetcher: Arc::new(OnePage::new(html)),
        notify: Arc::new(|| {}),
        network_threads: 1,
        scripts_allowed: false,
    };
    let viewport = Size::new(800.0, 1200.0);
    let mut page = Page::new(config, FontContext::system(), viewport, 2.0);
    page.navigate(common::CASE_PAGE.parse().expect("a URL"));
    assert!(page.wait_until_loaded(Duration::from_secs(20)));
    page
}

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
        let mut page = open(&html);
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

/// Characters of another font than the first one do not make a text field or a select higher
/// (measured in Chrome 159); with `field-sizing: content` they do for the field.
#[test]
fn characters_of_other_fonts() {
    on_page_thread(|| {
        let mut page = open(
            "<!DOCTYPE html><style>input, select { display: block; font: 16px Arial; \
             box-sizing: border-box; padding: 2px 3px; border: 1px solid }</style>\
             <input id=a value=x><input id=b value='\u{e44}\u{e17}\u{e22}'><input id=c value='\u{1f600}'>\
             <input id=d placeholder='\u{e44}\u{e17}\u{e22}'>\
             <input id=e value='\u{e44}\u{e17}\u{e22}' style='field-sizing: content'>\
             <select id=f><option>\u{e44}\u{e17}\u{e22}</select>\
             <select id=g style='appearance: none'><option>\u{1f600}</select>",
        );
        let heights = [24.5, 24.5, 24.5, 24.5, 28.0, 26.0, 24.0];
        for (id, expected) in ["a", "b", "c", "d", "e", "f", "g"].into_iter().zip(heights) {
            let node = node(&page, id);
            let height = page.element_box(node).expect("a box").height;
            assert!((height - expected).abs() < 0.1, "{id}: {height}");
        }
    });
}

/// The heights of fields and selects with a line height, in Chrome 159 at 2 device pixels per
/// CSS pixel. A select takes it only with `appearance: none`.
#[test]
fn line_heights_of_fields_and_selects() {
    const ROWS: [(&str, f32, f32, f32); 6] = [
        ("normal", 24.5, 26.0, 24.0),
        ("8px", 24.5, 26.0, 14.0),
        ("1", 24.5, 26.0, 22.0),
        ("1.01", 24.5, 26.0, 22.2),
        ("17px", 23.0, 26.0, 23.0),
        ("40px", 46.0, 26.0, 46.0),
    ];
    on_page_thread(|| {
        let mut html = "<!DOCTYPE html><style>input, select { display: block; font: 16px Arial; \
             box-sizing: border-box; padding: 2px 3px; border: 1px solid }</style>"
            .to_owned();
        for (row, (line, ..)) in ROWS.iter().enumerate() {
            write!(
                html,
                "<input id=i{row} value=a style='line-height:{line}'>\
                 <select id=s{row} style='line-height:{line}'><option>a</select>\
                 <select id=n{row} style='line-height:{line};appearance:none'><option>a</select>"
            )
            .expect("a string");
        }
        let mut page = open(&html);
        for (row, (line, input, select, none)) in ROWS.into_iter().enumerate() {
            for (kind, expected) in [("i", input), ("s", select), ("n", none)] {
                let node = node(&page, &format!("{kind}{row}"));
                let height = page.element_box(node).expect("a box").height;
                assert!((height - expected).abs() < 0.1, "{kind} {line}: {height}");
            }
        }
    });
}
