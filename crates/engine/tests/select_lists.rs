//! The lists of drop-down selects (`page/choices.rs`): what opens one, its lines, and
//! what the choice of the user does.

// Test helpers outside `#[test]` functions unwrap too.
#![allow(clippy::unwrap_used)]

use std::sync::Arc;
use std::time::Duration;

use swb_engine::{ChoiceItem, ChoiceRequest, Key, Modifiers, MouseButton, Page, Size};

mod common;
use common::{OnePage, center, new_page, node, on_page_thread, value};

const PAGE: &str = "<!DOCTYPE html><style>body{margin:0}select,iframe{display:block;height:30px;\
width:200px;border:0}</style>\
<select id=one><option>a<option value=2 selected>  b\n c <option disabled>d<hr>\
<optgroup label='The group'><option id=e>e<option hidden>f</optgroup>\
<optgroup label=no disabled><option>g</optgroup></select>\
<select id=many multiple><option selected>x<option>y</select>\
<select id=off disabled><option>z</select><select id=none></select>\
<select id=kept onmousedown='event.preventDefault()'><option>k</select>\
<iframe id=frame srcdoc='<style>body{margin:0}select{height:20px;margin:5px}</style>\
<select id=in><option>1<option>2</select>'></iframe>\
<script>const seen = []; for (const kind of ['input', 'change', 'click', 'mouseup'])\
 addEventListener(kind, e => seen.push([e.target.id, kind, e.target.value].join()));</script>";

fn open(javascript: bool) -> Page {
    let mut page = new_page(Arc::new(OnePage::new(PAGE)), 2, Size::new(800.0, 600.0));
    page.set_javascript(javascript);
    page.set_shows_choices(true);
    page.navigate(common::CASE_PAGE.parse().unwrap());
    assert!(page.wait_until_loaded(Duration::from_secs(20)));
    page.set_evaluation_activation(false);
    page
}

fn press_at(page: &mut Page, (x, y): (f32, f32)) -> Option<ChoiceRequest> {
    page.mouse_move(x, y);
    page.mouse_down(x, y, MouseButton::Primary, Modifiers::NONE, 1);
    page.take_choice_request()
}

fn press(page: &mut Page, id: &str) -> Option<ChoiceRequest> {
    let element = node(page, id);
    let at = center(page.element_box(element).unwrap());
    press_at(page, at)
}

fn option(index: usize, label: &str, enabled: bool, selected: bool, grouped: bool) -> ChoiceItem {
    ChoiceItem::Option {
        index,
        label: label.to_owned(),
        enabled,
        selected,
        grouped,
    }
}

#[test]
fn a_press_opens_the_list_and_the_choice_changes_the_select() {
    on_page_thread(|| {
        for javascript in [true, false] {
            let mut page = open(javascript);
            let list = press(&mut page, "one").unwrap();
            let rect = (list.rect.x, list.rect.y, list.rect.width, list.rect.height);
            assert_eq!(rect, (0.0, 0.0, 200.0, 30.0));
            assert_eq!(
                list.items,
                [
                    option(0, "a", true, false, false),
                    option(1, "b c", true, true, false),
                    option(2, "d", false, false, false),
                    ChoiceItem::Separator,
                    ChoiceItem::Group("The group".to_owned()),
                    option(3, "e", true, false, true),
                    ChoiceItem::Group("no".to_owned()),
                    option(5, "g", false, false, true),
                ]
            );
            page.give_choice(Some(3));
            let element = node(&page, "one");
            let text = page.document_state().unwrap().control_value(element);
            assert_eq!(text.as_deref(), Some("e"), "{javascript}");
            if !javascript {
                continue;
            }
            assert_eq!(
                value(&mut page, "seen.join(' ')"),
                "\"one,input,e one,change,e\""
            );
            page.mouse_up(100.0, 15.0, MouseButton::Primary);
            // The same option, and no option.
            for choice in [Some(3), None] {
                assert!(press(&mut page, "one").is_some());
                page.give_choice(choice);
                page.mouse_up(100.0, 15.0, MouseButton::Primary);
            }
            assert_eq!(
                value(&mut page, "seen.slice(2).join(' ')"),
                "\"one,mouseup,e one,click,e one,mouseup,e one,click,e one,mouseup,e one,click,e\""
            );
        }
    });
}

