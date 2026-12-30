//! The user's input as DOM events (ADR 0028 section 11 and "Feature 6d2
//! notes"). With scripts on, each input of the user is a task of the user
//! interaction source: the page hit-tests, fires the events at the target,
//! and runs the default action only if no listener canceled the event. This
//! file has the events of the pointer, the mouse, the wheel, the keys and
//! the edits (the frame that fires `scroll` is in `rendering_update.rs`); `input.rs`
//! has the flow of each input and calls these functions when
//! [`Page::script_input`] is true.
//!
//! Specifications: UI Events (<https://www.w3.org/TR/uievents/>: mouse,
//! wheel and keyboard events), Pointer Events
//! (<https://www.w3.org/TR/pointerevents/>), Input Events
//! (<https://www.w3.org/TR/input-events-2/>), the HTML focus steps
//! (<https://html.spec.whatwg.org/multipage/interaction.html#focus-update-steps>)
//! and "update the rendering"
//! (<https://html.spec.whatwg.org/multipage/webappapis.html#update-the-rendering>)
//! for `scroll`.
//!
//! The event orders and attributes are Chromium 148's, measured with
//! `tools/probes/web-input-real.json` (Playwright's mouse and keyboard
//! against the same steps through the automation API in swb).

use std::collections::HashMap;

use swb_dom::NodeId;
use swb_layout::Point;
use swb_web::{DispatchTarget, EventInterface, TrustedEvent, UserEvent, UserKind, modifiers};

use super::Page;
use crate::input::{KeyInfo, Modifiers, MouseButton};

use crate::document::pointer_capture::MOUSE_POINTER_ID;

/// The boxes of the elements for the layout and the scroll offsets they
/// were collected for.
#[derive(Clone, Debug, Default)]
pub(super) struct BoxCache {
    serial: u64,
    scroll: Point,
    offsets: HashMap<NodeId, Point>,
    boxes: HashMap<NodeId, swb_layout::Rect>,
}

/// The interface and flags of an event type of the user's input.
struct Spec {
    kind: UserKind,
    bubbles: bool,
    cancelable: bool,
    composed: bool,
}

/// The interface, `bubbles`, `cancelable` and `composed` of each event type
/// (measured; `wheel` is cancelable only with a blocking listener, which
/// the bindings decide).
fn spec(name: &str) -> Spec {
    let (kind, bubbles, cancelable, composed) = match name {
        "pointerenter" | "pointerleave" => (UserKind::Pointer, false, false, false),
        "mouseenter" | "mouseleave" => (UserKind::Mouse, false, false, false),
        "pointerover" | "pointerout" | "pointermove" | "pointerdown" | "pointerup" | "click"
        | "auxclick" | "contextmenu" => (UserKind::Pointer, true, true, true),
        "gotpointercapture" | "lostpointercapture" => (UserKind::Pointer, true, false, true),
        "wheel" => (UserKind::Wheel, true, true, true),
        "keydown" | "keyup" | "keypress" => (UserKind::Keyboard, true, true, true),
        "beforeinput" => (UserKind::Input, true, true, true),
        "textInput" => (UserKind::Text, true, true, true),
        "input" => (UserKind::Input, true, false, true),
        _ => (UserKind::Mouse, true, true, true),
    };
    Spec {
        kind,
        bubbles,
        cancelable,
        composed,
    }
}

/// `button` of a mouse button.
fn button_index(button: MouseButton) -> i16 {
    match button {
        MouseButton::Primary => 0,
        MouseButton::Middle => 1,
        MouseButton::Secondary => 2,
        MouseButton::Back => 3,
        MouseButton::Forward => 4,
    }
}

/// The bit of a mouse button in `buttons`.
pub(super) fn button_bit(button: MouseButton) -> u16 {
    match button {
        MouseButton::Primary => 1,
        MouseButton::Secondary => 2,
        MouseButton::Middle => 4,
        MouseButton::Back => 8,
        MouseButton::Forward => 16,
    }
}

/// The modifier bits of an event.
pub(super) fn modifier_bits(m: Modifiers) -> u16 {
    let bit = |on: bool, bit: u16| if on { bit } else { 0 };
    bit(m.ctrl, modifiers::CONTROL)
        | bit(m.shift, modifiers::SHIFT)
        | bit(m.alt, modifiers::ALT)
        | bit(m.meta, modifiers::META)
}

/// The press of a mouse button that is in progress, for the events that
/// follow it.
#[derive(Clone, Copy, Debug)]
pub(super) struct Down {
    pub(super) button: MouseButton,
    /// The event target of the press.
    pub(super) target: NodeId,
    /// The click count (`detail`).
    pub(super) count: u32,
    /// False if the `pointerdown` was canceled: the compatibility mouse
    /// events are not fired for this press.
    pub(super) compat: bool,
}

