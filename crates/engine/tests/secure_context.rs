//! `isSecureContext` and the names that `[SecureContext]` hides, in pages, frames and workers
//! (M22 step 4, ADR 0059), against Chromium 148.
//!
//! Three sites, `http://insecure.test/`, `https://secure.test/` and `http://localhost:8000/`,
//! serve the same page (`data/secure-context-sites.json`). Its scripts make the frames and
//! the workers of the cases (a child of each scheme and a grandchild, `about:blank`, `data:`,
//! `srcdoc`, `blob:`, a sandboxed `https:` frame, workers from a Blob, a `data:` URL, a file
//! and a worker that makes a worker) and keep what each one sees in `R`. Chromium's `R`
//! (`data/secure-context.json`) is from `swbtools replay` of the three sites as fixtures, three
//! equal runs. To make a fixture of a site again: `manifest.json` has one entry for each URL of
//! `pages` (`{"method": "GET", "url", "status": 200, "headers": [["content-type", ...]],
//! "body": "files/NAME"}`), `fixture.json` has `url`, `captured`, `viewport`, `chromium` and
//! `"javascript": true`; then `swbtools replay NAME --steps WAIT.json --record
//! 'JSON.stringify(R)'` with `[[{"wait": 1500}]]` as the steps. The keys that Chromium lacks are
//! not compared: Chromium blocks an `http:` frame in an `https:` page (mixed content), swb does
//! not.

#![allow(clippy::unwrap_used, clippy::expect_used, reason = "a test program")]

use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

use serde_json::Value;
use swb_engine::{Size, Url};
use swb_net::{Fetcher, Headers, NetError, Request, Response};

mod common;
use common::{evaluate_json, json_differences, new_page, on_page_thread};

/// The sites: URL to content type and body.
struct Sites(HashMap<String, (String, String)>);

impl Fetcher for Sites {
    fn fetch(&self, request: &Request) -> Result<Response, NetError> {
        if request.url.scheme() == "data" {
            let (kind, body) = swb_net::decode_data_url(&request.url).unwrap();
            return Ok(Response {
                url: request.url.clone(),
                status: 200,
                headers: [("content-type", kind.essence.as_str())]
                    .into_iter()
                    .collect(),
                body,
                redirected: false,
            });
        }
        let found = self.0.get(request.url.as_str());
        Ok(Response {
            url: request.url.clone(),
            status: if found.is_some() { 200 } else { 404 },
            headers: [(
                "content-type",
                found.map_or("text/plain", |(kind, _)| kind.as_str()),
            )]
            .into_iter()
            .collect::<Headers>(),
            body: found.map_or_else(Vec::new, |(_, body)| body.clone().into_bytes()),
            redirected: false,
        })
    }
}

fn sites() -> (Arc<Sites>, Value, Value) {
    let data: Value = serde_json::from_str(include_str!("data/secure-context-sites.json")).unwrap();
    let pages = data["pages"]
        .as_object()
        .unwrap()
        .iter()
        .map(|(url, entry)| {
            (
                url.clone(),
                (
                    entry[0].as_str().unwrap().to_owned(),
                    entry[1].as_str().unwrap().to_owned(),
                ),
            )
        })
        .collect();
    let chromium = serde_json::from_str(include_str!("data/secure-context.json")).unwrap();
    (Arc::new(Sites(pages)), data["tops"].clone(), chromium)
}

/// Opens `top` and waits until `R` has the keys that Chromium's has; returns `R`.
fn collect(site: Arc<Sites>, top: &str, keys: &[String]) -> Value {
    let mut page = new_page(site, 2, Size::new(400.0, 300.0));
    page.set_javascript(true);
    page.navigate(Url::parse(top).unwrap());
    assert!(page.wait_until_loaded(Duration::from_secs(120)));
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        page.run_event_loop(Duration::from_millis(5), Duration::from_secs(120));
        let seen = evaluate_json(&mut page, "JSON.stringify(R)");
        let seen: Value =
            serde_json::from_str(seen.as_str().unwrap_or("{}")).unwrap_or(Value::Null);
        if keys.iter().all(|k| seen.get(k).is_some()) || Instant::now() > deadline {
            eprintln!("{top}: {seen}\n{:?}", page.console_messages());
            return seen;
        }
    }
}

#[test]
fn frames_and_workers_have_chromiums_secure_context() {
    let (site, tops, chromium) = sites();
    let mut failures = Vec::new();
    for (name, top) in tops.as_object().unwrap() {
        let expected = chromium[name].clone();
        let keys: Vec<String> = expected.as_object().unwrap().keys().cloned().collect();
        let (site, top) = (Arc::clone(&site), top.as_str().unwrap().to_owned());
        let seen = {
            let keys = keys.clone();
            on_page_thread(move || collect(site, &top, &keys))
        };
        // Only the keys that Chromium has.
        let seen: serde_json::Map<String, Value> = seen
            .as_object()
            .cloned()
            .unwrap_or_default()
            .into_iter()
            .filter(|(k, _)| keys.contains(k))
            .collect();
        let mut differences = Vec::new();
        json_differences("", &Value::Object(seen), &expected, &mut differences);
        for (path, what) in differences {
            failures.push(format!("{name}{path}: {what}"));
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}
