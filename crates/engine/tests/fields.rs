//! Number, date and time and color fields under the pointer and the keys (ADR 0195). swb
//! has their parts on macOS only. The expectations are what Chrome 159 does there.
#![cfg(target_os = "macos")]

mod common;

use std::sync::Arc;
use std::time::Duration;

use common::{OnePage, center, new_page, node, on_page_thread, value};
use swb_engine::{
    DatePicker, JsonForm, Key, Modifiers, MouseButton, Page, Picked, PickerKind, PickerRequest,
    Size,
};

/// `LOG` has the events, `said()` takes them.
const PAGE: &str = "<!DOCTYPE html><style>body{margin:0}\
input,iframe{display:block;margin:0;width:200px;height:20px;box-sizing:border-box;border:0}</style>\
<form><input id=n type=number value=5 min=1 max=7 required><input id=any type=number step=any>\
<input id=fixed type=number value=5 readonly><input id=off type=number value=5 disabled>\
<input id=d type=date required><input id=t type=time value=13:05><input id=m type=month>\
<input id=r type=date value=2026-12-30 readonly><input id=c type=color value='#102030'>\
<input id=last><button>send</button><label id=l for=c>color</label></form>\
<iframe id=frame srcdoc='<style>body{margin:0}</style><input id=in type=date value=2020-02-29>'></iframe>\
<script>LOG=[];for(const t of ['beforeinput','input','change','click','mouseup'])\
addEventListener(t,e=>LOG.push(t+':'+(e.target.value??'')+(e.data!=null?'='+e.data:'')));\
document.querySelector('form').onsubmit=e=>{LOG.push('submit');e.preventDefault()};\
said=()=>LOG.splice(0).join(' ')</script>";

fn open(javascript: bool) -> Page {
    let mut page = new_page(Arc::new(OnePage::new(PAGE)), 2, Size::new(800.0, 600.0));
    page.set_javascript(javascript);
    page.set_shows_pickers(true);
    page.navigate(common::CASE_PAGE.parse().expect("a URL"));
    assert!(page.wait_until_loaded(Duration::from_secs(20)));
    page
}

fn said(page: &mut Page) -> String {
    text(page, "said()")
}

fn text(page: &mut Page, script: &str) -> String {
    value(page, script).trim_matches('"').to_owned()
}

fn focus(page: &mut Page, id: &str) {
    value(page, &format!("document.getElementById('{id}').focus(); 1"));
}

fn key(page: &mut Page, key: &Key) {
    page.key_down(key, Modifiers::NONE);
}

fn keys(page: &mut Page, text: &str) {
    for c in text.chars() {
        key(page, &Key::Character(c.to_string()));
    }
}

fn press(page: &mut Page, (x, y): (f32, f32)) {
    page.mouse_move(x, y);
    page.mouse_down(x, y, MouseButton::Primary, Modifiers::NONE, 1);
}

fn click(page: &mut Page, (x, y): (f32, f32)) {
    press(page, (x, y));
    page.mouse_up(x, y, MouseButton::Primary);
}

/// The arrows of the number field `id`: the middle of the upper and of the lower one.
fn arrows(page: &mut Page, id: &str) -> [(f32, f32); 2] {
    let element = node(page, id);
    let rect = page.element_box(element).expect("a box");
    let x = rect.x + rect.width - 8.0;
    [0.3, 0.7].map(|y| (x, rect.y + rect.height * y))
}

/// The icon of the date field `id`.
fn icon(page: &mut Page, id: &str) -> (f32, f32) {
    let element = node(page, id);
    let rect = page.element_box(element).expect("a box");
    (rect.x + rect.width - 10.0, rect.y + rect.height / 2.0)
}

