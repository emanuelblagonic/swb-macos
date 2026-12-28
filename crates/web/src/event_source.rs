//! `EventSource` (HTML §9.2 "Server-sent events",
//! <https://html.spec.whatwg.org/multipage/server-sent-events.html>; ADR 0072).
//!
//! The stream is the body of a `fetch()` request: the same loader, queue, cookies, CORS
//! check and memory budget ([`crate::fetch::start_request`]), and a
//! [`swb_net::Incoming`] that delivers the response at its head and stops the reading when
//! the page does not take the bytes (ADR 0058 section 5). The runtime looks at the streams
//! when its loop wakes ([`poll`]) and queues one task ([`Task::EventSource`]) for each
//! object with something to read. The task fires one event and queues the next task after
//! the listeners ran.
//!
//! - A response with the status 200 and the type `text/event-stream` opens the stream;
//!   another one ends the object, as a CORS failure does (measured in Chromium 148).
//! - The end of a stream and a network error fire `error` and connect again after the
//!   reconnection time (3 s, or the `retry` of the stream, at least [`MIN_RECONNECT`]).
//! - **Replay.** A URL without a recorded response ends the object: another try cannot
//!   find one. A recorded stream arrives whole, as every body in virtual time, and its end
//!   is the end of the stream.
//! - **Virtual time with a network.** The stream arrives in parts, and nothing waits for
//!   it once its head is there. A worker in virtual time has no wake-up for parts, so its
//!   `EventSource` fails at once there.

use std::collections::VecDeque;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};

use swb_js::{Gc, HostData, Object, Runtime, Value, VmError, VmResult};
use swb_net::{BodyEnd, Incoming, NetError, Reservation, Response, Url};

use crate::bindings::{self as b, Cx, Exception, Platform};
use crate::event_loop::{Task, TaskKey, page_now};
use crate::events::{Extra, TargetData, fire_at_object};
use crate::fetch::PendingBody;
use crate::fetch::network::{self, NetBody};
use crate::generated as g;
use crate::generated::types::EventSourceInit;
use crate::live_table::{Live, LiveTable, Place, state_of};
use crate::state::{WebState, engine, engine_mut, state, state_mut};

const CONNECTING: u16 = 0;
const OPEN: u16 = 1;
const CLOSED: u16 = 2;

/// The reconnection time before a stream sets one, in milliseconds (measured in Chromium
/// 148).
const RECONNECT: f64 = 3000.0;

/// The shortest reconnection time, in milliseconds: `retry: 0` must not make a loop without
/// a pause.
const MIN_RECONNECT: f64 = 100.0;

/// The longest reconnection time: a day.
const MAX_RECONNECT: f64 = 86_400_000.0;

/// The most objects of a runtime that are not closed: a new one fails. Chromium has no
/// limit of the objects, but at most 6 connections to a server.
const MAX_SOURCES: usize = 256;

/// The most bytes that one task takes from the stream at a time.
const PART: usize = 64 << 10;

/// The most parts that one task reads: a stream of comments fires no event.
const PARTS_PER_TASK: usize = 16;

/// The largest event: its data, or a line that has not ended. As the largest message of a
/// `WebSocket`.
const MAX_EVENT: usize = 64 << 20;

/// A warning about a limit that a page can reach in a loop: the first ones go to `warn`, the
/// rest to `debug`, so that 1,000 objects do not make 1,000 lines.
fn warn_limited(message: std::fmt::Arguments<'_>) {
    static WARNED: AtomicU32 = AtomicU32::new(0);
    if WARNED.fetch_add(1, Ordering::Relaxed) < 20 {
        log::warn!("{message}");
    } else {
        log::debug!("{message}");
    }
}

// ----- The parser -----

/// An event of a stream.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Message {
    /// The type; empty for `message`.
    kind: String,
    data: String,
    /// Shared: thousands of short events can follow one long ID.
    last_event_id: Rc<str>,
}

impl Message {
    fn size(&self) -> usize {
        size_of::<Message>() + self.kind.capacity() + self.data.capacity()
    }
}

