//! Resource Timing: the entries of type `resource`
//! (<https://w3c.github.io/resource-timing/>): their data, the buffer of 250
//! with `resourcetimingbufferfull`, and the record that the engine and the
//! bindings make of a fetch.
//!
//! Every `http` and `https` request of the document or worker makes one entry
//! when its response is there. A request that failed has its name, initiator
//! and times only; so has a response of another origin without
//! `Timing-Allow-Origin` (the loader, `swb_net::Timing`, holds nothing more
//! back than that). Measured in Chromium 148: a 404 is a response like any
//! other (a script or style sheet of a 404 has the sizes 0), an entry exists
//! when `load` or `error` of its element fires, and the entry of a `fetch()`
//! when the page has read its body to the end.
//!
//! swb's transport does not say when it looked up a name or opened a
//! connection: the entry has the values that Chromium has for a reused
//! connection (all at `fetchStart`).

use std::collections::VecDeque;
use std::rc::Rc;

use swb_js::{Gc, GenericData, Object, Runtime, Tracer, Value, VmResult};
use swb_net::{CacheUse, ServerTiming, Timing};

use super::{EntryData, EntryKind, PerfState};
use crate::bindings::{self as b, Cx};
use crate::event_loop::{Task, queue_task};
use crate::generated as g;
use crate::state::{WebState, state, state_mut};

/// The default size of the resource timing buffer.
pub(super) const DEFAULT_BUFFER_SIZE: u32 = 250;

/// The most entries that wait for the `resourcetimingbufferfull` event, and
/// the largest buffer that `setResourceTimingBufferSize` gives.
const MAX_RESOURCE_ENTRIES: usize = 100_000;

/// The bytes that the transfer size adds for the headers (Fetch).
const HEADER_BYTES: u64 = 300;

/// What a fetch leaves for its entry: the engine makes it for the loads of a
/// document, the bindings for the calls of scripts.
#[derive(Debug)]
pub struct ResourceLoad {
    /// The URL that was asked for (before redirects).
    pub name: String,
    /// `initiatorType`: `link`, `script`, `css`, `img`, `fetch`, ...
    pub initiator: &'static str,
    /// The page time at which the request was made, in milliseconds.
    pub start: f64,
    /// `renderBlockingStatus` is `blocking`.
    pub render_blocking: bool,
    /// What the loader found; `None` for a request that failed.
    pub timing: Option<Box<Timing>>,
}

/// The data of a resource entry: times as `performance.now()` values.
#[derive(Debug, Default)]
pub(super) struct ResourceData {
    pub(super) initiator: &'static str,
    pub(super) delivery_type: &'static str,
    pub(super) protocol: &'static str,
    pub(super) redirect_start: f64,
    pub(super) redirect_end: f64,
    pub(super) fetch_start: f64,
    /// The values that are at `fetch_start` on a reused connection, or 0.
    pub(super) connection: f64,
    pub(super) secure_connection_start: f64,
    pub(super) response_start: f64,
    pub(super) response_end: f64,
    pub(super) transfer_size: u64,
    pub(super) encoded_size: u64,
    pub(super) decoded_size: u64,
    pub(super) status: u16,
    pub(super) render_blocking: bool,
    pub(super) content_type: String,
    pub(super) content_encoding: String,
    pub(super) server_timing: Vec<ServerTiming>,
}

