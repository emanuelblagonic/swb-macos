//! Form controls in a page: editing text fields and text areas, the keys
//! of focused controls, the activation of buttons, checkboxes, radio
//! buttons and labels, and form submission (ADR 0013).

use std::sync::Arc;

use swb_dom::{ClickRole, ClickTarget, Document, LabelMemo, NodeId, local_name, ns};
use swb_layout::{FragmentRef, Point};
use swb_style::{FIELD_PARTS, PseudoKind, is_actually_disabled};

use super::{Page, mac_keys};
use crate::document::LinkDownload;
use crate::edit::TextEdit;
use crate::forms::{
    ButtonType, ControlType, FormContext, Forms, InputType, Submitter, blocking_fields,
    default_button, form_submission, labeled_control, number_characters, option_label,
};
use crate::hit_test::{link_around, navigation_target};
use crate::input::{Key, Modifiers};

impl Page {
    // ----- Public API -----

    /// True if the focused element is a text field or a text area that
    /// can be edited (not read-only or disabled), or if the caret is in the
    /// editing host that has the focus. The focused element is that of the
    /// frame that has the focus, if one has it.
    pub fn has_editable_focus(&mut self) -> bool {
        self.in_focused_document(|p| p.has_editable_control() || p.focused_host().is_some())
    }

    /// True if the focused element is a text control that can be edited.
    pub(super) fn has_editable_control(&self) -> bool {
        self.editable_focus().is_some()
    }

    /// Inserts text at the caret of the focused text control or editing host
    /// (typed or composed text), replacing its selection. Line breaks become
    /// spaces in text fields. Returns false if nothing editable has the
    /// focus. With scripts, `beforeinput` and `input` (`inputType`
    /// `insertText`) surround the edit.
    pub fn insert_text(&mut self, text: &str) -> bool {
        self.in_focused_document(|p| {
            if p.focused_host().is_some() {
                return p.user_edit(&swb_web::UserEdit::new(swb_web::EditKind::InsertText, text));
            }
            p.insert_text_as(text, "insertText")
        })
    }

    pub(super) fn insert_text_as(&mut self, text: &str, input_type: &str) -> bool {
        let Some(node) = self.editable_focus() else {
            return false;
        };
        let Some(state) = self.forms_mut().and_then(|f| f.get_mut(node)) else {
            return false;
        };
        let text = if state.ty == ControlType::Input(InputType::Number) {
            number_characters(text)
        } else {
            text.to_owned()
        };
        let scripted = self.script_input();
        if scripted {
            if !self.fire_input(true, node, input_type, Some(&text)) {
                return true;
            }
            if !self.fire_text_input(node, &text) {
                return true;
            }
            if self.editable_focus() != Some(node) {
                return true;
            }
            if let Some(doc) = self.doc.as_deref_mut() {
                doc.note_user_edit(node);
            }
        }
        let Some(state) = self.forms_mut().and_then(|f| f.get_mut(node)) else {
            return false;
        };
        // The `input` event has the text as the control took it.
        let inserted = state.edit.cleaned(&text);
        if state.edit.insert(&text) {
            state.dirty = true;
            state.user_edited = true;
            self.control_changed();
            if scripted {
                self.fire_input(false, node, input_type, Some(&inserted));
            }
        }
        true
    }

    /// Shows the text that an input method composes in the text control `node`
    /// (empty: no text). The value of the control stays, and scripts see
    /// nothing (departure: Chromium puts the text in the value and fires
    /// composition events). Returns false if there is no such control.
    pub(super) fn show_composed(&mut self, node: NodeId, text: &str) -> bool {
        let Some(state) = self.forms_mut().and_then(|f| f.get_mut(node)) else {
            return false;
        };
        let changed = if state.ty == ControlType::Input(InputType::Number) {
            state.edit.set_composed(&number_characters(text))
        } else {
            state.edit.set_composed(text)
        };
        if changed {
            self.invalidate_layout();
        }
        true
    }

    /// Takes the text that an input method composes out of the control `node`.
    pub(super) fn take_composed(&mut self, node: NodeId) -> Option<String> {
        let text = self.forms_mut()?.get_mut(node)?.edit.take_composed();
        self.invalidate_layout();
        Some(text).filter(|text| !text.is_empty())
    }

    /// Cuts the selection of the focused editable text control: returns
    /// the selected text and deletes it. Empty without a selection (and
    /// for password fields, which cannot be copied). With scripts, `cut`
    /// goes first (a listener that cancels it replaces the text), and
    /// `beforeinput` and `input` (`deleteByCut`) surround the deletion. In an
    /// editing host: its selected text.
    pub fn cut_selection(&mut self) -> super::editing::ClipboardContents {
        self.in_focused_document(|p| {
            let cut = swb_web::ClipboardAction::Cut;
            if let Some(replaced) = p.fire_clipboard(cut, Vec::new()) {
                return replaced;
            }
            if p.focused_host().is_some() {
                return p.cut_in_host();
            }
            p.cut_selection_in_document()
        })
    }

    fn cut_selection_in_document(&mut self) -> super::editing::ClipboardContents {
        let text = self
            .doc
            .as_ref()
            .and_then(|d| d.control_selected_text())
            .unwrap_or_default();
        if text.is_empty() {
            return super::editing::ClipboardContents::default();
        }
        let scripted = self.script_input();
        if let Some(node) = self.editable_focus() {
            if scripted {
                if !self.fire_input(true, node, "deleteByCut", None) {
                    return super::editing::ClipboardContents::default();
                }
                if let Some(doc) = self.doc.as_deref_mut() {
                    doc.note_user_edit(node);
                }
            }
            if let Some(state) = self.forms_mut().and_then(|f| f.get_mut(node))
                && state.edit.delete_selection()
            {
                state.dirty = true;
                state.user_edited = true;
                self.control_changed();
                if scripted {
                    self.fire_input(false, node, "deleteByCut", None);
                }
            }
        }
        super::editing::ClipboardContents { text, html: None }
    }

