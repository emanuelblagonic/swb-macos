//! The fonts that scripts make: `new FontFace()` and the faces that they
//! add to `document.fonts` (CSS Font Loading Module Level 3,
//! <https://drafts.csswg.org/css-font-loading/>; ADR 0051 section 13).
//!
//! A face lives in the font context next to the faces of the `@font-face`
//! rules (`swb_text`, `web/script.rs`) and loads like them, with the same
//! limits. The JavaScript object holds a [`ScriptFontFace::token`]: a face
//! that is not in `document.fonts` goes when its object went.

use std::collections::HashMap;
use std::sync::Arc;

use swb_style::FontFace;
use swb_text::{FontContext, WebFaceId};
use swb_web::{FontFaceError, FontFaceStatus, ScriptFontFace};

use super::DocumentState;
use crate::web_fonts::FACE_COST;
use swb_layout::web_font_face;

/// The most faces of scripts that a document has at a time.
const MAX_FACES: usize = 4096;

/// The most bytes of decoded font data that the scripts of a document give
/// as buffers, of the faces that live.
const MAX_BUFFER_BYTES: usize = 256 << 20;

/// The number of faces at which the first search for the ones without an
/// object starts; each search doubles it.
const FIRST_SWEEP: usize = 64;

/// The faces that the scripts of a document made.
#[derive(Debug, Default)]
pub(crate) struct ScriptFaces {
    faces: HashMap<u32, ScriptFace>,
    /// The number of faces at which the next sweep runs.
    next_sweep: usize,
}

#[derive(Debug)]
struct ScriptFace {
    id: WebFaceId,
    token: Arc<()>,
    /// The face is in `document.fonts`.
    attached: bool,
    /// The bytes of the decoded buffer.
    bytes: usize,
}

impl ScriptFaces {
    fn bytes(&self) -> usize {
        self.faces.values().map(|face| face.bytes).sum()
    }
}

impl DocumentState {
    /// Runs `f` with the font context, with the faces of the rules up to
    /// date (see [`DocumentState::prepare_web_faces`]).
    fn with_faces<R>(
        &mut self,
        f: impl FnOnce(&mut DocumentState, &mut FontContext) -> R,
    ) -> Option<R> {
        self.with_lent_fonts(|doc, fonts| {
            doc.prepare_web_faces(fonts);
            f(doc, fonts)
        })
    }

    /// `new FontFace()` with the descriptors `face` and, for a face of a
    /// buffer, its bytes: the font is decoded and parsed at once (measured:
    /// `status` is `loaded` after the constructor).
    pub(crate) fn script_font_face(
        &mut self,
        face: &FontFace,
        data: Option<&[u8]>,
    ) -> Result<ScriptFontFace, FontFaceError> {
        let made = self.with_lent_fonts(|doc, fonts| doc.make_script_face(face, data, fonts));
        made.unwrap_or(Err(FontFaceError::TooMany))
    }

    fn make_script_face(
        &mut self,
        face: &FontFace,
        data: Option<&[u8]>,
        fonts: &mut FontContext,
    ) -> Result<ScriptFontFace, FontFaceError> {
        let data = match data {
            None => None,
            Some(data) => {
                let decoded = swb_text::decode_web_font("a buffer of a script", data);
                Some(decoded.map_err(|error| {
                    log::warn!("new FontFace(): {error}");
                    FontFaceError::InvalidData
                })?)
            }
        };
        let bytes = data.as_ref().map_or(0, |data| data.len());
        self.make_room(bytes, fonts)?;
        if data.is_some() && !self.web_fonts.admit(bytes + FACE_COST) {
            return Err(FontFaceError::TooMany);
        }
        let id = fonts.add_script_face(web_font_face(face));
        if let Some(data) = data
            && let Err(error) = fonts.load_script_face(id, &data)
        {
            log::warn!("new FontFace(): {error}");
            fonts.retain_script_faces(|face| face != id);
            return Err(FontFaceError::InvalidData);
        }
        let token = Arc::new(());
        self.web_fonts.scripts.faces.insert(
            id.raw(),
            ScriptFace {
                id,
                token: Arc::clone(&token),
                attached: false,
                bytes,
            },
        );
        Ok(ScriptFontFace {
            id: id.raw(),
            token,
        })
    }

    /// Makes room for one more face with `bytes` of data: the faces that no
    /// object names any more go, when there are many.
    fn make_room(&mut self, bytes: usize, fonts: &mut FontContext) -> Result<(), FontFaceError> {
        let full = |faces: &ScriptFaces| {
            faces.faces.len() >= MAX_FACES || faces.bytes().saturating_add(bytes) > MAX_BUFFER_BYTES
        };
        let scripts = &mut self.web_fonts.scripts;
        if scripts.faces.len() >= scripts.next_sweep.max(FIRST_SWEEP) || full(scripts) {
            scripts
                .faces
                .retain(|_, face| face.attached || Arc::strong_count(&face.token) > 1);
            scripts.next_sweep = scripts.faces.len() * 2;
            let kept = &self.web_fonts.scripts.faces;
            fonts.retain_script_faces(|id| kept.contains_key(&id.raw()));
            self.web_fonts
                .release_faces(|id| fonts.web_face_status(id).is_some());
        }
        if full(&self.web_fonts.scripts) {
            log::warn!(
                "the scripts of the document made more than {MAX_FACES} fonts or {MAX_BUFFER_BYTES} bytes of fonts"
            );
            return Err(FontFaceError::TooMany);
        }
        Ok(())
    }

    /// Changes the descriptors of the face `id` of a script.
    pub(crate) fn update_script_font_face(&mut self, id: u32, face: &FontFace) {
        let Some(id) = self.web_fonts.scripts.faces.get(&id).map(|face| face.id) else {
            return;
        };
        self.with_lent_fonts(|doc, fonts| {
            fonts.update_script_face(id, web_font_face(face));
            if fonts.web_face_in_set(id) {
                doc.font_faces_changed();
            }
        });
    }

    /// Adds the face `id` of a script to `document.fonts`, or takes it out.
    pub(crate) fn attach_script_font_face(&mut self, id: u32, attach: bool) {
        let Some(face) = self.web_fonts.scripts.faces.get_mut(&id) else {
            return;
        };
        if face.attached == attach {
            return;
        }
        face.attached = attach;
        let id = face.id;
        self.with_faces(|doc, fonts| {
            fonts.attach_script_face(id, attach);
            if !attach {
                doc.web_fonts.face_leaves(id);
            } else if fonts.web_face_status(id) == Some(FontFaceStatus::Loading) {
                doc.web_fonts.face_starts(id);
            }
            doc.font_faces_changed();
        });
    }
}
