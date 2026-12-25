//! The GPU process tests (ADR 0060 section 11): the real `swb
//! --gpu-process` of this test build (`CARGO_BIN_EXE_swb`, with the Cargo
//! feature `webgl`), started by a `GpuHost` on llvmpipe (Mesa's EGL vendor
//! file, two llvmpipe threads; `GpuHost::for_tests` fails on any other
//! renderer). Contexts, draws, reads, presents, resizes,
//! `preserveDrawingBuffer`, driver errors and rejected programs, a bad
//! record, a crash, a hang (one endless shader on llvmpipe, 64 x 64, a
//! deadline of 1.5 s), the end of the process when its browser dies, and
//! the wrong binaries.
//!
//! Run with `just check-webgl` (it needs EGL and Mesa's llvmpipe).

use std::path::Path;
use std::time::{Duration, Instant};

use swb_gpu_ipc::{
    AttribType, BUILD_ID, BufferSource, BufferTarget, BufferUsage, Capability, Channel, Command,
    ContextAttributes, Data, DrawMode, ErrorCode, Event, FramebufferTarget, GpuHost, HostConfig,
    Loss, LossReason, PixelFormat, PixelStore, PixelType, ReadRequest, ShaderKind, SizedFormat,
    TEST_DEADLINE, TextureTarget, UniformName, UniformValues, encode_uniform_names, test_binary,
};

const SIZE: u32 = 64;
const COLOR_BUFFER_BIT: u32 = 0x4000;

fn binary() -> &'static Path {
    Path::new(env!("CARGO_BIN_EXE_swb"))
}

fn host() -> GpuHost {
    GpuHost::for_tests(Some(binary()), TEST_DEADLINE)
}

fn attributes(antialias: bool, preserve: bool) -> ContextAttributes {
    ContextAttributes {
        alpha: true,
        depth: true,
        stencil: false,
        antialias,
        preserve_drawing_buffer: preserve,
    }
}

const VERTEX: &str = "#version 300 es
layout(location = 0) in vec2 a_position;
void main() { gl_Position = vec4(a_position, 0.0, 1.0); }
";

const FRAGMENT: &str = "#version 300 es
precision mediump float;
uniform vec4 u_color;
out vec4 color;
void main() { color = u_color; }
";

/// A fragment shader that never ends on llvmpipe: a loop whose exit the
/// compiler cannot prove (`u_stop` is 0).
const ENDLESS: &str = "#version 300 es
precision highp float;
uniform float u_stop;
out vec4 color;
void main() {
    float x = 0.0;
    for (;;) {
        x += 1.0;
        if (x < u_stop) { break; }
    }
    color = vec4(x);
}
";

/// The bytes of floats.
fn floats(values: &[f32]) -> Vec<u8> {
    values.iter().flat_map(|v| v.to_le_bytes()).collect()
}

/// Records a program of `fragment` with one uniform (`name`, element 0 is
/// uniform location 0) and a buffer of the two triangles of the rectangle
/// from (-1, `bottom`) to (1, 1) in clip space, as attribute 0; the program
/// is in use. Ids: shaders 1 and 2, program 1, buffer 1.
fn setup(channel: &mut Channel, context: u32, fragment: &str, name: &str, bottom: f32) {
    let uniforms = encode_uniform_names(&[UniformName {
        name: name.to_owned(),
        size: 1,
    }]);
    let quad = floats(&[
        -1.0, bottom, 1.0, bottom, 1.0, 1.0, -1.0, bottom, 1.0, 1.0, -1.0, 1.0,
    ]);
    let commands = [
        Command::CreateShader {
            shader: 1,
            kind: ShaderKind::Vertex,
        },
        Command::CompileShader {
            shader: 1,
            source: Data::Inline(VERTEX.as_bytes()),
        },
        Command::CreateShader {
            shader: 2,
            kind: ShaderKind::Fragment,
        },
        Command::CompileShader {
            shader: 2,
            source: Data::Inline(fragment.as_bytes()),
        },
        Command::CreateProgram { program: 1 },
        Command::AttachShader {
            program: 1,
            shader: 1,
        },
        Command::AttachShader {
            program: 1,
            shader: 2,
        },
        Command::LinkProgram {
            program: 1,
            uniforms: Data::Inline(&uniforms),
        },
        Command::UseProgram { program: Some(1) },
        Command::CreateBuffer { buffer: 1 },
        Command::BindBuffer {
            target: BufferTarget::Array,
            buffer: Some(1),
        },
        Command::BufferData {
            target: BufferTarget::Array,
            source: BufferSource::Data(Data::Inline(&quad)),
            usage: BufferUsage::StaticDraw,
        },
        Command::EnableVertexAttribArray { index: 0 },
        Command::VertexAttribPointer {
            index: 0,
            size: 2,
            kind: AttribType::Float,
            normalized: false,
            stride: 0,
            offset: 0,
        },
    ];
    for command in &commands {
        channel.record(context, command).expect("a record");
    }
}

