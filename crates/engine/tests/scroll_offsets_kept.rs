//! The scroll offset of an element that does not scroll for a while: hidden with `display: none`
//! or shown with `overflow: visible`, it comes back with the scroll container (Chrome 159).

#![allow(clippy::unwrap_used)] // Test code.

mod common;

use common::script_lines::compare;

#[test]
fn offsets_come_back_with_the_scroll_container() {
    compare(
        include_str!("data/scroll-offsets-kept.html"),
        include_str!("data/scroll-offsets-kept.js"),
        include_str!("data/scroll-offsets-kept.txt"),
        &[],
    );
}