    /// The value of a form control (as the `value` IDL attribute), of the
    /// first selected option of a select, or of an option. `None` for
    /// other elements.
    pub fn control_value(&self, node: NodeId) -> Option<String> {
        self.forms()?.value(self.document()?, node)
    }

    /// The checkedness of a checkbox or radio button, or the selectedness
    /// of an option. `None` for other elements.
    pub fn control_checked(&self, node: NodeId) -> Option<bool> {
        self.forms()?.checked(node)
    }

    // ----- Selection and focus -----

    /// The form controls of the current document.
    pub(super) fn forms(&self) -> Option<&Forms> {
        Some(self.doc.as_ref()?.forms.value())
    }

    /// The form controls of the current document, for user input.
    fn forms_mut(&mut self) -> Option<&mut Forms> {
        Some(self.doc.as_deref_mut()?.forms.value_mut())
    }

    /// The document and its form controls, for user input.
    pub(super) fn dom_and_forms(&mut self) -> Option<(&Document, &mut Forms)> {
        let doc = self.doc.as_deref_mut()?;
        Some((&doc.dom, doc.forms.value_mut()))
    }

    /// True if `node` is a text field or a text area.
    pub(super) fn is_text_control(&self, node: NodeId) -> bool {
        self.forms().is_some_and(|f| f.is_text_control(node))
    }

    /// The type of control `node`.
    pub(super) fn control_type(&self, node: NodeId) -> Option<ControlType> {
        self.forms()?.control_type(node)
    }

    /// True if control `node` is disabled.
    pub(super) fn is_disabled(&self, node: NodeId) -> bool {
        self.forms().is_some_and(|f| f.is_disabled(node))
    }

    /// The focused text control, if it can be edited.
    pub(super) fn editable_focus(&self) -> Option<NodeId> {
        let node = self.focused_element()?;
        let e = self.document()?.element(node)?;
        self.forms()?.get(node)?.takes_typing(e).then_some(node)
    }

    /// Called when the focus moved from `old` to the current focus. A text
    /// field that gets the focus starts with its text scrolled to the
    /// start (as an unfocused field shows it). Returns true if the layout
    /// changes (the caret moved between controls).
    pub(super) fn focus_changed(&mut self, old: Option<NodeId>) -> bool {
        let Some(doc) = self.doc.as_deref_mut() else {
            return false;
        };
        let new = doc.states.focus;
        if let Some(old) = old.filter(|_| old != new) {
            doc.keep_composed_text(old);
        }
        let forms = doc.forms.value_mut();
        if let Some(old) = old.filter(|&o| Some(o) != new)
            && forms.note_blur(old)
        {
            doc.controls_stale = true;
        }
        let forms = doc.forms.value_mut();
        if let Some(state) = new.and_then(|n| forms.get_mut(n))
            && state.ty != ControlType::TextArea
        {
            state.scroll = Point::default();
        }
        let involves_control = [old, new]
            .into_iter()
            .flatten()
            .any(|n| forms.get(n).is_some());
        if involves_control {
            // The focused field shows its caret (HTML `focus()` and a click
            // scroll the text to it).
            doc.forms.value_mut().reveal_focus = true;
            doc.invalidate_layout();
        }
        if let Some(old) = old.filter(|&o| Some(o) != new && self.is_date(o)) {
            self.leave_date(old);
        }
        if let Some(new) = new.filter(|&n| Some(n) != old && self.is_date(n)) {
            self.enter_date(new, false);
        }
        involves_control
    }

    /// Drops the layout of the current document after the user changed a
    /// control (the text, the caret, the selection): the next layout
    /// scrolls the text of the focused field to its caret
    /// ([`Forms::reveal_focus`]).
    fn invalidate_layout(&mut self) {
        if let Some(doc) = self.doc.as_deref_mut() {
            doc.forms.value_mut().reveal_focus = true;
            doc.invalidate_layout();
        }
    }

    /// Tab gave the control `node` the focus, or Shift+Tab (`backward`).
    pub(super) fn tabbed_into(&mut self, node: NodeId, backward: bool) {
        self.select_field_text(node);
        if backward && self.is_date(node) {
            self.enter_date(node, true);
        }
    }

    /// Keyboard focus selects the whole text of a text field (not of a
    /// text area), as in Chromium.
    pub(super) fn select_field_text(&mut self, node: NodeId) {
        if let Some(state) = self.forms_mut().and_then(|f| f.get_mut(node))
            && state.ty != ControlType::TextArea
            && state.ty.has_caret()
        {
            state.edit.select_all();
            self.invalidate_layout();
        }
    }

    // ----- Pointer -----

    /// The offset in the value of text control `node` at a point in
    /// viewport coordinates.
    pub(super) fn control_offset_at(&mut self, node: NodeId, point: Point) -> usize {
        self.update_layout();
        let Some(doc) = self.doc.as_deref() else {
            return 0;
        };
        doc.control_offset_at(node, point)
    }

    /// A press in text control `node` at `offset` in its value: places the
    /// caret, extends the selection with Shift, selects a word with a
    /// double click (all of a password) and everything with a triple
    /// click.
    pub(super) fn press_in_control(
        &mut self,
        node: NodeId,
        offset: usize,
        shift: bool,
        clicks: u32,
    ) {
        let before = self.selection_key(node);
        let Some(state) = self.forms_mut().and_then(|f| f.get_mut(node)) else {
            return;
        };
        let password = state.ty == ControlType::Input(InputType::Password);
        match clicks {
            2 if !password => state.edit.select_word_at(offset),
            n if n >= 2 => state.edit.select_all(),
            _ => state.edit.move_to(offset, shift),
        }
        self.invalidate_layout();
        self.selection_changed(node, before, false, false);
    }

