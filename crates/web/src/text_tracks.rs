//! Text tracks for scripts (M15 step 4a, ADR 0048 section 9 and its
//! implementation notes; HTML "timed text tracks",
//! <https://html.spec.whatwg.org/multipage/media.html#timed-text-tracks>, and
//! WebVTT's API, <https://w3c.github.io/webvtt/#api>): `TextTrackList`,
//! `TextTrack`, `TextTrackCueList`, `TextTrackCue`, `VTTCue`, `TrackEvent`,
//! `HTMLTrackElement`'s members and `HTMLMediaElement.addTextTrack()`, with
//! the loading of `track` elements.
//!
//! **State.** The records live in the document's state ([`TextTracks`]), in
//! `Rc` cells that the wrappers hold too: a `TextTrack` wrapper holds its
//! [`TrackRec`], a `VTTCue` wrapper its [`CueRec`] (a cue that is in no track
//! keeps its data there), so a cue moves between tracks without copying. The
//! cues of a loaded file get a wrapper the first time a script reads them.
//! ADR 0048 section 9 put the records in the engine; they are here because
//! the Blob URLs, the cue objects and the events are all in the bindings, and
//! because step 4b gives the engine only the cue times (a call that it makes
//! from here). The decision is in the ADR's implementation notes.
//!
//! **Which tracks a media element has.** The list is the `track` children
//! of the media element in tree order, then the tracks of `addTextTrack()`.
//! [`sync`] makes the list match the DOM: a script's read of the list, of
//! `HTMLTrackElement.track`, and the engine's note that a `track` child
//! changed (`MediaTask::SyncTracks`, `media_element.rs`) run it. It queues the
//! `addtrack` and `removetrack` events as tasks, and one task for the
//! `default` attribute.
//!
//! **Lifetime.** A wrapper holds its record; a record holds its wrapper as a
//! handle that the wrapper's drop clears, and the cue wrappers of a track are
//! traced from the track. A record is never borrowed across a call that can
//! make an object (the collector traces records with `try_borrow`).
//!
//! **Cues on the media clock** (M15 step 4b, `text_tracks/clock.rs`). The cues of a track are in a [`TrackCues`] (`cue_timeline.rs`),
//! which keeps their order, their active flags and the next boundary. The
//! engine reads the boundary of the enabled tracks of a media element
//! (`media_set_cues`), wakes for it and queues `MediaTask::Cues`;
//! [`cues_task`] then runs HTML "time marches on": it moves the flags to the
//! playback position and fires the `enter`, `exit` and `cuechange` events. A
//! change of a cue, of a mode or of a loaded file moves the flags at once
//! (`activeCues` shows it) and fires `enter` and `cuechange` later, in a task.
//!
//! **Cost on the page thread.** The parse of a file runs in the task of the
//! fetch (`webvtt.rs`: linear in the file, at most 4 MiB and 100,000 cues),
//! and the load of the cues into a [`TrackCues`] is linear too. [`sync`]
//! visits the children of the media element once per change of the tree. A
//! boundary, a seek and a change of one cue cost O(T log n + k log k) for T
//! enabled tracks of n cues and k cues that change (`cue_timeline.rs`).

mod clock;

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::rc::{Rc, Weak};

use swb_dom::{Attribute, Document, ElementData, LocalName, NodeData, NodeId, QualName, ns};
use swb_js::{Gc, Object, Runtime, Tracer, Value, VmResult};

use crate::bindings::{self as b, Cx, Exception, Platform};
use crate::cue_timeline::{Change, CueId, Span, TrackCues};
use crate::event_loop::{Task, queue_task};
use crate::events::{Extra, TargetData};
use crate::generated as g;
use crate::generated::types::{TextTrackKind, TextTrackMode};
use crate::state::{
    Slot, WebState, dom, dom_mut, engine_mut, set_side_object, side_object, state_mut,
};
use crate::webvtt::{self, Cue, CueNode, Line, Tag};
pub(crate) use clock::cues_task;
use clock::{advance, finish, fire_task, note_enters, prepare, reconcile, retime};

/// The most text tracks that one media element has.
pub(crate) const MAX_TRACKS: usize = 256;

/// The most `change` events of one media element's track list that wait
/// for their task (the bound of the media element's events, ADR 0047
/// section 10).
const MAX_QUEUED_CHANGES: usize = 65_536;

/// The most `addtrack` and `removetrack` events of one media element's
/// track list that wait for their task (one count for both kinds; M15 step
/// 7b1 review). A page that adds and removes `track` elements in one task
/// loses the events past it; the list itself stays right.
const MAX_QUEUED_LIST_EVENTS: usize = 65_536;

/// The `enter` and `exit` events of the cues of one media element that wait
/// for their task: at most this many above two per cue of the element's
/// tracks ([`pending_limit`]). One update of the position gives a cue at
/// most an `enter` and an `exit`, so a page whose cues all enter at once
/// (100,000 cues with one start) gets every event; a page that retimes an
/// active cue in a loop loses the events past the limit (the `activeCues`
/// lists and the flags of the cues are not events and stay right, and the
/// `cuechange` events still fire for the tracks that lost an event:
/// [`MediaTracks::overflow`]).
const MAX_PENDING_CUE_EVENTS: usize = 65_536;

/// The limit of the waiting `enter` and `exit` events of a media element
/// with `tracks` (see [`MAX_PENDING_CUE_EVENTS`]).
fn pending_limit(tracks: &[TrackRef]) -> usize {
    let cues: usize = tracks.iter().map(|t| t.borrow().cues.len()).sum();
    MAX_PENDING_CUE_EVENTS.saturating_add(cues.saturating_mul(2))
}

/// A track record.
pub(crate) type TrackRef = Rc<RefCell<TrackRec>>;
/// A cue record.
pub(crate) type CueRef = Rc<RefCell<CueRec>>;

/// The data of a cue and where it is.
#[derive(Debug)]
pub(crate) struct CueRec {
    /// The cue's values.
    pub(crate) cue: Cue,
    /// The creation number: the cue's id in a [`TrackCues`] and the last key
    /// of the cue order.
    serial: CueId,
    /// The track whose list has the cue.
    track: Weak<RefCell<TrackRec>>,
    /// The cue's wrapper, if it has one (the wrapper's drop clears it).
    wrapper: Option<Gc<Object>>,
}

/// A text track.
#[derive(Debug)]
pub(crate) struct TrackRec {
    /// The key in [`TextTracks::ids`] and in the tasks.
    id: u64,
    /// The media element whose list has the track.
    media: Option<NodeId>,
    /// The `track` element of the track, if it has one.
    element: Option<NodeId>,
    /// `kind`, `label`, `language` and `id` of a track without element
    /// (`addTextTrack()`); an element's track reads its attributes.
    kind: TextTrackKind,
    label: String,
    language: String,
    mode: TextTrackMode,
    /// `readyState` of the `track` element: 0 none, 1 loading, 2 loaded, 3
    /// error.
    ready_state: u16,
    /// True once a load was queued (a track loads once).
    load_queued: bool,
    /// The cues in cue order, with their active flags while the track is
    /// enabled in a media element.
    cues: TrackCues<CueRef>,
    /// The wrapper objects that were made.
    wrapper: Option<Gc<Object>>,
    cue_list: Option<Gc<Object>>,
    active_list: Option<Gc<Object>>,
}

