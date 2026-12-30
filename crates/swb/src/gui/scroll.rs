//! The scroll of the window itself (ADR 0192): the window moves the last frame of a page
//! under the fingers of the user, also while a script of the page runs, and tells the
//! page how far.
//!
//! The page stays the one that scrolls. Each order of the wheel says how far the window
//! has moved the viewport for it, and a frame says which orders it has. So the window
//! shows the offset of the last frame plus the orders after it, and what a script does
//! with the offset comes with a frame.
//!
//! A gesture belongs to the viewport or to the page from its first movement on. The page
//! gets it where something else can scroll, or where a listener can cancel the wheel.
//!
//! A notch of a mouse wheel moves the viewport over some frames of the window
//! ([`WheelGlide`]). The page hears of each step.

use std::sync::{Arc, LazyLock};
use std::time::{Duration, Instant};

use swb_engine::{MovingPage, Point, WheelGlide};

use super::frame::PageFrame;
use super::host::Moved;

/// How long the window waits for a page before it shows a part of it that the page has
/// not drawn yet.
#[cfg_attr(not(target_os = "macos"), allow(dead_code, reason = "macOS only"))]
const PATIENCE_FOR_GAPS: Duration = Duration::from_millis(50);

/// `SWB_WINDOW_SCROLL=off`: only the page scrolls, to compare.
pub(super) fn enabled() -> bool {
    static ENABLED: LazyLock<bool> =
        LazyLock::new(|| std::env::var_os("SWB_WINDOW_SCROLL").is_none_or(|v| v != "off"));
    *ENABLED
}

/// Who has the movements of a gesture.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Gesture {
    /// There is none: each movement is for itself.
    #[default]
    None,
    /// It has not moved yet.
    New,
    Window,
    Page,
}

/// A movement that the page has not shown yet.
#[derive(Clone, Copy, Debug)]
struct Pending {
    order: u64,
    by: (f32, f32),
    #[cfg_attr(not(target_os = "macos"), allow(dead_code, reason = "macOS only"))]
    since: Instant,
}

/// The notches that still move the viewport.
#[derive(Debug)]
struct Glide {
    way: WheelGlide,
    start: Instant,
    /// How far they have moved it.
    done: Point,
}

/// How far the window has scrolled a page beyond its last frame.
#[derive(Debug, Default)]
pub(super) struct WindowScroll {
    /// The document of the last frame that can move.
    document: u64,
    page: Option<Arc<MovingPage>>,
    pending: Vec<Pending>,
    gesture: Gesture,
    glide: Option<Glide>,
}

impl WindowScroll {
    /// A frame of the page arrived.
    pub(super) fn take(&mut self, frame: &PageFrame) {
        let document = frame.moving.as_ref().map(|page| page.document());
        if let Some(document) = document.filter(|document| *document != self.document) {
            // What moved the last document is not for this one.
            self.document = document;
            self.pending.clear();
            self.glide = None;
            if self.gesture != Gesture::None {
                self.gesture = Gesture::New;
            }
        }
        self.page.clone_from(&frame.moving);
        self.pending.retain(|pending| pending.order > frame.seen);
    }

    /// A movement of the viewport, as the page gets it.
    pub(super) fn moved_by(&self, by: (f32, f32)) -> Moved {
        Moved {
            document: self.document,
            by,
        }
    }

    /// The window shows another page, or the same one anew.
    pub(super) fn forget(&mut self) {
        *self = WindowScroll::default();
    }

    /// The fingers go on the trackpad, or the gesture with its momentum ends.
    pub(super) fn gesture(&mut self, running: bool) {
        self.gesture = if running { Gesture::New } else { Gesture::None };
        if running {
            self.glide = None;
        }
    }

    /// The scroll offset that the window shows; `None` if only the page can scroll.
    pub(super) fn offset(&self) -> Option<Point> {
        let page = self.page.as_ref()?;
        let moves = self.pending.iter();
        Some(moves.fold(page.scroll(), |at, pending| page.scrolled(at, pending.by)))
    }

