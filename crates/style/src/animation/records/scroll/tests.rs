//! Tests of the animations on scroll timelines, with the numbers of Chrome 159 (probe pages with
//! a scroll container of 100 px and 500 px of content).

use super::*;
use crate::animation::easing::Easing;
use crate::animation::properties::{AnimationName, AnimationStyle};
use crate::animation::timeline::{RangeName, SubjectPlace, TimelineAxis, TimelineScroller};
use crate::animation::timing::{FillMode, Phase};
use crate::parse::ParserContext;
use swb_css::CssRule;
use swb_dom::NodeId;

/// The keyframes `body`.
fn keyframes(body: &str) -> Arc<KeyframeSet> {
    let sheet = swb_css::parse_stylesheet(&format!("@keyframes k {{ {body} }}"));
    let Some(CssRule::Keyframes(rule)) = sheet.rules.first() else {
        panic!("expected @keyframes");
    };
    Arc::new(KeyframeSet::new(rule, &ParserContext::author(None, false)))
}

/// The `animation-*` lists of one animation with `timeline` and a fill of both sides.
fn style(timeline: AnimationTimeline) -> AnimationStyle {
    let mut style = AnimationStyle::of(&crate::ComputedStyle::initial()).clone();
    style.names = Arc::from([AnimationName::Ident(Arc::from("k"))]);
    style.fill_modes = Arc::from([FillMode::Both]);
    style.timing_functions = Arc::from([Easing::Linear]);
    style.timelines = Arc::from([timeline]);
    style
}

fn scroll_timeline() -> AnimationTimeline {
    AnimationTimeline::Scroll(TimelineScroller::Nearest, TimelineAxis::Block)
}

fn view_timeline() -> AnimationTimeline {
    AnimationTimeline::View(TimelineAxis::Block, [None, None])
}

/// A record of the only entry of `style`, which plays.
fn fresh(style: &AnimationStyle, set: &Arc<KeyframeSet>) -> AnimationRecord {
    let owner = AnimationOwner {
        node: NodeId::DOCUMENT,
        pseudo: None,
    };
    let mut record = AnimationRecord::new(1, owner, Arc::from("k"), 0, 0);
    apply(&mut record, style, set, true);
    record.play(0.0, true).expect("plays");
    record
}

fn apply(record: &mut AnimationRecord, style: &AnimationStyle, set: &Arc<KeyframeSet>, new: bool) {
    let entry = style.entry(0).expect("one animation");
    let timing = (entry.timing.clone(), entry.auto_duration);
    record.follow(&entry, timing, set, (new, 1000.0));
}

/// Samples a scroll timeline of 400 px at `offset`, as a frame does.
fn scroll_to(record: &mut AnimationRecord, offset: f32) {
    sample(record, TimelineSpan::of_scroll(400.0), offset);
}

/// Samples the view timeline of a subject of 20 px after 150 px at `offset`.
fn view_to(record: &mut AnimationRecord, offset: f32) {
    let place = SubjectPlace {
        start: 150.0,
        size: 20.0,
        sticky: (0.0, 0.0),
        port: 100.0,
        inset: (0.0, 0.0),
    };
    sample(record, TimelineSpan::of_view(400.0, &place), offset);
}

fn sample(record: &mut AnimationRecord, span: TimelineSpan, offset: f32) {
    let now = span.progress(offset).expect("active");
    record.sample(&TimelineSample::Active { now, span }, 1000.0);
    record.resolve_pending(1000.0);
}

/// The iteration progress, rounded to 1/1000.
fn progress(record: &AnimationRecord) -> Option<f64> {
    let progress = record.computed_timing(1000.0).progress?;
    Some((progress * 1000.0).round() / 1000.0)
}

#[test]
fn the_offset_is_the_time() {
    let set = keyframes("to { width: 200px }");
    let mut record = fresh(&style(scroll_timeline()), &set);
    // No value before the first sample.
    assert_eq!(progress(&record), None);
    assert_eq!(record.play_state(0.0), AnimationPlayState::Running);
    assert_eq!(record.next_time(0.0, true), Some(0.0));
    for (offset, part) in [(0.0, 0.0), (50.0, 0.125), (200.0, 0.5), (400.0, 1.0)] {
        scroll_to(&mut record, offset);
        assert_eq!(progress(&record), Some(part), "at {offset}");
        assert_eq!(record.start_time(), Some(0.0));
        // No clock moves it.
        record.last_phase = Some(record.computed_timing(0.0).phase);
        assert_eq!(record.next_time(5000.0, true), None);
    }
    assert_eq!(record.play_state(0.0), AnimationPlayState::Finished);
    scroll_to(&mut record, 100.0);
    assert_eq!(record.current_time(0.0), Some(25.0));
}

#[test]
fn an_inactive_timeline_has_no_effect() {
    let set = keyframes("to { width: 200px }");
    let mut record = fresh(&style(scroll_timeline()), &set);
    record.sample(&TimelineSample::Inactive, 1000.0);
    record.resolve_pending(1000.0);
    assert_eq!(progress(&record), None);
    assert_eq!(record.play_state(0.0), AnimationPlayState::Running);
    assert_eq!(
        record.next_time(0.0, true),
        None,
        "nothing changes by itself"
    );
    scroll_to(&mut record, 200.0);
    assert_eq!(progress(&record), Some(0.5));
}