impl Page {
    /// True if the user's input becomes DOM events: the document has a
    /// script runtime that is not busy and not stopped. After the time
    /// limits stopped the scripts, the input works as with JavaScript off.
    pub(super) fn script_input(&self) -> bool {
        !self.lent
            && self
                .frame_runtime(self.active_frame)
                .is_some_and(|(script, _)| !script.stopped())
    }

    /// True if `node` is in the document.
    pub(super) fn is_connected(&self, node: NodeId) -> bool {
        self.document().is_some_and(|d| d.is_connected(node))
    }

    /// The event target at a point in viewport coordinates: the element of
    /// the hit node (an element of a shadow tree is the target; the dispatch
    /// retargets it for listeners outside the tree, ADR 0036 section 7),
    /// else the root element (a point outside every box is on the canvas of
    /// the root element, as in Chromium).
    pub(super) fn target_at(&mut self, point: Point) -> Option<NodeId> {
        let hit = self.hit_doc(point.x, point.y);
        let doc = self.doc.as_ref()?;
        hit.and_then(|h| doc.element_of(h.node))
            .or_else(|| doc.dom().element_children(NodeId::DOCUMENT).next())
    }

    /// The target of a press, a release or a wheel at `point`: the locked
    /// element while the pointer is locked, else the capture target, else
    /// the element under the point.
    pub(super) fn pointer_target(&mut self, point: Point) -> Option<NodeId> {
        if let Some((element, _)) = self.locked_target() {
            return Some(element);
        }
        self.capture_target().or_else(|| self.target_at(point))
    }

    /// The target of the key events: the focused element, else the body
    /// (the root element without one).
    pub(super) fn key_target(&self) -> Option<NodeId> {
        let doc = self.doc.as_ref()?;
        if let Some(focus) = doc.states.focus.filter(|&n| doc.dom().is_connected(n)) {
            return Some(focus);
        }
        let dom = doc.dom();
        let root = dom.element_children(NodeId::DOCUMENT).next()?;
        let body = dom.element_children(root).find(|&c| {
            dom.is_html_element(c, &swb_dom::local_name!("body"))
                || dom.is_html_element(c, &swb_dom::local_name!("frameset"))
        });
        Some(body.unwrap_or(root))
    }

    /// Fires `event` of type `kind` at `target` as a task. Returns false
    /// if a listener canceled it. A target that left the document gets
    /// nothing (true).
    fn fire(&mut self, kind: &str, target: NodeId, event: UserEvent) -> bool {
        self.fire_verified(kind, target, event, None)
    }

    /// [`Page::fire`] for a node of a chain that was checked to be in the
    /// document when the DOM had the generation `verified`: while the DOM
    /// has not changed since, the node is still in the document, and the
    /// walk up that [`swb_dom::Document::is_connected`] costs is not
    /// repeated for each of thousands of nodes (a chain through nested
    /// shadow trees).
    fn fire_verified(
        &mut self,
        kind: &str,
        target: NodeId,
        mut event: UserEvent,
        verified: Option<u64>,
    ) -> bool {
        if !self.still_connected(target, verified) {
            return true;
        }
        let spec = spec(kind);
        event.kind = spec.kind;
        let trusted = TrustedEvent {
            kind: kind.to_owned(),
            bubbles: spec.bubbles,
            cancelable: spec.cancelable,
            composed: spec.composed,
            interface: EventInterface::User(Box::new(event)),
            legacy_target_override: false,
        };
        // The requests that the listeners start get their completions
        // after a rendering update (`completions.rs`).
        let first = self.next_request_id();
        let proceed = self
            .dispatch_event(DispatchTarget::Node(target), &trusted)
            .unwrap_or(true);
        self.note_input_requests(first);
        proceed
    }

    // ----- Mouse and pointer events -----

    /// The border box of `target` in document coordinates, for `offsetX`
    /// and `offsetY`. The boxes of the whole page are collected once for a
    /// layout and a scroll position, so a pointer that moves over a page of
    /// 100,000 elements does not walk it for each event.
    fn input_box(&mut self, target: NodeId) -> Option<swb_layout::Rect> {
        let doc = self.doc.as_deref_mut()?;
        doc.update_layout(&mut self.fonts);
        let current = doc.layout_serial;
        let fresh = self.input.boxes.as_ref().is_some_and(|c| {
            c.serial == current && c.scroll == doc.scroll && &c.offsets == doc.scrollers.offsets()
        });
        if !fresh {
            let boxes = doc
                .fragments
                .as_ref()?
                .element_boxes_scrolled(doc.scrollers.offsets(), doc.scroll);
            self.input.boxes = Some(BoxCache {
                serial: current,
                scroll: doc.scroll,
                offsets: doc.scrollers.offsets().clone(),
                boxes,
            });
        }
        self.input.boxes.as_ref()?.boxes.get(&target).copied()
    }