/// "Interpreting an event stream"
/// (<https://html.spec.whatwg.org/multipage/server-sent-events.html#event-stream-interpretation>).
#[derive(Debug, Default)]
struct Parser {
    /// The line that has not ended.
    line: Vec<u8>,
    /// The first line is over: a byte order mark is no longer one.
    started: bool,
    /// The last byte was a CR: an LF now belongs to it.
    after_cr: bool,
    data: String,
    kind: String,
    /// The "last event ID buffer".
    last_event_id: Rc<str>,
    /// The ID at the end of the last block: the `Last-Event-ID` of the next request.
    dispatched_id: Rc<str>,
    /// The time of a `retry` line.
    retry: Option<f64>,
    ready: VecDeque<Message>,
    /// The size of `ready`.
    ready_size: usize,
}

impl Parser {
    /// The parser of the next connection, which knows the last event ID.
    fn reconnected(&mut self) {
        *self = Parser {
            last_event_id: Rc::clone(&self.dispatched_id),
            dispatched_id: Rc::clone(&self.dispatched_id),
            ..Parser::default()
        };
    }

    fn size(&self) -> usize {
        self.line.capacity()
            + self.data.capacity()
            + self.kind.capacity()
            + self.last_event_id.len()
            + self.ready_size
    }

    fn next_message(&mut self) -> Option<Message> {
        let message = self.ready.pop_front()?;
        self.ready_size -= message.size();
        Some(message)
    }

    /// Reads the next bytes of the stream. False if an event is larger than [`MAX_EVENT`].
    fn feed(&mut self, mut bytes: &[u8]) -> bool {
        while !bytes.is_empty() {
            if std::mem::take(&mut self.after_cr)
                && let Some(rest) = bytes.strip_prefix(b"\n")
            {
                bytes = rest;
                continue;
            }
            let Some(end) = bytes.iter().position(|b| matches!(b, b'\n' | b'\r')) else {
                self.line.extend_from_slice(bytes);
                break;
            };
            let (part, rest) = bytes.split_at(end);
            self.after_cr = rest.first() == Some(&b'\r');
            bytes = rest.get(1..).unwrap_or_default();
            self.line.extend_from_slice(part);
            let line = std::mem::take(&mut self.line);
            self.end_line(&line);
            if self.data.len() > MAX_EVENT {
                return false;
            }
        }
        self.line.len() <= MAX_EVENT
    }

    fn end_line(&mut self, mut line: &[u8]) {
        if !std::mem::replace(&mut self.started, true) {
            line = line.strip_prefix(b"\xef\xbb\xbf").unwrap_or(line);
        }
        if line.is_empty() {
            self.dispatch();
            return;
        }
        let colon = line.iter().position(|&b| b == b':');
        let (field, value) = line.split_at(colon.unwrap_or(line.len()));
        let value = value.strip_prefix(b":").unwrap_or(value);
        let value = value.strip_prefix(b" ").unwrap_or(value);
        match field {
            b"data" => {
                self.data.push_str(&String::from_utf8_lossy(value));
                self.data.push('\n');
            }
            b"event" => self.kind = String::from_utf8_lossy(value).into_owned(),
            b"id" if !value.contains(&0) => {
                self.last_event_id = String::from_utf8_lossy(value).into();
            }
            b"retry" if !value.is_empty() && value.iter().all(u8::is_ascii_digit) => {
                let time = std::str::from_utf8(value).ok().and_then(|v| v.parse().ok());
                self.retry = time.map(|time: f64| time.min(MAX_RECONNECT)).or(self.retry);
            }
            // A comment, or an unknown field.
            _ => {}
        }
    }

    fn dispatch(&mut self) {
        let kind = std::mem::take(&mut self.kind);
        let mut data = std::mem::take(&mut self.data);
        self.dispatched_id = Rc::clone(&self.last_event_id);
        if data.pop().is_none() {
            return;
        }
        let message = Message {
            kind,
            data,
            last_event_id: Rc::clone(&self.last_event_id),
        };
        self.ready_size += message.size();
        self.ready.push_back(message);
    }
}

