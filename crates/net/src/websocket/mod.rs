//! WebSocket connections for pages (ADR 0072).
//!
//! A script runtime opens a [`Socket`] through its loader
//! ([`Loader::open_socket`](crate::Loader::open_socket)) and never blocks on
//! it: [`Socket::send`] and [`Socket::close`] queue, and what happened comes
//! as [`SocketEvent`]s that the runtime takes when its
//! [`BodyWake`](crate::BodyWake) says so.
//!
//! - **Opening** (`dial.rs`, `head.rs`). Finding the host, TCP, the proxy, TLS
//!   and the opening handshake of HTTP/1.1 block, so they run on a short-lived
//!   thread. A page has at most [`MAX_DIALS`] of them; the other sockets wait.
//! - **Open sockets** (`pump.rs`). One thread of the process serves every
//!   open socket: it waits for all of them with `poll`, reads and writes
//!   without blocking, and gives each socket a bounded turn. The protocol
//!   is `tungstenite`, whose socket one thread at a time may use.
//! - **What the two sides share** (`shared.rs`) is behind the lock of each
//!   socket: the events that wait for the page, the messages that wait for
//!   the network, and the wish to close.
//!
//! **Limits** (ADR 0072 section 3). A page that does not take its messages
//! stops the reading of the socket at [`INBOX_HIGH`] bytes, so that TCP
//! stops the server. The constants of this file give the rest. The page's
//! memory for sockets is counted in two [`ByteBudget`]s, one for each
//! direction; a socket that does not fit in them fails.
//!
//! - <https://websockets.spec.whatwg.org/>
//! - <https://www.rfc-editor.org/rfc/rfc6455>

/// The warnings that the process logs about connections that failed or were refused: a page
/// or a server can make any number of them, so after [`MAX_WARNINGS`] the rest go to the
/// debug level.
static WARNINGS: AtomicUsize = AtomicUsize::new(0);

/// How many warnings about connections the process logs.
const MAX_WARNINGS: usize = 20;

/// `warn!` for the first [`MAX_WARNINGS`] times in the process, then `debug!`.
macro_rules! warn_limited {
    ($($arg:tt)*) => {
        if $crate::websocket::WARNINGS.fetch_add(1, ::std::sync::atomic::Ordering::Relaxed)
            < $crate::websocket::MAX_WARNINGS
        {
            ::log::warn!($($arg)*);
        } else {
            ::log::debug!($($arg)*);
        }
    };
}

mod dial;
mod head;
mod pump;
mod shared;
#[cfg(test)]
mod tests;

use std::collections::VecDeque;
use std::fmt;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use log::debug;
use url::Url;

pub use dial::SocketDialer;
pub(crate) use dial::SocketError;
use shared::Shared;

use crate::budget::ByteBudget;
use crate::fetch::Fetcher;
use crate::incoming::BodyWake;
use crate::request::{Destination, Request};

/// The most sockets of one page, with those of its workers and those that
/// connect. Chromium has 255 for one renderer process; swb has one process
/// for all tabs, and a process has 1024 open files by default on Linux
/// (`ulimit -n`), shared with the HTTP pool, the fonts and the media files
/// (ADR 0072 section 3).
pub(crate) const MAX_PAGE_SOCKETS: usize = 64;

/// The most sockets of the process.
pub(crate) const MAX_PROCESS_SOCKETS: usize = 128;

/// The most sockets of one page that connect at a time, each on a thread.
pub(crate) const MAX_DIALS: usize = 6;

/// The largest message that a socket accepts, as the limit of a response
/// body.
pub(crate) const MAX_MESSAGE: usize = 64 << 20;

/// The reading of a socket stops when more than this waits for the page...
pub(crate) const INBOX_HIGH: usize = 4 << 20;

/// ...and goes on when it is down to this.
pub(crate) const INBOX_LOW: usize = INBOX_HIGH / 2;

/// What the sockets of a page may hold for it, with the message that each is
/// reading.
pub(crate) const PAGE_INBOUND: usize = 128 << 20;

/// What the sockets of a page may hold for the network.
pub(crate) const PAGE_OUTBOUND: usize = 64 << 20;

/// What an event or a message counts besides its bytes.
pub(crate) const EVENT_COST: usize = 64;

/// The time for the answer to a close frame (measured in Chromium: 60 s).
pub(crate) const CLOSE_TIMEOUT: Duration = Duration::from_secs(60);

/// After both close frames, the time for the server to close the TCP
/// connection (measured in Chromium: 2 s). The end is clean in both cases.
pub(crate) const TCP_CLOSE_TIMEOUT: Duration = Duration::from_secs(2);

/// The time for a socket whose page has gone to send what waits.
pub(crate) const LINGER: Duration = Duration::from_secs(2);

/// The sockets of the process ([`MAX_PROCESS_SOCKETS`]).
static OPEN: AtomicUsize = AtomicUsize::new(0);

