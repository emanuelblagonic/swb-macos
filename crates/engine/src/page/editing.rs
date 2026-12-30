//! Editable content in a page (ADR 0073): the keys, the clipboard and the
//! compositions of the user in an editing host.
//!
//! With scripts an edit is a task of the runtime
//! (`swb_web::ScriptRuntime::user_edit`), which fires `beforeinput` and
//! `input` around the engine's edit; without scripts the page edits directly.

use swb_dom::{Boundary, NodeId};
use swb_layout::Point;
use swb_web::{
    ClipboardAction, CompositionStep, EditKind, EditUnit, SelectionStep, TransferItems, UserEdit,
};

use super::{Page, mac_keys};
use crate::forms::{ControlType, InputType};
use crate::input::{Key, Modifiers};
use crate::selection::Selection;

/// What a key does in editable content.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Action {
    Edit(EditKind, String),
    Move {
        extend: bool,
        forward: bool,
        step: SelectionStep,
    },
}

/// The action of a key in editable content; `mac`: the keys of macOS (Option
/// and Command) beside those of Linux. `None`: the key is not for the editor
/// (Tab, Escape, the pages).
fn action(key: &Key, modifiers: Modifiers, mac: bool) -> Option<Action> {
    let Modifiers {
        shift,
        alt,
        ctrl,
        meta,
    } = modifiers;
    if !mac && (alt || meta) {
        return None;
    }
    let command = ctrl || meta;
    let option = alt && !command;
    let line = meta && !ctrl && !alt;
    if alt && !option {
        return None;
    }
    let edit = |kind| Some(Action::Edit(kind, String::new()));
    let step = |forward, step| {
        Some(Action::Move {
            extend: shift,
            forward,
            step,
        })
    };
    let delete = |forward| {
        let unit = if line {
            EditUnit::Line
        } else if ctrl || option {
            EditUnit::Word
        } else {
            EditUnit::Character
        };
        edit(EditKind::Delete { unit, forward })
    };
    match key {
        Key::Character(c) if !command => Some(Action::Edit(EditKind::InsertText, c.clone())),
        Key::Character(c) => match (c.to_ascii_lowercase().as_str(), shift) {
            ("z", false) => edit(EditKind::Undo),
            ("z", true) => edit(EditKind::Redo),
            ("y", false) if ctrl => edit(EditKind::Redo),
            ("b", false) => edit(EditKind::Bold),
            ("i", false) => edit(EditKind::Italic),
            ("u", false) => edit(EditKind::Underline),
            _ => None,
        },
        Key::Enter if command => None,
        Key::Enter if shift => edit(EditKind::InsertLineBreak),
        Key::Enter => edit(EditKind::InsertParagraph),
        Key::Backspace => delete(false),
        Key::Delete => delete(true),
        Key::ArrowLeft | Key::ArrowRight => {
            let by = if line {
                SelectionStep::LineBoundary
            } else if ctrl || option {
                SelectionStep::Word
            } else {
                SelectionStep::Character
            };
            step(key == &Key::ArrowRight, by)
        }
        Key::ArrowUp | Key::ArrowDown => {
            let by = if line {
                SelectionStep::DocumentBoundary
            } else if option {
                SelectionStep::ParagraphBoundary
            } else if ctrl {
                SelectionStep::Paragraph
            } else {
                SelectionStep::Line
            };
            step(key == &Key::ArrowDown, by)
        }
        Key::Home | Key::End => {
            let by = if command {
                SelectionStep::DocumentBoundary
            } else {
                SelectionStep::LineBoundary
            };
            step(key == &Key::End, by)
        }
        _ => None,
    }
}

/// What a copy or a cut puts on the clipboard, and what a paste reads.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ClipboardContents {
    /// The text (`text/plain`).
    pub text: String,
    /// The markup (`text/html`), if there is any.
    pub html: Option<String>,
}

/// The clipboard of the system (the window's), or a test's. The page reads
/// it for a paste and writes it for a copy, a cut and `execCommand("copy")`.
pub trait SystemClipboard {
    /// What the clipboard has now.
    fn read(&mut self) -> ClipboardContents;
    /// Replaces what the clipboard has.
    fn write(&mut self, contents: &ClipboardContents);
}

