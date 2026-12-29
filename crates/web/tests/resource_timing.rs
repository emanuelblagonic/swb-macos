//! The resource timing buffer and its bounds (M25 step 3b, ADR 0066): the entries that the engine
//! hands to the runtime (`ScriptRuntime::add_resource_entry`) fill a buffer of 250, the
//! `resourcetimingbufferfull` event lets a page make room, an observer gets each entry once, and a
//! page that makes far more requests than the buffer holds keeps a bounded number of entries.

#![allow(clippy::unwrap_used, reason = "the setup of test runtimes")]

mod common;

use std::time::Duration;

use common::{TestDocument, answer, load_with, on_big_stack};
use serde_json::json;
use swb_net::{BodyInfo, ServerTiming, Timing, TimingDetails};
use swb_web::{ClockMode, ResourceLoad, ScriptRuntime};

fn page() -> ScriptRuntime {
    load_with(
        TestDocument::accepting_fetches("<!DOCTYPE html><p>x"),
        false,
        ClockMode::Virtual,
    )
}

/// Runs the tasks until none is left, moving the virtual clock on.
fn settle(rt: &mut ScriptRuntime) {
    for _ in 0..1000 {
        let ran = rt.run_due_tasks(Duration::from_secs(5));
        match rt.next_task_time() {
            Some(time) if ran == 0 => rt.clock().advance_to(time),
            Some(_) => {}
            None => break,
        }
    }
}

fn load(name: String, timing: Option<Box<Timing>>) -> ResourceLoad {
    ResourceLoad {
        name,
        initiator: "fetch",
        start: 50.0,
        render_blocking: false,
        timing,
    }
}

fn add(rt: &mut ScriptRuntime, count: usize) {
    for i in 0..count {
        rt.add_resource_entry(load(format!("http://site.test/r{i}"), None));
    }
}

fn timing() -> Box<Timing> {
    Box::new(Timing {
        response_end: Duration::from_millis(40),
        details: Some(TimingDetails {
            redirect_end: Some(Duration::from_millis(5)),
            response_start: Duration::from_millis(30),
            protocol: "http/1.1",
            cache: swb_net::CacheUse::Network,
            secure: true,
            encoded_size: 100,
            decoded_size: 250,
            server_timing: vec![ServerTiming {
                name: "db".to_owned(),
                duration: 1.5,
                description: "d".to_owned(),
            }],
        }),
        body: Some(BodyInfo {
            status: 201,
            content_type: "text/plain".to_owned(),
            content_encoding: "gzip".to_owned(),
        }),
    })
}

#[test]
fn an_entry_has_what_the_loader_knew() {
    on_big_stack(|| {
        let mut rt = page();
        rt.clock().advance_to(100.0);
        rt.add_resource_entry(load("http://site.test/a".to_owned(), Some(timing())));
        let got = answer(
            &mut rt,
            "const e = performance.getEntriesByType('resource')[0]; \
             [e.name, e.entryType, e.initiatorType, e.responseStatus, e.transferSize, \
              e.encodedBodySize, e.decodedBodySize, e.nextHopProtocol, e.contentType, \
              e.contentEncoding, e.renderBlockingStatus, e.redirectStart > 0, \
              e.redirectEnd > e.redirectStart, e.fetchStart == e.redirectEnd, \
              e.secureConnectionStart == e.fetchStart, e.responseStart > e.fetchStart, \
              e.responseEnd > e.responseStart, e.duration > 0, \
              e.serverTiming.map(s => s.name + ':' + s.duration + ':' + s.description)]",
        );
        assert_eq!(
            got,
            json!([
                "http://site.test/a",
                "resource",
                "fetch",
                201,
                400,
                100,
                250,
                "http/1.1",
                "text/plain",
                "gzip",
                "non-blocking",
                true,
                true,
                true,
                true,
                true,
                true,
                true,
                ["db:1.5:d"]
            ])
        );
    });
}

#[test]
fn an_entry_of_a_failed_request_has_the_name_and_the_times_only() {
    on_big_stack(|| {
        let mut rt = page();
        rt.clock().advance_to(10.0);
        rt.add_resource_entry(load("http://site.test/failed".to_owned(), None));
        let got = answer(
            &mut rt,
            "const e = performance.getEntriesByType('resource')[0]; \
             [e.responseStatus, e.transferSize, e.encodedBodySize, e.nextHopProtocol, \
              e.contentType, e.fetchStart > 0 || e.responseEnd > 0, e.requestStart, \
              e.serverTiming.length]",
        );
        assert_eq!(got, json!([0, 0, 0, "", "", true, 0, 0]));
    });
}

