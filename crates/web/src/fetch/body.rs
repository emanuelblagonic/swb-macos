//! The body of a `Request` or a `Response` (Fetch §5.1 "Body mixin",
//! <https://fetch.spec.whatwg.org/#body-mixin>; ADR 0058 section 4).
//!
//! # State
//!
//! A body is [`BodyState`]: its content ([`Content`]) and its stream. The
//! content is the complete bytes (shared by clones: an `Arc`), or only the
//! page's stream (`new Response(stream)`), or nothing after a read that
//! took the bytes. The stream is made by the first read of `body`
//! ([`stream_of`]) and kept; until then no stream object exists, so a page
//! that calls only `text()` or `json()` pays for none. A response of
//! `fetch()` has the content `Network` (M22 step 6): a reader of a body that
//! arrives in parts (`network.rs`). Its stream reads the parts as they come
//! (`Source::Network`); `clone()` adds a reader at the same position;
//! `text()` and the others without a stream wait for the end.
//!
//! `bodyUsed` is "the stream is disturbed", or without a stream "the bytes
//! were taken". A method of the mixin on a body with a stream reads it
//! fully by a native read request ([`super::consume`]); on a body without a
//! stream it takes the bytes. Both settle the promise in a task, as
//! Chromium does (probe cases `order-*`).
//!
//! The bytes count against the heap of the document
//! (`GenericData::heap_size` of the owner).
//!
//! # `Blob` and `FormData` (feature 10b)
//!
//! [`extract`] is the only place that tells the kinds of body sources
//! apart: a `Blob` (its bytes and its type) and a `FormData` (a
//! `multipart/form-data` body with a boundary) have their branches there.
//! [`convert`] makes `blob()` (type from the `Content-Type` header) and
//! `formData()` (parses `multipart/form-data` and
//! `application/x-www-form-urlencoded`; another type rejects with a
//! `TypeError`, as Chromium does).

use std::borrow::Cow;
use std::sync::Arc;

use swb_js::{Gc, GenericData, HostData, Object, Runtime, Tracer, Value, VmResult};
use swb_net::Incoming;

use super::consume;
use super::network::NetBody;
use crate::bindings::{self as b, Cx, Exception, Platform};
use crate::generated as g;
use crate::streams::readable_stream as rs;
use crate::streams::{body_source, default_reader};

/// What the stream of a body stands for.
#[derive(Debug)]
pub(crate) enum Content {
    /// The complete bytes. `chunked` is true for bytes that came from a
    /// `Blob` (the stream gives chunks of 64 KiB, not one).
    Bytes { data: Arc<Vec<u8>>, chunked: bool },
    /// Only the page's stream holds the content.
    Stream,
    /// A read took the bytes and no stream existed.
    Used,
    /// The body of a `fetch()` response, which arrives in parts: a reader of
    /// it (M22 step 6).
    Network(NetBody),
}

/// A body that is not null.
#[derive(Debug)]
pub(crate) struct BodyState {
    pub(crate) content: Content,
    /// The stream, once made (or the page's).
    pub(crate) stream: Option<Gc<Object>>,
    /// True after `clone()`: Chromium reads such a body through the streams
    /// of the tee, which takes one more task than a body that was not cloned
    /// (probe case `order-late`).
    pub(crate) teed: bool,
    /// The body from the network that this body reads, also after its reader
    /// moved into the stream or a read (not a reader itself): an abort
    /// cancels it, a clone keeps it in collect mode.
    pub(crate) network: Option<(Arc<Incoming>, u64)>,
}

impl BodyState {
    /// A body of shared bytes.
    pub(crate) fn of_bytes(data: Arc<Vec<u8>>, chunked: bool) -> BodyState {
        BodyState {
            content: Content::Bytes { data, chunked },
            stream: None,
            teed: false,
            network: None,
        }
    }

    /// A body that is the page's stream.
    pub(crate) fn of_stream(stream: Gc<Object>) -> BodyState {
        BodyState {
            content: Content::Stream,
            stream: Some(stream),
            teed: false,
            network: None,
        }
    }