#[test]
fn arrow_keys_step_a_number() {
    on_page_thread(|| {
        let mut page = open(true);
        focus(&mut page, "n");
        key(&mut page, &Key::ArrowUp);
        assert_eq!(said(&mut page), "beforeinput:5=6 input:6 change:6");
        key(&mut page, &Key::ArrowUp);
        said(&mut page);
        key(&mut page, &Key::ArrowUp);
        assert_eq!(said(&mut page), "", "at the maximum");
        page.key_down(
            &Key::ArrowDown,
            Modifiers {
                shift: true,
                ..Modifiers::NONE
            },
        );
        assert_eq!(said(&mut page), "beforeinput:7=6 input:6 change:6");
        // The caret is at the end after a step.
        page.insert_text("5");
        assert_eq!(text(&mut page, "document.getElementById('n').value"), "65");

        focus(&mut page, "any");
        said(&mut page);
        key(&mut page, &Key::ArrowDown);
        assert_eq!(said(&mut page), "beforeinput:=-1 input:-1 change:-1");
        for id in ["fixed", "off"] {
            focus(&mut page, id);
            key(&mut page, &Key::ArrowUp);
            assert_eq!(said(&mut page), "", "{id}");
        }
        value(
            &mut page,
            "document.getElementById('n').onbeforeinput=e=>e.preventDefault(); 1",
        );
        focus(&mut page, "n");
        key(&mut page, &Key::ArrowDown);
        assert_eq!(said(&mut page), "beforeinput:65=7", "the listener kept it");
    });
}

#[test]
fn the_arrows_of_a_number_step_while_they_are_held() {
    on_page_thread(|| {
        let mut page = open(true);
        let [up, down] = arrows(&mut page, "any");
        press(&mut page, up);
        assert_eq!(said(&mut page), "beforeinput:=1 input:1");
        assert_eq!(text(&mut page, "document.activeElement.id"), "any");
        page.run_event_loop(Duration::from_millis(480), Duration::from_secs(5));
        assert_eq!(said(&mut page), "");
        page.run_event_loop(Duration::from_millis(100), Duration::from_secs(5));
        let steps = said(&mut page);
        assert!(steps.starts_with("beforeinput:1=2 input:2"), "{steps}");
        // Beside the arrow, it waits.
        page.mouse_move(down.0, down.1);
        page.run_event_loop(Duration::from_millis(200), Duration::from_secs(5));
        assert_eq!(said(&mut page), "");
        let now = text(&mut page, "document.getElementById('any').value");
        page.mouse_up(down.0, down.1, MouseButton::Primary);
        assert_eq!(
            said(&mut page),
            format!("mouseup:{now} change:{now} click:{now}")
        );
        page.run_event_loop(Duration::from_millis(700), Duration::from_secs(5));
        assert_eq!(said(&mut page), "", "the button is up");

        // At the limit, a press changes nothing.
        value(&mut page, "document.getElementById('n').value=7; 1");
        let [up, down] = arrows(&mut page, "n");
        click(&mut page, up);
        assert_eq!(said(&mut page), "mouseup:7 click:7");
        click(&mut page, down);
        assert_eq!(
            said(&mut page),
            "beforeinput:7=6 input:6 mouseup:6 change:6 click:6"
        );
        for id in ["fixed", "off"] {
            let [up, _] = arrows(&mut page, id);
            click(&mut page, up);
            assert!(!said(&mut page).contains("input"), "{id}");
        }
    });
}

#[test]
fn the_page_can_take_the_number_away_from_a_held_arrow() {
    on_page_thread(|| {
        let mut page = open(true);
        value(
            &mut page,
            "a=document.getElementById('any'); a.oninput=()=>a.remove(); 1",
        );
        let [up, _] = arrows(&mut page, "any");
        press(&mut page, up);
        page.run_event_loop(Duration::from_millis(800), Duration::from_secs(5));
        page.mouse_up(up.0, up.1, MouseButton::Primary);
        assert_eq!(text(&mut page, "a.value"), "1");
    });
}

