//! A lost connection is not a clean end (M16 step 3b1).
//!
//! `ureq` 3.4.2 reads a response body that has no length (the end is the
//! close of the connection) until the transport fails, and takes the errors
//! `ConnectionReset`, `ConnectionAborted` and `UnexpectedEof` for the clean
//! end of the body (`BodyHandler::do_read`). A TCP reset and a TLS stream
//! that was cut without `close_notify` (rustls reports `UnexpectedEof`)
//! then look like the orderly end of a live stream: the media element would
//! fire `ended` where Chromium waits (works item 4 of M16).
//!
//! [`LostConnectionConnector`] ends the connector chain of the agents of
//! streams ([`super::http`] `fetch_stream`). The agents of pages have it too, but it
//! acts there only for the reader of a file to save ([`ReportsLost`]): a page keeps
//! what `ureq` does. Its
//! transport passes everything through, except one error: a read that
//! fails with one of those three kinds *after the first byte of the
//! response arrived* (the head or the body) gets a new kind, [`io::ErrorKind::Other`],
//! with the source [`LostConnection`]. `ureq` does not take that for a clean
//! end, so the body reader returns an error, which the media byte source
//! treats as a lost connection (a wait, ADR 0047 notes of step 2c).
//!
//! What stays as it was:
//!
//! - An error before the first byte of the response (a pooled connection
//!   that the server closed) keeps its kind: [`super::http`] retries it.
//! - An orderly close (`read` returns 0; for TLS a `close_notify`) is not
//!   an error, so it is the end of the body, as before.
//! - A page or other load that reads a body to the end ([`super::http`]
//!   `fetch`) does not use that reader: nothing changes for it. A
//!   body without a length, and a chunked body that a reset ended after its
//!   last chunk, are complete, as `ureq` takes them (also when empty). A
//!   body with a length that the connection cut short is an error.
//! - The proxy and TLS connectors come first in the chain, so the TLS error
//!   of a stream cut without `close_notify` reaches this transport.

use std::cell::Cell;
use std::fmt;
use std::io::{self, Read};

use ureq::unversioned::transport::{Buffers, ConnectionDetails, Connector, NextTimeout, Transport};

/// The source of the `io::Error` that [`LostConnectionConnector`] makes.
#[derive(Debug)]
pub(crate) struct LostConnection {
    /// What the transport reported.
    kind: io::ErrorKind,
}

impl fmt::Display for LostConnection {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "the connection was lost after the response began ({})",
            self.kind
        )
    }
}

impl std::error::Error for LostConnection {}

/// True when `error` is the error that [`LostConnectionConnector`] makes.
pub(crate) fn is_lost_connection(error: &io::Error) -> bool {
    matches!(error.get_ref(), Some(inner) if inner.is::<LostConnection>())
}

/// The errors that `ureq` takes for the end of a body without a length.
fn ends_body(kind: io::ErrorKind) -> bool {
    matches!(
        kind,
        io::ErrorKind::UnexpectedEof
            | io::ErrorKind::ConnectionAborted
            | io::ErrorKind::ConnectionReset
    )
}

thread_local! {
    /// The thread reads a body through [`ReportsLost`].
    static REPORTS: Cell<bool> = const { Cell::new(false) };
}

thread_local! {
    /// The body that this thread reads is not known to be whole ([`watch`]).
    static DAMAGED: Cell<bool> = const { Cell::new(false) };
}

/// Notes that the body that this thread reads may be only a part: a page shows
/// what there is, but the HTTP cache must not store it.
pub(super) fn note_damage() {
    DAMAGED.set(true);
}

/// Runs `read`, which reads a body or a part of it on this thread; its result,
/// and false if [`note_damage`] was called meanwhile.
pub(super) fn watch<T>(read: impl FnOnce() -> T) -> (T, bool) {
    DAMAGED.set(false);
    let result = read();
    (result, !DAMAGED.get())
}

/// The body of a file from the agents of pages. Their transport reports a lost
/// connection only to this reader, so that a cut file is not taken for a whole one,
/// and a document is read as before.
pub(crate) struct ReportsLost(pub(crate) Box<dyn Read + Send>);

impl Read for ReportsLost {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let before = REPORTS.replace(true);
        let result = self.0.read(buf);
        REPORTS.set(before);
        result
    }
}

/// Wraps the transport that the rest of the chain made.
#[derive(Debug)]
pub(crate) struct LostConnectionConnector {
    /// Reports to every reader (the agents of streams), not only to [`ReportsLost`].
    pub(crate) always: bool,
}

impl Connector<Box<dyn Transport>> for LostConnectionConnector {
    type Out = Marking;

    fn connect(
        &self,
        _details: &ConnectionDetails<'_>,
        chained: Option<Box<dyn Transport>>,
    ) -> Result<Option<Marking>, ureq::Error> {
        Ok(chained.map(|inner| Marking {
            inner,
            got_input: false,
            always: self.always,
        }))
    }
}

/// The transport of [`LostConnectionConnector`].
#[derive(Debug)]
pub(crate) struct Marking {
    inner: Box<dyn Transport>,
    /// Input arrived since the last request was sent on this connection.
    got_input: bool,
    /// See [`LostConnectionConnector::always`].
    always: bool,
}

