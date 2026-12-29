//! Page zoom (ADR 0063 sections 1 to 4): the zoom steps of Chromium, the
//! zoom of a host name for the life of the page, the page scale and the CSS
//! viewport that a zoom gives, and the keys and the wheel that change it.
//!
//! The zoom divides the CSS viewport and multiplies the device pixel
//! ratio, as a device scale factor does: the page area in device px is the
//! same, and `viewport = area / (D * Z)`, `scale = D * Z` (`D` the
//! desktop's scale, `Z` the zoom), both in `f32` as Chromium has them
//! (`devicePixelRatio` is 1.100000023841858 at 110 %). [`Page::set_viewport`]
//! keeps its meaning (the viewport and scale at zoom 1); the zoom changes
//! the viewport and scale that the document sees.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use swb_layout::{Point, Size};
use swb_net::Url;

use super::{LoadState, Page};
use crate::document::View;
use crate::input::{Key, KeypadButton, Modifiers};

/// The zoom steps of Chromium: 25, 33.33, 50, 66.67, 75, 80, 90, 100, 110, 125,
/// 150, 175, 200, 250, 300, 400 and 500 %.
pub const ZOOM_STEPS: [f64; 17] = [
    0.25,
    1.0 / 3.0,
    0.5,
    2.0 / 3.0,
    0.75,
    0.8,
    0.9,
    1.0,
    1.1,
    1.25,
    1.5,
    1.75,
    2.0,
    2.5,
    3.0,
    4.0,
    5.0,
];

/// The smallest zoom (25 %).
pub const MIN_ZOOM: f64 = 0.25;

/// The largest zoom (500 %).
pub const MAX_ZOOM: f64 = 5.0;

/// One wheel notch in wheel units (`deltaY` of a Chromium notch at 100 %).
pub const WHEEL_NOTCH: f32 = 120.0;

/// A change of the zoom by one step.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ZoomStep {
    /// The next larger step.
    In,
    /// The next smaller step.
    Out,
    /// 100 %.
    Reset,
}

/// The zoom after `step` from `current`: the next step above or below it
/// (a zoom between two steps goes to the nearer step in that direction),
/// stopping at [`MIN_ZOOM`] and [`MAX_ZOOM`].
pub(crate) fn stepped(current: f64, step: ZoomStep) -> f64 {
    // The steps are far apart relative to this: it only absorbs `f64`
    // noise of a value that was a step.
    const EPSILON: f64 = 1e-6;
    match step {
        ZoomStep::Reset => 1.0,
        ZoomStep::In => ZOOM_STEPS
            .iter()
            .copied()
            .find(|&s| s > current + EPSILON)
            .unwrap_or(MAX_ZOOM),
        ZoomStep::Out => ZOOM_STEPS
            .iter()
            .rev()
            .copied()
            .find(|&s| s < current - EPSILON)
            .unwrap_or(MIN_ZOOM),
    }
}

/// The step that a key with `modifiers` asks for, if it is a zoom key
/// (ADR 0063 section 2): with Ctrl, without Alt and Meta, `=` and `+`
/// (with or without Shift) and the keypad's + zoom in, `-` and the keypad's
/// - zoom out, `0` and the keypad's 0 with Num Lock on reset.
pub fn zoom_key(key: &Key, modifiers: Modifiers) -> Option<ZoomStep> {
    if !modifiers.ctrl || modifiers.alt || modifiers.meta {
        return None;
    }
    match key {
        Key::Character(c) => match c.as_str() {
            "=" | "+" => Some(ZoomStep::In),
            "-" => Some(ZoomStep::Out),
            "0" => Some(ZoomStep::Reset),
            _ => None,
        },
        Key::Keypad { button, num_lock } => match button {
            KeypadButton::Add => Some(ZoomStep::In),
            KeypadButton::Subtract => Some(ZoomStep::Out),
            KeypadButton::Digit(0) if *num_lock => Some(ZoomStep::Reset),
            _ => None,
        },
        _ => None,
    }
}

