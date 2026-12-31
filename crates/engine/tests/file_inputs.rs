//! File inputs (`page/files.rs`, `forms/files.rs`): what asks for files, what a
//! script sees of the chosen files, and what a form sends. The values that scripts
//! read are those of Chrome 159.

// Test helpers outside `#[test]` functions unwrap too.
#![allow(clippy::unwrap_used)]

use std::sync::Arc;
use std::time::Duration;

use swb_engine::{ChosenFile, FileRequest, Key, Modifiers, Page, Size};

mod common;
use common::script_lines::compare;
use common::{OnePage, click, new_page, node, on_page_thread, pump_for};

const PAGE: &str = "<!DOCTYPE html><style>form>*,iframe{display:block;height:20px}</style>\
<form id=form><input type=file id=one name=one accept='image/*, .PDF,,text/plain'>\
<input type=file id=many name=many multiple required>\
<input type=file id=off disabled><label id=label for=one>label</label>\
<button type=button id=script onclick='made.click();made.click()'>s</button>\
<button type=button id=later onclick='setTimeout(() => made.click(), 20)'>l</button>\
<button type=button id=picker onclick='many.showPicker()'>p</button>\
<button type=button id=stopped onclick='one.addEventListener(\"click\",\
 e => e.preventDefault(), {once: true}); one.click()'>x</button></form>\
<iframe id=frame srcdoc='<body style=margin:0><input type=file id=in style=height:20px>'></iframe>\
<script>const made = document.createElement('input'); made.type = 'file'; const seen = [];\
for (const input of [one, many, made])\
 for (const kind of ['input', 'change', 'cancel'])\
  input.addEventListener(kind, e => seen.push([input.id, kind, e.isTrusted, e.bubbles, \
e.composed, e.cancelable, input.files.length].join()));\
document.getElementById('frame').onload = () => frames[0].document.getElementById('in')\
.onchange = e => seen.push('frame ' + e.target.value);</script>";

fn open(javascript: bool, chooses: bool) -> Page {
    let mut page = new_page(Arc::new(OnePage::new(PAGE)), 2, Size::new(800.0, 600.0));
    page.set_javascript(javascript);
    page.set_chooses_files(chooses);
    // A script of a test is no click of the user.
    page.set_evaluation_activation(false);
    page.navigate(common::CASE_PAGE.parse().unwrap());
    assert!(page.wait_until_loaded(Duration::from_secs(20)));
    page
}

/// The string that `script` gives.
fn value(page: &mut Page, script: &str) -> String {
    let json = common::value(page, script);
    let text = json.strip_prefix('"').and_then(|t| t.strip_suffix('"'));
    text.unwrap_or(&json)
        .replace("\\\"", "\"")
        .replace("\\\\", "\\")
}

fn press(page: &mut Page, id: &str) -> Option<FileRequest> {
    click(page, id);
    pump_for(page, Duration::from_millis(60));
    page.take_file_request()
}

fn file(name: &str, text: &str) -> ChosenFile {
    ChosenFile {
        name: name.to_owned(),
        content_type: "text/plain".to_owned(),
        last_modified: 1_700_000_000_123,
        data: Arc::new(text.as_bytes().to_vec()),
    }
}

#[test]
fn clicks_and_scripts_ask_for_files() {
    on_page_thread(|| {
        let mut page = open(true, true);
        let want = FileRequest {
            multiple: false,
            accept: ["image/*", ".pdf", "text/plain"]
                .map(str::to_owned)
                .to_vec(),
        };
        for id in ["one", "label"] {
            assert_eq!(press(&mut page, id).as_ref(), Some(&want), "{id}");
            page.give_files(None);
        }
        let many = press(&mut page, "many").unwrap();
        assert!(many.multiple && many.accept.is_empty());
        page.give_files(None);
        assert!(press(&mut page, "picker").unwrap().multiple);
        page.give_files(None);
        for id in ["script", "later"] {
            assert!(press(&mut page, id).is_some(), "{id}");
            assert!(
                page.take_file_request().is_none(),
                "one request for a click"
            );
            page.give_files(None);
        }
        for id in ["off", "stopped"] {
            assert_eq!(press(&mut page, id), None, "{id}");
        }
        for key in [Key::Character(" ".into()), Key::Enter] {
            page.focus(Some(node(&page, "one")), true);
            page.key_down(&key, Modifiers::NONE);
            page.key_up(&key, Modifiers::NONE);
            assert!(page.take_file_request().is_some(), "{key:?}");
            page.give_files(None);
        }
        // The answer used up the activation, so a script cannot ask again.
        assert_eq!(value(&mut page, "made.click(); 1"), "1");
        pump_for(&mut page, Duration::from_millis(30));
        assert!(page.take_file_request().is_none());
        assert_eq!(
            value(&mut page, "[...new Set(seen)].join(' ')"),
            "one,cancel,true,true,false,false,0 many,cancel,true,true,false,false,0 \
             ,cancel,true,true,false,false,0"
        );
    });
}

