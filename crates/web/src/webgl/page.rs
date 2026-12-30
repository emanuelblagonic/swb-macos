//! What the contexts of one page share (ADR 0060 sections 3 and 6): the
//! sink, the memory budgets of the page and of the `GpuHost`, the live
//! contexts in the order of their creation (at most 16 per page), and the
//! work that waits for the end of the task (the flush, the destruction of
//! dropped contexts, the `webglcontextlost` events), and what the GPU
//! process reported between tasks (ADR 0060 sections 3 and 5: losses,
//! driver errors, rejected programs).

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, VecDeque};
use std::rc::{Rc, Weak};
use std::sync::Arc;

use swb_canvas::Canvas;
use swb_dom::NodeId;
use swb_gpu_ipc::{ErrorCode, Event, QueryResult};
use swb_js::{Gc, Object};

use super::sink::{GpuSink, HostBudget};
use crate::state::DocKey;

/// The bytes that the contexts of a page may hold in the driver and in the
/// browser's shadow copies (ADR 0060 section 6).
pub(crate) const PAGE_LIMIT: u64 = 1 << 30;
/// The bytes that the contexts of all pages of a `GpuHost` may hold in the
/// driver.
pub(crate) const HOST_LIMIT: u64 = 2 << 30;
/// The live contexts of a page (Chromium, measured: probe case
/// `context-count`).
pub(crate) const PAGE_CONTEXTS: usize = 16;
/// The live contexts of a worker (Chromium 159, measured: probe case
/// `offscreen-worker-webgl`).
pub(crate) const WORKER_CONTEXTS: usize = 4;
/// The live contexts of a `GpuHost`.
pub(crate) const HOST_CONTEXTS: u32 = 32;
/// The bytes of shader sources, the checker's emitted text and reflection
/// that the contexts of a page keep (ADR 0060 section 6).
pub(crate) const RETAINED_LIMIT: u64 = 64 << 20;

/// The canvas of a context (ADR 0183 section 2).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Owner {
    /// A canvas element.
    Element(NodeId),
    /// An `OffscreenCanvas`: its number in the page's table
    /// ([`PageGl::offscreen`]).
    Offscreen(u64),
}

impl Owner {
    /// The canvas element.
    pub(crate) fn node(self) -> Option<NodeId> {
        match self {
            Owner::Element(node) => Some(node),
            Owner::Offscreen(_) => None,
        }
    }
}

/// The place of the context of an `OffscreenCanvas` in the page's table.
/// It lives in the data of the context object, so the place ends when the
/// object is collected.
pub(crate) struct OffscreenEntry {
    page: Rc<PageGl>,
    id: u64,
}

impl std::fmt::Debug for OffscreenEntry {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("OffscreenEntry")
            .field("id", &self.id)
            .finish_non_exhaustive()
    }
}

impl Drop for OffscreenEntry {
    fn drop(&mut self) {
        // No code holds a borrow of the table while the collector runs.
        match self.page.offscreens.try_borrow_mut() {
            Ok(mut table) => drop(table.remove(&self.id)),
            Err(_) => log::error!("WebGL: the table of OffscreenCanvas contexts is in use"),
        }
    }
}