// ----- The state -----

/// Where the bytes come from.
#[derive(Debug)]
enum Link {
    /// Nothing: before a new connection, or closed.
    None,
    /// The request with this id is in flight. The body cancels the download if the object
    /// goes.
    Asked { id: u64, incoming: PendingBody },
    /// The stream arrives in parts.
    Stream(NetBody),
    /// The stream arrived whole; the reservation holds its bytes in the budget.
    Whole {
        bytes: Vec<u8>,
        at: usize,
        _reservation: Option<Arc<Reservation>>,
    },
}

/// The state of an `EventSource`, in the `TargetData` of the object.
#[derive(Debug)]
pub(crate) struct SourceState {
    place: Place,
    url: String,
    with_credentials: bool,
    ready: u16,
    /// The origin of the stream, for its events.
    origin: String,
    /// The reconnection time in milliseconds.
    reconnect: f64,
    /// The task of the next connection.
    timer: Option<TaskKey>,
    parser: Parser,
    link: Link,
}

/// What a task finds in the stream.
#[derive(Debug, PartialEq, Eq)]
enum Next {
    Message(Message),
    /// Nothing yet.
    Wait,
    /// The task read enough without an event.
    More,
    /// The stream ended.
    End,
    /// The stream is over a limit.
    TooLarge,
}

impl SourceState {
    pub(crate) fn heap_size(&self) -> usize {
        let whole = match &self.link {
            Link::Whole { bytes, .. } => bytes.capacity(),
            _ => 0,
        };
        256 + self.url.capacity() + self.parser.size() + whole
    }

    /// True if a task has something to do: an event that waits, bytes, or the end.
    fn has_news(&self) -> bool {
        !self.parser.ready.is_empty()
            || match &self.link {
                Link::None | Link::Asked { .. } => false,
                Link::Stream(body) => body.available() > 0 || body.incoming().is_done(),
                Link::Whole { .. } => true,
            }
    }

    /// Up to [`PART`] bytes, and true at the end of the stream.
    fn read(&mut self) -> (Vec<u8>, bool) {
        match &mut self.link {
            Link::None | Link::Asked { .. } => (Vec::new(), false),
            Link::Stream(body) => {
                let taken = body.take(PART);
                if let Some(BodyEnd::Failed(reason)) = &taken.end {
                    log::debug!("the stream of an EventSource failed: {reason}");
                }
                (taken.bytes, taken.end.is_some())
            }
            Link::Whole { bytes, at, .. } => {
                let rest = bytes.get(*at..).unwrap_or_default();
                let part = rest
                    .get(..PART.min(rest.len()))
                    .unwrap_or_default()
                    .to_vec();
                *at += part.len();
                (part, *at >= bytes.len())
            }
        }
    }

    /// The next event of the stream.
    fn next(&mut self) -> Next {
        for _ in 0..PARTS_PER_TASK {
            if let Some(message) = self.parser.next_message() {
                return Next::Message(message);
            }
            let (bytes, end) = self.read();
            let empty = bytes.is_empty();
            if !self.parser.feed(&bytes) {
                return Next::TooLarge;
            }
            if let Some(retry) = self.parser.retry.take() {
                self.reconnect = retry.max(MIN_RECONNECT);
            }
            if self.parser.ready.is_empty() {
                if end {
                    return Next::End;
                }
                if empty {
                    return Next::Wait;
                }
            }
        }
        match self.parser.next_message() {
            Some(message) => Next::Message(message),
            None => Next::More,
        }
    }
}

fn source_mut(rt: &mut Runtime, object: Gc<Object>) -> VmResult<&mut SourceState> {
    state_of(rt, object, |data| data.event_source.as_deref_mut())
}

/// Runs `change` on the state of `object` and charges the change of its size to the heap.
fn resize<R>(
    rt: &mut Runtime,
    object: Gc<Object>,
    change: impl FnOnce(&mut SourceState) -> R,
) -> VmResult<R> {
    let illegal = || VmError::type_error("Illegal invocation");
    let Some((_, HostData::Generic(handle))) = rt.host_object(object.into()) else {
        return Err(illegal());
    };
    rt.heap_mut()
        .generic_resized::<TargetData, _>(handle, |data| {
            data.event_source.as_deref_mut().map(change)
        })?
        .ok_or_else(illegal)
}

