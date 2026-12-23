//! Receiving the GPU process's messages with a deadline or without
//! waiting (ADR 0060 section 5: the browser notices a late reply when it
//! next handles messages or waits).
//!
//! The socket blocks; a receive first peeks one byte with the socket's
//! receive timeout set to the time left, so that the wait ends at the
//! deadline without losing a byte of a message. Once a message has begun,
//! the rest is read with a fixed timeout ([`MESSAGE_TIMEOUT`]), not the
//! time left: a process that stops in the middle of a message is
//! malformed (the caller ends it), and a message that began before the
//! deadline is not cut by it.
//!
//! A send has a timeout too ([`send_within`]): the socket's send timeout
//! is the time that the caller allows, and a send that times out counts as
//! a passed deadline ([`end_cause`]).

use std::io::ErrorKind;
use std::os::fd::BorrowedFd;
use std::os::unix::net::UnixStream;
use std::time::{Duration, Instant};

use rustix::io::Errno;
use rustix::net::RecvFlags;

use crate::host::EndCause;
use crate::message::{Message, ToBrowser};
use crate::{Error, receive, send};

/// The result of a receive.
#[derive(Debug)]
pub(crate) enum Receive {
    /// A message (the GPU process's messages carry no descriptors).
    Message(ToBrowser),
    /// The other end closed the socket (the GPU process ended).
    Closed,
    /// Nothing came before the deadline (or, without waiting, nothing is
    /// there).
    Timeout,
    /// A malformed message, or an error of the socket.
    Bad(Error),
}

/// The shortest socket timeout (`SO_RCVTIMEO` and `SO_SNDTIMEO` of 0 mean
/// "none").
const MIN_TIMEOUT: Duration = Duration::from_millis(1);
/// How long the rest of a message may take once its first byte is there.
pub(crate) const MESSAGE_TIMEOUT: Duration = Duration::from_secs(1);

/// Receives one message, waiting at most until `due`. A message that is
/// already there is taken even after `due`, so that a page that did not
/// look for a while never kills a process whose reply came in time.
pub(crate) fn receive_until(socket: &UnixStream, due: Instant) -> Receive {
    loop {
        let now = Instant::now();
        if now >= due {
            return try_receive(socket);
        }
        if let Err(error) = socket.set_read_timeout(Some((due - now).max(MIN_TIMEOUT))) {
            return Receive::Bad(Error::Io(error));
        }
        match rustix::net::recv(socket, &mut [0u8; 1], RecvFlags::PEEK) {
            Ok((_, 0)) | Err(Errno::CONNRESET) => return Receive::Closed,
            Ok(_) => return read_rest(socket),
            Err(Errno::INTR | Errno::AGAIN) => {}
            Err(errno) => return Receive::Bad(Error::Io(errno.into())),
        }
    }
}

/// macOS: whether the peer closed the socket and nothing is left to read.
#[cfg(target_os = "macos")]
pub(crate) fn closed(socket: &UnixStream) -> bool {
    matches!(
        rustix::net::recv(socket, &mut [0u8; 1], RecvFlags::PEEK | RecvFlags::DONTWAIT),
        Ok((_, 0)) | Err(Errno::CONNRESET)
    )
}

/// Receives one message if one is there, without waiting for it to begin;
/// a message that has begun is read with [`MESSAGE_TIMEOUT`] for the rest.
pub(crate) fn try_receive(socket: &UnixStream) -> Receive {
    match rustix::net::recv(socket, &mut [0u8; 1], RecvFlags::PEEK | RecvFlags::DONTWAIT) {
        Ok((_, 0)) | Err(Errno::CONNRESET) => Receive::Closed,
        Ok(_) => read_rest(socket),
        Err(Errno::INTR | Errno::AGAIN) => Receive::Timeout,
        Err(errno) => Receive::Bad(Error::Io(errno.into())),
    }
}

/// Reads a message whose first byte is there, with [`MESSAGE_TIMEOUT`].
fn read_rest(socket: &UnixStream) -> Receive {
    match socket.set_read_timeout(Some(MESSAGE_TIMEOUT)) {
        Ok(()) => read_message(socket),
        Err(error) => Receive::Bad(Error::Io(error)),
    }
}

/// Sends a message with a send timeout of `timeout` (at least 1 ms): a
/// peer that does not read makes the send fail with a timeout
/// ([`end_cause`] says `Deadline` for it) instead of blocking.
pub(crate) fn send_within<M: Message>(
    socket: &UnixStream,
    message: &M,
    files: &[BorrowedFd<'_>],
    timeout: Duration,
) -> Result<(), Error> {
    socket
        .set_write_timeout(Some(timeout.max(MIN_TIMEOUT)))
        .map_err(Error::Io)?;
    send(socket, message, files)
}

/// What a failed send means: a timeout is a passed deadline, anything else
/// (a closed socket) a crash.
pub(crate) fn end_cause(error: &Error) -> EndCause {
    match error {
        Error::Io(e) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => {
            EndCause::Deadline
        }
        _ => EndCause::Crashed,
    }
}

/// Reads one whole message that has begun.
fn read_message(socket: &UnixStream) -> Receive {
    match receive::<ToBrowser>(socket) {
        Ok(received) => Receive::Message(received.message),
        Err(Error::Closed) => Receive::Closed,
        Err(Error::Io(error)) if error.kind() == ErrorKind::ConnectionReset => Receive::Closed,
        Err(error) => Receive::Bad(error),
    }
}
