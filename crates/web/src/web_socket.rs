//! `WebSocket` (the standard "`WebSockets`", <https://websockets.spec.whatwg.org/>; ADR 0072).
//!
//! The constructor checks its arguments and gives the engine a
//! [`swb_net::SocketRequest`] ([`crate::EngineHost::open_socket`]); the connection is in
//! `swb-net`, on threads of its own, and no call here waits for it. What happens to the
//! connection comes as [`swb_net::SocketEvent`]s: the wake-up of the runtime's loop leads
//! to [`poll`], which queues one task ([`Task::Socket`]) for each socket with an event. The
//! task takes one event, and queues the next task after the listeners ran. So a page that is
//! slow, or that floods itself, leaves the messages in the connection, whose reading stops at
//! its limit (ADR 0072 section 3).
//!
//! Measured in Chromium 148 (`tools/probes/websocket.json`; the test is
//! `crates/automation/tests/websocket_probe.rs`, the numbers are in ADR 0072 section 5):
//! - a connection that fails fires `error` and `close` with the code 1006; a server that only
//!   closes the TCP connection gives `close` alone;
//! - `readyState` is 3 in both events;
//! - after `close()` no message is delivered, and `send()` only counts in `bufferedAmount`;
//! - a socket whose document has gone closes without events.
//!
//! Deviations:
//! - `extensions` is always empty: swb offers no `permessage-deflate`.
//! - A refused `ws:` URL in a page of an `https:` origin follows the origin of the document
//!   alone, not that of its ancestors (swb has no other check of mixed content).

use std::fmt::Write as _;
use std::rc::Rc;

use swb_js::{Gc, Object, Runtime, Value, VmResult};
use swb_net::{Socket, SocketEnd, SocketEvent, SocketMessage, SocketRequest, Url};

use crate::bindings::{self as b, Cx, Exception, Platform};
use crate::event_loop::{Task, page_now};
use crate::events::{Extra, TargetData, fire_at_object, misc::Other};
use crate::generated as g;
use crate::generated::types::{BinaryType, DomStringOrDomStringSequence};
use crate::live_table::{Live, LiveTable, Place, state_of};
use crate::state::{WebState, engine, engine_mut, state, state_mut};

const CONNECTING: u16 = 0;
const OPEN: u16 = 1;
const CLOSING: u16 = 2;
const CLOSED: u16 = 3;

/// The most bytes of a close reason (RFC 6455 §5.5: 125 with the code).
const MAX_REASON: usize = 123;

/// The state of a `WebSocket`, in the `TargetData` of the object.
#[derive(Debug)]
pub(crate) struct SocketState {
    place: Place,
    /// The URL, serialized, and its origin for the events of messages.
    url: String,
    origin: String,
    ready: u16,
    /// The connection; `None` if it could not start, and after the end.
    link: Option<Socket>,
    /// The connection failed here: the next task fires the events of the end.
    failed: bool,
    protocol: String,
    binary: BinaryType,
    /// `bufferedAmount`.
    buffered: u64,
}

impl Drop for SocketState {
    /// The collector frees the object: the connection closes without a code
    /// (<https://websockets.spec.whatwg.org/#garbage-collection>).
    fn drop(&mut self) {
        if let Some(link) = self.link.take() {
            link.abandon();
        }
    }
}

/// The state of the `WebSocket` `object`.
fn socket_mut(rt: &mut Runtime, object: Gc<Object>) -> VmResult<&mut SocketState> {
    state_of(rt, object, |data| data.socket.as_deref_mut())
}

/// The collector keeps a socket that can still fire an event that a script hears, and an
/// open one with data for the network
/// (<https://websockets.spec.whatwg.org/#garbage-collection>).
pub(crate) fn is_root(_: &Live, data: &TargetData) -> bool {
    data.socket.as_ref().is_some_and(|socket| {
        let sends = matches!(socket.ready, OPEN | CLOSING) && socket.buffered > 0;
        sends
            || data.hears(match socket.ready {
                CONNECTING => &["open", "message", "error", "close"],
                OPEN => &["message", "error", "close"],
                CLOSING => &["error", "close"],
                _ => &[],
            })
    })
}

// ----- The constructor -----

fn syntax_error(message: String) -> Exception {
    Exception::dom("SyntaxError", message)
}

