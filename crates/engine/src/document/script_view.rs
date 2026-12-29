//! What scripts ask about the view of an element or a point (ADR 0036
//! section 10): `checkVisibility()`, `caretRangeFromPoint()` and
//! `caretPositionFromPoint()`.
//!
//! The standards: CSSOM View
//! (<https://drafts.csswg.org/cssom-view/#dom-element-checkvisibility>,
//! <https://drafts.csswg.org/cssom-view/#dom-document-caretpositionfrompoint>).
//! Values are Chromium 148's (`tools/probes/dom-view-members.json`).

use swb_dom::{Boundary, NodeId};
use swb_layout::Point;
use swb_style::{Display, Visibility};
use swb_web::{CaretHit, ElementVisibility};

use super::DocumentState;
use crate::forms::{ControlType, InputType, value_offset};
use crate::selection;

impl DocumentState {
    /// What `checkVisibility()` asks about `node`, after a flush. The
    /// content of `content-visibility: auto` counts as visible: swb lays it
    /// out and paints it (Chromium skips it off screen).
    pub(crate) fn script_visibility(&mut self, node: NodeId) -> ElementVisibility {
        let nothing = ElementVisibility::default();
        if !self.geometry_flush(node)
            || self.dom.in_closed_details_content(node)
            || self.is_in_drop_down(node)
        {
            return nothing;
        }
        let Some(styles) = self.styles.as_ref() else {
            return nothing;
        };
        let Some(own) = styles.get(node) else {
            return nothing;
        };
        if matches!(own.display, Display::None | Display::Contents) {
            return nothing;
        }
        let mut opaque = own.opacity > 0.0;
        let mut parent = self.dom.flat_parent_element(node);
        while let Some(ancestor) = parent {
            let Some(style) = styles.get(ancestor) else {
                return nothing;
            };
            if style.display == Display::None || style.skips_contents() {
                return nothing;
            }
            opaque &= style.opacity > 0.0;
            parent = self.dom.flat_parent_element(ancestor);
        }
        ElementVisibility {
            rendered: true,
            visible: own.visibility == Visibility::Visible,
            opaque,
        }
    }

    /// The caret position at a point of the viewport, after a layout flush,
    /// as Chromium 148 gives it (measured): a text control gives the control
    /// and an offset in its value (the start above its first line and the
    /// end below its last); other elements as
    /// [`DocumentState::script_caret_below`] says.
    pub(crate) fn script_caret_at(&mut self, x: f64, y: f64) -> Option<CaretHit> {
        if !self.geometry_flush(NodeId::DOCUMENT) {
            return None;
        }
        let point = Point::new(x as f32, y as f32);
        let hit = self
            .script_elements_from_point(x, y, false)
            .first()
            .copied()?;
        if self.forms.value().is_text_control(hit) {
            return self.control_caret_at(hit, point);
        }
        let boundary = self.script_caret_below(hit, point)?;
        Some(CaretHit {
            boundary,
            control: None,
        })
    }

    /// The caret position in the text control `control` at `point`.
    fn control_caret_at(&mut self, control: NodeId, point: Point) -> Option<CaretHit> {
        let parent = self.dom.parent(control)?;
        let index = self.dom.children(parent).position(|n| n == control)?;
        let multi_line = self.forms.value().control_type(control) == Some(ControlType::TextArea);
        let side = multi_line
            .then(|| self.script_control_caret_side(control, point))
            .flatten();
        let end = self.forms.value().get(control)?.edit.text().len();
        let byte = match side {
            Some(std::cmp::Ordering::Less) => 0,
            Some(std::cmp::Ordering::Greater) => end,
            _ => self.control_offset_at(control, point),
        };
        let state = self.forms.value().get(control)?;
        let before = state.edit.text().get(..byte)?;
        let offset = u32::try_from(before.encode_utf16().count()).ok()?;
        Some(CaretHit {
            boundary: Boundary::new(parent, u32::try_from(index).ok()?),
            control: Some((control, offset)),
        })
    }

    /// True for an element that a caret position can only be before or
    /// after: an image, a frame, a video, a canvas, an embedded object, an
    /// `svg` root, a text control or a drop-down list.
    pub(super) fn caret_is_atomic(&self, node: NodeId) -> bool {
        let Some(e) = self.dom.element(node) else {
            return false;
        };
        let named = e.is_html()
            && matches!(
                &*e.name.local,
                "img" | "iframe" | "frame" | "video" | "canvas" | "object" | "embed"
            );
        let svg = e.name.ns == swb_dom::ns!(svg) && &*e.name.local == "svg";
        let control = self
            .forms
            .value()
            .get(node)
            .is_some_and(|s| s.ty.is_text() || s.ty == ControlType::Select);
        named || svg || control
    }

    /// The byte offset in the value of the text control `node` at a point in
    /// viewport coordinates, in the layout as it is.
    pub(crate) fn control_offset_at(&self, node: NodeId, point: Point) -> usize {
        let document_point = Point::new(point.x + self.scroll.x, point.y + self.scroll.y);
        let shown = self
            .fragments
            .as_ref()
            .and_then(|tree| {
                selection::control_offset_at(tree, self.scroll_offsets(), node, document_point)
            })
            .unwrap_or(0) as usize;
        let Some(state) = self.forms.value().get(node) else {
            return 0;
        };
        let password = state.ty == ControlType::Input(InputType::Password);
        match state.edit.shown_composition() {
            Some(composed) => {
                state
                    .edit
                    .offset_of_shown(value_offset(&composed.text, shown, password))
            }
            None => value_offset(state.edit.text(), shown, password),
        }
    }

    /// True for an option (or a group) of a closed drop-down list, whose
    /// box is not in the page.
    fn is_in_drop_down(&self, node: NodeId) -> bool {
        let is_option = |node| {
            let element = self.dom.element(node);
            element.is_some_and(|e| e.is_html() && matches!(&*e.name.local, "option" | "optgroup"))
        };
        let mut top = node;
        while is_option(top) {
            let Some(parent) = self.dom.parent(top) else {
                return false;
            };
            top = parent;
        }
        let state = self.forms.value().get(top);
        top != node && state.is_some_and(|s| s.ty == ControlType::Select && s.display_size == 1)
    }
}