#[test]
fn digits_and_arrows_fill_the_parts_of_a_date() {
    on_page_thread(|| {
        let mut page = open(true);
        focus(&mut page, "d");
        keys(&mut page, "12");
        keys(&mut page, "3");
        assert_eq!(said(&mut page), "", "no value yet");
        assert_eq!(
            text(
                &mut page,
                "(v=>[v.badInput,v.valueMissing])(document.getElementById('d').validity).join()"
            ),
            "true,true"
        );
        // 3 can be the first digit of 30 and 31.
        keys(&mut page, "02026");
        assert_eq!(
            said(&mut page),
            "input:0002-12-30 change:0002-12-30 input:0020-12-30 change:0020-12-30 \
             input:0202-12-30 change:0202-12-30 input:2026-12-30 change:2026-12-30"
        );
        key(&mut page, &Key::ArrowLeft);
        key(&mut page, &Key::ArrowUp);
        assert_eq!(said(&mut page), "input:2026-12-31 change:2026-12-31");
        key(&mut page, &Key::ArrowUp);
        assert_eq!(said(&mut page), "input:2026-12-01 change:2026-12-01");
        key(&mut page, &Key::ArrowLeft);
        key(&mut page, &Key::Backspace);
        assert_eq!(said(&mut page), "input: change:");
        key(&mut page, &Key::Delete);
        assert_eq!(said(&mut page), "");
        key(&mut page, &Key::ArrowDown);
        assert_eq!(said(&mut page), "input:2026-12-01 change:2026-12-01");
        key(&mut page, &Key::Enter);
        assert_eq!(said(&mut page), "click: submit");

        // A date that no month has.
        key(&mut page, &Key::ArrowRight);
        key(&mut page, &Key::ArrowDown);
        assert_eq!(said(&mut page), "input:2026-12-31 change:2026-12-31");
        key(&mut page, &Key::ArrowLeft);
        key(&mut page, &Key::ArrowDown);
        assert_eq!(said(&mut page), "input: change:", "2026-11-31");
        assert_eq!(
            text(&mut page, "document.getElementById('d').validity.badInput"),
            "true"
        );
    });
}

#[test]
fn tab_goes_through_the_parts_and_on() {
    on_page_thread(|| {
        let mut page = open(true);
        let active = "document.activeElement.id";
        focus(&mut page, "d");
        key(&mut page, &Key::Tab);
        key(&mut page, &Key::Tab);
        assert_eq!(text(&mut page, active), "d");
        key(&mut page, &Key::Tab);
        assert_eq!(text(&mut page, active), "t");
        // The hour, the minute and the half of the day.
        key(&mut page, &Key::ArrowUp);
        assert_eq!(said(&mut page), "input:14:05 change:14:05");
        key(&mut page, &Key::Tab);
        key(&mut page, &Key::Tab);
        key(&mut page, &Key::ArrowUp);
        assert_eq!(said(&mut page), "input:02:05 change:02:05");
        keys(&mut page, "p");
        assert_eq!(said(&mut page), "input:14:05 change:14:05");
        key(&mut page, &Key::Tab);
        assert_eq!(text(&mut page, active), "m");
        // Back: the last part of the field before.
        let back = Modifiers {
            shift: true,
            ..Modifiers::NONE
        };
        page.key_down(&Key::Tab, back);
        assert_eq!(text(&mut page, active), "t");
        key(&mut page, &Key::ArrowDown);
        assert_eq!(said(&mut page), "input:02:05 change:02:05");
        page.key_down(&Key::Tab, back);
        page.key_down(&Key::Tab, back);
        page.key_down(&Key::Tab, back);
        assert_eq!(text(&mut page, active), "d");
    });
}

#[test]
fn a_press_on_a_part_makes_it_the_active_one() {
    on_page_thread(|| {
        let mut page = open(true);
        value(
            &mut page,
            "document.getElementById('d').value='2026-05-20'; 1",
        );
        let element = node(&page, "d");
        let rect = page.element_box(element).expect("a box");
        let y = rect.y + rect.height / 2.0;
        // The parts from the left: the month, the day and the year.
        let mut seen = Vec::new();
        for step in 0..12u8 {
            click(&mut page, (rect.x + 4.0 + f32::from(step) * 8.0, y));
            said(&mut page);
            key(&mut page, &Key::ArrowUp);
            let after = said(&mut page);
            key(&mut page, &Key::ArrowDown);
            let back = said(&mut page);
            assert_eq!(back, "input:2026-05-20 change:2026-05-20");
            if seen.last() != Some(&after) {
                seen.push(after);
            }
        }
        let expected = ["2026-06-20", "2026-05-21", "2027-05-20"];
        assert_eq!(seen, expected.map(|v| format!("input:{v} change:{v}")));
        // Beside the parts, the active one stays; a new focus starts at the first.
        click(&mut page, (rect.x + 150.0, y));
        key(&mut page, &Key::ArrowUp);
        assert!(said(&mut page).contains("2027"));
        focus(&mut page, "last");
        click(&mut page, (rect.x + 150.0, y));
        key(&mut page, &Key::ArrowUp);
        assert!(said(&mut page).contains("2027-06-20"));
    });
}

