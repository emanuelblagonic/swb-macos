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

use std::io::{IoSlice, IoSliceMut};
use std::mem::MaybeUninit;
use std::os::fd::{AsFd, BorrowedFd, OwnedFd};

use rustix::io::Errno;
use rustix::net::{
    RecvAncillaryBuffer, RecvAncillaryMessage, RecvFlags, ReturnFlags, SendAncillaryBuffer,
    SendAncillaryMessage, SendFlags,
};

use crate::Error;
use crate::message::{MAX_PAYLOAD, Message};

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
            rustix::net::sendmsg(socket, &slices, &mut control, SendFlags::NOSIGNAL)
        } else {
            let mut none = SendAncillaryBuffer::default();
            rustix::net::sendmsg(socket, &slices, &mut none, SendFlags::NOSIGNAL)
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
    let (kind, payload, files) = receive_frame(socket)?;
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
    let socket = socket.as_fd();
    let mut files = Vec::new();
    let mut header = [0u8; HEADER_LEN];
    receive_exact(socket, &mut header, &mut files, true)?;
    let kind = u32::from_le_bytes([header[0], header[1], header[2], header[3]]);
    let len = u32::from_le_bytes([header[4], header[5], header[6], header[7]]);
    if len as usize > MAX_PAYLOAD {
        return Err(Error::PayloadTooLarge(u64::from(len)));
    }
    let mut payload = vec![0u8; len as usize];
    receive_exact(socket, &mut payload, &mut files, false)?;
    Ok((kind, payload, files))
}

/// Fills `buffer` from the socket and adds the descriptors that come with
/// the bytes to `files`. At the end of the stream: [`Error::Closed`] if
/// nothing of a message was read (`at_start`), else
/// [`Error::Truncated`].
fn receive_exact(
    socket: BorrowedFd<'_>,
    buffer: &mut [u8],
    files: &mut Vec<OwnedFd>,
    at_start: bool,
) -> Result<(), Error> {
    let mut filled = 0;
    while filled < buffer.len() {
        let mut space = [MaybeUninit::uninit(); rustix::cmsg_space!(ScmRights(MAX_DESCRIPTORS))];
        let mut control = RecvAncillaryBuffer::new(&mut space);
        let mut slices = [IoSliceMut::new(&mut buffer[filled..])];
        let received = match rustix::net::recvmsg(
            socket,
            &mut slices,
            &mut control,
            RecvFlags::CMSG_CLOEXEC,
        ) {
            Ok(received) => received,
            Err(Errno::INTR) => continue,
            Err(errno) => return Err(Error::Io(errno.into())),
        };
        for message in control.drain() {
            if let RecvAncillaryMessage::ScmRights(fds) = message {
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