    /// The attributes of a mouse or pointer event of type `kind` at
    /// `target`, for the pointer at `point` (viewport coordinates).
    #[allow(clippy::too_many_arguments, reason = "the attributes of one event")]
    fn mouse_event(
        &mut self,
        kind: &str,
        target: NodeId,
        point: Point,
        related: Option<NodeId>,
        button: i16,
        detail: u32,
        movement: (f32, f32),
    ) -> UserEvent {
        let scroll = self.scroll_position();
        let offset = match self.input_box(target) {
            Some(r) => (
                f64::from(point.x + scroll.x - r.x),
                f64::from(point.y + scroll.y - r.y),
            ),
            None => (f64::from(point.x + scroll.x), f64::from(point.y + scroll.y)),
        };
        let pointer = kind.starts_with("pointer");
        let moving = matches!(
            kind,
            "pointerover"
                | "pointerout"
                | "pointerenter"
                | "pointerleave"
                | "pointermove"
                | "gotpointercapture"
                | "lostpointercapture"
                | "mouseover"
                | "mouseout"
                | "mouseenter"
                | "mouseleave"
                | "mousemove"
        );
        let buttons = self.input.buttons;
        let button = match (moving, pointer) {
            (true, true) => -1,
            (true, false) => 0,
            (false, _) => button,
        };
        // `isPrimary` is false for the click family; the pressure is 0.5
        // while a button is held, except for the events that end it.
        let click_family = matches!(kind, "click" | "auxclick" | "contextmenu");
        let pressure = if buttons != 0 && (moving || kind == "pointerdown") {
            0.5
        } else {
            0.0
        };
        UserEvent {
            client: (f64::from(point.x), f64::from(point.y)),
            offset,
            movement: (f64::from(movement.0), f64::from(movement.1)),
            button,
            buttons,
            detail: i32::try_from(detail).unwrap_or(i32::MAX),
            related_target: related,
            modifiers: modifier_bits(self.input.modifiers),
            pointer_id: MOUSE_POINTER_ID,
            primary: !click_family,
            pressure,
            ..UserEvent::default()
        }
    }

    /// Fires the mouse or pointer event `kind` at `target` for the pointer
    /// at `point`. Returns false if it was canceled.
    #[allow(clippy::too_many_arguments, reason = "the attributes of one event")]
    pub(super) fn fire_mouse(
        &mut self,
        kind: &str,
        target: NodeId,
        point: Point,
        related: Option<NodeId>,
        button: i16,
        detail: u32,
        movement: (f32, f32),
    ) -> bool {
        self.fire_mouse_verified(
            kind,
            target,
            point,
            related,
            (button, detail, movement),
            None,
        )
    }

    /// [`Page::fire_mouse`] for a node of a chain (see [`Page::fire_verified`]).
    fn fire_mouse_verified(
        &mut self,
        kind: &str,
        target: NodeId,
        point: Point,
        related: Option<NodeId>,
        (button, detail, movement): (i16, u32, (f32, f32)),
        verified: Option<u64>,
    ) -> bool {
        if !self.still_connected(target, verified) {
            return true;
        }
        let event = self.mouse_event(kind, target, point, related, button, detail, movement);
        self.fire_verified(kind, target, event, verified)
    }

    /// True if `node` is in the document: at once if the DOM still has the
    /// generation `verified` (the node was in it then), else by a walk up.
    fn still_connected(&self, node: NodeId, verified: Option<u64>) -> bool {
        match (self.document(), verified) {
            (Some(doc), Some(generation)) if doc.generation() == generation => true,
            _ => self.is_connected(node),
        }
    }

    /// The generation of the DOM if `node` is in the document (for
    /// [`Page::fire_verified`]).
    fn verify(&self, node: NodeId) -> Option<u64> {
        let doc = self.document()?;
        doc.is_connected(node).then(|| doc.generation())
    }

    /// The chains of nodes that the pointer leaves and enters when it moves
    /// from `old` to `new`: the leave chain innermost first, the enter
    /// chain outermost first. Both exclude the common inclusive ancestor.
    fn boundary_chains(&self, old: Option<NodeId>, new: NodeId) -> (Vec<NodeId>, Vec<NodeId>) {
        let Some(doc) = self.document() else {
            return (Vec::new(), Vec::new());
        };
        let path = |n: NodeId| -> Vec<NodeId> {
            std::iter::once(n).chain(doc.flat_ancestors(n)).collect()
        };
        let new_path = path(new);
        let old_path = old.map(path).unwrap_or_default();
        let common = old_path.iter().find(|n| new_path.contains(n)).copied();
        let until = |p: &[NodeId]| -> Vec<NodeId> {
            p.iter()
                .copied()
                .take_while(|n| Some(*n) != common)
                .collect()
        };
        let leave = until(&old_path);
        let mut enter = until(&new_path);
        enter.reverse();
        (leave, enter)
    }

