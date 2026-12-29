//! `document.fonts` (CSS Font Loading Module Level 3,
//! <https://drafts.csswg.org/css-font-loading/>; ADR 0051 section 13):
//! `FontFaceSet`, an event target that iterates like a set, the
//! `FontFace` objects of the document's `@font-face` rules and those that
//! scripts make (`font_loading/face.rs`), and the events of the set
//! (`font_loading/event.rs`).
//!
//! The faces and their loading are the engine's ([`EngineHost::font_face_info`]
//! and the calls next to it): a face loads when text needs it (HTML text, a
//! canvas) or when a script asks. The set lists the faces of the rules, then
//! the faces that scripts added in the order of the additions; the objects of
//! the latter live here. A `load()` call and the status promise of a face
//! wait here until their faces are loaded or failed; the engine tells the
//! runtime when a font file arrived ([`ScriptRuntime::fonts_settled`]), and
//! the runtime polls the faces.
//!
//! `status` is `loading` from the start of a load until the task after the
//! one that settled the promises (Chromium, measured: the `then` callback of
//! a `load()` promise still sees `loading`). [`ScriptRuntime::fonts_done`]
//! runs after it: `loadingdone`, `loadingerror` if a face failed, then
//! `ready` resolves (measured in Chromium 148). A face that is not in the set
//! loads without a change of the set's `status`.
//!
//! Departure: a set refuses a face that a script of another document made
//! (it stays as it is, with a warning).
//!
//! [`EngineHost::font_face_info`]: crate::EngineHost::font_face_info

use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use swb_canvas::FontSpec;
use swb_dom::NodeId;
use swb_js::{Gc, Object, Runtime, Tracer, Value, VmResult};

use crate::bindings::{self as b, Cx, Exception, Platform};
use crate::generated as g;
use crate::generated::types::FontFaceSetLoadStatus;
use crate::host::FontFaceStatus;
use crate::runtime::ScriptRuntime;
use crate::state::{Slot, WebState, engine_mut, same_object, state, state_mut, target_data};

mod event;
mod face;

/// The most `load()` calls that wait at the same time; further calls fail
/// with a `QuotaExceededError`.
const MAX_PENDING_LOADS: usize = 4096;

/// The most faces of scripts in a set; `add` ignores more. (The engine has
/// its own limit for the faces that can load.)
const MAX_ADDED: usize = 8192;

/// The most faces that the waiting `load()` calls hold together (the arrays
/// that they resolve with); further calls fail with a `QuotaExceededError`.
const MAX_PENDING_FACES: usize = 1 << 20;

/// The faces that a `load()` call found, with their numbers. Calls that
/// find the same faces share one list.
type FaceList = Rc<[(u32, Gc<Object>)]>;

/// A `load()` call of the set that waits for its faces.
struct PendingLoad {
    promise: Gc<Object>,
    faces: FaceList,
    realm: u32,
}

/// A face that a script added.
struct Added {
    id: Option<u32>,
    face: Gc<Object>,
}

/// The font loading state of a document.
#[derive(Default)]
pub(crate) struct FontsState {
    loads: Vec<PendingLoad>,
    /// The face lists of `loads`, by the numbers that the call asked for.
    lists: HashMap<Vec<u32>, FaceList>,
    /// The faces whose status promise is pending and that can load: they
    /// load, or text can need them.
    waiting: Vec<(u32, Gc<Object>)>,
    /// The numbers of the faces of the rules, read at the start of a copy of
    /// the set's elements.
    rule_ids: Vec<u32>,
    /// The faces of scripts in the set, in the order of the set.
    added: Vec<Added>,
    /// The faces of scripts that left the set while they loaded: their
    /// objects, for the next `loadingdone` that lists them.
    departed: Vec<Added>,
    /// The `ready` promise of the current load cycle.
    ready: Option<Ready>,
}

