//! The calls of step 5b3 against a [`Recorder`](super::sink::Recorder): the
//! records and the memory of renderbuffers, deletes while attached, the
//! records of blits and layers, query results and sync objects that come
//! only between tasks, and the fragment output rule of the draws. The
//! error codes and their order are compared with Chromium's in
//! `tests/webgl.rs` (probe cases `renderbuffer-calls`,
//! `framebuffer-renderbuffer-calls`, `framebuffer-layer-calls`,
//! `blit-calls`, `invalidate-calls`, `internalformat-calls`,
//! `query-calls`, `sync-calls`, `output-types`, `uniform-indices`).

#![allow(clippy::unwrap_used, reason = "tests")]

use std::cell::RefCell;

use swb_gpu_ipc::{Event, QueryResult};

use super::context::Param;
use super::queries::{CONDITION_SATISFIED, SyncData, TIMEOUT_EXPIRED};
use super::sink::Recorder;
use super::tests::{context, error, own};

const RENDERBUFFER: u32 = 0x8D41;
const FRAMEBUFFER: u32 = 0x8D40;
const READ_FRAMEBUFFER: u32 = 0x8CA8;
const COLOR_ATTACHMENT0: u32 = 0x8CE0;
const RGBA8: u32 = 0x8058;
const DEPTH_STENCIL: u32 = 0x84F9;
const COLOR_BUFFER_BIT: u32 = 0x4000;
const NEAREST: u32 = 0x2600;
const ANY_SAMPLES_PASSED: u32 = 0x8C2F;
const QUERY_RESULT: u32 = 0x8866;
const QUERY_RESULT_AVAILABLE: u32 = 0x8867;
const OUT_OF_MEMORY: u32 = 0x0505;
const INVALID_OPERATION: u32 = 0x0502;

fn records(recorder: &RefCell<Recorder>, from: usize) -> Vec<String> {
    recorder.borrow().commands[from..]
        .iter()
        .map(|(_, text)| text.clone())
        .collect()
}

/// The storage of a renderbuffer is recorded with the samples rounded up
/// to the format's count and `DEPTH_STENCIL` as `DEPTH24_STENCIL8`; its
/// bytes (times the samples) count against the page's memory, a new
/// storage counts only the difference, a storage past the limit is
/// `OUT_OF_MEMORY` and changes nothing, a delete gives the bytes back.
#[test]
fn renderbuffer_storage_and_its_memory() {
    let (mut gl, recorder) = context();
    let start = gl.page.bytes();
    let rb = gl.create_renderbuffer().unwrap();
    gl.bind_renderbuffer(RENDERBUFFER, own(&gl, rb));
    let before = recorder.borrow().commands.len();
    gl.renderbuffer_storage(RENDERBUFFER, 3, RGBA8, [8, 4], true);
    assert_eq!(error(&mut gl), 0);
    let record = records(&recorder, before).pop().unwrap();
    assert!(
        record.contains("samples: 4") && record.contains("Rgba8"),
        "{record}"
    );
    assert_eq!(gl.page.bytes() - start, 8 * 4 * 4 * 4);
    gl.renderbuffer_storage(RENDERBUFFER, 0, DEPTH_STENCIL, [8, 4], false);
    let record = records(&recorder, before).pop().unwrap();
    assert!(record.contains("Depth24Stencil8"), "{record}");
    assert_eq!(gl.page.bytes() - start, 8 * 4 * 4);
    assert_eq!(
        gl.renderbuffer_parameter(RENDERBUFFER, 0x8D44),
        Param::Int(i64::from(DEPTH_STENCIL))
    );
    let count = recorder.borrow().commands.len();
    gl.renderbuffer_storage(RENDERBUFFER, 4, RGBA8, [16384, 16384], true);
    assert_eq!(error(&mut gl), OUT_OF_MEMORY);
    assert_eq!(recorder.borrow().commands.len(), count, "no record");
    assert_eq!(gl.page.bytes() - start, 8 * 4 * 4);
    gl.delete_renderbuffer(own(&gl, rb));
    assert_eq!(gl.page.bytes(), start);
    assert_eq!(gl.renderbuffer_binding(), Param::Null);
}