    /// The events of a pointer that moved from `old` to `new` (UI Events,
    /// "mouseover", "mouseout", "mouseenter", "mouseleave"
    /// <https://www.w3.org/TR/uievents/#events-mouse-types>; Pointer Events
    /// <https://www.w3.org/TR/pointerevents/#the-pointerover-event>): in
    /// Chromium all pointer events first, then the mouse
    /// events; each as `out`, `leave` of the old chain, `over`, `enter`
    /// of the new chain.
    fn boundary_events(&mut self, old: Option<NodeId>, new: NodeId, point: Point) {
        for prefix in ["pointer", "mouse"] {
            self.boundary_events_of(prefix, old, new, point);
        }
    }

    /// The `out`, `leave`, `over` and `enter` events of one family (`pointer` or `mouse`) for a
    /// pointer that moved from `old` to `new` ([`Page::boundary_events`]). A pointer that is
    /// captured gets the two families on either side of `gotpointercapture`.
    fn boundary_events_of(&mut self, prefix: &str, old: Option<NodeId>, new: NodeId, point: Point) {
        let (leave, enter) = self.boundary_chains(old, new);
        let (old_verified, new_verified) = (old.and_then(|o| self.verify(o)), self.verify(new));
        if let Some(old) = old {
            self.fire_mouse(
                &format!("{prefix}out"),
                old,
                point,
                Some(new),
                0,
                0,
                (0.0, 0.0),
            );
            for &node in &leave {
                let kind = format!("{prefix}leave");
                let rest = (0, 0, (0.0, 0.0));
                self.fire_mouse_verified(&kind, node, point, Some(new), rest, old_verified);
            }
        }
        self.fire_mouse(&format!("{prefix}over"), new, point, old, 0, 0, (0.0, 0.0));
        for &node in &enter {
            let kind = format!("{prefix}enter");
            let rest = (0, 0, (0.0, 0.0));
            self.fire_mouse_verified(&kind, node, point, old, rest, new_verified);
        }
    }

    /// The element that the pointer events go to while the pointer is captured: the capture
    /// target, if it is still in the document.
    fn capture_target(&self) -> Option<NodeId> {
        self.input.capture.filter(|&node| self.is_connected(node))
    }

    /// Tells the document which buttons are held, for `setPointerCapture()` (a request counts
    /// only while one is).
    pub(super) fn note_pointer_buttons(&mut self) {
        let buttons = self.input.buttons;
        if let Some(doc) = self.doc.as_deref_mut() {
            doc.pointer_capture.buttons = buttons;
        }
    }

    /// Whether a capture is active or requested: the pointer's events go to the capture target,
    /// also over a frame (measured, `capture-with-a-release-over-an-iframe`: the frame gets
    /// none of them).
    pub(super) fn capture_held(&self) -> bool {
        self.input.capture.is_some()
            || self
                .doc
                .as_deref()
                .is_some_and(|doc| doc.pointer_capture.pending.is_some())
    }

    /// `button` goes up: the page and its document count it as not held. A request of
    /// `setPointerCapture()` in the `pointerup` listeners then has no effect (measured,
    /// `capture-requested-in-pointerup`: `hasPointerCapture()` is false in the listeners, after
    /// them and later).
    pub(super) fn buttons_up(&mut self, button: MouseButton) {
        self.input.buttons &= !button_bit(button);
        self.note_pointer_buttons();
    }

    /// `button` goes down: the page and its document count it as held.
    pub(super) fn buttons_down(&mut self, button: MouseButton) {
        self.input.buttons |= button_bit(button);
        self.note_pointer_buttons();
    }

    /// Pointer Events "implicit release of pointer capture": when the last button is up,
    /// immediately after `pointerup`, the pending target is cleared and the capture ends with
    /// `lostpointercapture`. Every path that ends a press calls it: the release on the capture
    /// target, on nothing, on a native control, and over a frame.
    pub(super) fn implicit_release(&mut self, point: Point) {
        if self.input.buttons != 0 {
            return;
        }
        if let Some(doc) = self.doc.as_deref_mut() {
            doc.pointer_capture.pending = None;
        }
        self.process_pending_capture(point);
    }

