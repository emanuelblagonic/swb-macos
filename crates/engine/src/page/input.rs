//! Input handling of a page: the pointer (hover, `:active`, clicks, text
//! selection), the keyboard (focus navigation, scrolling, activation), and
//! the element states that depend on them. The element states and the
//! selection belong to the document (`crate::document`); the pointer and
//! the press are the page's.

use swb_dom::NodeId;
use swb_layout::{Point, Size};
use swb_style::{Cursor, ElementStates, UserSelect};

use super::events::Down;
use super::frame_focus::KeyOutcome;
use super::frame_input::FramePress;
use super::rendering_update::{ObservedState, ScrollSeen};
use super::{Page, mac_keys};
use crate::focus;
use crate::frames::{FrameId, MAX_DEPTH};
use crate::hit_test::{self, HitResult};
use crate::input::{Key, Modifiers, MouseButton};
use crate::selection::{self, Selection, Snap, TextPosition};
use swb_dom::Boundary;

/// How far (in CSS px) the pointer must move with the button held before a
/// press becomes a drag that selects text. Chromium uses 4 px.
const DRAG_THRESHOLD: f32 = 4.0;

/// Pixels scrolled by an arrow key (as in Chromium).
const ARROW_SCROLL: f32 = 40.0;

/// A press of the primary button.
#[derive(Clone, Debug)]
pub(super) struct Press {
    /// Where the press started, in viewport coordinates.
    origin: Point,
    /// The element whose activation behavior a click would run (a link, a
    /// button, a label; see `Page::activation_target`).
    target: Option<NodeId>,
    /// Where a drag selection starts. `None` after a double or triple
    /// click, whose selection a drag does not change.
    anchor: Option<Boundary>,
    /// The count of selection replacements after the press or its drag
    /// last changed the selection (`None`: it made no selection): a script
    /// that replaced the selection during the drag makes the drag start
    /// again from the pointer (measured, case `user-drag-script-change`);
    /// a `getRangeAt` does not (measured in the 9b-2 review).
    made: Option<u32>,
    /// The text control in which a drag selects text.
    control: Option<NodeId>,
    /// True once the pointer moved beyond the drag threshold.
    dragging: bool,
}

/// The pointer and keyboard state of a page. Reset for each document,
/// except the pointer position.
#[derive(Clone, Debug, Default)]
pub(super) struct InputState {
    /// The pointer position in viewport coordinates, while it is over the
    /// page.
    pub(super) pointer: Option<Point>,
    pub(super) press: Option<Press>,
    /// The press on a slider (`range.rs`).
    pub(super) slider: Option<super::range::SliderPress>,
    pub(super) hovered_link: Option<swb_net::Url>,
    pub(super) cursor: Cursor,
    /// Where sequential focus navigation starts when no element is
    /// focused: the node of the last click or the target of the last
    /// fragment navigation.
    pub(super) focus_start: Option<NodeId>,
    /// The node of the last press of the primary button. Without a focused
    /// element, keyboard scrolling starts at its scroll container.
    pub(super) last_press: Option<NodeId>,
    // ----- Events of the user's input (scripts on; `events.rs`) -----
    /// The element that the pointer is over, as the events saw it last.
    pub(super) over: Option<NodeId>,
    /// The element that has the pointer captured (`setPointerCapture()`, made effective by the
    /// next pointer event): the pointer events go to it (`events.rs`).
    pub(super) capture: Option<NodeId>,
    /// The mouse buttons held (`buttons`).
    pub(super) buttons: u16,
    /// The modifier keys of the last input.
    pub(super) modifiers: Modifiers,
    /// The modifiers as the host reported them with the last event of a
    /// modifier key (Shift, Control, Alt or Meta alone): the ones that are
    /// still held ([`Page::held_modifiers`]).
    pub(super) held: Modifiers,
    /// The modifier keys (Shift, Control, Alt, Meta alone) that went down and
    /// have not gone up ([`Page::modifier_key_held`]).
    pub(super) held_keys: Vec<Key>,
    /// What the host does with a pointer lock request (`pointer_lock.rs`); it
    /// is the host's setting and stays across documents.
    pub(super) lock_host: super::PointerLockHost,
    /// Where the last pointer event was (for `movementX`).
    pub(super) last_point: Option<Point>,
    /// The press in progress, for the events that follow it.
    pub(super) down: Option<Down>,
    /// The composition of an input method that runs in the document.
    pub(super) composition: Option<super::editing::Composition>,
    /// True after Tab left the page: the window lost the focus.
    pub(super) window_blurred: bool,
    /// The element on which Space went down; it is clicked on release.
    pub(super) space_down: Option<NodeId>,
    /// True while [`Page::key_down_repeating`] handles a repeat of a held
    /// key: the `repeat` of its `keydown` and `keypress` events.
    pub(super) key_repeat: bool,
    /// The page time of the next frame that has work other than animation
    /// frame callbacks (`scroll` and `resize` events, media queries).
    pub(super) frame_due: Option<f64>,
    /// The page time of the last frame.
    pub(super) last_frame: Option<f64>,
    /// Something that can change what is under the pointer changed (a task
    /// changed the DOM, a scroll, a resize, a network completion) since the
    /// last hit test of the rendering update: the next frame hit-tests and
    /// fires the boundary events (`Page::refresh_hover`).
    pub(super) hover_stale: bool,
    /// A task changed the DOM while an element had the focus: the next
    /// rendering update runs the focus fixup rule (`Page::run_focus_fixup`).
    pub(super) focus_stale: bool,
    /// The page time at which the next idle period can start (the end of
    /// the last one; `idle.rs`).
    pub(super) idle_next: f64,
    /// The idle periods since the last task or network completion.
    pub(super) idle_streak: u32,
    /// The viewport changed its size since the last frame: the frame fires
    /// `resize`.
    pub(super) resized: bool,
    /// The scroll offsets that `scroll` events were last fired for.
    pub(super) scroll_seen: ScrollSeen,
    /// What the intersection and resize observers saw at the last frame.
    pub(super) observed: Option<ObservedState>,
    /// The scroll containers in the order they scrolled since the last
    /// frame: the `scroll` events follow this order (CSSOM View "run the
    /// scroll steps": the order the targets were added; measured).
    pub(super) scroll_order: Vec<NodeId>,
    /// The boxes of the elements for `offsetX` and `offsetY`, kept while
    /// the layout and the scroll offsets stay the same (`events.rs`).
    pub(super) boxes: Option<super::events::BoxCache>,
    // ----- Frames (`frame_input.rs`; only the page's own state uses them) -----
    /// The deepest frame that holds the keyboard focus; `None` for the
    /// page's own document.
    pub(super) focus_frame: Option<FrameId>,
    /// The frames below the page's document that the pointer is over,
    /// outermost first: their documents have hover state.
    pub(super) hover_frames: Vec<FrameId>,
    /// The press of the primary button that started in a frame.
    pub(super) press_frame: Option<FramePress>,
    /// The DOM generation that the last task left: a task that changed it may
    /// have changed the viewport of a frame.
    pub(super) frames_seen_generation: u64,
}

