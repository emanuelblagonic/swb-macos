//! Query objects and sync objects of a context (WebGL 2 §5.14.12 and
//! §5.14.13, OpenGL ES 3.0.6 §2.14, §4.1.6 and §5.2; M23 step 5b3; ADR
//! 0060 section 3).
//!
//! Queries: the GPU process runs `beginQuery` and `endQuery`; each end has
//! a serial number of the context, and the GPU process reports the result
//! of the last end of a query of a flush with that flush's `Completed`
//! (`QueryResults`). The browser applies the reports only between tasks
//! (`page.rs`), so a result is never available in the task that ended the
//! query (WebGL 2 §5.14.12; Chromium, measured: probe cases `query-calls`
//! and `query-sync-results`). A result of an older end of a query that
//! began again is dropped by its serial.
//!
//! Sync objects have no driver object: a sync is the task (`PageGl`'s
//! epoch) that made it, and it is signaled once every flush that was sent
//! up to the end of that task completed (`PageGl::done_epoch`), which the
//! browser learns between tasks. `MAX_CLIENT_WAIT_TIMEOUT_WEBGL` is 0, so
//! `clientWaitSync` never waits, and `waitSync` records nothing: one GL
//! context runs its commands in order.
//!
//! <https://registry.khronos.org/webgl/specs/latest/2.0/#5.14.12>

use std::collections::HashMap;

use swb_gpu_ipc::{Command, ErrorCode, QueryResult, QueryTarget};

use super::context::{Context, ObjectKind, ObjectRef, Param};

/// The most queries of a context (ADR 0060 section 6).
pub(crate) const MAX_QUERIES: usize = 65_536;

const CURRENT_QUERY: u32 = 0x8865;
const QUERY_RESULT: u32 = 0x8866;
const QUERY_RESULT_AVAILABLE: u32 = 0x8867;

// Sync objects (OpenGL ES 3.0.6 §5.2, Table 6.43).
const SYNC_GPU_COMMANDS_COMPLETE: u32 = 0x9117;
const SYNC_FLUSH_COMMANDS_BIT: u32 = 1;
const OBJECT_TYPE: u32 = 0x9112;
const SYNC_CONDITION: u32 = 0x9113;
const SYNC_STATUS: u32 = 0x9114;
const SYNC_FLAGS: u32 = 0x9115;
const SYNC_FENCE: u32 = 0x9116;
const UNSIGNALED: u32 = 0x9118;
const SIGNALED: u32 = 0x9119;
/// `clientWaitSync` answers.
pub(crate) const ALREADY_SIGNALED: u32 = 0x911A;
pub(crate) const TIMEOUT_EXPIRED: u32 = 0x911B;
pub(crate) const CONDITION_SATISFIED: u32 = 0x911C;
pub(crate) const WAIT_FAILED: u32 = 0x911D;
/// `TIMEOUT_IGNORED` (-1) of `waitSync`.
const TIMEOUT_IGNORED: i64 = -1;

/// A query object.
#[derive(Debug, Default)]
pub(super) struct QueryState {
    /// The target of its first `beginQuery` (fixed after, OpenGL ES 3.0.6
    /// §2.14).
    target: Option<QueryTarget>,
    active: bool,
    /// The serial of its last end (0: never ended).
    serial: u32,
    /// The result of that end, when the GPU process reported it.
    result: Option<u32>,
}

/// The queries of a context and the active query of each slot
/// (`QueryTarget::slot`).
#[derive(Debug, Default)]
pub(crate) struct Queries {
    pub(super) objects: HashMap<u32, QueryState>,
    active: [Option<u32>; 2],
    last_serial: u32,
}

/// The data of a `WebGLSync`: the key of its context, the task that made
/// it, `deleteSync`, and whether `clientWaitSync` saw it signaled.
#[derive(Clone, Copy, Debug)]
pub(crate) struct SyncData {
    pub(crate) context: u64,
    pub(crate) epoch: u64,
    pub(crate) deleted: bool,
    pub(crate) observed: bool,
}

impl swb_js::GenericData for SyncData {
    fn trace(&self, _tracer: &mut swb_js::Tracer<'_>) {}

    fn heap_size(&self) -> usize {
        0
    }
}

impl Context {
    /// A query argument of a call: `INVALID_OPERATION` for another
    /// context's, an invalidated or a deleted query.
    fn query_arg(&mut self, query: ObjectRef) -> Option<u32> {
        let id = self.own(query)?;
        if !self.shadow.queries.objects.contains_key(&id) {
            self.error(ErrorCode::InvalidOperation);
            return None;
        }
        Some(id)
    }

    /// A query target: `INVALID_ENUM` for another name.
    fn query_target(&mut self, target: u32) -> Option<QueryTarget> {
        let target = QueryTarget::from_gl(target);
        if target.is_none() {
            self.error(ErrorCode::InvalidEnum);
        }
        target
    }

    /// `createQuery`.
    pub(crate) fn create_query(&mut self) -> Option<u32> {
        if !self.live() {
            return None;
        }
        let live = self.shadow.queries.objects.len();
        let id = self.new_id(ObjectKind::Query, live, MAX_QUERIES)?;
        self.shadow
            .queries
            .objects
            .insert(id, QueryState::default());
        self.record(&Command::CreateQuery { query: id });
        Some(id)
    }