/// The tracks of one media element.
#[derive(Debug, Default)]
struct MediaTracks {
    /// The tracks of the `track` children, in tree order.
    element_tracks: Vec<TrackRef>,
    /// The tracks that `addTextTrack()` made.
    added: Vec<TrackRef>,
    /// The structure generation of the DOM at the last [`sync`].
    synced_at: Option<u64>,
    /// The task of the `default` attributes waits.
    defaults_pending: bool,
    /// The events of cues that wait for their task ([`flush`]).
    pending: Vec<Pending>,
    /// The task that fires them is queued.
    fire_queued: bool,
    /// What the engine was told last: a track is enabled, the next boundary.
    sent: Option<(bool, Option<i64>)>,
    /// The waiting events are fired by the engine's next `CueCause::Fire`
    /// task, which comes after the `pause` event of a `pauseOnExit` cue
    /// ([`advance`]).
    held: bool,
    /// The `change` events of the list that wait for their task (at most
    /// [`MAX_QUEUED_CHANGES`]).
    changes_queued: usize,
    /// The warning about the bound was logged.
    changes_warned: bool,
    /// The `addtrack` and `removetrack` events that wait (at most
    /// [`MAX_QUEUED_LIST_EVENTS`]) and the warning about the bound.
    list_events_queued: usize,
    list_events_warned: bool,
    /// The tracks that lost an `enter` or `exit` to
    /// [`MAX_PENDING_CUE_EVENTS`]: they still get their `cuechange`.
    overflow: HashSet<u64>,
    /// The warning about that bound was logged.
    pending_warned: bool,
}

impl MediaTracks {
    /// Adds events of cues to the waiting ones, up to `limit`
    /// ([`pending_limit`]); the track of a dropped event is noted.
    fn push_pending(&mut self, events: impl IntoIterator<Item = Pending>, limit: usize) {
        for event in events {
            if self.pending.len() >= limit {
                if !std::mem::replace(&mut self.pending_warned, true) {
                    log::warn!(
                        "more than {limit} enter and exit events of cues wait: the others are dropped"
                    );
                }
                self.overflow.insert(event.track);
            } else {
                self.pending.push(event);
            }
        }
    }
}

/// An `enter` or `exit` of a cue of the track with the id `track`.
#[derive(Debug)]
struct Pending {
    track: u64,
    change: Change<CueRef>,
}

/// The text tracks of a document.
#[derive(Debug, Default)]
pub(crate) struct TextTracks {
    medias: HashMap<NodeId, MediaTracks>,
    /// The record of each `track` element that has one.
    elements: HashMap<NodeId, TrackRef>,
    /// The tracks that are in a list, or left it and wait for `removetrack`.
    ids: HashMap<u64, TrackRef>,
    /// The loader's requests of tracks: its id, the track's.
    fetches: HashMap<u64, u64>,
    next_id: u64,
    /// The creation number of the next cue.
    next_cue: CueId,
}

impl TextTracks {
    /// Adds the elements that wait for an event or a load.
    pub(crate) fn waiting_nodes(&self, nodes: &mut HashSet<NodeId>) {
        for (media, tracks) in &self.medias {
            if tracks.defaults_pending
                || tracks.fire_queued
                || !tracks.pending.is_empty()
                || tracks.changes_queued > 0
                || tracks.list_events_queued > 0
            {
                nodes.insert(*media);
            }
        }
        for track in self.ids.values() {
            if let Ok(track) = track.try_borrow()
                && track.load_queued
                && track.ready_state < 2
            {
                nodes.extend(track.media.iter().chain(&track.element));
            }
        }
    }

    /// Drops the tracks of the elements that left the arena.
    pub(crate) fn drop_gone(&mut self, dom: &Document) {
        self.medias.retain(|media, _| dom.has(*media));
        self.elements.retain(|element, _| dom.has(*element));
        self.ids.retain(|_, track| {
            track
                .try_borrow()
                .map_or(true, |track| track.media.is_none_or(|media| dom.has(media)))
        });
    }

    /// Reports the wrappers to the collector.
    pub(crate) fn trace(&self, tracer: &mut Tracer<'_>) {
        for track in self.ids.values().chain(self.elements.values()) {
            trace_track(track, tracer);
        }
    }

    /// The track of the loader's request `fetch`, once.
    pub(crate) fn take_fetch(&mut self, fetch: u64) -> Option<u64> {
        self.fetches.remove(&fetch)
    }
}

/// Reports the wrappers of a track and of its cues.
fn trace_track(track: &TrackRef, tracer: &mut Tracer<'_>) {
    let Ok(rec) = track.try_borrow() else {
        return;
    };
    for object in [rec.wrapper, rec.cue_list, rec.active_list]
        .into_iter()
        .flatten()
    {
        tracer.object(object);
    }
    for cue in rec.cues.unordered_payloads() {
        if let Ok(cue) = cue.try_borrow()
            && let Some(object) = cue.wrapper
        {
            tracer.object(object);
        }
    }
}

/// What a wrapper of this module is.
#[derive(Debug)]
pub(crate) enum TrackData {
    /// `textTracks` of a media element.
    List(NodeId),
    /// A `TextTrack`.
    Track(TrackRef),
    /// `cues` (or `activeCues` with `active`) of a track.
    CueList { track: TrackRef, active: bool },
    /// A `VTTCue`.
    Cue(CueRef),
}

impl TrackData {
    /// Reports the objects that the wrapper keeps alive.
    pub(crate) fn trace(&self, tracer: &mut Tracer<'_>) {
        match self {
            TrackData::Track(track) | TrackData::CueList { track, .. } => {
                trace_track(track, tracer);
            }
            TrackData::List(_) | TrackData::Cue(_) => {}
        }
    }
}

impl Drop for TrackData {
    /// The record forgets the wrapper that the collector frees.
    fn drop(&mut self) {
        match self {
            TrackData::Track(track) => {
                if let Ok(mut rec) = track.try_borrow_mut() {
                    rec.wrapper = None;
                }
            }
            TrackData::CueList { track, active } => {
                if let Ok(mut rec) = track.try_borrow_mut() {
                    if *active {
                        rec.active_list = None;
                    } else {
                        rec.cue_list = None;
                    }
                }
            }
            TrackData::Cue(cue) => {
                if let Ok(mut rec) = cue.try_borrow_mut() {
                    rec.wrapper = None;
                }
            }
            TrackData::List(_) => {}
        }
    }
}

/// The tasks of this module (`event_loop::Task::TextTrack`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum TrackTask {
    /// `addtrack` or `removetrack` at the list of `media`, for the track.
    ListEvent {
        media: NodeId,
        kind: &'static str,
        track: u64,
    },
    /// `change` at the list of the media element.
    Change(NodeId),
    /// `load` or `error` at a `track` element.
    ElementEvent { node: NodeId, kind: &'static str },
    /// Start the fetch of a track.
    StartLoad(u64),
    /// Apply the `default` attribute of the tracks of a media element.
    Defaults(NodeId),
    /// Fire the `enter`, `exit` and `cuechange` events that a change of a
    /// cue, a mode or a load left for the media element.
    Fire(NodeId),
}

impl TrackTask {
    /// The element that the task names. A load names its track, whose element
    /// [`TextTracks::waiting_nodes`] gives.
    pub(crate) fn node(self) -> Option<NodeId> {
        match self {
            TrackTask::ListEvent { media: node, .. }
            | TrackTask::Change(node)
            | TrackTask::ElementEvent { node, .. }
            | TrackTask::Defaults(node)
            | TrackTask::Fire(node) => Some(node),
            TrackTask::StartLoad(_) => None,
        }
    }
}