    /// A drag in text control `node`: extends its selection to the point.
    pub(super) fn drag_in_control(&mut self, node: NodeId, point: Point) -> bool {
        let offset = self.control_offset_at(node, point);
        let before = self.selection_key(node);
        let Some(state) = self.forms_mut().and_then(|f| f.get_mut(node)) else {
            return false;
        };
        if state.edit.cursor() == offset {
            return false;
        }
        state.edit.move_to(offset, true);
        self.invalidate_layout();
        self.selection_changed(node, before, false, false);
        true
    }

    /// The element whose activation behavior a click on `node` (at
    /// `point`, in viewport coordinates) runs. The rule is
    /// [`swb_dom::click_target`] (Chromium, measured), the same as for the
    /// scripts' `click` events; the roles come from the form state. A
    /// disabled control gets no click events, so nothing above it activates.
    /// The walk follows the event path of the click, which is composed: from
    /// a node in a shadow tree it goes through the host (ADR 0036 section 7):
    /// a click on a relative time in a link follows the link.
    pub(super) fn activation_target(&self, node: NodeId, point: Point) -> Option<ClickTarget> {
        self.click_target_at(node, Some(point), None)
    }

    /// [`Page::activation_target`] for a click without a point (a key, a
    /// label) and with `skip`, a label that must not be the target.
    fn click_target_at(
        &self,
        node: NodeId,
        point: Option<Point>,
        skip: Option<NodeId>,
    ) -> Option<ClickTarget> {
        let doc = self.document()?;
        let mut labels = LabelMemo::default();
        let path: Vec<NodeId> = std::iter::once(node)
            .chain(doc.event_ancestors(node, true))
            .collect();
        let picked = swb_dom::click_target(&path, true, |n, skip_labels| {
            if Some(n) == skip {
                ClickRole::Plain
            } else {
                self.click_role(doc, n, point, (&mut labels, skip_labels))
            }
        });
        // An invoker of a popover does not act in the walk (a link around it
        // is followed); it invokes besides a link, after a label, or alone
        // (ADR 0037 section 3, "Review fixes" 3).
        swb_dom::with_invoker(picked, &path, |nodes| self.first_invoker(doc, nodes))
    }

    /// The role of `n` for [`swb_dom::click_target`]: a link, a label with
    /// a control, the summary of a `details` element (also its default
    /// summary, which has no element: the role is then the `details`
    /// element's, if `point` is in the summary), a control, or interactive
    /// content. Submit and reset buttons act if they have a form owner. A file
    /// or a color field takes the click for itself (its chooser opens; measured):
    /// nothing around it acts. `labels` is the memo of the walk and whether the
    /// role of a label does not matter (it is then `Plain`).
    fn click_role(
        &self,
        doc: &Document,
        n: NodeId,
        point: Option<Point>,
        (labels, skip_labels): (&mut LabelMemo, bool),
    ) -> ClickRole {
        let Some(e) = doc.element(n) else {
            return ClickRole::Plain;
        };
        if !e.is_html() {
            let svg_link = e.name.ns == ns!(svg)
                && *e.local_name() == local_name!("a")
                && e.svg_href().is_some();
            return if svg_link {
                ClickRole::Link
            } else {
                ClickRole::Plain
            };
        }
        match &**e.local_name() {
            "a" | "area" if e.has_attr("href") => return ClickRole::Link,
            "label" if skip_labels => return ClickRole::Plain,
            "label" => {
                return labels.role(e.has_attr("for"), || labeled_control(doc, n).is_some());
            }
            "summary" if doc.details_of_summary(n).is_some() => return ClickRole::Summary,
            "details"
                if doc.details_summary(n).is_none()
                    && point.is_some_and(|p| self.in_default_summary(n, p)) =>
            {
                return ClickRole::Summary;
            }
            _ => {}
        }
        match self.control_type(n) {
            Some(_) if self.is_disabled(n) => ClickRole::Blocked,
            Some(ControlType::Input(InputType::File)) => ClickRole::Toggle,
            Some(ControlType::Input(InputType::Color)) if FIELD_PARTS => ClickRole::Toggle,
            Some(ControlType::Input(InputType::Color)) => ClickRole::Blocked,
            Some(t) if t.is_checkable() => ClickRole::Toggle,
            Some(t) if self.acts_as_button(n, t) => ClickRole::Button,
            Some(ControlType::Input(InputType::Hidden)) => ClickRole::Plain,
            Some(_) => ClickRole::Interactive,
            None if is_interactive(e) => ClickRole::Interactive,
            None => ClickRole::Plain,
        }
    }

    /// Runs the activation behavior of `target` for a click at `point`
    /// (viewport coordinates; none for a key or a label): follows a link,
    /// toggles a summary, activates a control or the control of a label (and
    /// the button around the label, if the rule says so). Returns true if
    /// something happened.
    pub(super) fn activate(
        &mut self,
        target: ClickTarget,
        point: Option<Point>,
        origin: NodeId,
    ) -> bool {
        // The invoker below a link acts first, as the event bubbles.
        let invoked = target
            .invoker
            .is_some_and(|invoker| self.activate_invoker(invoker, origin));
        invoked | self.activate_target(target, point, origin)
    }

