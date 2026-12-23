//! `IndexedDB` in pages, frames and workers (ADR 0169). The cases of `indexed_db/cases.js`
//! run in Chromium too; `indexed_db/cases.json` has its lines (version 159, docs/testing.md
//! "`IndexedDB`").

#![allow(clippy::unwrap_used, reason = "a test program")]

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::sync::Arc;
use std::time::{Duration, Instant};

use serde_json::{Value as Json, json};
use swb_engine::{ClockMode, Databases, Page, PageClock, Size, Url};
use swb_net::{Fetcher, NetError, Request, Response};

mod common;
use common::{evaluate_json, html_response, new_page, on_page_thread};

const PATIENCE: Duration = Duration::from_secs(60);

/// The names of the cases in the order of the file, with the lines of Chromium.
fn chromium() -> BTreeMap<String, Vec<String>> {
    serde_json::from_str(include_str!("indexed_db/cases.json")).unwrap()
}

/// Serves the cases at every path of `http://localhost` and `http://other.localhost`, two sites;
/// `/w.js` is the script of a worker.
struct Site;

const CASES: &str = include_str!("indexed_db/cases.js");

/// The script of `/ask.html`: tells its parent what it may do.
const ASK: &str = "indexedDB.databases().then((l) => l.length, show).then((list) => \
    parent.postMessage([attempt(() => indexedDB.open('x')), String(list), \
        attempt(() => indexedDB.cmp(1, 2))], '*'))";

/// The script of `/workers.html`: tells its parent what it and its workers see.
const WORKERS: &str =
    "see().then(async (own) => parent.postMessage([own, ...await workers()], '*'))";

/// Script of all pages: `see()` is what an agent sees of the databases of its storage key,
/// `workers()` what the workers of the page see: from a URL, from a blob, from a blob in the
/// worker of a blob, and from a `data:` URL.
const SEE: &str = r#"
const see = async () => {
  try {
    const list = (await indexedDB.databases()).map((d) => d.name).join();
    const { usage } = await navigator.storage.estimate();
    const denied = attempt(() => { indexedDB.deleteDatabase('none'); return 0; });
    return `${list} ${usage > 0} ${denied}`;
  } catch (e) { return `${e.name} ${attempt(() => indexedDB.deleteDatabase('none')).split(':')[0]}`; }
};
const answer = (w) => new Promise((resolve) => { w.onmessage = (e) => resolve(e.data); });
const code = (more) => `const attempt = ${attempt}, show = ${show}; const see = ${see}; ${more}`;
const blob = (text) => URL.createObjectURL(new Blob([text]));
const LAST = "see().then((v) => postMessage(v))";
const workers = async () => {
  const byUrl = new Worker('/w.js'); byUrl.postMessage(`(${see})()`);
  const inner = JSON.stringify(code(LAST));
  const nested = `const w = new Worker(URL.createObjectURL(new Blob([${inner}]))); w.onmessage = (e) => postMessage(e.data)`;
  const list = [byUrl, new Worker(blob(code(LAST))), new Worker(blob(nested)),
    new Worker('data:text/javascript,' + encodeURIComponent(code(LAST)))];
  return Promise.all(list.map(answer));
};
"#;

/// The script of the workers: runs what it gets, and sends the value back.
const WORKER: &str = "onmessage = async (e) => { \
    try { postMessage(await (0, eval)(e.data)); } catch (e) { postMessage(String(e)); } }";

impl Fetcher for Site {
    fn fetch(&self, request: &Request) -> Result<Response, NetError> {
        let script = request.url.path() == "/w.js";
        let body = if script {
            format!("{CASES}\n{WORKER}")
        } else {
            let ask = match request.url.path() {
                "/ask.html" => ASK,
                "/workers.html" => WORKERS,
                _ => "",
            };
            format!(
                "<!doctype html><meta charset=utf-8><body><script>{CASES}\n{SEE}\n{ask}</script>"
            )
        };
        // The cases have a function `open`, which hides that of the window.
        let body = if request.url.path() == "/window.html" {
            "<!doctype html>".to_owned()
        } else {
            body
        };
        let mut response = html_response(request, 200, body.into_bytes());
        if script {
            response.headers = [("content-type", "text/javascript")].into_iter().collect();
        }
        Ok(response)
    }
}