/// Records `uniform4f(location 0, color)`, a clear and the draw of the
/// rectangle at the size `width` x `height`.
fn draw(channel: &mut Channel, context: u32, color: [f32; 4], width: u32, height: u32) {
    let commands = [
        Command::Uniform {
            location: 0,
            values: UniformValues::Float {
                components: 4,
                values: color.to_vec(),
            },
        },
        Command::Viewport {
            x: 0,
            y: 0,
            width,
            height,
        },
        Command::Clear {
            mask: COLOR_BUFFER_BIT,
        },
        Command::DrawArrays {
            mode: DrawMode::Triangles,
            first: 0,
            count: 6,
        },
    ];
    for command in &commands {
        channel.record(context, command).expect("a record");
    }
}

/// Presents and gives the frame image.
fn present(channel: &mut Channel, context: u32, width: u32, height: u32) -> Vec<u8> {
    let sequence = channel.present(context).expect("a present");
    channel
        .wait_presented(context, sequence)
        .expect("presented");
    let mut frame = vec![0u8; (width * height * 4) as usize];
    channel.read_frame(context, &mut frame).expect("the frame");
    frame
}

/// The RGBA of a pixel of rows that are `width` wide.
fn pixel(image: &[u8], width: u32, x: u32, y: u32) -> [u8; 4] {
    let i = ((y * width + x) * 4) as usize;
    [image[i], image[i + 1], image[i + 2], image[i + 3]]
}

/// Flushes and waits for the flush; gives the events.
fn complete(channel: &mut Channel) -> Vec<Event> {
    if let Some(sequence) = channel.flush().expect("a flush") {
        channel.wait_completed(sequence).expect("completed");
    }
    channel.take_events()
}

const RED: [u8; 4] = [255, 0, 0, 255];
const CLEAR: [u8; 4] = [0, 0, 0, 0];

#[test]
fn the_frame_image_is_the_drawn_pixels_top_row_first() {
    let host = host();
    let ready = host.ready().expect("ready");
    assert!(ready.robust_access);
    for antialias in [false, true] {
        let mut channel = Channel::new(&host);
        let context = channel
            .create_context(attributes(antialias, true), SIZE, SIZE)
            .expect("a context");
        // The upper half of clip space: the top 32 rows of the image.
        setup(&mut channel, context, FRAGMENT, "u_color", 0.0);
        draw(&mut channel, context, [1.0, 0.0, 0.0, 1.0], SIZE, SIZE);
        let frame = present(&mut channel, context, SIZE, SIZE);
        for (x, y, expected) in [(0, 0, RED), (63, 31, RED), (0, 32, CLEAR), (40, 63, CLEAR)] {
            assert_eq!(
                pixel(&frame, SIZE, x, y),
                expected,
                "antialias {antialias}, ({x}, {y})"
            );
        }
        // readPixels of framebuffer 0: bottom row first.
        let pack = PixelStore {
            alignment: 4,
            ..PixelStore::TIGHT
        };
        let pixels = channel
            .read(
                context,
                ReadRequest::Pixels {
                    x: 0,
                    y: 0,
                    width: SIZE,
                    height: SIZE,
                    format: PixelFormat::Rgba,
                    kind: PixelType::UnsignedByte,
                    pack,
                    offset: 0,
                },
                u64::from(SIZE * SIZE * 4),
            )
            .expect("readPixels");
        assert_eq!(pixel(&pixels, SIZE, 5, 0), CLEAR);
        assert_eq!(pixel(&pixels, SIZE, 5, 63), RED);
        // A read of the drawing buffer equals the frame image.
        let canvas = channel
            .read(
                context,
                ReadRequest::DrawingBuffer { offset: 0 },
                u64::from(SIZE * SIZE * 4),
            )
            .expect("a canvas read");
        assert_eq!(canvas, frame);
        assert!(
            complete(&mut channel)
                .iter()
                .all(|e| matches!(e, Event::Completed { .. }))
        );
    }
}