/// The collector keeps an object that is not closed and has a listener: the names of the
/// events are the server's, so any listener can hear one.
pub(crate) fn is_root(_: &Live, data: &TargetData) -> bool {
    data.event_source
        .as_ref()
        .is_some_and(|source| source.ready != CLOSED && data.hears_anything())
}

// ----- The connection -----

/// The request of the stream
/// (<https://html.spec.whatwg.org/multipage/server-sent-events.html#the-eventsource-interface>,
/// the constructor, steps 8 to 14).
fn request_of(source: &SourceState) -> Option<swb_net::Request> {
    let url = Url::parse(&source.url).ok()?;
    let mut request = swb_net::Request::get(url, swb_net::Destination::Other);
    request.mode = swb_net::RequestMode::Cors;
    request.credentials = if source.with_credentials {
        swb_net::CredentialsMode::Include
    } else {
        swb_net::CredentialsMode::SameOrigin
    };
    request.exposed_to_script = true;
    request.event_stream = true;
    request.headers.append("Accept", "text/event-stream");
    request.headers.append("Cache-Control", "no-cache");
    if !source.parser.dispatched_id.is_empty() {
        let id = source.parser.dispatched_id.to_string();
        request.headers.append("Last-Event-ID", id);
    }
    Some(request)
}

/// The body for the parts of a stream; `None` if it arrives whole. An error: the stream of
/// a server cannot arrive here (a worker in virtual time).
fn new_incoming(rt: &mut Runtime) -> VmResult<Result<Option<Arc<Incoming>>, ()>> {
    let is_virtual = state(rt)?.doc.clock.page.is_virtual();
    if is_virtual && !engine(rt)?.is_live() {
        return Ok(Ok(None));
    }
    let wake = engine_mut(rt)?.body_wake();
    if wake.is_none() && is_virtual {
        return Ok(Err(()));
    }
    Ok(Ok(wake.map(|wake| Incoming::new(Some(wake)))))
}

/// Starts the request of `object`. A request that cannot start fails in a task.
fn connect(rt: &mut Runtime, object: Gc<Object>) -> VmResult<()> {
    let request = if state(rt)?.event_sources.len() > MAX_SOURCES {
        warn_limited(format_args!(
            "{MAX_SOURCES} EventSource objects are open: one more fails"
        ));
        None
    } else {
        request_of(source_mut(rt, object)?)
    };
    let started = match (request, new_incoming(rt)?) {
        (Some(mut request), Ok(incoming)) => {
            request.incoming.clone_from(&incoming);
            let known = matches!(request.url.scheme(), "http" | "https" | "data" | "blob");
            let id = if known {
                crate::fetch::start_request(rt, request, "other")?
            } else {
                None
            };
            id.map(|id| (id, incoming))
        }
        _ => None,
    };
    let (id, incoming) = if let Some(started) = started {
        started
    } else {
        let error = NetError::UnsupportedScheme("this".to_owned());
        (crate::fetch::finish_locally(rt, Err(error))?, None)
    };
    let source = source_mut(rt, object)?;
    source.link = Link::Asked {
        id,
        incoming: PendingBody(incoming),
    };
    let place = source.place.id;
    state_mut(rt)?.doc.fetches.event_sources.insert(id, place);
    Ok(())
}