fn page_with(mode: ClockMode, configure: impl FnOnce(&mut Page)) -> Page {
    let mut page = new_page(Arc::new(Site), 2, Size::new(400.0, 300.0));
    page.set_javascript(true);
    page.set_clock(PageClock::new(mode, None));
    configure(&mut page);
    page.navigate(Url::parse("http://localhost/page.html").unwrap());
    assert!(page.wait_until_loaded(PATIENCE));
    page
}

fn page(mode: ClockMode) -> Page {
    page_with(mode, |_| {})
}

/// The lines of the case `name` in `page`.
fn lines(page: &mut Page, name: &str) -> Vec<String> {
    let value = evaluate_json(page, &format!("runCase('{name}')"));
    serde_json::from_value(value.clone()).unwrap_or_else(|_| vec![value.to_string()])
}

/// The lines of the cases that differ from those of Chromium.
fn differences(mut run: impl FnMut(&str) -> Vec<String>) -> String {
    let mut text = String::new();
    for (name, want) in chromium() {
        let got = run(&name);
        for at in 0..want.len().max(got.len()) {
            let (want, got) = (want.get(at), got.get(at));
            if want != got {
                let none = "(none)".to_owned();
                let _ = write!(
                    text,
                    "{name} {at}\n  Chromium: {}\n  swb:      {}\n",
                    want.unwrap_or(&none),
                    got.unwrap_or(&none)
                );
            }
        }
    }
    text
}

#[test]
fn the_cases_are_as_in_chromium() {
    on_page_thread(|| {
        let mut page = page(ClockMode::Virtual);
        let text = differences(|name| lines(&mut page, name));
        assert!(text.is_empty(), "{text}");
    });
}

/// Starts the worker `w` in `page`; `ask(source)` is the value of `source` in it.
const START_WORKER: &str = "var w = new Worker('/w.js'), ask = (source) => \
    new Promise((resolve) => { w.onmessage = (e) => resolve(e.data); w.postMessage(source); }); 0";

#[test]
fn the_cases_run_in_a_worker() {
    on_page_thread(|| {
        for mode in [ClockMode::Virtual, ClockMode::Real] {
            let mut page = page(mode);
            evaluate_json(&mut page, START_WORKER);
            let text = differences(|name| {
                let source = format!("ask(\"runCase('{name}')\")");
                let value = evaluate_json(&mut page, &source);
                serde_json::from_value(value.clone()).unwrap_or_else(|_| vec![value.to_string()])
            });
            assert!(text.is_empty(), "{mode:?}\n{text}");
        }
    });
}

// ----- Several connections -----

/// Lets the pages run until `source` is true in the first one.
fn until_all(pages: &mut [&mut Page], source: &str) {
    let end = Instant::now() + PATIENCE;
    while evaluate_json(pages[0], source) != json!(true) {
        for page in &mut *pages {
            page.process_network();
            page.pump();
        }
        let log = evaluate_json(pages[0], "globalThis.log ?? null");
        assert!(Instant::now() < end, "{source}: {log}");
        std::thread::sleep(Duration::from_millis(1));
    }
}

/// The value of `source`, a promise too.
fn value(page: &mut Page, source: &str) -> Json {
    evaluate_json(page, source)
}

/// Script: opens `x` in `db`, whose events go to `log`.
const OPEN: &str = "var log = [], db; open('x', 1, (db) => db.createObjectStore('s')).then((d) => { \
    db = d; db.onversionchange = (e) => { log.push(`change ${e.oldVersion} ${e.newVersion}`); \
        if (globalThis.polite) db.close(); }; }); 0";

