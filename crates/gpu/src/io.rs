//! The I/O threads of the GPU process (ADR 0060 sections 1 and 2).
//!
//! The control reader reads the control socket after the handshake: each
//! `Open` brings a page's channel socket, for which it starts a channel
//! reader. At the end of the control socket (the browser ended, crashed or
//! was killed) it ends the process at once with `std::process::exit`,
//! without destroying a context: `eglDestroyContext` blocks behind an
//! endless shader, `exit` does not (M23 step 2). A malformed message on the
//! control socket ends the process too: the control socket is the
//! process's only link to its browser.
//!
//! Each channel reader passes its channel's messages, with their
//! descriptors, to the GL thread; one queue keeps the order in which they
//! arrived. The queue is bounded, so a browser that sends faster than the
//! GL thread runs waits in its socket.

use std::io::IsTerminal as _;
use std::os::fd::{AsFd, OwnedFd};
use std::os::unix::net::UnixStream;
use std::sync::mpsc::SyncSender;

use swb_gpu_ipc::{Error, ToGpu, receive};

/// The bound of the queue to the GL thread (messages of at most 64 KiB).
pub(crate) const QUEUE: usize = 256;

/// What the I/O threads give the GL thread.
#[derive(Debug)]
pub(crate) enum Input {
    /// A new channel and its socket (for the answers). `generation` is
    /// unique to this `Open`: the inputs of its reader carry it, so that
    /// the reader of a duplicate `Open` of the same id never speaks for the
    /// original channel.
    Open {
        channel: u32,
        generation: u64,
        socket: UnixStream,
    },
    /// A message of a channel with its descriptors.
    Message {
        channel: u32,
        generation: u64,
        message: ToGpu,
        files: Vec<OwnedFd>,
    },
    /// The browser closed the channel.
    Closed { channel: u32, generation: u64 },
    /// The channel sent a malformed message.
    Bad {
        channel: u32,
        generation: u64,
        error: String,
    },
}

/// The control socket: a copy of descriptor `fd`, which must be 0 (the
/// standard input, where the browser's spawn put the socket).
pub(crate) fn control_socket(fd: i32) -> std::io::Result<UnixStream> {
    if fd != 0 {
        return Err(std::io::Error::other("the control socket is descriptor 0"));
    }
    let stdin = std::io::stdin();
    if stdin.is_terminal() {
        return Err(std::io::Error::other(
            "the standard input is a terminal, not the browser's socket",
        ));
    }
    stdin.as_fd().try_clone_to_owned().map(UnixStream::from)
}

/// Starts the control reader (after the handshake).
pub(crate) fn spawn_control_reader(control: UnixStream, queue: SyncSender<Input>) {
    let started = std::thread::Builder::new()
        .name("swb-gpu-control".to_owned())
        .spawn(move || control_reader(&control, &queue));
    if let Err(error) = started {
        log::error!("the control reader did not start: {error}");
        std::process::exit(1);
    }
}

fn control_reader(control: &UnixStream, queue: &SyncSender<Input>) {
    let mut generation = 0u64;
    loop {
        match receive::<ToGpu>(control) {
            Ok(received) => {
                let ToGpu::Open { channel } = received.message else {
                    log::error!(
                        "an unexpected message on the control socket: {:?}",
                        received.message
                    );
                    std::process::exit(1);
                };
                let Some(fd) = received.files.into_iter().next() else {
                    std::process::exit(1);
                };
                let socket = UnixStream::from(fd);
                let reader = match socket.try_clone() {
                    Ok(reader) => reader,
                    Err(error) => {
                        log::error!("channel {channel}: {error}");
                        continue;
                    }
                };
                generation += 1;
                let open = Input::Open {
                    channel,
                    generation,
                    socket,
                };
                if queue.send(open).is_err() {
                    std::process::exit(1);
                }
                spawn_channel_reader(channel, generation, reader, queue.clone());
            }
            Err(Error::Closed) => {
                log::debug!("the browser closed the control socket");
                std::process::exit(0);
            }
            Err(error) => {
                log::error!("the control socket: {error}");
                std::process::exit(1);
            }
        }
    }
}

fn spawn_channel_reader(
    channel: u32,
    generation: u64,
    socket: UnixStream,
    queue: SyncSender<Input>,
) {
    let failed = queue.clone();
    let started = std::thread::Builder::new()
        .name(format!("swb-gpu-channel-{channel}"))
        .spawn(move || channel_reader(channel, generation, &socket, &queue));
    if let Err(error) = started {
        let _ = failed.send(Input::Bad {
            channel,
            generation,
            error: format!("no reader thread: {error}"),
        });
    }
}

fn channel_reader(channel: u32, generation: u64, socket: &UnixStream, queue: &SyncSender<Input>) {
    loop {
        let input = match receive::<ToGpu>(socket) {
            Ok(received) => Input::Message {
                channel,
                generation,
                message: received.message,
                files: received.files,
            },
            Err(Error::Closed) => Input::Closed {
                channel,
                generation,
            },
            Err(Error::Io(error)) if error.kind() == std::io::ErrorKind::ConnectionReset => {
                Input::Closed {
                    channel,
                    generation,
                }
            }
            Err(error) => Input::Bad {
                channel,
                generation,
                error: error.to_string(),
            },
        };
        let last = !matches!(input, Input::Message { .. });
        if queue.send(input).is_err() || last {
            return;
        }
    }
}
