//! Multi-column layout (ADR 0077) as the readers of the layout see it: the
//! geometry that scripts read, hit testing, scrolls into view, the
//! observers, painting, the selection, find in page and the caret. The
//! numbers are those of Chrome 159 (`tests/data/multi-column.json`: the
//! answer of [`GEOMETRY`] on [`PAGE`]; the pixels of a screenshot of the same
//! page). The layout itself is compared with Chrome in
//! `crates/layout/src/columns/tests.rs`.

// Test helpers outside `#[test]` functions unwrap too.
#![allow(clippy::unwrap_used)]

mod common;

use std::sync::Arc;
use std::time::Duration;

use swb_engine::{FindStep, Key, Modifiers, MouseButton, Page, Size, Url};

use common::{CASE_PAGE, OnePage, answer, differences, new_page, on_page_thread, rgb};

/// Boxes in several columns: a decorated box, a positioned one in it, an
/// absolutely positioned one in that, and a scroll container.
const PAGE: &str = "<!DOCTYPE html><style>body{margin:0;height:3000px} \
    #m{position:absolute;left:20px;top:10px;width:620px;columns:3;column-gap:20px;height:100px;column-fill:auto;column-rule:4px solid #c33} \
    #p{height:40px}#x{height:180px;background:linear-gradient(red,blue);border:6px solid green;padding:3px;border-radius:12px} \
    #q{position:relative;height:200px}#in{position:absolute;top:150px;left:5px;width:10px;height:10px;background:#ff0} \
    #s{overflow:auto;width:620px;height:100px;position:absolute;top:200px;left:20px;columns:3;column-gap:20px;column-fill:auto} \
    #s div{height:90px;background:#cde}#st{height:20px!important;position:sticky;top:5px} \
    </style><div id=m><div id=p></div><div id=x><div id=q><div id=in></div></div></div><div id=e style=\"height:20px\"></div></div> \
    <div id=s><div></div><div></div><div></div><div></div><div id=last></div></div>";

/// The geometry that scripts read, and `elementFromPoint`.
const GEOMETRY: &str = "(()=>{const out={};const r=x=>Math.round(x*100)/100;const S=q=>[q.x,q.y,q.width,q.height].map(r).join(' '); \
    for(const id of ['m','x','q','in','e','s','last']){const e=document.getElementById(id);const c=getComputedStyle(e); \
    out[id]=[[...e.getClientRects()].map(S).join(' | '),S(e.getBoundingClientRect()),[e.offsetLeft,e.offsetTop,e.offsetWidth,e.offsetHeight].join(' '),[e.clientLeft,e.clientTop,e.clientWidth,e.clientHeight].join(' '),[c.width,c.height,c.top,c.columnCount,c.columnWidth].join(' ')];} \
    const s=document.getElementById('s');out.scroll=[s.scrollWidth,s.scrollHeight].join(' '); \
    document.getElementById('last').scrollIntoView();out.into=[s.scrollLeft,s.scrollTop,scrollY].join(' ');s.scrollLeft=0;scrollTo(0,0); \
    out.hits=[[30,45],[30,60],[30,109],[225,50],[240,20],[430,50],[450,20],[450,105],[248,109],[462,15],[660,20],[100,250]].map(([x,y])=>{const e=document.elementFromPoint(x,y);return e.id||e.localName}).join(' '); \
    return out})()";

fn open(html: &str) -> Page {
    let mut page = new_page(Arc::new(OnePage::new(html)), 1, Size::new(900.0, 700.0));
    page.set_javascript(true);
    page.navigate(Url::parse(CASE_PAGE).unwrap());
    assert!(page.wait_until_loaded(Duration::from_secs(20)));
    page
}

#[test]
fn geometry_and_hits_as_in_chrome() {
    on_page_thread(|| {
        let want: serde_json::Value =
            serde_json::from_str(include_str!("data/multi-column.json")).unwrap();
        let got = answer(&mut open(PAGE), GEOMETRY);
        assert!(got == want, "{}", differences(&want, &got));
    });
}