/// The host name that keys the zoom of a document (ADR 0063 section 3):
/// the host of the URL without scheme and port. `None` for a URL without a
/// host (`file:`, `data:`, `about:blank`).
pub(crate) fn zoom_host(url: &Url) -> Option<String> {
    url.host_str()
        .filter(|host| !host.is_empty())
        .map(str::to_owned)
}

/// The zoom of each host that was zoomed. A clone is the same map: the pages
/// of a window share one ([`Page::share_zooms`]), also from threads of their own.
#[derive(Clone, Debug, Default)]
pub struct ZoomHosts(Arc<Mutex<HashMap<String, f64>>>);

impl ZoomHosts {
    fn lock(&self) -> MutexGuard<'_, HashMap<String, f64>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The map with the zooms of `zooms`. Values that are not a zoom between
    /// [`MIN_ZOOM`] and [`MAX_ZOOM`] and those of 100 % are left out.
    pub fn new(zooms: HashMap<String, f64>) -> ZoomHosts {
        let hosts = ZoomHosts::default();
        hosts.replace(zooms);
        hosts
    }

    /// Replaces all zooms, as [`ZoomHosts::new`].
    pub fn replace(&self, mut zooms: HashMap<String, f64>) {
        zooms.retain(|_, zoom| (MIN_ZOOM..=MAX_ZOOM).contains(zoom) && *zoom != 1.0);
        *self.lock() = zooms;
    }

    /// A copy of the zooms.
    pub fn to_map(&self) -> HashMap<String, f64> {
        self.lock().clone()
    }

    /// The zoom of `host`: the stored one, else 100 %.
    fn of(&self, host: Option<&str>) -> f64 {
        let zooms = self.lock();
        host.and_then(|host| zooms.get(host))
            .copied()
            .unwrap_or(1.0)
    }

    /// Stores the zoom of `host`.
    fn set(&self, host: &str, zoom: f64) {
        let mut zooms = self.lock();
        if zoom == 1.0 {
            zooms.remove(host);
        } else {
            zooms.insert(host.to_owned(), zoom);
        }
    }
}

/// The zoom state of a page.
#[derive(Debug)]
pub(super) struct ZoomState {
    /// The viewport (CSS px) and the scale that [`Page::set_viewport`]
    /// gave: those at zoom 1.
    pub(super) base_viewport: Size,
    pub(super) base_scale: f32,
    /// The zoom of the current document.
    pub(super) zoom: f64,
    /// The zoom of each host that was zoomed: for the life of the page, or
    /// shared with other pages.
    hosts: ZoomHosts,
    /// The host of the current top-level document, if it has one.
    host: Option<String>,
    /// The wheel units that have not made a step yet.
    wheel: f32,
}

impl ZoomState {
    pub(super) fn new(viewport: Size, scale: f32) -> ZoomState {
        ZoomState {
            base_viewport: viewport,
            base_scale: scale,
            zoom: 1.0,
            hosts: ZoomHosts::default(),
            host: None,
            wheel: 0.0,
        }
    }

    /// `view` with the viewport and scale at the zoom of the document, from
    /// those at zoom 1.
    pub(super) fn view(&self, view: View) -> View {
        // `f32` as Chromium: `devicePixelRatio` 1.100_000_023_841_858 at 110 %.
        let z = self.zoom as f32;
        // The viewport is the window times `1 / z`, not divided by `z`: the
        // two differ in the last bit of the `f32`, and only the product gives
        // Chromium's `srcset` choice where a candidate is exactly as wide as
        // the image needs (`image_source.rs`, "Chromium's `f32` arithmetic").
        let inverse = 1.0 / z;
        View {
            viewport: Size::new(
                self.base_viewport.width * inverse,
                self.base_viewport.height * inverse,
            ),
            scale: self.base_scale * z,
            zoom: z,
            ..view
        }
    }

    /// The zoom that a new top-level document of `url` starts at: that of
    /// its host, else 100 %.
    fn start_document(&mut self, url: &Url) -> f64 {
        self.host = zoom_host(url);
        self.wheel = 0.0;
        self.zoom = self.hosts.of(self.host.as_deref());
        self.zoom
    }

