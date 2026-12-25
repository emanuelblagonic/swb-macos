//! The framing of messages on a Unix stream socket (ADR 0060 section 2):
//! the header of 8 bytes, the payload, and the descriptors that travel
//! with it (`SCM_RIGHTS`, through `rustix`'s `sendmsg` and `recvmsg`).
//!
//! The sender passes the descriptors with the first byte of the message,
//! in one `sendmsg`. The receiver collects the descriptors of every
//! `recvmsg` of a message and checks their number against the message
//! ([`Message::descriptors`]): a stream socket keeps descriptors with the
//! bytes that they came with, so descriptors of another message, too many
//! descriptors (`MSG_CTRUNC`), a header that announces more than 64 KiB, a
//! message cut by the end of the stream, and a payload that does not
//! decode each give an error. Received descriptors have the close-on-exec
//! flag (`MSG_CMSG_CLOEXEC`). The functions block; the GPU process and the
//! browser call them from their I/O handling.

use std::io::{ErrorKind, IoSlice, IoSliceMut};
use std::mem::MaybeUninit;
use std::os::fd::{AsFd, BorrowedFd, OwnedFd};
use std::time::{Duration, Instant};

use rustix::io::Errno;
use rustix::net::sockopt::{Timeout, set_socket_timeout};
use rustix::net::{
    RecvAncillaryBuffer, RecvAncillaryMessage, RecvFlags, ReturnFlags, SendAncillaryBuffer,
    SendAncillaryMessage, SendFlags,
};

use crate::Error;
use crate::message::{MAX_PAYLOAD, Message};

/// The shortest socket timeout (`SO_RCVTIMEO` and `SO_SNDTIMEO` of 0 mean "none").
pub(crate) const MIN_TIMEOUT: Duration = Duration::from_millis(1);

/// The flags of every `sendmsg`: no `SIGPIPE` for a closed peer.
#[cfg(not(target_os = "macos"))]
const SEND_FLAGS: SendFlags = SendFlags::NOSIGNAL;
/// The flags of every `recvmsg`: received descriptors close on `exec`.
#[cfg(not(target_os = "macos"))]
const RECV_FLAGS: RecvFlags = RecvFlags::CMSG_CLOEXEC;

/// macOS has neither `MSG_NOSIGNAL` nor `MSG_CMSG_CLOEXEC` (ADR 0179). A
/// Rust program ignores `SIGPIPE`, and the standard library sets
/// `SO_NOSIGPIPE` on the sockets that it makes, so a send to a closed peer
/// gives `EPIPE` here too.
#[cfg(target_os = "macos")]
const SEND_FLAGS: SendFlags = SendFlags::empty();
/// The receiver sets close-on-exec on each received descriptor itself
/// ([`close_on_exec`]).
#[cfg(target_os = "macos")]
const RECV_FLAGS: RecvFlags = RecvFlags::empty();

/// The descriptors that the buffer of one `recvmsg` has room for.
#[cfg(not(target_os = "macos"))]
const RECEIVE_ROOM: usize = MAX_DESCRIPTORS;

/// The descriptors that the buffer of one `recvmsg` has room for on macOS:
/// the most that one `sendmsg` can pass there (254, measured; ADR 0179),
/// so that the kernel never cuts a control message. When macOS cuts one,
/// it opens every descriptor in the receiver but gives only the numbers of
/// those that fit (the others stay open for ever), and it leaves the full
/// length in the message's header (`rustix` 1.1.5 trusted it). With room for
/// all, the receiver gets every descriptor and closes those that are too
/// many.
#[cfg(target_os = "macos")]
const RECEIVE_ROOM: usize = 254;

/// Sets the close-on-exec flag of a received descriptor (macOS). Between
/// the `recvmsg` and this call another thread could start a process that
/// inherits the descriptor; only the GPU process receives descriptors, and
/// it starts no process.
#[cfg(target_os = "macos")]
fn close_on_exec(file: &OwnedFd) {
    if let Err(error) = rustix::io::fcntl_setfd(file, rustix::io::FdFlags::CLOEXEC) {
        log::warn!("a received descriptor did not get close-on-exec: {error}");
    }
}