/// The `ready` promise of one load cycle.
#[derive(Clone, Copy)]
struct Ready {
    promise: Gc<Object>,
    realm: u32,
    /// False while it waits for the end of the load.
    resolved: bool,
}

impl FontsState {
    pub(crate) fn trace(&self, tracer: &mut Tracer<'_>) {
        for load in &self.loads {
            tracer.object(load.promise);
        }
        for list in self.lists.values() {
            for (_, face) in list.iter() {
                tracer.object(*face);
            }
        }
        for (_, face) in &self.waiting {
            tracer.object(*face);
        }
        for added in self.added.iter().chain(&self.departed) {
            tracer.object(added.face);
        }
        if let Some(ready) = &self.ready {
            tracer.object(ready.promise);
        }
    }
}

impl ScriptRuntime {
    /// A face of `document.fonts` started to load (one task): the event
    /// `loading`.
    pub fn fonts_loading(&mut self) {
        let _ = self.task(
            "the loading event of document.fonts",
            |rt| match set_with_listeners(rt).map_err(crate::runtime::task_error)? {
                Some(set) => {
                    event::fire(rt, set, "loading", &[]).map_err(crate::runtime::task_error)
                }
                None => Ok(()),
            },
        );
    }

    /// A font file arrived or failed (one task): settles the promises whose
    /// faces are done.
    pub fn fonts_settled(&mut self) {
        let _ = self.task("a font load", |rt| {
            settle(rt).map_err(crate::runtime::task_error)
        });
    }

    /// The task after the one that settled the promises, when no face of
    /// `document.fonts` loads any more (the engine's `status` is `loaded`):
    /// the events for the faces `finished`, which loaded or failed, and
    /// `ready`.
    pub fn fonts_done(&mut self, finished: &[u32]) {
        let _ = self.task("document.fonts.ready", |rt| {
            done(rt, finished).map_err(crate::runtime::task_error)
        });
    }
}

/// The `FontFaceSet` if a script has seen it (nothing listens to another).
fn set_with_listeners(rt: &Runtime) -> VmResult<Option<Gc<Object>>> {
    crate::state::side_object(rt, NodeId::DOCUMENT, Slot::Fonts)
}

/// The `FontFace` object of the set's face `id`, or of a face of a script
/// that left the set while it loaded.
fn face_object(rt: &mut Runtime, realm: u32, id: u32) -> VmResult<Option<Gc<Object>>> {
    let fonts = &state(rt)?.doc.fonts;
    let found = fonts.added.iter().chain(&fonts.departed);
    if let Some(added) = found.into_iter().find(|added| added.id == Some(id)) {
        return Ok(Some(added.face));
    }
    rule_face_object(rt, realm, id)
}

/// The `FontFace` object of the face `id` of a rule, if the engine has it.
fn rule_face_object(rt: &mut Runtime, realm: u32, id: u32) -> VmResult<Option<Gc<Object>>> {
    if engine_mut(rt)?.font_face_info(id).is_none() {
        return Ok(None);
    }
    let object = same_object(rt, NodeId::DOCUMENT, Slot::FontFace(id), |rt| {
        face::rule_object(rt, realm, id)
    })?;
    Ok(Some(object))
}

/// The error of a face that failed to load.
fn network_error(rt: &mut Runtime) -> VmResult<Value> {
    Ok(b::dom_exception::create(
        rt,
        0,
        g::DOM_EXCEPTION,
        "NetworkError",
        "A network error occurred.",
    )?
    .into())
}

