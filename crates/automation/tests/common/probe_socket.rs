//! The WebSocket server of the probe tests (M27 step 2): a Rust version of
//! `tools/swbtools/probe_socket.py`, which answers the handshakes of the `socket` resources of
//! the cases and runs their scripts (messages, fragments, pings, echo, wait, close, drop,
//! invalid frames, raw bytes). It writes the same `socket` object into the `__log` entry of
//! the handshake, so the queries of the probe files read the same fields in swb and in
//! Chromium. A change of the `socket` object needs a change of both servers. The tests of
//! `WebSocket` and `EventSource` on the real network path use a third, smaller server:
//! `crates/engine/tests/sockets/server.rs`.
//!
//! The tests do not use the network: the server listens on `127.0.0.1` and the page's
//! fetcher gives its connections to a dialer
//! ([`swb_net::SocketDialer::to_address`]) that goes to this port whatever the URL names.
//! RFC 6455: <https://www.rfc-editor.org/rfc/rfc6455>.

use std::collections::HashMap;
use std::fmt::Write as _;
use std::io::{Read, Write};
use std::net::{Shutdown, SocketAddr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use serde_json::{Map, Value, json};

/// The longest life of a connection.
const SESSION: Duration = Duration::from_secs(60);
/// How long a `wait` action waits by default.
const WAIT_MS: u64 = 10_000;
/// How long the server waits for the client's close frame after its own.
const CLOSE_MS: u64 = 5_000;
/// The longest client frame.
const MAX_FRAME: u64 = 16 << 20;
/// The characters of a text frame that the log keeps.
const LOG_TEXT: usize = 200;
/// The most frames that the log of one connection keeps; it counts the rest (as the Python
/// server).
const LOG_FRAMES: usize = 1000;

/// How a resource answers a handshake (`SocketSpec` of `probe_cases.py`).
#[derive(Clone, Debug)]
pub(crate) struct SocketSpec {
    actions: Vec<Value>,
    protocol: String,
    fixed_protocol: Option<String>,
    refuse: Option<u16>,
    never: bool,
    bad_accept: bool,
    reply_close: bool,
    headers: Vec<(String, String)>,
}

impl SocketSpec {
    /// The spec of the `socket` key of a resource; `expand` replaces the placeholders of the
    /// headers.
    pub(crate) fn of(value: &Value, expand: &dyn Fn(&str) -> String) -> SocketSpec {
        let text = |key: &str| value.get(key).and_then(Value::as_str).map(str::to_owned);
        let flag =
            |key: &str, default: bool| value.get(key).and_then(Value::as_bool).unwrap_or(default);
        let mut headers = Vec::new();
        for (name, item) in value
            .get("headers")
            .and_then(Value::as_object)
            .into_iter()
            .flatten()
        {
            let items = item
                .as_array()
                .cloned()
                .unwrap_or_else(|| vec![item.clone()]);
            for item in items {
                headers.push((name.clone(), expand(item.as_str().unwrap_or(""))));
            }
        }
        SocketSpec {
            actions: value
                .get("actions")
                .and_then(Value::as_array)
                .cloned()
                .unwrap_or_default(),
            protocol: text("protocol").unwrap_or_else(|| "none".to_owned()),
            fixed_protocol: text("fixed_protocol"),
            refuse: value
                .get("refuse")
                .and_then(Value::as_u64)
                .map(|s| s as u16),
            never: flag("never", false),
            bad_accept: flag("bad_accept", false),
            reply_close: flag("reply_close", true),
            headers,
        }
    }
}

/// The log of the case (`__log`): the entries of the page's requests and of the handshakes.
pub(crate) type Log = Arc<Mutex<Vec<Value>>>;

static SEQ: AtomicU64 = AtomicU64::new(1);

/// The server: one thread that accepts, one per connection. Dropping it ends them all.
pub(crate) struct SocketServer {
    address: SocketAddr,
    stop: Arc<AtomicBool>,
    accept: Option<JoinHandle<()>>,
    sessions: Arc<Mutex<Vec<JoinHandle<()>>>>,
}

impl SocketServer {
    /// Starts a server for the resources `specs` (by name: the path after `/case/`).
    pub(crate) fn start(specs: HashMap<String, SocketSpec>, log: Log) -> SocketServer {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let stop = Arc::new(AtomicBool::new(false));
        let sessions = Arc::new(Mutex::new(Vec::new()));
        let specs = Arc::new(specs);
        let accept = {
            let (stop, sessions) = (Arc::clone(&stop), Arc::clone(&sessions));
            std::thread::spawn(move || {
                for connection in listener.incoming() {
                    if stop.load(Ordering::Relaxed) {
                        return;
                    }
                    let Ok(connection) = connection else { continue };
                    let (specs, log, stop) =
                        (Arc::clone(&specs), Arc::clone(&log), Arc::clone(&stop));
                    let session =
                        std::thread::spawn(move || serve(connection, &specs, &log, &stop));
                    lock(&sessions).push(session);
                }
            })
        };
        SocketServer {
            address,
            stop,
            accept: Some(accept),
            sessions,
        }
    }

    /// The address that the dialer of the page connects to.
    pub(crate) fn address(&self) -> SocketAddr {
        self.address
    }
}

impl Drop for SocketServer {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        // Wakes the accepting thread.
        drop(TcpStream::connect(self.address));
        if let Some(accept) = self.accept.take() {
            accept.join().ok();
        }
        let sessions = std::mem::take(&mut *lock(&self.sessions));
        for session in sessions {
            session.join().ok();
        }
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

// ----- Frames -----

fn encode_frame(opcode: u8, payload: &[u8], fin: bool, mask: Option<[u8; 4]>, rsv: u8) -> Vec<u8> {
    let mut out = vec![(u8::from(fin) << 7) | (rsv << 4) | opcode];
    let flag = if mask.is_some() { 0x80 } else { 0 };
    match payload.len() {
        n if n < 126 => out.push(flag | n as u8),
        n if n < 1 << 16 => {
            out.push(flag | 0x7e);
            out.extend_from_slice(&(n as u16).to_be_bytes());
        }
        n => {
            out.push(flag | 0x7f);
            out.extend_from_slice(&(n as u64).to_be_bytes());
        }
    }
    match mask {
        Some(key) => {
            out.extend_from_slice(&key);
            out.extend(payload.iter().enumerate().map(|(i, b)| b ^ key[i % 4]));
        }
        None => out.extend_from_slice(payload),
    }
    out
}

fn frame(opcode: u8, payload: &[u8]) -> Vec<u8> {
    encode_frame(opcode, payload, true, None, 0)
}

struct Frame {
    opcode: u8,
    fin: bool,
    masked: bool,
    payload: Vec<u8>,
}

/// Decodes the frames of a byte stream that arrives in pieces; `Err` with the announced length
/// of a payload above [`MAX_FRAME`].
#[derive(Default)]
struct Parser(Vec<u8>);

impl Parser {
    fn feed(&mut self, data: &[u8]) -> Result<Vec<Frame>, u64> {
        self.0.extend_from_slice(data);
        let mut frames = Vec::new();
        while let Some(frame) = self.next()? {
            frames.push(frame);
        }
        Ok(frames)
    }

    fn next(&mut self) -> Result<Option<Frame>, u64> {
        let buffer = &self.0;
        if buffer.len() < 2 {
            return Ok(None);
        }
        let (first, second) = (buffer[0], buffer[1]);
        let (mut length, mut offset) = (u64::from(second & 0x7f), 2);
        if length == 126 {
            let Some(bytes) = buffer.get(2..4) else {
                return Ok(None);
            };
            length = u64::from(u16::from_be_bytes([bytes[0], bytes[1]]));
            offset = 4;
        } else if length == 127 {
            let Some(bytes) = buffer.get(2..10) else {
                return Ok(None);
            };
            length = u64::from_be_bytes(bytes.try_into().unwrap());
            offset = 10;
        }
        if length > MAX_FRAME {
            return Err(length);
        }
        let masked = second & 0x80 != 0;
        let mut mask = [0; 4];
        if masked {
            let Some(bytes) = buffer.get(offset..offset + 4) else {
                return Ok(None);
            };
            mask.copy_from_slice(bytes);
            offset += 4;
        }
        let end = offset + length as usize;
        let Some(payload) = buffer.get(offset..end) else {
            return Ok(None);
        };
        let payload: Vec<u8> = if masked {
            payload
                .iter()
                .enumerate()
                .map(|(i, b)| b ^ mask[i % 4])
                .collect()
        } else {
            payload.to_vec()
        };
        self.0.drain(..end);
        Ok(Some(Frame {
            opcode: first & 0x0f,
            fin: first & 0x80 != 0,
            masked,
            payload,
        }))
    }
}

fn invalid_frames(kind: &str) -> Vec<u8> {
    let mask = Some([1, 2, 3, 4]);
    match kind {
        "utf8" => frame(1, b"ok\xff\xfe"),
        "masked" => encode_frame(1, b"x", true, mask, 0),
        "reserved_opcode" => frame(3, b"x"),
        "reserved_control" => frame(0xb, b"x"),
        "reserved_bits" => encode_frame(1, b"x", true, None, 4),
        "big_control" => frame(9, &[b'x'; 126]),
        "fragmented_control" => encode_frame(9, b"x", false, None, 0),
        "continuation_first" => frame(0, b"x"),
        "interleaved" => [encode_frame(1, b"a", false, None, 0), frame(1, b"b")].concat(),
        "close_one_byte" => frame(8, &[3]),
        "close_bad_code" => frame(8, &1005_u16.to_be_bytes()),
        "close_low_code" => frame(8, &999_u16.to_be_bytes()),
        "close_bad_utf8" => frame(8, &[0x03, 0xe8, 0xff]),
        other => panic!("unknown invalid frame kind {other}"),
    }
}

fn base64(text: &str) -> Vec<u8> {
    data_encoding::BASE64.decode(text.as_bytes()).unwrap()
}

fn close_payload(spec: &Value) -> Vec<u8> {
    let Some(code) = spec.get("code").and_then(Value::as_u64) else {
        return Vec::new();
    };
    let mut out = (code as u16).to_be_bytes().to_vec();
    out.extend_from_slice(
        spec.get("reason")
            .and_then(Value::as_str)
            .unwrap_or("")
            .as_bytes(),
    );
    out
}

// ----- The handshake -----

struct Request {
    method: String,
    path: String,
    query: String,
    headers: Vec<(String, String)>,
}

impl Request {
    fn get(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(n, _)| n.eq_ignore_ascii_case(name))
            .map(|(_, v)| v.as_str())
    }

    fn all(&self, name: &str) -> Vec<&str> {
        self.headers
            .iter()
            .filter(|(n, _)| n.eq_ignore_ascii_case(name))
            .map(|(_, v)| v.as_str())
            .collect()
    }
}

fn read_request(connection: &mut TcpStream) -> Option<Request> {
    let mut head = Vec::new();
    let mut chunk = [0; 1024];
    while !head.windows(4).any(|w| w == b"\r\n\r\n") {
        let read = connection.read(&mut chunk).ok().filter(|&n| n > 0)?;
        head.extend_from_slice(&chunk[..read]);
        if head.len() > 64 << 10 {
            return None;
        }
    }
    let text = String::from_utf8_lossy(&head).into_owned();
    let mut lines = text.split("\r\n");
    let mut start = lines.next()?.split(' ');
    let (method, target) = (start.next()?.to_owned(), start.next()?.to_owned());
    let (path, query) = target.split_once('?').unwrap_or((&target, ""));
    let headers = lines
        .filter_map(|line| line.split_once(':'))
        .map(|(n, v)| (n.trim().to_owned(), v.trim().to_owned()))
        .collect();
    Some(Request {
        method,
        path: path.to_owned(),
        query: query.to_owned(),
        headers,
    })
}

fn tokens(value: Option<&str>) -> Vec<String> {
    value
        .unwrap_or("")
        .split(',')
        .map(|t| t.trim().to_ascii_lowercase())
        .filter(|t| !t.is_empty())
        .collect()
}

fn key_length(key: Option<&str>) -> Option<i64> {
    let key = key?;
    match data_encoding::BASE64.decode(key.trim().as_bytes()) {
        Ok(bytes) => Some(bytes.len() as i64),
        Err(_) => Some(-1),
    }
}

/// Why a request is no valid handshake (RFC 6455 section 4.2.1).
fn check_handshake(request: &Request) -> Option<&'static str> {
    if request.method != "GET" {
        return Some("method");
    }
    if !tokens(request.get("Upgrade")).contains(&"websocket".to_owned()) {
        return Some("upgrade");
    }
    if !tokens(request.get("Connection")).contains(&"upgrade".to_owned()) {
        return Some("connection");
    }
    if request.get("Sec-WebSocket-Version").map(str::trim) != Some("13") {
        return Some("version");
    }
    if key_length(request.get("Sec-WebSocket-Key")) != Some(16) {
        return Some("key");
    }
    None
}

