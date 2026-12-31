//! Tests of the limits, the layout units and what the fragments keep for
//! painting. The geometry is compared with Chromium 148 in
//! `crates/engine/tests/multi_column.rs`.

use super::{ColumnSizes, FRAGMENT_BUDGET, MAX_COLUMNS, STEP_BUDGET, Units};
use crate::fragment::{BoxContent, BoxFragment, Fragment, FragmentRef};
use crate::geom::Rect;
use crate::test_support::{TestLayout, layout_html};

const STYLE: &str = "<!DOCTYPE html><style>body{margin:0;font:16px/20px sans-serif}\
    p{margin:0}h1{column-span:all}</style><body>";

fn page(body: &str) -> TestLayout {
    layout_html(&format!("{STYLE}{body}"))
}

/// The number of fragments of the page.
fn fragments(l: &TestLayout) -> usize {
    let mut count = 0;
    l.tree.walk(|_, _| count += 1);
    count
}

/// The fragments of the element with `id`, in tree order.
fn boxes<'a>(l: &'a TestLayout, id: &str) -> Vec<&'a BoxFragment> {
    let node = l.node(id);
    let mut out = Vec::new();
    l.tree.walk(|f, _| {
        if let FragmentRef::Box(b) = f
            && b.node == Some(node)
            && b.pseudo.is_none()
        {
            out.push(b);
        }
    });
    out
}

fn nest(style: &str, depth: usize, inner: &str) -> String {
    format!("<div style='{style}'>").repeat(depth) + inner + &"</div>".repeat(depth)
}

#[test]
fn layout_units_round_to_a_64th_of_a_device_px() {
    let units = Units::at(1.25);
    assert_eq!(units.one(), 1.0 / 80.0);
    assert_eq!(units.device_px(), 0.8);
    assert_eq!(units.floor(1.024), 1.0125);
    assert_eq!(units.round(1.024), 1.025);
    assert_eq!(units.ceil(1.024), 1.025);
    // A rounding error does not move a value to the next unit.
    assert_eq!(units.floor(1.024_999_9), 1.025);
    assert_eq!(units.ceil(1.025_000_1), 1.025);
}

#[test]
fn column_sizes_are_bounded() {
    let mut style = swb_style::ComputedStyle::initial().as_ref().clone();
    style.column_count = Some(u32::MAX);
    for available in [0.0, 100.0, 1e30, f32::INFINITY, f32::NAN] {
        assert_eq!(ColumnSizes::of(&style, available, 1.0).count, MAX_COLUMNS);
        let mut style = style.clone();
        style.column_width = Some(0.0);
        let sizes = ColumnSizes::of(&style, available, 1.0);
        assert!((1..=MAX_COLUMNS).contains(&sizes.count));
    }
}

/// The fragments that a page gets are those of the same page without
/// columns and at most [`FRAGMENT_BUDGET`] more, times the levels of
/// containers.
#[test]
fn the_number_of_fragments_is_bounded() {
    let items = "<p>a</p>".repeat(2000);
    let deep = nest("", 200, &items);
    let tall = "<div style='height:100000px'></div>";
    let cells = format!("<tr><td>{tall}{}", "<td>b".repeat(300));
    let bodies = [
        format!("<div style='columns:3;height:1px'>{deep}</div>"),
        // Empty pieces of cells, table columns, inline boxes around a block.
        format!(
            "<div style='columns:3;height:1px'><table>{}{cells}</table></div>",
            "<col>".repeat(100)
        ),
        format!(
            "<div style='columns:3;height:1px'>{}{tall}{}</div>",
            "<span>".repeat(200),
            "</span>".repeat(200)
        ),
        // Boxes without height around content that overflows them.
        format!(
            "<div style='columns:3;height:1px'>{}</div>",
            nest("height:0", 200, tall)
        ),
        // Positioned boxes that go on in the columns around their containing
        // blocks.
        format!(
            "<div style='columns:3;height:1px'>{}</div>",
            "<div style='position:relative;height:2px'>\
             <i style='position:absolute;top:-9999px;height:99999px'></i></div>"
                .repeat(300)
        ),
    ];
    for (index, body) in bodies.iter().enumerate() {
        let count = fragments(&page(body));
        let plain = fragments(&page(&body.replace("columns:3", "")));
        assert!(
            count <= plain + FRAGMENT_BUDGET + MAX_COLUMNS,
            "page {index}: {count} fragments, {plain} without columns"
        );
    }
}