    /// Sets the zoom of the current document and of its host.
    fn set(&mut self, zoom: f64) {
        self.zoom = zoom;
        if let Some(host) = &self.host {
            self.hosts.set(host, zoom);
        }
    }
}

impl Page {
    /// The zoom of the current document (1 is 100 %).
    ///
    /// While the top-level navigation of another host has its response
    /// head, it is the zoom of that host (see [`Page::set_zoom`]).
    pub fn zoom(&self) -> f64 {
        match self.head_url() {
            Some(url) => self.zoom.hosts.of(zoom_host(&url).as_deref()),
            None => self.zoom.zoom,
        }
    }

    /// The zoom that the shown document is laid out and drawn at. Input
    /// coordinates and scroll deltas map with it. It is [`Page::zoom`] except
    /// while the head of a navigation to another host is in: then `zoom` is
    /// the new host's and the shown page keeps its own.
    pub fn shown_zoom(&self) -> f64 {
        self.zoom.zoom
    }

    /// The URL of the pending top-level navigation if its response head has
    /// arrived (the network fetcher noted it, [`swb_net::HeadSeen`]) and its
    /// host is not that of the current document. Chromium commits a
    /// navigation when the head arrives, so from then on the zoom keys
    /// belong to the new host; before that, to the document that is shown
    /// (measured, `load-parts` and `load-late-headers` of
    /// `zoom-chromium.json`).
    fn head_url(&self) -> Option<Url> {
        if self.state != LoadState::LoadingDocument {
            return None;
        }
        let url = self.pending.as_ref()?.head_seen.as_ref()?.url()?;
        (zoom_host(&url) != self.zoom.host).then_some(url)
    }

    /// Changes the zoom of the current document and of its host (ADR 0063
    /// sections 1 and 3), limited to [`MIN_ZOOM`] to [`MAX_ZOOM`]. The page
    /// is laid out again for the new viewport and gets `resize`, `scroll`
    /// and the media query changes at its next rendering update. Returns
    /// true if the zoom changed.
    pub fn set_zoom(&mut self, zoom: f64) -> bool {
        let zoom = if zoom.is_finite() {
            zoom.clamp(MIN_ZOOM, MAX_ZOOM)
        } else {
            return false;
        };
        if let Some(host) = self.head_url().map(|url| zoom_host(&url)) {
            // The shown document keeps its zoom and its host's; the new
            // document starts at the host's zoom when it arrives.
            if zoom == self.zoom.hosts.of(host.as_deref()) {
                return false;
            }
            if let Some(host) = &host {
                self.zoom.hosts.set(host, zoom);
            }
            return true;
        }
        self.set_shown_zoom(zoom)
    }

    /// Changes the zoom of the shown document and of its host, also while the
    /// head of a navigation to another host is in. Returns true if it changed.
    fn set_shown_zoom(&mut self, zoom: f64) -> bool {
        if zoom == self.zoom.zoom {
            return false;
        }
        self.zoom.set(zoom);
        self.apply_view();
        true
    }

    /// Uses the zooms of `hosts`, which other pages can use too. The current
    /// document gets the zoom of its host.
    pub fn share_zooms(&mut self, hosts: ZoomHosts) {
        self.zoom.hosts = hosts;
        self.refresh_zoom();
    }

    /// Gives the shown document the zoom that its host has now: another page
    /// that shares the zooms can have changed it.
    pub fn refresh_zoom(&mut self) {
        if self.zoom.host.is_some() {
            self.set_shown_zoom(self.zoom.hosts.of(self.zoom.host.as_deref()));
        }
    }

    /// One zoom step ([`stepped`]). Returns true if the zoom changed.
    pub fn zoom_step(&mut self, step: ZoomStep) -> bool {
        self.set_zoom(stepped(self.zoom(), step))
    }

