//! Media Source Extensions for scripts (M15 step 3a, ADR 0048 sections 1
//! and 4; <https://w3c.github.io/media-source/>): `MediaSource`,
//! `SourceBuffer`, `SourceBufferList` and `URL.createObjectURL(mediaSource)`.
//! The text tracks are in `text_tracks.rs`.
//!
//! **State.** The records live in the engine (`engine/src/media/source/`);
//! a wrapper is an event target whose data holds the record's id
//! ([`MseData`]). Every member asks the engine ([`crate::EngineHost`]'s
//! `media_source_*` and `source_buffer_*` methods), which runs the
//! algorithms of the specification and queues the events as media element
//! tasks ([`crate::MediaTask::Mse`]); [`deliver`] fires them here.
//!
//! **Lifetime.** The document keeps a `MediaSource` wrapper alive
//! ([`MseObjects`]) while it has an object URL or is attached to an element
//! (its events need it), and a `SourceBuffer` wrapper while it belongs to
//! its source. A wrapper that the collector frees reports its id
//! ([`MseData`]'s drop), and the engine drops the record at the next call.
//! `sourceBuffers` and `activeSourceBuffers` are made at their first read
//! and kept by the source's wrapper.
//!
//! **The bytes of an append** are copied out of the script's buffer, which
//! stays attached: Chromium does not detach it (measured, probe row
//! `append-events`: `byteLength` is unchanged after `appendBuffer`).

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use swb_js::{Gc, HostData, Object, Runtime, Tracer, VmResult};

use crate::bindings::{self as b, Cx, Exception, Platform};
use crate::events::{Extra, TargetData};
use crate::generated as g;
use crate::generated::types::{AppendMode, EndOfStreamError, ReadyState};
use crate::host::{
    EndOfStreamKind, MseError, MseId, MseTarget, SourceBufferCommand, SourceCommand, SourceState,
};
use crate::state::{WebState, engine_mut, state_mut};

/// The ids of the wrappers that the collector freed.
type DeadIds = Rc<RefCell<Vec<MseId>>>;

/// The wrappers of the Media Source Extensions objects of a document.
#[derive(Default)]
pub(crate) struct MseObjects {
    /// The `MediaSource` wrappers that the document keeps alive.
    sources: HashMap<MseId, Gc<Object>>,
    /// The `SourceBuffer` wrappers of the sources, with their source.
    buffers: HashMap<MseId, (Gc<Object>, MseId)>,
    dead: DeadIds,
}

impl MseObjects {
    /// Reports the wrappers to the collector.
    pub(crate) fn trace(&self, tracer: &mut Tracer<'_>) {
        for object in self.sources.values() {
            tracer.object(*object);
        }
        for (object, _) in self.buffers.values() {
            tracer.object(*object);
        }
    }
}

/// What a wrapper is.
#[derive(Debug)]
pub(crate) enum MseKind {
    /// A `MediaSource` with its `sourceBuffers` and `activeSourceBuffers`
    /// once read.
    Source { lists: [Option<Gc<Object>>; 2] },
    /// A `SourceBuffer`.
    Buffer,
    /// `sourceBuffers` (or `activeSourceBuffers` with `active`) of the
    /// source `id`.
    List { active: bool },
}

/// The part of a Media Source Extensions wrapper's event target data.
pub(crate) struct MseData {
    /// The engine's record (the source's for a list).
    id: MseId,
    kind: MseKind,
    /// Where the id goes when the collector frees the wrapper (sources and
    /// buffers).
    dead: Option<DeadIds>,
}

impl std::fmt::Debug for MseData {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "MseData({}, {:?})", self.id, self.kind)
    }
}

impl MseData {
    pub(crate) fn trace(&self, tracer: &mut Tracer<'_>) {
        if let MseKind::Source { lists } = &self.kind {
            for list in lists.iter().flatten() {
                tracer.object(*list);
            }
        }
    }
}

impl Drop for MseData {
    fn drop(&mut self) {
        if let Some(dead) = &self.dead
            && let Ok(mut dead) = dead.try_borrow_mut()
        {
            dead.push(self.id);
        }
    }
}

/// The id and the kind of the wrapper `this`.
fn record(rt: &Runtime, this: Platform) -> b::Result<(MseId, &MseKind)> {
    let data = b::glue::generic_data::<TargetData>(rt, this)?;
    let mse = data
        .mse
        .as_deref()
        .ok_or_else(|| Exception::type_error("Illegal invocation"))?;
    Ok((mse.id, &mse.kind))
}

