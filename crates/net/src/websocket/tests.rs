//! Sockets against servers on 127.0.0.1.

use std::io::{Read, Write};
use std::net::{Shutdown, TcpListener, TcpStream};
use std::sync::mpsc::{self, Receiver};
use std::sync::{Arc, Barrier};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use rustls::pki_types::pem::PemObject as _;
use rustls::pki_types::{CertificateDer, PrivateKeyDer};
use tungstenite::Message;
use tungstenite::handshake::derive_accept_key;

use super::*;
use crate::cookies::CookieJar;
use crate::error::NetError;
use crate::headers::Headers;
use crate::network::NetworkFetcher;
use crate::response::Response;

/// The time after which a wait of a test fails.
const PATIENCE: Duration = Duration::from_secs(20);

/// A certificate for `localhost` that signs itself, valid until 2126, and its
/// key. They exist for this test only.
const CERTIFICATE: &str = "-----BEGIN CERTIFICATE-----
MIIBQzCB66ADAgECAgkApwn4XvY5nSQwCgYIKoZIzj0EAwIwEzERMA8GA1UEAwwI
c3diLXRlc3QwIBcNMjYxMjIzMDEyMjA2WhgPMjEyNjExMjkwMTIyMDZaMBMxETAP
BgNVBAMMCHN3Yi10ZXN0MFkwEwYHKoZIzj0CAQYIKoZIzj0DAQcDQgAEKIXgvb+0
vr0BjVoiNhuUhgsbA+c31hHbGJbxVDEPWk49M4Yvv9+Zo62KVe1BDGdTzLHKaB/6
OTUm0aFZoF4wA6MmMCQwFAYDVR0RBA0wC4IJbG9jYWxob3N0MAwGA1UdEwEB/wQC
MAAwCgYIKoZIzj0EAwIDRwAwRAIgDxK1p0JibR76qI9OJeYAI6HirYKzk9Fc97ZY
TzOfN2ACIHVrI01GRrv6UdkkOETrxf7yuDKTDasA7XrR57rHkBn9
-----END CERTIFICATE-----";
const KEY: &str = "-----BEGIN PRIVATE KEY-----
MIGHAgEAMBMGByqGSM49AgEGCCqGSM49AwEHBG0wawIBAQQgloLhlZDTXb4Mcwva
/m+iSOJSJcuWRuSObVK3IIMueGehRANCAAQoheC9v7S+vQGNWiI2G5SGCxsD5zfW
EdsYlvFUMQ9aTj0zhi+/35mjrYpV7UEMZ1PMscpoH/o5NSbRoVmgXjAD
-----END PRIVATE KEY-----";

/// The loader's side of the sockets of one page, without a loader.
struct Page {
    pool: Arc<SocketPool>,
    fetcher: Arc<dyn Fetcher>,
    wake: Arc<BodyWake>,
    woken: Receiver<()>,
}

impl Page {
    fn new() -> Page {
        Page::with(Arc::new(NetworkFetcher::without_proxy()))
    }

    fn with(fetcher: Arc<dyn Fetcher>) -> Page {
        let (sender, woken) = mpsc::channel();
        Page {
            pool: SocketPool::new(),
            fetcher,
            wake: BodyWake::new(Arc::new(move || {
                let _ = sender.send(());
            })),
            woken,
        }
    }

    fn open(&self, url: &str, protocols: &[&str]) -> Option<Socket> {
        let protocols = protocols.iter().map(|&p| p.to_owned()).collect();
        let mut request = SocketRequest::new(Url::parse(url).unwrap(), protocols).unwrap();
        request.http.initiator = Some(Url::parse("http://127.0.0.1/").unwrap().origin());
        self.pool.open(&self.fetcher, request, &self.wake)
    }

