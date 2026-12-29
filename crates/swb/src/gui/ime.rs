//! Input methods in the window (ADR 0073 sections 12 and 13): winit's `Ime` events
//! (`Preedit`, `Commit`, `Enabled`, `Disabled`) become the steps of a
//! composition in the page ([`swb_engine::Page::compose`]) or in the address
//! field, and the window tells the input method where the caret is.
//!
//! The window allows input methods only while the focus is in editable
//! content, in a text control of the page or in the address field, and not in
//! a password field (the window of the input method would show the text).
//! Typing without an input method does not depend on this: winit gives the
//! keys their text then, and the keyboard handler inserts it.

use swb_engine::CompositionStep;
use winit::dpi::{PhysicalPosition, PhysicalSize};
use winit::event::Ime;

use super::App;

/// The text that the input method composes in the page.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Composition {
    None,
    /// The page shows it.
    Shown,
    /// It ended; the result can follow. winit sends an empty text before the
    /// end of each composition, with or without a result: the end of the
    /// batch of events finds out which.
    Ending,
}

impl App {
    /// A winit event of the input method.
    pub(super) fn ime_event(&mut self, ime: Ime) {
        match ime {
            Ime::Preedit(text, _) => self.show_composed(&text),
            Ime::Commit(text) => self.insert_composed(&text),
            Ime::Enabled => {}
            Ime::Disabled => self.finish_composition(),
        }
    }

    /// Text from an input method: it goes to the focused field or content.
    fn insert_composed(&mut self, text: &str) {
        if text.chars().any(char::is_control) {
            return;
        }
        if self.toolbar.focused {
            self.toolbar.address.insert(text);
        } else if self.page.has_editable_focus() {
            self.composition = Composition::None;
            self.page.compose(&CompositionStep::Commit(text.to_owned()));
        }
    }

    /// The text that the input method composes: the focused content or
    /// control shows it. The address field shows none (a departure: it gets
    /// the result).
    fn show_composed(&mut self, text: &str) {
        if self.toolbar.focused || !self.page.has_editable_focus() {
            return;
        }
        if !text.is_empty() {
            self.composition = Composition::Shown;
            self.page.compose(&CompositionStep::Update(text.to_owned()));
        } else if self.composition == Composition::Shown {
            self.composition = Composition::Ending;
        }
    }

    /// Ends the composition because the user pressed the mouse or the input
    /// method went off: the composed text stays where it is, and the input
    /// method starts again.
    pub(super) fn finish_composition(&mut self) {
        if std::mem::replace(&mut self.composition, Composition::None) != Composition::None {
            self.page.finish_composition();
            self.restart_input_method();
        }
    }

    /// Makes the input method forget what it composes: winit has no call for
    /// it, but turning the input methods off and on does it.
    fn restart_input_method(&self) {
        if let Some(gfx) = &self.gfx
            && self.ime_allowed
        {
            gfx.window.set_ime_allowed(false);
            gfx.window.set_ime_allowed(true);
        }
    }

    /// After the events of the input method: an empty text without a result
    /// after it ended the composition.
    pub(super) fn end_composition(&mut self) {
        if self.composition == Composition::Ending {
            self.composition = Composition::None;
            self.page.compose(&CompositionStep::Cancel);
        }
    }

    /// Allows input methods while the focus is where they can write, tells
    /// them where the caret is, and ends a composition whose content lost the
    /// focus or cannot be edited any more.
    pub(super) fn sync_ime(&mut self) {
        self.end_composition();
        let in_page = !self.toolbar.focused;
        if self.composition != Composition::None && !(in_page && self.page.is_composing()) {
            self.composition = Composition::None;
            self.page.finish_composition();
        }
        let writable = if in_page {
            self.page.has_editable_focus() && !self.page.is_password_focused()
        } else {
            true
        };
        if writable != self.ime_allowed {
            self.ime_allowed = writable;
            self.caret_area = None;
            if let Some(gfx) = &self.gfx {
                gfx.window.set_ime_allowed(writable);
            }
        }
        if writable {
            self.place_candidates();
        }
    }

    /// Tells the input method where the caret is: its window with the
    /// candidates goes there.
    fn place_candidates(&mut self) {
        let width = self.window_size().width;
        // The toolbar is at the desktop scale D, the page at S (ADR 0063
        // section 6).
        let area = if self.toolbar.focused {
            let button = self.zoom_button_shown();
            let d = self.scale();
            let r = self.toolbar.caret_area(self.page.fonts(), width, button);
            Some(swb_layout::Rect::new(
                r.x * d,
                r.y * d,
                r.width * d,
                r.height * d,
            ))
        } else {
            let (s, top) = (self.page_scale(), self.toolbar_rows());
            self.page
                .caret_area()
                .map(|r| swb_layout::Rect::new(r.x * s, r.y * s + top, r.width * s, r.height * s))
        };
        if let (Some(area), Some(gfx)) = (area, &self.gfx)
            && self.caret_area != Some(area)
        {
            self.caret_area = Some(area);
            gfx.window.set_ime_cursor_area(
                PhysicalPosition::new(area.x, area.y),
                PhysicalSize::new(area.width, area.height),
            );
        }
    }
}