/// The answer to the request `request` of the object `id`: the head of the stream, or a
/// response that is none.
pub(crate) fn completed(
    rt: &mut Runtime,
    id: u64,
    request: u64,
    result: Result<Response, NetError>,
    reservation: Option<Arc<Reservation>>,
) -> VmResult<()> {
    let sources = Rc::clone(&state(rt)?.event_sources);
    let Some(live) = sources.get(id) else {
        return Ok(());
    };
    b::keep(rt, Value::Object(live.object));
    let source = source_mut(rt, live.object)?;
    if !matches!(&source.link, Link::Asked { id, .. } if *id == request) {
        return Ok(());
    }
    let Link::Asked { mut incoming, .. } = std::mem::replace(&mut source.link, Link::None) else {
        return Ok(());
    };
    match result {
        Ok(response) if is_event_stream(&response) => {
            let link = match incoming.0.take() {
                Some(incoming) => {
                    // Without a place for one more endless body the thread would stay
                    // away from the other requests of the page.
                    if !incoming.want_stream() && !incoming.is_done() {
                        warn_limited(format_args!(
                            "too many responses stream: an EventSource waits"
                        ));
                        incoming.cancel();
                        return reestablish(rt, &sources, id, &live);
                    }
                    // What came with the head set the news: the next part must signal
                    // again.
                    incoming.take_news();
                    Link::Stream(network::open_alone(incoming))
                }
                None => Link::Whole {
                    bytes: response.body,
                    at: 0,
                    _reservation: reservation,
                },
            };
            announce(rt, &sources, id, &live, link, &response.url)
        }
        Ok(response) => {
            let kind = response.headers.get("content-type").unwrap_or_default();
            let line = format!(
                "The EventSource of '{}' got the status {} and the type '{kind}', not 200 and 'text/event-stream'. The connection ends.",
                response.url, response.status
            );
            crate::runtime::report_line(rt, "EventSource", &line);
            fail(rt, &sources, id, live.object)
        }
        Err(error) => {
            if let Some(message) = error.console_message("resource") {
                crate::runtime::report_line(rt, "EventSource", &message);
            } else {
                log::debug!("EventSource: {error}");
            }
            if is_final(&error) {
                fail(rt, &sources, id, live.object)
            } else {
                reestablish(rt, &sources, id, &live)
            }
        }
    }
}

/// A response with the status 200 and the type `text/event-stream`. Another `charset` than
/// UTF-8 fails too (measured in Chromium 148, `es-failures`: `charset=iso-8859-1` ends the
/// object; `charset=utf-8` and a parameter `foo=bar` open it); the standard says nothing.
fn is_event_stream(response: &Response) -> bool {
    let kind = response.headers.get("content-type").unwrap_or_default();
    response.status == 200
        && crate::mime::essence(kind) == "text/event-stream"
        && crate::mime::charset(kind).is_none_or(|charset| charset.eq_ignore_ascii_case("utf-8"))
}

/// True for an error that another try gives again: a refused request, a CORS failure, a
/// replay without the URL.
fn is_final(error: &NetError) -> bool {
    matches!(
        error,
        NetError::Cors(_)
            | NetError::Blocked(_)
            | NetError::UnsupportedScheme(_)
            | NetError::InvalidUrl { .. }
            | NetError::InvalidDataUrl
            | NetError::NotInFixture(_)
            | NetError::Fixture { .. }
            | NetError::Aborted
    )
}

/// "Announce the connection": `open`.
fn announce(
    rt: &mut Runtime,
    sources: &LiveTable,
    id: u64,
    live: &Live,
    link: Link,
    url: &Url,
) -> VmResult<()> {
    let origin = url.origin().ascii_serialization();
    resize(rt, live.object, |source| {
        source.link = link;
        source.ready = OPEN;
        source.origin = origin;
        source.parser.reconnected();
    })?;
    fire_plain(rt, live.object, "open")?;
    if source_mut(rt, live.object)?.has_news() {
        queue(rt, sources, id)?;
    }
    Ok(())
}

/// "Reestablish the connection": `error`, then a new request after the reconnection time.
fn reestablish(rt: &mut Runtime, sources: &LiveTable, id: u64, live: &Live) -> VmResult<()> {
    resize(rt, live.object, |source| {
        source.link = Link::None;
        source.ready = CONNECTING;
        source.parser.reconnected();
    })?;
    fire_plain(rt, live.object, "error")?;
    let source = source_mut(rt, live.object)?;
    if source.ready != CONNECTING || sources.get(id).is_none() {
        return Ok(());
    }
    let delay = source.reconnect;
    let due = page_now(rt) + delay;
    let tasks = &mut state_mut(rt)?.event_loop.tasks;
    let seq = tasks.take_seq();
    let task = Task::EventSource {
        id,
        reconnect: true,
    };
    let key = tasks.push_for(live.doc, due, seq, task);
    source_mut(rt, live.object)?.timer = Some(key);
    Ok(())
}

