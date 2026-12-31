//! The voxel game "Sunvale" (target 16, `fixtures/js/sunvale`) against a
//! [`Recorder`] (M23 step 5a3b): its load records its two programs through
//! the shader checker, its 154 buffers, its texture array of 23 layers from
//! 16 x 16 canvases, its 2048 x 2048 depth texture and framebuffer, without
//! an error; its first animation frame records its draws without an error.
//! The counts are Chromium's (`crates/engine/tests/data/voxel-game.json`,
//! case `title-frames`, snapshots `f0` and `f1`).

#![cfg(feature = "webgl")]
#![allow(clippy::unwrap_used, reason = "the setup of test runtimes")]

mod common;

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

use swb_js::{HeapConfig, RuntimeConfig};
use swb_web::{ClockMode, GpuSink, HostBudget, PageClock, Recorder, ScriptRuntime};

use common::{TestDocument, answer};

const PAGE: &str = include_str!("../../../fixtures/js/sunvale/files/907eec3b62daf9b0.html");

/// How long the scripts of the page and its tasks may run, in real time (the browser's limit of
/// 5 s for a task depends on the load of the machine).
const LOAD_TIME: std::time::Duration = std::time::Duration::from_secs(600);

/// The fixture's page loaded with its scripts, its contexts recording into
/// the returned recorder.
fn voxel_page() -> (ScriptRuntime, Rc<RefCell<Recorder>>) {
    let mut doc = TestDocument::parsing(PAGE);
    doc.canvases = Some(swb_canvas::DocumentCanvasState::default());
    let config = RuntimeConfig {
        heap: HeapConfig {
            limit: swb_web::HEAP_LIMIT,
            ..HeapConfig::default()
        },
        ..RuntimeConfig::default()
    };
    let clock = PageClock::new(ClockMode::Virtual, None);
    let mut rt = ScriptRuntime::with_config(config, clock).unwrap();
    let recorder = Rc::new(RefCell::new(Recorder::default()));
    let sink: Rc<RefCell<dyn GpuSink>> = recorder.clone();
    rt.set_webgl_sink(sink, Arc::new(HostBudget::default()));
    rt.lend(Box::new(doc));
    rt.set_time_limit(LOAD_TIME);
    rt.set_script_budget(LOAD_TIME);
    rt.start_document();
    rt.fire_load_event();
    // The page's setup, however slow the machine is (the first frame draws nothing before its end).
    rt.run_due_tasks(LOAD_TIME);
    (rt, recorder)
}

/// The number of records of each kind (the name of the command).
fn count(commands: &[(u32, String)], kind: &str) -> usize {
    commands
        .iter()
        .filter(|(_, text)| {
            text.split([' ', '{', '('])
                .next()
                .is_some_and(|name| name == kind)
        })
        .count()
}

#[test]
fn the_voxel_page_loads_and_draws_a_frame() {
    common::on_big_stack(|| {
        let (mut rt, recorder) = voxel_page();
        assert_eq!(answer(&mut rt, "gl.getError()"), 0);
        {
            let r = recorder.borrow();
            for (kind, n) in [
                ("CreateBuffer", 154),
                ("CreateProgram", 2),
                ("CreateShader", 4),
                ("AttachShader", 4),
                ("LinkProgram", 2),
                ("CreateTexture", 2),
                ("TexStorage3d", 1),
                ("TexSubImage3d", 23),
                ("GenerateMipmap", 1),
                ("TexStorage2d", 1),
                ("CreateFramebuffer", 1),
                ("FramebufferTexture2d", 1),
                ("DrawBuffers", 1),
                ("ReadBuffer", 1),
            ] {
                assert_eq!(count(&r.commands, kind), n, "{kind}");
            }
            // The emitted shaders replace the page's at the link (ADR 0061
            // section 5): two per program.
            assert_eq!(count(&r.commands, "CompileShader"), 4);
        }
        let before = recorder.borrow().commands.len();
        rt.run_animation_frame_callbacks(1016.0);
        assert_eq!(answer(&mut rt, "gl.getError()"), 0);
        let r = recorder.borrow();
        let frame = &r.commands[before..];
        // The shadow pass, then the main pass (Chromium's first frame: 98
        // and 48 indexed draws). The main pass culls by the canvas's size,
        // which the test document, without layout, makes 0 x 0.
        let passes: Vec<usize> = frame
            .split(|(_, text)| text.starts_with("UseProgram"))
            .map(|part| count(part, "DrawElements"))
            .collect();
        assert_eq!(passes[..2], [0, 98]);
        assert!(passes[2] > 0, "{passes:?}");
        assert_eq!(count(frame, "UseProgram"), 2);
        assert_eq!(count(frame, "BindFramebuffer"), 2);
    });
}
