//! Small painting and text properties of ADR 0175: `background-blend-mode`,
//! `caret-color`, `scrollbar-color`, `paint-order`, `text-align-last` and
//! `quotes`. The numbers are Chrome 159's (headless, 800 x 600 px).

// Test helpers outside `#[test]` functions unwrap too.
#![allow(clippy::unwrap_used)]

use std::sync::Arc;
use std::time::{Duration, Instant};

use swb_engine::{Modifiers, MouseButton, Page, Size, Url};

mod common;
use common::{OnePage, finish_loading, new_page, on_page_thread, render_viewport, rgb, value};

fn load(html: &str) -> Page {
    let fetcher = Arc::new(OnePage::new(format!("<!DOCTYPE html>{html}")));
    let mut page = new_page(fetcher, 2, Size::new(800.0, 600.0));
    page.set_javascript(true);
    page.navigate(Url::parse(common::CASE_PAGE).unwrap());
    finish_loading(&mut page, Duration::from_secs(20));
    page
}

#[test]
fn background_layers_blend_as_in_chrome() {
    let solid = |c: &str| format!("linear-gradient({c}, {c})");
    let top = solid("rgb(200,100,50)");
    let green = solid("rgb(20,220,90)");
    let modes = [
        ("multiply", (47, 47, 35)),
        ("screen", (213, 173, 195)),
        ("overlay", (94, 94, 134)),
        ("darken", (60, 100, 50)),
        ("lighten", (200, 120, 180)),
        ("color-dodge", (255, 197, 224)),
        ("color-burn", (6, 0, 0)),
        ("hard-light", (170, 94, 70)),
        ("soft-light", (96, 106, 148)),
        ("difference", (140, 20, 130)),
        ("exclusion", (166, 126, 160)),
        ("hue", (169, 89, 49)),
        ("saturation", (48, 123, 198)),
        ("color", (184, 84, 34)),
        ("luminosity", (76, 136, 196)),
        ("normal", (200, 100, 50)),
    ];
    let mut cases: Vec<(String, (u8, u8, u8))> = modes
        .iter()
        .map(|(mode, color)| {
            let css = format!("background:{top} rgb(60,120,180);background-blend-mode:{mode}");
            (css, *color)
        })
        .collect();
    cases.extend([
        (
            format!(
                "background:{top},{green} rgb(60,120,180);background-blend-mode:multiply,screen"
            ),
            (59, 92, 40),
        ),
        // The list repeats.
        (
            format!(
                "background:{top},{green},{} rgb(60,120,180);background-blend-mode:multiply,screen",
                solid("rgb(200,200,90)")
            ),
            (49, 91, 25),
        ),
        // Not with what is below the box.
        (
            format!("background:{top};background-blend-mode:multiply"),
            (200, 100, 50),
        ),
        (
            format!(
                "background:{} rgba(60,120,180,.5);background-blend-mode:multiply",
                solid("rgba(200,100,50,.5)")
            ),
            (139, 129, 129),
        ),
        (
            format!(
                "background:{top} rgb(60,120,180);background-blend-mode:multiply;border-radius:20px"
            ),
            (47, 47, 35),
        ),
        // The shorthand does not reset the mode.
        (
            format!("background-blend-mode:multiply;background:{top} rgb(60,120,180)"),
            (47, 47, 35),
        ),
    ]);
    on_page_thread(move || {
        let html = cases
            .iter()
            .enumerate()
            .map(|(i, (css, _))| {
                format!(
                    "<b style='left:{}px;top:{}px;{css}'></b>",
                    i % 10 * 70,
                    i / 10 * 70
                )
            })
            .collect::<Vec<_>>()
            .concat();
        let mut page = load(&format!(
            "<style>body {{ margin: 0 }} b {{ position: absolute; width: 60px; height: 60px }}\
             </style>{html}"
        ));
        let pixels = render_viewport(&mut page);
        for (i, (css, want)) in cases.iter().enumerate() {
            let got = rgb(&pixels, i as u32 % 10 * 70 + 30, i as u32 / 10 * 70 + 30);
            let near = |a: u8, b: u8| a.abs_diff(b) <= 2;
            assert!(
                near(got.0, want.0) && near(got.1, want.1) && near(got.2, want.2),
                "{css}: {got:?}, in Chrome {want:?}"
            );
        }
    });
}

