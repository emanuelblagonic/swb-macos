//! The thread of the open WebSocket connections: see `websocket/mod.rs`.
//!
//! One thread serves the sockets of all pages. It starts with the first
//! socket and then stays, asleep in `poll` while nothing happens. Each round
//! gives every socket that has something to do one turn: it writes at most
//! [`TURN`] bytes of what the page queued, then reads at most [`TURN`] bytes,
//! so that a fast server or a page that sends much does not hold up the
//! others. A socket whose page is behind is not read, and
//! not watched, until the page has taken its messages.
//!
//! What a page wants comes through the [`Shared`] of its socket; [`wake`]
//! ends the wait.

use std::io::{self, Read, Write};
use std::os::fd::{AsFd as _, BorrowedFd};
use std::os::unix::net::UnixStream;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock, PoisonError};
use std::time::{Duration, Instant};

use log::{debug, error};
use rustix::event::{PollFd, PollFlags, Timespec, poll};
use tungstenite::error::ProtocolError;
use tungstenite::protocol::frame::CloseFrame;
use tungstenite::protocol::frame::coding::CloseCode;
use tungstenite::protocol::{Role, WebSocketConfig};
use tungstenite::{Error, Message, WebSocket};

use super::dial::{Opened, Stream};
use super::shared::{CloseReason, Outgoing, Shared};
use super::{
    CLOSE_TIMEOUT, LINGER, MAX_MESSAGE, PAGE_OUTBOUND, SocketEnd, SocketEvent, SocketMessage,
    TCP_CLOSE_TIMEOUT, Ticket,
};

/// The most bytes that a socket reads in one turn, and the most that it
/// writes.
const TURN: usize = 256 << 10;

/// The size of the read buffer of a socket.
const READ_BUFFER: usize = 16 << 10;

/// The most pings between two times when everything was written: the answers
/// of a server that sends pings and does not read would pile up.
const MAX_PINGS: usize = 10_000;

/// The most pings in one turn: then the answers go out.
const TURN_PINGS: usize = 1000;

/// The way to the thread.
struct Pump {
    /// The connections that the thread does not have yet.
    arrivals: Mutex<Vec<Connection>>,
    /// Writing a byte ends the wait of the thread.
    waker: UnixStream,
    /// A byte is there, or the thread is about to look.
    woken: AtomicBool,
}

/// The thread, `None` if it could not start.
static PUMP: OnceLock<Option<Arc<Pump>>> = OnceLock::new();

/// Ends the wait of the thread, if it runs: a page has a wish.
pub(super) fn wake() {
    if let Some(Some(pump)) = PUMP.get() {
        pump.wake();
    }
}

/// Gives an open connection to the thread, and the event of its opening to
/// the page.
pub(super) fn serve(opened: Opened, shared: Arc<Shared>, ticket: Ticket) {
    let Some(pump) = PUMP.get_or_init(Pump::start) else {
        shared.end(SocketEnd::failure());
        return;
    };
    let Opened {
        stream,
        tail,
        protocol,
    } = opened;
    shared.push(SocketEvent::Open { protocol });
    let connection = Connection::new(stream, tail, shared, ticket);
    pump.arrivals
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .push(connection);
    pump.wake();
}

impl Pump {
    fn start() -> Option<Arc<Pump>> {
        let started = Pump::try_start();
        if let Err(error) = &started {
            error!("cannot start the thread of the WebSocket connections: {error}");
        }
        started.ok()
    }

    fn try_start() -> io::Result<Arc<Pump>> {
        let (waker, bell) = UnixStream::pair()?;
        waker.set_nonblocking(true)?;
        bell.set_nonblocking(true)?;
        let pump = Arc::new(Pump {
            arrivals: Mutex::new(Vec::new()),
            waker,
            woken: AtomicBool::new(false),
        });
        let on_thread = Arc::clone(&pump);
        std::thread::Builder::new()
            .name("swb-ws".to_owned())
            .spawn(move || on_thread.run(&bell))?;
        Ok(pump)
    }

