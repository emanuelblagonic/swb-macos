//! A frame that a window can scroll without the page (ADR 0192): the script of a page
//! may run for a long time, and the user goes on scrolling.
//!
//! [`MovingPage`] is plain data and goes to the window with the frame. It knows
//!
//! - what the viewport shows at another scroll offset, as far as the page has drawn it
//!   ([`MovingPage::at`]). While the page has nothing to do, it draws more
//!   ([`Page::draw_ahead`](crate::Page::draw_ahead));
//! - how far the viewport can scroll ([`MovingPage::scrolled`]);
//! - where the wheel is not for the viewport, or a listener can cancel it: there the
//!   page has to decide ([`MovingPage::takes_wheel`]).
//!
//! The page stays the one that scrolls. The window tells it how far it has moved the
//! viewport ([`Page::wheel_moved`](crate::Page::wheel_moved)), and the next frame of the
//! page has this in its offset.

use std::collections::HashSet;
use std::sync::Arc;
use std::time::{Duration, Instant};

use swb_dom::{Document, NodeId, local_name, ns};
use swb_layout::{FragmentRef, Matrix, Point, Rect};
use swb_paint::scene::{MovedPicture, MovingPicture, Quad, Step, Textures};
use swb_style::Rgba;
use swb_text::FontContext;
use swb_web::WheelListeners;

use super::DocumentState;
use super::layers::PageLayers;
use crate::frames::Frames;
use crate::frames::paint::FrameSource;
use crate::scrollers::snap_scroll_offset_scaled;

/// How far a page draws ahead, in viewports: before the first scroll, and after it in
/// its direction and in the other one.
const AHEAD_AT_FIRST: &[f32] = &[0.5, 1.0, -0.5];
const AHEAD: &[f32] = &[0.5, 1.0, -0.5, 1.5, 2.0];

/// The most boxes of [`WheelRegions`]. A page with more takes every wheel.
const MAX_BOXES: usize = 256;

/// The most nodes in elements with a listener that are looked at. A page with more
/// takes every wheel.
const MAX_LISTENED: usize = 50_000;

/// The regions of a page that changes in each frame take one part in so many of its
/// time, but they are not older than this.
const REGIONS_SHARE: u32 = 20;
const REGIONS_AGE: Duration = Duration::from_millis(100);

/// Where a page has to see the wheel first.
#[derive(Clone, Debug, PartialEq)]
struct WheelRegions {
    everywhere: bool,
    /// The scroll offset for which `boxes` stand.
    scroll: Point,
    /// In viewport coordinates.
    boxes: Vec<WheelBox>,
    /// Outside of this there are more boxes; `None`: these are all.
    within: Option<Rect>,
}

impl WheelRegions {
    fn everywhere() -> WheelRegions {
        WheelRegions {
            everywhere: true,
            scroll: Point::default(),
            boxes: Vec::new(),
            within: None,
        }
    }
}

/// A box in which the wheel on one of the marked axes is for the page.
#[derive(Clone, Copy, Debug, PartialEq)]
struct WheelBox {
    rect: Rect,
    x: bool,
    y: bool,
}

/// The [`WheelRegions`] of a document, and what they are made from.
#[derive(Debug)]
pub(super) struct Regions {
    now: Arc<WheelRegions>,
    of: Option<Origin>,
    /// They are not made again for another list or scroll offset before.
    next: Option<Instant>,
}

/// What regions are made from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Origin {
    list: u64,
    /// The listeners and the scroll containers. Others count at once: a panel that opens
    /// has the wheel.
    takers: (u64, u64),
}

impl Default for Regions {
    /// The page has not looked yet.
    fn default() -> Regions {
        Regions {
            now: Arc::new(WheelRegions::everywhere()),
            of: None,
            next: None,
        }
    }
}

/// A frame of a page as a picture that can scroll (see the module documentation).
#[derive(Clone, Debug)]
pub struct MovingPage {
    document: u64,
    picture: MovingPicture,
    /// The steps of the horizontal and the vertical scroll indicator, and how far they
    /// move for each CSS px of the scroll offset, in device px.
    indicators: [(Vec<Step>, f32); 2],
    scroll: Point,
    range: Point,
    scale: f32,
    /// The user can scroll on these axes.
    axes: (bool, bool),
    snaps: bool,
    canvas: Rgba,
    regions: Arc<WheelRegions>,
}

