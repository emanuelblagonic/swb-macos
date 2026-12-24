//! The GPU host of the pages (ADR 0060 section 1, "How many"; M23 step
//! 5a4a), with the Cargo feature `webgl`.
//!
//! The browser makes one [`WebGlHost`] per process (the `swb` binary makes
//! it at its first page) and gives it to every page
//! ([`crate::Page::set_webgl_host`]), as it gives the fetcher. The host does
//! not start the GPU process: the first `getContext('webgl2')` of any page
//! does. Each document of the top-level frame gets a new channel of its own
//! (`swb_gpu_ipc::Channel`), which all the script runtimes of the page share;
//! a new document starts with no blame (ADR 0060 section 5). A page without
//! a host has no WebGL. Tests make their own host
//! (`swb_gpu_ipc::GpuHost::for_tests`).
//!
//! A worker of the page that uses WebGL (ADR 0183 section 3) has a channel
//! of its own, on its own thread ([`WorkerWebGl`]): it never waits for the
//! page's thread, and the page never for it. The channel shares the blame
//! of the page (`swb_gpu_ipc::PageAccount`); the worker's loop polls it
//! between its tasks (`workers/thread.rs`).
//!
//! The present of ADR 0060 section 4 is in the canvas bitmaps
//! (`swb_canvas::FrameSource`, `document/canvases.rs`); the losses come
//! between tasks: the page's turn polls the channel once and gives the
//! events to every runtime of the page (`ScriptRuntime::webgl_events`).

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

use swb_gpu_ipc::{Channel, Event, GpuHost, PageAccount};
use swb_web::{GpuSink, HostBudget, ScriptRuntime};

/// A GPU host and what all its pages share (the memory and context
/// counts, ADR 0060 section 6). Cheap to clone: the clones share the host.
#[derive(Clone, Debug)]
pub struct WebGlHost {
    gpu: GpuHost,
    budget: Arc<HostBudget>,
}

impl WebGlHost {
    /// The pages' host of `gpu`.
    pub fn new(gpu: GpuHost) -> WebGlHost {
        WebGlHost {
            gpu,
            budget: Arc::default(),
        }
    }

    /// The GPU host.
    pub fn gpu(&self) -> &GpuHost {
        &self.gpu
    }

    /// The bytes and contexts that the pages of the host hold.
    pub fn budget(&self) -> &HostBudget {
        &self.budget
    }
}

/// The WebGL state of a page: its host and the channel of its current
/// top-level document.
#[derive(Default)]
pub(crate) struct PageWebGl {
    host: Option<WebGlHost>,
    channel: Option<Rc<RefCell<Channel>>>,
}

impl PageWebGl {
    /// Sets the host; the next document gets a channel of it.
    pub(crate) fn set_host(&mut self, host: Option<WebGlHost>) {
        self.host = host;
        self.channel = None;
    }

    /// A new top-level document: a new channel (the blame of the page
    /// starts at 0), given to its runtime.
    pub(crate) fn new_document(&mut self, runtime: &mut ScriptRuntime) {
        self.channel = self
            .host
            .as_ref()
            .map(|host| Rc::new(RefCell::new(Channel::new(&host.gpu))));
        self.give(runtime);
    }

    /// What the channel's GPU process reported since the last call
    /// (without waiting); nothing without a channel.
    pub(crate) fn poll(&self) -> Vec<Event> {
        self.channel
            .as_ref()
            .and_then(|channel| channel.try_borrow_mut().ok().map(|mut c| c.poll()))
            .unwrap_or_default()
    }

    /// When the channel's earliest outstanding reply is due: the event loop
    /// wakes then to find a passed deadline (ADR 0060 section 5).
    pub(crate) fn next_due(&self) -> Option<std::time::Instant> {
        self.channel.as_ref()?.try_borrow().ok()?.next_due()
    }

    /// Gives `runtime` (of the current document's page) the channel.
    pub(crate) fn give(&self, runtime: &mut ScriptRuntime) {
        if let (Some(host), Some(channel)) = (&self.host, &self.channel) {
            let sink: Rc<RefCell<dyn GpuSink>> = channel.clone();
            runtime.set_webgl_sink(sink, Arc::clone(&host.budget));
        }
    }

    /// What the workers of the current document need for WebGL; `None`
    /// for a page without WebGL.
    pub(crate) fn for_workers(&self) -> Option<WorkerWebGl> {
        let (host, channel) = (self.host.as_ref()?, self.channel.as_ref()?);
        Some(WorkerWebGl {
            host: host.clone(),
            account: channel.try_borrow().ok()?.account(),
        })
    }
}

/// The WebGL of the workers of a page (ADR 0183 section 3): the page's host
/// and the account of its current top-level document, which the channels
/// of the workers share (the blame of ADR 0060 section 5 and the number of
/// channels).
#[derive(Clone, Debug)]
pub(crate) struct WorkerWebGl {
    host: WebGlHost,
    account: PageAccount,
}

impl WorkerWebGl {
    /// Gives `runtime`, the runtime of a worker, a channel of its own. The
    /// channel connects at the first `getContext` of the worker. The
    /// worker's loop keeps the result for its polls.
    pub(crate) fn give(&self, runtime: &mut ScriptRuntime) -> WorkerChannel {
        let channel = Channel::of_page(&self.host.gpu, &self.account);
        let channel = Rc::new(RefCell::new(channel));
        let sink: Rc<RefCell<dyn GpuSink>> = channel.clone();
        runtime.set_webgl_sink(sink, Arc::clone(&self.host.budget));
        WorkerChannel(channel)
    }
}

/// The GPU channel of a worker, for its loop.
pub(crate) struct WorkerChannel(Rc<RefCell<Channel>>);

impl WorkerChannel {
    /// When the channel's earliest outstanding reply is due (see
    /// [`PageWebGl::next_due`]).
    pub(crate) fn next_due(&self) -> Option<std::time::Instant> {
        self.0.try_borrow().ok()?.next_due()
    }
}