    /// The body of a `fetch()` response that `body` reads.
    pub(crate) fn of_network(body: NetBody) -> BodyState {
        BodyState {
            network: Some((Arc::clone(body.incoming()), body.tag())),
            content: Content::Network(body),
            stream: None,
            teed: false,
        }
    }

    /// The bytes that the body still has, if it has them (a body that no
    /// read took).
    pub(crate) fn bytes(&self) -> Option<&Arc<Vec<u8>>> {
        match &self.content {
            Content::Bytes { data, .. } => Some(data),
            _ => None,
        }
    }

    pub(crate) fn trace(&self, tracer: &mut Tracer<'_>) {
        if let Some(stream) = self.stream {
            tracer.object(stream);
        }
    }

    /// The bytes that a body of `body` counts against the heap.
    pub(crate) fn heap_size(body: Option<&BodyState>) -> usize {
        body.map_or(0, |b| match &b.content {
            Content::Bytes { data, .. } => data.capacity(),
            // The parts count in the document's budget.
            Content::Network(_) => super::network::BODY_COST,
            _ => 0,
        })
    }
}

/// The data of a platform object that has a body.
pub(crate) trait HasBody: GenericData {
    /// The name of the interface, for the message of a `json()` that fails.
    const INTERFACE: &'static str;

    fn body_mut(&mut self) -> &mut Option<BodyState>;

    /// The signal of the `fetch()` that made the object: after it aborts,
    /// the body cannot be read (Chromium's stream errors).
    fn abort_signal(&self) -> Option<Gc<Object>> {
        None
    }

    /// The `Headers` object of the owner (for the type of `blob()` and
    /// `formData()`).
    fn headers_object(&self) -> Gc<Object>;
}

/// The data of the object `object` as a `T`.
fn data_of<T: HasBody>(rt: &mut Runtime, object: Gc<Object>) -> b::Result<&mut T> {
    let illegal = || Exception::type_error("Illegal invocation");
    let Some((_, HostData::Generic(handle))) = rt.host_object(object.into()) else {
        return Err(illegal());
    };
    rt.heap_mut()
        .generic_mut::<T>(handle)
        .map_err(|_| illegal())
}

/// What `BodyInit` extracted: the bytes and the `Content-Type` that the
/// source implies.
pub(crate) struct Extracted {
    pub(crate) bytes: Vec<u8>,
    pub(crate) content_type: Option<String>,
    /// True for a `Blob` (its stream gives chunks of 64 KiB).
    pub(crate) from_blob: bool,
}

impl Extracted {
    /// The body that the bytes make.
    pub(crate) fn into_body(self) -> BodyState {
        BodyState::of_bytes(Arc::new(self.bytes), self.from_blob)
    }
}

/// Fetch "extract a body" for a `BodyInit` value that is not `null` and not
/// a `ReadableStream` (the callers handle a stream).
///
/// <https://fetch.spec.whatwg.org/#concept-bodyinit-extract>
pub(crate) fn extract(rt: &mut Runtime, value: Value) -> b::Result<Extracted> {
    if let Value::Object(object) = value {
        if rt.implements(value, g::URL_SEARCH_PARAMS)
            && let Some(query) = crate::url_api::query_of(rt, object)
        {
            return Ok(Extracted {
                bytes: query.into_bytes(),
                content_type: Some("application/x-www-form-urlencoded;charset=UTF-8".to_owned()),
                from_blob: false,
            });
        }
        if let Some(blob) = crate::file_api::blob_of(rt, value) {
            let bytes = blob.bytes.to_vec();
            let content_type = (!blob.kind.is_empty()).then(|| blob.kind.clone());
            return Ok(Extracted {
                bytes,
                content_type,
                from_blob: true,
            });
        }
        if crate::file_api::is_form_data(rt, value) {
            let (bytes, content_type) = crate::file_api::multipart_body(rt, object)?;
            return Ok(Extracted {
                bytes,
                content_type: Some(content_type),
                from_blob: false,
            });
        }
        if let Some(bytes) = crate::file_api::buffer_bytes(rt, object)? {
            return Ok(Extracted {
                bytes,
                content_type: None,
                from_blob: false,
            });
        }
    }
    let text = b::convert::usv_string(rt, value)?;
    Ok(Extracted {
        bytes: text.into_bytes(),
        content_type: Some("text/plain;charset=UTF-8".to_owned()),
        from_blob: false,
    })
}