    /// The next event of `socket`, as the loop of a runtime waits for it.
    fn next(&self, socket: &Socket) -> SocketEvent {
        let deadline = Instant::now() + PATIENCE;
        loop {
            self.wake.take();
            if let Some(event) = socket.next_event() {
                return event;
            }
            let left = deadline.saturating_duration_since(Instant::now());
            self.woken.recv_timeout(left).expect("an event in time");
        }
    }

    fn expect_open(&self, socket: &Socket) -> String {
        match self.next(socket) {
            SocketEvent::Open { protocol } => protocol,
            other => panic!("not open: {other:?}"),
        }
    }

    /// The events up to the end, and the end.
    fn rest(&self, socket: &Socket) -> (Vec<SocketEvent>, SocketEnd) {
        let mut events = Vec::new();
        loop {
            match self.next(socket) {
                SocketEvent::End(end) => return (events, end),
                event => events.push(event),
            }
        }
    }
}

/// Runs `serve` for one connection; the URL of the server.
fn server<T: Send + 'static>(
    serve: impl FnOnce(TcpStream) -> T + Send + 'static,
) -> (String, JoinHandle<T>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("ws://{}/", listener.local_addr().unwrap());
    let thread = std::thread::spawn(move || {
        let (stream, _) = listener.accept().unwrap();
        stream.set_read_timeout(Some(PATIENCE)).unwrap();
        stream.set_write_timeout(Some(PATIENCE)).unwrap();
        serve(stream)
    });
    (url, thread)
}

/// Answers the opening handshake with `extra` header lines and returns the
/// request head.
fn upgrade(stream: &mut TcpStream, extra: &str) -> String {
    let mut head = Vec::new();
    let mut byte = [0; 1];
    while !head.ends_with(b"\r\n\r\n") {
        stream.read_exact(&mut byte).unwrap();
        head.push(byte[0]);
    }
    let head = String::from_utf8(head).unwrap();
    let key = head
        .lines()
        .find_map(|line| line.strip_prefix("Sec-WebSocket-Key: "))
        .unwrap();
    let accept = derive_accept_key(key.as_bytes());
    write!(
        stream,
        "HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\n\
         Sec-WebSocket-Accept: {accept}\r\n{extra}\r\n"
    )
    .unwrap();
    head
}

/// A server that answers the handshake, sends `frames` and closes TCP when the
/// client does.
fn raw(frames: Vec<u8>) -> (String, JoinHandle<Vec<u8>>) {
    server(move |mut stream| {
        upgrade(&mut stream, "");
        stream.write_all(&frames).unwrap();
        let mut got = Vec::new();
        let _ = stream.read_to_end(&mut got);
        got
    })
}

fn echo(stream: TcpStream) -> usize {
    let mut ws = tungstenite::accept(stream).unwrap();
    let mut messages = 0;
    loop {
        match ws.read() {
            Ok(message @ (Message::Text(_) | Message::Binary(_))) => {
                messages += 1;
                ws.send(message).unwrap();
            }
            Ok(_) => {}
            Err(_) => return messages,
        }
    }
}

fn text(text: &str) -> SocketMessage {
    SocketMessage::Text(text.to_owned())
}

#[test]
fn messages_go_both_ways_and_the_close_is_clean() {
    let page = Page::new();
    let (url, server) = server(echo);
    let socket = page.open(&url, &[]).unwrap();
    assert_eq!(page.expect_open(&socket), "");
    assert!(socket.send(text("ž")));
    assert!(socket.send(SocketMessage::Binary(vec![0, 1, 255])));
    assert!(socket.send(SocketMessage::Binary(Vec::new())));
    socket.close(Some((3000, "enough".to_owned())));
    let (events, end) = page.rest(&socket);
    assert_eq!(
        events,
        [
            SocketEvent::Message(text("ž")),
            SocketEvent::Message(SocketMessage::Binary(vec![0, 1, 255])),
            SocketEvent::Message(SocketMessage::Binary(Vec::new())),
        ]
    );
    assert_eq!(
        end,
        SocketEnd {
            clean: true,
            code: 3000,
            reason: "enough".to_owned(),
            failed: false
        }
    );
    assert_eq!(socket.take_sent(), 5);
    assert_eq!(server.join().unwrap(), 3);
}