#[test]
fn tabs_have_the_same_databases() {
    on_page_thread(|| {
        let databases = swb_engine::databases_in_memory();
        let tab = || page_with(ClockMode::Real, |page| page.set_databases(&databases));
        let (mut one, mut two) = (tab(), tab());
        value(&mut one, OPEN);
        until_all(&mut [&mut one], "db !== undefined");
        value(&mut two, OPEN);
        until_all(&mut [&mut two, &mut one], "db !== undefined");
        // A write in one tab is there in the other.
        value(
            &mut one,
            "{ const tx = db.transaction('s', 'readwrite'); tx.objectStore('s').put('a', 1); end(tx) }",
        );
        assert_eq!(
            value(
                &mut two,
                "done(db.transaction('s').objectStore('s').get(1))"
            ),
            json!("a")
        );
        // A writer in one tab waits for the one in the other.
        value(
            &mut one,
            "var hold = true, tx = db.transaction('s', 'readwrite'); (function more() { \
                tx.objectStore('s').get(1).onsuccess = () => { if (hold) more(); }; })(); 0",
        );
        value(
            &mut two,
            "var got = null; done(db.transaction('s').objectStore('s').get(1)).then((v) => got = v); 0",
        );
        for _ in 0..50 {
            two.pump();
            one.pump();
        }
        assert_eq!(value(&mut two, "got"), json!(null));
        value(&mut one, "hold = false; 0");
        until_all(&mut [&mut two, &mut one], "got === 'a'");
        // A new version: the first tab closes, the second does not at first.
        value(&mut one, "globalThis.polite = true; 0");
        let mut three = tab();
        value(
            &mut three,
            "var log = [], open3 = indexedDB.open('x', 2); \
             open3.onblocked = (e) => log.push(`blocked ${e.oldVersion} ${e.newVersion}`); \
             open3.onupgradeneeded = () => log.push('upgrade'); \
             open3.onsuccess = () => log.push('open'); 0",
        );
        until_all(&mut [&mut three, &mut one, &mut two], "log.length > 0");
        assert_eq!(value(&mut three, "log"), json!(["blocked 1 2"]));
        assert_eq!(value(&mut one, "log"), json!(["change 1 2"]));
        assert_eq!(value(&mut two, "log"), json!(["change 1 2"]));
        // The end of a tab closes its connections.
        drop(two);
        until_all(&mut [&mut three, &mut one], "log.length === 3");
        assert_eq!(
            value(&mut three, "log"),
            json!(["blocked 1 2", "upgrade", "open"])
        );
        // The user removes the data.
        value(
            &mut three,
            "log = []; open3.result.onclose = () => log.push('close'); 0",
        );
        databases.clear();
        until_all(&mut [&mut three], "log.length > 0");
        assert_eq!(value(&mut three, "log"), json!(["close"]));
        assert_eq!(value(&mut three, "indexedDB.databases()"), json!([]));
    });
}

#[test]
fn a_page_and_its_worker_share_a_database() {
    on_page_thread(|| {
        for mode in [ClockMode::Virtual, ClockMode::Real] {
            let mut page = page(mode);
            value(&mut page, START_WORKER);
            value(&mut page, OPEN);
            until_all(&mut [&mut page], "db !== undefined");
            let source = "ask(`open('x').then((d) => { globalThis.db = d; \
                const tx = d.transaction('s', 'readwrite'); \
                tx.objectStore('s').put(new Blob(['ab']), 'w'); return end(tx); })`)";
            assert_eq!(value(&mut page, source), json!("complete"));
            assert_eq!(
                value(
                    &mut page,
                    "done(db.transaction('s').objectStore('s').get('w')).then((b) => b.text())"
                ),
                json!("ab")
            );
            // The worker holds its connection until it ends.
            value(
                &mut page,
                "db.close(); var gone = indexedDB.deleteDatabase('x'); \
                 gone.onblocked = () => log.push('blocked'); \
                 gone.onsuccess = (e) => log.push(`gone ${e.oldVersion}`); 0",
            );
            until_all(&mut [&mut page], "log.length === 1");
            value(&mut page, "w.terminate(); 0");
            until_all(&mut [&mut page], "log.length === 2");
            assert_eq!(value(&mut page, "log"), json!(["blocked", "gone 1"]));
        }
    });
}

#[test]
fn frames_have_the_databases_of_their_origin() {
    on_page_thread(|| {
        let mut page = page(ClockMode::Virtual);
        value(
            &mut page,
            "var frame = (attributes) => new Promise((resolve) => { \
                const f = document.createElement('iframe'); Object.assign(f, attributes); \
                f.onload = () => resolve(f); document.body.append(f); }); 0",
        );
        value(&mut page, OPEN);
        // A frame of the same origin, whose removal closes its connection.
        value(
            &mut page,
            "frame({ src: '/f.html' }).then((f) => { globalThis.f = f; return f.contentWindow.eval( \
                `open('x').then((d) => { globalThis.db = d; d.transaction('s').objectStore('s').get(1); })`); }) \
                .then(() => 0)",
        );
        value(
            &mut page,
            "db.close(); var gone = indexedDB.deleteDatabase('x'); \
             gone.onblocked = () => { log.push('blocked'); f.remove(); }; \
             gone.onsuccess = () => log.push('gone'); 0",
        );
        until_all(&mut [&mut page], "log.length === 2");
        assert_eq!(value(&mut page, "log"), json!(["blocked", "gone"]));
        // Another origin has other databases, and an opaque one none.
        value(
            &mut page,
            "var said = []; onmessage = (e) => said.push(e.data); \
             open('mine', 1).then(() => frame({ src: 'http://other.localhost/ask.html' })) \
                .then(() => frame({ sandbox: 'allow-scripts', src: '/ask.html' })); 0",
        );
        until_all(&mut [&mut page], "said.length === 2");
        let denied = "is denied in this context.";
        assert_eq!(
            value(&mut page, "said"),
            json!([
                ["[object IDBOpenDBRequest]", "0", "-1"],
                [
                    format!(
                        "SecurityError: Failed to execute 'open' on 'IDBFactory': access to the Indexed Database API {denied}"
                    ),
                    format!(
                        "SecurityError: Failed to execute 'databases' on 'IDBFactory': Access to the IndexedDB API {denied}"
                    ),
                    "-1"
                ],
            ])
        );
    });
}