/// The URL of a socket ("constructor", steps 1 to 6). `http:` and `https:` become `ws:` and
/// `wss:`.
fn socket_url(rt: &mut Runtime, text: &str) -> b::Result<Url> {
    let parsed = engine_mut(rt)?.parse_url(text);
    let Some(mut url) = parsed.and_then(|url| Url::parse(&url).ok()) else {
        return Err(syntax_error(format!("The URL '{text}' is invalid.")));
    };
    let scheme = match url.scheme() {
        "http" | "ws" => "ws",
        "https" | "wss" => "wss",
        other => {
            return Err(syntax_error(format!(
                "The URL's scheme must be either 'http', 'https', 'ws', or 'wss'. '{other}' is not allowed."
            )));
        }
    };
    if url.set_scheme(scheme).is_err() {
        return Err(syntax_error(format!("The URL '{text}' is invalid.")));
    }
    if let Some(fragment) = url.fragment() {
        return Err(syntax_error(format!(
            "The URL contains a fragment identifier ('{fragment}'). Fragment identifiers are not allowed in WebSocket URLs."
        )));
    }
    Ok(url)
}

/// `text` as Chromium shows a subprotocol: each UTF-16 code unit that is no printable ASCII
/// character is an escape (measured: `é` is `\u00E9`).
fn shown_protocol(text: &str) -> String {
    let mut shown = String::with_capacity(text.len());
    for unit in text.encode_utf16() {
        match u8::try_from(unit) {
            Ok(byte @ b' '..=b'~') => shown.push(char::from(byte)),
            // Writing to a `String` cannot fail.
            _ => drop(write!(shown, "\\u{unit:04X}")),
        }
    }
    shown
}

/// Checks the subprotocols: tokens, each once (upper and lower case differ).
fn check_protocols(protocols: &[String]) -> b::Result<()> {
    let mut seen = std::collections::HashSet::new();
    for protocol in protocols {
        if !swb_net::is_token(protocol) {
            return Err(syntax_error(format!(
                "The subprotocol '{}' is invalid.",
                shown_protocol(protocol)
            )));
        }
    }
    for protocol in protocols {
        if !seen.insert(protocol) {
            return Err(syntax_error(format!(
                "The subprotocol '{protocol}' is duplicated."
            )));
        }
    }
    Ok(())
}

/// True if the document or worker is of an `https:` origin, which may not open an insecure
/// connection (Mixed Content, "Does settings prohibit mixed security contexts?"). A document
/// with an opaque origin counts by its URL.
fn prohibits_insecure(rt: &Runtime) -> VmResult<bool> {
    let host = engine(rt)?;
    Ok(host.origin_text().starts_with("https:") || host.storage_url().starts_with("https:"))
}

/// <https://websockets.spec.whatwg.org/#dom-websocket-websocket>
fn construct(cx: &mut Cx<'_>, text: &str, protocols: Vec<String>) -> b::Result<Gc<Object>> {
    let url = socket_url(cx.rt, text)?;
    check_protocols(&protocols)?;
    let insecure = url.scheme() == "ws" && !swb_net::is_potentially_trustworthy(&url);
    if insecure && prohibits_insecure(cx.rt)? {
        return Err(Exception::security(
            "An insecure WebSocket connection may not be initiated from a page loaded over HTTPS.",
        ));
    }
    // The object first: after the connection starts, nothing can fail.
    let data = cx.rt.alloc_host_data(TargetData::default())?;
    let object = cx.new_instance::<WebState>(data)?;
    let realm = cx.realm();
    let sockets = Rc::clone(&state(cx.rt)?.sockets);
    let place = sockets.add(cx.rt, object, realm)?;
    let id = place.id;
    let (serialized, origin) = (url.to_string(), url.origin().ascii_serialization());
    let link = match SocketRequest::new(url, protocols) {
        Some(request) => engine_mut(cx.rt)?.open_socket(request),
        None => None,
    };
    let failed = link.is_none();
    let socket = SocketState {
        place,
        url: serialized,
        origin,
        ready: CONNECTING,
        link,
        failed,
        protocol: String::new(),
        binary: BinaryType::Blob,
        buffered: 0,
    };
    put_state(cx.rt, object, socket)?;
    if failed {
        // At once, in a task: a replay and a refused connection do not depend on time.
        queue(cx.rt, &sockets, id)?;
    } else {
        sockets.set_busy(id, true);
    }
    Ok(object)
}