/// The `ReadableStream` that `value` is, if it is one.
pub(crate) fn stream_value(rt: &Runtime, value: Value) -> Option<Gc<Object>> {
    match value {
        Value::Object(object) if rt.implements(value, g::READABLE_STREAM) => Some(object),
        _ => None,
    }
}

/// True if the stream is disturbed or locked (Fetch "unusable").
pub(crate) fn stream_unusable(rt: &mut Runtime, stream: Gc<Object>) -> VmResult<bool> {
    Ok(rs::data(rt, stream)?.disturbed || rs::is_locked(rt, stream)?)
}

/// What a read of the body returns.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Read {
    ArrayBuffer,
    Blob,
    Bytes,
    FormData,
    Json,
    Text,
}

/// UTF-8 decode of a body: the BOM goes, invalid bytes become U+FFFD.
pub(crate) fn utf8_text(bytes: &[u8]) -> String {
    let bytes = bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(bytes);
    String::from_utf8_lossy(bytes).into_owned()
}

/// The error of an aborted `fetch()` that a body read finds (measured:
/// `AbortError` "The user aborted a request.").
pub(crate) fn abort_error(rt: &mut Runtime, realm: u32) -> b::Result<Value> {
    Ok(b::dom_exception::create(
        rt,
        realm,
        g::DOM_EXCEPTION,
        "AbortError",
        "The user aborted a request.",
    )?
    .into())
}

/// The error of the stream of a body whose `fetch()` was aborted (measured
/// in Chromium 148, `tools/probes/fetch-bodies.json`: an `AbortError` with
/// the message `BodyStreamBuffer was aborted`, whatever the reason).
pub(crate) fn stream_abort_error(rt: &mut Runtime, realm: u32) -> b::Result<Value> {
    Ok(b::dom_exception::create(
        rt,
        realm,
        g::DOM_EXCEPTION,
        "AbortError",
        "BodyStreamBuffer was aborted",
    )?
    .into())
}

/// The realm of the platform object `this`.
fn realm_of(rt: &Runtime, this: Gc<Object>) -> u32 {
    rt.host_object_realm(this.into())
        .unwrap_or_else(|| rt.running_realm())
}

/// `body` of `this`: `None` for a null body, else the stream. The first
/// call makes the stream (from the bytes, or closed, locked and disturbed
/// for a body that a read took) and keeps it.
pub(crate) fn stream_of<T: HasBody>(
    rt: &mut Runtime,
    this: Gc<Object>,
) -> b::Result<Option<Gc<Object>>> {
    let data = data_of::<T>(rt, this)?;
    let signal = data.abort_signal();
    let Some(body) = data.body_mut().as_ref() else {
        return Ok(None);
    };
    if let Some(stream) = body.stream {
        return Ok(Some(stream));
    }
    let network = matches!(body.content, Content::Network(_));
    let content = match &body.content {
        Content::Bytes { data, chunked } => Some((Arc::clone(data), *chunked)),
        _ => None,
    };
    let realm = realm_of(rt, this);
    let stream = if network {
        // The reader moves into the stream's source.
        let taken = data_of::<T>(rt, this)?
            .body_mut()
            .as_mut()
            .map(|body| std::mem::replace(&mut body.content, Content::Stream));
        let Some(Content::Network(reader)) = taken else {
            return Ok(None);
        };
        body_source::network_stream(rt, realm, reader)?
    } else if let Some((data, chunked)) = content {
        body_source::vector_stream(rt, realm, data, chunked)?
    } else {
        let stream = body_source::vector_stream(rt, realm, Arc::new(Vec::new()), false)?;
        use_up(rt, realm, stream)?;
        stream
    };
    // Keep the stream before anything else can collect.
    if let Some(body) = data_of::<T>(rt, this)?.body_mut() {
        body.stream = Some(stream);
    }
    if let Some(signal) = signal
        && crate::abort::is_aborted(rt, signal)?
    {
        let error = stream_abort_error(rt, realm)?;
        rs::error(rt, stream, error)?;
    }
    Ok(Some(stream))
}