fn source_id(rt: &Runtime, this: Platform) -> b::Result<MseId> {
    match record(rt, this)? {
        (id, MseKind::Source { .. }) => Ok(id),
        _ => Err(Exception::type_error("Illegal invocation")),
    }
}

fn buffer_id(rt: &Runtime, this: Platform) -> b::Result<MseId> {
    match record(rt, this)? {
        (id, MseKind::Buffer) => Ok(id),
        _ => Err(Exception::type_error("Illegal invocation")),
    }
}

/// The exception of an engine error.
fn exception(error: MseError) -> Exception {
    match error {
        MseError::InvalidState(m) => Exception::dom("InvalidStateError", m),
        MseError::NotSupported(m) => Exception::dom("NotSupportedError", m),
        MseError::QuotaExceeded(m) => Exception::dom("QuotaExceededError", m),
        MseError::NotFound(m) => Exception::dom("NotFoundError", m),
        MseError::Type(m) => Exception::type_error(m),
    }
}

/// Gives the engine the ids of the wrappers that the collector freed.
fn reap(rt: &mut Runtime) -> VmResult<()> {
    let ids: Vec<MseId> = {
        let dead = &state_mut(rt)?.doc.mse.dead;
        let Ok(mut list) = dead.try_borrow_mut() else {
            return Ok(());
        };
        std::mem::take(&mut *list)
    };
    if !ids.is_empty() {
        engine_mut(rt)?.mse_released(&ids);
    }
    Ok(())
}

/// A new wrapper of `class` with `data`.
fn new_wrapper(
    rt: &mut Runtime,
    realm: u32,
    class: swb_js::ClassId,
    id: MseId,
    kind: MseKind,
) -> VmResult<Gc<Object>> {
    let dead = if matches!(kind, MseKind::Source { .. } | MseKind::Buffer) {
        Some(Rc::clone(&crate::state::state(rt)?.doc.mse.dead))
    } else {
        None
    };
    let mut data = TargetData::default();
    data.mse = Some(Box::new(MseData { id, kind, dead }));
    let handle = rt.alloc_host_data(data)?;
    rt.new_host_object(realm, class, handle)
}

/// Fires the event `kind` of Media Source Extensions at `target`, and then
/// lets the document forget the wrappers that the event ended: the buffers
/// that a `removesourcebuffer` took, and a source that closed without an
/// object URL.
pub(crate) fn deliver(rt: &mut Runtime, target: MseTarget, kind: &'static str) -> VmResult<()> {
    reap(rt)?;
    let object = {
        let mse = &crate::state::state(rt)?.doc.mse;
        match target {
            MseTarget::Source(id) | MseTarget::Buffers(id) | MseTarget::ActiveBuffers(id) => {
                mse.sources.get(&id).copied()
            }
            MseTarget::Buffer(id) => mse.buffers.get(&id).map(|e| e.0),
        }
    };
    let object = match (target, object) {
        (MseTarget::Buffers(_) | MseTarget::ActiveBuffers(_), Some(source)) => {
            let index = usize::from(matches!(target, MseTarget::ActiveBuffers(_)));
            list_of(rt, source, index)?
        }
        (_, object) => object,
    };
    if let Some(object) = object {
        crate::events::fire_at_object(rt, object, g::EVENT, kind, false, Extra::None)?;
    }
    match (target, kind) {
        (MseTarget::Buffers(source), "removesourcebuffer") => forget_removed_buffers(rt, source)?,
        (MseTarget::Source(id), "sourceclose") => unpin_source(rt, id)?,
        _ => {}
    }
    Ok(())
}

/// The list `index` (0 `sourceBuffers`, 1 `activeSourceBuffers`) of the
/// source wrapper `source`, if it was made.
fn list_of(rt: &Runtime, source: Gc<Object>, index: usize) -> VmResult<Option<Gc<Object>>> {
    let Some((_, HostData::Generic(handle))) = rt.host_object(source.into()) else {
        return Ok(None);
    };
    let data = rt
        .heap()
        .generic::<TargetData>(handle)
        .map_err(swb_js::VmError::from)?;
    Ok(match data.mse.as_deref() {
        Some(MseData {
            kind: MseKind::Source { lists },
            ..
        }) => lists.get(index).copied().flatten(),
        _ => None,
    })
}

/// Forgets the buffer wrappers of `source` whose records were removed.
fn forget_removed_buffers(rt: &mut Runtime, source: MseId) -> VmResult<()> {
    let ids: Vec<MseId> = crate::state::state(rt)?
        .doc
        .mse
        .buffers
        .iter()
        .filter(|(_, (_, s))| *s == source)
        .map(|(id, _)| *id)
        .collect();
    for id in ids {
        if engine_mut(rt)?.source_buffer_info(id).removed {
            state_mut(rt)?.doc.mse.buffers.remove(&id);
        }
    }
    Ok(())
}