    /// [`Page::activate`] for the element that the walk picked.
    fn activate_target(
        &mut self,
        target: ClickTarget,
        point: Option<Point>,
        origin: NodeId,
    ) -> bool {
        let node = target.node;
        match target.role {
            ClickRole::Summary => {
                let Some(doc) = self.document() else {
                    return false;
                };
                let details = if doc
                    .element(node)
                    .is_some_and(|e| e.is_html_named(&local_name!("details")))
                {
                    Some(node)
                } else {
                    doc.details_of_summary(node)
                };
                details.is_some_and(|d| self.toggle_details(d))
            }
            ClickRole::Label => {
                let control = self.document().and_then(|doc| labeled_control(doc, node));
                let mut acted = control.is_some_and(|c| self.activate_label(node, c));
                if let Some(button) = target.also {
                    // A button that acts, or an invoker above the label.
                    acted |= self.activate_control(button, None);
                    acted |= self.activate_invoker(button, origin);
                }
                acted
            }
            ClickRole::Toggle | ClickRole::Button => {
                let scroll = self.scroll_position();
                let coordinate = point.and_then(|p| {
                    self.element_box(node).map(|r| {
                        let x = p.x + scroll.x - r.x;
                        let y = p.y + scroll.y - r.y;
                        (x.floor().max(0.0) as i32, y.floor().max(0.0) as i32)
                    })
                });
                self.activate_control(node, coordinate)
            }
            ClickRole::Link => self.follow_link_around(node),
            ClickRole::Invoker => self.activate_invoker(node, origin),
            ClickRole::Plain | ClickRole::Interactive | ClickRole::Blocked => false,
        }
    }

    /// Clicks `node` as a key does without scripts (Space or Enter on a
    /// button): the activation of the element that the rule picks for a
    /// click on `node`, which is a link around a button that does not act.
    pub(super) fn click_element(&mut self, node: NodeId) -> bool {
        let target = self.click_target_at(node, None, None);
        target.is_some_and(|t| self.activate(t, None, node))
    }

    /// True if `point` (viewport coordinates) is in the default summary of
    /// `details`, which has no summary element.
    fn in_default_summary(&self, details: NodeId, point: Point) -> bool {
        let Some(doc) = self.doc.as_deref() else {
            return false;
        };
        let Some(tree) = &doc.fragments else {
            return false;
        };
        let point = Point::new(point.x + doc.scroll.x, point.y + doc.scroll.y);
        let mut inside = false;
        tree.walk_painted(
            doc.scroll_offsets(),
            doc.scroll,
            |fragment, rect, matrix| {
                if let FragmentRef::Box(b) = fragment
                    && b.node == Some(details)
                    && b.pseudo == Some(PseudoKind::DetailsSummary)
                {
                    inside |= matrix.map_visible(&rect).contains(point);
                }
            },
        );
        inside
    }

    /// Toggles the `open` attribute of `details` and lays out the page
    /// again (the activation behavior of its summary). The focus leaves
    /// content that is no longer rendered. Returns true.
    /// <https://html.spec.whatwg.org/multipage/interactive-elements.html#the-summary-element>
    pub(super) fn toggle_details(&mut self, details: NodeId) -> bool {
        if self.document().and_then(|d| d.element(details)).is_none() {
            return false;
        }
        self.change_dom(|doc| {
            if !doc.remove_attr(details, "open") && doc.set_attr(details, "open", "").is_err() {
                log::warn!("cannot open the details element: the document is at its limit");
            }
        });
        if let (Some(doc), Some(focus)) = (self.document(), self.focused_element())
            && doc.in_closed_details_content(focus)
        {
            self.update_states(|s| s.focus = None);
        }
        // A selection that starts or ends in the hidden content goes away.
        let selection = self.doc.as_ref().and_then(|d| d.gesture_selection());
        if let (Some(doc), Some(selection)) = (self.document(), selection)
            && (doc.in_closed_details_content(selection.anchor.node)
                || doc.in_closed_details_content(selection.focus.node))
        {
            self.clear_selection();
        }
        true
    }

    /// Follows the nearest link that contains `node` (or is `node`).
    /// Returns true if a navigation started or the page scrolled.
    pub(super) fn follow_link_around(&mut self, node: NodeId) -> bool {
        let Some(doc) = self.doc.as_deref() else {
            return false;
        };
        let Some((element, link)) = link_around(doc.dom(), node, doc.base_url()) else {
            return false;
        };
        let target = navigation_target(doc.dom(), element);
        if let Some(name) = crate::hit_test::download_name(doc.dom(), element) {
            let content = (link.scheme() == "blob")
                .then(|| self.script.as_ref()?.blob_urls().content(link.as_str()))
                .flatten();
            let download = LinkDownload {
                url: link.clone(),
                name,
                target: target.clone(),
                content,
                earlier: None,
            };
            if self.save_link(self.active_frame, download).is_none() {
                return true;
            }
        }
        self.navigate_from_input(link, None, target)
    }

    /// True if a click on the button `node` of type `ty` does something:
    /// a submit or reset button that has a form owner.
    fn acts_as_button(&self, node: NodeId, ty: ControlType) -> bool {
        let resets = matches!(
            ty,
            ControlType::Input(InputType::Reset) | ControlType::Button(ButtonType::Reset)
        );
        (ty.is_submit_button() || resets) && self.forms().is_some_and(|f| f.owner(node).is_some())
    }

    /// The activation of `label`: focuses its control and clicks it. The
    /// click bubbles up from the control as [`swb_dom::click_target`] says (a
    /// control that does not act lets it go on to a link around the control),
    /// except that the label itself does not take it again. A disabled
    /// control gets no click.
    fn activate_label(&mut self, label: NodeId, control: NodeId) -> bool {
        if self.is_disabled(control) {
            return false;
        }
        let focused = self.focus(Some(control), false);
        let target = self.click_target_at(control, None, Some(label));
        target.is_some_and(|t| self.activate(t, None, control)) || focused
    }

