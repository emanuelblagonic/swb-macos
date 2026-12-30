//! The user's changes of number, date and time fields on macOS ([`FIELD_PARTS`], ADR
//! 0195): the parts of a date, and the arrows of a number. The panels for dates and
//! colors are in `pickers.rs`.
//!
//! The events are those of Chrome 159 there (measured): a step of a number fires
//! `beforeinput` (`insertText`), `input` and `change`; under a held arrow the `change`
//! comes at the release. A date fires `input` and `change` each time its value changes,
//! and nothing while a part is missing.

use swb_dom::NodeId;
use swb_layout::{ControlPart, Point};
use swb_net::ClientId;
use swb_paint::SpinState;
use swb_style::FIELD_PARTS;

use super::Page;
use crate::forms::dates::{DateEntry, Limits, this_year};
use crate::forms::{ControlType, InputType, numbers};
use crate::frames::FrameId;
use crate::input::{Key, Modifiers};
use crate::selection::{PartHit, control_part_at};

/// How long an arrow of a number is held until it steps again, and the time between two
/// steps after that, in ms (measured).
const FIRST_REPEAT: f64 = 500.0;
const NEXT_REPEAT: f64 = 50.0;

/// A press on an arrow of a number field.
#[derive(Clone, Copy, Debug)]
pub(super) struct SpinPress {
    frame: FrameId,
    client: ClientId,
    node: NodeId,
    up: bool,
    /// The page time of the next step.
    next: f64,
    /// The press changed the value: `change` follows at its end.
    changed: bool,
}

impl SpinPress {
    /// The field, if it is in `frame`.
    pub(super) fn node_in(&self, frame: FrameId) -> Option<NodeId> {
        (self.frame == frame).then_some(self.node)
    }
}

impl Page {
    /// True if `node` is a date or time field with parts.
    pub(super) fn is_date(&self, node: NodeId) -> bool {
        let ty = self.control_type(node);
        FIELD_PARTS && matches!(ty, Some(ControlType::Input(InputType::Date(_))))
    }

    /// True if `node` is a field that has no caret: a slider, a color or a date.
    pub(super) fn lacks_caret(&self, node: NodeId) -> bool {
        self.control_type(node)
            .is_some_and(|ty| ty.is_text() && !ty.has_caret())
    }

    fn is_editable(&self, node: NodeId) -> bool {
        let state = self.forms().and_then(|forms| forms.get(node));
        let element = self.document().and_then(|doc| doc.element(node));
        matches!((state, element), (Some(state), Some(e)) if state.is_editable(e))
    }

    /// What the point `point` of the viewport is on in the field `node`.
    pub(super) fn part_at(&self, node: NodeId, point: Point) -> Option<PartHit> {
        let doc = self.doc.as_deref()?;
        let point = Point::new(point.x + doc.scroll.x, point.y + doc.scroll.y);
        control_part_at(doc.fragments.as_ref()?, doc.scroll_offsets(), node, point)
    }

    // ----- Dates -----

    /// Lets `change` change the entry of the date field `node`, and fires the events if its
    /// value is another one then.
    pub(super) fn change_date<T>(
        &mut self,
        node: NodeId,
        change: impl FnOnce(&mut DateEntry, &Limits) -> T,
    ) -> Option<T> {
        let (doc, forms) = self.dom_and_forms()?;
        let (element, state) = (doc.element(node)?, forms.get(node)?);
        let ControlType::Input(InputType::Date(kind)) = state.ty else {
            return None;
        };
        let before = DateEntry::of(element, kind, state);
        let mut entry = before.clone();
        let result = change(&mut entry, &Limits::of(element, kind));
        let edited = !entry.has_same_numbers(&before);
        let changed = forms.set_date(node, entry, edited);
        // An incomplete entry is another state of validity too.
        self.control_changed();
        if changed && self.script_input() {
            self.run_task(|script| script.value_events(node, &["input", "change"]));
        }
        Some(result)
    }