/// The documents of a page have the same databases; the end of a document ends its
/// transactions and closes its connections.
#[test]
fn a_reload_keeps_the_databases() {
    on_page_thread(|| {
        for mode in [ClockMode::Virtual, ClockMode::Real] {
            let mut page = page(mode);
            let source = "open('x', 1, (db) => db.createObjectStore('s').put('a', 1)).then((d) => { \
                globalThis.db = d; \
                (function more(r) { r.onsuccess = () => more(r.source.get(1)); })( \
                    d.transaction('s', 'readwrite').objectStore('s').put('b', 1)); return 0; })";
            assert_eq!(value(&mut page, source), json!(0));
            page.navigate(Url::parse("http://localhost/page.html").unwrap());
            assert!(page.wait_until_loaded(PATIENCE));
            // The old connection does not block the new version.
            let source = "open('x', 2, () => 0).then((d) => { globalThis.db = d; \
                return done(d.transaction('s').objectStore('s').get(1)); })";
            assert_eq!(value(&mut page, source), json!("a"), "{mode:?}");
        }
    });
}

/// A worker has the storage key of its creator: the partition of a frame, the origin of the
/// creator for a `blob:` URL, and none for a `data:` URL and in a sandbox.
#[test]
fn workers_have_the_storage_key_of_their_creator() {
    on_page_thread(|| {
        let databases = swb_engine::databases_in_memory();
        let load = |url: &str| {
            let mut page = page_with(ClockMode::Real, |page| page.set_databases(&databases));
            page.navigate(Url::parse(url).unwrap());
            assert!(page.wait_until_loaded(PATIENCE));
            page
        };
        let make = "open('first', 1).then((db) => { globalThis.db = db; return 0; })";
        // Both sites have a database as first parties.
        let mut other = load("http://other.localhost/page.html");
        value(&mut other, make);
        let refused = "SecurityError SecurityError";
        let sees = "first true 0";
        let all = json!([sees, sees, sees, refused]);
        assert_eq!(value(&mut other, "workers()"), all);
        // In a frame under another site the other site has another storage key.
        let mut page = load("http://localhost/page.html");
        let frame = |attributes: &str| {
            format!(
                "new Promise((resolve) => {{ const f = document.createElement('iframe'); \
                    Object.assign(f, {attributes}); onmessage = (e) => resolve(e.data); \
                    document.body.append(f); }})"
            )
        };
        let third = frame("{ src: 'http://other.localhost/workers.html' }");
        let said = value(&mut page, &third);
        let sees = " false 0";
        assert_eq!(said, json!([sees, sees, sees, sees, refused]));
        // A frame of the same site has the databases of the page.
        value(&mut page, make);
        let own = value(&mut page, &frame("{ src: '/workers.html' }"));
        let sees = "first true 0";
        assert_eq!(own, json!([sees, sees, sees, sees, refused]));
        // A sandbox has none. Its worker from a URL fails, so that one is not asked.
        let source = "`<script>${SCRIPT}</` + `script>`";
        let script = "const only = (w) => new Promise((r) => { w.onmessage = (e) => r(e.data); }); \
            see().then(async (own) => parent.postMessage([own, await only(new Worker(blob(code(LAST))))], '*'))";
        value(
            &mut page,
            &format!(
                "var SCRIPT = document.querySelector('script').textContent + {}; 0",
                json!(script)
            ),
        );
        let sandbox = frame(&format!("{{ sandbox: 'allow-scripts', srcdoc: {source} }}"));
        assert_eq!(value(&mut page, &sandbox), json!([refused, refused]));
    });
}