/// A radius, a gradient and a border over three columns are those of one
/// high box; the lines between the columns; a box on top of a later piece
/// of its containing block.
#[test]
fn pixels_as_in_chrome() {
    const POINTS: &[(u32, u32, (u8, u8, u8))] = &[
        (21, 51, (255, 255, 255)),
        (22, 80, (0, 128, 0)),
        (100, 53, (0, 128, 0)),
        (100, 70, (235, 0, 19)),
        (100, 108, (185, 0, 69)),
        (222, 60, (204, 51, 51)),
        (223, 12, (204, 51, 51)),
        (234, 50, (0, 128, 0)),
        (300, 11, (176, 0, 80)),
        (300, 60, (113, 0, 142)),
        (250, 109, (255, 255, 0)),
        (421, 100, (0, 128, 0)),
        (436, 60, (204, 51, 51)),
        (448, 12, (0, 128, 0)),
        (465, 14, (255, 255, 0)),
        (465, 25, (22, 0, 233)),
        (500, 44, (0, 128, 0)),
        (448, 47, (255, 255, 255)),
        (638, 47, (255, 255, 255)),
        (500, 60, (255, 255, 255)),
    ];
    on_page_thread(|| {
        let mut page = open(PAGE);
        let pixmap = common::render_viewport(&mut page);
        for &(x, y, want) in POINTS {
            let got = rgb(&pixmap, x, y);
            let far = got.0.abs_diff(want.0).max(got.1.abs_diff(want.1));
            let far = far.max(got.2.abs_diff(want.2));
            assert!(far <= 4, "({x}, {y}): {got:?}, Chrome {want:?}");
        }
    });
}

/// The observers see one high box in its first column.
#[test]
fn observers_as_in_chrome() {
    on_page_thread(|| {
        let mut page = open(PAGE);
        let source = "new Promise(done => {
            const x = document.getElementById('x'), out = [];
            const add = text => { out.push(text); if (out.length == 2) done(out.sort().join('; ')); };
            new ResizeObserver(es => { const r = es[0].contentRect;
                add('resize ' + [Math.round(r.width), r.height, es[0].borderBoxSize[0].blockSize]);
            }).observe(x);
            new IntersectionObserver(es => { const r = es[0].boundingClientRect;
                add('intersection ' + [r.x, r.y, Math.round(r.width), r.height,
                    es[0].intersectionRatio]);
            }).observe(x);
        })";
        let got = answer(&mut page, source);
        assert_eq!(got, "intersection 20,50,193,198,1; resize 175,180,198");
    });
}

const TEXT: &str = "<!DOCTYPE html><style>body{margin:0;font:16px/20px sans-serif}\
    #m{width:320px;columns:3;column-gap:10px;height:40px;column-fill:auto;overflow:auto}\
    p{margin:0;orphans:1;widows:1}</style>\
    <div id=m><p>one1<br>one2<br>two1<br>two2<br>six1<br>six2<br>ten1<br>ten2</p></div>";

#[test]
fn a_selection_over_two_columns() {
    on_page_thread(|| {
        let mut page = open(TEXT);
        // From the second line of the first column to the first line of the
        // second one.
        page.mouse_down(1.0, 30.0, MouseButton::Primary, Modifiers::NONE, 1);
        page.mouse_move(200.0, 10.0);
        page.mouse_up(200.0, 10.0, MouseButton::Primary);
        assert_eq!(page.selected_text(), "one2\ntwo1");
        // Its pixels: only those two lines have the highlight.
        let pixmap = common::render_viewport(&mut page);
        let marked = |x0: u32, y0: u32| {
            (x0..x0 + 30)
                .flat_map(|x| (y0 + 2..y0 + 18).map(move |y| (x, y)))
                .any(|(x, y)| rgb(&pixmap, x, y) == (51, 103, 209))
        };
        assert_eq!(
            [marked(0, 0), marked(0, 20), marked(110, 0), marked(110, 20)],
            [false, true, true, false]
        );
        // A double click in the second column takes the word there.
        page.mouse_down(115.0, 30.0, MouseButton::Primary, Modifiers::NONE, 2);
        page.mouse_up(115.0, 30.0, MouseButton::Primary);
        assert_eq!(page.selected_text(), "two2");
    });
}