#[test]
fn a_front_end_without_a_panel_is_not_asked() {
    on_page_thread(|| {
        let mut page = open(true, false);
        for id in ["one", "script"] {
            assert_eq!(press(&mut page, id), None);
        }
        let mut page = open(false, true);
        assert!(press(&mut page, "one").is_some(), "without scripts too");
        page.give_files(Some(vec![file("a.txt", "a")]));
    });
}

#[test]
fn scripts_and_forms_get_the_chosen_files() {
    on_page_thread(|| {
        let mut page = open(true, true);
        assert_eq!(
            value(
                &mut page,
                "[one.value, one.files.length, one.files === one.files, String(one.files), \
                 document.createElement('input').files, many.checkValidity()].join('|')"
            ),
            "|0|true|[object FileList]||false"
        );
        press(&mut page, "one").unwrap();
        page.give_files(Some(vec![file("a.txt", "hello")]));
        press(&mut page, "many").unwrap();
        page.give_files(Some(vec![file("b.txt", "b"), file("c\"d.txt", "")]));
        press(&mut page, "script").unwrap();
        page.give_files(Some(vec![file("m.txt", "m")]));
        assert_eq!(
            value(&mut page, "seen.splice(0).join(' ')"),
            "one,input,true,true,true,false,1 one,change,true,true,false,false,1 \
             many,input,true,true,true,false,2 many,change,true,true,false,false,2 \
             ,input,true,true,true,false,1 ,change,true,true,false,false,1"
        );
        // The same files again.
        press(&mut page, "one").unwrap();
        page.give_files(Some(vec![file("a.txt", "hello")]));
        assert_eq!(
            value(&mut page, "seen.splice(0).join()"),
            "one,cancel,true,true,false,false,1"
        );
        assert_eq!(
            value(
                &mut page,
                "const f = one.files[0]; [one.value, f instanceof File, f.name, f.type, f.size, \
                 f.lastModified, one.files.item(1), many.files[1].name, many.checkValidity(), \
                 f === one.files[0]].join('|')"
            ),
            "C:\\fakepath\\a.txt|true|a.txt|text/plain|5|1700000000123||c\"d.txt|true|true"
        );
        value(
            &mut page,
            "const r = new Response(new FormData(form)); \
             r.text().then(t => window.sent = t.replaceAll(/-----*\\w*/g, '-').replaceAll('\\r\\n', '~')); 1",
        );
        pump_for(&mut page, Duration::from_millis(50));
        assert_eq!(
            value(&mut page, "sent"),
            "-~Content-Disposition: form-data; name=\"one\"; filename=\"a.txt\"~Content-Type: \
             text/plain~~hello~-~Content-Disposition: form-data; name=\"many\"; filename=\"b.txt\"~\
             Content-Type: text/plain~~b~-~Content-Disposition: form-data; name=\"many\"; \
             filename=\"c%22d.txt\"~Content-Type: text/plain~~~---~"
        );
        // A change of the document keeps the files, a reset and another type drop them.
        assert_eq!(
            value(
                &mut page,
                "form.append(document.createElement('p')); many.type = 'text'; many.type = 'file'; \
                 const kept = [one.files.length, many.files.length]; form.reset(); \
                 kept.concat(one.files.length, one.value).join('|')"
            ),
            "1|0|0|"
        );
    });
}

#[test]
fn scripts_set_files() {
    on_page_thread(|| {
        let mut page = open(true, true);
        press(&mut page, "many").unwrap();
        page.give_files(Some(vec![file("b.txt", "b"), file("c.txt", "c")]));
        assert_eq!(
            value(
                &mut page,
                "const name = f => { try { f(); return 'none' } catch (e) { return e.name } }; \
                 const got = []; one.files = many.files; \
                 got.push(one.files === many.files, one.files.length, one.value); \
                 one.files = null; got.push(one.files.length); \
                 got.push(name(() => { one.value = 'x' }), name(() => { one.files = 3 }), \
                 name(() => one.showPicker()), name(() => off.showPicker())); \
                 one.value = ''; got.push(one.files.length, many.files.length); \
                 made.files = many.files; got.push(made.files.length); made.type = 'text'; \
                 got.push(made.files, made.value); made.type = 'file'; \
                 got.push(made.files.length); got.join('|')"
            ),
            // `showPicker()`: the answer of the user consumed the activation.
            "true|2|C:\\fakepath\\b.txt|2|InvalidStateError|TypeError|NotAllowedError|\
             InvalidStateError|0|2|2|||0"
        );
    });
}

