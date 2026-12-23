//! Sliders (`<input type=range>`) under the pointer and the keys. swb has them on macOS
//! only.
#![cfg(target_os = "macos")]

mod common;

use std::sync::Arc;
use std::time::Duration;

use common::{new_page, node, on_page_thread, value};
use swb_engine::{Key, Modifiers, MouseButton, Page, Size};
use swb_net::{Fetcher, Headers, NetError, Request, Response};

/// Sliders of 216 px: the thumb goes 200 px, two for each unit. `LOG` has the events.
const PAGE: &str = "<!DOCTYPE html><style>body{margin:0}input{display:block;margin:0;width:216px;height:20px}</style>\
<form><input id=a type=range><input id=b type=range dir=rtl><input id=c type=range disabled>\
<input id=d type=range min=0 max=1 step=any style='box-sizing:content-box;width:16px;padding:0 100px'>\
<input id=e type=range min=10 max=20 step=5></form>\
<script>LOG=[];for(const t of ['input','change'])addEventListener(t,e=>LOG.push(t+e.target.value+e.constructor.name));\
document.querySelector('form').onsubmit=e=>{LOG.push('submit');e.preventDefault()};\
said=()=>LOG.splice(0).join(' ')</script>";

struct Site;

impl Fetcher for Site {
    fn fetch(&self, request: &Request) -> Result<Response, NetError> {
        let mut headers = Headers::default();
        headers.append("content-type", "text/html");
        Ok(Response {
            url: request.url.clone(),
            status: 200,
            headers,
            body: PAGE.as_bytes().to_vec(),
            redirected: false,
        })
    }
}

fn open(javascript: bool) -> Page {
    let fetcher = Arc::new(Site) as Arc<dyn Fetcher>;
    let mut page = new_page(fetcher, 2, Size::new(400.0, 300.0));
    page.set_javascript(javascript);
    page.navigate("http://a.test/".parse().expect("a URL"));
    assert!(page.wait_until_loaded(Duration::from_secs(20)));
    page
}

fn press(page: &mut Page, x: f32, y: f32) {
    page.mouse_move(x, y);
    page.mouse_down(x, y, MouseButton::Primary, Modifiers::NONE, 1);
}

fn said(page: &mut Page) -> String {
    value(page, "said()").trim_matches('"').to_owned()
}

#[test]
fn the_pointer_moves_the_thumb() {
    on_page_thread(|| {
        let mut page = open(true);
        // Beside the thumb: its middle goes to the pointer.
        press(&mut page, 28.0, 10.0);
        assert_eq!(said(&mut page), "input10Event");
        page.mouse_move(30.0, 10.0);
        assert_eq!(said(&mut page), "input11Event", "two pixels a unit");
        page.mouse_move(148.0, 200.0);
        assert_eq!(said(&mut page), "input70Event", "also far above or below");
        page.mouse_move(900.0, 10.0);
        page.mouse_up(900.0, 10.0, MouseButton::Primary);
        assert_eq!(said(&mut page), "input100Event change100Event");
        page.mouse_move(20.0, 10.0);
        assert_eq!(said(&mut page), "", "the button is up");
        // On the thumb: it keeps its distance to the pointer.
        press(&mut page, 214.0, 10.0);
        assert_eq!(said(&mut page), "");
        page.mouse_move(204.0, 10.0);
        page.mouse_up(204.0, 10.0, MouseButton::Primary);
        assert_eq!(said(&mut page), "input95Event change95Event");
        // Back at the start: no `change`.
        press(&mut page, 199.0, 10.0);
        page.mouse_move(100.0, 10.0);
        page.mouse_move(199.0, 10.0);
        page.mouse_up(199.0, 10.0, MouseButton::Primary);
        assert!(!said(&mut page).contains("change"));
    });
}

#[test]
fn a_page_that_scrolled_sideways() {
    on_page_thread(|| {
        let mut page = open(true);
        value(
            &mut page,
            "document.body.style.cssText='width:2000px;padding-left:100px'; scrollTo(100, 0); 1",
        );
        press(&mut page, 28.0, 10.0);
        page.mouse_up(28.0, 10.0, MouseButton::Primary);
        assert_eq!(said(&mut page), "input10Event change10Event");
    });
}

#[test]
fn a_script_ends_the_drag() {
    on_page_thread(|| {
        let mut page = open(true);
        value(
            &mut page,
            "a=document.getElementById('a'); a.oninput=()=>{a.type='text'}; 1",
        );
        press(&mut page, 28.0, 10.0);
        assert_eq!(said(&mut page), "input10Event");
        page.mouse_move(148.0, 10.0);
        assert_eq!(value(&mut page, "a.value"), "\"10\"");
        page.mouse_up(148.0, 10.0, MouseButton::Primary);
        assert!(!said(&mut page).contains("input"));
    });
}

#[test]
fn a_dialog_takes_the_release() {
    on_page_thread(|| {
        let mut page = open(true);
        page.set_dialogs(Some(std::rc::Rc::new(|_: &swb_engine::Dialog<'_>| {
            swb_engine::DialogAnswer::default()
        })));
        value(
            &mut page,
            "document.getElementById('a').oninput=()=>alert(1); 1",
        );
        press(&mut page, 28.0, 10.0);
        assert_eq!(said(&mut page), "input10Event");
        page.mouse_move(148.0, 10.0);
        page.mouse_move(100.0, 10.0);
        assert_eq!(said(&mut page), "change10Event");
    });
}

#[test]
fn direction_padding_steps_and_disabled() {
    on_page_thread(|| {
        let mut page = open(true);
        for (y, x, expected) in [
            (30.0, 28.0, "input90Event change90Event"),
            (50.0, 28.0, ""),
            // The content box is as wide as the thumb: it cannot move.
            (70.0, 28.0, ""),
            (90.0, 190.0, "input20Event change20Event"),
        ] {
            press(&mut page, x, y);
            page.mouse_up(x, y, MouseButton::Primary);
            assert_eq!(said(&mut page), expected, "{y}");
        }
    });
}

#[test]
fn keys_step_the_value() {
    on_page_thread(|| {
        let mut page = open(true);
        value(&mut page, "document.getElementById('a').focus(); 1");
        for (key, expected) in [
            (Key::ArrowRight, "input51Event change51Event"),
            (Key::ArrowDown, "input50Event change50Event"),
            (Key::PageUp, "input60Event change60Event"),
            (Key::Home, "input0Event change0Event"),
            (Key::ArrowLeft, ""),
            (Key::End, "input100Event change100Event"),
            (Key::Character("7".to_owned()), ""),
            (Key::Backspace, ""),
            (Key::Enter, "submit"),
        ] {
            page.key_down(&key, Modifiers::NONE);
            assert_eq!(said(&mut page), expected, "{key:?}");
        }
        page.insert_text("5");
        value(&mut page, "document.getElementById('b').focus(); 1");
        page.key_down(&Key::ArrowRight, Modifiers::NONE);
        assert_eq!(said(&mut page), "input49Event change49Event");
        value(&mut page, "document.getElementById('e').focus(); 1");
        page.key_down(&Key::ArrowUp, Modifiers::NONE);
        assert_eq!(said(&mut page), "input20Event change20Event");
    });
}

#[test]
fn a_slider_moves_without_scripts() {
    on_page_thread(|| {
        let mut page = open(false);
        press(&mut page, 28.0, 10.0);
        page.mouse_move(48.0, 10.0);
        page.mouse_up(48.0, 10.0, MouseButton::Primary);
        let slider = node(&page, "a");
        assert_eq!(page.control_value(slider).as_deref(), Some("20"));
    });
}