#[test]
fn a_large_message_goes_both_ways() {
    let page = Page::new();
    let (url, _server) = server(echo);
    let socket = page.open(&url, &[]).unwrap();
    page.expect_open(&socket);
    let bytes: Vec<u8> = (0..12_000_000_u32).map(|i| (i % 251) as u8).collect();
    assert!(socket.send(SocketMessage::Binary(bytes.clone())));
    assert_eq!(
        page.next(&socket),
        SocketEvent::Message(SocketMessage::Binary(bytes))
    );
}

#[test]
fn the_handshake_carries_the_jar_and_stores_its_cookies() {
    let page = Page::new();
    let (url, server) = server(|mut stream| {
        upgrade(
            &mut stream,
            "Set-Cookie: ws=5; HttpOnly\r\nSec-WebSocket-Protocol: p2\r\n",
        )
    });
    let http = Url::parse(&url.replace("ws:", "http:")).unwrap();
    let jar = |page: &Page| {
        page.fetcher
            .cookie_jar()
            .unwrap()
            .script_cookie_string(&http)
    };
    let mut set = Headers::new();
    set.append("Set-Cookie", "a=1");
    set.append("Set-Cookie", "b=2; HttpOnly");
    set.append("Set-Cookie", "c=3; Path=/elsewhere");
    let visit = Request::get(http.clone(), Destination::Document);
    let cookies: &CookieJar = page.fetcher.cookie_jar().unwrap();
    cookies.store_response_cookies(&visit, &set);
    let socket = page.open(&url, &["p1", "p2"]).unwrap();
    assert_eq!(page.expect_open(&socket), "p2");
    let head = server.join().unwrap();
    assert!(head.contains("\r\nCookie: a=1; b=2\r\n"), "{head}");
    assert!(head.contains("\r\nOrigin: http://127.0.0.1\r\n"), "{head}");
    assert!(head.contains("\r\nSec-WebSocket-Protocol: p1, p2\r\n"));
    assert_eq!(jar(&page), "a=1", "the new cookie is HttpOnly");
    let sent = cookies.cookie_header(&visit).unwrap();
    assert!(sent.contains("ws=5"), "{sent}");
    // The server closed TCP without a close frame.
    let (_, end) = page.rest(&socket);
    assert_eq!((end.clean, end.code, end.failed), (false, 1006, false));
}

#[test]
fn a_cross_site_socket_sends_no_strict_cookies() {
    let page = Page::new();
    let (url, server) = server(|mut stream| upgrade(&mut stream, ""));
    let http = Url::parse(&url.replace("ws:", "http:")).unwrap();
    let mut set = Headers::new();
    set.append("Set-Cookie", "strict=1; SameSite=Strict");
    set.append("Set-Cookie", "lax=1; SameSite=Lax");
    set.append("Set-Cookie", "none=1; SameSite=None; Secure");
    page.fetcher
        .cookie_jar()
        .unwrap()
        .store_response_cookies(&Request::get(http, Destination::Document), &set);
    let mut request = SocketRequest::new(Url::parse(&url).unwrap(), Vec::new()).unwrap();
    request.http.initiator = Some(Url::parse("https://evil.test/").unwrap().origin());
    let _socket = page.pool.open(&page.fetcher, request, &page.wake).unwrap();
    let head = server.join().unwrap();
    assert!(head.contains("\r\nOrigin: https://evil.test\r\n"));
    assert!(
        !head.contains("strict=1") && !head.contains("lax=1"),
        "{head}"
    );
}