    fn wake(&self) {
        if !self.woken.swap(true, Ordering::AcqRel) {
            // A full pipe already ends the wait.
            let _ = (&self.waker).write(&[1]);
        }
    }

    /// The loop of the thread; it never ends.
    fn run(&self, bell: &UnixStream) {
        let mut open: Vec<Connection> = Vec::new();
        loop {
            drain(bell);
            // After the bytes and before the look at the wishes: a wish that
            // comes from now on writes a new byte.
            self.woken.store(false, Ordering::Release);
            open.append(&mut self.arrivals.lock().unwrap_or_else(PoisonError::into_inner));
            let now = Instant::now();
            open.retain_mut(|connection| connection.turn(now));
            wait(bell, &mut open);
        }
    }
}

/// Takes the bytes of [`Pump::wake`].
fn drain(mut bell: &UnixStream) {
    let mut bytes = [0; 64];
    while matches!(bell.read(&mut bytes), Ok(n) if n > 0) {}
}

/// Waits until a socket is ready, a time has come or somebody woke the
/// thread, and notes what the sockets are ready for.
fn wait(bell: &UnixStream, open: &mut [Connection]) {
    let now = Instant::now();
    let mut until: Option<Instant> = None;
    let mut watched = Vec::with_capacity(open.len());
    let mut fds = Vec::with_capacity(open.len() + 1);
    fds.push(PollFd::new(bell, PollFlags::IN));
    for (index, connection) in open.iter().enumerate() {
        let due = if connection.again && !connection.paused {
            Some(now)
        } else {
            connection.deadline()
        };
        until = until.into_iter().chain(due).min();
        // A socket without interest stays out: `poll` reports a lost
        // connection in any case, and the loop would spin.
        if let Some(flags) = connection.interest() {
            watched.push(index);
            fds.push(PollFd::from_borrowed_fd(connection.fd(), flags));
        }
    }
    let timeout = until.map(|until| {
        let left = until.saturating_duration_since(now);
        Timespec {
            tv_sec: left.as_secs().try_into().unwrap_or(3600),
            tv_nsec: left.subsec_nanos().into(),
        }
    });
    let failed = match poll(&mut fds, timeout.as_ref()) {
        Ok(_) => false,
        Err(rustix::io::Errno::INTR) => return,
        Err(error) => {
            // No memory for the call, for example: look at all sockets, but
            // do not spin.
            warn_limited!("cannot wait for the WebSocket connections: {error}");
            std::thread::sleep(Duration::from_millis(50));
            true
        }
    };
    let ready: Vec<PollFlags> = fds.iter().skip(1).map(PollFd::revents).collect();
    drop(fds);
    for (index, flags) in watched.into_iter().zip(ready) {
        let Some(connection) = open.get_mut(index) else {
            continue;
        };
        let lost = PollFlags::ERR | PollFlags::HUP | PollFlags::NVAL;
        connection.readable |= failed || flags.intersects(PollFlags::IN | lost);
        connection.writable |= failed || flags.intersects(PollFlags::OUT | lost);
    }
}

/// The stream of a connection, which stops after [`TURN`] bytes and counts.
struct Metered {
    stream: Stream,
    /// What the socket may still read in this turn.
    left: usize,
    /// What it may still write in this turn: then `write` would block, and
    /// the rest goes out in the next rounds.
    write_left: usize,
    /// What it read since its last whole message.
    unclaimed: usize,
}

impl Read for Metered {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if self.left == 0 {
            return Err(io::ErrorKind::WouldBlock.into());
        }
        let max = buf.len().min(self.left);
        let read = self.stream.read(buf.get_mut(..max).unwrap_or_default())?;
        self.left -= read;
        self.unclaimed += read;
        Ok(read)
    }
}

impl Write for Metered {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        if self.write_left == 0 && !buf.is_empty() {
            return Err(io::ErrorKind::WouldBlock.into());
        }
        let max = buf.len().min(self.write_left);
        let written = self.stream.write(buf.get(..max).unwrap_or_default())?;
        self.write_left -= written;
        Ok(written)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.stream.flush()
    }
}

