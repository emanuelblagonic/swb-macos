//! The static position of absolutely positioned boxes that were inline-level
//! (M25 step 4): `text-align`, `text-indent` and floats move a box that has no
//! content before it on its line. The numbers are those that Chromium 148
//! measured in `tools/probes/static-position-align.json` (the case
//! `static-align-center-basic`: 400 px wide boxes, absolutely positioned boxes of 50 x
//! 10 px).

use crate::test_support::layout_html;

#[test]
fn text_align_moves_static_positions() {
    let html = "<!DOCTYPE html><style>body{margin:0;font:16px Times}\
        .w{width:400px;height:40px;position:relative}\
        .a{position:absolute;width:50px;height:10px}</style>\
        <div class=w style='text-align:center'><span id=a class=a></span></div>\
        <div class=w style='text-align:right'> <img id=b class=a></div>\
        <div class=w style='text-align:center'><div id=c class=a></div></div>\
        <div class=w style='text-align:center'><span id=d class=a></span>abc</div>\
        <div class=w style='text-align:center'><p>x</p><span id=e class=a></span></div>\
        <div class=w style='text-align:center'>abc<br><span id=f class=a></span></div>\
        <div class=w style='text-align:center;padding-left:20px;text-indent:30px'>\
        <span id=g class=a></span></div>\
        <div class=w><span id=h class=a></span></div>\
        <div class=w style='text-align:center'>\
        <div style='float:left;width:100px;height:36px'></div>\
        <p style='margin:0;line-height:10px'>x</p><span id=i class=a></span></div>\
        <div class=w style='text-align:center;text-indent:30px'><span id=j class=a></span><p>x</p>\
        <span id=k class=a></span></div>\
        <div class=w style='text-align:center'><span id=l class=a></span><div id=m class=a></div></div>\
        <div style='float:left;text-indent:40px' id=n><span class=a></span></div>";
    let l = layout_html(html);
    for (id, x) in [
        ("a", 200.0),
        ("b", 400.0),
        ("c", 0.0),
        ("e", 200.0),
        ("f", 200.0),
        ("g", 250.0),
        ("h", 0.0),
        ("i", 250.0),
        ("j", 230.0),
        ("k", 230.0),
        ("l", 200.0),
        ("m", 0.0),
    ] {
        assert!((l.rect(id).x - x).abs() < 0.05, "{id}: {}", l.rect(id).x);
    }
    // A box after text moves with the text: the line is `d`, then "abc".
    assert!(
        l.rect("d").x > 150.0 && l.rect("d").x < 200.0,
        "{}",
        l.rect("d").x
    );
    assert_eq!(l.rect("n").width, 0.0);
}