#[test]
fn find_scrolls_to_a_column() {
    on_page_thread(|| {
        let mut page = open(TEXT);
        assert_eq!(page.find("ten2", FindStep::Here).count, 1);
        let scroller = page.query_selector_all("#m").unwrap()[0];
        let offset = page.element_scroll(scroller).unwrap().offset;
        // The fourth column starts at 330 px.
        assert!(offset.x > 30.0 && offset.y == 0.0, "{offset:?}");
    });
}

/// Lines side by side in two columns are two lines for the arrow keys.
#[test]
fn the_caret_goes_to_the_line_in_the_next_column() {
    on_page_thread(|| {
        let mut page = open(
            "<!DOCTYPE html><style>body{margin:0;font:16px/20px sans-serif}\
            #m{width:320px;columns:3;column-gap:10px;height:20px;column-fill:auto}\
            p{margin:0;orphans:1;widows:1}</style>\
            <div id=m><p contenteditable>one<br>two<br>six</p></div>",
        );
        page.mouse_down(1.0, 10.0, MouseButton::Primary, Modifiers::NONE, 1);
        page.mouse_up(1.0, 10.0, MouseButton::Primary);
        page.key_down(&Key::ArrowDown, Modifiers::NONE);
        page.key_down(&Key::Character("X".into()), Modifiers::NONE);
        let text = answer(&mut page, "document.querySelector('p').innerText");
        assert_eq!(text, "one\nXtwo\nsix");
        let at = answer(
            &mut page,
            "[...document.querySelector('p').getClientRects()].length",
        );
        assert_eq!(at, 3);
    });
}

/// A change of a style that keeps the layout follows in every piece, and
/// changes in columns lay out again.
#[test]
fn style_changes_in_columns() {
    on_page_thread(|| {
        let mut page = open(PAGE);
        let _ = common::render_viewport(&mut page);
        let script = "document.getElementById('x').style.background = '#0ff';
            document.getElementById('m').style.columnRuleColor = '#00f'; 1";
        answer(&mut page, script);
        let pixmap = common::render_viewport(&mut page);
        for (x, y) in [(100, 80), (300, 60), (500, 25)] {
            assert_eq!(rgb(&pixmap, x, y), (0, 255, 255), "({x}, {y})");
        }
        assert_eq!(rgb(&pixmap, 222, 60), (0, 0, 255));
        let script = "document.getElementById('m').style.columnCount = 'auto';
            document.getElementById('x').getClientRects().length";
        assert_eq!(answer(&mut page, script), 1);
    });
}

/// Absolutely positioned boxes in each other, each in all three columns:
/// every piece is in the tree, in its column.
#[test]
fn nested_positioned_boxes_as_in_chrome() {
    on_page_thread(|| {
        let mut page = open(
            "<!DOCTYPE html><style>body{margin:0;height:600px}\
            #m{position:absolute;left:20px;top:10px;width:620px;columns:3;column-gap:20px;\
            height:100px;column-fill:auto} #q{position:relative;height:280px}\
            #a{position:absolute;top:60px;left:10px;width:100px;height:180px}\
            #b{position:absolute;top:20px;left:20px;width:30px;height:140px}\
            #c{position:absolute;top:100px;left:8px;width:10px;height:10px}</style>\
            <div id=m><div id=q><div id=a><div id=b><div id=c></div></div></div></div></div>",
        );
        let source = "['a', 'b', 'c'].map(id => [...document.getElementById(id)
            .getClientRects()].map(q => [q.x, q.y, q.width, q.height]
            .map(x => Math.round(x * 100) / 100).join(' ')).join(' | ')).join('; ')";
        assert_eq!(
            answer(&mut page, source),
            "30 70 100 40 | 243.33 10 100 100 | 456.67 10 100 40; \
             50 90 30 20 | 263.33 10 30 100 | 476.67 10 30 20; 271.33 90 10 10"
        );
        let source = "[[60, 100], [260, 20], [270, 20], [300, 20], [480, 20], [495, 20],
            [270, 50], [480, 30], [475, 50]]
            .map(([x, y]) => document.elementFromPoint(x, y).id).join(' ')";
        assert_eq!(answer(&mut page, source), "b a b a b b b a q");
    });
}