/// A renderbuffer deleted while attached to a framebuffer that is not
/// bound stays attached there (its state lives on) and leaves the bound
/// one; the drawing framebuffer completes without it.
#[test]
fn a_deleted_renderbuffer_stays_in_framebuffers_that_are_not_bound() {
    let (mut gl, _recorder) = context();
    let rb = gl.create_renderbuffer().unwrap();
    gl.bind_renderbuffer(RENDERBUFFER, own(&gl, rb));
    gl.renderbuffer_storage(RENDERBUFFER, 0, RGBA8, [4, 4], false);
    let kept = gl.create_framebuffer().unwrap();
    let bound = gl.create_framebuffer().unwrap();
    for fb in [kept, bound] {
        gl.bind_framebuffer(FRAMEBUFFER, own(&gl, fb));
        gl.framebuffer_renderbuffer(FRAMEBUFFER, COLOR_ATTACHMENT0, RENDERBUFFER, own(&gl, rb));
    }
    assert_eq!(error(&mut gl), 0);
    gl.delete_renderbuffer(own(&gl, rb));
    assert!(gl.shadow.renderbuffers.objects.contains_key(&rb));
    assert_eq!(gl.check_framebuffer_status(FRAMEBUFFER), 0x8CD7, "missing");
    gl.bind_framebuffer(FRAMEBUFFER, own(&gl, kept));
    assert_eq!(gl.check_framebuffer_status(FRAMEBUFFER), 0x8CD5);
    gl.delete_framebuffer(own(&gl, kept));
    assert!(!gl.shadow.renderbuffers.objects.contains_key(&rb), "gone");
    assert_eq!(error(&mut gl), 0);
}

/// A blit into the drawing buffer is recorded and shows at the next
/// present; a layer attachment is recorded with its level and layer.
#[test]
fn blit_and_layer_records() {
    let (mut gl, recorder) = context();
    let rb = gl.create_renderbuffer().unwrap();
    gl.bind_renderbuffer(RENDERBUFFER, own(&gl, rb));
    gl.renderbuffer_storage(RENDERBUFFER, 0, RGBA8, [64, 64], false);
    let fb = gl.create_framebuffer().unwrap();
    gl.bind_framebuffer(READ_FRAMEBUFFER, own(&gl, fb));
    gl.framebuffer_renderbuffer(
        READ_FRAMEBUFFER,
        COLOR_ATTACHMENT0,
        RENDERBUFFER,
        own(&gl, rb),
    );
    // The drawing buffer of `context()` is multisampled (`antialias`).
    gl.blit_framebuffer([0; 4], [0; 4], COLOR_BUFFER_BIT, NEAREST);
    assert_eq!(error(&mut gl), INVALID_OPERATION);
    gl.shared.drew.set(false);
    gl.bind_framebuffer(READ_FRAMEBUFFER, None);
    gl.bind_framebuffer(0x8CA9, own(&gl, fb));
    let before = recorder.borrow().commands.len();
    gl.blit_framebuffer([0, 0, 64, 64], [0, 0, 64, 64], COLOR_BUFFER_BIT, NEAREST);
    assert_eq!(error(&mut gl), 0);
    let record = records(&recorder, before).pop().unwrap();
    assert!(record.starts_with("BlitFramebuffer"), "{record}");
    assert!(!gl.shared.drew.get(), "not into the drawing buffer");
    let texture = gl.create_texture().unwrap();
    gl.bind_texture(0x8C1A, own(&gl, texture));
    gl.tex_storage_3d(0x8C1A, 2, RGBA8, [4, 4, 3]);
    gl.bind_framebuffer(FRAMEBUFFER, own(&gl, fb));
    gl.framebuffer_texture_layer(FRAMEBUFFER, COLOR_ATTACHMENT0, own(&gl, texture), 1, 2);
    let record = records(&recorder, before).pop().unwrap();
    assert!(
        record.contains("FramebufferTextureLayer") && record.contains("level: 1, layer: 2"),
        "{record}"
    );
    assert_eq!(error(&mut gl), 0);
}

