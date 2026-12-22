//! What asks for a new window (`page/new_window.rs`): the target `_blank`, the
//! modifiers and the middle button of a click, and `window.open()`, in a front end
//! with tabs and in one without.

// Test helpers outside `#[test]` functions unwrap too.
#![allow(clippy::unwrap_used)]

use std::sync::Arc;
use std::time::Duration;

use swb_engine::{Modifiers, MouseButton, Page, Size};

mod common;
use common::{OnePage, center, new_page, node, on_page_thread, pump_for, value};

const PAGE: &str = "<!DOCTYPE html><style>a,button,iframe{display:block;height:20px}</style>\
<a id=plain href='/plain'>plain</a><a id=blank target=_blank href='/blank'>blank</a>\
<a id=named target=other href='/named'>named</a>\
<a id=kept href='/kept' onclick='event.preventDefault()' onauxclick='event.preventDefault()'>k</a>\
<button id=open onclick=\"window.got = [window.open('/opened'), window.open('/second')]\">o</button>\
<button id=bad onclick=\"try { window.open('http://') } catch (e) { window.got = e.name }\">b</button>\
<button id=self onclick=\"window.got = window.open('#here', '_self') === window\">s</button>\
<button id=frame onclick=\"window.got = window.open('about:blank', 'inner') === frames[0]\">f</button>\
<iframe name=inner></iframe>";

/// No window.
const NONE: [&str; 0] = [];

fn open(javascript: bool, tabs: bool) -> Page {
    let mut page = new_page(Arc::new(OnePage::new(PAGE)), 2, Size::new(800.0, 600.0));
    page.set_javascript(javascript);
    page.set_opens_windows(tabs);
    page.navigate(common::CASE_PAGE.parse().unwrap());
    assert!(page.wait_until_loaded(Duration::from_secs(20)));
    page
}

/// Clicks the element `id` and returns the paths of the windows that open, `+` for
/// one in front.
fn press(page: &mut Page, id: &str, button: MouseButton, modifiers: Modifiers) -> Vec<String> {
    let element = node(page, id);
    let (x, y) = center(page.element_box(element).unwrap());
    page.mouse_move(x, y);
    page.mouse_down(x, y, button, modifiers, 1);
    page.mouse_up(x, y, button);
    pump_for(page, Duration::from_millis(30));
    page.take_new_windows()
        .iter()
        .map(|w| format!("{}{}", w.url().path(), if w.foreground { "+" } else { "" }))
        .collect()
}

fn command() -> Modifiers {
    if cfg!(target_os = "macos") {
        Modifiers {
            meta: true,
            ..Modifiers::NONE
        }
    } else {
        Modifiers {
            ctrl: true,
            ..Modifiers::NONE
        }
    }
}

#[test]
fn links_open_windows_by_their_target_and_the_click() {
    on_page_thread(|| {
        let shift = Modifiers {
            shift: true,
            ..Modifiers::NONE
        };
        let both = Modifiers {
            shift: true,
            ..command()
        };
        for javascript in [true, false] {
            let mut page = open(javascript, true);
            let here = page.url().cloned();
            let cases = [
                ("blank", MouseButton::Primary, Modifiers::NONE, "/blank+"),
                ("named", MouseButton::Primary, Modifiers::NONE, "/named+"),
                ("plain", MouseButton::Primary, command(), "/plain"),
                ("blank", MouseButton::Primary, command(), "/blank"),
                ("plain", MouseButton::Primary, both, "/plain+"),
                ("plain", MouseButton::Primary, shift, "/plain+"),
                ("plain", MouseButton::Middle, Modifiers::NONE, "/plain"),
            ];
            for (id, button, modifiers, want) in cases {
                let got = press(&mut page, id, button, modifiers);
                assert_eq!(got, [want], "{id} {button:?} {modifiers:?} {javascript}");
            }
            assert_eq!(page.url().cloned(), here, "the page stays");
            if javascript {
                for button in [MouseButton::Primary, MouseButton::Middle] {
                    let got = press(&mut page, "kept", button, command());
                    assert_eq!(got, NONE, "the page canceled the click");
                }
            }
            let got = press(&mut page, "plain", MouseButton::Primary, Modifiers::NONE);
            assert_eq!(got, NONE);
            assert_eq!(page.url().unwrap().path(), "/plain");
        }
    });
}