impl MovingPage {
    /// A number that no other document of the browser has.
    pub fn document(&self) -> u64 {
        self.document
    }

    /// The scroll offset of the frame, in CSS px.
    pub fn scroll(&self) -> Point {
        self.scroll
    }

    /// True if the viewport goes to a snap position after a scroll.
    pub fn snaps(&self) -> bool {
        self.snaps
    }

    /// The color of the page where nothing is drawn yet.
    pub fn canvas(&self) -> Rgba {
        self.canvas
    }

    /// The scroll offset after the user scrolls by (`dx`, `dy`) CSS px from `from`, as
    /// the page rounds and limits it.
    pub fn scrolled(&self, from: Point, (dx, dy): (f32, f32)) -> Point {
        let on = |axis: bool, delta: f32| {
            if axis && delta.is_finite() {
                delta
            } else {
                0.0
            }
        };
        let to = Point::new(from.x + on(self.axes.0, dx), from.y + on(self.axes.1, dy));
        snap_scroll_offset_scaled(to, self.range, self.scale)
    }

    /// True if a turn of the wheel by `by` at `place` (viewport coordinates in CSS px;
    /// `None`: for the page itself) scrolls the viewport and nothing can cancel that,
    /// with the viewport at `scroll`.
    pub fn takes_wheel(&self, place: Option<Point>, by: (f32, f32), scroll: Point) -> bool {
        let Some(place) = place else {
            return true;
        };
        // A box moves with the page or stays: the page decides about both places.
        let moved = place + (scroll - self.regions.scroll);
        let hit = |b: &WheelBox| {
            (b.x && by.0 != 0.0 || b.y && by.1 != 0.0)
                && (inside(&b.rect, place) || inside(&b.rect, moved))
        };
        let known = self.regions.within.is_none_or(|r| inside(&r, moved));
        known && !self.regions.everywhere && !self.regions.boxes.iter().any(hit)
    }

    /// The picture with the viewport at `scroll`; `None` if it cannot be put together.
    pub fn at(&self, scroll: Point) -> Option<MovedPicture> {
        let mut picture = self.picture.at(scroll)?;
        let by = scroll - self.scroll;
        let [(horizontal, x), (vertical, y)] = &self.indicators;
        let right = Matrix::translate((by.x * x).round(), 0.0);
        let down = Matrix::translate(0.0, (by.y * y).round());
        for (steps, shift) in [(horizontal, right), (vertical, down)] {
            let moved = steps.iter().map(|step| match step {
                Step::Quad(quad) => Step::Quad(Quad {
                    matrix: shift.multiply(&quad.matrix),
                    ..quad.clone()
                }),
                step => step.clone(),
            });
            picture.steps.extend(moved);
        }
        Some(picture)
    }
}

fn inside(r: &Rect, p: Point) -> bool {
    (r.x..r.right()).contains(&p.x) && (r.y..r.bottom()).contains(&p.y)
}

impl DocumentState {
    /// True if a [`MovingPage`] with this [`MovingPage::document`] is of this document.
    pub(crate) fn is_document(&self, number: u64) -> bool {
        self.layers_id == number
    }

    /// The last frame of `layers`, for a target of `size`, as a picture that can scroll.
    /// `None` if the page has changed since, or is one picture.
    pub(crate) fn moving_page(&self, layers: &PageLayers, size: (u32, u32)) -> Option<MovingPage> {
        if !self.is_frame_of(layers) {
            return None;
        }
        let list = self.display_list.as_deref()?;
        let picture = layers.page.moving(&self.page_input(list, size))?;
        let scale = self.view.scale;
        let indicator = |i: &super::layers::Indicator| (i.steps.clone(), i.travel * scale);
        let [horizontal, vertical] = &layers.indicators;
        Some(MovingPage {
            document: self.layers_id,
            picture,
            indicators: [indicator(horizontal), indicator(vertical)],
            scroll: self.scroll,
            range: self.viewport_range()?,
            scale,
            axes: self.viewport_user_axes(),
            snaps: self.scrollers.snap_container(NodeId::DOCUMENT).is_some(),
            canvas: self.canvas_color(),
            regions: Arc::clone(&layers.regions.now),
        })
    }