    /// The activation behavior of a control: toggles a checkbox, checks a
    /// radio button, submits or resets the form. `coordinate` is the
    /// point of a click relative to the control (for image buttons).
    /// Returns true if something happened.
    fn activate_control(&mut self, node: NodeId, coordinate: Option<(i32, i32)>) -> bool {
        let Some(ty) = self.control_type(node) else {
            return false;
        };
        if self.is_disabled(node) {
            return false;
        }
        let owner = self.forms().and_then(|f| f.owner(node));
        match ty {
            ControlType::Input(InputType::Checkbox | InputType::Radio) => {
                let Some((doc, forms)) = self.dom_and_forms() else {
                    return false;
                };
                let checked = ty == ControlType::Input(InputType::Radio)
                    || !forms.checked(node).unwrap_or(false);
                let changed = forms.set_checked(doc, node, checked);
                if changed {
                    self.control_changed();
                }
                changed
            }
            ControlType::Input(InputType::File) => self.ask_files(self.active_frame, node),
            ControlType::Input(InputType::Color) => self.ask_picker(node),
            t if t.is_submit_button() => owner
                .is_some_and(|form| self.submit_form(form, Submitter::Button { node, coordinate })),
            ControlType::Input(InputType::Reset) | ControlType::Button(ButtonType::Reset) => {
                let (Some(form), Some((doc, forms))) = (owner, self.dom_and_forms()) else {
                    return false;
                };
                let _ = forms.reset(doc, form);
                self.control_changed();
                true
            }
            _ => false,
        }
    }

    // ----- Keyboard -----

    /// Handles a key press for the focused form control. `None` if the
    /// focus is not on a control or the control does not use the key (Tab,
    /// Escape, the page scrolling keys); the page handles it then.
    pub(super) fn control_key(&mut self, key: &Key, modifiers: Modifiers) -> Option<bool> {
        let node = self.focused_element()?;
        let ty = self.control_type(node)?;
        if self.is_date(node) {
            return self.date_key(node, key, modifiers);
        }
        if ty == ControlType::Input(InputType::Number) && self.number_key(node, key, modifiers) {
            return Some(true);
        }
        let translated;
        let (key, modifiers) = if mac_keys::ON && ty.is_text() {
            translated = mac_keys::editing_key(key, modifiers);
            (&translated.0, translated.1)
        } else {
            (key, modifiers)
        };
        if modifiers.alt {
            return None;
        }
        let opens = matches!(ty, ControlType::Input(InputType::File | InputType::Color));
        let button = ty.is_button() || opens;
        match ty {
            _ if self.is_slider(node) => return self.slider_key(node, key, modifiers),
            t if t.has_caret() => return self.text_key(node, t, key, modifiers),
            ControlType::Select if self.choice_key(node, key, modifiers) => return Some(true),
            ControlType::Select => return self.select_key(node, key, modifiers),
            ControlType::Input(InputType::Radio)
                if matches!(
                    key,
                    Key::ArrowDown | Key::ArrowRight | Key::ArrowUp | Key::ArrowLeft
                ) =>
            {
                let backward = matches!(key, Key::ArrowUp | Key::ArrowLeft);
                return Some(self.next_radio(node, backward));
            }
            // Space clicks checkboxes, radio buttons and buttons; Enter
            // clicks buttons and submits the form of a checkbox or radio
            // button.
            // With scripts, Space clicks when the key goes up (key_up).
            _ if key.is_char(' ') && (ty.is_checkable() || button) => {
                if self.script_input() {
                    self.input.space_down = Some(node);
                } else {
                    self.click_element(node);
                }
            }
            _ if key == &Key::Enter && ty.is_checkable() => {
                self.implicit_submission(node);
            }
            _ if key == &Key::Enter && button => {
                if self.script_input() {
                    self.simulate_click(node);
                } else {
                    self.click_element(node);
                }
            }
            _ => return None,
        }
        Some(true)
    }

    /// A key in a text field or text area: Enter submits a text field
    /// (implicit submission); the other keys edit (see [`edit_key`]).
    fn text_key(
        &mut self,
        node: NodeId,
        ty: ControlType,
        key: &Key,
        modifiers: Modifiers,
    ) -> Option<bool> {
        let scripted = self.script_input();
        let editable = self.editable_focus() == Some(node);
        if key == &Key::Enter && ty != ControlType::TextArea {
            // Chromium fires `beforeinput` for the line break of a single
            // line field; a listener can cancel the submission with it.
            if scripted && editable && !self.fire_input(true, node, "insertLineBreak", None) {
                return Some(true);
            }
            self.implicit_submission(node);
            return Some(true);
        }
        if editable && let Some(redo) = undo_key(key, modifiers) {
            let kind = if redo {
                swb_web::EditKind::Redo
            } else {
                swb_web::EditKind::Undo
            };
            self.user_edit(&swb_web::UserEdit::new(kind, ""));
            return Some(true);
        }
        let field = FieldKind {
            multiline: ty == ControlType::TextArea,
            number: ty == ControlType::Input(InputType::Number),
            password: ty == ControlType::Input(InputType::Password),
            editable,
        };
        // The edit that the key makes: its `inputType` and `data`.
        let plan = if scripted {
            input_plan(field, key, modifiers)
        } else {
            None
        };
        if let Some((input_type, data)) = &plan {
            if !self.fire_input(true, node, input_type, data.as_deref()) {
                return Some(true);
            }
            // Listeners may have moved the focus or changed the page.
            if self.editable_focus() != Some(node) {
                return Some(true);
            }
            if let Some(doc) = self.doc.as_deref_mut() {
                doc.note_user_edit(node);
            }
        }
        let before = self.selection_key(node);
        let state = self.forms_mut()?.get_mut(node)?;
        let changed = edit_key(&mut state.edit, field, key, modifiers)?;
        if changed {
            state.dirty = true;
            state.user_edited = true;
            self.control_changed();
            if let Some((input_type, data)) = &plan {
                self.fire_input(false, node, input_type, data.as_deref());
            }
        } else {
            self.invalidate_layout();
        }
        // Ctrl+A fires `select` again although the selection stays.
        let select_all = (modifiers.ctrl || modifiers.meta) && key.is_char('a');
        self.selection_changed(node, before, select_all, changed);
        Some(true)
    }