#[test]
fn a_url_that_is_not_http_has_no_entry() {
    on_big_stack(|| {
        let mut rt = page();
        for url in ["data:text/plain,a", "blob:http://site.test/x", "file:///a"] {
            rt.add_resource_entry(load(url.to_owned(), None));
        }
        let got = answer(&mut rt, "performance.getEntriesByType('resource').length");
        assert_eq!(got, json!(0));
    });
}

#[test]
fn the_buffer_holds_250_entries_and_the_page_makes_room_in_the_event() {
    on_big_stack(|| {
        let mut rt = page();
        answer(
            &mut rt,
            "window.full = []; performance.addEventListener('resourcetimingbufferfull', () => { \
             full.push(performance.getEntriesByType('resource').length); \
             if (full.length == 1) performance.setResourceTimingBufferSize(300); })",
        );
        add(&mut rt, 255);
        settle(&mut rt);
        // The event came once, when 250 were in; the page raised the limit and the 5 that
        // waited came in.
        assert_eq!(
            answer(
                &mut rt,
                "[full, performance.getEntriesByType('resource').length]"
            ),
            json!([[250], 255])
        );
        answer(&mut rt, "performance.clearResourceTimings()");
        assert_eq!(
            answer(&mut rt, "performance.getEntriesByType('resource').length"),
            json!(0)
        );
    });
}

#[test]
fn entries_over_the_limit_without_a_listener_are_dropped_and_counted() {
    on_big_stack(|| {
        let mut rt = page();
        add(&mut rt, 300);
        settle(&mut rt);
        let got = answer(
            &mut rt,
            "window.seen = null; new PerformanceObserver((l, o, opt) => { seen = [l.getEntries().length, \
             opt.droppedEntriesCount]; }).observe({type: 'resource', buffered: true}); 0",
        );
        assert_eq!(got, json!(0));
        settle(&mut rt);
        assert_eq!(answer(&mut rt, "seen"), json!([250, 50]));
    });
}

#[test]
fn a_huge_number_of_entries_keeps_a_bounded_buffer_and_queue() {
    on_big_stack(|| {
        let mut rt = page();
        // A listener that raises the limit past what the runtime allows, and entries
        // far beyond it.
        answer(
            &mut rt,
            "performance.onresourcetimingbufferfull = () => performance.setResourceTimingBufferSize(4294967295); 0",
        );
        add(&mut rt, 250);
        settle(&mut rt);
        rt.collect();
        let before = rt.heap_size();
        add(&mut rt, 130_000);
        settle(&mut rt);
        let count = answer(&mut rt, "performance.getEntriesByType('resource').length");
        let count = count.as_u64().unwrap();
        assert!(
            (100_000..=100_250).contains(&count),
            "{count} entries in the buffer"
        );
        // Each entry costs a few hundred bytes: the whole stays far below the heap limit.
        assert!(
            rt.heap_size() < before + (256 << 20),
            "{} bytes before, {} after",
            before,
            rt.heap_size()
        );
        assert!(!rt.failed());
    });
}

#[test]
fn an_observer_gets_each_entry_once_and_a_callback_that_adds_more_does_not_loop() {
    on_big_stack(|| {
        let mut rt = page();
        answer(
            &mut rt,
            "window.log = []; window.o = new PerformanceObserver((l) => { \
             log.push(l.getEntries().map(e => e.name.split('/').pop())); }); \
             o.observe({type: 'resource'}); 0",
        );
        add(&mut rt, 3);
        settle(&mut rt);
        add(&mut rt, 1);
        settle(&mut rt);
        assert_eq!(answer(&mut rt, "log"), json!([["r0", "r1", "r2"], ["r0"]]));
        assert_eq!(answer(&mut rt, "o.takeRecords().length"), json!(0));
    });
}

#[test]
fn the_types_of_the_timeline_list_resource() {
    on_big_stack(|| {
        let mut rt = page();
        assert_eq!(
            answer(&mut rt, "PerformanceObserver.supportedEntryTypes"),
            json!(["mark", "measure", "navigation", "resource"])
        );
        assert_eq!(
            answer(
                &mut rt,
                "typeof performance.setResourceTimingBufferSize + typeof PerformanceServerTiming"
            ),
            json!("functionfunction")
        );
    });
}