impl Transport for Marking {
    fn buffers(&mut self) -> &mut dyn Buffers {
        self.inner.buffers()
    }

    fn transmit_output(&mut self, amount: usize, timeout: NextTimeout) -> Result<(), ureq::Error> {
        // A new request on a pooled connection: its response has not begun.
        self.got_input = false;
        self.inner.transmit_output(amount, timeout)
    }

    fn await_input(&mut self, timeout: NextTimeout) -> Result<bool, ureq::Error> {
        match self.inner.await_input(timeout) {
            Ok(progress) => {
                self.got_input |= progress;
                Ok(progress)
            }
            Err(ureq::Error::Io(error))
                if self.got_input && ends_body(error.kind()) && (self.always || REPORTS.get()) =>
            {
                Err(ureq::Error::Io(io::Error::other(LostConnection {
                    kind: error.kind(),
                })))
            }
            Err(error) => {
                if self.got_input
                    && matches!(&error, ureq::Error::Io(error) if ends_body(error.kind()))
                {
                    note_damage();
                }
                Err(error)
            }
        }
    }

    fn is_open(&mut self) -> bool {
        self.inner.is_open()
    }

    fn is_tls(&self) -> bool {
        self.inner.is_tls()
    }
}

#[cfg(test)]
mod tests {
    use ureq::unversioned::transport::LazyBuffers;
    use url::Url;

    use super::*;
    use crate::fetch::Fetcher;
    use crate::network::NetworkFetcher;
    use crate::network::test_util::{read_request_head, timeout};
    use crate::request::{Destination, Request};
    use crate::test_server::{Route, TestServer, pattern};

    /// A transport that answers `await_input` from a script (what the TCP
    /// transport and the TLS transport return: a reset is
    /// `ConnectionReset`, rustls reports a stream cut without `close_notify`
    /// as `UnexpectedEof`).
    #[derive(Debug)]
    struct Scripted {
        buffers: LazyBuffers,
        script: std::collections::VecDeque<Result<bool, io::ErrorKind>>,
    }

    impl Transport for Scripted {
        fn buffers(&mut self) -> &mut dyn Buffers {
            &mut self.buffers
        }

        fn transmit_output(&mut self, _: usize, _: NextTimeout) -> Result<(), ureq::Error> {
            Ok(())
        }

        fn await_input(&mut self, _: NextTimeout) -> Result<bool, ureq::Error> {
            match self.script.pop_front() {
                Some(Ok(progress)) => Ok(progress),
                Some(Err(kind)) => Err(ureq::Error::Io(io::Error::from(kind))),
                None => Ok(false),
            }
        }

        fn is_open(&mut self) -> bool {
            true
        }
    }

    fn marking(script: Vec<Result<bool, io::ErrorKind>>) -> Marking {
        Marking {
            inner: Box::new(Scripted {
                buffers: LazyBuffers::new(1024, 1024),
                script: script.into(),
            }),
            got_input: false,
            always: true,
        }
    }

    fn lost(result: Result<bool, ureq::Error>) -> bool {
        matches!(result, Err(ureq::Error::Io(error)) if is_lost_connection(&error))
    }

    /// The transport marks only a read error of the three kinds that comes
    /// after input, and a new request starts again.
    #[test]
    fn the_transport_marks_a_lost_connection_after_the_response_began() {
        use io::ErrorKind::{ConnectionAborted, ConnectionReset, TimedOut, UnexpectedEof};
        for kind in [UnexpectedEof, ConnectionReset, ConnectionAborted] {
            // Before any input (a stale pooled connection): unchanged.
            let mut t = marking(vec![Err(kind)]);
            let result = t.await_input(timeout());
            assert!(
                matches!(&result, Err(ureq::Error::Io(e)) if e.kind() == kind),
                "{kind:?}: {result:?}"
            );
            // After input (TCP reset, TLS cut without `close_notify`).
            let mut t = marking(vec![Ok(true), Err(kind)]);
            assert!(t.await_input(timeout()).is_ok());
            assert!(lost(t.await_input(timeout())), "{kind:?}");
            // The agents of pages: only to a reader of a file.
            for (reports, expected) in [(false, false), (true, true)] {
                let mut t = marking(vec![Ok(true), Err(kind)]);
                t.always = false;
                assert!(t.await_input(timeout()).is_ok());
                REPORTS.set(reports);
                assert_eq!(lost(t.await_input(timeout())), expected, "{kind:?}");
                REPORTS.set(false);
            }
        }
        // An orderly close (no progress, no error) and other errors pass.
        let mut t = marking(vec![Ok(true), Ok(false), Err(TimedOut)]);
        assert!(t.await_input(timeout()).is_ok());
        assert!(matches!(t.await_input(timeout()), Ok(false)));
        assert!(matches!(
            t.await_input(timeout()),
            Err(ureq::Error::Io(e)) if e.kind() == TimedOut
        ));
        // A new request on the connection: the response has not begun.
        let mut t = marking(vec![Ok(true), Err(ConnectionReset)]);
        assert!(t.await_input(timeout()).is_ok());
        t.transmit_output(0, timeout()).unwrap();
        assert!(!lost(t.await_input(timeout())));
    }