/// The bytes of a header: the kind and the payload length.
pub(crate) const HEADER_LEN: usize = 8;
/// The most descriptors that one message may bring (one is the most that
/// any message has); more give [`Error::Descriptors`], and more than the
/// receive buffer holds give [`Error::TooManyDescriptors`].
pub(crate) const MAX_DESCRIPTORS: usize = 4;

/// A received message and the descriptors that came with it (as many as
/// the message has).
#[derive(Debug)]
pub struct Received<M> {
    /// The message.
    pub message: M,
    /// Its descriptors, in the order in which they were sent.
    pub files: Vec<OwnedFd>,
}

/// Sends `message` with `files` (exactly as many as the message has).
pub fn send<M: Message>(
    socket: impl AsFd,
    message: &M,
    files: &[BorrowedFd<'_>],
) -> Result<(), Error> {
    if files.len() != message.descriptors() {
        return Err(Error::Descriptors {
            expected: message.descriptors(),
            received: files.len(),
        });
    }
    let payload = message.encode()?;
    send_frame(socket, message.kind(), &payload, files)
}

/// Sends a header, `payload` and `files` (at most [`MAX_DESCRIPTORS`]);
/// the files go with the first byte. Exposed for the hostile tests, which
/// send frames that no message makes.
pub fn send_frame(
    socket: impl AsFd,
    kind: u32,
    payload: &[u8],
    files: &[BorrowedFd<'_>],
) -> Result<(), Error> {
    if payload.len() > MAX_PAYLOAD {
        return Err(Error::PayloadTooLarge(payload.len() as u64));
    }
    send_raw(socket, kind, payload.len() as u32, payload, files)
}

/// Sends a header with any announced length, then `payload`, with `files`
/// (any number that fits the ancillary buffer). For the hostile tests and
/// for [`send_frame`].
pub fn send_raw(
    socket: impl AsFd,
    kind: u32,
    announced: u32,
    payload: &[u8],
    files: &[BorrowedFd<'_>],
) -> Result<(), Error> {
    let socket = socket.as_fd();
    let mut header = [0u8; HEADER_LEN];
    header[..4].copy_from_slice(&kind.to_le_bytes());
    header[4..].copy_from_slice(&announced.to_le_bytes());
    let mut space = vec![MaybeUninit::uninit(); rustix::cmsg_space!(ScmRights(files.len().max(1)))];
    let mut control = SendAncillaryBuffer::new(&mut space);
    if !files.is_empty() && !control.push(SendAncillaryMessage::ScmRights(files)) {
        return Err(Error::TooManyDescriptors);
    }
    let total = HEADER_LEN + payload.len();
    let mut sent = 0;
    while sent < total {
        let (head, body) = if sent < HEADER_LEN {
            (&header[sent..], payload)
        } else {
            (&header[HEADER_LEN..], &payload[sent - HEADER_LEN..])
        };
        let slices = [IoSlice::new(head), IoSlice::new(body)];
        let result = if sent == 0 {
            rustix::net::sendmsg(socket, &slices, &mut control, SEND_FLAGS)
        } else {
            let mut none = SendAncillaryBuffer::default();
            rustix::net::sendmsg(socket, &slices, &mut none, SEND_FLAGS)
        };
        match result {
            Ok(0) => return Err(Error::Closed),
            Ok(n) => sent += n,
            Err(Errno::INTR) => {}
            Err(errno) => return Err(Error::Io(errno.into())),
        }
    }
    Ok(())
}

/// Receives one message of type `M` and its descriptors (blocking).
/// [`Error::Closed`] at the end of the stream between messages.
pub fn receive<M: Message>(socket: impl AsFd) -> Result<Received<M>, Error> {
    decode_frame(receive_frame(socket)?)
}

/// [`receive`], but the whole message must come until `end`; else the error is a timeout of the
/// socket. It changes the socket's receive timeout.
pub(crate) fn receive_until_end<M: Message>(
    socket: impl AsFd,
    end: Instant,
) -> Result<Received<M>, Error> {
    decode_frame(read_frame(socket.as_fd(), Some(end))?)
}

fn decode_frame<M: Message>(
    (kind, payload, files): (u32, Vec<u8>, Vec<OwnedFd>),
) -> Result<Received<M>, Error> {
    let message = M::decode(kind, &payload)?;
    if files.len() != message.descriptors() {
        return Err(Error::Descriptors {
            expected: message.descriptors(),
            received: files.len(),
        });
    }
    Ok(Received { message, files })
}

/// Receives one frame: the kind, the payload and the descriptors.
pub fn receive_frame(socket: impl AsFd) -> Result<(u32, Vec<u8>, Vec<OwnedFd>), Error> {
    read_frame(socket.as_fd(), None)
}

fn read_frame(
    socket: BorrowedFd<'_>,
    end: Option<Instant>,
) -> Result<(u32, Vec<u8>, Vec<OwnedFd>), Error> {
    let mut files = Vec::new();
    let mut header = [0u8; HEADER_LEN];
    receive_exact(socket, &mut header, &mut files, true, end)?;
    let kind = u32::from_le_bytes([header[0], header[1], header[2], header[3]]);
    let len = u32::from_le_bytes([header[4], header[5], header[6], header[7]]);
    if len as usize > MAX_PAYLOAD {
        return Err(Error::PayloadTooLarge(u64::from(len)));
    }
    let mut payload = vec![0u8; len as usize];
    receive_exact(socket, &mut payload, &mut files, false, end)?;
    Ok((kind, payload, files))
}

/// Fills `buffer` from the socket and adds the descriptors that come with
/// the bytes to `files`. At the end of the stream: [`Error::Closed`] if
/// nothing of a message was read (`at_start`), else
/// [`Error::Truncated`]. With `end`, the last byte must come until then: the timeout of the
/// socket alone starts again with each byte, so that a slow sender could hold the caller.
fn receive_exact(
    socket: BorrowedFd<'_>,
    buffer: &mut [u8],
    files: &mut Vec<OwnedFd>,
    at_start: bool,
    end: Option<Instant>,
) -> Result<(), Error> {
    let mut filled = 0;
    while filled < buffer.len() {
        if let Some(end) = end {
            let left = end.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Err(Error::Io(ErrorKind::TimedOut.into()));
            }
            set_socket_timeout(socket, Timeout::Recv, Some(left.max(MIN_TIMEOUT)))
                .map_err(|errno| Error::Io(errno.into()))?;
        }
        let mut space = [MaybeUninit::uninit(); rustix::cmsg_space!(ScmRights(RECEIVE_ROOM))];
        let mut control = RecvAncillaryBuffer::new(&mut space);
        let mut slices = [IoSliceMut::new(&mut buffer[filled..])];
        let received = match rustix::net::recvmsg(socket, &mut slices, &mut control, RECV_FLAGS) {
            Ok(received) => received,
            Err(Errno::INTR) => continue,
            Err(errno) => return Err(Error::Io(errno.into())),
        };
        // macOS: a cut control message must not be read (see
        // `RECEIVE_ROOM`; its header names more bytes than the buffer has).
        // The buffer has room for every message that macOS passes, so this
        // is a second line of defence.
        #[cfg(target_os = "macos")]
        if received.flags.contains(ReturnFlags::CTRUNC) {
            std::mem::forget(control);
            return Err(Error::TooManyDescriptors);
        }
        for message in control.drain() {
            if let RecvAncillaryMessage::ScmRights(fds) = message {
                #[cfg(target_os = "macos")]
                let fds = fds.inspect(close_on_exec);
                files.extend(fds);
            }
        }
        if received.flags.contains(ReturnFlags::CTRUNC) || files.len() > MAX_DESCRIPTORS {
            return Err(Error::TooManyDescriptors);
        }
        if received.bytes == 0 {
            return Err(if at_start && filled == 0 {
                Error::Closed
            } else {
                Error::Truncated {
                    needed: buffer.len() as u64,
                    available: filled as u64,
                }
            });
        }
        filled += received.bytes;
    }
    Ok(())
}