#[test]
fn the_caret_has_its_color() {
    on_page_thread(|| {
        let mut page = load(
            "<style>body { margin: 0 } input { appearance: none; outline: 0; border: 0; padding: 0; \
             font-size: 40px; color: red } </style><input id=a style='caret-color: blue'><br>\
             <input id=b>",
        );
        for (id, y, color) in [("a", 20.0, (0, 0, 255)), ("b", 70.0, (255, 0, 0))] {
            page.mouse_down(50.0, y, MouseButton::Primary, Modifiers::NONE, 1);
            page.mouse_up(50.0, y, MouseButton::Primary);
            let pixels = render_viewport(&mut page);
            let found = (0..150).any(|y| (0..3).any(|x| rgb(&pixels, x, y) == color));
            assert!(found, "{id}");
        }
    });
}

#[test]
fn the_stroke_of_text_can_paint_first() {
    on_page_thread(|| {
        let mut page = load(
            "<style>body { margin: 0; font: bold 60px Arial } b { position: absolute; top: 0; \
             -webkit-text-stroke: 8px red; color: blue }</style>\
             <b style='left: 10px'>I</b><b style='left: 110px; paint-order: stroke'>I</b>\
             <b style='left: 210px; paint-order: markers'>I</b>\
             <b style='left: 310px; paint-order: markers stroke'>I</b>",
        );
        let pixels = render_viewport(&mut page);
        // The blue pixels of a row through the stem: the stroke covers 4 px
        // on each side unless it paints first.
        let blue = |left: u32| {
            let row = left - 6..left + 30;
            row.filter(|&x| rgb(&pixels, x, 35) == (0, 0, 255)).count()
        };
        let widths = [blue(10), blue(110), blue(210), blue(310)];
        assert_eq!(widths[0], widths[2]);
        assert_eq!(widths[1], widths[3]);
        assert!(widths[1] >= widths[0] + 6, "{widths:?}");
    });
}

/// The first `x` of each `span`: a line that wraps, a line before `<br>`,
/// and the last lines.
#[test]
fn the_last_line_aligns_as_in_chrome() {
    on_page_thread(|| {
        let cases = [
            ("left", "right", "0,63,254,266"),
            ("left", "center", "0,32,127,133"),
            ("left", "start", "0,0,0,0"),
            ("right", "auto", "150,63,254,266"),
            ("right", "left", "150,0,0,0"),
            ("center", "end", "75,63,254,266"),
            ("justify", "auto", "0,0,0,0"),
            ("justify", "right", "0,63,254,266"),
        ];
        let html = cases
            .iter()
            .map(|(align, last, _)| {
                format!(
                    "<div style='text-align:{align};text-align-last:{last}'><span>one</span> \
                     aaaaaaaaaa bbbbbbbbbbbbbbbbbbbbbbbb <span>two</span> aaaaaaaaaaaaaaaaaa<br>\
                     <span>three</span><br><br><span>four</span></div>"
                )
            })
            .collect::<Vec<_>>()
            .concat();
        let mut page = load(&format!(
            "<style>body {{ margin: 0; font: 20px Arial }} div {{ width: 300px }} \
             </style>{html}"
        ));
        let got = value(
            &mut page,
            "[...document.querySelectorAll('div')].map(d => [...d.querySelectorAll('span')]\
             .map(s => Math.round(s.getBoundingClientRect().left)).join())",
        );
        let got: Vec<String> = serde_json::from_str(&got).unwrap();
        for ((align, last, want), got) in cases.iter().zip(got) {
            assert_eq!(got, *want, "{align} {last}");
        }
    });
}