/// What a context and its page both see: the context's place, its loss,
/// and the bytes that it holds.
#[derive(Debug)]
pub(crate) struct ContextShared {
    /// The browser's key of the context (unique in the page): a WebGL
    /// object carries it.
    pub(crate) key: u64,
    /// The sink's id of the context.
    pub(crate) id: u32,
    /// The canvas and its document.
    pub(crate) owner: Owner,
    pub(crate) doc: DocKey,
    /// The webgl context lost flag (WebGL 1 §5.15.2).
    pub(crate) lost: Cell<bool>,
    /// How far a loss by `WEBGL_lose_context` is (ADR 0181 section 2).
    pub(crate) manual: Cell<super::extensions::ManualLoss>,
    /// The bytes that count against the page's limit, and the part of them
    /// that counts against the host's.
    pub(crate) page_bytes: Cell<u64>,
    pub(crate) host_bytes: Cell<u64>,
    /// The copies of the data of the element array buffers (by buffer id).
    /// They live here, not in the context, so that the end of the context
    /// frees them without script calling the lost context.
    pub(crate) copies: RefCell<HashMap<u32, Vec<u8>>>,
    /// The bytes of shader sources and link results that the context keeps
    /// (counted against [`RETAINED_LIMIT`]).
    pub(crate) retained: Cell<u64>,
    /// The size of the drawing buffer (the frames have it).
    pub(crate) size: Cell<(u32, u32)>,
    /// The context drew since its last present (WebGL 1 §2.2: its
    /// creation, a resize, a draw into the drawing buffer).
    pub(crate) drew: Cell<bool>,
    /// The present that was asked for and whose frame the canvas has not
    /// taken yet (`present.rs`).
    pub(crate) presented: Cell<Option<u64>>,
    /// The canvas bitmap that shows the frames (the engine's).
    pub(crate) canvas: RefCell<Weak<RefCell<Canvas>>>,
    /// The loss may be undone (`webglcontextrestored` after
    /// `preventDefault`): a loss by the GPU process, not by the context
    /// limit.
    pub(crate) restorable: Cell<bool>,
    /// What the GPU process reported for the context, for its next call.
    pub(crate) reports: RefCell<Vec<Report>>,
    /// The sink's drawing buffer does not have [`ContextShared::size`] yet:
    /// a resize waits for the next record, present or read
    /// ([`PageGl::apply_resize`]), so that many resizes in one task make
    /// one in the GPU process (each resize there allocates
    /// and clears the buffers).
    pub(crate) resize_pending: Cell<bool>,
}

impl ContextShared {
    /// The shared state of a new context `id` of the sink, with the key
    /// `key`, for the canvas `owner` of `doc`, with a drawing buffer of
    /// `size` that has not been presented.
    pub(crate) fn new(
        key: u64,
        id: u32,
        owner: Owner,
        doc: DocKey,
        size: (u32, u32),
    ) -> ContextShared {
        ContextShared {
            key,
            id,
            owner,
            doc,
            lost: Cell::new(false),
            manual: Cell::default(),
            page_bytes: Cell::new(0),
            host_bytes: Cell::new(0),
            copies: RefCell::default(),
            retained: Cell::new(0),
            size: Cell::new(size),
            drew: Cell::new(true),
            presented: Cell::new(None),
            canvas: RefCell::new(Weak::new()),
            restorable: Cell::new(false),
            reports: RefCell::default(),
            resize_pending: Cell::new(false),
        }
    }

    /// The context drew into its drawing buffer (or was made or resized):
    /// the next present shows it, and the canvas's frame is outdated.
    pub(crate) fn mark_drawn(&self) {
        if self.drew.replace(true) {
            return;
        }
        if let Some(canvas) = self.canvas.borrow().upgrade()
            && let Ok(mut canvas) = canvas.try_borrow_mut()
        {
            canvas.note_frame_change();
        }
    }
}

/// What the GPU process reported for a context between tasks; the context
/// applies it at its next call (`Context::apply_reports`).
#[derive(Debug)]
pub(crate) enum Report {
    /// Errors that the driver raised (ADR 0060 section 3).
    Errors(Vec<ErrorCode>),
    /// The driver rejected a program that the checker linked.
    ProgramFailed {
        program: u32,
        shader_log: String,
        link_log: String,
    },
    /// Results of queries.
    QueryResults(Vec<QueryResult>),
}

