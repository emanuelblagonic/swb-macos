//! The present, the reports of the GPU process and the losses of M23 step
//! 5a4a against a [`Recorder`] (no GPU process): which calls make a
//! present, the frame in the canvas bitmap (premultiplied, opaque), the
//! driver's errors and rejected programs between tasks, and the losses that
//! may be restored. The engine tests (`crates/engine/tests/webgl.rs`) run
//! the same paths with a GPU process.

#![allow(clippy::unwrap_used, reason = "tests")]

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

use swb_canvas::{Canvas, DocumentCanvasState};
use swb_gpu_ipc::{ErrorCode, Event, Loss};

use super::context::{Context, Param};
use super::drawing::Attributes;
use super::errors::CONTEXT_LOST_WEBGL;
use super::page::{PAGE_CONTEXTS, PageGl};
use super::present::Frames;
use super::sink::{GpuSink, HostBudget, Recorder};
use super::tests::{context_on, error, own, page as new_page};
use super::tests_objects::{FS, VS, program};

const COLOR_BUFFER_BIT: u32 = 0x4000;
const LINK_STATUS: u32 = 0x8B82;
const OUT_OF_MEMORY: u32 = 0x0505;

/// A context of `attributes` on a recorder whose frames are `pixel`, with
/// a canvas bitmap of the engine's kind.
fn presented(
    attributes: Attributes,
    pixel: [u8; 4],
) -> (
    Context,
    Rc<RefCell<Recorder>>,
    Rc<RefCell<Canvas>>,
    DocumentCanvasState,
) {
    let (page, recorder) = new_page();
    recorder.borrow_mut().pixel = pixel;
    let ctx = context_on(&page, (2, 2), attributes);
    let budget = DocumentCanvasState::default();
    let canvas = Rc::new(RefCell::new(Canvas::new(2, 2, !attributes.alpha, &budget)));
    canvas
        .borrow_mut()
        .set_frame_source(Some(Rc::new(Frames::of(&ctx))));
    *ctx.shared.canvas.borrow_mut() = Rc::downgrade(&canvas);
    (ctx, recorder, canvas, budget)
}

/// The first pixel of the canvas bitmap after a present.
fn present(canvas: &Rc<RefCell<Canvas>>) -> [u8; 4] {
    let mut canvas = canvas.borrow_mut();
    canvas.request_frame();
    canvas.fill_frame();
    let bitmap = canvas.snapshot().unwrap();
    bitmap.data()[..4].try_into().unwrap()
}

/// WebGL 1 §2.2: a context is presented after its creation, a clear or a
/// draw into the drawing buffer, and a resize; not after other calls or a
/// draw into a framebuffer.
#[test]
fn what_makes_a_present() {
    let (mut gl, recorder, canvas, budget) = presented(Attributes::default(), [255, 0, 0, 255]);
    let id = gl.shared.id;
    assert_eq!(present(&canvas), [255, 0, 0, 255]);
    assert_eq!(recorder.borrow().presents, [id]);
    assert!(canvas.borrow_mut().take_changed());
    budget.take_changed();
    // Nothing drew: no present, the bitmap stays.
    gl.set_capability(0x0B71, true);
    assert!(!budget.take_changed());
    assert_eq!(present(&canvas), [255, 0, 0, 255]);
    assert_eq!(recorder.borrow().presents.len(), 1);
    // A clear marks the canvas: the page's frame is outdated.
    gl.clear(COLOR_BUFFER_BIT);
    assert!(budget.take_changed());
    present(&canvas);
    assert_eq!(recorder.borrow().presents.len(), 2);
    // A clear of a framebuffer is not a draw into the drawing buffer.
    gl.shadow.framebuffers.draw = Some(1);
    gl.record(&swb_gpu_ipc::Command::Clear {
        mask: COLOR_BUFFER_BIT,
    });
    gl.shadow.framebuffers.draw = None;
    present(&canvas);
    assert_eq!(recorder.borrow().presents.len(), 2);
    // A resize: a new bitmap of the new size, presented.
    gl.resize((3, 1));
    assert_eq!(gl.shared.size.get(), (3, 1));
    assert_eq!((canvas.borrow().width(), canvas.borrow().height()), (3, 1));
    present(&canvas);
    assert_eq!(recorder.borrow().presents.len(), 3);
    assert_eq!(error(&mut gl), 0);
}

/// The frames become the premultiplied bitmap (ADR 0051 section 3).
#[test]
fn frames_are_premultiplied() {
    let straight = Attributes {
        premultiplied_alpha: false,
        ..Attributes::default()
    };
    let (_gl, _, canvas, _) = presented(straight, [255, 0, 0, 128]);
    assert_eq!(present(&canvas), [128, 0, 0, 128]);
    // A premultiplied color above its alpha is cut to it.
    let (_gl, _, canvas, _) = presented(Attributes::default(), [255, 0, 0, 128]);
    assert_eq!(present(&canvas), [128, 0, 0, 128]);
    let opaque = Attributes {
        alpha: false,
        ..Attributes::default()
    };
    let (_gl, _, canvas, _) = presented(opaque, [255, 0, 0, 0]);
    assert_eq!(present(&canvas), [255, 0, 0, 255]);
}