/// A clipboard in memory: the page has one until the window gives it the
/// system's, so that headless runs and tests never touch the system's.
#[derive(Debug, Default)]
pub(crate) struct MemoryClipboard(ClipboardContents);

impl SystemClipboard for MemoryClipboard {
    fn read(&mut self) -> ClipboardContents {
        self.0.clone()
    }

    fn write(&mut self, contents: &ClipboardContents) {
        self.0.clone_from(contents);
    }
}

/// The gesture of a shortcut for the clipboard.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Gesture {
    Copy,
    Cut,
    Paste,
}

/// The gesture that a key asks for: Ctrl+C and Ctrl+Insert copy, Ctrl+X and
/// Shift+Delete cut, Ctrl+V and Shift+Insert paste; `mac`: the same with
/// Command (macOS).
fn gesture_of(key: &Key, modifiers: Modifiers, mac: bool) -> Option<Gesture> {
    let Modifiers {
        shift,
        alt,
        ctrl,
        meta,
    } = modifiers;
    if alt || meta && (!mac || ctrl) {
        return None;
    }
    let command = ctrl || meta;
    match key {
        Key::Character(c) if command && !shift => match c.to_ascii_lowercase().as_str() {
            "c" => Some(Gesture::Copy),
            "x" => Some(Gesture::Cut),
            "v" => Some(Gesture::Paste),
            _ => None,
        },
        Key::Insert if ctrl && !shift => Some(Gesture::Copy),
        Key::Insert if shift && !command => Some(Gesture::Paste),
        Key::Delete if shift && !command => Some(Gesture::Cut),
        _ => None,
    }
}

/// A composition of an input method that runs in a document.
#[derive(Clone, Debug)]
pub(super) struct Composition {
    place: CompositionPlace,
    /// The text of the last update.
    text: String,
}

/// Where a composition runs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum CompositionPlace {
    /// A text control.
    Control(NodeId),
    /// Editable content with this host.
    Host(NodeId),
}