/// "Fail the connection": `error`, and nothing more.
fn fail(rt: &mut Runtime, sources: &LiveTable, id: u64, object: Gc<Object>) -> VmResult<()> {
    sources.remove(id);
    shut(rt, object)?;
    fire_plain(rt, object, "error")
}

/// The object closes: its stream and its timer go. A request in flight is the matter of the
/// caller, who knows its document.
fn shut(rt: &mut Runtime, object: Gc<Object>) -> VmResult<()> {
    let (link, timer) = resize(rt, object, |source| {
        source.ready = CLOSED;
        source.parser = Parser::default();
        let link = std::mem::replace(&mut source.link, Link::None);
        (link, source.timer.take())
    })?;
    if let Some(key) = timer {
        state_mut(rt)?.event_loop.tasks.remove(key);
    }
    // Its drop cancels the body.
    drop(link);
    Ok(())
}

// ----- Tasks -----

/// Queues the task of the object `id`, unless one is queued.
fn queue(rt: &mut Runtime, sources: &LiveTable, id: u64) -> VmResult<()> {
    let Some(live) = sources.get(id) else {
        return Ok(());
    };
    if !sources.mark_queued(id) {
        return Ok(());
    }
    let now = page_now(rt);
    let tasks = &mut state_mut(rt)?.event_loop.tasks;
    let seq = tasks.take_seq();
    let task = Task::EventSource {
        id,
        reconnect: false,
    };
    tasks.push_for(live.doc, now, seq, task);
    Ok(())
}

/// The wake-up of the runtime's loop came: the streams with bytes or an end get a task.
pub(crate) fn poll(rt: &mut Runtime) -> VmResult<()> {
    let sources = Rc::clone(&state(rt)?.event_sources);
    if sources.is_empty() {
        return Ok(());
    }
    for (id, object) in sources.all() {
        let source = source_mut(rt, object)?;
        if let Link::Stream(body) = &source.link {
            // Before the look: the next part signals again.
            body.incoming().take_news();
        }
        if source.has_news() {
            queue(rt, &sources, id)?;
        }
    }
    Ok(())
}

/// The task of the object `id` ([`Task::EventSource`]): its next event, or its next
/// connection.
pub(crate) fn run_task(rt: &mut Runtime, id: u64, reconnect: bool) -> VmResult<()> {
    let sources = Rc::clone(&state(rt)?.event_sources);
    let live = if reconnect {
        sources.get(id)
    } else {
        sources.start_task(id)
    };
    let Some(live) = live else {
        return Ok(());
    };
    b::keep(rt, Value::Object(live.object));
    if reconnect {
        let source = source_mut(rt, live.object)?;
        source.timer = None;
        return connect(rt, live.object);
    }
    match resize(rt, live.object, SourceState::next)? {
        Next::Message(message) => fire_message(rt, live.object, &message)?,
        Next::Wait => return Ok(()),
        Next::More => {}
        Next::End => return reestablish(rt, &sources, id, &live),
        Next::TooLarge => {
            log::warn!("an event of an EventSource is larger than {MAX_EVENT} bytes");
            return fail(rt, &sources, id, live.object);
        }
    }
    if source_mut(rt, live.object)?.has_news() {
        queue(rt, &sources, id)?;
    }
    Ok(())
}

fn fire_plain(rt: &mut Runtime, object: Gc<Object>, kind: &str) -> VmResult<()> {
    fire_at_object(rt, object, g::EVENT, kind, false, Extra::None).map(drop)
}