#[test]
fn refused_handshakes_fail() {
    let page = Page::new();
    for answer in [
        "HTTP/1.1 404 Not Found\r\nSet-Cookie: x=1\r\n\r\n",
        "HTTP/1.1 302 Found\r\nLocation: /other\r\n\r\n",
        "HTTP/1.1 101 x\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Accept: x\r\n\r\n",
        "SSH-2.0-x\r\n\r\n",
        "",
    ] {
        let (url, _server) = server(move |mut stream| {
            let mut head = [0; 64];
            let _ = stream.read(&mut head);
            stream.write_all(answer.as_bytes()).unwrap();
            let _ = stream.shutdown(Shutdown::Write);
            let _ = stream.read_to_end(&mut Vec::new());
        });
        let socket = page.open(&url, &[]).unwrap();
        assert_eq!(page.rest(&socket), (Vec::new(), SocketEnd::failure()));
        let http = Url::parse(&url.replace("ws:", "http:")).unwrap();
        let jar = page.fetcher.cookie_jar().unwrap();
        assert_eq!(jar.script_cookie_string(&http), "");
    }
    // Nobody listens.
    let port = TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    let socket = page.open(&format!("ws://127.0.0.1:{port}/"), &[]).unwrap();
    assert_eq!(page.rest(&socket), (Vec::new(), SocketEnd::failure()));
    assert!(page.open("ws://127.0.0.1:25/", &[]).is_none());
}

#[test]
fn the_ends_that_a_server_can_give() {
    let end = |clean, code, reason: &str, failed| SocketEnd {
        clean,
        code,
        reason: reason.to_owned(),
        failed,
    };
    let failure = SocketEnd::failure();
    for (frames, expected) in [
        (&b"\x88\x05\x03\xe8bye"[..], end(true, 1000, "bye", false)),
        (b"\x88\x00", end(true, 1005, "", false)),
        (b"\x88\x04\x10\xe1\xc5\xbe", end(true, 4321, "ž", false)),
        // Wrong: the code 1005, one byte, text and a reason that are no
        // UTF-8, a reserved bit, a masked frame, an endless control frame, a
        // continuation of nothing, a frame of 2^62 bytes.
        (b"\x88\x02\x03\xed", failure.clone()),
        (b"\x88\x01x", failure.clone()),
        (b"\x81\x02\xff\xfe", failure.clone()),
        (b"\x88\x04\x03\xe8\xff\xfe", failure.clone()),
        (b"\xc1\x01a", failure.clone()),
        (b"\x81\x81\0\0\0\0a", failure.clone()),
        (b"\x09\x01a", failure.clone()),
        (b"\x80\x01a", failure.clone()),
        (b"\x82\x7f\x40\0\0\0\0\0\0\0", failure.clone()),
    ] {
        let page = Page::new();
        let (url, server) = raw(frames.to_vec());
        let socket = page.open(&url, &[]).unwrap();
        page.expect_open(&socket);
        let (events, got) = page.rest(&socket);
        assert_eq!(got, expected, "{frames:?}");
        let closing = if expected.clean {
            vec![SocketEvent::Closing]
        } else {
            Vec::new()
        };
        assert_eq!(events, closing, "{frames:?}");
        // The client answers with a close frame, masked.
        let answer = server.join().unwrap();
        assert_eq!(answer.first(), Some(&0x88), "{frames:?}");
    }
}

#[test]
fn a_message_in_parts_with_a_ping_between_them() {
    let page = Page::new();
    let (url, server) = raw(b"\x01\x02he\x89\x02pp\x80\x03llo\x88\x00".to_vec());
    let socket = page.open(&url, &[]).unwrap();
    page.expect_open(&socket);
    let (events, end) = page.rest(&socket);
    assert_eq!(
        events,
        [SocketEvent::Message(text("hello")), SocketEvent::Closing]
    );
    assert!(end.clean);
    assert_eq!(server.join().unwrap().first(), Some(&0x8a), "a pong");
}