#[test]
fn preserve_drawing_buffer_false_clears_after_the_present() {
    let host = host();
    for preserve in [false, true] {
        let mut channel = Channel::new(&host);
        let context = channel
            .create_context(attributes(true, preserve), SIZE, SIZE)
            .expect("a context");
        setup(&mut channel, context, FRAGMENT, "u_color", -1.0);
        draw(&mut channel, context, [1.0, 0.0, 0.0, 1.0], SIZE, SIZE);
        let frame = present(&mut channel, context, SIZE, SIZE);
        assert_eq!(pixel(&frame, SIZE, 10, 10), RED);
        let after = channel
            .read(
                context,
                ReadRequest::DrawingBuffer { offset: 0 },
                u64::from(SIZE * SIZE * 4),
            )
            .expect("a canvas read");
        let expected = if preserve { RED } else { CLEAR };
        assert_eq!(pixel(&after, SIZE, 10, 10), expected, "preserve {preserve}");
        // The page's state is back: a draw after the present works.
        draw(&mut channel, context, [0.0, 0.0, 1.0, 1.0], SIZE, SIZE);
        let frame = present(&mut channel, context, SIZE, SIZE);
        assert_eq!(pixel(&frame, SIZE, 10, 10), [0, 0, 255, 255]);
    }
}

#[test]
fn a_resize_clears_and_keeps_the_page_state() {
    let host = host();
    let mut channel = Channel::new(&host);
    let context = channel
        .create_context(attributes(true, true), SIZE, SIZE)
        .expect("a context");
    setup(&mut channel, context, FRAGMENT, "u_color", -1.0);
    draw(&mut channel, context, [1.0, 0.0, 0.0, 1.0], SIZE, SIZE);
    present(&mut channel, context, SIZE, SIZE);
    channel.resize(context, 32, 16).expect("a resize");
    let frame = present(&mut channel, context, 32, 16);
    assert!(frame.iter().all(|&b| b == 0), "cleared by the resize");
    // The page's scissor test stays on across a present, which ignores it
    // (the scissor box of a context without a surface may be empty).
    draw(&mut channel, context, [0.0, 1.0, 0.0, 1.0], 32, 16);
    let scissor = Command::Enable {
        capability: Capability::ScissorTest,
    };
    channel.record(context, &scissor).expect("a record");
    let frame = present(&mut channel, context, 32, 16);
    assert_eq!(pixel(&frame, 32, 0, 0), [0, 255, 0, 255]);
    assert_eq!(pixel(&frame, 32, 31, 15), [0, 255, 0, 255]);
}