fn serve(
    mut connection: TcpStream,
    specs: &HashMap<String, SocketSpec>,
    log: &Log,
    stop: &Arc<AtomicBool>,
) {
    let Some(request) = read_request(&mut connection) else {
        return;
    };
    let Some(spec) = request
        .path
        .strip_prefix("/case/")
        .and_then(|name| specs.get(name))
    else {
        let _ = connection
            .write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
        return;
    };
    let name = request.path.trim_start_matches("/case/").to_owned();
    let host = request.get("Host").unwrap_or("");
    let seq = SEQ.fetch_add(1, Ordering::Relaxed);
    lock(log).push(json!({
        "_seq": seq,
        "method": request.method,
        "path": name,
        "server": if host.ends_with(":8001") { "other" } else { "main" },
        "origin": request.get("Origin"),
        "cookie": request.get("Cookie"),
        "headers": {},
        "body": null,
    }));
    let session = Session {
        spec: spec.clone(),
        log: Arc::clone(log),
        seq,
        stop: Arc::clone(stop),
        send_lock: Mutex::new(()),
        state: Mutex::new(State::default()),
        changed: Condvar::new(),
        deadline: Instant::now() + SESSION,
        connection,
    };
    session.run(&request);
}

// ----- The session -----

#[derive(Default)]
struct State {
    /// The data messages that the client has completed.
    messages: u64,
    dead: bool,
    close_sent: bool,
    echo: bool,
    reset: bool,
    frames: Vec<Value>,
    frames_dropped: u64,
    end: String,
}