#[test]
fn a_page_that_does_not_read_stops_the_server() {
    let page = Page::new();
    let (reached, full) = mpsc::channel();
    let (url, server) = server(move |mut stream| {
        upgrade(&mut stream, "");
        // A message of 64 KiB, again and again, until nothing goes out.
        let mut frame = b"\x82\x7f\0\0\0\0\0\x01\0\0".to_vec();
        frame.resize(10 + (1 << 16), 7);
        stream
            .set_write_timeout(Some(Duration::from_millis(500)))
            .unwrap();
        let mut sent = 0;
        while sent < 200 << 20 {
            if stream.write_all(&frame).is_err() {
                break;
            }
            sent += 1 << 16;
        }
        reached.send(sent).unwrap();
        sent
    });
    let socket = page.open(&url, &[]).unwrap();
    page.expect_open(&socket);
    let sent = full.recv_timeout(PATIENCE).unwrap();
    // The inbox and the buffers of TCP.
    assert!(sent < 40 << 20, "{sent}");
    let used = page.pool.inbound.used();
    assert!(
        (INBOX_HIGH..INBOX_HIGH + (2 << 20)).contains(&used),
        "{used}"
    );
    server.join().unwrap();
    // The page wakes up: everything whole that was sent comes, then the end.
    let (events, end) = page.rest(&socket);
    assert!(events.len() > INBOX_HIGH >> 16, "{}", events.len());
    assert!(!end.clean);
    assert!(page.pool.inbound.used() < 1 << 10);
}

#[test]
fn a_page_that_sends_too_much_is_refused() {
    let page = Page::new();
    let hold = Arc::new(Barrier::new(2));
    let (url, _server) = {
        let hold = Arc::clone(&hold);
        server(move |mut stream| {
            upgrade(&mut stream, "");
            hold.wait();
        })
    };
    let socket = page.open(&url, &[]).unwrap();
    page.expect_open(&socket);
    let sent = (0..20)
        .take_while(|_| socket.send(SocketMessage::Binary(vec![0; 10 << 20])))
        .count();
    // 64 MiB, and what TCP took meanwhile.
    assert!((6..15).contains(&sent), "{sent}");
    hold.wait();
}

#[test]
fn the_sockets_of_a_page_are_limited() {
    let page = Page::new();
    // A server that never answers: all sockets connect or wait.
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("ws://{}/", listener.local_addr().unwrap());
    let sockets: Vec<Socket> = std::iter::repeat_with(|| page.open(&url, &[]))
        .map_while(|socket| socket)
        .take(MAX_PAGE_SOCKETS + 1)
        .collect();
    assert!(sockets.len() <= MAX_PAGE_SOCKETS);
    assert!(page.pool.dials().threads <= MAX_DIALS);
    // The page goes: the threads stop soon, and the places come back.
    drop(sockets);
    let deadline = Instant::now() + PATIENCE;
    while page.pool.open.load(Ordering::Relaxed) > 0 {
        assert!(Instant::now() < deadline, "the places come back");
        std::thread::sleep(Duration::from_millis(10));
    }
}

#[test]
fn a_close_while_it_connects_fails() {
    let page = Page::new();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("ws://{}/", listener.local_addr().unwrap());
    let socket = page.open(&url, &[]).unwrap();
    socket.close(None);
    assert_eq!(page.rest(&socket), (Vec::new(), SocketEnd::failure()));
}

/// A server that sends its head byte by byte does not hold the thread, nor the
/// sockets that wait for one.
#[test]
fn slow_heads_do_not_hold_the_threads() {
    let page = Page::new();
    let (accepted, accepts) = mpsc::channel();
    let slow: Vec<_> = (0..MAX_DIALS)
        .map(|_| {
            let accepted = accepted.clone();
            server(move |mut stream| {
                accepted.send(()).unwrap();
                while stream.write_all(b"H").is_ok() {
                    std::thread::sleep(Duration::from_millis(20));
                }
            })
        })
        .collect();
    let sockets: Vec<_> = slow
        .iter()
        .map(|(url, _)| page.open(url, &[]).unwrap())
        .collect();
    let (url, _echo) = server(echo);
    let last = page.open(&url, &[]).unwrap();
    for _ in 0..MAX_DIALS {
        accepts.recv_timeout(PATIENCE).unwrap();
    }
    drop(sockets);
    page.expect_open(&last);
    for (_, server) in slow {
        server.join().unwrap();
    }
}

