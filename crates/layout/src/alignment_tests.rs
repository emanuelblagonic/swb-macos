//! Alignment, percentage heights and baselines in flex and grid containers, size keywords
//! and aspect ratios compared with Chrome 159: the cases of `alignment_cases.txt` and
//! `size_cases.txt`, measured with `getBoundingClientRect()`.

use swb_dom::{Document, NodeId, local_name};

use crate::geom::Rect;
use crate::test_support::layout_html;

/// The elements below `node`, without `br`, in document order.
fn elements_below(doc: &Document, node: NodeId, out: &mut Vec<NodeId>) {
    for child in doc.children(node) {
        if let Some(element) = doc.element(child) {
            if element.name.local != local_name!("br") {
                out.push(child);
            }
            elements_below(doc, child, out);
        }
    }
}

/// Lays out the case `markup` on a page with the style sheet `css` and gives the
/// rectangles of its elements, from the corner of the box around the case.
fn rects(css: &str, markup: &str) -> Vec<Rect> {
    let l = layout_html(&format!(
        "<!DOCTYPE html><style>html{{width:1280px}}{css}</style><body><div class=w id=w>{markup}</div>"
    ));
    let corner = l.rect("w").origin();
    let mut elements = Vec::new();
    elements_below(&l.doc, l.node("w"), &mut elements);
    let boxes = l.tree.element_boxes();
    elements
        .iter()
        .map(|e| boxes.get(e).copied().unwrap_or_default())
        .map(|r| Rect::new(r.x - corner.x, r.y - corner.y, r.width, r.height))
        .collect()
}

#[test]
fn aligned_boxes_are_where_chrome_puts_them() {
    compare(include_str!("alignment_cases.txt"), 700);
}

#[test]
fn boxes_with_keywords_and_ratios_are_as_large_as_in_chrome() {
    compare(include_str!("size_cases.txt"), 1600);
}

/// Compares the cases of a file, at least `least`, with the layout.
fn compare(cases: &str, least: usize) {
    let mut css = "";
    let mut count = 0;
    let mut wrong = Vec::new();
    for line in cases.lines().filter(|line| !line.starts_with('#')) {
        if let Some(sheet) = line.strip_prefix('@') {
            css = sheet;
            continue;
        }
        let (markup, values) = line.split_once('\t').expect("a case has values");
        let expected: Vec<Vec<f32>> = values
            .split(' ')
            .map(|r| r.split(',').map(|v| v.parse().expect("a number")).collect())
            .collect();
        let actual = rects(css, markup);
        // The values are rounded to a quarter of a px.
        let equal = actual.len() == expected.len()
            && actual.iter().zip(&expected).all(|(a, e)| {
                [a.x, a.y, a.width, a.height]
                    .iter()
                    .zip(e)
                    .all(|(a, e)| (a - e).abs() <= 0.2)
            });
        count += 1;
        if !equal {
            wrong.push(format!("{markup}\n  Chrome {values}\n  swb {actual:?}"));
        }
    }
    assert!(count >= least, "{count} cases");
    assert!(
        wrong.is_empty(),
        "{} of {count} cases differ:\n{}",
        wrong.len(),
        wrong[..wrong.len().min(8)].join("\n")
    );
}