    /// Takes the viewport and scale at zoom 1 (from `set_viewport`) and
    /// the zoom into the view of the page and its documents.
    pub(super) fn apply_view(&mut self) {
        let before = self.view;
        let scrolled = self.scroll_position();
        self.view = self.zoom.view(self.view);
        if self.view == before {
            return;
        }
        let resized = self.view.viewport != before.viewport;
        // Image sources (selected at the next style computation) and media
        // queries may change, so styles are recomputed.
        if let Some(doc) = self.doc.as_deref_mut() {
            doc.set_view(self.view);
        }
        // The next frame fires `resize` and evaluates the media queries of
        // scripts.
        self.input.resized |= resized;
        if self.view.zoom != before.zoom {
            self.zoom_changed(scrolled);
        }
        self.request_frame();
        if resized {
            self.note_hover_stale();
        }
    }

    /// What a zoom step does besides the new view: the frames get `resize`
    /// (their devicePixelRatio changed, also if their size in CSS px did
    /// not; measured, `host-frames`), the document's scroll offset stays
    /// (in whole device px, see below) and `scroll` fires (also if
    /// `scrollY` stays the same; measured, `events`).
    fn zoom_changed(&mut self, scrolled: Point) {
        for id in self.frames.tree_order().into_iter().skip(1) {
            if let Some(frame) = self.frames.get_mut(id) {
                frame.resized = true;
            }
        }
        if scrolled == Point::new(0.0, 0.0) {
            return;
        }
        // The offset stays; the document clamps and snaps it to whole
        // device px of the new zoom (`snap_scroll_offset_scaled`).
        self.update_layout();
        self.scroll_to(scrolled);
        self.note_scroll(Some(swb_dom::NodeId::DOCUMENT));
    }

    /// Starts a new top-level document of `url` at the zoom of its host,
    /// without an event: the document is laid out at that zoom from the
    /// start (ADR 0063 section 3).
    pub(super) fn start_document_zoom(&mut self, url: &Url) {
        self.zoom.start_document(url);
        self.view = self.zoom.view(self.view);
        self.drawn = None;
    }

    /// A key press that the browser may use: the page gets `keydown` first,
    /// and a zoom key zooms only if the page did not cancel it (ADR 0063
    /// section 2). A repeat of a held key goes to the page and does not
    /// zoom (one step per press). Returns true if the page handled the key
    /// or the zoom changed.
    pub fn browser_key_down(&mut self, key: &Key, modifiers: Modifiers, repeat: bool) -> bool {
        let handled = self.key_down_repeating(key, modifiers, repeat);
        if handled || repeat {
            return handled;
        }
        match zoom_key(key, modifiers) {
            Some(step) => {
                self.zoom_step(step);
                true
            }
            None => false,
        }
    }

