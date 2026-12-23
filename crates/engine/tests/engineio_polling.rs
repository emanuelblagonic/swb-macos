//! Engine.IO and Socket.IO over HTTP long polling, in the engine (M16 step 2d,
//! ADR 0028 "Implementation notes (M16 step 2d)").
//!
//! The 1.fm station page opens a Socket.IO connection with
//! `transports: ["websocket", "polling"]` for its "now playing" data. The
//! polling exchange works in swb, and the client never tries it when its
//! WebSocket fails, as in a replay (ADR 0165 section 8): the connection ends
//! with `websocket error`, as in Chromium's replay. (Before ADR 0165 swb had no
//! `WebSocket`, and the client waited for its connect timeout.)
//!
//! `Server` speaks the polling side of the Engine.IO v4 protocol (the open
//! packet with a `sid`, a GET that the server holds until it has a packet or
//! the ping interval is over, a POST of packets, a ping and its pong), with
//! the exchange that Chromium made against the real server (the log of
//! `out/m16-s2d/chromium-visit2-polling.json`). The tests run:
//! - a page that makes the XHR calls of Engine.IO's polling transport (the same
//!   methods, headers and order) and checks that the messages arrive in order,
//!   a held GET answers later, and a ping gets its pong;
//! - the page's own Socket.IO client (the bundle of the local fixture
//!   `fixtures/js/onefm-chilloutlounge`, skipped when it is missing) with
//!   `transports: ["polling"]`;
//! - the same client with the page's `["websocket", "polling"]`: no request,
//!   `websocket error`.

// Test helpers outside `#[test]` functions unwrap too.
#![allow(clippy::unwrap_used)]

mod common;

use std::collections::VecDeque;
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

use swb_engine::{Page, Size, Url};
use swb_net::{Fetcher, Headers, Method, NetError, Request, Response};

use common::{new_page, on_page_thread, pump_for, repo_root, value};

const ORIGIN: &str = "http://onefm.test";
const SID: &str = "SESSIONID";
/// Much longer than [`UPDATE_DELAY`], so that the update comes before the
/// ping also on a loaded machine.
const PING_INTERVAL: Duration = Duration::from_millis(2000);
/// The time between the `join` message and the `played_update` event that
/// follows it (the server holds that event back, so that the GET that
/// waits for it is held).
const UPDATE_DELAY: Duration = Duration::from_millis(250);
/// The separator of the packets of one payload.
const SEPARATOR: char = '\x1e';

#[derive(Default)]
struct State {
    /// The packets for the client's next GET.
    out: VecDeque<String>,
    /// What the server saw, in order: `GET open`, `POST 40`, `GET poll N`...
    log: Vec<String>,
    /// The `Content-Type` of each POST.
    post_types: Vec<String>,
    /// How many requests of `/socket.io/` came.
    requests: usize,
}

struct Shared {
    state: Mutex<State>,
    wake: Condvar,
    page: String,
    client: Option<Vec<u8>>,
}

/// The Engine.IO server of the test (a fetcher: `http://onefm.test`).
#[derive(Clone)]
struct Server(Arc<Shared>);

impl Server {
    fn new(page: &str, client: Option<Vec<u8>>) -> Server {
        Server(Arc::new(Shared {
            state: Mutex::new(State::default()),
            wake: Condvar::new(),
            page: page.to_owned(),
            client,
        }))
    }

    fn log(&self) -> Vec<String> {
        self.0.state.lock().unwrap().log.clone()
    }

    fn requests(&self) -> usize {
        self.0.state.lock().unwrap().requests
    }

    fn push(&self, packet: &str) {
        self.0
            .state
            .lock()
            .unwrap()
            .out
            .push_back(packet.to_owned());
        self.0.wake.notify_all();
    }

    /// The GET without `sid`: the open packet.
    fn open(&self) -> String {
        self.0.state.lock().unwrap().log.push("GET open".to_owned());
        format!(
            "0{{\"sid\":\"{SID}\",\"upgrades\":[],\"pingTimeout\":2000,\"pingInterval\":{},\
\"maxPayload\":1000000}}",
            PING_INTERVAL.as_millis()
        )
    }