#[test]
fn driver_errors_and_rejected_programs_are_reported() {
    let host = host();
    let mut channel = Channel::new(&host);
    let context = channel
        .create_context(attributes(false, false), SIZE, SIZE)
        .expect("a context");
    // More levels than a 4 x 4 texture has: INVALID_OPERATION from the
    // driver (OpenGL ES 3.0.6 §3.8.4), which the browser would catch.
    for command in [
        Command::CreateTexture { texture: 1 },
        Command::BindTexture {
            target: TextureTarget::Texture2d,
            texture: Some(1),
        },
        Command::TexStorage2d {
            target: TextureTarget::Texture2d,
            levels: 5,
            format: SizedFormat::Rgba8,
            width: 4,
            height: 4,
        },
    ] {
        channel.record(context, &command).expect("a record");
    }
    // A shader that the driver rejects (the checker would not let it
    // through).
    setup(
        &mut channel,
        context,
        "#version 300 es\nvoid main() { not_a_function(); }\n",
        "u",
        0.0,
    );
    let events = complete(&mut channel);
    assert!(
        events.contains(&Event::Errors {
            context,
            codes: vec![ErrorCode::InvalidOperation]
        }),
        "{events:?}"
    );
    let failed = events.iter().find_map(|e| match e {
        Event::ProgramFailed {
            program,
            shader_log,
            link_log,
            ..
        } => Some((*program, shader_log.clone(), link_log.clone())),
        _ => None,
    });
    let (program, shader_log, _) = failed.expect("ProgramFailed");
    assert_eq!(program, 1);
    assert!(shader_log.starts_with("fragment shader: "), "{shader_log}");
    // Draws with the rejected program are dropped, the context lives.
    draw(&mut channel, context, [1.0; 4], SIZE, SIZE);
    let frame = present(&mut channel, context, SIZE, SIZE);
    assert!(frame.iter().all(|&b| b == 0));
    assert!(!channel.is_lost(context));
}

#[test]
fn data_through_the_transfer_area_and_zeroed_buffers() {
    let host = host();
    let mut channel = Channel::new(&host);
    let context = channel
        .create_context(attributes(false, true), SIZE, SIZE)
        .expect("a context");
    setup(&mut channel, context, FRAGMENT, "u_color", -1.0);
    // The same rectangle, followed by zeros up to 80 KiB: too large to
    // be inline, so it goes through the transfer area.
    let mut vertices = floats(&[
        -1.0, -1.0, 1.0, -1.0, 1.0, 1.0, -1.0, -1.0, 1.0, 1.0, -1.0, 1.0,
    ]);
    vertices.resize(80 << 10, 0);
    let data = channel.transfer(&vertices).expect("transfer data");
    assert!(matches!(data, Data::Transfer { .. }));
    for command in [
        Command::BufferData {
            target: BufferTarget::Array,
            source: BufferSource::Data(data),
            usage: BufferUsage::DynamicDraw,
        },
        // A buffer of 3 MiB of zeros, filled in parts by the GPU process.
        Command::CreateBuffer { buffer: 2 },
        Command::BindBuffer {
            target: BufferTarget::ElementArray,
            buffer: Some(2),
        },
        Command::BufferData {
            target: BufferTarget::ElementArray,
            source: BufferSource::Zeroed(3 << 20),
            usage: BufferUsage::StaticDraw,
        },
    ] {
        channel.record(context, &command).expect("a record");
    }
    draw(&mut channel, context, [1.0, 0.0, 0.0, 1.0], SIZE, SIZE);
    let events = complete(&mut channel);
    assert!(
        events.iter().all(|e| matches!(e, Event::Completed { .. })),
        "{events:?}"
    );
    assert_eq!(
        pixel(&present(&mut channel, context, SIZE, SIZE), SIZE, 7, 7),
        RED
    );
}

#[test]
fn a_bad_record_loses_its_context_only() {
    let host = host();
    let mut channel = Channel::new(&host);
    let bad = channel
        .create_context(attributes(false, false), SIZE, SIZE)
        .expect("a context");
    let good = channel
        .create_context(attributes(false, false), SIZE, SIZE)
        .expect("a context");
    // An attachment to framebuffer 0 (the drawing buffer): refused.
    for command in [
        Command::CreateTexture { texture: 1 },
        Command::FramebufferTexture2d {
            target: FramebufferTarget::Framebuffer,
            attachment: swb_gpu_ipc::Attachment::Color0,
            texture_target: swb_gpu_ipc::TextureImageTarget::Texture2d,
            texture: Some(1),
            level: 0,
        },
        Command::Clear {
            mask: COLOR_BUFFER_BIT,
        },
    ] {
        channel.record(bad, &command).expect("a record");
    }
    setup(&mut channel, good, FRAGMENT, "u_color", -1.0);
    draw(&mut channel, good, [1.0, 0.0, 0.0, 1.0], SIZE, SIZE);
    let events = complete(&mut channel);
    assert!(
        events.contains(&Event::ContextLost {
            context: bad,
            loss: Loss::Gpu(LossReason::BadCommand)
        }),
        "{events:?}"
    );
    assert!(channel.is_lost(bad));
    let frame = present(&mut channel, good, SIZE, SIZE);
    assert_eq!(pixel(&frame, SIZE, 1, 1), RED);
}