    /// Ctrl + wheel at the point (`x`, `y`) of the viewport (ADR 0063
    /// section 2): the page gets a `wheel` event with `ctrlKey` and the
    /// delta (in wheel units, [`WHEEL_NOTCH`] for a notch; negative is up,
    /// which zooms in) divided by the zoom. If a listener cancels it, the
    /// zoom stays. Else every [`WHEEL_NOTCH`] of delta makes one step, and
    /// the page does not scroll. Returns true if the zoom changed or the
    /// page handled the event.
    pub fn zoom_wheel(&mut self, x: f32, y: f32, delta: f32) -> bool {
        if !delta.is_finite() || delta == 0.0 {
            return false;
        }
        let point = self.point_while_locked(Point::new(x, y));
        self.input.pointer = Some(point);
        let generation = self.dom_generation();
        // The page sees the delta divided by the zoom before the step (`f32`
        // zoom as `devicePixelRatio`; measured: 120 / 1.1 at 110 %).
        let seen = f64::from(delta) / f64::from(self.zoom.zoom as f32);
        let held = self.input.modifiers;
        self.input.modifiers.ctrl = true;
        let target = if self.script_input() {
            self.pointer_target(point)
        } else {
            None
        };
        // A non-passive listener may cancel it; with passive ones only, the
        // event is not cancelable and the zoom goes on.
        let proceed = target.is_none_or(|t| self.fire_zoom_wheel(t, point, seen));
        self.input.modifiers = held;
        if !proceed {
            self.zoom.wheel = 0.0;
            return generation != self.dom_generation();
        }
        self.zoom.wheel += delta;
        // Whole notches; the rest (`%` is exact) waits for the next event. A
        // huge delta is at most as many steps as the list has: the zoom stops
        // at its ends.
        let rest = self.zoom.wheel % WHEEL_NOTCH;
        let notches = (self.zoom.wheel - rest) / WHEEL_NOTCH;
        self.zoom.wheel = rest;
        let step = if notches < 0.0 {
            ZoomStep::In
        } else {
            ZoomStep::Out
        };
        let mut zoomed = false;
        for _ in 0..(notches.abs() as usize).min(ZOOM_STEPS.len()) {
            if !self.zoom_step(step) {
                break;
            }
            zoomed = true;
        }
        zoomed || generation != self.dom_generation()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::input::{Key, KeypadButton, Modifiers};

    fn ctrl() -> Modifiers {
        Modifiers {
            ctrl: true,
            ..Modifiers::NONE
        }
    }

    /// The CSS viewport is the window times `1 / z` in `f32`
    /// (`srcsetb-25vw-x1.5` of `tools/probes/zoom-images.json`).
    #[test]
    fn the_viewport_is_the_window_times_the_inverse_zoom() {
        let view = zoomed_view(
            View::new(Size::new(1280.0, 800.0), 1.0),
            Size::new(1280.0, 800.0),
            1.0,
            1.5,
        );
        assert_eq!(view.viewport.width, 1280.0 * (1.0 / 1.5_f32));
        assert_eq!(view.scale, 1.5);
        let view = zoomed_view(
            View::new(Size::new(1280.0, 800.0), 1.0),
            Size::new(1280.0, 800.0),
            1.0,
            1.0,
        );
        assert_eq!(view.viewport, Size::new(1280.0, 800.0));
    }

    /// `view` at `zoom`, from the viewport and scale at zoom 1.
    fn zoomed_view(view: View, viewport: Size, scale: f32, zoom: f64) -> View {
        let mut state = ZoomState::new(viewport, scale);
        state.zoom = zoom;
        state.view(view)
    }

    fn character(c: &str) -> Key {
        Key::Character(c.to_owned())
    }

    #[test]
    fn steps_are_chromiums_and_stop_at_25_and_500_percent() {
        let mut zoom = 1.0;
        let mut seen = Vec::new();
        for _ in 0..12 {
            zoom = stepped(zoom, ZoomStep::In);
            seen.push(zoom);
        }
        assert_eq!(
            seen,
            [1.1, 1.25, 1.5, 1.75, 2.0, 2.5, 3.0, 4.0, 5.0, 5.0, 5.0, 5.0]
        );
        let mut seen = Vec::new();
        for _ in 0..10 {
            zoom = stepped(zoom, ZoomStep::Out);
            seen.push(zoom);
        }
        assert_eq!(seen[..8], [4.0, 3.0, 2.5, 2.0, 1.75, 1.5, 1.25, 1.1]);
        assert_eq!(stepped(1.1, ZoomStep::Out), 1.0);
        assert_eq!(stepped(1.0, ZoomStep::Out), 0.9);
        let mut low = 1.0;
        for _ in 0..12 {
            low = stepped(low, ZoomStep::Out);
        }
        assert_eq!(low, 0.25);
        assert_eq!(stepped(low, ZoomStep::Out), 0.25);
        assert_eq!(stepped(3.0, ZoomStep::Reset), 1.0);
        // The thirds are 33.33 % and 66.67 %.
        assert_eq!(stepped(0.5, ZoomStep::Out), 1.0 / 3.0);
        assert_eq!(stepped(0.5, ZoomStep::In), 2.0 / 3.0);
        // A zoom between two steps goes to the next one in the direction.
        assert_eq!(stepped(1.2, ZoomStep::In), 1.25);
        assert_eq!(stepped(1.2, ZoomStep::Out), 1.1);
    }

    #[test]
    fn the_zoom_keys_are_those_with_control_and_without_alt_and_meta() {
        let shift = Modifiers {
            shift: true,
            ..ctrl()
        };
        for (key, modifiers, step) in [
            (character("="), ctrl(), Some(ZoomStep::In)),
            (character("+"), shift, Some(ZoomStep::In)),
            (character("-"), ctrl(), Some(ZoomStep::Out)),
            (character("0"), ctrl(), Some(ZoomStep::Reset)),
            (character("="), Modifiers::NONE, None),
            (character("0"), shift, Some(ZoomStep::Reset)),
            (character(")"), shift, None),
            (character("a"), ctrl(), None),
            (
                character("="),
                Modifiers {
                    alt: true,
                    ..ctrl()
                },
                None,
            ),
            (
                character("="),
                Modifiers {
                    meta: true,
                    ..ctrl()
                },
                None,
            ),
        ] {
            assert_eq!(zoom_key(&key, modifiers), step, "{key:?} {modifiers:?}");
        }
        let keypad = |button, num_lock| Key::Keypad { button, num_lock };
        assert_eq!(
            zoom_key(&keypad(KeypadButton::Add, false), ctrl()),
            Some(ZoomStep::In)
        );
        assert_eq!(
            zoom_key(&keypad(KeypadButton::Subtract, true), ctrl()),
            Some(ZoomStep::Out)
        );
        // Num Lock decides the keypad's 0: it is Insert with it off.
        assert_eq!(
            zoom_key(&keypad(KeypadButton::Digit(0), true), ctrl()),
            Some(ZoomStep::Reset)
        );
        assert_eq!(
            zoom_key(&keypad(KeypadButton::Digit(0), false), ctrl()),
            None
        );
        assert_eq!(
            zoom_key(&keypad(KeypadButton::Add, true), Modifiers::NONE),
            None
        );
    }

    #[test]
    fn the_zoom_of_a_host_has_no_scheme_and_no_port() {
        let host = |text: &str| zoom_host(&Url::parse(text).unwrap());
        assert_eq!(
            host("http://example.org:8080/a").as_deref(),
            Some("example.org")
        );
        assert_eq!(
            host("https://example.org/b").as_deref(),
            Some("example.org")
        );
        assert_eq!(host("http://127.0.0.1:1/").as_deref(), Some("127.0.0.1"));
        assert_eq!(host("http://localhost:1/").as_deref(), Some("localhost"));
        assert_eq!(host("about:blank"), None);
        assert_eq!(host("file:///tmp/a.html"), None);
        assert_eq!(host("data:text/html,x"), None);
    }

    #[test]
    fn a_zoom_divides_the_viewport_and_multiplies_the_scale() {
        let view = View {
            viewport: Size::new(1.0, 1.0),
            scale: 1.0,
            zoom: 1.0,
            indicators: false,
            color_scheme: swb_css::ColorScheme::Light,
        };
        let same = zoomed_view(view, Size::new(1280.0, 800.0), 1.0, 1.0);
        assert_eq!((same.viewport, same.scale), (Size::new(1280.0, 800.0), 1.0));
        let zoomed = zoomed_view(view, Size::new(1280.0, 800.0), 1.0, 1.1);
        assert_eq!(zoomed.scale, 1.1_f32);
        assert_eq!(zoomed.viewport.width, 1280.0_f32 / 1.1_f32);
        // Chromium: 1_163.636_352_539_062_5 and 1.100_000_023_841_858.
        assert_eq!(f64::from(zoomed.viewport.width), 1_163.636_352_539_062_5);
        assert_eq!(f64::from(zoomed.scale), 1.100_000_023_841_858);
        // The desktop's scale multiplies in: 800 x 500 CSS px at 2, 110 %.
        let hidpi = zoomed_view(view, Size::new(800.0, 500.0), 2.0, 1.1);
        assert_eq!(f64::from(hidpi.scale), 2.200_000_047_683_716);
    }
}