/// Each element shows its text with the marks; `=` compares the width with
/// that of plain text.
#[test]
fn quotation_marks_nest_as_in_chrome() {
    on_page_thread(|| {
        let mut page = load(
            r#"<style>i, b { font: 20px Arial; font-kerning: none } .o::before { content: open-quote }
            .c::before { content: close-quote } .no::before { content: no-open-quote }
            .nc::before { content: no-close-quote }</style><body><script>
            const width = html => { const s = document.createElement('span'); s.innerHTML = html;
              document.body.append(s); const w = s.getBoundingClientRect().width; s.remove(); return w };
            const out = [];
            const T = (name, quotes, html, want) => { const a = width(`<i style='quotes:${quotes}'>${html}</i>`);
              const b = width(`<i>${want}</i>`); if (Math.abs(a - b) > .1) out.push(name + ' ' + a + ' ' + b) };
            const N = '<q>a<q>b<q>c</q></q></q>', P = '"1" "22" "333" "4444"';
            const o = '<b class=o></b>', c = '<b class=c></b>', no = '<b class=no></b>', nc = '<b class=nc></b>';
            T('nested', '"[[" "]]" "(" ")"', N, '[[a(b(c))]]');
            T('auto', 'auto', N, '\u201ca\u2018b\u2018c\u2019\u2019\u201d');
            T('none', 'none', N, 'abc');
            T('close first', P, c + o, '1');
            T('no-open', P, no + o + c + c, '333444422');
            T('no-close', P, o + o + nc + o, '1333333');
            T('own quotes', '"[" "]"', `<q>a<i style='quotes:"{{{" "}"'><q>b</q></i></q>`, '[a{{{b}]');
            // A change of an outer mark changes the inner ones.
            const host = document.createElement('div');
            host.innerHTML = `<span style='quotes:"[" "]" "((((" "))))"'><u id=u></u><i><q>x</q></i></span>`;
            document.body.append(host);
            const line = host.firstChild; const before = line.getBoundingClientRect().width;
            u.className = 'o'; const after = line.getBoundingClientRect().width;
            if (!(after > before + 20)) out.push('change ' + before + ' ' + after);
            window.finished = true;
            </script>"#,
        );
        assert_eq!(
            value(&mut page, "[out.join(), window.finished]"),
            "[\"\",true]"
        );
    });
}

/// Texts of `getComputedStyle` and of `element.style`, as in Chrome.
#[test]
fn values_as_in_chrome() {
    // Property, value, `style.p`, the computed value.
    let cases = [
        (
            "background-blend-mode",
            "multiply, screen",
            "multiply, screen",
            // One mode for each background layer.
            "multiply",
        ),
        ("background-blend-mode", "plus-lighter", "", "normal"),
        ("caret-color", "red", "red", "rgb(255, 0, 0)"),
        ("caret-color", "auto", "auto", "rgb(1, 2, 3)"),
        (
            "caret-color",
            "currentcolor",
            "currentcolor",
            "rgb(1, 2, 3)",
        ),
        (
            "scrollbar-color",
            "red blue",
            "red blue",
            "rgb(255, 0, 0) rgb(0, 0, 255)",
        ),
        ("scrollbar-color", "auto", "auto", "auto"),
        ("scrollbar-color", "red", "", "auto"),
        (
            "scrollbar-color",
            "currentColor #00f8",
            "currentcolor rgba(0, 0, 255, 0.533)",
            "rgb(1, 2, 3) rgba(0, 0, 255, 0.533)",
        ),
        (
            "scrollbar-gutter",
            "both-edges stable",
            "stable both-edges",
            "stable both-edges",
        ),
        (
            "break-inside",
            "avoid-column",
            "avoid-column",
            "avoid-column",
        ),
        ("break-inside", "avoid-region", "", "auto"),
        ("break-before", "recto", "recto", "recto"),
        ("page-break-before", "always", "always", "always"),
        ("page-break-inside", "avoid", "avoid", "avoid"),
        ("text-align-last", "justify", "justify", "justify"),
        ("text-align-last", "match-parent", "", "auto"),
        ("quotes", "'a' \"b\"", "\"a\" \"b\"", "\"a\" \"b\""),
        ("quotes", "\"a\"", "", "auto"),
        ("quotes", "none", "none", "none"),
        ("paint-order", "stroke fill", "stroke", "stroke"),
        ("paint-order", "fill stroke", "fill", "fill"),
        (
            "paint-order",
            "stroke markers fill",
            "stroke markers",
            "stroke markers",
        ),
        ("paint-order", "normal", "normal", "normal"),
        ("print-color-adjust", "exact", "exact", "exact"),
        ("-webkit-print-color-adjust", "exact", "exact", "exact"),
        (
            "text-rendering",
            "optimizeLegibility",
            "optimizelegibility",
            "optimizelegibility",
        ),
        ("font-optical-sizing", "none", "none", "none"),
        ("font-kerning", "none", "none", "none"),
        ("font-kerning", "bold", "", "auto"),
        ("orphans", "3", "3", "3"),
        ("orphans", "0", "", "2"),
        ("widows", "3", "3", "3"),
        ("forced-color-adjust", "none", "none", "none"),
    ];
    on_page_thread(move || {
        let mut page = load("<p id=p style='color: rgb(1, 2, 3)'>x</p>");
        for (property, css, declared, computed) in cases {
            let script = format!(
                "(() => {{ p.style.cssText = 'color: rgb(1, 2, 3)'; p.style.setProperty({property:?}, {css:?}); \
                 return [p.style.getPropertyValue({property:?}), \
                 getComputedStyle(p).getPropertyValue({property:?})] }})()"
            );
            let got: Vec<String> = serde_json::from_str(&value(&mut page, &script)).unwrap();
            assert_eq!(got, [declared, computed], "{property}: {css}");
        }
    });
}