#[test]
fn a_fixed_date_and_one_that_a_script_writes() {
    on_page_thread(|| {
        let mut page = open(true);
        focus(&mut page, "r");
        for k in [
            Key::ArrowUp,
            Key::Backspace,
            Key::ArrowRight,
            Key::ArrowDown,
        ] {
            key(&mut page, &k);
        }
        keys(&mut page, "5 ");
        assert_eq!(said(&mut page), "");
        assert_eq!(page.take_picker_request(), None);
        key(&mut page, &Key::Tab);
        assert_eq!(text(&mut page, "document.activeElement.id"), "r");

        // A script that writes the empty value of a half filled field empties it.
        focus(&mut page, "d");
        keys(&mut page, "12");
        value(&mut page, "document.getElementById('d').value=''; 1");
        assert_eq!(
            text(&mut page, "document.getElementById('d').validity.badInput"),
            "false"
        );
        // The active part stays.
        value(
            &mut page,
            "document.getElementById('d').value='2020-02-03'; 1",
        );
        key(&mut page, &Key::ArrowUp);
        assert_eq!(said(&mut page), "input:2020-02-04 change:2020-02-04");
    });
}

fn date(request: Option<PickerRequest>) -> DatePicker {
    match request.map(|r| r.kind) {
        Some(PickerKind::Date(date)) => date,
        other => panic!("no panel for a date: {other:?}"),
    }
}

/// A click beside the fields: a script may open a panel then.
fn touch(page: &mut Page) {
    click(page, (700.0, 500.0));
    said(page);
}

/// A script opens the panel of the field `id`. The number of the request.
fn ask(page: &mut Page, id: &str) -> u32 {
    touch(page);
    value(
        page,
        &format!("document.getElementById('{id}').showPicker(); 1"),
    );
    assert!(!page.take_picker_end(), "{id}: the panel was not taken yet");
    let request = page.take_picker_request().expect("a panel");
    assert!(!page.take_picker_end(), "{id}");
    request.id
}

/// 2026-12-30.
const DAY: f64 = 1_798_588_800_000.0;

#[test]
fn the_panel_of_a_date() {
    on_page_thread(|| {
        let mut page = open(true);
        value(
            &mut page,
            "d=document.getElementById('d'); d.min='2026-01-01'; d.max='2026-12-31'; 1",
        );
        let at = icon(&mut page, "d");
        click(&mut page, at);
        let request = page.take_picker_request().expect("a panel");
        assert!((request.rect.y - 80.0).abs() < 0.1, "{request:?}");
        let id = request.id;
        assert_eq!(
            date(Some(request)),
            DatePicker {
                day: true,
                time: false,
                value: None,
                min: Some(1_767_225_600_000.0),
                max: Some(1_798_675_200_000.0),
            }
        );
        said(&mut page);
        page.give_picked(id, Picked::Time(DAY + 5_000_000.0));
        assert_eq!(said(&mut page), "input:2026-12-30 change:2026-12-30");
        page.give_picked(id, Picked::Time(DAY));
        assert_eq!(said(&mut page), "", "the same day");
        page.give_picked(id, Picked::Nothing);
        assert_eq!(said(&mut page), "input: change:");
        page.give_picked(id, Picked::Closed);
        page.give_picked(id, Picked::Time(DAY));
        assert_eq!(said(&mut page), "", "the panel is closed");

        // Space opens it too, and for a time it has no day.
        focus(&mut page, "t");
        keys(&mut page, " ");
        let request = page.take_picker_request().expect("a panel");
        let id = request.id;
        let panel = date(Some(request));
        assert_eq!((panel.day, panel.time), (false, true));
        assert_eq!(panel.value, Some(47_100_000.0));
        page.give_picked(id, Picked::Time(3_661_000.0));
        assert_eq!(said(&mut page), "input:01:01 change:01:01");

        focus(&mut page, "m");
        keys(&mut page, " ");
        let request = page.take_picker_request().expect("a panel");
        let id = request.id;
        assert_eq!(date(Some(request)).value, None);
        page.give_picked(id, Picked::Time(DAY));
        assert_eq!(said(&mut page), "input:2026-12 change:2026-12");
        keys(&mut page, " ");
        let first = 1_796_083_200_000.0;
        assert_eq!(date(page.take_picker_request()).value, Some(first));
    });
}

