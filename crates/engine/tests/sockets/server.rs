//! A server on 127.0.0.1 for the tests of `WebSocket` and `EventSource`: each connection has
//! a thread and answers one request. The path says what it does.
//!
//! Two other servers speak the same protocol for other tests: the probe servers
//! `tools/swbtools/probe_socket.py` (Chromium) and
//! `crates/automation/tests/common/probe_socket.rs` (swb). They need the case files of
//! the probe tool and a log object; this one is small and has no case files.

use std::io::{Read, Write};
use std::net::{Shutdown, SocketAddr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use swb_engine::Url;
use tungstenite::handshake::derive_accept_key;
use tungstenite::protocol::{CloseFrame, Role};
use tungstenite::{Message, WebSocket};

/// The time after which a thread of the server gives up.
const PATIENCE: Duration = Duration::from_secs(60);

#[derive(Default)]
struct Shared {
    /// What happened, for the tests: the request lines, and `closed CODE REASON` for the
    /// close frames of the clients.
    log: Mutex<Vec<String>>,
    /// The bytes of the messages of `/flood`.
    flooded: AtomicU64,
    stop: AtomicBool,
}

pub(crate) struct Server {
    address: SocketAddr,
    shared: Arc<Shared>,
}

impl Server {
    pub(crate) fn start() -> Server {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let shared = Arc::new(Shared::default());
        let of_thread = Arc::clone(&shared);
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                if of_thread.stop.load(Ordering::Relaxed) {
                    return;
                }
                let shared = Arc::clone(&of_thread);
                std::thread::spawn(move || serve(stream.unwrap(), &shared));
            }
        });
        Server { address, shared }
    }

    pub(crate) fn url(&self, path: &str) -> Url {
        Url::parse(&format!("http://{}{path}", self.address)).unwrap()
    }

    /// The host and port, for the URLs in scripts.
    pub(crate) fn host(&self) -> String {
        self.address.to_string()
    }

    pub(crate) fn flooded(&self) -> u64 {
        self.shared.flooded.load(Ordering::Relaxed)
    }

    /// The number of entries of the log that start with `start`.
    pub(crate) fn count(&self, start: &str) -> usize {
        let log = self.shared.log.lock().unwrap();
        log.iter().filter(|line| line.starts_with(start)).count()
    }

    pub(crate) fn log(&self) -> Vec<String> {
        self.shared.log.lock().unwrap().clone()
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        self.shared.stop.store(true, Ordering::Relaxed);
        let _ = TcpStream::connect(self.address);
    }
}

impl Shared {
    fn note(&self, line: String) {
        self.log.lock().unwrap().push(line);
    }
}

/// The head of a request, as text; `None` if the connection closed.
fn read_head(stream: &mut TcpStream) -> Option<String> {
    let mut head = Vec::new();
    let mut byte = [0; 1];
    while !head.ends_with(b"\r\n\r\n") {
        if stream.read(&mut byte).ok()? == 0 {
            return None;
        }
        head.push(byte[0]);
    }
    String::from_utf8(head).ok()
}

/// The value of the header `name` of `head`.
fn header<'a>(head: &'a str, name: &str) -> Option<&'a str> {
    head.lines().find_map(|line| {
        let (key, value) = line.split_once(':')?;
        key.eq_ignore_ascii_case(name).then(|| value.trim())
    })
}

fn serve(mut stream: TcpStream, shared: &Shared) {
    stream.set_read_timeout(Some(PATIENCE)).unwrap();
    stream.set_write_timeout(Some(PATIENCE)).unwrap();
    let Some(head) = read_head(&mut stream) else {
        return;
    };
    let path = head.split(' ').nth(1).unwrap_or_default().to_owned();
    shared.note(format!(
        "{path} origin={} cookie={} id={}",
        header(&head, "origin").unwrap_or("-"),
        header(&head, "cookie").unwrap_or("-"),
        header(&head, "last-event-id").unwrap_or("-"),
    ));
    // A test that ended closes the connections: errors of the streams say nothing.
    match header(&head, "sec-websocket-key") {
        Some(key) => drop(socket(stream, &path, key, &head, shared)),
        None => drop(http(stream, &path, &head, shared)),
    }
}

