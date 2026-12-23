//! What the page's end of a socket and its connection share: see
//! `websocket/mod.rs`.
//!
//! **Lock.** The one of [`Shared::state`], for one look or change. The
//! wake-up of the runtime is called outside it.

use std::collections::VecDeque;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use super::{EVENT_COST, INBOX_HIGH, INBOX_LOW, SocketEnd, SocketEvent, SocketMessage};
use crate::budget::{ByteBudget, Reservation};
use crate::incoming::BodyWake;

/// The code and the reason of a close frame; `None` for a frame without them.
pub(super) type CloseReason = Option<(u16, String)>;

/// What the connection does next.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum Outgoing {
    Message(SocketMessage),
    Close(CloseReason),
}

#[derive(Debug)]
pub(super) struct Shared {
    state: Mutex<State>,
    wake: Arc<BodyWake>,
}

#[derive(Debug)]
struct State {
    /// The events that wait for the page, and what they count.
    inbox: VecDeque<SocketEvent>,
    inbox_bytes: usize,
    /// The bytes of the message that the connection is reading.
    arriving: usize,
    /// The connection does not read until the page has taken its events.
    paused: bool,
    inbound: Arc<Reservation>,
    /// The messages that wait for the network, and the bytes of these and of
    /// the one that is being written.
    outbox: VecDeque<SocketMessage>,
    outbox_bytes: usize,
    outbound: Arc<Reservation>,
    /// The bytes that were written since the page asked.
    sent: usize,
    /// The page's wish to close, until the connection takes it.
    close: Option<CloseReason>,
    /// The connection took a wish to close: there is only one.
    closing: bool,
    /// The page does not hear the socket any more.
    left: bool,
    ended: bool,
}

impl Shared {
    /// `None` if the budgets are full.
    pub(super) fn new(
        wake: &Arc<BodyWake>,
        inbound: &Arc<ByteBudget>,
        outbound: &Arc<ByteBudget>,
    ) -> Option<Arc<Shared>> {
        Some(Arc::new(Shared {
            state: Mutex::new(State {
                inbox: VecDeque::new(),
                inbox_bytes: 0,
                arriving: 0,
                paused: false,
                inbound: Reservation::new(inbound, EVENT_COST)?,
                outbox: VecDeque::new(),
                outbox_bytes: 0,
                outbound: Reservation::new(outbound, EVENT_COST)?,
                sent: 0,
                close: None,
                closing: false,
                left: false,
                ended: false,
            }),
            wake: Arc::clone(wake),
        }))
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    // ----- The page's side -----

    /// The next event, and true if the connection may read again.
    pub(super) fn next_event(&self) -> (Option<SocketEvent>, bool) {
        let mut state = self.state();
        let event = state.inbox.pop_front();
        if let Some(event) = &event {
            state.inbox_bytes -= cost(event);
            state.count_inbound();
        }
        let resumes = state.paused && state.inbox_bytes <= INBOX_LOW;
        if resumes {
            state.paused = false;
        }
        (event, resumes)
    }

    pub(super) fn has_events(&self) -> bool {
        !self.state().inbox.is_empty()
    }

    pub(super) fn take_sent(&self) -> usize {
        std::mem::take(&mut self.state().sent)
    }

    pub(super) fn send(&self, message: SocketMessage) -> bool {
        let mut state = self.state();
        if state.ended {
            return true;
        }
        let bytes = state.outbox_bytes + message.len() + EVENT_COST;
        if !state.outbound.set_response(bytes) {
            return false;
        }
        state.outbox_bytes = bytes;
        state.outbox.push_back(message);
        true
    }

    pub(super) fn close(&self, frame: CloseReason) {
        let mut state = self.state();
        if !state.closing && state.close.is_none() {
            state.close = Some(frame);
        }
    }

    /// The page hears nothing from now on: its events go, what it sent goes
    /// out, then a close frame with `code`.
    pub(super) fn leave(&self, code: Option<u16>) {
        let mut state = self.state();
        if std::mem::replace(&mut state.left, true) {
            return;
        }
        if !state.closing && state.close.is_none() {
            state.close = Some(code.map(|code| (code, String::new())));
        }
        state.paused = false;
        state.drop_events();
    }

    // ----- The connection's side -----

    pub(super) fn has_left(&self) -> bool {
        self.state().left
    }

    /// True if the page asked to close the socket (a socket that connects
    /// then fails).
    pub(super) fn wants_close(&self) -> bool {
        self.state().close.is_some()
    }

    /// Gives `event` to the page. False if it does not fit in the page's
    /// memory for sockets.
    pub(super) fn push(&self, event: SocketEvent) -> bool {
        {
            let mut state = self.state();
            if state.left || state.ended {
                return true;
            }
            state.arriving = 0;
            state.inbox_bytes += cost(&event);
            if !state.count_inbound() {
                state.inbox_bytes -= cost(&event);
                return false;
            }
            state.inbox.push_back(event);
        }
        self.wake.signal();
        true
    }

    /// Counts the `bytes` of a message that is not complete yet; false if
    /// they do not fit.
    pub(super) fn count_arriving(&self, bytes: usize) -> bool {
        let mut state = self.state();
        state.arriving = bytes;
        state.left || state.count_inbound()
    }

    /// True if the page has to take events before the connection reads on;
    /// [`Shared::next_event`] then says when.
    pub(super) fn pauses(&self) -> bool {
        let mut state = self.state();
        if state.inbox_bytes >= INBOX_HIGH && !state.left {
            state.paused = true;
        }
        state.paused
    }

    /// The next message, or the wish to close when no message waits.
    pub(super) fn next_outgoing(&self) -> Option<Outgoing> {
        let mut state = self.state();
        if state.closing {
            return None;
        }
        if let Some(message) = state.outbox.pop_front() {
            return Some(Outgoing::Message(message));
        }
        let close = state.close.take()?;
        state.closing = true;
        Some(Outgoing::Close(close))
    }

    /// A message of `bytes` bytes went to the network.
    pub(super) fn sent(&self, bytes: usize) {
        {
            let mut state = self.state();
            state.outbox_bytes = state.outbox_bytes.saturating_sub(bytes + EVENT_COST);
            state.sent += bytes;
            let left = state.outbox_bytes;
            // Less than before always fits.
            let _ = state.outbound.set_response(left);
        }
        self.wake.signal();
    }

    /// The connection ended: the last event.
    pub(super) fn end(&self, end: SocketEnd) {
        {
            let mut state = self.state();
            if std::mem::replace(&mut state.ended, true) {
                return;
            }
            state.arriving = 0;
            state.outbox.clear();
            state.outbox_bytes = 0;
            let _ = state.outbound.set_response(0);
            if state.left {
                return;
            }
            let event = SocketEvent::End(end);
            state.inbox_bytes += cost(&event);
            state.inbox.push_back(event);
            // The reservation has a place for the last event from the start.
            let _ = state.count_inbound();
        }
        self.wake.signal();
    }
}

impl State {
    fn count_inbound(&self) -> bool {
        self.inbound.set_response(self.inbox_bytes + self.arriving)
    }