/// The data of the entry of `load`, whose response was there at the page
/// time `now`: `(start, data)`.
fn data_of(rt: &Runtime, load: &ResourceLoad, now: f64) -> b::Result<(f64, ResourceData)> {
    let clock = &state(rt)?.doc.clock;
    let start_page = load.start.min(now);
    let start = clock.at(start_page);
    let timing = load.timing.as_deref();
    // In virtual time the clock may not have moved while the fetch ran.
    let end_page = timing.map_or(now, |t| {
        (start_page + t.response_end.as_secs_f64() * 1000.0).min(now)
    });
    let end = clock.at(end_page.max(start_page));
    let within = |offset: std::time::Duration| {
        clock
            .at(start_page + offset.as_secs_f64() * 1000.0)
            .clamp(start, end)
    };
    let mut data = ResourceData {
        initiator: load.initiator,
        fetch_start: start,
        response_end: end,
        render_blocking: load.render_blocking,
        ..ResourceData::default()
    };
    if let Some(body) = timing.and_then(|t| t.body.as_ref()) {
        data.status = body.status;
        data.content_type.clone_from(&body.content_type);
        data.content_encoding.clone_from(&body.content_encoding);
    }
    if let Some(details) = timing.and_then(|t| t.details.as_ref()) {
        if let Some(offset) = details.redirect_end {
            data.redirect_start = start;
            data.redirect_end = within(offset);
            data.fetch_start = data.redirect_end;
        }
        data.connection = data.fetch_start;
        if details.secure {
            data.secure_connection_start = data.fetch_start;
        }
        data.response_start = within(details.response_start).max(data.fetch_start);
        data.protocol = details.protocol;
        data.encoded_size = details.encoded_size;
        data.decoded_size = details.decoded_size;
        data.delivery_type = if details.cache == CacheUse::Network {
            ""
        } else {
            "cache"
        };
        data.transfer_size = match details.cache {
            CacheUse::Local => 0,
            CacheUse::Validated => HEADER_BYTES,
            CacheUse::Network => details.encoded_size + HEADER_BYTES,
        };
        data.server_timing.clone_from(&details.server_timing);
    }
    Ok((start, data))
}

/// Adds the entry of `load` to the timeline of the document or worker whose
/// state is current: to the observers, and to the buffer. A URL that is not
/// `http` or `https` has none.
pub(crate) fn record(rt: &mut Runtime, load: ResourceLoad) -> VmResult<()> {
    if !(load.name.starts_with("http:") || load.name.starts_with("https:")) {
        return Ok(());
    }
    if state(rt)?.doc.retired {
        return Ok(());
    }
    let now = state(rt)?.doc.clock.page_now();
    let (start, resource) = data_of(rt, &load, now).map_err(b::Exception::into_vm_error)?;
    let realm = crate::state::doc_realm(rt)?;
    let scope = rt.heap_mut().open_scope();
    let made = (|| {
        let data = EntryData {
            kind: EntryKind::Resource,
            name: load.name,
            start,
            duration: resource.response_end - start,
            detail: None,
            detail_value: None,
            resource: Some(Rc::new(resource)),
        };
        let data = rt.alloc_host_data(data)?;
        let entry = rt.new_host_object(realm, g::PERFORMANCE_RESOURCE_TIMING, data)?;
        add(rt, entry)
    })();
    if let Err(error) = rt.heap_mut().close_scope(scope) {
        log::warn!("the handle scope of a resource entry was not the last one: {error:?}");
    }
    made
}

/// "Add a `PerformanceResourceTiming` entry" (Resource Timing §6).
fn add(rt: &mut Runtime, entry: Gc<Object>) -> VmResult<()> {
    crate::performance_observer::queue_for_observers(rt, entry, EntryKind::Resource)?;
    let perf = &mut state_mut(rt)?.doc.perf;
    if !perf.full_pending && perf.has_room() {
        perf.resources.push(entry);
        return Ok(());
    }
    // With no one to hear `resourcetimingbufferfull` the entry has no room
    // later either; a loop of fetches would keep them until the task runs.
    let target = state(rt)?.doc.performance;
    let heard = target
        .is_some_and(|t| crate::events::has_listener_for(rt, t, &["resourcetimingbufferfull"]));
    let perf = &mut state_mut(rt)?.doc.perf;
    if !heard && !perf.full_pending {
        perf.dropped = perf.dropped.saturating_add(1);
        return Ok(());
    }
    if perf.secondary.len() < MAX_RESOURCE_ENTRIES {
        perf.secondary.push_back(entry);
    } else {
        perf.dropped = perf.dropped.saturating_add(1);
    }
    if !std::mem::replace(&mut perf.full_pending, true) {
        queue_task(rt, Task::PerformanceBufferFull)?;
    }
    Ok(())
}

