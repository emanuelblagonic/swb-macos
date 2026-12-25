//! Keys of the numeric keypad (M24 step 5): a keypad key acts as the key
//! that it stands for (Enter, a digit or the navigation key with Num Lock
//! off) and shows the page `key`, `code`, `keyCode` and `location` 3 of
//! Chromium. Nothing uses the network.

// Test helpers outside `#[test]` functions unwrap too.
#![allow(clippy::unwrap_used)]

use std::sync::Arc;
use std::time::Duration;

use swb_engine::{Evaluation, JsonForm, Key, KeypadButton, Modifiers, Page, Size, Url};
use swb_net::Fetcher;

mod common;
use common::{TestSite, click, finish_loading, node};

const ORIGIN: &str = "https://site.test/";

const BODY: &str = "<!DOCTYPE html><body style='margin:0; font: 16px/20px sans-serif'>";

fn pad(button: KeypadButton, num_lock: bool) -> Key {
    Key::Keypad { button, num_lock }
}

/// Loads `html` as `https://site.test/`; `scripts` turns JavaScript on.
fn open(html: &str, scripts: bool) -> Page {
    let mut site = TestSite::default();
    site.pages.insert(ORIGIN.to_owned(), html.to_owned());
    let fetcher: Arc<dyn Fetcher> = Arc::new(site);
    let mut page = common::new_page(fetcher, 2, Size::new(800.0, 600.0));
    page.set_javascript(scripts);
    page.navigate(Url::parse(ORIGIN).unwrap());
    finish_loading(&mut page, Duration::from_secs(20));
    page
}

fn value(page: &Page, id: &str) -> String {
    page.control_value(node(page, id)).unwrap()
}

fn eval(page: &mut Page, source: &str) -> String {
    match page.evaluate(source, JsonForm::Strict) {
        Some(Evaluation::Value(text)) => text,
        other => panic!("{source}: {other:?}"),
    }
}

#[test]
fn keypad_enter_submits_a_form_and_activates_buttons_and_links() {
    let enter = pad(KeypadButton::Enter, true);
    let mut page = open(
        &format!("{BODY}<form action=a><input id=q name=q value=x></form>"),
        false,
    );
    click(&mut page, "q");
    assert!(page.key_down(&enter, Modifiers::NONE));
    assert_eq!(page.url().unwrap().as_str(), "https://site.test/a?q=x");

    let mut page = open(
        &format!("{BODY}<button id=b onclick=\"this.textContent='done'\">go</button>"),
        true,
    );
    page.focus(Some(node(&page, "b")), true);
    page.key_down(&enter, Modifiers::NONE);
    assert_eq!(eval(&mut page, "b.textContent"), "\"done\"");

    let mut page = open(&format!("{BODY}<a id=l href=/next>next</a>"), false);
    page.focus(Some(node(&page, "l")), true);
    page.key_down(&enter, Modifiers::NONE);
    assert_eq!(page.url().unwrap().as_str(), "https://site.test/next");
}

#[test]
fn numpad_digits_and_the_point_type_with_num_lock_on() {
    let html = format!("{BODY}<input id=i><textarea id=t></textarea>");
    let mut page = open(&html, false);
    for id in ["i", "t"] {
        click(&mut page, id);
        for button in [
            KeypadButton::Digit(1),
            KeypadButton::Digit(0),
            KeypadButton::Decimal,
            KeypadButton::Digit(5),
            KeypadButton::Add,
        ] {
            page.key_down(&pad(button, true), Modifiers::NONE);
        }
        assert_eq!(value(&page, id), "10.5+", "{id}");
    }
}

#[test]
fn keypad_navigation_keys_edit_with_num_lock_off() {
    let mut page = open(&format!("{BODY}<input id=i value=abcdef>"), false);
    click(&mut page, "i");
    let key = |page: &mut Page, button| page.key_down(&pad(button, false), Modifiers::NONE);
    // End (1), Home (7), Right (6), Left (4) and Delete (`.`).
    key(&mut page, KeypadButton::Digit(7));
    key(&mut page, KeypadButton::Digit(6));
    key(&mut page, KeypadButton::Digit(6));
    key(&mut page, KeypadButton::Decimal);
    assert_eq!(value(&page, "i"), "abdef");
    key(&mut page, KeypadButton::Digit(1));
    key(&mut page, KeypadButton::Digit(4));
    key(&mut page, KeypadButton::Decimal);
    assert_eq!(value(&page, "i"), "abde");
    // The digits do not type.
    key(&mut page, KeypadButton::Digit(5));
    assert_eq!(value(&page, "i"), "abde");
}

#[test]
fn the_page_sees_the_keypad_key_of_chromium() {
    let mut page = open(
        &format!(
            "{BODY}<input id=i><script>var log = [];\
             addEventListener('keydown', e => log.push([e.type, e.key, e.code, e.keyCode, e.location].join()));\
             addEventListener('keyup', e => log.push([e.type, e.key, e.code, e.keyCode, e.location].join()));\
             </script>"
        ),
        true,
    );
    click(&mut page, "i");
    for (button, num_lock) in [
        (KeypadButton::Digit(5), true),
        (KeypadButton::Enter, true),
        (KeypadButton::Digit(7), false),
        (KeypadButton::Decimal, false),
    ] {
        let key = pad(button, num_lock);
        page.key_down(&key, Modifiers::NONE);
        page.key_up(&key, Modifiers::NONE);
    }
    let log = eval(&mut page, "log.join(' ')");
    assert_eq!(
        log,
        "\"keydown,5,Numpad5,101,3 keyup,5,Numpad5,101,3 \
         keydown,Enter,NumpadEnter,13,3 keyup,Enter,NumpadEnter,13,3 \
         keydown,Home,Numpad7,36,3 keyup,Home,Numpad7,36,3 \
         keydown,Delete,NumpadDecimal,46,3 keyup,Delete,NumpadDecimal,46,3\""
    );
}