    /// The wheel turns by `by` CSS px at `place` (viewport coordinates; `None`: for the
    /// page itself), and the page will hear of it with the order `order`. Returns how far
    /// the window moves the viewport for it; `None` if the page has to decide. `notches`:
    /// the viewport moves later, in steps ([`WindowScroll::step`]).
    pub(super) fn turn(
        &mut self,
        order: u64,
        place: Option<Point>,
        by: (f32, f32),
        notches: bool,
    ) -> Option<(f32, f32)> {
        let Some(from) = self.offset() else {
            log::debug!("the page is one picture: it scrolls itself");
            return None;
        };
        let page = self.page.as_ref()?;
        let to = page.scrolled(from, by);
        let decided = match self.gesture {
            Gesture::Page => return None,
            Gesture::Window => true,
            // Without a gesture the viewport snaps at once: the page knows where.
            Gesture::None if page.snaps() => return None,
            Gesture::None | Gesture::New => false,
        };
        if !decided {
            if !page.takes_wheel(place, by, from) {
                log::debug!("the wheel at {place:?} is for the page");
                if self.gesture == Gesture::New {
                    self.gesture = Gesture::Page;
                }
                return None;
            }
            if to == from && !(notches && self.glide.is_some()) {
                // What the window knows of the page may be old.
                return None;
            }
            if self.gesture == Gesture::New {
                self.gesture = Gesture::Window;
            }
        }
        if notches {
            let left = self.glide.as_ref().map(|glide| glide.way.to() - glide.done);
            // Beyond the end of the page there is nothing to wait for.
            let left = left.unwrap_or_default();
            let end = page.scrolled(from, (left.x + by.0, left.y + by.1));
            self.glide = Some(Glide {
                way: WheelGlide::new(end - from, self.glide.is_some()),
                start: Instant::now(),
                done: Point::default(),
            });
            return Some((0.0, 0.0));
        }
        Some(self.moved(order, from, to))
    }

    /// The window moves the viewport from `from` to `to` with the order `order`. Returns
    /// how far.
    fn moved(&mut self, order: u64, from: Point, to: Point) -> (f32, f32) {
        let by = (to.x - from.x, to.y - from.y);
        if to != from {
            self.pending.push(Pending {
                order,
                by,
                since: Instant::now(),
            });
        }
        by
    }

    /// Moves the viewport on its way after a notch, to where it is now. Returns how far,
    /// for the page, which will hear of it with the order `order`; `None` if it does not
    /// move.
    pub(super) fn step(&mut self, order: u64) -> Option<(f32, f32)> {
        let glide = self.glide.as_ref()?;
        let (at, end) = glide.way.at(glide.start.elapsed().as_secs_f64() * 1000.0);
        let to_go = at - glide.done;
        let moved = self.offset().and_then(|from| {
            let page = self.page.as_ref()?;
            let to = page.scrolled(from, (to_go.x, to_go.y));
            (to != from).then_some((from, to))
        });
        let moved = moved.map(|(from, to)| self.moved(order, from, to));
        match &mut self.glide {
            Some(glide) if !end => {
                let (x, y) = moved.unwrap_or_default();
                glide.done = glide.done + Point::new(x, y);
            }
            glide => *glide = None,
        }
        moved
    }

    /// When the window shows the movements that no frame has yet, after a frame at the
    /// offset `shown`; `None` if there are none. A page that is ready soon draws them
    /// itself, with what its scripts do for them. `gaps`: the last frame had some.
    #[cfg_attr(not(target_os = "macos"), allow(dead_code, reason = "macOS only"))]
    pub(super) fn due(&self, shown: Point, refresh: Duration, gaps: bool) -> Option<Instant> {
        if let Some(glide) = &self.glide {
            return Some(glide.start);
        }
        let first = self.pending.first()?;
        let offset = self.offset()?;
        if offset == shown {
            return None;
        }
        let soon = first.since + refresh / 2;
        if gaps || soon > Instant::now() {
            return Some(soon);
        }
        let page = self.page.as_ref()?;
        let new_gaps = page.at(offset).is_some_and(|picture| picture.gaps);
        Some(if new_gaps {
            first.since + PATIENCE_FOR_GAPS
        } else {
            soon
        })
    }
}

#[cfg(test)]
mod tests {
    use swb_engine::{FontContext, Page, PageConfig, Size, Url};

    use super::super::frame::{Painter, Target};
    use super::*;

    const DOWN: (f32, f32) = (0.0, 30.0);
    const REFRESH: Duration = Duration::from_millis(16);

    /// A page of 400 x 300 px and the frames of it.
    struct Pages {
        page: Page,
        painter: Painter,
    }

    impl Pages {
        fn frame(&mut self, seen: u64) -> PageFrame {
            let target = Target {
                size: (400, 300),
                layered: true,
                max_side: 8192,
            };
            let mut frame = self.painter.draw(&mut self.page, target, 1);
            frame.seen = seen;
            frame
        }
    }