    /// `isQuery`: a query of this context that began once and is not
    /// deleted (Chromium: false before the first `beginQuery`).
    pub(crate) fn is_query(&mut self, query: Option<ObjectRef>) -> bool {
        if !self.live() {
            return false;
        }
        query.is_some_and(|q| {
            q.context == self.shared.key
                && self
                    .shadow
                    .queries
                    .objects
                    .get(&q.id)
                    .is_some_and(|s| s.target.is_some())
        })
    }

    /// `deleteQuery`: an active query ends first (Chromium, measured: the
    /// target has no current query after); a deleted query is no error.
    pub(crate) fn delete_query(&mut self, query: Option<ObjectRef>) {
        if !self.live() {
            return;
        }
        let Some(query) = query else { return };
        let Some(id) = self.own(query) else { return };
        let Some(state) = self.shadow.queries.objects.get(&id) else {
            return;
        };
        if state.active
            && let Some(target) = state.target
        {
            self.end_active(target);
        }
        self.shadow.queries.objects.remove(&id);
        self.record(&Command::DeleteQuery { query: id });
    }

    /// `beginQuery` (OpenGL ES 3.0.6 §2.14): the target (`INVALID_ENUM`),
    /// then a query of another context or deleted, a target whose slot has
    /// an active query (the two occlusion targets share one), an active
    /// query, a query of another target (`INVALID_OPERATION`).
    pub(crate) fn begin_query(&mut self, target: u32, query: ObjectRef) {
        if !self.live() {
            return;
        }
        let Some(target) = self.query_target(target) else {
            return;
        };
        let Some(id) = self.query_arg(query) else {
            return;
        };
        let slot = target.slot();
        let busy = self.shadow.queries.active[slot].is_some();
        let Some(state) = self.shadow.queries.objects.get_mut(&id) else {
            return;
        };
        if busy || state.active || state.target.is_some_and(|t| t != target) {
            self.error(ErrorCode::InvalidOperation);
            return;
        }
        state.target = Some(target);
        state.active = true;
        state.result = None;
        self.shadow.queries.active[slot] = Some(id);
        self.record(&Command::BeginQuery { target, query: id });
    }

    /// `endQuery`: the target (`INVALID_ENUM`), then no active query of
    /// that target (`INVALID_OPERATION`).
    pub(crate) fn end_query(&mut self, target: u32) {
        if !self.live() {
            return;
        }
        let Some(target) = self.query_target(target) else {
            return;
        };
        if self.active_query(target).is_none() {
            self.error(ErrorCode::InvalidOperation);
            return;
        }
        self.end_active(target);
    }

    /// The active query of `target` (of its slot, begun with `target`).
    fn active_query(&self, target: QueryTarget) -> Option<u32> {
        let queries = &self.shadow.queries;
        queries.active[target.slot()]
            .filter(|id| queries.objects.get(id).and_then(|s| s.target) == Some(target))
    }

    /// Ends the active query of `target` with a new serial.
    fn end_active(&mut self, target: QueryTarget) {
        let queries = &mut self.shadow.queries;
        let Some(id) = queries.active[target.slot()].take() else {
            return;
        };
        queries.last_serial = queries.last_serial.wrapping_add(1).max(1);
        let serial = queries.last_serial;
        if let Some(state) = queries.objects.get_mut(&id) {
            state.active = false;
            state.serial = serial;
            state.result = None;
        }
        self.page.fence_made();
        self.record(&Command::EndQuery { target, serial });
    }

    /// `getQuery(target, CURRENT_QUERY)`: the active query of the target;
    /// `INVALID_ENUM` for another target or name.
    pub(crate) fn get_query(&mut self, target: u32, pname: u32) -> Option<u32> {
        if !self.live() {
            return None;
        }
        let target = self.query_target(target)?;
        if pname != CURRENT_QUERY {
            self.error(ErrorCode::InvalidEnum);
            return None;
        }
        self.active_query(target)
    }

    /// `getQueryParameter`: a query of another context, deleted, never
    /// begun or active (`INVALID_OPERATION`), then the name
    /// (`INVALID_ENUM`). `QUERY_RESULT` is 0 until the result is available.
    pub(crate) fn query_parameter(&mut self, query: ObjectRef, pname: u32) -> Param {
        if !self.live() {
            return Param::Null;
        }
        let Some(id) = self.query_arg(query) else {
            return Param::Null;
        };
        let Some(state) = self.shadow.queries.objects.get(&id) else {
            return Param::Null;
        };
        if state.target.is_none() || state.active {
            self.error(ErrorCode::InvalidOperation);
            return Param::Null;
        }
        match pname {
            QUERY_RESULT_AVAILABLE => Param::Bool(state.result.is_some()),
            QUERY_RESULT => Param::Int(i64::from(state.result.unwrap_or(0))),
            _ => {
                self.error(ErrorCode::InvalidEnum);
                Param::Null
            }
        }
    }