struct Session {
    spec: SocketSpec,
    log: Log,
    seq: u64,
    stop: Arc<AtomicBool>,
    send_lock: Mutex<()>,
    state: Mutex<State>,
    changed: Condvar,
    deadline: Instant,
    connection: TcpStream,
}

impl Session {
    fn stopped(&self) -> bool {
        self.stop.load(Ordering::Relaxed)
    }

    /// Adds fields to the `socket` object of the log entry.
    fn note(&self, fields: &Value) {
        let mut log = lock(&self.log);
        let Some(entry) = log.iter_mut().find(|e| e["_seq"] == self.seq) else {
            return;
        };
        let socket = entry
            .as_object_mut()
            .unwrap()
            .entry("socket")
            .or_insert_with(|| json!({}));
        if let (Some(socket), Some(fields)) = (socket.as_object_mut(), fields.as_object()) {
            for (k, v) in fields {
                socket.insert(k.clone(), v.clone());
            }
        }
    }

    fn finish(&self, end: &str) {
        let mut state = lock(&self.state);
        if state.end.is_empty() {
            end.clone_into(&mut state.end);
            self.note(&json!({ "end": end }));
        }
        state.dead = true;
        self.changed.notify_all();
    }

    fn dead(&self) -> bool {
        lock(&self.state).dead
    }

