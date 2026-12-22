//! Find in page.

mod common;

use std::sync::Arc;
use std::time::Duration;

use common::{OnePage, new_page, on_page_thread};
use swb_engine::{FindStep, Found, Page, Size};

fn open(html: &'static str) -> Page {
    let mut page = new_page(Arc::new(OnePage::new(html)), 1, Size::new(400.0, 300.0));
    page.navigate(common::CASE_PAGE.parse().expect("a URL"));
    assert!(page.wait_until_loaded(Duration::from_secs(20)));
    page
}

fn find(page: &mut Page, text: &str, step: FindStep) -> (usize, usize) {
    let Found { count, current } = page.find(text, step);
    (current, count)
}

#[test]
fn matches_ignore_case_accents_and_inline_elements() {
    on_page_thread(|| {
        let mut page = open(
            "<!doctype html><title>needle</title><p>A Nee<b>dle</b>, \u{10d}e\n  \u{161}alj.</p>\
             <p>nee</p><p>dle nee<br>dle</p><p style='display:none'>needle</p>\
             <p style='visibility:hidden'>needle</p>",
        );
        assert_eq!(find(&mut page, "needle", FindStep::Here), (1, 1));
        assert_eq!(page.selected_text(), "Needle");
        assert_eq!(find(&mut page, "Ce SALJ", FindStep::Here), (1, 1));
        assert_eq!(page.selected_text(), "\u{10d}e \u{161}alj");
        assert_eq!(find(&mut page, "absent", FindStep::Next), (0, 0));
        assert_eq!(page.selected_text(), "");
        assert_eq!(find(&mut page, "", FindStep::Here), (0, 0));
    });
}

#[test]
fn steps_go_round_and_scroll_the_match_into_view() {
    on_page_thread(|| {
        let mut page = open(
            "<!doctype html><p>ab one</p><div style='height:2000px'></div><p>ab two</p>\
             <div style='height:100px;overflow:auto'><div style='height:900px'></div><p>ab three</p></div>",
        );
        assert_eq!(find(&mut page, "ab", FindStep::Here), (1, 3));
        assert_eq!(page.scroll_position().y, 0.0);
        assert_eq!(find(&mut page, "ab t", FindStep::Here), (1, 2));
        assert!(page.scroll_position().y > 1700.0);
        assert_eq!(
            find(&mut page, "ab", FindStep::Here),
            (2, 3),
            "stays at its place"
        );
        assert_eq!(find(&mut page, "ab", FindStep::Next), (3, 3));
        let scroller = page.query_selector_all("div").expect("divs")[1];
        assert!(page.element_scroll(scroller).expect("a scroller").offset.y > 700.0);
        assert_eq!(find(&mut page, "ab", FindStep::Next), (1, 3));
        assert!(page.scroll_position().y < 20.0);
        assert_eq!(find(&mut page, "ab", FindStep::Previous), (3, 3));
    });
}