/// A query's result applies only from a report of its last end, which
/// comes between tasks; an older end's result is dropped.
#[test]
fn query_results_apply_for_their_end() {
    let (mut gl, recorder) = context();
    let q = gl.create_query().unwrap();
    gl.begin_query(ANY_SAMPLES_PASSED, own(&gl, q).unwrap());
    gl.end_query(ANY_SAMPLES_PASSED);
    let available = |gl: &mut super::context::Context| {
        gl.query_parameter(own(gl, q).unwrap(), QUERY_RESULT_AVAILABLE)
    };
    assert_eq!(available(&mut gl), Param::Bool(false));
    let record = recorder.borrow().commands.last().unwrap().1.clone();
    assert!(record.contains("serial: 1"), "{record}");
    gl.begin_query(ANY_SAMPLES_PASSED, own(&gl, q).unwrap());
    gl.end_query(ANY_SAMPLES_PASSED);
    let result = |serial| QueryResult {
        query: q,
        serial,
        value: 1,
    };
    let id = gl.shared.id;
    gl.page.handle_events(&[Event::QueryResults {
        context: id,
        results: vec![result(1)],
    }]);
    gl.apply_reports();
    assert_eq!(available(&mut gl), Param::Bool(false), "an older end");
    gl.page.handle_events(&[Event::QueryResults {
        context: id,
        results: vec![result(2)],
    }]);
    gl.apply_reports();
    assert_eq!(available(&mut gl), Param::Bool(true));
    assert_eq!(
        gl.query_parameter(own(&gl, q).unwrap(), QUERY_RESULT),
        Param::Int(1)
    );
    assert_eq!(error(&mut gl), 0);
}

/// A sync object is unsignaled in its task and while the flush of its task
/// has not completed; signaled after (the recorder's flushes complete at
/// its next poll).
#[test]
fn a_sync_signals_after_its_task_and_flush() {
    let (mut gl, _recorder) = context();
    let epoch = gl.fence_sync(0x9117, 0).unwrap();
    let mut sync = SyncData {
        context: gl.key(),
        epoch,
        deleted: false,
        observed: false,
    };
    gl.clear(COLOR_BUFFER_BIT);
    assert_eq!(gl.client_wait_sync(&mut sync, 0, 0), TIMEOUT_EXPIRED);
    let page = std::rc::Rc::clone(&gl.page);
    page.end_of_task();
    page.end_epoch(false);
    assert_eq!(
        gl.client_wait_sync(&mut sync, 0, 0),
        TIMEOUT_EXPIRED,
        "flush"
    );
    page.poll();
    assert_eq!(gl.client_wait_sync(&mut sync, 0, 0), CONDITION_SATISFIED);
    assert_eq!(gl.client_wait_sync(&mut sync, 0, 0), 0x911A, "already");
    assert_eq!(gl.client_wait_sync(&mut sync, 0, 1), 0x911D, "a timeout");
    assert_eq!(error(&mut gl), INVALID_OPERATION);
}

