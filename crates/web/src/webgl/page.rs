//! What the contexts of one page share (ADR 0060 sections 3 and 6): the
//! sink, the memory budgets of the page and of the `GpuHost`, the live
//! contexts in the order of their creation (at most 16 per page), and the
//! work that waits for the end of the task (the flush, the destruction of
//! dropped contexts, the `webglcontextlost` events).

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;

use swb_dom::NodeId;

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
/// The live contexts of a `GpuHost`.
pub(crate) const HOST_CONTEXTS: u32 = 32;
/// The bytes of shader sources, the checker's emitted text and reflection
/// that the contexts of a page keep (ADR 0060 section 6).
pub(crate) const RETAINED_LIMIT: u64 = 64 << 20;

/// What a context and its page both see: the context's place, its loss,
/// and the bytes that it holds.
#[derive(Debug)]
pub(crate) struct ContextShared {
    /// The browser's key of the context (unique in the page): a WebGL
    /// object carries it.
    pub(crate) key: u64,
    /// The sink's id of the context.
    pub(crate) id: u32,
    /// The canvas element and its document.
    pub(crate) element: NodeId,
    pub(crate) doc: DocKey,
    /// The webgl context lost flag (WebGL 1 §5.15.2).
    pub(crate) lost: Cell<bool>,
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
    /// The sink's ids of the contexts that ended since the last task end.
    destroyed: RefCell<Vec<u32>>,
    /// The canvases whose context the page lost (an event each).
    lost_events: RefCell<Vec<(DocKey, NodeId)>>,
    /// True after a warning about the memory limit.
    memory_warned: Cell<bool>,
    /// True while records wait for a flush.
    pub(crate) dirty: Cell<bool>,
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
        PageGl {
            sink,
            host,
            bytes: Cell::new(0),
            retained: Cell::new(0),
            next_key: Cell::new(1),
            contexts: RefCell::new(Vec::new()),
            destroyed: RefCell::new(Vec::new()),
            lost_events: RefCell::new(Vec::new()),
            memory_warned: Cell::new(false),
            dirty: Cell::new(false),
        }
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
    /// page's oldest context is lost when the page has 16, or when the host
    /// has 32 and the page has one. False if the host is full and the page
    /// has none.
    pub(crate) fn make_room(&self) -> bool {
        let oldest = || self.contexts.borrow().first().cloned();
        if self.contexts.borrow().len() >= PAGE_CONTEXTS
            && let Some(old) = oldest()
        {
            log::warn!("WebGL: a page has more than {PAGE_CONTEXTS} contexts: the oldest is lost");
            self.lose(&old);
        }
        if self.host.contexts() >= HOST_CONTEXTS {
            match oldest() {
                Some(old) => {
                    log::warn!(
                        "WebGL: the GPU host has {HOST_CONTEXTS} contexts: the page's oldest is lost"
                    );
                    self.lose(&old);
                }
                None => return false,
            }
        }
        true
    }

    /// Counts a new live context.
    pub(crate) fn add(&self, context: Rc<ContextShared>) {
        self.host.context_made();
        self.contexts.borrow_mut().push(context);
    }

    /// The context is lost (WebGL 1 §5.15.2: the webgl context lost flag is
    /// set at once; a task fires `webglcontextlost`): it ends in the GPU
    /// process and gives its bytes back. Nothing happens to a lost context.
    pub(crate) fn lose(&self, context: &ContextShared) {
        if context.lost.replace(true) {
            return;
        }
        self.end(context);
        self.lost_events
            .borrow_mut()
            .push((context.doc, context.element));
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

    /// The end of a task: the sink ends the contexts that ended and sends
    /// the records. Gives the canvases whose context was lost.
    pub(crate) fn end_of_task(&self) -> Vec<(DocKey, NodeId)> {
        let pending = !self.destroyed.borrow().is_empty() || self.dirty.get();
        if pending && let Ok(mut sink) = self.sink.try_borrow_mut() {
            let destroyed = std::mem::take(&mut *self.destroyed.borrow_mut());
            let dirty = self.dirty.replace(false);
            for id in destroyed {
                if let Err(error) = sink.destroy_context(id) {
                    log::debug!("WebGL: the end of context {id}: {error}");
                }
            }
            if dirty && let Err(error) = sink.flush() {
                log::warn!("WebGL: a flush failed: {error}");
            }
        }
        std::mem::take(&mut *self.lost_events.borrow_mut())
    }
}
