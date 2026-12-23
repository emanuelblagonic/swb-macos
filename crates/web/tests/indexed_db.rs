//! `IndexedDB` in the GC stress mode (ADR 0169), where the collector runs at every
//! allocation: the cases of the engine's test (`crates/engine/tests/indexed_db/`), which run
//! in Chromium too. And what the collector does with connections and transactions.

#![allow(clippy::unwrap_used, reason = "the setup of test runtimes")]

mod common;

use std::collections::BTreeMap;

use common::{answer, load_in, on_big_stack};
use serde_json::json;
use swb_web::ClockMode;

const CASES: &str = include_str!("../../engine/tests/indexed_db/cases.js");
const CHROMIUM: &str = include_str!("../../engine/tests/indexed_db/cases.json");

fn page() -> String {
    format!("<!doctype html><body><script>{CASES}</script>")
}

#[test]
fn the_cases_under_gc_stress() {
    on_big_stack(|| {
        let mut rt = load_in(&page(), true, ClockMode::Virtual);
        let cases: BTreeMap<String, Vec<String>> = serde_json::from_str(CHROMIUM).unwrap();
        for (name, want) in cases {
            let got = answer(&mut rt, &format!("runCase('{name}')"));
            assert_eq!(got, json!(want), "{name}");
        }
    });
}

#[test]
fn a_connection_that_nothing_reaches_closes() {
    on_big_stack(|| {
        let mut rt = load_in(&page(), false, ClockMode::Virtual);
        answer(
            &mut rt,
            "var log = []; open('x', 1, (db) => db.createObjectStore('s')).then(() => 0)",
        );
        rt.collect();
        // The deletion needs all connections closed.
        let source = "{ const r = indexedDB.deleteDatabase('x'); \
            r.onblocked = () => log.push('blocked'); done(r).then(() => log) }";
        assert_eq!(answer(&mut rt, source), json!([]));
        // One that listens stays, and so does a transaction that works.
        let source = "{ open('y', 1, (db) => db.createObjectStore('s')).then((db) => { \
            db.onversionchange = () => log.push('change'); \
            db.transaction('s', 'readwrite').objectStore('s').put(1, 1).onsuccess = () => log.push('put'); \
            return 0; }) }";
        answer(&mut rt, source);
        rt.collect();
        let source = "{ const r = indexedDB.deleteDatabase('y'); \
            r.onblocked = () => log.push('blocked'); \
            new Promise((resolve) => setTimeout(() => resolve(log), 50)) }";
        assert_eq!(answer(&mut rt, source), json!(["put", "change", "blocked"]));
    });
}