    /// Pointer Events "process pending pointer capture", before each pointer event and after a
    /// press: if the pending target of `setPointerCapture()` differs from the capture target,
    /// the old one gets `lostpointercapture` (the document, if it left the document), and the
    /// new one the events of the pointer moving onto it, `gotpointercapture` between the
    /// `pointer` and the `mouse` ones (measured in Chromium 148,
    /// `tools/probes/pointer-capture.json`: `pointerout`, `pointerleave`, `pointerover`,
    /// `gotpointercapture`, `mouseout`, `mouseleave`, `mouseover`). A pending target that left
    /// the document counts as released.
    pub(super) fn process_pending_capture(&mut self, point: Point) {
        let Some(pending) = self.doc.as_deref().map(|d| d.pointer_capture.pending) else {
            return;
        };
        let live = pending.filter(|&node| self.is_connected(node));
        if live != pending
            && let Some(doc) = self.doc.as_deref_mut()
        {
            doc.pointer_capture.pending = live;
        }
        let active = self.input.capture;
        if live == active {
            return;
        }
        if let Some(old) = active {
            self.input.capture = None;
            let target = if self.is_connected(old) {
                old
            } else {
                NodeId::DOCUMENT
            };
            self.fire_mouse("lostpointercapture", target, point, None, 0, 0, (0.0, 0.0));
        }
        let Some(new) = live else {
            return;
        };
        self.input.capture = Some(new);
        let old_over = self.input.over;
        self.input.over = Some(new);
        let moves = old_over != Some(new);
        if moves {
            self.boundary_events_of("pointer", old_over, new, point);
        }
        self.fire_mouse("gotpointercapture", new, point, None, 0, 0, (0.0, 0.0));
        if moves {
            self.boundary_events_of("mouse", old_over, new, point);
        }
    }

    /// The pointer moved to `point` (or pressed or wheeled there): the
    /// boundary events if the element under it changed, then `pointermove`
    /// and `mousemove`. Over the content of a frame (`in_frame`) the target
    /// is the `iframe` element, and the document gets the boundary events
    /// only: the frame gets the moves (measured in Chromium 148: the
    /// parent's `mousemove` does not fire over an `iframe`'s content; during
    /// a press that started in the parent, the move that crosses the edge of
    /// the `iframe` fires it once).
    pub(super) fn scripted_move(&mut self, point: Point, in_frame: bool) {
        self.scripted_pointer(point, in_frame, true);
    }

    /// [`Page::scripted_move`], or with `moved` false the update of a
    /// pointer that did not move while the content under it changed: the
    /// boundary events if the element under it changed, and no
    /// `pointermove` and `mousemove` (measured in Chromium 148, probe
    /// `tools/probes/events-after-layout.json`). The events are trusted.
    pub(super) fn scripted_pointer(&mut self, point: Point, in_frame: bool, moved: bool) {
        // A locked pointer has no boundary events and no moves of its own
        // (`Page::pointer_motion` fires them; measured).
        if self.locked_target().is_some() {
            return;
        }
        self.process_pending_capture(point);
        // A captured pointer's events go to the capture target, wherever the pointer is, and
        // it is "over" that element (measured: no `pointerover` or `pointerout` while it
        // moves over other elements).
        let captured = self.capture_target();
        let Some(new) = captured.or_else(|| self.target_at(point)) else {
            return;
        };
        // The captured pointer's moves go to the capture target also over a frame (measured,
        // `capture-with-a-release-over-an-iframe`).
        let in_frame = in_frame && captured.is_none();
        // The element that the pointer was over stays the related target
        // when it left the document: the new target gets `pointerover` and
        // `pointerenter` for its whole chain, and the old one gets nothing
        // (measured in Chromium 148, `layout-events-element-removed`).
        let old = self.input.over;
        let previous = self.input.last_point.replace(point);
        self.input.over = Some(new);
        if old != Some(new) {
            self.boundary_events(old, new, point);
        }
        if !moved {
            return;
        }
        // Over a frame only the move that crosses its edge during a press of
        // this document fires them (measured, case `input-press-in-parent`).
        if in_frame && !(old != Some(new) && self.input.down.is_some()) {
            return;
        }
        let movement = previous.map_or((0.0, 0.0), |p| (point.x - p.x, point.y - p.y));
        self.fire_mouse("pointermove", new, point, None, 0, 0, movement);
        self.fire_mouse("mousemove", new, point, None, 0, 0, movement);
    }

    /// The pointer left the page: `out` and `leave` for the element it was
    /// over and its ancestors, with no related target.
    pub(super) fn scripted_leave(&mut self) {
        let Some(old) = self.input.over.take() else {
            return;
        };
        let point = self.input.last_point.take().unwrap_or_default();
        if !self.is_connected(old) {
            return;
        }
        let Some(doc) = self.document() else {
            return;
        };
        let chain: Vec<NodeId> = std::iter::once(old)
            .chain(doc.flat_ancestors(old))
            .collect();
        let verified = self.verify(old);
        for prefix in ["pointer", "mouse"] {
            self.fire_mouse(&format!("{prefix}out"), old, point, None, 0, 0, (0.0, 0.0));
            for &node in &chain {
                let kind = format!("{prefix}leave");
                let rest = (0, 0, (0.0, 0.0));
                self.fire_mouse_verified(&kind, node, point, None, rest, verified);
            }
        }
    }