    /// Applies the results that the GPU process reported (between tasks):
    /// each for the end whose serial it has.
    pub(crate) fn query_results(&mut self, results: &[QueryResult]) {
        for result in results {
            if let Some(state) = self.shadow.queries.objects.get_mut(&result.query)
                && !state.active
                && state.serial == result.serial
            {
                state.result = Some(result.value);
            }
        }
    }

    // ----- Sync objects -----

    /// `fenceSync`: the condition (`INVALID_ENUM`) and the flags
    /// (`INVALID_VALUE`); the epoch of the new sync, `None` on an error or
    /// a lost context.
    pub(crate) fn fence_sync(&mut self, condition: u32, flags: u32) -> Option<u64> {
        if !self.live() {
            return None;
        }
        if condition != SYNC_GPU_COMMANDS_COMPLETE {
            self.error(ErrorCode::InvalidEnum);
            return None;
        }
        if flags != 0 {
            self.error(ErrorCode::InvalidValue);
            return None;
        }
        self.page.fence_made();
        Some(self.page.epoch())
    }

    /// A sync argument: `INVALID_OPERATION` for another context's or a
    /// deleted sync.
    fn sync_arg(&mut self, sync: &SyncData) -> bool {
        if sync.context != self.shared.key || sync.deleted {
            self.error(ErrorCode::InvalidOperation);
            return false;
        }
        true
    }

    /// `isSync`.
    pub(crate) fn is_sync(&mut self, sync: Option<&SyncData>) -> bool {
        self.live() && sync.is_some_and(|s| s.context == self.shared.key && !s.deleted)
    }

    /// `deleteSync`: another context's sync is `INVALID_OPERATION`, a
    /// deleted one no error. True if the sync is now deleted.
    pub(crate) fn delete_sync(&mut self, sync: Option<&SyncData>) -> bool {
        if !self.live() {
            return false;
        }
        let Some(sync) = sync else { return false };
        if sync.context != self.shared.key {
            self.error(ErrorCode::InvalidOperation);
            return false;
        }
        true
    }

    /// `clientWaitSync` (WebGL 2 §5.14.13): another context's or a deleted
    /// sync and a timeout over `MAX_CLIENT_WAIT_TIMEOUT_WEBGL` (0) are
    /// `INVALID_OPERATION`, flags other than `SYNC_FLUSH_COMMANDS_BIT`
    /// `INVALID_VALUE` (all with `WAIT_FAILED`). Never waits: an
    /// unsignaled sync gives `TIMEOUT_EXPIRED`; the first wait that sees it
    /// signaled `CONDITION_SATISFIED`, later ones `ALREADY_SIGNALED`
    /// (Chromium, measured).
    pub(crate) fn client_wait_sync(
        &mut self,
        sync: &mut SyncData,
        flags: u32,
        timeout: u64,
    ) -> u32 {
        if !self.live() {
            return WAIT_FAILED;
        }
        if !self.sync_arg(sync) {
            return WAIT_FAILED;
        }
        if timeout > 0 {
            self.error(ErrorCode::InvalidOperation);
            return WAIT_FAILED;
        }
        if flags & !SYNC_FLUSH_COMMANDS_BIT != 0 {
            self.error(ErrorCode::InvalidValue);
            return WAIT_FAILED;
        }
        if !self.signaled(sync) {
            TIMEOUT_EXPIRED
        } else if std::mem::replace(&mut sync.observed, true) {
            ALREADY_SIGNALED
        } else {
            CONDITION_SATISFIED
        }
    }

    /// `waitSync`: flags other than 0 and a timeout other than
    /// `TIMEOUT_IGNORED` are `INVALID_VALUE`, another context's or a
    /// deleted sync `INVALID_OPERATION`; nothing is recorded.
    pub(crate) fn wait_sync(&mut self, sync: &SyncData, flags: u32, timeout: i64) {
        if !self.live() {
            return;
        }
        if !self.sync_arg(sync) {
            return;
        }
        if flags != 0 || timeout != TIMEOUT_IGNORED {
            self.error(ErrorCode::InvalidValue);
        }
    }

    /// `getSyncParameter`: another context's or a deleted sync
    /// (`INVALID_OPERATION`), then the name (`INVALID_ENUM`).
    pub(crate) fn sync_parameter(&mut self, sync: &SyncData, pname: u32) -> Param {
        if !self.live() || !self.sync_arg(sync) {
            return Param::Null;
        }
        let value = match pname {
            OBJECT_TYPE => SYNC_FENCE,
            SYNC_STATUS if self.signaled(sync) => SIGNALED,
            SYNC_STATUS => UNSIGNALED,
            SYNC_CONDITION => SYNC_GPU_COMMANDS_COMPLETE,
            SYNC_FLAGS => 0,
            _ => {
                self.error(ErrorCode::InvalidEnum);
                return Param::Null;
            }
        };
        Param::Int(i64::from(value))
    }

    /// True if the flushes of the sync's task completed (as the browser
    /// learned between tasks).
    fn signaled(&self, sync: &SyncData) -> bool {
        self.page.done_epoch() >= sync.epoch
    }
}
