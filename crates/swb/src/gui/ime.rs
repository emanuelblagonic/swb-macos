//! Input methods in the window (ADR 0073 sections 12 and 13): winit's `Ime` events
//! (`Preedit`, `Commit`, `Enabled`, `Disabled`) become the steps of a
//! composition in the page ([`swb_engine::Page::compose`]) or in a field of the
//! browser, and the window tells the input method where the caret is.
//!
//! On Linux the window allows input methods only while the focus is in editable
//! content, in a text control of the page or in the address field, and not in
//! a password field (the window of the input method would show the text).
//! Typing without an input method does not depend on this: winit gives the
//! keys their text then, and the keyboard handler inserts it.
//!
//! On macOS dead keys (an accent, then a letter) are input methods too, so they
//! are always allowed; a password field allows only keyboard layouts.

use swb_engine::CompositionStep;
use swb_layout::Rect;
use winit::dpi::{PhysicalPosition, PhysicalSize};
use winit::event::Ime;

use super::host::News;
use super::input_batch::Input;
use super::{App, BROWSER_UI, MAC};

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
            Ime::Preedit(text, _) => {
                self.before_input(Input::Key);
                self.show_composed(text);
            }
            Ime::Commit(text) => {
                self.frame_log.counts_mut().keys += 1;
                self.before_input(Input::Key);
                self.insert_composed(&text);
            }
            // On macOS this is the answer to `restart_input_method`.
            Ime::Disabled if !MAC => self.finish_composition(),
            Ime::Enabled | Ime::Disabled => {}
        }
    }

    /// Text from an input method or a dead key: it goes to the focused field or
    /// content.
    fn insert_composed(&mut self, text: &str) {
        if text.chars().any(char::is_control) {
            return;
        }
        // The event belongs to a composition that has just ended.
        if self.sync_ime() {
            return;
        }
        if let Some(field) = self.toolbar.field() {
            field.insert(text);
            self.find_typed();
        } else if self.page.may_have_editable_focus() {
            self.composition = Composition::None;
            self.page.compose(CompositionStep::Commit(text.to_owned()));
        }
    }

    /// The text that the input method composes: the focused content or
    /// control shows it, and on macOS the focused field of the browser. The
    /// address field of Linux shows none (a departure: it gets the result).
    fn show_composed(&mut self, text: String) {
        // The event belongs to a composition that has just ended.
        if self.sync_ime() {
            return;
        }
        if let Some(field) = self.toolbar.field() {
            if BROWSER_UI {
                field.set_composed(&text);
            }
            return;
        }
        if !self.page.may_have_editable_focus() {
            return;
        }
        if !text.is_empty() {
            self.composition = Composition::Shown;
            self.page.compose(CompositionStep::Update(text));
        } else if self.composition == Composition::Shown {
            self.composition = Composition::Ending;
        }
    }

    /// Ends the composition because the user pressed the mouse or shows another
    /// tab, or the input method went off: the composed text stays where it is,
    /// and the input method starts again.
    pub(super) fn finish_composition(&mut self) {
        let mut ended = self.toolbar.finish_composition(false);
        if std::mem::replace(&mut self.composition, Composition::None) != Composition::None {
            self.page.tell(|h| h.page.finish_composition());
            ended = true;
        }
        if ended {
            self.find_typed();
            self.restart_input_method();
        }
    }

    /// Makes the input method forget what it composes. winit has no call for
    /// it and keeps its own copy of the text on macOS, but turning the input
    /// methods off and on does it.
    fn restart_input_method(&self) {
        if let Some(gfx) = &self.gfx
            && (MAC || self.ime_allowed)
        {
            #[cfg(target_os = "macos")]
            swb_macos::discard_composition(&*gfx.window);
            gfx.window.set_ime_allowed(false);
            gfx.window.set_ime_allowed(true);
        }
    }

    /// After the events of the input method: an empty text without a result
    /// after it ended the composition.
    pub(super) fn end_composition(&mut self) {
        if self.composition == Composition::Ending {
            self.composition = Composition::None;
            self.page.compose(CompositionStep::Cancel);
        }
    }

    /// Ends a composition whose content lost the focus or cannot be edited any
    /// more, and allows input methods while the focus is where they can write.
    /// Returns true if a composition ended.
    pub(super) fn sync_ime(&mut self) -> bool {
        let in_page = !self.toolbar.has_focus();
        let mut ended = self.toolbar.finish_composition(true);
        if self.composition != Composition::None && !(in_page && self.page.is_composing()) {
            self.composition = Composition::None;
            self.page.tell(|h| h.page.finish_composition());
            ended = true;
        }
        if ended {
            self.find_typed();
            self.restart_input_method();
        }
        let shows_text = in_page && self.page.is_password_focused();
        let writable = MAC || !in_page || self.page.has_editable_focus();
        self.allow_input_methods(writable && !shows_text);
        ended
    }

    /// Allows the input methods with candidates, or not.
    fn allow_input_methods(&mut self, allowed: bool) {
        if allowed == self.ime_allowed {
            return;
        }
        self.ime_allowed = allowed;
        self.caret_area = None;
        self.caret_moved = true;
        if let Some(gfx) = &self.gfx {
            #[cfg(target_os = "macos")]
            swb_macos::allow_only_layouts(&*gfx.window, !allowed);
            #[cfg(not(target_os = "macos"))]
            gfx.window.set_ime_allowed(allowed);
        }
    }

    /// Tells the input method where the caret is: its window with the
    /// candidates goes there.
    pub(super) fn place_candidates(&mut self) {
        // A scroll or a script can move the field during a composition. With a page on
        // another thread `App::show_frame` says so.
        let composing = self.composition != Composition::None && self.page.page().is_some();
        if !(self.caret_moved || composing) || !(MAC || self.ime_allowed) {
            self.caret_moved = false;
            return;
        }
        let in_page = !self.toolbar.has_focus();
        if in_page && self.caret_asked {
            // The page is asked again after its answer.
            return;
        }
        self.caret_moved = false;
        if !in_page {
            let (width, button) = (self.window_size().width, self.zoom_button_shown());
            let fonts = self.ui_fonts.with(&mut self.page);
            let area = self.toolbar.caret_area(fonts, width, button);
            self.tell_caret(area);
        } else if self.page.has_editable_focus() {
            if let Some(page) = self.page.page() {
                let area = page.caret_area();
                self.tell_caret(area.map(|area| self.page_rect_in_window(area)));
            } else {
                self.caret_asked = true;
                self.page.tell(|h| {
                    let area = h.page.caret_area();
                    h.say(News::Caret(area));
                });
            }
        }
    }

    /// Tells the input method that the caret is at `area`, in CSS px of the window.
    pub(super) fn tell_caret(&mut self, area: Option<Rect>) {
        // The toolbar is at the scale of the desktop, and so is a rectangle of the
        // page after `page_rect_in_window`.
        let scale = self.scale();
        if let (Some(area), Some(gfx)) = (area, &self.gfx)
            && self.caret_area != Some(area)
        {
            self.caret_area = Some(area);
            gfx.window.set_ime_cursor_area(
                PhysicalPosition::new(area.x * scale, area.y * scale),
                PhysicalSize::new(area.width * scale, area.height * scale),
            );
        }
    }
}