// ----- WebSocket -----

fn socket(
    mut stream: TcpStream,
    path: &str,
    key: &str,
    head: &str,
    shared: &Shared,
) -> tungstenite::Result<()> {
    if path == "/refused" {
        stream.write_all(b"HTTP/1.1 403 No\r\nContent-Length: 0\r\n\r\n")?;
        return Ok(());
    }
    let accept = derive_accept_key(key.as_bytes());
    let protocol = header(head, "sec-websocket-protocol")
        .and_then(|all| all.split(',').next_back())
        .map(|last| format!("Sec-WebSocket-Protocol: {}\r\n", last.trim()));
    write!(
        stream,
        "HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\n\
         Sec-WebSocket-Accept: {accept}\r\nSet-Cookie: socket=1; HttpOnly\r\n{}\r\n",
        protocol.unwrap_or_default()
    )?;
    if path == "/drop" {
        stream.shutdown(Shutdown::Both)?;
        return Ok(());
    }
    let mut socket = WebSocket::from_raw_socket(stream, Role::Server, None);
    match path {
        "/flood" => loop {
            socket.send(Message::binary(vec![7; 64 << 10]))?;
            shared.flooded.fetch_add(64 << 10, Ordering::Relaxed);
        },
        "/hello" => socket.send(Message::text("hello"))?,
        _ => {}
    }
    loop {
        match socket.read()? {
            Message::Text(text) if text.as_str() == "end" => {
                socket.close(Some(CloseFrame {
                    code: 4001.into(),
                    reason: "done".into(),
                }))?;
            }
            message @ (Message::Text(_) | Message::Binary(_)) => socket.send(message)?,
            Message::Close(frame) => {
                let line = frame.map_or("closed".to_owned(), |frame| {
                    format!("closed {} {}", u16::from(frame.code), frame.reason)
                });
                shared.note(line);
            }
            _ => {}
        }
    }
}

// ----- HTTP -----

fn http(mut stream: TcpStream, path: &str, head: &str, shared: &Shared) -> std::io::Result<()> {
    let origin = header(head, "origin").unwrap_or("*");
    let cors = format!(
        "Access-Control-Allow-Origin: {origin}\r\nAccess-Control-Allow-Credentials: true\r\n"
    );
    let (status, kind, extra, body, stays) = match path {
        "/page.html" | "/frame.html" => (
            200,
            "text/html",
            "Set-Cookie: page=1\r\n",
            "<!DOCTYPE html><p>page</p>",
            false,
        ),
        // The first connection ends, the next one knows the id and stays.
        "/events" | "/shared-events" => {
            let extra = if path == "/events" { "" } else { cors.as_str() };
            let body = match header(head, "last-event-id") {
                None => {
                    "\u{feff}retry: 120\nid: 7\ndata: one\n\n: comment\nevent: add\ndata: two\ndata: lines\n\ndata: lost"
                }
                Some(_) => "data: again\n\n",
            };
            let stays = header(head, "last-event-id").is_some();
            (200, "text/event-stream; charset=utf-8", extra, body, stays)
        }
        // A stream that stays open, as an event stream of a chat does.
        "/hold" => (200, "text/event-stream", "", ": hold\n\n", true),
        "/no-cors" => (200, "text/event-stream", "", "data: secret\n\n", false),
        "/not-events" => (200, "text/plain", "", "data: x\n\n", false),
        _ => (404, "text/event-stream", "", "data: x\n\n", false),
    };
    write!(
        stream,
        "HTTP/1.1 {status} X\r\nContent-Type: {kind}\r\nConnection: close\r\n{extra}\r\n{body}"
    )?;
    stream.flush()?;
    if stays {
        // Until the client is gone. A stream that the page closed ends when the server sends
        // (the loader's thread waits in a read, ADR 0058 section 5), so the server sends a
        // comment line now and then, as the servers of event streams do.
        while stream.write_all(b": ping\n\n").is_ok() && stream.flush().is_ok() {
            std::thread::sleep(Duration::from_millis(30));
        }
        shared.note(format!("eof {path}"));
    }
    Ok(())
}