/// Lets the collector free the source wrapper `id` when it is closed and
/// has no object URL.
fn unpin_source(rt: &mut Runtime, id: MseId) -> VmResult<()> {
    if crate::state::state(rt)?.blob_urls.has_source(id) {
        return Ok(());
    }
    if engine_mut(rt)?.media_source_info(id).state == SourceState::Closed {
        state_mut(rt)?.doc.mse.sources.remove(&id);
    }
    Ok(())
}

/// `URL.createObjectURL(mediaSource)`: a Blob URL that names the source
/// (ADR 0048 section 1). The document keeps the source alive while the URL
/// exists.
pub(crate) fn create_object_url(cx: &mut Cx<'_>, source: Platform) -> b::Result<String> {
    reap(cx.rt)?;
    let id = source_id(cx.rt, source)?;
    let url = crate::file_api::new_blob_url(cx)?;
    if !crate::state::state(cx.rt)?
        .blob_urls
        .add_source(url.clone(), id)
    {
        log::warn!("a document has too many Blob URLs");
        return Err(Exception::dom(
            "QuotaExceededError",
            "Too many Blob URLs are in use.",
        ));
    }
    state_mut(cx.rt)?.doc.mse.sources.insert(id, source.object);
    engine_mut(cx.rt)?.media_source_url(id, &url);
    Ok(url)
}

/// `URL.revokeObjectURL(url)` of the source `id`'s URL.
pub(crate) fn url_revoked(cx: &mut Cx<'_>, id: MseId, url: &str) -> b::Result<()> {
    engine_mut(cx.rt)?.media_source_url_revoked(url);
    unpin_source(cx.rt, id)?;
    Ok(())
}

/// The command `command` of the source `id`.
fn source_command(cx: &mut Cx<'_>, id: MseId, command: SourceCommand) -> b::Result<Option<MseId>> {
    reap(cx.rt)?;
    engine_mut(cx.rt)?
        .media_source_command(id, command)
        .map_err(exception)
}

/// The command `command` of the buffer `this`.
fn buffer_command(cx: &mut Cx<'_>, this: Platform, command: SourceBufferCommand) -> b::Result<()> {
    reap(cx.rt)?;
    let id = buffer_id(cx.rt, this)?;
    engine_mut(cx.rt)?
        .source_buffer_command(id, command)
        .map_err(exception)
}

impl g::media_source::MediaSourceImpl for WebState {
    fn constructor(cx: &mut Cx<'_>) -> b::Result<Gc<Object>> {
        reap(cx.rt)?;
        let id = engine_mut(cx.rt)?.media_source_new();
        let dead = Rc::clone(&crate::state::state(cx.rt)?.doc.mse.dead);
        let mut data = TargetData::default();
        data.mse = Some(Box::new(MseData {
            id,
            kind: MseKind::Source {
                lists: [None, None],
            },
            dead: Some(dead),
        }));
        let handle = cx.rt.alloc_host_data(data)?;
        Ok(cx.new_instance::<WebState>(handle)?)
    }

    fn source_buffers(cx: &mut Cx<'_>, this: Platform) -> b::Result<Gc<Object>> {
        list(cx, this, false)
    }

    fn active_source_buffers(cx: &mut Cx<'_>, this: Platform) -> b::Result<Gc<Object>> {
        list(cx, this, true)
    }

    fn ready_state(cx: &mut Cx<'_>, this: Platform) -> b::Result<ReadyState> {
        let id = source_id(cx.rt, this)?;
        Ok(match engine_mut(cx.rt)?.media_source_info(id).state {
            SourceState::Closed => ReadyState::Closed,
            SourceState::Open => ReadyState::Open,
            SourceState::Ended => ReadyState::Ended,
        })
    }

    fn duration(cx: &mut Cx<'_>, this: Platform) -> b::Result<f64> {
        let id = source_id(cx.rt, this)?;
        Ok(engine_mut(cx.rt)?.media_source_info(id).duration)
    }

    fn set_duration(cx: &mut Cx<'_>, this: Platform, value: f64) -> b::Result<()> {
        let id = source_id(cx.rt, this)?;
        source_command(cx, id, SourceCommand::SetDuration(value)).map(|_| ())
    }

    /// `false`: swb has no Media Source Extensions in workers (Chromium:
    /// `true`; ADR 0048 section 1).
    fn can_construct_in_dedicated_worker(_cx: &mut Cx<'_>) -> b::Result<bool> {
        Ok(false)
    }