/// The status promise of the face `this` settles when its load ends, if it
/// is pending: it loads, or it is in the set, where text can need it. The
/// promise of another face waits for `load()` or `add()`.
fn wait_for(rt: &mut Runtime, this: Platform) -> VmResult<()> {
    let Ok(data) = face::data(rt, this) else {
        return Ok(());
    };
    let (Some(id), Some(_)) = (data.id(), data.promise()) else {
        return Ok(());
    };
    let of_rule = !data.of_script();
    let fonts = &state(rt)?.doc.fonts;
    if fonts.waiting.iter().any(|(face, _)| *face == id) {
        return Ok(());
    }
    let in_set = of_rule || fonts.added.iter().any(|added| added.id == Some(id));
    let status = face::status_of(rt, Some(id))?;
    if status == FontFaceStatus::Loading || (in_set && status == FontFaceStatus::Unloaded) {
        let waiting = &mut state_mut(rt)?.doc.fonts.waiting;
        waiting.push((id, this.object));
    }
    Ok(())
}

/// Settles the promises whose faces are loaded or failed: those of the faces,
/// then those of the set's `load()` calls (resolved with the faces, rejected
/// if one failed). The engine runs it when a font file arrived or failed.
fn settle(rt: &mut Runtime) -> VmResult<()> {
    settle_waiting(rt, None)?;
    let fonts = &mut state_mut(rt)?.doc.fonts;
    let loads = std::mem::take(&mut fonts.loads);
    let mut keep = settle_loads(rt, loads)?;
    let fonts = &mut state_mut(rt)?.doc.fonts;
    keep.append(&mut fonts.loads);
    fonts.loads = keep;
    prune_lists(fonts);
    Ok(())
}

/// The status promises of the waiting faces (those in `only`, if given).
fn settle_waiting(rt: &mut Runtime, only: Option<&HashSet<u32>>) -> VmResult<()> {
    let fonts = &mut state_mut(rt)?.doc.fonts;
    let waiting = std::mem::take(&mut fonts.waiting);
    let relevant = |id: &u32| only.is_none_or(|only| only.contains(id));
    let ids: Vec<u32> = waiting
        .iter()
        .map(|(id, _)| *id)
        .filter(|id| relevant(id))
        .collect();
    let mut statuses = engine_mut(rt)?.font_face_statuses(&ids).into_iter();
    let mut keep = Vec::new();
    for (id, object) in waiting {
        if !relevant(&id) {
            keep.push((id, object));
            continue;
        }
        let status = statuses.next().flatten();
        let promise = face::platform(rt, object)
            .and_then(|this| face::data(rt, this).ok().and_then(face::FaceData::promise));
        let Some(promise) = promise else {
            continue;
        };
        match status {
            Some(FontFaceStatus::Loaded) => rt.resolve_pending_promise(promise, object.into())?,
            Some(FontFaceStatus::Unloaded | FontFaceStatus::Loading) => keep.push((id, object)),
            Some(FontFaceStatus::Error) | None => {
                let error = network_error(rt)?;
                rt.reject_pending_promise(promise, error)?;
            }
        }
    }
    // What the callbacks of a thenable added meanwhile stays after the others.
    let fonts = &mut state_mut(rt)?.doc.fonts;
    keep.append(&mut fonts.waiting);
    fonts.waiting = keep;
    Ok(())
}

/// What the faces of one list say about their `load()` calls.
#[derive(Clone, Copy, PartialEq)]
enum Verdict {
    Failed,
    Loaded,
    Waiting,
}

