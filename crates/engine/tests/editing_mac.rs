//! The keys of macOS in editable content (Option and Command), measured in Chrome
//! 159. The keys of all systems are in `editing.rs` and in the probe files.
#![cfg(target_os = "macos")]
// Test helpers outside `#[test]` functions unwrap too.
#![allow(clippy::unwrap_used)]

use serde_json::Value;
use swb_engine::ClipboardContents;

mod common;
use common::{Site, on_page_thread};

#[path = "editing/support.rs"]
mod support;
use support::{open_content, press, run, text};

const HOST: &str = "<div id=h contenteditable></div>";

#[test]
fn keys_move_the_caret() {
    on_page_thread(|| {
        let site = Site::new("editing-mac-keys");
        let mut page = open_content(
            &site,
            "<div id=h contenteditable style='width:100px'></div>",
            false,
        );
        let mut check = |html: &str, keys: &[(&str, &str)]| {
            run(&mut page, &format!("put({});0", Value::from(html)));
            for (key, want) in keys {
                press(&mut page, key);
                assert_eq!(text(&mut page, "sel()"), *want, "{html} {key}");
            }
        };
        check(
            "<p>a|bcd ef</p><p>gh</p>",
            &[
                ("ArrowRight", "#h/0/0:2"),
                ("ArrowRight", "#h/0/0:3"),
                ("ArrowDown", "#h/1/0:2"),
                ("ArrowUp", "#h/0/0:3"),
                ("ArrowLeft", "#h/0/0:2"),
                ("Shift+ArrowRight", "#h/0/0:2 #h/0/0:3"),
                ("Shift+ArrowDown", "#h/0/0:2 #h/1/0:2"),
                ("Home", "#h/0/0:0"),
                ("End", "#h/0/0:7"),
                ("Alt+ArrowLeft", "#h/0/0:5"),
                ("Alt+ArrowRight", "#h/0/0:7"),
            ],
        );
        check(
            "<p>abcd|</p><p>a</p><p>abcd</p>",
            &[
                ("ArrowDown", "#h/1/0:1"),
                ("ArrowDown", "#h/2/0:4"),
                ("ArrowUp", "#h/1/0:1"),
                ("ArrowUp", "#h/0/0:4"),
                ("ArrowUp", "#h/0/0:0"),
                ("ArrowDown", "#h/1/0:1"),
                ("ArrowDown", "#h/2/0:4"),
                ("ArrowDown", "#h/2/0:4"),
            ],
        );
        check(
            "<p>ab c|d</p><p>gh</p>",
            &[
                ("Meta+ArrowLeft", "#h/0/0:0"),
                ("Meta+ArrowRight", "#h/0/0:5"),
                ("Meta+Shift+ArrowLeft", "#h/0/0:5 #h/0/0:0"),
                ("Meta+ArrowDown", "#h/1/0:2"),
                ("Meta+ArrowUp", "#h/0/0:0"),
                ("Alt+ArrowDown", "#h/0/0:5"),
                ("Alt+ArrowDown", "#h/1/0:2"),
            ],
        );
    });
}

/// Command with Backspace deletes to the start of the line.
#[test]
fn command_deletes_to_the_start_of_the_line() {
    let cases = [
        ("<pre>aa bb\ncc|</pre>", "<pre>\"aa bb\\n\"|<br></pre>"),
        ("<pre>aa bb\n|cc</pre>", "<pre>\"aa bb|cc\"</pre>"),
        ("<pre>aa bb\ncc dd|</pre>", "<pre>\"aa bb\\n\"|<br></pre>"),
        (
            "<div style=\"white-space: pre-wrap\">aa bb\n|cc</div>",
            "<div style=\"white-space: pre-wrap\">\"aa bb|cc\"</div>",
        ),
    ];
    on_page_thread(move || {
        let site = Site::new("editing-mac-line");
        let mut page = open_content(&site, HOST, false);
        for (html, want) in cases {
            run(&mut page, &format!("put({});0", Value::from(html)));
            press(&mut page, "Meta+Backspace");
            assert_eq!(text(&mut page, "show()"), want, "{html}");
        }
    });
}

/// Command with C, X and V reach the page as keys, and its events come first.
#[test]
fn command_copies_cuts_and_pastes() {
    on_page_thread(|| {
        let site = Site::new("editing-mac-clipboard");
        let mut page = open_content(&site, HOST, false);
        run(
            &mut page,
            "put('<p>a[bc]d</p>'); globalThis.seen = [];\
             for (const type of ['keydown', 'copy', 'cut', 'paste'])\
             document.addEventListener(type, (e) => seen.push(e.type)); 0",
        );
        press(&mut page, "Meta+c");
        assert_eq!(page.clipboard_contents().text, "bc");
        press(&mut page, "Meta+x");
        assert_eq!(text(&mut page, "h.textContent"), "ad");
        page.set_clipboard_contents(&ClipboardContents {
            text: "xy".to_owned(),
            html: None,
        });
        press(&mut page, "Meta+v");
        assert_eq!(text(&mut page, "h.textContent"), "axyd");
        assert_eq!(
            text(&mut page, "seen.join()"),
            "keydown,copy,keydown,cut,keydown,paste"
        );
        press(&mut page, "Meta+z");
        assert_eq!(text(&mut page, "h.textContent"), "ad");
        // The key is the whole gesture, also where nothing is editable: the window does not
        // paste again when the page did not take the text.
        run(&mut page, "h.blur(); getSelection().empty(); seen = []; 0");
        press(&mut page, "Meta+v");
        assert_eq!(text(&mut page, "seen.join()"), "keydown,paste");
    });
}