    fn add_source_buffer(cx: &mut Cx<'_>, this: Platform, type_: String) -> b::Result<Gc<Object>> {
        let id = source_id(cx.rt, this)?;
        if type_.is_empty() {
            return Err(Exception::type_error("The type provided is empty."));
        }
        let buffer = source_command(cx, id, SourceCommand::AddSourceBuffer(type_))?
            .ok_or_else(|| Exception::type_error("no SourceBuffer"))?;
        let realm = cx.realm();
        let object = new_wrapper(cx.rt, realm, g::SOURCE_BUFFER, buffer, MseKind::Buffer)?;
        state_mut(cx.rt)?
            .doc
            .mse
            .buffers
            .insert(buffer, (object, id));
        Ok(object)
    }

    fn remove_source_buffer(
        cx: &mut Cx<'_>,
        this: Platform,
        source_buffer: Platform,
    ) -> b::Result<()> {
        let id = source_id(cx.rt, this)?;
        let buffer = buffer_id(cx.rt, source_buffer)?;
        source_command(cx, id, SourceCommand::RemoveSourceBuffer(buffer)).map(|_| ())
    }

    fn end_of_stream(
        cx: &mut Cx<'_>,
        this: Platform,
        error: Option<EndOfStreamError>,
    ) -> b::Result<()> {
        let id = source_id(cx.rt, this)?;
        let kind = error.map(|e| match e {
            EndOfStreamError::Network => EndOfStreamKind::Network,
            EndOfStreamError::Decode => EndOfStreamKind::Decode,
        });
        source_command(cx, id, SourceCommand::EndOfStream(kind)).map(|_| ())
    }

    fn set_live_seekable_range(
        cx: &mut Cx<'_>,
        this: Platform,
        start: f64,
        end: f64,
    ) -> b::Result<()> {
        let id = source_id(cx.rt, this)?;
        source_command(cx, id, SourceCommand::SetLiveSeekableRange(start, end)).map(|_| ())
    }

    fn clear_live_seekable_range(cx: &mut Cx<'_>, this: Platform) -> b::Result<()> {
        let id = source_id(cx.rt, this)?;
        source_command(cx, id, SourceCommand::ClearLiveSeekableRange).map(|_| ())
    }

    fn is_type_supported(cx: &mut Cx<'_>, type_: String) -> b::Result<bool> {
        Ok(engine_mut(cx.rt)?.media_source_type_supported(&type_))
    }
}

/// `sourceBuffers` (or `activeSourceBuffers`) of the source `this`: the
/// same object on every read.
fn list(cx: &mut Cx<'_>, this: Platform, active: bool) -> b::Result<Gc<Object>> {
    let id = source_id(cx.rt, this)?;
    let index = usize::from(active);
    if let Some(list) = list_of(cx.rt, this.object, index)? {
        return Ok(list);
    }
    let realm = cx.realm();
    let list = new_wrapper(
        cx.rt,
        realm,
        g::SOURCE_BUFFER_LIST,
        id,
        MseKind::List { active },
    )?;
    let data = b::glue::generic_data_mut::<TargetData>(cx.rt, this)?;
    if let Some(MseData {
        kind: MseKind::Source { lists },
        ..
    }) = data.mse.as_deref_mut()
        && let Some(slot) = lists.get_mut(index)
    {
        *slot = Some(list);
    }
    Ok(list)
}

impl g::source_buffer::SourceBufferImpl for WebState {
    fn mode(cx: &mut Cx<'_>, this: Platform) -> b::Result<AppendMode> {
        let id = buffer_id(cx.rt, this)?;
        Ok(if engine_mut(cx.rt)?.source_buffer_info(id).sequence {
            AppendMode::Sequence
        } else {
            AppendMode::Segments
        })
    }

    fn set_mode(cx: &mut Cx<'_>, this: Platform, value: AppendMode) -> b::Result<()> {
        let sequence = value == AppendMode::Sequence;
        buffer_command(cx, this, SourceBufferCommand::SetSequence(sequence))
    }

    fn updating(cx: &mut Cx<'_>, this: Platform) -> b::Result<bool> {
        let id = buffer_id(cx.rt, this)?;
        Ok(engine_mut(cx.rt)?.source_buffer_info(id).updating)
    }

    fn buffered(cx: &mut Cx<'_>, this: Platform) -> b::Result<Gc<Object>> {
        let id = buffer_id(cx.rt, this)?;
        let ranges = engine_mut(cx.rt)?
            .source_buffer_buffered(id)
            .map_err(exception)?;
        let realm = cx.realm();
        Ok(crate::media_element::new_ranges(cx.rt, realm, ranges)?)
    }