/// Settles the `load()` calls whose faces are done and returns the others
/// (in order). One look at the engine serves all lists.
fn settle_loads(rt: &mut Runtime, loads: Vec<PendingLoad>) -> VmResult<Vec<PendingLoad>> {
    let mut lists: HashMap<*const u8, &FaceList> = HashMap::new();
    for load in &loads {
        lists
            .entry(Rc::as_ptr(&load.faces).cast())
            .or_insert(&load.faces);
    }
    let mut ids: Vec<u32> = lists
        .values()
        .flat_map(|list| list.iter().map(|(id, _)| *id))
        .collect();
    ids.sort_unstable();
    ids.dedup();
    let statuses = engine_mut(rt)?.font_face_statuses(&ids);
    let status: HashMap<u32, Option<FontFaceStatus>> = ids.into_iter().zip(statuses).collect();
    let verdicts: HashMap<*const u8, Verdict> = lists
        .iter()
        .map(|(&key, list)| {
            let mut all_loaded = true;
            for (id, _) in list.iter() {
                match status.get(id).copied().flatten() {
                    None | Some(FontFaceStatus::Error) => return (key, Verdict::Failed),
                    Some(FontFaceStatus::Loaded) => {}
                    Some(_) => all_loaded = false,
                }
            }
            (
                key,
                if all_loaded {
                    Verdict::Loaded
                } else {
                    Verdict::Waiting
                },
            )
        })
        .collect();
    let mut keep = Vec::new();
    for load in loads {
        let verdict = verdicts
            .get(&Rc::as_ptr(&load.faces).cast::<u8>())
            .copied()
            .unwrap_or(Verdict::Waiting);
        match verdict {
            Verdict::Failed => {
                let error = network_error(rt)?;
                rt.reject_pending_promise(load.promise, error)?;
            }
            Verdict::Loaded => {
                let faces: Vec<Value> = load.faces.iter().map(|(_, face)| (*face).into()).collect();
                let faces = rt.new_array_of(load.realm, &faces)?;
                rt.resolve_pending_promise(load.promise, faces.into())?;
            }
            Verdict::Waiting => keep.push(load),
        }
    }
    Ok(keep)
}

/// Drops the face lists that no waiting call uses.
fn prune_lists(fonts: &mut FontsState) {
    fonts.lists.retain(|_, list| Rc::strong_count(list) > 1);
}

/// <https://drafts.csswg.org/css-font-loading/#switch-the-fontfaceset-to-loaded>
fn done(rt: &mut Runtime, finished: &[u32]) -> VmResult<()> {
    if let Some(set) = set_with_listeners(rt)? {
        let realm = crate::state::doc_realm(rt)?;
        let (mut loaded, mut failed) = (Vec::new(), Vec::new());
        let statuses = engine_mut(rt)?.font_face_statuses(finished);
        for (&id, status) in finished.iter().zip(statuses) {
            let list = match status {
                Some(FontFaceStatus::Loaded) => &mut loaded,
                Some(FontFaceStatus::Error) => &mut failed,
                _ => continue,
            };
            if let Some(face) = face_object(rt, realm, id)? {
                list.push(Value::Object(face));
            }
        }
        event::fire(rt, set, "loadingdone", &loaded)?;
        if !failed.is_empty() {
            event::fire(rt, set, "loadingerror", &failed)?;
        }
    }
    // The faces that left the set are listed once.
    let fonts = &mut state_mut(rt)?.doc.fonts;
    fonts
        .departed
        .retain(|gone| gone.id.is_some_and(|id| !finished.contains(&id)));
    let Some(ready) = state(rt)?.doc.fonts.ready else {
        return Ok(());
    };
    // A listener may have started another load.
    if ready.resolved || engine_mut(rt)?.font_set_loading() {
        return Ok(());
    }
    state_mut(rt)?.doc.fonts.ready = Some(Ready {
        resolved: true,
        ..ready
    });
    let set = fonts_object(rt, ready.realm)?;
    rt.resolve_pending_promise(ready.promise, Value::Object(set))
}

/// The `FontFaceSet` of the document.
fn fonts_object(rt: &mut Runtime, realm: u32) -> VmResult<Gc<Object>> {
    same_object(rt, NodeId::DOCUMENT, Slot::Fonts, |rt| {
        let data = target_data(rt)?;
        rt.new_host_object(realm, g::FONT_FACE_SET, data)
    })
}

/// The font of a string of `load()` or `check()`: the `font` shorthand, a
/// `SyntaxError` (without the name of the method: `load()` rejects with it
/// as it is, and the binding adds the name for `check()`) for another
/// string.
fn parse(rt: &mut Runtime, value: &str) -> b::Result<FontSpec> {
    crate::canvas_2d::parse_font(rt, None, value)?.ok_or_else(|| {
        Exception::dom(
            "SyntaxError",
            format!("Could not resolve '{value}' as a font."),
        )
    })
}