impl PerfState {
    fn has_room(&self) -> bool {
        self.resources.len() < self.resource_limit as usize
    }

    /// "Copy secondary buffer".
    fn copy_secondary(&mut self) {
        while self.has_room() {
            let Some(entry) = self.secondary.pop_front() else {
                return;
            };
            self.resources.push(entry);
        }
    }
}

/// The task "fire a buffer full event" (Resource Timing §6).
pub(crate) fn fire_buffer_full(rt: &mut Runtime) -> VmResult<()> {
    // Each round copies at least one entry or ends, so the rounds end.
    loop {
        let perf = &state(rt)?.doc.perf;
        let excess = perf.secondary.len();
        if excess == 0 {
            break;
        }
        if !perf.has_room()
            && let Some(target) = state(rt)?.doc.performance
        {
            crate::events::fire_at_object(
                rt,
                target,
                g::EVENT,
                "resourcetimingbufferfull",
                false,
                crate::events::Extra::None,
            )?;
        }
        let perf = &mut state_mut(rt)?.doc.perf;
        perf.copy_secondary();
        if perf.secondary.len() >= excess {
            let left = u32::try_from(perf.secondary.len()).unwrap_or(u32::MAX);
            perf.dropped = perf.dropped.saturating_add(left);
            perf.secondary = VecDeque::new();
            break;
        }
        rt.check_time()?;
    }
    state_mut(rt)?.doc.perf.full_pending = false;
    Ok(())
}

/// The data of a resource entry, or `None` for another object (the
/// navigation entry).
pub(super) fn of(rt: &Runtime, this: crate::bindings::Platform) -> Option<Rc<ResourceData>> {
    super::entry_data(rt, this).ok()?.resource.clone()
}

/// The members of a resource entry beyond the four of every entry, as
/// `toJSON` lists them (in the order of Chromium 148).
pub(super) fn members(cx: &mut Cx<'_>, object: Gc<Object>, data: &ResourceData) -> b::Result<()> {
    let blocking = if data.render_blocking {
        "blocking"
    } else {
        "non-blocking"
    };
    let strings = [
        ("initiatorType", data.initiator),
        ("deliveryType", data.delivery_type),
        ("nextHopProtocol", data.protocol),
        ("renderBlockingStatus", blocking),
        ("contentType", &data.content_type),
        ("contentEncoding", &data.content_encoding),
    ];
    for (key, text) in strings {
        member(cx, object, key, Member::Text(text))?;
    }
    let data_times = [
        ("workerStart", Member::Number(0.0)),
        ("workerRouterEvaluationStart", Member::Number(0.0)),
        ("workerCacheLookupStart", Member::Number(0.0)),
        ("workerMatchedSourceType", Member::Text("")),
        ("workerFinalSourceType", Member::Text("")),
        ("redirectStart", Member::Number(data.redirect_start)),
        ("redirectEnd", Member::Number(data.redirect_end)),
        ("fetchStart", Member::Number(data.fetch_start)),
        ("domainLookupStart", Member::Number(data.connection)),
        ("domainLookupEnd", Member::Number(data.connection)),
        ("connectStart", Member::Number(data.connection)),
        (
            "secureConnectionStart",
            Member::Number(data.secure_connection_start),
        ),
        ("connectEnd", Member::Number(data.connection)),
        ("requestStart", Member::Number(data.connection)),
        ("responseStart", Member::Number(data.response_start)),
        ("firstInterimResponseStart", Member::Number(0.0)),
        (
            "finalResponseHeadersStart",
            Member::Number(data.response_start),
        ),
        ("responseEnd", Member::Number(data.response_end)),
        ("transferSize", Member::Number(data.transfer_size as f64)),
        ("encodedBodySize", Member::Number(data.encoded_size as f64)),
        ("decodedBodySize", Member::Number(data.decoded_size as f64)),
        ("responseStatus", Member::Number(f64::from(data.status))),
    ];
    for (key, value) in data_times {
        member(cx, object, key, value)?;
    }
    let timings = server_timing_array(cx.rt, cx.realm(), &data.server_timing)?;
    let array = cx.rt.new_array_of(cx.realm(), &timings)?;
    b::to_js::dictionary_member(cx.rt, object, "serverTiming", Value::Object(array))?;
    Ok(())
}