/// A deleted renderbuffer that an unbound framebuffer keeps stays charged
/// (the driver keeps the image) until the framebuffer lets it go: by
/// another attachment, or by its delete.
#[test]
fn a_kept_renderbuffer_stays_charged() {
    let (mut gl, _recorder) = context();
    let start = gl.page.bytes();
    let fb_b = gl.create_framebuffer().unwrap();
    for (release_by_delete, rb_size) in [(true, [8, 8]), (false, [16, 8])] {
        let fb_a = gl.create_framebuffer().unwrap();
        let rb = gl.create_renderbuffer().unwrap();
        gl.bind_renderbuffer(RENDERBUFFER, own(&gl, rb));
        gl.renderbuffer_storage(RENDERBUFFER, 0, RGBA8, rb_size, false);
        let bytes = (rb_size[0] * rb_size[1] * 4) as u64;
        gl.bind_framebuffer(FRAMEBUFFER, own(&gl, fb_a));
        gl.framebuffer_renderbuffer(FRAMEBUFFER, COLOR_ATTACHMENT0, RENDERBUFFER, own(&gl, rb));
        gl.bind_framebuffer(FRAMEBUFFER, own(&gl, fb_b));
        gl.delete_renderbuffer(own(&gl, rb));
        assert_eq!(gl.page.bytes() - start, bytes, "kept by the unbound one");
        if release_by_delete {
            gl.delete_framebuffer(own(&gl, fb_a));
        } else {
            gl.bind_framebuffer(FRAMEBUFFER, own(&gl, fb_a));
            gl.framebuffer_renderbuffer(FRAMEBUFFER, COLOR_ATTACHMENT0, RENDERBUFFER, None);
        }
        assert_eq!(gl.page.bytes(), start, "let go");
        assert!(!gl.shadow.renderbuffers.objects.contains_key(&rb));
    }
}

/// The same for a texture.
#[test]
fn a_kept_texture_stays_charged() {
    let (mut gl, _recorder) = context();
    let start = gl.page.bytes();
    let fb_a = gl.create_framebuffer().unwrap();
    let fb_b = gl.create_framebuffer().unwrap();
    let t = gl.create_texture().unwrap();
    gl.bind_texture(0x0DE1, own(&gl, t));
    gl.tex_storage_2d(0x0DE1, 1, RGBA8, 8, 8);
    assert_eq!(error(&mut gl), 0);
    assert_eq!(gl.page.bytes() - start, 8 * 8 * 4);
    gl.bind_framebuffer(FRAMEBUFFER, own(&gl, fb_a));
    gl.framebuffer_texture_2d(FRAMEBUFFER, COLOR_ATTACHMENT0, 0x0DE1, own(&gl, t), 0);
    gl.bind_framebuffer(FRAMEBUFFER, own(&gl, fb_b));
    gl.delete_texture(own(&gl, t));
    assert_eq!(gl.page.bytes() - start, 8 * 8 * 4, "kept");
    gl.delete_framebuffer(own(&gl, fb_a));
    assert_eq!(gl.page.bytes(), start, "let go");
}

/// After a GPU process restart the flush sequence starts at 1 again: the
/// page forgets the old maximum, so a sync made after the restart waits
/// for its own flush.
#[test]
fn a_restart_resets_the_flush_sequence() {
    let (mut gl, recorder) = context();
    let page = std::rc::Rc::clone(&gl.page);
    for _ in 0..3 {
        gl.clear(COLOR_BUFFER_BIT);
        page.end_of_task();
        page.end_epoch(false);
        page.poll();
    }
    assert!(page.done_epoch() >= 3);
    recorder.borrow_mut().restart_process();
    let epoch = gl.fence_sync(0x9117, 0).unwrap();
    let mut sync = SyncData {
        context: gl.key(),
        epoch,
        deleted: false,
        observed: false,
    };
    gl.clear(COLOR_BUFFER_BIT);
    page.end_of_task();
    page.end_epoch(false);
    // The new flush is number 1, below the old maximum 3: it still waits.
    assert_eq!(
        gl.client_wait_sync(&mut sync, 0, 0),
        TIMEOUT_EXPIRED,
        "flush"
    );
    page.poll();
    assert_eq!(gl.client_wait_sync(&mut sync, 0, 0), CONDITION_SATISFIED);
}