/// Runs a task of this module.
pub(crate) fn run_task(rt: &mut Runtime, task: TrackTask) -> VmResult<()> {
    match task {
        TrackTask::ListEvent { media, kind, track } => list_event_task(rt, media, kind, track),
        TrackTask::Change(media) => run_change(rt, media),
        TrackTask::ElementEvent { node, kind } => crate::scripts::fire_at_element(rt, node, kind),
        TrackTask::StartLoad(track) => start_load(rt, track),
        TrackTask::Defaults(media) => run_defaults(rt, media),
        TrackTask::Fire(media) => fire_task(rt, media),
    }
}

fn queue(rt: &mut Runtime, task: TrackTask) -> VmResult<()> {
    queue_task(rt, Task::TextTrack(task))
}

// ----- Records -----

fn store(rt: &Runtime) -> VmResult<&TextTracks> {
    Ok(&crate::state::state(rt)?.doc.text_tracks)
}

fn store_mut(rt: &mut Runtime) -> VmResult<&mut TextTracks> {
    Ok(&mut state_mut(rt)?.doc.text_tracks)
}

fn new_rec(store: &mut TextTracks, element: Option<NodeId>, kind: TextTrackKind) -> TrackRef {
    store.next_id += 1;
    Rc::new(RefCell::new(TrackRec {
        id: store.next_id,
        media: None,
        element,
        kind,
        label: String::new(),
        language: String::new(),
        mode: TextTrackMode::Disabled,
        ready_state: 0,
        load_queued: false,
        cues: TrackCues::new(),
        wrapper: None,
        cue_list: None,
        active_list: None,
    }))
}

/// The attribute `name` of the element `node`.
fn attribute(rt: &Runtime, node: NodeId, name: &str) -> VmResult<Option<String>> {
    Ok(dom(rt)?
        .element(node)
        .and_then(|e| e.attr(name))
        .map(str::to_owned))
}

/// The `kind` of a `track` element: missing `subtitles`, an unknown value
/// `metadata` (HTML "kind" attribute; Chromium, measured).
fn element_kind(value: Option<&str>) -> TextTrackKind {
    match value.map(str::to_ascii_lowercase).as_deref() {
        None | Some("" | "subtitles") => TextTrackKind::Subtitles,
        Some("captions") => TextTrackKind::Captions,
        Some("descriptions") => TextTrackKind::Descriptions,
        Some("chapters") => TextTrackKind::Chapters,
        Some(_) => TextTrackKind::Metadata,
    }
}

/// The record of the `track` element `element`, made at its first use.
fn element_rec(rt: &mut Runtime, element: NodeId) -> VmResult<TrackRef> {
    if let Some(rec) = store(rt)?.elements.get(&element) {
        return Ok(Rc::clone(rec));
    }
    let kind = element_kind(attribute(rt, element, "kind")?.as_deref());
    let store = store_mut(rt)?;
    let rec = new_rec(store, Some(element), kind);
    store.elements.insert(element, Rc::clone(&rec));
    Ok(rec)
}

/// The `track` children of `media`, in tree order; at most [`MAX_TRACKS`] + 1.
fn track_children(rt: &Runtime, media: NodeId) -> VmResult<Vec<NodeId>> {
    let dom = dom(rt)?;
    Ok(std::iter::successors(dom.first_element_child(media), |&c| {
        dom.next_sibling_element(c)
    })
    .filter(|&c| dom.is_html_element(c, &swb_dom::local_name!("track")))
    .take(MAX_TRACKS + 1)
    .collect())
}

/// The tracks of the list of `media`, in order. The caller synchronized.
fn list_tracks(rt: &Runtime, media: NodeId) -> VmResult<Vec<TrackRef>> {
    Ok(store(rt)?.medias.get(&media).map_or_else(Vec::new, |m| {
        m.element_tracks.iter().chain(&m.added).cloned().collect()
    }))
}

/// Makes the list of `media` match its `track` children (HTML "the list of
/// text tracks": the elements' tracks in tree order, then the added ones).
/// New tracks queue `addtrack`, removed ones `removetrack`; a new track with
/// a mode starts its load, and one `default` task follows.
pub(crate) fn sync(rt: &mut Runtime, media: NodeId) -> VmResult<()> {
    let generation = dom(rt)?.structure_generation();
    if store(rt)?
        .medias
        .get(&media)
        .is_some_and(|m| m.synced_at == Some(generation))
    {
        return Ok(());
    }
    let children = track_children(rt, media)?;
    let added_count = store(rt)?.medias.get(&media).map_or(0, |m| m.added.len());
    let room = MAX_TRACKS.saturating_sub(added_count);
    if children.len() > room {
        log::warn!(
            "a media element has more than {MAX_TRACKS} text tracks: the others are ignored"
        );
    }
    let children = &children[..children.len().min(room)];
    let mut recs = Vec::with_capacity(children.len());
    for &child in children {
        recs.push(element_rec(rt, child)?);
    }
    let old: Vec<TrackRef> = {
        let m = store_mut(rt)?.medias.entry(media).or_default();
        m.synced_at = Some(generation);
        std::mem::replace(&mut m.element_tracks, recs.clone())
    };
    let mut events = Vec::new();
    for track in &old {
        if !recs.iter().any(|r| Rc::ptr_eq(r, track)) {
            let mut rec = track.borrow_mut();
            // A track in another list already (`join_list`) stays there.
            if rec.media == Some(media) {
                rec.media = None;
                rec.cues.disable();
            }
            events.push((media, "removetrack", rec.id));
        }
    }
    let mut started = Vec::new();
    let mut any_added = false;
    for track in &recs {
        if !old.iter().any(|o| Rc::ptr_eq(o, track)) {
            join_list(rt, media, track, &mut events, &mut started)?;
            any_added = true;
        }
    }
    // The media elements whose tracks changed: their cues follow.
    let mut touched: Vec<NodeId> = events.iter().map(|e| e.0).collect();
    touched.sort_unstable();
    touched.dedup();
    for (list, kind, track) in events {
        queue_list_event(rt, list, kind, track)?;
    }
    for track in started {
        queue(rt, TrackTask::StartLoad(track))?;
    }
    if any_added {
        let m = store_mut(rt)?.medias.entry(media).or_default();
        if !std::mem::replace(&mut m.defaults_pending, true) {
            queue(rt, TrackTask::Defaults(media))?;
        }
    }
    for node in touched {
        reconcile(rt, node)?;
    }
    Ok(())
}