impl InputState {
    /// Adds the nodes that the state names (ADR 0196).
    pub(super) fn add_nodes(&self, nodes: &mut Vec<NodeId>) {
        nodes.extend(
            [
                self.focus_start,
                self.last_press,
                self.over,
                self.capture,
                self.space_down,
                self.slider.as_ref().map(super::range::SliderPress::node),
                self.down.as_ref().map(|down| down.target),
                self.composition
                    .as_ref()
                    .map(super::editing::Composition::node),
            ]
            .into_iter()
            .flatten(),
        );
        if let Some(press) = &self.press {
            let anchor = press.anchor.map(|anchor| anchor.node);
            nodes.extend([press.target, anchor, press.control].into_iter().flatten());
        }
        nodes.extend(&self.scroll_order);
    }

    /// The state for a new document: only the pointer position stays.
    pub(super) fn for_new_document(&self) -> InputState {
        InputState {
            pointer: self.pointer,
            held: self.held,
            held_keys: self.held_keys.clone(),
            lock_host: self.lock_host,
            ..InputState::default()
        }
    }
}

impl Page {
    /// The generation of the DOM of the current document (0 without one):
    /// it grows with every change, so a caller can tell that input events
    /// changed the page.
    pub(super) fn dom_generation(&self) -> u64 {
        self.doc.as_ref().map_or(0, |d| d.dom().generation())
    }

    /// The modifier keys that are held: the flags that the host gave with
    /// the last event of Shift, Control, Alt or Meta alone (the key's own flag
    /// is set after its press and cleared after its release, as Chromium
    /// reports it). A host that has no state of its own, such as the
    /// automation API, adds them to the modifiers of its later input.
    pub fn held_modifiers(&self) -> Modifiers {
        self.input.held
    }

    /// True if `key`, a modifier key with its side, went down and has not
    /// gone up. A host that repeats keys itself (Playwright sets `repeat` of
    /// a second `keydown` of a held key) asks this.
    pub fn modifier_key_held(&self, key: &Key) -> bool {
        self.input.held_keys.contains(key)
    }

    /// The position of the mouse pointer in viewport coordinates, while it
    /// is over the page.
    pub fn pointer_position(&self) -> Option<Point> {
        self.input.pointer
    }

    /// The URL of the link under the mouse pointer.
    pub fn hovered_link(&self) -> Option<&swb_net::Url> {
        self.input.hovered_link.as_ref()
    }

    /// True if the browser may show its context menu after the last press of the
    /// secondary button: no listener canceled `contextmenu`.
    pub fn allows_context_menu(&self) -> bool {
        !self.menu_canceled
    }

    /// The mouse cursor for the pointer position (never `auto`).
    pub fn cursor(&self) -> Cursor {
        match self.input.cursor {
            Cursor::Auto => Cursor::Default,
            cursor => cursor,
        }
    }

    /// The focused element.
    pub fn focused_element(&self) -> Option<NodeId> {
        self.doc.as_ref()?.states.focus
    }

    // ----- Selection -----

    /// The selection of the page (the user's or a script's), if there is
    /// one and it is not empty.
    pub fn selection(&self) -> Option<Selection> {
        let doc = self.doc.as_ref()?;
        doc.visible_selection()?;
        doc.gesture_selection()
    }

    /// The selected text, with white space collapsed and line breaks
    /// between blocks (as `innerText`). Empty without a selection. While a
    /// text control has the focus, the text selected in it (nothing for a
    /// password field). The text, the selection and the focus are those of
    /// the focused document: the frame that has the focus, else the page's
    /// (ADR 0031 section 8).
    pub fn selected_text(&mut self) -> String {
        self.in_focused_document(|p| {
            p.parts()
                .map(|(doc, fonts)| doc.selected_text(fonts))
                .unwrap_or_default()
        })
    }

    /// The rendered text of an element (or text node), as `innerText`:
    /// collapsed white space, line breaks between blocks. Empty if the
    /// node has no rendered text.
    pub fn element_text(&mut self, node: NodeId) -> String {
        self.parts()
            .map(|(doc, fonts)| doc.element_text(node, fonts))
            .unwrap_or_default()
    }

    /// Selects all text of the focused document. Returns true if the
    /// selection changed.
    pub fn select_all(&mut self) -> bool {
        self.in_focused_document(Page::select_all_in_document)
    }

    /// [`Page::select_all`] for the active document.
    pub(super) fn select_all_in_document(&mut self) -> bool {
        let changed = self
            .parts()
            .is_some_and(|(doc, fonts)| doc.select_all(fonts));
        self.report_selection_change();
        changed
    }

    /// Removes the selection. Returns true if there was one.
    pub fn clear_selection(&mut self) -> bool {
        self.in_focused_document(|p| p.set_selection(None))
    }

    /// Replaces the selection of the active document with a gesture's.
    /// Returns true if it changed.
    pub(super) fn set_selection(&mut self, selection: Option<Selection>) -> bool {
        let changed = self
            .doc
            .as_deref_mut()
            .is_some_and(|doc| doc.set_selection(selection));
        self.report_selection_change();
        changed
    }

    /// The focus goes into the frame of `container` (an element of the
    /// active document): a selection that contains the container collapses
    /// before it; another one stays (Chromium, measured:
    /// `frames-user-click-*` of `tools/probes/web-selection.json`; ADR 0039
    /// section 3, ADR 0009 "Frames").
    pub(super) fn selection_around_frame(&mut self, container: NodeId) {
        let Some(doc) = self.doc.as_deref() else {
            return;
        };
        let (Some(s), Some(parent)) = (doc.selection(), doc.dom.parent(container)) else {
            return;
        };
        let dom = &doc.dom;
        if dom.root(s.range.start.node) != dom.root(container) {
            return;
        }
        let index = dom.index_in_parent(container);
        let before = Boundary::new(parent, index);
        let after = Boundary::new(parent, index + 1);
        let contains = dom.compare_boundaries(before, s.range.start) != std::cmp::Ordering::Less
            && dom.compare_boundaries(after, s.range.end) != std::cmp::Ordering::Greater;
        if contains {
            self.set_selection(Some(Selection::new(before, before)));
        }
    }