/// A message of a socket.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SocketMessage {
    /// A text message.
    Text(String),
    /// A binary message.
    Binary(Vec<u8>),
}

impl SocketMessage {
    /// The bytes of the message.
    pub fn len(&self) -> usize {
        match self {
            SocketMessage::Text(text) => text.len(),
            SocketMessage::Binary(bytes) => bytes.len(),
        }
    }

    /// True for a message without bytes.
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

/// How a socket ended.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SocketEnd {
    /// Both sides sent their close frame.
    pub clean: bool,
    /// The code of the server's close frame, 1005 for a frame without one,
    /// 1006 without a frame.
    pub code: u16,
    /// The reason of the server's close frame.
    pub reason: String,
    /// The connection failed: the page gets an `error` event too. A server
    /// that only closes the TCP connection is no failure (measured).
    pub failed: bool,
}

impl SocketEnd {
    /// The end of a socket whose connection failed.
    pub fn failure() -> SocketEnd {
        SocketEnd {
            clean: false,
            code: 1006,
            reason: String::new(),
            failed: true,
        }
    }
}

/// What happened to a socket, in order.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SocketEvent {
    /// The opening handshake is done; the subprotocol, empty without one.
    Open {
        /// The subprotocol that the server chose.
        protocol: String,
    },
    /// A message came.
    Message(SocketMessage),
    /// The server began the closing handshake.
    Closing,
    /// The socket ended; nothing follows.
    End(SocketEnd),
}

/// What a socket needs to open.
#[derive(Clone, Debug)]
pub struct SocketRequest {
    /// The URL (`ws:` or `wss:`, without a fragment).
    url: Url,
    protocols: Vec<String>,
    /// The request of the opening handshake, with the `http:` or `https:` URL
    /// of the same server: the engine signs it as it signs a fetch, and the
    /// cookie jar reads the initiator and the site from it.
    pub http: Request,
}

impl SocketRequest {
    /// A request for `url`; `None` if it is no `ws:` or `wss:` URL with a
    /// host, or a protocol is no token.
    pub fn new(url: Url, protocols: Vec<String>) -> Option<SocketRequest> {
        let scheme = match url.scheme() {
            "ws" => "http",
            "wss" => "https",
            _ => return None,
        };
        if !url.has_host() || !protocols.iter().all(|p| crate::headers::is_token(p)) {
            return None;
        }
        // `Url::set_scheme` refuses a change between these; the text differs
        // in the scheme only, and both have the same default ports.
        let http = format!("{scheme}{}", url.as_str().strip_prefix(url.scheme())?);
        let http = Request::get(Url::parse(&http).ok()?, Destination::Other);
        Some(SocketRequest {
            url,
            protocols,
            http,
        })
    }

    /// The URL of the socket.
    pub fn url(&self) -> &Url {
        &self.url
    }
}

/// The sockets of one page: their number, their memory and the ones that
/// wait to connect.
#[derive(Debug)]
pub(crate) struct SocketPool {
    open: AtomicUsize,
    dials: Mutex<Dials>,
    inbound: Arc<ByteBudget>,
    outbound: Arc<ByteBudget>,
}

#[derive(Debug, Default)]
struct Dials {
    waiting: VecDeque<Dial>,
    threads: usize,
}

/// A socket that connects.
struct Dial {
    request: SocketRequest,
    fetcher: Arc<dyn Fetcher>,
    shared: Arc<Shared>,
    ticket: Ticket,
}

impl fmt::Debug for Dial {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Dial")
            .field("url", &self.request.url)
            .finish_non_exhaustive()
    }
}

/// The place of one socket in the limits, given back when the connection has
/// gone.
#[derive(Debug)]
struct Ticket(Arc<SocketPool>);

impl Ticket {
    fn take(pool: &Arc<SocketPool>) -> Option<Ticket> {
        let add = |count: &AtomicUsize, limit: usize| {
            count
                .try_update(Ordering::Relaxed, Ordering::Relaxed, |n| {
                    (n < limit).then_some(n + 1)
                })
                .is_ok()
        };
        if !add(&OPEN, MAX_PROCESS_SOCKETS) {
            return None;
        }
        if !add(&pool.open, MAX_PAGE_SOCKETS) {
            OPEN.fetch_sub(1, Ordering::Relaxed);
            return None;
        }
        Some(Ticket(Arc::clone(pool)))
    }
}

impl Drop for Ticket {
    fn drop(&mut self) {
        self.0.open.fetch_sub(1, Ordering::Relaxed);
        OPEN.fetch_sub(1, Ordering::Relaxed);
    }
}

impl SocketPool {
    pub(crate) fn new() -> Arc<SocketPool> {
        Arc::new(SocketPool {
            open: AtomicUsize::new(0),
            dials: Mutex::new(Dials::default()),
            inbound: ByteBudget::new(PAGE_INBOUND),
            outbound: ByteBudget::new(PAGE_OUTBOUND),
        })
    }