/// A list event to queue: the media element, `addtrack` or `removetrack`,
/// the track.
type ListEvent = (NodeId, &'static str, u64);

/// Puts the new `track` in the list of `media`, and queues its load if it
/// has a mode. A track that is still in the list of another media element
/// (it moved there, and that list was not synchronized since) leaves that
/// list first: `removetrack` there comes before `addtrack` here, as in
/// Chromium (measured: also when a script reads the new list first).
fn join_list(
    rt: &mut Runtime,
    media: NodeId,
    track: &TrackRef,
    events: &mut Vec<ListEvent>,
    started: &mut Vec<u64>,
) -> VmResult<()> {
    let (id, previous) = {
        let mut rec = track.borrow_mut();
        let previous = rec.media.filter(|&m| m != media);
        rec.media = Some(media);
        // Flags for the clock of another media element are stale here.
        rec.cues.disable();
        if rec.mode != TextTrackMode::Disabled && !rec.load_queued {
            rec.load_queued = true;
            started.push(rec.id);
        }
        (rec.id, previous)
    };
    let store = store_mut(rt)?;
    if let Some(other) = previous {
        if let Some(m) = store.medias.get_mut(&other) {
            m.element_tracks.retain(|r| !Rc::ptr_eq(r, track));
        }
        events.push((other, "removetrack", id));
    }
    events.push((media, "addtrack", id));
    store.ids.insert(id, Rc::clone(track));
    Ok(())
}

/// Queues a list event of `media`. A list keeps at most
/// [`MAX_QUEUED_LIST_EVENTS`] of them waiting; the others are dropped (one
/// warning per media element), but a dropped `removetrack` still forgets
/// its track, so that the records do not pile up either.
fn queue_list_event(
    rt: &mut Runtime,
    media: NodeId,
    kind: &'static str,
    track: u64,
) -> VmResult<()> {
    let m = store_mut(rt)?.medias.entry(media).or_default();
    if m.list_events_queued >= MAX_QUEUED_LIST_EVENTS {
        if !std::mem::replace(&mut m.list_events_warned, true) {
            log::warn!(
                "more than {MAX_QUEUED_LIST_EVENTS} addtrack and removetrack events of text tracks wait: the others are dropped"
            );
        }
        if kind == "removetrack" {
            forget_removed(rt, track)?;
        }
        return Ok(());
    }
    m.list_events_queued += 1;
    queue(rt, TrackTask::ListEvent { media, kind, track })
}

/// The task of a list event: fires it, and forgets a removed track that is
/// in no list (not one that moved to another media element's list).
fn list_event_task(
    rt: &mut Runtime,
    media: NodeId,
    kind: &'static str,
    track: u64,
) -> VmResult<()> {
    if let Some(m) = store_mut(rt)?.medias.get_mut(&media) {
        m.list_events_queued = m.list_events_queued.saturating_sub(1);
    }
    let Some(rec) = store(rt)?.ids.get(&track).cloned() else {
        return Ok(());
    };
    fire_list_event(rt, media, kind, Some(&rec))?;
    if kind == "removetrack" {
        forget_removed(rt, track)?;
    }
    Ok(())
}

/// Forgets the record of a removed track that is in no list.
fn forget_removed(rt: &mut Runtime, track: u64) -> VmResult<()> {
    let Some(rec) = store(rt)?.ids.get(&track).cloned() else {
        return Ok(());
    };
    let (in_list, element, has_wrapper) = {
        let r = rec.borrow();
        (r.media.is_some(), r.element, r.wrapper.is_some())
    };
    if !in_list {
        let store = store_mut(rt)?;
        store.ids.remove(&track);
        if let Some(element) = element
            && !has_wrapper
        {
            store.elements.remove(&element);
        }
    }
    Ok(())
}

/// Fires `kind` at the list of `media`: a `TrackEvent` for `addtrack` and
/// `removetrack`. A list that no script read has no listener.
fn fire_list_event(
    rt: &mut Runtime,
    media: NodeId,
    kind: &str,
    track: Option<&TrackRef>,
) -> VmResult<()> {
    let Some(list) = side_object(rt, media, Slot::TextTracks)? else {
        return Ok(());
    };
    match track {
        Some(track) => {
            let realm = crate::state::doc_realm(rt)?;
            let wrapper = track_wrapper(rt, realm, track)?;
            let extra = Extra::Other(Box::new(crate::events::misc::Other::Track {
                track: Some(wrapper),
            }));
            crate::events::fire_at_object(rt, list, g::TRACK_EVENT, kind, false, extra)?;
        }
        None => {
            crate::events::fire_at_object(rt, list, g::EVENT, kind, false, Extra::None)?;
        }
    }
    Ok(())
}

/// Queues a `change` event of the list of `media`. Each change of a mode
/// queues one (measured: two changes in one task gave two events; the
/// specification joins them). A list keeps at most [`MAX_QUEUED_CHANGES`]
/// of them waiting: a script that flips a mode in a loop (8 million flips
/// in 3 s, 150 bytes each) would otherwise grow the queue without bound;
/// the other changes are dropped, and the events that wait still tell a
/// listener to read the state (M15 step 7b1).
fn queue_change(rt: &mut Runtime, media: NodeId) -> VmResult<()> {
    let m = store_mut(rt)?.medias.entry(media).or_default();
    if m.changes_queued >= MAX_QUEUED_CHANGES {
        if !std::mem::replace(&mut m.changes_warned, true) {
            log::warn!(
                "more than {MAX_QUEUED_CHANGES} change events of text tracks wait: the others are dropped"
            );
        }
        return Ok(());
    }
    m.changes_queued += 1;
    queue(rt, TrackTask::Change(media))
}

/// The task of a queued `change` event.
fn run_change(rt: &mut Runtime, media: NodeId) -> VmResult<()> {
    if let Some(m) = store_mut(rt)?.medias.get_mut(&media) {
        m.changes_queued = m.changes_queued.saturating_sub(1);
    }
    fire_list_event(rt, media, "change", None)
}

/// The task of the `default` attribute: the first track with it becomes
/// `hidden` (kind `metadata`) or `showing`, if no track of the element is
/// enabled (measured: of three tracks, two with `default`, only the first
/// became `showing`).
fn run_defaults(rt: &mut Runtime, media: NodeId) -> VmResult<()> {
    if let Some(m) = store_mut(rt)?.medias.get_mut(&media) {
        m.defaults_pending = false;
    }
    let tracks = list_tracks(rt, media)?;
    if tracks
        .iter()
        .any(|t| t.borrow().mode != TextTrackMode::Disabled)
    {
        return Ok(());
    }
    for track in &tracks {
        let Some(element) = track.borrow().element else {
            continue;
        };
        if attribute(rt, element, "default")?.is_none() {
            continue;
        }
        let kind = element_kind(attribute(rt, element, "kind")?.as_deref());
        let mode = if kind == TextTrackKind::Metadata {
            TextTrackMode::Hidden
        } else {
            TextTrackMode::Showing
        };
        return set_mode(rt, track, mode);
    }
    Ok(())
}

/// Sets the mode of a track: a change queues the `change` event, and a mode
/// other than `disabled` starts the load of a `track` element once.
fn set_mode(rt: &mut Runtime, track: &TrackRef, mode: TextTrackMode) -> VmResult<()> {
    let (media, start) = {
        let mut rec = track.borrow_mut();
        if rec.mode == mode {
            return Ok(());
        }
        rec.mode = mode;
        let start = mode != TextTrackMode::Disabled
            && rec.element.is_some()
            && rec.media.is_some()
            && !rec.load_queued;
        rec.load_queued |= start;
        (rec.media, start.then_some(rec.id))
    };
    if let Some(media) = media {
        queue_change(rt, media)?;
    }
    if let Some(id) = start {
        queue(rt, TrackTask::StartLoad(id))?;
    }
    // The cues get their flags (or lose them) with the mode.
    if let Some(media) = media {
        reconcile(rt, media)?;
    }
    Ok(())
}

// ----- Loading -----

/// The task that starts the fetch of a track's file (HTML "start the track
/// processing model": the fetch has the CORS mode of the media element's
/// `crossorigin` attribute; without one a request to another origin fails).
fn start_load(rt: &mut Runtime, id: u64) -> VmResult<()> {
    let Some(track) = store(rt)?.ids.get(&id).cloned() else {
        return Ok(());
    };
    let (element, media) = {
        let rec = track.borrow();
        if rec.mode == TextTrackMode::Disabled || rec.ready_state != 0 {
            return Ok(());
        }
        (rec.element, rec.media)
    };
    let (Some(element), Some(media)) = (element, media) else {
        return Ok(());
    };
    let src = attribute(rt, element, "src")?.unwrap_or_default();
    let crossorigin = attribute(rt, media, "crossorigin")?;
    let url = if src.is_empty() {
        None
    } else {
        engine_mut(rt)?
            .parse_url(&src)
            .and_then(|u| swb_net::Url::parse(&u).ok())
    };
    let started = match url {
        Some(url) => {
            let mut request = swb_net::Request::get(url, swb_net::Destination::Track);
            match crossorigin {
                None => request.mode = swb_net::RequestMode::SameOrigin,
                Some(value) => {
                    request.mode = swb_net::RequestMode::Cors;
                    request.credentials = if value.eq_ignore_ascii_case("use-credentials") {
                        swb_net::CredentialsMode::Include
                    } else {
                        swb_net::CredentialsMode::SameOrigin
                    };
                }
            }
            request.exposed_to_script = true;
            crate::fetch::start_request(rt, request, "track")?
        }
        None => None,
    };
    match started {
        Some(fetch) => {
            track.borrow_mut().ready_state = 1;
            store_mut(rt)?.fetches.insert(fetch, id);
            Ok(())
        }
        None => finish_load(rt, &track, None),
    }
}

/// The loader's answer for a track's request (`fetch/mod.rs`).
pub(crate) fn fetch_completed(
    rt: &mut Runtime,
    track: u64,
    result: Result<swb_net::Response, swb_net::NetError>,
) -> VmResult<()> {
    let Some(rec) = store(rt)?.ids.get(&track).cloned() else {
        return Ok(());
    };
    let parsed = match result {
        Ok(response) if response.is_success() => match webvtt::parse_bytes(&response.body) {
            Ok(parsed) => Some(parsed),
            Err(error) => {
                log::warn!("{}: not a WebVTT file ({error:?})", response.url);
                None
            }
        },
        Ok(response) => {
            log::warn!(
                "{}: the text track failed: HTTP {}",
                response.url,
                response.status
            );
            None
        }
        Err(error) => {
            log::debug!("a text track failed: {error}");
            None
        }
    };
    finish_load(rt, &rec, parsed)
}

/// The end of a load: the cues and `load`, or `error`.
fn finish_load(rt: &mut Runtime, track: &TrackRef, parsed: Option<webvtt::Parsed>) -> VmResult<()> {
    let weak = Rc::downgrade(track);
    let ok = parsed.is_some();
    let mut items: Vec<(CueId, Span, CueRef)> = Vec::new();
    if let Some(parsed) = parsed {
        if parsed.dropped > 0 {
            log::warn!(
                "a text track has more than {} cues: {} were dropped",
                webvtt::MAX_CUES,
                parsed.dropped
            );
        }
        let store = store_mut(rt)?;
        items.reserve(parsed.cues.len());
        for cue in parsed.cues {
            store.next_cue += 1;
            let serial = store.next_cue;
            let span = Span::from_seconds(cue.start, cue.end);
            let rec = CueRec {
                cue,
                serial,
                track: weak.clone(),
                wrapper: None,
            };
            items.push((serial, span, Rc::new(RefCell::new(rec))));
        }
    }
    let media = track.borrow().media;
    if let (true, Some(media)) = (ok, media) {
        // The flags of the old cues are at the position now.
        advance(rt, media, false)?;
    }
    let (element, entered) = {
        let mut rec = track.borrow_mut();
        rec.ready_state = if ok { 2 } else { 3 };
        let mut entered = Vec::new();
        if ok {
            let old: Vec<CueRef> = rec.cues.payloads().cloned().collect();
            for old in old {
                old.borrow_mut().track = Weak::new();
            }
            entered = rec.cues.load(items);
        }
        (rec.element, entered)
    };
    if let (Some(element), Some(_)) = (element, media) {
        let kind = if ok { "load" } else { "error" };
        queue(
            rt,
            TrackTask::ElementEvent {
                node: element,
                kind,
            },
        )?;
    }
    if let Some(media) = media {
        // The `enter` events of the cues at the position come after `load`.
        note_enters(rt, media, track, &entered)?;
        finish(rt, media)?;
    }
    Ok(())
}

// ----- Wrappers -----

/// A new event target of `class` with `data`.
fn new_object(
    rt: &mut Runtime,
    realm: u32,
    class: swb_js::ClassId,
    data: TrackData,
) -> VmResult<Gc<Object>> {
    let mut target = TargetData::default();
    target.text_track = Some(Box::new(data));
    let handle = rt.alloc_host_data(target)?;
    rt.new_host_object(realm, class, handle)
}

/// The `TextTrack` of a record, the same object every time.
fn track_wrapper(rt: &mut Runtime, realm: u32, track: &TrackRef) -> VmResult<Gc<Object>> {
    if let Some(object) = track.borrow().wrapper {
        return Ok(object);
    }
    let object = new_object(rt, realm, g::TEXT_TRACK, TrackData::Track(Rc::clone(track)))?;
    track.borrow_mut().wrapper = Some(object);
    Ok(object)
}

/// The `VTTCue` of a record, the same object every time.
fn cue_wrapper(rt: &mut Runtime, realm: u32, cue: &CueRef) -> VmResult<Gc<Object>> {
    if let Some(object) = cue.borrow().wrapper {
        return Ok(object);
    }
    let object = new_object(rt, realm, g::VTT_CUE, TrackData::Cue(Rc::clone(cue)))?;
    cue.borrow_mut().wrapper = Some(object);
    Ok(object)
}

/// The data of the wrapper `this`.
fn data_of(rt: &Runtime, this: Platform) -> b::Result<&TrackData> {
    b::glue::generic_data::<TargetData>(rt, this)?
        .text_track
        .as_deref()
        .ok_or_else(|| Exception::type_error("Illegal invocation"))
}

fn track_of(rt: &Runtime, this: Platform) -> b::Result<TrackRef> {
    match data_of(rt, this)? {
        TrackData::Track(track) => Ok(Rc::clone(track)),
        _ => Err(Exception::type_error("Illegal invocation")),
    }
}

fn cue_of(rt: &Runtime, this: Platform) -> b::Result<CueRef> {
    match data_of(rt, this)? {
        TrackData::Cue(cue) => Ok(Rc::clone(cue)),
        _ => Err(Exception::type_error("Illegal invocation")),
    }
}

fn list_media(rt: &Runtime, this: Platform) -> b::Result<NodeId> {
    match data_of(rt, this)? {
        TrackData::List(media) => Ok(*media),
        _ => Err(Exception::type_error("Illegal invocation")),
    }
}

/// `textTracks` of the media element `media`: the same object every time.
pub(crate) fn text_tracks(cx: &mut Cx<'_>, media: NodeId) -> b::Result<Gc<Object>> {
    sync(cx.rt, media)?;
    if let Some(list) = side_object(cx.rt, media, Slot::TextTracks)? {
        return Ok(list);
    }
    let realm = cx.realm();
    let list = new_object(cx.rt, realm, g::TEXT_TRACK_LIST, TrackData::List(media))?;
    set_side_object(cx.rt, media, Slot::TextTracks, list)?;
    Ok(list)
}

/// The media element that the `track` element `element` is a child of.
fn media_parent(rt: &Runtime, element: NodeId) -> VmResult<Option<NodeId>> {
    let dom = dom(rt)?;
    Ok(dom.parent(element).filter(|&p| {
        dom.is_html_element(p, &swb_dom::local_name!("video"))
            || dom.is_html_element(p, &swb_dom::local_name!("audio"))
    }))
}

/// The engine's note that the `track` children of `media` changed.
pub(crate) fn sync_task(rt: &mut Runtime, media: NodeId) -> VmResult<()> {
    sync(rt, media)
}

impl g::text_track_list::TextTrackListImpl for WebState {
    fn length(cx: &mut Cx<'_>, this: Platform) -> b::Result<u32> {
        let media = list_media(cx.rt, this)?;
        sync(cx.rt, media)?;
        Ok(u32::try_from(list_tracks(cx.rt, media)?.len()).unwrap_or(u32::MAX))
    }

    fn get_track_by_id(
        cx: &mut Cx<'_>,
        this: Platform,
        id: String,
    ) -> b::Result<Option<Gc<Object>>> {
        let media = list_media(cx.rt, this)?;
        sync(cx.rt, media)?;
        let mut found = None;
        for track in list_tracks(cx.rt, media)? {
            if track_id_attr(cx.rt, &track)? == id {
                found = Some(track);
                break;
            }
        }
        let realm = cx.realm();
        Ok(found.map(|t| track_wrapper(cx.rt, realm, &t)).transpose()?)
    }

    fn index_count(cx: &mut Cx<'_>, this: Platform) -> b::Result<u32> {
        Self::length(cx, this)
    }

    fn indexed_getter(cx: &mut Cx<'_>, this: Platform, index: u32) -> b::Result<Gc<Object>> {
        let media = list_media(cx.rt, this)?;
        sync(cx.rt, media)?;
        let track = usize::try_from(index)
            .ok()
            .and_then(|i| list_tracks(cx.rt, media).ok()?.get(i).cloned())
            .ok_or_else(|| Exception::type_error("index out of range"))?;
        let realm = cx.realm();
        Ok(track_wrapper(cx.rt, realm, &track)?)
    }
}

/// The `id` of a track: its element's `id` attribute.
fn track_id_attr(rt: &Runtime, track: &TrackRef) -> VmResult<String> {
    let element = track.borrow().element;
    match element {
        Some(element) => Ok(attribute(rt, element, "id")?.unwrap_or_default()),
        None => Ok(String::new()),
    }
}

impl g::text_track::TextTrackImpl for WebState {
    fn kind(cx: &mut Cx<'_>, this: Platform) -> b::Result<TextTrackKind> {
        let track = track_of(cx.rt, this)?;
        let (element, kind) = {
            let rec = track.borrow();
            (rec.element, rec.kind)
        };
        Ok(match element {
            Some(element) => element_kind(attribute(cx.rt, element, "kind")?.as_deref()),
            None => kind,
        })
    }

    fn label(cx: &mut Cx<'_>, this: Platform) -> b::Result<String> {
        let track = track_of(cx.rt, this)?;
        let element = track.borrow().element;
        match element {
            Some(element) => Ok(attribute(cx.rt, element, "label")?.unwrap_or_default()),
            None => Ok(track.borrow().label.clone()),
        }
    }

    fn language(cx: &mut Cx<'_>, this: Platform) -> b::Result<String> {
        let track = track_of(cx.rt, this)?;
        let element = track.borrow().element;
        match element {
            Some(element) => Ok(attribute(cx.rt, element, "srclang")?.unwrap_or_default()),
            None => Ok(track.borrow().language.clone()),
        }
    }

    fn id(cx: &mut Cx<'_>, this: Platform) -> b::Result<String> {
        let track = track_of(cx.rt, this)?;
        Ok(track_id_attr(cx.rt, &track)?)
    }

    fn mode(cx: &mut Cx<'_>, this: Platform) -> b::Result<TextTrackMode> {
        Ok(track_of(cx.rt, this)?.borrow().mode)
    }

    fn set_mode(cx: &mut Cx<'_>, this: Platform, value: TextTrackMode) -> b::Result<()> {
        let track = track_of(cx.rt, this)?;
        let media = track.borrow().media;
        if let Some(media) = media {
            sync(cx.rt, media)?;
        }
        Ok(set_mode(cx.rt, &track, value)?)
    }

    /// `null` when the mode is `disabled`.
    fn cues(cx: &mut Cx<'_>, this: Platform) -> b::Result<Option<Gc<Object>>> {
        cue_list(cx, this, false)
    }

    /// `null` when the mode is `disabled`.
    fn active_cues(cx: &mut Cx<'_>, this: Platform) -> b::Result<Option<Gc<Object>>> {
        cue_list(cx, this, true)
    }

    fn add_cue(cx: &mut Cx<'_>, this: Platform, cue: Platform) -> b::Result<()> {
        let track = track_of(cx.rt, this)?;
        let cue = cue_of(cx.rt, cue)?;
        let old = cue.borrow().track.upgrade();
        if let Some(old) = &old
            && Rc::ptr_eq(old, &track)
        {
            return Ok(());
        }
        if track.borrow().cues.len() >= webvtt::MAX_CUES {
            return Err(Exception::dom(
                "QuotaExceededError",
                "A text track has too many cues.",
            ));
        }
        // The flags of both tracks come to the position now first.
        let old_media = match &old {
            Some(old) => prepare(cx.rt, old)?,
            None => None,
        };
        let media = prepare(cx.rt, &track)?;
        let (serial, span) = {
            let c = cue.borrow();
            (c.serial, Span::from_seconds(c.cue.start, c.cue.end))
        };
        if let Some(old) = &old {
            old.borrow_mut().cues.remove(serial);
        }
        let entered = track
            .borrow_mut()
            .cues
            .insert(serial, span, Rc::clone(&cue));
        cue.borrow_mut().track = Rc::downgrade(&track);
        if let (true, Some(media)) = (entered, media) {
            note_enters(cx.rt, media, &track, &[serial])?;
        }
        if let Some(old_media) = old_media {
            finish(cx.rt, old_media)?;
        }
        if let Some(media) = media {
            finish(cx.rt, media)?;
        }
        Ok(())
    }

    fn remove_cue(cx: &mut Cx<'_>, this: Platform, cue: Platform) -> b::Result<()> {
        let track = track_of(cx.rt, this)?;
        let cue = cue_of(cx.rt, cue)?;
        let mine = cue
            .borrow()
            .track
            .upgrade()
            .is_some_and(|t| Rc::ptr_eq(&t, &track));
        if !mine {
            return Err(Exception::dom(
                "NotFoundError",
                "The specified cue is not listed in the TextTrack's list of cues.",
            ));
        }
        let media = prepare(cx.rt, &track)?;
        let serial = cue.borrow().serial;
        track.borrow_mut().cues.remove(serial);
        cue.borrow_mut().track = Weak::new();
        if let Some(media) = media {
            finish(cx.rt, media)?;
        }
        Ok(())
    }
}

/// `cues` or `activeCues` of the track `this`: the same list object every
/// time, `null` while the mode is `disabled`.
fn cue_list(cx: &mut Cx<'_>, this: Platform, active: bool) -> b::Result<Option<Gc<Object>>> {
    let track = track_of(cx.rt, this)?;
    let existing = {
        let rec = track.borrow();
        if rec.mode == TextTrackMode::Disabled {
            return Ok(None);
        }
        if active {
            rec.active_list
        } else {
            rec.cue_list
        }
    };
    if let Some(list) = existing {
        return Ok(Some(list));
    }
    let realm = cx.realm();
    let list = new_object(
        cx.rt,
        realm,
        g::TEXT_TRACK_CUE_LIST,
        TrackData::CueList {
            track: Rc::clone(&track),
            active,
        },
    )?;
    let mut rec = track.borrow_mut();
    if active {
        rec.active_list = Some(list);
    } else {
        rec.cue_list = Some(list);
    }
    Ok(Some(list))
}

/// The cue with the id `id` in the list that `this` shows: the track's
/// cues, or its active cues.
fn find_cue(rt: &Runtime, this: Platform, id: &str) -> b::Result<Option<CueRef>> {
    match data_of(rt, this)? {
        TrackData::CueList { track, active } => {
            let rec = track.borrow();
            let mut cues: Box<dyn Iterator<Item = &CueRef> + '_> = if *active {
                Box::new(rec.cues.active_payloads())
            } else {
                Box::new(rec.cues.payloads())
            };
            Ok(cues.find(|c| c.borrow().cue.id == id).cloned())
        }
        _ => Err(Exception::type_error("Illegal invocation")),
    }
}