    /// Queues `selectionchange` at the active document if its selection
    /// changed since the last report (Selection API; the task coalesces
    /// the changes until it runs). Without scripts nothing listens.
    pub(super) fn report_selection_change(&mut self) {
        let changed = self
            .doc
            .as_deref_mut()
            .is_some_and(|doc| doc.dom.take_selection_changed());
        if changed && self.script_input() {
            self.run_task(swb_web::ScriptRuntime::document_selection_changed);
        }
    }

    // ----- Pointer -----

    /// Handles mouse movement over the page (viewport coordinates, CSS
    /// px): hover, the cursor, and drag selection. Over the content of a
    /// frame the frame's document gets the move at its own point, and the
    /// page's document sees the pointer on the `iframe` (ADR 0031 section
    /// 8); a press that started in a frame keeps the moves in it. Returns
    /// true if a repaint is needed.
    pub fn mouse_move(&mut self, x: f32, y: f32) -> bool {
        // A locked pointer has no position: only its motion counts
        // ([`Page::pointer_motion`]).
        if self.locked_target().is_some() {
            return false;
        }
        let point = Point::new(x, y);
        self.input.pointer = Some(point);
        let ended = self.maker.dialogs.take_asked() && self.end_lost_press(point);
        if let Some(press) = self.input.press_frame.clone() {
            return self.move_in_pressed_frame(&press, point);
        }
        let route = self.route_for_pointer(point);
        self.move_in_frames(&route, point, true) | ended
    }

    /// The pointer moved to `point` as the page's own document sees it
    /// (with `in_frame`, the pointer is in the content of an `iframe`, and
    /// the document's events stop at the element): the events of scripts,
    /// and the drag selection of a press that started in the document.
    /// Returns true if a repaint is needed.
    pub(super) fn move_top(&mut self, point: Point, in_frame: bool, moved: bool) -> bool {
        let generation = self.dom_generation();
        if self.script_input() {
            self.scripted_pointer(point, in_frame, moved);
        }
        // Listeners may have changed the page.
        let changed = generation != self.dom_generation();
        // A drag on a default control follows the pointer, also outside the
        // media element.
        let dragged = moved && self.controls_drag(point);
        changed | dragged | (moved && self.drag_press(point))
    }

    /// The count of selection replacements if the document has a selection
    /// (for [`Press::made`]).
    fn selection_made(&self) -> Option<u32> {
        let doc = self.doc.as_ref()?;
        doc.selection().map(|_| doc.dom.selection_replacements())
    }

    /// The pointer moved to `point` (viewport coordinates of the active
    /// document) with a press of this document in progress: a drag selects
    /// text or moves the caret of the control that was pressed. A point
    /// outside the viewport (a drag that left a frame) selects to the
    /// nearest text, as in Chromium (measured, case `input-select-drag`).
    /// Returns true if a repaint is needed.
    pub(super) fn drag_press(&mut self, point: Point) -> bool {
        if let Some(changed) = self.drag_slider(point) {
            return changed;
        }
        let Some(press) = &mut self.input.press else {
            return false;
        };
        let (dx, dy) = (point.x - press.origin.x, point.y - press.origin.y);
        press.dragging |= dx.hypot(dy) > DRAG_THRESHOLD;
        let (dragging, anchor, control) = (press.dragging, press.anchor, press.control);
        if dragging && let Some(control) = control {
            return self.drag_in_control(control, point);
        }
        if dragging
            && let Some(mut anchor) = anchor
            && let Some(focus) = self.position_at(point, Snap::Nearest)
        {
            let focus = self.drag_focus(anchor, focus.boundary());
            let current = self.doc.as_ref().map(|d| d.dom.selection_replacements());
            let made = self.input.press.as_ref().and_then(|p| p.made);
            if made.is_some() && current != made {
                // A script replaced the selection: the drag starts again here.
                anchor = focus;
            }
            let changed = self.set_selection(Some(Selection::new(anchor, focus)));
            let made = self.selection_made();
            if let Some(press) = &mut self.input.press {
                press.anchor = Some(anchor);
                press.made = made;
            }
            return changed;
        }
        false
    }

    /// Updates the hovered link and the cursor for the pointer position,
    /// and with `restyle` also the hovered elements (`:hover`) of the
    /// documents under it. After a scroll the caller passes `restyle`
    /// false: the next frame updates `:hover` and sends the boundary events
    /// (`Page::refresh_hover`; Chromium does the same, measured in the probe
    /// `tools/probes/events-after-layout.json`), so that a burst of scroll
    /// steps restyles the page once per frame. Returns true if a repaint is
    /// needed.
    pub(super) fn update_hover(&mut self, restyle: bool) -> bool {
        if self.active_frame != FrameId::TOP {
            return self.update_hover_in_document(restyle);
        }
        let Some(pointer) = self.input.pointer else {
            return false;
        };
        // The press of a frame keeps the hover state of the documents.
        if self.input.press_frame.is_some() {
            return false;
        }
        let route = self.route_for_pointer(pointer);
        self.update_hover_route(&route, restyle)
    }

    /// [`Page::update_hover`] for the active document alone.
    fn update_hover_in_document(&mut self, restyle: bool) -> bool {
        let Some(pointer) = self.input.pointer else {
            return false;
        };
        let hit = self.hit_doc(pointer.x, pointer.y);
        let link = hit.as_ref().and_then(|h| h.link.clone());
        let mut changed = link != self.input.hovered_link;
        self.input.hovered_link = link;
        if restyle {
            let hover = hit
                .as_ref()
                .and_then(|h| self.element_of(h.node))
                .or_else(|| self.root_element());
            changed |= self.update_states(|s| s.hover = hover);
            let node = hit.as_ref().map(|h| h.node);
            changed |= self.controls_pointer(node, pointer);
            changed |= self.point_at_arrow(node, pointer);
        }
        // After the restyle: a `:hover` rule can change the cursor.
        self.input.cursor = self.cursor_for(hit.as_ref());
        changed
    }

    /// Handles the mouse pointer leaving the page area. Returns true if a
    /// repaint is needed.
    pub fn mouse_leave(&mut self) -> bool {
        if self.locked_target().is_some() {
            return false;
        }
        if self.script_input() {
            self.scripted_leave();
        }
        self.input.pointer = None;
        self.input.cursor = Cursor::Auto;
        let mut changed = self.input.hovered_link.take().is_some();
        changed |= self.clear_frame_hover();
        changed |= self.controls_leave();
        changed |= self.point_at_arrow(None, Point::default());
        changed | self.update_states(|s| s.hover = None)
    }

