//! Multi-column layout compared with Chrome 159: the cases of `cases.txt`,
//! measured with `getClientRects()`.

use std::fmt::Write as _;

use crate::NoScroll;
use crate::fragment::FragmentRef;
use crate::geom::{Point, Rect};
use crate::test_support::{TestLayout, layout_html};

const CASES: &str = include_str!("cases.txt");

const STYLE: &str = "<!DOCTYPE html><style>body{margin:0;font:16px/20px sans-serif}\
    i{display:inline-block;width:10px;height:20px;vertical-align:top}</style><body>";

/// The cases in which swb departs from Chrome, with the reason.
const DEPARTURES: &[(&str, &str)] = &[
    (
        "inline-split",
        "only the height of an inline box: the test fonts are not those of Chrome",
    ),
    ("abs-in-inline", "as `inline-split`"),
    (
        "cell-strut",
        "an empty cell is as long as its row, also when `break-inside: avoid` makes the row longer",
    ),
    (
        "abs-beyond",
        "a box goes on in the next column only within its containing block",
    ),
    ("abs-tall-lines", "as `abs-beyond`"),
    ("abs-static-moves", "as `abs-beyond`"),
    (
        "abs-static-end",
        "a static position at the end of a column stays there",
    ),
    (
        "span-relative-parent",
        "the insets do not reach a row of columns before a spanner",
    ),
    (
        "span-inline-parent",
        "an inline box around blocks has no empty pieces at its ends",
    ),
    (
        "float-in-lines",
        "the lines keep the place for a float that moved to the next column",
    ),
    (
        "transform-rotate",
        "each piece turns about its own origin, as Chrome paints it (its `getClientRects` differ)",
    ),
    ("transform-scale", "as `transform-rotate`"),
];

/// The rectangles of the element with `id` as painted, in tree order.
fn rects(l: &TestLayout, id: &str) -> Vec<Rect> {
    let node = l.node(id);
    let mut out = Vec::new();
    l.tree
        .walk_painted(&NoScroll, Point::default(), |f, rect, matrix| {
            if let FragmentRef::Box(b) = f
                && b.node == Some(node)
                && b.pseudo.is_none()
            {
                out.push(matrix.map_rect(&rect));
            }
        });
    out
}

fn text(rects: &[Rect]) -> String {
    let mut out = String::new();
    for r in rects {
        let sep = if out.is_empty() { "" } else { " | " };
        let _ = write!(
            out,
            "{sep}{:.2} {:.2} {:.2} {:.2}",
            r.x, r.y, r.width, r.height
        );
    }
    out
}

/// True if the rectangles are those of `expected`, within the rounding of
/// Chrome's layout units.
fn matches(rects: &[Rect], expected: &str) -> bool {
    let values: Vec<f32> = expected
        .split([' ', '|'])
        .filter(|s| !s.is_empty())
        .map(|s| s.parse().expect("a number"))
        .collect();
    let own: Vec<f32> = rects
        .iter()
        .flat_map(|r| [r.x, r.y, r.width, r.height])
        .collect();
    values.len() == own.len() && values.iter().zip(&own).all(|(a, b)| (a - b).abs() < 0.06)
}

/// The differences of the case `body` from the lines `expected`.
fn differences(body: &str, expected: &[&str]) -> String {
    let l = layout_html(&format!("{STYLE}{body}"));
    let mut out = String::new();
    for line in expected {
        let (id, value) = line.trim().split_once(": ").unwrap_or((line.trim(), ""));
        let id = id.trim_end_matches(':');
        if id == "=scroll" {
            continue;
        }
        let own = rects(&l, id);
        if !matches(&own, value) {
            let _ = writeln!(out, "    {id}: {}\n      Chrome {value}", text(&own));
        }
    }
    out
}

#[test]
fn cases_as_in_chrome_159() {
    let filter = std::env::var("MULTICOL_CASE").unwrap_or_default();
    let mut failed = String::new();
    let (mut count, mut bad) = (0, 0);
    for case in CASES.split("\n## ").skip(1) {
        let mut lines = case.lines();
        let (Some(name), Some(body)) = (lines.next(), lines.next()) else {
            panic!("a case without a page");
        };
        if !name.contains(&filter) {
            continue;
        }
        count += 1;
        let expected: Vec<&str> = lines.collect();
        let differences = differences(body, &expected);
        let known = DEPARTURES.iter().any(|(n, _)| *n == name);
        if known && differences.is_empty() {
            let _ = writeln!(failed, "{name}: is as in Chrome now");
        } else if !known && !differences.is_empty() {
            bad += 1;
            let _ = writeln!(failed, "{name}: {body}\n{differences}");
        }
    }
    assert!(failed.is_empty(), "{bad} of {count} cases:\n{failed}");
}