impl g::text_track_cue_list::TextTrackCueListImpl for WebState {
    fn length(cx: &mut Cx<'_>, this: Platform) -> b::Result<u32> {
        let n = match data_of(cx.rt, this)? {
            TrackData::CueList { track, active } => {
                let rec = track.borrow();
                if *active {
                    rec.cues.active_len()
                } else {
                    rec.cues.len()
                }
            }
            _ => return Err(Exception::type_error("Illegal invocation")),
        };
        Ok(u32::try_from(n).unwrap_or(u32::MAX))
    }

    fn get_cue_by_id(cx: &mut Cx<'_>, this: Platform, id: String) -> b::Result<Option<Gc<Object>>> {
        let found = if id.is_empty() {
            None
        } else {
            find_cue(cx.rt, this, &id)?
        };
        let realm = cx.realm();
        Ok(found.map(|c| cue_wrapper(cx.rt, realm, &c)).transpose()?)
    }

    fn index_count(cx: &mut Cx<'_>, this: Platform) -> b::Result<u32> {
        Self::length(cx, this)
    }

    fn indexed_getter(cx: &mut Cx<'_>, this: Platform, index: u32) -> b::Result<Gc<Object>> {
        let cue = match data_of(cx.rt, this)? {
            TrackData::CueList { track, active } => usize::try_from(index).ok().and_then(|i| {
                let rec = track.borrow();
                if *active {
                    rec.cues.active_nth(i)
                } else {
                    rec.cues.nth(i)
                }
            }),
            _ => None,
        }
        .ok_or_else(|| Exception::type_error("index out of range"))?;
        let realm = cx.realm();
        Ok(cue_wrapper(cx.rt, realm, &cue)?)
    }
}

