//! Editable content in a page (ADR 0073): the keys of the user in an editing
//! host.
//!
//! With scripts an edit is a task of the runtime
//! (`swb_web::ScriptRuntime::user_edit`), which fires `beforeinput` and
//! `input` around the engine's edit; without scripts the page edits directly.

use swb_dom::NodeId;
use swb_web::{EditKind, EditUnit, UserEdit};

use super::Page;
use crate::input::{Key, Modifiers};

/// The action of a key in editable content (the keys of Linux): the edit and
/// its text. `None`: the key is not for the editor (Tab, Escape, the arrows,
/// the pages).
fn action(key: &Key, modifiers: Modifiers) -> Option<(EditKind, String)> {
    let Modifiers {
        shift,
        alt,
        ctrl,
        meta,
    } = modifiers;
    if alt || meta {
        return None;
    }
    let edit = |kind| Some((kind, String::new()));
    let delete = |forward| {
        let unit = if ctrl {
            EditUnit::Word
        } else {
            EditUnit::Character
        };
        edit(EditKind::Delete { unit, forward })
    };
    match key {
        Key::Character(c) if !ctrl => Some((EditKind::InsertText, c.clone())),
        Key::Character(c) => match (c.to_ascii_lowercase().as_str(), shift) {
            ("z", false) => edit(EditKind::Undo),
            ("z", true) | ("y", false) => edit(EditKind::Redo),
            ("b", false) => edit(EditKind::Bold),
            ("i", false) => edit(EditKind::Italic),
            ("u", false) => edit(EditKind::Underline),
            _ => None,
        },
        Key::Enter if ctrl => None,
        Key::Enter if shift => edit(EditKind::InsertLineBreak),
        Key::Enter => edit(EditKind::InsertParagraph),
        Key::Backspace => delete(false),
        Key::Delete => delete(true),
        _ => None,
    }
}

impl Page {
    /// The editing host whose content the keyboard edits: it contains the
    /// selection and has the focus (or the focused element is in it, or the
    /// document is in design mode).
    pub(super) fn focused_host(&self) -> Option<NodeId> {
        let doc = self.doc.as_deref()?;
        let host = doc.selected_host()?.node;
        let focused = match doc.states.focus {
            Some(focus) if focus == host => true,
            Some(focus) => {
                self.control_type(focus).is_none()
                    && doc.dom.editing_host(focus).is_some_and(|h| h.node == host)
            }
            None => doc.dom.design_mode() && doc.dom.body() == Some(host),
        };
        focused.then_some(host)
    }

    /// Handles a key in editable content. `None` if the focus is not there or
    /// the editor does not use the key.
    pub(super) fn host_key(&mut self, key: &Key, modifiers: Modifiers) -> Option<bool> {
        self.focused_host()?;
        let (kind, text) = action(key, modifiers)?;
        Some(self.user_edit(&UserEdit::new(kind, &text)))
    }

    /// Makes an edit of the user in the editing host or the text control that
    /// has the selection, with its events. Returns false if nothing there is
    /// editable.
    pub(super) fn user_edit(&mut self, edit: &UserEdit) -> bool {
        if self.script_input() {
            let made = self.run_task(|s| s.user_edit(edit));
            return matches!(made, Some(Ok(true)));
        }
        self.edit_directly(|doc| {
            let plain = doc.selected_host().is_none_or(|host| host.plain);
            let kind = match edit.kind {
                EditKind::InsertParagraph if plain => EditKind::InsertLineBreak,
                kind => kind,
            };
            doc.edit(kind, &edit.text).handled
        })
    }

    /// Runs an edit of the engine outside a task of the scripts.
    fn edit_directly(
        &mut self,
        edit: impl FnOnce(&mut crate::document::DocumentState) -> bool,
    ) -> bool {
        let handled = self.parts().is_some_and(|(doc, fonts)| {
            doc.update_layout(fonts);
            edit(doc)
        });
        // The frames and the loads of what the edit inserted.
        self.change_dom(|_| {});
        self.reveal_caret();
        handled
    }

    /// Scrolls the caret of editable content into view, if an edit or a
    /// movement asked for it.
    pub(super) fn reveal_caret(&mut self) {
        let asked = self
            .doc
            .as_deref_mut()
            .is_some_and(|doc| std::mem::take(&mut doc.script_requests.reveal_caret));
        if asked {
            self.reveal_requested_caret();
        }
    }

    /// Scrolls the caret of editable content into view.
    pub(super) fn reveal_requested_caret(&mut self) {
        if let Some((doc, fonts)) = self.parts()
            && doc.reveal_caret(fonts)
        {
            self.update_hover(false);
            self.note_scroll(None);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const NONE: Modifiers = Modifiers::NONE;

    #[test]
    fn the_keys_of_linux() {
        let ctrl = Modifiers { ctrl: true, ..NONE };
        let shift = Modifiers {
            shift: true,
            ..NONE
        };
        let alt = Modifiers { alt: true, ..NONE };
        let z = Key::Character("z".to_owned());
        let edit = |kind| Some((kind, String::new()));
        assert_eq!(action(&z, ctrl), edit(EditKind::Undo));
        assert_eq!(
            action(
                &z,
                Modifiers {
                    shift: true,
                    ..ctrl
                }
            ),
            edit(EditKind::Redo)
        );
        assert_eq!(
            action(&Key::Character("y".to_owned()), ctrl),
            edit(EditKind::Redo)
        );
        let a = Key::Character("a".to_owned());
        assert_eq!(
            action(&a, shift),
            Some((EditKind::InsertText, "a".to_owned()))
        );
        assert_eq!(action(&a, ctrl), None);
        assert_eq!(action(&a, alt), None);
        let word = EditKind::Delete {
            unit: EditUnit::Word,
            forward: false,
        };
        assert_eq!(action(&Key::Backspace, ctrl), edit(word));
        assert_eq!(action(&Key::Enter, shift), edit(EditKind::InsertLineBreak));
        assert_eq!(action(&Key::Tab, NONE), None);
        assert_eq!(action(&Key::ArrowLeft, NONE), None);
    }
}