#[test]
fn hostile_columns_end() {
    // The number of fragments is bounded, whatever the page is.
    let items = "<p>a</p>".repeat(2000);
    let deep = "<div>".repeat(200) + &items + &"</div>".repeat(200);
    let l = layout_html(&format!(
        "{STYLE}<div style='columns:3;height:1px'>{deep}</div>"
    ));
    let mut count = 0;
    l.tree.walk(|_, _| count += 1);
    assert!(count < 300_000, "{count} fragments");
    // Balanced columns in balanced columns: the steps are bounded.
    let nested = "<div style='columns:2'>".repeat(20) + &items + &"</div>".repeat(20);
    let l = layout_html(&format!("{STYLE}{nested}"));
    assert!(l.tree.root.is_some());
    // Sizes at the limits.
    for style in [
        "column-width:0;column-gap:0",
        "column-count:1000000",
        "column-count:1000000000;column-gap:1e30px",
        "columns:3;height:0",
        "columns:3;max-height:0",
        "columns:3;column-gap:1e30px;height:1e30px",
        "columns:3;width:0",
        "columns:3;orphans:1000000000;widows:1000000000;height:30px",
        "columns:2;padding:1e30px",
    ] {
        let l = layout_html(&format!(
            "{STYLE}<div style='{style}'>a<br>b<br>c<p style='margin:-1e30px'>d</p>\
             <p style='margin:1e30px;height:1e30px;break-inside:avoid'>e</p>\
             <div style='column-span:all;margin:-1e30px'>f</div>\
             <table style='border-collapse:collapse'><tr><td rowspan=65000 style='border:1px solid'>g\
             <tr><td>h</table></div>"
        ));
        l.tree.walk(|_, _| {});
    }
}

/// Small pages with much work in the columns: a page must not block the
/// browser. Before the limits, pages like these took from 10 s to over a minute.
#[test]
fn work_in_columns_is_bounded() {
    let columns = |depth: usize, inner: &str| {
        "<div style='columns:2'>".repeat(depth) + inner + &"</div>".repeat(depth)
    };
    let rows = "<tr><td style='border:1px solid'>a</td></tr>".repeat(5000);
    let spanners = "<h1 style='column-span:all'>s</h1><p>a</p>".repeat(2000);
    let pages = [
        columns(5, &"word ".repeat(50_000)),
        columns(100, &"x ".repeat(2000)),
        columns(4, &"<span>word </span>".repeat(50_000)),
        format!(
            "<div style='column-count:10000;height:1px;column-gap:0'>\
             <table style='border-collapse:collapse'>{rows}</table></div>"
        ),
        format!(
            "<div style='columns:3'>{}{spanners}{}</div>",
            "<div>".repeat(200),
            "</div>".repeat(200)
        ),
    ];
    for (index, page) in pages.iter().enumerate() {
        let start = std::time::Instant::now();
        let l = layout_html(&format!("{STYLE}{page}"));
        assert!(l.tree.root.is_some());
        let time = start.elapsed();
        println!("page {index}: {time:?}");
        assert!(time.as_secs() < 10, "page {index}: {time:?}");
    }
}

/// The time of a layout in a multi-column container and in a plain block.
fn times(inner: &str, style: &str) -> (std::time::Duration, std::time::Duration) {
    let time = |style: &str| {
        let html = format!("{STYLE}<div style='width:900px;{style}'>{inner}</div>");
        let start = std::time::Instant::now();
        let l = layout_html(&html);
        assert!(l.tree.root.is_some());
        start.elapsed()
    };
    (time(style), time(""))
}

#[test]
#[ignore = "prints times"]
fn time_of_columns() {
    let item = "<li style='break-inside:avoid-column'>A reference with <a>a link</a> \
        and some more text that fills two lines or so. <cite>Title</cite> 2004.</li>";
    let references = format!("<ol>{}</ol>", item.repeat(5000));
    println!("references {:?}", times(&references, "columns:3 200px"));
    let text = format!("<p>{}</p>", "word ".repeat(50_000));
    println!("one paragraph {:?}", times(&text, "columns:3 200px"));
    println!(
        "1px columns {:?}",
        times(&text, "columns:3 200px;height:1px")
    );
    let nested = "<div style='columns:2'>".repeat(12) + &references + &"</div>".repeat(12);
    println!("nested {:?}", times(&nested, "columns:2"));
    let deep = "<div>".repeat(200) + &references + &"</div>".repeat(200);
    println!("deep {:?}", times(&deep, "columns:3;height:20px"));
    let avoid = "<div style='break-after:avoid;break-inside:avoid'>x</div>".repeat(5000);
    println!("chains {:?}", times(&avoid, "columns:3"));
    let forced = "<div style='break-after:column'>x</div>".repeat(5000);
    println!("forced {:?}", times(&forced, "columns:3"));
    let spans = "<div style='column-span:all'>x</div><p>y</p>".repeat(2500);
    println!("spanners {:?}", times(&spans, "columns:3"));
    let floats = "<div style='float:left;width:20px'>x</div>".repeat(5000);
    println!("floats {:?}", times(&floats, "columns:3"));
}
