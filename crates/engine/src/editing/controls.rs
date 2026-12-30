//! The commands of `document.execCommand` in text controls: the ones that
//! insert and delete text, undo and redo (the `execCommand` standard,
//! <https://w3c.github.io/editing/docs/execCommand/>).

use swb_dom::NodeId;
use swb_web::{EditKind, EditOutcome, EditUnit};

use crate::document::DocumentState;
use crate::forms::{ControlType, InputType};

impl DocumentState {
    /// The text control that an edit changes: the focused one (or, without
    /// focus, the one that a script selected in), unless a script put the
    /// selection somewhere else.
    pub(crate) fn edited_control(&mut self) -> Option<NodeId> {
        let selection = self.dom.selection();
        let owner = selection.and_then(|s| s.control);
        let focus = self.states.focus.filter(|&n| self.is_text_control(n));
        match (focus, owner) {
            (Some(focus), owner) if owner.is_some() || selection.is_none() => Some(focus),
            (None, Some(owner)) if self.is_text_control(owner) => {
                self.dom.is_connected(owner).then_some(owner)
            }
            _ => None,
        }
    }

    /// True if `node` is a text field or a text area.
    pub(crate) fn is_text_control(&self, node: NodeId) -> bool {
        self.dom
            .element(node)
            .and_then(ControlType::of)
            .is_some_and(ControlType::is_text)
    }

    fn is_editable_control(&mut self, node: NodeId) -> bool {
        // The state is there after this.
        self.script_selection_key(node, true);
        let Some(e) = self.dom.element(node) else {
            return false;
        };
        self.forms
            .value()
            .get(node)
            .is_some_and(|state| state.takes_typing(e))
    }

    /// `queryCommandEnabled` in the text control `node`.
    pub(crate) fn control_edit_enabled(&mut self, node: NodeId, kind: EditKind) -> bool {
        if !self.is_editable_control(node) {
            return false;
        }
        let Some(state) = self.forms.value().get(node) else {
            return false;
        };
        match kind {
            EditKind::Undo => state.edit.can_undo(),
            EditKind::Redo => state.edit.can_redo(),
            EditKind::Cut => !state.edit.selection().is_empty(),
            _ => is_text_edit(kind),
        }
    }

    /// Selects the whole value of the text control that has the focus. False
    /// without one.
    pub(crate) fn select_all_in_control(&mut self) -> bool {
        let Some(node) = self.edited_control() else {
            return false;
        };
        if let Some(state) = self.forms.value_mut().get_mut(node) {
            state.edit.select_all();
            self.controls_changed();
        }
        true
    }

    /// `unselect`: removes the selection; in a text control the caret goes to
    /// the start of the value (measured).
    pub(crate) fn unselect(&mut self) {
        if let Some(node) = self.edited_control() {
            if let Some(state) = self.forms.value_mut().get_mut(node) {
                state.edit.text_start(false);
                self.controls_changed();
            }
            return;
        }
        self.set_selection(None);
    }

    /// Runs an edit in the text control `node`.
    pub(crate) fn edit_control(
        &mut self,
        node: NodeId,
        kind: EditKind,
        value: &str,
    ) -> EditOutcome {
        if !is_text_edit(kind) || !self.is_editable_control(node) {
            return EditOutcome::default();
        }
        let value = if kind == EditKind::InsertHtml {
            let textarea = self
                .forms
                .value_mut()
                .get_mut(node)
                .is_some_and(|state| state.ty == ControlType::TextArea);
            self.plain_text(value, textarea)
        } else {
            value.to_owned()
        };
        self.note_user_edit(node);
        let Some(state) = self.forms.value_mut().get_mut(node) else {
            return EditOutcome::default();
        };
        let edit = &mut state.edit;
        let multiline = state.ty == ControlType::TextArea;
        let number = state.ty == ControlType::Input(InputType::Number);
        let changed = match kind {
            EditKind::Undo => edit.undo(),
            EditKind::Redo => edit.redo(),
            EditKind::Cut => edit.delete_selection(),
            EditKind::InsertParagraph | EditKind::InsertLineBreak => multiline && edit.insert("\n"),
            EditKind::Delete { unit, forward } => {
                if edit.selection().is_empty() {
                    match (unit, forward) {
                        (EditUnit::Character, _) => {}
                        (EditUnit::Word, false) => edit.word_left(true),
                        (EditUnit::Word, true) => edit.word_right(true),
                        (EditUnit::Line, false) => edit.home(true),
                        (EditUnit::Line, true) => edit.end(true),
                    }
                }
                if forward {
                    edit.delete()
                } else {
                    edit.backspace()
                }
            }
            _ if number => edit.insert(&crate::forms::number_characters(&value)),
            _ => edit.insert(&value),
        };
        if changed {
            state.dirty = true;
            state.user_edited = true;
            self.forms.value_mut().reveal_focus = true;
            self.controls_changed();
        }
        EditOutcome {
            // Undo and redo without a step answer false (measured).
            handled: changed || !matches!(kind, EditKind::Undo | EditKind::Redo),
            changed,
            text: (kind == EditKind::InsertHtml).then_some(value),
        }
    }

    /// The text of markup. A `textarea` leaves out the text of `script`,
    /// `style`, `title` and `noscript`; an `input` keeps it. Both leave out a
    /// `template` (measured in Chromium 148, `tools/probes/editing-html.json`).
    fn plain_text(&mut self, markup: &str, textarea: bool) -> String {
        let Some(context) = self.dom.body() else {
            return String::new();
        };
        let Ok(fragment) = swb_dom::parse_fragment(&mut self.dom, context, markup) else {
            return String::new();
        };
        let hidden = |dom: &swb_dom::Document, text: NodeId| {
            textarea
                && dom.ancestors(text).take_while(|&n| n != fragment).any(|n| {
                    dom.element(n).is_some_and(|e| {
                        matches!(&**e.local_name(), "script" | "style" | "title" | "noscript")
                    })
                })
        };
        let text = self
            .dom
            .descendants(fragment)
            .filter(|&n| !hidden(&self.dom, n))
            .filter_map(|n| self.dom.node(n).as_text())
            .collect();
        self.recycle_parsed(Some(fragment));
        text
    }
}

/// True for the edits that act in a text control.
fn is_text_edit(kind: EditKind) -> bool {
    matches!(
        kind,
        EditKind::InsertText
            | EditKind::InsertHtml
            | EditKind::Paste
            | EditKind::Cut
            | EditKind::InsertParagraph
            | EditKind::InsertLineBreak
            | EditKind::Delete { .. }
            | EditKind::Undo
            | EditKind::Redo
    )
}