#[test]
fn a_select_with_multiple_turns_options_on_and_off() {
    on_page_thread(|| {
        let mut page = open(true);
        let picked = "Array.from(many.selectedOptions, o => o.value).join()";
        for (choice, want) in [(1, "\"x,y\""), (0, "\"y\"")] {
            assert!(press(&mut page, "many").is_some());
            page.give_choice(Some(choice));
            assert_eq!(value(&mut page, picked), want);
        }
    });
}

#[test]
fn keys_and_scripts_open_lists_and_some_selects_have_none() {
    on_page_thread(|| {
        let mut page = open(true);
        for id in ["off", "none", "kept"] {
            assert_eq!(press(&mut page, id), None, "{id}");
        }
        page.focus(Some(node(&page, "one")), true);
        for (key, opens) in [
            (Key::Character(" ".into()), true),
            (Key::ArrowDown, true),
            (Key::ArrowUp, true),
            (Key::Enter, false),
        ] {
            page.key_down(&key, Modifiers::NONE);
            assert_eq!(page.take_choice_request().is_some(), opens, "{key:?}");
            page.give_choice(None);
        }
        assert_eq!(value(&mut page, "one.value"), "\"2\"");
        let shortcut = Modifiers {
            meta: true,
            ..Modifiers::NONE
        };
        page.key_down(&Key::ArrowDown, shortcut);
        assert_eq!(page.take_choice_request(), None, "a shortcut");
        let _ = value(&mut page, "one.showPicker(); 1");
        assert!(page.take_choice_request().is_some(), "after a key");
        assert_eq!(
            value(
                &mut page,
                "try { off.showPicker() } catch (e) { e.name + ': ' + e.message }"
            ),
            "\"InvalidStateError: Failed to execute 'showPicker' on 'HTMLSelectElement': \
             HTMLSelectElement::showPicker() cannot be used on immutable controls.\""
        );
        // Without a front end that shows lists the arrows select.
        page.set_shows_choices(false);
        page.key_down(&Key::ArrowUp, Modifiers::NONE);
        assert_eq!(page.take_choice_request(), None);
        assert_eq!(value(&mut page, "one.value"), "\"a\"");
    });
}

#[test]
fn a_frame_of_another_origin_shows_no_picker() {
    const FRAME: &str = "<!DOCTYPE html><iframe sandbox=allow-scripts srcdoc=\"\
<select id=s><option>1</select><input id=t><input id=f type=file><input id=x disabled><script>\
for (const e of [s, t, f, x]) try { e.showPicker() } catch (e) { \
parent.postMessage(e.name + ': ' + e.message, '*') }</script>\"></iframe>\
<script>const seen = []; onmessage = e => seen.push(e.data)</script>";
    on_page_thread(|| {
        let mut page = new_page(Arc::new(OnePage::new(FRAME)), 2, Size::new(800.0, 600.0));
        page.set_javascript(true);
        page.navigate(common::CASE_PAGE.parse().unwrap());
        assert!(page.wait_until_loaded(Duration::from_secs(20)));
        common::pump_for(&mut page, Duration::from_millis(100));
        let error = |interface: &str, why: &str| {
            format!("Failed to execute 'showPicker' on '{interface}': {why}")
        };
        let frame = "showPicker() called from cross-origin iframe.";
        let click = "HTMLInputElement::showPicker() requires user activation.";
        let want = [
            ("SecurityError", "HTMLSelectElement", frame),
            ("SecurityError", "HTMLInputElement", frame),
            ("NotAllowedError", "HTMLInputElement", click),
            ("SecurityError", "HTMLInputElement", frame),
        ]
        .map(|(name, interface, why)| format!("{name}: {}", error(interface, why)));
        assert_eq!(
            value(&mut page, "seen.join('|')"),
            format!("\"{}\"", want.join("|"))
        );
    });
}

#[test]
fn the_list_of_a_select_in_a_frame_is_over_it() {
    on_page_thread(|| {
        let mut page = open(true);
        let frame = page.element_box(node(&page, "frame")).unwrap();
        let list = press_at(&mut page, (frame.x + 20.0, frame.y + 15.0)).unwrap();
        assert_eq!((list.rect.x, list.rect.y), (frame.x + 5.0, frame.y + 5.0));
        page.give_choice(Some(1));
        assert_eq!(
            value(&mut page, "frames[0].document.getElementById('in').value"),
            "\"2\""
        );
        // The document goes away under an open list.
        assert!(press(&mut page, "one").is_some());
        page.navigate(common::CASE_PAGE.parse().unwrap());
        assert!(page.wait_until_loaded(Duration::from_secs(20)));
        page.give_choice(Some(0));
        assert_eq!(value(&mut page, "one.value"), "\"2\"");
    });
}