/// The WebGL state of a page (a script runtime).
pub(crate) struct PageGl {
    pub(crate) sink: Rc<RefCell<dyn GpuSink>>,
    pub(crate) host: Arc<HostBudget>,
    bytes: Cell<u64>,
    /// The bytes of shader sources and link results of all contexts.
    retained: Cell<u64>,
    next_key: Cell<u64>,
    /// The live contexts, oldest first.
    contexts: RefCell<Vec<Rc<ContextShared>>>,
    /// The most live contexts ([`PAGE_CONTEXTS`] or [`WORKER_CONTEXTS`]).
    context_limit: usize,
    /// The sink's ids of the contexts that ended since the last task end.
    destroyed: RefCell<Vec<u32>>,
    /// The canvases whose context the page lost (an event each).
    lost_events: RefCell<Vec<(DocKey, Owner)>>,
    /// The context objects of the `OffscreenCanvas` objects, by the number
    /// of [`Owner::Offscreen`]. The table does not keep them alive: an
    /// entry leaves it when its object is collected ([`OffscreenEntry`]),
    /// before the collector can give the place to another object.
    offscreens: RefCell<HashMap<u64, Gc<Object>>>,
    /// The next number of [`Owner::Offscreen`].
    next_offscreen: Cell<u64>,
    /// The contexts that were made since [`PageGl::collected`].
    made: Cell<usize>,
    /// The bytes that the contexts held after the last collection
    /// ([`PageGl::collected`]), or fewer if they held fewer since.
    kept_bytes: Cell<u64>,
    /// True after a warning about the memory limit.
    memory_warned: Cell<bool>,
    /// True after a warning about the context limits.
    contexts_warned: Cell<bool>,
    /// True after a warning about a sink that gives no GPU process.
    process_warned: Cell<bool>,
    /// True while records wait for a flush.
    pub(crate) dirty: Cell<bool>,
    /// The number of the current task (from 1): a sync object is the task
    /// that made it (`queries.rs`).
    epoch: Cell<u64>,
    /// The tasks whose last flush has not completed, oldest first: the
    /// task and the flush's sequence number.
    waiting: RefCell<VecDeque<(u64, u64)>>,
    /// The newest flush whose `Completed` the page applied.
    completed: Cell<u64>,
    /// The current task made a sync object or ended a query.
    fences: Cell<bool>,
    /// The connection to the GPU process that `waiting` and `completed`
    /// belong to.
    link: Cell<Option<u64>>,
}

impl std::fmt::Debug for PageGl {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PageGl")
            .field("bytes", &self.bytes.get())
            .field("contexts", &self.contexts.borrow().len())
            .finish_non_exhaustive()
    }
}

impl PageGl {
    /// The state of a page with `sink` on the host of `host`.
    pub(crate) fn new(sink: Rc<RefCell<dyn GpuSink>>, host: Arc<HostBudget>) -> PageGl {
        PageGl::with_limit(sink, host, PAGE_CONTEXTS)
    }

    /// The state of a worker with `sink` on the host of `host`: as that of
    /// a page, with the context limit of a worker.
    pub(crate) fn for_worker(sink: Rc<RefCell<dyn GpuSink>>, host: Arc<HostBudget>) -> PageGl {
        PageGl::with_limit(sink, host, WORKER_CONTEXTS)
    }

    fn with_limit(
        sink: Rc<RefCell<dyn GpuSink>>,
        host: Arc<HostBudget>,
        context_limit: usize,
    ) -> PageGl {
        PageGl {
            sink,
            host,
            bytes: Cell::new(0),
            retained: Cell::new(0),
            next_key: Cell::new(1),
            contexts: RefCell::new(Vec::new()),
            context_limit,
            destroyed: RefCell::new(Vec::new()),
            lost_events: RefCell::new(Vec::new()),
            offscreens: RefCell::default(),
            next_offscreen: Cell::new(1),
            made: Cell::new(0),
            kept_bytes: Cell::new(0),
            memory_warned: Cell::new(false),
            contexts_warned: Cell::new(false),
            process_warned: Cell::new(false),
            dirty: Cell::new(false),
            epoch: Cell::new(1),
            waiting: RefCell::new(VecDeque::new()),
            completed: Cell::new(0),
            fences: Cell::new(false),
            link: Cell::new(None),
        }
    }