impl g::text_track_cue::TextTrackCueImpl for WebState {
    fn track(cx: &mut Cx<'_>, this: Platform) -> b::Result<Option<Gc<Object>>> {
        let cue = cue_of(cx.rt, this)?;
        let track = cue.borrow().track.upgrade();
        let realm = cx.realm();
        Ok(track.map(|t| track_wrapper(cx.rt, realm, &t)).transpose()?)
    }

    fn id(cx: &mut Cx<'_>, this: Platform) -> b::Result<String> {
        Ok(cue_of(cx.rt, this)?.borrow().cue.id.clone())
    }

    fn set_id(cx: &mut Cx<'_>, this: Platform, value: String) -> b::Result<()> {
        cue_of(cx.rt, this)?.borrow_mut().cue.id = value;
        Ok(())
    }

    fn start_time(cx: &mut Cx<'_>, this: Platform) -> b::Result<f64> {
        Ok(cue_of(cx.rt, this)?.borrow().cue.start)
    }

    fn set_start_time(cx: &mut Cx<'_>, this: Platform, value: f64) -> b::Result<()> {
        let cue = cue_of(cx.rt, this)?;
        let changed = std::mem::replace(&mut cue.borrow_mut().cue.start, value) != value;
        if changed {
            retime(cx.rt, &cue)?;
        }
        Ok(())
    }

