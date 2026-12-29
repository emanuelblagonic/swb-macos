//! Tests of the playback of an animation of a script: the numbers are
//! those of Chromium 148 for the same calls (ADR 0076).

use super::*;

fn animations_with(timing: Timing) -> (DocumentAnimations, AnimationId) {
    animations_on(timing, true)
}

/// An animation with `timing`, on the document timeline or (`timeline`
/// false) without one.
fn animations_on(timing: Timing, timeline: bool) -> (DocumentAnimations, AnimationId) {
    let mut animations = DocumentAnimations::new(0.0);
    let id = animations
        .create_script(
            Some(ScriptEffect {
                target: None,
                keyframes: Arc::default(),
                composite: Composition::Replace,
                timing,
            }),
            timeline,
        )
        .expect("room");
    (animations, id)
}

fn timing(duration: f64) -> Timing {
    Timing {
        duration,
        ..Timing::default()
    }
}

/// (play state, pending, current time, start time)
fn state(
    a: &DocumentAnimations,
    id: AnimationId,
) -> (AnimationPlayState, bool, Option<f64>, Option<f64>) {
    let r = a.record(id).expect("a record");
    let time = a.time();
    (
        r.play_state(time),
        r.pending(),
        r.current_time(time),
        r.start_time(),
    )
}

use AnimationPlayState::{Finished, Idle, Paused, Running};

#[test]
fn the_life_of_an_animation() {
    let (mut a, id) = animations_with(timing(100.0));
    assert_eq!(state(&a, id), (Idle, false, None, None));
    a.play(id).expect("plays");
    assert_eq!(state(&a, id), (Running, true, Some(0.0), None));
    a.update(10.0);
    assert_eq!(state(&a, id), (Running, false, Some(0.0), Some(10.0)));
    a.update(60.0);
    assert_eq!(state(&a, id), (Running, false, Some(50.0), Some(10.0)));
    a.update(150.0);
    assert_eq!(state(&a, id), (Finished, false, Some(100.0), Some(10.0)));
    assert!(a.record(id).is_some_and(AnimationRecord::finish_notified));
    // An animation of a script queues no CSS events.
    assert_eq!(a.take_events().len(), 0);
    // Without a fill it rests: no update visits it.
    assert_eq!(a.take_rested(), [id]);
    assert_eq!(a.next_time(true), None);
    a.update(5000.0);
    assert_eq!(a.take_events().len(), 0);
    // play() starts it again, with its next finish notification.
    a.play(id).expect("plays");
    assert_eq!(state(&a, id), (Running, true, Some(0.0), None));
    assert!(!a.record(id).is_some_and(AnimationRecord::finish_notified));
    assert_eq!(a.take_rested(), [0; 0]);
    a.update(5010.0);
    a.update(5110.0);
    assert!(a.record(id).is_some_and(AnimationRecord::finish_notified));
    a.cancel(id);
    assert_eq!(state(&a, id), (Idle, false, None, None));
    assert_eq!(a.take_rested(), [id]);
    // A second cancel does nothing.
    a.cancel(id);
    assert_eq!(state(&a, id), (Idle, false, None, None));
}

#[test]
fn seeking_past_the_end_keeps_the_time() {
    let (mut a, id) = animations_with(timing(1000.0));
    a.play(id).expect("plays");
    a.update(0.0);
    a.set_current_time(id, Some(1500.0)).expect("seeks");
    assert_eq!(state(&a, id).0, Finished);
    a.update(700.0);
    assert_eq!(state(&a, id).2, Some(1500.0));
    a.set_current_time(id, Some(200.0)).expect("seeks");
    a.update(750.0);
    assert_eq!(state(&a, id), (Running, false, Some(250.0), Some(500.0)));
    assert_eq!(
        a.set_current_time(id, None),
        Err(AnimationError::Unresolved)
    );
}