    /// The selection of text control `node` as a key (byte offsets and the
    /// direction), for the selection events.
    fn selection_key(&self, node: NodeId) -> Option<(usize, usize, bool)> {
        let state = self.forms()?.get(node)?;
        let selection = state.edit.selection();
        Some((selection.start, selection.end, state.edit.is_backward()))
    }

    /// The user changed the selection of text control `node` (it was
    /// `before`): with scripts, `select` fires when the new selection is
    /// not empty and the text did not change, and `selectionchange` is
    /// queued. `force` counts an action that selects although the
    /// selection stays (Ctrl+A).
    fn selection_changed(
        &mut self,
        node: NodeId,
        before: Option<(usize, usize, bool)>,
        force: bool,
        text_changed: bool,
    ) {
        if !self.script_input() {
            return;
        }
        let after = self.selection_key(node);
        if after.is_none() || (before == after && !force && !text_changed) {
            return;
        }
        let select = !text_changed && after.is_some_and(|(start, end, _)| start != end);
        self.run_task(|s| s.user_selection(node, select));
    }

    /// A key in a focused drop-down select: the arrows, Home and End
    /// select another option; a character selects the next option whose
    /// label starts with it.
    fn select_key(&mut self, node: NodeId, key: &Key, modifiers: Modifiers) -> Option<bool> {
        if modifiers.ctrl || modifiers.meta {
            return None;
        }
        let doc = self.document()?;
        let state = self.forms()?.get(node)?;
        let enabled: Vec<bool> = state
            .options
            .iter()
            .map(|o| !is_actually_disabled(doc, o.node))
            .collect();
        let current = state.options.iter().position(|o| o.selected);
        let len = enabled.len();
        let is_enabled = |i: &usize| enabled.get(*i).copied().unwrap_or(false);
        let target = match key {
            Key::ArrowDown | Key::ArrowRight => {
                let start = current.map_or(0, |c| c + 1);
                (start..len).find(is_enabled)
            }
            Key::ArrowUp | Key::ArrowLeft => {
                let end = current.unwrap_or(len);
                (0..end).rev().find(is_enabled)
            }
            Key::Home => (0..len).find(is_enabled),
            Key::End => (0..len).rev().find(is_enabled),
            Key::Enter => None,
            Key::Character(c) if c == " " => None,
            Key::Character(c) => {
                // Type-ahead: the next option whose label starts with `c`.
                let c = c.to_lowercase();
                let start = current.map_or(0, |c| c + 1);
                (0..len).map(|k| (start + k) % len).find(|&i| {
                    is_enabled(&i)
                        && state.options.get(i).is_some_and(|o| {
                            option_label(doc, o.node).to_lowercase().starts_with(&c)
                        })
                })
            }
            _ => return None,
        };
        if let Some(index) = target
            && self
                .forms_mut()
                .is_some_and(|f| f.select_option(node, index))
        {
            self.control_changed();
            if self.script_input() {
                // `input` and `change` follow at once (measured).
                self.run_task(|s| s.select_changed(node));
            }
        }
        Some(true)
    }

    /// Checks and focuses the next (or previous) radio button of the group
    /// of `node` that is not disabled, wrapping around.
    fn next_radio(&mut self, node: NodeId, backward: bool) -> bool {
        let (Some(doc), Some(forms)) = (self.document(), self.forms()) else {
            return false;
        };
        let group: Vec<NodeId> = forms
            .radio_group(doc, node)
            .into_iter()
            .filter(|&n| n == node || !forms.is_disabled(n))
            .collect();
        let Some(index) = group.iter().position(|&n| n == node) else {
            return false;
        };
        let len = group.len();
        let next = if backward {
            group[(index + len - 1) % len]
        } else {
            group[(index + 1) % len]
        };
        if next != node {
            self.focus(Some(next), true);
        }
        if self.script_input() {
            // The arrow clicks the radio button as a key does.
            self.simulate_click(next);
        } else {
            self.activate_control(next, None);
        }
        true
    }

    // ----- Submission -----

    /// Implicit submission (Enter in a field): activates the form's
    /// default button, or submits a form without a submit button that has
    /// at most one field that blocks implicit submission. Returns true if
    /// a submission started.
    /// <https://html.spec.whatwg.org/multipage/form-control-infrastructure.html#implicit-submission>
    pub(super) fn implicit_submission(&mut self, control: NodeId) -> bool {
        let scripted = self.script_input();
        if scripted {
            // The line break commits the edit (`change`) before the
            // submission (measured).
            self.run_task(|s| s.commit_change(control));
        }
        let (Some(doc), Some(forms)) = (self.document(), self.forms()) else {
            return false;
        };
        let Some(form) = forms.owner(control) else {
            return false;
        };
        let button = default_button(doc, forms, form);
        let blocking = blocking_fields(doc, forms, form);
        match button {
            Some(button) if scripted => self.simulate_click(button),
            Some(button) => self.activate_control(button, None),
            None if blocking > 1 => false,
            None if scripted => {
                self.run_task(|s| s.implicit_submit(form));
                true
            }
            None => self.submit_form(form, Submitter::Form),
        }
    }