fn put_state(rt: &mut Runtime, object: Gc<Object>, socket: SocketState) -> VmResult<()> {
    let slot = state_of(rt, object, |data| Some(&mut data.socket))?;
    *slot = Some(Box::new(socket));
    Ok(())
}

// ----- Events -----

/// Queues the task of the socket `id`, unless one is queued.
fn queue(rt: &mut Runtime, sockets: &LiveTable, id: u64) -> VmResult<()> {
    let Some(live) = sockets.get(id) else {
        return Ok(());
    };
    if !sockets.mark_queued(id) {
        return Ok(());
    }
    let now = page_now(rt);
    let tasks = &mut state_mut(rt)?.event_loop.tasks;
    let seq = tasks.take_seq();
    tasks.push_for(live.doc, now, seq, Task::Socket(id));
    Ok(())
}

/// The wake-up of the runtime's loop came: the sockets with an event get a task, and
/// `bufferedAmount` goes down by what went to the network.
pub(crate) fn poll(rt: &mut Runtime) -> VmResult<()> {
    let sockets = Rc::clone(&state(rt)?.sockets);
    if sockets.is_empty() {
        return Ok(());
    }
    for (id, object) in sockets.all() {
        let socket = socket_mut(rt, object)?;
        let Some(link) = &socket.link else {
            continue;
        };
        socket.buffered = socket.buffered.saturating_sub(link.take_sent() as u64);
        if link.has_events() {
            queue(rt, &sockets, id)?;
        }
    }
    Ok(())
}

/// The task of the socket `id` ([`Task::Socket`]): its next event.
pub(crate) fn run_task(rt: &mut Runtime, id: u64) -> VmResult<()> {
    let sockets = Rc::clone(&state(rt)?.sockets);
    let Some(live) = sockets.start_task(id) else {
        return Ok(());
    };
    // The table does not hold the object.
    b::keep(rt, Value::Object(live.object));
    let socket = socket_mut(rt, live.object)?;
    let event = if std::mem::take(&mut socket.failed) {
        Some(SocketEvent::End(SocketEnd::failure()))
    } else {
        socket.link.as_ref().and_then(Socket::next_event)
    };
    let Some(event) = event else {
        return Ok(());
    };
    deliver(rt, &sockets, id, live.object, event)?;
    let more = socket_mut(rt, live.object)?;
    if more.failed || more.link.as_ref().is_some_and(Socket::has_events) {
        queue(rt, &sockets, id)?;
    }
    Ok(())
}

fn deliver(
    rt: &mut Runtime,
    sockets: &LiveTable,
    id: u64,
    object: Gc<Object>,
    event: SocketEvent,
) -> VmResult<()> {
    match event {
        SocketEvent::Open { protocol } => {
            sockets.set_busy(id, false);
            let socket = socket_mut(rt, object)?;
            if socket.ready != CONNECTING {
                return Ok(());
            }
            socket.ready = OPEN;
            socket.protocol = protocol;
            fire_plain(rt, object, "open")
        }
        SocketEvent::Message(message) => fire_message(rt, object, message),
        SocketEvent::Closing => {
            let socket = socket_mut(rt, object)?;
            socket.ready = socket.ready.max(CLOSING);
            Ok(())
        }
        SocketEvent::End(end) => finish(rt, sockets, id, object, end),
    }
}

fn fire_plain(rt: &mut Runtime, object: Gc<Object>, kind: &str) -> VmResult<()> {
    fire_at_object(rt, object, g::EVENT, kind, false, Extra::None).map(drop)
}

/// A message came (<https://websockets.spec.whatwg.org/#feedback-from-the-protocol>).
fn fire_message(rt: &mut Runtime, object: Gc<Object>, message: SocketMessage) -> VmResult<()> {
    let realm = rt.host_object_realm(object.into()).unwrap_or(0);
    let socket = socket_mut(rt, object)?;
    if socket.ready != OPEN {
        return Ok(());
    }
    let (origin, binary) = (socket.origin.clone(), socket.binary);
    let data = match (message, binary) {
        (SocketMessage::Text(text), _) => b::to_js::string(rt, &text)?,
        (SocketMessage::Binary(bytes), BinaryType::Blob) => {
            crate::file_api::make_blob(rt, realm, bytes, "")
                .map_err(crate::fetch::exception_error)?
                .into()
        }
        (SocketMessage::Binary(bytes), BinaryType::Arraybuffer) => {
            rt.create_array_buffer(realm, bytes, None)?.into()
        }
    };
    b::keep(rt, data);
    fire_message_event(rt, object, "message", data, origin, String::new())
}