/// A script puts files in a `DataTransfer` and gives them to an input.
#[test]
fn data_transfer_items_match_chrome() {
    compare(
        "<!DOCTYPE html><meta charset=utf-8><input type=file id=one>\
         <input type=file id=many multiple><input id=t value=abc>",
        include_str!("data/transfer-items.js"),
        include_str!("data/transfer-items.txt"),
        &[
            // `getAsFileSystemHandle` is absent.
            ("names", ",\"getAsFileSystemHandle\"", ""),
            // Chrome empties the list of the `DataTransfer` too, and fills it again.
            ("user picks later", "[[0,0,true],2]", "[[0,1,false],0]"),
        ],
    );
}

/// A script fills a form that it does not put into the document.
#[test]
fn entries_of_forms_outside_the_document_match_chrome() {
    compare(
        "<!DOCTYPE html><meta charset=utf-8><form id=other></form><script>\
         customElements.define('x-v', class extends HTMLElement { static formAssociated = true; \
         constructor() { super(); this.attachInternals().setFormValue('custom') } });</script>",
        include_str!("data/form-entries.js"),
        include_str!("data/form-entries.txt"),
        &[],
    );
}

#[test]
fn a_frame_gets_its_files_and_a_page_that_left_none() {
    on_page_thread(|| {
        let mut page = open(true, true);
        let area = page.element_box(node(&page, "frame")).unwrap();
        page.click(area.x + 20.0, area.y + 12.0);
        assert!(page.take_file_request().is_some());
        page.give_files(Some(vec![file("f.txt", "f")]));
        assert_eq!(value(&mut page, "seen.join()"), "frame C:\\fakepath\\f.txt");
        press(&mut page, "one").unwrap();
        page.navigate(common::CASE_PAGE.parse().unwrap());
        assert!(page.wait_until_loaded(Duration::from_secs(20)));
        page.give_files(Some(vec![file("a.txt", "a")]));
        assert_eq!(value(&mut page, "one.files.length"), "0");
    });
}

#[test]
fn a_page_holds_files_of_256_mb() {
    on_page_thread(|| {
        let large = |name: &str| ChosenFile {
            data: Arc::new(vec![0; 60 << 20]),
            ..file(name, "")
        };
        let mut page = open(true, true);
        // Inputs outside the document lose their files for new ones, the oldest first.
        value(
            &mut page,
            "window.inputs = []; window.big = () => { const i = \
            document.createElement('input'); i.type = 'file'; inputs.push(i); i.click() }; \
            document.getElementById('script').onclick = big; 1",
        );
        for i in 0..6 {
            press(&mut page, "script").unwrap();
            assert!(page.give_files(Some(vec![large(&i.to_string())])));
        }
        let names = "inputs.map(i => i.files.length).join('')";
        assert_eq!(value(&mut page, names), "001111");
        // Shared files count once.
        assert_eq!(
            value(
                &mut page,
                "one.files = many.files = inputs[5].files; \
                 [one.files.length, many.files.length, inputs[2].files.length].join('|')"
            ),
            "1|1|1"
        );
        // The inputs of the document keep theirs, and the user gets an answer.
        press(&mut page, "many").unwrap();
        assert!(!page.give_files(Some((0..5).map(|i| large(&i.to_string())).collect())));
        assert_eq!(
            value(&mut page, "many.files.length + seen.join(' ')"),
            "1many,cancel,true,true,false,false,1"
        );
    });
}

#[test]
fn inputs_outside_the_document_are_valid_with_files() {
    on_page_thread(|| {
        let mut page = open(true, true);
        value(&mut page, "made.required = true; 1");
        assert_eq!(value(&mut page, "made.checkValidity()"), "false");
        press(&mut page, "script").unwrap();
        page.give_files(Some(vec![file("a.txt", "a")]));
        assert_eq!(value(&mut page, "made.checkValidity()"), "true");
    });
}