    /// Submits `form`: validates it (unless `novalidate`), builds the
    /// request and navigates. Returns true if a navigation started.
    fn submit_form(&mut self, form: NodeId, submitter: Submitter) -> bool {
        if !self.sandbox_of(self.active_frame).forms_allowed() {
            // HTML "sandboxed forms browsing context flag" (measured, case
            // `input-target-sb-form`).
            log::info!("form not submitted: the sandbox has no `allow-forms`");
            return false;
        }
        let Some(state) = self.doc.as_deref() else {
            return false;
        };
        let (doc, forms) = (state.dom(), state.forms.value());
        let novalidate = doc.element(form).is_some_and(|e| e.has_attr("novalidate"))
            || submitter
                .node()
                .and_then(|n| doc.element(n))
                .is_some_and(|e| e.has_attr("formnovalidate"));
        if !novalidate
            && let Some(&first) = forms.invalid_controls(doc, form, &state.validity).first()
        {
            log::info!("form not submitted: a control fails constraint validation");
            if let Some(doc) = self.doc.as_deref_mut()
                && doc.forms.value_mut().note_failed_submission(form)
            {
                doc.controls_stale = true;
            }
            self.focus(Some(first), true);
            return false;
        }
        let coordinate = match submitter {
            Submitter::Button { coordinate, .. } => coordinate,
            Submitter::Form => None,
        };
        if let Some(target) = swb_dom::dialog_form_target(doc, form, submitter.node(), coordinate) {
            return self.close_form_dialog(target);
        }
        let cx = FormContext {
            doc,
            forms,
            base_url: state.base_url(),
            document_url: state.url(),
            encoding: state.encoding,
        };
        let Some(submission) = form_submission(&cx, form, submitter) else {
            return false;
        };
        if !self.may_load_subresource(&submission.url) {
            log::warn!("not allowed to submit a form to {}", submission.url);
            return false;
        }
        let method = if submission.post.is_some() {
            "POST"
        } else {
            "GET"
        };
        log::info!("submitting a form: {method} {}", submission.url);
        self.navigate_from_input(submission.url, submission.post, submission.target)
    }

    /// The form method `dialog` without scripts (HTML "form submission
    /// algorithm"): the form's nearest ancestor dialog closes with the
    /// submitter's value; outside a dialog nothing happens. Returns true if
    /// the document changed.
    fn close_form_dialog(&mut self, target: Option<(NodeId, Option<String>)>) -> bool {
        let Some((dialog, result)) = target else {
            log::debug!("form not submitted: the method is dialog and no dialog contains the form");
            return false;
        };
        self.run_no_script(|host| swb_dom::close_dialog(host, dialog, result))
            .is_some_and(|(result, changed)| {
                if let Err(error) = result {
                    crate::document::top_layer::log_error(error);
                }
                changed
            })
    }

    /// Updates the style states and the layout after a control's value,
    /// checkedness or selected option changed.
    pub(super) fn control_changed(&mut self) {
        if let Some(doc) = self.doc.as_deref() {
            let states = Arc::new(doc.forms.value().element_states(
                doc.dom(),
                &doc.indeterminate,
                &doc.validity,
            ));
            self.update_states(|s| s.controls = states);
        }
        self.invalidate_layout();
    }
}

/// True for the key of redo, false for the key of undo.
fn undo_key(key: &Key, modifiers: Modifiers) -> Option<bool> {
    // The command key of macOS counts too.
    let command = (modifiers.ctrl || modifiers.meta) && !modifiers.alt;
    match key {
        Key::Character(c) if command && c.eq_ignore_ascii_case("z") => Some(modifiers.shift),
        Key::Character(c)
            if command && modifiers.ctrl && !modifiers.shift && c.eq_ignore_ascii_case("y") =>
        {
            Some(true)
        }
        _ => None,
    }
}

/// What kind of text control a key edits.
#[derive(Clone, Copy)]
struct FieldKind {
    multiline: bool,
    number: bool,
    password: bool,
    editable: bool,
}

impl FieldKind {
    /// Moves to the previous word; in a password field, to the start (the
    /// words of a password are not revealed).
    fn word_left(self, edit: &mut TextEdit, select: bool) {
        if self.password {
            edit.text_start(select);
        } else {
            edit.word_left(select);
        }
    }

    /// Moves to the next word; in a password field, to the end.
    fn word_right(self, edit: &mut TextEdit, select: bool) {
        if self.password {
            edit.text_end(select);
        } else {
            edit.word_right(select);
        }
    }
}

/// Applies an editing key to the text of a field: characters type,
/// Backspace and Delete delete (with Ctrl, a word), the arrows, Home and
/// End move the caret (see [`move_caret`]), Ctrl+A selects all, Enter adds
/// a line in a text area. A field that cannot be edited only moves the
/// caret. Returns whether the text changed, or `None` if the field does
/// not use the key.
fn edit_key(
    edit: &mut TextEdit,
    field: FieldKind,
    key: &Key,
    modifiers: Modifiers,
) -> Option<bool> {
    let ctrl = modifiers.ctrl || modifiers.meta;
    let line = mac_keys::deletes_line(modifiers);
    match key {
        Key::Character(c) if !ctrl => {
            if field.editable {
                let text = if field.number {
                    number_characters(c)
                } else {
                    c.clone()
                };
                return Some(edit.insert(&text));
            }
        }
        key if ctrl && key.is_char('a') => edit.select_all(),
        Key::Backspace | Key::Delete if field.editable => {
            return Some(delete(edit, field, key == &Key::Backspace, ctrl, line));
        }
        Key::Enter if field.multiline && field.editable => return Some(edit.insert("\n")),
        // A field that cannot be edited uses these keys without a change.
        Key::Backspace | Key::Delete | Key::Enter => {}
        key => {
            if !move_caret(edit, field, key, ctrl, modifiers.shift) {
                return None;
            }
        }
    }
    Some(false)
}