/// The `FontFace` objects of the faces `ids`, in a list that calls for the
/// same faces share.
fn face_list(cx: &mut Cx<'_>, realm: u32, ids: &[u32]) -> b::Result<FaceList> {
    if let Some(list) = state(cx.rt)?.doc.fonts.lists.get(ids) {
        return Ok(Rc::clone(list));
    }
    let fonts = &state(cx.rt)?.doc.fonts;
    let scripts: HashMap<u32, Gc<Object>> = fonts
        .added
        .iter()
        .chain(&fonts.departed)
        .filter_map(|added| Some((added.id?, added.face)))
        .collect();
    let mut faces = Vec::with_capacity(ids.len());
    for &id in ids {
        let face = match scripts.get(&id) {
            Some(&face) => Some(face),
            None => face_object(cx.rt, realm, id)?,
        };
        if let Some(face) = face {
            faces.push((id, face));
        }
    }
    let list: FaceList = faces.into();
    let fonts = &mut state_mut(cx.rt)?.doc.fonts;
    fonts.lists.insert(ids.to_vec(), Rc::clone(&list));
    Ok(list)
}

/// A pending promise for the faces `ids` of the set, after asking the engine
/// to start them; it settles at once if they are done. Only the new call and
/// the faces that this call changed are looked at: the other waiting calls
/// settle when the engine reports a font file.
fn load_faces(cx: &mut Cx<'_>, ids: &[u32]) -> b::Result<Gc<Object>> {
    let realm = cx.realm();
    let promise = cx.rt.new_pending_promise(realm)?;
    let fonts = &state(cx.rt)?.doc.fonts;
    let held: usize = fonts.loads.iter().map(|load| load.faces.len()).sum();
    if fonts.loads.len() >= MAX_PENDING_LOADS || held + ids.len() > MAX_PENDING_FACES {
        let error = b::dom_exception::create(
            cx.rt,
            0,
            g::DOM_EXCEPTION,
            "QuotaExceededError",
            "Too many font loads are waiting.",
        )?;
        cx.rt.reject_pending_promise(promise, error.into())?;
        return Ok(promise);
    }
    let before = engine_mut(cx.rt)?.font_face_statuses(ids);
    let unloaded: Vec<u32> = ids
        .iter()
        .zip(&before)
        .filter(|(_, status)| **status == Some(FontFaceStatus::Unloaded))
        .map(|(&id, _)| id)
        .collect();
    engine_mut(cx.rt)?.font_faces_load(&unloaded);
    let changed = !unloaded.is_empty() && engine_mut(cx.rt)?.font_face_statuses(ids) != before;
    let faces = face_list(cx, realm, ids)?;
    let load = PendingLoad {
        promise,
        faces,
        realm,
    };
    if changed {
        state_mut(cx.rt)?.doc.fonts.loads.push(load);
        settle(cx.rt)?;
    } else {
        let only: HashSet<u32> = ids.iter().copied().collect();
        settle_waiting(cx.rt, Some(&only))?;
        let keep = settle_loads(cx.rt, vec![load])?;
        let fonts = &mut state_mut(cx.rt)?.doc.fonts;
        fonts.loads.extend(keep);
        prune_lists(fonts);
    }
    Ok(promise)
}

/// Takes the face `object` of a script out of the set; false if it is not
/// there.
fn take_out(rt: &mut Runtime, object: Gc<Object>) -> b::Result<bool> {
    let fonts = &mut state_mut(rt)?.doc.fonts;
    let Some(index) = fonts.added.iter().position(|added| added.face == object) else {
        return Ok(false);
    };
    let added = fonts.added.remove(index);
    if let Some(id) = added.id {
        engine_mut(rt)?.attach_script_font_face(id, false);
        // Text cannot need the face any more: only a load that runs ends.
        if face::status_of(rt, Some(id))? == FontFaceStatus::Loading {
            // A later `loadingdone` lists it when the load ends (Chromium).
            let fonts = &mut state_mut(rt)?.doc.fonts;
            if fonts.departed.len() < MAX_ADDED {
                fonts.departed.push(Added {
                    id: added.id,
                    face: added.face,
                });
            }
        } else {
            let waiting = &mut state_mut(rt)?.doc.fonts.waiting;
            waiting.retain(|(face, _)| *face != id);
        }
    }
    Ok(true)
}