/// A member of the object that `toJSON` makes.
#[derive(Clone, Copy)]
enum Member<'a> {
    Text(&'a str),
    Number(f64),
}

fn member(cx: &mut Cx<'_>, object: Gc<Object>, key: &str, value: Member<'_>) -> b::Result<()> {
    let value = match value {
        Member::Text(text) => b::to_js::string(cx.rt, text)?,
        Member::Number(number) => Value::number(number),
    };
    b::to_js::dictionary_member(cx.rt, object, key, value)?;
    Ok(())
}

/// The host data of a `PerformanceServerTiming`.
struct ServerTimingData(ServerTiming);

impl GenericData for ServerTimingData {
    fn trace(&self, _tracer: &mut Tracer<'_>) {}

    fn heap_size(&self) -> usize {
        self.0.name.capacity() + self.0.description.capacity()
    }
}

/// New `PerformanceServerTiming` objects for `metrics`.
pub(super) fn server_timing_array(
    rt: &mut Runtime,
    realm: u32,
    metrics: &[ServerTiming],
) -> VmResult<Vec<Value>> {
    let mut objects = Vec::with_capacity(metrics.len());
    for metric in metrics {
        let data = rt.alloc_host_data(ServerTimingData(metric.clone()))?;
        let object = rt.new_host_object(realm, g::PERFORMANCE_SERVER_TIMING, data)?;
        // Kept until the caller has them (the next allocation can collect).
        b::keep(rt, Value::Object(object));
        objects.push(Value::Object(object));
    }
    Ok(objects)
}

fn server_timing_of(rt: &Runtime, this: crate::bindings::Platform) -> b::Result<&ServerTiming> {
    Ok(&b::glue::generic_data::<ServerTimingData>(rt, this)?.0)
}

impl g::performance_server_timing::PerformanceServerTimingImpl for WebState {
    fn name(cx: &mut Cx<'_>, this: crate::bindings::Platform) -> b::Result<String> {
        Ok(server_timing_of(cx.rt, this)?.name.clone())
    }

    fn duration(cx: &mut Cx<'_>, this: crate::bindings::Platform) -> b::Result<f64> {
        Ok(server_timing_of(cx.rt, this)?.duration)
    }

    fn description(cx: &mut Cx<'_>, this: crate::bindings::Platform) -> b::Result<String> {
        Ok(server_timing_of(cx.rt, this)?.description.clone())
    }

    fn to_json(cx: &mut Cx<'_>, this: crate::bindings::Platform) -> b::Result<Gc<Object>> {
        let metric = server_timing_of(cx.rt, this)?.clone();
        let realm = cx.realm();
        let object = cx.rt.new_plain_object(realm)?;
        member(cx, object, "name", Member::Text(&metric.name))?;
        member(cx, object, "duration", Member::Number(metric.duration))?;
        member(cx, object, "description", Member::Text(&metric.description))?;
        Ok(object)
    }
}

/// The default state of the resource buffer.
pub(super) fn set_buffer_size(cx: &mut Cx<'_>, max_size: u32) -> b::Result<()> {
    state_mut(cx.rt)?.doc.perf.resource_limit =
        max_size.min(u32::try_from(MAX_RESOURCE_ENTRIES).unwrap_or(u32::MAX));
    Ok(())
}

impl WebState {
    /// The `droppedEntriesCount` of the resource entries.
    pub(crate) fn dropped_resources(&self) -> u32 {
        self.doc.perf.dropped
    }
}