/// Small pages with much work in the columns: the measuring walks end at
/// [`STEP_BUDGET`], and the usual pages stay far below it.
#[test]
fn the_steps_are_bounded() {
    let words = "<span>word </span>".repeat(4000);
    let references = "<li style='break-inside:avoid-column'>A reference with <a>a link</a> \
        and some more text that fills two lines or so.</li>"
        .repeat(1000);
    let columns = |depth: usize, inner: &str| nest("columns:2", depth, inner);
    let steps = |body: &str| page(body).column_budget.used().1;
    assert_eq!(steps(&columns(4, &words)), STEP_BUDGET);
    assert_eq!(steps(&columns(100, &"<p>a</p>".repeat(2000))), STEP_BUDGET);
    let list = steps(&format!("<ol style='columns:15em'>{references}</ol>"));
    assert!(list > 0 && list < STEP_BUDGET / 200, "{list}");
    // Spanners in deep boxes copy the boxes around them.
    let spanners = nest("", 200, &"<h1>s</h1><p>a</p>".repeat(2000));
    let l = page(&format!("<div style='columns:3'>{spanners}</div>"));
    assert_eq!(l.column_budget.used().1, STEP_BUDGET);
    assert!(fragments(&l) < 200_000, "{}", fragments(&l));
}

/// A row of columns whose first columns are lower than the box that must go
/// in: it stays in the first column that is not lower than the next one.
#[test]
fn a_box_does_not_go_through_all_columns() {
    let l = page(
        "<div style='columns:2;height:40px;column-fill:auto'><div style='height:30px'></div>\
         <div style='columns:2'><p>x</p><img id=g style='display:block' width=20 height=60></div>\
         </div>",
    );
    assert!(l.rect("g").x < 800.0, "{:?}", l.rect("g"));
}

#[test]
fn pieces_keep_their_place_in_the_box() {
    let l = page(
        "<div id=m style='columns:2;column-gap:20px;width:220px;height:50px;column-fill:auto;\
         column-rule:4px solid'><div id=b style='border:5px solid;padding:3px;height:64px'></div>\
         </div>",
    );
    let pieces = boxes(&l, "b");
    let [first, second] = pieces.as_slice() else {
        panic!("{} pieces", pieces.len());
    };
    let (a, z) = (first.slice().unwrap(), second.slice().unwrap());
    assert_eq!((a.index, z.index, a.pieces.len()), (0, 1, 2));
    assert_eq!((a.offset(), z.offset(), a.total()), (0.0, 50.0, 80.0));
    assert_eq!((first.border.top, first.border.bottom), (5.0, 0.0));
    assert_eq!((second.border.top, second.border.bottom), (0.0, 5.0));
    let whole = z.whole_box(second);
    assert_eq!((whole.border.top, whole.border.bottom), (5.0, 5.0));
    assert_eq!(whole.border_rect.height, 80.0);
    assert_eq!(whole.border_rect.y, second.border_rect.y - 50.0);
    assert_eq!(z.pieces[1].origin.x, 120.0);
    let container = boxes(&l, "m");
    let rules = container[0].column_rules();
    assert_eq!(rules, [Rect::new(108.0, 0.0, 4.0, 50.0)]);
}