    /// The date field `node` got the focus: its first part is the active one, or the last
    /// one (`last`).
    pub(super) fn enter_date(&mut self, node: NodeId, last: bool) {
        self.change_date(node, |entry, _| entry.enter(last));
    }

    /// A key press on the focused date field `node`; `None` if it does not use the key.
    pub(super) fn date_key(
        &mut self,
        node: NodeId,
        key: &Key,
        modifiers: Modifiers,
    ) -> Option<bool> {
        let command = modifiers.ctrl || modifiers.meta;
        let editable = self.is_editable(node);
        if modifiers.alt {
            let opens = key == &Key::ArrowDown && editable && self.ask_picker(node);
            return opens.then_some(true);
        }
        match key {
            // From the last part, the focus goes to the next element.
            Key::Tab if !command => {
                let moved = self.change_date(node, |entry, _| entry.step_part(modifiers.shift));
                return moved.filter(|&moved| moved);
            }
            Key::ArrowLeft | Key::ArrowRight if !command => {
                let back = key == &Key::ArrowLeft;
                self.change_date(node, |entry, _| entry.step_part(back));
            }
            Key::Enter => {
                self.change_date(node, |entry, _| entry.finish_part());
                self.implicit_submission(node);
            }
            Key::ArrowUp | Key::ArrowDown if !command => {
                if editable {
                    let down = key == &Key::ArrowDown;
                    self.change_date(node, |entry, limits| entry.step(down, limits, this_year()));
                }
            }
            Key::Backspace | Key::Delete => {
                if editable {
                    self.change_date(node, |entry, _| entry.clear(command));
                }
            }
            Key::Character(text) if !command => {
                if editable && text == " " {
                    self.ask_picker(node);
                } else if editable {
                    self.change_date(node, |entry, limits| {
                        for c in text.chars() {
                            entry.type_character(c, limits);
                        }
                    });
                }
            }
            _ => return None,
        }
        Some(true)
    }

    /// The date field `node` lost the focus.
    pub(super) fn leave_date(&mut self, node: NodeId) {
        let editable = self.is_editable(node);
        self.change_date(node, |entry, _| {
            if editable {
                entry.finish_part();
            } else {
                entry.forget_typed();
            }
        });
    }

    /// A press at `point` on `node`: in a date field, the part there is the active one. Next
    /// to the parts nothing changes.
    pub(super) fn press_date(&mut self, node: NodeId, point: Point) {
        if self.is_date(node)
            && let Some(PartHit::Piece(piece)) = self.part_at(node, point)
        {
            self.change_date(node, |entry, _| entry.go_to_piece(piece));
        }
    }

    /// A click at `point` on `node`: on the icon of a date field, it opens the panel.
    pub(super) fn click_icon(&mut self, node: NodeId, point: Point) {
        let icon = matches!(
            self.part_at(node, point),
            Some(PartHit::Part(ControlPart::Calendar | ControlPart::Clock, _))
        );
        if icon && self.is_date(node) && self.is_editable(node) {
            self.ask_picker(node);
        }
    }

    // ----- Numbers -----

    /// A key press on the focused number field `node`: the arrows step. False for the other
    /// keys, which edit its text.
    pub(super) fn number_key(&mut self, node: NodeId, key: &Key, modifiers: Modifiers) -> bool {
        let steps = matches!(key, Key::ArrowUp | Key::ArrowDown);
        if !FIELD_PARTS || !steps || modifiers.ctrl || modifiers.meta || modifiers.alt {
            return false;
        }
        if self.step_number(node, key == &Key::ArrowDown) {
            self.number_committed(node);
        }
        true
    }