/// Fires a `MessageEvent` of the type `kind` that has neither a source nor ports.
pub(crate) fn fire_message_event(
    rt: &mut Runtime,
    object: Gc<Object>,
    kind: &str,
    data: Value,
    origin: String,
    last_event_id: String,
) -> VmResult<()> {
    let other = Other::Message {
        data,
        origin,
        last_event_id,
        source: None,
        ports: Vec::new(),
        frozen: None,
    };
    let extra = Extra::Other(Box::new(other));
    fire_at_object(rt, object, g::MESSAGE_EVENT, kind, false, extra).map(drop)
}

/// The connection ended.
fn finish(
    rt: &mut Runtime,
    sockets: &LiveTable,
    id: u64,
    object: Gc<Object>,
    end: SocketEnd,
) -> VmResult<()> {
    sockets.remove(id);
    let socket = socket_mut(rt, object)?;
    socket.ready = CLOSED;
    socket.link = None;
    let url = socket.url.clone();
    if end.failed {
        let line = format!("WebSocket connection to '{url}' failed");
        crate::runtime::report_line(rt, "WebSocket", &line);
        fire_plain(rt, object, "error")?;
    }
    let other = Other::Close {
        was_clean: end.clean,
        code: end.code,
        reason: end.reason,
    };
    let extra = Extra::Other(Box::new(other));
    fire_at_object(rt, object, g::CLOSE_EVENT, "close", false, extra).map(drop)
}

/// Ends the sockets of the realm `realm`, whose document has gone, or all of them: the
/// connections close with the code 1001, and no event comes ("make disappear",
/// <https://websockets.spec.whatwg.org/#make-disappear>).
pub(crate) fn end(rt: &mut Runtime, realm: Option<u32>) {
    let Ok(app) = state(rt) else {
        return;
    };
    let sockets = Rc::clone(&app.sockets);
    let gone = match realm {
        Some(realm) => sockets.take_realm(realm),
        None => sockets.take_all(),
    };
    for object in gone {
        if let Ok(socket) = socket_mut(rt, object) {
            socket.ready = CLOSED;
            socket.failed = false;
            drop(socket.link.take());
        }
    }
}

// ----- send() and close() -----

/// The message of `send(data)`.
fn message_of(rt: &mut Runtime, data: Value) -> b::Result<SocketMessage> {
    if let Some(blob) = crate::file_api::blob_of(rt, data) {
        return Ok(SocketMessage::Binary(blob.bytes.to_vec()));
    }
    if let Value::Object(object) = data
        && let Some(bytes) = crate::file_api::buffer_bytes(rt, object)?
    {
        return Ok(SocketMessage::Binary(bytes));
    }
    Ok(SocketMessage::Text(b::convert::usv_string(rt, data)?))
}

/// <https://websockets.spec.whatwg.org/#dom-websocket-send>
fn send(rt: &mut Runtime, object: Gc<Object>, data: Value) -> b::Result<()> {
    let message = message_of(rt, data)?;
    let socket = socket_mut(rt, object)?;
    if socket.ready == CONNECTING {
        return Err(Exception::dom(
            "InvalidStateError",
            "Still in CONNECTING state.",
        ));
    }
    // After the start of the close, the bytes only count.
    socket.buffered = socket.buffered.saturating_add(message.len() as u64);
    if socket.ready != OPEN {
        return Ok(());
    }
    if socket.link.as_ref().is_some_and(|link| !link.send(message)) {
        // "If the data cannot be sent, e.g. because it would need to be buffered but the
        // buffer is full, the user agent must flag the WebSocket as full and then close the
        // WebSocket connection."
        log::warn!("the queue of a WebSocket is full: the connection ends");
        fail(rt, object)?;
    }
    Ok(())
}

/// "Fail the WebSocket connection": the events come in a task.
fn fail(rt: &mut Runtime, object: Gc<Object>) -> VmResult<()> {
    let socket = socket_mut(rt, object)?;
    socket.link = None;
    socket.failed = true;
    socket.ready = CLOSING;
    let id = socket.place.id;
    let sockets = Rc::clone(&state(rt)?.sockets);
    queue(rt, &sockets, id)
}

