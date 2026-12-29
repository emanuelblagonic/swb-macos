//! The faces that scripts make (`new FontFace()`, CSS Font Loading Module
//! Level 3, <https://drafts.csswg.org/css-font-loading/>; ADR 0051 section 13).
//!
//! They live next to the faces of the `@font-face` rules and load in the
//! same way. A face takes part in the matching only while it is attached
//! (it is in `document.fonts`): after the faces of the rules, in the order
//! of the attachments, so a face that was added later wins over an equal
//! one. A face that is not attached can load too.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;

use super::{WebFace, WebFaceId, WebFaceStatus, WebFontFace, WebState};
use crate::context::{FaceState, FontContext};
use crate::error::TextError;
use crate::face::normalize_ranges;

impl FontContext {
    /// Adds a face of a script; it is not attached yet.
    pub fn add_script_face(&mut self, desc: WebFontFace) -> WebFaceId {
        let id = self.web.new_id();
        let range = Arc::from(normalize_ranges(desc.unicode_range.clone()));
        self.web.faces.push(WebFace {
            id,
            desc,
            range,
            state: WebState::Unloaded,
            script: true,
            attached: None,
        });
        id
    }

    /// Uses `data` (decoded OpenType data) for the script face `id`, which
    /// no source loads: `new FontFace()` with a buffer. On an error the face
    /// has failed.
    pub fn load_script_face(&mut self, id: WebFaceId, data: &Arc<[u8]>) -> Result<(), TextError> {
        let Some(index) = self.script_face_index(id) else {
            return Ok(());
        };
        if self.web.faces[index].state != WebState::Unloaded {
            return Ok(());
        }
        self.web.faces[index].state = WebState::Requested;
        let result = self.load_web_face(id, PathBuf::from("a buffer of a script"), data, 0);
        if result.is_err() {
            self.web_font_failed(id);
        }
        result
    }

    /// Changes the descriptors of the script face `id`. Its loading state
    /// stays: a loaded face uses the new descriptors with the same data.
    pub fn update_script_face(&mut self, id: WebFaceId, desc: WebFontFace) {
        let Some(index) = self.script_face_index(id) else {
            return;
        };
        let face = &mut self.web.faces[index];
        if face.desc == desc {
            return;
        }
        let renamed = face.desc.family != desc.family;
        face.range = Arc::from(normalize_ranges(desc.unicode_range.clone()));
        face.desc = desc;
        if let WebState::Loaded(loaded) = face.state {
            face.state = WebState::Requested;
            self.reload_script_face(id, loaded);
        }
        if renamed {
            self.index_web_families();
        }
        self.web.clear_composites();
    }

    /// Parses the data of the face `loaded` again for the web face `id`.
    fn reload_script_face(&mut self, id: WebFaceId, loaded: usize) {
        let source = self.faces.get(loaded).and_then(|face| match &face.state {
            FaceState::Loaded(font) => Some((face.desc.path.clone(), font.shared_data())),
            _ => None,
        });
        let index = self.faces.get(loaded).map_or(0, |face| face.desc.index);
        self.unload_face(loaded);
        let result = source.map(|(path, data)| self.load_web_face(id, path, &data, index));
        if !matches!(result, Some(Ok(()))) {
            self.web_font_failed(id);
        }
    }

    /// Attaches the script face `id` after the others, or detaches it.
    pub fn attach_script_face(&mut self, id: WebFaceId, attach: bool) {
        let Some(index) = self.script_face_index(id) else {
            return;
        };
        if self.web.faces[index].attached.is_some() == attach {
            return;
        }
        self.web.attachments += 1;
        self.web.faces[index].attached = attach.then_some(self.web.attachments);
        self.index_web_families();
        self.web.clear_composites();
    }

    /// Unloads the script faces for which `kept` is false.
    pub fn retain_script_faces(&mut self, kept: impl Fn(WebFaceId) -> bool) {
        let faces = std::mem::take(&mut self.web.faces);
        let (keep, drop): (Vec<_>, Vec<_>) =
            faces.into_iter().partition(|f| !f.script || kept(f.id));
        self.web.faces = keep;
        if drop.is_empty() {
            return;
        }
        for face in &drop {
            if let WebState::Loaded(index) = face.state {
                self.unload_face(index);
            }
        }
        self.web
            .requests
            .retain(|id| !drop.iter().any(|f| f.id == *id));
        self.index_web_families();
        self.web.clear_composites();
    }

    fn script_face_index(&self, id: WebFaceId) -> Option<usize> {
        self.web.index_of(id).filter(|&i| self.web.faces[i].script)
    }

    /// The ids of the faces of the rules, in rule order.
    pub fn rule_face_ids(&self) -> Vec<WebFaceId> {
        let rules = self.web.faces.iter().filter(|f| !f.script);
        rules.map(|f| f.id).collect()
    }

    /// The face with the number `raw`, attached or not.
    pub fn web_face_id(&self, raw: u32) -> Option<WebFaceId> {
        self.web.index_of(WebFaceId(raw)).map(|_| WebFaceId(raw))
    }

    /// True if the face takes part in the matching: a face of a rule, or an
    /// attached face of a script.
    pub fn web_face_in_set(&self, id: WebFaceId) -> bool {
        self.web
            .index_of(id)
            .is_some_and(|i| self.web.faces[i].in_set())
    }

    /// [`FontContext::web_face_status`] of the faces with the numbers `raw`.
    pub fn web_face_statuses(&self, raw: &[u32]) -> Vec<Option<WebFaceStatus>> {
        if raw.len() <= 4 {
            let state = |id: &u32| self.web.faces.iter().find(|f| f.id.0 == *id);
            return raw
                .iter()
                .map(|id| state(id).map(|f| f.state.status()))
                .collect();
        }
        let states: HashMap<u32, WebState> =
            self.web.faces.iter().map(|f| (f.id.0, f.state)).collect();
        raw.iter()
            .map(|id| states.get(id).map(|state| state.status()))
            .collect()
    }
}