/// How a connection goes on after a part of its turn: `Err` with the end if it
/// does not.
type Turn = Result<(), SocketEnd>;

/// An open connection.
struct Connection {
    shared: Arc<Shared>,
    ws: WebSocket<Metered>,
    _ticket: Ticket,
    readable: bool,
    writable: bool,
    /// There is more to read without waiting.
    again: bool,
    /// The page is behind: nothing is read.
    paused: bool,
    /// Something may wait in the buffers of `ws`.
    unflushed: bool,
    /// The network takes nothing more for now.
    blocked: bool,
    /// A write failed: what came before is still read.
    broken: bool,
    /// The bytes of the message that is being written.
    writing: Option<usize>,
    pings: usize,
    /// When swb wrote its close frame.
    close_sent: Option<Instant>,
    /// The server's close frame: when it came, and the end that it gives.
    close_received: Option<(Instant, SocketEnd)>,
    /// When the page left.
    left: Option<Instant>,
}

impl Connection {
    fn new(stream: Stream, tail: Vec<u8>, shared: Arc<Shared>, ticket: Ticket) -> Connection {
        let config = WebSocketConfig::default()
            .read_buffer_size(READ_BUFFER)
            .write_buffer_size(0)
            // One message of the page and the control frames.
            .max_write_buffer_size(PAGE_OUTBOUND + (4 << 20))
            .max_message_size(Some(MAX_MESSAGE))
            .max_frame_size(Some(MAX_MESSAGE));
        let metered = Metered {
            stream,
            left: 0,
            write_left: 0,
            unclaimed: tail.len(),
        };
        Connection {
            shared,
            ws: WebSocket::from_partially_read(metered, tail, Role::Client, Some(config)),
            _ticket: ticket,
            readable: true,
            writable: true,
            again: false,
            paused: false,
            unflushed: false,
            blocked: false,
            broken: false,
            writing: None,
            pings: 0,
            close_sent: None,
            close_received: None,
            left: None,
        }
    }

