//! The rule lookup files a rule under the rarest class of its subject
//! (`Stylist::add_author_sheet`). The cascade result must not change: of
//! the matching rules, the one with the highest specificity and then the
//! last one wins, whichever class holds the rule, also in quirks mode (classes
//! match ASCII case-insensitively) and for sheets added later.

use std::fmt::Write as _;

use swb_css::MediaEnvironment;
use swb_dom::NodeId;
use swb_style::compute_styles;
use swb_style::{ElementStates, LengthPercentage, LengthPercentageOrAuto, Stylist};
use url::Url;

fn px(v: f32) -> LengthPercentageOrAuto {
    LengthPercentageOrAuto::LengthPercentage(LengthPercentage::Px(v))
}

/// The computed `left` of the elements `a` to `e` of a page with 300 rules
/// that name the class `dir` and one more class.
fn lefts(doctype: &str, extra: Option<&str>, rules: usize) -> Vec<LengthPercentageOrAuto> {
    let mut css = String::new();
    for i in 0..rules {
        write!(css, ".Dir.x{i}{{left:{i}px}}").expect("string write");
    }
    // Later rules of equal specificity win, whatever bucket they are in.
    css.push_str(".x7.dir{left:1000px}.dir.x8{left:2000px}");
    css.push_str(".x9.dir.x10{left:3000px}.x10{left:4000px}");
    let html = format!(
        "{doctype}<body><div id=a class='dir x7'></div><div id=b class='DIR x8'></div>\
         <div id=c class='dir x9 x10'></div><div id=d class='x299 dir'></div>\
         <div id=e class='x5'></div>"
    );
    let (doc, _) = swb_dom::parse_html_bytes(html.as_bytes(), Some("utf-8"));
    let url = Url::parse("https://example.com/").expect("url");
    let mut stylist = Stylist::new(doc.quirks_mode);
    stylist.add_author_sheet(&swb_css::parse_stylesheet(&css), &url);
    if let Some(extra) = extra {
        stylist.add_author_sheet(&swb_css::parse_stylesheet(extra), &url);
    }
    let env = MediaEnvironment {
        viewport_width: 800.0,
        viewport_height: 600.0,
        ..MediaEnvironment::default()
    };
    let styles = compute_styles(&doc, &stylist, &env, &ElementStates::default(), &url);
    ["a", "b", "c", "d", "e"]
        .iter()
        .map(|id| {
            let node = doc
                .find_element(NodeId::DOCUMENT, |e| e.id() == Some(id))
                .expect("element exists");
            styles.get(node).expect("style").left.clone()
        })
        .collect()
}

const AUTO: LengthPercentageOrAuto = LengthPercentageOrAuto::Auto;

#[test]
fn the_cascade_does_not_depend_on_the_bucket() {
    // Standards mode: `.Dir` does not match `class=dir`.
    let found = lefts("<!DOCTYPE html>", None, 300);
    assert_eq!(found, [px(1000.0), AUTO, px(3000.0), AUTO, AUTO]);
}

#[test]
fn quirks_mode_matches_classes_without_case() {
    let found = lefts("", None, 300);
    assert_eq!(found, [px(1000.0), px(2000.0), px(3000.0), px(299.0), AUTO]);
}

#[test]
fn rules_of_a_later_sheet_find_the_same_elements() {
    let extra = ".dir.x299{left:5px}.x5.dir{left:6px}";
    let found = lefts("<!DOCTYPE html>", Some(extra), 300);
    assert_eq!(found, [px(1000.0), AUTO, px(3000.0), px(5.0), AUTO]);
    let found = lefts("", Some(extra), 300);
    assert_eq!(found, [px(1000.0), px(2000.0), px(3000.0), px(5.0), AUTO]);
}

#[test]
fn a_small_sheet_gives_the_same_result() {
    // Under 16 rules, the first class keeps them.
    let found = lefts("", None, 10);
    assert_eq!(found, [px(1000.0), px(2000.0), px(3000.0), AUTO, AUTO]);
}

/// The page of the problem: the class `dir` on every element and in every
/// selector (20,000 rules, 2,000 elements). Without the rarest-class bucket,
/// each element tries all 20,000 rules. This test checks the result only (and prints the
/// time): a wall-clock bound passes without the bucket too (1.27 s without it), so the
/// guard of the lookup is the unit test `a_class_of_all_selectors_does_not_hold_all_rules`
/// in `stylist.rs`, which counts the rules of each bucket.
#[test]
fn a_class_on_every_element_and_rule_gives_the_right_styles() {
    let mut css = String::new();
    for i in 0..20_000 {
        write!(css, ".dir.x{i}{{left:{i}px}}").expect("string write");
    }
    let mut html = String::from("<!DOCTYPE html><body>");
    for i in 0..2_000 {
        write!(html, "<div class='dir x{i}'></div>").expect("string write");
    }
    let (doc, _) = swb_dom::parse_html_bytes(html.as_bytes(), Some("utf-8"));
    let url = Url::parse("https://example.com/").expect("url");
    let mut stylist = Stylist::new(doc.quirks_mode);
    stylist.add_author_sheet(&swb_css::parse_stylesheet(&css), &url);
    let env = MediaEnvironment::default();
    let start = std::time::Instant::now();
    let styles = compute_styles(&doc, &stylist, &env, &ElementStates::default(), &url);
    let time = start.elapsed();
    eprintln!("20,000 rules under one class, 2,000 elements: {time:?}");
    let last = doc
        .descendants(NodeId::DOCUMENT)
        .filter(|&n| doc.element(n).is_some_and(|e| e.has_class("x1999")))
        .last()
        .expect("element");
    assert_eq!(styles.get(last).expect("style").left, px(1999.0));
}