fn fire_message(rt: &mut Runtime, object: Gc<Object>, message: &Message) -> VmResult<()> {
    let origin = source_mut(rt, object)?.origin.clone();
    let data = b::to_js::string(rt, &message.data)?;
    b::keep(rt, data);
    let kind = if message.kind.is_empty() {
        "message"
    } else {
        &message.kind
    };
    crate::web_socket::fire_message_event(
        rt,
        object,
        kind,
        data,
        origin,
        message.last_event_id.to_string(),
    )
}

/// Closes the objects of the realm `realm`, whose document has gone, or all of them,
/// without events.
pub(crate) fn end(rt: &mut Runtime, realm: Option<u32>) {
    let Ok(app) = state(rt) else {
        return;
    };
    let sources = Rc::clone(&app.event_sources);
    let gone = match realm {
        Some(realm) => sources.take_realm(realm),
        None => sources.take_all(),
    };
    close_each(rt, gone);
}

/// Closes the objects of the current document whose request is in flight (the page stopped
/// loading: the engine drops the requests of the document). An open stream stays.
pub(crate) fn drop_requests(rt: &mut Runtime) {
    let Ok(app) = state_mut(rt) else {
        return;
    };
    let sources = Rc::clone(&app.event_sources);
    let waiting = std::mem::take(&mut app.doc.fetches.event_sources);
    let mut gone = Vec::new();
    for id in waiting.into_values() {
        gone.extend(sources.get(id).map(|live| live.object));
        sources.remove(id);
    }
    close_each(rt, gone);
}

fn close_each(rt: &mut Runtime, objects: Vec<Gc<Object>>) {
    for object in objects {
        if let Err(error) = shut(rt, object) {
            log::debug!("an EventSource was not closed: {error:?}");
        }
    }
}

impl g::event_source::EventSourceImpl for WebState {
    fn constructor(cx: &mut Cx<'_>, url: String, init: EventSourceInit) -> b::Result<Gc<Object>> {
        let Some(parsed) = crate::fetch::engine_parse_url(cx.rt, &url)? else {
            return Err(Exception::dom(
                "SyntaxError",
                format!("Cannot open an EventSource to '{url}'. The URL is invalid."),
            ));
        };
        let data = cx.rt.alloc_host_data(TargetData::default())?;
        let object = cx.new_instance::<WebState>(data)?;
        let realm = cx.realm();
        let sources = Rc::clone(&state(cx.rt)?.event_sources);
        let place = sources.add(cx.rt, object, realm)?;
        let is_live = sources.get(place.id).is_some();
        let source = SourceState {
            place,
            url: parsed,
            with_credentials: init.with_credentials,
            ready: CONNECTING,
            origin: String::new(),
            reconnect: RECONNECT,
            timer: None,
            parser: Parser::default(),
            link: Link::None,
        };
        let slot = state_of(cx.rt, object, |data| Some(&mut data.event_source))?;
        *slot = Some(Box::new(source));
        // Without a document nothing connects.
        if is_live {
            connect(cx.rt, object)?;
        }
        Ok(object)
    }

    fn url(cx: &mut Cx<'_>, this: Platform) -> b::Result<String> {
        Ok(source_mut(cx.rt, this.object)?.url.clone())
    }

    fn with_credentials(cx: &mut Cx<'_>, this: Platform) -> b::Result<bool> {
        Ok(source_mut(cx.rt, this.object)?.with_credentials)
    }

    fn ready_state(cx: &mut Cx<'_>, this: Platform) -> b::Result<u16> {
        Ok(source_mut(cx.rt, this.object)?.ready)
    }