#[test]
fn the_panel_of_a_color() {
    on_page_thread(|| {
        let mut page = open(true);
        let element = node(&page, "c");
        let at = center(page.element_box(element).expect("a box"));
        click(&mut page, at);
        assert_eq!(said(&mut page), "mouseup:#102030 click:#102030");
        let request = page.take_picker_request().expect("a panel");
        let id = request.id;
        assert_eq!(request.kind, PickerKind::Color([0x10, 0x20, 0x30]));
        page.give_picked(id, Picked::Color([1, 2, 3]));
        page.give_picked(id, Picked::Color([1, 2, 4]));
        page.give_picked(id, Picked::Color([1, 2, 4]));
        assert_eq!(said(&mut page), "input:#010203 input:#010204");
        page.give_picked(id, Picked::Closed);
        assert_eq!(said(&mut page), "change:#010204");
        page.give_picked(id, Picked::Closed);
        assert_eq!(said(&mut page), "");

        // Its label, the keys and `showPicker()`.
        let label = node(&page, "l");
        let at = center(page.element_box(label).expect("a box"));
        click(&mut page, at);
        assert!(page.take_picker_request().is_some(), "the label");
        focus(&mut page, "c");
        key(&mut page, &Key::Character(" ".to_owned()));
        page.key_up(&Key::Character(" ".to_owned()), Modifiers::NONE);
        assert!(page.take_picker_request().is_some(), "space");
        let id = ask(&mut page, "c");
        value(&mut page, "document.getElementById('c').disabled = true; 1");
        page.give_picked(id, Picked::Color([9, 9, 9]));
        click(&mut page, at);
        assert_eq!(page.take_picker_request(), None);
        assert_eq!(
            text(&mut page, "document.getElementById('c').value"),
            "#010204"
        );
        // Not where nothing shows panels.
        page.set_shows_pickers(false);
        touch(&mut page);
        value(&mut page, "document.getElementById('d').showPicker(); 1");
        assert_eq!(page.take_picker_request(), None);
    });
}

/// A page cannot open panels again and again.
#[test]
fn a_panel_needs_an_action_of_the_user() {
    on_page_thread(|| {
        let mut page = open(true);
        // `Page::evaluate` counts as an action of the user.
        let opens = |page: &mut Page| {
            page.evaluate_internal("document.getElementById('c').click()", JsonForm::Strict);
            page.take_picker_request().is_some()
        };
        assert!(!opens(&mut page), "nobody touched the page");
        touch(&mut page);
        assert!(opens(&mut page));
        assert!(!opens(&mut page), "one panel for one click");
    });
}

#[test]
fn a_panel_takes_the_place_of_another() {
    on_page_thread(|| {
        let mut page = open(true);
        value(
            &mut page,
            "c=document.getElementById('c'); e=c.cloneNode(); e.id='e'; e.value='#000000'; \
             c.after(e); 1",
        );
        let first = ask(&mut page, "c");
        page.give_picked(first, Picked::Color([1, 2, 3]));
        assert_eq!(said(&mut page), "input:#010203");
        touch(&mut page);
        value(&mut page, "e.showPicker(); 1");
        let second = page.take_picker_request().expect("a panel").id;
        assert_eq!(said(&mut page), "change:#010203", "the first one is closed");
        // The front end can say so later.
        page.give_picked(first, Picked::Color([9, 9, 9]));
        page.give_picked(first, Picked::Closed);
        assert_eq!(said(&mut page), "");
        page.give_picked(second, Picked::Color([4, 5, 6]));
        page.give_picked(second, Picked::Closed);
        assert_eq!(said(&mut page), "input:#040506 change:#040506");
        assert_eq!(text(&mut page, "c.value"), "#010203");
    });
}

#[test]
fn a_panel_does_not_change_a_fixed_field() {
    on_page_thread(|| {
        let mut page = open(true);
        let id = ask(&mut page, "t");
        value(&mut page, "document.getElementById('t').readOnly=true; 1");
        page.give_picked(id, Picked::Time(3_661_000.0));
        assert_eq!(said(&mut page), "");
        // A range over midnight has no limits in the panel.
        value(
            &mut page,
            "t=document.getElementById('t'); t.readOnly=false; t.min='22:00'; t.max='06:00'; 1",
        );
        touch(&mut page);
        value(&mut page, "t.showPicker(); 1");
        let panel = date(page.take_picker_request());
        assert_eq!((panel.min, panel.max), (None, None));
    });
}