/// Disturbs and locks `stream`: what a use of the body by another object
/// (`new Request(request)`) does to it.
pub(crate) fn use_up(rt: &mut Runtime, realm: u32, stream: Gc<Object>) -> b::Result<()> {
    let state = rs::data(rt, stream)?;
    state.disturbed = true;
    if state.state == rs::StreamState::Readable {
        rs::cancel(rt, stream, Value::Undefined)?;
    }
    if !rs::is_locked(rt, stream)? {
        default_reader::acquire(rt, realm, stream)?;
    }
    Ok(())
}

/// True if the body of `this` was used: its stream is disturbed, or the
/// bytes of a body without a stream were taken.
pub(crate) fn is_used<T: HasBody>(rt: &mut Runtime, this: Gc<Object>) -> b::Result<bool> {
    let state = match data_of::<T>(rt, this)?.body_mut() {
        None => return Ok(false),
        Some(body) => (body.stream, matches!(body.content, Content::Used)),
    };
    match state {
        (Some(stream), _) => Ok(rs::data(rt, stream)?.disturbed),
        (None, used) => Ok(used),
    }
}

/// True if the body of `this` is used or its stream is locked ("unusable").
pub(crate) fn is_unusable<T: HasBody>(rt: &mut Runtime, this: Gc<Object>) -> b::Result<bool> {
    if is_used::<T>(rt, this)? {
        return Ok(true);
    }
    let stream = data_of::<T>(rt, this)?
        .body_mut()
        .as_ref()
        .and_then(|b| b.stream);
    match stream {
        Some(stream) => Ok(rs::is_locked(rt, stream)?),
        None => Ok(false),
    }
}

/// The body of the clone of `this` (Fetch "clone a body"): the bytes are
/// shared; a stream is teed, and `this` keeps the first branch. `message`
/// is the `TypeError` of a body that is used or locked.
pub(crate) fn clone_body<T: HasBody>(
    rt: &mut Runtime,
    this: Gc<Object>,
    message: &'static str,
) -> b::Result<Option<BodyState>> {
    if data_of::<T>(rt, this)?.body_mut().is_none() {
        return Ok(None);
    }
    if is_unusable::<T>(rt, this)? {
        return Err(Exception::type_error(message));
    }
    let Some(body) = data_of::<T>(rt, this)?.body_mut().as_mut() else {
        return Ok(None);
    };
    let content = match &body.content {
        Content::Bytes { data, chunked } => Content::Bytes {
            data: Arc::clone(data),
            chunked: *chunked,
        },
        Content::Stream => Content::Stream,
        Content::Used => Content::Used,
        // A second reader at the same position.
        Content::Network(reader) => Content::Network(reader.fork()),
    };
    let network = body.network.clone();
    if let Some((incoming, _)) = &network {
        // A body with two readers never waits for one of them.
        incoming.pin_collect();
    }
    // Chromium reads both bodies through the streams of a tee, whether or
    // not one existed.
    body.teed = true;
    let Some(stream) = body.stream else {
        return Ok(Some(BodyState {
            content,
            stream: None,
            teed: true,
            network,
        }));
    };
    let [first, second] = crate::streams::tee_for_clone(rt, stream)?;
    if let Some(body) = data_of::<T>(rt, this)?.body_mut() {
        body.stream = Some(first);
    }
    Ok(Some(BodyState {
        content,
        stream: Some(second),
        teed: true,
        network,
    }))
}