#[test]
fn many_pings_are_no_message_and_get_their_answers() {
    const PINGS: usize = 50_000;
    let page = Page::new();
    let mut frames = [0x89, 1, b'p'].repeat(PINGS);
    frames.extend([0x81, 1, b'x', 0x88, 0]);
    let (url, server) = raw(frames);
    let socket = page.open(&url, &[]).unwrap();
    page.expect_open(&socket);
    assert_eq!(page.next(&socket), SocketEvent::Message(text("x")));
    let (_, end) = page.rest(&socket);
    assert!(end.clean, "{end:?}");
    assert!(server.join().unwrap().len() > 7, "at least one answer");
}

#[test]
fn a_page_that_goes_sends_what_waits_and_says_so() {
    let page = Page::new();
    let (url, server) = server(|stream| {
        let mut ws = tungstenite::accept(stream).unwrap();
        let mut got = Vec::new();
        while let Ok(message) = ws.read() {
            got.push(message);
        }
        got
    });
    let socket = page.open(&url, &[]).unwrap();
    page.expect_open(&socket);
    socket.send(text("last"));
    drop(socket);
    let got = server.join().unwrap();
    assert_eq!(got[0], Message::Text("last".into()));
    match &got[1] {
        Message::Close(Some(frame)) => assert_eq!(u16::from(frame.code), 1001),
        other => panic!("{other:?}"),
    }
}

/// A fetcher with a jar and a dialer of the test's own.
struct Trusting {
    jar: CookieJar,
    dialer: SocketDialer,
}

impl Fetcher for Trusting {
    fn fetch(&self, request: &Request) -> Result<Response, NetError> {
        Err(NetError::UnsupportedScheme(request.url.scheme().to_owned()))
    }

    fn cookie_jar(&self) -> Option<&CookieJar> {
        Some(&self.jar)
    }

    fn socket_dialer(&self) -> Option<&SocketDialer> {
        Some(&self.dialer)
    }
}

/// An echo server with TLS and the certificate of the test.
fn tls_server() -> (String, JoinHandle<Option<usize>>) {
    tls_server_with(|ws| {
        let mut messages = 0;
        while let Ok(message) = ws.read() {
            if message.is_text() || message.is_binary() {
                messages += 1;
                ws.send(message).unwrap();
            }
        }
        messages
    })
}

type TlsSocket = tungstenite::WebSocket<rustls::StreamOwned<rustls::ServerConnection, TcpStream>>;

/// Runs `serve` for a connection with TLS; `None` if the handshake fails.
fn tls_server_with(
    serve: impl FnOnce(&mut TlsSocket) -> usize + Send + 'static,
) -> (String, JoinHandle<Option<usize>>) {
    let certificate = CertificateDer::from_pem_slice(CERTIFICATE.as_bytes()).unwrap();
    let key = PrivateKeyDer::from_pem_slice(KEY.as_bytes()).unwrap();
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    let config = rustls::ServerConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .unwrap()
        .with_no_client_auth()
        .with_single_cert(vec![certificate], key)
        .unwrap();
    let (url, thread) = server(move |stream| {
        let connection = rustls::ServerConnection::new(Arc::new(config)).unwrap();
        let stream = rustls::StreamOwned::new(connection, stream);
        let config = tungstenite::protocol::WebSocketConfig::default()
            .max_message_size(None)
            .max_frame_size(None);
        let mut ws = tungstenite::accept_with_config(stream, Some(config)).ok()?;
        Some(serve(&mut ws))
    });
    (url.replace("ws://127.0.0.1", "wss://localhost"), thread)
}