#[test]
fn a_crash_loses_the_contexts_and_a_new_process_starts() {
    let host = host();
    let mut channel = Channel::new(&host);
    let context = channel
        .create_context(attributes(true, false), SIZE, SIZE)
        .expect("a context");
    let first = host.process_id().expect("a process");
    channel.test_crash().expect("sent");
    let events = poll_until_lost(&mut channel);
    assert!(
        events.contains(&Event::ContextLost {
            context,
            loss: Loss::ProcessEnded
        }),
        "{events:?}"
    );
    assert_eq!(host.process_ends(), 1);
    assert_eq!(channel.blame_count(), 0, "no flush was in flight");
    // A restart works: a new process, a new context that draws.
    let context = channel
        .create_context(attributes(true, false), SIZE, SIZE)
        .expect("a context on a new process");
    assert_ne!(host.process_id(), Some(first));
    setup(&mut channel, context, FRAGMENT, "u_color", -1.0);
    draw(&mut channel, context, [1.0, 0.0, 0.0, 1.0], SIZE, SIZE);
    assert_eq!(
        pixel(&present(&mut channel, context, SIZE, SIZE), SIZE, 3, 3),
        RED
    );
}

#[test]
fn an_endless_shader_is_ended_by_the_deadline() {
    // The only endless shader of the tests: llvmpipe, 64 x 64, two
    // threads, a deadline of 1.5 s.
    let host = GpuHost::for_tests(Some(binary()), Duration::from_millis(1500));
    let mut channel = Channel::new(&host);
    let context = channel
        .create_context(attributes(false, false), SIZE, SIZE)
        .expect("a context");
    setup(&mut channel, context, ENDLESS, "u_stop", -1.0);
    for command in [
        // A context without a surface starts with an empty viewport.
        Command::Viewport {
            x: 0,
            y: 0,
            width: SIZE,
            height: SIZE,
        },
        Command::DrawArrays {
            mode: DrawMode::Triangles,
            first: 0,
            count: 6,
        },
    ] {
        channel.record(context, &command).expect("a record");
    }
    let start = Instant::now();
    let sequence = channel.flush().expect("a flush").expect("records");
    assert!(channel.wait_completed(sequence).is_err(), "never completes");
    let waited = start.elapsed();
    assert!(waited < Duration::from_secs(10), "{waited:?}");
    assert!(channel.take_events().contains(&Event::ContextLost {
        context,
        loss: Loss::ProcessEnded
    }));
    assert_eq!(channel.blame_count(), 1, "its reply was late");
    assert_eq!(host.process_ends(), 1);
    // A restart works.
    let context = channel
        .create_context(attributes(false, false), SIZE, SIZE)
        .expect("a context on a new process");
    setup(&mut channel, context, FRAGMENT, "u_color", -1.0);
    draw(&mut channel, context, [1.0, 0.0, 0.0, 1.0], SIZE, SIZE);
    assert_eq!(
        pixel(&present(&mut channel, context, SIZE, SIZE), SIZE, 3, 3),
        RED
    );
}