    /// The GET with a `sid`: held until a packet is there or the ping interval
    /// is over (then a ping).
    fn poll(&self) -> String {
        let deadline = Instant::now() + PING_INTERVAL;
        let mut state = self.0.state.lock().unwrap();
        state.log.push("GET poll".to_owned());
        loop {
            if !state.out.is_empty() {
                let packets: Vec<String> = state.out.drain(..).collect();
                let count = packets.len();
                state.log.push(format!("GET poll -> {count} packet(s)"));
                return packets.join(&SEPARATOR.to_string());
            }
            let now = Instant::now();
            if now >= deadline {
                state.log.push("GET poll -> ping".to_owned());
                return "2".to_owned();
            }
            state = self.0.wake.wait_timeout(state, deadline - now).unwrap().0;
        }
    }

    /// The POST with a `sid`: packets from the client.
    fn post(&self, body: &str, content_type: &str) {
        self.0
            .state
            .lock()
            .unwrap()
            .post_types
            .push(content_type.to_owned());
        for packet in body.split(SEPARATOR) {
            self.0
                .state
                .lock()
                .unwrap()
                .log
                .push(format!("POST {packet}"));
            if packet.starts_with("40") {
                self.push("40{\"sid\":\"CONNECTION\"}");
            } else if packet.starts_with("42[\"join\"") {
                self.push("42[\"joined\",\"chilloutlounge\"]");
                let server = self.clone();
                std::thread::spawn(move || {
                    std::thread::sleep(UPDATE_DELAY);
                    server.push(
                        "42[\"played_update\",{\"currently_playing\":{\"artist\":\"A\",\
\"title\":\"Alone Again\"},\"last_played\":[]}]",
                    );
                });
            }
        }
    }

    fn engine_io(&self, request: &Request) -> Response {
        let pairs: Vec<(String, String)> = request
            .url
            .query_pairs()
            .map(|(k, v)| (k.into_owned(), v.into_owned()))
            .collect();
        let get = |name: &str| {
            pairs
                .iter()
                .find(|(k, _)| k == name)
                .map(|(_, v)| v.as_str())
        };
        self.0.state.lock().unwrap().requests += 1;
        if get("EIO") != Some("4") || get("transport") != Some("polling") {
            return reply(
                request,
                400,
                "{\"code\":0,\"message\":\"Transport unknown\"}",
            );
        }
        match (&request.method, get("sid")) {
            (Method::Get, None) => reply(request, 200, &self.open()),
            (Method::Get, Some(SID)) => reply(request, 200, &self.poll()),
            (Method::Post, Some(SID)) => {
                let body = String::from_utf8_lossy(request.body.as_deref().unwrap_or_default())
                    .into_owned();
                let content_type = request.headers.get("content-type").unwrap_or("").to_owned();
                self.post(&body, &content_type);
                reply(request, 200, "ok")
            }
            _ => reply(
                request,
                400,
                "{\"code\":1,\"message\":\"Session ID unknown\"}",
            ),
        }
    }
}

fn reply(request: &Request, status: u16, body: &str) -> Response {
    let headers: Headers = [("content-type", "text/plain; charset=UTF-8")]
        .into_iter()
        .collect();
    Response {
        url: request.url.clone(),
        status,
        headers,
        body: body.as_bytes().to_vec(),
        redirected: false,
    }
}

impl Fetcher for Server {
    fn fetch(&self, request: &Request) -> Result<Response, NetError> {
        let path = request.url.path();
        if path == "/socket.io/" {
            return Ok(self.engine_io(request));
        }
        if path == "/station" {
            let headers: Headers = [("content-type", "text/html")].into_iter().collect();
            return Ok(Response {
                url: request.url.clone(),
                status: 200,
                headers,
                body: self.0.page.clone().into_bytes(),
                redirected: false,
            });
        }
        if path == "/assets/client.js"
            && let Some(client) = &self.0.client
        {
            let headers: Headers = [("content-type", "text/javascript")].into_iter().collect();
            return Ok(Response {
                url: request.url.clone(),
                status: 200,
                headers,
                body: client.clone(),
                redirected: false,
            });
        }
        Err(NetError::NotInFixture(request.url.clone()))
    }
}