    fn send(&self, data: &[u8]) -> bool {
        if self.dead() {
            return false;
        }
        let guard = lock(&self.send_lock);
        if (&self.connection).write_all(data).is_err() {
            drop(guard);
            self.finish("send-failed");
            return false;
        }
        true
    }

    fn sleep(&self, ms: u64) {
        let end = Instant::now() + Duration::from_millis(ms);
        while Instant::now() < end && !self.stopped() {
            std::thread::sleep(Duration::from_millis(5).min(end - Instant::now()));
        }
    }

    fn shutdown(&self, how: Shutdown) {
        drop(self.connection.shutdown(how));
    }

    fn http(&self, status: u16, headers: &[(String, String)]) {
        let mut head =
            format!("HTTP/1.1 {status} Refused\r\nContent-Length: 0\r\nConnection: close\r\n");
        for (name, value) in headers {
            write!(head, "{name}: {value}\r\n").unwrap();
        }
        head.push_str("\r\n");
        self.send(head.as_bytes());
    }

    fn handshake(&self, request: &Request) -> bool {
        let mut names: Vec<String> = request
            .headers
            .iter()
            .map(|(n, _)| n.to_ascii_lowercase())
            .collect();
        names.sort();
        names.dedup();
        let protocols: Vec<String> = request
            .all("Sec-WebSocket-Protocol")
            .iter()
            .flat_map(|v| v.split(','))
            .map(|t| t.trim().to_owned())
            .filter(|t| !t.is_empty())
            .collect();
        self.note(&json!({
            "query": request.query,
            "version": request.get("Sec-WebSocket-Version"),
            "key_length": key_length(request.get("Sec-WebSocket-Key")),
            "upgrade": request.get("Upgrade"),
            "connection": request.get("Connection"),
            "protocols": protocols,
            "extensions": request.get("Sec-WebSocket-Extensions"),
            "user_agent": request.get("User-Agent").is_some_and(|v| !v.is_empty()),
            "header_names": names,
            "frames": [],
        }));
        let spec = &self.spec;
        if let Some(problem) = check_handshake(request) {
            self.note(&json!({ "status": 400, "problem": problem }));
            let extra = if problem == "version" {
                vec![("Sec-WebSocket-Version".to_owned(), "13".to_owned())]
            } else {
                Vec::new()
            };
            self.http(400, &extra);
            self.finish("refused");
            return false;
        }
        if spec.never {
            self.note(&json!({ "status": null }));
            self.wait_for_end();
            return false;
        }
        if let Some(status) = spec.refuse {
            self.note(&json!({ "status": status }));
            self.http(status, &spec.headers);
            self.finish("refused");
            return false;
        }
        let key = request.get("Sec-WebSocket-Key").unwrap_or("").trim();
        let key: String = if spec.bad_accept {
            key.chars().rev().collect()
        } else {
            key.to_owned()
        };
        let mut answer = vec![
            ("Upgrade".to_owned(), "websocket".to_owned()),
            ("Connection".to_owned(), "Upgrade".to_owned()),
            (
                "Sec-WebSocket-Accept".to_owned(),
                tungstenite::handshake::derive_accept_key(key.as_bytes()),
            ),
        ];
        let mut chosen = spec.fixed_protocol.clone();
        if chosen.is_none() && !protocols.is_empty() && spec.protocol != "none" {
            let pick = if spec.protocol == "first" {
                protocols.first()
            } else {
                protocols.last()
            };
            chosen = pick.cloned();
        }
        if let Some(chosen) = &chosen {
            answer.push(("Sec-WebSocket-Protocol".to_owned(), chosen.clone()));
        }
        answer.extend(spec.headers.iter().cloned());
        self.note(&json!({ "status": 101, "chosen": chosen }));
        let mut head = "HTTP/1.1 101 Switching Protocols\r\n".to_owned();
        for (name, value) in &answer {
            write!(head, "{name}: {value}\r\n").unwrap();
        }
        head.push_str("\r\n");
        self.send(head.as_bytes())
    }

