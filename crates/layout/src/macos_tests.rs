//! Layout with the system fonts of macOS at one and at two device pixels per
//! CSS px. The numbers are those of Chrome 159.

use swb_dom::parse_html;
use swb_text::FontContext;

use crate::test_support::{TestLayout, layout_document_with};
use crate::{FragmentRef, ListSymbolShape};

fn lay_out(html: &str, scale: f32) -> TestLayout {
    let mut fonts = FontContext::system();
    fonts.set_device_scale(scale);
    layout_document_with(parse_html(html), &mut fonts)
}

#[test]
fn controls_have_the_sizes_of_macos() {
    let html = "<!DOCTYPE html><input id=i><input id=s size=5>\
        <textarea id=t style='font-family:Arial'></textarea>\
        <select id=o><option>izbor</select>\
        <select id=n style='appearance:none'><option>izbor</select>";
    for (scale, field, short, area, select, plain) in [
        (1.0, (153.0, 21.0), 48.0, 162.0, 19.0, 17.0),
        (2.0, (147.0, 21.5), 47.0, 155.5, 19.0, 17.0),
    ] {
        let l = lay_out(html, scale);
        let size = |id: &str| (l.rect(id).width, l.rect(id).height);
        assert_eq!(size("i"), field, "scale {scale}");
        assert_eq!(size("s").0, short, "scale {scale}");
        assert_eq!(size("t").0, area, "scale {scale}");
        assert_eq!(size("o"), (47.0, select), "scale {scale}");
        assert_eq!(size("n").1, plain, "scale {scale}");
    }
}

#[test]
fn line_heights_follow_the_device_scale() {
    let html = "<!DOCTYPE html><div id=a style='font:14px Times'>a</div>\
        <div id=e style='font:16px Arial'>😀</div>";
    for (scale, times, emoji) in [(1.0, 17.0, 26.0), (2.0, 16.0, 21.0)] {
        let l = lay_out(html, scale);
        assert_eq!(l.rect("a").height, times, "scale {scale}");
        assert_eq!(l.rect("e").height, emoji, "scale {scale}");
    }
}

#[test]
fn only_markers_without_content_are_symbols() {
    let html = "<!DOCTYPE html><style>.own li::marker { content: '\u{2022} ' }</style>\
        <ul><li>a</ul><ul style='list-style-type:square'><li>b</ul>\
        <ul class=own><li>c</ul><ol><li>d</ol>";
    let l = lay_out(html, 1.0);
    let mut symbols = Vec::new();
    l.tree.walk(|f, _| {
        if let FragmentRef::Text(t) = f
            && t.carets.is_empty()
        {
            symbols.push(t.symbol.map(|s| s.shape));
        }
    });
    assert_eq!(
        symbols,
        [
            Some(ListSymbolShape::Disc),
            Some(ListSymbolShape::Square),
            None,
            None
        ]
    );
}

/// Positioned boxes without offsets on a line of 400 px, without and with
/// text after or before them.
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
    let l = lay_out(html, 1.0);
    for (id, x) in [
        ("a", 200.0),
        ("b", 400.0),
        ("c", 0.0),
        ("d", 188.890_63),
        ("e", 200.0),
        ("f", 200.0),
        ("g", 250.0),
        ("h", 0.0),
        ("i", 250.0),
        ("j", 230.0),
        ("k", 200.0),
        ("l", 200.0),
        ("m", 0.0),
    ] {
        assert!((l.rect(id).x - x).abs() < 0.02, "{id}: {}", l.rect(id).x);
    }
    assert_eq!(l.rect("n").width, 0.0);
}