    /// A press of `button` at `point` (UI Events "mousedown", Pointer Events
    /// "pointerdown"; the compatibility mouse events,
    /// <https://www.w3.org/TR/pointerevents/#compatibility-mapping-with-mouse-events>):
    /// `pointerdown`, `mousedown` and, for
    /// the secondary button, `contextmenu`. Returns whether the default
    /// actions of the press (the focus, the selection) may run: no
    /// listener canceled `pointerdown` or `mousedown`.
    pub(super) fn scripted_down(&mut self, point: Point, button: MouseButton, count: u32) -> bool {
        if self.input.last_point != Some(point) {
            self.scripted_move(point, false);
        }
        // A press on a default control of a media element gives the page no
        // event at all (measured in Chromium 148, probe
        // `tools/probes/media-controls-input.json`): the controls act on it.
        if button == MouseButton::Primary && self.controls_down(point) {
            self.buttons_down(button);
            self.input.down = None;
            // The focus moves to the element (events: focus only).
            self.controls_press_focus(point, true);
            return false;
        }
        let Some(target) = self.pointer_target(point) else {
            return true;
        };
        self.buttons_down(button);
        let index = button_index(button);
        let disabled = self.is_disabled_control(target);
        // Light dismiss notes the popover under the pointer before the
        // listeners of `pointerdown` run, for every button.
        self.light_dismiss_down(target, point);
        let mut allowed = self.fire_mouse("pointerdown", target, point, None, index, 0, (0.0, 0.0));
        let compat = allowed;
        self.input.down = Some(Down {
            button,
            target,
            count,
            compat,
        });
        if compat && !disabled {
            allowed &= self.fire_mouse("mousedown", target, point, None, index, count, (0.0, 0.0));
        }
        // A `setPointerCapture()` of the listeners takes effect now.
        self.process_pending_capture(point);

        if button == MouseButton::Secondary {
            // Chromium on Linux fires `contextmenu` when the button goes
            // down, also at a disabled control (measured, `disabled-events-*`
            // of `tools/probes/web-nested-activation.json`).
            self.menu_canceled =
                !self.fire_mouse("contextmenu", target, point, None, index, 0, (0.0, 0.0));
        }
        allowed
    }

    /// `selectstart` (Selection API) at the node under `point`, for a press
    /// that starts a selection: it focuses no element (a dialog that only the
    /// dialog rule of the click focus picks does not count), and the text is
    /// selectable. Returns false if a listener canceled it (no selection
    /// starts).
    pub(super) fn fire_selectstart(&mut self, point: Point) -> bool {
        // A press outside every box is on the root element (measured,
        // `user-click-empty`: `selectstart` at `html`).
        let Some(node) = self
            .hit_doc(point.x, point.y)
            .map(|hit| hit.node)
            .or_else(|| self.root_element())
        else {
            return true;
        };
        let Some(doc) = self.doc.as_ref() else {
            return true;
        };
        let selectable = doc
            .element_of(node)
            .and_then(|e| doc.styles()?.get(e))
            .is_none_or(|style| style.is_user_selectable());
        if doc.press_focuses_element(node) || !selectable {
            return true;
        }
        let mut event = TrustedEvent::new("selectstart");
        event.bubbles = true;
        event.cancelable = true;
        self.dispatch_event(DispatchTarget::Node(node), &event)
            .unwrap_or(true)
    }

    /// `selectstart` at the body, for select all. Returns false if a
    /// listener canceled it.
    pub(super) fn fire_selectstart_at_body(&mut self) -> bool {
        let Some(body) = self.document().and_then(swb_dom::Document::body) else {
            return true;
        };
        let mut event = TrustedEvent::new("selectstart");
        event.bubbles = true;
        event.cancelable = true;
        self.dispatch_event(DispatchTarget::Node(body), &event)
            .unwrap_or(true)
    }