    /// Holds the connection (a server that never answers) until the client leaves.
    fn wait_for_end(&self) {
        let mut byte = [0; 1];
        while !self.stopped() && Instant::now() < self.deadline {
            self.connection.set_nonblocking(true).ok();
            match self.connection.peek(&mut byte) {
                Ok(0) => {
                    self.finish("tcp-eof");
                    return;
                }
                Ok(_) => {}
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {}
                Err(_) => {
                    self.finish("reset");
                    return;
                }
            }
            self.sleep(5);
        }
        self.finish(if self.stopped() { "stop" } else { "timeout" });
    }

    // ----- The reader -----

    fn read(&self) {
        let mut connection = &self.connection;
        let mut parser = Parser::default();
        let mut opcode = 0;
        let mut message = Vec::new();
        let mut chunk = vec![0; 65536];
        loop {
            if self.dead() {
                break;
            }
            let read = match connection.read(&mut chunk) {
                Ok(0) => {
                    self.finish("tcp-eof");
                    break;
                }
                Ok(n) => n,
                Err(_) => {
                    self.finish(if self.stopped() { "stop" } else { "reset" });
                    break;
                }
            };
            match parser.feed(&chunk[..read]) {
                Err(length) => {
                    self.log_frame(json!({"op": "too-large", "len": length}));
                    self.send_close(1009, "too large");
                    self.finish("too-large");
                    break;
                }
                Ok(frames) => {
                    for item in frames {
                        self.on_frame(&item, &mut opcode, &mut message);
                    }
                }
            }
        }
        lock(&self.state).dead = true;
        self.changed.notify_all();
    }

