//! The positions in the text at a point: `caretRangeFromPoint()` and
//! `caretPositionFromPoint()` with `CaretPosition` (CSSOM View,
//! <https://drafts.csswg.org/cssom-view/#dom-document-caretpositionfrompoint>;
//! ADR 0173).

use swb_dom::{Boundary, LiveRange, NodeId};
use swb_js::{Gc, GenericData, Object, Tracer};

use crate::bindings::{self as b, Cx, Exception, Platform};
use crate::generated as g;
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

/// The caret at a point of the viewport, or `None` outside it. A position
/// in a shadow tree becomes the place of the host.
fn caret_at(cx: &mut Cx<'_>, document: NodeId, x: f64, y: f64) -> b::Result<Option<CaretHit>> {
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
    let Some(mut hit) = hit else {
        return Ok(None);
    };
    let dom = dom(cx.rt)?;
    let node = hit.boundary.node;
    let seen = dom.retarget(node, NodeId::DOCUMENT);
    if seen != node && dom.root(node) != NodeId::DOCUMENT {
        let Some(boundary) = before(dom, seen) else {
            return Ok(None);
        };
        hit = CaretHit {
            boundary,
            control: None,
        };
    }
    Ok(Some(hit))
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
    let Some(hit) = caret_at(cx, document, f64::from(x), f64::from(y))? else {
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
) -> b::Result<Option<Gc<Object>>> {
    let Some(hit) = caret_at(cx, document, x, y)? else {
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

    /// The rectangle of the caret. Departure: `null` in a text control.
    fn get_client_rect(cx: &mut Cx<'_>, this: Platform) -> b::Result<Option<Gc<Object>>> {
        let data = data(cx, this)?;
        let Some(offset) = data.place else {
            return Ok(None);
        };
        let range = LiveRange::collapsed_at(Boundary::new(data.node()?, offset));
        let rects = engine_laid_out(cx.rt)?.range_rects(range);
        cx.rt.check_time()?;
        let Some(&rect) = rects.first() else {
            return Ok(None);
        };
        let realm = cx.realm();
        Ok(Some(crate::cssom_view::new_rect(cx.rt, realm, rect)?))
    }
}