    /// Logs that the sink has no GPU process for a new context (`error`):
    /// a warning the first time, so that a page that asks in a loop does
    /// not fill the log.
    pub(crate) fn warn_no_process(&self, error: &swb_gpu_ipc::HostError) {
        if self.process_warned.replace(true) {
            log::debug!("WebGL: no GPU process: {error}");
        } else {
            log::warn!("WebGL: no GPU process: {error}");
        }
    }

    /// A new number for the context of an `OffscreenCanvas`.
    pub(crate) fn new_offscreen_id(&self) -> u64 {
        let id = self.next_offscreen.get();
        self.next_offscreen.set(id + 1);
        id
    }

    /// Puts the context object `context` of an `OffscreenCanvas` into the
    /// table under the number `id`. The entry must go into the object's
    /// data.
    pub(crate) fn add_offscreen(self: &Rc<Self>, id: u64, context: Gc<Object>) -> OffscreenEntry {
        self.offscreens.borrow_mut().insert(id, context);
        OffscreenEntry {
            page: Rc::clone(self),
            id,
        }
    }

    /// The context object of the `OffscreenCanvas` with the number `id`,
    /// if it is alive.
    pub(crate) fn offscreen(&self, id: u64) -> Option<Gc<Object>> {
        self.offscreens.borrow().get(&id).copied()
    }

    /// The number of the current task.
    pub(crate) fn epoch(&self) -> u64 {
        self.epoch.get()
    }

    /// The newest task whose flushes all completed, as the page learned
    /// between tasks (0: none). Never the current task.
    pub(crate) fn done_epoch(&self) -> u64 {
        let current = self.epoch.get();
        self.waiting
            .borrow()
            .front()
            .map_or(current - 1, |&(epoch, _)| epoch - 1)
    }

    /// The current task made a sync object or ended a query: in virtual
    /// time its end waits for the completion of its flush.
    pub(crate) fn fence_made(&self) {
        self.fences.set(true);
    }

    /// A new connection to the GPU process (a restart) numbers its flushes
    /// from 1 again: what is keyed by the old numbers goes. The flushes of
    /// the old process never complete; its contexts are lost.
    fn sync_link(&self) {
        let Some(generation) = self
            .sink
            .try_borrow()
            .ok()
            .and_then(|s| s.link_generation())
        else {
            return;
        };
        if self.link.replace(Some(generation)) != Some(generation) {
            self.completed.set(0);
            self.waiting.borrow_mut().clear();
        }
    }

    /// The `Completed` of flush `sequence` (between tasks).
    fn completed(&self, sequence: u64) {
        let done = self.completed.get().max(sequence);
        self.completed.set(done);
        let mut waiting = self.waiting.borrow_mut();
        while waiting.front().is_some_and(|&(_, s)| s <= done) {
            waiting.pop_front();
        }
    }

    /// Sends the waiting resize of `context` to the sink (before its next
    /// record, present or read); a failure loses the context. False if the
    /// context is lost.
    pub(crate) fn apply_resize(&self, context: &ContextShared) -> bool {
        if !context.resize_pending.replace(false) || context.lost.get() {
            return !context.lost.get();
        }
        let (width, height) = context.size.get();
        let result = match self.sink.try_borrow_mut() {
            Ok(mut sink) => sink.resize(context.id, width, height),
            Err(_) => Err(swb_gpu_ipc::HostError::ProcessEnded),
        };
        if let Err(error) = result {
            log::warn!("WebGL: a resize failed ({error}): the context is lost");
            self.lose_restorable(context);
            return false;
        }
        true
    }

    /// The bytes that the page's contexts hold.
    #[cfg(test)]
    pub(crate) fn bytes(&self) -> u64 {
        self.bytes.get()
    }

    /// A new context key.
    pub(crate) fn new_key(&self) -> u64 {
        let key = self.next_key.get();
        self.next_key.set(key + 1);
        key
    }