    fn close(cx: &mut Cx<'_>, this: Platform) -> b::Result<()> {
        let source = source_mut(cx.rt, this.object)?;
        let id = source.place.id;
        let asked = match &source.link {
            Link::Asked { id, .. } => Some(*id),
            _ => None,
        };
        state(cx.rt)?.event_sources.remove(id);
        if let Some(request) = asked {
            state_mut(cx.rt)?.doc.fetches.event_sources.remove(&request);
            crate::fetch::cancel_request(cx.rt, request)?;
        }
        Ok(shut(cx.rt, this.object)?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The events of `stream`, given to the parser in parts of `part` bytes.
    fn events(stream: &[u8], part: usize) -> Vec<(String, String, String)> {
        let mut parser = Parser::default();
        for bytes in stream.chunks(part) {
            assert!(parser.feed(bytes));
        }
        let event = |m: Message| (m.kind, m.data, m.last_event_id.to_string());
        parser.ready.into_iter().map(event).collect()
    }

    /// The data of the events, whatever the parts are.
    fn data(stream: &[u8]) -> Vec<String> {
        let whole = events(stream, usize::MAX);
        for part in 1..5 {
            assert_eq!(events(stream, part), whole, "parts of {part}");
        }
        whole.into_iter().map(|(_, data, _)| data).collect()
    }

    #[test]
    fn lines_and_fields_of_the_standard() {
        // The examples of the standard.
        assert_eq!(
            data(b"data: YHOO\ndata: +2\ndata: 10\n\n"),
            ["YHOO\n+2\n10"]
        );
        assert_eq!(data(b"data\n\ndata\ndata\n\ndata:"), ["", "\n"]);
        assert_eq!(data(b"data:test\n\ndata: test\n\n"), ["test", "test"]);
        // The ends of lines, a comment, an unknown field, an event that does not end.
        assert_eq!(
            data(b"data:a\rdata:b\r\ndata:c\n\r\n: x\nfoo:1\n\ndata:d\n"),
            ["a\nb\nc"]
        );
        assert_eq!(data(b"\xef\xbb\xbfdata:bom\n\n"), ["bom"]);
        assert_eq!(data(b"data: \xef\xbb\xbfx\n\n"), ["\u{feff}x"]);
        assert_eq!(data("data:ž\u{1F600}\n\n".as_bytes()), ["ž\u{1F600}"]);
        assert_eq!(data(b"data:\xff\n\n"), ["\u{fffd}"]);
        assert_eq!(data(b"event:x\n\n"), [""; 0]);
    }

    #[test]
    fn types_and_ids() {
        let own = |kind: &str, data: &str, id: &str| (kind.into(), data.into(), id.into());
        assert_eq!(
            events(
                b"id:1\nevent:add\ndata:a\n\ndata:b\n\nid:x\0y\ndata:c\n\nid\ndata:d\n\n",
                7
            ),
            [
                own("add", "a", "1"),
                own("", "b", "1"),
                own("", "c", "1"),
                own("", "d", ""),
            ]
        );
        // An id without data is still the last one.
        let mut parser = Parser::default();
        assert!(parser.feed(b"id: 7\n\nretry: 25\nretry: 2x\n"));
        assert_eq!(&*parser.dispatched_id, "7");
        assert_eq!(parser.retry, Some(25.0));
        // The ID of a block that did not end is lost, as its data.
        assert!(parser.feed(b"id: 8\ndata: x"));
        parser.reconnected();
        assert_eq!(&*parser.dispatched_id, "7");
        assert_eq!(&*parser.last_event_id, "7");
        assert!(parser.feed(format!("retry: {}\n", "9".repeat(400)).as_bytes()));
        assert_eq!(parser.retry, Some(MAX_RECONNECT));
    }

    #[test]
    fn many_events_share_a_long_id() {
        let mut parser = Parser::default();
        let id = "i".repeat(1 << 20);
        assert!(parser.feed(format!("id:{id}\n").as_bytes()));
        assert!(parser.feed("data\n\n".repeat(10_000).as_bytes()));
        assert_eq!(parser.ready.len(), 10_000);
        assert!(parser.size() < 4 << 20, "{}", parser.size());
        while let Some(message) = parser.next_message() {
            assert!(Rc::ptr_eq(&message.last_event_id, &parser.last_event_id));
        }
        assert_eq!(parser.ready_size, 0);
    }

    #[test]
    fn an_event_has_a_limit() {
        let mut parser = Parser::default();
        let part = vec![b'x'; MAX_EVENT / 2];
        assert!(parser.feed(b"data:"));
        assert!(parser.feed(&part));
        assert!(!parser.feed(&vec![b'x'; MAX_EVENT / 2 + 1]));
    }
}