impl g::font_face_set::FontFaceSetImpl for WebState {
    fn size(cx: &mut Cx<'_>, _this: Platform) -> b::Result<u32> {
        let rules = engine_mut(cx.rt)?.font_face_count();
        let added = state(cx.rt)?.doc.fonts.added.len();
        Ok(u32::try_from(rules + added).unwrap_or(u32::MAX))
    }

    /// The elements are copied from index 0 up without script code in
    /// between: the numbers of the faces of the rules are read once, at
    /// index 0.
    fn pair_at(
        cx: &mut Cx<'_>,
        _this: Platform,
        index: u32,
    ) -> b::Result<Option<(Gc<Object>, Gc<Object>)>> {
        let index = index as usize;
        if index == 0 {
            let ids = engine_mut(cx.rt)?.font_face_ids();
            state_mut(cx.rt)?.doc.fonts.rule_ids = ids;
        }
        let fonts = &state(cx.rt)?.doc.fonts;
        let rules = fonts.rule_ids.len();
        let face = if let Some(&id) = fonts.rule_ids.get(index) {
            let realm = cx.realm();
            rule_face_object(cx.rt, realm, id)?
        } else {
            index
                .checked_sub(rules)
                .and_then(|index| fonts.added.get(index))
                .map(|added| added.face)
        };
        Ok(face.map(|face| (face, face)))
    }

    /// <https://drafts.csswg.org/css-font-loading/#dom-fontfaceset-add>. The
    /// face of a rule is in the set already: nothing happens (measured).
    fn add(cx: &mut Cx<'_>, this: Platform, font: Platform) -> b::Result<Gc<Object>> {
        let data = face::data(cx.rt, font)?;
        let (id, key, of_script) = (data.id(), data.key(), data.of_script());
        let doc = &state(cx.rt)?.doc;
        if !of_script || doc.fonts.added.iter().any(|a| a.face == font.object) {
            return Ok(this.object);
        }
        if key != doc.key {
            log::warn!("document.fonts.add(): the font belongs to another document");
            return Ok(this.object);
        }
        if doc.fonts.added.len() >= MAX_ADDED {
            log::warn!("document.fonts.add(): more than {MAX_ADDED} fonts");
            return Ok(this.object);
        }
        state_mut(cx.rt)?.doc.fonts.added.push(Added {
            id,
            face: font.object,
        });
        if let Some(id) = id {
            engine_mut(cx.rt)?.attach_script_font_face(id, true);
        }
        wait_for(cx.rt, font)?;
        Ok(this.object)
    }

    /// <https://drafts.csswg.org/css-font-loading/#dom-fontfaceset-delete>:
    /// false for the face of a rule.
    fn delete(cx: &mut Cx<'_>, _this: Platform, font: Platform) -> b::Result<bool> {
        take_out(cx.rt, font.object)
    }

    /// The faces of the rules stay (measured).
    fn clear(cx: &mut Cx<'_>, _this: Platform) -> b::Result<()> {
        while let Some(added) = state(cx.rt)?.doc.fonts.added.last() {
            let face = added.face;
            take_out(cx.rt, face)?;
        }
        Ok(())
    }