/// `font-kerning` turns the kerning of the font off; `font-feature-settings`
/// wins over it, and the shorthand `font` resets it (Chrome 159).
#[test]
fn kerning_can_be_off() {
    on_page_thread(|| {
        let styles = [
            "",
            "font-kerning: normal",
            "font-kerning: none",
            "font-feature-settings: 'kern' 0",
            "font-kerning: none; font-feature-settings: 'kern'",
            "font-kerning: none; font: 40px Arial",
        ];
        let spans: Vec<String> = styles
            .iter()
            .map(|style| format!("<span style=\"font: 40px Arial; {style}\">AVAVAVAV</span><br>"))
            .collect();
        let mut page = load(&spans.concat());
        let script =
            "[...document.querySelectorAll('span')].map(s => s.getBoundingClientRect().width)";
        let widths: Vec<f64> = serde_json::from_str(&value(&mut page, script)).unwrap();
        let [kerned, normal, none, off, feature, shorthand] = widths[..] else {
            panic!("{widths:?}");
        };
        assert!(none > kerned + 10.0, "{widths:?}");
        assert_eq!(none, off);
        assert_eq!([normal, feature, shorthand], [kerned; 3]);
    });
}

/// Deep and long values end in a short time.
#[test]
fn hostile_values() {
    on_page_thread(|| {
        let modes = vec!["multiply"; 50_000].join(",");
        let layers = vec!["linear-gradient(red,blue)"; 300].join(",");
        let marks = vec!["'a' 'b'"; 50_000].join(" ");
        let quotes = "open-quote ".repeat(50_000);
        let closed = "close-quote ".repeat(50_000);
        let html = format!(
            "<style>body {{ quotes: {marks}; orphans: 2147483647; widows: 99999999999;\
             scrollbar-color: red blue; text-align-last: right; paint-order: stroke }}\
             div {{ width: 300px; height: 200px; background-blend-mode: {modes};\
             background-image: {layers} }}\
             p::before {{ content: {quotes} }} p::after {{ content: {closed} }}\
             b {{ -webkit-text-stroke: 1e30px red }}</style><div></div><p>x</p><b>x</b>"
        );
        let started = Instant::now();
        let mut page = load(&html);
        render_viewport(&mut page);
        assert!(started.elapsed() < Duration::from_secs(20));
    });
}