    /// Handles a mouse button press at a point in viewport coordinates.
    /// The primary button focuses, activates (`:active`) and starts a
    /// selection; `click_count` 2 selects a word, 3 a paragraph, and Shift
    /// extends the selection. In a text field, the press places the caret
    /// (and selects in the field). With scripts, `pointerdown`,
    /// `mousedown` and, for the secondary button, `contextmenu` come first;
    /// a canceled `pointerdown` or `mousedown` leaves the focus and the
    /// selection alone. Returns true if a repaint is needed.
    pub fn mouse_down(
        &mut self,
        x: f32,
        y: f32,
        button: MouseButton,
        modifiers: Modifiers,
        click_count: u32,
    ) -> bool {
        self.finish_composition();
        self.input.modifiers = modifiers;
        self.menu_canceled = false;
        let point = self.point_while_locked(Point::new(x, y));
        let route = self.route_through_frames(point);
        self.note_activation(route.last().frame);
        if route.in_frame() {
            // The frame gets the press; its other buttons give only the events
            // of its scripts (no context menu in frames).
            self.input.pointer = Some(point);
            if button != MouseButton::Primary {
                return self.other_button_in_frame(&route, button, click_count);
            }
            return self.press_in_frame(&route, point, modifiers, click_count);
        }
        let scripted = self.script_input();
        let mut allowed = true;
        if scripted {
            self.input.pointer = Some(point);
            allowed = self.scripted_down(point, button, click_count);
        }
        if button != MouseButton::Primary {
            return scripted;
        }
        self.input.pointer = Some(point);
        if allowed {
            // A press in the page's own document takes the focus from a
            // frame.
            self.set_focus_frame(FrameId::TOP);
        }
        self.press_in_document(point, modifiers, click_count, scripted, allowed)
    }

    /// The press of the primary button at `point` (the viewport
    /// coordinates of the active document): the focus, the selection, the
    /// `:active` state and the press that the release acts on. `scripted`:
    /// the document's scripts have seen the press (`allowed` tells whether
    /// none canceled it); a frame document has none.
    pub(super) fn press_in_document(
        &mut self,
        point: Point,
        modifiers: Modifiers,
        click_count: u32,
        scripted: bool,
        allowed: bool,
    ) -> bool {
        self.input.pointer = Some(point);
        self.input.slider = None;
        // Without scripts the controls take the press here (with scripts,
        // `scripted_down` did). They give the press no selection; the focus
        // goes to the element.
        if !scripted && self.controls_down(point) {
            self.controls_press_focus(point, false);
            self.update_hover(true);
            return true;
        }
        let hit = self.hit_doc(point.x, point.y);
        let element = hit.as_ref().and_then(|h| self.element_of(h.node));
        if !scripted {
            // Without scripts nothing else sees the press: light dismiss notes
            // the popover under the pointer (a point outside every box is on
            // the root element).
            if let Some(target) = element.or_else(|| self.root_element()) {
                self.light_dismiss_down(target, point);
            }
        }
        let focus = hit
            .as_ref()
            .filter(|_| allowed)
            .and_then(|h| self.doc.as_ref()?.click_focus_target(h.node));
        if focus.is_none() && allowed {
            self.input.focus_start = hit.as_ref().map(|h| h.node);
        }
        // A press that moves the focus to an element makes the mouse the
        // modality of `:focus-visible` (a press on nothing focusable, or on
        // the focused element, leaves it).
        if focus.is_some() && focus != self.focused_element() {
            self.set_keyboard_modality(false);
        }
        self.input.last_press = hit.as_ref().map(|h| h.node);
        // A text control gets the caret; the page selection goes away.
        let slider = focus.filter(|&n| self.is_slider(n));
        // A press on an arrow of a number leaves its caret.
        let arrow = focus.and_then(|n| Some((n, self.arrow_at(n, point)?)));
        let parts = arrow.is_some() || focus.is_some_and(|n| self.lacks_caret(n));
        let control = focus.filter(|&n| !parts && self.is_text_control(n));
        let (selection, anchor) = match control {
            Some(_) => (None, None),
            None if !allowed || parts => (None, None),
            None => self.press_selection(point, modifiers, click_count),
        };
        // The offset in the text as shown before the focus changes (which
        // can scroll the text).
        let offset = control.map(|c| self.control_offset_at(c, point));
        if allowed && !scripted {
            self.set_selection(selection);
        }
        self.input.press = Some(Press {
            origin: point,
            target: hit
                .as_ref()
                .and_then(|h| self.activation_target(h.node, point))
                .map(|t| t.node),
            anchor,
            made: None,
            control,
            dragging: false,
        });
        if scripted {
            // The focus change fires the focus events: a task of its own.
            self.update_states(|s| s.active = element);
            if allowed {
                if focus.is_none() {
                    // A click anywhere in the page brings the window focus
                    // back after Tab left it.
                    self.regain_window_focus();
                }
                self.scripted_focus(focus, false);
                // A press that focuses no element starts a selection, if no
                // listener cancels `selectstart` (a dialog that only the
                // dialog rule focuses does not count as an element). A text
                // control that gets the focus takes the selection of the
                // document (`selection_events::focused`).
                let owned = control.is_some()
                    && self
                        .doc
                        .as_ref()
                        .and_then(|d| d.selection())
                        .is_some_and(|s| s.control == control);
                if self.fire_selectstart(point) {
                    if !owned {
                        self.set_selection(selection);
                    }
                } else if let Some(press) = &mut self.input.press {
                    press.anchor = None;
                }
            }
        } else {
            self.update_states(|s| {
                s.active = element;
                s.focus = focus;
                s.focus_visible = false;
            });
        }
        if let (Some(control), Some(offset)) = (control, offset) {
            self.press_in_control(control, offset, modifiers.shift, click_count);
        }
        if allowed && let Some(slider) = slider {
            self.press_slider(slider, point);
        }
        if let Some((node, up)) = arrow {
            self.press_arrow(node, up);
        }
        if let Some(focus) = focus {
            self.press_date(focus, point);
            self.ask_choice(focus);
        }
        let made = self.selection_made();
        if let Some(press) = &mut self.input.press {
            press.made = made;
        }
        self.update_hover(true);
        true
    }

