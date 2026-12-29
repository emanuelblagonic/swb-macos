//! Remote control of swb: a JSON protocol over WebSocket (see
//! `docs/automation.md` and `docs/adr/0008-automation-protocol.md`).
//!
//! - [`Automation`]: the server side. It listens on 127.0.0.1, receives
//!   requests on its own threads, and executes them on the page thread
//!   when the host calls [`Automation::process`].
//! - [`PageRequests`]: the requests of a page that runs on another thread than
//!   the host ([`Automation::receive`]).
//! - [`HeadlessBrowser`]: a page without a window, driven only by the
//!   server (`swb --headless --remote-port PORT`).
//! - [`Client`]: a blocking client, for tests and tools.

mod client;
mod headless;
mod init_script;
mod methods;
mod protocol;
mod server;
mod steps;

use std::io;
use std::sync::Arc;
use std::sync::mpsc::{self, Receiver, Sender};
use std::time::{Duration, Instant};

use serde_json::{Value, json};
use swb_engine::Page;

pub use client::{Client, ClientError};
pub use headless::HeadlessBrowser;
pub use init_script::{InitScriptFetcher, insert_init_script};
pub use protocol::{Request, Response, RpcError};
pub use steps::{answer_line, resolve_frame, run_steps, run_steps_recording, run_steps_within};

use methods::{Condition, Outcome};
use server::{Command, Listener, Reply};

/// How long [`Automation::finish_close`] waits for the reply to be written.
const CLOSE_REPLY_TIMEOUT: Duration = Duration::from_secs(1);

/// A request that waits until its condition holds or its time runs out.
struct Waiter {
    id: Value,
    reply: Sender<Reply>,
    condition: Condition,
    deadline: Instant,
}

/// A request for a page, which [`PageRequests`] executes on the thread of the page.
pub struct PageRequest(Command);

impl std::fmt::Debug for PageRequest {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_tuple("PageRequest")
            .field(&self.0.request.method)
            .finish()
    }
}

/// The requests of one page, on its thread: executes them, and keeps those that wait
/// for something. The answers go to the clients with [`PageRequests::send_answers`], so
/// that the host can show the result first.
#[derive(Default)]
pub struct PageRequests {
    waiters: Vec<Waiter>,
    answers: Vec<(Sender<Reply>, Response)>,
}

impl PageRequests {
    /// Executes `request`: it is answered now, or waits
    /// ([`PageRequests::answer_waiters`]).
    pub fn execute(&mut self, page: &mut Page, request: PageRequest) {
        let Command { request, reply } = request.0;
        let result = match methods::execute(page, &request.method, request.params) {
            Outcome::Done(result) => result,
            Outcome::Wait(condition, deadline) => {
                self.waiters.push(Waiter {
                    id: request.id,
                    reply,
                    condition,
                    deadline,
                });
                return;
            }
            // The host ends the browser ([`Automation::receive`]).
            Outcome::Close => Err(RpcError::failed("not a method of a page")),
        };
        self.answers
            .push((reply, Response::new(request.id, result)));
    }

    /// Answers the waiting requests whose condition holds or whose time ran out.
    pub fn answer_waiters(&mut self, page: &mut Page) {
        if self.waiters.is_empty() {
            return;
        }
        let now = Instant::now();
        let answers = &mut self.answers;
        self.waiters.retain(|w| {
            let Some(result) = w.condition.answer(page, now >= w.deadline) else {
                return true;
            };
            answers.push((w.reply.clone(), Response::new(w.id.clone(), result)));
            false
        });
    }

    /// Sends the answers since the last call.
    pub fn send_answers(&mut self) {
        for (reply, response) in self.answers.drain(..) {
            // The client may be gone; then nobody needs the answer.
            let _ = reply.send(Reply::new(response));
        }
    }

    /// The page ends: the requests that still wait fail.
    pub fn end(&mut self) {
        for w in self.waiters.drain(..) {
            let error = Err(RpcError::failed("the page is gone"));
            self.answers.push((w.reply, Response::new(w.id, error)));
        }
        self.send_answers();
    }

    /// When the next waiting request times out, if any waits.
    pub fn next_deadline(&self) -> Option<Instant> {
        self.waiters.iter().map(|w| w.deadline).min()
    }
}

/// A request for the browser's window (a method `window.*`), which the host
/// executes and answers.
#[derive(Debug)]
pub struct WindowRequest {
    /// The method, without `window.`.
    pub method: String,
    /// The parameters.
    pub params: Value,
    id: Value,
    reply: Sender<Reply>,
}

impl WindowRequest {
    /// Sends the result to the client.
    pub fn answer(self, result: Result<Value, RpcError>) {
        // The client may be gone; then nobody needs the answer.
        let _ = self.reply.send(Reply::new(Response::new(self.id, result)));
    }
}