/// The body that a new request takes from its input request `from`: the
/// bytes (shared), while `from` becomes used (its stream is disturbed and
/// locked). `None` if `from` has none.
pub(crate) fn take_body<T: HasBody>(
    rt: &mut Runtime,
    from: Gc<Object>,
) -> b::Result<Option<BodyState>> {
    let Some(body) = data_of::<T>(rt, from)?.body_mut().as_mut() else {
        return Ok(None);
    };
    let (content, stream) = match &body.content {
        Content::Bytes { data, chunked } => (
            Content::Bytes {
                data: Arc::clone(data),
                chunked: *chunked,
            },
            body.stream,
        ),
        _ => (Content::Used, body.stream),
    };
    match stream {
        Some(stream) => {
            let realm = realm_of(rt, from);
            use_up(rt, realm, stream)?;
        }
        None => {
            if let Some(body) = data_of::<T>(rt, from)?.body_mut() {
                body.content = Content::Used;
            }
        }
    }
    Ok(Some(BodyState {
        content,
        stream: None,
        teed: false,
        network: None,
    }))
}

/// What a read of a body does.
enum Plan {
    Null,
    Stream(Gc<Object>),
    /// A stream that is still as `stream_of` made it, over bytes that no
    /// read took.
    Pristine(Gc<Object>, Arc<Vec<u8>>, bool),
    Bytes(Arc<Vec<u8>>, bool),
    /// A body from the network without a stream: its reader.
    Network(NetBody),
    Used,
}
/// A read of the body of `this` (Fetch "consume body"): the promise that
/// `arrayBuffer()`, `text()` and the others return. A body that was used
/// or is locked is an exception (a rejected promise).
pub(crate) fn read<T: HasBody>(
    cx: &mut Cx<'_>,
    this: Platform,
    what: Read,
) -> b::Result<Gc<Object>> {
    let this = this.object;
    // An aborted `fetch()` errors the body stream, whatever its reason
    // (measured: AbortError "The user aborted a request."); the body stays
    // unread.
    let (signal, headers) = {
        let data = data_of::<T>(cx.rt, this)?;
        (data.abort_signal(), data.headers_object())
    };
    let realm = cx.realm();
    if let Some(signal) = signal
        && data_of::<T>(cx.rt, this)?.body_mut().is_some()
        && crate::abort::is_aborted(cx.rt, signal)?
    {
        // A rejected promise, not an exception: the stream's error has no
        // "Failed to execute" context.
        let error = abort_error(cx.rt, realm)?;
        return b::convert::rejected_promise(cx.rt, realm, error);
    }
    let plan = match data_of::<T>(cx.rt, this)?.body_mut().as_mut() {
        None => Plan::Null,
        Some(body) => {
            // Chromium reads a cloned body or a Blob through streams: one
            // task more.
            let slow = body.teed || matches!(&body.content, Content::Bytes { chunked: true, .. });
            match (body.stream, &body.content) {
                (Some(stream), Content::Bytes { data, .. }) if !body.teed => {
                    Plan::Pristine(stream, Arc::clone(data), slow)
                }
                (Some(stream), _) => Plan::Stream(stream),
                (None, _) => match std::mem::replace(&mut body.content, Content::Used) {
                    Content::Bytes { data, .. } => Plan::Bytes(data, slow),
                    Content::Network(reader) => Plan::Network(reader),
                    _ => Plan::Used,
                },
            }
        }
    };
    let context = (what == Read::Json).then_some(T::INTERFACE);
    match plan {
        // A null body reads as empty bytes.
        Plan::Null => match convert(cx.rt, realm, headers, what, Cow::Borrowed(&[]), context)? {
            Ok(value) => b::convert::promise(cx.rt, realm, value),
            Err(reason) => b::convert::rejected_promise(cx.rt, realm, reason),
        },
        Plan::Pristine(stream, data, slow) => {
            if rs::data(cx.rt, stream)?.disturbed || rs::is_locked(cx.rt, stream)? {
                return read_stream(cx, realm, headers, what, stream);
            }
            // The stream is used up, as a read of it would: disturbed and
            // locked.
            use_up(cx.rt, realm, stream)?;
            if let Some(body) = data_of::<T>(cx.rt, this)?.body_mut() {
                body.content = Content::Used;
            }
            Ok(consume::start_bytes(
                cx.rt, realm, headers, what, data, slow, context,
            )?)
        }
        Plan::Stream(stream) => read_stream(cx, realm, headers, what, stream),
        Plan::Bytes(data, slow) => Ok(consume::start_bytes(
            cx.rt, realm, headers, what, data, slow, context,
        )?),
        Plan::Network(reader) => Ok(consume::start_network(
            cx.rt, realm, headers, what, reader, context,
        )?),
        Plan::Used => Err(Exception::type_error("body stream already read")),
    }
}

