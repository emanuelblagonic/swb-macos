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

/// The frozen array of `faces` (the same array at each read of
/// `fontfaces`).
fn frozen(rt: &mut Runtime, realm: u32, faces: &[Value]) -> VmResult<Gc<Object>> {
    let array = rt.new_array_of(realm, faces)?;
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
    let realm = crate::state::doc_realm(rt)?;
    let faces = frozen(rt, realm, faces)?;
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
        let realm = cx.realm();
        let faces: Vec<Value> = init
            .fontfaces
            .iter()
            .map(|face| Value::Object(face.object))
            .collect();
        let faces = frozen(cx.rt, realm, &faces)?;
        let flags = (init.bubbles, init.cancelable, init.composed);
        make(cx, kind, flags, Other::FontFaces { faces })
    }

    fn fontfaces(cx: &mut Cx<'_>, this: Platform) -> b::Result<Gc<Object>> {
        match other(cx, this)? {
            Other::FontFaces { faces } => Ok(*faces),
            _ => Err(b::glue::illegal_invocation()),
        }
    }
}