    fn has(cx: &mut Cx<'_>, _this: Platform, font: Platform) -> b::Result<bool> {
        let data = face::data(cx.rt, font)?;
        let (id, key, of_script) = (data.id(), data.key(), data.of_script());
        let doc = &state(cx.rt)?.doc;
        if of_script {
            return Ok(doc.fonts.added.iter().any(|a| a.face == font.object));
        }
        let (Some(id), true) = (id, key == doc.key) else {
            return Ok(false);
        };
        Ok(engine_mut(cx.rt)?.font_face_info(id).is_some())
    }

    /// CSS Font Loading §4.1.3 "load": the faces that match the font and
    /// text start to load; the promise resolves with them when they are
    /// loaded, and rejects with a `NetworkError` if one failed. A string
    /// that is no font rejects with a `SyntaxError`.
    fn load(cx: &mut Cx<'_>, _this: Platform, font: String, text: String) -> b::Result<Gc<Object>> {
        let spec = match parse(cx.rt, &font) {
            Ok(spec) => spec,
            Err(Exception::Dom { name, message }) => {
                let realm = cx.realm();
                let promise = cx.rt.new_pending_promise(realm)?;
                let error = b::dom_exception::create(cx.rt, 0, g::DOM_EXCEPTION, name, &message)?;
                cx.rt.reject_pending_promise(promise, error.into())?;
                return Ok(promise);
            }
            Err(error) => return Err(error),
        };
        let ids = engine_mut(cx.rt)?.font_faces_for(&spec, &text);
        load_faces(cx, &ids)
    }

    /// CSS Font Loading §4.1.3 "check": false if a face that the font and
    /// text find is not loaded; true for no face (a system family, or text
    /// that no face covers).
    fn check(cx: &mut Cx<'_>, _this: Platform, font: String, text: String) -> b::Result<bool> {
        let spec = parse(cx.rt, &font)?;
        let ids = engine_mut(cx.rt)?.font_faces_for(&spec, &text);
        let statuses = engine_mut(cx.rt)?.font_face_statuses(&ids);
        Ok(statuses
            .iter()
            .all(|s| matches!(s, Some(FontFaceStatus::Loaded) | None)))
    }

    fn ready(cx: &mut Cx<'_>, this: Platform) -> b::Result<Gc<Object>> {
        // One promise per load cycle (CSS Font Loading §4.1.2 "ready
        // promise"): the same object while the set is idle, a new pending
        // one when a load starts, resolved when the set is idle again.
        let realm = cx.realm();
        let loading = engine_mut(cx.rt)?.font_set_loading();
        match state_mut(cx.rt)?.doc.fonts.ready {
            Some(ready) if !ready.resolved && loading => return Ok(ready.promise),
            Some(ready) if !ready.resolved => {
                // The set is idle but the task that resolves the promise has
                // not run: resolve it now.
                cx.rt
                    .resolve_pending_promise(ready.promise, Value::Object(this.object))?;
                state_mut(cx.rt)?.doc.fonts.ready = Some(Ready {
                    resolved: true,
                    ..ready
                });
                return Ok(ready.promise);
            }
            Some(ready) if !loading => return Ok(ready.promise),
            _ => {}
        }
        let promise = cx.rt.new_pending_promise(realm)?;
        if !loading {
            cx.rt
                .resolve_pending_promise(promise, Value::Object(this.object))?;
        }
        state_mut(cx.rt)?.doc.fonts.ready = Some(Ready {
            promise,
            realm,
            resolved: !loading,
        });
        Ok(promise)
    }

    fn status(cx: &mut Cx<'_>, _this: Platform) -> b::Result<FontFaceSetLoadStatus> {
        Ok(if engine_mut(cx.rt)?.font_set_loading() {
            FontFaceSetLoadStatus::Loading
        } else {
            FontFaceSetLoadStatus::Loaded
        })
    }
}

/// `Document.fonts`: the one `FontFaceSet` of the document.
pub(crate) fn fonts(cx: &mut Cx<'_>) -> b::Result<Gc<Object>> {
    let realm = cx.realm();
    Ok(fonts_object(cx.rt, realm)?)
}
