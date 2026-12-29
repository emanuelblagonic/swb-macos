//! The helpers that `editing.rs` and `editing_input.rs` share: a page with JavaScript
//! on and the helpers of the probe files (`page.html`), scripts, and key presses.

// Test helpers outside `#[test]` functions unwrap too.
#![allow(clippy::unwrap_used)]

use std::sync::Arc;
use std::time::Duration;

use serde_json::Value;
use swb_engine::{Evaluation, JsonForm, Key, Modifiers, Page, Size};
use swb_net::NetworkFetcher;

use crate::common::{Site, finish_loading, new_page};

pub(crate) const PAGE: &str = include_str!("page.html");

/// A page with JavaScript on and the helpers of the probe files, whose host
/// `<div id=h contenteditable></div>` is replaced by `content`. With
/// `scripts_act` the page's own scripts count as actions of the user.
pub(crate) fn open_content(site: &Site, content: &str, scripts_act: bool) -> Page {
    let html = PAGE.replace("<div id=h contenteditable></div>", content);
    let url = site.page("page.html", &html);
    let mut page = new_page(Arc::new(NetworkFetcher::new()), 2, Size::new(800.0, 600.0));
    page.set_javascript(true);
    if !scripts_act {
        page.set_evaluation_activation(false);
    }
    page.navigate(url);
    finish_loading(&mut page, Duration::from_secs(30));
    page
}

/// The value of a script.
pub(crate) fn run(page: &mut Page, source: &str) -> Value {
    match page.evaluate(source, JsonForm::Strict) {
        Some(Evaluation::Value(text)) => serde_json::from_str(&text).unwrap_or(Value::String(text)),
        other => panic!("{source}: {other:?}"),
    }
}

/// The value of a script as text.
pub(crate) fn text(page: &mut Page, source: &str) -> String {
    match run(page, source) {
        Value::String(text) => text,
        other => other.to_string(),
    }
}

/// Presses a key: a name (`Enter`), with modifiers (`Shift+Enter`), or a
/// character. The cases of the probe files name `Control` for Ctrl.
pub(crate) fn press(page: &mut Page, spec: &str) {
    let mut parts: Vec<&str> = if spec.chars().count() > 1 {
        spec.split('+').collect()
    } else {
        vec![spec]
    };
    let name = parts.pop().unwrap();
    let mut modifiers = Modifiers::NONE;
    for part in parts {
        match part {
            "Shift" => modifiers.shift = true,
            "Control" | "Ctrl" => modifiers.ctrl = true,
            "Alt" => modifiers.alt = true,
            "Meta" => modifiers.meta = true,
            other => panic!("{other}"),
        }
    }
    let key = match name {
        "Enter" => Key::Enter,
        "Backspace" => Key::Backspace,
        "Delete" => Key::Delete,
        "Tab" => Key::Tab,
        "ArrowUp" => Key::ArrowUp,
        "ArrowDown" => Key::ArrowDown,
        "ArrowLeft" => Key::ArrowLeft,
        "ArrowRight" => Key::ArrowRight,
        "Home" => Key::Home,
        "End" => Key::End,
        character => Key::Character(character.to_owned()),
    };
    page.key_down(&key, modifiers);
    page.key_up(&key, modifiers);
}