#[test]
fn a_half_filled_date_ends_with_its_type_and_its_focus() {
    on_page_thread(|| {
        let mut page = open(true);
        focus(&mut page, "d");
        keys(&mut page, "12");
        let bad = "document.getElementById('d').validity.badInput";
        assert_eq!(text(&mut page, bad), "true");
        value(&mut page, "document.getElementById('d').type='month'; 1");
        assert_eq!(text(&mut page, bad), "false");
        value(&mut page, "document.getElementById('d').type='date'; 1");
        assert_eq!(text(&mut page, bad), "false");

        // A typed 0 becomes the least number when the user leaves the field.
        value(
            &mut page,
            "d=document.getElementById('d'); d.value='2026-05-20'; \
             d.onblur=()=>LOG.push('blur:'+d.value); 1",
        );
        click(&mut page, (3.0, 90.0));
        said(&mut page);
        keys(&mut page, "0");
        assert_eq!(said(&mut page), "input: change:");
        click(&mut page, (700.0, 500.0));
        assert_eq!(
            said(&mut page),
            "input:2026-01-20 change:2026-01-20 blur:2026-01-20 mouseup: click:"
        );

        // Not in a field that a script fixed in between.
        click(&mut page, (3.0, 90.0));
        said(&mut page);
        keys(&mut page, "0");
        assert_eq!(said(&mut page), "input: change:");
        value(&mut page, "d.readOnly=true; 1");
        click(&mut page, (700.0, 500.0));
        assert_eq!(said(&mut page), "blur: mouseup: click:");
    });
}

#[test]
fn arrows_that_a_page_hides_do_not_step() {
    on_page_thread(|| {
        let mut page = open(true);
        for hidden in ["visibility:hidden", "pointer-events:none", "display:none"] {
            value(
                &mut page,
                &format!(
                    "s=document.createElement('style'); \
                     s.textContent='input::-webkit-inner-spin-button{{{hidden}}}'; \
                     document.head.append(s); 1"
                ),
            );
            let [up, _] = arrows(&mut page, "n");
            click(&mut page, up);
            assert_eq!(said(&mut page), "mouseup:5 click:5", "{hidden}");
            value(&mut page, "s.remove(); 1");
        }
        let [up, _] = arrows(&mut page, "n");
        click(&mut page, up);
        assert!(said(&mut page).contains("input:6"));
    });
}

/// The front end closes a panel whose field is gone.
#[test]
fn a_panel_ends_with_its_field() {
    on_page_thread(|| {
        let mut page = open(true);
        let change = |page: &mut Page, script: &str| {
            value(page, &format!("{script}; 1"));
            page.take_picker_end()
        };
        assert!(!page.take_picker_end(), "no panel");

        // The panel of a date is at its field, the one of a color has its own place.
        let id = ask(&mut page, "d");
        assert!(!change(&mut page, "document.body.style.height = '3000px'"));
        assert!(change(&mut page, "scrollTo(0, 40)"));
        assert!(!page.take_picker_end(), "once");
        page.give_picked(id, Picked::Time(DAY));
        assert_eq!(text(&mut page, "document.getElementById('d').value"), "");
        let id = ask(&mut page, "c");
        assert!(!change(&mut page, "scrollTo(0, 0)"));
        page.give_picked(id, Picked::Color([1, 2, 3]));
        said(&mut page);
        assert!(change(
            &mut page,
            "document.getElementById('c').type = 'text'"
        ));
        assert_eq!(said(&mut page), "change:#010203");

        for end in [
            "readOnly = true",
            "disabled = true",
            "style.display = 'none'",
            "remove()",
        ] {
            ask(&mut page, "t");
            assert!(
                change(&mut page, &format!("document.getElementById('t').{end}")),
                "{end}"
            );
            value(
                &mut page,
                "t = document.getElementById('t'); if (t) { t.readOnly = t.disabled = false; t.style.display = '' } 1",
            );
        }
        ask(&mut page, "m");
        page.navigate(common::CASE_PAGE.parse().expect("a URL"));
        assert!(page.wait_until_loaded(Duration::from_secs(20)));
        assert!(page.take_picker_end(), "another page");
    });
}