/// A lost context presents nothing, and an open present is dropped.
#[test]
fn a_lost_context_presents_nothing() {
    let (gl, recorder, canvas, _) = presented(Attributes::default(), [255, 0, 0, 255]);
    canvas.borrow().request_frame();
    gl.page.lose_all();
    canvas.borrow_mut().fill_frame();
    let bitmap = canvas.borrow().snapshot().unwrap();
    assert_eq!(&bitmap.data()[..4], &[0, 0, 0, 0]);
    gl.shared.drew.set(true);
    canvas.borrow().request_frame();
    assert_eq!(recorder.borrow().presents.len(), 1);
}

/// ADR 0060 section 3: the driver's errors join the flags at the next
/// call, and a program that it rejected counts as not linked.
#[test]
fn reports_of_the_gpu_process() {
    let (page, recorder) = new_page();
    let mut gl = context_on(&page, (8, 8), Attributes::default());
    let id = gl.shared.id;
    let p = program(&mut gl, VS, FS);
    recorder.borrow_mut().events = vec![
        Event::Errors {
            context: id,
            codes: vec![ErrorCode::OutOfMemory],
        },
        Event::ProgramFailed {
            context: id,
            program: p,
            shader_log: String::new(),
            link_log: "the driver's log".to_owned(),
        },
        // Another context's report is not this one's.
        Event::Errors {
            context: id + 1,
            codes: vec![ErrorCode::InvalidValue],
        },
        Event::Completed { sequence: 1 },
    ];
    page.poll();
    assert_eq!(
        gl.program_parameter(own(&gl, p).unwrap(), LINK_STATUS),
        Param::Bool(true),
        "applied at the next call through the bindings"
    );
    gl.apply_reports();
    assert_eq!(error(&mut gl), OUT_OF_MEMORY);
    assert_eq!(
        gl.program_parameter(own(&gl, p).unwrap(), LINK_STATUS),
        Param::Bool(false)
    );
}

/// ADR 0060 section 5: a loss that the GPU process reports, a context that
/// the sink lost and a flush that fails lose the contexts restorably; the
/// context limit does not.
#[test]
fn losses_and_whether_they_are_restored() {
    let (page, recorder) = new_page();
    let mut a = context_on(&page, (8, 8), Attributes::default());
    let mut b = context_on(&page, (8, 8), Attributes::default());
    recorder.borrow_mut().events = vec![Event::ContextLost {
        context: a.shared.id,
        loss: Loss::ProcessEnded,
    }];
    page.poll();
    assert!(!a.live());
    assert!(a.shared.restorable.get());
    assert_eq!(a.get_error(), CONTEXT_LOST_WEBGL);
    assert!(b.live());
    recorder.borrow_mut().lost.push(b.shared.id);
    assert_eq!(page.end_of_task().len(), 2);
    assert!(!b.live());
    assert!(b.shared.restorable.get());
    assert!(page.restore_allowed());
    recorder.borrow_mut().refuse_contexts = true;
    assert!(!page.restore_allowed());

    let (page, _) = page_with_failing_flush();
    let mut c = context_on(&page, (8, 8), Attributes::default());
    c.set_capability(0x0B71, true);
    assert!(c.live());
    assert_eq!(page.end_of_task().len(), 1);
    assert!(!c.live());
    assert!(c.shared.restorable.get());

    let (page, _) = new_page();
    let mut all: Vec<Context> = (0..=PAGE_CONTEXTS)
        .map(|_| context_on(&page, (1, 1), Attributes::default()))
        .collect();
    assert!(!all[0].live());
    assert!(!all[0].shared.restorable.get(), "the context limit");
}

/// A sink whose flushes fail (a GPU process that ended).
fn page_with_failing_flush() -> (Rc<PageGl>, Rc<RefCell<FailingFlush>>) {
    let sink = Rc::new(RefCell::new(FailingFlush(Recorder::default())));
    let dynamic: Rc<RefCell<dyn GpuSink>> = sink.clone();
    (
        Rc::new(PageGl::new(dynamic, Arc::new(HostBudget::default()))),
        sink,
    )
}

#[derive(Debug)]
struct FailingFlush(Recorder);

impl GpuSink for FailingFlush {
    fn ready(&mut self) -> Result<Option<Arc<swb_gpu_ipc::Ready>>, swb_gpu_ipc::HostError> {
        self.0.ready()
    }

    fn create_context(
        &mut self,
        attributes: swb_gpu_ipc::ContextAttributes,
        width: u32,
        height: u32,
    ) -> Result<u32, swb_gpu_ipc::HostError> {
        self.0.create_context(attributes, width, height)
    }

    fn resize(&mut self, c: u32, w: u32, h: u32) -> Result<(), swb_gpu_ipc::HostError> {
        self.0.resize(c, w, h)
    }

    fn destroy_context(&mut self, c: u32) -> Result<(), swb_gpu_ipc::HostError> {
        self.0.destroy_context(c)
    }

    fn record(
        &mut self,
        context: u32,
        command: &swb_gpu_ipc::Command<'_>,
    ) -> Result<(), swb_gpu_ipc::HostError> {
        self.0.record(context, command)
    }

    fn transfer(
        &mut self,
        bytes: &[u8],
    ) -> Result<swb_gpu_ipc::Data<'static>, swb_gpu_ipc::HostError> {
        self.0.transfer(bytes)
    }

    fn flush(&mut self) -> Result<(), swb_gpu_ipc::HostError> {
        Err(swb_gpu_ipc::HostError::ProcessEnded)
    }

    fn is_lost(&self, c: u32) -> bool {
        self.0.is_lost(c)
    }
}