#[test]
fn window_open_opens_one_window_for_a_click() {
    on_page_thread(|| {
        let mut page = open(true, true);
        let got = press(&mut page, "open", MouseButton::Primary, Modifiers::NONE);
        assert_eq!(got, ["/opened+"], "the first call used the activation up");
        assert_eq!(value(&mut page, "JSON.stringify(got)"), "\"[null,null]\"");
        let got = press(&mut page, "bad", MouseButton::Primary, Modifiers::NONE);
        assert_eq!(got, NONE);
        assert_eq!(value(&mut page, "got"), "\"SyntaxError\"");
        for id in ["self", "frame"] {
            let got = press(&mut page, id, MouseButton::Primary, Modifiers::NONE);
            assert_eq!(got, NONE, "{id}");
            assert_eq!(value(&mut page, "got"), "true", "{id}");
        }
        assert_eq!(value(&mut page, "location.hash"), "\"#here\"");
    });
}

/// Without a click a script opens nothing: neither with `window.open()` nor with
/// `click()` on a link for a new window.
#[test]
fn scripts_open_no_window_without_the_user() {
    on_page_thread(|| {
        let mut page = open(true, true);
        page.set_evaluation_activation(false);
        value(
            &mut page,
            "setTimeout(() => { open('/a'); document.getElementById('blank').click() }, 0); 1",
        );
        pump_for(&mut page, Duration::from_millis(50));
        assert_eq!(page.take_new_windows().len(), 0);
        assert_eq!(page.url().unwrap().as_str(), common::CASE_PAGE);
    });
}

/// Without tabs a link for a new window loads in the page, and `window.open()`
/// does nothing.
#[test]
fn without_tabs_the_page_navigates() {
    on_page_thread(|| {
        let mut page = open(true, false);
        assert_eq!(
            press(&mut page, "open", MouseButton::Primary, Modifiers::NONE),
            NONE
        );
        assert_eq!(page.url().unwrap().as_str(), common::CASE_PAGE);
        assert_eq!(
            press(&mut page, "plain", MouseButton::Middle, Modifiers::NONE),
            NONE
        );
        assert_eq!(page.url().unwrap().as_str(), common::CASE_PAGE);
        assert_eq!(
            press(&mut page, "blank", MouseButton::Primary, Modifiers::NONE),
            NONE
        );
        assert_eq!(page.url().unwrap().path(), "/blank");
    });
}

/// Two pages with one `localStorage` (tabs); each has its own `sessionStorage`.
#[test]
fn pages_share_local_storage() {
    on_page_thread(|| {
        let mut first = open(true, true);
        let mut second = new_page(Arc::new(OnePage::new(PAGE)), 2, Size::new(800.0, 600.0));
        second.set_javascript(true);
        second.set_local_storage(first.local_storage());
        second.navigate(common::CASE_PAGE.parse().unwrap());
        assert!(second.wait_until_loaded(Duration::from_secs(20)));
        value(
            &mut first,
            "localStorage.k = 'l'; sessionStorage.k = 's'; 1",
        );
        assert_eq!(
            value(&mut second, "localStorage.k + sessionStorage.k"),
            "\"lundefined\""
        );
    });
}

/// `document.hidden` and `visibilitychange` follow the window, also in frames.
#[test]
fn a_hidden_window_hides_its_documents() {
    on_page_thread(|| {
        let mut page = open(true, true);
        value(
            &mut page,
            "window.log = []; for (const d of [document, frames[0].document]) \
             d.addEventListener('visibilitychange', () => log.push(d.visibilityState + d.hidden)); 1",
        );
        for hidden in [true, true, false] {
            page.set_window_hidden(hidden);
        }
        assert_eq!(
            value(&mut page, "log.join()"),
            "\"hiddentrue,hiddentrue,visiblefalse,visiblefalse\""
        );
    });
}