    /// The color of the canvas, without its images.
    fn canvas_color(&self) -> Rgba {
        let background = self
            .fragments
            .as_ref()
            .and_then(|f| f.canvas_background.as_ref());
        let color = background.map_or(Rgba::WHITE, |b| {
            b.style.background_color.resolve(b.style.color)
        });
        let alpha = u32::from(color.a);
        let over = |c: u8| ((u32::from(c) * alpha + 255 * (255 - alpha) + 127) / 255) as u8;
        Rgba::new(over(color.r), over(color.g), over(color.b), 255)
    }

    /// True if `layers` has a frame of this document at its offset.
    fn is_frame_of(&self, layers: &PageLayers) -> bool {
        layers.document == self.layers_id && layers.scroll == self.scroll
    }

    /// When [`DocumentState::draw_ahead`] can draw something that it left out now.
    pub(crate) fn ahead_due(&self, layers: &PageLayers) -> Option<Instant> {
        let draws = self.display_list.is_some() && self.is_frame_of(layers);
        layers.ahead_due().filter(|_| draws)
    }

    /// Draws one row of tiles near the viewport that the last frame of `layers` does not
    /// have. False if there is none.
    pub(crate) fn draw_ahead(
        &mut self,
        layers: &mut PageLayers,
        size: (u32, u32),
        textures: &mut dyn Textures,
        fonts: &mut FontContext,
        frames: &Frames,
    ) -> bool {
        let Some(list) = self.display_list.clone() else {
            return false;
        };
        if !self.is_frame_of(layers) {
            return false;
        }
        let offsets = self.offsets_ahead(layers.heading);
        let images = &FrameSource::new(&self.images, frames);
        let input = self.page_input(&list, size);
        layers
            .page
            .draw_ahead(&input, &offsets, (fonts, images), textures)
    }

    /// The scroll offsets that a scroll comes to next: down or up, or to the sides if
    /// the page scrolls only there.
    fn offsets_ahead(&self, (right, down): (f32, f32)) -> Vec<Point> {
        let Some(range) = self.viewport_range() else {
            return Vec::new();
        };
        let Point { x, y } = self.scroll;
        let viewport = self.view.viewport;
        let ahead = |heading: f32| {
            let steps = if heading == 0.0 {
                AHEAD_AT_FIRST
            } else {
                AHEAD
            };
            let sign = if heading < 0.0 { -1.0 } else { 1.0 };
            steps.iter().map(move |step| step * sign)
        };
        if range.y > 0.0 {
            let to = |step: f32| (y + step * viewport.height).clamp(0.0, range.y);
            ahead(down).map(|step| Point::new(x, to(step))).collect()
        } else if range.x > 0.0 {
            let to = |step: f32| (x + step * viewport.width).clamp(0.0, range.x);
            ahead(right).map(|step| Point::new(to(step), y)).collect()
        } else {
            Vec::new()
        }
    }

    /// From when on [`DocumentState::update_wheel_regions`] has something to do; `None`
    /// if the regions are up to date. `serial`: [`WheelListeners::serial`].
    pub(crate) fn wheel_regions_due(&self, layers: &PageLayers, serial: u64) -> Option<Instant> {
        let regions = &layers.regions;
        let origin = self.regions_origin(serial);
        let same_scroll = regions.now.everywhere || regions.now.scroll == self.scroll;
        match (regions.of, regions.next) {
            (Some(of), _) if of == origin && same_scroll => None,
            (Some(of), Some(next)) if of.takers == origin.takers => Some(next),
            _ => Some(Instant::now()),
        }
    }

    fn regions_origin(&self, listeners: u64) -> Origin {
        Origin {
            list: self.list_serial,
            takers: (listeners, self.scrollers.user_serial()),
        }
    }

