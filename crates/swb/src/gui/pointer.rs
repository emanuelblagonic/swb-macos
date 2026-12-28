//! The pointer of the windowed browser: mouse buttons (the toolbar and the
//! page), pointer moves, and the mouse cursor that the window shows.

use winit::dpi::PhysicalPosition;
use winit::event::{ElementState, MouseButton};
use winit::window::CursorIcon;

use super::input_batch::Input;
use super::toolbar::{Toolbar, ToolbarHit};
use super::{App, ShownCursor, cursor_icon};

impl App {
    pub(super) fn handle_mouse_button(&mut self, button: MouseButton, state: ElementState) {
        // While the pointer is locked every button goes to the page, also
        // when a confined cursor is over the toolbar (which takes no input).
        let locked = self.pointer_grabbed();
        let mut position = self.cursor;
        if locked {
            position.y = position.y.max(f64::from(self.toolbar_rows()));
        }
        // The toolbar is at the desktop scale D, the page at S (ADR 0063
        // section 6).
        let (tx, ty) = self.toolbar_point(position);
        let (x, y) = self.page_point(position);
        let in_toolbar = self.in_toolbar(position.y);
        match (button, state) {
            (MouseButton::Left, ElementState::Pressed) => {
                if in_toolbar {
                    self.press_toolbar(tx, ty);
                } else {
                    self.toolbar.focused = false;
                    let count = self.click_count(tx, ty);
                    let modifiers = self.engine_modifiers();
                    self.finish_composition();
                    self.page_pressed = true;
                    self.page
                        .mouse_down(x, y, swb_engine::MouseButton::Primary, modifiers, count);
                }
                self.sync_address();
            }
            (MouseButton::Left, ElementState::Released) => {
                if self.selecting {
                    self.selecting = false;
                } else if self.page_pressed {
                    self.page_pressed = false;
                    self.page.mouse_up(x, y, swb_engine::MouseButton::Primary);
                    let selected = self.page.selected_text();
                    self.copy(selected, true);
                    self.sync_address();
                }
            }
            // The middle and the right button: the page gets the pointer
            // events (the game pans with the middle button and commands
            // with the right one). `contextmenu` follows the press in the
            // engine; swb shows no menu, and the middle button neither
            // scrolls nor pastes.
            (MouseButton::Middle | MouseButton::Right, ElementState::Pressed) => {
                if let Some((slot, engine_button)) = aux_button(button)
                    && !in_toolbar
                {
                    self.toolbar.focused = false;
                    let modifiers = self.engine_modifiers();
                    self.page_aux_pressed[slot] = true;
                    self.page.mouse_down(x, y, engine_button, modifiers, 1);
                    self.sync_address();
                }
            }
            (MouseButton::Middle | MouseButton::Right, ElementState::Released) => {
                if let Some((slot, engine_button)) = aux_button(button)
                    && std::mem::take(&mut self.page_aux_pressed[slot])
                {
                    self.page.mouse_up(x, y, engine_button);
                    self.sync_address();
                }
            }
            (MouseButton::Back, ElementState::Pressed) if !locked => {
                self.page.go_back();
                self.sync_address();
            }
            (MouseButton::Forward, ElementState::Pressed) if !locked => {
                self.page.go_forward();
                self.sync_address();
            }
            _ => {}
        }
    }

    /// True while the toolbar shows the zoom button.
    pub(super) fn zoom_button_shown(&self) -> bool {
        super::toolbar::zoom_button_shown(self.window_size().width, self.page.zoom())
    }

    /// A press of the left button at (x, y) in the toolbar (CSS px of the
    /// window).
    fn press_toolbar(&mut self, x: f32, y: f32) {
        match Toolbar::hit(x, y, self.window_size().width, self.zoom_button_shown()) {
            Some(ToolbarHit::Back) => {
                self.page.go_back();
            }
            Some(ToolbarHit::Forward) => {
                self.page.go_forward();
            }
            Some(ToolbarHit::Reload) => {
                // The button shows "stop" while loading.
                if self.page.is_loading() {
                    self.page.stop();
                } else {
                    self.page.reload();
                }
            }
            Some(ToolbarHit::JavaScript) => self.toggle_javascript(),
            // The percent button resets the zoom of the host; the focus
            // stays where it is (the page's, or the address field's).
            Some(ToolbarHit::Zoom) => {
                self.page.zoom_step(swb_engine::ZoomStep::Reset);
            }
            Some(ToolbarHit::Address(text_x)) => {
                if self.toolbar.focused {
                    let (width, button) = (self.window_size().width, self.zoom_button_shown());
                    self.toolbar.place_cursor(
                        self.page.fonts(),
                        text_x,
                        self.modifiers.shift_key(),
                        width,
                        button,
                    );
                    self.selecting = true;
                } else {
                    self.toolbar.focused = true;
                    self.toolbar.address.select_all();
                }
            }
            None => {}
        }
    }

