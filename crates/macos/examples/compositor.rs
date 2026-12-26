//! Shows frames of the compositor in a real window for a few seconds: moving
//! tiles under a blurred bar with rounded corners, with a change of the window's
//! size on the way. Then it prints how the frames went.
//!
//! `cargo run -p swb-macos --example compositor [frames]`

fn main() {
    #[cfg(target_os = "macos")]
    demo::run();
}

#[cfg(target_os = "macos")]
mod demo {
    use std::time::{Duration, Instant};

    use swb_macos::{
        Backdrop, Clip, Compositor, CompositorError, FilterStep, Picture, PixelArea, Quad,
        RoundedBox, Step,
    };
    use winit::application::ApplicationHandler;
    use winit::dpi::LogicalSize;
    use winit::event::WindowEvent;
    use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
    use winit::window::{Window, WindowId, WindowLevel};

    /// The side of a tile in px.
    const TILE: u32 = 256;

    #[derive(Default)]
    struct Demo {
        // Dropped before the window.
        compositor: Option<Compositor>,
        window: Option<Window>,
        frames: u32,
        shown: u32,
        busy: u32,
        longest: Duration,
        started: Option<Instant>,
    }

    pub(super) fn run() {
        let frames = std::env::args().nth(1).and_then(|v| v.parse().ok());
        let mut demo = Demo {
            frames: frames.unwrap_or(300),
            ..Demo::default()
        };
        let events = EventLoop::new().expect("an event loop");
        events.set_control_flow(ControlFlow::Poll);
        events.run_app(&mut demo).expect("the window ran");
    }

    impl ApplicationHandler for Demo {
        fn resumed(&mut self, events: &ActiveEventLoop) {
            let attributes = Window::default_attributes()
                .with_title("swb: compositor")
                // Visible, but without the focus.
                .with_active(false)
                .with_window_level(WindowLevel::AlwaysOnTop)
                .with_inner_size(LogicalSize::new(800.0, 600.0));
            let window = events.create_window(attributes).expect("a window");
            let start = Instant::now();
            let mut compositor = Compositor::new(&window, Box::new(|| {})).expect("a compositor");
            println!("start of the compositor: {:.1?}", start.elapsed());
            for id in 0..4 {
                add_tile(&mut compositor, id);
            }
            window.request_redraw();
            self.compositor = Some(compositor);
            self.window = Some(window);
            self.started = Some(Instant::now());
        }

        fn window_event(&mut self, events: &ActiveEventLoop, _: WindowId, event: WindowEvent) {
            match event {
                WindowEvent::CloseRequested => events.exit(),
                WindowEvent::RedrawRequested => self.draw(events),
                _ => {}
            }
        }
    }

    impl Demo {
        fn draw(&mut self, events: &ActiveEventLoop) {
            let (Some(window), Some(compositor)) = (&self.window, &mut self.compositor) else {
                return;
            };
            let size = window.inner_size();
            let frame = picture((size.width, size.height), self.shown as f32);
            let start = Instant::now();
            match compositor.present(&frame) {
                Ok(()) => self.shown += 1,
                Err(CompositorError::Busy) => self.busy += 1,
                Err(error) => {
                    println!("failed: {error}");
                    events.exit();
                    return;
                }
            }
            self.longest = self.longest.max(start.elapsed());
            if self.shown == self.frames / 2 {
                let _ = window.request_inner_size(LogicalSize::new(900.0, 500.0));
            }
            if self.shown + self.busy < self.frames {
                window.request_redraw();
                return;
            }
            let time = self.started.map(|s| s.elapsed()).unwrap_or_default();
            println!(
                "{} frames in {time:.1?}, {} without a drawable, the longest call {:.1?}, \
                 the last frame on the graphics card {:?}",
                self.shown,
                self.busy,
                self.longest,
                compositor.gpu_time(),
            );
            self.compositor = None;
            events.exit();
        }
    }

    /// A tile with a frame, in a color of its own.
    fn add_tile(compositor: &mut Compositor, id: u64) {
        let colors = [[220, 60, 50], [40, 140, 70], [40, 80, 200], [240, 190, 40]];
        let [red, green, blue] = colors[id as usize % 4];
        let pixels: Vec<u8> = (0..TILE * TILE)
            .flat_map(|k| {
                let (x, y) = (k % TILE, k / TILE);
                let edge = x.min(y).min(TILE - 1 - x).min(TILE - 1 - y) < 8;
                if edge {
                    [255; 4]
                } else {
                    [red, green, blue, 255]
                }
            })
            .collect();
        compositor.create(id, TILE, TILE).expect("a texture");
        let area = PixelArea {
            x: 0,
            y: 0,
            width: TILE,
            height: TILE,
        };
        compositor.write(id, area, &pixels, TILE as usize * 4);
    }

    fn picture((width, height): (u32, u32), time: f32) -> Picture {
        let everywhere = Clip {
            rect: [0, 0, width as i32, height as i32],
            rounded: Vec::new(),
        };
        let scroll = (time * 6.0) % (2.0 * TILE as f32);
        let mut steps = Vec::new();
        for row in 0..height / TILE + 4 {
            for column in 0..=width / TILE {
                let side = TILE as f32;
                let (x, y) = (column as f32 * side, row as f32 * side - scroll);
                steps.push(Step::Quad(Quad {
                    texture: u64::from(row % 2 * 2 + column % 2),
                    source: [0.0, 0.0, side, side],
                    matrix: [1.0, 0.0, x, 0.0, 1.0, y, 0.0, 0.0, 1.0],
                    opacity: 1.0,
                    clip: everywhere.clone(),
                    nearest: false,
                }));
            }
        }
        let bar = [40, 40, width as i32 - 40, 240];
        steps.push(Step::Backdrop(Backdrop {
            rect: bar,
            steps: vec![FilterStep::Blur(30.0)],
            opacity: 1.0,
            clip: Clip {
                rect: bar,
                rounded: vec![RoundedBox {
                    rect: bar.map(|v| v as f32),
                    radii: [(48.0, 48.0); 4],
                }],
            },
            below: 0,
        }));
        Picture {
            size: (width, height),
            background: [1.0; 3],
            steps,
        }
    }
}