    /// Finds out where the page has to see the wheel first. `started`: when this work
    /// started.
    pub(crate) fn update_wheel_regions(
        &mut self,
        layers: &mut PageLayers,
        listeners: &WheelListeners,
        started: Instant,
    ) {
        let regions = self.wheel_regions(listeners);
        let regions = regions.unwrap_or_else(WheelRegions::everywhere);
        let took = started.elapsed();
        log::debug!(
            "wheel regions: everywhere {}, {} boxes, {took:?}",
            regions.everywhere,
            regions.boxes.len()
        );
        layers.regions = Regions {
            now: Arc::new(regions),
            of: Some(self.regions_origin(listeners.serial)),
            next: Some(started + (took * REGIONS_SHARE).min(REGIONS_AGE)),
        };
    }

    /// `None` for everywhere.
    fn wheel_regions(&self, listeners: &WheelListeners) -> Option<WheelRegions> {
        let dom = &self.dom;
        let tree = self.fragments.as_ref()?;
        // A content attribute has a listener only after an event.
        let many = listeners.nodes.len() > MAX_LISTENED;
        if many || listeners.window || dom.ever_had_on_attribute("onwheel") {
            return None;
        }
        let root = dom.document_element();
        let mut listened = HashSet::new();
        for &node in &listeners.nodes {
            if !dom.is_connected(node) {
                continue;
            }
            if node == NodeId::DOCUMENT || Some(node) == root || Some(node) == dom.body() {
                return None;
            }
            // What is inside can be drawn outside, and a part of an SVG image has no
            // box of its own.
            let mut open = vec![svg_root(dom, node)];
            while let Some(node) = open.pop() {
                if listened.insert(node) {
                    open.extend(dom.flat_children(node));
                }
                if listened.len() > MAX_LISTENED {
                    return None;
                }
            }
        }
        let viewport = self.view.viewport;
        // If there are too many boxes, those that a scroll soon brings into view count.
        let near = Rect::new(
            -viewport.width,
            -viewport.height,
            viewport.width * 3.0,
            viewport.height * 3.0,
        );
        let (mut boxes, mut far) = (Vec::<WheelBox>::new(), Vec::<WheelBox>::new());
        tree.walk_painted(
            self.scrollers.offsets(),
            self.scroll,
            |fragment, rect, matrix| {
                // The text of an element without a box (`display: contents`) counts.
                let (node, b) = match fragment {
                    FragmentRef::Box(b) => (b.node, Some(b)),
                    FragmentRef::Text(text) => (Some(text.node), None),
                };
                let Some(node) = node else {
                    return;
                };
                let scroller = b.filter(|b| b.scrollable_overflow.is_some());
                let scroller = scroller.and_then(|b| self.scrollers.get(b.scroll_node()?));
                let (x, y) = if listened.contains(&node)
                    || dom.is_html_element(node, &local_name!("iframe"))
                {
                    (true, true)
                } else if let Some(scroller) = scroller {
                    scroller.user_axes()
                } else {
                    return;
                };
                let rect = matrix.map_visible(&rect);
                let rect = Rect::new(
                    rect.x - self.scroll.x,
                    rect.y - self.scroll.y,
                    rect.width,
                    rect.height,
                );
                let to = if rect.intersection(&near).is_some() {
                    &mut boxes
                } else {
                    &mut far
                };
                // Most boxes in an element are inside its own one.
                let known =
                    |b: &WheelBox| b.x >= x && b.y >= y && b.rect.intersection(&rect) == Some(rect);
                if (x || y) && to.len() <= MAX_BOXES && !to.iter().any(known) {
                    to.push(WheelBox { rect, x, y });
                }
            },
        );
        if boxes.len() > MAX_BOXES {
            return None;
        }
        let all = boxes.len() + far.len() <= MAX_BOXES;
        if all {
            boxes.append(&mut far);
        }
        Some(WheelRegions {
            everywhere: false,
            scroll: self.scroll,
            boxes,
            within: (!all).then_some(near),
        })
    }
}

/// The outermost element of the SVG image that `node` is in, or `node`.
fn svg_root(dom: &Document, node: NodeId) -> NodeId {
    let is_svg = |node: &NodeId| dom.element(*node).is_some_and(|e| e.name.ns == ns!(svg));
    std::iter::successors(Some(node), |node| dom.parent(*node).filter(is_svg))
        .last()
        .filter(|_| is_svg(&node))
        .unwrap_or(node)
}