    fn with_page(html: &str, test: impl FnOnce(&mut Pages) + Send) {
        let html = format!("<!doctype html><style>body{{margin:0}}</style>{html}");
        crate::stack::on_page_thread(|| {
            let config = PageConfig {
                fetcher: Arc::new(swb_net::NetworkFetcher::new()),
                notify: Arc::new(|| {}),
                network_threads: 1,
                scripts_allowed: false,
            };
            let size = Size::new(400.0, 300.0);
            let mut page = Page::new(config, FontContext::for_tests(), size, 1.0);
            page.navigate(Url::parse(&format!("data:text/html,{html}")).expect("a URL"));
            assert!(page.wait_until_loaded(Duration::from_secs(10)));
            let painter = Painter::default();
            test(&mut Pages { page, painter });
        })
        .expect("a thread");
    }

    const LONG: &str = "<div style='height:100px;width:200px;overflow:auto'>\
        <p style='height:900px'></div><div style='height:1000px'></div>";
    /// Over the scroll container, and below it.
    const OVER: Option<Point> = Some(Point { x: 100.0, y: 50.0 });
    const BELOW: Option<Point> = Some(Point { x: 100.0, y: 200.0 });

    fn y(scroll: &WindowScroll) -> f32 {
        scroll.offset().expect("a page that moves").y
    }

    #[test]
    fn the_window_goes_ahead_of_the_page_and_the_page_catches_up() {
        with_page(LONG, |pages| {
            let mut scroll = WindowScroll::default();
            assert_eq!(scroll.turn(1, BELOW, DOWN, false), None, "no frame yet");
            scroll.take(&pages.frame(1));
            assert_eq!(scroll.turn(2, BELOW, DOWN, false), Some(DOWN));
            assert_eq!(scroll.turn(3, None, DOWN, false), Some(DOWN));
            assert_eq!(y(&scroll), 60.0);
            // The page has done the first one.
            let first = scroll.document;
            pages.page.wheel_moved(first, None, DOWN, DOWN);
            scroll.take(&pages.frame(2));
            assert_eq!(y(&scroll), 60.0);
            // A script has scrolled too.
            pages.page.wheel_moved(first, None, DOWN, (0.0, 130.0));
            scroll.take(&pages.frame(3));
            assert_eq!(y(&scroll), 160.0);
            // At the end of the page.
            let rest = scroll.turn(4, None, (0.0, 5000.0), false).expect("moved");
            assert_eq!(rest.1, 800.0 - 160.0);
            assert_eq!(scroll.turn(5, None, DOWN, false), None);
            assert_eq!(
                scroll.turn(6, None, (0.0, -10.0), false),
                Some((0.0, -10.0))
            );
            scroll.forget();
            assert_eq!(scroll.offset(), None);
        });
    }

    #[test]
    fn another_document_does_not_move_with_the_last_one() {
        with_page(LONG, |pages| {
            let mut scroll = WindowScroll::default();
            scroll.take(&pages.frame(1));
            let first = scroll.document;
            scroll.gesture(true);
            assert_eq!(scroll.turn(2, OVER, DOWN, false), None);
            assert_eq!(scroll.gesture, Gesture::Page);
            scroll.gesture(false);
            assert_eq!(scroll.turn(3, BELOW, DOWN, false), Some(DOWN));
            assert!(scroll.turn(4, BELOW, DOWN, true).is_some());

            let next = format!("data:text/html,<body>{LONG}");
            pages.page.navigate(Url::parse(&next).expect("a URL"));
            assert!(pages.page.wait_until_loaded(Duration::from_secs(10)));
            scroll.take(&pages.frame(2));
            assert_ne!(scroll.document, first);
            assert_eq!((y(&scroll), scroll.step(5)), (0.0, None));
            assert!(!pages.page.wheel_moved(first, None, DOWN, DOWN));
            assert!(pages.page.wheel_moved(scroll.document, None, DOWN, DOWN));
        });
    }

