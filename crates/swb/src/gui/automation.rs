//! The automation methods `window.*`: input for the whole window, with the browser
//! UI, and pictures of it (`docs/automation.md`). They take the way of the user's
//! input from the event loop on.

use serde::Deserialize;
use serde_json::{Value, json};
use swb_automation::{RpcError, WindowRequest};
use winit::dpi::PhysicalPosition;
use winit::event::{ElementState, MouseButton};
use winit::event_loop::ActiveEventLoop;
use winit::keyboard::{Key, KeyCode, KeyLocation, ModifiersState, NamedKey, PhysicalKey};

use super::input_batch::Input;
use super::{App, KeyPress, compose_window, device_size};

#[derive(Deserialize)]
struct Point {
    x: f64,
    y: f64,
}

#[derive(Deserialize)]
struct Press {
    /// `left` (the default), `middle` or `right`.
    #[serde(default)]
    button: String,
    #[serde(default)]
    modifiers: Vec<String>,
}

#[derive(Deserialize)]
struct Typed {
    key: String,
    #[serde(default)]
    modifiers: Vec<String>,
}

#[derive(Deserialize)]
struct File {
    path: std::path::PathBuf,
    /// The last frame as the graphics card draws it (macOS), not a new picture.
    #[serde(default)]
    shown: bool,
}

fn parse<T: serde::de::DeserializeOwned>(params: Value) -> Result<T, RpcError> {
    serde_json::from_value(params)
        .map_err(|e| RpcError::new(RpcError::INVALID_PARAMS, e.to_string()))
}

fn modifiers(names: &[String]) -> ModifiersState {
    let one = |name: &String| match name.as_str() {
        "Shift" => ModifiersState::SHIFT,
        "Control" => ModifiersState::CONTROL,
        "Alt" => ModifiersState::ALT,
        "Meta" => ModifiersState::SUPER,
        _ => ModifiersState::empty(),
    };
    names.iter().map(one).collect()
}

/// The key with this DOM name: a character or one of the named keys below.
fn key_of(name: &str) -> KeyPress {
    let named = match name {
        "Enter" => Some(NamedKey::Enter),
        "Escape" => Some(NamedKey::Escape),
        "Tab" => Some(NamedKey::Tab),
        "Backspace" => Some(NamedKey::Backspace),
        "ArrowLeft" => Some(NamedKey::ArrowLeft),
        "ArrowRight" => Some(NamedKey::ArrowRight),
        "ArrowUp" => Some(NamedKey::ArrowUp),
        "ArrowDown" => Some(NamedKey::ArrowDown),
        _ => None,
    };
    let digits = [
        KeyCode::Digit1,
        KeyCode::Digit2,
        KeyCode::Digit3,
        KeyCode::Digit4,
        KeyCode::Digit5,
        KeyCode::Digit6,
        KeyCode::Digit7,
        KeyCode::Digit8,
        KeyCode::Digit9,
    ];
    let digit = name.parse::<usize>().ok().and_then(|d| d.checked_sub(1));
    KeyPress {
        logical_key: named.map_or_else(|| Key::Character(name.into()), Key::Named),
        physical_key: digit
            .and_then(|d| digits.get(d).copied())
            .map_or(PhysicalKey::Code(KeyCode::F35), PhysicalKey::Code),
        location: KeyLocation::Standard,
        text: named.is_none().then(|| name.into()),
        pressed: true,
        repeat: false,
    }
}

impl App {
    pub(super) fn window_request(&mut self, event_loop: &ActiveEventLoop, request: WindowRequest) {
        let params = request.params.clone();
        let result = match request.method.as_str() {
            "move" => parse(params).map(|p: Point| {
                let scale = f64::from(self.scale());
                self.handle_cursor_moved(PhysicalPosition::new(p.x * scale, p.y * scale));
                self.flush_move();
                json!({})
            }),
            "press" | "release" => parse(params).map(|p: Press| {
                let button = match p.button.as_str() {
                    "middle" => MouseButton::Middle,
                    "right" => MouseButton::Right,
                    _ => MouseButton::Left,
                };
                let state = if request.method == "press" {
                    ElementState::Pressed
                } else {
                    ElementState::Released
                };
                self.with_modifiers(&p.modifiers, |app| {
                    app.before_input(Input::Button);
                    app.handle_mouse_button(button, state);
                });
                json!({})
            }),
            "key" => parse(params).map(|p: Typed| {
                self.with_modifiers(&p.modifiers, |app| {
                    app.before_input(Input::Key);
                    let mut key = key_of(&p.key);
                    app.handle_key(event_loop, &key);
                    key.pressed = false;
                    app.handle_key(event_loop, &key);
                });
                json!({})
            }),
            "state" => {
                self.sync_look();
                let look = &self.toolbar.look;
                let titles: Vec<&str> = look.tabs.iter().map(|t| t.title.as_str()).collect();
                Ok(json!({
                    "tabs": titles,
                    "active": look.active,
                    "address": self.toolbar.address.text(),
                    "addressFocused": self.toolbar.focused,
                    "zoom": self.page.zoom(),
                    "find": self.toolbar.find.as_ref().map(super::find::FindBar::note),
                }))
            }
            "screenshot" => parse(params).and_then(|p: File| {
                self.sync_look();
                let picture = if p.shown {
                    self.shown_frame()
                } else {
                    let scale = self.scale();
                    let size = device_size(self.window_size(), scale);
                    compose_window(&mut self.page, &self.toolbar, size, scale)
                };
                let picture = picture
                    .and_then(|pixmap| {
                        pixmap.save_png(&p.path)?;
                        Ok(pixmap)
                    })
                    .map_err(|e| RpcError::new(RpcError::FAILED, format!("{e:#}")))?;
                Ok(json!({ "width": picture.width(), "height": picture.height() }))
            }),
            _ => Err(RpcError::new(
                RpcError::METHOD_NOT_FOUND,
                format!("unknown method window.{}", request.method),
            )),
        };
        self.sync_page_focus();
        request.answer(result);
    }

    /// The last frame as the graphics card draws it.
    #[cfg_attr(not(target_os = "macos"), allow(clippy::unused_self))]
    fn shown_frame(&mut self) -> anyhow::Result<swb_engine::Pixmap> {
        #[cfg(target_os = "macos")]
        if let Some((pixels, (width, height))) =
            self.gfx.as_mut().and_then(|gfx| gfx.screen.pixels())
            && let Some(size) = tiny_skia::IntSize::from_wh(width, height)
            && let Some(pixmap) = swb_engine::Pixmap::from_vec(pixels, size)
        {
            return Ok(pixmap);
        }
        anyhow::bail!("the graphics card draws no frames here")
    }

    fn with_modifiers(&mut self, names: &[String], run: impl FnOnce(&mut App)) {
        let held = std::mem::replace(&mut self.modifiers, modifiers(names));
        run(self);
        self.modifiers = held;
    }
}
