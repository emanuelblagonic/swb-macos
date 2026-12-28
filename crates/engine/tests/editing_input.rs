//! Pastes, compositions and the caret area of editable content (M27 step 6,
//! ADR 0073 sections 11 and 12), in pages that the probe files cannot cover:
//! what hostile markup in a paste does, the underline of a composition in a
//! text control, and the end of a composition. The values that Chromium 148
//! gave for the events and the text are in `crates/automation/tests/
//! editing_input.rs`.

// Test helpers outside `#[test]` functions unwrap too.
#![allow(clippy::unwrap_used)]

use std::sync::Arc;
use std::time::Duration;

use serde_json::Value;
use swb_engine::{CompositionStep, Evaluation, JsonForm, Key, Modifiers, MouseButton, Page, Size};
use swb_net::NetworkFetcher;

mod common;
use common::{Site, finish_loading, new_page, on_page_thread, render_viewport, rgb, settle};

const PAGE: &str = include_str!("editing/page.html");

/// A page with JavaScript on, the helpers of the probe files and `body` (a
/// body with `id=h` replaces the host of the page).
fn open(site: &Site, body: &str) -> Page {
    let html = PAGE.replace("<div id=h contenteditable></div>", body);
    let url = site.page("page.html", &html);
    let mut page = new_page(Arc::new(NetworkFetcher::new()), 2, Size::new(800.0, 600.0));
    page.set_javascript(true);
    page.navigate(url);
    finish_loading(&mut page, Duration::from_secs(30));
    page
}

fn run(page: &mut Page, source: &str) -> Value {
    match page.evaluate(source, JsonForm::Strict) {
        Some(Evaluation::Value(text)) => serde_json::from_str(&text).unwrap_or(Value::String(text)),
        other => panic!("{source}: {other:?}"),
    }
}

fn text(page: &mut Page, source: &str) -> String {
    match run(page, source) {
        Value::String(text) => text,
        other => other.to_string(),
    }
}

/// Presses a key by name, with modifiers (`Shift+End`).
fn press(page: &mut Page, spec: &str) {
    let mut parts: Vec<&str> = spec.split('+').collect();
    let name = parts.pop().unwrap();
    let mut modifiers = Modifiers::NONE;
    for part in parts {
        match part {
            "Shift" => modifiers.shift = true,
            "Control" => modifiers.ctrl = true,
            other => panic!("{other}"),
        }
    }
    let key = match name {
        "Tab" => Key::Tab,
        "Home" => Key::Home,
        "End" => Key::End,
        "ArrowLeft" => Key::ArrowLeft,
        "ArrowRight" => Key::ArrowRight,
        character => Key::Character(character.to_owned()),
    };
    page.key_down(&key, modifiers);
    page.key_up(&key, modifiers);
}