    fn drop_events(&mut self) {
        self.inbox.clear();
        self.inbox_bytes = 0;
        self.arriving = 0;
        self.count_inbound();
    }
}

/// What an event counts.
fn cost(event: &SocketEvent) -> usize {
    EVENT_COST
        + match event {
            SocketEvent::Message(message) => message.len(),
            SocketEvent::Open { protocol } => protocol.len(),
            SocketEvent::Closing => 0,
            SocketEvent::End(end) => end.reason.len(),
        }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shared(inbound: usize, outbound: usize) -> Arc<Shared> {
        let wake = BodyWake::new(Arc::new(|| {}));
        Shared::new(&wake, &ByteBudget::new(inbound), &ByteBudget::new(outbound)).unwrap()
    }

    fn message(bytes: usize) -> SocketEvent {
        SocketEvent::Message(SocketMessage::Binary(vec![0; bytes]))
    }

    #[test]
    fn a_full_inbox_pauses_until_half_of_it_is_taken() {
        let shared = shared(usize::MAX, 1000);
        for _ in 0..3 {
            assert!(shared.push(message(1 << 20)));
            assert!(!shared.pauses());
        }
        assert!(shared.push(message(1 << 20)));
        assert!(shared.pauses());
        assert!(!shared.next_event().1);
        assert!(shared.pauses(), "it stays until the low mark");
        assert!(!shared.next_event().1);
        assert!(shared.next_event().1);
        assert!(!shared.pauses());
    }

    #[test]
    fn what_does_not_fit_in_the_budgets_is_refused() {
        let shared = shared(1000, 1000);
        assert!(shared.count_arriving(900));
        assert!(!shared.count_arriving(1000));
        assert!(shared.push(message(800)));
        assert!(!shared.push(message(100)));
        assert!(shared.send(SocketMessage::Text("x".repeat(800))));
        assert!(!shared.send(SocketMessage::Text("x".repeat(200))));
        assert!(matches!(shared.next_outgoing(), Some(Outgoing::Message(_))));
        assert!(!shared.send(SocketMessage::Text("x".repeat(200))));
        shared.sent(800);
        assert_eq!(shared.take_sent(), 800);
        assert!(shared.send(SocketMessage::Text("x".repeat(200))));
    }

    #[test]
    fn a_close_waits_for_the_messages_and_comes_once() {
        let shared = shared(1000, 1000);
        assert!(shared.send(SocketMessage::Text("a".to_owned())));
        shared.close(Some((3000, "r".to_owned())));
        shared.close(None);
        assert!(matches!(shared.next_outgoing(), Some(Outgoing::Message(_))));
        assert_eq!(
            shared.next_outgoing(),
            Some(Outgoing::Close(Some((3000, "r".to_owned()))))
        );
        shared.leave(Some(1001));
        assert_eq!(shared.next_outgoing(), None);
    }

    #[test]
    fn a_page_that_left_hears_nothing() {
        let shared = shared(1000, 1000);
        assert!(shared.push(message(500)));
        shared.leave(None);
        assert!(!shared.has_events());
        assert!(shared.push(message(5000)));
        shared.end(SocketEnd::failure());
        assert!(!shared.has_events());
    }
}
