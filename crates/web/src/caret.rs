//! The positions in the text at a point: `caretRangeFromPoint()` and
//! `caretPositionFromPoint()` with `CaretPosition` (CSSOM View,
//! <https://drafts.csswg.org/cssom-view/#dom-document-caretpositionfrompoint>;
//! ADR 0036 section 10).
//!
//! Values are Chromium 148's (measured in `tools/probes/dom-view-members.json`).
//! A position in a shadow tree becomes the place before the host, except in
//! the roots that `shadowRoots` of `caretPositionFromPoint()` names. In a
//! text control `caretRangeFromPoint()` gives the place of the control in its
//! parent, and `caretPositionFromPoint()` the control with an offset in its
//! value. Departure: only the window's document has positions (the document
//! of a frame, as `elementFromPoint()` of a frame, has no layout here).

use std::collections::HashSet;

use swb_dom::{Boundary, LiveRange, NodeId};
use swb_js::{Gc, GenericData, Object, Tracer};

use crate::bindings::{self as b, Cx, Exception, Platform};
use crate::generated as g;
use crate::generated::types::CaretPositionFromPointOptions;
use crate::host::CaretHit;
use crate::state::{WebState, dom, engine_laid_out};

/// The host data of a `CaretPosition`.
struct PositionData {
    offset: u32,
    /// The offset of the caret in the node; `None` in a text control.
    place: Option<u32>,
    /// The document and the node. It follows the node into another document.
    word: u64,
}

impl PositionData {
    fn node(&self) -> b::Result<NodeId> {
        let parts = b::word_parts(self.word);
        let (_, node) = parts.ok_or_else(|| Exception::type_error("Illegal invocation"))?;
        Ok(node)
    }
}

impl GenericData for PositionData {
    fn host_word(&self) -> Option<u64> {
        Some(self.word)
    }

    fn set_host_word(&mut self, word: u64) {
        self.word = word;
    }

    fn trace(&self, _tracer: &mut Tracer<'_>) {}

    fn heap_size(&self) -> usize {
        0
    }
}

/// How many nested shadow roots the search for the roots to show goes
/// through before it gives up and takes the place of the outermost host.
const MAX_ROOT_STEPS: usize = 256;

/// The caret at a point of the viewport, or `None` outside it. A position in
/// a shadow tree becomes the place of its host, unless the root is in
/// `shown`.
fn caret_at(
    cx: &mut Cx<'_>,
    document: NodeId,
    x: f64,
    y: f64,
    shown: &HashSet<NodeId>,
) -> b::Result<Option<CaretHit>> {
    if document != NodeId::DOCUMENT {
        return Ok(None);
    }
    let viewport = engine_laid_out(cx.rt)?.viewport();
    let inside = (0.0..viewport.width).contains(&x) && (0.0..viewport.height).contains(&y);
    if !inside {
        return Ok(None);
    }
    let hit = engine_laid_out(cx.rt)?.caret_at(x, y);
    cx.rt.check_time()?;
    let Some(hit) = hit else {
        return Ok(None);
    };
    Ok(retarget_hit(dom(cx.rt)?, hit, shown))
}

/// `hit` with its position moved out of the shadow trees that `shown` does
/// not name: before the host.
fn retarget_hit(
    dom: &swb_dom::Document,
    mut hit: CaretHit,
    shown: &HashSet<NodeId>,
) -> Option<CaretHit> {
    let mut steps = 0;
    loop {
        let node = hit.boundary.node;
        let root = dom.root(node);
        let data = dom
            .shadow_root_data(root)
            .filter(|_| !shown.contains(&root));
        let Some(data) = data else {
            return Some(hit);
        };
        steps += 1;
        let host = if steps > MAX_ROOT_STEPS {
            // A very deep nest: the host of the outermost root at once.
            dom.retarget(node, NodeId::DOCUMENT)
        } else {
            data.host
        };
        hit = CaretHit {
            boundary: before(dom, host)?,
            control: None,
        };
    }
}

/// The boundary point before `node` in its parent.
fn before(dom: &swb_dom::Document, node: NodeId) -> Option<Boundary> {
    let parent = dom.parent(node)?;
    let index = dom.children(parent).position(|child| child == node)?;
    Some(Boundary::new(parent, u32::try_from(index).ok()?))
}

/// `document.caretRangeFromPoint()`. In a text control it is the place of
/// the control (measured).
pub(crate) fn range_from_point(
    cx: &mut Cx<'_>,
    document: NodeId,
    x: i32,
    y: i32,
) -> b::Result<Option<Gc<Object>>> {
    let none = HashSet::new();
    let Some(hit) = caret_at(cx, document, f64::from(x), f64::from(y), &none)? else {
        return Ok(None);
    };
    crate::range::create_at(cx, hit.boundary).map(Some)
}

/// `document.caretPositionFromPoint()`. In a text control it is the control
/// with an offset in its value.
pub(crate) fn position_from_point(
    cx: &mut Cx<'_>,
    document: NodeId,
    x: f64,
    y: f64,
    options: CaretPositionFromPointOptions,
) -> b::Result<Option<Gc<Object>>> {
    let shown: HashSet<NodeId> = options.shadow_roots.into_iter().collect();
    let Some(hit) = caret_at(cx, document, x, y, &shown)? else {
        return Ok(None);
    };
    let (node, offset, place) = if let Some((control, offset)) = hit.control {
        (control, offset, None)
    } else {
        let Boundary { node, offset } = hit.boundary;
        let api_offset = crate::range::api_offset(dom(cx.rt)?, node, offset);
        (node, api_offset, Some(offset))
    };
    let word = b::word_of(crate::state::document_key(cx.rt)?, node);
    let data = cx.rt.alloc_host_data(PositionData {
        offset,
        place,
        word,
    })?;
    let realm = cx.realm();
    Ok(Some(cx.rt.new_host_object(
        realm,
        g::CARET_POSITION,
        data,
    )?))
}

fn data<'a>(cx: &'a Cx<'_>, this: Platform) -> b::Result<&'a PositionData> {
    b::glue::generic_data::<PositionData>(cx.rt, this)
}

impl g::caret_position::CaretPositionImpl for WebState {
    fn offset_node(cx: &mut Cx<'_>, this: Platform) -> b::Result<NodeId> {
        data(cx, this)?.node()
    }

    fn offset(cx: &mut Cx<'_>, this: Platform) -> b::Result<u32> {
        Ok(data(cx, this)?.offset)
    }

    /// The rectangle of the caret; an empty one without a box for it.
    fn get_client_rect(cx: &mut Cx<'_>, this: Platform) -> b::Result<Option<Gc<Object>>> {
        let (node, offset, place) = {
            let data = data(cx, this)?;
            (data.node()?, data.offset, data.place)
        };
        let rect = match place {
            Some(place) => {
                let range = LiveRange::collapsed_at(Boundary::new(node, place));
                engine_laid_out(cx.rt)?.range_rects(range).first().copied()
            }
            None => engine_laid_out(cx.rt)?.control_caret_rect(node, offset),
        };
        cx.rt.check_time()?;
        // A position without a box (its node left the document) has an
        // empty rectangle (Chromium).
        let rect = rect.unwrap_or_default();
        let realm = cx.realm();
        Ok(Some(crate::cssom_view::new_rect(cx.rt, realm, rect)?))
    }
}