    #[test]
    fn a_gesture_stays_with_what_it_started_on() {
        with_page(LONG, |pages| {
            let mut scroll = WindowScroll::default();
            scroll.take(&pages.frame(1));
            assert_eq!(scroll.turn(2, OVER, DOWN, false), None);
            assert_eq!(
                scroll.turn(3, OVER, (30.0, 0.0), false),
                None,
                "no way right"
            );
            scroll.gesture(true);
            assert_eq!(scroll.turn(4, OVER, DOWN, false), None);
            assert_eq!(scroll.turn(5, BELOW, DOWN, false), None, "still the page");
            scroll.gesture(false);
            scroll.gesture(true);
            assert_eq!(scroll.turn(6, BELOW, DOWN, false), Some(DOWN));
            assert_eq!(scroll.turn(7, OVER, DOWN, false), Some(DOWN));
            // At the end of the page it is still the window's.
            assert!(scroll.turn(8, OVER, (0.0, 5000.0), false).is_some());
            assert_eq!(scroll.turn(9, OVER, DOWN, false), Some((0.0, 0.0)));
            scroll.gesture(false);
            assert_eq!(scroll.turn(10, OVER, DOWN, false), None);
        });
    }

    #[test]
    fn a_viewport_that_snaps_is_the_windows_only_in_a_gesture() {
        let html = "<style>html{scroll-snap-type:y mandatory}div{height:300px;\
            scroll-snap-align:start}</style><div></div><div></div><div></div>";
        with_page(html, |pages| {
            let mut scroll = WindowScroll::default();
            scroll.take(&pages.frame(1));
            assert_eq!(scroll.turn(2, None, DOWN, false), None);
            assert_eq!(scroll.turn(3, None, DOWN, true), None);
            scroll.gesture(true);
            assert_eq!(scroll.turn(4, None, DOWN, false), Some(DOWN));
        });
    }

    #[test]
    fn a_notch_moves_over_some_time() {
        with_page(LONG, |pages| {
            let mut scroll = WindowScroll::default();
            scroll.take(&pages.frame(1));
            assert_eq!(scroll.step(2), None);
            assert_eq!(scroll.turn(2, BELOW, (0.0, 100.0), true), Some((0.0, 0.0)));
            assert_eq!(y(&scroll), 0.0);
            let back = |scroll: &mut WindowScroll, ms| {
                let glide = scroll.glide.as_mut().expect("on its way");
                glide.start -= Duration::from_millis(ms);
            };
            back(&mut scroll, 97);
            let half = scroll.step(3).expect("a step").1;
            assert!((40.0..60.0).contains(&half), "{half}");
            assert_eq!(y(&scroll), half);
            // Another notch goes on to the sum.
            assert_eq!(scroll.turn(4, BELOW, (0.0, 100.0), true), Some((0.0, 0.0)));
            assert!(scroll.due(Point::default(), REFRESH, false).is_some());
            back(&mut scroll, 200);
            let rest = scroll.step(5).expect("a step").1;
            assert_eq!(half + rest, 200.0);
            assert_eq!((y(&scroll), scroll.step(6)), (200.0, None));
            // A turn back before the first step.
            assert!(scroll.turn(7, BELOW, (0.0, 100.0), true).is_some());
            assert_eq!(scroll.turn(7, BELOW, (0.0, -100.0), true), Some((0.0, 0.0)));
            back(&mut scroll, 200);
            assert_eq!(scroll.step(7), None);
            // Over the end of the page.
            assert!(scroll.turn(7, BELOW, (0.0, 5000.0), true).is_some());
            back(&mut scroll, 200);
            assert_eq!(scroll.step(8), Some((0.0, 600.0)));
            assert_eq!(scroll.turn(9, BELOW, (0.0, 100.0), true), None);
        });
    }

    #[test]
    fn the_window_gives_a_quick_page_a_moment() {
        with_page(LONG, |pages| {
            let mut scroll = WindowScroll::default();
            scroll.take(&pages.frame(1));
            let shown = Point::default();
            assert_eq!(scroll.due(shown, REFRESH, false), None);
            scroll.turn(2, BELOW, DOWN, false);
            let since = scroll.pending[0].since;
            let soon = since + REFRESH / 2;
            assert_eq!(scroll.due(shown, REFRESH, false), Some(soon));
            assert_eq!(scroll.due(Point::new(0.0, 30.0), REFRESH, false), None);
            // Where the page has drawn nothing it takes longer, once.
            scroll.turn(3, BELOW, (0.0, 700.0), false);
            std::thread::sleep(REFRESH);
            let later = since + PATIENCE_FOR_GAPS;
            assert_eq!(scroll.due(shown, REFRESH, false), Some(later));
            assert_eq!(scroll.due(shown, REFRESH, true), Some(soon));
        });
    }
}