/// Where the window of an input method goes (`Page::caret_area`).
#[test]
fn the_caret_of_a_field_has_its_place_in_the_page() {
    on_page_thread(|| {
        let mut page = open(true);
        focus(&mut page, "last");
        page.insert_text("a");
        let last = node(&page, "last");
        let field = page.element_box(last).expect("a box");
        let caret = page.caret_area().expect("a caret");
        assert!(field.y <= caret.y, "{field:?} {caret:?}");
        assert!(
            caret.y + caret.height <= field.y + field.height,
            "{caret:?}"
        );
    });
}

#[test]
fn a_field_in_a_frame() {
    on_page_thread(|| {
        let mut page = open(true);
        let frame = node(&page, "frame");
        let rect = page.element_box(frame).expect("a box");
        // The field has its own width in the frame.
        let y = rect.y + 10.0;
        let hit = (0..40u8)
            .map(|step| (rect.x + 60.0 + f32::from(step) * 3.0, y))
            .find_map(|at| {
                click(&mut page, at);
                page.take_picker_request()
            });
        let request = hit.expect("the icon in the frame");
        assert!((request.rect.y - rect.y).abs() < 0.1, "{request:?}");
        let id = request.id;
        assert_eq!(date(Some(request)).value, Some(1_582_934_400_000.0));
        page.give_picked(id, Picked::Time(DAY));
        assert_eq!(
            text(
                &mut page,
                "document.getElementById('frame').contentDocument.getElementById('in').value"
            ),
            "2026-12-30"
        );
    });
}

#[test]
fn the_fields_work_without_scripts() {
    on_page_thread(|| {
        let mut page = open(false);
        let [up, _] = arrows(&mut page, "any");
        click(&mut page, up);
        let number = node(&page, "any");
        assert_eq!(page.control_value(number).as_deref(), Some("1"));
        let at = icon(&mut page, "d");
        click(&mut page, at);
        let id = page.take_picker_request().expect("a panel").id;
        page.give_picked(id, Picked::Time(DAY));
        key(&mut page, &Key::ArrowUp);
        let field = node(&page, "d");
        assert_eq!(page.control_value(field).as_deref(), Some("2026-01-30"));
    });
}

#[test]
fn the_button_of_a_file_field_has_a_style() {
    const PAGE: &str = "<!DOCTYPE html><style>#c::file-selector-button{color:red;padding:4px 9px}\
.big::file-selector-button{font-size:2em}</style><input type=file id=a><input type=file id=b disabled>\
<input type=file id=c><input type=file id=d class=big style='font-size:20px'><input id=e>";
    // The color of the border is that of all buttons of swb (`ua.css`), not Chrome's.
    const STYLE: &str = "[...'abcde'].map(id=>{const s=getComputedStyle(document.getElementById(id),\
'::file-selector-button');return ['display','color','backgroundColor','paddingLeft','paddingTop',\
'marginRight','fontSize','whiteSpace','textAlign'].map(k=>s[k]).join('|')}).join(' / ')";
    on_page_thread(|| {
        let mut page = new_page(Arc::new(OnePage::new(PAGE)), 1, Size::new(800.0, 600.0));
        page.set_javascript(true);
        page.navigate(common::CASE_PAGE.parse().expect("a URL"));
        assert!(page.wait_until_loaded(Duration::from_secs(20)));
        let styles = text(&mut page, STYLE);
        let button =
            "inline-block|rgb(0, 0, 0)|rgb(239, 239, 239)|6px|1px|4px|13.3333px|nowrap|center";
        let want = [
            button.to_owned(),
            button
                .replace("(0, 0, 0)", "a(16, 16, 16, 0.3)")
                .replace("(239, 239, 239)", "a(239, 239, 239, 0.3)"),
            button
                .replace("(0, 0, 0)", "(255, 0, 0)")
                .replace("6px|1px", "9px|4px"),
            button.replace("13.3333px", "40px"),
            "inline|rgb(0, 0, 0)|rgba(0, 0, 0, 0)|0px|0px|0px|13.3333px|normal|start".to_owned(),
        ];
        assert_eq!(styles.split(" / ").collect::<Vec<_>>(), want);
    });
}