fn open(server: &Server) -> Page {
    let mut page = new_page(Arc::new(server.clone()), 4, Size::new(800.0, 600.0));
    page.set_javascript(true);
    page.navigate(Url::parse(&format!("{ORIGIN}/station")).unwrap());
    assert!(page.wait_until_loaded(Duration::from_secs(20)));
    page
}

/// Runs the page's event loop until `window.done` is true (at most 20 s).
fn wait_done(page: &mut Page) {
    let started = Instant::now();
    while value(page, "window.done === true") != "true" {
        assert!(
            started.elapsed() < Duration::from_secs(20),
            "the page did not finish: log {}",
            value(page, "JSON.stringify(window.log)")
        );
        pump_for(page, Duration::from_millis(50));
    }
}

fn log_of(page: &mut Page) -> Vec<String> {
    let json = value(page, "JSON.stringify(window.log)");
    serde_json::from_str::<Vec<String>>(&serde_json::from_str::<String>(&json).unwrap()).unwrap()
}

/// A page that polls as Engine.IO's polling transport does: an XHR GET per
/// poll (`Accept: */*`, `withCredentials` false, no body), an XHR POST for
/// packets (`Content-type: text/plain;charset=UTF-8`), the `t` and `sid`
/// parameters, `onreadystatechange` for the result; the next GET starts as
/// soon as the last one is answered.
const POLLING_PAGE: &str = r#"<!DOCTYPE html><script>
window.log = []; window.done = false; window.times = {};
const L = (s) => { window.log.push(s); window.times[s] = Date.now(); };
let sid = null, n = 0;
const uri = () => '/socket.io/?EIO=4&transport=polling' + (sid ? '&sid=' + sid : '')
  + '&t=' + (n++).toString(36);
function xhr(method, data) {
  return new Promise((resolve, reject) => {
    const x = new XMLHttpRequest();
    x.open(method, uri(), true);
    if (method === 'POST') x.setRequestHeader('Content-type', 'text/plain;charset=UTF-8');
    x.setRequestHeader('Accept', '*/*');
    x.withCredentials = false;
    x.onreadystatechange = () => {
      if (x.readyState !== 4) return;
      if (x.status === 200) resolve(x.responseText); else reject(new Error('status ' + x.status));
    };
    x.send(data === undefined ? null : data);
  });
}
function handle(packet) {
  if (packet[0] === '0') {
    sid = JSON.parse(packet.slice(1)).sid; L('open:' + sid);
    xhr('POST', '40');
  } else if (packet[0] === '2') {
    L('ping');
    xhr('POST', '3').then(() => { L('pong'); window.done = true; });
  } else if (packet.startsWith('40')) {
    L('connect:' + JSON.parse(packet.slice(2)).sid);
    xhr('POST', '42["join","chilloutlounge"]');
  } else if (packet.startsWith('42')) {
    const [event, arg] = JSON.parse(packet.slice(2));
    L(event + ':' + (event === 'joined' ? arg : arg.currently_playing.title));
  }
}
(async () => {
  while (!window.done) {
    const text = await xhr('GET');
    for (const packet of text.split('\x1e')) handle(packet);
  }
})().catch((e) => { L('error:' + e.message); window.done = true; });
</script>"#;