/// The front end gives a window that a page opened the databases of all tabs.
#[test]
fn an_opened_window_has_the_databases_of_its_opener() {
    on_page_thread(|| {
        let databases = swb_engine::databases_in_memory();
        let windows = swb_engine::WindowGroup::default();
        let configure = |page: &mut Page| {
            page.set_databases(&databases);
            page.set_opens_windows(true);
            page.set_window_group(&windows);
        };
        let mut opener = page_with(ClockMode::Real, configure);
        opener.navigate(Url::parse("http://localhost/window.html").unwrap());
        assert!(opener.wait_until_loaded(PATIENCE));
        value(
            &mut opener,
            "var log = [], db, request = indexedDB.open('x', 1); request.onsuccess = () => { \
                db = request.result; db.onversionchange = (e) => { \
                    log.push(`change ${e.oldVersion} ${e.newVersion}`); db.close(); }; }; 0",
        );
        until_all(&mut [&mut opener], "db !== undefined");
        let opened = value(&mut opener, "(window.w = open('/window.html')) !== null");
        assert_eq!(opened, json!(true));
        opener.pump();
        let window = opener.take_new_windows().remove(0);
        let mut opened = new_page(Arc::new(Site), 2, Size::new(400.0, 300.0));
        opened.set_javascript(true);
        opened.set_clock(PageClock::new(ClockMode::Real, None));
        configure(&mut opened);
        opened.load_new_window(window);
        assert!(opened.wait_until_loaded(PATIENCE));
        value(
            &mut opened,
            "var log = [], request = indexedDB.open('x', 2); \
             request.onupgradeneeded = (e) => log.push(`upgrade ${e.oldVersion}`); 0",
        );
        until_all(&mut [&mut opened, &mut opener], "log.length === 1");
        assert_eq!(value(&mut opened, "log"), json!(["upgrade 1"]));
        assert_eq!(value(&mut opener, "log"), json!(["change 1 2"]));
    });
}

// ----- The profile -----

/// A folder that goes with the value.
struct Folder(std::path::PathBuf);

