//! The C boundary of the audio output on macOS against the real output
//! device. **Never run by `cargo test`**: the test is `#[ignore]`d because it
//! opens the sound device of the machine. It plays silence, so nobody hears
//! it. Run by hand:
//!
//! ```text
//! cargo test -p swb-media-ffi --features pipewire --test coreaudio -- --ignored --nocapture
//! ```
#![cfg(all(feature = "pipewire", target_os = "macos"))]

use std::sync::atomic::{AtomicI64, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use swb_media_ffi::pipewire::{AudioStream, StreamState};

#[test]
#[ignore = "opens the output device of the machine: run by hand (it plays silence)"]
fn a_stream_opens_streams_stops_and_closes() {
    let frames = Arc::new(AtomicU64::new(0));
    let last_delay = Arc::new(AtomicI64::new(-1));
    let states = Arc::new(Mutex::new(Vec::<StreamState>::new()));
    let mut stream = {
        let (frames, last_delay) = (Arc::clone(&frames), Arc::clone(&last_delay));
        let states = Arc::clone(&states);
        AudioStream::open(
            1024,
            Box::new(move |out, delay| {
                out.fill(0.0);
                frames.fetch_add((out.len() / 2) as u64, Ordering::Relaxed);
                last_delay.store(delay, Ordering::Relaxed);
            }),
            Box::new(move |state| states.lock().expect("lock").push(state)),
        )
        .expect("the machine has an output device")
    };
    // The first cycle reports the state; the device starts within some
    // tenths of a second.
    std::thread::sleep(Duration::from_millis(700));
    assert_eq!(*states.lock().expect("lock"), [StreamState::Streaming]);
    let before = frames.load(Ordering::Relaxed);
    std::thread::sleep(Duration::from_secs(1));
    let pulled = frames.load(Ordering::Relaxed) - before;
    let delay = last_delay.load(Ordering::Relaxed);
    println!("{pulled} frames in 1 s, delay {delay} frames");
    assert!((44_000..=52_000).contains(&pulled), "{pulled}");
    assert!((1..48_000).contains(&delay), "{delay}");
    // Stopped: no callback runs.
    stream.set_active(false);
    let stopped_at = frames.load(Ordering::Relaxed);
    std::thread::sleep(Duration::from_millis(200));
    assert_eq!(frames.load(Ordering::Relaxed), stopped_at);
    // And started again.
    stream.set_active(true);
    std::thread::sleep(Duration::from_millis(700));
    assert!(frames.load(Ordering::Relaxed) > stopped_at);
    assert_eq!(
        *states.lock().expect("lock"),
        [
            StreamState::Streaming,
            StreamState::Paused,
            StreamState::Streaming
        ]
    );
    // Closed: no callback runs after the drop.
    drop(stream);
    let closed_at = frames.load(Ordering::Relaxed);
    std::thread::sleep(Duration::from_millis(200));
    assert_eq!(frames.load(Ordering::Relaxed), closed_at);
}
