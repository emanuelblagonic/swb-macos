//! `FontFaceSetLoadEvent` (CSS Font Loading Module Level 3 §3.2,
//! <https://drafts.csswg.org/css-font-loading/#fontfacesetloadevent>): the
//! events `loading`, `loadingdone` and `loadingerror` of `document.fonts`.

use swb_js::{Gc, Object, Runtime, Value, VmResult};

use crate::bindings::{self as b, Cx, Platform};
use crate::events::Extra;
use crate::events::misc::{Other, make, other};
use crate::generated as g;
use crate::generated::types::FontFaceSetLoadEventInit;
use crate::state::WebState;

/// The frozen array of `faces`: each read of `fontfaces` makes a new one
/// (Chromium 148, measured; the standard has the same `FrozenArray`).
fn frozen(rt: &mut Runtime, realm: u32, faces: &[Gc<Object>]) -> VmResult<Gc<Object>> {
    let values: Vec<Value> = faces.iter().map(|face| Value::Object(*face)).collect();
    let array = rt.new_array_of(realm, &values)?;
    rt.freeze(array)?;
    Ok(array)
}

/// Fires the trusted event `kind` with `faces` at the set `target`.
pub(super) fn fire(
    rt: &mut Runtime,
    target: Gc<Object>,
    kind: &str,
    faces: &[Value],
) -> VmResult<()> {
    let faces = faces
        .iter()
        .filter_map(|face| match face {
            Value::Object(object) => Some(*object),
            _ => None,
        })
        .collect();
    let extra = Extra::Other(Box::new(Other::FontFaces { faces }));
    let class = g::FONT_FACE_SET_LOAD_EVENT;
    crate::events::fire_at_object(rt, target, class, kind, false, extra).map(drop)
}

impl g::font_face_set_load_event::FontFaceSetLoadEventImpl for WebState {
    fn constructor(
        cx: &mut Cx<'_>,
        kind: String,
        init: FontFaceSetLoadEventInit,
    ) -> b::Result<Gc<Object>> {
        let faces = init.fontfaces.iter().map(|face| face.object).collect();
        let flags = (init.bubbles, init.cancelable, init.composed);
        make(cx, kind, flags, Other::FontFaces { faces })
    }

    fn fontfaces(cx: &mut Cx<'_>, this: Platform) -> b::Result<Gc<Object>> {
        match other(cx, this)? {
            Other::FontFaces { faces } => {
                let faces = faces.clone();
                let realm = cx.realm();
                Ok(frozen(cx.rt, realm, &faces)?)
            }
            _ => Err(b::glue::illegal_invocation()),
        }
    }
}