    /// The selection that a press makes, and the anchor of a drag that
    /// follows it.
    fn press_selection(
        &mut self,
        point: Point,
        modifiers: Modifiers,
        click_count: u32,
    ) -> (Option<Selection>, Option<Boundary>) {
        match click_count {
            2 => {
                let position = self.position_at(point, Snap::Character);
                let word = position.and_then(|p| selection::word_at(self.document()?, p));
                (word, None)
            }
            n if n >= 3 => {
                let selection = self
                    .parts()
                    .and_then(|(doc, fonts)| doc.paragraph_selection(point, fonts));
                let edited = self
                    .caret_for_press(point, selection.map(|s| s.anchor))
                    .and_then(|at| self.doc.as_deref()?.editable_paragraph(at));
                let selection = edited.or(selection);
                (selection, None)
            }
            _ => {
                let position = self
                    .parts()
                    .and_then(|(doc, fonts)| doc.press_position(point, fonts));
                let position = self.caret_for_press(point, position);
                let current = self.doc.as_ref().and_then(|d| d.gesture_selection());
                match (current, position) {
                    (Some(current), Some(position)) if modifiers.shift => (
                        Some(Selection::new(current.anchor, position)),
                        Some(current.anchor),
                    ),
                    _ => (position.map(|p| Selection::new(p, p)), position),
                }
            }
        }
    }

    /// Handles a mouse button release. A primary-button click (press and
    /// release on the same link, button, checkbox, radio button or label,
    /// without a drag) runs its activation behavior: it follows the link,
    /// submits or resets the form, or changes the control. Returns true if
    /// a repaint is needed.
    pub fn mouse_up(&mut self, x: f32, y: f32, button: MouseButton) -> bool {
        let middle = button == MouseButton::Middle;
        let (changed, activated) = self.with_click(middle, |page| page.release(x, y, button));
        changed || activated
    }

    /// Returns whether a repaint is needed and whether a click activated
    /// something.
    fn release(&mut self, x: f32, y: f32, button: MouseButton) -> (bool, bool) {
        let point = self.point_while_locked(Point::new(x, y));
        if button == MouseButton::Primary
            && let Some(press) = self.input.press_frame.take()
        {
            // The updates during the press kept the hover state (they
            // consumed the stale flag): the next one catches up.
            self.note_hover_stale();
            return self.release_in_frame(&press, point);
        }
        // A press of the page's own document that ends over a frame: the
        // frame gets the release (measured), the document none of its
        // events, and the press is over. A capture keeps the release in the
        // document, on the capture target (measured, case
        // `capture-with-a-release-over-an-iframe`: the frame gets nothing).
        if self.frames.count() > 0 && !self.capture_held() {
            let route = self.route_at(point);
            if route.in_frame() {
                let ended = self.end_press(button, point);
                let last = route.last();
                let (changed, activated) = self
                    .in_frame(last.frame, |p| p.release_in_document(last.point, button))
                    .unwrap_or((false, false));
                return (ended | changed, activated);
            }
        }
        self.release_in_document(point, button)
    }

    /// Ends a press whose release a dialog took: the pointer moves again, and
    /// no release came. No click follows. Returns true if a repaint is needed.
    fn end_lost_press(&mut self, point: Point) -> bool {
        let in_frame = self.input.press_frame.take().is_some_and(|press| {
            self.in_frame(press.frame, |p| p.end_press(MouseButton::Primary, point))
                .unwrap_or(false)
        });
        let own = self.input.press.is_some() && self.end_press(MouseButton::Primary, point);
        in_frame | own
    }

    /// Ends the press of `button` of the page's own document without a
    /// click. Returns true if a repaint is needed.
    fn end_press(&mut self, button: MouseButton, point: Point) -> bool {
        self.input.down = None;
        self.buttons_up(button);
        // A pending capture target that no pointer event has made active yet
        // (a timer asked while the press went on) ends here too.
        self.implicit_release(point);
        if button != MouseButton::Primary {
            return false;
        }
        self.input.press = None;
        self.release_slider();
        self.release_arrow();
        self.update_states(|s| s.active = None)
    }

    /// The release of `button` at `point` in the active document: the
    /// events of its scripts and the click of the press that started in it.
    pub(super) fn release_in_document(
        &mut self,
        point: Point,
        button: MouseButton,
    ) -> (bool, bool) {
        if self.script_input() {
            return self.scripted_release(point, button);
        }
        // Without scripts nothing else sees the release: light dismiss hides
        // the popovers that the press and the release left outside, for every
        // button.
        let target = self
            .hit_doc(point.x, point.y)
            .and_then(|h| self.element_of(h.node))
            .or_else(|| self.root_element());
        let dismissed = target.is_some_and(|t| self.light_dismiss_up(t, point));
        if button != MouseButton::Primary {
            let followed = button == MouseButton::Middle
                && target.is_some_and(|target| self.middle_click(target));
            return (dismissed, followed);
        }
        let press = self.input.press.take();
        self.release_slider();
        self.release_arrow();
        let mut changed = self.update_states(|s| s.active = None) | dismissed;
        // The release of a press on a default control of a media element.
        if self.controls_up(point) {
            return (true, false);
        }
        let Some(press) = press.filter(|p| !p.dragging) else {
            return (changed, false);
        };
        let hit = self.hit_doc(point.x, point.y);
        let (x, y) = (point.x, point.y);
        let origin = hit.as_ref().map(|h| h.node);
        let target = hit.and_then(|h| self.activation_target(h.node, Point::new(x, y)));
        let activated = match (target, origin) {
            (Some(target), Some(origin)) if press.target == Some(target.node) => {
                self.activate(target, Some(Point::new(x, y)), origin)
            }
            _ => false,
        };
        if !activated && let Some(origin) = origin {
            changed |= self.controls_picture_click(origin);
            self.click_icon(origin, point);
        }
        (changed, activated)
    }