impl Composition {
    /// The control or the host.
    pub(super) fn node(&self) -> NodeId {
        match self.place {
            CompositionPlace::Control(node) | CompositionPlace::Host(node) => node,
        }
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

    /// A shortcut of the clipboard (the page has a clipboard): the gesture
    /// runs. `None` if the key is not one, or the page has no clipboard.
    pub(super) fn clipboard_key(&mut self, key: &Key, modifiers: Modifiers) -> Option<bool> {
        let gesture = gesture_of(key, modifiers, mac_keys::ON)?;
        Some(match gesture {
            Gesture::Copy => {
                let contents = self.copy_selection();
                self.write_clipboard(&contents);
                true
            }
            Gesture::Cut => {
                // The events come where nothing can be cut too (measured).
                let contents = self.cut_selection();
                self.write_clipboard(&contents);
                true
            }
            Gesture::Paste => {
                let contents = self.system_clipboard.read();
                self.paste(&contents.text, contents.html.as_deref())
            }
        })
    }

    /// Puts `contents` on the clipboard of the page, if it has one and they
    /// have something.
    fn write_clipboard(&mut self, contents: &ClipboardContents) {
        if contents.text.is_empty() && contents.html.is_none() {
            return;
        }
        self.system_clipboard.write(contents);
    }

    /// What a script put on the clipboard (`execCommand("copy")`).
    pub(super) fn script_wrote_clipboard(&mut self, text: String, html: Option<String>) {
        self.write_clipboard(&ClipboardContents { text, html });
    }

    /// Gives the page the clipboard that its shortcuts (Ctrl+C, Ctrl+X,
    /// Ctrl+V and the others of [`gesture_of`]) and `execCommand("copy")`
    /// use. The window gives it the system's.
    pub fn set_clipboard(&mut self, clipboard: Box<dyn SystemClipboard>) {
        self.system_clipboard = clipboard;
    }

    /// What the clipboard of the page has now.
    pub fn clipboard_contents(&mut self) -> ClipboardContents {
        self.system_clipboard.read()
    }

    /// Replaces what the clipboard of the page has (a test or a tool puts
    /// the data that a paste reads).
    pub fn set_clipboard_contents(&mut self, contents: &ClipboardContents) {
        self.system_clipboard.write(contents);
    }

    /// Handles a key in editable content. `None` if the focus is not there or
    /// the editor does not use the key.
    pub(super) fn host_key(&mut self, key: &Key, modifiers: Modifiers) -> Option<bool> {
        self.focused_host()?;
        match action(key, modifiers, mac_keys::ON)? {
            Action::Edit(kind, text) => Some(self.user_edit(&UserEdit::new(kind, &text))),
            Action::Move {
                extend,
                forward,
                step,
            } => {
                if !self.move_selection(extend, forward, step)
                    && step == SelectionStep::ParagraphBoundary
                {
                    // At the end of a paragraph the key goes on to the next.
                    self.move_selection(extend, forward, SelectionStep::Character);
                    self.move_selection(extend, forward, step);
                }
                Some(true)
            }
        }
    }

    fn move_selection(&mut self, extend: bool, forward: bool, step: SelectionStep) -> bool {
        let moved = self.parts().is_some_and(|(doc, fonts)| {
            doc.update_layout(fonts);
            doc.step_selection(extend, forward, step)
        });
        self.reveal_caret();
        self.report_selection_change();
        moved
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
            let (kind, value) = match (&edit.html, edit.kind) {
                (Some(html), EditKind::Paste) if !plain => (EditKind::PasteHtml, html),
                (_, EditKind::InsertParagraph) if plain => (EditKind::InsertLineBreak, &edit.text),
                (_, kind) => (kind, &edit.text),
            };
            doc.edit(kind, value).handled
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

    // ----- Clipboard -----

    /// The copy gesture: the contents for the clipboard, empty if there is
    /// nothing. With scripts, `copy` goes first; the data of a listener that
    /// cancels it replaces the selection.
    pub fn copy_selection(&mut self) -> ClipboardContents {
        self.in_focused_document(|p| {
            if let Some(replaced) = p.fire_clipboard(ClipboardAction::Copy, Vec::new()) {
                return replaced;
            }
            p.selection_contents()
        })
    }

    /// The text and the markup of the selection (the text of a control).
    fn selection_contents(&mut self) -> ClipboardContents {
        let Some((doc, fonts)) = self.parts() else {
            return ClipboardContents::default();
        };
        let text = doc.selected_text(fonts);
        let html = if text.is_empty() {
            None
        } else {
            doc.selection_markup()
        };
        ClipboardContents { text, html }
    }

    /// The cut of an editing host: its contents, then the deletion.
    pub(super) fn cut_in_host(&mut self) -> ClipboardContents {
        let contents = self.selection_contents();
        if !contents.text.is_empty() {
            self.user_edit(&UserEdit::new(EditKind::Cut, ""));
        }
        contents
    }

    /// Fires the event of a clipboard gesture. `Some` if a listener canceled
    /// it: the data that it left.
    pub(super) fn fire_clipboard(
        &mut self,
        action: ClipboardAction,
        items: TransferItems,
    ) -> Option<ClipboardContents> {
        if !self.script_input() {
            return None;
        }
        let (goes_on, items) = self.run_task(|s| s.user_clipboard(action, items))?.ok()?;
        if goes_on {
            return None;
        }
        let find = |name: &str| {
            items
                .iter()
                .find(|(ty, _)| ty == name)
                .map(|(_, value)| value.clone())
        };
        Some(ClipboardContents {
            text: find("text/plain").unwrap_or_default(),
            html: find("text/html"),
        })
    }

    /// The paste gesture: `text` and, if the clipboard has it, `html` go into
    /// the focused text control or editing host. With scripts, `paste` goes
    /// first, also where nothing is editable. Returns true if the page used
    /// the gesture.
    pub fn paste(&mut self, text: &str, html: Option<&str>) -> bool {
        self.in_focused_document(|p| {
            // The data has the types that the clipboard has.
            let mut items = Vec::new();
            if !text.is_empty() {
                items.push(("text/plain".to_owned(), text.to_owned()));
            }
            items.extend(html.map(|h| ("text/html".to_owned(), h.to_owned())));
            if p.fire_clipboard(ClipboardAction::Paste, items).is_some() {
                return true;
            }
            if p.focused_host().is_none() {
                return p.insert_text_as(text, "insertFromPaste");
            }
            p.user_edit(&UserEdit {
                kind: EditKind::Paste,
                text: text.to_owned(),
                html: html.map(str::to_owned),
            })
        })
    }

    // ----- Compositions -----

    /// A step of a composition of the input method or of a dead key: the text
    /// that is being composed changes, or the composition ends. Editable
    /// content gets the text while it is composed; a text control shows it with
    /// an underline and gets it at the end. Returns false if nothing editable
    /// has the focus.
    pub fn compose(&mut self, step: &CompositionStep) -> bool {
        self.in_focused_document(|p| p.compose_in_document(step))
    }

    /// Ends the composition as when the focus leaves: the composed text stays
    /// (ADR 0073 section 12). Does nothing without a composition.
    pub fn finish_composition(&mut self) {
        self.in_focused_document(Page::finish_in_document);
    }

    /// True while the composition of the last [`CompositionStep::Update`] runs:
    /// false when a script moved the focus or made the control read-only.
    pub fn is_composing(&mut self) -> bool {
        self.in_focused_document(|p| {
            let place = p.input.composition.as_ref().map(|c| c.place);
            place.is_some() && place == p.composition_place()
        })
    }

    /// Where a composition goes now.
    fn composition_place(&self) -> Option<CompositionPlace> {
        match self.focused_host() {
            Some(host) => Some(CompositionPlace::Host(host)),
            None => self.editable_focus().map(CompositionPlace::Control),
        }
    }

    fn compose_in_document(&mut self, step: &CompositionStep) -> bool {
        let place = self.composition_place();
        let running = self.input.composition.as_ref().map(|c| c.place);
        if running.is_some() && running != place {
            self.finish_in_document();
        }
        if let CompositionStep::Finish(_) = step {
            self.finish_in_document();
            return place.is_some();
        }
        let Some(place) = place else {
            return false;
        };
        self.input.composition = match step {
            CompositionStep::Update(text) => Some(Composition {
                place,
                text: text.clone(),
            }),
            _ => None,
        };
        match place {
            CompositionPlace::Control(node) => match step {
                CompositionStep::Update(text) => self.show_composed(node, text),
                CompositionStep::Commit(text) => {
                    self.show_composed(node, "");
                    self.insert_text_as(text, "insertText")
                }
                _ => self.show_composed(node, ""),
            },
            CompositionPlace::Host(_) => self.compose_in_host(step),
        }
    }

    fn compose_in_host(&mut self, step: &CompositionStep) -> bool {
        if self.script_input() {
            let made = self.run_task(|s| s.user_composition(step));
            return matches!(made, Some(Ok(true)));
        }
        let (text, ends) = match step {
            CompositionStep::Update(text) => (text.as_str(), false),
            CompositionStep::Commit(text) => (text.as_str(), true),
            CompositionStep::Cancel => ("", true),
            CompositionStep::Finish(_) => {
                if let Some(doc) = self.doc.as_deref_mut() {
                    doc.note_composed_text(false);
                }
                return true;
            }
        };
        self.edit_directly(|doc| {
            doc.select_composed_text();
            let outcome = doc.edit(EditKind::Compose, text);
            doc.note_composed_text(!ends);
            outcome.handled
        })
    }

    /// [`Page::finish_composition`] in the current document, also after the
    /// focus moved. The text of a control that can still be edited goes in like
    /// typed text; else a script moved the focus or made the control read-only,
    /// and the text goes in without `beforeinput` and `input` (Chromium fired them
    /// during the composition).
    pub(super) fn finish_in_document(&mut self) {
        let Some(composition) = self.input.composition.take() else {
            return;
        };
        let place = self.composition_place();
        match composition.place {
            CompositionPlace::Host(_) => {
                self.compose_in_host(&CompositionStep::Finish(composition.text));
            }
            CompositionPlace::Control(node) if place == Some(composition.place) => {
                if let Some(text) = self.take_composed(node) {
                    self.insert_text_as(&text, "insertText");
                }
            }
            CompositionPlace::Control(node) => {
                let kept = self.doc.as_deref_mut().map(|d| d.keep_composed_text(node));
                if kept == Some(true) {
                    self.control_changed();
                }
            }
        }
    }

    /// True if a password field has the focus and can be edited: the window
    /// then allows no input method that shows the text.
    pub fn is_password_focused(&mut self) -> bool {
        self.in_focused_document(|p| {
            let node = p.editable_focus();
            node.and_then(|n| p.control_type(n)) == Some(ControlType::Input(InputType::Password))
        })
    }

    /// The place of the caret in the viewport, for the window of an input
    /// method: in the focused text control or in editable content.
    pub fn caret_area(&mut self) -> Option<swb_layout::Rect> {
        let frame = self.focused_frame_id();
        let rect = self.in_focused_document(|p| {
            let host = p.focused_host();
            let (doc, fonts) = p.parts()?;
            doc.update_layout(fonts);
            match host {
                Some(host) => doc.host_caret(host),
                None => doc.control_caret(),
            }
        })?;
        Some(rect.translate(self.frame_origin(frame)?))
    }

    // ----- Pointer -----

    /// The caret for a press at `point` (viewport coordinates): in an editing
    /// host the nearest line of the host, else `found`.
    pub(super) fn caret_for_press(
        &mut self,
        point: Point,
        found: Option<Boundary>,
    ) -> Option<Boundary> {
        let hit = self.hit_doc(point.x, point.y).map(|h| h.node);
        let (doc, fonts) = self.parts()?;
        let host = hit.and_then(|n| Some((n, doc.dom.editing_host(n)?.node)));
        let Some((hit, host)) = host else {
            return found;
        };
        doc.update_layout(fonts);
        let at = Point::new(point.x + doc.scroll.x, point.y + doc.scroll.y);
        doc.caret_in_host(host, at, hit, found).or(found)
    }

    /// The end of a drag from `anchor` at `focus`: a drag that starts in an
    /// editing host stays in it.
    pub(super) fn drag_focus(&self, anchor: Boundary, focus: Boundary) -> Boundary {
        let Some(doc) = self.doc.as_deref() else {
            return focus;
        };
        let host_of = |b: Boundary| doc.dom.editing_host(b.node).map(|h| h.node);
        let Some(host) = host_of(anchor) else {
            return focus;
        };
        if host_of(focus) == Some(host) {
            return focus;
        }
        match doc.select_all_edited() {
            Some(Selection { anchor: start, .. })
                if doc.dom.compare_boundaries(focus, anchor).is_lt() =>
            {
                start
            }
            Some(Selection { focus: end, .. }) => end,
            None => anchor,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const NONE: Modifiers = Modifiers::NONE;

    fn step(key: &Key, modifiers: Modifiers) -> Option<(bool, bool, SelectionStep)> {
        match action(key, modifiers, false) {
            Some(Action::Move {
                extend,
                forward,
                step,
            }) => Some((extend, forward, step)),
            _ => None,
        }
    }

    #[test]
    fn the_caret_keys_of_linux() {
        let ctrl = Modifiers { ctrl: true, ..NONE };
        let shift = Modifiers {
            shift: true,
            ..NONE
        };
        let alt = Modifiers { alt: true, ..NONE };
        let left = Key::ArrowLeft;
        let by = |extend, forward, step| Some((extend, forward, step));
        assert_eq!(
            step(&left, NONE),
            by(false, false, SelectionStep::Character)
        );
        assert_eq!(
            step(&left, shift),
            by(true, false, SelectionStep::Character)
        );
        assert_eq!(step(&left, ctrl), by(false, false, SelectionStep::Word));
        assert_eq!(step(&left, alt), None);
        assert_eq!(
            step(&Key::ArrowDown, NONE),
            by(false, true, SelectionStep::Line)
        );
        assert_eq!(
            step(&Key::ArrowUp, ctrl),
            by(false, false, SelectionStep::Paragraph)
        );
        assert_eq!(
            step(&Key::End, NONE),
            by(false, true, SelectionStep::LineBoundary)
        );
        assert_eq!(
            step(
                &Key::Home,
                Modifiers {
                    ctrl: true,
                    ..shift
                }
            ),
            by(true, false, SelectionStep::DocumentBoundary)
        );
    }

    #[test]
    fn the_shortcuts_of_the_clipboard() {
        let ctrl = Modifiers { ctrl: true, ..NONE };
        let shift = Modifiers {
            shift: true,
            ..NONE
        };
        let key = |c: &str| Key::Character(c.to_owned());
        assert_eq!(gesture_of(&key("c"), ctrl, false), Some(Gesture::Copy));
        assert_eq!(gesture_of(&key("X"), ctrl, false), Some(Gesture::Cut));
        assert_eq!(gesture_of(&key("v"), ctrl, false), Some(Gesture::Paste));
        assert_eq!(gesture_of(&Key::Insert, ctrl, false), Some(Gesture::Copy));
        assert_eq!(gesture_of(&Key::Insert, shift, false), Some(Gesture::Paste));
        assert_eq!(gesture_of(&Key::Delete, shift, false), Some(Gesture::Cut));
        assert_eq!(gesture_of(&key("c"), NONE, false), None);
        assert_eq!(
            gesture_of(&key("c"), Modifiers { alt: true, ..ctrl }, false),
            None
        );
        assert_eq!(
            gesture_of(
                &key("v"),
                Modifiers {
                    shift: true,
                    ..ctrl
                },
                false
            ),
            None
        );
        assert_eq!(gesture_of(&Key::Delete, NONE, false), None);
    }

    #[test]
    fn edits_of_keys() {
        let ctrl = Modifiers { ctrl: true, ..NONE };
        let z = Key::Character("z".to_owned());
        let edit = |kind| Some(Action::Edit(kind, String::new()));
        assert_eq!(action(&z, ctrl, false), edit(EditKind::Undo));
        assert_eq!(
            action(
                &z,
                Modifiers {
                    shift: true,
                    ..ctrl
                },
                false
            ),
            edit(EditKind::Redo)
        );
        let word = EditKind::Delete {
            unit: EditUnit::Word,
            forward: false,
        };
        assert_eq!(action(&Key::Backspace, ctrl, false), edit(word));
        assert_eq!(action(&Key::Tab, NONE, false), None);
        assert_eq!(action(&Key::Character("a".to_owned()), ctrl, false), None);
    }

    #[test]
    fn the_keys_of_macos() {
        let alt = Modifiers { alt: true, ..NONE };
        let meta = Modifiers { meta: true, ..NONE };
        let ctrl = Modifiers { ctrl: true, ..NONE };
        let moves = |key: &Key, modifiers, step| {
            let forward = matches!(key, Key::ArrowRight | Key::ArrowDown | Key::End);
            let made = Action::Move {
                extend: false,
                forward,
                step,
            };
            assert_eq!(action(key, modifiers, true), Some(made), "{key:?}");
        };
        moves(&Key::ArrowLeft, NONE, SelectionStep::Character);
        moves(&Key::ArrowLeft, alt, SelectionStep::Word);
        moves(&Key::ArrowRight, meta, SelectionStep::LineBoundary);
        moves(&Key::ArrowDown, meta, SelectionStep::DocumentBoundary);
        moves(&Key::ArrowDown, alt, SelectionStep::ParagraphBoundary);
        moves(&Key::End, NONE, SelectionStep::LineBoundary);
        let edit = |kind| Some(Action::Edit(kind, String::new()));
        let key = |c: &str| Key::Character(c.to_owned());
        assert_eq!(action(&key("z"), meta, true), edit(EditKind::Undo));
        // Option writes characters (`@` on many layouts).
        let typed = Action::Edit(EditKind::InsertText, "@".to_owned());
        assert_eq!(action(&key("@"), alt, true), Some(typed));
        let line = EditKind::Delete {
            unit: EditUnit::Line,
            forward: false,
        };
        assert_eq!(action(&Key::Backspace, meta, true), edit(line));
        assert_eq!(action(&Key::Tab, NONE, true), None);
        assert_eq!(action(&key("k"), meta, true), None);
        assert_eq!(gesture_of(&key("c"), meta, true), Some(Gesture::Copy));
        assert_eq!(gesture_of(&key("x"), meta, true), Some(Gesture::Cut));
        assert_eq!(gesture_of(&key("v"), meta, true), Some(Gesture::Paste));
        assert_eq!(gesture_of(&key("v"), ctrl, true), Some(Gesture::Paste));
        assert_eq!(gesture_of(&key("c"), meta, false), None);
        assert_eq!(gesture_of(&key("c"), alt, true), None);
    }

    #[test]
    fn the_memory_clipboard_keeps_what_it_got() {
        let mut clipboard = MemoryClipboard::default();
        assert_eq!(clipboard.read(), ClipboardContents::default());
        let contents = ClipboardContents {
            text: "a".to_owned(),
            html: Some("<b>a</b>".to_owned()),
        };
        clipboard.write(&contents);
        assert_eq!(clipboard.read(), contents);
    }
}
