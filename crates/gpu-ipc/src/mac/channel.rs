//! The GPU process's end of a channel socket on macOS (ADR 0179).
//!
//! The browser sends the GPU process its end of a new channel socket over
//! the control socket (`SCM_RIGHTS`). On Linux the browser closes its copy
//! of that end at once. On macOS a socket that is in transit and that no
//! process holds open is damaged: the kernel discards what is in its
//! buffers, and the receiver reads the end of the stream (measured: about
//! half of the sockets, see the notes of ADR 0179; descriptors of shared
//! memory objects do not have this fault). So the browser keeps its copy
//! of the end ([`Link::peer_end`]) until the first reply of the GPU
//! process arrives on the channel, which shows that the GPU process holds
//! the end.
//!
//! While the browser holds the end, the end of the GPU process does not
//! close the channel socket. So a wait in that time also asks the host
//! whether the process still holds its control socket, and a process that
//! ended counts as a closed channel, as on Linux.
//!
//! A GPU process that ends one channel and goes on does it with a shutdown
//! of the socket (every such place in `swb-gpu`: `server.rs`), and a
//! shutdown reaches the browser as the end of the stream while the browser
//! holds the end (a test of the host shows it). Only a process that closes
//! its descriptor without a shutdown gives no end of the stream in that
//! time; the GPU process has no such path. If it had one, the browser
//! would wait for the reply until the deadline and end the process then,
//! where Linux sees the closed channel at once.

use std::time::{Duration, Instant};

use super::{Channel, Link};
use crate::host::wire::{Receive, receive_until};

/// How often a wait asks for the process while the browser holds the end.
const LIVENESS_STEP: Duration = Duration::from_millis(20);

impl Link {
    /// An expected reply of the GPU process arrived: it holds its end of
    /// the socket, and the browser's copy closes.
    pub(super) fn peer_has_its_end(&mut self) {
        self.peer_end = None;
    }
}

impl Channel {
    /// [`receive_until`] on the link's socket; while the browser holds the
    /// peer's end, the end of the GPU process gives [`Receive::Closed`].
    pub(super) fn receive_until(&self, link: &Link, due: Instant) -> Receive {
        if link.peer_end.is_none() {
            return receive_until(&link.socket, due);
        }
        loop {
            let step = (Instant::now() + LIVENESS_STEP).min(due);
            match receive_until(&link.socket, step) {
                Receive::Timeout if self.process_gone(link) => return Receive::Closed,
                Receive::Timeout if step < due => {}
                other => return other,
            }
        }
    }

    /// Whether the GPU process ended while the browser still holds the
    /// peer's end of the link's socket (later, the socket itself tells).
    pub(super) fn process_gone(&self, link: &Link) -> bool {
        link.peer_end.is_some() && !self.host.process_alive(link.generation)
    }
}