    fn end_time(cx: &mut Cx<'_>, this: Platform) -> b::Result<f64> {
        Ok(cue_of(cx.rt, this)?.borrow().cue.end)
    }

    fn set_end_time(cx: &mut Cx<'_>, this: Platform, value: f64) -> b::Result<()> {
        let cue = cue_of(cx.rt, this)?;
        let changed = std::mem::replace(&mut cue.borrow_mut().cue.end, value) != value;
        if changed {
            retime(cx.rt, &cue)?;
        }
        Ok(())
    }

    fn pause_on_exit(cx: &mut Cx<'_>, this: Platform) -> b::Result<bool> {
        Ok(cue_of(cx.rt, this)?.borrow().cue.pause_on_exit)
    }

    fn set_pause_on_exit(cx: &mut Cx<'_>, this: Platform, value: bool) -> b::Result<()> {
        cue_of(cx.rt, this)?.borrow_mut().cue.pause_on_exit = value;
        Ok(())
    }
}

/// `auto`, or the number of a `(double or AutoKeyword)` value.
fn auto_or_number(cx: &mut Cx<'_>, value: Value) -> b::Result<Option<f64>> {
    if let Value::String(_) = value
        && cx.rt.to_rust_string(value)? == "auto"
    {
        return Ok(None);
    }
    Ok(Some(b::convert::double(cx.rt, value)?))
}

/// A percentage `value` from 0 to 100, else `IndexSizeError`.
fn percentage(value: f64, what: &str) -> b::Result<f64> {
    if (0.0..=100.0).contains(&value) {
        Ok(value)
    } else {
        Err(Exception::dom(
            "IndexSizeError",
            format!("The {what} provided ({value}) is outside the range (0 to 100)."),
        ))
    }
}

impl g::vtt_cue::VTTCueImpl for WebState {
    fn vertical(cx: &mut Cx<'_>, this: Platform) -> b::Result<String> {
        Ok(cue_of(cx.rt, this)?
            .borrow()
            .cue
            .vertical
            .as_str()
            .to_owned())
    }

    /// A value other than `""`, `rl` and `lr` is ignored.
    fn set_vertical(cx: &mut Cx<'_>, this: Platform, value: String) -> b::Result<()> {
        if let Some(vertical) = webvtt::Vertical::from_str(&value) {
            cue_of(cx.rt, this)?.borrow_mut().cue.vertical = vertical;
        }
        Ok(())
    }

    fn snap_to_lines(cx: &mut Cx<'_>, this: Platform) -> b::Result<bool> {
        Ok(cue_of(cx.rt, this)?.borrow().cue.snap_to_lines)
    }

    fn set_snap_to_lines(cx: &mut Cx<'_>, this: Platform, value: bool) -> b::Result<()> {
        cue_of(cx.rt, this)?.borrow_mut().cue.snap_to_lines = value;
        Ok(())
    }

    fn line(cx: &mut Cx<'_>, this: Platform) -> b::Result<Value> {
        let line = cue_of(cx.rt, this)?.borrow().cue.line;
        match line {
            Line::Number(n) => Ok(Value::number(n)),
            Line::Auto => Ok(cx.rt.string_value("auto")?),
        }
    }

    fn set_line(cx: &mut Cx<'_>, this: Platform, value: Value) -> b::Result<()> {
        let cue = cue_of(cx.rt, this)?;
        let line = auto_or_number(cx, value)?;
        cue.borrow_mut().cue.line = line.map_or(Line::Auto, Line::Number);
        Ok(())
    }