    fn timestamp_offset(cx: &mut Cx<'_>, this: Platform) -> b::Result<f64> {
        let id = buffer_id(cx.rt, this)?;
        Ok(engine_mut(cx.rt)?.source_buffer_info(id).timestamp_offset)
    }

    fn set_timestamp_offset(cx: &mut Cx<'_>, this: Platform, value: f64) -> b::Result<()> {
        buffer_command(cx, this, SourceBufferCommand::SetTimestampOffset(value))
    }

    fn append_window_start(cx: &mut Cx<'_>, this: Platform) -> b::Result<f64> {
        let id = buffer_id(cx.rt, this)?;
        Ok(engine_mut(cx.rt)?.source_buffer_info(id).window_start)
    }

    fn set_append_window_start(cx: &mut Cx<'_>, this: Platform, value: f64) -> b::Result<()> {
        buffer_command(cx, this, SourceBufferCommand::SetWindowStart(value))
    }

    fn append_window_end(cx: &mut Cx<'_>, this: Platform) -> b::Result<f64> {
        let id = buffer_id(cx.rt, this)?;
        Ok(engine_mut(cx.rt)?.source_buffer_info(id).window_end)
    }

    fn set_append_window_end(cx: &mut Cx<'_>, this: Platform, value: f64) -> b::Result<()> {
        buffer_command(cx, this, SourceBufferCommand::SetWindowEnd(value))
    }

    /// `appendBuffer(data)`: the bytes are copied (the buffer stays
    /// attached, as in Chromium).
    fn append_buffer(cx: &mut Cx<'_>, this: Platform, data: Gc<Object>) -> b::Result<()> {
        let id = buffer_id(cx.rt, this)?;
        let info = engine_mut(cx.rt)?.source_buffer_info(id);
        let (buffer, offset, length) = crate::text_codec::byte_range(cx.rt, data)?;
        // The checks before the copy: a removed or busy buffer, and a size
        // that the buffer's quota cannot take.
        if !info.removed && !info.updating && length > info.quota {
            return Err(Exception::dom(
                "QuotaExceededError",
                "The SourceBuffer is full, and cannot free space to append additional buffers.",
            ));
        }
        let bytes = if info.removed || info.updating {
            Vec::new()
        } else {
            cx.rt.buffer_range(buffer, offset, length)?
        };
        buffer_command(cx, this, SourceBufferCommand::Append(bytes))
    }

    fn abort(cx: &mut Cx<'_>, this: Platform) -> b::Result<()> {
        buffer_command(cx, this, SourceBufferCommand::Abort)
    }

    fn change_type(cx: &mut Cx<'_>, this: Platform, type_: String) -> b::Result<()> {
        buffer_id(cx.rt, this)?;
        if type_.is_empty() {
            return Err(Exception::type_error("The type provided is empty."));
        }
        buffer_command(cx, this, SourceBufferCommand::ChangeType(type_))
    }

    fn remove(cx: &mut Cx<'_>, this: Platform, start: f64, end: f64) -> b::Result<()> {
        buffer_command(cx, this, SourceBufferCommand::Remove(start, end))
    }
}

/// The ids of a list's buffers.
fn list_ids(cx: &mut Cx<'_>, this: Platform) -> b::Result<Vec<MseId>> {
    let (id, &MseKind::List { active }) = record(cx.rt, this)? else {
        return Err(Exception::type_error("Illegal invocation"));
    };
    let info = engine_mut(cx.rt)?.media_source_info(id);
    Ok(if active { info.active } else { info.buffers })
}

impl g::source_buffer_list::SourceBufferListImpl for WebState {
    fn length(cx: &mut Cx<'_>, this: Platform) -> b::Result<u32> {
        Ok(u32::try_from(list_ids(cx, this)?.len()).unwrap_or(u32::MAX))
    }

    fn index_count(cx: &mut Cx<'_>, this: Platform) -> b::Result<u32> {
        Self::length(cx, this)
    }

    fn indexed_getter(cx: &mut Cx<'_>, this: Platform, index: u32) -> b::Result<Gc<Object>> {
        let ids = list_ids(cx, this)?;
        let id = usize::try_from(index)
            .ok()
            .and_then(|i| ids.get(i))
            .copied()
            .ok_or_else(|| Exception::type_error("index out of range"))?;
        crate::state::state(cx.rt)?
            .doc
            .mse
            .buffers
            .get(&id)
            .map(|e| e.0)
            .ok_or_else(|| Exception::type_error("the SourceBuffer is gone"))
    }
}