#[test]
fn backwards() {
    let (mut a, id) = animations_with(timing(100.0));
    a.play(id).expect("plays");
    a.update(0.0);
    // At its start, a negative rate finishes it; play() goes on from the
    // end.
    a.set_playback_rate(id, -1.0);
    assert_eq!(state(&a, id), (Finished, false, Some(0.0), Some(0.0)));
    a.play(id).expect("plays");
    assert_eq!(state(&a, id), (Running, true, Some(100.0), None));
    a.update(10.0);
    a.update(40.0);
    assert_eq!(state(&a, id).2, Some(70.0));
    a.update(200.0);
    assert_eq!(state(&a, id).0, Finished);
    assert_eq!(state(&a, id).2, Some(0.0));
    let (mut a, id) = animations_with(timing(f64::INFINITY));
    a.set_playback_rate(id, -1.0);
    assert_eq!(a.play(id), Err(AnimationError::ReversedInfinite));
    a.set_playback_rate(id, 1.0);
    a.play(id).expect("plays");
    assert_eq!(a.finish(id), Err(AnimationError::InfiniteEnd));
    a.set_playback_rate(id, 0.0);
    assert_eq!(a.finish(id), Err(AnimationError::ZeroRate));
    assert_eq!(state(&a, id).0, Running);
}

#[test]
fn the_playback_rate_scales_the_time() {
    let (mut a, id) = animations_with(timing(1000.0));
    a.play(id).expect("plays");
    a.update(0.0);
    a.update(100.0);
    a.set_playback_rate(id, 2.0);
    assert_eq!(state(&a, id).2, Some(100.0));
    a.update(200.0);
    assert_eq!(state(&a, id).2, Some(300.0));
    // The next event is the end: 700 ms of the animation at twice the speed.
    assert_eq!(a.next_time(false), Some(550.0));
    // A paused animation keeps its time.
    a.pause(id).expect("pauses");
    a.update(210.0);
    a.set_playback_rate(id, 3.0);
    assert_eq!(state(&a, id), (Paused, false, Some(300.0), None));
}

#[test]
fn start_times_and_no_timeline() {
    let (mut a, id) = animations_with(timing(1000.0));
    a.play(id).expect("plays");
    a.set_start_time(id, None);
    assert_eq!(state(&a, id), (Paused, false, Some(0.0), None));
    a.update(500.0);
    a.set_start_time(id, Some(200.0));
    assert_eq!(state(&a, id), (Running, false, Some(300.0), Some(200.0)));
    // Without a timeline a play stays pending, a seek pauses.
    let (mut a, id) = animations_on(timing(1000.0), false);
    a.play(id).expect("plays");
    a.update(100.0);
    assert!(state(&a, id).1);
    let (mut a, id) = animations_on(timing(1000.0), false);
    a.set_current_time(id, Some(500.0)).expect("seeks");
    assert_eq!(state(&a, id), (Paused, false, Some(500.0), None));
}

#[test]
fn the_end_delay_belongs_to_the_animation() {
    let (mut a, id) = animations_with(Timing {
        end_delay: 100.0,
        ..timing(20.0)
    });
    a.play(id).expect("plays");
    a.update(0.0);
    assert_eq!(a.next_time(false), Some(20.0));
    a.update(20.0);
    assert_eq!(state(&a, id).0, Running);
    assert_eq!(a.next_time(false), Some(120.0));
    a.update(130.0);
    assert_eq!(state(&a, id), (Finished, false, Some(120.0), Some(0.0)));
}

#[test]
fn hostile_times_stay_finite() {
    for value in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY, f64::MAX, -1e300] {
        let (mut a, id) = animations_with(Timing {
            iterations: f64::INFINITY,
            ..timing(1.0)
        });
        a.play(id).expect("plays");
        a.update(0.0);
        a.set_current_time(id, Some(value)).expect("seeks");
        a.set_playback_rate(id, value);
        a.update(16.0);
        a.set_start_time(id, Some(value));
        a.set_playback_rate(id, 1e-300);
        let _ = a.play(id);
        a.update(32.0);
        let _ = a.finish(id);
        a.update(48.0);
        assert!(state(&a, id).2.is_none_or(|t| !t.is_nan()), "{value}");
        assert!(a.next_time(true).is_none_or(f64::is_finite), "{value}");
    }
}

#[test]
fn records_of_scripts_share_the_limit_and_give_their_room_back() {
    let mut a = DocumentAnimations::new(0.0);
    let ids: Vec<AnimationId> = std::iter::from_fn(|| a.create_script(None, true)).collect();
    assert_eq!(ids.len(), crate::animation::MAX_RECORDS);
    // Resting records cost nothing at an update.
    let started = std::time::Instant::now();
    for i in 0..1000 {
        a.update(f64::from(i));
    }
    assert!(started.elapsed() < std::time::Duration::from_secs(1));
    a.forget(ids[0]);
    assert!(a.create_script(None, true).is_some());
}