/// A read of a body with the stream `stream`.
fn read_stream(
    cx: &mut Cx<'_>,
    realm: u32,
    headers: Gc<Object>,
    what: Read,
    stream: Gc<Object>,
) -> b::Result<Gc<Object>> {
    // Chromium checks "disturbed" before "locked".
    if rs::data(cx.rt, stream)?.disturbed {
        return Err(Exception::type_error("body stream already read"));
    }
    if rs::is_locked(cx.rt, stream)? {
        return Err(Exception::type_error("body stream is locked"));
    }
    consume::start_stream(cx.rt, realm, headers, what, stream)
}

/// The value of a read of `bytes`: a value for the promise, or the value
/// that rejects it.
pub(crate) type Converted = Result<Value, Value>;

/// The value that a read of `what` makes of `bytes` (the type of a blob
/// and of a form comes from `headers`). `context` is the interface that
/// the message of a `SyntaxError` of `json()` names: Chromium gives the
/// error of a body without a stream the prefix "Failed to execute 'json'
/// on 'Response': " and the error of a stream none.
pub(crate) fn convert(
    rt: &mut Runtime,
    realm: u32,
    headers: Gc<Object>,
    what: Read,
    bytes: Cow<'_, [u8]>,
    context: Option<&'static str>,
) -> b::Result<Converted> {
    let value = match what {
        Read::Text => b::to_js::string(rt, &utf8_text(&bytes))?,
        Read::Json => match parse_json(rt, &utf8_text(&bytes), context) {
            Ok(value) => value,
            Err(exception) => {
                return Ok(Err(crate::streams::default_controller::exception_value(
                    rt, exception,
                )?));
            }
        },
        Read::ArrayBuffer => rt
            .create_array_buffer(realm, bytes.into_owned(), None)?
            .into(),
        Read::Bytes => {
            let bytes = bytes.into_owned();
            let length = bytes.len();
            let buffer = rt.create_array_buffer(realm, bytes, None)?;
            rt.create_view(realm, Some("Uint8"), buffer, 0, Some(length))?
                .into()
        }
        Read::Blob => {
            let kind = super::headers::value_of(rt, headers, "content-type")?.unwrap_or_default();
            crate::file_api::make_blob(rt, realm, bytes.into_owned(), &kind)?.into()
        }
        Read::FormData => {
            let kind = super::headers::value_of(rt, headers, "content-type")?.unwrap_or_default();
            let Some(form_data) = parse_form_data(rt, realm, &bytes, &kind)? else {
                return Ok(Err(rt
                    .new_error(swb_js::ThrowKind::TypeError, "Failed to fetch")?
                    .into()));
            };
            form_data.into()
        }
    };
    Ok(Ok(value))
}

/// `JSON.parse(text)`, or `null` when the text is not JSON (the `json`
/// response of an `XMLHttpRequest`).
pub(crate) fn parse_json_or_null(rt: &mut Runtime, text: &str) -> Value {
    parse_json(rt, text, None).unwrap_or(Value::Null)
}