    fn dials(&self) -> MutexGuard<'_, Dials> {
        self.dials.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Opens a socket whose events signal `wake`; `None` if it cannot even
    /// start (a fetcher without a network, a port that is blocked, too many
    /// sockets).
    pub(crate) fn open(
        self: &Arc<SocketPool>,
        fetcher: &Arc<dyn Fetcher>,
        request: SocketRequest,
        wake: &Arc<BodyWake>,
    ) -> Option<Socket> {
        if fetcher.socket_dialer().is_none() {
            debug!("{}: no network for WebSocket connections", request.url);
            return None;
        }
        if dial::is_bad_port(&request.url) {
            warn_limited!("{}: the port is blocked", request.url);
            return None;
        }
        // The sockets that the page closed before a thread took them.
        self.dials().waiting.retain(|dial| !dial.shared.has_left());
        let Some(ticket) = Ticket::take(self) else {
            warn_limited!("{}: too many WebSocket connections", request.url);
            return None;
        };
        let shared = Shared::new(wake, &self.inbound, &self.outbound)?;
        let socket = Socket {
            shared: Arc::clone(&shared),
        };
        let dial = Dial {
            request,
            fetcher: Arc::clone(fetcher),
            shared,
            ticket,
        };
        self.start(dial).then_some(socket)
    }

    /// Queues `dial` and starts a thread for it if there is a place. False if
    /// no thread runs.
    fn start(self: &Arc<SocketPool>, dial: Dial) -> bool {
        {
            let mut dials = self.dials();
            dials.waiting.push_back(dial);
            if dials.threads >= MAX_DIALS {
                return true;
            }
            dials.threads += 1;
        }
        let pool = Arc::clone(self);
        let thread = std::thread::Builder::new()
            .name("swb-ws-open".to_owned())
            .spawn(move || pool.run_dials());
        if let Err(error) = thread {
            warn_limited!("cannot start a thread for a WebSocket connection: {error}");
            let mut dials = self.dials();
            dials.threads -= 1;
            // The other threads take the queue; without one, nobody would.
            if dials.threads == 0 {
                let waiting = std::mem::take(&mut dials.waiting);
                drop(dials);
                for dial in &waiting {
                    dial.shared.end(SocketEnd::failure());
                }
                return false;
            }
        }
        true
    }

    /// The thread of the sockets that connect: until none waits.
    fn run_dials(&self) {
        loop {
            let dial = {
                let mut dials = self.dials();
                let Some(dial) = dials.waiting.pop_front() else {
                    dials.threads -= 1;
                    return;
                };
                dial
            };
            dial.run();
        }
    }
}

impl Dial {
    /// Opens the connection and gives it to the thread of the open sockets.
    fn run(self) {
        let Dial {
            request,
            fetcher,
            shared,
            ticket,
        } = self;
        let cancelled: dial::Cancelled = {
            let shared = Arc::clone(&shared);
            Arc::new(move || shared.has_left() || shared.wants_close())
        };
        let opened = match fetcher.socket_dialer() {
            Some(dialer) if !cancelled() => dialer.dial(&request, fetcher.cookie_jar(), &cancelled),
            _ => Err(SocketError::Cancelled),
        };
        match opened {
            Ok(opened) => {
                debug!("{}: open", request.url);
                pump::serve(opened, shared, ticket);
            }
            Err(SocketError::Cancelled) => shared.end(SocketEnd::failure()),
            Err(error) => {
                warn_limited!("WebSocket connection to {} failed: {error}", request.url);
                shared.end(SocketEnd::failure());
            }
        }
    }
}

/// The page's end of a WebSocket connection. Its drop closes the connection
/// (the page has gone: code 1001).
#[derive(Debug)]
pub struct Socket {
    shared: Arc<Shared>,
}

impl Socket {
    /// The next event, if there is one.
    pub fn next_event(&self) -> Option<SocketEvent> {
        let (event, wakes) = self.shared.next_event();
        if wakes {
            pump::wake();
        }
        event
    }

    /// True if [`Socket::next_event`] has an event.
    pub fn has_events(&self) -> bool {
        self.shared.has_events()
    }

    /// The bytes of messages that went to the network since the last call.
    pub fn take_sent(&self) -> usize {
        self.shared.take_sent()
    }

    /// Queues a message. False if the page's sockets already hold too much:
    /// the caller ends the connection.
    pub fn send(&self, message: SocketMessage) -> bool {
        let queued = self.shared.send(message);
        pump::wake();
        queued
    }

    /// Starts the closing handshake after the queued messages, with a code
    /// and a reason if the page gave them. A socket that still connects
    /// fails.
    pub fn close(&self, frame: Option<(u16, String)>) {
        self.shared.close(frame);
        pump::wake();
    }

    /// Ends the connection of a socket that no script can reach: a close
    /// frame without a code ("Garbage collection" of the standard).
    pub fn abandon(self) {
        self.shared.leave(None);
    }
}

impl Drop for Socket {
    fn drop(&mut self) {
        self.shared.leave(Some(1001));
        pump::wake();
    }
}