/// Without a fill the last value shows at the end of the whole timeline, but not at the end of a
/// range before it.
#[test]
fn the_ends_of_the_timeline_belong_to_the_animation() {
    let set = keyframes("to { width: 200px }");
    let mut whole = style(scroll_timeline());
    whole.fill_modes = Arc::from([FillMode::None]);
    let mut record = fresh(&whole, &set);
    scroll_to(&mut record, 400.0);
    assert_eq!(progress(&record), Some(1.0));
    let mut part = whole.clone();
    let at = |part: f32| RangeBound {
        name: None,
        offset: Some(crate::values::LengthPercentage::Percent(part)),
    };
    part.range_starts = Arc::from([at(0.2)]);
    part.range_ends = Arc::from([at(0.6)]);
    let mut record = fresh(&part, &set);
    for (offset, value) in [
        (40.0, None),
        (80.0, Some(0.0)),
        (160.0, Some(0.5)),
        (240.0, None),
    ] {
        scroll_to(&mut record, offset);
        assert_eq!(progress(&record), value, "at {offset}");
    }
    // An infinite number of iterations has no length.
    let mut endless = whole.clone();
    endless.iteration_counts = Arc::from([f64::INFINITY]);
    let mut record = fresh(&endless, &set);
    scroll_to(&mut record, 0.0);
    assert_eq!(progress(&record), None);
}

#[test]
fn keyframes_of_named_ranges_take_their_places() {
    let set = keyframes("from { width: 10px } entry 100% { width: 100px } to { width: 300px }");
    assert_eq!(set.properties[0].keyframes.len(), 2);
    let mut record = fresh(&style(view_timeline()), &set);
    let offsets = |record: &AnimationRecord| -> Vec<f64> {
        record.keyframes_at(Arc::clone(&set), 0.1).properties[0]
            .keyframes
            .iter()
            .map(|k| (k.offset * 1000.0).round() / 1000.0)
            .collect()
    };
    // Without a place they do not count.
    assert_eq!(offsets(&record), [0.0, 1.0]);
    view_to(&mut record, 60.0);
    assert_eq!(offsets(&record), [0.0, 0.167, 1.0]);
    assert!(record.take_measured());
    assert!(!record.take_measured());
    let mut contain = style(view_timeline());
    let bound = RangeBound {
        name: Some(RangeName::Contain),
        offset: None,
    };
    contain.range_starts = Arc::from([bound.clone()]);
    contain.range_ends = Arc::from([bound]);
    apply(&mut record, &contain, &set, false);
    // At one offset the keyframe of the range comes first: `from` holds at 0.
    let placed = record.keyframes_at(Arc::clone(&set), 0.0);
    let texts: Vec<&str> = placed.properties[0]
        .keyframes
        .iter()
        .map(|k| &*k.text)
        .collect();
    assert_eq!(texts, ["100px", "10px", "300px"]);
    // On a scroll timeline each name is the whole range.
    apply(&mut record, &style(scroll_timeline()), &set, false);
    scroll_to(&mut record, 100.0);
    assert_eq!(offsets(&record), [0.0, 1.0, 1.0]);
}

#[test]
fn a_keyframe_outside_the_range_reaches_into_it() {
    let set = keyframes("entry 0% { width: 0px } exit 100% { width: 200px }");
    assert!(set.properties.is_empty(), "no keyframes for a clock");
    let mut contain = style(view_timeline());
    let bound = RangeBound {
        name: Some(RangeName::Contain),
        offset: None,
    };
    contain.range_starts = Arc::from([bound.clone()]);
    contain.range_ends = Arc::from([bound]);
    let mut record = fresh(&contain, &set);
    view_to(&mut record, 70.0);
    let placed = record.keyframes_at(set, 0.0);
    let interval = placed
        .interval(0, 0.0, &Easing::Linear, false)
        .expect("one property");
    assert!(interval.from.is_some() && interval.to.is_some());
    assert!((interval.progress - 1.0 / 6.0).abs() < 1e-6);
    assert!(!placed.properties[0].uses_underlying(crate::animation::Composition::Replace));
}

