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