/// The automation server, as seen from the host.
pub struct Automation {
    /// The requests for the window; `None` if the host has no window.
    window: Option<Vec<WindowRequest>>,
    listener: Listener,
    /// The requests of the page of [`Automation::process`].
    pages: PageRequests,
    /// True after a client sent `browser.close`.
    close_requested: bool,
    /// After `browser.close`: reports when the reply was written.
    close_written: Option<Receiver<()>>,
}

impl Automation {
    /// Starts the server on 127.0.0.1:`port` (0 picks a free port). `wake`
    /// is called from a server thread when a request arrives; the host
    /// then calls [`Automation::process`] on the page thread.
    pub fn start(port: u16, wake: Arc<dyn Fn() + Send + Sync>) -> io::Result<Self> {
        Ok(Automation {
            window: None,
            listener: server::listen(port, wake)?,
            pages: PageRequests::default(),
            close_requested: false,
            close_written: None,
        })
    }

    /// From now on the methods `window.*` wait in
    /// [`Automation::take_window_requests`] for the host.
    pub fn serve_window(&mut self) {
        self.window.get_or_insert_default();
    }

    /// The requests for the window that arrived.
    pub fn take_window_requests(&mut self) -> Vec<WindowRequest> {
        self.window.as_mut().map(std::mem::take).unwrap_or_default()
    }

    /// The port the server listens on.
    pub fn port(&self) -> u16 {
        self.listener.port
    }

    /// Executes the requests that arrived, and answers the waiting
    /// requests whose condition holds or whose time ran out. Call it when
    /// woken, after network progress, and at [`Automation::next_deadline`].
    /// Returns true if a request was executed (the page may need a
    /// repaint).
    pub fn process(&mut self, page: &mut Page) -> bool {
        let mut executed = false;
        while let Some(received) = self.next_request() {
            executed = true;
            if let Some(request) = received {
                self.pages.execute(page, request);
                self.pages.send_answers();
            }
        }
        self.pages.answer_waiters(page);
        self.pages.send_answers();
        executed
    }

    /// Takes the requests that arrived for a page that runs on another thread:
    /// [`PageRequests`] executes them there. The others are for the host, as after
    /// [`Automation::process`].
    pub fn receive(&mut self) -> Vec<PageRequest> {
        std::iter::from_fn(|| self.next_request())
            .flatten()
            .collect()
    }

    /// The next request that arrived, if any: `Some(None)` for one that is not for a
    /// page.
    #[allow(
        clippy::option_option,
        reason = "nothing arrived, or nothing for a page"
    )]
    fn next_request(&mut self) -> Option<Option<PageRequest>> {
        let Command { request, reply } = self.listener.commands.try_recv().ok()?;
        log::debug!("automation: {} {}", request.method, request.params);
        if let Some(window) = &mut self.window
            && let Some(method) = request.method.strip_prefix("window.")
        {
            window.push(WindowRequest {
                method: method.to_owned(),
                params: request.params,
                id: request.id,
                reply,
            });
            return Some(None);
        }
        if request.method == "browser.close" {
            let (written, close_written) = mpsc::channel();
            let _ = reply.send(Reply {
                response: Response::new(request.id, Ok(json!({}))),
                written: Some(written),
            });
            self.close_requested = true;
            self.close_written = Some(close_written);
            return Some(None);
        }
        Some(Some(PageRequest(Command { request, reply })))
    }

    /// When the next request of [`Automation::process`] that waits times out, if any
    /// does.
    pub fn next_deadline(&self) -> Option<Instant> {
        self.pages.next_deadline()
    }

    /// True after a client sent `browser.close`.
    pub fn close_requested(&self) -> bool {
        self.close_requested
    }

    /// After `browser.close`: waits until the reply is written (at most one
    /// second), so that the client gets it before the process exits.
    pub fn finish_close(&mut self) {
        if let Some(written) = self.close_written.take() {
            let _ = written.recv_timeout(CLOSE_REPLY_TIMEOUT);
        }
    }
}

/// The element box dump of a page (format: `docs/testing.md`, "Box
/// dump"): every element in tree order with the union of its border boxes
/// in document coordinates, rounded to 2 decimals, or null if it has no
/// box. `url` is the URL to record. The page must be laid out.
pub fn box_dump(page: &Page, url: &str) -> Value {
    let round = |v: f32| (f64::from(v) * 100.0).round() / 100.0;
    let elements: Vec<Value> = swb_engine::element_boxes(page)
        .into_iter()
        .map(|b| {
            let rect = b
                .rect
                .map(|r| json!([round(r.x), round(r.y), round(r.width), round(r.height)]));
            json!({ "tag": b.tag, "rect": rect, "parent": b.parent })
        })
        .collect();
    let viewport = page.viewport();
    json!({
        "url": url,
        "viewport": [viewport.width, viewport.height],
        "elements": elements,
    })
}