/// <https://websockets.spec.whatwg.org/#dom-websocket-close>
fn close(
    rt: &mut Runtime,
    object: Gc<Object>,
    code: Option<u16>,
    reason: Option<String>,
) -> b::Result<()> {
    let frame = if code.is_none() && reason.is_none() {
        None
    } else {
        // A reason without a code: Chromium checks the code 0 (measured).
        let code = code.unwrap_or(0);
        if code != 1000 && !(3000..=4999).contains(&code) {
            return Err(Exception::dom(
                "InvalidAccessError",
                format!(
                    "The close code must be either 1000, or between 3000 and 4999. {code} is neither."
                ),
            ));
        }
        let reason = reason.unwrap_or_default();
        if reason.len() > MAX_REASON {
            return Err(syntax_error(format!(
                "The close reason must not be greater than {MAX_REASON} UTF-8 bytes."
            )));
        }
        Some((code, reason))
    };
    let socket = socket_mut(rt, object)?;
    if socket.ready == CONNECTING {
        // Also if the server has accepted and the page does not know it yet.
        fail(rt, object)?;
    } else if socket.ready == OPEN {
        socket.ready = CLOSING;
        if let Some(link) = &socket.link {
            link.close(frame);
        }
    }
    Ok(())
}

impl g::web_socket::WebSocketImpl for WebState {
    fn constructor(
        cx: &mut Cx<'_>,
        url: String,
        protocols: DomStringOrDomStringSequence,
    ) -> b::Result<Gc<Object>> {
        let protocols = match protocols {
            DomStringOrDomStringSequence::DomString(one) => vec![one],
            DomStringOrDomStringSequence::DomStringSequence(all) => all,
        };
        construct(cx, &url, protocols)
    }

    fn url(cx: &mut Cx<'_>, this: Platform) -> b::Result<String> {
        Ok(socket_mut(cx.rt, this.object)?.url.clone())
    }

    fn ready_state(cx: &mut Cx<'_>, this: Platform) -> b::Result<u16> {
        Ok(socket_mut(cx.rt, this.object)?.ready)
    }

    fn buffered_amount(cx: &mut Cx<'_>, this: Platform) -> b::Result<u64> {
        Ok(socket_mut(cx.rt, this.object)?.buffered)
    }

    fn extensions(cx: &mut Cx<'_>, this: Platform) -> b::Result<String> {
        socket_mut(cx.rt, this.object)?;
        Ok(String::new())
    }

    fn protocol(cx: &mut Cx<'_>, this: Platform) -> b::Result<String> {
        Ok(socket_mut(cx.rt, this.object)?.protocol.clone())
    }

    fn binary_type(cx: &mut Cx<'_>, this: Platform) -> b::Result<BinaryType> {
        Ok(socket_mut(cx.rt, this.object)?.binary)
    }

    fn set_binary_type(cx: &mut Cx<'_>, this: Platform, value: BinaryType) -> b::Result<()> {
        socket_mut(cx.rt, this.object)?.binary = value;
        Ok(())
    }

    fn close(
        cx: &mut Cx<'_>,
        this: Platform,
        code: Option<u16>,
        reason: Option<String>,
    ) -> b::Result<()> {
        close(cx.rt, this.object, code, reason)
    }

    fn send(cx: &mut Cx<'_>, this: Platform, data: Value) -> b::Result<()> {
        send(cx.rt, this.object, data)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn protocols_are_tokens_and_unique() {
        let check = |list: &[&str]| {
            let list: Vec<String> = list.iter().map(|&p| p.to_owned()).collect();
            check_protocols(&list).is_ok()
        };
        assert!(check(&[]));
        assert!(check(&["a", "A", "chat.v2"]));
        assert!(!check(&["a", "a"]));
        assert!(!check(&[""]));
        assert!(!check(&["a b"]));
        assert!(!check(&["a,b"]));
        assert!(!check(&["ž"]));
        assert_eq!(shown_protocol("a b"), "a b");
        assert_eq!(shown_protocol("ž"), "\\u017E");
        assert_eq!(shown_protocol("é"), "\\u00E9");
    }
}