    /// The release of `button` at `point` (UI Events "mouseup", "click"
    /// <https://www.w3.org/TR/uievents/#event-type-click>; Pointer Events
    /// "pointerup"): `pointerup`, `mouseup`, and the
    /// click: `click` (primary) or `auxclick` at the nearest common
    /// ancestor of the targets of the press and the release, then
    /// `dblclick` for the second click. Returns the click target and
    /// whether the click event was not canceled; `None` if no click was
    /// fired.
    pub(super) fn scripted_up(
        &mut self,
        point: Point,
        button: MouseButton,
        drag: bool,
    ) -> Option<(NodeId, bool)> {
        if self.input.last_point != Some(point) {
            self.scripted_move(point, false);
        }
        // The release of a press on a default control: no event either, and
        // the control acts.
        if button == MouseButton::Primary && self.controls_up(point) {
            self.input.down = None;
            self.buttons_up(button);
            self.implicit_release(point);
            return None;
        }
        let down = self.input.down.take().filter(|d| d.button == button);
        self.buttons_up(button);
        // The release goes to the capture target; the capture ends after `mouseup`
        // (Pointer Events "Implicit release of pointer capture": `lostpointercapture` comes
        // before the `click`; measured).
        self.process_pending_capture(point);
        let captured = self.capture_target();
        let Some(target) = self.pointer_target(point) else {
            self.implicit_release(point);
            return None;
        };
        let index = button_index(button);
        let disabled = self.is_disabled_control(target);
        // Light dismiss hides the popovers that the press and the release
        // left outside before the listeners of `pointerup` run (measured:
        // `beforetoggle` comes between the `pointerdown` and `pointerup`
        // listeners), for every button.
        self.light_dismiss_up(target, point);
        self.fire_mouse("pointerup", target, point, None, index, 0, (0.0, 0.0));
        let count = down.map_or(1, |d| d.count);
        if down.is_none_or(|d| d.compat) && !disabled {
            self.fire_mouse("mouseup", target, point, None, index, count, (0.0, 0.0));
        }
        if button == MouseButton::Primary {
            // Its `change` comes between `mouseup` and `click` (measured).
            self.release_arrow();
        }
        self.implicit_release(point);
        let down = down?;
        // A disabled control gets no `click`, but `auxclick` (measured).
        if drag || (disabled && button == MouseButton::Primary) {
            return None;
        }
        // The click goes to the nearest common inclusive ancestor of the
        // two targets, if both are still in the document.
        if !self.is_connected(down.target) || !self.is_connected(target) {
            return None;
        }
        let click_target = self.common_ancestor(down.target, target)?;
        let kind = if button == MouseButton::Primary {
            "click"
        } else {
            "auxclick"
        };
        let proceed = self.fire_mouse(kind, click_target, point, None, index, count, (0.0, 0.0));
        if button == MouseButton::Primary && count == 2 {
            self.fire_mouse("dblclick", click_target, point, None, 0, count, (0.0, 0.0));
        }
        // The pointer is over what is under it again: the boundary events from the element
        // that was captured (measured: they follow the `click`, with no `pointermove`).
        if captured.is_some() {
            self.scripted_pointer(point, false, false);
        }
        Some((click_target, proceed))
    }

    /// The nearest common inclusive ancestor of two nodes.
    fn common_ancestor(&self, a: NodeId, b: NodeId) -> Option<NodeId> {
        let doc = self.document()?;
        let b_path: Vec<NodeId> = std::iter::once(b).chain(doc.flat_ancestors(b)).collect();
        std::iter::once(a)
            .chain(doc.flat_ancestors(a))
            .find(|n| b_path.contains(n))
    }

    /// True if `node` is a form control that is disabled: it gets no
    /// `mousedown`, `mouseup`, `click` and `dblclick` (measured); a target
    /// below it gets them, but the path ends below the control
    /// (`events::dispatch`).
    fn is_disabled_control(&self, node: NodeId) -> bool {
        self.document().is_some_and(|d| {
            d.element(node).is_some_and(|e| {
                e.is_html()
                    && matches!(
                        &**e.local_name(),
                        "button" | "input" | "select" | "textarea"
                    )
            }) && swb_style::is_actually_disabled(d, node)
        })
    }

    /// `wheel` (UI Events <https://www.w3.org/TR/uievents/#event-type-wheel>)
    /// at `point` with the deltas in CSS px. Returns false if a
    /// listener canceled it (the page does not scroll). The wheel in frame
    /// documents uses it before the scroll, also for passive listeners
    /// (backlog; [`Page::wheel`] has Chromium's order).
    pub(super) fn scripted_wheel(&mut self, point: Point, dx: f32, dy: f32) -> bool {
        let Some(target) = self.pointer_target(point) else {
            return true;
        };
        self.fire_wheel(target, point, dx, dy)
    }

    /// True if a `wheel` listener on the path from `target` to the window is
    /// not passive: `passive: false`, a listener of another target without
    /// `passive`, or a content attribute handler that the parser set (the
    /// window, the document, the root element and the body listen passively
    /// by default, also through `onwheel` set by a script). Chromium
    /// dispatches the event first only then, and the listener can cancel
    /// the scroll; otherwise the page scrolls first and the listeners see
    /// the new scroll position (measured with
    /// `tools/probes/wheel-order.json`).
    pub(super) fn wheel_is_blocking(&mut self, target: NodeId) -> bool {
        self.run_task(|script| script.has_blocking_listener(target, "wheel"))
            .unwrap_or(false)
    }

