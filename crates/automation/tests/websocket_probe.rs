//! `WebSocket` and `CloseEvent` in windows and workers against Chromium 148 (M27 step 2, ADR
//! 0072): the cases of `tools/probes/websocket.json` run here against the simulated probe
//! server of `common/probe_site.rs`, with the WebSocket server of `common/probe_socket.rs`
//! (a Rust version of the case server's sockets), and each query is compared with the value
//! that Chromium gave (`crates/engine/tests/data/websocket.json`: `uv run --project tools
//! swbtools probe --json tools/probes/websocket.json`, two runs equal apart from ports and
//! the number of the case folder).
//!
//! `DEPARTURES` lists the queries where swb differs on purpose: the value that swb gives and
//! the reason. A query that is not in the list must be equal.

// Test helpers outside `#[test]` functions unwrap too.
#![allow(clippy::unwrap_used)]

mod common;

use common::probe_site::{Probe, every_case_has_chromium_values, family, normalize, open, query};
use serde_json::Value;

const PROBE: Probe = Probe {
    file: "tools/probes/websocket.json",
    chromium: "crates/engine/tests/data/websocket.json",
};

/// A part of a query's value where swb differs on purpose: (case, query index, JSON pointer
/// into the value (RFC 6901; `""` is the whole value), swb's value as JSON, why).
type Departure = (
    &'static str,
    usize,
    &'static str,
    &'static str,
    &'static str,
);

const WRONG_CLOSE_CODE: &str = "`tungstenite` answers a close frame with a code that no frame may have \
     (1005, 999) with its own close frame (1002, \"Protocol violation\"); Chromium sends 1002 \
     without a reason, or echoes 999. The page sees the same (error, then 1006)";

const DEPARTURES: &[Departure] = &[
    (
        "ws-constructor-urls",
        0,
        "/ws:~1~1a b~1",
        r#""SyntaxError: Failed to construct 'WebSocket': The URL 'ws://a b/' is invalid.""#,
        "swb's URL parser rejects a space in the host, as the URL standard says; Chromium \
         escapes it (`%20`)",
    ),
    (
        "ws-extensions",
        0,
        "/ext-deflate",
        r#"[["error:3:Event","close:3:1006:\"\":false"],""]"#,
        "swb offers no `permessage-deflate`, so a server that answers with it fails the \
         connection (Chromium accepts it; `extensions` shows it)",
    ),
    (
        "ws-invalid-frames",
        0,
        "/close_bad_code/2/0/3",
        "20",
        WRONG_CLOSE_CODE,
    ),
    (
        "ws-invalid-frames",
        0,
        "/close_bad_code/2/0/5",
        r#""Protocol violation""#,
        WRONG_CLOSE_CODE,
    ),
    (
        "ws-invalid-frames",
        0,
        "/close_low_code/2/0/3",
        "20",
        WRONG_CLOSE_CODE,
    ),
    (
        "ws-invalid-frames",
        0,
        "/close_low_code/2/0/4",
        "1002",
        WRONG_CLOSE_CODE,
    ),
    (
        "ws-invalid-frames",
        0,
        "/close_low_code/2/0/5",
        r#""Protocol violation""#,
        WRONG_CLOSE_CODE,
    ),
    (
        "ws-invalid-frames",
        0,
        "/close_bad_utf8/2/0/3",
        "29",
        "`tungstenite` reports invalid UTF-8 in a text frame and in a close frame as one error, \
         so swb gives the reason of the text frame",
    ),
    (
        "ws-invalid-frames",
        0,
        "/close_bad_utf8/2/0/5",
        r#""Invalid UTF-8 in text frame""#,
        "the same",
    ),
    (
        "ws-server-close",
        0,
        "/close-1005/2/0/3",
        "20",
        WRONG_CLOSE_CODE,
    ),
    (
        "ws-server-close",
        0,
        "/close-1005/2/0/5",
        r#""Protocol violation""#,
        WRONG_CLOSE_CODE,
    ),
];

/// The offer of Chromium's handshake that swb does not make (departure of every case that logs
/// the handshake): swb has no `permessage-deflate`, so its request has no
/// `Sec-WebSocket-Extensions` header and the server's log has none.
const DEFLATE: &str = "permessage-deflate; client_max_window_bits";

