//! `document.fonts` (CSS Font Loading Module Level 3,
//! <https://drafts.csswg.org/css-font-loading/>; ADR 0051 section 13 and
//! ADR 0073): `FontFaceSet`, an event target that iterates like a set, the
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
//! `ready` resolves (measured in Chromium 159). A face that is not in the set
//! loads without a change of the set's `status`.
//!
//! Departure: a set refuses a face that a script of another document made
//! (it stays as it is, with a warning).
//!
//! [`EngineHost::font_face_info`]: crate::EngineHost::font_face_info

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

/// A `load()` call of the set that waits for its faces.
struct PendingLoad {
    promise: Gc<Object>,
    /// The faces that it found, with their numbers.
    faces: Vec<(u32, Gc<Object>)>,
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
    /// The faces whose status promise is pending and that can load: they
    /// load, or text can need them.
    waiting: Vec<(u32, Gc<Object>)>,
    /// The faces of scripts in the set, in the order of the set.
    added: Vec<Added>,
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
            for (_, face) in &load.faces {
                tracer.object(*face);
            }
        }
        for (_, face) in &self.waiting {
            tracer.object(*face);
        }
        for added in &self.added {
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

/// The `FontFace` object of the set's face `id`.
fn face_object(rt: &mut Runtime, realm: u32, id: u32) -> VmResult<Gc<Object>> {
    let added = &state(rt)?.doc.fonts.added;
    if let Some(added) = added.iter().find(|added| added.id == Some(id)) {
        return Ok(added.face);
    }
    same_object(rt, NodeId::DOCUMENT, Slot::FontFace(id), |rt| {
        face::rule_object(rt, realm, id)
    })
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
/// if one failed).
fn settle(rt: &mut Runtime) -> VmResult<()> {
    let fonts = &mut state_mut(rt)?.doc.fonts;
    let waiting = std::mem::take(&mut fonts.waiting);
    let loads = std::mem::take(&mut fonts.loads);
    let mut keep = Vec::new();
    let ids: Vec<u32> = waiting.iter().map(|(id, _)| *id).collect();
    let statuses = engine_mut(rt)?.font_face_statuses(&ids);
    for ((id, object), status) in waiting.into_iter().zip(statuses) {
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
    settle_loads(rt, loads)
}

fn settle_loads(rt: &mut Runtime, loads: Vec<PendingLoad>) -> VmResult<()> {
    let ids: Vec<u32> = loads
        .iter()
        .flat_map(|load| load.faces.iter().map(|(id, _)| *id))
        .collect();
    let mut statuses = engine_mut(rt)?.font_face_statuses(&ids).into_iter();
    let mut keep = Vec::new();
    for load in loads {
        let own: Vec<_> = statuses.by_ref().take(load.faces.len()).collect();
        let failed = own
            .iter()
            .any(|s| matches!(s, None | Some(FontFaceStatus::Error)));
        if failed {
            let error = network_error(rt)?;
            rt.reject_pending_promise(load.promise, error)?;
        } else if own.iter().all(|s| *s == Some(FontFaceStatus::Loaded)) {
            let faces: Vec<Value> = load.faces.iter().map(|(_, face)| (*face).into()).collect();
            let faces = rt.new_array_of(load.realm, &faces)?;
            rt.resolve_pending_promise(load.promise, faces.into())?;
        } else {
            keep.push(load);
        }
    }
    let fonts = &mut state_mut(rt)?.doc.fonts;
    keep.append(&mut fonts.loads);
    fonts.loads = keep;
    Ok(())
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
            list.push(Value::Object(face_object(rt, realm, id)?));
        }
        event::fire(rt, set, "loadingdone", &loaded)?;
        if !failed.is_empty() {
            event::fire(rt, set, "loadingerror", &failed)?;
        }
    }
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
/// `SyntaxError` for another string.
fn parse(rt: &mut Runtime, method: &str, value: &str) -> b::Result<FontSpec> {
    crate::canvas_2d::parse_font(rt, None, value)?.ok_or_else(|| {
        Exception::dom(
            "SyntaxError",
            format!("Failed to execute '{method}' on 'FontFaceSet': Could not resolve '{value}' as a font."),
        )
    })
}

/// A pending promise for the faces `ids` of the set, after asking the engine
/// to start them; it settles at once if they are done.
fn load_faces(cx: &mut Cx<'_>, ids: &[u32]) -> b::Result<Gc<Object>> {
    let realm = cx.realm();
    let promise = cx.rt.new_pending_promise(realm)?;
    if state_mut(cx.rt)?.doc.fonts.loads.len() >= MAX_PENDING_LOADS {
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
    let mut faces = Vec::with_capacity(ids.len());
    for &id in ids {
        faces.push((id, face_object(cx.rt, realm, id)?));
    }
    engine_mut(cx.rt)?.font_faces_load(ids);
    state_mut(cx.rt)?.doc.fonts.loads.push(PendingLoad {
        promise,
        faces,
        realm,
    });
    settle(cx.rt)?;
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
        if face::status_of(rt, Some(id))? != FontFaceStatus::Loading {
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

    fn pair_at(
        cx: &mut Cx<'_>,
        _this: Platform,
        index: u32,
    ) -> b::Result<Option<(Gc<Object>, Gc<Object>)>> {
        let index = index as usize;
        let face = if let Some(id) = engine_mut(cx.rt)?.font_face_id_at(index) {
            let realm = cx.realm();
            Some(face_object(cx.rt, realm, id)?)
        } else {
            let rules = engine_mut(cx.rt)?.font_face_count();
            let added = &state(cx.rt)?.doc.fonts.added;
            index
                .checked_sub(rules)
                .and_then(|index| added.get(index))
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
        let spec = parse(cx.rt, "load", &font)?;
        let ids = engine_mut(cx.rt)?.font_faces_for(&spec, &text);
        load_faces(cx, &ids)
    }

    /// CSS Font Loading §4.1.3 "check": false if a face that the font and
    /// text find is not loaded; true for no face (a system family, or text
    /// that no face covers).
    fn check(cx: &mut Cx<'_>, _this: Platform, font: String, text: String) -> b::Result<bool> {
        let spec = parse(cx.rt, "check", &font)?;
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