/// `JSON.parse(text)`; a `SyntaxError` is the exception of the read, with
/// the prefix of `interface`'s `json()` if there is one.
fn parse_json(rt: &mut Runtime, text: &str, interface: Option<&str>) -> b::Result<Value> {
    let (json, parse) = json_function(rt, "parse")?;
    let text = b::to_js::string(rt, text)?;
    match rt.call_function(parse, json, &[text]) {
        Ok(value) => Ok(value),
        Err(swb_js::ScriptError::Uncaught { name, message, .. })
            if name == "SyntaxError" && interface.is_some() =>
        {
            let message = format!(
                "Failed to execute 'json' on '{}': {message}",
                interface.unwrap_or_default()
            );
            let error = rt.new_error(swb_js::ThrowKind::SyntaxError, &message)?;
            Err(Exception::Js(swb_js::VmError::Throw(error.into())))
        }
        Err(swb_js::ScriptError::Uncaught { .. }) => {
            Err(Exception::Js(swb_js::VmError::Throw(rt.last_value())))
        }
        Err(error) => Err(Exception::type_error(error.to_string())),
    }
}

/// `JSON.stringify(value)` as a string; `None` when it gives `undefined`.
pub(crate) fn stringify_json(rt: &mut Runtime, value: Value) -> b::Result<Option<String>> {
    let (json, stringify) = json_function(rt, "stringify")?;
    match rt.call_function(stringify, json, &[value]) {
        Ok(Value::Undefined) => Ok(None),
        Ok(text) => Ok(Some(b::convert::usv_string(rt, text)?)),
        // A `TypeError` of the serializer gets the context of the call
        // (Chromium: "Failed to execute 'json' on 'Response': ...").
        Err(swb_js::ScriptError::Uncaught { name, message, .. }) if name == "TypeError" => {
            Err(Exception::type_error(message))
        }
        Err(swb_js::ScriptError::Uncaught { .. }) => {
            Err(Exception::Js(swb_js::VmError::Throw(rt.last_value())))
        }
        Err(error) => Err(Exception::type_error(error.to_string())),
    }
}

/// The `JSON` object of the global object and its function `name`.
/// (Deviation: a page that replaced `JSON.parse` changes `json()`.)
fn json_function(rt: &mut Runtime, name: &str) -> b::Result<(Value, Value)> {
    let global = crate::state::window_global(rt)?;
    let key = rt.key_from_str("JSON")?;
    let json = rt.get_key(global.into(), key)?;
    let key = rt.key_from_str(name)?;
    let function = rt.get_key(json, key)?;
    Ok((json, function))
}

/// The `FormData` that a body of type `kind` stands for: a
/// `multipart/form-data` body (HTML "multipart/form-data decoding": the
/// parts with their `Content-Disposition`) or an
/// `application/x-www-form-urlencoded` body. `None` for another type or a
/// malformed multipart body.
fn parse_form_data(
    rt: &mut Runtime,
    realm: u32,
    bytes: &[u8],
    kind: &str,
) -> b::Result<Option<Gc<Object>>> {
    let lower = kind.to_ascii_lowercase();
    let entries = if lower.starts_with("application/x-www-form-urlencoded") {
        crate::file_api::urlencoded_entries(&utf8_text(bytes))
    } else if lower.starts_with("multipart/form-data") {
        let Some(boundary) = boundary_of(kind) else {
            return Ok(None);
        };
        match crate::file_api::parse_multipart(rt, realm, bytes, &boundary)? {
            Some(entries) => entries,
            None => return Ok(None),
        }
    } else {
        return Ok(None);
    };
    Ok(Some(crate::file_api::new_form_data(rt, realm, entries)?))
}

/// The `boundary` parameter of a `multipart/form-data` type.
fn boundary_of(kind: &str) -> Option<String> {
    let lower = kind.to_ascii_lowercase();
    let at = lower.find("boundary=")?;
    let rest = kind.get(at + "boundary=".len()..)?;
    let value = if let Some(quoted) = rest.strip_prefix('"') {
        quoted.split('"').next()?
    } else {
        rest.split(';').next()?.trim()
    };
    (!value.is_empty()).then(|| value.to_owned())
}