    fn log_frame(&self, item: Value) {
        let fields = {
            let mut state = lock(&self.state);
            if state.frames.len() >= LOG_FRAMES {
                state.frames_dropped += 1;
                json!({ "frames_dropped": state.frames_dropped })
            } else {
                state.frames.push(item);
                json!({ "frames": state.frames })
            }
        };
        self.note(&fields);
    }

    fn on_frame(&self, item: &Frame, opcode: &mut u8, message: &mut Vec<u8>) {
        let op = match item.opcode {
            0 => "continuation".to_owned(),
            1 => "text".to_owned(),
            2 => "binary".to_owned(),
            8 => "close".to_owned(),
            9 => "ping".to_owned(),
            10 => "pong".to_owned(),
            other => format!("opcode-{other}"),
        };
        let mut entry =
            json!({"op": op, "fin": item.fin, "masked": item.masked, "len": item.payload.len()});
        match item.opcode {
            1 => {
                let text: String = String::from_utf8_lossy(&item.payload)
                    .chars()
                    .take(LOG_TEXT)
                    .collect();
                entry["text"] = json!(text);
            }
            2 => {
                let hex =
                    data_encoding::HEXLOWER.encode(&item.payload[..item.payload.len().min(16)]);
                entry["hex"] = json!(hex);
            }
            8 => {
                let (code, reason) = match item.payload.as_slice() {
                    [a, b, rest @ ..] => (
                        json!(u16::from_be_bytes([*a, *b])),
                        String::from_utf8_lossy(rest).into_owned(),
                    ),
                    _ => (Value::Null, String::new()),
                };
                entry["code"] = code;
                entry["reason"] = json!(reason);
            }
            _ => {}
        }
        self.log_frame(entry);
        if !item.masked {
            // RFC 6455 section 5.1: the server fails the connection.
            self.send_close(1002, "unmasked");
            self.finish("unmasked");
        } else if item.opcode == 9 {
            self.send(&frame(10, &item.payload));
        } else if item.opcode == 8 {
            self.on_close(&item.payload);
        } else if (item.opcode == 1 || item.opcode == 2) && *opcode != 0 {
            // RFC 6455 section 5.4: a data frame inside a fragmented message.
            self.send_close(1002, "unfinished message");
            self.finish("protocol");
        } else if item.opcode == 1 || item.opcode == 2 {
            *opcode = item.opcode;
            message.clone_from(&item.payload);
            *opcode = self.complete(item, *opcode, message);
        } else if item.opcode == 0 && *opcode == 0 {
            self.send_close(1002, "stray continuation");
            self.finish("protocol");
        } else if item.opcode == 0 {
            if (message.len() + item.payload.len()) as u64 > MAX_FRAME {
                self.send_close(1009, "too large");
                self.finish("too-large");
                *opcode = 0;
                message.clear();
                return;
            }
            message.extend_from_slice(&item.payload);
            *opcode = self.complete(item, *opcode, message);
        }
    }

