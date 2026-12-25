//! The pointer of the windowed browser: mouse buttons (the toolbar and the
//! page), pointer moves, and the mouse cursor that the window shows.

use winit::dpi::PhysicalPosition;
use winit::event::{ElementState, MouseButton};
use winit::window::CursorIcon;

use super::find::FindHit;
use super::input_batch::Input;
use super::overlay::OverlayHit;
use super::toolbar::{Toolbar, ToolbarHit};
use super::{App, MAC, ShownCursor, cursor_icon};

/// How far a pressed tab moves before it is dragged, in CSS px.
const TAB_DRAG_DISTANCE: f32 = 6.0;

/// A press of the left button in the tab strip.
#[derive(Debug)]
pub(super) struct StripPress {
    hit: ToolbarHit,
    x: f32,
    dragged: bool,
}

impl App {
    pub(super) fn handle_mouse_button(&mut self, button: MouseButton, state: ElementState) {
        let scale = self.scale();
        let x = self.cursor.x as f32 / scale;
        let y = self.cursor.y as f32 / scale;
        // While the pointer is locked every button goes to the page, also
        // when a confined cursor is over the toolbar (which takes no input).
        let locked = self.pointer_grabbed();
        let y = if locked {
            y.max(self.toolbar_height())
        } else {
            y
        };
        let (page_x, page_y) = self.page_point(x, y);
        // Control+click is the secondary button on macOS.
        let button = if MAC && button == MouseButton::Left && self.control_click(state) {
            MouseButton::Right
        } else {
            button
        };
        // The overlays lie over the page: a locked page gets the press all the same.
        let overlay = if locked { None } else { self.overlay_hit(x, y) };
        // A press outside closes the list of the downloads.
        if state == ElementState::Pressed && overlay.is_none() {
            self.downloads.open = false;
        }
        match (button, state) {
            (_, ElementState::Pressed) if overlay.is_some() => {
                if let Some(hit) = overlay.filter(|_| button == MouseButton::Left) {
                    self.press_overlay(hit);
                }
            }
            (MouseButton::Left, ElementState::Pressed) => {
                if y < self.toolbar_height() {
                    self.press_toolbar(x, y);
                } else {
                    self.toolbar.blur();
                    let count = self.click_count(x, y);
                    let modifiers = self.engine_modifiers();
                    self.page_pressed = true;
                    self.page.mouse_down(
                        page_x,
                        page_y,
                        swb_engine::MouseButton::Primary,
                        modifiers,
                        count,
                    );
                }
                self.sync_address();
            }
            (MouseButton::Left, ElementState::Released) => {
                if let Some(press) = self.strip_press.take() {
                    self.release_strip(&press, x, y);
                } else if self.selecting {
                    self.selecting = false;
                } else if self.page_pressed {
                    self.page_pressed = false;
                    self.page
                        .mouse_up(page_x, page_y, swb_engine::MouseButton::Primary);
                    let selected = self.page.selected_text();
                    self.copy(selected, true);
                    self.sync_address();
                }
            }
            // The middle and the right button: the page gets the pointer
            // events (the game pans with the middle button and commands
            // with the right one). `contextmenu` follows the press in the
            // engine; the browser's menu comes after it (macOS), and the middle
            // button neither scrolls nor pastes.
            (MouseButton::Middle, ElementState::Pressed) if y < self.toolbar_height() => {
                if let Some(ToolbarHit::Tab(index) | ToolbarHit::CloseTab(index)) =
                    self.toolbar.hit(x, y, self.window_size().width)
                {
                    self.close_tab(index);
                }
            }
            (MouseButton::Middle | MouseButton::Right, ElementState::Pressed) => {
                if let Some((slot, engine_button)) = aux_button(button)
                    && y >= self.toolbar_height()
                {
                    self.toolbar.blur();
                    let modifiers = self.engine_modifiers();
                    self.page_aux_pressed[slot] = true;
                    self.page
                        .mouse_down(page_x, page_y, engine_button, modifiers, 1);
                    self.sync_address();
                    // Without a cursor there is no menu. Only macOS has one.
                    #[cfg(target_os = "macos")]
                    if button == MouseButton::Right && !locked && self.show_context_menu(x, y) {
                        self.page_aux_pressed[slot] = false;
                        self.page.mouse_up(page_x, page_y, engine_button);
                    }
                }
            }
            (MouseButton::Middle | MouseButton::Right, ElementState::Released) => {
                if let Some((slot, engine_button)) = aux_button(button)
                    && std::mem::take(&mut self.page_aux_pressed[slot])
                {
                    self.page.mouse_up(page_x, page_y, engine_button);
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

    /// A press of the left button at (x, y) in the toolbar (CSS px of the
    /// window).
    fn press_toolbar(&mut self, x: f32, y: f32) {
        match self.toolbar.hit(x, y, self.window_size().width) {
            Some(hit @ (ToolbarHit::Tab(_) | ToolbarHit::CloseTab(_) | ToolbarHit::TitleBar)) => {
                self.press_strip(hit, x, y);
            }
            Some(ToolbarHit::NewTab) => self.new_tab(),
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
            Some(ToolbarHit::Address(text_x)) => {
                if self.toolbar.focused {
                    let width = self.window_size().width;
                    self.toolbar.place_cursor(
                        self.page.fonts(),
                        text_x,
                        width,
                        self.modifiers.shift_key(),
                    );
                    self.selecting = true;
                } else {
                    self.toolbar.focused = true;
                    self.toolbar.address.select_all();
                }
            }
            Some(ToolbarHit::Star) => self.toggle_bookmark(),
            None => {}
        }
    }

    /// The primary button went up without an event for the window: a menu that a press
    /// in the page opened took it.
    pub(super) fn release_button(&mut self) {
        if std::mem::take(&mut self.page_pressed) {
            let scale = self.scale();
            let (x, y) = (self.cursor.x as f32 / scale, self.cursor.y as f32 / scale);
            let (x, y) = self.page_point(x, y);
            self.page.mouse_up(x, y, swb_engine::MouseButton::Primary);
        }
    }

    /// The point of the page at (x, y) in CSS px of the window.
    pub(super) fn page_point(&self, x: f32, y: f32) -> (f32, f32) {
        (x / self.zoom, (y - self.toolbar_height()) / self.zoom)
    }

    /// True if a press or a release of the left button is a click with Control: the
    /// release belongs to the button of its press.
    fn control_click(&self, state: ElementState) -> bool {
        match state {
            ElementState::Pressed => self.modifiers.control_key(),
            ElementState::Released => {
                self.page_aux_pressed[1]
                    && !self.page_pressed
                    && !self.selecting
                    && self.strip_press.is_none()
            }
        }
    }

    /// A press in the tab strip: a tab shows at once and may be dragged; a close
    /// button acts at the release; the empty part moves the window, and a double
    /// click there zooms it.
    fn press_strip(&mut self, hit: ToolbarHit, x: f32, y: f32) {
        match hit {
            ToolbarHit::Tab(index) => {
                self.show_tab(index);
                self.strip_press = Some(StripPress {
                    hit,
                    x,
                    dragged: false,
                });
            }
            ToolbarHit::CloseTab(_) => {
                self.strip_press = Some(StripPress {
                    hit,
                    x,
                    dragged: false,
                });
            }
            _ => {
                let double = self.click_count(x, y) == 2;
                if let Some(gfx) = &self.gfx {
                    if double {
                        gfx.window.set_maximized(!gfx.window.is_maximized());
                    } else if let Err(e) = gfx.window.drag_window() {
                        log::debug!("the window does not move: {e}");
                    }
                }
            }
        }
    }

    fn release_strip(&mut self, press: &StripPress, x: f32, y: f32) {
        if let ToolbarHit::CloseTab(index) = press.hit
            && self.toolbar.hit(x, y, self.window_size().width) == Some(press.hit)
        {
            self.close_tab(index);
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

    /// Whether the pointer at window height `y` (CSS px) counts as in the
    /// page area. While a button is held after a press in the page, the
    /// page gets the movement also above the page area (drag selection).
    fn pointer_in_page(&self, x: f32, y: f32) -> bool {
        y >= self.toolbar_height() && self.overlay_hit(x, y).is_none()
            || self.page_pressed
            || self.page_aux_pressed.iter().any(|&p| p)
    }

    /// Applies a pointer move: the toolbar's drag selection, or the page's
    /// hover, and the mouse cursor.
    pub(super) fn apply_move(&mut self, position: PhysicalPosition<f64>) {
        let scale = self.scale();
        let x = position.x as f32 / scale;
        let y = position.y as f32 / scale;
        let width = self.window_size().width;
        if self.selecting {
            // Dragging outside the field selects to the start or the end.
            let text_x = Toolbar::text_x(x, width);
            self.toolbar
                .place_cursor(self.page.fonts(), text_x, width, true);
            return;
        }
        if let Some(press) = &mut self.strip_press {
            if matches!(press.hit, ToolbarHit::Tab(_)) {
                press.dragged |= (x - press.x).abs() > TAB_DRAG_DISTANCE;
                if press.dragged {
                    self.move_tab(super::chrome::drop_index(&self.toolbar.look, x, width));
                }
            }
            return;
        }
        let in_page = self.pointer_in_page(x, y);
        if in_page {
            let (page_x, page_y) = self.page_point(x, y);
            self.page.mouse_move(page_x, page_y);
        } else {
            self.page.mouse_leave();
        }
        let over = self.overlay_hit(x, y).filter(|_| !in_page);
        if let Some(list) = &mut self.toolbar.suggestions {
            list.hover = match over {
                Some(OverlayHit::Suggestion(index)) => Some(index),
                _ => None,
            };
        }
        let hit = if in_page || over.is_some() {
            None
        } else {
            self.toolbar.hit(x, y, width)
        };
        if super::BROWSER_UI {
            self.toolbar.look.hover = hit.filter(|h| !matches!(h, ToolbarHit::Address(_)));
        }
        let icon = if in_page {
            cursor_icon(self.page.cursor())
        } else if let Some(hit) = over {
            Some(match hit {
                OverlayHit::Find(FindHit::Text(_)) => CursorIcon::Text,
                _ => CursorIcon::Default,
            })
        } else {
            match hit {
                Some(ToolbarHit::Address(_)) => Some(CursorIcon::Text),
                Some(_) if super::BROWSER_UI => Some(CursorIcon::Default),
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
        let x = self.cursor.x as f32 / self.scale();
        let y = self.cursor.y as f32 / self.scale();
        if self.pointer_in_page(x, y) && self.pointer_inside {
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