    fn fd(&self) -> BorrowedFd<'_> {
        self.ws.get_ref().stream.tcp().as_fd()
    }

    /// What `poll` looks for.
    fn interest(&self) -> Option<PollFlags> {
        let mut flags = PollFlags::empty();
        if !self.paused {
            flags |= PollFlags::IN;
        }
        if self.blocked {
            flags |= PollFlags::OUT;
        }
        (!flags.is_empty()).then_some(flags)
    }

    /// When the connection ends without an answer of the server.
    fn deadline(&self) -> Option<Instant> {
        let received = self
            .close_received
            .as_ref()
            .map(|(at, _)| *at + TCP_CLOSE_TIMEOUT);
        let sent = self.close_sent.map(|at| at + CLOSE_TIMEOUT);
        let left = self.left.map(|at| at + LINGER);
        [received.or(sent), left].into_iter().flatten().min()
    }

    /// One turn. False if the connection has ended.
    fn turn(&mut self, now: Instant) -> bool {
        if self.left.is_none() && self.shared.has_left() {
            self.left = Some(now);
        }
        // Both writes of the turn share it: a page that queued much waits for
        // the next round (`blocked` asks `poll` for it).
        self.ws.get_mut().write_left = TURN;
        let turn = self.write(now).and_then(|()| {
            self.read(now)?;
            // The answers to pings and to a close frame.
            self.write(now)
        });
        let end = match turn {
            Err(end) => end,
            Ok(()) if self.deadline().is_some_and(|at| at <= now) => self.end_of_stream(),
            Ok(()) => return true,
        };
        self.shared.end(end);
        false
    }

    /// The end when the server closed the TCP connection or did not answer.
    fn end_of_stream(&mut self) -> SocketEnd {
        match self.close_received.take() {
            Some((_, end)) => end,
            None => SocketEnd {
                failed: false,
                ..SocketEnd::failure()
            },
        }
    }

    /// Writes what waits, until the network takes nothing more or the turn's
    /// [`TURN`] bytes are out.
    fn write(&mut self, now: Instant) -> Turn {
        if self.broken || self.blocked && !std::mem::take(&mut self.writable) {
            return Ok(());
        }
        loop {
            if self.unflushed || self.blocked {
                match self.ws.flush() {
                    Ok(()) => {
                        self.blocked = false;
                        self.unflushed = false;
                        self.pings = 0;
                        if let Some(bytes) = self.writing.take() {
                            self.shared.sent(bytes);
                        }
                    }
                    Err(error) if would_block(&error) => {
                        self.blocked = true;
                        return Ok(());
                    }
                    Err(error) => return self.write_failed(&error),
                }
            }
            // After the server's close frame nothing may go out.
            if self.close_received.is_some() {
                return Ok(());
            }
            let Some(outgoing) = self.shared.next_outgoing() else {
                return Ok(());
            };
            self.unflushed = true;
            let result = match outgoing {
                Outgoing::Message(message) => {
                    self.writing = Some(message.len());
                    self.ws.write(match message {
                        SocketMessage::Text(text) => Message::Text(text.into()),
                        SocketMessage::Binary(bytes) => Message::Binary(bytes.into()),
                    })
                }
                Outgoing::Close(reason) => {
                    self.close_sent = Some(now);
                    self.ws.close(close_frame(reason))
                }
            };
            match result {
                Err(error) if !would_block(&error) => return self.write_failed(&error),
                _ => {}
            }
        }
    }

    /// Reads at most [`TURN`] bytes and gives the messages to the page.
    fn read(&mut self, now: Instant) -> Turn {
        self.paused = self.shared.pauses();
        if self.paused || !(self.readable || self.again) {
            return Ok(());
        }
        self.readable = false;
        self.again = false;
        self.ws.get_mut().left = TURN;
        let pings = self.pings + TURN_PINGS;
        loop {
            // Also writes the answer to the last ping, or a part of it.
            match self.ws.read() {
                Ok(message) => self.receive(message, now)?,
                Err(error) if would_block(&error) => break,
                Err(error) => return self.failed(&error),
            }
            if self.shared.pauses() {
                self.paused = true;
                // Messages may wait in the buffer.
                self.again = true;
                break;
            }
            if self.pings >= pings {
                self.again = true;
                break;
            }
        }
        let metered = self.ws.get_ref();
        let (used_up, unclaimed) = (metered.left == 0, metered.unclaimed);
        if !self.shared.count_arriving(unclaimed) {
            return self.over_budget();
        }
        self.unflushed = true;
        if used_up {
            self.again = true;
        }
        Ok(())
    }

    fn receive(&mut self, message: Message, now: Instant) -> Turn {
        let message = match message {
            // Copies: a part of the read buffer would keep all of it.
            Message::Text(text) => SocketMessage::Text(text.as_str().to_owned()),
            Message::Binary(bytes) => SocketMessage::Binary(bytes.to_vec()),
            Message::Close(frame) => return self.receive_close(frame, now),
            Message::Ping(bytes) => {
                self.claim_control(bytes.len());
                self.pings += 1;
                if self.pings > MAX_PINGS {
                    warn_limited!("a WebSocket server sends pings and does not read the answers");
                    return Err(SocketEnd::failure());
                }
                return Ok(());
            }
            Message::Pong(bytes) => {
                self.claim_control(bytes.len());
                return Ok(());
            }
            Message::Frame(_) => return Ok(()),
        };
        self.ws.get_mut().unclaimed = 0;
        if self.shared.push(SocketEvent::Message(message)) {
            Ok(())
        } else {
            self.over_budget()
        }
    }

    /// A control frame with `bytes` bytes came, maybe between the parts of a
    /// message: it does not count as a part.
    fn claim_control(&mut self, bytes: usize) {
        let unclaimed = &mut self.ws.get_mut().unclaimed;
        // The head of a frame without a mask has two bytes.
        *unclaimed = unclaimed.saturating_sub(bytes + 2);
    }

    /// The server's close frame: the answer to swb's, or the start of the
    /// closing handshake, which `tungstenite` answers.
    fn receive_close(&mut self, frame: Option<CloseFrame>, now: Instant) -> Turn {
        let (code, reason) = match frame {
            None => (1005, String::new()),
            // `tungstenite` puts this in the place of a code that no frame
            // may have. A server that means it answers a wrong frame of swb,
            // which there is none.
            Some(frame)
                if !frame.code.is_allowed()
                    || (frame.code == CloseCode::Protocol
                        && frame.reason.as_str() == "Protocol violation") =>
            {
                debug!("a WebSocket server sent a close frame with a wrong code");
                self.flush_last();
                return Err(SocketEnd::failure());
            }
            Some(frame) => (frame.code.into(), frame.reason.as_str().to_owned()),
        };
        let end = SocketEnd {
            clean: true,
            code,
            reason,
            failed: false,
        };
        self.close_received = Some((now, end));
        if self.close_sent.is_none() {
            self.shared.push(SocketEvent::Closing);
        }
        self.unflushed = true;
        Ok(())
    }

    /// A write gave `error`. The server may have closed the connection after
    /// a close frame that is still to be read: the reading ends it.
    fn write_failed(&mut self, error: &Error) -> Turn {
        if !matches!(error, Error::Io(_)) {
            return self.failed(error);
        }
        self.broken = true;
        self.blocked = false;
        self.readable = true;
        self.again = true;
        Ok(())
    }

    /// The end that `error` gives.
    fn failed(&mut self, error: &Error) -> Turn {
        Err(match error {
            Error::ConnectionClosed
            | Error::AlreadyClosed
            | Error::Io(_)
            | Error::Protocol(ProtocolError::ResetWithoutClosingHandshake) => {
                debug!("a WebSocket connection ended: {error}");
                self.end_of_stream()
            }
            _ => {
                warn_limited!("a WebSocket connection failed: {error}");
                self.say_failure(CloseCode::Protocol, protocol_reason(error));
                SocketEnd::failure()
            }
        })
    }

    fn over_budget(&mut self) -> Turn {
        warn_limited!("a WebSocket connection failed: its messages need too much memory");
        self.say_failure(CloseCode::Size, "");
        Err(SocketEnd::failure())
    }

    /// Tells the server why swb ends the connection, if it listens.
    fn say_failure(&mut self, code: CloseCode, reason: &str) {
        self.ws.get_mut().write_left = TURN;
        let _ = self.ws.close(Some(CloseFrame {
            code,
            reason: reason.into(),
        }));
    }

    fn flush_last(&mut self) {
        self.ws.get_mut().write_left = TURN;
        let _ = self.ws.flush();
    }
}

