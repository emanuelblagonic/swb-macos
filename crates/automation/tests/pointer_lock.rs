//! M23 step 7a (ADR 0062): the Pointer Lock API and the key events of Shift, Control, Alt and
//! Meta alone. The cases of `tools/probes/pointer-lock.json` and `tools/probes/modifier-keys.json`
//! run here with the same input steps (`swb_automation::run_steps`) and the values of their
//! queries are the ones that Chromium 148 gave (`tests/data/pointer-lock.json` and
//! `tests/data/modifier-keys.json`: `swbtools probe --json --compact FILE`, three runs; the
//! results of a case become the values of its `js` queries). Four cases of the pointer lock file
//! are not compared with Chromium, for the reasons in [`NOT_COMPARED`]; five differ on purpose
//! ([`DEPARTURES`]). The tests below check what no probe can see: the host interface (`Ask` and
//! `Refuse`), the end of the lock by the host and the window, a frame, and the held modifiers.

// Test helpers outside `#[test]` functions unwrap too.
#![allow(clippy::unwrap_used)]

mod common;
use common::{on_page_thread, repo_root, value};

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use serde_json::{Value, json};
use swb_automation::run_steps;
use swb_engine::{
    ClockMode, FontContext, Key, Modifiers, Page, PageClock, PageConfig, PointerLockHost, Side,
    Size, Url,
};
use swb_net::NetworkFetcher;

/// A directory with test pages, removed at the end of the test.
struct Site(PathBuf);