    /// Fires `wheel` at `target`, which was found at `point` before any
    /// scrolling. Returns false if a listener canceled it.
    pub(super) fn fire_wheel(&mut self, target: NodeId, point: Point, dx: f32, dy: f32) -> bool {
        let mut event = self.mouse_event("wheel", target, point, None, 0, 0, (0.0, 0.0));
        event.delta = (f64::from(dx), f64::from(dy));
        event.pointer_id = 0;
        self.fire("wheel", target, event)
    }

    /// Fires `wheel` for a scroll that the window has done: no listener can cancel it.
    pub(super) fn fire_wheel_after(&mut self, target: NodeId, point: Point, by: (f32, f32)) {
        let mut event = self.mouse_event("wheel", target, point, None, 0, 0, (0.0, 0.0));
        event.delta = (f64::from(by.0), f64::from(by.1));
        event.pointer_id = 0;
        event.scrolled = true;
        self.fire("wheel", target, event);
    }

    /// Fires the `wheel` event of a Ctrl + wheel zoom at `target` (ADR 0063
    /// section 2): `ctrlKey` is set by the caller, `deltaX` is -0 and
    /// `deltaY` is `delta` (measured in Chromium 148, `wheel-*` cases).
    /// Returns false if a listener canceled it.
    pub(super) fn fire_zoom_wheel(&mut self, target: NodeId, point: Point, delta: f64) -> bool {
        let mut event = self.mouse_event("wheel", target, point, None, 0, 0, (0.0, 0.0));
        event.delta = (-0.0, delta);
        event.pointer_id = 0;
        self.fire("wheel", target, event)
    }

    // ----- Keyboard events -----

    /// Fires the keyboard event `kind` of `key` at `target` (UI Events
    /// <https://www.w3.org/TR/uievents/#keys>). Returns false
    /// if a listener canceled it.
    pub(super) fn fire_key(
        &mut self,
        kind: &str,
        target: NodeId,
        info: &KeyInfo,
        mods: Modifiers,
    ) -> bool {
        let keypress = kind == "keypress";
        let event = UserEvent {
            modifiers: modifier_bits(mods),
            key: info.key.clone(),
            code: info.code.clone(),
            key_code: if keypress {
                info.char_code
            } else {
                info.key_code
            },
            char_code: if keypress { info.char_code } else { 0 },
            location: info.location,
            repeat: self.input.key_repeat && kind != "keyup",
            ..UserEvent::default()
        };
        self.fire(kind, target, event)
    }

    /// Fires `textInput` (UI Events, "Legacy `TextEvent` events") at the text
    /// control `target`. Returns false if a listener canceled it.
    pub(super) fn fire_text_input(&mut self, target: NodeId, data: &str) -> bool {
        let event = UserEvent {
            data: Some(data.to_owned()),
            ..UserEvent::default()
        };
        self.fire("textInput", target, event)
    }

    /// Fires `beforeinput` (`before`) or `input` (Input Events
    /// <https://www.w3.org/TR/input-events-2/#x5-1-1-events-summary>) at the text control
    /// `target`. Returns false if a listener canceled `beforeinput`.
    pub(super) fn fire_input(
        &mut self,
        before: bool,
        target: NodeId,
        input_type: &str,
        data: Option<&str>,
    ) -> bool {
        let event = UserEvent {
            input_type: input_type.to_owned(),
            data: data.map(str::to_owned),
            modifiers: 0,
            ..UserEvent::default()
        };
        self.fire(if before { "beforeinput" } else { "input" }, target, event)
    }

    // ----- Focus -----

    /// The user's focus change with the focus events (a click, Tab; HTML
    /// "focus update steps"
    /// <https://html.spec.whatwg.org/multipage/interaction.html#focus-update-steps>): when
    /// the window gave up the focus (Tab left the page), it gets `focus`
    /// first. Returns true if the focus changed.
    pub(super) fn scripted_focus(&mut self, node: Option<NodeId>, visible: bool) -> bool {
        let old = self.focused_element();
        if node == old && !(node.is_some() && self.input.window_blurred) {
            return false;
        }
        if node != old {
            self.finish_in_document();
            // Its events come before `blur`.
            if let Some(date) = old.filter(|&old| self.is_date(old)) {
                self.leave_date(date);
            }
        }
        if node.is_some() {
            self.regain_window_focus();
        }
        self.run_task(|s| s.user_focus(node, visible));
        let new = self.focused_element();
        if old != new {
            // A `keyup` of Space must not click what the focus left.
            self.input.space_down = None;
            self.focus_changed(old);
        }
        old != new
    }

    /// Gives the window the `focus` event after Tab left the page: the
    /// next focus change or click in the page brings the focus back.
    pub(super) fn regain_window_focus(&mut self) {
        if self.input.window_blurred {
            self.input.window_blurred = false;
            self.sync_window_focus();
            self.run_task(|s| s.window_focus(true));
        }
    }
}