    /// Gives the number field `node` the next value, or the one before (`down`). True if it
    /// changed.
    fn step_number(&mut self, node: NodeId, down: bool) -> bool {
        let next = |page: &Page| {
            let element = page.document()?.element(node)?;
            let value = page.control_value(node)?;
            numbers::stepped_by_user(element, &value, down)
        };
        let Some(value) = next(self).filter(|_| self.is_editable(node)) else {
            return false;
        };
        let scripted = self.script_input();
        if scripted && !self.fire_input(true, node, "insertText", Some(&value)) {
            return false;
        }
        // A listener may have changed the page.
        if self.control_type(node) != Some(ControlType::Input(InputType::Number))
            || !self.is_editable(node)
        {
            return false;
        }
        if let Some(doc) = self.doc.as_deref_mut() {
            doc.note_user_edit(node);
        }
        let changed = self
            .dom_and_forms()
            .is_some_and(|(doc, forms)| forms.set_by_user(doc, node, &value));
        if changed {
            self.control_changed();
            if scripted {
                self.run_task(|script| script.value_events(node, &["input"]));
            }
        }
        changed
    }

    /// Fires the `change` of the steps of the number field `node`.
    fn number_committed(&mut self, node: NodeId) {
        // After this, the field is as if the user had not edited it: no second `change` when
        // it loses the focus.
        let pending = self
            .doc
            .as_deref_mut()
            .is_some_and(|doc| doc.script_take_pending_change(node));
        if pending && self.script_input() {
            self.run_task(|script| script.value_events(node, &["change"]));
        }
    }

    /// Whether `point` is on the upper (true) or the lower arrow of the number field `node`.
    pub(super) fn arrow_at(&self, node: NodeId, point: Point) -> Option<bool> {
        if !FIELD_PARTS || self.control_type(node)? != ControlType::Input(InputType::Number) {
            return None;
        }
        let Some(PartHit::Part(ControlPart::Spin, rect)) = self.part_at(node, point) else {
            return None;
        };
        let y = point.y + self.doc.as_deref()?.scroll.y;
        Some(y < rect.y + rect.height / 2.0)
    }

    /// The primary button went down on an arrow of the number field `node`.
    pub(super) fn press_arrow(&mut self, node: NodeId, up: bool) {
        let Some(client) = self.doc.as_deref().map(|doc| doc.client) else {
            return;
        };
        let changed = self.step_number(node, !up);
        self.spin = Some(SpinPress {
            frame: self.active_frame,
            client,
            node,
            up,
            next: self.clock.now() + FIRST_REPEAT,
            changed,
        });
    }

    /// When the arrow that is held down steps again.
    pub(super) fn arrow_due(&self) -> Option<f64> {
        self.spin.map(|press| press.next)
    }

    /// The step of an arrow that is held down, when it is due: only while the pointer is on
    /// it. True if the value changed.
    pub(super) fn repeat_arrow(&mut self) -> bool {
        let now = self.clock.now();
        let Some(press) = self.spin.filter(|press| !self.lent && press.next <= now) else {
            return false;
        };
        let stepped = self.in_frame(press.frame, |page| {
            let same = page
                .doc
                .as_deref()
                .is_some_and(|d| d.client == press.client);
            if !same || page.input.press.is_none() {
                return None;
            }
            let on = page
                .input
                .pointer
                .and_then(|point| page.arrow_at(press.node, point));
            Some(on == Some(press.up) && page.step_number(press.node, !press.up))
        });
        let Some(changed) = stepped.flatten() else {
            self.spin = None;
            return false;
        };
        // A listener may have ended the press.
        if let Some(spin) = &mut self.spin {
            spin.next = now + NEXT_REPEAT;
            spin.changed |= changed;
        }
        changed
    }

    /// The button went up.
    pub(super) fn release_arrow(&mut self) {
        if let Some(press) = self.spin.take() {
            if press.changed {
                self.number_committed(press.node);
            }
            self.input.hover_stale = true;
        }
    }

    /// The pointer is at `point`, over `node` of the active document, or left it: the arrow
    /// under it shows that. True if that changed the picture.
    pub(super) fn point_at_arrow(&mut self, node: Option<NodeId>, point: Point) -> bool {
        let state = node.and_then(|node| {
            let up = self.arrow_at(node, point)?;
            let pressed = self.spin.is_some_and(|p| p.node == node && p.up == up);
            Some((node, SpinState { up, pressed }))
        });
        self.doc
            .as_deref_mut()
            .is_some_and(|doc| doc.show_arrow(state))
    }
}