impl Folder {
    fn new(name: &str) -> Folder {
        let dir = std::env::temp_dir().join(format!("swb-idb-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        Folder(dir)
    }

    fn open(&self) -> Databases {
        swb_engine::databases_in_folder(self.0.clone())
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[test]
fn databases_stay_on_the_disk() {
    on_page_thread(|| {
        let folder = Folder::new("disk");
        let load = |databases: &Databases| {
            page_with(ClockMode::Real, |page| page.set_databases(databases))
        };
        let databases = folder.open();
        let mut page = load(&databases);
        let write = "open('x', 3, (db) => db.createObjectStore('s', { keyPath: 'id' }).createIndex('i', 'n')) \
            .then((db) => { const tx = db.transaction('s', 'readwrite'), s = tx.objectStore('s'); \
                for (let id = 0; id < 100; id++) s.put({ id, n: -id, blob: new Blob(['b' + id]), \
                    list: new Map([[1, new Date(id)]]) }); \
                globalThis.db = db; return end(tx); })";
        assert_eq!(value(&mut page, write), json!("complete"));
        // What is not committed does not come back.
        value(
            &mut page,
            "db.transaction('s', 'readwrite').objectStore('s').clear().onsuccess = \
             function more(e) { e.target.source.get(1).onsuccess = more; }; 0",
        );
        drop(page);
        databases.flush();
        drop(databases);
        let databases = folder.open();
        let mut page = load(&databases);
        let read = "open('x').then(async (db) => { globalThis.db = db; \
            const i = db.transaction('s').objectStore('s').index('i'); const v = await done(i.get(-7)); \
            return [db.version, show(await done(i.count())), show(v), await v.blob.text()]; })";
        let want = json!([
            3,
            "100",
            "{id: 7, n: -7, blob: Blob(, 2), list: Map{[1, Date(7)]}}",
            "b7"
        ]);
        assert_eq!(value(&mut page, read), want);
        // The user removes the data of the sites.
        databases.clear();
        databases.flush();
        assert_eq!(value(&mut page, "indexedDB.databases()"), json!([]));
        drop((page, databases));
        let mut page = load(&folder.open());
        assert_eq!(value(&mut page, "indexedDB.databases()"), json!([]));
    });
}

// ----- Hostile pages -----

#[test]
fn hostile_pages() {
    on_page_thread(|| {
        let mut page = page(ClockMode::Virtual);
        let started = Instant::now();
        // Many stores, records and open cursors.
        let source = "open('big', 1, (db) => { for (let i = 0; i < 100000; i++) db.createObjectStore('s' + i); }) \
            .then((db) => { globalThis.db = db; return [db.objectStoreNames.length, db.objectStoreNames.contains('s99999')]; })";
        assert_eq!(value(&mut page, source), json!([100_000, true]));
        let source = "{ const tx = db.transaction('s1', 'readwrite'), s = tx.objectStore('s1'); \
            for (let i = 0; i < 100000; i++) s.put(i, i); end(tx) }";
        assert_eq!(value(&mut page, source), json!("complete"));
        let source = "{ let open = 0; const tx = db.transaction('s1'), s = tx.objectStore('s1'), all = []; \
            for (let i = 0; i < 100000; i++) { const r = s.openCursor(i); all.push(r); r.onsuccess = () => { if (r.result.key === i) open++; }; } \
            end(tx).then((e) => [e, open]) }";
        assert_eq!(value(&mut page, source), json!(["complete", 100_000]));
        // Transactions that never end, and a hundred thousand that do.
        let source = "{ const all = []; for (let i = 0; i < 100000; i++) all.push(end(db.transaction('s1'))); \
            Promise.all(all).then((l) => l.length) }";
        assert_eq!(value(&mut page, source), json!(100_000));
        value(
            &mut page,
            "(function more(tx) { tx.objectStore('s2').get(1).onsuccess = () => more(tx); })(db.transaction('s2')); 0",
        );
        assert_eq!(
            value(
                &mut page,
                "done(db.transaction('s3').objectStore('s3').get(1)).then(show)"
            ),
            json!("undefined")
        );
        log::info!("the large cases took {:?}", started.elapsed());
        // Keys: arrays in arrays, a cycle, the same array often, getters.
        let source = "(() => { const deep = (n) => { let k = []; for (let i = 1; i < n; i++) k = [k]; return k; }; \
            const cycle = []; cycle.push(cycle); let wide = [1]; for (let i = 0; i < 40; i++) wide = [wide, wide]; \
            const moving = [1, 2, 3]; Object.defineProperty(moving, 1, { enumerable: true, get() { moving.length = 0; return 5; } }); \
            const throwing = [1]; Object.defineProperty(throwing, 0, { get() { throw new Error('mine'); } }); \
            return [deep(2000), deep(2001), deep(100000), cycle, wide, moving, throwing, [, 1]].map((k) => { const v = attempt(() => indexedDB.cmp(k, 1)); return v.split(':')[0]; }); })()";
        assert_eq!(
            value(&mut page, source),
            json!([
                "1",
                "DataError",
                "DataError",
                "DataError",
                "DataError",
                "DataError",
                "Error",
                "DataError"
            ])
        );
        // Getters that end the transaction or delete the store.
        let source = "{ const tx = db.transaction('s1', 'readwrite'), s = tx.objectStore('s1'), out = []; \
            const key = (f) => { const k = [1]; Object.defineProperty(k, 0, { get() { f(); return 1; } }); return k; }; \
            out.push(attempt(() => s.put(1, key(() => tx.commit())))); \
            const tx2 = db.transaction('s1', 'readwrite'); out.push(attempt(() => tx2.objectStore('s1').get(key(() => tx2.abort())))); \
            Promise.all([end(tx), end(tx2)]).then((l) => [...out, ...l]) }";
        assert_eq!(
            value(&mut page, source),
            json!([
                "TransactionInactiveError: Failed to execute 'put' on 'IDBObjectStore': The transaction has finished.",
                "[object IDBRequest]",
                "complete",
                "abort"
            ])
        );
        // More than the budget.
        let source = "open('full', 1, (db) => db.createObjectStore('s')).then(async (db) => { \
            const chunk = 'x'.repeat(20 << 20); let n = 0; \
            for (; n < 100; n++) { const tx = db.transaction('s', 'readwrite'), r = tx.objectStore('s').put(chunk, n); \
                r.onerror = () => 0; if (await end(tx) !== 'complete') { globalThis.why = tx.error.name; break; } } \
            const full = await navigator.storage.estimate(); \
            db.close(); await done(indexedDB.deleteDatabase('full')); \
            const { usage } = await navigator.storage.estimate(); \
            return [n > 5 && n < 100, globalThis.why, full.usage <= full.quota, full.usage - usage > n * (20 << 20)]; })";
        assert_eq!(
            value(&mut page, source),
            json!([true, "QuotaExceededError", true, true])
        );
    });
}