#[test]
fn polling_exchange_delivers_the_messages_in_order() {
    on_page_thread(|| {
        let server = Server::new(POLLING_PAGE, None);
        let mut page = open(&server);
        wait_done(&mut page);
        assert_eq!(
            log_of(&mut page),
            [
                "open:SESSIONID",
                "connect:CONNECTION",
                "joined:chilloutlounge",
                "played_update:Alone Again",
                "ping",
                "pong",
            ]
        );
        // The held GET: the update came after the delay of the server.
        let gap = value(
            &mut page,
            "window.times['played_update:Alone Again'] - window.times['joined:chilloutlounge']",
        )
        .parse::<f64>()
        .unwrap();
        assert!(gap >= 200.0, "the held GET answered after {gap} ms");
        let log = server.log();
        let position = |entry: &str| log.iter().position(|e| e == entry);
        let open = position("GET open").unwrap();
        let connect = position("POST 40").unwrap();
        let join = position("POST 42[\"join\",\"chilloutlounge\"]").unwrap();
        let pong = position("POST 3").unwrap();
        assert!(open < connect && connect < join && join < pong, "{log:?}");
        assert!(log.contains(&"GET poll -> ping".to_owned()), "{log:?}");
        // The POSTs carry the type that Engine.IO's client sets.
        let types = server.0.state.lock().unwrap().post_types.clone();
        assert_eq!(types.len(), 3);
        assert!(
            types.iter().all(|t| t == "text/plain;charset=UTF-8"),
            "{types:?}"
        );
    });
}

/// The bundle of the Socket.IO client of the 1.fm page (`index-*.js`), or
/// `None` (the test skips) if the local fixture is missing; another read
/// error fails the test.
fn onefm_client() -> Option<Vec<u8>> {
    let path = repo_root().join("fixtures/js/onefm-chilloutlounge/files/564da13f65ea5881.js");
    match std::fs::read(&path) {
        Ok(bytes) => Some(bytes),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            eprintln!("skipped: fixtures/js/onefm-chilloutlounge is missing");
            None
        }
        Err(error) => panic!("{}: {error}", path.display()),
    }
}

/// A page with the page's Socket.IO client and `options` for `io()`.
fn client_page(options: &str) -> String {
    format!(
        r#"<!DOCTYPE html><script type="module">
import {{ io }} from '/assets/client.js';
window.log = []; window.done = false;
const L = (s) => window.log.push(s);
const socket = io({options});
socket.on('connect', () => {{ L('connect'); socket.emit('join', 'chilloutlounge'); }});
socket.on('joined', (room) => L('joined:' + room));
socket.on('played_update', (update) => {{
  L('played_update:' + update.currently_playing.title); }});
socket.on('connect_error', (error) => {{ L('connect_error:' + error.message); window.done = true; }});
window.socket = socket;
</script>"#
    )
}

/// Runs the page's event loop until `check` is true (at most 20 s).
fn wait_for(page: &mut Page, what: &str, check: impl Fn(&mut Page) -> bool) {
    let started = Instant::now();
    while !check(page) {
        assert!(
            started.elapsed() < Duration::from_secs(20),
            "no {what}: log {}",
            value(page, "JSON.stringify(window.log)")
        );
        pump_for(page, Duration::from_millis(50));
    }
}

#[test]
fn the_pages_socket_io_client_connects_with_polling() {
    let Some(client) = onefm_client() else {
        return;
    };
    on_page_thread(move || {
        let server = Server::new(
            &client_page("{ transports: ['polling'], reconnection: false }"),
            Some(client),
        );
        let mut page = open(&server);
        // The client answers the ping with a pong: the server sees `POST 3`.
        wait_for(&mut page, "pong", |_| {
            server.log().contains(&"POST 3".to_owned())
        });
        assert_eq!(
            log_of(&mut page),
            [
                "connect",
                "joined:chilloutlounge",
                "played_update:Alone Again"
            ]
        );
        let log = server.log();
        assert_eq!(log.first().map(String::as_str), Some("GET open"), "{log:?}");
        assert!(log.contains(&"POST 40".to_owned()), "{log:?}");
    });
}

/// The page's options: the WebSocket transport first. The page has no live
/// network, so its `WebSocket` fails at once, and Engine.IO does not go on to
/// polling: no request, then `websocket error`.
#[test]
fn without_websocket_the_pages_client_never_polls() {
    let Some(client) = onefm_client() else {
        return;
    };
    on_page_thread(move || {
        let server = Server::new(
            &client_page(
                "{ transports: ['websocket', 'polling'], reconnection: false, timeout: 1000 }",
            ),
            Some(client),
        );
        let mut page = open(&server);
        wait_done(&mut page);
        assert_eq!(log_of(&mut page), ["connect_error:websocket error"]);
        assert_eq!(server.requests(), 0, "{:?}", server.log());
    });
}