    /// The bytes that a new allocation may have: the smaller of what the
    /// page and the host have left.
    pub(crate) fn available(&self) -> u64 {
        let page = PAGE_LIMIT.saturating_sub(self.bytes.get());
        let host = HOST_LIMIT.saturating_sub(self.host.bytes());
        page.min(host)
    }

    /// Charges `page` bytes to the page and `host` of them to the host for
    /// `context`; false (nothing charged, a warning once per page) if a
    /// limit would pass.
    pub(crate) fn charge(&self, context: &ContextShared, page: u64, host: u64) -> bool {
        let total = self.bytes.get().saturating_add(page);
        if total > PAGE_LIMIT || !self.host.charge(host, HOST_LIMIT) {
            if !self.memory_warned.replace(true) {
                log::warn!(
                    "WebGL: the page's contexts would hold more than the limit of {PAGE_LIMIT} bytes (or the GPU host's of {HOST_LIMIT}): OUT_OF_MEMORY"
                );
            }
            return false;
        }
        self.bytes.set(total);
        context.page_bytes.set(context.page_bytes.get() + page);
        context.host_bytes.set(context.host_bytes.get() + host);
        true
    }

    /// Gives back `page` and `host` bytes of `context`.
    pub(crate) fn refund(&self, context: &ContextShared, page: u64, host: u64) {
        let page = page.min(context.page_bytes.get());
        let host = host.min(context.host_bytes.get());
        context.page_bytes.set(context.page_bytes.get() - page);
        context.host_bytes.set(context.host_bytes.get() - host);
        self.bytes.set(self.bytes.get().saturating_sub(page));
        self.host.refund(host);
    }

    /// Counts `bytes` more of shader sources or link results of `context`;
    /// false (nothing counted, a warning once per page) past
    /// [`RETAINED_LIMIT`].
    pub(crate) fn retain(&self, context: &ContextShared, bytes: u64) -> bool {
        let total = self.retained.get().saturating_add(bytes);
        if total > RETAINED_LIMIT {
            if !self.memory_warned.replace(true) {
                log::warn!(
                    "WebGL: the page's shaders would hold more than {RETAINED_LIMIT} bytes: OUT_OF_MEMORY"
                );
            }
            return false;
        }
        self.retained.set(total);
        context.retained.set(context.retained.get() + bytes);
        true
    }

    /// Gives back `bytes` of shader sources or link results of `context`.
    pub(crate) fn release_retained(&self, context: &ContextShared, bytes: u64) {
        let bytes = bytes.min(context.retained.get());
        context.retained.set(context.retained.get() - bytes);
        self.retained.set(self.retained.get().saturating_sub(bytes));
    }

    /// Makes room for a new context (ADR 0060 section 6, "Contexts"): the
    /// page's oldest context is lost when the page has 16 (a worker: 4), or
    /// when the host has 32 and the page has one. False if the host is full
    /// and the page has none.
    pub(crate) fn make_room(&self) -> bool {
        let oldest = || self.contexts.borrow().first().cloned();
        if self.contexts.borrow().len() >= self.context_limit
            && let Some(old) = oldest()
        {
            if !self.contexts_warned.replace(true) {
                log::warn!(
                    "WebGL: a page or a worker has more than {} contexts: the oldest is lost",
                    self.context_limit
                );
            }
            self.lose(&old);
        }
        if self.host.contexts() >= HOST_CONTEXTS {
            match oldest() {
                Some(old) => {
                    if !self.contexts_warned.replace(true) {
                        log::warn!(
                            "WebGL: the GPU host has {HOST_CONTEXTS} contexts: the page's oldest is lost"
                        );
                    }
                    self.lose(&old);
                }
                None => return false,
            }
        }
        true
    }