impl Site {
    fn new(name: &str) -> Site {
        let dir =
            std::env::temp_dir().join(format!("swb-pointer-lock-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Site(dir)
    }

    fn page(&self, name: &str, html: &str) -> Url {
        let path = self.0.join(name);
        std::fs::write(&path, html).unwrap();
        Url::from_file_path(path).unwrap()
    }
}

impl Drop for Site {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// A page with JavaScript on that shows `html` (400x300, test fonts), loaded.
fn page_of(site: &Site, html: &str) -> Page {
    let config = PageConfig {
        fetcher: Arc::new(NetworkFetcher::new()),
        notify: Arc::new(|| {}),
        network_threads: 2,
        scripts_allowed: true,
    };
    let mut page = Page::new(
        config,
        FontContext::for_tests(),
        Size::new(400.0, 300.0),
        1.0,
    );
    page.set_javascript(true);
    page.navigate(site.page("page.html", html));
    assert!(page.wait_until_loaded(Duration::from_secs(30)));
    page
}

/// The cases that Chromium answers differently in every run (the order of a task and an IPC
/// reply) or that the probe cannot compare; they run in the probe tool with `--with-swb`.
const NOT_COMPARED: [(&str, &str); 1] = [(
    "exit-then-request-same-task",
    "Chromium's answer changes from run to run: the event of the first lock sometimes comes after the exit",
)];

/// The cases where swb answers differently from Chromium, with swb's values and the reason.
const DEPARTURES: [(&str, &str, &str); 5] = [
    (
        "exit-timing",
        r#"["ret [object Promise]","resolved undefined a","chg a t=doc false false false Event","-- exit","ret undefined null","micro null","timeout0 null","chg null t=doc false false false Event","raf null"]"#,
        "swb fires the event of an exit in the next rendering update; Chromium fires it before a `setTimeout(0)` of the same task",
    ),
    (
        "iframe-same",
        r#"{"L":[],"child":null,"parent":"null","r":"NotSupportedError:Failed to execute 'requestPointerLock' on 'Element': Pointer lock is not supported in a frame."}"#,
        "swb locks the pointer for the top-level document only (ADR 0062)",
    ),
    (
        "iframe-sandbox",
        r#"["msg NotSupportedError:Failed to execute 'requestPointerLock' on 'Element': Pointer lock is not supported in a frame."]"#,
        "swb locks the pointer for the top-level document only (ADR 0062); no `pointerlockerror` in the frame",
    ),
    (
        "iframe-allow-pl",
        r#"["msg NotSupportedError:Failed to execute 'requestPointerLock' on 'Element': Pointer lock is not supported in a frame."]"#,
        "swb locks the pointer for the top-level document only (ADR 0062)",
    ),
    (
        "move-event-order",
        r#"["ret [object Promise]","resolved undefined a","chg a t=doc false false false Event","pointermove","mousemove"]"#,
        "swb has no `pointerrawupdate` event",
    ),
];

/// Runs the cases of the probe file `file` against Chromium's values in `data`.
fn run_probe_file(file: &str, data: &str) {
    let probe: Value = serde_json::from_str(
        &std::fs::read_to_string(repo_root().join("tools/probes").join(file)).unwrap(),
    )
    .unwrap();
    let expected: Value = serde_json::from_str(
        &std::fs::read_to_string(
            Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("tests/data")
                .join(data),
        )
        .unwrap(),
    )
    .unwrap();
    let cases = probe["cases"].as_array().unwrap();
    let mut failures = Vec::new();
    let mut compared = 0;
    for case in cases {
        let name = case["name"].as_str().unwrap();
        if NOT_COMPARED.iter().any(|(n, _)| *n == name) {
            continue;
        }
        let departure = DEPARTURES.iter().find(|(n, _, _)| *n == name);
        compared += 1;
        let site = Site::new(name);
        let mut page = page_of(&site, case["html"].as_str().unwrap());
        if let Err(error) = run_steps(&mut page, case["steps"].as_array().unwrap()) {
            failures.push(format!("{name}: {error}"));
            continue;
        }
        let queries = case["measure"].as_array().unwrap();
        for (index, query) in queries.iter().enumerate() {
            let source = query["js"].as_str().unwrap();
            let got = value(&mut page, source);
            let want = match departure {
                Some((_, swb, _)) => serde_json::from_str(swb).unwrap(),
                None => expected[name][index].clone(),
            };
            if got != want {
                failures.push(format!(
                    "{name} #{index}: {source}\n  expected: {want}\n  actual:   {got}"
                ));
            }
        }
    }
    assert_eq!(compared, expected.as_object().unwrap().len());
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

#[test]
fn the_pointer_lock_cases_match_chromium() {
    on_page_thread(|| run_probe_file("pointer-lock.json", "pointer-lock.json"));
}

#[test]
fn the_modifier_key_cases_match_chromium() {
    on_page_thread(|| run_probe_file("modifier-keys.json", "modifier-keys.json"));
}

const BODY: &str = "<!DOCTYPE html><body style='margin:0'><div id=a style='width:200px;height:100px'></div><div id=b style='width:200px;height:100px'></div><script>\
    var L = []; var lg = function () { L.push([].join.call(arguments, ' ')); };\
    var pl = function () { var e = document.pointerLockElement; return e ? e.id : 'null'; };\
    document.addEventListener('pointerlockchange', function () { lg('chg', pl()); });\
    document.addEventListener('pointerlockerror', function () { lg('err'); });\
    document.addEventListener('mousemove', function (e) { lg('mm', e.movementX, e.movementY, e.target.id, e.clientX, e.clientY); });\
    function rq(el) { el.requestPointerLock().then(function () { lg('ok', pl()); }, function (e) { lg('rej', e.name); }); }\
    </script>";

fn log(page: &mut Page) -> Value {
    value(page, "L")
}

fn step(page: &mut Page, steps: Value) {
    let Value::Array(list) = steps else {
        panic!("steps are a list");
    };
    run_steps(page, &list).unwrap();
}

/// The host that asks (the GUI of step 7b): the request waits until the host answers; a grant locks
/// the pointer and fires the events; the page's `exitPointerLock()` makes the host release its
/// grab (`pointer_lock_wanted` is false).
#[test]
fn a_host_that_asks_grants_and_sees_the_lock_end() {
    on_page_thread(|| {
        let site = Site::new("ask");
        let mut page = page_of(&site, BODY);
        page.set_pointer_lock_host(PointerLockHost::Ask);
        step(
            &mut page,
            json!([{"click": "#a"}, {"eval": "L.length = 0; rq(a)"}, {"wait": 100}]),
        );
        assert!(page.pointer_lock_pending() && page.pointer_lock_wanted());
        assert!(!page.pointer_lock_active());
        assert_eq!(
            log(&mut page),
            json!([]),
            "no promise or event before the answer"
        );
        assert!(!page.pointer_lock_queued());
        page.pointer_lock_answer(true);
        // The answer waits for the update: the lock is not active yet and the
        // host (the GUI) must keep its grab.
        assert!(page.pointer_lock_queued() && !page.pointer_lock_wanted());
        step(&mut page, json!([{"wait": 100}]));
        assert!(page.pointer_lock_active() && !page.pointer_lock_pending());
        assert!(!page.pointer_lock_queued());
        assert_eq!(log(&mut page), json!(["ok a", "chg a"]));
        // Motion goes to the locked element at the point of the lock.
        page.pointer_motion(3.0, 4.0);
        // The absolute position of the host does not count.
        page.mouse_move(300.0, 250.0);
        assert_eq!(value(&mut page, "L.slice(-1)[0]"), json!("mm 3 4 a 100 50"));
        step(
            &mut page,
            json!([{"eval": "document.exitPointerLock()"}, {"wait": 100}]),
        );
        assert!(!page.pointer_lock_wanted());
        assert_eq!(value(&mut page, "L.slice(-1)[0]"), json!("chg null"));
        // Without a lock the motion does nothing.
        assert!(!page.pointer_motion(1.0, 1.0));
        assert_eq!(value(&mut page, "L.length"), json!(4));
    });
}

#[test]
fn a_refused_request_rejects_and_fires_the_error_event() {
    on_page_thread(|| {
        let site = Site::new("refuse");
        let mut page = page_of(&site, BODY);
        page.set_pointer_lock_host(PointerLockHost::Refuse);
        step(&mut page, json!([{"eval": "rq(a)"}, {"wait": 100}]));
        assert_eq!(log(&mut page), json!(["rej SecurityError", "err"]));
        assert!(!page.pointer_lock_wanted());
        // The host that asks and answers no.
        page.set_pointer_lock_host(PointerLockHost::Ask);
        step(
            &mut page,
            json!([{"eval": "L.length = 0; rq(a)"}, {"wait": 100}]),
        );
        page.pointer_lock_answer(false);
        step(&mut page, json!([{"wait": 100}]));
        assert_eq!(log(&mut page), json!(["rej SecurityError", "err"]));
    });
}

/// Escape in the window (step 7b calls this): the lock ends with `pointerlockchange`, and a request
/// needs a user activation afterwards; the activation is not consumed. A lock that the host ends
/// without the user (a lost grab) needs none.
#[test]
fn the_user_ends_the_lock_and_the_next_request_needs_an_activation() {
    on_page_thread(|| {
        let site = Site::new("user-exit");
        let mut page = page_of(&site, BODY);
        // Virtual time: the activation of the script's `evaluate` expires in 5 s of page time.
        page.set_clock(PageClock::new(ClockMode::Virtual, None));
        step(&mut page, json!([{"eval": "rq(a)"}, {"wait": 100}]));
        assert!(page.pointer_lock_active());
        assert!(page.end_pointer_lock(true));
        assert!(!page.pointer_lock_active());
        assert!(!page.end_pointer_lock(true), "nothing left to end");
        // A request from a timer, 5.5 s after the last activation: rejected.
        step(
            &mut page,
            json!([{"eval": "setTimeout(function () { rq(a); }, 5500)"}, {"wait": 6000}]),
        );
        assert_eq!(
            log(&mut page),
            json!(["ok a", "chg a", "chg null", "rej NotAllowedError", "err"])
        );
        // A click is the activation, and the request does not consume it.
        step(
            &mut page,
            json!([{"click": "#b"}, {"eval": "L.length = 0; rq(b)"}, {"wait": 100}]),
        );
        assert_eq!(log(&mut page), json!(["ok b", "chg b"]));
        // The host loses its grab: no activation is needed afterwards.
        page.end_pointer_lock(false);
        step(
            &mut page,
            json!([{"wait": 100}, {"eval": "L.length = 0; setTimeout(function () { rq(b); }, 5500)"}, {"wait": 6000}]),
        );
        assert_eq!(log(&mut page), json!(["ok b", "chg b"]));
    });
}

/// A page that fills the queue with failed requests while a request waits for the host does not
/// lose the host's answer; a loop of exits in one task still fires the event. The step may run a
/// rendering update before the host answers, so this test does not hold the queue full at the
/// answer: the unit test `host_jobs_and_exits_are_never_dropped` of the engine does.
#[test]
fn the_answer_of_the_host_and_the_exits_survive_a_full_queue() {
    on_page_thread(|| {
        let site = Site::new("full-queue");
        let mut page = page_of(&site, BODY);
        page.set_pointer_lock_host(PointerLockHost::Ask);
        step(
            &mut page,
            json!([{"click": "#a"}, {"eval": "L.length = 0; rq(a)"}, {"wait": 100}]),
        );
        assert!(page.pointer_lock_pending());
        // 300 failed requests in one task, then the host answers.
        step(
            &mut page,
            json!([{"eval": "var d = document.createElement('div'); for (var i = 0; i < 300; i++) d.requestPointerLock().catch(function () {});"}]),
        );
        page.pointer_lock_answer(true);
        step(&mut page, json!([{"wait": 100}]));
        assert!(page.pointer_lock_active() && !page.pointer_lock_pending());
        assert_eq!(
            value(
                &mut page,
                "L.filter(function (x) { return x === 'ok a'; }).length"
            ),
            json!(1)
        );
        // Many exits in one task with the queue full: one `pointerlockchange`.
        step(
            &mut page,
            json!([{"eval": "L.length = 0; for (var i = 0; i < 300; i++) d.requestPointerLock().catch(function () {}); for (var i = 0; i < 300; i++) document.exitPointerLock();"}, {"wait": 100}]),
        );
        assert!(!page.pointer_lock_active());
        assert_eq!(
            value(
                &mut page,
                "L.filter(function (x) { return x === 'chg null'; }).length"
            ),
            json!(1)
        );
    });
}

/// The host that asks (the GUI): a request needs the window's focus and a transient activation,
/// except after the document's own `exitPointerLock()` (Pointer Lock 2.0; not measured).
#[test]
fn a_host_that_asks_needs_the_focus_and_an_activation() {
    on_page_thread(|| {
        let site = Site::new("ask-rules");
        let mut page = page_of(&site, BODY);
        // Virtual time: the activation of the script's `evaluate` expires in 5 s of page time.
        page.set_clock(PageClock::new(ClockMode::Virtual, None));
        page.set_pointer_lock_host(PointerLockHost::Ask);
        let late = "L.length = 0; setTimeout(function () { rq(a); }, 9000)";
        // No activation (the last one is 5.5 s old).
        step(
            &mut page,
            json!([{"eval": "1"}, {"eval": late}, {"wait": 10000}]),
        );
        assert_eq!(log(&mut page), json!(["rej NotAllowedError", "err"]));
        // A click is an activation.
        step(
            &mut page,
            json!([{"click": "#a"}, {"eval": "L.length = 0; rq(a)"}, {"wait": 100}]),
        );
        assert!(page.pointer_lock_pending());
        page.pointer_lock_answer(true);
        step(&mut page, json!([{"wait": 100}]));
        assert!(page.pointer_lock_active());
        // After the script's own exit: no activation needed.
        step(
            &mut page,
            json!([{"eval": "document.exitPointerLock()"}, {"wait": 100}]),
        );
        step(&mut page, json!([{"eval": late}, {"wait": 10000}]));
        assert!(page.pointer_lock_pending());
        page.pointer_lock_answer(true);
        step(&mut page, json!([{"wait": 100}]));
        assert!(page.pointer_lock_active());
        // After the end by the user: needed again.
        assert!(page.end_pointer_lock(true));
        step(
            &mut page,
            json!([{"wait": 100}, {"eval": late}, {"wait": 10000}]),
        );
        assert_eq!(
            value(&mut page, "L.slice(-2)"),
            json!(["rej NotAllowedError", "err"])
        );
        // A window without the focus: WrongDocumentError.
        page.set_window_focus(false);
        step(
            &mut page,
            json!([{"eval": "L.length = 0; rq(a)"}, {"wait": 100}]),
        );
        assert_eq!(log(&mut page), json!(["rej WrongDocumentError", "err"]));
        assert!(!page.pointer_lock_pending());
    });
}

/// The window that loses the focus loses the lock.
#[test]
fn the_loss_of_the_window_focus_ends_the_lock() {
    on_page_thread(|| {
        let site = Site::new("blur");
        let mut page = page_of(&site, BODY);
        step(&mut page, json!([{"eval": "rq(a)"}, {"wait": 100}]));
        assert!(page.pointer_lock_active());
        page.set_window_focus(false);
        step(&mut page, json!([{"wait": 100}]));
        assert!(!page.pointer_lock_active());
        assert_eq!(value(&mut page, "L.slice(-1)[0]"), json!("chg null"));
    });
}

/// While the pointer is locked the mouse events go to the locked element: the press and the click
/// happen at the point of the lock wherever the host puts the pointer, the hover does not
/// change, and the wheel goes to the locked element; after the lock the pointer is free again.
#[test]
fn clicks_and_the_wheel_go_to_the_locked_element() {
    on_page_thread(|| {
        let site = Site::new("clicks");
        let html = format!(
            "{BODY}<script>for (const t of ['mousedown','click','wheel','mouseover','mouseout']) document.addEventListener(t, function (e) {{ lg(t, e.target.id, e.clientX, e.clientY); }});</script>"
        );
        let mut page = page_of(&site, &html);
        step(
            &mut page,
            json!([{"hover": [50, 50]}, {"click": "#a"}, {"eval": "rq(a)"}, {"wait": 100}, {"eval": "L.length = 0"}]),
        );
        assert!(page.pointer_lock_active());
        // The host's click at the other element (the press at the position of the host).
        page.mouse_down(
            300.0,
            250.0,
            swb_engine::MouseButton::Primary,
            Modifiers::NONE,
            1,
        );
        page.mouse_up(300.0, 250.0, swb_engine::MouseButton::Primary);
        page.wheel(300.0, 250.0, 0.0, 40.0);
        page.mouse_leave();
        assert_eq!(
            log(&mut page),
            json!(["mousedown a 100 50", "click a 100 50", "wheel a 100 50"])
        );
        assert_eq!(
            value(&mut page, "a.matches(':hover') && !b.matches(':hover')"),
            json!(true)
        );
    });
}

/// The locked element leaves the document: the lock ends with `pointerlockchange` at the next
/// update, `pointerLockElement` is null at once, and the motion stops.
#[test]
fn the_removal_of_the_locked_element_ends_the_lock() {
    on_page_thread(|| {
        let site = Site::new("remove");
        let mut page = page_of(&site, BODY);
        step(
            &mut page,
            json!([{"eval": "rq(a)"}, {"wait": 100}, {"eval": "a.remove()"}]),
        );
        assert!(!page.pointer_lock_active());
        step(&mut page, json!([{"wait": 100}]));
        assert!(!page.pointer_motion(1.0, 1.0));
        assert_eq!(log(&mut page), json!(["ok a", "chg a", "chg null"]));
    });
}

/// A new document has no lock.
#[test]
fn a_navigation_ends_the_lock() {
    on_page_thread(|| {
        let site = Site::new("navigate");
        let mut page = page_of(&site, BODY);
        step(&mut page, json!([{"eval": "rq(a)"}, {"wait": 100}]));
        assert!(page.pointer_lock_active());
        page.navigate(site.page("two.html", "<p>two</p>"));
        assert!(page.wait_until_loaded(Duration::from_secs(30)));
        assert!(!page.pointer_lock_wanted());
    });
}

/// The held modifier keys: the flags of the later input of the automation API (Playwright's
/// keyboard keeps them), and the repeat of a held key.
#[test]
fn held_modifiers_reach_the_later_events() {
    on_page_thread(|| {
        let site = Site::new("held");
        let html = "<!DOCTYPE html><body style='margin:0'><div id=a style='width:100px;height:50px'></div><script>\
            var L = []; for (const t of ['keydown','keyup']) addEventListener(t, function (e) { L.push(t + ' ' + e.key + ' ' + e.code + ' ' + e.location + ' S' + (+e.shiftKey) + 'C' + (+e.ctrlKey) + ' r' + (+e.repeat)); });\
            addEventListener('click', function (e) { L.push('click S' + (+e.shiftKey) + 'C' + (+e.ctrlKey)); });</script>";
        let mut page = page_of(&site, html);
        step(
            &mut page,
            json!([
                {"keydown": "ShiftRight"}, {"keydown": "ShiftRight"}, {"key": "a"}, {"click": "#a"},
                {"keydown": "Control"}, {"keyup": "ShiftRight"}, {"click": "#a", "modifiers": ["Alt"]}, {"keyup": "Control"}
            ]),
        );
        assert_eq!(page.held_modifiers(), Modifiers::NONE);
        assert_eq!(
            value(&mut page, "L"),
            json!([
                "keydown Shift ShiftRight 2 S1C0 r0",
                "keydown Shift ShiftRight 2 S1C0 r1",
                "keydown a KeyA 0 S1C0 r0",
                "keyup a KeyA 0 S1C0 r0",
                "click S1C0",
                "keydown Control ControlLeft 1 S1C1 r0",
                "keyup Shift ShiftRight 2 S0C1 r0",
                "keydown Alt AltLeft 1 S0C1 r0",
                "click S0C1",
                "keyup Alt AltLeft 1 S0C1 r0",
                "keyup Control ControlLeft 1 S0C0 r0"
            ])
        );
    });
}

/// The engine API: a modifier key goes down and up with the flags the host gives; it has no default
/// action (it scrolls nothing, types nothing), and `held_modifiers` follows.
#[test]
fn a_modifier_key_has_events_and_no_default_action() {
    on_page_thread(|| {
        let site = Site::new("no-default");
        let html = "<!DOCTYPE html><body style='margin:0'><input id=i><div style='height:3000px'></div><script>\
            var L = []; for (const t of ['keydown','keypress','keyup','input']) addEventListener(t, function (e) { L.push(t); });\
            document.getElementById('i').focus();</script>";
        let mut page = page_of(&site, html);
        let shift = Modifiers {
            shift: true,
            ..Modifiers::NONE
        };
        page.key_down(&Key::Shift(Side::Left), shift);
        assert_eq!(page.held_modifiers(), shift);
        assert!(page.modifier_key_held(&Key::Shift(Side::Left)));
        assert!(!page.modifier_key_held(&Key::Shift(Side::Right)));
        page.key_up(&Key::Shift(Side::Left), Modifiers::NONE);
        assert_eq!(page.held_modifiers(), Modifiers::NONE);
        assert_eq!(value(&mut page, "L"), json!(["keydown", "keyup"]));
        assert_eq!(
            value(&mut page, "document.getElementById('i').value"),
            json!("")
        );
        assert_eq!(value(&mut page, "scrollY"), json!(0));
    });
}