/// ADR 0179 section 11: macOS ends work that hangs the GPU, most often after
/// about half a second, and goes on. A page that does it is blamed: after
/// one long hang or two short ones. The third blame takes WebGL from it.
/// Run by hand, alone:
///
/// ```text
/// cargo test -p swb --features webgl --test gpu_process -- --ignored --exact \
///     a_page_that_hangs_the_gpu_again_and_again_loses_webgl
/// ```
#[cfg(target_os = "macos")]
#[test]
#[ignore = "hangs the GPU of the machine at least three times, for about half a second each"]
fn a_page_that_hangs_the_gpu_again_and_again_loses_webgl() {
    let mut config = HostConfig::for_tests(Some(binary()));
    config
        .env
        .push(("SWB_WEBGL_RENDERER".into(), "accelerated".into()));
    let host = GpuHost::new(config);
    let mut channel = Channel::new(&host);
    // Another page that draws at the same time keeps its blame of 0.
    let mut other = Channel::new(&host);
    for blame in 1..=3 {
        let bystander = other
            .create_context(attributes(true, false), SIZE, SIZE)
            .expect("a context of the other page");
        setup(&mut other, bystander, FRAGMENT, "u_color", -1.0);
        let context = channel
            .create_context(attributes(false, false), SIZE, SIZE)
            .expect("a context");
        setup(&mut channel, context, ENDLESS, "u_stop", -1.0);
        let red = [1.0, 0.0, 0.0, 1.0];
        let mut hangs = 0;
        while channel.blame_count() < blame {
            hangs += 1;
            assert!(hangs <= 2, "blamed after two hangs at the latest");
            for command in [
                Command::Viewport {
                    x: 0,
                    y: 0,
                    width: SIZE,
                    height: SIZE,
                },
                Command::DrawArrays {
                    mode: DrawMode::Triangles,
                    first: 0,
                    count: 6,
                },
            ] {
                channel.record(context, &command).expect("a record");
            }
            // The work of the other page is there first in the second round.
            if blame == 2 {
                draw(&mut other, bystander, red, SIZE, SIZE);
                other.flush().expect("a flush of the other page");
            }
            let start = Instant::now();
            let sequence = channel.flush().expect("a flush").expect("records");
            draw(&mut other, bystander, red, SIZE, SIZE);
            other.flush().expect("a flush of the other page");
            let result = channel.wait_completed(sequence);
            println!(
                "blame {blame}, hang {hangs}: {result:?} after {:?}",
                start.elapsed()
            );
        }
        assert_eq!(channel.blame_count(), blame);
        assert_eq!(host.process_ends(), blame);
        poll_until_lost(&mut other);
        assert_eq!(other.blame_count(), 0, "the other page");
    }
    assert!(
        channel
            .create_context(attributes(false, false), SIZE, SIZE)
            .is_err(),
        "the page has no WebGL"
    );
    other
        .create_context(attributes(true, false), SIZE, SIZE)
        .expect("the other page has WebGL");
}

/// The helper process of [`the_gpu_process_ends_with_its_browser`]: holds
/// a GPU process, prints its PID and waits to be killed.
#[test]
#[ignore = "a helper that the test below starts"]
fn helper_holds_a_gpu_process() {
    if std::env::var_os("SWB_GPU_TEST_HELPER").is_none() {
        return;
    }
    let host = host();
    let pid = host.process_id().expect("a process");
    println!("gpu-pid {pid}");
    std::thread::sleep(Duration::from_secs(60));
}

