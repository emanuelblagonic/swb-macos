//! Tests of the playback of an animation of a script: the numbers are
//! those of Chromium 148 for the same calls (ADR 0076).

use super::*;

fn animations_with(timing: Timing) -> (DocumentAnimations, AnimationId) {
    let mut animations = DocumentAnimations::new(0.0);
    let id = animations
        .create_script(
            Some(ScriptEffect {
                target: None,
                keyframes: Arc::default(),
                composite: Composition::Replace,
                timing,
                auto_duration: false,
            }),
            true,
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
    let events = a.take_events();
    assert_eq!(events.len(), 1);
    assert_eq!(events[0].kind, AnimationEventKind::Finish);
    let times = events[0].playback.expect("the times");
    assert_eq!((times.current, times.timeline), (Some(100.0), Some(150.0)));
    // Without a fill it rests: no update visits it.
    assert_eq!(a.take_rested(), [id]);
    assert_eq!(a.next_time(true), None);
    a.update(5000.0);
    assert_eq!(a.take_events().len(), 0);
    // play() starts it again, with its next finish event.
    a.play(id).expect("plays");
    assert_eq!(state(&a, id), (Running, true, Some(0.0), None));
    assert_eq!(a.take_rested(), [0; 0]);
    a.update(5010.0);
    a.update(5110.0);
    assert_eq!(a.take_events().len(), 1);
    a.cancel(id);
    assert_eq!(state(&a, id), (Idle, false, None, None));
    let events = a.take_events();
    assert_eq!(events[0].kind, AnimationEventKind::PlaybackCancel);
    assert_eq!(events[0].playback.and_then(|p| p.current), None);
    // A second cancel does nothing.
    a.cancel(id);
    assert_eq!(a.take_events().len(), 0);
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
fn backwards_and_reversed() {
    let (mut a, id) = animations_with(timing(100.0));
    a.play(id).expect("plays");
    a.update(0.0);
    // At its start, reverse() goes on from the end.
    a.reverse(id).expect("reverses");
    assert_eq!(state(&a, id), (Running, true, Some(100.0), None));
    assert_eq!(a.record(id).map(AnimationRecord::playback_rate), Some(1.0));
    a.update(10.0);
    assert_eq!(a.record(id).map(AnimationRecord::playback_rate), Some(-1.0));
    a.update(40.0);
    assert_eq!(state(&a, id).2, Some(70.0));
    a.update(200.0);
    assert_eq!(state(&a, id).0, Finished);
    assert_eq!(state(&a, id).2, Some(0.0));
    let (mut a, id) = animations_with(timing(f64::INFINITY));
    a.play(id).expect("plays");
    assert_eq!(a.reverse(id), Err(AnimationError::ReversedInfinite));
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
    a.update_playback_rate(id, 0.5);
    assert_eq!(a.record(id).map(AnimationRecord::playback_rate), Some(2.0));
    assert_eq!(state(&a, id).2, Some(300.0));
    assert!(state(&a, id).1);
    a.update(210.0);
    assert_eq!(state(&a, id).2, Some(320.0));
    a.update(310.0);
    assert_eq!(state(&a, id).2, Some(370.0));
    // The next event is the end: 630 ms of the animation at half speed.
    assert_eq!(a.next_time(false), Some(1570.0));
    // A paused animation gets the rate at once.
    a.pause(id).expect("pauses");
    a.update(320.0);
    a.update_playback_rate(id, 3.0);
    assert_eq!(a.record(id).map(AnimationRecord::playback_rate), Some(3.0));
    assert!(!state(&a, id).1);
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
    let (mut a, id) = animations_with(timing(1000.0));
    a.set_timeline(id, false, 0.0);
    a.play(id).expect("plays");
    a.update(100.0);
    assert!(state(&a, id).1);
    let (mut a, id) = animations_with(timing(1000.0));
    a.set_timeline(id, false, 0.0);
    a.set_current_time(id, Some(500.0)).expect("seeks");
    assert_eq!(state(&a, id), (Paused, false, Some(500.0), None));
    a.set_timeline(id, true, 0.0);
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
        a.update_playback_rate(id, 1e-300);
        let _ = a.reverse(id);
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

#[test]
fn candidates_for_the_search_change_no_more_by_themselves() {
    let node = NodeId::from_index(3).expect("an id");
    let mut a = DocumentAnimations::new(0.0);
    let mut animate = |timing: Timing| {
        let effect = ScriptEffect {
            target: Some(AnimationOwner { node, pseudo: None }),
            keyframes: Arc::default(),
            composite: Composition::Replace,
            timing,
            auto_duration: false,
        };
        let id = a.create_script(Some(effect), true).expect("room");
        a.play(id).expect("plays");
        id
    };
    let filled = animate(Timing {
        fill: FillMode::Forwards,
        ..timing(10.0)
    });
    let endless = animate(Timing {
        iterations: f64::INFINITY,
        ..timing(10.0)
    });
    let paused = animate(timing(1000.0));
    let running = animate(timing(1000.0));
    a.pause(paused).expect("pauses");
    // Nothing started yet.
    assert_eq!(a.unobserved_candidates(), []);
    a.update(16.0);
    a.update(48.0);
    let ids: Vec<AnimationId> = a.unobserved_candidates().iter().map(|c| c.0).collect();
    assert_eq!(ids, [filled, endless, paused]);
    assert!(a.record(running).is_some_and(|r| !r.pending()));
}

#[test]
fn searches_wait_for_new_animations() {
    let mut a = DocumentAnimations::new(0.0);
    let add = |a: &mut DocumentAnimations, count: usize| {
        for _ in 0..count {
            let effect = Some(ScriptEffect {
                target: None,
                keyframes: Arc::default(),
                composite: Composition::Replace,
                timing: timing(1e5),
                auto_duration: false,
            });
            let id = a.create_script(effect, true).expect("room");
            a.play(id).expect("plays");
        }
    };
    add(&mut a, FIRST_SEARCH - 1);
    assert!(!a.search_due());
    add(&mut a, 1);
    assert!(a.search_due());
    a.searched();
    add(&mut a, FIRST_SEARCH - 1);
    assert!(!a.search_due());
    add(&mut a, 1);
    assert!(a.search_due());
}