/// `text` with `case-` and digits (the folder of Chromium's case server) replaced by `case`.
fn case_folder(text: &str) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some(at) = rest.find("case-") {
        out.push_str(&rest[..at]);
        let digits = rest[at + 5..]
            .chars()
            .take_while(char::is_ascii_digit)
            .count();
        out.push_str(if digits > 0 { "case" } else { "case-" });
        rest = &rest[at + 5 + digits * usize::from(digits > 0)..];
    }
    out.push_str(rest);
    out
}

/// Chromium's value with the systematic differences applied: the case folder is `case` in the
/// simulated server (`case-N` in Chromium), the offer of `permessage-deflate` is missing
/// ([`DEFLATE`]), and `Accept-Language` is there.
fn adapted(chromium: &Value) -> Value {
    let text = case_folder(&normalize(chromium).to_string())
        .replace("case-N", "case")
        .replace(
            &format!("\"extensions\":\"{DEFLATE}\""),
            "\"extensions\":null",
        )
        .replace(&format!("\"ext\":\"{DEFLATE}\""), "\"ext\":null")
        .replace("\"sec-websocket-extensions\",", "")
        // The probe's headless Chromium 148 sends no `Accept-Language`; Chrome 159 and swb do.
        .replace(
            "\"accept-encoding\",\"cache-control\"",
            "\"accept-encoding\",\"accept-language\",\"cache-control\"",
        );
    serde_json::from_str(&text).unwrap()
}

/// The value that swb must give: Chromium's value with the departure rows of the query.
fn wanted(case: &str, index: usize, chromium: &Value) -> Value {
    let mut value = adapted(chromium);
    for row in DEPARTURES.iter().filter(|r| r.0 == case && r.1 == index) {
        let swb: Value = serde_json::from_str(row.3).unwrap();
        match value.pointer_mut(row.2) {
            Some(place) => *place = swb,
            None => panic!("{case} #{index}: no {} in {value}", row.2),
        }
    }
    value
}

/// The case with 15 s for each event that a script waits for (`until` of the
/// probe file, 3 s). A wait ends with its event, so the values do not change;
/// 3 s can be too short on a busy machine.
fn patient(case: &Value) -> Value {
    let text = case.to_string();
    let longer = text
        .replace("ms = 3000)", "ms = 15000)")
        .replace(", 3000)", ", 15000)");
    serde_json::from_str(&longer).unwrap()
}

/// Runs the case and compares each query with the wanted value.
fn check(probe: Probe, name: &str) -> Vec<String> {
    let case = patient(&probe.case(name));
    let mut page = open(&case);
    let want = probe.expected(name);
    let mut failures = Vec::new();
    for (index, q) in case["measure"].as_array().unwrap().iter().enumerate() {
        let source = q["js"].as_str().unwrap();
        let got = normalize(&query(&mut page, source, None));
        let expected = wanted(name, index, &want[index]);
        if got != expected {
            failures.push(format!(
                "{name} #{index}:\n  expected: {expected}\n  actual:   {got}"
            ));
        }
    }
    failures
}

family!(
    talk,
    PROBE,
    check,
    "ws-talk",
    "ws-event",
    "ws-binary",
    "ws-send",
    "ws-buffered",
    "ws-large"
);
family!(
    closing,
    PROBE,
    check,
    "ws-client-close",
    "ws-server-close",
    "ws-close-"
);
family!(
    handshakes,
    PROBE,
    check,
    "ws-handshake",
    "ws-subprotocols",
    "ws-no-answer",
    "ws-set-cookie",
    "ws-extensions",
    "ws-cross-origin"
);
family!(ends, PROBE, check, "ws-tcp-end", "ws-invalid-frames");
family!(
    messages,
    PROBE,
    check,
    "ws-server-messages",
    "ws-split",
    "ws-ping",
    "ws-order"
);
family!(
    api,
    PROBE,
    check,
    "ws-constructor",
    "ws-call-errors",
    "ws-blocked-ports"
);
family!(
    lives,
    PROBE,
    check,
    "ws-in-a-worker",
    "ws-worker-terminate",
    "ws-socket-in",
    "ws-reload"
);

every_case_has_chromium_values!(PROBE);