#[test]
fn secure_sockets_check_the_certificate() {
    // The settings of the process do not know the certificate.
    let page = Page::new();
    let (url, server) = tls_server();
    let socket = page.open(&url, &[]).unwrap();
    assert_eq!(page.rest(&socket), (Vec::new(), SocketEnd::failure()));
    assert_eq!(server.join().unwrap(), None);

    // With settings that trust it, the connection works.
    let page = trusting_page();
    let (url, server) = tls_server();
    let socket = page.open(&url, &[]).unwrap();
    page.expect_open(&socket);
    let bytes: Vec<u8> = (0..1_000_000_u32).map(|i| (i % 253) as u8).collect();
    socket.send(SocketMessage::Binary(bytes.clone()));
    assert_eq!(
        page.next(&socket),
        SocketEvent::Message(SocketMessage::Binary(bytes))
    );
    socket.close(Some((1000, String::new())));
    let (_, end) = page.rest(&socket);
    assert!(end.clean);
    assert_eq!(server.join().unwrap(), Some(1));
}

/// A page that trusts the certificate of the test.
fn trusting_page() -> Page {
    let mut roots = rustls::RootCertStore::empty();
    roots
        .add(CertificateDer::from_pem_slice(CERTIFICATE.as_bytes()).unwrap())
        .unwrap();
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    let tls = rustls::ClientConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .unwrap()
        .with_root_certificates(roots)
        .with_no_client_auth();
    Page::with(Arc::new(Trusting {
        jar: CookieJar::new(),
        dialer: SocketDialer::with_tls(Arc::new(tls)),
    }))
}

/// A server that does not read until the client has read all that it sends.
#[test]
fn both_sides_of_a_secure_socket_send_at_once() {
    const PART: usize = 1 << 20;
    let page = trusting_page();
    let (url, server) = tls_server_with(|ws| {
        for _ in 0..16 {
            ws.send(Message::Binary(vec![1; PART].into())).unwrap();
        }
        ws.read().unwrap().len()
    });
    let socket = page.open(&url, &[]).unwrap();
    page.expect_open(&socket);
    assert!(socket.send(SocketMessage::Binary(vec![2; 16 * PART])));
    for _ in 0..16 {
        let event = page.next(&socket);
        assert!(matches!(event, SocketEvent::Message(m) if m.len() == PART));
    }
    assert_eq!(server.join().unwrap(), Some(16 * PART));
}

#[test]
fn a_tunnel_through_a_proxy() {
    let (url, proxy) = server(|mut stream| {
        let mut head = Vec::new();
        let mut byte = [0; 1];
        while !head.ends_with(b"\r\n\r\n") {
            stream.read_exact(&mut byte).unwrap();
            head.push(byte[0]);
        }
        stream.write_all(b"HTTP/1.1 200 Tunnel\r\n\r\n").unwrap();
        (String::from_utf8(head).unwrap(), upgrade(&mut stream, ""))
    });
    let proxy_url = url.replace("ws://", "http://user:pw@");
    let page = Page::with(Arc::new(Trusting {
        jar: CookieJar::new(),
        dialer: SocketDialer::new(Some(ureq::Proxy::new(&proxy_url).unwrap())),
    }));
    let socket = page.open("ws://far.test/x", &[]).unwrap();
    page.expect_open(&socket);
    let (connect, request) = proxy.join().unwrap();
    assert!(connect.starts_with("CONNECT far.test:80 HTTP/1.1\r\n"));
    assert!(connect.contains("\r\nProxy-Authorization: Basic dXNlcjpwdw==\r\n"));
    assert!(request.starts_with("GET /x HTTP/1.1\r\nHost: far.test\r\n"));
}

#[test]
fn a_fetcher_without_a_network_opens_nothing() {
    struct Nothing;
    impl Fetcher for Nothing {
        fn fetch(&self, request: &Request) -> Result<Response, NetError> {
            Err(NetError::NotInFixture(request.url.clone()))
        }
    }
    let page = Page::with(Arc::new(Nothing));
    assert!(page.open("ws://127.0.0.1:9999/", &[]).is_none());
}