#[test]
#[allow(clippy::too_many_lines, reason = "a table of fragments")]
fn hostile_pastes() {
    let fragments = [
        // Scripts and handlers.
        "ok<script>hit=1</script><script src='javascript:hit=1'></script>",
        "ok<svg><script>hit=1</script><script href='data:text/javascript,hit=1'/></svg>",
        "ok<img src=x onerror='hit=1' ONLOAD='hit=1'>",
        "<b onclick=hit=1 onMouseOver=hit=1 onfocus=hit=1 tabindex=0 autofocus>ok</b>",
        "<svg onload='hit=1'><g onclick='hit=1'><text>ok</text></g></svg>",
        "<math onclick='hit=1'><mi onclick='hit=1'>ok</mi></math>",
        "<details open ontoggle='hit=1'><summary>ok</summary></details>",
        "ok<video src=x onerror='hit=1' autoplay><source onerror='hit=1' src=y></video>",
        // Links that run.
        "<a href='javascript:hit=1'>ok</a>",
        "<a href=' \u{1}\tJaVa\nScr\tipt\r:hit=1'>ok</a>",
        "<a href='java&#0;script&colon;hit=1'>ok</a>",
        "<a href='&#1;&#x20;javascript&#58;hit=1'>ok</a>",
        "<a href='vb\tscript:hit=1'>ok</a>",
        "<a href='data:text/html,<script>top.hit=1</script>'>ok</a>",
        "<a href='https://a.test/' ping='https://a.test/p' name=h>ok</a>",
        "<svg><a href='javascript:hit=1'><text>ok</text></a></svg>",
        "<svg><a xlink:href='javascript:hit=1'><text>ok</text></a></svg>",
        "<math href='javascript:hit=1'><mtext href='javascript:hit=1'>ok</mtext></math>",
        "<math><maction actiontype='statusline#x' xlink:href='javascript:hit=1'>no</maction></math>ok",
        // Animations that set a link.
        "<svg><a><animate attributeName='href' values='javascript:hit=1'/><text>ok</text></a></svg>",
        "<svg><a><set attributeName='href' to='javascript:hit=1'/><text>ok</text></a></svg>",
        "<svg><a><ANIMATE ATTRIBUTENAME='xlink:href' to='javascript:hit=1'/><text>ok</text></a></svg>",
        "<svg><rect id=r /><animateTransform href='#r' attributeName='transform' onbegin='hit=1' \
         dur=1s /><animateMotion path='M0 0' onend='hit=1' dur=.01s /><text>ok</text></svg>",
        // Elements that load.
        "ok<svg><use href='data:image/svg+xml,<svg id=x onload=hit=1>#x'/><image \
         href='javascript:hit=1'/><filter id=f><feImage href='javascript:hit=1'/></filter></svg>",
        "ok<iframe srcdoc='<script>top.hit=1</script>'></iframe><iframe src='javascript:top.hit=1'>\
         </iframe>",
        "ok<object data='javascript:hit=1'></object><embed src='javascript:hit=1'><applet code=x>\
         </applet>",
        "ok<img src='javascript:hit=1'><img src='data:text/html,x'><img srcset='javascript:hit=1 1x'>\
         <img lowsrc='javascript:hit=1' dynsrc='javascript:hit=1'>",
        "ok<video poster='javascript:hit=1' src='java\nscript:hit=1'></video>",
        // The document.
        "ok<link rel=stylesheet href='data:text/css,*{display:none}'><style>*{display:none}</style>",
        "ok<meta http-equiv=refresh content='0;url=javascript:hit=1'><base href='https://a.test/'>\
         <title>x</title>",
        // Forms.
        "<form action='javascript:hit=1' id=f><button formaction='javascript:hit=1'>ok</button>\
         <input type=image formaction='javascript:hit=1' src=x><input type=password name=p></form>",
        "ok<isindex action='javascript:hit=1' type=submit><input type=checkbox form=f \
         formaction='javascript:hit=1' onclick='hit=1'><select onchange='hit=1'><option>x</select>",
        // Style sheets of an element.
        "<p style='background:url(https://a.test/x);color:red'>ok</p>",
        "<p style='background-image:u\\72l(https://a.test/x);--a:url(//a.test/);\
         behavior:url(x);-moz-binding:url(x)'>ok</p>",
        "<a href='https://a.test/' style='position:fixed;inset:0;z-index:9;opacity:0'>ok</a>",
        "<svg fill='url(https://a.test/#x)' style='filter:url(//a.test/)'><text \
         mask='u\\72l(//a.test/)'>ok</text></svg>",
        // Markup that a second parser reads as something else.
        "ok<template><img src=x onerror='hit=1'><template><script>hit=1</script></template></template>",
        "ok<div><template shadowrootmode=open><img src=x onerror='hit=1'></template></div>",
        "ok<noscript><p title='</noscript><img src=x onerror=hit=1>'></noscript>",
        "ok<math><mtext><table><mglyph><style><!--</style><img title='--&gt;&lt;img src=x \
         onerror=hit=1&gt;'></table></mtext></math>",
        "ok<svg><desc><img src=x onerror='hit=1'></desc><foreignObject><img src=x onerror='hit=1'>\
         <iframe srcdoc=x></iframe></foreignObject><title><style><img src=x onerror='hit=1'>",
        "ok<math><annotation-xml encoding='text/html'><img src=x onerror='hit=1'></annotation-xml>\
         </math>",
        "ok<!--><img src=x onerror='hit=1'>--><?x hit=1?><![CDATA[<script>hit=1</script>]]>",
        "<x-gadget is=x-gadget slot=s part=p nonce=n>ok</x-gadget><p is=x-gadget popover \
         accesskey=x>ok</p>",
        "<p is=x-para>ok</p><P IS=x-para><b is=x-para>ok</b></P>",
    ];
    assert!(fragments.len() >= 25);
    on_page_thread(move || {
        let site = Site::new("editing-hostile-paste");
        let mut page = open(&site, "<div id=h contenteditable></div>");
        run(
            &mut page,
            r"const ELEMENTS = new Set(`script style link meta base title iframe frame object embed
              applet template noscript form button select use image filter feimage animate set
              animatemotion animatetransform foreignobject desc mglyph maction annotation-xml
              isindex x-gadget`.split(/\s+/));
            const ATTRIBUTES = new Set(`srcdoc ping name form formaction action attributename is slot
              part nonce popover autofocus tabindex accesskey autoplay lowsrc dynsrc
              `.split(/\s+/));
            window.made = 0;
            customElements.define('x-gadget', class extends HTMLElement {
              constructor() { super(); window.made++; } });
            customElements.define('x-para', class extends HTMLParagraphElement {
              constructor() { super(); window.made++; } }, {extends: 'p'});
            window.faults = (root) => {
              const out = [];
              if (window.hit !== undefined) out.push('it ran');
              if (window.made) out.push('a custom element');
              for (const e of root.querySelectorAll('*')) {
                const name = e.localName.toLowerCase();
                if (ELEMENTS.has(name)) out.push(name);
                if (e.shadowRoot) out.push('shadow root');
                if (name === 'input' && e.type !== 'checkbox') out.push('input ' + e.type);
                for (const a of e.attributes) {
                  const n = a.name.toLowerCase();
                  const v = a.value.replace(/[\s\0-\x20]/g, '').toLowerCase();
                  if (/^on|^xlink/.test(n) || ATTRIBUTES.has(n)
                    || /(java|vb)script:|data:text|url\(|\\|position|-binding/.test(v))
                    out.push(name + ' ' + a.name + '=' + a.value);
                }
              }
              return out.join('; ');
            };0",
        );
        let mut failures = Vec::new();
        for html in fragments {
            run(&mut page, "put('<p>|</p>');0");
            assert!(page.paste("plain", Some(html)));
            settle(&mut page);
            let mut faults = text(&mut page, "faults(h)");
            // A gesture on everything, and the markup in a second parser.
            faults += &text(
                &mut page,
                "for (const e of h.querySelectorAll('*')) for (const t of ['click', 'mouseover', \
                 'focus', 'error', 'load', 'toggle']) e.dispatchEvent(new Event(t, \
                 {bubbles: true, cancelable: true}));\
                 for (const a of h.querySelectorAll('a:not([href])')) a.click();\
                 window.copy = document.createElement('div'); document.body.append(copy);\
                 copy.innerHTML = h.innerHTML; ''",
            );
            settle(&mut page);
            faults += &text(&mut page, "faults(copy)");
            let shown = text(&mut page, "copy.remove(); h.textContent");
            if !faults.is_empty() || !shown.contains("ok") {
                let markup = text(&mut page, "h.innerHTML");
                failures.push(format!("{html}\n  {faults}\n  {markup}"));
            }
        }
        assert!(failures.is_empty(), "pastes:\n{}", failures.join("\n"));
    });
}

/// Without scripts a copy, a cut and a paste work on the selection and the
/// text, through the clipboard of the page.
#[test]
fn the_clipboard_without_scripts() {
    on_page_thread(|| {
        let site = Site::new("editing-clipboard-plain");
        let html = "<!DOCTYPE html><div id=h contenteditable><p>ab<b>cd</b>ef</p></div>\
                    <input id=i value=xyz>";
        let url = site.page("page.html", html);
        let mut page = new_page(Arc::new(NetworkFetcher::new()), 2, Size::new(800.0, 600.0));
        page.navigate(url);
        finish_loading(&mut page, Duration::from_secs(30));
        // A press at the right of the line puts the caret at its end.
        page.mouse_down(500.0, 30.0, MouseButton::Primary, Modifiers::NONE, 1);
        page.mouse_up(500.0, 30.0, MouseButton::Primary);
        press(&mut page, "Shift+ArrowLeft");
        press(&mut page, "Shift+ArrowLeft");
        press(&mut page, "Shift+ArrowLeft");
        let copied = page.copy_selection();
        assert_eq!(copied.text, "def");
        assert_eq!(copied.html.as_deref(), Some("<b>d</b>ef"));
        // Control+X puts the text on the page's clipboard and removes it.
        page.key_down(&Key::Character("x".to_owned()), ctrl());
        assert_eq!(page.clipboard_contents().text, "def");
        // Control+V pastes the markup of the clipboard.
        press(&mut page, "Home");
        page.set_clipboard_contents(&swb_engine::ClipboardContents {
            text: "T".to_owned(),
            html: Some("<i onclick=x>I</i><script>x</script>".to_owned()),
        });
        page.key_down(&Key::Character("v".to_owned()), ctrl());
        assert_eq!(page.copy_selection().text, "");
        let markup = page.document().map(|d| {
            let host = d.get_element_by_id(swb_dom::NodeId::DOCUMENT, "h").unwrap();
            swb_dom::outer_html(d, host)
        });
        assert_eq!(
            markup.as_deref(),
            Some("<div id=\"h\" contenteditable=\"\"><p><i>I</i>ab<b>c</b></p></div>")
        );
        // In a text field it pastes the text (Tab selected the value).
        press(&mut page, "Tab");
        page.set_clipboard_contents(&swb_engine::ClipboardContents {
            text: "A\nB".to_owned(),
            html: Some("<b>x</b>".to_owned()),
        });
        page.key_down(&Key::Character("v".to_owned()), ctrl());
        let id = page
            .document()
            .and_then(|d| d.get_element_by_id(swb_dom::NodeId::DOCUMENT, "i"))
            .unwrap();
        assert_eq!(page.control_value(id).as_deref(), Some("A B"));
    });
}

fn ctrl() -> Modifiers {
    Modifiers {
        ctrl: true,
        ..Modifiers::NONE
    }
}

/// The first and last column of the underline of a composed text: the longest
/// black line of at least 20 px.
fn underline(page: &mut Page) -> Option<(u32, u32)> {
    let pixels = render_viewport(page);
    let mut longest = None;
    for y in 0..60 {
        let mut start = 0;
        for x in 0..200 {
            if rgb(&pixels, x, y) != (0, 0, 0) {
                start = x + 1;
            } else if x - start >= longest.map_or(19, |(a, b)| b - a + 1) {
                longest = Some((start, x));
            }
        }
    }
    longest
}

/// A text field shows the text that an input method composes with an
/// underline; its value changes at the end only.
#[test]
fn a_text_field_shows_a_composition() {
    on_page_thread(|| {
        let html = "<!DOCTYPE html><style>body { margin: 0 } input { display: block; margin: 0; border: 0; \
                    padding: 0; appearance: none; outline: 0; font: 20px monospace }</style><input id=a value=abcd><input id=b type=password value=x>";
        let site = Site::new("editing-field-composition");
        let url = site.page("page.html", html);
        let mut page = new_page(Arc::new(NetworkFetcher::new()), 2, Size::new(800.0, 600.0));
        page.navigate(url);
        finish_loading(&mut page, Duration::from_secs(30));
        assert_eq!(page.caret_area(), None);
        press(&mut page, "Tab");
        press(&mut page, "Home");
        press(&mut page, "ArrowRight");
        press(&mut page, "Shift+ArrowRight");
        // 12 px per character: `b` is selected.
        assert!(page.compose(&CompositionStep::Update("nih".to_owned())));
        // The caret touches its end.
        let (start, end) = underline(&mut page).expect("an underline");
        assert!(start == 12 && (47..=48).contains(&end), "{start} to {end}");
        let caret = page.caret_area().expect("a caret");
        assert!((caret.x - 48.0).abs() < 0.2, "{caret:?}");
        assert!(caret.bottom() < 30.0, "{caret:?}");

        assert!(page.compose(&CompositionStep::Cancel));
        assert_eq!(underline(&mut page), None);
        assert!(page.compose(&CompositionStep::Update("ni".to_owned())));
        assert!(page.compose(&CompositionStep::Commit("\u{4f60}".to_owned())));
        assert_eq!(underline(&mut page), None);
        press(&mut page, "Home");
        press(&mut page, "Shift+End");
        assert_eq!(page.copy_selection().text, "a\u{4f60}cd");

        // The text of a field that loses the focus stays. A password shows as
        // bullets.
        assert!(!page.is_password_focused());
        page.compose(&CompositionStep::Update("ni".to_owned()));
        assert!(page.is_composing());
        press(&mut page, "Tab");
        assert!(!page.is_composing());
        assert_eq!(underline(&mut page), None);
        assert!(page.is_password_focused());
        press(&mut page, "End");
        page.compose(&CompositionStep::Update("ab".to_owned()));
        assert_eq!(underline(&mut page).map(|u| u.0), Some(12));
        page.finish_composition();
        assert_eq!(underline(&mut page), None);
        press(&mut page, "Shift+Tab");
        press(&mut page, "End");
        press(&mut page, "Shift+Home");
        assert_eq!(page.copy_selection().text, "ni");
    });
}

/// The end of a composition by a click, by the focus and by a script: in a
/// text field the composed text goes into the value at the end, in editable
/// content it is there already, and a field that cannot be edited any more
/// takes none.
#[test]
fn a_composition_ends_with_its_text() {
    on_page_thread(|| {
        let site = Site::new("editing-composition-ends");
        let body = "<style>input,div{display:block;margin:0;border:0;padding:0;outline:0;\
                    font:20px/24px monospace;height:24px}</style><input id=a value=abcd>\
                    <input id=b type=password value=x><div id=e contenteditable>abcd</div>";
        let state = "[a.value,a.selectionStart,b.value,e.textContent].join('|')";
        let field = "a.focus();a.setSelectionRange(1,1);0";
        let host = "e.focus();getSelection().collapse(e.firstChild,1);0";
        let cases = [
            // Shown: "anihbcd"; the text goes in at the caret.
            (field, "click 500 36", "anihbcd|4|x|abcd"),
            (field, "Tab", "anihbcd|4|x|abcd"),
            (field, "a.blur();0", "anihbcd|4|x|abcd"),
            (field, "window", "anihbcd|4|x|abcd"),
            (field, "a.readOnly=true;0", "anihbcd|4|x|abcd"),
            (host, "window", "abcd|0|x|anihbcd"),
            (host, "click 500 36", "abcd|0|x|anihbcd"),
            (host, "e.blur();0", "abcd|0|x|anihbcd"),
        ];
        for (focus, act, expected) in cases {
            let mut page = open(&site, body);
            run(&mut page, focus);
            assert!(page.compose(&CompositionStep::Update("nih".to_owned())));
            assert!(page.is_composing(), "{act}");
            match act.split(' ').collect::<Vec<_>>()[..] {
                ["Tab"] => press(&mut page, "Tab"),
                ["window"] => page.set_window_focus(false),
                ["click", x, y] => {
                    let (x, y) = (x.parse().unwrap(), y.parse().unwrap());
                    page.mouse_down(x, y, MouseButton::Primary, Modifiers::NONE, 1);
                    page.mouse_up(x, y, MouseButton::Primary);
                }
                _ => {
                    run(&mut page, act);
                }
            }
            assert!(!page.is_composing(), "{act}");
            if act.starts_with("a.read") {
                // The rest of the composition does not reach the field.
                assert!(!page.compose(&CompositionStep::Update("ho".to_owned())));
                assert!(!page.compose(&CompositionStep::Commit("X".to_owned())));
            }
            page.finish_composition();
            assert_eq!(text(&mut page, state), expected, "{act}");
            // A new composition starts clean.
            run(
                &mut page,
                "a.readOnly=false;b.focus();b.setSelectionRange(1,1);0",
            );
            assert!(page.compose(&CompositionStep::Update("ho".to_owned())));
            assert!(page.compose(&CompositionStep::Commit("y".to_owned())));
            assert_eq!(text(&mut page, "b.value"), "xy", "{act}");
        }
    });
}

/// The caret for the window of an input method: in editable content, in the
/// viewport of the page.
#[test]
fn the_caret_area_follows_the_scroll_offset() {
    on_page_thread(|| {
        let html = "<!DOCTYPE html><body style='margin: 0; height: 3000px'>\
                    <div contenteditable style='font: 20px monospace'>abc</div>";
        let site = Site::new("editing-caret-area");
        let url = site.page("page.html", html);
        let mut page = new_page(Arc::new(NetworkFetcher::new()), 2, Size::new(800.0, 600.0));
        page.navigate(url);
        finish_loading(&mut page, Duration::from_secs(30));
        page.mouse_down(100.0, 10.0, MouseButton::Primary, Modifiers::NONE, 1);
        page.mouse_up(100.0, 10.0, MouseButton::Primary);
        let caret = page.caret_area().expect("a caret");
        assert!((caret.x - 36.0).abs() < 0.2, "{caret:?}");
        page.wheel_page(0.0, 10.0);
        let moved = page.caret_area().expect("a caret");
        assert!(moved.y < caret.y, "{moved:?} after {caret:?}");
    });
}