    fn get(url: Url) -> Request {
        Request::get(url, Destination::Audio)
    }

    /// Reads a streamed body until it ends or fails.
    fn read_stream(body: &mut dyn Read) -> (Vec<u8>, Option<io::Error>) {
        let mut data = Vec::new();
        let mut buf = vec![0; 8192];
        loop {
            match body.read(&mut buf) {
                Ok(0) => return (data, None),
                Ok(n) => data.extend_from_slice(&buf[..n]),
                Err(error) => return (data, Some(error)),
            }
        }
    }

    /// A body without a length that ends with a TCP reset is an error of the
    /// stream (`lost.rs`), not its end; the same body that ends with an
    /// orderly close is the end.
    #[test]
    fn a_reset_ends_a_streamed_body_without_a_length_with_an_error() {
        let server = TestServer::start(vec![
            (
                "/reset",
                Route::bytes(pattern(100_000))
                    .without_ranges()
                    .without_length()
                    .resetting(),
            ),
            (
                "/close",
                Route::bytes(pattern(100_000))
                    .without_ranges()
                    .without_length(),
            ),
        ]);
        let fetcher = NetworkFetcher::without_proxy();
        let mut reset = fetcher.fetch_stream(&get(server.url("/reset"))).unwrap();
        let (data, error) = read_stream(&mut reset.body);
        let error = error.expect("a reset is not the end of the body");
        assert!(is_lost_connection(&error), "{error:?}");
        assert!(data.len() <= 100_000 && data == pattern(data.len()));
        let mut close = fetcher.fetch_stream(&get(server.url("/close"))).unwrap();
        let (data, error) = read_stream(&mut close.body);
        assert!(error.is_none(), "{error:?}");
        assert_eq!(data, pattern(100_000));
    }

    /// A page (a body that is read to the end) keeps what `ureq` did: the
    /// bytes that arrived are the body of a response without a length, also
    /// after a reset.
    #[test]
    fn a_page_without_a_length_that_a_reset_ended_is_the_bytes_received() {
        let server = TestServer::start(vec![(
            "/page",
            Route::bytes(pattern(50_000))
                .without_ranges()
                .without_length()
                .resetting(),
        )]);
        let fetcher = NetworkFetcher::without_proxy();
        let response = fetcher.fetch(&get(server.url("/page"))).unwrap();
        assert_eq!(response.status, 200);
        assert_ne!(response.body.len(), 0);
        assert_eq!(response.body, pattern(response.body.len()));
    }

    /// Serves `response` (raw bytes: head and body) to one connection, then
    /// ends it with a TCP reset. Returns the URL of the server.
    fn reset_after(response: &'static [u8]) -> Url {
        use std::io::Write as _;
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = Url::parse(&format!("http://{}/", listener.local_addr().unwrap())).unwrap();
        std::thread::spawn(move || {
            let Ok((mut stream, _)) = listener.accept() else {
                return;
            };
            read_request_head(&mut stream);
            let _ = stream.write_all(response);
            // The client reads what was sent before the reset.
            std::thread::sleep(std::time::Duration::from_millis(150));
            let _ =
                rustix::net::sockopt::set_socket_linger(&stream, Some(std::time::Duration::ZERO));
        });
        url
    }

    /// A page keeps what `ureq` did also for the two empty bodies that a
    /// reset ended: a body without a length, and a chunked body that is
    /// complete up to its last chunk (the page is empty, not an error). The
    /// marked error is for streams only (M16 step 3b1 fix).
    #[test]
    fn an_empty_page_that_a_reset_ended_is_empty_not_an_error() {
        let fetcher = NetworkFetcher::without_proxy();
        for (what, response) in [
            (
                "without a length",
                &b"HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nConnection: close\r\n\r\n"[..],
            ),
            (
                "chunked, after the last chunk",
                &b"HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nTransfer-Encoding: chunked\r\n\r\n0\r\n"[..],
            ),
        ] {
            let request = Request::get(reset_after(response), Destination::Document);
            let response = fetcher.fetch(&request).unwrap_or_else(|e| panic!("{what}: {e}"));
            assert_eq!(response.status, 200, "{what}");
            assert!(response.body.is_empty(), "{what}");
        }
    }

    /// A body with a length that a reset cut short is an error of the
    /// stream, as it was before (`ureq` reported "peer disconnected"). (A
    /// reset may drop bytes that the client had not read: the test counts
    /// only that none is wrong.)
    #[test]
    fn a_body_with_a_length_that_a_reset_cut_short_is_an_error_for_a_stream() {
        let server = TestServer::start(vec![(
            "/cut",
            Route::bytes(pattern(200_000))
                .without_ranges()
                .closing_after(50_000, 1)
                .resetting(),
        )]);
        let fetcher = NetworkFetcher::without_proxy();
        let mut cut = fetcher.fetch_stream(&get(server.url("/cut"))).unwrap();
        let (data, error) = read_stream(&mut cut.body);
        assert!(error.is_some() && data.len() <= 50_000);
    }
}