    /// Whether a collection should run before the page makes one more
    /// context. The contexts of dropped canvases hold their memory and their
    /// places until their objects are collected; without a collection, a
    /// call of the new context would be `OUT_OF_MEMORY`, or the page's
    /// oldest context, which it still uses, would be lost in place of a
    /// dropped one. True when the contexts hold a quarter of the page's
    /// memory more than after the last collection, or when the places are
    /// full and half of them are newer than it: a page that uses all its
    /// contexts does not collect for each new one.
    pub(crate) fn collection_due(&self) -> bool {
        let bytes = self.bytes.get();
        let kept = self.kept_bytes.get().min(bytes);
        self.kept_bytes.set(kept);
        let full = self.contexts.borrow().len() >= self.context_limit;
        bytes - kept >= PAGE_LIMIT / 4 || (full && self.made.get() >= self.context_limit / 2)
    }

    /// A collection ran.
    pub(crate) fn collected(&self) {
        self.made.set(0);
        self.kept_bytes.set(self.bytes.get());
    }

    /// Counts a new live context.
    pub(crate) fn add(&self, context: Rc<ContextShared>) {
        self.made.set(self.made.get().saturating_add(1));
        self.host.context_made();
        self.contexts.borrow_mut().push(context);
    }

    /// The context is lost (WebGL 1 §5.15.2: the webgl context lost flag is
    /// set at once; a task fires `webglcontextlost`): it ends in the GPU
    /// process and gives its bytes back. Nothing happens to a lost context.
    /// A loss by the context limit (ADR 0060 section 6) is not restored.
    pub(crate) fn lose(&self, context: &ContextShared) {
        self.lose_as(context, false);
    }

    /// The context is lost by the GPU process (it ended, or it lost the
    /// context) or by a test ([`PageGl::lose_all`]): as
    /// [`PageGl::lose`], and a page that cancels `webglcontextlost` gets it
    /// back (ADR 0060 section 5).
    pub(crate) fn lose_restorable(&self, context: &ContextShared) {
        self.lose_as(context, true);
    }

    fn lose_as(&self, context: &ContextShared, restorable: bool) {
        if context.lost.replace(true) {
            return;
        }
        context.restorable.set(restorable);
        context.presented.set(None);
        self.end(context);
        self.lost_events
            .borrow_mut()
            .push((context.doc, context.owner));
    }

    /// Every live context of the page is lost, restorably: what a killed
    /// GPU process does (`Page::lose_webgl_contexts` of the tests).
    pub(crate) fn lose_all(&self) {
        let contexts = self.contexts.borrow().clone();
        for context in contexts {
            self.lose_restorable(&context);
        }
    }

    /// The live context whose sink id is `id`.
    fn by_id(&self, id: u32) -> Option<Rc<ContextShared>> {
        self.contexts.borrow().iter().find(|c| c.id == id).cloned()
    }

    /// Applies what the GPU process reported (between tasks; ADR 0060
    /// sections 3 and 5) for the page's contexts (the events of other
    /// runtimes' contexts on the same channel are not theirs): a lost
    /// context is lost here, errors and rejected programs wait for the
    /// context's next call.
    pub(crate) fn handle_events(&self, events: &[Event]) {
        self.sync_link();
        for event in events {
            match event {
                Event::ContextLost { context, loss } => {
                    if let Some(shared) = self.by_id(*context) {
                        log::warn!("WebGL: the GPU process lost a context ({loss:?})");
                        self.lose_restorable(&shared);
                    }
                }
                Event::Errors { context, codes } => {
                    if let Some(shared) = self.by_id(*context) {
                        shared
                            .reports
                            .borrow_mut()
                            .push(Report::Errors(codes.clone()));
                    }
                }
                Event::ProgramFailed {
                    context,
                    program,
                    shader_log,
                    link_log,
                } => {
                    if let Some(shared) = self.by_id(*context) {
                        shared.reports.borrow_mut().push(Report::ProgramFailed {
                            program: *program,
                            shader_log: shader_log.clone(),
                            link_log: link_log.clone(),
                        });
                    }
                }
                Event::QueryResults { context, results } => {
                    if let Some(shared) = self.by_id(*context) {
                        shared
                            .reports
                            .borrow_mut()
                            .push(Report::QueryResults(results.clone()));
                    }
                }
                Event::Completed { sequence } => self.completed(*sequence),
            }
        }
    }