/// The pieces of a positioned box are in the pieces of its containing block at
/// their place, also below its end, so that paint draws them above it.
#[test]
fn pieces_of_a_positioned_box_are_in_its_containing_block() {
    let l = page(
        "<div style='columns:3;width:300px;column-gap:0;height:50px;column-fill:auto'>\
         <div id=b style='position:relative;height:70px'>\
         <i id=a style='position:absolute;top:40px;width:5px;height:80px'></i></div></div>",
    );
    let places: Vec<_> = boxes(&l, "b")
        .iter()
        .map(|piece| {
            let children = piece.children.iter().filter_map(|child| match child {
                Fragment::Box(b) => Some(b.border_rect),
                Fragment::Text(_) => None,
            });
            children.collect::<Vec<_>>()
        })
        .collect();
    let first = vec![Rect::new(0.0, 40.0, 5.0, 10.0)];
    let rest = vec![
        Rect::new(0.0, 0.0, 5.0, 50.0),
        Rect::new(100.0, 0.0, 5.0, 20.0),
    ];
    assert_eq!(places, [first, rest]);
}

/// A box is measured once before the cuts and laid out once after them, also
/// in columns in each other: the work does not double with each level.
#[test]
fn positioned_boxes_in_nested_columns_are_bounded() {
    let steps = |depth: usize| {
        let open = "<div style='columns:2'><div style='position:relative'>\
                    <div style='position:absolute'>";
        let body = open.repeat(depth) + "<p>text</p>" + &"</div></div></div>".repeat(depth);
        page(&body).column_budget.used().1
    };
    let (few, many) = (steps(8), steps(32));
    assert!(many <= few * 8, "{few} steps, then {many}");
}

/// The collapsed borders of a table in two columns: each column has the
/// parts at its rows, and the border at the break is in both.
#[test]
fn collapsed_borders_are_cut_with_the_rows() {
    let rows = "<tr style='break-inside:avoid'><td style='height:20px;padding:0;border:2px solid'>"
        .repeat(4);
    let l = page(&format!(
        "<div style='columns:2;width:220px;height:50px;column-fill:auto'>\
         <table id=t style='border-collapse:collapse'>{rows}</table></div>"
    ));
    let edges: Vec<(usize, usize)> = boxes(&l, "t")
        .iter()
        .map(|piece| {
            let BoxContent::Table(paint) = &piece.content else {
                panic!("a table");
            };
            let edges = paint.collapsed.as_ref().expect("collapsed borders");
            for edge in edges {
                assert!(edge.rect.y >= 0.0 && edge.rect.bottom() <= 50.0, "{edge:?}");
            }
            let vertical = edges.iter().filter(|e| e.vertical).count();
            (vertical, edges.len() - vertical)
        })
        .collect();
    assert_eq!(edges.len(), 2, "{edges:?}");
    for (vertical, horizontal) in edges {
        assert!(vertical >= 2, "{vertical} vertical borders");
        assert_eq!(horizontal, 3);
    }
}

/// A float keeps its top margin in the next column, and one below another in
/// the strip stays below it. A formatting context of its own does not see the
/// floats before it.
#[test]
fn floats_keep_their_top_margin_and_their_order_in_the_next_column() {
    let float = |id: &str, style: &str| {
        format!(
            "<svg id={id} style='float:left;width:30px;height:50px;margin:6px 0 12px;{style}'></svg>"
        )
    };
    let l = page(&format!(
        "<div style='columns:4;width:400px;height:100px;column-fill:auto;column-gap:0'>\
         <div style='height:60px'></div>{}{}\
         <div style='display:flow-root;margin-left:50px'>{}</div></div>",
        float("a", ""),
        float("b", "clear:left"),
        float("c", "height:10px")
    ));
    let place = |id: &str| {
        let rect = l.rect(id);
        (rect.x, rect.y)
    };
    assert_eq!(place("a"), (100.0, 6.0));
    assert_eq!(place("b"), (200.0, 6.0));
    assert_eq!(place("c"), (50.0, 66.0));
}

/// The space below the items of a stretched flex container is cut with it.
#[test]
fn a_stretched_flex_container_fills_the_column() {
    let l = page(
        "<div style='columns:2;width:200px;height:100px;column-fill:auto;column-gap:0'>\
         <div style='display:flex'><div id=a style='display:flex;padding:1px 0'>x</div>\
         <div style='height:150px'></div></div></div>",
    );
    let heights: Vec<f32> = boxes(&l, "a")
        .iter()
        .map(|b| b.border_rect.height)
        .collect();
    assert_eq!(heights, [100.0, 50.0]);
}