#[test]
fn the_gpu_process_ends_with_its_browser() {
    use std::io::BufRead as _;
    let mut helper = std::process::Command::new(std::env::current_exe().expect("the test binary"))
        .args([
            "--exact",
            "helper_holds_a_gpu_process",
            "--ignored",
            "--nocapture",
            "--test-threads=1",
        ])
        .env("SWB_GPU_TEST_HELPER", "1")
        .stdout(std::process::Stdio::piped())
        .spawn()
        .expect("the helper starts");
    let stdout = helper.stdout.take().expect("piped");
    let mut pid = None;
    for line in std::io::BufReader::new(stdout).lines() {
        let line = line.expect("a line");
        // libtest may print "test NAME ... " before the line.
        if let Some((_, number)) = line.split_once("gpu-pid ") {
            pid = number
                .split_whitespace()
                .next()
                .and_then(|n| n.parse().ok());
            break;
        }
    }
    let pid = pid.expect("the helper's GPU process");
    assert!(running(pid), "the GPU process runs");
    // The browser dies without any cleanup.
    helper.kill().expect("SIGKILL to the helper");
    helper.wait().expect("reaped");
    let until = Instant::now() + Duration::from_secs(10);
    while running(pid) {
        assert!(
            Instant::now() < until,
            "the GPU process {pid} outlived its browser"
        );
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// True if the process exists and has not ended (a zombie has ended).
#[cfg(not(target_os = "macos"))]
fn running(pid: u32) -> bool {
    std::fs::read_to_string(format!("/proc/{pid}/stat")).is_ok_and(|stat| {
        // The state follows the command name in parentheses.
        stat.rsplit_once(')')
            .and_then(|(_, rest)| rest.split_whitespace().next())
            .is_some_and(|state| state != "Z" && state != "X")
    })
}

/// True if the process exists and has not ended (a zombie has ended):
/// macOS has no `/proc`, so `ps` gives the state.
#[cfg(target_os = "macos")]
fn running(pid: u32) -> bool {
    let output = std::process::Command::new("/bin/ps")
        .args(["-o", "stat=", "-p", &pid.to_string()])
        .output()
        .expect("ps runs");
    let state = String::from_utf8_lossy(&output.stdout);
    let state = state.trim();
    !state.is_empty() && !state.starts_with('Z')
}

/// Polls until a context is lost (at most 30 s).
fn poll_until_lost(channel: &mut Channel) -> Vec<Event> {
    let until = Instant::now() + Duration::from_secs(30);
    let mut all = Vec::new();
    loop {
        let events = channel.poll();
        let lost = events
            .iter()
            .any(|e| matches!(e, Event::ContextLost { .. }));
        all.extend(events);
        if lost {
            return all;
        }
        assert!(Instant::now() < until, "no context was lost");
        std::thread::sleep(Duration::from_millis(10));
    }
}

/// The start error of `binary` (a host on it fails), as text.
fn start_error(config: HostConfig) -> String {
    let host = GpuHost::new(config);
    let error = host.ready().expect_err("the start fails").to_string();
    assert!(host.disabled().is_some(), "WebGL is off after it");
    error
}

#[test]
fn wrong_binaries_give_errors_that_name_the_path_and_the_cause() {
    let scratch = std::env::temp_dir().join(format!("swb-gpu-process-{}", std::process::id()));
    std::fs::create_dir_all(&scratch).expect("a scratch directory");

    let missing = scratch.join("no-such-swb");
    let text = start_error(HostConfig::new(missing.clone()));
    assert!(text.contains(&missing.display().to_string()), "{text}");
    assert!(text.contains("does not exist"), "{text}");

    // A file that is not a program.
    let data = scratch.join("not-a-program");
    std::fs::write(&data, "text").expect("a file");
    let text = start_error(HostConfig::new(data));
    assert!(text.contains("is not an executable file"), "{text}");

    // A program that is not swb: this test binary.
    let other = std::env::current_exe().expect("the test binary");
    let text = start_error(HostConfig::new(other));
    assert!(text.contains("before its Hello"), "{text}");

    // A build without the feature `webgl` (as `swb` prints and exits in
    // one; the default-feature binary itself is tested in
    // `gpu_process_flag.rs` by `just check`).
    let script = scratch.join("swb-without-webgl");
    std::fs::write(
        &script,
        "#!/bin/sh\necho 'swb: this build has no WebGL (no GPU process)' >&2\nexit 2\n",
    )
    .expect("a script");
    make_executable(&script);
    let text = start_error(HostConfig::new(script));
    assert!(text.contains("exit status 2"), "{text}");
    assert!(text.contains("`webgl`"), "{text}");

    // A stale binary: another build id.
    let mut config = HostConfig::for_tests(Some(binary()));
    config.build_id = BUILD_ID ^ 1;
    let text = start_error(config);
    assert!(text.contains("different build"), "{text}");
    assert!(
        text.contains(&test_binary(Some(binary())).display().to_string()),
        "{text}"
    );
    let _ = std::fs::remove_dir_all(&scratch);
}

fn make_executable(path: &Path) {
    use std::os::unix::fs::PermissionsExt as _;
    let mut permissions = std::fs::metadata(path).expect("metadata").permissions();
    permissions.set_mode(0o755);
    std::fs::set_permissions(path, permissions).expect("chmod");
}