/// `m6` of the measurements: pause at 25 %, scroll to 50 %, play, finish, scroll back, cancel,
/// play, reverse, rates.
#[test]
fn commands_of_scripts() {
    let set = keyframes("to { width: 200px }");
    let mut r = fresh(&style(scroll_timeline()), &set);
    scroll_to(&mut r, 100.0);
    r.pause(0.0).expect("pauses");
    scroll_to(&mut r, 200.0);
    let times = |r: &AnimationRecord| (r.current_time(0.0), r.start_time());
    assert_eq!(times(&r), (Some(25.0), None));
    assert_eq!(r.play_state(0.0), AnimationPlayState::Paused);
    r.play(0.0, true).expect("plays");
    assert_eq!((times(&r), r.pending()), ((Some(25.0), None), true));
    scroll_to(&mut r, 200.0);
    assert_eq!((times(&r), r.pending()), ((Some(50.0), Some(0.0)), false));
    r.finish(0.0).expect("finishes");
    assert_eq!(times(&r), (Some(100.0), Some(-50.0)));
    assert_eq!(r.play_state(0.0), AnimationPlayState::Finished);
    scroll_to(&mut r, 100.0);
    assert_eq!(times(&r), (Some(75.0), Some(-50.0)));
    let _ = r.cancel(0.0);
    assert_eq!(r.play_state(0.0), AnimationPlayState::Idle);
    scroll_to(&mut r, 100.0);
    assert_eq!(times(&r), (None, None));
    r.play(0.0, true).expect("plays");
    scroll_to(&mut r, 100.0);
    assert_eq!(times(&r), (Some(25.0), Some(0.0)));
    r.reverse(0.0).expect("reverses");
    scroll_to(&mut r, 100.0);
    assert_eq!(times(&r), (Some(75.0), Some(100.0)));
    scroll_to(&mut r, 300.0);
    assert_eq!(times(&r), (Some(25.0), Some(100.0)));
    r.set_playback_rate(1.0, 0.0);
    assert_eq!(times(&r), (Some(75.0), Some(0.0)));
    r.set_playback_rate(2.0, 0.0);
    assert_eq!(times(&r), (Some(100.0), Some(0.0)));
    scroll_to(&mut r, 100.0);
    assert_eq!(times(&r), (Some(50.0), Some(0.0)));
}

#[test]
fn paused_from_the_start_holds_the_present_place() {
    let set = keyframes("to { width: 200px }");
    let mut r = fresh(&style(scroll_timeline()), &set);
    r.pending = Some(Pending::Pause);
    scroll_to(&mut r, 100.0);
    scroll_to(&mut r, 300.0);
    assert_eq!((r.current_time(0.0), r.start_time()), (Some(25.0), None));
    assert_eq!(r.play_state(0.0), AnimationPlayState::Paused);
}

/// An unknown name is no timeline: the animation holds its start, and with an `auto` duration it
/// is over. A name that goes keeps the progress.
#[test]
fn a_missing_timeline_holds_the_animation() {
    let set = keyframes("to { width: 200px }");
    let named = style(AnimationTimeline::Named(Arc::from("--a")));
    let mut r = fresh(&named, &set);
    r.sample(&TimelineSample::Missing, 1000.0);
    assert_eq!(progress(&r), Some(1.0));
    assert_eq!(r.current_time(1000.0), Some(0.0));
    assert_eq!(r.next_time(1000.0, true), None);
    let mut second = named.clone();
    second.durations = Arc::from([Some(1.0)]);
    let mut r = fresh(&second, &set);
    r.sample(&TimelineSample::Missing, 1000.0);
    assert_eq!(progress(&r), Some(0.0));
    assert_eq!(r.play_state(1000.0), AnimationPlayState::Running);
    // The name comes: the animation follows the offset; it goes: the progress stays.
    scroll_to(&mut r, 100.0);
    assert_eq!(
        (r.current_time(0.0), progress(&r)),
        (Some(25.0), Some(0.25))
    );
    r.sample(&TimelineSample::Missing, 1000.0);
    assert_eq!(r.current_time(1000.0), Some(250.0));
    assert_eq!(r.play_state(1000.0), AnimationPlayState::Paused);
    scroll_to(&mut r, 200.0);
    assert_eq!(r.current_time(1000.0), Some(25.0), "a paused one stays");
}

#[test]
fn the_timeline_of_the_styles_can_change() {
    let set = keyframes("to { width: 200px }");
    let mut clock = style(AnimationTimeline::Auto);
    clock.durations = Arc::from([Some(1.0)]);
    let mut scroll = clock.clone();
    scroll.timelines = Arc::from([scroll_timeline()]);
    let mut r = fresh(&scroll, &set);
    scroll_to(&mut r, 100.0);
    assert_eq!(progress(&r), Some(0.25));
    // To the clock: a quarter of the second is over.
    apply(&mut r, &clock, &set, false);
    assert_eq!(r.current_time(1000.0), Some(250.0));
    assert_eq!(r.current_time(1500.0), Some(750.0));
    assert!(!r.follows_scroll());
    // And back: the offset counts.
    apply(&mut r, &scroll, &set, false);
    scroll_to(&mut r, 200.0);
    assert_eq!(
        (r.current_time(0.0), r.start_time()),
        (Some(50.0), Some(0.0))
    );
    // A script's timeline stays.
    r.set_timeline(false, 0.0, 1000.0);
    apply(&mut r, &clock, &set, false);
    apply(&mut r, &scroll, &set, false);
    assert!(!r.follows_scroll());
    assert_eq!(r.computed_timing(1000.0).phase, Phase::Active);
}

#[test]
fn events_have_the_scale_of_chrome() {
    let set = keyframes("to { width: 200px }");
    let mut r = fresh(&style(scroll_timeline()), &set);
    scroll_to(&mut r, 100.0);
    assert!((r.event_seconds(40.0) - 0.002_56).abs() < 1e-12);
}