    /// The release with scripts: `pointerup`, `mouseup` and the click
    /// events. The activation behavior of the click runs in the dispatch
    /// of `click` (the bindings do it: links, checkboxes, radio buttons,
    /// buttons, labels, summaries), so the engine's own action does not
    /// run. Only the default summary of a `details` element, which has no
    /// element, toggles here. Returns whether a repaint is needed and
    /// whether the click activated something.
    fn scripted_release(&mut self, point: Point, button: MouseButton) -> (bool, bool) {
        let generation = self.dom_generation();
        let press = if button == MouseButton::Primary {
            self.input.press.take()
        } else {
            None
        };
        let mut changed = if button == MouseButton::Primary {
            self.update_states(|s| s.active = None)
        } else {
            false
        };
        // A drag that selected text ends without a click; a press that moved
        // and selected nothing keeps it (measured, case `input-press-in-frame`).
        let dragging = press.as_ref().is_some_and(|p| p.dragging)
            && self
                .parts()
                .is_some_and(|(doc, fonts)| !doc.selected_text(fonts).is_empty());
        let on_control = button == MouseButton::Primary && self.controls_pressed();
        let up = self.scripted_up(point, button, dragging);
        if button == MouseButton::Primary {
            self.release_arrow();
            self.release_slider();
        }
        changed |= generation != self.dom_generation();
        let Some((target, proceed)) = up else {
            // A press on a control ended here: its picture changed.
            return (changed || on_control, false);
        };
        // A click on the picture of a media element plays or pauses it
        // unless a listener canceled the click.
        if proceed && button == MouseButton::Primary {
            changed |= self.controls_picture_click(target);
            self.click_icon(target, point);
        }
        let mut activated = proceed && button == MouseButton::Middle && self.middle_click(target);
        if proceed && button == MouseButton::Primary {
            let activation = self.activation_target(target, point);
            activated = activation.is_some();
            if let Some(target) = activation
                && target.role == swb_dom::ClickRole::Summary
                && self.document().is_some_and(|d| {
                    d.element(target.node)
                        .is_some_and(|e| e.is_html_named(&swb_dom::local_name!("details")))
                })
            {
                changed |= self.toggle_details(target.node);
            }
        }
        (changed || activated, activated)
    }

    /// Clicks the primary button at a point in viewport coordinates.
    /// Returns true if the click activated something: a navigation
    /// started, the page scrolled to a fragment, or a control changed.
    pub fn click(&mut self, x: f32, y: f32) -> bool {
        self.mouse_down(x, y, MouseButton::Primary, Modifiers::NONE, 1);
        self.release(x, y, MouseButton::Primary).1
    }

    // ----- Keyboard and focus -----

    /// Handles a key press: a focused form control gets it first (typing,
    /// editing and caret keys in text fields, Space and Enter on buttons
    /// and checkboxes, the arrows in selects and radio groups, Enter for
    /// implicit submission). Then Tab and Shift+Tab move the focus, Enter
    /// follows the focused link, Ctrl+A selects all, and the arrows, Page
    /// Up/Down, Space, Home and End scroll. Returns true if the page
    /// handled the key (and needs a repaint).
    ///
    /// With scripts, `keydown` goes first and, if no listener canceled it,
    /// `keypress` for printable keys and Enter; a canceled event leaves the
    /// default action out (no text, no focus move, no scroll, no
    /// activation). An Enter on a link clicks it after `keydown`, without
    /// `keypress` (measured). The edits of text fields fire `beforeinput`
    /// and `input`; Space on a button, a checkbox, a radio button or a
    /// summary clicks it when the key goes up ([`Page::key_up`]).
    pub fn key_down(&mut self, key: &Key, modifiers: Modifiers) -> bool {
        self.key_down_repeating(key, modifiers, false)
    }

    /// [`Page::key_down`] for a key press that the window reports as a
    /// repeat of a held key (`repeat` true): its `keydown` and `keypress`
    /// events have `repeat` true, as in Chromium (UI Events: "repeat").
    pub fn key_down_repeating(&mut self, key: &Key, modifiers: Modifiers, repeat: bool) -> bool {
        if key.is_modifier() {
            self.input.held = modifiers;
            if !self.input.held_keys.contains(key) {
                self.input.held_keys.push(key.clone());
            }
        }
        self.input.key_repeat = repeat;
        let handled = self.key_down_events_and_default(key, modifiers);
        self.input.key_repeat = false;
        handled
    }

    fn key_down_events_and_default(&mut self, key: &Key, modifiers: Modifiers) -> bool {
        self.input.modifiers = modifiers;
        // Escape is no user activation (measured, HTML "activation triggering
        // input event").
        if *key != Key::Escape {
            let frame = self.focused_frame().unwrap_or(FrameId::TOP);
            self.note_activation(frame);
        }
        // A frame that holds the focus gets the key.
        if let Some(frame) = self.focused_frame() {
            if key.sets_keyboard_modality() {
                self.set_keyboard_modality(true);
            }
            return self.key_down_in_frame(frame, key, modifiers);
        }
        // A key makes the keyboard the modality of `:focus-visible`, also
        // if a listener cancels it, and the element that has the focus
        // matches it from now on (Chromium 148, measured: a click on a
        // button, then any key; Control, Alt and Meta alone do not).
        if key.sets_keyboard_modality() {
            self.set_keyboard_modality(true);
            if self.focused_element().is_some() {
                self.update_states(|s| s.focus_visible = true);
            }
        }
        if let Some(handled) = self.key_down_events(key, modifiers) {
            return handled;
        }
        self.key_default(key, modifiers)
    }

    /// The events of a key going down in the active document, if it has
    /// scripts. `Some` with the result of [`Page::key_down`] if the key ends
    /// here; `None` if its default action comes next.
    pub(super) fn key_down_events(&mut self, key: &Key, modifiers: Modifiers) -> Option<bool> {
        if !self.script_input() {
            return None;
        }
        // A new key going down: a Space whose release was lost (a host that
        // sends no `key_up`) must not click later.
        self.input.space_down = None;
        let info = key.info();
        let target = self.key_target()?;
        if !self.fire_key("keydown", target, &info, modifiers) {
            return Some(true);
        }
        // A modifier key alone has no default action and no `keypress`.
        if key.is_modifier() {
            return Some(false);
        }
        let ctrl = modifiers.ctrl || modifiers.meta;
        if key.acting_as() == Key::Enter
            && !ctrl
            && !modifiers.alt
            && let Some(link) = self.focused_link()
        {
            return Some(self.simulate_click(link));
        }
        if info.keypress && !ctrl {
            let target = self.key_target().unwrap_or(target);
            if !self.fire_key("keypress", target, &info, modifiers) {
                return Some(true);
            }
        }
        None
    }

    /// Handles a key release. With scripts, `keyup` goes to the focused
    /// element (or the body), and Space that went down on a button, a
    /// checkbox, a radio button or a summary clicks it now. Returns true
    /// if the page handled the key.
    pub fn key_up(&mut self, key: &Key, modifiers: Modifiers) -> bool {
        if key.is_modifier() {
            self.input.held = modifiers;
            self.input.held_keys.retain(|held| held != key);
        }
        if let Some(frame) = self.focused_frame() {
            return self
                .in_frame(frame, |p| p.key_up_here(key, modifiers))
                .unwrap_or(false);
        }
        self.key_up_here(key, modifiers)
    }