/// The `inputType` and the `data` of the `beforeinput` and `input` events
/// of the edit that a key makes in a text field (UI Events, Input Events 2,
/// "inputType"), as Chromium fires them (measured): a character inserts
/// text, Backspace and Delete delete (a word with Ctrl), Enter in a text
/// area breaks the line. `None` for keys that edit nothing and for fields
/// that cannot be edited.
fn input_plan(
    field: FieldKind,
    key: &Key,
    modifiers: Modifiers,
) -> Option<(&'static str, Option<String>)> {
    if !field.editable {
        return None;
    }
    let ctrl = modifiers.ctrl || modifiers.meta;
    let line = mac_keys::deletes_line(modifiers);
    match key {
        Key::Character(c) if !ctrl => {
            let text = if field.number {
                number_characters(c)
            } else {
                c.clone()
            };
            (!text.is_empty()).then_some(("insertText", Some(text)))
        }
        Key::Backspace if line => Some(("deleteSoftLineBackward", None)),
        Key::Delete if line => Some(("deleteSoftLineForward", None)),
        Key::Backspace if ctrl => Some(("deleteWordBackward", None)),
        Key::Backspace => Some(("deleteContentBackward", None)),
        Key::Delete if ctrl => Some(("deleteWordForward", None)),
        Key::Delete => Some(("deleteContentForward", None)),
        Key::Enter if field.multiline => Some(("insertLineBreak", None)),
        _ => None,
    }
}

/// Backspace (`backspace` is true) or Delete: deletes the selection, else
/// the previous or next character (with Ctrl, word; with `line`, the text
/// up to the start or end of the line). Returns whether the text changed.
fn delete(edit: &mut TextEdit, field: FieldKind, backspace: bool, ctrl: bool, line: bool) -> bool {
    if line && edit.selection().is_empty() {
        if backspace {
            edit.home(true);
        } else {
            edit.end(true);
        }
    } else if ctrl && edit.selection().is_empty() {
        if backspace {
            field.word_left(edit, true);
        } else {
            field.word_right(edit, true);
        }
    }
    if backspace {
        edit.backspace()
    } else {
        edit.delete()
    }
}

/// Moves the caret for the arrows, Home and End: with Shift, the selection
/// grows; with Ctrl, the left and right arrows move by words and Home and
/// End go to the ends of the text. Up and down move by lines in a text
/// area and to the ends in a text field. Returns false for other keys.
fn move_caret(edit: &mut TextEdit, field: FieldKind, key: &Key, ctrl: bool, shift: bool) -> bool {
    match key {
        Key::ArrowLeft if ctrl => field.word_left(edit, shift),
        Key::ArrowLeft => edit.left(shift),
        Key::ArrowRight if ctrl => field.word_right(edit, shift),
        Key::ArrowRight => edit.right(shift),
        Key::Home if ctrl => edit.text_start(shift),
        Key::Home => edit.home(shift),
        Key::End if ctrl => edit.text_end(shift),
        Key::End => edit.end(shift),
        Key::ArrowUp if field.multiline => edit.line_up(shift),
        Key::ArrowUp => edit.text_start(shift),
        Key::ArrowDown if field.multiline => edit.line_down(shift),
        Key::ArrowDown => edit.text_end(shift),
        _ => return false,
    }
    true
}

/// True for interactive content other than links and form controls: a
/// click on it inside a label does not activate the label's control.
/// `details` (and so its summary), `embed`, `iframe`, media with controls
/// and images with `usemap` are interactive. Deviation: the specification
/// no longer lists `object` with `usemap`; Chromium (measured) still
/// treats it as interactive, and so does swb.
/// <https://html.spec.whatwg.org/multipage/dom.html#interactive-content>
fn is_interactive(e: &swb_dom::ElementData) -> bool {
    match &**e.local_name() {
        "details" | "embed" | "iframe" => true,
        "audio" | "video" => e.has_attr("controls"),
        "img" | "object" => e.has_attr("usemap"),
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FIELD: FieldKind = FieldKind {
        multiline: false,
        number: false,
        password: false,
        editable: true,
    };

    const CTRL: Modifiers = Modifiers {
        ctrl: true,
        ..Modifiers::NONE
    };

    #[test]
    fn password_word_steps_go_to_the_ends() {
        let mut edit = TextEdit::new();
        edit.insert("ab cd");
        let password = FieldKind {
            password: true,
            ..FIELD
        };
        assert_eq!(
            edit_key(&mut edit, password, &Key::Backspace, CTRL),
            Some(true)
        );
        assert_eq!(edit.text(), "");
        edit.insert("ab cd");
        edit_key(&mut edit, FIELD, &Key::Backspace, CTRL);
        assert_eq!(edit.text(), "ab ");
    }

    #[test]
    fn read_only_fields_move_but_do_not_change() {
        let mut edit = TextEdit::new();
        edit.insert("abc");
        let read_only = FieldKind {
            editable: false,
            ..FIELD
        };
        let typed = Key::Character("x".to_owned());
        assert_eq!(
            edit_key(&mut edit, read_only, &typed, Modifiers::NONE),
            Some(false)
        );
        assert_eq!(
            edit_key(&mut edit, read_only, &Key::Backspace, Modifiers::NONE),
            Some(false)
        );
        edit_key(&mut edit, read_only, &Key::Home, Modifiers::NONE);
        assert_eq!((edit.text(), edit.cursor()), ("abc", 0));
        assert_eq!(edit_key(&mut edit, FIELD, &Key::Tab, Modifiers::NONE), None);
        let number = FieldKind {
            number: true,
            ..FIELD
        };
        edit_key(
            &mut edit,
            number,
            &Key::Character("x".to_owned()),
            Modifiers::NONE,
        );
        assert_eq!(edit.text(), "abc");
    }
}