    /// Ends the epoch of a task (after [`PageGl::end_of_task`] sent its
    /// records): it waits for the newest flush of the sink if that has not
    /// completed. In virtual time (`wait`), a task that made a sync object
    /// or ended a query waits here for that flush's `Completed` (ADR 0060
    /// section 3), which the page applies between tasks.
    pub(crate) fn end_epoch(&self, wait: bool) {
        self.sync_link();
        let fences = self.fences.replace(false);
        let last = self.sink.try_borrow().ok().and_then(|s| s.last_flush());
        if let Some(sequence) = last.filter(|&s| s > self.completed.get()) {
            self.waiting
                .borrow_mut()
                .push_back((self.epoch.get(), sequence));
            if wait
                && fences
                && let Ok(mut sink) = self.sink.try_borrow_mut()
                && let Err(error) = sink.wait_completed(sequence)
            {
                log::debug!("WebGL: the wait for a flush at the end of a task: {error}");
            }
        }
        self.epoch.set(self.epoch.get() + 1);
    }

    /// Loses the live contexts that the sink lost (its GPU process ended).
    pub(crate) fn check_lost(&self) {
        let lost: Vec<Rc<ContextShared>> = match self.sink.try_borrow() {
            Ok(sink) => self
                .contexts
                .borrow()
                .iter()
                .filter(|c| sink.is_lost(c.id))
                .cloned()
                .collect(),
            Err(_) => return,
        };
        for context in lost {
            self.lose_restorable(&context);
        }
    }

    /// Takes the reports of the GPU process from the sink and applies them
    /// (between tasks).
    pub(crate) fn poll(&self) {
        let events = match self.sink.try_borrow_mut() {
            Ok(mut sink) => sink.poll(),
            Err(_) => return,
        };
        self.handle_events(&events);
        self.check_lost();
    }

    /// True if the sink lets the page restore a lost context.
    pub(crate) fn restore_allowed(&self) -> bool {
        self.sink.try_borrow().is_ok_and(|s| s.restore_allowed())
    }

    /// A context that no script can reach any more (its object was
    /// collected): it ends without an event.
    pub(crate) fn release(&self, context: &ContextShared) {
        if !context.lost.replace(true) {
            self.end(context);
        }
    }

    fn end(&self, context: &ContextShared) {
        *context.copies.borrow_mut() = HashMap::new();
        self.refund(context, context.page_bytes.get(), context.host_bytes.get());
        self.release_retained(context, context.retained.get());
        self.contexts.borrow_mut().retain(|c| c.key != context.key);
        self.host.context_ended();
        self.destroyed.borrow_mut().push(context.id);
    }

    /// The end of a task (and the work between tasks): the sink ends the
    /// contexts that ended and sends the records; a flush that fails, and a
    /// GPU process that ended, lose the contexts. Gives the canvases whose
    /// context was lost.
    pub(crate) fn end_of_task(&self) -> Vec<(DocKey, Owner)> {
        let pending = !self.destroyed.borrow().is_empty() || self.dirty.get();
        let mut failed = false;
        if pending && let Ok(mut sink) = self.sink.try_borrow_mut() {
            let destroyed = std::mem::take(&mut *self.destroyed.borrow_mut());
            let dirty = self.dirty.replace(false);
            for id in destroyed {
                if let Err(error) = sink.destroy_context(id) {
                    log::debug!("WebGL: the end of context {id}: {error}");
                }
            }
            if dirty && let Err(error) = sink.flush() {
                log::warn!("WebGL: a flush failed ({error}): the page's contexts are lost");
                failed = true;
            }
        }
        if failed {
            self.lose_all();
        }
        self.check_lost();
        std::mem::take(&mut *self.lost_events.borrow_mut())
    }
}