    /// Counts a message that `item` ends and echoes it; returns the opcode of the message still
    /// in progress (0: none).
    fn complete(&self, item: &Frame, opcode: u8, message: &[u8]) -> u8 {
        if !item.fin {
            return opcode;
        }
        let echo = {
            let mut state = lock(&self.state);
            state.messages += 1;
            self.changed.notify_all();
            state.echo
        };
        if echo && (opcode == 1 || opcode == 2) {
            self.send(&frame(opcode, message));
        }
        0
    }

    /// The client's close frame: answer it with the same payload and end the connection,
    /// unless the script says `reply_close: false`.
    fn on_close(&self, payload: &[u8]) {
        if !self.spec.reply_close {
            return;
        }
        let first = !std::mem::replace(&mut lock(&self.state).close_sent, true);
        if first {
            self.send(&frame(8, payload));
        }
        self.finish("close-frame");
        self.shutdown(Shutdown::Both);
    }

    fn send_close(&self, code: u16, reason: &str) {
        if !std::mem::replace(&mut lock(&self.state).close_sent, true) {
            let mut payload = code.to_be_bytes().to_vec();
            payload.extend_from_slice(reason.as_bytes());
            self.send(&frame(8, &payload));
        }
    }

    // ----- The script -----

    fn run(&self, request: &Request) {
        std::thread::scope(|scope| {
            if !self.handshake(request) {
                return;
            }
            // Leading `echo` actions apply before the first frame is read.
            let mut lead = 0;
            while let Some(action) = self.spec.actions.get(lead).filter(|a| is_plain_echo(a)) {
                lock(&self.state).echo = action["echo"].as_bool().unwrap_or(false);
                lead += 1;
            }
            self.connection.set_nonblocking(false).ok();
            let reader = scope.spawn(|| self.read());
            self.actions(lead);
            if lock(&self.state).reset {
                self.shutdown(Shutdown::Read);
                reader.join().ok();
                rustix::net::sockopt::set_socket_linger(&self.connection, Some(Duration::ZERO))
                    .ok();
            } else {
                self.shutdown(Shutdown::Both);
                reader.join().ok();
            }
        });
        self.finish("server-close");
        // A reset goes out when the connection is dropped, with its linger time of zero.
        if !lock(&self.state).reset {
            self.shutdown(Shutdown::Both);
        }
    }

    fn actions(&self, lead: usize) {
        for action in &self.spec.actions[lead..] {
            if self.dead() || self.stopped() {
                return;
            }
            self.sleep(action.get("delay_ms").and_then(Value::as_u64).unwrap_or(0));
            if self.dead() || self.stopped() || !self.action(action) {
                return;
            }
        }
        self.hold();
    }

    fn hold(&self) {
        let mut state = lock(&self.state);
        while !state.dead && !self.stopped() {
            let Some(left) = self.deadline.checked_duration_since(Instant::now()) else {
                drop(state);
                self.finish("timeout");
                return;
            };
            state = self
                .changed
                .wait_timeout(state, left.min(Duration::from_millis(200)))
                .unwrap_or_else(PoisonError::into_inner)
                .0;
        }
        drop(state);
        if self.stopped() {
            self.finish("stop");
        }
    }