/// The reason of the close frame that Chromium 148 sends for a server's broken frame
/// (measured with `tools/probes/websocket.json`, case `ws-invalid-frames`; the code is 1002).
/// The page sees only the end with 1006. Where `tungstenite` has queued its own answer
/// already (a close frame with a wrong code), the server gets that one.
fn protocol_reason(error: &Error) -> &'static str {
    match error {
        Error::Utf8(_) => "Invalid UTF-8 in text frame",
        Error::Protocol(error) => match error {
            ProtocolError::NonZeroReservedBits => "Invalid reserved bit",
            ProtocolError::MaskedFrameFromServer => "Masked frame from server",
            ProtocolError::FragmentedControlFrame | ProtocolError::ControlFrameTooBig => {
                "WebSocket Protocol Error"
            }
            ProtocolError::UnknownControlFrameType(_)
            | ProtocolError::UnknownDataFrameType(_)
            | ProtocolError::InvalidOpcode(_) => "Unknown opcode",
            ProtocolError::UnexpectedContinueFrame => "Unexpected continuation",
            ProtocolError::ExpectedFragment(_) => "Previous data frame unfinished",
            _ => "",
        },
        _ => "",
    }
}

fn would_block(error: &Error) -> bool {
    matches!(error, Error::Io(error) if error.kind() == io::ErrorKind::WouldBlock)
}

fn close_frame(reason: CloseReason) -> Option<CloseFrame> {
    reason.map(|(code, reason)| CloseFrame {
        code: code.into(),
        reason: reason.into(),
    })
}