/// One click opens one window, also when scripts go on to click links for the next
/// five seconds.
#[test]
fn a_new_window_uses_the_click_up() {
    on_page_thread(|| {
        let mut page = open(true, true);
        value(
            &mut page,
            "document.getElementById('plain').onclick = event => { event.preventDefault(); \
             const again = () => { document.getElementById('blank').click(); \
             setTimeout(again, 1) }; again() }; 1",
        );
        page.set_evaluation_activation(false);
        let got = press(&mut page, "plain", MouseButton::Primary, Modifiers::NONE);
        assert_eq!(got, ["/blank+"]);
    });
}

/// The context menu of the browser: its link opens as a click with Command does, and
/// a listener in a frame keeps the menu closed.
#[test]
fn the_context_menu_follows_the_document_under_the_pointer() {
    on_page_thread(|| {
        let mut page = open(true, true);
        let menu = |page: &mut Page, id: &str| {
            let element = node(page, id);
            let (x, y) = center(page.element_box(element).unwrap());
            page.mouse_move(x, y);
            page.mouse_down(x, y, MouseButton::Secondary, Modifiers::NONE, 1);
            page.mouse_up(x, y, MouseButton::Secondary);
            let window = page.hovered_link_window();
            (
                page.allows_context_menu(),
                window.map(|w| w.url().path().to_owned()),
            )
        };
        assert_eq!(menu(&mut page, "plain"), (true, Some("/plain".to_owned())));
        assert_eq!(menu(&mut page, "open"), (true, None));
        value(
            &mut page,
            "document.getElementById('plain').href = 'ftp://a.test/hosts'; \
             document.querySelector('iframe').id = 'inner'; \
             frames[0].document.oncontextmenu = event => event.preventDefault(); 1",
        );
        assert_eq!(menu(&mut page, "plain"), (true, None));
        assert_eq!(menu(&mut page, "inner"), (false, None));
        assert_eq!(menu(&mut page, "blank"), (true, Some("/blank".to_owned())));
    });
}

/// A modified click on a `javascript:` link runs nothing, and a sandbox without
/// `allow-popups-to-escape-sandbox` opens nothing.
#[test]
fn script_links_and_sandboxes_open_nothing() {
    on_page_thread(|| {
        let mut page = open(true, true);
        value(
            &mut page,
            "document.getElementById('plain').href = 'javascript:void(window.ran = 1)'; \
             window.ran = 0; 1",
        );
        for (button, modifiers) in [
            (MouseButton::Middle, Modifiers::NONE),
            (MouseButton::Primary, command()),
        ] {
            assert_eq!(press(&mut page, "plain", button, modifiers), NONE);
        }
        assert_eq!(value(&mut page, "ran"), "0");

        for (tokens, want) in [
            ("allow-popups", Vec::new()),
            (
                "allow-popups allow-popups-to-escape-sandbox",
                vec!["/x+".to_owned()],
            ),
        ] {
            let source = "<body style=margin:0><a target=_blank href=http://a.test/x style=display:block>\
                          <div style=height:100px></div></a>";
            value(
                &mut page,
                &format!(
                    "document.querySelector('iframe')?.remove(); \
                     const f{n} = document.createElement('iframe'); f{n}.id = 'box'; \
                     f{n}.sandbox = '{tokens}'; f{n}.srcdoc = '{source}'; \
                     document.body.append(f{n}); 1",
                    n = tokens.len()
                ),
            );
            pump_for(&mut page, Duration::from_millis(200));
            let got = press(&mut page, "box", MouseButton::Primary, Modifiers::NONE);
            assert_eq!(got, want, "{tokens}");
        }
    });
}