    /// [`Page::key_up`] in the active document.
    fn key_up_here(&mut self, key: &Key, modifiers: Modifiers) -> bool {
        if !self.script_input() {
            return false;
        }
        self.input.modifiers = modifiers;
        let Some(target) = self.key_target() else {
            return false;
        };
        let info = key.info();
        self.fire_key("keyup", target, &info, modifiers);
        if key.is_char(' ')
            && let Some(node) = self.input.space_down.take()
            && self.focused_element() == Some(node)
        {
            self.simulate_click(node);
        }
        true
    }

    /// The default action of a key (after its events, if scripts run).
    fn key_default(&mut self, key: &Key, modifiers: Modifiers) -> bool {
        let outcome = self.key_in_document(key, modifiers);
        self.finish_key(FrameId::TOP, &outcome, key, modifiers)
    }

    /// The default action of a key in the active document, as far as the
    /// document decides it: the focused control, a summary, Enter on a
    /// link, select all. Tab and the scrolling keys depend on the other
    /// documents too ([`Page::finish_key`]).
    pub(super) fn key_in_document(&mut self, key: &Key, modifiers: Modifiers) -> KeyOutcome {
        // A keypad key acts as the key that it stands for.
        let key = &key.acting_as();
        if key.is_modifier() {
            return KeyOutcome::Handled(false);
        }
        if let Some(handled) = self.clipboard_key(key, modifiers) {
            return KeyOutcome::Handled(handled);
        }
        if let Some(handled) = self.control_key(key, modifiers) {
            return KeyOutcome::Handled(handled);
        }
        if let Some(handled) = self.host_key(key, modifiers) {
            return KeyOutcome::Handled(handled);
        }
        let ctrl = modifiers.ctrl || modifiers.meta;
        if !ctrl
            && !modifiers.alt
            && (key == &Key::Enter || key.is_char(' '))
            && let Some(details) = self.focused_summary()
        {
            if self.script_input() {
                return KeyOutcome::Handled(self.scripted_activation_key(key));
            }
            return KeyOutcome::Handled(self.toggle_details(details));
        }
        match key {
            // A close request (HTML "close requests and close watchers"):
            // the keydown was not canceled, or no script saw it.
            Key::Escape if !ctrl && !modifiers.alt => {
                KeyOutcome::Handled(self.process_close_watchers())
            }
            Key::Tab if !ctrl && !modifiers.alt => KeyOutcome::Tab,
            Key::Enter if !ctrl && !modifiers.alt => KeyOutcome::Handled(self.activate_focused()),
            key if ctrl && !modifiers.alt && key.is_char('a') => {
                // Select all starts a selection at the body (measured,
                // `user-select-all`); a canceled `selectstart` stops it.
                if !self.script_input() || self.fire_selectstart_at_body() {
                    self.select_all_in_document();
                }
                KeyOutcome::Handled(true)
            }
            key if mac_keys::ON && mac_keys::scroll_key(key, modifiers).is_some() => {
                KeyOutcome::Scroll
            }
            _ if ctrl || modifiers.alt => KeyOutcome::Handled(false),
            _ => KeyOutcome::Scroll,
        }
    }

    /// Does what the key does beyond its document: Tab moves the focus
    /// from `frame`, a scrolling key scrolls the first scroll container in
    /// the chain from the focused element up through the frames.
    pub(super) fn finish_key(
        &mut self,
        frame: FrameId,
        outcome: &KeyOutcome,
        key: &Key,
        modifiers: Modifiers,
    ) -> bool {
        match *outcome {
            KeyOutcome::Handled(handled) => handled,
            KeyOutcome::Tab => self.tab_from(frame, modifiers.shift),
            // A keypad key scrolls as the key that it stands for.
            KeyOutcome::Scroll => {
                let key = key.acting_as();
                let translated = mac_keys::ON
                    .then(|| mac_keys::scroll_key(&key, modifiers))
                    .flatten();
                self.scroll_keys(frame, translated.as_ref().unwrap_or(&key), modifiers.shift)
            }
        }
    }

    /// Focuses `node` (or removes the focus). `visible` makes the element
    /// match `:focus-visible` and scrolls it into view, as for keyboard
    /// focus. Elements that cannot be focused or are not rendered are
    /// ignored. Returns true if the focus changed.
    pub fn focus(&mut self, node: Option<NodeId>, visible: bool) -> bool {
        if let Some(node) = node {
            let focusable = self
                .document()
                .is_some_and(|doc| doc.get(node).is_some() && focus::is_focusable(doc, node));
            if !focusable || !self.is_rendered(node) {
                return false;
            }
        }
        // The focus of the page's own document leaves the frames.
        if self.active_frame == FrameId::TOP {
            self.set_focus_frame(FrameId::TOP);
        }
        let before = self.focus_state();
        if self.script_input() {
            // The focus events (`change`, `blur`, `focus`, ...) fire.
            self.scripted_focus(node, visible && node.is_some());
        } else {
            self.update_states(|s| {
                s.focus = node;
                s.focus_visible = visible && node.is_some();
            });
        }
        if visible && let Some(node) = node {
            self.scroll_into_view(node);
        }
        before != self.focus_state()
    }

    /// Sets the modality of `:focus-visible` (see
    /// `DocumentState::keyboard_modality`).
    pub(super) fn set_keyboard_modality(&mut self, keyboard: bool) {
        if let Some(doc) = self.doc.as_mut() {
            doc.keyboard_modality = keyboard;
        }
    }

    /// The focused element and whether it matches `:focus-visible`.
    fn focus_state(&self) -> (Option<NodeId>, bool) {
        self.doc
            .as_ref()
            .map_or((None, false), |d| (d.states.focus, d.states.focus_visible))
    }

    /// Moves the focus for a navigation to a fragment of this document:
    /// to the target if it is focusable; otherwise the focus is removed
    /// and the next Tab starts at the target (the HTML "scroll to the
    /// fragment" steps).
    pub(super) fn focus_fragment_target(&mut self, target: Option<NodeId>) {
        let Some(target) = target else {
            return;
        };
        if !self.focus(Some(target), false) && self.focused_element() != Some(target) {
            self.focus(None, false);
            self.input.focus_start = Some(target);
        }
    }

    /// The `details` element whose summary has the focus.
    fn focused_summary(&self) -> Option<NodeId> {
        let doc = self.doc.as_ref()?;
        doc.dom().details_of_summary(doc.states.focus?)
    }

    /// The focused element if it is a link (an `a` or `area` with `href`)
    /// that is rendered.
    fn focused_link(&mut self) -> Option<NodeId> {
        let focus = self.focused_element().filter(|&n| self.is_rendered(n))?;
        let doc = self.doc.as_ref()?;
        hit_test::link_target(doc.dom(), focus, doc.base_url()).map(|_| focus)
    }