    fn action(&self, action: &Value) -> bool {
        let object = action.as_object().unwrap();
        let key = object
            .keys()
            .find(|k| !matches!(k.as_str(), "delay_ms" | "timeout_ms"))
            .unwrap();
        let argument = &object[key];
        let text = || argument.as_str().unwrap_or("");
        match key.as_str() {
            "send" => drop(self.send(&frame(1, text().as_bytes()))),
            "binary" => drop(self.send(&frame(2, &base64(text())))),
            "fragments" => self.fragments(argument),
            "ping" => drop(self.send(&frame(9, text().as_bytes()))),
            "pong" => drop(self.send(&frame(10, text().as_bytes()))),
            "echo" => lock(&self.state).echo = argument.as_bool().unwrap_or(false),
            "wait" => self.wait(
                argument.as_u64().unwrap_or(0),
                object
                    .get("timeout_ms")
                    .and_then(Value::as_u64)
                    .unwrap_or(WAIT_MS),
            ),
            "invalid" => drop(self.send(&invalid_frames(text()))),
            "raw" => drop(self.send(&base64(text()))),
            "close" => {
                let timeout = object
                    .get("timeout_ms")
                    .and_then(Value::as_u64)
                    .unwrap_or(CLOSE_MS);
                self.close(argument, timeout);
                return false;
            }
            "drop" => {
                if argument == "reset" {
                    lock(&self.state).reset = true;
                }
                self.finish("server-drop");
                return false;
            }
            "hold" => {
                self.hold();
                return false;
            }
            other => panic!("unknown socket action {other}"),
        }
        true
    }

    fn fragments(&self, spec: &Value) {
        let binary = spec.get("kind").and_then(Value::as_str) == Some("binary");
        let parts: Vec<Vec<u8>> = spec["parts"]
            .as_array()
            .unwrap()
            .iter()
            .map(|p| {
                if binary {
                    base64(p.as_str().unwrap())
                } else {
                    p.as_str().unwrap().as_bytes().to_vec()
                }
            })
            .collect();
        for (index, part) in parts.iter().enumerate() {
            let last = index == parts.len() - 1;
            let opcode = if index > 0 {
                0
            } else if binary {
                2
            } else {
                1
            };
            if !self.send(&encode_frame(opcode, part, last, None, 0)) {
                return;
            }
            if !last {
                if spec
                    .get("ping_between")
                    .and_then(Value::as_bool)
                    .unwrap_or(false)
                {
                    self.send(&frame(9, b"between"));
                }
                self.sleep(spec.get("gap_ms").and_then(Value::as_u64).unwrap_or(0));
            }
        }
    }

    /// Waits until the client has sent `count` messages in all.
    fn wait(&self, count: u64, timeout_ms: u64) {
        let end = Instant::now() + Duration::from_millis(timeout_ms);
        let mut state = lock(&self.state);
        while state.messages < count && !state.dead && !self.stopped() {
            let Some(left) = end.checked_duration_since(Instant::now()) else {
                return;
            };
            state = self
                .changed
                .wait_timeout(state, left.min(Duration::from_millis(200)))
                .unwrap_or_else(PoisonError::into_inner)
                .0;
        }
    }

    /// Sends a close frame and waits for the client's, then ends the connection.
    fn close(&self, spec: &Value, timeout_ms: u64) {
        lock(&self.state).close_sent = true;
        self.send(&frame(8, &close_payload(spec)));
        let end = Instant::now() + Duration::from_millis(timeout_ms);
        let mut state = lock(&self.state);
        while !state.dead && !self.stopped() {
            let Some(left) = end.checked_duration_since(Instant::now()) else {
                break;
            };
            state = self
                .changed
                .wait_timeout(state, left.min(Duration::from_millis(200)))
                .unwrap_or_else(PoisonError::into_inner)
                .0;
        }
        drop(state);
        self.finish("server-close");
    }
}

fn is_plain_echo(action: &Value) -> bool {
    action.get("echo").is_some() && action.get("delay_ms").and_then(Value::as_u64).unwrap_or(0) == 0
}

/// The dialer of the tests: every connection goes to `server`.
pub(crate) fn dialer(server: &SocketServer) -> swb_net::SocketDialer {
    swb_net::SocketDialer::to_address(server.address())
}

/// The `socket` specs of the resources of a case.
pub(crate) fn specs_of(
    resources: &Map<String, Value>,
    expand: &dyn Fn(&str) -> String,
) -> HashMap<String, SocketSpec> {
    resources
        .iter()
        .filter_map(|(name, value)| {
            Some((name.clone(), SocketSpec::of(value.get("socket")?, expand)))
        })
        .collect()
}