    /// A `CursorMoved` event: the shell's record of the pointer follows at
    /// once; the call into the page waits for the end of the batch or for
    /// an event that needs it (ADR 0040 section 1).
    pub(super) fn handle_cursor_moved(&mut self, position: PhysicalPosition<f64>) {
        self.cursor = position;
        self.pointer_inside = true;
        // A locked pointer's page gets the raw relative motion instead
        // ([`App::apply_motion`]).
        if !self.pointer_grabbed() {
            self.before_input(Input::Move(position));
        }
    }

    /// Whether the pointer at window height `y` (device px) counts as in the
    /// page area. While a button is held after a press in the page, the
    /// page gets the movement also above the page area (drag selection).
    fn pointer_in_page(&self, y: f64) -> bool {
        !self.in_toolbar(y) || self.page_pressed || self.page_aux_pressed.iter().any(|&p| p)
    }

    /// Applies a pointer move: the toolbar's drag selection, or the page's
    /// hover, and the mouse cursor.
    pub(super) fn apply_move(&mut self, position: PhysicalPosition<f64>) {
        let (x, y) = self.toolbar_point(position);
        if self.selecting {
            // Dragging outside the field selects to the start or the end.
            let text_x = Toolbar::text_x(x, self.window_size().width);
            let (width, button) = (self.window_size().width, self.zoom_button_shown());
            self.toolbar
                .place_cursor(self.page.fonts(), text_x, true, width, button);
            return;
        }
        let in_page = self.pointer_in_page(position.y);
        if in_page {
            let (px, py) = self.page_point(position);
            self.page.mouse_move(px, py);
        } else {
            self.page.mouse_leave();
        }
        let icon = if in_page {
            cursor_icon(self.page.cursor())
        } else {
            match Toolbar::hit(x, y, self.window_size().width, self.zoom_button_shown()) {
                Some(ToolbarHit::Address(_)) => Some(CursorIcon::Text),
                Some(_) => Some(CursorIcon::Pointer),
                None => Some(CursorIcon::Default),
            }
        };
        self.show_cursor(icon);
    }

    /// After a grab: the page hovers what is under the cursor's last known
    /// position and the window shows the cursor that belongs there.
    pub(super) fn restore_cursor(&mut self) {
        if self.pointer_inside {
            self.apply_move(self.cursor);
        } else {
            self.show_cursor(Some(CursorIcon::Default));
        }
    }

    /// Shows the page's cursor for the pointer in the page area again, after
    /// the page's tasks: the page's cursor follows its styles and `:hover`
    /// states (the engine hit-tests after the tasks that change them), not
    /// only a pointer move. Not while the address field selects or the
    /// pointer is over the toolbar.
    pub(super) fn refresh_cursor(&mut self) {
        if self.selecting {
            return;
        }
        if self.pointer_in_page(self.cursor.y) && self.pointer_inside {
            self.show_cursor(cursor_icon(self.page.cursor()));
        }
    }

    /// Sets the window's mouse cursor if it differs from the one shown
    /// (`None` hides it; ADR 0040 section 4).
    fn show_cursor(&mut self, icon: Option<CursorIcon>) {
        let Some(gfx) = &self.gfx else {
            return;
        };
        // The grab hides the cursor.
        if self.pointer_grabbed() {
            return;
        }
        let shown = self.shown_cursor;
        let wanted = ShownCursor::of(icon);
        if shown == wanted {
            return;
        }
        if shown == ShownCursor::Unset || shown.is_visible() != wanted.is_visible() {
            gfx.window.set_cursor_visible(wanted.is_visible());
        }
        if let ShownCursor::Icon(icon) = wanted {
            gfx.window.set_cursor(icon);
        }
        log::debug!("cursor: {wanted:?}");
        self.shown_cursor = wanted;
    }
}

/// The engine's button and its slot in `page_aux_pressed` for the middle and
/// the right window button.
fn aux_button(button: MouseButton) -> Option<(usize, swb_engine::MouseButton)> {
    match button {
        MouseButton::Middle => Some((0, swb_engine::MouseButton::Middle)),
        MouseButton::Right => Some((1, swb_engine::MouseButton::Secondary)),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_middle_and_the_right_button_go_to_the_page_as_their_own_buttons() {
        assert_eq!(
            aux_button(MouseButton::Middle),
            Some((0, swb_engine::MouseButton::Middle))
        );
        assert_eq!(
            aux_button(MouseButton::Right),
            Some((1, swb_engine::MouseButton::Secondary))
        );
        assert_eq!(aux_button(MouseButton::Left), None);
        assert_eq!(aux_button(MouseButton::Back), None);
    }
}