    /// Clicks `node` as a key does (Chromium's simulated click, a trusted
    /// `click` event whose activation behavior follows). Returns true.
    pub(super) fn simulate_click(&mut self, node: NodeId) -> bool {
        self.run_task(|s| s.simulated_click(node));
        true
    }

    /// Enter or Space on a focused summary with scripts: Enter clicks it
    /// at once, Space when the key goes up.
    fn scripted_activation_key(&mut self, key: &Key) -> bool {
        let Some(node) = self.focused_element() else {
            return false;
        };
        if key == &Key::Enter {
            return self.simulate_click(node);
        }
        self.input.space_down = Some(node);
        true
    }

    /// Follows the focused link, if there is one and it is rendered.
    fn activate_focused(&mut self) -> bool {
        if self.script_input() {
            // The click of the key did it (`key_down`).
            return false;
        }
        let Some(focus) = self.focused_element().filter(|&n| self.is_rendered(n)) else {
            return false;
        };
        let is_link = self
            .doc
            .as_ref()
            .is_some_and(|d| hit_test::link_target(d.dom(), focus, d.base_url()).is_some());
        is_link && self.follow_link_around(focus)
    }

    /// True if the element has a box and is visible.
    fn is_rendered(&mut self, node: NodeId) -> bool {
        self.parts()
            .is_some_and(|(doc, fonts)| doc.is_rendered(node, fonts))
    }

    /// Scrolls the document of `frame` for a scrolling key; if it cannot
    /// scroll in the direction, the next in the chain does: the document
    /// that has the `iframe`, from the `iframe` on. Returns true if the key
    /// is a scrolling key.
    pub(super) fn scroll_keys(&mut self, frame: FrameId, key: &Key, shift: bool) -> bool {
        let mut frame = frame;
        let mut start = None;
        for _ in 0..=MAX_DEPTH {
            let viewport = self.frame_user_scrollable(frame);
            let scrolled = self.in_frame(frame, |p| {
                p.scroll_key_in_document(key, shift, start, viewport)
            });
            match scrolled {
                Some(Some(true)) => return true,
                Some(None) => return false,
                // Nothing scrolled, or the frame is gone.
                _ => {}
            }
            let Some(record) = self.frames.get(frame) else {
                break;
            };
            let (Some(parent), Some(container)) = (record.parent, record.container) else {
                break;
            };
            (frame, start) = (parent, Some(container));
        }
        true
    }

    /// Scrolls for a scrolling key. `None` if the key is not one. As in
    /// Chromium, the key scrolls the first scroll container that can
    /// scroll in its direction in the scroll chain of `start` (without one,
    /// of the focused element, or of the node of the last click); else the
    /// viewport, if `viewport` (not for a frame with `scrolling=no`). Page
    /// Up, Page Down and Space scroll by 87.5 % of the scrollport in whole
    /// pixels (`scrollers::page_step`). Returns whether something
    /// scrolled.
    fn scroll_key_in_document(
        &mut self,
        key: &Key,
        shift: bool,
        start: Option<NodeId>,
        viewport: bool,
    ) -> Option<bool> {
        // The delta for a scrollport of `port` px.
        let delta = |port: Size| -> Option<(f32, f32)> {
            let page_step = crate::scrollers::page_step(port.height);
            Some(match key {
                Key::ArrowDown => (0.0, ARROW_SCROLL),
                Key::ArrowUp => (0.0, -ARROW_SCROLL),
                Key::ArrowRight => (ARROW_SCROLL, 0.0),
                Key::ArrowLeft => (-ARROW_SCROLL, 0.0),
                Key::PageDown => (0.0, page_step),
                Key::PageUp => (0.0, -page_step),
                key if key.is_char(' ') => (0.0, if shift { -page_step } else { page_step }),
                // Scrolling clamps to the content.
                Key::Home => (0.0, -swb_style::Length::MAX_PX),
                Key::End => (0.0, swb_style::Length::MAX_PX),
                _ => return None,
            })
        };
        let by_viewport = delta(self.view.viewport)?;
        let by_viewport = if viewport { by_viewport } else { (0.0, 0.0) };
        let start = start.or(self.focused_element()).or(self.input.last_press);
        let input = match key {
            Key::Home | Key::End => super::scroll::UserInput::KeyEnd,
            _ => super::scroll::UserInput::Key,
        };
        Some(self.user_scroll(
            input,
            start,
            |port| delta(port).unwrap_or_default(),
            by_viewport,
        ))
    }

    // ----- Helpers -----

    /// The text position at a point in viewport coordinates.
    fn position_at(&mut self, point: Point, snap: Snap) -> Option<TextPosition> {
        let (doc, fonts) = self.parts()?;
        doc.position_at(point, snap, fonts)
    }

    /// The element of a hit node: the node itself, or the parent of a text
    /// node.
    pub(super) fn element_of(&self, node: NodeId) -> Option<NodeId> {
        self.doc.as_ref()?.element_of(node)
    }

    /// The cursor over a hit node: the computed `cursor`, where `auto` is
    /// the text cursor over selectable text and the default cursor
    /// elsewhere. While a drag selects text, the text cursor.
    pub(super) fn cursor_for(&self, hit: Option<&HitResult>) -> Cursor {
        if self
            .input
            .press
            .as_ref()
            .is_some_and(|p| p.dragging && p.anchor.is_some())
        {
            return Cursor::Text;
        }
        let (Some(hit), Some(doc)) = (hit, self.doc.as_ref()) else {
            return Cursor::Auto;
        };
        let Some(styles) = doc.styles() else {
            return Cursor::Auto;
        };
        let is_text = doc
            .dom()
            .get(hit.node)
            .is_some_and(|n| n.as_text().is_some());
        let Some(style) = doc.element_of(hit.node).and_then(|e| styles.get(e)) else {
            return Cursor::Auto;
        };
        match style.cursor {
            Cursor::Auto if is_text && style.user_select != UserSelect::None => Cursor::Text,
            cursor => cursor,
        }
    }

    /// Changes the element states with `change`. Restyles if a selector
    /// depends on a state that changed; a focus that moves between form
    /// controls lays out again. Returns true if a repaint is needed.
    pub(super) fn update_states(&mut self, change: impl FnOnce(&mut ElementStates)) -> bool {
        let Some(doc) = self.doc.as_deref_mut() else {
            return false;
        };
        let (affected, old_focus) = doc.update_states(change);
        let focus_moved = old_focus != doc.states.focus && self.focus_changed(old_focus);
        affected || focus_moved
    }
}