    fn position(cx: &mut Cx<'_>, this: Platform) -> b::Result<Value> {
        let position = cue_of(cx.rt, this)?.borrow().cue.position;
        match position {
            Some(n) => Ok(Value::number(n)),
            None => Ok(cx.rt.string_value("auto")?),
        }
    }

    fn set_position(cx: &mut Cx<'_>, this: Platform, value: Value) -> b::Result<()> {
        let cue = cue_of(cx.rt, this)?;
        let position = auto_or_number(cx, value)?
            .map(|n| percentage(n, "value"))
            .transpose()?;
        cue.borrow_mut().cue.position = position;
        Ok(())
    }

    fn size(cx: &mut Cx<'_>, this: Platform) -> b::Result<f64> {
        Ok(cue_of(cx.rt, this)?.borrow().cue.size)
    }

    fn set_size(cx: &mut Cx<'_>, this: Platform, value: f64) -> b::Result<()> {
        let size = percentage(value, "value")?;
        cue_of(cx.rt, this)?.borrow_mut().cue.size = size;
        Ok(())
    }

    fn align(cx: &mut Cx<'_>, this: Platform) -> b::Result<String> {
        Ok(cue_of(cx.rt, this)?.borrow().cue.align.as_str().to_owned())
    }

    /// `middle` is `center` (Chromium); other values are ignored.
    fn set_align(cx: &mut Cx<'_>, this: Platform, value: String) -> b::Result<()> {
        if let Some(align) = webvtt::Align::from_str(&value) {
            cue_of(cx.rt, this)?.borrow_mut().cue.align = align;
        }
        Ok(())
    }

    fn text(cx: &mut Cx<'_>, this: Platform) -> b::Result<String> {
        Ok(cue_of(cx.rt, this)?.borrow().cue.text.clone())
    }

    fn set_text(cx: &mut Cx<'_>, this: Platform, value: String) -> b::Result<()> {
        cue_of(cx.rt, this)?.borrow_mut().cue.text = value;
        Ok(())
    }

    /// `new VTTCue(start, end, text)`: the numbers are finite (`double`).
    fn constructor(
        cx: &mut Cx<'_>,
        start_time: f64,
        end_time: f64,
        text: String,
    ) -> b::Result<Gc<Object>> {
        let store = store_mut(cx.rt)?;
        store.next_cue += 1;
        let rec = Rc::new(RefCell::new(CueRec {
            cue: Cue::new(start_time, end_time, text),
            serial: store.next_cue,
            track: Weak::new(),
            wrapper: None,
        }));
        let mut target = TargetData::default();
        target.text_track = Some(Box::new(TrackData::Cue(Rc::clone(&rec))));
        let handle = cx.rt.alloc_host_data(target)?;
        let object = cx.new_instance::<WebState>(handle)?;
        rec.borrow_mut().wrapper = Some(object);
        Ok(object)
    }

    /// WebVTT "WebVTT cue text parsing rules" and "DOM construction rules":
    /// a fragment of the current document.
    fn get_cue_as_html(cx: &mut Cx<'_>, this: Platform) -> b::Result<NodeId> {
        let text = cue_of(cx.rt, this)?.borrow().cue.text.clone();
        let nodes = webvtt::parse_cue_text(&text);
        let fragment = create(cx.rt, NodeData::DocumentFragment)?;
        for node in &nodes {
            append_cue_node(cx, fragment, node)?;
        }
        Ok(fragment)
    }
}

/// A new node in the current document.
fn create(rt: &mut Runtime, data: NodeData) -> b::Result<NodeId> {
    let result = dom_mut(rt)?.create_node_in(NodeId::DOCUMENT, data);
    crate::dom::dom_result(rt, result)
}

/// Appends the DOM of a cue text node to `parent`.
fn append_cue_node(cx: &mut Cx<'_>, parent: NodeId, node: &CueNode) -> b::Result<()> {
    let child = match node {
        CueNode::Text(text) => create(cx.rt, NodeData::Text(text.clone()))?,
        CueNode::Timestamp(seconds) => create(
            cx.rt,
            NodeData::ProcessingInstruction {
                target: "timestamp".to_owned(),
                data: webvtt::format_timestamp(*seconds),
            },
        )?,
        CueNode::Element {
            tag,
            classes,
            annotation,
            children,
        } => {
            let (name, annotation_attr) = match tag {
                Tag::C => ("span", None),
                Tag::V => ("span", Some("title")),
                Tag::Lang => ("span", Some("lang")),
                Tag::I => ("i", None),
                Tag::B => ("b", None),
                Tag::U => ("u", None),
                Tag::Ruby => ("ruby", None),
                Tag::Rt => ("rt", None),
            };
            let attr = |name: &str, value: String| Attribute {
                name: QualName::new(None, ns!(), LocalName::from(name)),
                value,
            };
            let mut attrs = Vec::new();
            if let (Some(name), Some(value)) = (annotation_attr, annotation) {
                attrs.push(attr(name, value.clone()));
            }
            if !classes.is_empty() {
                attrs.push(attr("class", classes.join(" ")));
            }
            let qual = QualName::new(None, ns!(html), LocalName::from(name));
            let element = create(cx.rt, NodeData::Element(ElementData::new(qual, attrs)))?;
            for child in children {
                append_cue_node(cx, element, child)?;
            }
            element
        }
    };
    let result = dom_mut(cx.rt)?.append_child(parent, child);
    crate::dom::dom_result(cx.rt, result)
}

impl g::html_track_element::HTMLTrackElementImpl for WebState {
    fn ready_state(cx: &mut Cx<'_>, this: NodeId) -> b::Result<u16> {
        if let Some(media) = media_parent(cx.rt, this)? {
            sync(cx.rt, media)?;
        }
        Ok(store(cx.rt)?
            .elements
            .get(&this)
            .map_or(0, |t| t.borrow().ready_state))
    }

    /// `track`: the element's `TextTrack`, the same object on every read.
    fn track(cx: &mut Cx<'_>, this: NodeId) -> b::Result<Gc<Object>> {
        if let Some(media) = media_parent(cx.rt, this)? {
            sync(cx.rt, media)?;
        }
        let rec = element_rec(cx.rt, this)?;
        let realm = cx.realm();
        Ok(track_wrapper(cx.rt, realm, &rec)?)
    }
}

/// `addTextTrack(kind, label, language)` of the media element `media`: a
/// `hidden` track without element; `addtrack` follows as a task.
pub(crate) fn add_text_track(
    cx: &mut Cx<'_>,
    media: NodeId,
    kind: TextTrackKind,
    label: String,
    language: String,
) -> b::Result<Gc<Object>> {
    sync(cx.rt, media)?;
    if list_tracks(cx.rt, media)?.len() >= MAX_TRACKS {
        return Err(Exception::dom(
            "QuotaExceededError",
            "The media element has too many text tracks.",
        ));
    }
    let store = store_mut(cx.rt)?;
    let rec = new_rec(store, None, kind);
    let id = {
        let mut r = rec.borrow_mut();
        r.label = label;
        r.language = language;
        r.mode = TextTrackMode::Hidden;
        r.media = Some(media);
        r.id
    };
    store.ids.insert(id, Rc::clone(&rec));
    store
        .medias
        .entry(media)
        .or_default()
        .added
        .push(Rc::clone(&rec));
    queue(
        cx.rt,
        TrackTask::ListEvent {
            media,
            kind: "addtrack",
            track: id,
        },
    )?;
    // The new track is `hidden`: its cues will have active flags.
    reconcile(cx.rt, media)?;
    let realm = cx.realm();
    Ok(track_wrapper(cx.rt, realm, &rec)?)
}
