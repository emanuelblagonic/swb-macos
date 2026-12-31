//! Layout with the system fonts of macOS at one and at two device pixels per
//! CSS px. The numbers are those of Chrome 159.

use swb_dom::parse_html;
use swb_style::PseudoKind;
use swb_text::FontContext;

use crate::test_support::{TestLayout, layout_document_with};
use crate::{FragmentRef, ListSymbolShape};

fn lay_out(html: &str, scale: f32) -> TestLayout {
    layout_document_with(parse_html(html), &mut FontContext::system(), scale)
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
        ("k", 230.0),
        ("l", 200.0),
        ("m", 0.0),
    ] {
        assert!((l.rect(id).x - x).abs() < 0.02, "{id}: {}", l.rect(id).x);
    }
    assert_eq!(l.rect("n").width, 0.0);
}

/// The button of the only file field in `l` and the texts beside it, as in [`FILE_FIELDS`].
fn file_parts(l: &TestLayout) -> (Vec<f32>, Vec<(f32, f32, String)>) {
    let (mut button, mut texts) = (Vec::new(), Vec::new());
    l.tree.walk(|f, origin| match f {
        FragmentRef::Box(b) if b.pseudo == Some(PseudoKind::FileButton) => {
            let r = b.border_rect.translate(origin);
            button = vec![r.x, r.y, r.width, r.height];
        }
        FragmentRef::Text(t) if &*t.text != "Choose file" => {
            let r = t.rect.translate(origin);
            texts.push((r.x, r.width, t.text.to_string()));
        }
        _ => {}
    });
    (button, texts)
}

/// File fields in Chrome 159. A line without a space at its start has the attributes. The two
/// lines after it have, at one and at two device px per CSS px: the size of the field; the
/// place and the size of its button; the left edge and the width of each text.
const FILE_FIELDS: &str = "\
'
  253 21 / 0 0 82.7 21 / 86.7 84.48 No file chosen
  252.5 21.5 / 0 0 82.7 21.5 / 86.7 84.48 No file chosen
style=width:130px
  130 21 / 0 0 82.7 21 / 86.7 9.64 N / 96.34 13.34 … / 109.69 14.83 en
  130 21.5 / 0 0 82.7 21.5 / 86.7 9.63 N / 96.33 13.34 … / 109.66 14.83 en
style=width:88px
  88 21 / 0 0 82.7 21 / 86.7 84.48 No file chosen
  88 21.5 / 0 0 82.7 21.5 / 86.7 84.48 No file chosen
class=block
  253 36 / 0 0 82.7 21 / 0 84.48 No file chosen
  252.5 37 / 0 0 82.7 21.5 / 0 84.48 No file chosen
class=none
  253 15 / / 0 84.48 No file chosen
  252.5 15.5 / / 0 84.48 No file chosen
class=float
  253 21 / 166.3 0 82.7 21 / 0 84.48 No file chosen
  252.5 21.5 / 165.8 0 82.7 21.5 / 0 84.48 No file chosen
class=wide
  300 29 / 1 1 90.7 27 / 103.7 84.48 No file chosen
  300 29.5 / 1 1 90.7 27.5 / 103.7 84.48 No file chosen
style=field-sizing:content
  171.19 21 / 0 0 82.7 21 / 86.7 84.48 No file chosen
  171.17 21.5 / 0 0 82.7 21.5 / 86.7 84.48 No file chosen
style=letter-spacing:1px
  287 21 / 0 0 82.7 21 / 86.7 98.48 No file chosen
  286.5 21.5 / 0 0 82.7 21.5 / 86.7 98.48 No file chosen
style='font:20px Courier'
  409 29 / 0 0 116.06 29 / 120.06 168.03 No file chosen
  408.5 28.5 / 0 0 116.06 28.5 / 120.06 168.03 No file chosen
value='a very long name of a holiday photo from the summer 2025 (final).jpeg'
  253 21 / 0 0 82.7 21 / 86.7 76.33 a very long n / 163.03 13.34 … / 176.38 73.36 5 (final).jpeg
  252.5 21.5 / 0 0 82.7 21.5 / 86.7 68.91 a very long / 155.61 13.34 … / 168.95 80.77 25 (final).jpeg
value='a very long name of a holiday photo&#10;b.txt'
  253 36 / 0 0 82.7 21 / 86.7 211.17 a very long name of a holiday photo / 0 25.19 b.txt
  252.5 37 / 0 0 82.7 21.5 / 86.7 211.17 a very long name of a holiday photo / 0 25.19 b.txt";

#[test]
fn file_fields_have_a_button_and_a_text() {
    let page = "<!DOCTYPE html><style>body{margin:0} input{display:block;margin:0} \
        .block::file-selector-button{display:block} .none::file-selector-button{display:none} \
        .float::file-selector-button{float:right} .wide{padding:6px 12px;width:300px;\
        box-sizing:border-box;border:1px solid} .wide::file-selector-button{padding:6px 12px;\
        margin:-6px -12px;margin-inline-end:12px;border:0}</style>";
    let numbers = |text: &str| -> Vec<f32> {
        let words = text.split_whitespace();
        words.map(|n| n.parse().expect("a number")).collect()
    };
    let same = |a: &[f32], b: &[f32]| {
        a.len() == b.len() && a.iter().zip(b).all(|(a, b)| (a - b).abs() < 0.06)
    };
    let lines: Vec<&str> = FILE_FIELDS.trim_start_matches('\'').lines().collect();
    for case in lines.chunks(3) {
        let attrs = case[0];
        for (scale, want) in [(1.0, case[1]), (2.0, case[2])] {
            let l = lay_out(&format!("{page}<input type=file id=f {attrs}>"), scale);
            let what = format!("<input {attrs}> at scale {scale}");
            let mut want = want.split(" /").map(str::trim);
            let field = l.rect("f");
            let size = numbers(want.next().expect("a size"));
            assert!(
                same(&[field.width, field.height], &size),
                "{what}: {field:?}"
            );
            let (button, texts) = file_parts(&l);
            let place = numbers(want.next().expect("a button"));
            assert!(same(&button, &place), "{what}: {button:?}");
            assert_eq!(texts.len(), want.clone().count(), "{what}: {texts:?}");
            for ((x, width, text), want) in texts.iter().zip(want) {
                let mut words = want.splitn(3, ' ');
                let place = [words.next(), words.next()].map(|n| numbers(n.expect("a number"))[0]);
                assert!(same(&[*x, *width], &place), "{what}: {texts:?}");
                assert_eq!(Some(text.trim_end()), words.next(), "{what}");
            }
        }
    }
    // A percentage as the width does not keep the container wide.
    let field = "<div id=d style=width:min-content><input type=file id=f style=width:100%></div>";
    let l = lay_out(&format!("{page}{field}"), 1.0);
    assert_eq!(l.rect("d").width, 0.0);
}
