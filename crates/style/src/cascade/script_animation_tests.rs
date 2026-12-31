//! Tests of the effect stack with effects of scripts (ADR 0076):
//! the values that Chromium 148 gives for the same keyframes at the same
//! times.

use std::sync::Arc;

use super::animated_tests::Fixture;
use super::test_util::{node, stylist};
use crate::animation::{
    AnimationId, AnimationOwner, AnimationRecord, Composition, Easing, FillMode, ReplaceState,
    ScriptEffect, ScriptKeyframe, Timing, parse_script_keyframes,
};
use crate::cssom::resolved::{Resolver, UsedBox, resolved_value};

/// Keyframes: (offset, composite, "name: value; name: value").
type Frames<'a> = &'a [(f64, Option<Composition>, &'a str)];

fn effect(f: &Fixture, id: &str, frames: Frames<'_>, composite: Composition) -> ScriptEffect {
    let keyframes: Vec<ScriptKeyframe> = frames
        .iter()
        .map(|&(offset, composite, text)| ScriptKeyframe {
            offset,
            easing: Easing::Linear,
            composite,
            values: text
                .split(';')
                .filter_map(|d| d.split_once(':'))
                .map(|(n, v)| (n.trim().to_owned(), v.trim().to_owned()))
                .collect(),
        })
        .collect();
    ScriptEffect {
        target: Some(AnimationOwner {
            node: node(&f.doc, id),
            pseudo: None,
        }),
        keyframes: Arc::new(parse_script_keyframes(&keyframes, None, false).set),
        composite,
        timing: Timing {
            duration: 1000.0,
            fill: FillMode::Both,
            ..Timing::default()
        },
        auto_duration: false,
    }
}

/// An animation of a script on `id`, paused at the time `at`.
fn paused(
    f: &Fixture,
    id: &str,
    frames: Frames<'_>,
    composite: Composition,
    at: f64,
) -> AnimationId {
    let effect = effect(f, id, frames, composite);
    let mut animations = f.animations.borrow_mut();
    let animation = animations
        .create_script(Some(effect), true)
        .expect("room for a record");
    animations.pause(animation).expect("pauses");
    animations
        .set_current_time(animation, Some(at))
        .expect("seeks");
    animation
}

fn read(f: &Fixture, id: &str, property: &str) -> String {
    let used = UsedBox {
        width: 100.0,
        height: 100.0,
        ..UsedBox::default()
    };
    resolved_value(
        property,
        &Resolver {
            style: f.style(id),
            used: (property == "transform").then_some(&used),
            pseudo: None,
        },
    )
}

/// The value of `property` with an effect of the value `value` over the
/// declaration `base`, with `add` and with `accumulate`.
fn composed(property: &str, base: &str, value: &str) -> (String, String) {
    let of = |composite| {
        let mut f = Fixture::new(
            "<div id=a></div>",
            &format!("#a {{ position: absolute; {property}: {base} }}"),
        );
        let text = format!("{property}: {value}");
        paused(
            &f,
            "a",
            &[(0.0, None, &text), (1.0, None, &text)],
            composite,
            500.0,
        );
        f.tick(0.0);
        read(&f, "a", property)
    };
    (of(Composition::Add), of(Composition::Accumulate))
}

#[test]
fn an_effect_of_a_script_applies_and_leaves() {
    let mut f = Fixture::new("<div id=a></div><div id=b></div>", "div { opacity: 0.5 }");
    let id = paused(
        &f,
        "a",
        &[(1.0, None, "opacity: 1")],
        Composition::Replace,
        500.0,
    );
    f.tick(0.0);
    assert_eq!(read(&f, "a", "opacity"), "0.75");
    // The sibling shares no style with it.
    assert_eq!(read(&f, "b", "opacity"), "0.5");
    f.full();
    assert_eq!(read(&f, "a", "opacity"), "0.75");
    assert_eq!(read(&f, "b", "opacity"), "0.5");
    f.animations.borrow_mut().cancel(id);
    f.tick(16.0);
    assert_eq!(read(&f, "a", "opacity"), "0.5");
    assert!(!f.animations.borrow().has_script_targets());
}

#[test]
fn add_and_accumulate_per_property() {
    let same = |property: &str, base: &str, value: &str, expected: &str| {
        let (add, accumulate) = composed(property, base, value);
        assert_eq!(add, expected, "{property}: {base} + {value}");
        assert_eq!(accumulate, expected, "{property}: {base} + {value}");
    };
    same("opacity", "0.4", "0.2", "0.6");
    same("width", "100px", "20px", "120px");
    same("rotate", "10deg", "20deg", "30deg");
    same("scale", "2", "3", "6");
    same("translate", "10px 5px", "2px", "12px 5px");
    same("z-index", "5", "3", "8");
    same("font-weight", "300", "200", "500");
    same(
        "color",
        "rgb(10, 20, 30)",
        "rgb(2, 3, 4)",
        "rgb(12, 23, 34)",
    );
    same(
        "color",
        "rgba(100, 0, 0, 0.8)",
        "rgba(0, 100, 0, 0.2)",
        "rgb(80, 20, 0)",
    );
    same("visibility", "visible", "hidden", "hidden");
    same(
        "transform",
        "translateX(10px)",
        "scale(2.5)",
        "matrix(2.5, 0, 0, 2.5, 10, 0)",
    );
    let both = |property: &str, base: &str, value: &str, add: &str, accumulate: &str| {
        let result = composed(property, base, value);
        assert_eq!(
            result,
            (add.to_owned(), accumulate.to_owned()),
            "{property}"
        );
    };
    both(
        "transform",
        "scale(2)",
        "scale(3)",
        "matrix(6, 0, 0, 6, 0, 0)",
        "matrix(4, 0, 0, 4, 0, 0)",
    );
    both(
        "transform",
        "matrix(2, 0, 0, 2, 1, 1)",
        "matrix(1, 0, 0, 1, 5, 5)",
        "matrix(2, 0, 0, 2, 11, 11)",
        "matrix(2, 0, 0, 2, 6, 6)",
    );
    both(
        "filter",
        "blur(1px)",
        "blur(3px)",
        "blur(1px) blur(3px)",
        "blur(4px)",
    );
    both(
        "filter",
        "brightness(0.5)",
        "brightness(2)",
        "brightness(0.5) brightness(2)",
        "brightness(1.5)",
    );
}

#[test]
fn a_keyframe_can_have_its_own_composite() {
    let mut f = Fixture::new("<div id=a></div>", "#a { width: 100px }");
    paused(
        &f,
        "a",
        &[
            (0.0, Some(Composition::Replace), "width: 10px"),
            (1.0, Some(Composition::Add), "width: 20px"),
        ],
        Composition::Replace,
        500.0,
    );
    f.tick(0.0);
    assert_eq!(read(&f, "a", "width"), "65px");
}

#[test]
fn effects_stack_over_each_other() {
    let mut f = Fixture::new("<div id=a></div>", "#a { opacity: 0.5 }");
    // 0.5 to 1 at 50% is 0.75; that to 0 at 50% is 0.375.
    paused(
        &f,
        "a",
        &[(1.0, None, "opacity: 1")],
        Composition::Replace,
        500.0,
    );
    paused(
        &f,
        "a",
        &[(1.0, None, "opacity: 0")],
        Composition::Replace,
        500.0,
    );
    paused(
        &f,
        "a",
        &[
            (0.0, None, "transform: translateX(0)"),
            (1.0, None, "transform: translateX(100px)"),
        ],
        Composition::Replace,
        500.0,
    );
    paused(
        &f,
        "a",
        &[
            (0.0, None, "transform: rotate(0deg)"),
            (1.0, None, "transform: rotate(90deg)"),
        ],
        Composition::Add,
        500.0,
    );
    f.tick(0.0);
    assert_eq!(read(&f, "a", "opacity"), "0.375");
    assert_eq!(
        read(&f, "a", "transform"),
        "matrix(0.707107, 0.707107, -0.707107, 0.707107, 50, 0)"
    );
}

#[test]
fn css_animations_with_implicit_keyframes_stack() {
    // Measured in Chromium 148: 0.8 to 0 at 50% is 0.4; that to 1 is 0.7.
    let mut f = Fixture::new(
        "<div id=a></div>",
        "#a { opacity: .8; animation: i1 1s linear, i2 1s linear } \
         @keyframes i1 { to { opacity: 0 } } @keyframes i2 { to { opacity: 1 } }",
    );
    f.tick(0.0);
    f.tick(500.0);
    assert_eq!(read(&f, "a", "opacity"), "0.7");
}

#[test]
fn scripts_win_over_css_animations_and_lose_to_important() {
    let mut f = Fixture::new(
        "<div id=a></div>",
        "#a { width: 7px !important; animation: k 1s linear both paused } \
         @keyframes k { from { opacity: .1; width: 1px } to { opacity: .1 } }",
    );
    paused(
        &f,
        "a",
        &[
            (0.0, None, "opacity: 0.2; width: 50px"),
            (1.0, None, "opacity: 0.2"),
        ],
        Composition::Add,
        500.0,
    );
    f.tick(0.0);
    assert_eq!(read(&f, "a", "opacity"), "0.3");
    assert_eq!(read(&f, "a", "width"), "7px");
}

#[test]
fn custom_properties_replace_flip_and_add() {
    let mut f = Fixture::new(
        "<div id=a></div>",
        "@property --l { syntax: '<length>'; inherits: true; initial-value: 0px } \
         #a { --l: 5px; --u: a; width: var(--l) }",
    );
    paused(
        &f,
        "a",
        &[
            (0.0, None, "--l: 2px; --u: b"),
            (1.0, None, "--l: 2px; --u: c"),
        ],
        Composition::Add,
        500.0,
    );
    f.tick(0.0);
    assert_eq!(read(&f, "a", "--l"), "7px");
    assert_eq!(read(&f, "a", "--u"), "c");
    assert_eq!(read(&f, "a", "width"), "7px");
}

#[test]
fn a_finished_animation_is_removed_when_another_covers_it() {
    let mut f = Fixture::new("<div id=a></div>", "#a { opacity: 0.5 }");
    let mut ids = Vec::new();
    for (value, composite) in [
        ("opacity: 0.1", Composition::Replace),
        ("opacity: 0.2", Composition::Add),
        ("opacity: 0.3; width: 3px", Composition::Replace),
    ] {
        let effect = effect(
            &f,
            "a",
            &[(0.0, None, value), (1.0, None, value)],
            composite,
        );
        let mut animations = f.animations.borrow_mut();
        let id = animations.create_script(Some(effect), true).expect("room");
        animations.play(id).expect("plays");
        ids.push(id);
    }
    f.animations.borrow_mut().persist(ids[1]);
    f.tick(0.0);
    f.tick(500.0);
    assert_eq!(read(&f, "a", "opacity"), "0.3");
    f.animations.borrow_mut().take_events();
    f.tick(1000.0);
    let state = |f: &Fixture, id| {
        f.animations
            .borrow()
            .record(id)
            .map(AnimationRecord::replace_state)
    };
    assert_eq!(state(&f, ids[0]), Some(ReplaceState::Removed));
    assert_eq!(state(&f, ids[1]), Some(ReplaceState::Persisted));
    assert_eq!(state(&f, ids[2]), Some(ReplaceState::Active));
    let names: Vec<_> = f
        .animations
        .borrow_mut()
        .take_events()
        .iter()
        .map(|e| (e.kind.as_str(), e.id))
        .collect();
    assert_eq!(
        names,
        [
            ("finish", ids[0]),
            ("finish", ids[1]),
            ("finish", ids[2]),
            ("remove", ids[0]),
        ]
    );
    assert_eq!(f.animations.borrow_mut().take_rested(), [ids[0]]);
    // Nothing runs: an idle page needs no update.
    assert_eq!(f.animations.borrow().next_time(true), None);
    // The top one goes: the persisted one shows, the removed one does not.
    f.animations.borrow_mut().cancel(ids[2]);
    f.tick(1016.0);
    assert_eq!(read(&f, "a", "opacity"), "0.7");
    f.animations.borrow_mut().persist(ids[0]);
    f.tick(1032.0);
    assert_eq!(read(&f, "a", "opacity"), "0.3");
}

#[test]
fn an_effect_without_a_styled_target_needs_no_frames() {
    let mut f = Fixture::new(
        "<div id=a></div><div id=n><b id=h></b></div>",
        "#n { display: none }",
    );
    let effect = effect(&f, "h", &[(1.0, None, "opacity: 0")], Composition::Replace);
    let id = {
        let mut animations = f.animations.borrow_mut();
        let id = animations.create_script(Some(effect), true).expect("room");
        animations.play(id).expect("plays");
        id
    };
    f.tick(0.0);
    f.full();
    super::transition_styles::sweep_animations(&f.map, &f.animations);
    assert_eq!(f.animations.borrow().next_time(true), Some(1000.0));
    // It gets a style: every frame counts.
    f.stylist = stylist(&f.doc, "");
    f.full();
    super::transition_styles::sweep_animations(&f.map, &f.animations);
    let next = f.animations.borrow().next_time(true);
    assert!(next.is_some_and(|t| t < 100.0), "{next:?}");
    // Its target left the document for another one.
    let target = node(&f.doc, "h");
    f.animations.borrow_mut().forget_target(target);
    assert_eq!(f.animations.borrow().next_time(true), Some(1000.0));
    assert_eq!(
        f.animations
            .borrow()
            .record(id)
            .and_then(AnimationRecord::target),
        None
    );
}
